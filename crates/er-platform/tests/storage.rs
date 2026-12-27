//! Сохранение: без дублей, с отметкой пропавших и без потери выбора пользователя.
mod common;

use std::fs;

use common::*;
use er_core::{InstallationStatus as Status, SourceKind};
use er_platform::{Sources, add_manual, refresh};
use er_storage::Storage;

async fn storage(fx: &Fixture) -> Storage {
    Storage::open(&fx.root.join("launcher.sqlite"))
        .await
        .unwrap()
}

fn sources(fx: &Fixture) -> Sources {
    Sources {
        steam_dirs: vec![fx.steam()],
        ..Sources::default()
    }
}

#[tokio::test]
async fn repeated_search_updates_the_same_record() {
    let fx = Fixture::new();
    steam(&fx.steam(), &[&fx.steam()]);
    let root = game(&fx.steam());
    let db = storage(&fx).await;
    refresh(&db, sources(&fx)).await.unwrap();
    let mut saved = db.installations().await.unwrap().remove(0);
    assert_eq!(saved.status, Status::Detected);

    saved.display_name = "Моя игра".into();
    saved.status = Status::Configured;
    db.save_installation(&saved).await.unwrap();
    write(root.join("regulation.bin"), "новый патч");
    refresh(&db, sources(&fx)).await.unwrap();
    let all = db.installations().await.unwrap();
    assert_eq!(all.len(), 1);
    assert_ne!(all[0].regulation_hash, saved.regulation_hash);
    saved.regulation_hash = all[0].regulation_hash;
    assert_eq!(all[0], saved);

    // Игра пропала вместе с диском, затем вернулась.
    let away = fx.root.join("away");
    fs::rename(fx.steam(), &away).unwrap();
    let found = refresh(&db, sources(&fx)).await.unwrap();
    assert_eq!(found.installations[0].issues[0].code, "GAME_NOT_FOUND");
    let all = db.installations().await.unwrap();
    assert_eq!((all.len(), all[0].status), (1, Status::Missing));
    assert_eq!(all[0].exe_hash, saved.exe_hash);
    fs::rename(&away, fx.steam()).unwrap();
    refresh(&db, sources(&fx)).await.unwrap();
    let all = db.installations().await.unwrap();
    assert_eq!((all.len(), all[0].status), (1, Status::Detected));
    assert_eq!(all[0].id, saved.id);

    // Повреждённая запись Steam не значит, что игры нет.
    write(fx.steam().join("steamapps/appmanifest_1245620.acf"), "{");
    refresh(&db, sources(&fx)).await.unwrap();
    assert_eq!(db.installations().await.unwrap(), all);
    write(root.join("eldenring.exe"), "не программа");
    refresh(&db, sources(&fx)).await.unwrap();
    let broken = db.installations().await.unwrap().remove(0);
    assert_eq!((broken.status, broken.version), (Status::Unsupported, None));
    db.close().await;
}

#[tokio::test]
async fn manual_and_steam_records_merge() {
    let fx = Fixture::new();
    steam(&fx.steam(), &[&fx.steam()]);
    let root = game(&fx.steam());
    let db = storage(&fx).await;
    let first = add_manual(&db, &root).await.unwrap().installation;
    assert_eq!(first.source_kind, SourceKind::Manual);
    refresh(&db, sources(&fx)).await.unwrap();
    let top = root.parent().unwrap();
    add_manual(&db, top).await.unwrap();
    let all = db.installations().await.unwrap();
    assert_eq!(all.len(), 1);
    assert_eq!(all[0].id, first.id);
    assert_eq!(all[0].source_kind, SourceKind::Steam);
    assert_eq!(all[0].steam_library, Some(fx.steam()));
    assert_eq!(all[0].status, Status::Configured);

    let other = fx.root.join("Другая копия");
    game_files(&other);
    add_manual(&db, &other).await.unwrap();
    assert_eq!(
        add_manual(&db, &fx.root).await.unwrap_err().code,
        "GAME_NOT_FOUND"
    );
    refresh(&db, sources(&fx)).await.unwrap();
    assert_eq!(db.installations().await.unwrap().len(), 2);
    db.close().await;
}

#[cfg(unix)]
#[tokio::test]
async fn chosen_runtime_is_saved_once_and_marked_when_lost() {
    use er_platform::save_runtime;

    let fx = Fixture::new();
    steam(&fx.steam(), &[&fx.steam()]);
    let dir = fx.steam().join("steamapps/common/Proton 11.0");
    proton(&dir, "proton-11.0-3");
    prefix(&fx.steam(), "1245620", true);
    let db = storage(&fx).await;
    let found = refresh(&db, sources(&fx)).await.unwrap();
    assert!(db.runtimes().await.unwrap().is_empty());
    let choice = |found: &er_platform::Discovery| {
        found.runners[0].runtime(Some(&found.prefixes[0])).unwrap()
    };
    let first = save_runtime(&db, choice(&found)).await.unwrap();

    proton(&dir, "proton-11.0-4");
    let found = refresh(&db, sources(&fx)).await.unwrap();
    assert_eq!(found.runtimes[0].status, Status::Configured);
    let second = save_runtime(&db, choice(&found)).await.unwrap();
    assert_eq!(second.id, first.id);
    assert_eq!(db.runtimes().await.unwrap(), [second]);

    fs::remove_dir_all(&dir).unwrap();
    let found = refresh(&db, sources(&fx)).await.unwrap();
    assert_eq!(found.runtimes[0].status, Status::Missing);
    assert_eq!(found.runtimes[0].issues[0].code, "RUNTIME_MISSING");
    assert_eq!(db.runtimes().await.unwrap().len(), 1);
    db.close().await;
}

/// Старый путь стал ссылкой на новую папку: это та же установка.
#[cfg(unix)]
#[tokio::test]
async fn moved_library_behind_a_symlink_keeps_its_id() {
    let fx = Fixture::new();
    let (old, new) = (fx.root.join("old"), fx.root.join("new"));
    steam(&old, &[&old]);
    game(&old);
    let db = storage(&fx).await;
    let from = |dir: &std::path::Path| Sources {
        steam_dirs: vec![dir.into()],
        ..Sources::default()
    };
    refresh(&db, from(&old)).await.unwrap();
    let id = db.installations().await.unwrap()[0].id;
    fs::rename(&old, &new).unwrap();
    std::os::unix::fs::symlink(&new, &old).unwrap();
    refresh(&db, from(&old)).await.unwrap();
    let all = db.installations().await.unwrap();
    assert_eq!((all.len(), all[0].id), (1, id));
    assert!(all[0].exe_path.starts_with(&new));
    db.close().await;
}
