//! Проверка C04, пункт 7: миграция 0009 на заполненной базе версии 0007 (docs/testing/C04-REVIEW.md).
use std::path::{Path, PathBuf};

use er_storage::{SessionStatus, Storage};
use sqlx::{
    Connection, Executor, SqliteConnection, migrate::Migrator, sqlite::SqliteConnectOptions,
};
use uuid::Uuid;

#[path = "common/mod.rs"]
mod common;

async fn raw(path: &Path) -> SqliteConnection {
    let options = SqliteConnectOptions::new()
        .filename(path)
        .create_if_missing(true);
    SqliteConnection::connect_with(&options).await.unwrap()
}

/// База прошлой версии приложения без указанных миграций и незавершённая сессия. 0008 пересоздаёт
/// `launch_sessions`, поэтому 0014 с её новыми столбцами идёт только после неё, как в сборках.
async fn old_database(dir: &Path, without: &[&str]) -> (PathBuf, Uuid) {
    let migrations = dir.join("migrations");
    std::fs::create_dir(&migrations).unwrap();
    for item in std::fs::read_dir("migrations").unwrap() {
        let item = item.unwrap();
        if !without
            .iter()
            .any(|v| item.file_name().to_str().unwrap().starts_with(v))
        {
            std::fs::copy(item.path(), migrations.join(item.file_name())).unwrap();
        }
    }
    // Записи делает текущий код в другой базе, старая получает их копией.
    let donor = dir.join("donor");
    let db = Storage::open(&donor).await.unwrap();
    let profile = common::profile(&db, dir, vec![]).await;
    db.close().await;
    let path = dir.join("db");
    let mut old = raw(&path).await;
    Migrator::new(migrations)
        .await
        .unwrap()
        .run(&mut old)
        .await
        .unwrap();
    old.execute(sqlx::AssertSqlSafe(format!(
        "ATTACH '{}' AS donor",
        donor.display()
    )))
    .await
    .unwrap();
    for table in ["installations", "runtimes", "profiles"] {
        // Без вычисляемых столбцов.
        let columns: String =
            sqlx::query_scalar("SELECT group_concat(name) FROM pragma_table_info(?)")
                .bind(table)
                .fetch_one(&mut old)
                .await
                .unwrap();
        old.execute(sqlx::AssertSqlSafe(format!(
            "INSERT INTO main.{table} ({columns}) SELECT {columns} FROM donor.{table}"
        )))
        .await
        .unwrap();
    }
    let id = Uuid::new_v4();
    for (id, status) in [(id, "running"), (Uuid::new_v4(), "completed")] {
        sqlx::query(
            "INSERT INTO launch_sessions (id, profile_id, installation_id, status, started_at)
             VALUES (?, ?, ?, ?, 1)",
        )
        .bind(id)
        .bind(profile.id)
        .bind(profile.installation_id)
        .bind(status)
        .execute(&mut old)
        .await
        .unwrap();
    }
    old.close().await.unwrap();
    (path, id)
}

#[tokio::test]
async fn migration_keeps_data_and_guards_the_journal() {
    let dir = tempfile::tempdir().unwrap();
    let (path, id) = old_database(
        dir.path(),
        &["0008", "0009", "0010", "0011", "0012", "0014"],
    )
    .await;
    let db = Storage::open(&path).await.unwrap();
    assert!(dir.path().join("db.before-0008.bak").is_file());
    assert_eq!(db.profiles().await.unwrap().len(), 1);
    let mut open = db.unfinished_sessions().await.unwrap();
    assert_eq!((open.len(), open[0].id), (1, id));

    db.record_proxy(id, "{}").await.unwrap();
    db.backup_proxy_config(id, "a.ini", b"x").await.unwrap();
    for status in [SessionStatus::Completed, SessionStatus::Failed] {
        open[0].status = status;
        assert!(db.update_session(&open[0]).await.is_err());
    }
    let profile = open[0].profile_id;
    assert!(db.delete_profile(profile).await.is_err());
    db.finish_proxy(id).await.unwrap();
    db.update_session(&open[0]).await.unwrap();
    db.close().await;

    let mut check = raw(&path).await;
    let bad: Vec<(String,)> = sqlx::query_as("SELECT \"table\" FROM pragma_foreign_key_check")
        .fetch_all(&mut check)
        .await
        .unwrap();
    assert!(bad.is_empty());
}

/// R9. База открывалась сборкой, где 0009 уже была, а 0008 ещё нет.
#[tokio::test]
async fn r9_late_0008_erases_the_journal() {
    for without in [
        &["0008", "0010", "0011", "0012", "0014"][..],
        &["0008", "0011", "0012", "0014"],
    ] {
        let dir = tempfile::tempdir().unwrap();
        let (path, id) = old_database(dir.path(), without).await;
        let mut old = raw(&path).await;
        for sql in [
            "INSERT INTO proxy_journal SELECT id, '{}' FROM launch_sessions WHERE status='running'",
            "INSERT INTO proxy_backups SELECT id, 'a.ini', 'h', x'01' FROM launch_sessions WHERE status='running'",
        ] {
            old.execute(sql).await.unwrap();
        }
        old.close().await.unwrap();

        let db = Storage::open(&path).await.unwrap();
        assert_eq!(db.proxy_journal(id).await.unwrap().as_deref(), Some("{}"));
        assert_eq!(db.proxy_config(id, "a.ini").await.unwrap().unwrap(), [1]);
        let mut open = db.unfinished_sessions().await.unwrap();
        open[0].status = SessionStatus::Completed;
        assert!(db.update_session(&open[0]).await.is_err(), "триггер");
        // Внешние ключи снова работают: журнал уходит вместе с сессией.
        db.finish_proxy(id).await.unwrap();
        db.update_session(&open[0]).await.unwrap();
        db.delete_profile(open[0].profile_id).await.unwrap();
        assert!(db.proxy_config(id, "a.ini").await.unwrap().is_none());
        db.close().await;

        let mut next = raw(&path).await;
        let bad: Vec<(String,)> = sqlx::query_as("SELECT \"table\" FROM pragma_foreign_key_check")
            .fetch_all(&mut next)
            .await
            .unwrap();
        assert!(bad.is_empty());
        let trigger: i64 =
            sqlx::query_scalar("SELECT count(*) FROM sqlite_schema WHERE name = 'proxy_pending'")
                .fetch_one(&mut next)
                .await
                .unwrap();
        assert_eq!(trigger, 1);
    }
}

/// 0008 → 0009 → 0010 → 0011 на базе night-build с данными.
#[tokio::test]
async fn night_build_database_is_upgraded() {
    let dir = tempfile::tempdir().unwrap();
    let (path, id) = old_database(dir.path(), &["0009", "0010", "0011", "0012"]).await;
    let db = Storage::open(&path).await.unwrap();
    assert!(dir.path().join("db.before-0009.bak").is_file());
    db.record_proxy(id, "{}").await.unwrap();
    let mut open = db.unfinished_sessions().await.unwrap();
    open[0].status = SessionStatus::Failed;
    assert!(db.update_session(&open[0]).await.is_err());
}
