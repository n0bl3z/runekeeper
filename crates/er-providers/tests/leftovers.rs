//! Папка, которую нельзя стереть, не мешает другим модам.
#![cfg(unix)]
use std::{
    fs,
    io::{Cursor, Write},
    ops::ControlFlow,
    os::unix::fs::PermissionsExt,
    path::Path,
};

use er_providers::*;
use er_storage::{Locations, Storage, Workspace};
use zip::{ZipWriter, write::SimpleFileOptions};

async fn install(
    ws: &Workspace,
    db: &Storage,
    path: &Path,
    name: &str,
) -> er_core::Result<Outcome> {
    let go = |_: Progress| ControlFlow::Continue(());
    let found = preview(db, path, Limits::default(), go).await?;
    let request = ImportRequest {
        archive: path.into(),
        archive_hash: found.archive_hash,
        layout: found.recommended.unwrap().choice,
        target: Target::NewMod {
            name: name.into(),
            author: None,
            source_url: None,
        },
        version_label: "1".into(),
    };
    import(ws, db, request, Limits::default(), go).await
}

#[tokio::test]
async fn stuck_folder_is_reported_and_does_not_block_other_mods() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let ws = Workspace::open(Locations {
        data: root.join("data"),
        config: root.join("config"),
        cache: root.join("cache"),
        library: root.join("data"),
    })
    .unwrap();
    let db = Storage::open(&ws.db_path()).await.unwrap();
    let archive = |name: &str| {
        let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
        zip.start_file("parts/a", SimpleFileOptions::default())
            .unwrap();
        zip.write_all(name.as_bytes()).unwrap();
        let path = root.join(format!("{name}.zip"));
        fs::write(&path, zip.finish().unwrap().into_inner()).unwrap();
        path
    };
    let install = async |name: &str| match install(&ws, &db, &archive(name), name).await.unwrap() {
        Outcome::Installed(version) | Outcome::AlreadyInstalled(version) => version,
    };
    let rights = |path: &Path, mode| {
        fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
    };

    let first = install("first").await;
    let folder = ws.mod_version_dir(first.mod_id, first.id);
    rights(&folder.join("package/parts"), 0o555);
    let plan = db.plan_removal(first.id).await.unwrap();
    if remove_version(&ws, &db, &plan).await.is_ok() {
        return; // root стирает и без права записи
    }
    let stuck = clean_staging(&ws, &db).await.unwrap().stuck;
    assert_eq!(stuck.len(), 1);
    assert!(
        stuck[0].1.detail.contains("Permission denied"),
        "{:?}",
        stuck[0]
    );
    assert!(!folder.exists(), "удалённая версия осталась в библиотеке");

    // Импорт, удаление и восстановление других модов работают.
    let second = install("second").await;
    let third = install("third").await;
    let plan = db.plan_removal(second.id).await.unwrap();
    remove_version(&ws, &db, &plan).await.unwrap();
    fs::remove_file(
        ws.mod_version_dir(third.mod_id, third.id)
            .join("package/parts/a"),
    )
    .unwrap();
    assert_eq!(install("third").await, third);
    assert!(verify_version(&ws, &db, third.id).await.unwrap().intact());
    assert_eq!(
        db.mods()
            .await
            .unwrap()
            .iter()
            .filter(|m| m.id == third.mod_id)
            .count(),
        1
    );

    rights(&stuck[0].0.join("removed/package/parts"), 0o755);
    let done = clean_staging(&ws, &db).await.unwrap();
    assert_eq!((done.finished, done.stuck.len()), (1, 0));
    assert!(!stuck[0].0.exists());
}
