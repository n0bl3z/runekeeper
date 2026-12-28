//! Записи для тестов. Пути ведут во временную папку.
#![allow(dead_code)] // каждый тестовый файл берёт свою часть
use std::path::Path;

use er_core::*;
use er_storage::Storage;
use serde_json::json;
use tempfile::TempDir;
use uuid::Uuid;

pub async fn storage() -> (TempDir, Storage) {
    let dir = tempfile::tempdir().unwrap();
    let db = Storage::open(&dir.path().join("launcher.sqlite"))
        .await
        .unwrap();
    (dir, db)
}

pub fn installation(root: &Path) -> GameInstallation {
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

pub fn runtime(steam: &Path) -> Runtime {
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

pub fn new_mod() -> Mod {
    Mod {
        classification: Default::default(),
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

pub fn version(mod_id: Uuid, label: &str) -> ModVersion {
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

pub fn file(path: &str) -> ModFile {
    ModFile {
        original_path: format!(r"Обёртка\{path}"),
        managed_path: path.into(),
        content_hash: Sha256::of(path.as_bytes()),
        size: 7,
        role: FileRole::Package,
    }
}

pub fn enabled(version: &ModVersion) -> ProfileMod {
    ProfileMod {
        mod_id: version.mod_id,
        version_id: version.id,
        enabled: true,
        options: json!({}),
    }
}

/// Профиль с сохранёнными установкой и средой.
pub async fn profile(db: &Storage, root: &Path, mods: Vec<ProfileMod>) -> Profile {
    let (game, env) = (installation(root), runtime(root));
    db.save_installation(&game).await.unwrap();
    db.save_runtime(&env).await.unwrap();
    let profile = Profile {
        overhaul: None,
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
