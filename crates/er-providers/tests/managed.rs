//! Синтетические релизы. Ни игровой каталог, ни внешние процессы не нужны.
#[path = "managed/author.rs"]
mod author;
#[path = "../../er-storage/tests/common/mod.rs"]
mod common;
use er_core::{LaunchStrategy, Profile, Sha256, managed::*};
use er_providers::{Limits, Progress, Stage, managed::*, recover};
use er_storage::{Locations, Storage, Workspace};
use std::{
    fs,
    io::Write,
    ops::ControlFlow,
    path::{Path, PathBuf},
};
use tempfile::TempDir;
use uuid::Uuid;
use zip::{ZipWriter, write::SimpleFileOptions};

struct Fixture {
    root: TempDir,
    ws: Workspace,
    db: Storage,
    profile: Profile,
}

fn keep(_: Progress) -> ControlFlow<()> {
    ControlFlow::Continue(())
}
const INI: &str = "包装/奇妙/params.ini";
const TOML: &str = "包装/奇妙/second.toml";
const BASE: &str = "包装/奇妙/one";
const PATCH: &str = "包装/奇妙/two";
fn component(id: &str, role: Role, path: &str) -> Component {
    Component {
        component_id: id.into(),
        role,
        relative_path: path.into(),
        required: true,
        source_evidence: "Выбрано в мастере".into(),
        hash: None,
        load_before: vec![],
        load_after: vec![],
    }
}

fn settings(key: &str, value: i64) -> Settings {
    [(INI.into(), [(key.into(), Scalar::Integer(value))].into())].into()
}

impl Fixture {
    async fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let data = root.path().join("data");
        let ws = Workspace::open(Locations {
            library: data.clone(),
            data,
            cache: root.path().join("cache"),
            config: root.path().join("config"),
        })
        .unwrap();
        let db = Storage::open(&ws.db_path()).await.unwrap();
        let profile = common::profile(&db, root.path(), vec![]).await;
        Self {
            root,
            ws,
            db,
            profile,
        }
    }
    async fn env(&self) -> Environment {
        Environment::load(
            &self.db,
            self.profile.installation_id,
            self.profile.runtime_id,
            None,
        )
        .await
        .unwrap()
    }
    fn archive(&self, name: &str, files: &[(&str, &str)]) -> PathBuf {
        let path = self.root.path().join(name);
        let mut zip = ZipWriter::new(fs::File::create(&path).unwrap());
        for (name, data) in files {
            zip.start_file(
                *name,
                SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored),
            )
            .unwrap();
            zip.write_all(data.as_bytes()).unwrap();
        }
        zip.finish().unwrap();
        path
    }
    fn large(&self, name: &str) -> PathBuf {
        self.archive(
            name,
            &[
                ("包装/奇妙/one/regulation.bin", name),
                ("包装/奇妙/one/msg/en.txt", "abc"),
                ("包装/奇妙/two/msg/en.txt", "xyz"),
                ("包装/奇妙/one/event/test", "same"),
                ("包装/奇妙/two/event/test", "same"),
                ("包装/奇妙/one/parts/large", &"x".repeat(2 << 20)),
                ("包装/奇妙/two/data", "unique"),
                (INI, "[game]\nscale=2\nlimit=99\nkeep=true\n"),
                (TOML, "[options]\nflag = false\n"),
                ("setup.EXE", "ignored"),
                ("start.bat", "unused.me3"),
                ("run.sh", "exit 1"),
                ("install.ps1", "ignored"),
            ],
        )
    }
    fn inspect(&self, path: &Path) -> Inspection {
        inspect(&self.ws, path, Limits::default(), keep).unwrap()
    }
    fn review(&self, path: &Path, id: &str) -> Review {
        let inspection = self.inspect(path);
        let release = Release {
            provider: "new-Σ-provider".into(),
            game: "eldenring".into(),
            mod_id: id.into(),
            file_id: "🗝".into(),
            version: "r5".into(),
            hash: inspection.inventory().hash,
        };
        inspection
            .review(
                release,
                &RecipeRegistry::open(&self.ws).unwrap(),
                &Signals::default(),
                None,
            )
            .unwrap()
    }
}

fn manual(review: &Review) -> Recipe {
    let mut recipe = review.draft();
    let mut patch = component("patch", Role::Package, PATCH);
    patch.load_after.push("base".into());
    recipe.components = vec![
        patch,
        component("base", Role::Package, BASE),
        component("config", Role::Config, INI),
        component("toml", Role::Config, TOML),
    ];
    recipe.mandatory = settings("game.limit", 7);
    recipe.requirements.game_versions.push("1.16.1".into());
    recipe
        .requirements
        .runtimes
        .push(er_core::RuntimeKind::SteamProton);
    recipe
}

#[tokio::test]
async fn unknown_to_two_profiles_and_another_release_only_by_data() {
    let f = Fixture::new().await;
    let archive = f.large("!!!.zip");
    let review = f.review(&archive, "first");
    assert!(
        review
            .assessment()
            .evidence
            .iter()
            .any(|s| s == "start.bat: .me3")
    );
    assert_eq!(review.selected().method, Method::Heuristic);
    let recipe = manual(&review);
    let mut user = settings("game.scale", 5);
    user.insert(
        TOML.into(),
        [("options.flag".into(), Scalar::Boolean(true))].into(),
    );
    let plan = review.plan(recipe, user, f.env().await).unwrap();
    let m = plan.manifest();
    assert_eq!(m.ordered_components, ["base", "patch", "config", "toml"]);
    assert_eq!(m.collisions.len(), 2);
    assert!(m.collisions.iter().any(|c| c.identical));
    assert!(
        m.collisions
            .iter()
            .any(|c| !c.identical && c.winner == "patch")
    );
    assert_eq!(m.excluded.len(), 4);
    assert!(matches!(m.diff[INI]["game.limit"].source, Layer::Mandatory));
    assert!(matches!(m.diff[INI]["game.scale"].source, Layer::User));
    assert!(matches!(m.diff[INI]["game.keep"].source, Layer::Author));
    assert_eq!(m.launch, LaunchStrategy::ImportOnly);
    assert!(
        m.blockers
            .iter()
            .any(|s| s == "OVERHAUL_SAVE_ISOLATION_UNVERIFIED")
    );
    assert!(!m.support.contains(&Support::Verified));
    assert!(m.support.contains(&Support::Configured));
    let first = plan
        .install(&f.db, "⸘ ٩ 月", "А", "Основа, подтверждаю")
        .await
        .unwrap();
    let recipe = &first.manifest.recipe;
    RecipeRegistry::save(&f.ws, recipe).unwrap();
    let review = f.review(&archive, "first");
    assert_eq!(review.selected().method, Method::Recipe);
    let second = review
        .plan(
            review_recipe(&f.ws, &recipe.release),
            Default::default(),
            f.env().await,
        )
        .unwrap()
        .install(&f.db, "⸘ ٩ 月", "Б", "Подтверждаю")
        .await
        .unwrap();
    assert!(second.reused);
    assert_eq!(first.version.id, second.version.id);
    let private = |p: &Profile| f.ws.profile_dir(p.id).join("runtime-workspace");
    let file = private(&first.profile).join(INI);
    assert!(
        fs::read_to_string(&file)
            .unwrap()
            .contains("scale=5\nlimit=7")
    );
    assert!(
        fs::read_to_string(private(&first.profile).join(TOML))
            .unwrap()
            .contains("flag = true")
    );
    let original = f.ws.mod_version_dir(first.version.mod_id, first.version.id);
    assert!(!original.join("setup.EXE").exists());
    fs::write(file, "changed").unwrap();
    assert!(
        fs::read_to_string(original.join(INI))
            .unwrap()
            .contains("limit=99")
    );
    assert!(
        fs::read_to_string(private(&second.profile).join(INI))
            .unwrap()
            .contains("scale=2\nlimit=7")
    );
    assert_eq!(f.db.profile(first.profile.id).await.unwrap(), first.profile);
    let other = f.large("other.zip");
    let draft = f.review(&other, "second");
    assert_eq!(draft.selected().method, Method::Heuristic);
    let mut data = serde_json::to_value(recipe).unwrap();
    data["release"] = serde_json::to_value(draft.draft().release).unwrap();
    for c in data["components"].as_array_mut().unwrap() {
        c["hash"] = serde_json::Value::Null;
    }
    let from_data = RecipeRegistry::preview(&serde_json::to_vec(&data).unwrap()).unwrap();
    RecipeRegistry::save(&f.ws, &from_data).unwrap();
    let review = f.review(&other, "second");
    assert_eq!(review.selected().method, Method::Recipe);
    let rebuilt = review.draft();
    let third = review
        .plan(rebuilt, Default::default(), f.env().await)
        .unwrap()
        .install(&f.db, "⸘ ٩ 月", "В", "Подтверждаю")
        .await
        .unwrap();
    assert_ne!(third.version.mod_id, first.version.mod_id);
    assert_eq!(f.db.mods().await.unwrap().len(), 2);
    let mut bad = first.profile.clone();
    bad.mods.push(common::enabled(&third.version));
    assert_eq!(
        f.db.save_profile(&bad).await.unwrap_err().code,
        "OVERHAUL_BASE_CONFLICT"
    );
    assert_eq!(
        f.db.profile(second.profile.id).await.unwrap(),
        second.profile
    );
    let addon = common::new_mod();
    let v = common::version(addon.id, "x");
    f.db.add_mod_version(Some(&addon), &v, &[common::file("package/regulation.bin")])
        .await
        .unwrap();
    let mut p = first.profile;
    p.mods.push(common::enabled(&v));
    let issues = f.db.analyze_profile(&p).await.unwrap();
    assert!(issues.iter().any(|i| i.error.code == "MERGE_REQUIRED"));
    assert!(
        issues
            .iter()
            .any(|i| i.error.code == "OVERHAUL_ADDON_UNKNOWN")
    );
}

fn review_recipe(ws: &Workspace, release: &Release) -> Recipe {
    match RecipeRegistry::open(ws).unwrap().lookup(release) {
        Lookup::Exact {
            origin: Origin::User,
            recipe,
        } => *recipe,
        _ => panic!(),
    }
}

const ME3: &str = r#"profileVersion = "v1"
start_online = false
supports = [{ game = "eldenring" }]
packages = [{ id="two", path="b", load_after=[{id="one", optional=false}] }, { id="one", path="a" }]
natives = [{ path="dll/opt.dll" }]
"#;
const ME2: &str = r#"[modengine]
external_dlls = ['dll\opt.dll']
[extension.mod_loader]
enabled = true
mods = [{enabled=true,name="first",path="a"},{enabled=false,name="other",path="b"}]
"#;
#[tokio::test]
async fn priority_folder_and_author_recipe_disagreement() {
    let f = Fixture::new().await;
    let files = [
        ("nest/profile.me3", ME3),
        ("nest/config.toml", ME2),
        ("nest/a/item", "a"),
        ("nest/b/item", "b"),
        ("nest/dll/opt.dll", "no code"),
    ];
    let zip = f.archive("profile.zip", &files);
    let review = f.review(&zip, "m");
    assert_eq!(review.selected().method, Method::Me3);
    let draft = review.draft();
    let plan = review
        .plan(draft, Default::default(), f.env().await)
        .unwrap();
    assert_eq!(
        plan.manifest().ordered_components,
        ["one", "two", "opt.dll"]
    );
    let mut bad = plan.manifest().recipe.clone();
    bad.components[0].relative_path = "nest/c".into();
    RecipeRegistry::save(&f.ws, &bad).unwrap();
    let review = f.review(&zip, "m");
    assert!(!review.differences().is_empty());
    let draft = review.draft();
    assert_eq!(
        review
            .plan(draft, Default::default(), f.env().await)
            .err()
            .unwrap()
            .code,
        "OVERHAUL_CONFIG_CONFLICT"
    );
    let folder = f.root.path().join("folder");
    for (path, text) in files {
        let path = folder.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    let review = f.review(&folder, "m");
    assert_eq!(
        review.selected().components,
        plan.manifest().discovery.components
    );
    fs::remove_file(folder.join("nest/profile.me3")).unwrap();
    let review = f.review(&folder, "m");
    assert_eq!(review.selected().method, Method::Me2);
    assert_eq!(review.selected().components.len(), 2);
    assert_eq!(
        review.selected().components[1].relative_path,
        "nest/dll/opt.dll"
    );
    let draft = review.draft();
    let done = review
        .plan(draft, Default::default(), f.env().await)
        .unwrap()
        .install(&f.db, "Folder", "Folder", "Основа")
        .await
        .unwrap();
    assert_eq!(
        done.profile.overhaul.unwrap().launch_strategy,
        LaunchStrategy::ImportOnly
    );
}

#[tokio::test]
async fn unknown_fields_and_unsupported_steps_never_grant_play() {
    let f = Fixture::new().await;
    let zip = f.archive(
        "a.zip",
        &[
            ("bad.me3", "profileVersion='v1'\nrequired_future=true"),
            ("config.toml", ME2),
            ("a/item", "abc"),
            ("dll/opt.dll", "idle"),
        ],
    );
    let review = f.review(&zip, "test");
    assert_eq!(review.selected().method, Method::Me2);
    assert!(
        review
            .selected()
            .blockers
            .iter()
            .any(|s| s.contains("required_future"))
    );
    let mut recipe = review.draft();
    recipe.requirements.unsupported_step = Some("Требуется генерация ресурсов".into());
    recipe.save_policy = SaveMethod::DocumentedNative;
    recipe.verification = Verification::Reported;
    let plan = review
        .plan(recipe, Default::default(), f.env().await)
        .unwrap();
    let m = plan.manifest();
    assert!(m.support.contains(&Support::Unsupported));
    assert!(m.support.contains(&Support::ImportOnly));
    assert!(!m.support.contains(&Support::Verified));
    assert!(m.blockers.iter().any(|b| b.contains("генерация")));
    assert!(plan.install(&f.db, "X", "Y", " ").await.is_err());
    assert!(f.db.mods().await.unwrap().is_empty());
}

#[tokio::test]
async fn registry_strict_identity_schema_graph_and_settings() {
    let f = Fixture::new().await;
    let zip = f.large("test.zip");
    let recipe = manual(&f.review(&zip, "m"));
    RecipeRegistry::save(&f.ws, &recipe).unwrap();
    let registry = RecipeRegistry::open(&f.ws).unwrap();
    for key in ["file_id", "version", "hash", "mod_id", "provider", "game"] {
        let mut value = serde_json::to_value(&recipe.release).unwrap();
        value[key] = if key == "hash" {
            serde_json::json!(Sha256::of(b"changed"))
        } else {
            serde_json::json!("different")
        };
        let result = registry.lookup(&serde_json::from_value(value).unwrap());
        if matches!(key, "file_id" | "version" | "hash") {
            assert!(matches!(result, Lookup::Outdated));
        } else {
            assert!(matches!(result, Lookup::Missing));
        }
    }
    let mut data = serde_json::to_value(&recipe).unwrap();
    let rejected = |d: &serde_json::Value| {
        assert!(
            RecipeRegistry::preview(&serde_json::to_vec(d).unwrap()).is_err(),
            "{d}"
        )
    };
    for (key, value) in [
        ("command", serde_json::json!("sh")),
        ("verification", serde_json::json!("verified")),
        ("schema_version", serde_json::json!(9)),
    ] {
        let mut changed = data.clone();
        changed[key] = value;
        rejected(&changed);
    }
    for path in [
        "../bad", "X:/bad", "a\\b", "/bad", "CON", "a.cmd", "x.EXE", "b.Bat", "x.sh", "x.ps1",
        "x.py", "m.dll",
    ] {
        let mut changed = data.clone();
        changed["components"][0]["relative_path"] = serde_json::json!(path);
        rejected(&changed);
    }
    data["components"][0]["execute"] = serde_json::json!("cmd");
    rejected(&data);
    let mut cyclic = recipe.clone();
    cyclic.components[1].load_after.push("patch".into());
    rejected(&serde_json::to_value(cyclic).unwrap());
    let err = f
        .review(&zip, "m")
        .plan(recipe, settings("game.limit", 5), f.env().await)
        .err()
        .unwrap();
    assert_eq!(err.code, "OVERHAUL_SETTING_CONFLICT");
}

#[tokio::test]
async fn interrupted_full_rollback_and_recovery() {
    let f = Fixture::new().await;
    let zip = f.large("test.zip");
    let limits = Limits {
        min_free: u64::MAX,
        ..Default::default()
    };
    assert_eq!(
        inspect(&f.ws, &zip, limits, keep).err().unwrap().code,
        "DISK_FULL"
    );
    assert_eq!(
        inspect(&f.ws, &zip, Limits::default(), |p| {
            if p.stage == Stage::Extracting && p.done > 0 {
                ControlFlow::Break(())
            } else {
                keep(p)
            }
        })
        .err()
        .unwrap()
        .code,
        "CANCELLED"
    );
    let bad = f.archive("bad.zip", &[("../bad", "unsafe")]);
    assert!(inspect(&f.ws, &bad, Limits::default(), keep).is_err());
    let review = f.review(&zip, "m");
    let recipe = manual(&review);
    let plan = review
        .plan(recipe, Default::default(), f.env().await)
        .unwrap();
    assert_eq!(recover(&f.ws, &f.db).await.unwrap(), 0);
    let error = plan
        .install(&f.db, "X", &f.profile.name, "Подтверждаю")
        .await
        .err()
        .unwrap();
    assert_eq!(error.code, "PROFILE_NAME_TAKEN");
    assert!(f.db.mods().await.unwrap().is_empty());
    assert_eq!(
        f.db.profiles().await.unwrap(),
        std::slice::from_ref(&f.profile)
    );
    assert_eq!(
        fs::read_dir(f.ws.locations().library.join("mods"))
            .unwrap()
            .count(),
        0
    );
    let (m, v, p) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
    let dead =
        f.ws.staging_dir()
            .join(format!("inspect-{}", Uuid::new_v4()));
    fs::create_dir(&dead).unwrap();
    fs::write(
        dead.join("intent"),
        serde_json::json!({"profile":p,"new_version":[m,v]}).to_string(),
    )
    .unwrap();
    fs::create_dir_all(f.ws.profile_dir(p).join("runtime-workspace")).unwrap();
    fs::create_dir_all(f.ws.mod_version_dir(m, v)).unwrap();
    assert_eq!(recover(&f.ws, &f.db).await.unwrap(), 1);
    assert_eq!(recover(&f.ws, &f.db).await.unwrap(), 0);
    assert!(!f.ws.mod_version_dir(m, v).exists());
    assert!(!f.ws.profile_dir(p).exists());
}

#[cfg(unix)]
#[tokio::test]
async fn folder_links_rejected() {
    let f = Fixture::new().await;
    let root = f.root.path().join("source");
    fs::create_dir(&root).unwrap();
    let outside = f.root.path().join("outside");
    fs::write(&outside, "private").unwrap();
    let link = root.join("link");
    std::os::unix::fs::symlink(&outside, &link).unwrap();
    assert!(inspect(&f.ws, &root, Limits::default(), keep).is_err());
    fs::remove_file(&link).unwrap();
    fs::hard_link(&outside, &link).unwrap();
    assert!(inspect(&f.ws, &root, Limits::default(), keep).is_err());
}

#[tokio::test]
async fn tamper_after_preview_and_after_install() {
    let f = Fixture::new().await;
    let zip = f.archive("small.zip", &[("mod/regulation.bin", "abc")]);
    let review = f.review(&zip, "sample");
    let recipe = review.draft();
    let plan = review
        .plan(recipe.clone(), Default::default(), f.env().await)
        .unwrap();
    let job = fs::read_dir(f.ws.staging_dir())
        .unwrap()
        .map(|d| d.unwrap().path())
        .find(|p| p.is_dir())
        .unwrap();
    fs::write(job.join("payload/mod/regulation.bin"), "xyz").unwrap();
    assert_eq!(
        plan.install(&f.db, "a", "a", "подтверждаю")
            .await
            .err()
            .unwrap()
            .code,
        "ARCHIVE_CHANGED"
    );
    let done = f
        .review(&zip, "sample")
        .plan(recipe.clone(), Default::default(), f.env().await)
        .unwrap()
        .install(&f.db, "a", "a", "подтверждаю")
        .await
        .unwrap();
    RecipeRegistry::save(&f.ws, &done.manifest.recipe).unwrap();
    let installed =
        f.ws.mod_version_dir(done.version.mod_id, done.version.id)
            .join("mod/regulation.bin");
    fs::write(&installed, "xyz").unwrap();
    let review = f.review(&zip, "sample");
    let draft = review.draft();
    let plan = review
        .plan(draft, Default::default(), f.env().await)
        .unwrap();
    assert_eq!(
        plan.install(&f.db, "a", "b", "подтверждаю")
            .await
            .err()
            .unwrap()
            .code,
        "ARCHIVE_CHANGED"
    );
    assert_eq!(fs::read_to_string(installed).unwrap(), "xyz");
    let changed = f.archive("small.zip", &[("mod/regulation.bin", "def")]);
    let review = f.review(&changed, "sample");
    assert_eq!(review.selected().method, Method::Heuristic);
    let draft = review.draft();
    let plan = review
        .plan(draft, Default::default(), f.env().await)
        .unwrap();
    assert!(plan.manifest().support.contains(&Support::Outdated));
    assert!(plan.install(&f.db, "a", "c", "подтверждаю").await.is_err());
    assert_eq!(f.db.profiles().await.unwrap().len(), 2);
}

#[tokio::test]
async fn local_unknown_structure_manual_selection_and_adjacent_config() {
    let f = Fixture::new().await;
    let zip = f.archive(
        "unnamed.zip",
        &[("x/y/z/a.dat", "raw"), ("x/y/z/flags.ini", "on=true\n")],
    );
    let inspection = f.inspect(&zip);
    let release = Release {
        provider: "local".into(),
        game: "eldenring".into(),
        mod_id: Uuid::new_v4().to_string(),
        file_id: "local-artifact".into(),
        version: "1".into(),
        hash: inspection.inventory().hash,
    };
    let review = inspection
        .review(
            release.clone(),
            &RecipeRegistry::default(),
            &Signals::default(),
            None,
        )
        .unwrap();
    assert_eq!(review.assessment().classification, Classification::Unknown);
    let mut recipe = review.draft();
    recipe.components = vec![component("opaque", Role::Package, "x/y/z")];
    let plan = review
        .plan(recipe, Default::default(), f.env().await)
        .unwrap();
    let done = plan.install(&f.db, "🌒", "А", "Мой выбор").await.unwrap();
    assert_eq!(
        fs::read_to_string(
            f.ws.profile_dir(done.profile.id)
                .join("runtime-workspace/x/y/z/flags.ini")
        )
        .unwrap(),
        "on=true\n"
    );
    RecipeRegistry::save(&f.ws, &done.manifest.recipe).unwrap();
    let again = f
        .inspect(&zip)
        .review(
            release,
            &RecipeRegistry::open(&f.ws).unwrap(),
            &Signals::default(),
            None,
        )
        .unwrap();
    assert_eq!(again.selected().method, Method::Recipe);
}

#[tokio::test]
async fn variant_requires_a_choice_and_author_stays_first_on_reuse() {
    let f = Fixture::new().await;
    let zip = f.archive(
        "variants.zip",
        &[
            ("mod/regulation.bin", "data"),
            ("a.me3", "profileVersion='v1'\npackages=[{path='mod'}]"),
            (
                "b.me3",
                "profileVersion='v1'\npackages=[{id='b',path='mod'}]",
            ),
        ],
    );
    let inspection = f.inspect(&zip);
    let release = Release {
        provider: "fixture".into(),
        game: "eldenring".into(),
        mod_id: "uuid".into(),
        file_id: "alt".into(),
        version: "1".into(),
        hash: inspection.inventory().hash,
    };
    assert_eq!(
        inspection
            .review(
                release.clone(),
                &RecipeRegistry::default(),
                &Signals::default(),
                None
            )
            .err()
            .unwrap()
            .code,
        "OVERHAUL_VARIANT_REQUIRED"
    );
    for pass in 0..2 {
        let review = f
            .inspect(&zip)
            .review(
                release.clone(),
                &RecipeRegistry::open(&f.ws).unwrap(),
                &Signals::default(),
                Some("b.me3"),
            )
            .unwrap();
        assert_eq!(review.selected().method, Method::Me3);
        let recipe = review.draft();
        let plan = review
            .plan(recipe, Default::default(), f.env().await)
            .unwrap();
        assert_eq!(plan.manifest().ordered_components, ["b"]);
        if pass == 0 {
            RecipeRegistry::save(&f.ws, &plan.manifest().recipe).unwrap();
        }
    }
}

#[test]
fn weak_evidence_does_not_establish_class() {
    let components = vec![
        component("p", Role::Package, "mod"),
        component("native", Role::Native, "x.dll"),
    ];
    let classify = |signals: &Signals| {
        OverhaulClassifier::identify(signals, false, None, &components).classification
    };
    assert_eq!(classify(&Signals::default()), Classification::Unknown);
    assert_eq!(
        classify(&Signals {
            description: Some("Total Conversion".into()),
            ..Default::default()
        }),
        Classification::ProbableOverhaul
    );
    assert_eq!(
        classify(&Signals {
            explicitly_ordinary: true,
            ..Default::default()
        }),
        Classification::NonOverhaul
    );
}

#[tokio::test]
async fn explicit_repair_restores_managed_payload_only() {
    let f = Fixture::new().await;
    let path = f.large("fixture.zip");
    let review = f.review(&path, "first");
    let recipe = manual(&review);
    let done = review
        .plan(recipe.clone(), Default::default(), f.env().await)
        .unwrap()
        .install(&f.db, "Основа", "А", "Да")
        .await
        .unwrap();
    let root = f.ws.mod_version_dir(done.version.mod_id, done.version.id);
    fs::write(root.join(INI), "drift").unwrap();
    let private =
        f.ws.profile_dir(done.profile.id)
            .join("runtime-workspace")
            .join(INI);
    fs::write(&private, "personal").unwrap();
    f.review(&path, "first")
        .plan(recipe, Default::default(), f.env().await)
        .unwrap()
        .repair(&f.db, done.version.id)
        .await
        .unwrap();
    assert!(
        er_providers::verify_version(&f.ws, &f.db, done.version.id)
            .await
            .unwrap()
            .intact()
    );
    assert_eq!(fs::read(private).unwrap(), b"personal");
    assert_eq!(f.db.profiles().await.unwrap().len(), 2);
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn managed_update_checks_addons_and_rollback_selects_original_config() {
    use er_core::{AddonTarget, Classification, ContentKind, Evidence, Provenance};
    use er_launch::{Launcher, VersionChange};
    let f = Fixture::new().await;
    fs::write(f.root.path().join("eldenring.exe"), "fixture").unwrap();
    let old = f.large("old.zip");
    let review = f.review(&old, "first");
    let recipe = manual(&review);
    let first = review
        .plan(recipe, settings("game.scale", 5), f.env().await)
        .unwrap()
        .install(&f.db, "Основа", "А", "Да")
        .await
        .unwrap();
    let next = f.large("new.zip");
    let inspection = f.inspect(&next);
    let mut release = first.manifest.recipe.release.clone();
    release.version = "r6".into();
    release.file_id = "6".into();
    release.hash = inspection.inventory().hash;
    let review = inspection
        .review(
            release,
            &RecipeRegistry::open(&f.ws).unwrap(),
            &Signals::default(),
            None,
        )
        .unwrap();
    let recipe = manual(&review);
    let second = review
        .plan(recipe, settings("game.scale", 3), f.env().await)
        .unwrap()
        .install(&f.db, "Основа", "Б", "Да")
        .await
        .unwrap();
    let mut addon = common::new_mod();
    let provenance = Provenance {
        source: Evidence::User,
        basis: "фикстура".into(),
    };
    addon.classification = Classification {
        content_kind: ContentKind::OverhaulAddon,
        provenance: Some(provenance.clone()),
    };
    let v = common::version(addon.id, "x");
    f.db.add_mod_version(Some(&addon), &v, &[]).await.unwrap();
    let mut target = AddonTarget {
        mod_id: first.version.mod_id,
        version_ids: vec![first.version.id],
        conditions: vec![],
        provenance,
    };
    f.db.set_addon_target(v.id, Some(&target)).await.unwrap();
    let id = first.profile.id;
    let original =
        f.db.edit_profile(id, |p| p.add_mod(addon.id, v.id, true))
            .await
            .unwrap();
    let launcher = Launcher::new(f.ws.clone(), f.db.clone());
    let change = VersionChange::ManagedBase {
        source_profile: second.profile.id,
    };
    let plan = launcher.plan_version_change(id, change).await.unwrap();
    assert_eq!(
        launcher.apply_version_change(&plan).await.unwrap_err().code,
        "OVERHAUL_ADDON_INCOMPATIBLE"
    );
    target.version_ids.push(second.version.id);
    f.db.set_addon_target(v.id, Some(&target)).await.unwrap();
    let plan = launcher.plan_version_change(id, change).await.unwrap();
    let snapshot = launcher.apply_version_change(&plan).await.unwrap();
    let updated = f.db.profile(id).await.unwrap();
    assert_eq!(updated.overhaul, second.profile.overhaul);
    assert_eq!(updated.mods, original.mods);
    let slot = updated.settings["config_slot"].as_str().unwrap();
    let path =
        f.ws.profile_dir(id)
            .join(format!("runtime-{slot}"))
            .join(INI);
    assert!(fs::read_to_string(path).unwrap().contains("scale=3"));
    let plan = launcher
        .plan_version_change(
            id,
            VersionChange::Rollback {
                snapshot_id: snapshot.id,
                mod_id: None,
            },
        )
        .await
        .unwrap();
    launcher.apply_version_change(&plan).await.unwrap();
    assert_eq!(f.db.profile(id).await.unwrap(), original);
    assert!(
        fs::read_to_string(f.ws.profile_dir(id).join("runtime-workspace").join(INI))
            .unwrap()
            .contains("scale=5")
    );
    assert_eq!(
        f.db.profile(second.profile.id).await.unwrap(),
        second.profile
    );

    // Пользователь правил настройки новой основы, откатился и обновился снова.
    let slot_dir = f.ws.profile_dir(id).join(format!("runtime-{slot}"));
    fs::write(slot_dir.join(INI), "personal").unwrap();
    let plan = launcher.plan_version_change(id, change).await.unwrap();
    launcher.apply_version_change(&plan).await.unwrap();
    assert!(
        fs::read_to_string(slot_dir.join(INI))
            .unwrap()
            .contains("scale=3")
    );
    let kept = fs::read_dir(f.ws.profile_dir(id))
        .unwrap()
        .any(|d| fs::read(d.unwrap().path().join(INI)).is_ok_and(|bytes| bytes == b"personal"));
    assert!(kept, "правки пользователя потеряны");
}

#[tokio::test]
async fn managed_overhaul_supports_7z_and_refuses_rar_encrypted_multivolume() {
    use sevenz_rust2::{
        ArchiveEntry as SzEntry, ArchiveWriter, Password,
        encoder_options::{AesEncoderOptions, Lzma2Options},
    };
    use std::io::Cursor;

    let f = Fixture::new().await;
    let fast = || {
        let mut opt = Lzma2Options::from_level(0);
        opt.set_dictionary_size(64 * 1024);
        vec![opt.into()]
    };
    let make_7z = |name: &str, files: &[(&str, &str)]| -> PathBuf {
        let path = f.root.path().join(name);
        let mut w = ArchiveWriter::create(&path).unwrap();
        w.set_content_methods(fast());
        for (file_name, data) in files {
            w.push_archive_entry(
                SzEntry::new_file(file_name),
                Some(Cursor::new(data.as_bytes())),
            )
            .unwrap();
        }
        w.finish().unwrap();
        path
    };

    // 7z-сборка под «неправильным» расширением .zip: формат определяется по содержимому,
    // заметки из start.bat читаются, исполняемые файлы исключаются, настройки и ремонт работают.
    let sz_overhaul = make_7z(
        "big_overhaul.zip",
        &[
            ("包装/奇妙/one/regulation.bin", "reg-7z"),
            ("包装/奇妙/one/msg/en.txt", "abc"),
            ("包装/奇妙/two/msg/en.txt", "xyz"),
            ("包装/奇妙/one/event/test", "same"),
            ("包装/奇妙/two/event/test", "same"),
            ("包装/奇妙/two/data", "unique"),
            (INI, "[game]\nscale=2\nlimit=99\nkeep=true\n"),
            (TOML, "[options]\nflag = false\n"),
            ("setup.EXE", "ignored"),
            ("start.bat", "unused.me3"),
            ("run.sh", "exit 1"),
            ("install.ps1", "ignored"),
        ],
    );

    let review = f.review(&sz_overhaul, "overhaul-7z");
    assert!(
        review
            .assessment()
            .evidence
            .iter()
            .any(|s| s == "start.bat: .me3")
    );
    let recipe = manual(&review);
    let plan = review
        .plan(recipe.clone(), settings("game.scale", 5), f.env().await)
        .unwrap();
    assert_eq!(plan.manifest().excluded.len(), 4);
    let installed = plan
        .install(&f.db, "Основа 7z", "Профиль 7z", "Подтверждаю")
        .await
        .unwrap();
    assert!(!installed.reused);
    let ver_dir =
        f.ws.mod_version_dir(installed.version.mod_id, installed.version.id);
    assert!(!ver_dir.join("setup.EXE").exists());
    assert_eq!(
        fs::read_to_string(ver_dir.join("包装/奇妙/one/regulation.bin")).unwrap(),
        "reg-7z"
    );
    assert!(
        fs::read_to_string(
            f.ws.profile_dir(installed.profile.id)
                .join("runtime-workspace")
                .join(INI)
        )
        .unwrap()
        .contains("scale=5\nlimit=7")
    );

    // Ремонт управляемой версии из 7z.
    fs::write(ver_dir.join("包装/奇妙/one/regulation.bin"), "damaged").unwrap();
    f.review(&sz_overhaul, "overhaul-7z")
        .plan(recipe, Default::default(), f.env().await)
        .unwrap()
        .repair(&f.db, installed.version.id)
        .await
        .unwrap();
    assert!(
        er_providers::verify_version(&f.ws, &f.db, installed.version.id)
            .await
            .unwrap()
            .intact()
    );

    // Отмена распаковки 7z в O02 не оставляет мусора в staging.
    assert_eq!(
        inspect(&f.ws, &sz_overhaul, Limits::default(), |p| {
            if p.stage == Stage::Extracting && p.done > 0 {
                ControlFlow::Break(())
            } else {
                keep(p)
            }
        })
        .err()
        .unwrap()
        .code,
        "CANCELLED"
    );

    // RAR -> RAR_UNSUPPORTED.
    let rar = f.root.path().join("overhaul.rar");
    fs::write(&rar, b"Rar!\x1A\x07\x01\x00\x00\x00\x00\x00").unwrap();
    assert_eq!(
        inspect(&f.ws, &rar, Limits::default(), keep)
            .err()
            .unwrap()
            .code,
        "RAR_UNSUPPORTED"
    );

    // Зашифрованный 7z (и содержимое, и заголовок) -> ARCHIVE_ENCRYPTED.
    for (name, enc_hdr) in [("enc_body.7z", false), ("enc_hdr.7z", true)] {
        let path = f.root.path().join(name);
        let mut w = ArchiveWriter::create(&path).unwrap();
        w.set_content_methods(vec![
            AesEncoderOptions::new(Password::from("pw")).into(),
            fast().pop().unwrap(),
        ]);
        w.set_encrypt_header(enc_hdr);
        w.push_archive_entry(
            SzEntry::new_file("mod/regulation.bin"),
            Some(Cursor::new(b"x")),
        )
        .unwrap();
        w.finish().unwrap();
        assert_eq!(
            inspect(&f.ws, &path, Limits::default(), keep)
                .err()
                .unwrap()
                .code,
            "ARCHIVE_ENCRYPTED"
        );
    }

    // Многотомный 7z -> ARCHIVE_MULTIVOLUME.
    let raw = fs::read(&sz_overhaul).unwrap();
    let part1 = f.root.path().join("overhaul.7z.001");
    let part2 = f.root.path().join("overhaul.7z.002");
    fs::write(&part1, &raw[..raw.len() / 2]).unwrap();
    fs::write(&part2, &raw[raw.len() / 2..]).unwrap();
    assert_eq!(
        inspect(&f.ws, &part1, Limits::default(), keep)
            .err()
            .unwrap()
            .code,
        "ARCHIVE_MULTIVOLUME"
    );
    assert_eq!(
        inspect(&f.ws, &part2, Limits::default(), keep)
            .err()
            .unwrap()
            .code,
        "ARCHIVE_MULTIVOLUME"
    );

    // Лимит памяти словаря в O02.
    assert_eq!(
        inspect(
            &f.ws,
            &sz_overhaul,
            Limits {
                max_memory: 32 * 1024,
                ..Default::default()
            },
            keep,
        )
        .err()
        .unwrap()
        .code,
        "ARCHIVE_TOO_LARGE"
    );
}

/// Заметка в конце solid-блока требует распаковать всё перед ней: это тоже можно отменить.
#[tokio::test]
async fn reading_notes_from_solid_7z_is_cancellable() {
    use sevenz_rust2::{ArchiveEntry as SzEntry, ArchiveWriter, SourceReader};
    let f = Fixture::new().await;
    let path = f.root.path().join("solid.7z");
    let mut w = ArchiveWriter::create(&path).unwrap();
    w.push_archive_entries(
        vec![
            SzEntry::new_file("mod/regulation.bin"),
            SzEntry::new_file("readme.txt"),
        ],
        vec![
            SourceReader::new(std::io::Cursor::new(vec![7u8; 2 << 20])),
            SourceReader::new(std::io::Cursor::new(b"overhaul".to_vec())),
        ],
    )
    .unwrap();
    w.finish().unwrap();

    // До записи первого файла распаковка успевает спросить об отмене много раз.
    let mut before_first_file = 0;
    inspect(&f.ws, &path, Limits::default(), |p| {
        before_first_file += (p.stage == Stage::Extracting && p.done == 0) as u32;
        keep(p)
    })
    .unwrap();
    assert!(before_first_file > 8, "{before_first_file}");
}

#[tokio::test(flavor = "multi_thread")]
async fn settings_of_a_ready_build_are_rebuilt_from_the_library() {
    use er_launch::{Launcher, VersionChange};
    let f = Fixture::new().await;
    let review = f.review(&f.large("a.zip"), "first");
    let recipe = manual(&review);
    let plan = review.plan(recipe, settings("game.scale", 5), f.env().await);
    let done = plan.unwrap().install(&f.db, "Мод", "А", "Да").await;
    let created = done.unwrap().profile;
    let id = created.id;
    let ini = |p: &Profile| {
        fs::read_to_string(config_dir(&f.ws, p).unwrap().join(INI)).unwrap_or_default()
    };
    let edit = async |user: Settings| reconfigure(&f.ws, &f.db, id, user).await;
    let slots = || fs::read_dir(f.ws.profile_dir(id)).unwrap().count();

    // Те же значения: ни снимка, ни новых файлов.
    let same = edit(settings("game.scale", 5)).await.unwrap();
    assert!(same.snapshot.is_none() && slots() == 1);

    let first = edit(settings("game.scale", 8)).await.unwrap();
    let now = f.db.profile(id).await.unwrap();
    assert!(ini(&now).contains("scale=8\nlimit=7\nkeep=true"));
    assert!(ini(&created).contains("scale=5"), "файлы снимка на месте");
    let diff = &now.settings["managed"]["diff"][INI]["game.scale"];
    assert_eq!(
        (&diff["author"], &diff["effective"]),
        (&2.into(), &8.into())
    );
    assert!(config_drift(&f.ws, &now).unwrap().is_empty());
    let saved = first.snapshot.unwrap().manifest().unwrap().profile;
    assert_eq!(saved, created);

    // Отказ ничего не меняет и не оставляет папок.
    let before = slots();
    for (user, code) in [
        (settings("game.limit", 99), "OVERHAUL_SETTING_CONFLICT"),
        (settings("game.none", 1), "INVALID_RECIPE"),
        (
            [("../x.ini".into(), [("a".into(), Scalar::Integer(1))].into())].into(),
            "INVALID_RECIPE",
        ),
        (
            [(
                INI.into(),
                [("game.scale".into(), Scalar::Text("x".into()))].into(),
            )]
            .into(),
            "INVALID_RECIPE",
        ),
    ] {
        assert_eq!(edit(user).await.unwrap_err().code, code);
    }
    assert_eq!(f.db.profile(id).await.unwrap(), now);
    assert_eq!(slots(), before);

    // Ручная правка откладывается целиком, а снимок снова получает исходные файлы.
    let dir = config_dir(&f.ws, &now).unwrap();
    fs::write(dir.join(INI), "[game]\nscale=123\n").unwrap();
    fs::write(dir.join("notes.txt"), "моё").unwrap();
    assert_eq!(config_drift(&f.ws, &now).unwrap(), [INI]);
    let second = edit(Settings::new()).await.unwrap();
    assert!(second.kept);
    let kept = er_storage::kept_copies(&f.ws).unwrap();
    assert_eq!(kept.len(), 1);
    let mine = fs::read_to_string(kept[0].path.join(INI)).unwrap();
    assert!(mine.contains("scale=123") && kept[0].path.join("notes.txt").is_file());
    let latest = f.db.profile(id).await.unwrap();
    assert!(ini(&latest).contains("scale=2\nlimit=7"));

    // Откат к снимку возвращает прежние значения вместе с файлами.
    let launcher = Launcher::new(f.ws.clone(), f.db.clone());
    let change = VersionChange::Rollback {
        snapshot_id: second.snapshot.unwrap().id,
        mod_id: None,
    };
    let plan = launcher.plan_version_change(id, change).await.unwrap();
    let drift = |c: &er_launch::Check| c.issue.error.code == "OVERHAUL_CONFIG_DRIFT";
    assert!(!plan.checks.iter().any(drift));
    let restored = f.db.snapshots(id).await.unwrap();
    let restored = restored.last().unwrap().manifest().unwrap().profile;
    assert!(ini(&restored).contains("scale=8\nlimit=7"));

    // Повреждённая библиотека не становится источником настроек.
    let base = latest.overhaul.unwrap();
    let library = f.ws.mod_version_dir(base.mod_id, base.version_id);
    fs::write(library.join(INI), "[game]\nscale=2\nlimit=1\n").unwrap();
    let error = edit(settings("game.scale", 4)).await.unwrap_err();
    assert_eq!(error.code, "MOD_FILES_DAMAGED");
    assert_eq!(f.db.profile(id).await.unwrap(), latest);
}
