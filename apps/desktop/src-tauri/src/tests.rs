use std::{
    fs,
    io::{Cursor, Write},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
};

use er_core::Result;
use er_providers::{LayoutChoice, Progress};
use er_storage::Locations;
use serde_json::{Value, json};
use tauri::{
    WebviewWindowBuilder,
    ipc::{CallbackFn, InvokeBody},
    test::{INVOKE_KEY, get_ipc_response, mock_builder, mock_context, noop_assets},
    webview::InvokeRequest,
};
use uuid::Uuid;
use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

use crate::{
    commands::{App, handler},
    core::{
        Core, InstallModsRequest, InstallRequest, NewProfile, ProfilePatch, SplitMod, Template,
    },
    versions::ChangeInput,
    views::CheckView,
};

/// Искусственные Steam и игра из тестов er-platform.
#[path = "../../../../crates/er-platform/tests/common/mod.rs"]
mod common;
use common::Fixture;

mod overhaul;
#[cfg(target_os = "linux")]
mod play;
mod sources;
mod versions;

/// Поддельная игра видна всем тестам через /proc, поэтому такие тесты и смена версии идут по одному.
static ONE_GAME: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

fn silent(_: Progress) {}
fn quiet(_: &'static str, _: u64, _: u64) {}

fn locations(fixture: &Fixture) -> Locations {
    let root = fixture.root.join("app");
    Locations {
        data: root.join("data"),
        config: root.join("config"),
        cache: root.join("cache"),
        library: root.join("data"),
    }
}

/// Папка для ручной проверки окна: HOME со Steam и игрой, вторая игра и два архива.
/// `RUNEKEEPER_FIXTURE=/tmp/x cargo test -p runekeeper write_fixture -- --ignored`
#[test]
#[ignore = "пишет в папку из RUNEKEEPER_FIXTURE"]
fn write_fixture() {
    let root = PathBuf::from(std::env::var_os("RUNEKEEPER_FIXTURE").unwrap());
    let steam = root.join("home/.local/share/Steam");
    common::steam(&steam, &[&steam]);
    common::game(&steam);
    common::proton(&steam.join("steamapps/common/Proton 9.0"), "proton-9.0-4");
    common::prefix(&steam, "1245620", true);
    common::game_files(&root.join("manual/Game"));
    let first = [
        ("regulation.bin", "a"),
        ("parts/am_m_1010.partsbnd.dcx", "a"),
    ];
    write_zip(&root, "first.zip", &first);
    let second = [
        ("regulation.bin", "b"),
        ("parts/am_m_1010.partsbnd.dcx", "b"),
    ];
    write_zip(&root, "second.zip", &second);
    write_zip(&root, "duskfall.zip", overhaul::DUSKFALL);
    write_7z(&root, "lantern.7z", sources::LANTERN);
    write_7z(&root, "ashen.7z", sources::ASHEN);
    for (path, text) in sources::LOOSE {
        common::write(root.join("loose-mod").join(path), text);
    }
    for (path, text) in sources::CROWD {
        common::write(root.join("crowd").join(path), text);
    }
    fs::write(root.join("packed.rar"), b"Rar!\x1A\x07\x01\x00").unwrap();
    fs::write(root.join("danger.json"), sources::recipe(&root, "../saves")).unwrap();
    fs::write(
        root.join("recipe.json"),
        sources::recipe(&root, sources::PACK),
    )
    .unwrap();
    for (path, text) in overhaul::HOLLOW {
        common::write(root.join("hollow-crown").join(path), text);
    }
}

#[cfg(target_os = "linux")]
async fn open(fixture: &Fixture) -> Result<Core> {
    Core::open(locations(fixture), fixture.sources()).await
}

/// Вне Linux приложение не видит процессы и закрывает всё, что требует закрытой игры.
/// Пустой список открывает тестам эти операции: файлы, версии, откат.
#[cfg(not(target_os = "linux"))]
async fn open(fixture: &Fixture) -> Result<Core> {
    let mut core = Core::open(locations(fixture), fixture.sources()).await?;
    core.launcher = er_launch::Launcher::new(core.workspace.clone(), core.db.clone())
        .with_process_source(std::sync::Arc::new(NoProcesses));
    Ok(core)
}

#[cfg(not(target_os = "linux"))]
#[derive(Debug)]
struct NoProcesses;

#[cfg(not(target_os = "linux"))]
impl er_launch::ProcessSource for NoProcesses {
    fn pids(&self) -> std::io::Result<Vec<u32>> {
        Ok(Vec::new())
    }
}

/// Настоящее поведение Windows: без списка процессов игра не считается закрытой.
#[cfg(windows)]
#[tokio::test]
async fn windows_cannot_confirm_the_game_is_closed() {
    let _one = ONE_GAME.lock().await;
    let fixture = installed();
    let core = Core::open(locations(&fixture), fixture.sources())
        .await
        .unwrap();
    let id = profile(&core, "П").await.unwrap();
    let checks = core.analyze_profile(id, quiet).await.unwrap();
    assert_eq!(codes(&checks, "game"), ["GAME_STATE_UNKNOWN"]);
}

/// Steam с игрой, Proton и prefix.
fn installed() -> Fixture {
    let fixture = Fixture::new();
    let steam = fixture.steam();
    common::steam(&steam, &[&steam]);
    common::game(&steam);
    common::proton(&steam.join("steamapps/common/Proton 9.0"), "proton-9.0-4");
    common::prefix(&steam, "1245620", true);
    fixture
}

fn zip(fixture: &Fixture, name: &str, files: &[(&str, &str)]) -> PathBuf {
    write_zip(&fixture.root, name, files)
}

fn write_zip(dir: &Path, name: &str, files: &[(&str, &str)]) -> PathBuf {
    let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
    for (path, text) in files {
        writer.start_file(*path, options).unwrap();
        writer.write_all(text.as_bytes()).unwrap();
    }
    let path = dir.join(name);
    fs::write(&path, writer.finish().unwrap().into_inner()).unwrap();
    path
}

fn write_7z(dir: &Path, name: &str, files: &[(&str, &str)]) -> PathBuf {
    let path = dir.join(name);
    let mut writer = sevenz_rust2::ArchiveWriter::create(&path).unwrap();
    for (name, text) in files {
        let entry = sevenz_rust2::ArchiveEntry::new_file(name);
        writer
            .push_archive_entry(entry, Some(text.as_bytes()))
            .unwrap();
    }
    writer.finish().unwrap();
    path
}

fn request(name: &str, layout: LayoutChoice) -> InstallRequest {
    InstallRequest {
        layout,
        mod_id: None,
        name: name.into(),
        version: "1.0".into(),
    }
}

async fn install(core: &Core, path: &Path, name: &str) -> (Uuid, Uuid) {
    let archive = core.add_archive(path.into());
    let view = core.inspect_archive(archive, silent).await.unwrap();
    let request = request(name, view.recommended.unwrap());
    let done = core.install_mod(archive, request, silent).await.unwrap();
    (done.mod_id, done.version_id)
}

async fn profile(core: &Core, name: &str) -> Result<Uuid> {
    let input = NewProfile {
        name: name.into(),
        template: Template::Coop,
        installation_id: core.discover().await?.installations[0].id,
        runtime_id: core.runtimes().await?[0].id,
        separate_save: true,
    };
    core.create_profile(input).await
}

fn codes(checks: &[CheckView], section: &str) -> Vec<&'static str> {
    let check = checks.iter().find(|c| c.id == section).unwrap();
    check.issues.iter().map(|i| i.code).collect()
}

#[tokio::test]
async fn first_run_to_conflict_survives_restart() {
    let _one = ONE_GAME.lock().await;
    let fixture = installed();
    let core = open(&fixture).await.unwrap();
    assert!(core.installations().await.unwrap().is_empty());
    let id = profile(&core, " Основной ").await.unwrap();

    let runtime = core.runtimes().await.unwrap().remove(0);
    let expected = if cfg!(windows) {
        "Windows"
    } else {
        "Proton 9.0"
    };
    assert_eq!(runtime.name, expected);
    // Повторный поиск не размножает уже сохранённую среду.
    core.discover().await.unwrap();
    let runtimes = core.runtimes().await.unwrap();
    assert_eq!(runtimes.iter().filter(|r| r.id == runtime.id).count(), 1);
    assert_eq!(
        runtimes.iter().filter(|r| r.name == runtime.name).count(),
        1
    );

    let first = zip(
        &fixture,
        "a.zip",
        &[("regulation.bin", "a"), ("parts/x", "a")],
    );
    let second = zip(
        &fixture,
        "b.zip",
        &[("regulation.bin", "b"), ("parts/y", "b")],
    );
    let (a, a1) = install(&core, &first, "А").await;
    core.set_profile_mod(id, a, a1).await.unwrap();

    let archive = core.add_archive(second);
    let view = core.inspect_archive(archive, silent).await.unwrap();
    assert_eq!(view.suggested_name, "b");
    let choice = view.recommended.unwrap();
    let plan = core.preview_install(archive, &choice, None, Some(id));
    let plan = plan.await.unwrap();
    assert_eq!(
        plan.items[0].target.as_deref(),
        Some("package/regulation.bin")
    );
    assert_eq!(plan.collisions[0].code, "MERGE_REQUIRED");
    let done = core.install_mod(archive, request("Б", choice), silent);
    let done = done.await.unwrap();
    let b = done.mod_id;
    core.set_profile_mod(id, b, done.version_id).await.unwrap();
    core.set_load_order(id, &[b, a]).await.unwrap();

    let checks = core.analyze_profile(id, quiet).await.unwrap();
    assert_eq!(codes(&checks, "conflicts"), ["MERGE_REQUIRED"]);
    assert_eq!(codes(&checks, "folder"), [""; 0]);
    assert_eq!(codes(&checks, "engine"), ["ENGINE_NOT_SELECTED"]);
    assert_eq!(codes(&checks, "game"), [""; 0]);
    assert!(codes(&checks, "runtime").contains(&"LAUNCH_NOT_VERIFIED"));
    core.set_mod_enabled(id, a, false).await.unwrap();
    let other = profile(&core, "А раньше по алфавиту").await.unwrap();
    core.close().await;

    let core = open(&fixture).await.unwrap();
    let list = core.profiles().await.unwrap();
    assert_eq!(list.active_id, Some(id));
    let saved = list.profiles.iter().find(|p| p.id == id).unwrap();
    assert_eq!(saved.name, "Основной");
    assert_eq!(saved.template.as_deref(), Some("coop"));
    let mods: Vec<_> = saved.mods.iter().map(|m| (m.mod_id, m.enabled)).collect();
    assert_eq!(mods, [(b, true), (a, false)]);
    assert_eq!(core.mods().await.unwrap().len(), 2);
    let checks = core.analyze_profile(id, quiet).await.unwrap();
    assert_eq!(codes(&checks, "conflicts"), [""; 0]);

    core.remove_profile(id).await.unwrap();
    assert_eq!(core.profiles().await.unwrap().active_id, Some(other));
}

async fn switch(core: &Core, id: Uuid, mod_id: Uuid, version_id: Uuid) {
    let change = ChangeInput::Set { mod_id, version_id };
    let plan = core.plan_change(id, change, quiet).await.unwrap();
    assert!(!plan.blocked, "{:?}", plan.checks);
    core.apply_change(id, plan.id, quiet).await.unwrap();
}

#[tokio::test]
async fn versions_switch_in_place_and_profile_rules_hold() {
    let _one = ONE_GAME.lock().await;
    let fixture = installed();
    let core = open(&fixture).await.unwrap();
    let id = profile(&core, "П").await.unwrap();
    let path = zip(&fixture, "a.zip", &[("parts/x", "1")]);
    let (a, v1) = install(&core, &path, "А").await;
    core.set_profile_mod(id, a, v1).await.unwrap();
    core.set_mod_enabled(id, a, false).await.unwrap();

    let archive = core.add_archive(zip(&fixture, "a2.zip", &[("parts/x", "2")]));
    let layout = core.inspect_archive(archive, silent).await.unwrap();
    let mut next = request("", layout.recommended.unwrap());
    next.mod_id = Some(a);
    let code = |r: Result<_>| r.err().unwrap().code;
    // Метка 1.0 занята: архив остаётся выбранным, можно исправить и повторить.
    let clash = InstallRequest {
        mod_id: Some(a),
        ..request("", next.layout.clone())
    };
    assert_eq!(
        code(core.install_mod(archive, clash, silent).await),
        "ALREADY_EXISTS"
    );
    next.version = "2.0".into();
    let v2 = core.install_mod(archive, next, silent).await.unwrap();
    // Другую версию молча не поставить: нужен план и снимок.
    let silent_switch = core.set_profile_mod(id, a, v2.version_id).await;
    assert_eq!(silent_switch.unwrap_err().code, "VERSION_PLAN_REQUIRED");
    switch(&core, id, a, v2.version_id).await;
    let list = core.profiles().await.unwrap();
    assert_eq!(list.profiles[0].mods.len(), 1);
    assert_eq!(list.profiles[0].mods[0].version_id, v2.version_id);
    assert!(!list.profiles[0].mods[0].enabled);

    // Повтор архива ничего не ставит заново.
    let again = core.add_archive(path);
    let view = core.inspect_archive(again, silent).await.unwrap();
    assert_eq!(view.installed[0].mod_id, a);
    let done = core
        .install_mod(again, request("Копия", view.recommended.unwrap()), silent)
        .await
        .unwrap();
    assert!(done.already_installed);
    assert_eq!(core.mods().await.unwrap().len(), 1);

    let patch = ProfilePatch {
        separate_save: Some(false),
        ..Default::default()
    };
    core.update_profile(id, patch).await.unwrap();
    let on = core.set_mod_enabled(id, a, true).await;
    assert_eq!(on.unwrap_err().code, "VANILLA_HAS_MODS");
    assert_eq!(
        profile(&core, "п").await.unwrap_err().code,
        "PROFILE_NAME_TAKEN"
    );
    core.remove_profile_mod(id, a).await.unwrap();
    assert!(core.profiles().await.unwrap().profiles[0].mods.is_empty());
}

#[tokio::test]
async fn cancelled_import_leaves_nothing_and_can_be_repeated() {
    let fixture = installed();
    let core = Arc::new(open(&fixture).await.unwrap());
    let archive = core.add_archive(zip(&fixture, "a.zip", &[("parts/x", "1")]));
    let empty = LayoutChoice::default();
    let missing = core.preview_install(archive, &empty, None, None);
    assert_eq!(missing.await.unwrap_err().code, "ARCHIVE_NOT_INSPECTED");
    let layout = core.inspect_archive(archive, silent).await.unwrap();
    let layout = layout.recommended.unwrap();

    let calls = Arc::new(AtomicUsize::new(0));
    let (seen, stop) = (calls.clone(), core.clone());
    let cancel = move |_| {
        seen.fetch_add(1, Ordering::Relaxed);
        stop.cancel_task(archive).unwrap();
    };
    let result = core.install_mod(archive, request("А", layout.clone()), cancel);
    assert_eq!(result.await.unwrap_err().code, "CANCELLED");
    assert_eq!(calls.load(Ordering::Relaxed), 1);
    assert!(core.mods().await.unwrap().is_empty());
    let mods = locations(&fixture).library.join("mods");
    assert_eq!(fs::read_dir(mods).unwrap().count(), 0);

    let result = core.install_mod(archive, request("А", layout), silent);
    assert!(!result.await.unwrap().already_installed);
    core.discard_archive(archive);
    assert_eq!(
        core.cancel_task(archive).unwrap_err().code,
        "ARCHIVE_NOT_SELECTED"
    );
}

#[tokio::test]
async fn missing_game_is_reported_and_recovers() {
    let _one = ONE_GAME.lock().await;
    let fixture = installed();
    let core = open(&fixture).await.unwrap();
    let id = profile(&core, "П").await.unwrap();
    let game = PathBuf::from(&core.installations().await.unwrap()[0].path);
    let hidden = game.with_extension("away");
    fs::rename(&game, &hidden).unwrap();
    let checks = core.analyze_profile(id, quiet).await.unwrap();
    assert_eq!(codes(&checks, "game"), ["GAME_NOT_FOUND"]);
    assert_eq!(core.installations().await.unwrap()[0].status, "missing");
    fs::rename(&hidden, &game).unwrap();
    let checks = core.analyze_profile(id, quiet).await.unwrap();
    assert_eq!(codes(&checks, "game"), [""; 0]);

    let empty = fixture.root.join("пусто");
    fs::create_dir(&empty).unwrap();
    let error = core.add_installation(empty).await.err().unwrap();
    assert_eq!(error.code, "GAME_NOT_FOUND");
}

#[tokio::test]
async fn broken_settings_are_kept_aside() {
    let fixture = Fixture::new();
    let config = locations(&fixture).config;
    common::write(config.join("settings.json"), "{ не JSON");
    let core = open(&fixture).await.unwrap();
    assert_eq!(core.notices[0].code, "SETTINGS_INVALID");
    let kept = fs::read_to_string(config.join("settings.invalid.json")).unwrap();
    assert_eq!(kept, "{ не JSON");
}

fn ipc_request(cmd: &str, args: Value) -> InvokeRequest {
    InvokeRequest {
        cmd: cmd.into(),
        callback: CallbackFn(0),
        error: CallbackFn(1),
        // Адрес окна в Windows другой, чужой адрес Tauri отклоняет до команды.
        url: if cfg!(windows) {
            "http://tauri.localhost"
        } else {
            "tauri://localhost"
        }
        .parse()
        .unwrap(),
        body: InvokeBody::Json(args),
        headers: Default::default(),
        invoke_key: INVOKE_KEY.into(),
    }
}

/// Те же команды через IPC: имена, аргументы и структура ошибки.
#[test]
fn ipc_returns_structured_errors_and_reopens_after_repair() {
    let fixture = installed();
    let places = (locations(&fixture), fixture.sources());
    let db = places.0.data.join("db/launcher.sqlite");
    common::write(&db, "это не база данных, а просто текст");

    let app = mock_builder()
        .manage(App::new(move || Ok(places.clone())))
        .invoke_handler(handler())
        .build(mock_context(noop_assets()))
        .unwrap();
    let window = WebviewWindowBuilder::new(&app, "main", Default::default())
        .build()
        .unwrap();
    let call = |cmd: &str, args: Value| {
        let request = ipc_request(cmd, args);
        get_ipc_response(&window, request).map(|body| body.deserialize::<Value>().unwrap())
    };

    let error = call("get_app_info", json!({})).unwrap_err();
    assert_eq!(error["code"], "DB_CORRUPT");
    assert_eq!(error["severity"], "BLOCKER");
    assert!(
        error["detail"]
            .as_str()
            .unwrap()
            .contains("launcher.sqlite")
    );
    assert!(error["fix"].is_string());
    let kept = fs::read_to_string(&db).unwrap();
    assert!(kept.starts_with("это не база"), "файл не тронут");

    fs::remove_file(&db).unwrap();
    let info = call("get_app_info", json!({})).unwrap();
    let ready = [
        "install",
        "filePicker",
        "wine",
        "launch",
        "saves",
        "engine",
        "logs",
        "rollback",
        "snapshotRemoval",
        "report",
        "folderImport",
        "safeMode",
        #[cfg(target_os = "linux")]
        "ownProxy",
    ];
    assert_eq!(info["features"], json!(ready));
    assert_eq!(info["finished"], json!([]));
    for (cmd, args) in [
        ("get_engine", json!({})),
        ("list_sessions", json!({})),
        ("recover_session", json!({})),
        ("list_backups", json!({})),
        ("plan_retention", json!({})),
        ("update_settings", json!({ "patch": { "backupLimit": 3 } })),
    ] {
        call(cmd, args).unwrap();
    }
    assert_eq!(call("get_settings", json!({})).unwrap()["backupLimit"], 3);
    let error = call("update_settings", json!({ "patch": { "backupLimit": 0 } })).unwrap_err();
    assert_eq!(error["code"], "INVALID_VALUE");
    let found = call("discover_installations", json!({})).unwrap();
    let game = &found["installations"][0]["id"];
    let runtime = &call("list_runtimes", json!({})).unwrap()[0]["id"];
    let input = json!({ "name": "П", "template": "empty", "installationId": game,
        "runtimeId": runtime, "separateSave": true });
    let id = call("create_profile", json!({ "input": input })).unwrap();
    let request = json!({ "profileId": id, "accountRef": null, "confirmFirstCopy": false });
    let found = call("preflight", json!({ "request": request })).unwrap();
    assert!(found["plan"].is_null());
    let checks = found["checks"].as_array().unwrap();
    let engine = checks.iter().find(|c| c["code"] == "ENGINE_NOT_SELECTED");
    assert_eq!(engine.unwrap()["actions"][0], "install_engine");
    let error = call("start_session", json!({ "request": request })).unwrap_err();
    assert_eq!(error["severity"], "BLOCKER");
    assert!(call("get_session_log", json!({ "profileId": id })).unwrap()["lines"].is_array());
    let order = json!({ "profileId": id, "modIds": [Uuid::new_v4()] });
    let error = call("set_load_order", order).unwrap_err();
    assert_eq!(error["code"], "LOAD_ORDER_INVALID");
    let error = call("inspect_archive", json!({ "id": Uuid::new_v4() })).unwrap_err();
    assert_eq!(error["code"], "ARCHIVE_NOT_SELECTED");
    // Путь вместо номера архива не проходит разбор аргументов.
    let error = call("inspect_archive", json!({ "id": "/etc/passwd" })).unwrap_err();
    assert!(error.is_string());
}

#[tokio::test]
async fn unusable_data_folder_is_reported() {
    let fixture = Fixture::new();
    common::write(fixture.root.join("app"), "файл вместо папки");
    assert_eq!(open(&fixture).await.err().unwrap().code, "WORKSPACE_IO");
}

/// C04-REVIEW, пункт 7: после переноса из Core::open прерванный импорт убирает первая команда окна,
/// и при повторном вызове (перезагрузка окна) ничего не ломается.
#[test]
fn first_command_cleans_interrupted_import() {
    let fixture = installed();
    let places = (locations(&fixture), fixture.sources());
    let staging = er_storage::Workspace::open(places.0.clone())
        .unwrap()
        .staging_dir();
    let job = staging.join(format!("import-{}_{}", Uuid::new_v4(), Uuid::new_v4()));
    common::write(job.join("half"), "x");
    let app = mock_builder()
        .manage(App::new(move || Ok(places.clone())))
        .invoke_handler(handler())
        .build(mock_context(noop_assets()))
        .unwrap();
    let window = WebviewWindowBuilder::new(&app, "main", Default::default())
        .build()
        .unwrap();
    for expected in [1, 0] {
        let request = ipc_request("get_app_info", json!({}));
        let info = get_ipc_response(&window, request).unwrap();
        let info = info.deserialize::<Value>().unwrap();
        assert_eq!(info["recovered"], expected);
        assert!(!job.exists());
    }
}
