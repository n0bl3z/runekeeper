//! Таблица save_backups: CRUD, закрепление, сортировка, связи и нестандартные пути.
use std::path::Path;

use er_core::*;
use er_storage::{SaveBackupRecord, SaveOrigin, Storage};
use serde_json::json;
use tempfile::TempDir;
use uuid::Uuid;

async fn setup() -> (TempDir, Storage, GameInstallation, Profile) {
    let dir = tempfile::tempdir().unwrap();
    let db = Storage::open(&dir.path().join("launcher.sqlite"))
        .await
        .unwrap();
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
    let env = Runtime {
        id: Uuid::new_v4(),
        kind: RuntimeKind::SteamProton,
        runner_path: None,
        runner_version: None,
        prefix_path: None,
        work_dir: None,
        steam_dir: None,
        steam_runtime: None,
        capabilities: Default::default(),
    };
    let profile = Profile {
        overhaul: None,
        id: Uuid::new_v4(),
        name: "Моды".into(),
        installation_id: game.id,
        runtime_id: env.id,
        engine_version_id: None,
        mode: ProfileMode::Modded,
        save_policy: SavePolicy::Isolated,
        settings: json!({}),
        mods: vec![],
    };
    db.save_installation(&game).await.unwrap();
    db.save_runtime(&env).await.unwrap();
    db.save_profile(&profile).await.unwrap();
    (dir, db, game, profile)
}

fn record(root: &Path, profile: &Profile, created_at: i64) -> SaveBackupRecord {
    let id = Uuid::new_v4();
    SaveBackupRecord {
        id,
        profile_id: profile.id,
        profile_name: profile.name.clone(),
        installation_id: profile.installation_id,
        account_ref: "acct-0123456789abcdef".into(),
        save_name: format!("rk-{}.sl2", profile.id.simple()),
        source_kind: SaveOrigin::Modded,
        save_hash: Sha256::of(id.as_bytes()),
        bak_hash: Some(Sha256::of(b"bak")),
        path: root
            .join("Копии 試験")
            .join(id.to_string())
            .join("save.sl2"),
        size: 1_048_576,
        created_at,
        pinned: false,
        label: None,
    }
}

#[tokio::test]
async fn round_trip_ordering_pin_and_profile_removal() {
    let (dir, db, _game, profile) = setup().await;
    let first = record(dir.path(), &profile, 100);
    let second = record(dir.path(), &profile, 100);
    let third = record(dir.path(), &profile, 200);

    db.save_backup(&first).await.unwrap();
    db.save_backup(&second).await.unwrap();
    db.save_backup(&third).await.unwrap();

    // Новые сначала; при равном created_at — более поздняя вставка выше.
    let list = db.save_backups(profile.id).await.unwrap();
    assert_eq!(list, [third.clone(), second.clone(), first.clone()]);
    assert_eq!(db.save_backup_by_id(first.id).await.unwrap(), first);

    let pinned = db
        .set_save_backup_pin(first.id, true, Some("Перед Маленией"))
        .await
        .unwrap();
    assert!(pinned.pinned);
    assert_eq!(pinned.label.as_deref(), Some("Перед Маленией"));
    assert_eq!(db.save_backup_by_id(first.id).await.unwrap(), pinned);

    db.delete_save_backup(second.id).await.unwrap();
    assert_eq!(
        db.save_backup_by_id(second.id).await.unwrap_err().code,
        "NOT_FOUND"
    );
    assert_eq!(
        db.set_save_backup_pin(second.id, true, None)
            .await
            .unwrap_err()
            .code,
        "NOT_FOUND"
    );

    // Закреплённую копию ротация не удаляет, даже если план построен до закрепления.
    assert!(!db.delete_unpinned_save_backup(first.id).await.unwrap());
    assert!(db.orphaned_save_backups().await.unwrap().is_empty());

    // Удаление профиля не стирает сведения о его копиях.
    db.delete_profile(profile.id).await.unwrap();
    let left = db.orphaned_save_backups().await.unwrap();
    assert_eq!(left, [third.clone(), pinned]);
    assert_eq!(db.save_backups(profile.id).await.unwrap(), left);
    assert!(db.delete_unpinned_save_backup(third.id).await.unwrap());
}

#[tokio::test]
async fn validates_fields_and_foreign_keys() {
    let (dir, db, _game, profile) = setup().await;

    let mut bad = record(dir.path(), &profile, 100);
    bad.save_name = "../ER0000.sl2".into();
    assert_eq!(
        db.save_backup(&bad).await.unwrap_err().code,
        "INVALID_VALUE"
    );

    let mut bad = record(dir.path(), &profile, 100);
    bad.path = "relative/save.sl2".into();
    assert_eq!(db.save_backup(&bad).await.unwrap_err().code, "INVALID_PATH");

    let mut orphan = record(dir.path(), &profile, 100);
    orphan.profile_id = Uuid::new_v4();
    assert_eq!(
        db.save_backup(&orphan).await.unwrap_err().code,
        "REFERENCE_VIOLATION"
    );
}
