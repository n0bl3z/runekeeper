use std::{fs, process::Command};

use er_launch::TestBackend;
use serde_json::{Value, json};

const FIXTURE: &str = include_str!("../fixtures/steam.toml");
const EXPECTED: &str = include_str!("../fixtures/expected.me3");

fn fixture() -> toml::Value {
    toml::from_str(FIXTURE).unwrap()
}

fn plan(input: &toml::Value) -> Value {
    let document = toml::to_string(input).unwrap();
    serde_json::to_value(TestBackend::prepare(&document).unwrap()).unwrap()
}

fn profile(output: &Value) -> toml::Value {
    toml::from_str(output["profile_toml"].as_str().unwrap()).unwrap()
}

#[test]
fn cli_prints_a_plan_without_writing_a_profile() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("Установка 一.toml");
    fs::write(&input, FIXTURE).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_er-launch"))
        .current_dir(dir.path())
        .arg("dry-run")
        .arg(&input)
        .output()
        .unwrap();
    assert!(output.status.success(), "{:?}", output.stderr);
    assert!(output.stderr.is_empty());
    assert_eq!(fs::read_to_string(&input).unwrap(), FIXTURE);
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);

    let p: Value = serde_json::from_slice(&output.stdout).unwrap();
    let bin = "/fixture/Данные Runekeeper/tools/me3/0.14.0/linux-amd64/bin";
    let cwd = "/fixture/Данные Runekeeper/profiles/80c4baa5-5eb2-4bbe-a057-546064b9d212/generated";
    assert_eq!(p["backend"], "test-dry-run");
    assert_eq!(p["program"], format!("{bin}/me3"));
    assert_eq!(p["cwd"], cwd);
    assert_eq!(p["profile_path"], format!("{cwd}/profile.me3"));
    assert_eq!(
        p["argv"],
        json!([
            "--crash-reporting=false",
            "--steam-dir",
            "/fixture/Steam",
            "--windows-binaries-dir",
            format!("{bin}/win64"),
            "launch",
            "--game",
            "eldenring",
            "--exe",
            "/fixture/Игры Steam/ELDEN RING/Game/eldenring.exe",
            "--profile",
            format!("{cwd}/profile.me3"),
            "--online=false"
        ])
    );
    assert_eq!(p["env_overrides"], json!({}));
    assert_eq!(p["profile_toml"], EXPECTED);
    assert_eq!(profile(&p)["savefile"].as_str().unwrap(), p["savefile"]);
    assert_eq!(p, plan(&fixture()));
}

#[test]
fn save_name_depends_only_on_profile_uuid() {
    let mut input = fixture();
    let first = plan(&input);
    input["profile"]["packages"] = toml::Value::Array(vec![]);
    input["profile"]["natives"] = toml::Value::Array(vec![]);
    let empty = plan(&input);
    assert_eq!(first["savefile"], empty["savefile"]);
    assert_eq!(profile(&empty)["start_online"].as_bool(), Some(false));
    input["profile"]["id"] = "cdb473cc-e67b-42f3-aa5c-a709be7c087e".into();
    let second = plan(&input);
    assert_ne!(first["savefile"], second["savefile"]);
    assert_ne!(first["profile_path"], second["profile_path"]);
    assert_ne!(second["savefile"], "ER0000.sl2");
}

#[test]
fn dependencies_follow_fixture_order_and_use_native_file_names() {
    let mut input = fixture();
    input["profile"]["packages"]
        .as_array_mut()
        .unwrap()
        .reverse();
    input["profile"]["natives"]
        .as_array_mut()
        .unwrap()
        .push("/fixture/другая.dll".into());
    let result = profile(&plan(&input));
    for (kind, parent) in [("packages", "patch"), ("natives", "Свет и тень.dll")] {
        let entries = result[kind].as_array().unwrap();
        assert!(entries[0].get("load_after").is_none());
        let dependency = &entries[1]["load_after"][0];
        assert_eq!(dependency["id"].as_str(), Some(parent));
        assert_eq!(dependency["optional"].as_bool(), Some(false));
    }
    assert!(result["natives"][1].get("id").is_none());
}

#[test]
fn quotes_and_shell_characters_stay_inside_one_argument_or_toml_value() {
    let mut input = fixture();
    let path = "/fixture/O'Brien \"Луна\" $HOME & test";
    let exe = format!("{path}/eldenring.exe");
    input["installation"]["exe"] = exe.clone().into();
    input["profile"]["packages"][0]["path"] = path.into();
    let result = plan(&input);
    assert_eq!(result["argv"][9], exe);
    assert_eq!(profile(&result)["packages"][0]["path"].as_str(), Some(path));
}

#[test]
fn rejects_invalid_fixtures_without_fallback() {
    for (from, to, code) in [
        ("0.14.0", "0.15.0", "ENGINE_UNSUPPORTED"),
        ("steam_proton", "wine_custom", "RUNTIME_UNSUPPORTED"),
        ("steam_dir = \"/fixture/Steam\"", "", "RUNTIME_UNSUPPORTED"),
        ("eldenring.exe", "other.exe", "INVALID_GAME_EXE"),
        ("/fixture/Игры", "Игры", "INVALID_PATH"),
        ("/fixture/Steam", "/fixture/../Steam", "INVALID_PATH"),
        ("/fixture/Моды", "/fixture//Моды", "INVALID_PATH"),
        ("Свет и тень.dll", "test.bat", "INVALID_NATIVE"),
        (
            "тень.dll\"",
            "тень.dll\", \"/другой/свет и тень.DLL\"",
            "INVALID_NATIVE",
        ),
        ("\"patch\"", "\"BASE\"", "INVALID_PACKAGE_ID"),
        ("80c4baa5", "invalid", "INVALID_FIXTURE"),
        (
            "80c4baa5-5eb2-4bbe-a057-546064b9d212",
            "00000000-0000-0000-0000-000000000000",
            "INVALID_PROFILE_ID",
        ),
        (
            "[profile]",
            "[profile]\nstart_online = true",
            "INVALID_FIXTURE",
        ),
        (
            "[profile]",
            "[profile]\nsavefile = 'ER0000.sl2'",
            "INVALID_FIXTURE",
        ),
    ] {
        assert!(FIXTURE.contains(from));
        let error = TestBackend::prepare(&FIXTURE.replace(from, to)).unwrap_err();
        assert_eq!(error.code, code, "{from} → {to}");
    }
}

#[test]
fn proton_runs_windows_me3_with_compatdata_parent_and_no_steam_lookup() {
    let mut f = fixture();
    let install = f["installation"].as_table_mut().unwrap();
    install.insert("runtime".into(), "wine_custom".into());
    install.insert("runner".into(), "/fixture/Proton 11/proton".into());
    install.insert("prefix".into(), "/fixture/Копия/pfx".into());
    let result = plan(&f);
    assert_eq!(result["program"], "/fixture/Proton 11/proton");
    assert_eq!(
        result["env_overrides"],
        json!({
            "STEAM_COMPAT_DATA_PATH":"/fixture/Копия",
            "STEAM_COMPAT_CLIENT_INSTALL_PATH":"/fixture/Steam",
            "STEAM_COMPAT_INSTALL_PATH":"/fixture/Игры Steam/ELDEN RING/Game"
        })
    );
    assert_eq!(result["argv"][0], "run");
    assert!(
        result["argv"][1]
            .as_str()
            .unwrap()
            .ends_with("/win64/me3.exe")
    );
    assert!(
        !result["argv"]
            .as_array()
            .unwrap()
            .contains(&json!("--steam-dir"))
    );
}

#[test]
fn wine_has_no_steam_lookup_and_translates_all_me3_paths() {
    let mut f = fixture();
    f["installation"]["runtime"] = "wine_custom".into();
    f["installation"]
        .as_table_mut()
        .unwrap()
        .remove("steam_dir");
    let install = f["installation"].as_table_mut().unwrap();
    install.insert("runner".into(), "/fixture/Proton/files/bin/wine".into());
    install.insert("prefix".into(), "/fixture/我的 префикс".into());
    let result = plan(&f);
    assert_eq!(result["program"], "/fixture/Proton/files/bin/wine");
    assert_eq!(
        result["env_overrides"],
        json!({"WINEPREFIX":"/fixture/我的 префикс"})
    );
    let argv = result["argv"].as_array().unwrap();
    assert!(argv[0].as_str().unwrap().ends_with("/bin/win64/me3.exe"));
    assert!(
        argv.contains(&json!("--online=false")) && argv.contains(&json!("--skip-steam-init=true"))
    );
    assert!(!argv.contains(&json!("--steam-dir")));
    for flag in ["--exe", "--profile"] {
        let at = argv.iter().position(|v| v == flag).unwrap();
        assert!(argv[at + 1].as_str().unwrap().starts_with("Z:/fixture/"));
    }
    let generated = profile(&result);
    for section in ["packages", "natives"] {
        for entry in generated[section].as_array().unwrap() {
            assert!(entry["path"].as_str().unwrap().starts_with("Z:/fixture/"));
        }
    }
}

#[test]
fn cli_rejects_launch_missing_and_malformed_files() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("bad.toml"), "[invalid").unwrap();
    for (args, code) in [
        (["launch", "bad.toml"], "USAGE"),
        (["dry-run", "missing.toml"], "FIXTURE_IO"),
        (["dry-run", "bad.toml"], "INVALID_FIXTURE"),
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_er-launch"))
            .current_dir(dir.path())
            .args(args)
            .output()
            .unwrap();
        assert!(!output.status.success());
        assert!(output.stdout.is_empty());
        let error: Value = serde_json::from_slice(&output.stderr).unwrap();
        assert_eq!(error["code"], code);
        assert_eq!(error["severity"], "BLOCKER");
        assert!(error["fix"].is_string());
    }
}
