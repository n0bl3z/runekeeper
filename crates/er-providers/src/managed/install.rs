use super::{InstallPlan, ManagedOverhaulManifest, io_error, stage::PREFIX};
use crate::{archive::write_error, import};
use er_core::{
    Classification, Compatibility, ContentKind, Evidence, Mod, ModVersion, Profile, Provenance,
    Provider, Result, managed::invalid, now,
};
use er_storage::{
    Storage, Workspace, check_dir_chain, check_library_parent, ensure_space, remove_dir_bounded,
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{
    fs::{self, File, TryLockError},
    io::Write,
    path::Path,
    sync::Arc,
};
use uuid::Uuid;

#[derive(Serialize)]
pub struct Installed {
    pub profile: Profile,
    pub version: ModVersion,
    pub reused: bool,
    pub manifest: ManagedOverhaulManifest,
}

#[derive(Serialize, Deserialize)]
struct Journal {
    profile: Uuid,
    new_version: Option<(Uuid, Uuid)>,
}

impl Journal {
    fn begin(&self, dir: &Path) -> Result<()> {
        let tmp = dir.join("intent.tmp");
        let mut file = File::create_new(&tmp).map_err(io_error)?;
        file.write_all(&serde_json::to_vec(self).map_err(invalid)?)
            .map_err(io_error)?;
        file.sync_all().map_err(io_error)?;
        drop(file);
        fs::rename(tmp, dir.join("intent")).map_err(io_error)?;
        #[cfg(unix)]
        File::open(dir)
            .and_then(|f| f.sync_all())
            .map_err(io_error)?;
        Ok(())
    }

    async fn finish(&self, ws: &Workspace, db: &Storage) -> Result<bool> {
        let recorded = db.profiles().await?.iter().any(|p| p.id == self.profile);
        if !recorded {
            let profile_dir = ws.profile_dir(self.profile);
            check_dir_chain(&profile_dir, 1)?;
            remove_dir_bounded(&profile_dir.join("runtime-workspace"), &profile_dir)?;
            let _ = fs::remove_dir(&profile_dir);
            if let Some((m, v)) = self.new_version
                && !db.mod_versions(m).await?.iter().any(|item| item.id == v)
            {
                let version_dir = ws.mod_version_dir(m, v);
                check_library_parent(&version_dir)?;
                remove_dir_bounded(&version_dir, &ws.locations().library.join("mods"))?;
                let _ = fs::remove_dir(version_dir.parent().unwrap());
            }
        }
        Ok(recorded)
    }
}

/// Вызывается под общей блокировкой импорта B03. Живой мастер держит lease.
pub(crate) async fn recover(ws: &Workspace, db: &Storage) -> Result<usize> {
    let mut count = 0;
    for item in fs::read_dir(ws.staging_dir()).map_err(io_error)? {
        let item = item.map_err(io_error)?;
        if !item.file_type().map_err(io_error)?.is_dir()
            || item
                .file_name()
                .to_str()
                .and_then(|s| s.strip_prefix(PREFIX))
                .and_then(|s| Uuid::parse_str(s).ok())
                .is_none()
        {
            continue;
        }
        let dir = item.path();
        let lease = dir.join("lease");
        if lease.try_exists().map_err(io_error)? {
            let file = File::options()
                .read(true)
                .write(true)
                .open(lease)
                .map_err(io_error)?;
            match file.try_lock() {
                Err(TryLockError::WouldBlock) => continue,
                Err(e) => return Err(io_error(e)),
                Ok(()) => {}
            }
        }
        let intent = dir.join("intent");
        if intent.try_exists().map_err(io_error)? {
            let record: Journal =
                serde_json::from_slice(&fs::read(intent).map_err(io_error)?).map_err(invalid)?;
            record.finish(ws, db).await?;
        }
        remove_dir_bounded(&dir, &ws.staging_dir())?;
        count += 1;
    }
    Ok(count)
}

impl InstallPlan {
    /// Только по явному решению. Восстановить payload без создания или правки профиля.
    pub async fn repair(self, db: &Storage, id: Uuid) -> Result<()> {
        let ws = &self.inspection.ws;
        let _guard = import::lock(ws)?;
        import::recover_locked(ws, db).await?;
        let release = &self.manifest.recipe.release;
        let version = db
            .versions_by_archive(release.hash)
            .await?
            .into_iter()
            .find(|v| v.id == id && v.manifest["managed_release"] == json!(release))
            .ok_or_else(crate::archive::changed)?;
        let stage = self.inspection.stage;
        let stage = tokio::task::spawn_blocking(move || {
            let payload = stage.dir.join("payload");
            stage.verify(&payload)?;
            import::sync_tree(&payload, &stage.files)?;
            Ok::<_, er_core::Error>(stage)
        })
        .await
        .map_err(io_error)??;
        if import::verify_version(ws, db, id).await?.intact() {
            return Ok(());
        }
        let result =
            import::replace(db, ws, &version, &stage.files, &stage.dir.join("payload")).await;
        let job = import::repair_job(ws, &version);
        if job.try_exists().map_err(io_error)? {
            import::finish(ws, db, &job, version.mod_id, id).await?;
        }
        result
    }

    /// basis — явное подтверждение назначения пользователем, не оценка классификатора.
    /// Остальные копии `Inspection` к этому моменту нужно отпустить.
    pub async fn install(
        self,
        db: &Storage,
        mod_name: &str,
        profile_name: &str,
        basis: &str,
    ) -> Result<Installed> {
        let ws = &self.inspection.ws;
        let _guard = import::lock(ws)?;
        import::recover_locked(ws, db).await?;
        let recipe = &self.manifest.recipe;
        let release = &recipe.release;
        let provenance = Provenance {
            source: Evidence::User,
            basis: basis.into(),
        };
        provenance.validate()?;
        let provider_game =
            serde_json::to_string(&(&release.provider, &release.game)).map_err(invalid)?;
        let existing = db.mods().await?.into_iter().find(|m| {
            m.provider == Provider::Local
                && m.provider_game.as_ref() == Some(&provider_game)
                && m.provider_mod_id.as_ref() == Some(&release.mod_id)
        });
        let new_mod = existing.is_none();
        let item = existing.unwrap_or_else(|| Mod {
            id: Uuid::new_v4(),
            name: mod_name.into(),
            author: None,
            source_url: recipe.source_url.clone(),
            provider: Provider::Local,
            provider_game: Some(provider_game),
            provider_mod_id: Some(release.mod_id.clone()),
            created_at: now(),
            classification: Classification {
                content_kind: ContentKind::Overhaul,
                provenance: Some(provenance),
            },
        });
        item.validate()?;
        if item.classification.content_kind != ContentKind::Overhaul {
            return Err(er_core::base_conflict(item.id));
        }
        let installed = db
            .mod_versions(item.id)
            .await?
            .into_iter()
            .find(|v| v.version_label == release.version);
        let reused = installed.is_some();
        let version = if let Some(v) = installed {
            if v.archive_hash != Some(release.hash)
                || v.provider_file_id.as_ref() != Some(&release.file_id)
            {
                return Err(crate::archive::changed());
            }
            v
        } else {
            ModVersion {
                id: Uuid::new_v4(),
                mod_id: item.id,
                version_label: release.version.clone(),
                provider_file_id: Some(release.file_id.clone()),
                archive_hash: Some(release.hash),
                installed_at: now(),
                compatibility: Compatibility::Unknown,
                manifest: json!({"schema_version":1,"managed_release":release,"discovery":self.manifest.discovery}),
            }
        };
        let env = &self.manifest.environment;
        let mut profile = Profile::new_overhaul(
            profile_name,
            env.installation_id,
            env.runtime_id,
            &version,
            self.manifest.launch,
        );
        profile.engine_version_id = env.engine_version_id;
        profile.settings = json!({"managed":self.manifest,"overrides":self.user});
        profile.validate()?;
        let record = Journal {
            profile: profile.id,
            new_version: (!reused).then_some((item.id, version.id)),
        };
        let profile_dir = ws.profile_dir(profile.id);
        let target = ws.mod_version_dir(item.id, version.id);
        if profile_dir.try_exists().map_err(io_error)?
            || (!reused && target.try_exists().map_err(io_error)?)
        {
            return Err(invalid("Папка назначения занята"));
        }
        if reused && !import::verify_version(ws, db, version.id).await?.intact() {
            return Err(crate::archive::changed());
        }
        let payload = if reused {
            target.clone()
        } else {
            self.inspection.stage.dir.join("payload")
        };
        let staged = Arc::try_unwrap(self.inspection.stage)
            .map_err(|_| invalid("Источник ещё открыт в мастере"))?;
        let mut stage = tokio::task::spawn_blocking(move || {
            staged.verify(&payload)?;
            if !reused {
                import::sync_tree(&payload, &staged.files)?;
            }
            Ok::<_, er_core::Error>(staged)
        })
        .await
        .map_err(io_error)??;
        record.begin(&stage.dir)?;
        stage.pending = true;
        let result = async {
            ensure_space(
                &ws.locations().data,
                self.configs.values().map(|v| v.len() as u64).sum(),
            )?;
            let private = profile_dir.join("runtime-workspace");
            for (relative, bytes) in self.configs {
                let path = private.join(relative);
                let error = |e| write_error(&path, &e);
                fs::create_dir_all(path.parent().unwrap()).map_err(error)?;
                let mut file = File::create_new(&path).map_err(error)?;
                file.write_all(&bytes).map_err(error)?;
                file.sync_all().map_err(error)?;
            }
            if reused {
                db.save_profile(&profile).await
            } else {
                let payload = stage.dir.join("payload");
                import::publish(&payload, &target)?;
                db.record_install(
                    new_mod.then_some(&item),
                    &version,
                    &stage.files,
                    Some(&profile),
                )
                .await
            }
        }
        .await;
        if let Err(error) = result
            && !record.finish(ws, db).await?
        {
            stage.pending = false;
            return Err(error);
        }
        stage.pending = false;
        Ok(Installed {
            profile,
            version,
            reused,
            manifest: self.manifest,
        })
    }
}
