//! Проверенная копия БД перед миграцией.
mod common;

use std::{
    fs,
    path::{Path, PathBuf},
};

use common::*;
use er_storage::Storage;
use sqlx::{Connection, SqliteConnection, sqlite::SqliteConnectOptions};
use uuid::Uuid;

async fn raw(path: &Path, create: bool) -> SqliteConnection {
    let options = SqliteConnectOptions::new()
        .filename(path)
        .create_if_missing(create);
    SqliteConnection::connect_with(&options).await.unwrap()
}

/// БД со схемой B01 и одним профилем.
async fn old_database(dir: &Path) -> (PathBuf, Uuid) {
    let path = dir.join("launcher.sqlite");
    let mut db = raw(&path, true).await;
    sqlx::migrate!().run_to(1, &mut db).await.unwrap();
    let id = Uuid::new_v4();
    for sql in [
        "INSERT INTO installations VALUES (?1, 'eldenring', 'manual', x'2f612f62', x'2f61', 'Игра',
            NULL, NULL, NULL, NULL, NULL, 'configured')",
        "INSERT INTO runtimes VALUES (?1, 'steam_proton', NULL, NULL, NULL, NULL, NULL, NULL, '[]')",
        "INSERT INTO profiles VALUES (?1, 'Старый', ?1, ?1, NULL, 'modded', 'isolated', '{}')",
    ] {
        sqlx::query(sql).bind(id).execute(&mut db).await.unwrap();
    }
    db.close().await.unwrap();
    (path, id)
}

async fn versions(path: &Path) -> Vec<i64> {
    let mut db = raw(path, false).await;
    let versions = sqlx::query_scalar("SELECT version FROM _sqlx_migrations ORDER BY version")
        .fetch_all(&mut db)
        .await
        .unwrap();
    db.close().await.unwrap(); // иначе останутся файлы WAL
    versions
}

fn files(dir: &Path) -> Vec<String> {
    let mut names: Vec<_> = fs::read_dir(dir)
        .unwrap()
        .map(|f| f.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

const COPY: &str = "launcher.sqlite.before-0002.bak";

#[tokio::test]
async fn old_database_is_copied_then_migrated() {
    let dir = tempfile::tempdir().unwrap();
    let (path, id) = old_database(dir.path()).await;

    let db = Storage::open(&path).await.unwrap();
    assert_eq!(db.profile(id).await.unwrap().name, "Старый");
    assert_ne!(
        db.profile_views().await.unwrap()[0].updated_at,
        "1970-01-01T00:00:00Z"
    );
    db.close().await;
    assert!(versions(&path).await.contains(&2));

    let copy = dir.path().join(COPY);
    assert_eq!(versions(&copy).await, [1]);
    let mut raw = raw(&copy, false).await;
    let name: String = sqlx::query_scalar("SELECT name FROM profiles")
        .fetch_one(&mut raw)
        .await
        .unwrap();
    assert_eq!(name, "Старый");
    raw.close().await.unwrap();

    // Без новых миграций копия не переписывается.
    let before = fs::read(&copy).unwrap();
    Storage::open(&path).await.unwrap().close().await;
    assert!(before == fs::read(&copy).unwrap());
    assert_eq!(files(dir.path()), ["launcher.sqlite", COPY]);
}

#[tokio::test]
async fn no_migration_without_a_copy() {
    let dir = tempfile::tempdir().unwrap();
    let (path, _) = old_database(dir.path()).await;
    // Имя копии занято папкой с чужими данными.
    let busy = dir.path().join(COPY);
    fs::create_dir(&busy).unwrap();
    fs::write(busy.join("чужое"), "данные").unwrap();

    let error = Storage::open(&path).await.unwrap_err();
    assert_eq!(error.code, "DB_BACKUP_FAILED");
    assert_eq!(versions(&path).await, [1]);
    assert_eq!(fs::read_to_string(busy.join("чужое")).unwrap(), "данные");
    assert_eq!(files(dir.path()), ["launcher.sqlite", COPY]);
}

#[tokio::test]
async fn new_database_needs_no_copy() {
    let (dir, db) = storage().await;
    db.close().await;
    assert_eq!(files(dir.path()), ["launcher.sqlite"]);
}
