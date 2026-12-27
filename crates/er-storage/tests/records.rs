//! Записи, связи, уникальность и откат транзакций. Только временные папки.
use std::path::{Path, PathBuf};

use er_core::*;
use er_storage::Storage;
use serde_json::json;
use tempfile::TempDir;
use uuid::Uuid;

async fn storage() -> (TempDir, Storage) {
    let dir = tempfile::tempdir().unwrap();
    let db = Storage::open(&dir.path().join("launcher.sqlite"))
        .await
        .unwrap();
    (dir, db)
}

fn installation(root: &Path) -> GameInstallation {
    GameInstallation {
        id: Uuid::new_v4(),
        game_id: ELDEN_RING.into(),
        source_kind: SourceKind::Steam,
        exe_path: root.join("eldenring.exe"),
        game_root: root.into(),
        display_name: "Elden Ring".into(),
        version: Some("1.16.1".into()),
        exe_hash: Some(Sha256::of(b"exe")),
        regulation_hash: None,
        steam_library: Some(root.into()),
        steam_app_id: Some(1_245_620),
        status: InstallationStatus::Detected,
    }
}

fn runtime(steam: &Path) -> Runtime {
    Runtime {
        id: Uuid::new_v4(),
        kind: RuntimeKind::SteamProton,
        runner_path: None,
        runner_version: None,
        prefix_path: None,
        work_dir: None,
        steam_dir: Some(steam.into()),
        steam_runtime: Some("sniper".into()),
        capabilities: ["b".to_owned(), "a".to_owned()].into(),
    }
}

fn new_mod() -> Mod {
    Mod {
        id: Uuid::new_v4(),
        name: "Свет и тень".into(),
        author: None,
        provider: Provider::Local,
        provider_game: None,
        provider_mod_id: None,
        source_url: None,
        created_at: now(),
    }
}

fn version(mod_id: Uuid, label: &str) -> ModVersion {
    ModVersion {
        id: Uuid::new_v4(),
        mod_id,
        version_label: label.into(),
        provider_file_id: None,
        archive_hash: Some(Sha256::of(b"archive")),
        manifest: json!({"schema_version": 1}),
        installed_at: now(),
        compatibility: Compatibility::Unknown,
    }
}

fn file(path: &str) -> ModFile {
    ModFile {
        original_path: format!(r"Обёртка\{path}"),
        managed_path: path.into(),
        content_hash: Sha256::of(path.as_bytes()),
        size: 7,
        role: FileRole::Package,
    }
}

fn enabled(version: &ModVersion) -> ProfileMod {
    ProfileMod {
        mod_id: version.mod_id,
        version_id: version.id,
        enabled: true,
        options: json!({}),
    }
}

/// Профиль с сохранёнными установкой и средой.
async fn profile(db: &Storage, root: &Path, mods: Vec<ProfileMod>) -> Profile {
    let (game, env) = (installation(root), runtime(root));
    db.save_installation(&game).await.unwrap();
    db.save_runtime(&env).await.unwrap();
    let profile = Profile {
        id: Uuid::new_v4(),
        name: "Основной".into(),
        installation_id: game.id,
        runtime_id: env.id,
        engine_version_id: None,
        mode: ProfileMode::Modded,
        save_policy: SavePolicy::Isolated,
        settings: json!({"boot_boost": false}),
        mods,
    };
    db.save_profile(&profile).await.unwrap();
    profile
}

fn odd_path(root: &Path) -> PathBuf {
    #[cfg(unix)]
    let name = std::os::unix::ffi::OsStringExt::from_vec(b"\xff\xfe game".to_vec());
    #[cfg(windows)]
    let name = std::os::windows::ffi::OsStringExt::from_wide(&[0xD800, 0x20, 0x67]);
    let name: std::ffi::OsString = name;
    root.join("Игры 試験").join(name)
}

#[tokio::test]
async fn paths_survive_without_loss() {
    let (dir, db) = storage().await;
    let root = odd_path(dir.path());
    assert!(root.to_str().is_none());
    let mut game = installation(&root);
    let env = runtime(&root);
    db.save_installation(&game).await.unwrap();
    db.save_runtime(&env).await.unwrap();
    assert_eq!(
        db.installations().await.unwrap(),
        std::slice::from_ref(&game)
    );
    assert_eq!(db.runtimes().await.unwrap(), [env]);

    game.status = InstallationStatus::Missing;
    db.save_installation(&game).await.unwrap();
    assert_eq!(db.installations().await.unwrap(), [game]);
}

#[tokio::test]
async fn uniqueness() {
    let (dir, db) = storage().await;
    let code = |result: Result<()>| result.unwrap_err().code;

    db.save_installation(&installation(dir.path()))
        .await
        .unwrap();
    let same_exe = installation(dir.path());
    assert_eq!(
        code(db.save_installation(&same_exe).await),
        "ALREADY_EXISTS"
    );

    // runner_path и prefix_path равны NULL.
    db.save_runtime(&runtime(dir.path())).await.unwrap();
    let same_env = runtime(dir.path());
    assert_eq!(code(db.save_runtime(&same_env).await), "ALREADY_EXISTS");

    let item = new_mod();
    let first = version(item.id, "1.0");
    db.add_mod_version(Some(&item), &first, &[]).await.unwrap();
    let same_label = version(item.id, "1.0");
    assert_eq!(
        code(db.add_mod_version(None, &same_label, &[]).await),
        "ALREADY_EXISTS"
    );

    let remote = || Mod {
        provider: Provider::Nexus,
        provider_mod_id: Some("42".into()),
        ..new_mod()
    };
    let (a, b) = (remote(), remote());
    db.add_mod_version(Some(&a), &version(a.id, "1"), &[])
        .await
        .unwrap();
    assert_eq!(
        code(db.add_mod_version(Some(&b), &version(b.id, "1"), &[]).await),
        "ALREADY_EXISTS"
    );
}

#[tokio::test]
async fn foreign_keys_protect_used_records() {
    let (dir, db) = storage().await;
    let (item, other) = (new_mod(), new_mod());
    let v1 = version(item.id, "1.0");
    let alien = version(other.id, "1.0");
    db.add_mod_version(Some(&item), &v1, &[file("a")])
        .await
        .unwrap();
    db.add_mod_version(Some(&other), &alien, &[]).await.unwrap();
    let mut p = profile(&db, dir.path(), vec![enabled(&v1)]).await;
    let refused = |result: Result<()>| {
        assert_eq!(result.unwrap_err().code, "REFERENCE_VIOLATION");
    };

    refused(db.delete_installation(p.installation_id).await);
    refused(db.delete_runtime(p.runtime_id).await);
    refused(db.delete_mod_version(v1.id).await);
    refused(db.delete_mod(item.id).await);
    let orphan = version(Uuid::new_v4(), "1.0");
    refused(db.add_mod_version(None, &orphan, &[]).await);

    let missing = Profile {
        id: Uuid::new_v4(),
        runtime_id: Uuid::new_v4(),
        ..p.clone()
    };
    refused(db.save_profile(&missing).await);
    // Версия существует, но принадлежит другому моду.
    let mixed = Profile {
        id: Uuid::new_v4(),
        mods: vec![ProfileMod {
            version_id: alien.id,
            ..enabled(&v1)
        }],
        ..p.clone()
    };
    refused(db.save_profile(&mixed).await);

    // После снапшота версию держит он, даже если профиль её больше не использует.
    let saved = p.clone();
    let snapshot = db.create_snapshot(p.id).await.unwrap();
    p.mods.clear();
    db.save_profile(&p).await.unwrap();
    refused(db.delete_mod_version(v1.id).await);
    let stored = db.snapshots(p.id).await.unwrap();
    assert_eq!(stored, [snapshot]);
    assert_eq!(stored[0].manifest().unwrap().profile, saved);

    db.delete_profile(p.id).await.unwrap();
    assert!(db.snapshots(p.id).await.unwrap().is_empty());
    db.delete_mod_version(v1.id).await.unwrap();
    assert!(db.mod_files(v1.id).await.unwrap().is_empty());
    db.delete_mod(item.id).await.unwrap();
    assert_eq!(db.delete_mod(item.id).await.unwrap_err().code, "NOT_FOUND");
}

#[tokio::test]
async fn failed_write_rolls_back_completely() {
    let (dir, db) = storage().await;
    let item = new_mod();
    let v1 = version(item.id, "1.0");
    db.add_mod_version(Some(&item), &v1, &[]).await.unwrap();

    // Мод уже вставлен, затем версия нарушает уникальность id.
    let second = new_mod();
    let clash = ModVersion {
        id: v1.id,
        ..version(second.id, "1.0")
    };
    let error = db
        .add_mod_version(Some(&second), &clash, &[])
        .await
        .unwrap_err();
    assert_eq!(error.code, "ALREADY_EXISTS");
    assert_eq!(db.mods().await.unwrap(), [item]);

    // Имя уже обновлено и моды удалены, затем нарушается внешний ключ.
    let good = profile(&db, dir.path(), vec![enabled(&v1)]).await;
    let mut bad = good.clone();
    bad.name = "Новое имя".into();
    bad.mods.push(ProfileMod {
        mod_id: Uuid::new_v4(),
        ..enabled(&v1)
    });
    let error = db.save_profile(&bad).await.unwrap_err();
    assert_eq!(error.code, "REFERENCE_VIOLATION");
    assert_eq!(db.profile(good.id).await.unwrap(), good);
}

#[tokio::test]
async fn library_and_profile_order_round_trip() {
    let (dir, db) = storage().await;
    let (a, b) = (new_mod(), new_mod());
    let (a1, a2) = (version(a.id, "1.0"), version(a.id, "2.0"));
    let b1 = version(b.id, "1.0");
    // Больше одной пачки вставки.
    let mut files: Vec<_> = (0..2500)
        .map(|n| file(&format!("package/Parts/Файл{n:04}")))
        .collect();
    files[2499].size = 5_000_000_000;
    db.add_mod_version(Some(&a), &a1, &files).await.unwrap();
    db.add_mod_version(None, &a2, &[]).await.unwrap();
    db.add_mod_version(Some(&b), &b1, &[]).await.unwrap();
    assert_eq!(db.mod_files(a1.id).await.unwrap(), files);
    assert_eq!(db.mod_versions(a.id).await.unwrap().len(), 2);
    let hash = a1.archive_hash.unwrap();
    assert_eq!(db.versions_by_archive(hash).await.unwrap().len(), 3);

    let collision = [file("A"), file("a")];
    let error = db
        .add_mod_version(None, &version(a.id, "3.0"), &collision)
        .await
        .unwrap_err();
    assert_eq!(error.code, "MOD_FILE_COLLISION");

    // Разные версии одного мода в двух профилях, затем перестановка и выключение.
    let mut p = profile(&db, dir.path(), vec![enabled(&a1), enabled(&b1)]).await;
    let other = Profile {
        id: Uuid::new_v4(),
        name: "Второй".into(),
        mods: vec![enabled(&a2)],
        ..p.clone()
    };
    db.save_profile(&other).await.unwrap();
    p.mods.reverse();
    p.mods[0].enabled = false;
    db.save_profile(&p).await.unwrap();
    assert_eq!(db.profiles().await.unwrap(), [other, p]);
}

#[tokio::test(flavor = "multi_thread")]
async fn parallel_writers_wait_for_each_other() {
    let (dir, db) = storage().await;
    let p = profile(&db, dir.path(), vec![]).await;
    let tasks: Vec<_> = (0..20)
        .map(|_| {
            let (db, id) = (db.clone(), p.id);
            tokio::spawn(async move { db.create_snapshot(id).await })
        })
        .collect();
    for task in tasks {
        task.await.unwrap().unwrap();
    }
    assert_eq!(db.snapshots(p.id).await.unwrap().len(), 20);
}
