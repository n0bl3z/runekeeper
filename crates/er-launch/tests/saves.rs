//! Интеграционные тесты `SaveManager` (B05, часть 1) только на временных фикстурах.
use std::{
    fs::{self, OpenOptions},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

use er_core::{
    ELDEN_RING, GameInstallation, InstallationStatus, Profile, ProfileMode, Result, Runtime,
    RuntimeKind, SavePolicy, Sha256, SourceKind,
};
use er_launch::saves::{
    DEFAULT_RETENTION_LIMIT, FsSyncChecker, GameProcessChecker, GameProcessState, IsolationState,
    SaveLocation, SaveManager, VANILLA_SAVE_NAME, companion_bak_name, profile_save_name,
};
use er_storage::{Locations, SaveOrigin, Storage, Workspace};
use serde_json::json;
use tempfile::TempDir;
use uuid::Uuid;

struct ConstGameChecker(GameProcessState);

impl GameProcessChecker for ConstGameChecker {
    fn check_game_process(&self, _installation: &GameInstallation) -> Result<GameProcessState> {
        Ok(self.0)
    }
}

struct Env {
    dir: TempDir,
    workspace: Workspace,
    db: Storage,
    installation: GameInstallation,
    runtime: Runtime,
    prefix: PathBuf,
}

async fn setup_unicode_env() -> Env {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let data = root.join("Данные Runekeeper テスト");
    let workspace = Workspace::open(Locations {
        data: data.clone(),
        config: root.join("Конфиг 1"),
        cache: root.join("Кэш 1"),
        library: data,
    })
    .unwrap();
    let db = Storage::open(&workspace.db_path()).await.unwrap();

    let game_root = root.join("Игры Steam/ELDEN RING 試験/Game");
    let prefix = root.join("Префикс Игры/compatdata/custom_slot/pfx");
    fs::create_dir_all(&game_root).unwrap();
    fs::create_dir_all(prefix.join("drive_c/users/Игрок Один/AppData/Roaming/EldenRing")).unwrap();

    let installation = GameInstallation {
        id: Uuid::new_v4(),
        game_id: ELDEN_RING.into(),
        source_kind: SourceKind::Steam,
        exe_path: game_root.join("eldenring.exe"),
        game_root,
        display_name: "Elden Ring".into(),
        version: Some("1.16.1".into()),
        exe_hash: None,
        regulation_hash: None,
        steam_library: None,
        steam_app_id: Some(1_245_620),
        status: InstallationStatus::Detected,
    };
    let runtime = Runtime {
        id: Uuid::new_v4(),
        kind: RuntimeKind::SteamProton,
        runner_path: None,
        runner_version: None,
        prefix_path: Some(prefix.clone()),
        work_dir: None,
        steam_dir: None,
        steam_runtime: None,
        capabilities: Default::default(),
    };
    db.save_installation(&installation).await.unwrap();
    db.save_runtime(&runtime).await.unwrap();

    Env {
        dir,
        workspace,
        db,
        installation,
        runtime,
        prefix,
    }
}

async fn make_profile(db: &Storage, env: &Env, name: &str, mode: ProfileMode) -> Profile {
    let save_policy = if mode == ProfileMode::Vanilla {
        SavePolicy::Vanilla
    } else {
        SavePolicy::Isolated
    };
    let profile = Profile {
        overhaul: None,
        id: Uuid::new_v4(),
        name: name.into(),
        installation_id: env.installation.id,
        runtime_id: env.runtime.id,
        engine_version_id: None,
        mode,
        save_policy,
        settings: json!({}),
        mods: vec![],
    };
    db.save_profile(&profile).await.unwrap();
    profile
}

fn er_root(prefix: &Path) -> PathBuf {
    prefix.join("drive_c/users/Игрок Один/AppData/Roaming/EldenRing")
}

#[tokio::test]
async fn discovers_candidates_in_prefix_and_windows_appdata_without_appid() {
    let env = setup_unicode_env().await;
    let mgr = SaveManager::new(
        &env.workspace,
        &env.db,
        ConstGameChecker(GameProcessState::NotRunning),
    );

    // AppID не служит идентификатором папки сохранений: без явного prefix_path поиск отказывает.
    let mut no_prefix = env.runtime.clone();
    no_prefix.prefix_path = None;
    assert_eq!(
        SaveLocation::from_runtime(&no_prefix, None)
            .unwrap_err()
            .code,
        "PREFIX_REQUIRED"
    );

    // Два аккаунта и файл GraphicsConfig.xml в EldenRing/.
    let root = er_root(&env.prefix);
    fs::write(root.join("GraphicsConfig.xml"), b"<config/>").unwrap();
    let acc1 = root.join("76561198000000001");
    let acc2 = root.join("alt_offline_slot");
    fs::create_dir_all(&acc1).unwrap();
    fs::create_dir_all(&acc2).unwrap();
    fs::write(acc1.join("ER0000.sl2"), b"account1-vanilla").unwrap();
    fs::write(acc1.join("ER0000.sl2.bak"), b"account1-bak").unwrap();
    fs::write(acc2.join("ER0000.co2"), b"account2-coop").unwrap();

    // Находим оба кандидата через SaveLocation::from_runtime (Linux prefix).
    let location = SaveLocation::from_runtime(&env.runtime, None).unwrap();
    let report = mgr.discover(&location).unwrap();
    assert_eq!(report.candidates.len(), 2);
    assert!(
        report
            .candidates
            .iter()
            .any(|c| c.has_vanilla_save && !c.has_coop_save)
    );
    assert!(
        report
            .candidates
            .iter()
            .any(|c| !c.has_vanilla_save && c.has_coop_save)
    );
    // У первого аккаунта обнаружен .bak.
    let c1 = report
        .candidates
        .iter()
        .find(|c| c.has_vanilla_save)
        .unwrap();
    assert_eq!(c1.files.len(), 1);
    assert_eq!(c1.files[0].name, "ER0000.sl2");
    assert!(c1.files[0].has_bak);
    assert_eq!(c1.files[0].bak_size, Some(12));

    // Выбор аккаунта всегда явный: резервная копия берёт файл строго из выбранного кандидата.
    let vanilla = make_profile(&env.db, &env, "Ваниль", ProfileMode::Vanilla).await;
    let c2 = report.candidates.iter().find(|c| c.has_coop_save).unwrap();
    assert_eq!(
        mgr.backup(&env.installation, &vanilla, c2, false, None)
            .await
            .unwrap_err()
            .code,
        "SAVE_NOT_FOUND"
    );
    let b1 = mgr
        .backup(&env.installation, &vanilla, c1, false, None)
        .await
        .unwrap();
    assert_eq!(b1.save_hash, Sha256::of(b"account1-vanilla"));
    assert_eq!(b1.bak_hash, Some(Sha256::of(b"account1-bak")));

    // Проверка Windows-раскладки (%APPDATA%\EldenRing) с пробелами и Unicode.
    let win_appdata = env
        .dir
        .path()
        .join("Пользователь Windows 試験/AppData/Roaming");
    let win_acc = win_appdata.join("EldenRing/76561198000000099");
    fs::create_dir_all(&win_acc).unwrap();
    fs::write(win_acc.join("ER0000.sl2"), b"windows-save").unwrap();

    let win_rt = Runtime {
        id: Uuid::new_v4(),
        kind: RuntimeKind::WindowsNative,
        runner_path: None,
        runner_version: None,
        prefix_path: None,
        work_dir: None,
        steam_dir: None,
        steam_runtime: None,
        capabilities: Default::default(),
    };
    assert_eq!(
        SaveLocation::from_runtime(&win_rt, None).unwrap_err().code,
        "APPDATA_REQUIRED"
    );
    let win_loc = SaveLocation::from_runtime(&win_rt, Some(&win_appdata)).unwrap();
    let win_report = mgr.discover(&win_loc).unwrap();
    assert_eq!(win_report.candidates.len(), 1);
    assert!(win_report.candidates[0].has_vanilla_save);
}

#[tokio::test]
async fn backup_verify_pin_retention_plan_and_restore_round_trip() {
    let env = setup_unicode_env().await;
    let mgr = SaveManager::new(
        &env.workspace,
        &env.db,
        ConstGameChecker(GameProcessState::NotRunning),
    );
    let profile = make_profile(&env.db, &env, "Сборка 1", ProfileMode::Modded).await;

    let acc_dir = er_root(&env.prefix).join("76561198111111111");
    fs::create_dir_all(&acc_dir).unwrap();
    let save_name = profile_save_name(&profile).unwrap();
    let save_path = acc_dir.join(&save_name);
    let bak_path = acc_dir.join(companion_bak_name(&save_name));
    fs::write(&save_path, b"modded-v1").unwrap();
    fs::write(&bak_path, b"modded-v1-bak").unwrap();

    let account = mgr
        .discover(&SaveLocation::Prefix(env.prefix.clone()))
        .unwrap()
        .candidates
        .pop()
        .unwrap();

    // Создаём 5 копий разных версий; одну старую закрепляем.
    let mut ids = Vec::new();
    for i in 1..=5 {
        let payload = format!("modded-v{i}-содержимое");
        let bak_payload = format!("modded-v{i}-bak");
        fs::write(&save_path, payload.as_bytes()).unwrap();
        fs::write(&bak_path, bak_payload.as_bytes()).unwrap();
        let summary = mgr
            .backup(&env.installation, &profile, &account, false, None)
            .await
            .unwrap();
        assert_eq!(summary.size, payload.len() as u64);
        assert_eq!(summary.save_hash, Sha256::of(payload.as_bytes()));
        assert_eq!(summary.bak_hash, Some(Sha256::of(bak_payload.as_bytes())));
        let verified = mgr.verify(summary.id).await.unwrap();
        assert_eq!(verified.bak_verified, Some(true));
        ids.push(summary.id);
    }
    assert_eq!(DEFAULT_RETENTION_LIMIT, 10);

    // Закрепляем самую старую копию (v1) с меткой.
    let pinned = mgr
        .set_pin(ids[0], true, Some("Перед боссом"))
        .await
        .unwrap();
    assert!(pinned.pinned);
    assert_eq!(pinned.label.as_deref(), Some("Перед боссом"));

    // План удаления с лимитом 2 незакреплённых:
    // keep = v5, v4 (2 свежих незакреплённых) + v1 (закреплена); to_delete = v3, v2.
    let plan = mgr.plan_retention(profile.id, 2).await.unwrap();
    assert_eq!(plan.keep.len(), 3);
    assert_eq!(plan.to_delete.len(), 2);
    assert!(plan.keep.iter().any(|b| b.id == ids[0]));
    assert!(plan.to_delete.iter().any(|b| b.id == ids[1]));
    assert!(plan.to_delete.iter().any(|b| b.id == ids[2]));
    assert!(plan.reclaimable_bytes > 0);
    // До применения плана ничего не удалено!
    assert_eq!(mgr.list_backups(profile.id).await.unwrap().len(), 5);

    // Если пользователь успел закрепить v3 до применения плана — apply_retention её не удалит.
    mgr.set_pin(ids[2], true, Some("Оставить")).await.unwrap();
    let outcome = mgr.apply_retention(&plan).await.unwrap();
    assert_eq!(outcome.deleted_ids, [ids[1]]);
    assert_eq!(outcome.skipped_pinned_ids, [ids[2]]);
    assert_eq!(mgr.list_backups(profile.id).await.unwrap().len(), 4);
    // Файл удалённой копии v2 исчез с диска.
    assert!(
        !env.workspace
            .profile_dir(profile.id)
            .join("backups")
            .join(ids[1].to_string())
            .exists()
    );

    // Восстанавливаем v1 поверх текущего v5: сначала создаётся автокопия v5, затем замена на v1.
    let restored = mgr
        .restore_to_profile(&env.installation, &profile, &account, ids[0])
        .await
        .unwrap();
    assert_eq!(
        fs::read(&save_path).unwrap(),
        "modded-v1-содержимое".as_bytes()
    );
    assert_eq!(fs::read(&bak_path).unwrap(), b"modded-v1-bak");
    assert_eq!(
        restored.verified_hash,
        Sha256::of("modded-v1-содержимое".as_bytes())
    );
    assert_eq!(
        restored.verified_bak_hash,
        Some(Sha256::of(b"modded-v1-bak"))
    );

    // Автокопия содержит v5 и проходит проверку целостности.
    let pre = restored
        .pre_restore_backup
        .expect("должна быть автокопия v5");
    assert_eq!(pre.save_hash, Sha256::of("modded-v5-содержимое".as_bytes()));
    mgr.verify(pre.id).await.unwrap();

    // Восстанавливаем обратно v5 из автокопии.
    mgr.restore_to_profile(&env.installation, &profile, &account, pre.id)
        .await
        .unwrap();
    assert_eq!(
        fs::read(&save_path).unwrap(),
        "modded-v5-содержимое".as_bytes()
    );
}

#[tokio::test]
async fn rejects_hash_mismatch_running_game_and_external_sync() {
    let env = setup_unicode_env().await;
    let profile = make_profile(&env.db, &env, "Моды", ProfileMode::Modded).await;

    let acc_dir = er_root(&env.prefix).join("76561198222222222");
    fs::create_dir_all(&acc_dir).unwrap();
    let save_name = profile_save_name(&profile).unwrap();
    let save_path = acc_dir.join(&save_name);
    fs::write(&save_path, b"original-save").unwrap();

    let ok_mgr = SaveManager::new(
        &env.workspace,
        &env.db,
        ConstGameChecker(GameProcessState::NotRunning),
    );
    let account = ok_mgr
        .discover(&SaveLocation::Prefix(env.prefix.clone()))
        .unwrap()
        .candidates
        .pop()
        .unwrap();

    let backup = ok_mgr
        .backup(&env.installation, &profile, &account, false, None)
        .await
        .unwrap();

    // 1. Работающая игра блокирует backup и restore.
    let running_mgr = SaveManager::new(
        &env.workspace,
        &env.db,
        ConstGameChecker(GameProcessState::Running),
    );
    assert_eq!(
        running_mgr
            .backup(&env.installation, &profile, &account, false, None)
            .await
            .unwrap_err()
            .code,
        "GAME_RUNNING"
    );
    assert_eq!(
        running_mgr
            .restore_to_profile(&env.installation, &profile, &account, backup.id)
            .await
            .unwrap_err()
            .code,
        "GAME_RUNNING"
    );

    // Неизвестное состояние процесса тоже блокирует.
    let unknown_mgr = SaveManager::new(
        &env.workspace,
        &env.db,
        ConstGameChecker(GameProcessState::Unknown),
    );
    assert_eq!(
        unknown_mgr
            .restore_to_profile(&env.installation, &profile, &account, backup.id)
            .await
            .unwrap_err()
            .code,
        "GAME_STATE_UNKNOWN"
    );

    // 2. Внешняя синхронизация: конфликтный файл, временный файл, remotecache.vdf, блокировка файла.
    let conflict = acc_dir.join("ER0000.sync-conflict-20261228.sl2");
    fs::write(&conflict, b"cloud").unwrap();
    assert_eq!(
        ok_mgr
            .restore_to_profile(&env.installation, &profile, &account, backup.id)
            .await
            .unwrap_err()
            .code,
        "EXTERNAL_SYNC_CONFLICT"
    );
    fs::remove_file(&conflict).unwrap();

    let tmp_sync = acc_dir.join(".syncthing.ER0000.sl2.tmp");
    fs::write(&tmp_sync, b"syncing").unwrap();
    assert_eq!(
        ok_mgr
            .backup(&env.installation, &profile, &account, false, None)
            .await
            .unwrap_err()
            .code,
        "EXTERNAL_SYNC_CONFLICT"
    );
    fs::remove_file(&tmp_sync).unwrap();

    // Steam Cloud remotecache.vdf с syncstate=4 (конфликт) блокирует, а syncstate=1 разрешает.
    let remote_vdf = env.dir.path().join("remotecache.vdf");
    fs::write(
        &remote_vdf,
        "\"1245620\"\n{\n\t\"ER0000.sl2\"\n\t{\n\t\t\"syncstate\"\t\t\"4\"\n\t}\n}\n",
    )
    .unwrap();
    let cloud_mgr = SaveManager::with_sync_checker(
        &env.workspace,
        &env.db,
        ConstGameChecker(GameProcessState::NotRunning),
        FsSyncChecker::with_remotecache_files(vec![remote_vdf.clone()]),
    );
    assert_eq!(
        cloud_mgr
            .restore_to_profile(&env.installation, &profile, &account, backup.id)
            .await
            .unwrap_err()
            .code,
        "EXTERNAL_SYNC_CONFLICT"
    );
    fs::write(
        &remote_vdf,
        "\"1245620\"\n{\n\t\"ER0000.sl2\"\n\t{\n\t\t\"syncstate\"\t\t\"1\"\n\t}\n}\n",
    )
    .unwrap();
    cloud_mgr
        .restore_to_profile(&env.installation, &profile, &account, backup.id)
        .await
        .unwrap();

    // Эксклюзивная блокировка целевого файла другим процессом.
    let locked = OpenOptions::new()
        .read(true)
        .write(true)
        .open(&save_path)
        .unwrap();
    locked.try_lock().unwrap();
    assert_eq!(
        ok_mgr
            .restore_to_profile(&env.installation, &profile, &account, backup.id)
            .await
            .unwrap_err()
            .code,
        "EXTERNAL_SYNC_CONFLICT"
    );
    locked.unlock().unwrap();
    drop(locked);

    // 3. Несовпадение хеша резервной копии: портим файл копии на диске.
    fs::write(&save_path, b"untouched-current").unwrap();
    let backup_record = env.db.save_backup_by_id(backup.id).await.unwrap();
    fs::write(&backup_record.path, b"CORRUPTED-BYT").unwrap();
    assert_eq!(
        ok_mgr.verify(backup.id).await.unwrap_err().code,
        "BACKUP_HASH_MISMATCH"
    );
    assert_eq!(
        ok_mgr
            .restore_to_profile(&env.installation, &profile, &account, backup.id)
            .await
            .unwrap_err()
            .code,
        "BACKUP_HASH_MISMATCH"
    );
    // Текущий файл не тронут и лишних автокопий не создано.
    assert_eq!(fs::read(&save_path).unwrap(), b"untouched-current");
}

#[tokio::test]
async fn profile_isolation_and_blocks_modded_and_coop_to_vanilla() {
    let env = setup_unicode_env().await;
    let mgr = SaveManager::new(
        &env.workspace,
        &env.db,
        ConstGameChecker(GameProcessState::NotRunning),
    );

    let vanilla = make_profile(&env.db, &env, "Vanilla", ProfileMode::Vanilla).await;
    let modded_a = make_profile(&env.db, &env, "Моды A", ProfileMode::Modded).await;
    let modded_b = make_profile(&env.db, &env, "Моды B", ProfileMode::Modded).await;
    let coop = make_profile(&env.db, &env, "Co-op", ProfileMode::SeamlessCoop).await;

    // У каждого профиля своё имя файла сохранения.
    assert_eq!(profile_save_name(&vanilla).unwrap(), VANILLA_SAVE_NAME);
    assert_ne!(
        profile_save_name(&modded_a).unwrap(),
        profile_save_name(&modded_b).unwrap()
    );
    assert!(profile_save_name(&coop).unwrap().ends_with(".co2"));

    let acc_dir = er_root(&env.prefix).join("76561198333333333");
    fs::create_dir_all(&acc_dir).unwrap();
    let account = mgr
        .discover(&SaveLocation::Prefix(env.prefix.clone()))
        .unwrap()
        .candidates
        .pop()
        .unwrap();

    // Пустой аккаунт -> IsolatedFresh.
    let iso_fresh = mgr.profile_isolation(&modded_a, &account).unwrap();
    assert_eq!(iso_fresh.state, IsolationState::IsolatedFresh);

    // Появляется ванильный сейв -> NeedsFirstCopy с предупреждением.
    fs::write(acc_dir.join(VANILLA_SAVE_NAME), b"clean-vanilla-save").unwrap();
    let iso_copy = mgr.profile_isolation(&modded_a, &account).unwrap();
    assert_eq!(iso_copy.state, IsolationState::NeedsFirstCopy);
    assert!(
        iso_copy
            .warnings
            .iter()
            .any(|w| w.code == "FIRST_COPY_FROM_VANILLA")
    );

    // Явное копирование ванильного сейва в модовый профиль создаёт отдельный rk-*.sl2,
    // не трогая ER0000.sl2.
    let copied = mgr
        .copy_save_to_profile(
            &env.installation,
            &modded_a,
            &account,
            SaveOrigin::Vanilla,
            VANILLA_SAVE_NAME,
        )
        .await
        .unwrap();
    assert!(
        copied
            .warnings
            .iter()
            .any(|w| w.code == "VANILLA_COPIED_TO_MODDED")
    );
    assert_eq!(
        fs::read(acc_dir.join(VANILLA_SAVE_NAME)).unwrap(),
        b"clean-vanilla-save"
    );
    assert_eq!(
        mgr.profile_isolation(&modded_a, &account).unwrap().state,
        IsolationState::IsolatedReady
    );

    // Делаем резервные копии модового и co-op сохранений.
    let modded_path = acc_dir.join(profile_save_name(&modded_a).unwrap());
    fs::write(&modded_path, b"modded-progress").unwrap();
    let modded_backup = mgr
        .backup(&env.installation, &modded_a, &account, false, None)
        .await
        .unwrap();

    let coop_path = acc_dir.join(profile_save_name(&coop).unwrap());
    fs::write(&coop_path, b"coop-progress").unwrap();
    let coop_backup = mgr
        .backup(&env.installation, &coop, &account, false, None)
        .await
        .unwrap();

    // Перенос modded-сейва в Vanilla ЗАПРЕЩЁН.
    let err = mgr
        .restore_to_profile(&env.installation, &vanilla, &account, modded_backup.id)
        .await
        .unwrap_err();
    assert_eq!(err.code, "MODDED_TO_VANILLA_FORBIDDEN");
    assert_eq!(
        fs::read(acc_dir.join(VANILLA_SAVE_NAME)).unwrap(),
        b"clean-vanilla-save"
    );

    // Перенос .co2 (Seamless Co-op) в Vanilla ЗАПРЕЩЁН.
    let err = mgr
        .restore_to_profile(&env.installation, &vanilla, &account, coop_backup.id)
        .await
        .unwrap_err();
    assert_eq!(err.code, "MODDED_TO_VANILLA_FORBIDDEN");

    // Перенос .co2 в обычный модовый профиль (.sl2) тоже ЗАПРЕЩЁН.
    let err = mgr
        .restore_to_profile(&env.installation, &modded_b, &account, coop_backup.id)
        .await
        .unwrap_err();
    assert_eq!(err.code, "SAVE_FORMAT_INCOMPATIBLE");

    // Прямое копирование modded -> Vanilla тоже ЗАПРЕЩЕНО.
    let err = mgr
        .copy_save_to_profile(
            &env.installation,
            &vanilla,
            &account,
            SaveOrigin::Modded,
            &profile_save_name(&modded_a).unwrap(),
        )
        .await
        .unwrap_err();
    assert_eq!(err.code, "MODDED_TO_VANILLA_FORBIDDEN");
}

/// Простой подписчик tracing для проверки, что идентификаторы аккаунтов не попадают в логи.
struct LogCollector(Arc<Mutex<Vec<String>>>);

impl tracing::Subscriber for LogCollector {
    fn enabled(&self, _metadata: &tracing::Metadata<'_>) -> bool {
        true
    }
    fn new_span(&self, _span: &tracing::span::Attributes<'_>) -> tracing::span::Id {
        tracing::span::Id::from_u64(1)
    }
    fn record(&self, _span: &tracing::span::Id, _values: &tracing::span::Record<'_>) {}
    fn record_follows_from(&self, _span: &tracing::span::Id, _follows: &tracing::span::Id) {}
    fn event(&self, event: &tracing::Event<'_>) {
        struct Visitor(String);
        impl tracing::field::Visit for Visitor {
            fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn std::fmt::Debug) {
                self.0.push_str(&format!(" {}={:?}", field.name(), value));
            }
        }
        let mut v = Visitor(event.metadata().target().to_owned());
        event.record(&mut v);
        self.0.lock().unwrap().push(v.0);
    }
    fn enter(&self, _span: &tracing::span::Id) {}
    fn exit(&self, _span: &tracing::span::Id) {}
}

#[tokio::test]
async fn account_identifiers_never_leak_to_logs_errors_reports_or_db() {
    let secret_account_id = "76561198987654321";
    let env = setup_unicode_env().await;
    let vanilla = make_profile(&env.db, &env, "Vanilla", ProfileMode::Vanilla).await;
    let modded = make_profile(&env.db, &env, "Моды", ProfileMode::Modded).await;

    let acc_dir = er_root(&env.prefix).join(secret_account_id);
    fs::create_dir_all(&acc_dir).unwrap();
    let save_name = profile_save_name(&modded).unwrap();
    fs::write(acc_dir.join(&save_name), b"payload").unwrap();

    let logs = Arc::new(Mutex::new(Vec::<String>::new()));
    let subscriber = LogCollector(logs.clone());
    let _guard = tracing::subscriber::set_default(subscriber);

    let mgr = SaveManager::new(
        &env.workspace,
        &env.db,
        ConstGameChecker(GameProcessState::NotRunning),
    );
    let discovery = mgr
        .discover(&SaveLocation::Prefix(env.prefix.clone()))
        .unwrap();
    let account = discovery.candidates[0].clone();

    let isolation = mgr.profile_isolation(&modded, &account).unwrap();
    let backup = mgr
        .backup(&env.installation, &modded, &account, true, Some("Метка"))
        .await
        .unwrap();
    let verify = mgr.verify(backup.id).await.unwrap();
    let plan = mgr.plan_retention(modded.id, 0).await.unwrap();
    let outcome = mgr.apply_retention(&plan).await.unwrap();
    let restore = mgr
        .restore_to_profile(&env.installation, &modded, &account, backup.id)
        .await
        .unwrap();

    // Провоцируем ошибки и проверяем их тоже.
    let err_vanilla = mgr
        .restore_to_profile(&env.installation, &vanilla, &account, backup.id)
        .await
        .unwrap_err();
    let err_missing = mgr
        .backup(&env.installation, &vanilla, &account, false, None)
        .await
        .unwrap_err();
    fs::write(acc_dir.join("ER0000.sync-conflict.sl2"), b"x").unwrap();
    let err_sync = mgr
        .restore_to_profile(&env.installation, &modded, &account, backup.id)
        .await
        .unwrap_err();
    fs::remove_file(acc_dir.join("ER0000.sync-conflict.sl2")).unwrap();

    let db_record = env.db.save_backup_by_id(backup.id).await.unwrap();
    let all_outputs = [
        serde_json::to_string(&discovery).unwrap(),
        format!("{discovery:?}"),
        format!("{account:?}"),
        serde_json::to_string(&isolation).unwrap(),
        serde_json::to_string(&backup).unwrap(),
        serde_json::to_string(&verify).unwrap(),
        serde_json::to_string(&plan).unwrap(),
        serde_json::to_string(&outcome).unwrap(),
        serde_json::to_string(&restore).unwrap(),
        serde_json::to_string(&err_vanilla).unwrap(),
        format!("{err_vanilla}"),
        serde_json::to_string(&err_missing).unwrap(),
        format!("{err_missing}"),
        serde_json::to_string(&err_sync).unwrap(),
        format!("{err_sync}"),
        db_record.account_ref.clone(),
        db_record.path.display().to_string(),
        logs.lock().unwrap().join("\n"),
    ];

    for (idx, text) in all_outputs.iter().enumerate() {
        assert!(
            !text.contains(secret_account_id),
            "утечка идентификатора аккаунта в выходе #{idx}: {text}"
        );
    }
    assert!(!logs.lock().unwrap().is_empty(), "логи должны записываться");
}

#[cfg(unix)]
#[tokio::test]
async fn rejects_symlinks_and_handles_read_only_save_dir() {
    use std::os::unix::fs::{PermissionsExt, symlink};

    let env = setup_unicode_env().await;
    let mgr = SaveManager::new(
        &env.workspace,
        &env.db,
        ConstGameChecker(GameProcessState::NotRunning),
    );
    let profile = make_profile(&env.db, &env, "Моды", ProfileMode::Modded).await;

    let root = er_root(&env.prefix);
    let real_acc = root.join("76561198444444444");
    fs::create_dir_all(&real_acc).unwrap();
    symlink(&real_acc, root.join("linked_acc")).unwrap();

    // Символическая ссылка вместо папки аккаунта пропускается с предупреждением.
    let disc = mgr
        .discover(&SaveLocation::Prefix(env.prefix.clone()))
        .unwrap();
    assert_eq!(disc.candidates.len(), 1);
    assert!(
        disc.warnings
            .iter()
            .any(|w| w.code == "SAVE_SYMLINK_SKIPPED")
    );
    let account = disc.candidates[0].clone();

    // Символическая ссылка вместо файла сохранения отклоняется.
    let save_name = profile_save_name(&profile).unwrap();
    let target = env.dir.path().join("outside.sl2");
    fs::write(&target, b"outside").unwrap();
    symlink(&target, real_acc.join(&save_name)).unwrap();
    assert_eq!(
        mgr.backup(&env.installation, &profile, &account, false, None)
            .await
            .unwrap_err()
            .code,
        "SAVE_SYMLINK_UNSUPPORTED"
    );
    fs::remove_file(real_acc.join(&save_name)).unwrap();

    // Восстановление в папку только для чтения безопасно завершается отказом.
    fs::write(real_acc.join(&save_name), b"good-save").unwrap();
    let backup = mgr
        .backup(&env.installation, &profile, &account, false, None)
        .await
        .unwrap();
    fs::set_permissions(&real_acc, fs::Permissions::from_mode(0o500)).unwrap();
    let res = mgr
        .restore_to_profile(&env.installation, &profile, &account, backup.id)
        .await;
    fs::set_permissions(&real_acc, fs::Permissions::from_mode(0o700)).unwrap();
    assert_eq!(res.unwrap_err().code, "SAVE_ACCESS_DENIED");
    assert_eq!(fs::read(real_acc.join(&save_name)).unwrap(), b"good-save");
}

#[tokio::test]
async fn handles_bak_corruption_stale_bak_cleanup_vanilla_restore_and_multi_user_prefix() {
    let env = setup_unicode_env().await;
    let mgr = SaveManager::new(
        &env.workspace,
        &env.db,
        ConstGameChecker(GameProcessState::NotRunning),
    );

    // Несколько пользователей Windows в одном prefix (не хардкодим steamuser).
    let acc_user1 = er_root(&env.prefix).join("76561198555555551");
    let acc_user2 = env
        .prefix
        .join("drive_c/users/steamuser/AppData/Roaming/EldenRing/76561198555555551");
    fs::create_dir_all(&acc_user1).unwrap();
    fs::create_dir_all(&acc_user2).unwrap();
    fs::write(acc_user1.join(VANILLA_SAVE_NAME), b"user1-vanilla").unwrap();
    fs::write(
        acc_user1.join(companion_bak_name(VANILLA_SAVE_NAME)),
        b"user1-bak",
    )
    .unwrap();
    fs::write(acc_user2.join(VANILLA_SAVE_NAME), b"user2-vanilla").unwrap();

    let disc = mgr
        .discover(&SaveLocation::Prefix(env.prefix.clone()))
        .unwrap();
    assert_eq!(disc.candidates.len(), 2);
    assert_ne!(
        disc.candidates[0].account_ref,
        disc.candidates[1].account_ref
    );

    let acc1 = disc
        .candidates
        .iter()
        .find(|c| c.files.iter().any(|f| f.has_bak))
        .unwrap()
        .clone();

    let vanilla = make_profile(&env.db, &env, "Vanilla", ProfileMode::Vanilla).await;
    let modded = make_profile(&env.db, &env, "Моды", ProfileMode::Modded).await;

    // 1. Порча сопутствующего .bak в резервной копии ловится и при verify, и при restore.
    let vanilla_with_bak = mgr
        .backup(&env.installation, &vanilla, &acc1, false, None)
        .await
        .unwrap();
    let rec = env.db.save_backup_by_id(vanilla_with_bak.id).await.unwrap();
    let mut bak_backup_path = rec.path.as_os_str().to_os_string();
    bak_backup_path.push(".bak");
    fs::write(PathBuf::from(bak_backup_path), b"corrupted-bak").unwrap();
    assert_eq!(
        mgr.verify(vanilla_with_bak.id).await.unwrap_err().code,
        "BACKUP_HASH_MISMATCH"
    );
    assert_eq!(
        mgr.restore_to_profile(&env.installation, &vanilla, &acc1, vanilla_with_bak.id)
            .await
            .unwrap_err()
            .code,
        "BACKUP_HASH_MISMATCH"
    );

    // 2. Копия без .bak при восстановлении поверх цели с устаревшим .bak удаляет старый .bak.
    fs::remove_file(acc_user1.join(companion_bak_name(VANILLA_SAVE_NAME))).unwrap();
    let vanilla_no_bak = mgr
        .backup(&env.installation, &vanilla, &acc1, false, None)
        .await
        .unwrap();
    fs::write(acc_user1.join(VANILLA_SAVE_NAME), b"newer-vanilla").unwrap();
    fs::write(
        acc_user1.join(companion_bak_name(VANILLA_SAVE_NAME)),
        b"stale-bak",
    )
    .unwrap();
    let restored_v = mgr
        .restore_to_profile(&env.installation, &vanilla, &acc1, vanilla_no_bak.id)
        .await
        .unwrap();
    assert!(restored_v.warnings.is_empty());
    assert_eq!(
        fs::read(acc_user1.join(VANILLA_SAVE_NAME)).unwrap(),
        b"user1-vanilla"
    );
    assert!(
        !acc_user1
            .join(companion_bak_name(VANILLA_SAVE_NAME))
            .exists()
    );

    // 3. Восстановление чистой ванильной копии в модовый профиль пишет в rk-<id>.sl2
    // с предупреждением и не трогает ER0000.sl2.
    let restored_m = mgr
        .restore_to_profile(&env.installation, &modded, &acc1, vanilla_no_bak.id)
        .await
        .unwrap();
    assert!(
        restored_m
            .warnings
            .iter()
            .any(|w| w.code == "VANILLA_COPIED_TO_MODDED")
    );
    assert_eq!(
        fs::read(acc_user1.join(profile_save_name(&modded).unwrap())).unwrap(),
        b"user1-vanilla"
    );
    assert_eq!(
        fs::read(acc_user1.join(VANILLA_SAVE_NAME)).unwrap(),
        b"user1-vanilla"
    );
}
