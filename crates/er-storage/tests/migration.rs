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

#[tokio::test]
async fn upgrade_from_0004_preserves_library_profiles_and_snapshot() {
    use er_core::{Classification, ProfileKind, ProfileMode, Sha256};
    use serde_json::json;

    let dir = tempfile::tempdir().unwrap();
    let (path, id) = old_database(dir.path()).await;
    let mut conn = raw(&path, false).await;
    sqlx::migrate!().run_to(4, &mut conn).await.unwrap();
    let vanilla = Uuid::new_v4();
    let coop = Uuid::new_v4();
    for (profile_id, mode, policy) in [
        (vanilla, "vanilla", "vanilla"),
        (coop, "seamless_coop", "isolated"),
    ] {
        sqlx::query("INSERT INTO profiles VALUES (?, ?, ?, ?, NULL, ?, ?, '{}', 100)")
            .bind(profile_id)
            .bind(mode)
            .bind(id)
            .bind(id)
            .bind(mode)
            .bind(policy)
            .execute(&mut conn)
            .await
            .unwrap();
    }
    let mod_id = Uuid::new_v4();
    let version_id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO mods VALUES (?, 'Старый мод', 'Автор', 'local', NULL, NULL, NULL, 25)",
    )
    .bind(mod_id)
    .execute(&mut conn)
    .await
    .unwrap();
    sqlx::query("INSERT INTO mod_versions VALUES (?, ?, '1.7', NULL, NULL, '{}', 30, 'unknown')")
        .bind(version_id)
        .bind(mod_id)
        .execute(&mut conn)
        .await
        .unwrap();
    sqlx::query("INSERT INTO profile_mods VALUES (?, ?, ?, 1, 0, '{\"variant\":3}')")
        .bind(id)
        .bind(mod_id)
        .bind(version_id)
        .execute(&mut conn)
        .await
        .unwrap();
    let old = json!({"schema_version":1,"profile":{
        "id":id,"name":"Старый","installation_id":id,"runtime_id":id,"engine_version_id":null,
        "mode":"modded","save_policy":"isolated","settings":{},
        "mods":[{"mod_id":mod_id,"version_id":version_id,"enabled":true,"options":{"variant":3}}]
    }})
    .to_string();
    sqlx::query("INSERT INTO profile_snapshots VALUES (?1, ?1, NULL, ?2, ?3, 50)")
        .bind(id)
        .bind(Sha256::of(old.as_bytes()).0.to_vec())
        .bind(&old)
        .execute(&mut conn)
        .await
        .unwrap();
    sqlx::query("INSERT INTO snapshot_mods VALUES (?, ?, ?)")
        .bind(id)
        .bind(mod_id)
        .bind(version_id)
        .execute(&mut conn)
        .await
        .unwrap();
    // Миграция не должна править занятый профиль через триггер 0004.
    sqlx::query(
        "INSERT INTO launch_sessions (id, profile_id, installation_id, status, started_at)
                 VALUES (?1, ?1, ?1, 'preparing', 60)",
    )
    .bind(id)
    .execute(&mut conn)
    .await
    .unwrap();
    conn.close().await.unwrap();

    let db = Storage::open(&path).await.unwrap();
    assert_eq!(db.profiles().await.unwrap().len(), 3);
    let p = db.profile(id).await.unwrap();
    assert_eq!(p.kind(), ProfileKind::ModdedVanilla);
    assert_eq!(p.mods[0].options, json!({"variant":3}));
    assert_eq!(
        db.profile(vanilla).await.unwrap().kind(),
        ProfileKind::Vanilla
    );
    assert_eq!(
        db.profile(coop).await.unwrap().mode,
        ProfileMode::SeamlessCoop
    );
    let snapshot = db.snapshots(id).await.unwrap().pop().unwrap();
    assert_eq!(snapshot.manifest_json, old);
    assert_eq!(snapshot.manifest().unwrap().profile, p);
    let item = db.mods().await.unwrap().pop().unwrap();
    assert_eq!(item.name, "Старый мод");
    assert_eq!(item.classification, Classification::default());
    let release = db.mod_versions(item.id).await.unwrap().pop().unwrap();
    assert_eq!(release.id, version_id);
    assert_eq!(release.version_label, "1.7");
    assert_eq!(
        db.save_profile(&p).await.unwrap_err().code,
        "PROFILE_IN_SESSION"
    );
    db.close().await;
    assert_eq!(
        versions(&dir.path().join("launcher.sqlite.before-0005.bak")).await,
        [1, 2, 3, 4]
    );
    assert!(versions(&path).await.contains(&5));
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

#[tokio::test]
async fn failed_version_transaction_never_publishes_a_partial_profile() {
    use er_storage::GameRevision;
    let (dir,db)=storage().await;
    let path=dir.path().join("launcher.sqlite");
    let item=new_mod();
    let a=version(item.id,"first");
    let b=version(item.id,"second");
    db.add_mod_version(Some(&item),&a,&[]).await.unwrap();
    db.add_mod_version(None,&b,&[]).await.unwrap();
    let before=profile(&db,dir.path(),vec![enabled(&a)]).await;
    let mut after=before.clone();
    after.mods[0].version_id=b.id;
    after.settings=serde_json::json!({"new":true});
    let game=GameRevision {version:Some("1.16.1".into()),regulation_hash:None};
    db.close().await;
    for boundary in ["INSERT ON profile_snapshots", "INSERT ON snapshot_mods", "UPDATE ON profiles", "DELETE ON profile_mods", "INSERT ON profile_mods"] {
        let mut conn=raw(&path,false).await;
        let sql=format!("CREATE TRIGGER fail AFTER {boundary} BEGIN SELECT RAISE(ABORT,'fixture'); END");
        sqlx::query(sqlx::AssertSqlSafe(sql)).execute(&mut conn).await.unwrap();
        conn.close().await.unwrap();
        let db=Storage::open(&path).await.unwrap();
        assert!(db.commit_version_change(&before,&after,&game).await.is_err(),"{boundary}");
        db.close().await;
        let mut conn=raw(&path,false).await;
        sqlx::query("DROP TRIGGER fail").execute(&mut conn).await.unwrap();
        conn.close().await.unwrap();
        let db=Storage::open(&path).await.unwrap();
        assert_eq!(db.profile(before.id).await.unwrap(),before);
        assert!(db.snapshots(before.id).await.unwrap().is_empty());
        db.close().await;
    }
    let db=Storage::open(&path).await.unwrap();
    let old=db.commit_version_change(&before,&after,&game).await.unwrap();
    db.close().await;
    let db=Storage::open(&path).await.unwrap();
    assert_eq!(db.profile(before.id).await.unwrap(),after);
    assert_eq!(db.snapshots(before.id).await.unwrap(),[old.clone()]);
    assert_eq!(db.snapshot_game(old.id).await.unwrap(),game);
}
