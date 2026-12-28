//! O01. Имена у разных модов совпадают намеренно.
mod common;

use common::*;
use er_core::*;
use er_storage::Storage;
use serde_json::json;
use uuid::Uuid;

fn classification(kind: ContentKind) -> Classification {
    Classification {
        content_kind: kind,
        provenance: Some(Provenance {
            source: Evidence::User,
            basis: "Выбор при импорте".into(),
        }),
    }
}

async fn install(db: &Storage, kind: ContentKind) -> ModVersion {
    let item = Mod {
        classification: classification(kind),
        ..new_mod()
    };
    let release = version(item.id, "1");
    db.add_mod_version(Some(&item), &release, &[])
        .await
        .unwrap();
    release
}

fn build(p: &Profile, name: &str, v: &ModVersion) -> Profile {
    Profile::new_overhaul(
        name,
        p.installation_id,
        p.runtime_id,
        v,
        LaunchStrategy::ImportOnly,
    )
}

fn conflict(error: Error) {
    assert_eq!(error.code, "OVERHAUL_BASE_CONFLICT", "{error}");
    assert_eq!(error.severity, Severity::Blocker);
    assert_eq!(
        serde_json::to_value(error).unwrap()["action"],
        "create_separate_profile"
    );
}

#[tokio::test]
async fn explicit_classification_and_independent_bases() {
    let (dir, db) = storage().await;
    let p = profile(&db, dir.path(), vec![]).await;
    let item = new_mod();
    let mut a = version(item.id, "1");
    a.manifest = json!({"dlc":true,"size":9000000000u64});
    db.add_mod_version(Some(&item), &a, &[file("package/regulation.bin")])
        .await
        .unwrap();
    assert_eq!(db.mods().await.unwrap(), [item]);
    conflict(db.save_profile(&build(&p, "А", &a)).await.unwrap_err());
    for provenance in [
        None,
        Some(Provenance {
            source: Evidence::Heuristic,
            basis: "regulation.bin".into(),
        }),
        Some(Provenance {
            source: Evidence::Author,
            basis: " ".into(),
        }),
    ] {
        let guess = Classification {
            content_kind: ContentKind::Overhaul,
            provenance,
        };
        assert_eq!(
            db.classify_mod(a.mod_id, &guess).await.unwrap_err().code,
            "EVIDENCE_REQUIRED"
        );
    }
    let explicit = Classification {
        content_kind: ContentKind::Overhaul,
        provenance: Some(Provenance {
            source: Evidence::Author,
            basis: "Инструкция автора, раздел 2".into(),
        }),
    };
    db.classify_mod(a.mod_id, &explicit).await.unwrap();
    assert_eq!(db.mods().await.unwrap()[0].classification, explicit);
    let b = install(&db, ContentKind::Overhaul).await;
    let mut first = build(&p, "А", &a);
    first.settings = json!({"choice":1});
    let second = build(&p, "Б", &b);
    db.save_profile(&first).await.unwrap();
    db.save_profile(&second).await.unwrap();
    let snapshot = db.create_snapshot(first.id).await.unwrap();
    assert_eq!(snapshot.manifest().unwrap().profile, first);
    assert_eq!(snapshot.manifest().unwrap().schema_version, 2);
    let copy = db.clone_profile(first.id, "Копия").await.unwrap();
    assert_eq!(copy.overhaul, first.overhaul);
    assert_ne!(copy.id, first.id);
    let view = db
        .profile_views()
        .await
        .unwrap()
        .into_iter()
        .find(|v| v.id == first.id)
        .unwrap();
    assert_eq!(view.overhaul, first.overhaul);
    assert_eq!(view.profile_kind, ProfileKind::Overhaul);
    assert!(view.mods.is_empty() && !view.separate_save);
    assert_eq!(view.history[0].mod_count, 1);
    db.close().await;
    let db = Storage::open(&dir.path().join("launcher.sqlite"))
        .await
        .unwrap();
    assert_eq!(db.mods().await.unwrap().len(), 2);
    for profile in [first, second, copy] {
        let stored = db.profile(profile.id).await.unwrap();
        assert_eq!(stored, profile);
        let base = profile.overhaul.unwrap();
        assert_eq!(
            stored.active_versions().collect::<Vec<_>>(),
            [(base.mod_id, base.version_id)]
        );
        assert_eq!(
            db.delete_mod_version(base.version_id)
                .await
                .unwrap_err()
                .code,
            "REFERENCE_VIOLATION"
        );
    }
}

#[tokio::test]
async fn every_write_path_preserves_the_base() {
    let (dir, db) = storage().await;
    let p = profile(&db, dir.path(), vec![]).await;
    let a = install(&db, ContentKind::Overhaul).await;
    let b = install(&db, ContentKind::Overhaul).await;
    let c = install(&db, ContentKind::Ordinary).await;
    conflict(
        db.classify_mod(b.mod_id, &classification(ContentKind::Ordinary))
            .await
            .unwrap_err(),
    );
    let next = version(a.mod_id, "2");
    db.add_mod_version(None, &next, &[]).await.unwrap();
    let mut first = build(&p, "А", &a);
    first.add_mod(c.mod_id, c.id, true).unwrap();
    db.save_profile(&first).await.unwrap();
    let copy = db.clone_profile(first.id, "Копия").await.unwrap();
    for id in [first.id, copy.id, p.id] {
        for enabled in [true, false] {
            conflict(
                db.edit_profile(id, |p| p.add_mod(b.mod_id, b.id, enabled))
                    .await
                    .unwrap_err(),
            );
        }
    }
    let mut edited = first.clone();
    conflict(edited.set_enabled(a.mod_id, false).unwrap_err());
    conflict(edited.remove_mod(a.mod_id).unwrap_err());
    conflict(edited.set_load_order(&[c.mod_id, a.mod_id]).unwrap_err());
    conflict(edited.add_mod(a.mod_id, next.id, true).unwrap_err());
    assert_eq!(edited, first);
    edited.mods.insert(0, enabled(&b));
    conflict(db.analyze_profile(&edited).await.unwrap()[0].error.clone());
    conflict(db.save_profile(&edited).await.unwrap_err());
    for overhaul in [
        None,
        build(&p, "Б", &b).overhaul,
        build(&p, "А2", &next).overhaul,
    ] {
        conflict(
            db.save_profile(&Profile {
                overhaul,
                ..first.clone()
            })
            .await
            .unwrap_err(),
        );
    }
    conflict(
        db.classify_mod(c.mod_id, &classification(ContentKind::Overhaul))
            .await
            .unwrap_err(),
    );
    conflict(
        db.classify_mod(a.mod_id, &Classification::default())
            .await
            .unwrap_err(),
    );
    assert_eq!(db.profile(first.id).await.unwrap(), first);
    assert_eq!(db.profile(copy.id).await.unwrap(), copy);
    assert_eq!(db.profile(p.id).await.unwrap(), p);
}

#[tokio::test]
async fn sqlite_rejects_invalid_rows_even_without_profile_methods() {
    use sqlx::{Connection, SqliteConnection, sqlite::SqliteConnectOptions};

    let (dir, db) = storage().await;
    let p = profile(&db, dir.path(), vec![]).await;
    let a = install(&db, ContentKind::Overhaul).await;
    let b = install(&db, ContentKind::Overhaul).await;
    let c = install(&db, ContentKind::Utility).await;
    let mut first = build(&p, "А", &a);
    first.add_mod(c.mod_id, c.id, true).unwrap();
    db.save_profile(&first).await.unwrap();
    db.close().await;

    let mut conn = SqliteConnection::connect_with(
        &SqliteConnectOptions::new()
            .filename(dir.path().join("launcher.sqlite"))
            .foreign_keys(true),
    )
    .await
    .unwrap();
    let kind: String = sqlx::query_scalar("SELECT profile_kind FROM profiles WHERE id = ?")
        .bind(first.id)
        .fetch_one(&mut conn)
        .await
        .unwrap();
    assert_eq!(kind, "overhaul");
    for sql in [
        "UPDATE profile_mods SET mod_id = ?2, version_id = ?3 WHERE profile_id = ?1",
        "INSERT INTO profile_mods VALUES (?1, ?2, ?3, 0, 1, '{}')",
        "UPDATE profiles SET overhaul_base_version_id = ?3 WHERE id = ?1",
    ] {
        let error = sqlx::query(sql)
            .bind(first.id)
            .bind(b.mod_id)
            .bind(b.id)
            .execute(&mut conn)
            .await
            .unwrap_err();
        assert!(
            error.to_string().contains("OVERHAUL_BASE_CONFLICT"),
            "{error}"
        );
    }
    conn.close().await.unwrap();
    let db = Storage::open(&dir.path().join("launcher.sqlite"))
        .await
        .unwrap();
    assert_eq!(db.profile(first.id).await.unwrap(), first);
}

#[tokio::test]
async fn addon_target_uses_exact_ids_and_never_assumes_compatibility() {
    let (dir, db) = storage().await;
    let mut p = profile(&db, dir.path(), vec![]).await;
    let a = install(&db, ContentKind::Overhaul).await;
    let b = install(&db, ContentKind::Overhaul).await;
    let addon = install(&db, ContentKind::OverhaulAddon).await;
    let mut first = build(&p, "А", &a);
    let mut second = build(&p, "Б", &b);
    for profile in [&mut first, &mut second, &mut p] {
        profile.add_mod(addon.mod_id, addon.id, true).unwrap();
        db.save_profile(profile).await.unwrap();
        let issue = db.analyze_profile(profile).await.unwrap().remove(0);
        assert_eq!(issue.error.code, "OVERHAUL_ADDON_UNKNOWN");
        assert_eq!(issue.error.severity, Severity::Warning);
    }
    let mut target = AddonTarget {
        mod_id: a.mod_id,
        version_ids: vec![a.id],
        conditions: vec![],
        provenance: Provenance {
            source: Evidence::Recipe,
            basis: "Рецепт 1".into(),
        },
    };
    db.set_addon_target(addon.id, Some(&target)).await.unwrap();
    assert_eq!(
        db.addon_target(addon.id).await.unwrap().as_ref(),
        Some(&target)
    );
    assert!(db.analyze_profile(&first).await.unwrap().is_empty());
    for profile in [&second, &p] {
        let issue = db.analyze_profile(profile).await.unwrap().remove(0);
        assert_eq!(issue.error.code, "OVERHAUL_ADDON_INCOMPATIBLE");
        assert_eq!(issue.error.severity, Severity::Blocker);
    }
    target.conditions.push("Нужна другая версия игры".into());
    db.set_addon_target(addon.id, Some(&target)).await.unwrap();
    assert_eq!(
        db.analyze_profile(&first).await.unwrap()[0].error.severity,
        Severity::Warning
    );
    target.version_ids = vec![Uuid::new_v4()];
    db.set_addon_target(addon.id, Some(&target)).await.unwrap();
    assert_eq!(
        db.analyze_profile(&first).await.unwrap()[0].error.code,
        "OVERHAUL_ADDON_INCOMPATIBLE"
    );
    first.set_enabled(addon.mod_id, false).unwrap();
    assert!(db.analyze_profile(&first).await.unwrap().is_empty());
}
