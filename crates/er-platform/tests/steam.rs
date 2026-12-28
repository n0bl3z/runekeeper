//! Поиск в искусственном Steam. Пути и диски Linux.
#![cfg(unix)]
mod common;

use std::{fs, os::unix::fs::symlink};

use common::*;
use er_core::{InstallationStatus as Status, RuntimeKind, Severity, SourceKind};
use er_platform::{Discovery, FLATPAK, Sources, discover, wine_prefix, wine_runner};

fn scan(sources: &Sources) -> Discovery {
    discover(sources, &[], &[])
}

fn codes(found: &Discovery) -> Vec<&str> {
    found.issues.iter().map(|issue| issue.code).collect()
}

#[test]
fn finds_games_in_every_library_once() {
    let fx = Fixture::new();
    let (ssd, sd) = (
        fx.root.join("Диск с играми"),
        fx.root.join("run/media/SD \"1\""),
    );
    steam(&fx.steam(), &[&fx.steam(), &ssd]);
    // Второй файл Steam добавляет ещё одну библиотеку и повторяет первую.
    let old = format!(
        r#""LibraryFolders" {{ "TimeNextStatsReport" "1" "1" "{}" "2" "{}" }}"#,
        ssd.display(),
        sd.to_str().unwrap().replace('"', "\\\"")
    );
    write(fx.steam().join("config/libraryfolders.vdf"), old);
    let roots = [game(&ssd), game(&sd)];
    fs::create_dir_all(fx.home().join(".steam")).unwrap();
    symlink(fx.steam(), fx.home().join(".steam/steam")).unwrap();
    symlink(fx.steam(), fx.home().join(".steam/root")).unwrap();

    let found = scan(&fx.sources());
    assert_eq!(codes(&found), [""; 0]);
    assert_eq!(found.clients.len(), 1);
    assert_eq!(found.clients[0].libraries, [fx.steam(), ssd.clone(), sd]);
    let games: Vec<_> = found
        .installations
        .iter()
        .map(|f| &f.installation)
        .collect();
    assert_eq!(games.len(), 2);
    for (game, root) in games.iter().zip(&roots) {
        assert_eq!(&game.game_root, root);
        assert_eq!(game.source_kind, SourceKind::Steam);
        assert_eq!(game.steam_app_id, Some(1_245_620));
        assert_eq!(game.status, Status::Detected);
    }
    assert_eq!(games[0].steam_library, Some(ssd));
}

#[test]
fn flatpak_paths_are_mapped_from_the_sandbox() {
    let fx = Fixture::new();
    let sandbox = fx.home().join(".var/app/com.valvesoftware.Steam");
    let dir = sandbox.join(".local/share/Steam");
    // Так эти пути видит Steam внутри песочницы.
    steam(&dir, &[&fx.steam(), &fx.home().join("Игры")]);
    let root = game(&sandbox.join("Игры"));
    let tool = fx.root.join("system-tools");
    proton(&tool.join("GE"), "ge-1");
    write(
        tool.join("GE/compatibilitytool.vdf"),
        r#""compatibilitytools" { "compat_tools" { "GE" { "install_path" "." } } }"#,
    );
    let local = proton(&dir.join("steamapps/common/Proton 11.0"), "proton-11.0-3");
    let mut sources = fx.sources();
    sources.tool_dirs = vec![tool];

    let found = scan(&sources);
    assert_eq!(codes(&found), [""; 0]);
    assert!(found.clients[0].flatpak);
    assert_eq!(found.installations[0].installation.game_root, root);
    assert_eq!(
        found.runners.len(),
        1,
        "системный Proton не виден во Flatpak"
    );
    let runner = &found.runners[0];
    assert_eq!(runner.path, Some(local));
    assert_eq!(runner.status, Status::Experimental);
    let runtime = runner.runtime(None).unwrap();
    assert!(runtime.capabilities.contains(FLATPAK));
    if cfg!(target_os = "linux") {
        let result = found.assess(&found.installations[0].installation, &runtime);
        assert_eq!(result.status, Status::Experimental);
        assert!(
            result
                .reasons
                .iter()
                .any(|r| r.code == "FLATPAK_EXPERIMENTAL")
        );
    }
}

#[test]
fn broken_steam_files_are_reported_and_do_not_stop_the_search() {
    let fx = Fixture::new();
    let gone = fx.root.join("отключённый диск");
    steam(&fx.steam(), &[&fx.steam(), &gone]);
    write(
        fx.steam().join("config/libraryfolders.vdf"),
        "\"libraryfolders\" { \"0\" {",
    );
    game(&fx.steam());
    let found = scan(&fx.sources());
    assert_eq!(found.installations.len(), 1);
    assert_eq!(
        codes(&found),
        ["STEAM_LIBRARY_UNAVAILABLE", "STEAM_LIBRARIES_UNKNOWN"]
    );
    assert!(found.issues.iter().all(|i| i.severity == Severity::Warning));

    let manifest = fx.steam().join("steamapps/appmanifest_1245620.acf");
    for text in [
        "\"AppState\" { \"appid\"".to_owned(),
        String::new(),
        "\0\0\0\0".into(),
        acf("../../..", 4),
        acf("/etc", 4),
        acf("ELDEN RING", 4).replace("1245620", "570"),
    ] {
        write(&manifest, &text);
        let found = scan(&fx.sources());
        assert!(found.installations.is_empty(), "{text}");
        assert!(codes(&found).contains(&"APPMANIFEST_BROKEN"), "{text}");
    }

    write(&manifest, acf("ELDEN RING", 1026));
    let found = scan(&fx.sources());
    assert_eq!(found.installations[0].issues[0].code, "GAME_UPDATE_PENDING");

    fs::remove_dir_all(fx.steam().join("steamapps/common")).unwrap();
    let found = scan(&fx.sources());
    assert!(found.installations.is_empty());
    assert!(codes(&found).contains(&"GAME_NOT_FOUND"));
}

#[test]
fn no_steam_is_a_clear_state() {
    let fx = Fixture::new();
    let found = scan(&fx.sources());
    assert_eq!(codes(&found), ["STEAM_NOT_FOUND"]);
    assert!(found.installations.is_empty() && found.clients.is_empty());
}

#[test]
fn runners_and_prefixes_are_candidates_from_all_libraries() {
    let fx = Fixture::new();
    let lib = fx.root.join("Вторая библиотека");
    steam(&fx.steam(), &[&fx.steam(), &lib]);
    game(&lib);
    let first = prefix(&fx.steam(), "1245620", false);
    let second = prefix(&lib, "1245620", true);
    let shortcut = prefix(&lib, "3000000000", true);
    prefix(&lib, "730", false);
    prefix(&lib, "мусор", true);
    let wine = fx.home().join(".wine");
    fs::create_dir_all(wine.join("drive_c")).unwrap();

    let stock = proton(&lib.join("steamapps/common/Proton 11.0"), "proton-11.0-3");
    // Steam Linux Runtime тоже инструмент, но не Proton.
    write(
        lib.join("steamapps/common/SteamLinuxRuntime_4/toolmanifest.vdf"),
        "",
    );
    let tools = fx.steam().join("compatibilitytools.d");
    let custom = proton(&tools.join("GE/files"), "GE-Proton11-1");
    write(
        tools.join("GE/compatibilitytool.vdf"),
        r#""compatibilitytools" { "compat_tools" { "GE" { "install_path" "files" "display_name" "GE Proton" } } }"#,
    );
    write(tools.join("broken/compatibilitytool.vdf"), "\"compat");
    write(fx.root.join("bin/wine"), "");
    let mut sources = fx.sources();
    sources.path_dirs = vec![fx.root.join("пусто"), fx.root.join("bin")];

    let found = scan(&sources);
    assert_eq!(codes(&found), ["TOOL_MANIFEST_BROKEN"]);
    let paths: Vec<_> = found.prefixes.iter().map(|p| p.path.clone()).collect();
    assert_eq!(paths, [first, second, shortcut, wine]);
    assert_eq!(
        found.prefixes[1].proton_version.as_deref(),
        Some("11.0-100")
    );
    let game_data: Vec<_> = found.prefixes.iter().map(|p| p.has_game_data).collect();
    assert_eq!(game_data, [false, true, true, false]);

    let runners: Vec<_> = found
        .runners
        .iter()
        .map(|r| (r.name.as_str(), r.path.clone().unwrap()))
        .collect();
    assert_eq!(
        runners,
        [
            ("Proton 11.0", stock),
            ("GE Proton", custom),
            ("Wine", fx.root.join("bin/wine")),
        ]
    );
    assert_eq!(found.runners[0].version.as_deref(), Some("proton-11.0-3"));
    assert_eq!(found.runners[0].issues[0].code, "STEAM_RUNTIME_MISSING");
    assert!(found.runtimes.is_empty(), "среда не выбирается сама");

    write(
        lib.join("steamapps/appmanifest_4183110.acf"),
        r#""AppState" { "appid" "4183110" "name" "Steam Linux Runtime 4.0" }"#,
    );
    let found = scan(&sources);
    let proton = &found.runners[0];
    assert!(proton.issues.is_empty());
    assert_eq!(
        proton.steam_runtime.as_deref(),
        Some("Steam Linux Runtime 4.0")
    );

    // Чужой prefix не подставляется, Wine без prefix не собирается.
    let wine = &found.runners[2];
    for result in [
        proton.runtime(Some(&found.prefixes[3])),
        wine.runtime(Some(&found.prefixes[0])),
        wine.runtime(None),
    ] {
        assert_eq!(result.unwrap_err().code, "RUNTIME_PREFIX_MISMATCH");
    }

    let game = &found.installations[0].installation;
    let runtime = proton.runtime(Some(&found.prefixes[1])).unwrap();
    assert_eq!(runtime.kind, RuntimeKind::SteamProton);
    let result = found.assess(game, &runtime);
    assert_eq!(result.status, Status::Supported);
    let reasons: Vec<_> = result.reasons.iter().map(|r| r.code).collect();
    assert_eq!(
        reasons,
        [
            "RUNNER_CHOSEN_BY_STEAM",
            "MULTIPLE_PREFIXES",
            "LAUNCH_NOT_VERIFIED"
        ]
    );
    let runtime = wine.runtime(Some(&found.prefixes[3])).unwrap();
    // В фикстуре пустой drive_c и неисполняемый файл. Это кандидат, запускать его нельзя.
    assert_eq!(found.assess(game, &runtime).status, Status::Unsupported);
}

#[test]
fn manual_game_needs_registered_steam_game_for_proton() {
    let fx = Fixture::new();
    steam(&fx.steam(), &[&fx.steam()]);
    proton(
        &fx.steam().join("steamapps/common/Proton 11.0"),
        "proton-11.0-3",
    );
    let root = fx.root.join("Копия");
    game_files(&root);
    let manual = er_platform::inspect(&root).unwrap().installation;

    let found = discover(&fx.sources(), std::slice::from_ref(&manual), &[]);
    let runtime = found.runners[0].runtime(None).unwrap();
    let result = found.assess(&manual, &runtime);
    assert_eq!(result.status, Status::Unsupported);
    assert_eq!(result.reasons[0].code, "STEAM_GAME_REQUIRED");

    game(&fx.steam());
    let found = discover(&fx.sources(), std::slice::from_ref(&manual), &[]);
    assert_eq!(found.assess(&manual, &runtime).status, Status::Experimental);

    let mut lost = runtime.clone();
    lost.runner_path = Some(fx.root.join("нет/proton"));
    let result = found.assess(&manual, &lost);
    assert_eq!(result.status, Status::Missing);
    assert_eq!(result.reasons[0].code, "RUNTIME_MISSING");
}

#[test]
fn manual_wine_is_checked() {
    let fx = Fixture::new();
    fs::create_dir_all(&fx.root).unwrap();
    assert_eq!(wine_prefix(&fx.root).unwrap_err().code, "PREFIX_NOT_FOUND");
    assert_eq!(wine_runner(&fx.root).unwrap_err().code, "RUNNER_NOT_FOUND");
}

#[cfg(target_os = "linux")]
#[test]
fn wine_requires_an_executable_and_a_ready_prefix_with_correct_drives() {
    use std::fs;
    use std::os::unix::fs::{PermissionsExt, symlink};
    let tmp = tempfile::tempdir().unwrap();
    let p = tmp.path().canonicalize().unwrap();
    for dir in ["drive_c/users", "dosdevices"] {
        fs::create_dir_all(p.join(dir)).unwrap();
    }
    let exe = p.join("wine");
    fs::write(&exe, b"").unwrap();
    let r = wine_runner(&exe)
        .unwrap()
        .runtime(Some(&wine_prefix(&p).unwrap()))
        .unwrap();
    let check = || er_platform::check_wine(&r);
    assert_eq!(check().unwrap_err().code, "RUNTIME_UNSUPPORTED");
    fs::set_permissions(&exe, fs::Permissions::from_mode(0o700)).unwrap();
    assert_eq!(check().unwrap_err().code, "PREFIX_MISMATCH");
    let embedded = p.join("files/bin/wine");
    fs::create_dir_all(embedded.parent().unwrap()).unwrap();
    fs::copy(&exe, &embedded).unwrap();
    fs::write(p.join("proton"), "").unwrap();
    let mut old = r.clone();
    old.runner_path = Some(embedded);
    assert_eq!(
        er_platform::check_wine(&old).unwrap_err().code,
        "RUNTIME_UNSUPPORTED"
    );
    fs::write(p.join("system.reg"), "#arch=win64\n").unwrap();
    fs::write(p.join("user.reg"), "").unwrap();
    symlink("../drive_c", p.join("dosdevices/c:")).unwrap();
    symlink(&p, p.join("dosdevices/z:")).unwrap();
    assert_eq!(check().unwrap_err().code, "PREFIX_MISMATCH");
    fs::remove_file(p.join("dosdevices/z:")).unwrap();
    symlink("/", p.join("dosdevices/z:")).unwrap();
    check().unwrap();
    fs::write(p.join("system.reg"), "#arch=win32\n").unwrap();
    assert_eq!(check().unwrap_err().code, "PREFIX_MISMATCH");
}
