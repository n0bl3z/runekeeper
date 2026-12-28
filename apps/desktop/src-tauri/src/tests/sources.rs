//! 7z, распакованная папка, правка готовой сборки и чужой рецепт. Данные берёт и gate.
use er_core::{
    Sha256,
    managed::{Scalar, Settings},
};

use super::*;
use crate::overhaul::*;

pub const LANTERN: &[(&str, &str)] = &[
    ("Lantern/parts/am_f_2020.partsbnd.dcx", "lantern"),
    ("Lantern/readme.txt", "hi"),
];
/// Распакованный мод: файлы лежат во вложенной папке, рядом программа.
pub const LOOSE: &[(&str, &str)] = &[
    ("files/menu/hud.gfx", "loose"),
    ("files/msg/engus/item.msgbnd.dcx", "loose"),
    ("files/setup.exe", "MZ"),
];
/// Общая папка: несколько DLL со своими файлами, журналы, копия и второй загрузчик.
pub const CROWD: &[(&str, &str)] = &[
    ("adaptive_bosses.toml", "level = 1"),
    ("er_adaptive_bosses.dll", "bosses"),
    ("er_adaptive_bosses.log", "log"),
    ("er_grace_sandbox.dll", "grace"),
    ("er_grace_sandbox.dll.bak-20261220", "old"),
    ("er_grace_sandbox.toml", "on = true"),
    ("grace_maps/surface.rgba", "map"),
    ("MapForGoblins.ini", "[map]"),
    ("AdjustTheFov.dll", "fov"),
    ("AdjustTheFov/config.ini", "[fov]"),
    ("logs/modengine_2026-12-15.log", "log"),
    ("lua.dll", "lua"),
    ("modengine2.dll", "loader"),
];
/// Большой мод без профиля автора: состав описывает рецепт.
pub const ASHEN: &[(&str, &str)] = &[
    ("ashen/pack/regulation.bin", "ashen"),
    ("ashen/pack/map/m20.msb", "ashen"),
    ("ashen/config/ashen.ini", "[world]\nfog = 3\nlimit = 99\n"),
    ("ashen/start.exe", "MZ"),
];
pub const PACK: &str = "ashen/pack";
const INI: &str = "ashen/config/ashen.ini";

/// Чужой рецепт для `ashen.7z` из этой папки: `limit` обязателен, `fog` — из списка.
pub fn recipe(dir: &Path, package: &str) -> String {
    let hash = Sha256::of(&fs::read(dir.join("ashen.7z")).unwrap());
    let part = |id: &str, role: &str, path: &str| {
        json!({ "component_id": id, "role": role, "relative_path": path, "required": true,
            "source_evidence": "Описание автора" })
    };
    let recipe = json!({
        "schema_version": 1,
        "recipe_version": 3,
        "source_url": null,
        "release": { "provider": "local", "game": "eldenring", "version": "2.1",
            "mod_id": "6f2f7a52-3a1c-4a86-9d0b-5b8f6f1f0a11", "file_id": "ashen-2.1",
            "hash": hash.to_string() },
        "created_at": 1_700_000_000,
        "updated_at": 1_700_000_000,
        "components": [part("base", "package", package), part("ini", "config", INI)],
        "requirements": { "game_versions": [], "dlc": [], "runtimes": ["steam_proton"],
            "me3_versions": [], "unsupported_step": null },
        "launch": "me3_managed",
        "save_policy": "unknown",
        "mandatory": { INI: { "world.limit": 10 } },
        "allowed_values": { INI: { "world.fog": [0, 1, 3] } },
        "compatibility": [],
        "verification": "reported",
        "tests": [{ "os": "linux", "game_version": "1.16", "runtime": "steam_proton",
            "engine_version": "0.14.0", "result": "ok" }],
    });
    serde_json::to_string_pretty(&recipe).unwrap()
}

fn code<T>(result: Result<T>) -> &'static str {
    result.err().unwrap().code
}

fn fog(value: Scalar) -> Settings {
    [(INI.into(), [("world.fog".into(), value)].into())].into()
}

fn saved_recipes(fixture: &Fixture) -> usize {
    let folder = locations(fixture).data.join("recipes");
    let files = fs::read_dir(folder).into_iter().flatten().flatten();
    let json = files.filter(|f| f.path().extension().is_some_and(|e| e == "json"));
    json.count()
}

#[tokio::test]
async fn ordinary_mod_comes_from_7z_and_from_folder() {
    let fixture = installed();
    let core = open(&fixture).await.unwrap();
    let archive = write_7z(&fixture.root, "lantern.7z", LANTERN);
    let (from_7z, _) = install(&core, &archive, "Фонарь").await;

    let folder = fixture.root.join("loose-mod");
    for (path, text) in LOOSE {
        common::write(folder.join(path), text);
    }
    let id = core.add_archive(folder.clone());
    let view = core.inspect_archive(id, silent).await.unwrap();
    assert_eq!(
        serde_json::to_value(&view).unwrap()["format"],
        json!("folder")
    );
    assert_eq!(view.suggested_name, "loose-mod");
    core.discard_archive(id);
    let (from_folder, version) = install(&core, &folder, "Из папки").await;
    let mods = core.mods().await.unwrap();
    let folders: Vec<_> = [from_7z, from_folder]
        .map(|id| mods.iter().find(|m| m.id == id).unwrap().versions[0].folder)
        .into();
    assert_eq!(folders, [false, true]);

    // Совет для RAR выполним: версия из папки и чинится из неё же.
    let dir = core.workspace.mod_version_dir(from_folder, version);
    fs::write(dir.join("package/menu/hud.gfx"), "broken").unwrap();
    let id = core.add_archive(folder);
    core.inspect_archive(id, silent).await.unwrap();
    core.repair_version(version, id, silent).await.unwrap();
    assert!(core.verify_version(version, quiet).await.unwrap().intact);

    for (name, bytes, expected) in [
        ("a.rar", &b"Rar!\x1A\x07\x01\x00"[..], "RAR_UNSUPPORTED"),
        ("a.exe", b"MZ", "ARCHIVE_SELF_EXTRACTING"),
        ("a.z01", b"PK\x07\x08", "ARCHIVE_MULTIVOLUME"),
    ] {
        fs::write(fixture.root.join(name), bytes).unwrap();
        let ordinary = core.add_archive(fixture.root.join(name));
        let large = core.add_overhaul(fixture.root.join(name));
        assert_eq!(code(core.inspect_archive(ordinary, silent).await), expected);
        assert_eq!(code(core.inspect_overhaul(large, silent).await), expected);
    }
}

#[tokio::test]
async fn crowded_folder_becomes_several_mods_in_one_step() {
    let fixture = installed();
    let core = open(&fixture).await.unwrap();
    let main = profile(&core, "Основной").await.unwrap();
    let folder = fixture.root.join("crowd");
    for (path, text) in CROWD {
        common::write(folder.join(path), text);
    }
    let id = core.add_archive(folder.clone());
    let view = core.inspect_archive(id, silent).await.unwrap();
    assert_eq!(view.optional.len(), 5);
    let split = view.split.unwrap();
    let names: Vec<_> = split.mods.iter().map(|m| (&*m.name, m.loader)).collect();
    assert_eq!(
        names,
        [
            ("AdjustTheFov", false),
            ("er_adaptive_bosses", false),
            ("er_grace_sandbox", false),
            ("lua", true),
            ("modengine2", true)
        ]
    );
    assert_eq!(split.loose[0].path, "MapForGoblins.ini");

    // Одним модом: в плане нет журналов, роли названы.
    let whole = LayoutChoice {
        native_root: Some(String::new()),
        service_files: Some(Default::default()),
        ..Default::default()
    };
    let plan = core.preview_install(id, &whole, None, None).await.unwrap();
    assert_eq!(plan.total, CROWD.len() - 5);
    assert_eq!((plan.counts["native"], plan.counts["unknown"]), (3, 1));

    let chosen = || -> Vec<SplitMod> {
        let own = split.mods.iter().filter(|m| !m.loader);
        own.map(|m| SplitMod {
            name: m.name.clone(),
            files: m.files.iter().map(|f| f.path.clone()).collect(),
        })
        .collect()
    };
    let found = core.preview_mods(id, &chosen(), Some(main)).await.unwrap();
    assert!(found.is_empty());
    let request = |profile_id| InstallModsRequest {
        mods: chosen(),
        version: "1".into(),
        profile_id,
    };
    let done = core.install_mods(id, request(Some(main)), silent).await;
    let done = done.unwrap();
    assert!(done.profile_error.is_none());
    assert_eq!(done.mods.len(), 3);
    let profiles = core.profiles().await.unwrap().profiles;
    let added: Vec<_> = profiles[0].mods.iter().map(|m| m.mod_id).collect();
    assert_eq!(
        added,
        done.mods.iter().map(|m| m.mod_id).collect::<Vec<_>>()
    );

    // Профиля больше нет: моды остались в библиотеке, причина названа.
    let id = core.add_archive(folder);
    core.inspect_archive(id, silent).await.unwrap();
    let found = core.preview_mods(id, &chosen(), Some(main)).await.unwrap();
    assert!(found.iter().all(|i| i.code == "DUPLICATE_NATIVE"));
    let done = core.install_mods(id, request(Some(Uuid::new_v4())), silent);
    let done = done.await.unwrap();
    assert_eq!(done.profile_error.unwrap().code, "NOT_FOUND");
    assert!(done.mods.iter().all(|m| m.already_installed));
}

#[tokio::test]
async fn foreign_recipe_builds_and_ready_build_is_edited() {
    let _one = ONE_GAME.lock().await;
    let fixture = installed();
    let core = open(&fixture).await.unwrap();
    let archive = write_7z(&fixture.root, "ashen.7z", ASHEN);
    let write = |name: &str, text: String| {
        let path = fixture.root.join(name);
        fs::write(&path, text).unwrap();
        path
    };

    // Опасное отклоняется до показа и ничего не оставляет.
    let good = recipe(&fixture.root, PACK);
    for (from, to) in [
        (PACK, "../saves"),
        (PACK, "/etc"),
        (INI, "ashen/start.exe"),
        (
            "\"schema_version\"",
            "\"command\": \"rm\", \"schema_version\"",
        ),
        ("\"schema_version\": 1", "\"schema_version\": 2"),
        ("me3_managed", "me2_managed_legacy"),
    ] {
        assert!(good.contains(from));
        let path = write("bad.json", good.replace(from, to));
        assert_eq!(
            code(core.preview_recipe(path).await),
            "RECIPE_REJECTED",
            "{to}"
        );
    }
    let path = write("bad.json", "не рецепт".into());
    assert_eq!(code(core.preview_recipe(path).await), "RECIPE_REJECTED");
    let missing = fixture.root.join("нет.json");
    assert_eq!(
        code(core.preview_recipe(missing).await),
        "RECIPE_UNREADABLE"
    );
    assert_eq!(saved_recipes(&fixture), 0);

    let path = write("recipe.json", good);
    let seen = core.preview_recipe(path.clone()).await.unwrap();
    assert_eq!((seen.recipe_version, seen.claims), (3, 1));
    assert!(!seen.saved && seen.current.is_none());
    assert_eq!(seen.rules.len(), 2);
    assert_eq!(saved_recipes(&fixture), 0, "предпросмотр не пишет");
    let saved = core.save_recipe(seen.id).await.unwrap();
    assert_eq!(code(core.save_recipe(seen.id).await), "PLAN_EXPIRED");
    assert_eq!(saved_recipes(&fixture), 1);
    let registry = core.recipes().await.unwrap();
    let hash = seen.hash.parse().unwrap();
    let (_, stored) = registry.by_hash(hash).next().unwrap();
    assert_eq!(
        stored.verification,
        er_core::managed::Verification::Untested
    );
    assert!(core.preview_recipe(path).await.unwrap().saved);

    // Мастер находит его по хешу источника.
    let id = core.add_overhaul(archive);
    let found = core.inspect_overhaul(id, silent).await.unwrap();
    assert_eq!(found.recipes[0].id, saved.id);
    let choice = ReviewChoice {
        recipe: Some(saved.id),
        mod_id: None,
        version: String::new(),
        variant: None,
    };
    let review = core.review_overhaul(id, choice).await.unwrap();
    assert_eq!(review.lookup, "exact");
    let request = PlanRequest {
        components: vec![],
        needs: review.needs,
        overrides: Default::default(),
        installation_id: core.discover().await.unwrap().installations[0].id,
        runtime_id: core.runtimes().await.unwrap()[0].id,
    };
    core.plan_overhaul(id, request).await.unwrap();
    let request = ConfirmRequest {
        mod_name: "Пепельный край".into(),
        profile_name: "Пепел".into(),
        save_recipe: true,
    };
    let made = core.confirm_overhaul(id, request).await.unwrap();
    assert!(!made.recipe_saved);
    let build = made.profile_id;

    // Готовая сборка: значение из списка принято, остальные отклонены.
    let edit = async |core: &Core, value| core.configure_overhaul(build, value).await;
    assert_eq!(
        code(edit(&core, fog(Scalar::Integer(2))).await),
        "SETTING_INVALID"
    );
    let limit = [(
        INI.into(),
        [("world.limit".into(), Scalar::Integer(50))].into(),
    )];
    assert_eq!(
        code(edit(&core, limit.into()).await),
        "OVERHAUL_SETTING_CONFLICT"
    );
    let done = edit(&core, fog(Scalar::Integer(1))).await.unwrap();
    assert!(done.changed && !done.kept);
    assert!(!edit(&core, fog(Scalar::Integer(1))).await.unwrap().changed);
    core.close().await;

    let core = open(&fixture).await.unwrap();
    let view = core.overhaul(build).await.unwrap().unwrap();
    let row = |view: &ManifestView, key: &str| {
        let row = view.settings.iter().find(|s| s.key == key).unwrap();
        (row.effective.clone(), row.layer.clone())
    };
    assert_eq!(row(&view, "world.fog"), (Scalar::Integer(1), "user".into()));
    assert_eq!(
        row(&view, "world.limit"),
        (Scalar::Integer(10), "mandatory".into())
    );
    assert!(view.drift.is_empty());
    let checks = core.analyze_profile(build, quiet).await.unwrap();
    assert!(!codes(&checks, "overhaul").contains(&"OVERHAUL_CONFIG_DRIFT"));

    // Копия получает нынешние файлы, а ручная правка попадает в «Уборку».
    let copy = core.clone_profile(build, "Копия").await.unwrap();
    assert!(core.overhaul(copy).await.unwrap().unwrap().drift.is_empty());
    let profile = core.db.profile(build).await.unwrap();
    let dir = er_providers::managed::config_dir(&core.workspace, &profile).unwrap();
    fs::write(dir.join(INI), "моё").unwrap();
    assert_eq!(core.overhaul(build).await.unwrap().unwrap().drift, [INI]);
    // Те же значения возвращают файлы сборки.
    let done = edit(&core, fog(Scalar::Integer(1))).await.unwrap();
    assert!(done.changed && done.kept);
    assert!(
        core.overhaul(build)
            .await
            .unwrap()
            .unwrap()
            .drift
            .is_empty()
    );
    let kept = core.leftovers().await.unwrap();
    assert_eq!((kept.len(), kept[0].kind), (1, "config"));
    assert_eq!(
        fs::read_to_string(Path::new(&kept[0].path).join(INI)).unwrap(),
        "моё"
    );
    let history = core.profiles().await.unwrap().profiles;
    let history = history.iter().find(|p| p.id == build).unwrap();
    assert_eq!(history.history.len(), 2);
}
