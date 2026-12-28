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

#[tokio::test]
async fn interrupted_snapshot_removal_recovers_before_and_after_commit_without_touching_mod_files()
{
    use er_core::{
        Classification, ContentKind, Evidence, GameInstallation, InstallationStatus,
        LaunchStrategy, ModFile, Profile, Provenance, Runtime, RuntimeKind, Sha256, SourceKind,
    };
    use er_storage::GameRevision;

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

    let game_root = root.join("Game");
    fs::create_dir_all(&game_root).unwrap();
    let exe_path = game_root.join("eldenring.exe");
    fs::write(&exe_path, "exe").unwrap();
    let inst = GameInstallation {
        id: uuid::Uuid::new_v4(),
        game_id: "eldenring".into(),
        source_kind: SourceKind::Steam,
        exe_path,
        game_root,
        display_name: "Elden Ring".into(),
        version: Some("1.16.1".into()),
        exe_hash: None,
        regulation_hash: None,
        steam_library: None,
        steam_app_id: Some(1245620),
        status: InstallationStatus::Detected,
    };
    db.save_installation(&inst).await.unwrap();
    let rt = Runtime {
        id: uuid::Uuid::new_v4(),
        kind: RuntimeKind::SteamProton,
        runner_path: None,
        runner_version: None,
        prefix_path: None,
        work_dir: None,
        steam_dir: None,
        steam_runtime: None,
        capabilities: Default::default(),
    };
    db.save_runtime(&rt).await.unwrap();

    let base_mod = er_core::Mod {
        classification: Classification {
            content_kind: ContentKind::Overhaul,
            provenance: Some(Provenance {
                source: Evidence::User,
                basis: "тест".into(),
            }),
        },
        id: uuid::Uuid::new_v4(),
        name: "Основа".into(),
        author: None,
        provider: er_core::Provider::Local,
        provider_game: None,
        provider_mod_id: None,
        source_url: None,
        created_at: 1,
    };
    let v1 = er_core::ModVersion {
        id: uuid::Uuid::new_v4(),
        mod_id: base_mod.id,
        version_label: "1.0".into(),
        provider_file_id: None,
        archive_hash: None,
        manifest: serde_json::json!({}),
        installed_at: 1,
        compatibility: er_core::Compatibility::Unknown,
    };
    let v2 = er_core::ModVersion {
        id: uuid::Uuid::new_v4(),
        version_label: "2.0".into(),
        installed_at: 2,
        ..v1.clone()
    };
    base_mod.validate().unwrap();
    let mod_file = ModFile {
        original_path: "mod.bin".into(),
        managed_path: "package/mod.bin".into(),
        content_hash: Sha256::of(b"payload-v1"),
        size: 10,
        role: er_core::FileRole::Package,
    };
    db.add_mod_version(Some(&base_mod), &v1, std::slice::from_ref(&mod_file))
        .await
        .unwrap();
    db.add_mod_version(None, &v2, &[]).await.unwrap();
    let v1_dir = ws.mod_version_dir(base_mod.id, v1.id);
    fs::create_dir_all(v1_dir.join("package")).unwrap();
    fs::write(v1_dir.join("package/mod.bin"), b"payload-v1").unwrap();

    let slot_old = Sha256::of(b"old-slot").to_string();
    let slot_cur = Sha256::of(b"cur-slot").to_string();
    let mut before =
        Profile::new_overhaul("Сборка", inst.id, rt.id, &v1, LaunchStrategy::ImportOnly);
    before.settings = serde_json::json!({
        "managed": {},
        "config_slot": slot_old,
    });
    db.save_profile(&before).await.unwrap();

    let profile_dir = ws.profile_dir(before.id);
    let old_slot_dir = profile_dir.join(format!("runtime-{slot_old}"));
    let cur_slot_dir = profile_dir.join(format!("runtime-{slot_cur}"));
    let kept_dir = profile_dir.join(format!("changed-config-{}", uuid::Uuid::new_v4()));
    for dir in [&old_slot_dir, &cur_slot_dir, &kept_dir] {
        fs::create_dir_all(dir).unwrap();
        fs::write(dir.join("mod.ini"), "scale=1").unwrap();
    }

    let mut after = before.clone();
    after.overhaul.as_mut().unwrap().version_id = v2.id;
    // Следующая версия импортирована без рецепта.
    after.settings = serde_json::json!({});
    let snap = db
        .commit_version_change(
            &before,
            &after,
            &GameRevision {
                version: Some("1.16.1".into()),
                regulation_hash: None,
            },
        )
        .await
        .unwrap();

    // 1. Живая файловая блокировка сессии запрещает удаление снимка.
    let locks = ws.locations().data.join("locks");
    fs::create_dir_all(&locks).unwrap();
    let ready = plan_snapshot_removal(&ws, &db, before.id, snap.id)
        .await
        .unwrap();
    let session_lock = fs::File::create(locks.join(format!("session-{}.lock", inst.id))).unwrap();
    session_lock.try_lock().unwrap();
    let locked_plan = plan_snapshot_removal(&ws, &db, before.id, snap.id)
        .await
        .unwrap();
    assert_eq!(locked_plan.blocker.unwrap().code, "SESSION_ACTIVE");
    assert_eq!(
        remove_snapshot(&ws, &db, &ready).await.unwrap_err().code,
        "SESSION_ACTIVE"
    );
    session_lock.unlock().unwrap();
    drop(session_lock);

    // 2. Прерывание ДО фиксации в БД: журнал есть, снимок ещё в БД -> recover не стирает слот.
    let job = ws
        .staging_dir()
        .join(format!("snapshot-{}_{}", before.id, snap.id));
    fs::create_dir_all(&job).unwrap();
    fs::write(job.join("slot"), format!("runtime-{slot_old}")).unwrap();
    assert_eq!(recover(&ws, &db).await.unwrap(), 1);
    assert!(!job.exists());
    assert!(old_slot_dir.exists());
    assert_eq!(db.snapshots(before.id).await.unwrap().len(), 1);

    // 3. Прерывание ПОСЛЕ фиксации. Оставляем журнал, как при завершении процесса до уборки.
    assert!(ready.removable());
    assert_eq!(ready.freed_versions.len(), 1);
    fs::create_dir(&job).unwrap();
    fs::write(job.join("slot"), ready.orphan_config_slot.as_ref().unwrap()).unwrap();
    db.commit_snapshot_removal(&ready).await.unwrap();
    db.close().await;
    let db = Storage::open(&ws.db_path()).await.unwrap();
    assert!(db.snapshots(before.id).await.unwrap().is_empty());
    assert!(old_slot_dir.exists());
    assert_eq!(recover(&ws, &db).await.unwrap(), 1);
    assert_eq!(recover(&ws, &db).await.unwrap(), 0);
    assert!(!old_slot_dir.exists(), "старый слот настроек не убран");
    assert!(cur_slot_dir.exists(), "текущий слот настроек задет");
    assert!(kept_dir.exists(), "отложенная копия changed-config задета");
    assert_eq!(
        fs::read(v1_dir.join("package/mod.bin")).unwrap(),
        b"payload-v1",
        "файлы мода не должны удаляться автоматически вместе со снимком"
    );
    assert!(db.plan_removal(v1.id).await.unwrap().removable());
}
