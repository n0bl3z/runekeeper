//! Внутренние тесты `SaveManager`: детерминированные сбои на каждом шаге восстановления
//! и проверка автоматического отката к автокопии.
use std::{
    fs,
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicU8, Ordering},
    },
};

use er_core::{
    ELDEN_RING, Error, GameInstallation, InstallationStatus, Profile, ProfileMode, Result, Runtime,
    RuntimeKind, SavePolicy, Sha256, SourceKind,
};
use er_storage::{Locations, SaveOrigin, Storage, Workspace};
use serde_json::json;
use tempfile::TempDir;
use uuid::Uuid;

use crate::saves::{
    AccountRef, ExternalSyncChecker, GameProcessChecker, GameProcessState, SaveAccountCandidate,
    SaveLocation, SaveManager,
    ops::{RestoreStep, lock_account, lock_profile_saves},
    profile_save_name,
};

struct SwitchableGameChecker {
    // 0 = NotRunning, 1 = Running, 2 = Unknown
    state: Arc<AtomicU8>,
}

impl SwitchableGameChecker {
    fn not_running() -> (Self, Arc<AtomicU8>) {
        let state = Arc::new(AtomicU8::new(0));
        (
            Self {
                state: state.clone(),
            },
            state,
        )
    }
}

impl GameProcessChecker for SwitchableGameChecker {
    fn check_game_process(&self, _installation: &GameInstallation) -> Result<GameProcessState> {
        Ok(match self.state.load(Ordering::SeqCst) {
            0 => GameProcessState::NotRunning,
            1 => GameProcessState::Running,
            _ => GameProcessState::Unknown,
        })
    }
}

struct Fixture {
    _dir: TempDir,
    workspace: Workspace,
    db: Storage,
    installation: GameInstallation,
    profile: Profile,
    account: SaveAccountCandidate,
    save_path: std::path::PathBuf,
    bak_path: std::path::PathBuf,
    backup_v1_id: Uuid,
}

async fn prepare_restore_fixture(with_target: bool) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let workspace = Workspace::open(Locations {
        data: root.join("data"),
        config: root.join("config"),
        cache: root.join("cache"),
        library: root.join("data"),
    })
    .unwrap();
    let db = Storage::open(&workspace.db_path()).await.unwrap();

    let prefix = root.join("prefix");
    let account_dir =
        prefix.join("drive_c/users/steamuser/AppData/Roaming/EldenRing/76561198000012345");
    fs::create_dir_all(&account_dir).unwrap();

    let installation = GameInstallation {
        id: Uuid::new_v4(),
        game_id: ELDEN_RING.into(),
        source_kind: SourceKind::Steam,
        exe_path: root.join("Game/eldenring.exe"),
        game_root: root.join("Game"),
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
    let profile = Profile {
        overhaul: None,
        id: Uuid::new_v4(),
        name: "Модовый".into(),
        installation_id: installation.id,
        runtime_id: runtime.id,
        engine_version_id: None,
        mode: ProfileMode::Modded,
        save_policy: SavePolicy::Isolated,
        settings: json!({}),
        mods: vec![],
    };
    db.save_installation(&installation).await.unwrap();
    db.save_runtime(&runtime).await.unwrap();
    db.save_profile(&profile).await.unwrap();

    let save_name = profile_save_name(&profile).unwrap();
    let save_path = account_dir.join(&save_name);
    let bak_path = account_dir.join(format!("{save_name}.bak"));

    // Создаём копию состояния V1 (основной файл + .bak).
    fs::write(&save_path, b"SAVE_V1_CONTENT_PAYLOAD").unwrap();
    fs::write(&bak_path, b"SAVE_V1_BAK_PAYLOAD").unwrap();

    let (checker, _) = SwitchableGameChecker::not_running();
    let mgr = SaveManager::new(&workspace, &db, checker);
    let discovered = mgr.discover(&SaveLocation::Prefix(prefix)).unwrap();
    assert_eq!(discovered.candidates.len(), 1);
    let account = discovered.candidates[0].clone();

    let backup_v1 = mgr
        .backup(&installation, &profile, &account, false, Some("V1"))
        .await
        .unwrap();

    if with_target {
        // Меняем текущее сохранение на V2.
        fs::write(&save_path, b"SAVE_V2_CURRENT_STATE").unwrap();
        fs::write(&bak_path, b"SAVE_V2_CURRENT_BAK").unwrap();
    } else {
        fs::remove_file(&save_path).unwrap();
        fs::remove_file(&bak_path).unwrap();
    }

    Fixture {
        _dir: dir,
        workspace,
        db,
        installation,
        profile,
        account,
        save_path,
        bak_path,
        backup_v1_id: backup_v1.id,
    }
}

fn injected(step: RestoreStep) -> Error {
    Error::new(
        "INJECTED_FAULT",
        "Искусственный сбой шага восстановления",
        format!("{step:?}"),
        "Тестовый сбой",
    )
}

fn assert_no_stage_files(dir: &Path) {
    for entry in fs::read_dir(dir).unwrap() {
        let name = entry.unwrap().file_name().to_string_lossy().into_owned();
        assert!(
            !name.starts_with(".rk-stage-"),
            "остался временный файл подготовки: {name}"
        );
    }
}

#[tokio::test]
async fn restore_fault_at_every_step_preserves_current_save() {
    for fail_step in [
        RestoreStep::PreRestoreBackup,
        RestoreStep::StageReplacement,
        RestoreStep::PreReplaceCheck,
        RestoreStep::AtomicReplace,
        RestoreStep::ReplaceCompanionBak,
        RestoreStep::PostReplaceVerify,
    ] {
        let fx = prepare_restore_fixture(true).await;
        let (checker, _) = SwitchableGameChecker::not_running();
        let mgr = SaveManager::new(&fx.workspace, &fx.db, checker);

        let err = mgr
            .restore_to_profile_with_hook(
                &fx.installation,
                &fx.profile,
                &fx.account,
                fx.backup_v1_id,
                |step| {
                    if step == fail_step {
                        Err(injected(step))
                    } else {
                        Ok(())
                    }
                },
            )
            .await
            .unwrap_err();
        assert_eq!(err.code, "INJECTED_FAULT", "шаг {fail_step:?}");

        // На любом шаге текущее сохранение V2 и его .bak должны остаться целыми (до замены —
        // нетронутыми, после замены — восстановленными автоматическим откатом).
        assert_eq!(
            fs::read(&fx.save_path).unwrap(),
            b"SAVE_V2_CURRENT_STATE",
            "повреждён основной файл при сбое на {fail_step:?}"
        );
        assert_eq!(
            fs::read(&fx.bak_path).unwrap(),
            b"SAVE_V2_CURRENT_BAK",
            "повреждён .bak при сбое на {fail_step:?}"
        );
        assert_no_stage_files(fx.account.save_dir());

        // После шага PreRestoreBackup автокопия V2 уже должна быть в БД и проходить verify().
        let backups = mgr.list_backups(fx.profile.id).await.unwrap();
        if fail_step == RestoreStep::PreRestoreBackup {
            assert_eq!(backups.len(), 1);
        } else {
            assert_eq!(backups.len(), 2, "нет автокопии при сбое на {fail_step:?}");
            let verified = mgr.verify(backups[0].id).await.unwrap();
            assert_eq!(verified.save_hash, Sha256::of(b"SAVE_V2_CURRENT_STATE"));
        }
    }
}

#[tokio::test]
async fn restore_detects_changing_file_between_backup_and_replace() {
    let fx = prepare_restore_fixture(true).await;
    let (checker, _) = SwitchableGameChecker::not_running();
    let mgr = SaveManager::new(&fx.workspace, &fx.db, checker);

    let save_path = fx.save_path.clone();
    let err = mgr
        .restore_to_profile_with_hook(
            &fx.installation,
            &fx.profile,
            &fx.account,
            fx.backup_v1_id,
            move |step| {
                if step == RestoreStep::PreReplaceCheck {
                    // Внешний процесс изменил файл прямо перед заменой.
                    fs::write(&save_path, b"CONCURRENT_NEW_PROGRESS").unwrap();
                }
                Ok(())
            },
        )
        .await
        .unwrap_err();

    assert_eq!(err.code, "SAVE_FILE_CHANGING");
    // Новый прогресс не перезаписан!
    assert_eq!(fs::read(&fx.save_path).unwrap(), b"CONCURRENT_NEW_PROGRESS");
    assert_no_stage_files(fx.account.save_dir());
}

#[tokio::test]
async fn restore_detects_game_started_mid_restore() {
    let fx = prepare_restore_fixture(true).await;
    let (checker, game_state) = SwitchableGameChecker::not_running();
    let mgr = SaveManager::new(&fx.workspace, &fx.db, checker);

    let err = mgr
        .restore_to_profile_with_hook(
            &fx.installation,
            &fx.profile,
            &fx.account,
            fx.backup_v1_id,
            move |step| {
                if step == RestoreStep::PreReplaceCheck {
                    game_state.store(1, Ordering::SeqCst);
                }
                Ok(())
            },
        )
        .await
        .unwrap_err();

    assert_eq!(err.code, "GAME_RUNNING");
    assert_eq!(fs::read(&fx.save_path).unwrap(), b"SAVE_V2_CURRENT_STATE");
    assert_no_stage_files(fx.account.save_dir());
}

#[tokio::test]
async fn restore_detects_sync_conflict_appearing_mid_restore() {
    let fx = prepare_restore_fixture(true).await;
    let (checker, _) = SwitchableGameChecker::not_running();
    let mgr = SaveManager::new(&fx.workspace, &fx.db, checker);

    let conflict_file = fx.account.save_dir().join("ER0000.sync-conflict-now.sl2");
    let err = mgr
        .restore_to_profile_with_hook(
            &fx.installation,
            &fx.profile,
            &fx.account,
            fx.backup_v1_id,
            move |step| {
                if step == RestoreStep::PreReplaceCheck {
                    fs::write(&conflict_file, b"conflict").unwrap();
                }
                Ok(())
            },
        )
        .await
        .unwrap_err();

    assert_eq!(err.code, "EXTERNAL_SYNC_CONFLICT");
    assert_eq!(fs::read(&fx.save_path).unwrap(), b"SAVE_V2_CURRENT_STATE");
    assert_no_stage_files(fx.account.save_dir());
}

#[tokio::test]
async fn restore_rolls_back_on_post_replace_corruption() {
    let fx = prepare_restore_fixture(true).await;
    let (checker, _) = SwitchableGameChecker::not_running();
    let mgr = SaveManager::new(&fx.workspace, &fx.db, checker);

    let save_path = fx.save_path.clone();
    let err = mgr
        .restore_to_profile_with_hook(
            &fx.installation,
            &fx.profile,
            &fx.account,
            fx.backup_v1_id,
            move |step| {
                if step == RestoreStep::PostReplaceVerify {
                    // Имитируем порчу данных сразу после rename до проверки.
                    fs::write(&save_path, b"CORRUPTED_BYTES").unwrap();
                }
                Ok(())
            },
        )
        .await
        .unwrap_err();

    assert_eq!(err.code, "RESTORE_VERIFY_FAILED");
    // Автоматический откат вернул точное состояние V2!
    assert_eq!(fs::read(&fx.save_path).unwrap(), b"SAVE_V2_CURRENT_STATE");
    assert_eq!(fs::read(&fx.bak_path).unwrap(), b"SAVE_V2_CURRENT_BAK");
    assert_no_stage_files(fx.account.save_dir());
}

#[tokio::test]
async fn restore_rolls_back_cleanly_when_target_did_not_exist() {
    let fx = prepare_restore_fixture(false).await;
    let (checker, _) = SwitchableGameChecker::not_running();
    let mgr = SaveManager::new(&fx.workspace, &fx.db, checker);

    let err = mgr
        .restore_to_profile_with_hook(
            &fx.installation,
            &fx.profile,
            &fx.account,
            fx.backup_v1_id,
            |step| {
                if step == RestoreStep::PostReplaceVerify {
                    Err(injected(step))
                } else {
                    Ok(())
                }
            },
        )
        .await
        .unwrap_err();

    assert_eq!(err.code, "INJECTED_FAULT");
    // До восстановления файлов не было — после отката их снова нет.
    assert!(!fx.save_path.exists());
    assert!(!fx.bak_path.exists());
    assert_no_stage_files(fx.account.save_dir());
}

// ---- Независимая проверка B05: каждый тест воспроизводит найденный путь потери данных. ----

struct Always;

impl GameProcessChecker for Always {
    fn check_game_process(&self, _installation: &GameInstallation) -> Result<GameProcessState> {
        Ok(GameProcessState::NotRunning)
    }
}

/// Создаёт файл во время проверки синхронизации, то есть после проверки «цели ещё нет».
struct CreatesDuringCheck(std::path::PathBuf);

impl ExternalSyncChecker for CreatesDuringCheck {
    fn check_sync(&self, _: &Path, _: Option<&Path>, _: &AccountRef) -> Result<()> {
        fs::write(&self.0, b"CREATED_BY_GAME").unwrap();
        Ok(())
    }
}

fn accounts(fx: &Fixture) -> Vec<SaveAccountCandidate> {
    let prefix = fx._dir.path().join("prefix");
    SaveManager::new(&fx.workspace, &fx.db, Always)
        .discover(&SaveLocation::Prefix(prefix))
        .unwrap()
        .candidates
}

fn second_account(fx: &Fixture) -> SaveAccountCandidate {
    let dir = fx.account.save_dir().with_file_name("76561198000099999");
    fs::create_dir_all(&dir).unwrap();
    accounts(fx)
        .into_iter()
        .find(|a| a.save_dir() == dir)
        .unwrap()
}

async fn vanilla_profile(fx: &Fixture, name: &str) -> Profile {
    let profile = Profile::new(
        name,
        fx.installation.id,
        fx.profile.runtime_id,
        ProfileMode::Vanilla,
    );
    fx.db.save_profile(&profile).await.unwrap();
    profile
}

/// Основного файла нет, остался только `.bak`: это единственная копия прогресса.
#[tokio::test]
async fn restore_keeps_a_lone_bak() {
    for fail in [false, true] {
        let fx = prepare_restore_fixture(true).await;
        fs::remove_file(&fx.save_path).unwrap();
        let mgr = SaveManager::new(&fx.workspace, &fx.db, Always);
        let result = mgr
            .restore_to_profile_with_hook(
                &fx.installation,
                &fx.profile,
                &fx.account,
                fx.backup_v1_id,
                |step| match step {
                    RestoreStep::PostReplaceVerify if fail => Err(injected(step)),
                    _ => Ok(()),
                },
            )
            .await;
        assert_eq!(result.is_err(), fail);
        if fail {
            assert!(!fx.save_path.exists());
            assert_eq!(fs::read(&fx.bak_path).unwrap(), b"SAVE_V2_CURRENT_BAK");
        }
        let kept = mgr.list_backups(fx.profile.id).await.unwrap();
        assert!(
            kept.iter()
                .any(|b| b.save_hash == Sha256::of(b"SAVE_V2_CURRENT_BAK")),
            "единственная копия .bak потеряна"
        );
    }
}

/// Сбой после замены основного файла: пользователь видит ошибку, значит файл должен быть прежним.
#[tokio::test]
async fn failure_right_after_replace_rolls_back() {
    let fx = prepare_restore_fixture(true).await;
    let mgr = SaveManager::new(&fx.workspace, &fx.db, Always);
    let err = mgr
        .restore_to_profile_with_hook(
            &fx.installation,
            &fx.profile,
            &fx.account,
            fx.backup_v1_id,
            |step| match step {
                RestoreStep::SyncAfterReplace => Err(injected(step)),
                _ => Ok(()),
            },
        )
        .await
        .unwrap_err();
    assert_eq!(err.code, "INJECTED_FAULT");
    assert_eq!(fs::read(&fx.save_path).unwrap(), b"SAVE_V2_CURRENT_STATE");
    assert_eq!(fs::read(&fx.bak_path).unwrap(), b"SAVE_V2_CURRENT_BAK");
}

/// Два профиля Vanilla пишут в один и тот же ER0000.sl2.
#[tokio::test(flavor = "multi_thread")]
async fn profiles_sharing_a_file_share_the_lock() {
    let fx = prepare_restore_fixture(true).await;
    fs::write(fx.account.save_dir().join("ER0000.sl2"), b"VANILLA").unwrap();
    let (a, b) = (
        vanilla_profile(&fx, "Ваниль 1").await,
        vanilla_profile(&fx, "Ваниль 2").await,
    );
    let mgr = SaveManager::new(&fx.workspace, &fx.db, Always);
    let backup = mgr
        .backup(&fx.installation, &a, &fx.account, false, None)
        .await
        .unwrap();
    let mut other = None;
    mgr.restore_to_profile_with_hook(&fx.installation, &a, &fx.account, backup.id, |step| {
        if step == RestoreStep::AtomicReplace {
            other = Some(tokio::task::block_in_place(|| {
                tokio::runtime::Handle::current().block_on(mgr.restore_to_profile(
                    &fx.installation,
                    &b,
                    &fx.account,
                    backup.id,
                ))
            }));
        }
        Ok(())
    })
    .await
    .unwrap();
    assert_eq!(other.unwrap().unwrap_err().code, "SAVES_BUSY");
}

/// Проверка «игра закрыта» по чужой установке ничего не говорит об игре профиля.
#[tokio::test]
async fn installation_must_belong_to_the_profile() {
    let fx = prepare_restore_fixture(true).await;
    fs::write(fx.account.save_dir().join("ER0000.sl2"), b"VANILLA").unwrap();
    let other = GameInstallation {
        id: Uuid::new_v4(),
        exe_path: fx._dir.path().join("Другая/eldenring.exe"),
        game_root: fx._dir.path().join("Другая"),
        ..fx.installation.clone()
    };
    fx.db.save_installation(&other).await.unwrap();
    let mgr = SaveManager::new(&fx.workspace, &fx.db, Always);
    let restore = mgr
        .restore_to_profile(&other, &fx.profile, &fx.account, fx.backup_v1_id)
        .await
        .unwrap_err();
    let backup = mgr
        .backup(&other, &fx.profile, &fx.account, false, None)
        .await
        .unwrap_err();
    fs::remove_file(&fx.save_path).unwrap();
    fs::remove_file(&fx.bak_path).unwrap();
    let copy = mgr
        .copy_save_to_profile(
            &other,
            &fx.profile,
            &fx.account,
            SaveOrigin::Vanilla,
            "ER0000.sl2",
        )
        .await
        .unwrap_err();
    for err in [restore, backup, copy] {
        assert_eq!(err.code, "INSTALLATION_MISMATCH");
    }
}

/// Сейв привязан к аккаунту: чужая копия подменила бы прогресс нерабочим файлом.
#[tokio::test]
async fn backup_of_another_account_is_refused() {
    let fx = prepare_restore_fixture(true).await;
    let other = second_account(&fx);
    let target = other.save_dir().join(fx.save_path.file_name().unwrap());
    fs::write(&target, b"SECOND_ACCOUNT").unwrap();
    let err = SaveManager::new(&fx.workspace, &fx.db, Always)
        .restore_to_profile(&fx.installation, &fx.profile, &other, fx.backup_v1_id)
        .await
        .unwrap_err();
    assert_eq!(err.code, "ACCOUNT_MISMATCH");
    assert_eq!(fs::read(&target).unwrap(), b"SECOND_ACCOUNT");
}

#[tokio::test]
async fn copy_source_must_be_the_vanilla_file_of_the_chosen_account() {
    let fx = prepare_restore_fixture(false).await;
    let other = second_account(&fx);
    fs::write(other.save_dir().join("ER0000.sl2"), b"SECOND_ACCOUNT").unwrap();
    fs::write(fx.account.save_dir().join("rk-other.sl2"), b"MODDED").unwrap();
    let mgr = SaveManager::new(&fx.workspace, &fx.db, Always);
    for name in ["../76561198000099999/ER0000.sl2", "rk-other.sl2"] {
        let result = mgr
            .copy_save_to_profile(
                &fx.installation,
                &fx.profile,
                &fx.account,
                SaveOrigin::Vanilla,
                name,
            )
            .await;
        assert_eq!(result.unwrap_err().code, "SAVE_SOURCE_INVALID", "{name}");
        assert!(!fx.save_path.exists());
    }
}

#[tokio::test]
async fn copy_never_overwrites_a_target_that_appeared_meanwhile() {
    let fx = prepare_restore_fixture(false).await;
    fs::write(fx.account.save_dir().join("ER0000.sl2"), b"VANILLA").unwrap();
    let checker = CreatesDuringCheck(fx.save_path.clone());
    let err = SaveManager::with_sync_checker(&fx.workspace, &fx.db, Always, checker)
        .copy_save_to_profile(
            &fx.installation,
            &fx.profile,
            &fx.account,
            SaveOrigin::Vanilla,
            "ER0000.sl2",
        )
        .await
        .unwrap_err();
    assert_eq!(err.code, "TARGET_SAVE_EXISTS");
    assert_eq!(fs::read(&fx.save_path).unwrap(), b"CREATED_BY_GAME");
    assert_no_stage_files(fx.account.save_dir());
}

/// Частая игра одним аккаунтом не должна вытеснять копии другого.
#[tokio::test]
async fn retention_counts_each_account_separately() {
    let fx = prepare_restore_fixture(true).await;
    let other = second_account(&fx);
    fs::write(
        other.save_dir().join(fx.save_path.file_name().unwrap()),
        b"SECOND_ACCOUNT",
    )
    .unwrap();
    let mgr = SaveManager::new(&fx.workspace, &fx.db, Always);
    for _ in 0..2 {
        mgr.backup(&fx.installation, &fx.profile, &other, false, None)
            .await
            .unwrap();
    }
    let plan = mgr.plan_retention(fx.profile.id, 1).await.unwrap();
    assert!(plan.keep.iter().any(|b| b.id == fx.backup_v1_id));
    assert_eq!(plan.to_delete.len(), 1);
}

/// Файлы подготовки от аварийно прерванного восстановления не копятся в папке игры.
#[tokio::test]
async fn stale_stage_files_are_removed_by_the_next_operation() {
    let fx = prepare_restore_fixture(true).await;
    let stale = fx.account.save_dir().join(".rk-stage-crashed");
    fs::write(&stale, b"half").unwrap();
    SaveManager::new(&fx.workspace, &fx.db, Always)
        .restore_to_profile(&fx.installation, &fx.profile, &fx.account, fx.backup_v1_id)
        .await
        .unwrap();
    assert!(!stale.exists());
}

/// После удаления профиля копии видны и восстанавливаются в другой профиль.
#[tokio::test]
async fn backups_outlive_their_profile() {
    let fx = prepare_restore_fixture(true).await;
    fx.db.delete_profile(fx.profile.id).await.unwrap();
    let mgr = SaveManager::new(&fx.workspace, &fx.db, Always);
    let left = mgr.orphaned_backups().await.unwrap();
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].profile_name, "Модовый");
    let heir = Profile::new(
        "Наследник",
        fx.installation.id,
        fx.profile.runtime_id,
        ProfileMode::Modded,
    );
    fx.db.save_profile(&heir).await.unwrap();
    let report = mgr
        .restore_to_profile(&fx.installation, &heir, &fx.account, left[0].id)
        .await
        .unwrap();
    assert_eq!(report.warnings[0].code, "CROSS_PROFILE_RESTORE");
    let restored = fx
        .account
        .save_dir()
        .join(profile_save_name(&heir).unwrap());
    assert_eq!(fs::read(restored).unwrap(), b"SAVE_V1_CONTENT_PAYLOAD");
}

/// Процесс, запущенный параллельно, до своего `exec` держит копию дескриптора замка.
#[tokio::test]
async fn inherited_descriptor_does_not_keep_saves_busy() {
    let fx = prepare_restore_fixture(true).await;
    let lock = lock_profile_saves(&fx.workspace, fx.profile.id).unwrap();
    let _inherited = lock.0.try_clone().unwrap();
    drop(lock);
    lock_profile_saves(&fx.workspace, fx.profile.id).unwrap();

    let lock = lock_account(&fx.workspace, &fx.account).unwrap();
    let _inherited = lock.0.try_clone().unwrap();
    drop(lock);
    lock_account(&fx.workspace, &fx.account).unwrap();
}
