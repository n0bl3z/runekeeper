//! C01. Предпросмотр хранится в Rust. Единственная точка фиксации — транзакция профиля.
use super::{
    Check, Launcher, blocking, lock_session, preflight, session_active, session_is_locked,
    session_unfinished,
};
use crate::input::{config_dir, private_matches};
use er_core::{
    Dependency, Error, Issue, ModFile, Profile, Result, Severity, Sha256, Snapshot,
    managed::{Recipe, invalid},
};
use er_storage::{
    GameRevision, Workspace, check_dir_chain, is_safe_dir, remove_dir_bounded, verify_files,
};
use serde::Serialize;
use std::io::Write as _;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs, io,
};
use uuid::Uuid;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VersionChange {
    SetVersion {
        mod_id: Uuid,
        version_id: Uuid,
    },
    /// Профиль, подготовленный мастером O02 для нового релиза той же основы.
    ManagedBase {
        source_profile: Uuid,
    },
    Rollback {
        snapshot_id: Uuid,
        mod_id: Option<Uuid>,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VersionEntry {
    pub mod_id: Uuid,
    pub version_id: Uuid,
    pub label: String,
    pub enabled: bool,
    pub base: bool,
    pub dependencies: Vec<Dependency>,
}

#[derive(Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FileDiff {
    pub mod_id: Uuid,
    pub added: Vec<String>,
    pub removed: Vec<String>,
    pub changed: Vec<String>,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VersionPlan {
    #[serde(skip)]
    change: VersionChange,
    #[serde(skip)]
    before: Profile,
    #[serde(skip)]
    after: Profile,
    pub previous: Vec<VersionEntry>,
    pub proposed: Vec<VersionEntry>,
    pub files: Vec<FileDiff>,
    pub previous_game: Option<GameRevision>,
    pub game: GameRevision,
    pub previous_engine: Option<Uuid>,
    pub engine: Option<Uuid>,
    pub settings_changed: bool,
    pub checks: Vec<Check>,
}

fn unavailable(detail: impl ToString) -> Error {
    Error::new(
        "VERSION_UNAVAILABLE",
        "Сборку нельзя воспроизвести из библиотеки",
        detail,
        "Импортируйте нужный релиз и проверьте его настройки",
    )
}

fn version_refs(p: &Profile) -> impl Iterator<Item = (Uuid, Uuid, bool, bool)> + '_ {
    p.overhaul
        .iter()
        .map(|b| (b.mod_id, b.version_id, true, true))
        .chain(
            p.mods
                .iter()
                .map(|m| (m.mod_id, m.version_id, m.enabled, false)),
        )
}

fn index(files: Vec<ModFile>) -> BTreeMap<String, Sha256> {
    files
        .into_iter()
        .map(|f| (f.managed_path, f.content_hash))
        .collect()
}

/// После commit ошибки запуска относятся к новой сборке. Не нужно повторять запись.
#[derive(Debug)]
pub struct AppliedChange {
    pub snapshot: Snapshot,
    pub preflight: Result<super::Preflight>,
}

impl Launcher {
    pub async fn apply_and_preflight(
        &self,
        plan: &VersionPlan,
        discovery: &er_platform::Discovery,
        request: &super::LaunchRequest,
    ) -> Result<AppliedChange> {
        if request.profile_id != plan.before.id {
            return Err(unavailable(request.profile_id));
        }
        let snapshot = self.apply_version_change(plan).await?;
        let preflight = self.preflight(discovery, request).await;
        Ok(AppliedChange {
            snapshot,
            preflight,
        })
    }

    async fn entries(&self, p: &Profile) -> Result<Vec<VersionEntry>> {
        let mut entries = vec![];
        for (mod_id, version_id, enabled, base) in version_refs(p) {
            let version = self
                .db
                .mod_versions(mod_id)
                .await?
                .into_iter()
                .find(|v| v.id == version_id)
                .ok_or_else(|| unavailable(version_id))?;
            entries.push(VersionEntry {
                mod_id,
                version_id,
                enabled,
                base,
                label: version.version_label,
                dependencies: self.db.dependencies(version_id).await?,
            });
        }
        Ok(entries)
    }

    async fn diff(&self, before: &Profile, after: &Profile) -> Result<Vec<FileDiff>> {
        let ids = |p: &Profile| {
            version_refs(p)
                .map(|(m, v, _, _)| (m, v))
                .collect::<BTreeMap<_, _>>()
        };
        let a = ids(before);
        let b = ids(after);
        let mut diff = vec![];
        for &mod_id in a.keys().chain(b.keys()).collect::<BTreeSet<_>>() {
            if a.get(&mod_id) == b.get(&mod_id) {
                continue;
            }
            let mut old = match a.get(&mod_id) {
                Some(id) => index(self.db.mod_files(*id).await?),
                None => BTreeMap::new(),
            };
            let mut d = FileDiff {
                mod_id,
                ..Default::default()
            };
            if let Some(id) = b.get(&mod_id) {
                for f in self.db.mod_files(*id).await? {
                    match old.remove(&f.managed_path) {
                        None => d.added.push(f.managed_path),
                        Some(hash) if f.content_hash != hash => d.changed.push(f.managed_path),
                        _ => (),
                    }
                }
            }
            d.removed = old.into_keys().collect();
            diff.push(d);
        }
        Ok(diff)
    }

    pub async fn plan_version_change(
        &self,
        id: Uuid,
        change: VersionChange,
    ) -> Result<VersionPlan> {
        self.plan_version_change_inner(id, change, true).await
    }

    async fn plan_version_change_inner(
        &self,
        id: Uuid,
        change: VersionChange,
        check_lock: bool,
    ) -> Result<VersionPlan> {
        let before = self.db.profile(id).await?;
        let mut after = before.clone();
        let mut source = None;
        let mut snapshot = self.db.snapshots(id).await?.last().map(|s| s.id);
        match change {
            VersionChange::SetVersion { mod_id, version_id } => {
                if let Some(base) = after.overhaul.as_mut().filter(|b| b.mod_id == mod_id) {
                    if before.settings.get("managed").is_some() {
                        return Err(unavailable("Для смены рецепта нужен профиль мастера"));
                    }
                    base.version_id = version_id;
                    base.launch_strategy = er_core::LaunchStrategy::ImportOnly;
                } else {
                    after
                        .mods
                        .iter_mut()
                        .find(|m| m.mod_id == mod_id)
                        .ok_or_else(|| unavailable(mod_id))?
                        .version_id = version_id;
                }
            }
            VersionChange::ManagedBase { source_profile } => {
                let donor = self.db.profile(source_profile).await?;
                let base = donor.overhaul.ok_or_else(|| unavailable(source_profile))?;
                if before.overhaul.is_none_or(|b| b.mod_id != base.mod_id)
                    || donor.installation_id != before.installation_id
                    || donor.runtime_id != before.runtime_id
                    || donor.engine_version_id != before.engine_version_id
                    || donor.settings.get("managed").is_none()
                {
                    return Err(unavailable(source_profile));
                }
                after.overhaul = Some(base);
                for key in ["managed", "overrides"] {
                    after.settings[key] = donor.settings[key].clone();
                }
                let slot = Sha256::of(after.settings["managed"].to_string().as_bytes());
                after.settings["config_slot"] = slot.to_string().into();
                source = Some(config_dir(&self.workspace, &donor)?);
            }
            VersionChange::Rollback {
                snapshot_id,
                mod_id,
            } => {
                snapshot = Some(snapshot_id);
                let saved = self
                    .db
                    .snapshots(id)
                    .await?
                    .into_iter()
                    .find(|s| s.id == snapshot_id)
                    .ok_or_else(|| unavailable(snapshot_id))?
                    .manifest()?
                    .profile;
                if let Some(m) = mod_id {
                    if saved.overhaul.is_some_and(|b| b.mod_id == m) {
                        after.overhaul = saved.overhaul;
                        for key in ["managed", "overrides", "config_slot"] {
                            if let Some(v) = saved.settings.get(key) {
                                after.settings[key] = v.clone();
                            } else {
                                after.settings.as_object_mut().unwrap().remove(key);
                            }
                        }
                    } else {
                        let old = saved
                            .mods
                            .into_iter()
                            .find(|item| item.mod_id == m)
                            .ok_or_else(|| unavailable(m))?;
                        let item = after
                            .mods
                            .iter_mut()
                            .find(|item| item.mod_id == m)
                            .ok_or_else(|| unavailable(m))?;
                        item.version_id = old.version_id;
                        item.options = old.options;
                    }
                } else {
                    // Имя не часть сборки: старое мог занять другой профиль, и откат стал бы невозможен.
                    after = Profile {
                        name: before.name.clone(),
                        ..saved
                    };
                }
            }
        }
        after.validate()?;
        let previous_game = match snapshot {
            Some(s) => Some(self.db.snapshot_game(s).await?),
            None => None,
        };
        let installations = self.db.installations().await?;
        let game = installations
            .iter()
            .find(|g| g.id == after.installation_id)
            .cloned()
            .ok_or_else(|| unavailable(after.installation_id))?;
        if !self
            .db
            .runtimes()
            .await?
            .iter()
            .any(|r| r.id == after.runtime_id)
        {
            return Err(unavailable(after.runtime_id));
        }
        if let Some(engine_id) = after.engine_version_id
            && !self
                .db
                .engine_versions()
                .await?
                .iter()
                .any(|e| e.id == engine_id)
        {
            return Err(unavailable(engine_id));
        }
        let checker = self.process_checker();
        let mut issues = preflight::update_checks(&checker, &game)?;
        if before.installation_id != after.installation_id
            && let Some(prev_game) = installations
                .iter()
                .find(|g| g.id == before.installation_id)
        {
            for issue in preflight::update_checks(&checker, prev_game)? {
                if !issues.iter().any(|old| old.error.code == issue.error.code) {
                    issues.push(issue);
                }
            }
        }
        let mut locked_ids = vec![before.installation_id];
        if after.installation_id != before.installation_id {
            locked_ids.push(after.installation_id);
        }
        if check_lock {
            for inst_id in &locked_ids {
                if session_is_locked(&self.workspace, *inst_id)? {
                    issues.push(session_active(*inst_id).into());
                }
            }
        }
        for s in self.db.unfinished_sessions().await? {
            if locked_ids.contains(&s.installation_id) || s.profile_id == id {
                issues.push(session_unfinished(&s).into());
            }
        }
        let previous = self.entries(&before).await?;
        let proposed = self.entries(&after).await?;
        issues.extend(self.db.analyze_profile(&after).await?);
        for entry in &proposed {
            let dir = self
                .workspace
                .mod_version_dir(entry.mod_id, entry.version_id);
            let files = self.db.mod_files(entry.version_id).await?;
            match blocking(move || verify_files(&dir, &files)).await {
                Ok(report) => {
                    if let Some(issue) = report.issue(entry.mod_id) {
                        issues.push(issue);
                    }
                }
                Err(error) => issues.push(Issue {
                    error,
                    mod_ids: vec![entry.mod_id],
                    files: vec![],
                }),
            }
        }
        if after.overhaul.is_some() {
            issues.extend(
                self.check_base(&before, &after, &game, source.as_deref())
                    .await?,
            );
        }
        let files = self.diff(&before, &after).await?;
        Ok(VersionPlan {
            change,
            previous,
            proposed,
            files,
            previous_game,
            game: GameRevision {
                version: game.version,
                regulation_hash: game.regulation_hash,
            },
            previous_engine: before.engine_version_id,
            engine: after.engine_version_id,
            settings_changed: before.settings != after.settings
                || before.mods.iter().any(|a| {
                    after
                        .mods
                        .iter()
                        .any(|b| a.mod_id == b.mod_id && a.options != b.options)
                }),
            checks: issues.into_iter().map(Check::from).collect(),
            before,
            after,
        })
    }

    pub async fn apply_version_change(&self, plan: &VersionPlan) -> Result<Snapshot> {
        let id = plan.before.id;
        let mut lock_ids = vec![plan.before.installation_id];
        if plan.after.installation_id != plan.before.installation_id {
            lock_ids.push(plan.after.installation_id);
            lock_ids.sort();
        }
        let mut _locks = Vec::with_capacity(lock_ids.len());
        for installation in lock_ids {
            let guard = lock_session(&self.workspace, installation)?
                .ok_or_else(|| session_active(installation))?;
            _locks.push(guard);
        }
        let current = self
            .plan_version_change_inner(id, plan.change, false)
            .await?;
        if let Some(check) = current
            .checks
            .iter()
            .find(|c| c.issue.error.severity == Severity::Blocker)
        {
            return Err(check.issue.error.clone());
        }
        if &current != plan {
            return Err(Error::new(
                "PROFILE_CHANGED",
                "План изменения устарел",
                id,
                "Повторите предпросмотр",
            ));
        }
        if let VersionChange::ManagedBase { source_profile } = plan.change {
            let donor = self.db.profile(source_profile).await?;
            let in_use = config_dir(&self.workspace, &plan.before)?
                == config_dir(&self.workspace, &plan.after)?;
            copy_configs(&self.workspace, &donor, &plan.after, in_use)?;
        }
        self.db
            .commit_version_change(&plan.before, &plan.after, &plan.game)
            .await
    }
}

impl Launcher {
    async fn check_base(
        &self,
        before: &Profile,
        profile: &Profile,
        game: &er_core::GameInstallation,
        source: Option<&std::path::Path>,
    ) -> Result<Vec<Issue>> {
        let base = profile.overhaul.unwrap();
        let mut issues = vec![];
        let Some(manifest) = profile.settings.get("managed") else {
            issues.push(
                Error {
                    severity: Severity::Warning,
                    ..Error::new(
                        "OVERHAUL_RECIPE_MISSING",
                        "Для основы нет проверенного рецепта",
                        base.version_id,
                        "Уточните требования в мастере импорта",
                    )
                }
                .into(),
            );
            return Ok(issues);
        };
        let recipe: Recipe = serde_json::from_value(manifest["recipe"].clone()).map_err(invalid)?;
        let installed = self
            .db
            .mod_versions(base.mod_id)
            .await?
            .into_iter()
            .find(|v| v.id == base.version_id)
            .ok_or_else(|| unavailable(base.version_id))?;
        if installed.manifest["managed_release"]
            != serde_json::to_value(&recipe.release).map_err(invalid)?
        {
            return Err(unavailable(base.version_id));
        }
        let req = &recipe.requirements;
        let runtime = self
            .db
            .runtimes()
            .await?
            .into_iter()
            .find(|r| r.id == profile.runtime_id)
            .ok_or_else(|| unavailable(profile.runtime_id))?;
        let engine = self
            .db
            .engine_versions()
            .await?
            .into_iter()
            .find(|e| Some(e.id) == profile.engine_version_id);
        for (unknown, incompatible, what) in [
            (
                req.game_versions.is_empty() || game.version.is_none(),
                !game
                    .version
                    .as_ref()
                    .is_some_and(|v| req.game_versions.contains(v)),
                "game",
            ),
            (
                req.runtimes.is_empty(),
                !req.runtimes.contains(&runtime.kind),
                "runtime",
            ),
            (
                req.me3_versions.is_empty() || engine.is_none(),
                !engine.is_some_and(|e| req.me3_versions.contains(&e.version)),
                "ME3",
            ),
            (!req.dlc.is_empty(), false, "DLC"),
            (
                !req.game_patches.is_empty() || !req.engine_features.is_empty(),
                false,
                "patch/features",
            ),
        ] {
            if unknown {
                issues.push(
                    Error {
                        severity: Severity::Warning,
                        ..Error::new(
                            "OVERHAUL_REQUIREMENT_UNKNOWN",
                            "Требование рецепта не подтверждено",
                            what,
                            "Проверьте требования до запуска",
                        )
                    }
                    .into(),
                );
            } else if incompatible {
                issues.push(
                    Error::new(
                        "OVERHAUL_UPDATE_BLOCKED",
                        "Среда не соответствует рецепту",
                        what,
                        "Выберите совместимый релиз",
                    )
                    .into(),
                );
            }
        }
        if before.overhaul != profile.overhaul {
            let prev_recipe = before
                .settings
                .get("managed")
                .and_then(|m| serde_json::from_value::<Recipe>(m["recipe"].clone()).ok());
            let save_changed = prev_recipe.as_ref().is_none_or(|prev| {
                prev.save_policy != recipe.save_policy || prev.save_hint != recipe.save_hint
            });
            if save_changed || recipe.save_hint.is_some() {
                issues.push(
                    Error {
                        severity: Severity::Warning,
                        ..Error::new(
                            "SAVE_MIGRATION_NOTICE",
                            "Сохранения при смене версии основы не переносятся автоматически",
                            base.version_id,
                            "Сделайте резервную копию сохранения и проверьте миграцию отдельно",
                        )
                    }
                    .into(),
                );
            }
        }
        let private = config_dir(&self.workspace, profile)?;
        let dir = source.unwrap_or(&private);
        for (path, hash) in config_hashes(profile)? {
            if !private_matches(dir, &path, hash) {
                issues.push(
                    Error::new(
                        "OVERHAUL_CONFIG_DRIFT",
                        "Настройки основы изменились",
                        path,
                        "Проверьте конфигурацию в мастере",
                    )
                    .into(),
                );
            }
        }
        Ok(issues)
    }
}

fn config_hashes(p: &Profile) -> Result<BTreeMap<String, Sha256>> {
    let hashes: BTreeMap<String, Sha256> =
        serde_json::from_value(p.settings["managed"]["config_hashes"].clone()).map_err(invalid)?;
    for key in hashes.keys() {
        er_core::normalized_key(key)?;
    }
    Ok(hashes)
}

/// Новый каталог публикуется до транзакции. После сбоя прежний профиль по-прежнему
/// указывает на прежние файлы. Повторно используем только проверенную готовую копию.
/// Изменённую копию, если она не `in_use`, сохраняем рядом: в ней могут быть правки пользователя.
pub(super) fn copy_configs(
    ws: &Workspace,
    donor: &Profile,
    target: &Profile,
    in_use: bool,
) -> Result<()> {
    let from = config_dir(ws, donor)?;
    let to = config_dir(ws, target)?;
    let hashes = config_hashes(target)?;
    if hashes.is_empty() {
        return Ok(());
    }
    let parent = ws.profile_dir(target.id);
    check_dir_chain(&parent, 1)?;
    match parent.symlink_metadata() {
        Ok(m) if is_safe_dir(&m) => (),
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            fs::create_dir(&parent).map_err(invalid)?
        }
        _ => return Err(unavailable(target.id)),
    }
    let drifted = match to.symlink_metadata() {
        Ok(m) if is_safe_dir(&m) => {
            if hashes
                .iter()
                .all(|(name, hash)| private_matches(&to, name, *hash))
            {
                return Ok(());
            }
            if in_use {
                return Err(unavailable(target.id));
            }
            true
        }
        Ok(_) => return Err(unavailable(target.id)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => false,
        Err(e) => return Err(invalid(e)),
    };
    let stage = parent.join(format!(".config-{}", Uuid::new_v4()));
    fs::create_dir(&stage).map_err(invalid)?;
    let result = (|| {
        for (name, &hash) in &hashes {
            if !private_matches(&from, name, hash) {
                return Err(unavailable(name));
            }
            let path = stage.join(name);
            fs::create_dir_all(path.parent().unwrap()).map_err(invalid)?;
            // Не `fs::copy` с открытием на чтение: Windows не сбрасывает на диск такой дескриптор.
            let data = fs::read(from.join(name)).map_err(invalid)?;
            fs::File::create_new(&path)
                .and_then(|mut f| f.write_all(&data).and_then(|()| f.sync_all()))
                .map_err(invalid)?;
            if !private_matches(&stage, name, hash) {
                return Err(unavailable(name));
            }
        }
        // Имена файлов сохраняем до публикации: иначе обрыв питания оставит неполную копию.
        #[cfg(unix)]
        for name in hashes.keys() {
            let file = stage.join(name);
            for dir in file.ancestors().skip(1).take_while(|d| *d != parent) {
                fs::File::open(dir)
                    .and_then(|dir| dir.sync_all())
                    .map_err(invalid)?;
            }
        }
        if drifted {
            let kept = parent.join(format!("changed-config-{}", Uuid::new_v4()));
            fs::rename(&to, kept).map_err(invalid)?;
        }
        fs::rename(&stage, to).map_err(invalid)?;
        #[cfg(unix)]
        fs::File::open(&parent)
            .and_then(|dir| dir.sync_all())
            .map_err(invalid)?;
        Ok(())
    })();
    if result.is_err() {
        let _ = remove_dir_bounded(&stage, &parent);
    }
    result
}
