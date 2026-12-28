//! Профиль из БД → вход плана ME3. Игровых файлов нет, всё во временной папке.
use std::fs;

use er_core::*;
use er_launch::{Preparation, prepare_launch};
use er_storage::{Locations, Storage, Workspace};
#[cfg(unix)]
use serde_json::Value;
use serde_json::json;
use tempfile::TempDir;
use uuid::Uuid;

const LINUX_ARCHIVE: &str = "0284fe3e7b223f3f8d7cfbd6011915f3916375e94f417dc266613a10adcfba17";

struct Setup {
    _dir: TempDir,
    workspace: Workspace,
    db: Storage,
    game: GameInstallation,
    runtime: Runtime,
    engine: EngineVersion,
    profile: Profile,
}

impl Setup {
    async fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("Данные");
        let workspace = Workspace::open(Locations {
            data: data.clone(),
            config: dir.path().join("config"),
            cache: dir.path().join("cache"),
            library: data,
        })
        .unwrap();
        let db = Storage::open(&workspace.db_path()).await.unwrap();
        let game = GameInstallation {
            id: Uuid::new_v4(),
            game_id: ELDEN_RING.into(),
            source_kind: SourceKind::Steam,
            exe_path: dir.path().join("Game/eldenring.exe"),
            game_root: dir.path().join("Game"),
            display_name: "Elden Ring".into(),
            version: None,
            exe_hash: None,
            regulation_hash: None,
            steam_library: None,
            steam_app_id: None,
            status: InstallationStatus::Detected,
        };
        let runtime = Runtime {
            id: Uuid::new_v4(),
            kind: RuntimeKind::SteamProton,
            runner_path: None,
            runner_version: None,
            prefix_path: None,
            work_dir: None,
            steam_dir: Some(dir.path().join("Steam")),
            steam_runtime: None,
            capabilities: Default::default(),
        };
        let engine = EngineVersion {
            id: Uuid::new_v4(),
            engine: "me3".into(),
            version: "0.14.0".into(),
            target: "linux-amd64".into(),
            artifact_hash: LINUX_ARCHIVE.parse().unwrap(),
            path: workspace.tools_dir().join("me3 другая папка"),
            status: EngineStatus::Installed,
        };
        db.save_installation(&game).await.unwrap();
        db.save_runtime(&runtime).await.unwrap();
        db.save_engine_version(&engine).await.unwrap();
        let mut profile = Profile::new("Сборка", game.id, runtime.id, ProfileMode::Modded);
        profile.engine_version_id = Some(engine.id);
        db.save_profile(&profile).await.unwrap();
        Self {
            _dir: dir,
            workspace,
            db,
            game,
            runtime,
            engine,
            profile,
        }
    }

    /// Ставит мод: файлы на диске и в индексе. Возвращает ID мода и папку версии.
    async fn install(&mut self, files: &[(&str, FileRole)]) -> (Uuid, std::path::PathBuf) {
        let item = Mod {
            classification: Default::default(),
            id: Uuid::new_v4(),
            name: "Мод".into(),
            author: None,
            provider: Provider::Local,
            provider_game: None,
            provider_mod_id: None,
            source_url: None,
            created_at: now(),
        };
        let version = ModVersion {
            id: Uuid::new_v4(),
            mod_id: item.id,
            version_label: "1.0".into(),
            provider_file_id: None,
            archive_hash: None,
            manifest: json!({}),
            installed_at: now(),
            compatibility: Compatibility::Unknown,
        };
        let dir = self.workspace.mod_version_dir(item.id, version.id);
        let mut index = Vec::new();
        for (path, role) in files {
            let target = dir.join(path);
            fs::create_dir_all(target.parent().unwrap()).unwrap();
            fs::write(target, path).unwrap();
            index.push(ModFile {
                original_path: (*path).into(),
                managed_path: (*path).into(),
                content_hash: Sha256::of(path.as_bytes()),
                size: path.len() as u64,
                role: *role,
            });
        }
        self.db
            .add_mod_version(Some(&item), &version, &index)
            .await
            .unwrap();
        self.profile = self
            .db
            .edit_profile(self.profile.id, |p| p.add_mod(item.id, version.id, true))
            .await
            .unwrap();
        (item.id, dir)
    }

    async fn prepare(&self, profile: &Profile) -> Preparation {
        prepare_launch(&self.db, &self.workspace, profile)
            .await
            .unwrap()
    }

    async fn blockers(&self, profile: &Profile) -> Vec<&'static str> {
        let result = self.prepare(profile).await;
        let blockers: Vec<_> = result
            .issues
            .iter()
            .filter(|i| i.error.severity == Severity::Blocker)
            .map(|i| i.error.code)
            .collect();
        assert_eq!(result.input.is_none(), !blockers.is_empty());
        blockers
    }
}

// Пути плана POSIX: под Windows запуск закрыт ядром, это проверяет тест ниже.
#[cfg(unix)]
#[tokio::test]
async fn snapshot_becomes_an_ordered_plan() {
    use FileRole::*;
    let mut s = Setup::new().await;
    let (a, a_dir) = s
        .install(&[
            ("package/parts/a.dcx", Package),
            ("natives/one.dll", Native),
        ])
        .await;
    let (b, b_dir) = s
        .install(&[
            ("package/chr/b.dcx", Package),
            ("natives/dxgi.dll", Proxy),
            ("natives/two.dll", Native),
            ("natives/two.ini", Config),
        ])
        .await;
    let (off, _) = s.install(&[("package/map/c.dcx", Package)]).await;
    s.db.edit_profile(s.profile.id, |p| {
        p.set_enabled(off, false)?;
        p.set_load_order(&[b, off, a])
    })
    .await
    .unwrap();
    let snapshot = s.db.create_snapshot(s.profile.id).await.unwrap();
    // Правка после снапшота на план не влияет.
    s.db.edit_profile(s.profile.id, |p| p.remove_mod(b))
        .await
        .unwrap();

    let result = s.prepare(&snapshot.manifest().unwrap().profile).await;
    let codes: Vec<_> = result.issues.iter().map(|i| i.error.code).collect();
    assert_eq!(codes, ["PROXY_NOT_LOADED"]);
    let plan = serde_json::to_value(result.input.unwrap().plan().unwrap()).unwrap();
    let program = s.engine.path.join("bin/me3");
    assert_eq!(plan["program"], program.to_str().unwrap());

    let toml = plan["profile_toml"].as_str().unwrap();
    assert!(!toml.contains("dxgi"));
    let me3: Value = toml::from_str(toml).unwrap();
    assert_eq!(
        me3["packages"],
        json!([
            {"id": b.to_string(), "path": b_dir.join("package")},
            {"id": a.to_string(), "path": a_dir.join("package"),
             "load_after": [{"id": b.to_string(), "optional": false}]},
        ])
    );
    assert_eq!(
        me3["natives"],
        json!([
            {"path": b_dir.join("natives/two.dll")},
            {"path": a_dir.join("natives/one.dll"),
             "load_after": [{"id": "two.dll", "optional": false}]},
        ])
    );
}

#[tokio::test]
async fn incomplete_profile_is_saved_and_explained() {
    let mut s = Setup::new().await;
    assert!(s.blockers(&s.profile).await.is_empty());

    s.profile.engine_version_id = None;
    s.db.save_profile(&s.profile).await.unwrap();
    assert_eq!(s.blockers(&s.profile).await, ["ENGINE_NOT_SELECTED"]);

    // Установка пропала с диска, запись осталась.
    s.game.status = InstallationStatus::Missing;
    s.db.save_installation(&s.game).await.unwrap();
    assert_eq!(
        s.blockers(&s.profile).await,
        ["GAME_NOT_FOUND", "ENGINE_NOT_SELECTED"]
    );
    s.game.status = InstallationStatus::Unsupported;
    s.db.save_installation(&s.game).await.unwrap();
    assert_eq!(s.blockers(&s.profile).await[0], "GAME_NOT_USABLE");
    // Записи нет совсем: профиль взят из памяти.
    let detached = Profile {
        installation_id: Uuid::new_v4(),
        ..s.profile.clone()
    };
    assert_eq!(s.blockers(&detached).await[0], "GAME_NOT_FOUND");
}

#[tokio::test]
async fn engine_and_runtime_must_match_the_checked_release() {
    let mut s = Setup::new().await;
    let good = s.engine.clone();
    for (engine, code) in [
        (
            EngineVersion {
                version: "0.15.0".into(),
                ..good.clone()
            },
            "ENGINE_UNSUPPORTED",
        ),
        (
            EngineVersion {
                target: "windows-amd64".into(),
                ..good.clone()
            },
            "ENGINE_UNSUPPORTED",
        ),
        (
            EngineVersion {
                engine: "me3-fork".into(),
                artifact_hash: Sha256::of(b"other"),
                ..good.clone()
            },
            "ENGINE_UNSUPPORTED",
        ),
    ] {
        let engine = EngineVersion {
            id: Uuid::new_v4(),
            ..engine
        };
        s.db.save_engine_version(&engine).await.unwrap();
        s.profile.engine_version_id = Some(engine.id);
        assert_eq!(s.blockers(&s.profile).await, [code]);
    }
    s.profile.engine_version_id = Some(good.id);
    for (status, code) in [
        (EngineStatus::Missing, "ENGINE_MISSING"),
        (EngineStatus::Damaged, "ENGINE_DAMAGED"),
    ] {
        s.engine.status = status;
        s.db.save_engine_version(&s.engine).await.unwrap();
        assert_eq!(s.blockers(&s.profile).await, [code]);
    }
    s.db.save_engine_version(&good).await.unwrap();
    s.runtime.kind = RuntimeKind::WineCustom;
    s.db.save_runtime(&s.runtime).await.unwrap();
    assert_eq!(s.blockers(&s.profile).await, ["RUNTIME_UNSUPPORTED"]);
}

#[tokio::test]
async fn missing_mod_files_and_vanilla_are_refused() {
    let mut s = Setup::new().await;
    let (id, dir) = s
        .install(&[
            ("package/parts/a.dcx", FileRole::Package),
            ("natives/one.dll", FileRole::Native),
        ])
        .await;
    fs::remove_file(dir.join("natives/one.dll")).unwrap();
    assert_eq!(s.blockers(&s.profile).await, ["MOD_FILES_MISSING"]);

    s.profile.set_enabled(id, false).unwrap();
    s.profile.mode = ProfileMode::Vanilla;
    s.profile.save_policy = SavePolicy::Vanilla;
    s.profile.engine_version_id = None;
    assert_eq!(s.blockers(&s.profile).await, ["VANILLA_LAUNCH_UNAVAILABLE"]);
}

#[tokio::test]
async fn snapshot_checks_base_files_and_does_not_allow_an_unverified_save() {
    let mut s = Setup::new().await;
    let (id, dir) = s.install(&[("package/a", FileRole::Package)]).await;
    let stale = s.profile.clone();
    s.db.edit_profile(s.profile.id, |p| p.remove_mod(id))
        .await
        .unwrap();
    s.db.classify_mod(
        id,
        &Classification {
            content_kind: ContentKind::Overhaul,
            provenance: Some(Provenance {
                source: Evidence::User,
                basis: "Выбор основы".into(),
            }),
        },
    )
    .await
    .unwrap();
    assert_eq!(s.blockers(&stale).await, ["OVERHAUL_BASE_CONFLICT"]);
    let release = s.db.mod_versions(id).await.unwrap().pop().unwrap();
    let mut p = Profile::new_overhaul(
        "Новая",
        s.game.id,
        s.runtime.id,
        &release,
        LaunchStrategy::Me3Managed,
    );
    p.engine_version_id = Some(s.engine.id);
    p.settings = json!({"saveVerified":true});
    s.db.save_profile(&p).await.unwrap();
    let snapshot =
        s.db.create_snapshot(p.id)
            .await
            .unwrap()
            .manifest()
            .unwrap();
    assert_eq!(
        s.blockers(&snapshot.profile).await,
        ["OVERHAUL_SAVE_ISOLATION_UNVERIFIED"]
    );
    assert_eq!(
        er_launch::saves::profile_save_name(&p).unwrap_err().code,
        "OVERHAUL_SAVE_ISOLATION_UNVERIFIED"
    );
    fs::remove_dir_all(dir.join("package")).unwrap();
    assert_eq!(
        s.blockers(&snapshot.profile).await,
        ["OVERHAUL_SAVE_ISOLATION_UNVERIFIED", "MOD_FILES_MISSING"]
    );
}

#[tokio::test]
async fn unconfirmed_addon_cannot_launch_as_an_ordinary_mod() {
    let mut s = Setup::new().await;
    let (id, _) = s.install(&[("package/a", FileRole::Package)]).await;
    s.db.classify_mod(
        id,
        &Classification {
            content_kind: ContentKind::OverhaulAddon,
            provenance: Some(Provenance {
                source: Evidence::User,
                basis: "Дополнение".into(),
            }),
        },
    )
    .await
    .unwrap();
    assert_eq!(
        s.blockers(&s.profile).await,
        ["OVERHAUL_ADDON_TEST_REQUIRED"]
    );
    let target = AddonTarget {
        mod_id: Uuid::new_v4(),
        version_ids: vec![],
        conditions: vec![],
        provenance: Provenance {
            source: Evidence::Author,
            basis: "Инструкция".into(),
        },
    };
    s.db.set_addon_target(s.profile.mods[0].version_id, Some(&target))
        .await
        .unwrap();
    assert_eq!(
        s.blockers(&s.profile).await,
        ["OVERHAUL_ADDON_INCOMPATIBLE"]
    );
}

#[tokio::test]
async fn deleting_a_profile_keeps_its_folder_and_mods() {
    let mut s = Setup::new().await;
    let (_, mod_dir) = s
        .install(&[("package/parts/a.dcx", FileRole::Package)])
        .await;
    let save = s.workspace.profile_dir(s.profile.id).join("saves/rk.sl2");
    fs::create_dir_all(save.parent().unwrap()).unwrap();
    fs::write(&save, "сейв").unwrap();
    s.db.delete_profile(s.profile.id).await.unwrap();
    assert_eq!(fs::read_to_string(save).unwrap(), "сейв");
    assert!(mod_dir.join("package/parts/a.dcx").exists());
    assert_eq!(s.db.mods().await.unwrap().len(), 1);
}

#[cfg(windows)]
#[tokio::test]
async fn windows_paths_never_become_a_launch_plan() {
    let mut s = Setup::new().await;
    s.install(&[("package/parts/a.dcx", FileRole::Package)])
        .await;
    let result = s.prepare(&s.profile).await;
    assert!(result.issues.is_empty());
    let error = result.input.unwrap().plan().unwrap_err();
    assert_eq!(error.code, "INVALID_PATH");
}
