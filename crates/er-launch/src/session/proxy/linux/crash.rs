//! Отдельный процесс обрывается без деструкторов до и после каждой операции.
use er_storage::{SessionRecord, SessionStatus};
use std::{
    os::unix::process::ExitStatusExt,
    process::Command,
    sync::atomic::{AtomicUsize, Ordering},
};

use super::*;

#[path = "../../../../../er-storage/tests/common/mod.rs"]
mod fixture;

const OWNER_ID: Uuid = Uuid::from_u128(1);

pub(super) fn checkpoint() {
    static STEP: AtomicUsize = AtomicUsize::new(0);
    if let Ok(wanted) = std::env::var("RK_PROXY_CRASH_AT")
        && STEP.fetch_add(1, Ordering::SeqCst) + 1 == wanted.parse::<usize>().unwrap()
    {
        std::process::abort()
    }
}

#[test]
fn restrictive_recipe_and_root() {
    for name in [
        "",
        "..",
        ".hidden",
        "../a.ini",
        "a/b.toml",
        "C:evil.ini",
        "x.ini:stream",
    ] {
        assert!(!valid_name(name), "{name}");
    }
    let root = tempfile::tempdir().unwrap();
    let real = root.path().join("real");
    let link = root.path().join("link");
    fs::create_dir(&real).unwrap();
    fs::write(real.join("eldenring.exe"), "original").unwrap();
    std::os::unix::fs::symlink(&real, &link).unwrap();
    assert!(super::root(&fixture::installation(&link)).is_err());

    for (key, value) in [
        ("LD_PRELOAD", "x"),
        ("WINEPREFIX", "/tmp"),
        ("WINEDLLOVERRIDES", "other=n,b"),
        ("WINEDLLOVERRIDES", "dxgi=n,b;version=n,b"),
        ("DXVK_LOG_LEVEL", "arbitrary"),
    ] {
        let recipe = Recipe {
            requires_game_root: true,
            files: BTreeMap::from([("dxgi.dll".into(), Sha256::of(b""))]),
            keep_existing: BTreeSet::new(),
            environment: BTreeMap::from([(key.into(), value.into())]),
        };
        assert!(add_env(&mut Environment::new(), &recipe).is_err());
    }
}

#[test]
fn every_journal_transition_survives_abort() {
    // Две папки, копия конфига, три публикации, проверка, три уборки, две папки и закрытие.
    assert_eq!(
        abort_everywhere(false, false),
        4 + 2 + 3 * 4 + 1 + 3 * 4 + 4 + 1
    );
    // Плюс намерение и публикация при возврате убранного конфига.
    assert_eq!(
        abort_everywhere(true, false),
        4 + 2 + 3 * 4 + 1 + 3 * 4 + 2 + 4 + 1
    );
    // Плюс запись каждой из двух изменённых настроек.
    assert_eq!(
        abort_everywhere(false, true),
        4 + 2 + 3 * 4 + 1 + 3 * 4 + 2 + 4 + 1
    );
}

fn abort_everywhere(config_removed: bool, settings: bool) -> usize {
    let mut steps = 0;
    for n in 1..=64 {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path();
        let status = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "session::proxy::linux::crash::helper",
                "--ignored",
            ])
            .current_dir(path)
            .env("RK_PROXY_CRASH_AT", n.to_string())
            .env("RK_PROXY_TEST_ROOT", path)
            .env("RK_PROXY_REMOVE", config_removed.to_string())
            .env("RK_PROXY_SETTINGS", settings.to_string())
            .stdout(std::process::Stdio::null())
            .status()
            .unwrap();
        if status.success() {
            break;
        }
        assert_eq!(status.signal(), Some(6), "шаг {n}");
        steps += 1;
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(async {
                let db = Storage::open(&path.join("db")).await.unwrap();
                let game = db.installations().await.unwrap().remove(0);
                let id = db.unfinished_sessions().await.unwrap()[0].id;
                assert!(db.proxy_journal(id).await.unwrap().is_some());
                for _ in 0..2 {
                    restore(&db, id, &game).await.unwrap()
                }
                assert!(db.proxy_journal(id).await.unwrap().is_none());
                assert_eq!(fs::read_dir(&game.game_root).unwrap().count(), 2);
                for name in ["keep.ini", "eldenring.exe"] {
                    assert_eq!(fs::read_to_string(game.game_root.join(name)).unwrap(), name);
                }
                if path.join("changed").exists() {
                    // Сессия закрыта, значит, изменённые настройки уже в хранилище.
                    let profile = db.profiles().await.unwrap()[0].id;
                    assert_eq!(db.proxy_settings(profile).await.unwrap().len(), 2, "{n}");
                    let rows = db.proxy_settings(profile).await.unwrap();
                    for name in ["new.ini", "fx/sub/a.fx"] {
                        let base = rows.iter().find(|s| s.name == name).unwrap().base;
                        let saved = db
                            .proxy_settings_contents(profile, OWNER_ID, name, base)
                            .await;
                        assert_eq!(saved.unwrap().unwrap(), b"tuned", "{n}");
                    }
                }
                db.close().await;
            });
    }
    steps
}

#[tokio::test]
#[ignore = "дочерний процесс прерывания журнала"]
async fn helper() {
    let Some(path) = std::env::var_os("RK_PROXY_TEST_ROOT").map(PathBuf::from) else {
        return;
    };
    let (db, id, game, plan) = setup(&path).await;
    deploy(&db, id, &game, &plan).await.unwrap();
    if std::env::var("RK_PROXY_REMOVE").is_ok_and(|v| v == "true") {
        fs::remove_file(game.game_root.join("keep.ini")).unwrap();
    }
    if std::env::var("RK_PROXY_SETTINGS").is_ok_and(|v| v == "true") {
        // Один файл переписан на месте, другой заменён новым, как при сохранении через rename.
        fs::write(game.game_root.join("new.ini"), "tuned").unwrap();
        fs::write(path.join("tuned"), "tuned").unwrap();
        fs::rename(path.join("tuned"), game.game_root.join("fx/sub/a.fx")).unwrap();
        fs::write(path.join("changed"), "").unwrap();
    }
    restore(&db, id, &game).await.unwrap();
}

/// Имя заняли между проверкой и публикацией: чужой файл остаётся, наш не появляется.
#[test]
fn publish_never_replaces_a_file() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("dxgi.dll");
    fs::write(&path, "foreign").unwrap();
    let inode = path.metadata().unwrap().ino();
    let dir = open(folder.path(), OFlags::RDONLY | OFlags::DIRECTORY).unwrap();
    let mut tmp = unnamed(&dir).unwrap();
    tmp.write_all(b"ours").unwrap();
    let error = publish(&dir, &tmp, "dxgi.dll").unwrap_err();
    assert_eq!(error.code, "PROXY_OCCUPIED");
    assert_eq!(fs::read(&path).unwrap(), b"foreign");
    assert_eq!(path.metadata().unwrap().ino(), inode);
}

/// Изменённый конфиг не трогаем. Когда его убрали, возвращаем оригинал из копии.
#[tokio::test]
async fn changed_config_is_kept_then_original_returns() {
    let folder = tempfile::tempdir().unwrap();
    let (db, id, game, plan) = setup(folder.path()).await;
    deploy(&db, id, &game, &plan).await.unwrap();
    let config = game.game_root.join("keep.ini");
    fs::write(&config, "external").unwrap();
    for _ in 0..2 {
        let err = restore(&db, id, &game).await.unwrap_err();
        assert_eq!(err.code, "PROXY_CHANGED");
        assert_eq!(fs::read_to_string(&config).unwrap(), "external");
    }
    fs::rename(&config, folder.path().join("saved.ini")).unwrap();
    restore(&db, id, &game).await.unwrap();
    assert_eq!(fs::read_to_string(&config).unwrap(), "keep.ini");
    assert_eq!(fs::read_dir(&game.game_root).unwrap().count(), 2);
    assert!(db.proxy_journal(id).await.unwrap().is_none());
}

async fn setup(path: &Path) -> (Storage, Uuid, GameInstallation, ProxyPlan) {
    let db = Storage::open(&path.join("db")).await.unwrap();
    let root = path.join("Game");
    fs::create_dir(&root).unwrap();
    for name in ["keep.ini", "eldenring.exe"] {
        fs::write(root.join(name), name).unwrap();
    }
    let profile = fixture::profile(&db, &root, vec![]).await;
    let game = db.installations().await.unwrap().remove(0);
    let id = Uuid::new_v4();
    db.add_session(&SessionRecord {
        id,
        profile_id: profile.id,
        installation_id: game.id,
        status: SessionStatus::Preparing,
        started_at: er_core::now(),
        snapshot_id: None,
        account_ref: None,
        launched_at: None,
        ended_at: None,
        error_code: None,
        exit_code: None,
        launcher: None,
        game: None,
        backup_before: None,
        backup_after: None,
        runtime_id: None,
        closing: None,
    })
    .await
    .unwrap();
    let files = ["keep.ini", "fx/sub/a.fx", "new.ini", "dxgi.dll"]
        .into_iter()
        .map(|name| {
            let source = path.join(name.replace('/', "-"));
            fs::write(&source, name).unwrap();
            Placement {
                source,
                name: name.into(),
                size: name.len() as u64,
                sha256: Sha256::of(name.as_bytes()),
                keep_existing: name == "keep.ini",
                owner: OWNER_ID,
                base: None,
            }
        })
        .collect();
    let plan = ProxyPlan {
        root,
        files,
        confirmation: Sha256::of(b"test"),
    };
    (db, id, game, plan)
}

/// Точек обрыва у `helper` вместе с возвратом конфига.
const STEPS: usize = 38;

/// C04-REVIEW, пункт 2: восстановление само обрывается на каждом шаге, затем ещё раз.
#[test]
fn aborted_recovery_is_aborted_again() {
    let run = |name: &str, at: usize, path: &Path, removed: bool| {
        Command::new(std::env::current_exe().unwrap())
            .args(["--exact", name, "--ignored"])
            .current_dir(path)
            .env("RK_PROXY_CRASH_AT", at.to_string())
            .env("RK_PROXY_TEST_ROOT", path)
            .env("RK_PROXY_REMOVE", removed.to_string())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .unwrap()
            .success()
    };
    // Пары не зависят друг от друга, поэтому идут в четыре потока.
    let next = AtomicUsize::new(0);
    let crashes = AtomicUsize::new(0);
    let work = || {
        loop {
            let n = next.fetch_add(1, Ordering::SeqCst);
            // Больше точек, чем у автора на момент проверки: добавились вложенные папки.
            if n >= 2 * STEPS {
                break;
            }
            let (removed, first) = (n >= STEPS, n % STEPS + 1);
            for second in 1..=40 {
                let folder = tempfile::tempdir().unwrap();
                let path = folder.path();
                if run("session::proxy::linux::crash::helper", first, path, removed) {
                    break;
                }
                let restore_helper = "session::proxy::linux::crash::restore_helper";
                let last = run(restore_helper, second, path, removed);
                crashes.fetch_add(usize::from(!last), Ordering::SeqCst);
                assert!(run(restore_helper, 99, path, removed), "{first}+{second}");
                let game = path.join("Game");
                assert_eq!(fs::read_dir(&game).unwrap().count(), 2, "{first}+{second}");
                for name in ["keep.ini", "eldenring.exe"] {
                    assert_eq!(fs::read_to_string(game.join(name)).unwrap(), name);
                }
                if last {
                    break;
                }
            }
        }
    };
    std::thread::scope(|s| {
        for _ in 0..4 {
            s.spawn(work);
        }
    });
    let crashes = crashes.into_inner();
    assert!(crashes > 100, "{crashes}");
    println!("двойных обрывов: {crashes}");
}

#[tokio::test]
#[ignore = "дочерний процесс повторного восстановления"]
async fn restore_helper() {
    let Some(path) = std::env::var_os("RK_PROXY_TEST_ROOT").map(PathBuf::from) else {
        return;
    };
    let db = Storage::open(&path.join("db")).await.unwrap();
    let game = db.installations().await.unwrap().remove(0);
    if let Some(open) = db.unfinished_sessions().await.unwrap().first() {
        restore(&db, open.id, &game).await.unwrap();
        assert!(db.proxy_journal(open.id).await.unwrap().is_none());
    }
}

/// C04-REVIEW, пункт 8: чужие правила сохраняются, спорные останавливают запуск.
#[test]
fn user_wine_rules_are_never_replaced() {
    let merge = |old| super::super::merge("WINEDLLOVERRIDES", Some(old), "dxgi=n,b").ok();
    for (old, new) in [
        ("", Some("dxgi=n,b")),
        ("d3d11=b;", Some("d3d11=b;dxgi=n,b")),
        (" DXGI.dll = n,b ", Some(" DXGI.dll = n,b ")),
        ("dxgi=b", None),
        ("dxgi=n,b;*dxgi=b", None),
        ("*=b", None),
        ("dxgi=", None),
        ("dxgi", None),
        // R10: то же правило в полной записи Wine принимается без изменений.
        ("dxgi=native,builtin", Some("dxgi=native,builtin")),
        ("dxgi=Native , Builtin", Some("dxgi=Native , Builtin")),
        ("dxgi=builtin,native", None),
    ] {
        assert_eq!(merge(old).as_deref(), new, "{old:?}");
    }
    // Ошибка в среде человека не выдаётся за ошибку рецепта.
    let error = super::super::merge("WINEDLLOVERRIDES", Some("dxgi"), "dxgi=n,b");
    assert_eq!(error.unwrap_err().code, "PROXY_ENV_CONFLICT");
}
