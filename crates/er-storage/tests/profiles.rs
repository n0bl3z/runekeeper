//! Операции с профилями и поиск конфликтов.
mod common;

use std::time::Instant;

use common::*;
use er_core::*;
use er_storage::Storage;
use serde_json::json;
use uuid::Uuid;

/// Мод с одной версией `1.0`. Файл: путь, содержимое, роль.
async fn add(db: &Storage, name: &str, files: &[(&str, &str, FileRole)]) -> ModVersion {
    let item = Mod {
        name: name.into(),
        ..new_mod()
    };
    let v = version(item.id, "1.0");
    let files: Vec<_> = files
        .iter()
        .map(|(path, content, role)| ModFile {
            content_hash: Sha256::of(content.as_bytes()),
            role: *role,
            ..file(path)
        })
        .collect();
    db.add_mod_version(Some(&item), &v, &files).await.unwrap();
    v
}

fn codes(issues: &[Issue]) -> Vec<(&'static str, Severity)> {
    let pair = |i: &Issue| (i.error.code, i.error.severity);
    issues.iter().map(pair).collect()
}

fn depends(on: Option<&ModVersion>, relation: Relation) -> Dependency {
    Dependency {
        name: "Основа".into(),
        mod_id: on.map(|v| v.mod_id),
        version_label: None,
        version_range: None,
        conditions: vec![],
        relation,
        evidence: Evidence::Author,
    }
}

#[tokio::test]
async fn profile_life_cycle_keeps_mods_and_other_profiles() {
    let (dir, db) = storage().await;
    let (a, b) = (add(&db, "А", &[]).await, add(&db, "Б", &[]).await);
    let base = profile(&db, dir.path(), vec![]).await;
    let mut p = Profile::new(
        "Новый",
        base.installation_id,
        base.runtime_id,
        ProfileMode::Modded,
    );
    db.save_profile(&p).await.unwrap();

    db.edit_profile(p.id, |p| p.add_mod(a.mod_id, a.id, true))
        .await
        .unwrap();
    p = db
        .edit_profile(p.id, |p| {
            p.add_mod(b.mod_id, b.id, false)?;
            p.set_load_order(&[b.mod_id, a.mod_id])?;
            p.name = "Переименован".into();
            Ok(())
        })
        .await
        .unwrap();
    assert_eq!(db.profile(p.id).await.unwrap(), p);
    let state: Vec<_> = p.mods.iter().map(|m| (m.version_id, m.enabled)).collect();
    assert_eq!(state, [(b.id, false), (a.id, true)]);

    db.create_snapshot(p.id).await.unwrap();
    let copy = db.clone_profile(p.id, "Копия").await.unwrap();
    assert_eq!(copy.mods, p.mods);
    assert!(db.snapshots(copy.id).await.unwrap().is_empty());
    db.edit_profile(copy.id, |p| p.set_enabled(b.mod_id, true))
        .await
        .unwrap();
    db.edit_profile(copy.id, |p| p.remove_mod(a.mod_id))
        .await
        .unwrap();
    assert_eq!(db.profile(p.id).await.unwrap(), p);

    db.delete_profile(p.id).await.unwrap();
    assert_eq!(db.mods().await.unwrap().len(), 2);
    assert_eq!(db.profile(copy.id).await.unwrap().mods.len(), 1);
    let error = db.edit_profile(p.id, |_| Ok(())).await.unwrap_err();
    assert_eq!(error.code, "NOT_FOUND");
}

#[tokio::test]
async fn names_are_unique_without_case() {
    let (dir, db) = storage().await;
    let first = profile(&db, dir.path(), vec![]).await;
    let taken = |result: Result<Profile>| {
        assert_eq!(result.unwrap_err().code, "PROFILE_NAME_TAKEN");
    };
    taken(db.clone_profile(first.id, " ОСНОВНОЙ ").await);
    let second = db.clone_profile(first.id, "Второй").await.unwrap();
    let rename = |p: &mut Profile| {
        p.name = "основной".into();
        Ok(())
    };
    taken(db.edit_profile(second.id, rename).await);
    // Сменить регистр собственного имени можно.
    db.edit_profile(first.id, rename).await.unwrap();
    assert_eq!(db.profile(second.id).await.unwrap(), second);
}

#[tokio::test]
async fn failed_edit_changes_nothing() {
    let (dir, db) = storage().await;
    let (a, b) = (add(&db, "А", &[]).await, add(&db, "Б", &[]).await);
    let p = profile(&db, dir.path(), vec![enabled(&a)]).await;
    let edit = |change: fn(&mut Profile, &ModVersion, &ModVersion) -> Result<()>| {
        let (a, b) = (a.clone(), b.clone());
        db.edit_profile(p.id, move |p| {
            p.name = "Не должно сохраниться".into();
            change(p, &a, &b)
        })
    };
    for (result, code) in [
        // Версия чужого мода.
        (
            edit(|p, a, b| p.add_mod(b.mod_id, a.id, true)).await,
            "REFERENCE_VIOLATION",
        ),
        (
            edit(|p, a, b| p.add_mod(a.mod_id, b.id, true)).await,
            "DUPLICATE_PROFILE_MOD",
        ),
        (
            edit(|p, _, b| p.set_enabled(b.mod_id, true)).await,
            "MOD_NOT_IN_PROFILE",
        ),
        (
            edit(|p, _, b| p.remove_mod(b.mod_id)).await,
            "MOD_NOT_IN_PROFILE",
        ),
        (
            edit(|p, _, _| p.set_load_order(&[])).await,
            "LOAD_ORDER_INVALID",
        ),
        (
            edit(|p, _, _| {
                p.mode = ProfileMode::Vanilla;
                p.save_policy = SavePolicy::Vanilla;
                Ok(())
            })
            .await,
            "VANILLA_HAS_MODS",
        ),
        (
            edit(|p, _, _| {
                p.installation_id = Uuid::new_v4();
                Ok(())
            })
            .await,
            "REFERENCE_VIOLATION",
        ),
        (
            edit(|p, _, _| {
                p.id = Uuid::new_v4();
                Ok(())
            })
            .await,
            "PROFILE_ID_CHANGED",
        ),
    ] {
        assert_eq!(result.unwrap_err().code, code);
        assert_eq!(db.profiles().await.unwrap(), std::slice::from_ref(&p));
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn parallel_edits_are_not_lost() {
    let (dir, db) = storage().await;
    let p = profile(&db, dir.path(), vec![]).await;
    let mut tasks = Vec::new();
    for n in 0..10 {
        let v = add(&db, &format!("Мод {n}"), &[]).await;
        let (db, id) = (db.clone(), p.id);
        tasks.push(tokio::spawn(async move {
            db.edit_profile(id, |p| p.add_mod(v.mod_id, v.id, true))
                .await
        }));
    }
    for task in tasks {
        task.await.unwrap().unwrap();
    }
    assert_eq!(db.profile(p.id).await.unwrap().mods.len(), 10);
}

#[tokio::test]
async fn overlapping_files_of_enabled_mods() {
    use FileRole::*;
    let (dir, db) = storage().await;
    let a = add(
        &db,
        "А",
        &[
            ("package/Parts/AM_M.dcx", "a", Package),
            ("package/msg/same.dcx", "same", Package),
            ("package/regulation.bin", "a", Package),
            ("extra/readme.txt", "a", Readme),
        ],
    )
    .await;
    let b = add(
        &db,
        "Б",
        &[
            ("package/parts/am_m.DCX", "b", Package),
            ("package/msg/same.dcx", "same", Package),
            ("package/Regulation.BIN", "b", Package),
            ("package/chr/own.dcx", "b", Package),
            ("extra/readme.txt", "b", Readme),
        ],
    )
    .await;
    let mut p = profile(&db, dir.path(), vec![enabled(&b), enabled(&a)]).await;

    let issues = db.analyze_profile(&p).await.unwrap();
    assert_eq!(
        codes(&issues),
        [
            ("MERGE_REQUIRED", Severity::Blocker),
            ("FILE_OVERWRITE", Severity::Warning),
            ("DUPLICATE_FILES", Severity::Info),
        ]
    );
    for issue in &issues {
        assert_eq!(issue.mod_ids, [b.mod_id, a.mod_id], "порядок загрузки");
    }
    assert_eq!(issues[1].files, ["parts/am_m.DCX"]);
    // Победителя ADR 0001 не подтверждает.
    assert!(issues[1].error.message.contains("Порядок не подтверждён"));
    let ui = serde_json::to_value(&issues[1]).unwrap();
    assert_eq!(ui["code"], "FILE_OVERWRITE");
    assert_eq!(ui["detail"], "parts/am_m.DCX");
    assert_eq!(ui["modIds"], json!([b.mod_id, a.mod_id]));

    p.set_enabled(a.mod_id, false).unwrap();
    assert!(db.analyze_profile(&p).await.unwrap().is_empty());
}

#[tokio::test]
async fn dll_names_and_proxies() {
    use FileRole::*;
    let (dir, db) = storage().await;
    let a = add(
        &db,
        "А",
        &[
            ("natives/Mod.dll", "a", Native),
            ("natives/dxgi.dll", "a", Proxy),
        ],
    )
    .await;
    let b = add(
        &db,
        "Б",
        &[
            ("natives/sub/mod.DLL", "b", Native),
            ("natives/DXGI.dll", "b", Proxy),
        ],
    )
    .await;
    let p = profile(&db, dir.path(), vec![enabled(&a)]).await;
    let issues = db.analyze_profile(&p).await.unwrap();
    assert_eq!(codes(&issues), [("PROXY_NOT_LOADED", Severity::Warning)]);
    assert_eq!(issues[0].files, ["natives/dxgi.dll"]);

    let both = Profile {
        mods: vec![enabled(&a), enabled(&b)],
        ..p
    };
    assert_eq!(
        codes(&db.analyze_profile(&both).await.unwrap()),
        [
            ("DUPLICATE_NATIVE", Severity::Blocker),
            ("PROXY_COLLISION", Severity::Blocker),
            ("PROXY_NOT_LOADED", Severity::Warning),
            ("PROXY_NOT_LOADED", Severity::Warning),
        ]
    );
}

#[tokio::test]
async fn declared_dependencies() {
    let (dir, db) = storage().await;
    let (a, b) = (add(&db, "А", &[]).await, add(&db, "Б", &[]).await);
    let mut p = profile(&db, dir.path(), vec![enabled(&a), enabled(&b)]).await;
    use {Relation::*, Severity::*};
    let old = |relation, evidence| Dependency {
        version_label: Some("0.9".into()),
        evidence,
        ..depends(Some(&b), relation)
    };
    for (rule, with_b, without_b) in [
        (
            depends(Some(&b), Required),
            None,
            Some(("MISSING_DEPENDENCY", Blocker)),
        ),
        (
            depends(Some(&b), Optional),
            None,
            Some(("MISSING_DEPENDENCY", Warning)),
        ),
        (
            depends(None, Required),
            Some(("MISSING_DEPENDENCY", Blocker)),
            Some(("MISSING_DEPENDENCY", Blocker)),
        ),
        (
            depends(Some(&b), Incompatible),
            Some(("INCOMPATIBLE_MODS", Blocker)),
            None,
        ),
        (
            old(Required, Evidence::Author),
            Some(("INCOMPATIBLE_VERSION", Blocker)),
            Some(("MISSING_DEPENDENCY", Blocker)),
        ),
        // Догадка не доказывает несовместимость.
        (
            old(Required, Evidence::Heuristic),
            Some(("INCOMPATIBLE_VERSION", Warning)),
            Some(("MISSING_DEPENDENCY", Warning)),
        ),
        // Несовместима только версия 0.9, включена 1.0.
        (old(Incompatible, Evidence::Author), None, None),
    ] {
        db.set_dependencies(a.id, std::slice::from_ref(&rule))
            .await
            .unwrap();
        assert_eq!(
            db.dependencies(a.id).await.unwrap(),
            std::slice::from_ref(&rule)
        );
        for (on, expected) in [(true, with_b), (false, without_b)] {
            p.set_enabled(b.mod_id, on).unwrap();
            let found = codes(&db.analyze_profile(&p).await.unwrap());
            assert_eq!(found, Vec::from_iter(expected), "{rule:?}, включён: {on}");
        }
    }

    let unknown = Dependency {
        mod_id: Some(Uuid::new_v4()),
        ..depends(None, Required)
    };
    let before = db.dependencies(a.id).await.unwrap();
    let error = db.set_dependencies(a.id, &[unknown]).await.unwrap_err();
    assert_eq!(error.code, "REFERENCE_VIOLATION");
    assert_eq!(db.dependencies(a.id).await.unwrap(), before);
}

#[tokio::test]
async fn pinned_engine_cannot_be_replaced() {
    let (dir, db) = storage().await;
    let mut engine = EngineVersion {
        id: Uuid::new_v4(),
        engine: "me3".into(),
        version: "0.14.0".into(),
        target: "linux-amd64".into(),
        artifact_hash: Sha256::of(b"me3"),
        path: dir.path().join("me3"),
        status: EngineStatus::Installed,
    };
    db.save_engine_version(&engine).await.unwrap();
    engine.status = EngineStatus::Damaged;
    engine.path = dir.path().join("другая папка");
    db.save_engine_version(&engine).await.unwrap();
    let newer = EngineVersion {
        version: "0.15.0".into(),
        ..engine.clone()
    };
    let error = db.save_engine_version(&newer).await.unwrap_err();
    assert_eq!(error.code, "ENGINE_VERSION_IMMUTABLE");
    assert_eq!(db.engine_versions().await.unwrap(), [engine]);
}

#[tokio::test]
async fn profile_view_matches_ui_contract() {
    let (dir, db) = storage().await;
    let a = add(&db, "А", &[]).await;
    let mut p = profile(&db, dir.path(), vec![enabled(&a)]).await;
    p.settings = json!({"template": "overhaul", "cover": "ember"});
    db.save_profile(&p).await.unwrap();
    let snapshot = db.create_snapshot(p.id).await.unwrap();

    let views = serde_json::to_value(db.profile_views().await.unwrap()).unwrap();
    let view = &views[0];
    let updated = view["updatedAt"].as_str().unwrap();
    assert!(
        updated.starts_with("20") && updated.ends_with('Z'),
        "{updated}"
    );
    let created = &view["history"][0]["createdAt"];
    assert!(created.as_str().unwrap().ends_with('Z'));
    assert_eq!(
        *view,
        json!({
            "id": p.id,
            "name": "Основной",
            "template": "overhaul",
            "cover": "ember",
            "installationId": p.installation_id,
            "runtimeId": p.runtime_id,
            "engineVersion": null,
            "separateSave": true,
            "profileKind": "modded_vanilla",
            "overhaul": null,
            "mods": [{"modId": a.mod_id, "versionId": a.id, "enabled": true}],
            "updatedAt": updated,
            "history": [{"id": snapshot.id, "createdAt": created, "modCount": 1, "current": true}],
        })
    );
}

/// Замер раздела 12: 100 000 файлов. Числа — в docs/testing/B04.md.
/// `cargo test --release -p er-storage --test profiles -- --ignored --nocapture`
#[tokio::test]
#[ignore = "замер, запускать в release"]
async fn measure_conflicts_on_100k_files() {
    for (count, overlap) in [(20, 10), (100, 10), (2, 50_000)] {
        let (dir, db) = storage().await;
        let per_mod = 100_000 / count;
        let mut mods = Vec::new();
        for m in 0..count {
            let item = new_mod();
            let v = version(item.id, "1.0");
            let files: Vec<_> = (0..per_mod)
                .map(|n| {
                    let owner = if n < overlap {
                        "общий".into()
                    } else {
                        m.to_string()
                    };
                    ModFile {
                        content_hash: Sha256::of(format!("{m}/{n}").as_bytes()),
                        ..file(&format!("package/parts/{owner}/am_m_{n:06}.partsbnd.dcx"))
                    }
                })
                .collect();
            db.add_mod_version(Some(&item), &v, &files).await.unwrap();
            mods.push(enabled(&v));
        }
        let p = profile(&db, dir.path(), mods).await;
        let mut times = Vec::new();
        for _ in 0..21 {
            let start = Instant::now();
            let issues = db.analyze_profile(&p).await.unwrap();
            times.push(start.elapsed());
            assert_eq!(issues.len(), 1);
            assert_eq!(issues[0].files.len(), overlap.min(per_mod));
        }
        let first = times[0];
        times.sort();
        println!(
            "модов {count}, общих путей {overlap}: первый {first:.1?}, медиана {:.1?}, максимум {:.1?}",
            times[10], times[20]
        );
    }
}

#[tokio::test]
async fn dependency_plan_and_impact_use_the_library() {
    let (dir, db) = storage().await;
    let (a, b, c) = (
        add(&db, "А", &[]).await,
        add(&db, "Б", &[]).await,
        add(&db, "В", &[]).await,
    );
    let newer = version(b.mod_id, "2.1");
    db.add_mod_version(None, &newer, &[]).await.unwrap();
    let p = profile(&db, dir.path(), vec![enabled(&a), enabled(&c)]).await;
    let needs_new = Dependency {
        version_range: Some(">=2, <3".into()),
        ..depends(Some(&b), Relation::Required)
    };
    let game = |range: &str| Dependency {
        conditions: vec![Condition::GameVersion {
            range: range.into(),
        }],
        ..depends(Some(&a), Relation::Required)
    };
    db.set_dependencies(a.id, std::slice::from_ref(&needs_new))
        .await
        .unwrap();
    let rule = game(">=1");
    db.set_dependencies(c.id, std::slice::from_ref(&rule))
        .await
        .unwrap();
    assert_eq!(db.dependencies(a.id).await.unwrap(), [needs_new]);
    assert_eq!(db.dependencies(c.id).await.unwrap(), [rule]);
    let error = db.set_dependencies(c.id, &[game("новее")]).await;
    assert_eq!(error.unwrap_err().code, "INVALID_VALUE");

    let plan = db.resolve_dependencies(&p).await.unwrap();
    assert_eq!(
        plan.steps,
        [DependencyStep::Add {
            mod_id: b.mod_id,
            version_id: newer.id
        }]
    );
    assert!(plan.missing.is_empty());
    // План ничего не применил.
    assert_eq!(db.profile(p.id).await.unwrap(), p);
    let json = serde_json::to_value(&plan.steps).unwrap();
    assert_eq!(
        json,
        json!([{ "kind": "add", "modId": b.mod_id, "versionId": newer.id }])
    );

    let hit = db.disable_impact(p.id, a.mod_id).await.unwrap();
    assert_eq!(hit[0].mod_ids, [c.mod_id]);
    assert!(db.disable_impact(p.id, b.mod_id).await.unwrap().is_empty());
    let hit = db.removal_impact(newer.id).await.unwrap();
    assert_eq!(codes(&hit), [("DEPENDENTS_AFFECTED", Severity::Warning)]);
    assert_eq!(hit[0].mod_ids, [a.mod_id]);
    assert!(db.removal_impact(b.id).await.unwrap().is_empty());
}
