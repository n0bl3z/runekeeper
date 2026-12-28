//! Папка, где лежит сразу много модов. Имена как в настоящей папке, содержимое вымышленное.
use std::{collections::BTreeMap, fs, ops::ControlFlow, path::Path};

use er_core::*;
use er_providers::*;
use er_storage::{Locations, Storage, Workspace};
use tempfile::TempDir;

const FILES: &[&str] = &[
    "AdjustTheFov.dll",
    "AdjustTheFov/config.ini",
    "MapForGoblins.ini",
    "QuestPath.dll",
    "QuestPath.ini",
    "SkipTheIntro.dll",
    "SkipTheIntro/skip.toml",
    "adaptive_bosses.toml",
    "er_adaptive_bosses.dll",
    "er_adaptive_bosses.log",
    "er_adaptive_bosses_dps.toml",
    "er_grace_sandbox.dll",
    "er_grace_sandbox.dll.bak-20261220",
    "er_grace_sandbox.log",
    "er_grace_sandbox.toml",
    "grace_maps/shadow.rgba",
    "grace_maps/surface.rgba",
    "kubilaiswf-2700.log",
    "kubilaiswf-minimap-2700.dll",
    "logs/MapForGoblins_crash.log",
    "logs/QuestPath.log",
    "logs/modengine_2026-12-15.log",
    "lua.dll",
    "minimap.ini",
    "modengine2.dll",
];

struct Env {
    dir: TempDir,
    ws: Workspace,
    db: Storage,
}

impl Env {
    async fn new(files: &[&str]) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let at = |name: &str| dir.path().join(name);
        for file in files {
            let path = at("mods").join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, *file).unwrap();
        }
        let ws = Workspace::open(Locations {
            data: at("data"),
            config: at("config"),
            cache: at("cache"),
            library: at("data"),
        })
        .unwrap();
        let db = Storage::open(&ws.db_path()).await.unwrap();
        Self { dir, ws, db }
    }

    async fn preview(&self) -> ImportPreview {
        let source = self.dir.path().join("mods");
        let found = preview(&self.db, &source, Limits::default(), go).await;
        found.unwrap()
    }

    async fn import(
        &self,
        mods: Vec<ImportedMod>,
        progress: impl FnMut(Progress) -> ControlFlow<()> + Send + 'static,
    ) -> Result<Vec<Outcome>> {
        let request = ModsRequest {
            archive: self.dir.path().join("mods"),
            archive_hash: self.preview().await.archive_hash,
            version_label: "1".into(),
            mods,
        };
        import_mods(&self.ws, &self.db, request, Limits::default(), progress).await
    }

    fn library(&self) -> usize {
        let mods = self.ws.locations().library.join("mods");
        fs::read_dir(mods).unwrap().count()
    }

    fn jobs(&self) -> usize {
        let staging = fs::read_dir(self.ws.staging_dir()).unwrap();
        staging
            .filter(|e| e.as_ref().unwrap().path().is_dir())
            .count()
    }
}

fn go(_: Progress) -> ControlFlow<()> {
    ControlFlow::Continue(())
}

/// Что предложил лаунчер: мод без необязательных файлов.
fn wanted(split: &Split) -> Vec<ImportedMod> {
    let mods = split.mods.iter().filter(|m| !m.loader);
    mods.map(|m| ImportedMod {
        name: m.name.clone(),
        files: needed(&m.files),
    })
    .collect()
}

fn needed(files: &[FileHint]) -> Vec<String> {
    let optional = ["log", "backup", "dump", "system", "loader"];
    let kept = files.iter().filter(|f| !optional.contains(&f.role));
    kept.map(|f| f.path.clone()).collect()
}

fn tree(root: &Path) -> BTreeMap<String, Vec<u8>> {
    let mut found = BTreeMap::new();
    let mut dirs = vec![root.to_owned()];
    while let Some(dir) = dirs.pop() {
        for item in fs::read_dir(dir).unwrap() {
            let path = item.unwrap().path();
            if path.is_dir() {
                dirs.push(path);
            } else {
                let name = path.strip_prefix(root).unwrap().to_str().unwrap();
                found.insert(name.replace('\\', "/"), fs::read(&path).unwrap());
            }
        }
    }
    found
}

#[tokio::test]
async fn folder_is_split_by_dll_and_nothing_is_lost() {
    let env = Env::new(FILES).await;
    let found = env.preview().await;
    let split = found.split.as_ref().unwrap();
    let mods: Vec<_> = split
        .mods
        .iter()
        .map(|m| (m.name.as_str(), m.loader, needed(&m.files)))
        .collect();
    let own = |list: &[&str]| list.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    assert_eq!(
        mods,
        [
            (
                "AdjustTheFov",
                false,
                own(&["AdjustTheFov.dll", "AdjustTheFov/config.ini"])
            ),
            ("QuestPath", false, own(&["QuestPath.dll", "QuestPath.ini"])),
            (
                "SkipTheIntro",
                false,
                own(&["SkipTheIntro.dll", "SkipTheIntro/skip.toml"])
            ),
            (
                "er_adaptive_bosses",
                false,
                own(&[
                    "adaptive_bosses.toml",
                    "er_adaptive_bosses.dll",
                    "er_adaptive_bosses_dps.toml"
                ])
            ),
            (
                "er_grace_sandbox",
                false,
                own(&[
                    "er_grace_sandbox.dll",
                    "er_grace_sandbox.toml",
                    "grace_maps/shadow.rgba",
                    "grace_maps/surface.rgba"
                ])
            ),
            (
                "kubilaiswf-minimap-2700",
                false,
                own(&["kubilaiswf-minimap-2700.dll", "minimap.ini"])
            ),
            ("lua", true, vec![]),
            ("modengine2", true, vec![]),
        ]
    );
    assert_eq!(needed(&split.loose), ["MapForGoblins.ini"]);
    let grouped = split.mods.iter().flat_map(|m| &m.files).chain(&split.loose);
    let mut grouped: Vec<_> = grouped.map(|f| f.path.as_str()).collect();
    grouped.sort_unstable();
    assert_eq!(grouped, FILES, "каждый файл показан ровно один раз");

    let roles: Vec<_> = found.optional.iter().map(|f| f.role).collect();
    assert_eq!(roles.iter().filter(|r| **r == "loader").count(), 2);
    assert_eq!(roles.iter().filter(|r| **r == "backup").count(), 1);
    assert_eq!(roles.iter().filter(|r| **r == "log").count(), 6);
}

#[tokio::test(flavor = "multi_thread")]
async fn several_mods_are_installed_together_and_recognised_again() {
    let env = Env::new(FILES).await;
    let source = env.dir.path().join("mods");
    let before = tree(&source);
    let found = env.preview().await;
    let mods = wanted(found.split.as_ref().unwrap());
    let done = env.import(mods.clone(), go).await.unwrap();
    assert_eq!(done.len(), 6);
    assert_eq!((env.library(), env.jobs()), (6, 0));
    for (outcome, item) in done.iter().zip(&mods) {
        let Outcome::Installed(version) = outcome else {
            panic!("{outcome:?}")
        };
        let files = tree(&env.ws.mod_version_dir(version.mod_id, version.id));
        let expected = item.files.iter();
        let expected: Vec<_> = expected.map(|f| format!("natives/{f}")).collect();
        assert_eq!(files.into_keys().collect::<Vec<_>>(), expected);
    }
    let again = env.import(mods, go).await.unwrap();
    let known = |o: &Outcome| matches!(o, Outcome::AlreadyInstalled(_));
    assert!(again.iter().all(known));
    assert_eq!(env.library(), 6);
    assert_eq!(tree(&source), before, "папка-источник изменилась");

    // Повреждённый мод восстанавливается по записанному выбору файлов.
    let Outcome::Installed(version) = &done[3] else {
        panic!()
    };
    let dir = env.ws.mod_version_dir(version.mod_id, version.id);
    fs::remove_file(dir.join("natives/adaptive_bosses.toml")).unwrap();
    let request = ImportRequest {
        archive: source,
        archive_hash: found.archive_hash,
        layout: serde_json::from_value(version.manifest["layout"].clone()).unwrap(),
        target: Target::ExistingMod(version.mod_id),
        version_label: "1".into(),
    };
    let fixed = import(&env.ws, &env.db, request, Limits::default(), go).await;
    assert_eq!(fixed.unwrap(), Outcome::AlreadyInstalled(version.clone()));
    assert!(dir.join("natives/adaptive_bosses.toml").is_file());
}

#[tokio::test(flavor = "multi_thread")]
async fn interrupted_import_leaves_no_half() {
    let env = Env::new(FILES).await;
    let found = env.preview().await;
    let mods = wanted(found.split.as_ref().unwrap());

    // Отмена, когда часть модов уже распакована.
    let halfway = |p: Progress| {
        if p.stage == Stage::Extracting && p.done * 2 > p.total {
            ControlFlow::Break(())
        } else {
            ControlFlow::Continue(())
        }
    };
    let error = env.import(mods.clone(), halfway).await.unwrap_err();
    assert_eq!(error.code, "CANCELLED");
    assert_eq!((env.library(), env.jobs()), (0, 0));

    // База пропала во время распаковки: папки уже перенесены, а записи и уборки не будет.
    let (db, handle) = (env.db.clone(), tokio::runtime::Handle::current());
    let lost = move |p: Progress| {
        if p.stage == Stage::Extracting {
            handle.block_on(db.close());
        }
        ControlFlow::Continue(())
    };
    env.import(mods.clone(), lost).await.unwrap_err();
    assert_eq!((env.library(), env.jobs()), (6, 6));
    let db = Storage::open(&env.ws.db_path()).await.unwrap();
    assert!(db.mods().await.unwrap().is_empty());
    assert_eq!(recover(&env.ws, &db).await.unwrap(), 6);
    let env = Env { db, ..env };
    assert_eq!((env.library(), env.jobs()), (0, 0));

    env.import(mods, go).await.unwrap();
    assert_eq!(env.db.mods().await.unwrap().len(), 6);
}

#[tokio::test]
async fn person_decides_what_belongs_together() {
    let mut files = FILES.to_vec();
    files.extend([
        "Armor/parts/am.dcx",
        "Armor/readme.txt",
        "Helm/parts/hd.dcx",
    ]);
    let env = Env::new(&files).await;
    let found = env.preview().await;
    let split = found.split.as_ref().unwrap();
    let armor = split.mods.iter().find(|m| m.name == "Armor").unwrap();
    assert_eq!(armor.files.len(), 2);

    let plan = |list: &[&str]| {
        let list: Vec<_> = list.iter().map(|s| s.to_string()).collect();
        let layout = found.split_layout(&list);
        layout.map(|l| {
            l.files
                .into_iter()
                .map(|f| f.managed_path)
                .collect::<Vec<_>>()
        })
    };
    // Файл, журнал и загрузчик перенесены к чужому моду, данные игры объединены с DLL.
    assert_eq!(
        plan(&[
            "Armor/parts/am.dcx",
            "MapForGoblins.ini",
            "QuestPath.dll",
            "lua.dll"
        ])
        .unwrap(),
        [
            "package/parts/am.dcx",
            "natives/MapForGoblins.ini",
            "natives/QuestPath.dll",
            "natives/lua.dll"
        ]
    );
    assert_eq!(
        plan(&["Armor/parts/am.dcx", "Armor/readme.txt"]).unwrap(),
        ["package/parts/am.dcx", "extra/readme.txt"]
    );
    let refused = |list: &[&str]| plan(list).unwrap_err().code;
    assert_eq!(
        refused(&["Armor/parts/am.dcx", "Helm/parts/hd.dcx"]),
        "LAYOUT_TWO_PACKAGES"
    );
    assert_eq!(refused(&["QuestPath.ini"]), "LAYOUT_EMPTY");
    assert_eq!(
        refused(&["QuestPath.dll", "../save.sl2"]),
        "LAYOUT_FILES_LEFT"
    );
    let twice = ["a", "b"].map(|name| ImportedMod {
        name: name.into(),
        files: vec!["QuestPath.dll".into()],
    });
    let error = env.import(twice.into(), go).await.unwrap_err();
    assert_eq!(error.code, "LAYOUT_FILE_TWICE");
}

#[tokio::test(flavor = "multi_thread")]
async fn one_mod_leaves_logs_and_loaders_out_until_asked() {
    let env = Env::new(FILES).await;
    let found = env.preview().await;
    let choice = |taken: &[&str]| LayoutChoice {
        native_root: Some(String::new()),
        service_files: Some(taken.iter().map(|s| s.to_string()).collect()),
        ..Default::default()
    };
    let layout = found.layout(&choice(&[])).unwrap();
    assert_eq!(layout.files.len(), FILES.len() - found.optional.len());
    assert!(!layout.warnings.iter().any(|w| w.code == "FILES_SKIPPED"));
    let more = found
        .layout(&choice(&["logs/QuestPath.log", "lua.dll"]))
        .unwrap();
    assert_eq!(more.files.len(), layout.files.len() + 2);

    // Версия, установленная до отбора, взяла всё. Тот же состав узнаётся.
    let source = env.dir.path().join("mods");
    let request = |layout| ImportRequest {
        archive: source.clone(),
        archive_hash: found.archive_hash,
        layout,
        target: Target::NewMod {
            name: "всё".into(),
            author: None,
            source_url: None,
        },
        version_label: "1".into(),
    };
    let old = LayoutChoice {
        service_files: None,
        ..choice(&[])
    };
    let run = |layout| import(&env.ws, &env.db, request(layout), Limits::default(), go);
    let Outcome::Installed(first) = run(old).await.unwrap() else {
        panic!()
    };
    assert_eq!(env.db.mod_files(first.id).await.unwrap().len(), FILES.len());
    let all: Vec<_> = found.optional.iter().map(|f| f.path.as_str()).collect();
    assert_eq!(
        run(choice(&all)).await.unwrap(),
        Outcome::AlreadyInstalled(first)
    );
    assert!(matches!(
        run(choice(&[])).await.unwrap(),
        Outcome::Installed(_)
    ));
}

#[tokio::test]
async fn one_mod_with_several_dlls_is_not_split() {
    for files in [
        &["Normal/x.dll", "Hard/x.dll", "readme.txt"][..],
        &["x.dll", "x/helper.dll", "x.ini"],
        &["x.dll", "modengine2.dll", "lua.dll"],
        &["ModA/a.dll", "ModA/bin/helper.dll"],
    ] {
        assert!(
            Env::new(files).await.preview().await.split.is_none(),
            "{files:?}"
        );
    }
}
