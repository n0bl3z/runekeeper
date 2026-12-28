use super::*;
use serde_json::{Value, json};

const PROFILE: &str = r#"profileVersion = "v1"
savefile = "demo.isolated"
savefile_exts = ["sav"]
[[supports]]
game = "er"
since = "1.2"
[[package]]
id = "base"
source = "./../mod"
[[native]]
path = '.\..\mod\dll\light.dll'
"#;

fn profile_fixture(f: &Fixture, folder: bool, text: &str) -> PathBuf {
    let entries = [
        ("box/profiles/plan.me3", text),
        ("box/mod/parts/data", "payload"),
        ("box/mod/dll/light.dll", "fixture"),
    ];
    if !folder {
        return f.archive("demo.zip", &entries);
    }
    let root = f.root.path().join("source");
    for (name, data) in entries {
        let file = root.join(name);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, data).unwrap();
    }
    root
}

#[tokio::test]
async fn relative_paths_stay_in_source_for_zip_and_directory() {
    let f = Fixture::new().await;
    for folder in [false, true] {
        for source in [
            "../../../outside",
            "..\\..\\..\\outside",
            "/tmp/absolute",
            "C:/drive",
            "//server/a",
            "../CON/../mod",
            "../x:stream/../mod",
        ] {
            let text = format!("profileVersion='v1'\n[[packages]]\npath='{source}'");
            let path = profile_fixture(&f, folder, &text);
            assert_ne!(
                f.review(&path, "one").selected().method,
                Method::Me3,
                "{source}"
            );
        }
        let path = profile_fixture(
            &f,
            folder,
            "profileVersion='v1'\n[[packages]]\npath='./../mod/./parts/..'",
        );
        let review = f.review(&path, "one");
        assert_eq!(review.selected().method, Method::Me3);
        assert_eq!(review.selected().components[0].relative_path, "box/mod");
    }
}

#[tokio::test]
async fn singular_tables_package_source_and_game_aliases() {
    let f = Fixture::new().await;
    for game in ["eldenring", "er", "elden-ring", "ELDEN-RING"] {
        let text = format!(
            "profileVersion='v1'\nsupports=[{{game='{game}'}}]\n[[package]]\nid='demo'\nsource='mod'\n[[native]]\npath='a.dll'"
        );
        let zip = f.archive(
            "alias.zip",
            &[("author.me3", &text), ("mod/data", "d"), ("a.dll", "d")],
        );
        let review = f.review(&zip, "alias");
        assert_eq!(review.selected().method, Method::Me3);
        assert_eq!(review.selected().components[0].component_id, "demo");
        assert_eq!(review.selected().components[1].component_id, "a.dll");
        for bad in [
            text.replace("path='a.dll'", "source='a.dll'"),
            text.replace("source='mod'", "source='mod'\npath='mod'"),
        ] {
            let zip = f.archive("bad.zip", &[("bad.me3", &bad)]);
            assert_ne!(f.review(&zip, "bad").selected().method, Method::Me3);
        }
    }
}

#[tokio::test]
async fn save_hint_survives_registry_without_granting_isolation() {
    let f = Fixture::new().await;
    let path = profile_fixture(&f, false, PROFILE);
    let review = f.review(&path, "m");
    let recipe = review.draft();
    let data = serde_json::to_value(&recipe).unwrap();
    assert_eq!(data["save_hint"]["file_name"], "demo.isolated");
    assert_eq!(data["save_hint"]["extensions"], json!(["sav"]));
    assert_eq!(data["save_hint"]["evidence"], "box/profiles/plan.me3");
    assert_eq!(recipe.save_policy, SaveMethod::Unknown);
    RecipeRegistry::save(&f.ws, &recipe).unwrap();
    let again = f.review(&path, "m");
    let draft = again.draft();
    let plan = again
        .plan(draft, Default::default(), f.env().await)
        .unwrap();
    assert!(
        plan.manifest()
            .blockers
            .iter()
            .any(|b| b == "OVERHAUL_SAVE_ISOLATION_UNVERIFIED")
    );
    assert_eq!(plan.manifest().launch, LaunchStrategy::ImportOnly);
    for bad in [
        PROFILE.replace("demo.isolated", "../evil"),
        PROFILE.replace("demo.isolated", "dir/file"),
        PROFILE.replace("\"sav\"", "\"../../x\""),
    ] {
        let path = profile_fixture(&f, false, &bad);
        assert_ne!(f.review(&path, "m").selected().method, Method::Me3);
    }
}

#[tokio::test]
async fn engine_options_are_visible_and_never_executed() {
    let f = Fixture::new().await;
    for mem in ["patch_mem", "mem_patch"] {
        let text = format!(
            r#"profileVersion="v1"
{mem}=true
mem_patch_heap_size=42
disable_arxan=false
debug_properties={{ group={{ count=1 }} }}
supports=[{{game="eldenring",since="1.8"}}]
[[natives]]
path="opt.dll"
optional=true
load_early=true
initializer={{delay={{ms=7}}}}
finalizer="Example"
"#
        );
        let zip = f.archive("flags.zip", &[("author.me3", &text), ("opt.dll", "idle")]);
        let review = f.review(&zip, "flags");
        assert_eq!(review.selected().method, Method::Me3);
        let data = serde_json::to_value(review.selected()).unwrap();
        assert_eq!(data["me3"]["mem_patch"], true);
        assert_eq!(data["me3"]["supports"][0]["since"], "1.8");
        assert_eq!(data["me3"]["natives"][0]["initializer"]["delay"]["ms"], 7);
        assert!(!review.selected().components[0].required);
        let recipe = review.draft();
        let plan = review.plan(recipe, Settings::new(), f.env().await).unwrap();
        assert!(plan.manifest().support.contains(&Support::Unsupported));
    }
}

#[tokio::test]
async fn optional_external_native_can_be_absent_but_required_is_blocking() {
    let f = Fixture::new().await;
    for optional in [true, false] {
        let me3 = format!(
            "profileVersion='v1'\npackages=[{{path='pack'}}]\nnatives=[{{path='ext/x.dll',optional={optional}}}]"
        );
        let zip = f.archive("missing.zip", &[("plan.me3", &me3), ("pack/item", "x")]);
        let review = f.review(&zip, "ext");
        assert_eq!(review.selected().method, Method::Me3);
        let recipe = review.draft();
        let plan = review.plan(recipe, Settings::new(), f.env().await).unwrap();
        let m = plan.manifest();
        assert_eq!(
            m.blockers.iter().any(|b| b.contains("ext/x.dll")),
            !optional
        );
        assert!(m.excluded.iter().any(|n| n == "ext/x.dll"));
        assert!(!m.ordered_components.contains(&"x.dll".to_string()));
    }
}

async fn edit_config(f: &Fixture, name: &str, text: &str, patch: Value) -> String {
    let zip = f.archive("settings.zip", &[("mod/data", "x"), (name, text)]);
    let review = f.review(&zip, "cfg");
    let recipe = review.draft();
    let overrides = serde_json::from_value(json!({(name):patch})).unwrap();
    let plan = review.plan(recipe, overrides, f.env().await).unwrap();
    let done = plan.install(&f.db, "m", "settings", "выбор").await.unwrap();
    let original =
        f.ws.mod_version_dir(done.version.mod_id, done.version.id)
            .join(name);
    assert_eq!(fs::read_to_string(original).unwrap(), text);
    fs::read_to_string(
        f.ws.profile_dir(done.profile.id)
            .join("runtime-workspace")
            .join(name),
    )
    .unwrap()
}

#[tokio::test]
async fn bom_ini_first_section() {
    let f = Fixture::new().await;
    let text = "\u{feff}[Main]\r\ncount=1\r\n";
    assert_eq!(
        edit_config(&f, "mod/a.ini", text, json!({"Main.count":2})).await,
        text.replace("=1", "=2")
    );
}
#[tokio::test]
async fn bom_toml_preserves_comments_crlf_and_spacing() {
    let f = Fixture::new().await;
    let text = "\u{feff}# header\r\n[Main]\r\ncount  =  1 # comment\r\ntitle='keep'";
    assert_eq!(
        edit_config(&f, "mod/a.toml", text, json!({"Main.count":2})).await,
        text.replace("  1", "  2")
    );
}

#[tokio::test]
async fn ini_floats_and_strings_keep_their_context() {
    let f = Fixture::new().await;
    let text = "[Game] ; section\r\nfactor = 1.3  ; ratio\r\nmode = off # note\r\ncolor=#abc123\r\nlabel='old; # value'\r\n";
    let expected = text
        .replace("1.3", "1.75")
        .replace("off", "on")
        .replace("abc123", "ff0044")
        .replace("old; # value", "new");
    assert_eq!(
        edit_config(
            &f,
            "mod/a.ini",
            text,
            json!({"Game.factor":1.75,"Game.mode":"on","Game.color":"#ff0044","Game.label":"new"})
        )
        .await,
        expected
    );
}

#[tokio::test]
async fn toml_floats_and_strings_keep_their_context() {
    let f = Fixture::new().await;
    let text = "# config\n[Game]\nfactor = 1.3  # ratio\nmode='off'\nlabel = \"old\"\nmeta={ x = 1, y = 'keep' }";
    let expected = text
        .replace("1.3", "1.75")
        .replace("off", "on")
        .replace("old", "a\\\"b")
        .replace("x = 1", "x = 2");
    assert_eq!(
        edit_config(
            &f,
            "mod/a.toml",
            text,
            json!({"Game.factor":1.75,"Game.mode":"on","Game.label":"a\"b","Game.meta.x":2})
        )
        .await,
        expected
    );
}

#[tokio::test]
async fn settings_constraints_reject_injection_wrong_type_and_disallowed_value() {
    let f = Fixture::new().await;
    let zip = f.archive(
        "limited.zip",
        &[(
            "mod/a.ini",
            "mode=off\nfactor=1.3\npassword=fixture-secret\n",
        )],
    );
    let mut data = serde_json::to_value(f.review(&zip, "mode").draft()).unwrap();
    data["allowed_values"] = json!({"mod/a.ini":{"mode":["off","on"],"factor":[1.3,1.5]}});
    let recipe = RecipeRegistry::preview(&serde_json::to_vec(&data).unwrap()).unwrap();
    for value in [
        json!({"mode":"other"}),
        json!({"mode":"off\nflag=1"}),
        json!({"factor":-5.0}),
        json!({"mode":true}),
        json!({"password":"new"}),
    ] {
        let user = serde_json::from_value(json!({"mod/a.ini":value})).unwrap();
        assert!(
            f.review(&zip, "mode")
                .plan(recipe.clone(), user, f.env().await)
                .is_err()
        );
    }
    for v in ["one\nkey=bad", "x\0y", "x ; comment", "../../run.sh"] {
        let mut changed = data.clone();
        changed["mandatory"] = json!({"mod/a.ini":{"mode":v}});
        changed["allowed_values"] = json!({});
        assert!(RecipeRegistry::preview(&serde_json::to_vec(&changed).unwrap()).is_err());
    }
    let plan = f
        .review(&zip, "mode")
        .plan(recipe, Settings::new(), f.env().await)
        .unwrap();
    assert!(
        !serde_json::to_string(plan.manifest())
            .unwrap()
            .contains("fixture-secret")
    );
}

#[tokio::test]
async fn metadata_urls_and_unverified_requirements() {
    let f = Fixture::new().await;
    let zip = f.archive("a.zip", &[("mod/data", "x")]);
    let mut data = serde_json::to_value(f.review(&zip, "meta").draft()).unwrap();
    data["source_url"] = json!("https://example.org/files/5?tab=docs&topic_id=111#section");
    RecipeRegistry::preview(&serde_json::to_vec(&data).unwrap()).unwrap();
    for bad in [
        "https://user:pw@example.org",
        "https://example.org/?token=secret",
        "https://example.org/?tab=docs&access_token=secret",
        "file:///tmp/x",
    ] {
        let mut changed = data.clone();
        changed["source_url"] = json!(bad);
        assert!(RecipeRegistry::preview(&serde_json::to_vec(&changed).unwrap()).is_err());
    }
    data["requirements"]["optional_dlc"] = json!(["optional"]);
    data["requirements"]["engine_features"] = json!(["external_feature"]);
    data["requirements"]["game_patches"] = json!(["1.16.1"]);
    let recipe = RecipeRegistry::preview(&serde_json::to_vec(&data).unwrap()).unwrap();
    let plan = f
        .review(&zip, "meta")
        .plan(recipe, Settings::new(), f.env().await)
        .unwrap();
    assert!(!plan.manifest().blockers.iter().any(|b| b.contains("DLC")));
    assert!(
        plan.manifest()
            .blockers
            .iter()
            .any(|b| b.contains("ENGINE_FEATURE"))
    );
    assert!(
        plan.manifest()
            .blockers
            .iter()
            .any(|b| b.contains("GAME_PATCH"))
    );
}

#[tokio::test]
async fn manual_native_save_is_only_a_claim() {
    let f = Fixture::new().await;
    let zip = f.archive("user.zip", &[("mod/item", "x")]);
    let review = f.review(&zip, "user");
    let mut recipe = review.draft();
    recipe.save_policy = SaveMethod::DocumentedNative;
    recipe.save_hint = Some(SaveHint {
        file_name: Some("slot.demo".into()),
        extensions: vec!["demo".into()],
        evidence: "README".into(),
    });
    let plan = review.plan(recipe, Settings::new(), f.env().await).unwrap();
    assert_eq!(plan.manifest().launch, LaunchStrategy::ImportOnly);
    assert!(
        plan.manifest()
            .blockers
            .iter()
            .any(|b| b == "OVERHAUL_SAVE_ISOLATION_UNVERIFIED")
    );
}

#[tokio::test]
async fn escaped_ini_quote_does_not_leave_a_fragment_of_the_previous_value() {
    let f = Fixture::new().await;
    let text = "title = \"name \\\"embedded\\\" text\" ; note\n";
    assert_eq!(
        edit_config(&f, "mod/x.ini", text, json!({"title":"new"})).await,
        "title = \"new\" ; note\n"
    );
}

#[tokio::test]
async fn preflight_checks_private_config_and_library_before_blocking() {
    let f = Fixture::new().await;
    let zip = f.archive(
        "preflight.zip",
        &[
            ("mod/data", "x"),
            ("mod/dll/test.dll", "fixture"),
            ("mod/dll/test.ini", "on=true"),
        ],
    );
    let review = f.review(&zip, "preflight");
    let recipe = review.draft();
    let plan = review.plan(recipe, Settings::new(), f.env().await).unwrap();
    let done = plan
        .install(&f.db, "m", "preflight", "подтверждаю")
        .await
        .unwrap();
    let path =
        f.ws.profile_dir(done.profile.id)
            .join("runtime-workspace/mod/dll/test.ini");
    let initial = er_launch::prepare_launch(&f.db, &f.ws, &done.profile)
        .await
        .unwrap();
    assert!(initial.input.is_none());
    assert!(
        !initial
            .issues
            .iter()
            .any(|i| matches!(i.error.code, "MOD_FILES_MISSING" | "OVERHAUL_CONFIG_DRIFT"))
    );
    fs::write(&path, "on=false").unwrap();
    fs::remove_file(
        f.ws.mod_version_dir(done.version.mod_id, done.version.id)
            .join("mod/dll/test.dll"),
    )
    .unwrap();
    let result = er_launch::prepare_launch(&f.db, &f.ws, &done.profile)
        .await
        .unwrap();
    assert!(result.input.is_none());
    let codes: Vec<_> = result.issues.iter().map(|i| i.error.code).collect();
    assert!(codes.contains(&"OVERHAUL_SAVE_ISOLATION_UNVERIFIED"));
    assert!(codes.contains(&"OVERHAUL_CONFIG_DRIFT"));
    assert!(codes.contains(&"MOD_FILES_MISSING"));
}

#[tokio::test]
async fn setting_precision_and_inline_comments_are_kept() {
    let ini = Fixture::new().await;
    let original = "weight = 1.250 ; note\nname = # comment\n";
    assert_eq!(
        edit_config(
            &ini,
            "mod/config.ini",
            original,
            json!({"weight":2.5,"name":"hero"})
        )
        .await,
        "weight = 2.500 ; note\nname = hero # comment\n"
    );
    let toml = Fixture::new().await;
    assert_eq!(
        edit_config(
            &toml,
            "mod/config.toml",
            "weight=1.250 # ratio",
            json!({"weight":2.5})
        )
        .await,
        "weight=2.500 # ratio"
    );
}

#[tokio::test]
async fn optional_external_dll_in_data_only_recipe() {
    let f = Fixture::new().await;
    let zip = f.archive("opt.zip", &[("mod/item", "x")]);
    let review = f.review(&zip, "external");
    let mut recipe = review.draft();
    let mut addon = component("extra.dll", Role::Native, "external/extra.dll");
    addon.required = false;
    recipe.components.push(addon);
    RecipeRegistry::save(&f.ws, &recipe).unwrap();
    let plan = f
        .review(&zip, "external")
        .plan(recipe, Settings::new(), f.env().await)
        .unwrap();
    assert_eq!(plan.manifest().excluded, ["external/extra.dll"]);
    assert!(
        !plan
            .manifest()
            .blockers
            .iter()
            .any(|b| b.contains("extra.dll"))
    );
}
