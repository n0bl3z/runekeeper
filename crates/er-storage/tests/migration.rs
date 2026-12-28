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
    use er_core::{Classification, ContentKind, Evidence, LaunchStrategy, Profile, Provenance};
    use er_storage::GameRevision;

    let (dir, db) = storage().await;
    let path = dir.path().join("launcher.sqlite");
    let item = new_mod();
    let a = version(item.id, "first");
    let b = version(item.id, "second");
    db.add_mod_version(Some(&item), &a, &[]).await.unwrap();
    db.add_mod_version(None, &b, &[]).await.unwrap();
    let before = profile(&db, dir.path(), vec![enabled(&a)]).await;
    let mut after = before.clone();
    after.mods[0].version_id = b.id;
    after.settings = serde_json::json!({"new":true});
    let game = GameRevision {
        version: Some("1.16.1".into()),
        regulation_hash: None,
    };
    db.close().await;
    for boundary in [
        "INSERT ON profile_snapshots",
        "INSERT ON snapshot_mods",
        "UPDATE ON profiles",
        "DELETE ON profile_mods",
        "INSERT ON profile_mods",
    ] {
        let mut conn = raw(&path, false).await;
        let sql = format!(
            "CREATE TRIGGER fail AFTER {boundary} BEGIN SELECT RAISE(ABORT,'fixture'); END"
        );
        sqlx::query(sqlx::AssertSqlSafe(sql))
            .execute(&mut conn)
            .await
            .unwrap();
        conn.close().await.unwrap();
        let db = Storage::open(&path).await.unwrap();
        assert!(
            db.commit_version_change(&before, &after, &game)
                .await
                .is_err(),
            "{boundary}"
        );
        db.close().await;
        let mut conn = raw(&path, false).await;
        sqlx::query("DROP TRIGGER fail")
            .execute(&mut conn)
            .await
            .unwrap();
        conn.close().await.unwrap();
        let db = Storage::open(&path).await.unwrap();
        assert_eq!(db.profile(before.id).await.unwrap(), before);
        assert!(db.snapshots(before.id).await.unwrap().is_empty());
        db.close().await;
    }
    let db = Storage::open(&path).await.unwrap();
    let old = db
        .commit_version_change(&before, &after, &game)
        .await
        .unwrap();
    db.close().await;
    let db = Storage::open(&path).await.unwrap();
    assert_eq!(db.profile(before.id).await.unwrap(), after);
    assert_eq!(
        db.snapshots(before.id).await.unwrap(),
        std::slice::from_ref(&old)
    );
    assert_eq!(db.snapshot_game(old.id).await.unwrap(), game);

    // Сбой внутри транзакции смены версии основы откатывает и base_transition, и профиль.
    let mut overhaul = new_mod();
    overhaul.classification = Classification {
        content_kind: ContentKind::Overhaul,
        provenance: Some(Provenance {
            source: Evidence::User,
            basis: "фикстура".into(),
        }),
    };
    let ov1 = version(overhaul.id, "1.0");
    let ov2 = version(overhaul.id, "2.0");
    db.add_mod_version(Some(&overhaul), &ov1, &[])
        .await
        .unwrap();
    db.add_mod_version(None, &ov2, &[]).await.unwrap();
    let base_before = Profile::new_overhaul(
        "Сборка основы",
        before.installation_id,
        before.runtime_id,
        &ov1,
        LaunchStrategy::ImportOnly,
    );
    db.save_profile(&base_before).await.unwrap();
    let mut base_after = base_before.clone();
    base_after.overhaul.as_mut().unwrap().version_id = ov2.id;
    db.close().await;

    let mut conn = raw(&path, false).await;
    sqlx::query(
        "CREATE TRIGGER fail AFTER UPDATE ON profiles BEGIN SELECT RAISE(ABORT,'fixture'); END",
    )
    .execute(&mut conn)
    .await
    .unwrap();
    conn.close().await.unwrap();

    let db = Storage::open(&path).await.unwrap();
    assert!(
        db.commit_version_change(&base_before, &base_after, &game)
            .await
            .is_err()
    );
    assert_eq!(db.profile(base_before.id).await.unwrap(), base_before);
    assert!(db.snapshots(base_before.id).await.unwrap().is_empty());
    db.close().await;

    let mut conn = raw(&path, false).await;
    let leftover: i64 = sqlx::query_scalar("SELECT count(*) FROM base_transition")
        .fetch_one(&mut conn)
        .await
        .unwrap();
    assert_eq!(leftover, 0);
    sqlx::query("DROP TRIGGER fail")
        .execute(&mut conn)
        .await
        .unwrap();
    conn.close().await.unwrap();

    // Без base_transition прямая подмена основы по-прежнему заблокирована триггером.
    let db = Storage::open(&path).await.unwrap();
    assert_eq!(
        db.save_profile(&base_after).await.unwrap_err().code,
        "OVERHAUL_BASE_CONFLICT"
    );
    db.close().await;
}

#[tokio::test]
async fn upgrade_from_0005_preserves_data_and_pins_overhaul_base() {
    use er_core::{Sha256, Snapshot};
    use er_storage::GameRevision;

    let dir = tempfile::tempdir().unwrap();
    let (path, id) = old_database(dir.path()).await;
    let mut conn = raw(&path, false).await;
    sqlx::migrate!().run_to(5, &mut conn).await.unwrap();
    let mod_id = Uuid::new_v4();
    let v1 = Uuid::new_v4();
    let v2 = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO mods VALUES (?, 'Основа', NULL, 'local', NULL, NULL, NULL, 10, 'overhaul',
            '{\"source\":\"user\",\"basis\":\"ok\"}')",
    )
    .bind(mod_id)
    .execute(&mut conn)
    .await
    .unwrap();
    for (vid, label) in [(v1, "1"), (v2, "2")] {
        sqlx::query(
            "INSERT INTO mod_versions VALUES (?, ?, ?, NULL, NULL, '{}', 20, 'unknown', NULL)",
        )
        .bind(vid)
        .bind(mod_id)
        .bind(label)
        .execute(&mut conn)
        .await
        .unwrap();
    }
    let ov_profile = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO profiles (id, name, installation_id, runtime_id, engine_version_id, mode,
            save_policy, settings_json, updated_at, overhaul_base_version_id, launch_strategy_kind)
         VALUES (?, 'Основа 1', ?, ?, NULL, 'modded', 'isolated', '{}', 30, ?, 'import_only')",
    )
    .bind(ov_profile)
    .bind(id)
    .bind(id)
    .bind(v1)
    .execute(&mut conn)
    .await
    .unwrap();
    let snap_id = Uuid::new_v4();
    let manifest = serde_json::json!({
        "schema_version": 1,
        "profile": {
            "id": id, "name": "Старый", "installation_id": id, "runtime_id": id,
            "engine_version_id": null, "mode": "modded", "save_policy": "isolated",
            "settings": {}, "mods": []
        }
    })
    .to_string();
    sqlx::query("INSERT INTO profile_snapshots VALUES (?, ?, NULL, ?, ?, 40)")
        .bind(snap_id)
        .bind(id)
        .bind(Sha256::of(manifest.as_bytes()).0.to_vec())
        .bind(&manifest)
        .execute(&mut conn)
        .await
        .unwrap();
    conn.close().await.unwrap();

    let db = Storage::open(&path).await.unwrap();
    assert_eq!(
        db.snapshot_game(snap_id).await.unwrap(),
        GameRevision {
            version: None,
            regulation_hash: None,
        }
    );
    let mut loaded = db.profile(ov_profile).await.unwrap();
    assert_eq!(loaded.overhaul.unwrap().version_id, v1);
    loaded.overhaul.as_mut().unwrap().version_id = v2;
    assert_eq!(
        db.save_profile(&loaded).await.unwrap_err().code,
        "OVERHAUL_BASE_CONFLICT"
    );
    let snap: Snapshot = db.snapshots(id).await.unwrap().pop().unwrap();
    assert_eq!(snap.id, snap_id);
    db.close().await;
    assert_eq!(
        versions(&dir.path().join("launcher.sqlite.before-0006.bak")).await,
        [1, 2, 3, 4, 5]
    );
    assert!(versions(&path).await.contains(&6));
}

/// Данные записаны на каждой прежней схеме, а не только на последней.
#[tokio::test]
async fn every_older_schema_upgrades_with_its_data() {
    use er_core::Sha256;
    for from in 1..=6 {
        let dir = tempfile::tempdir().unwrap();
        let (path, id) = old_database(dir.path()).await;
        let mut conn = raw(&path, false).await;
        sqlx::migrate!().run_to(from, &mut conn).await.unwrap();
        let old = serde_json::json!({"schema_version":1,"profile":{
            "id":id,"name":"Старый","installation_id":id,"runtime_id":id,"engine_version_id":null,
            "mode":"modded","save_policy":"isolated","settings":{},
            "mods":[{"mod_id":id,"version_id":id,"enabled":true,"options":{"a":1}}]
        }})
        .to_string();
        for sql in [
            "INSERT INTO mods (id, name, provider, created_at) VALUES (?1, 'Мод', 'local', 1)",
            "INSERT INTO mod_versions (id, mod_id, version_label, manifest, installed_at,
                compatibility) VALUES (?1, ?1, '1', '{}', 1, 'unknown')",
            "INSERT INTO mod_files VALUES (?1, 'a', 'package/a', 'package/a', zeroblob(32), 1,
                'package')",
            "INSERT INTO profile_mods VALUES (?1, ?1, ?1, 1, 0, '{\"a\":1}')",
        ] {
            sqlx::query(sql).bind(id).execute(&mut conn).await.unwrap();
        }
        let insert = "INSERT INTO profile_snapshots
            (id, profile_id, manifest_hash, manifest_json, created_at) VALUES (?1, ?1, ?2, ?3, 50)";
        sqlx::query(insert)
            .bind(id)
            .bind(Sha256::of(old.as_bytes()).0.to_vec())
            .bind(&old)
            .execute(&mut conn)
            .await
            .unwrap();
        let mut rest = vec!["INSERT INTO snapshot_mods VALUES (?1, ?1, ?1)"];
        if from >= 2 {
            rest.push("INSERT INTO dependencies VALUES (?1, 'required', 'x', ?1, NULL, 'author')");
        }
        if from >= 3 {
            rest.push(
                "INSERT INTO save_backups VALUES (?1, ?1, 'Старый', ?1, 'ref', 's', 'own',
                    zeroblob(32), NULL, x'2f61', 1, 1, 0, NULL)",
            );
        }
        if from >= 4 {
            rest.push(
                "INSERT INTO launch_sessions (id, profile_id, installation_id, snapshot_id, status,
                    started_at) VALUES (?1, ?1, ?1, ?1, 'completed', 60)",
            );
        }
        for sql in rest {
            sqlx::query(sql).bind(id).execute(&mut conn).await.unwrap();
        }
        conn.close().await.unwrap();

        let db = Storage::open(&path).await.unwrap();
        let profile = db.profile(id).await.unwrap();
        let snapshot = db.snapshots(id).await.unwrap().pop().unwrap();
        assert_eq!(
            snapshot.manifest().unwrap().profile,
            profile,
            "схема {from}"
        );
        assert!(db.snapshot_game(id).await.unwrap().version.is_none());
        assert_eq!(db.mod_files(id).await.unwrap().len(), 1);
        assert_eq!(
            db.dependencies(id).await.unwrap().len(),
            (from >= 2) as usize
        );
        assert_eq!(db.sessions(id).await.unwrap().len(), (from >= 4) as usize);
        assert!(db.safe_mode_runs().await.unwrap().is_empty());
        let before = format!("launcher.sqlite.before-{:04}.bak", from + 1);
        let expected: Vec<_> = (1..=from).collect();
        assert_eq!(versions(&dir.path().join(before)).await, expected);
        let plan = db.plan_removal(id).await.unwrap();
        assert_eq!((plan.profiles, plan.snapshots), (vec![id], vec![id]));
        db.create_snapshot(id).await.unwrap();
        db.close().await;
        let mut conn = raw(&path, false).await;
        let broken = sqlx::query("PRAGMA foreign_key_check")
            .fetch_all(&mut conn)
            .await
            .unwrap();
        assert!(broken.is_empty(), "схема {from}");
        if from >= 3 {
            let copies: i64 = sqlx::query_scalar("SELECT count(*) FROM save_backups")
                .fetch_one(&mut conn)
                .await
                .unwrap();
            assert_eq!(copies, 1);
        }
        conn.close().await.unwrap();
    }
}
