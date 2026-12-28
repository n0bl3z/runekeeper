//! Большие моды на вымышленных релизах: мастер, две сборки, рецепт, конфликт основ.
use er_core::{
    ContentKind,
    managed::{Role, SaveMethod, Scalar},
};
use er_providers::managed::RecipeRegistry;
use er_storage::Workspace;

use super::*;
use crate::overhaul::*;

/// Автор приложил профиль ME3 и программу запуска, которую ставить нельзя.
pub const DUSKFALL: &[(&str, &str)] = &[
    (
        "Duskfall/duskfall.me3",
        "profileVersion = \"v1\"\nsupports = [{ game = \"eldenring\" }]\npackages = [{ id = \"base\", path = \"content\" }]\nsavefile = \"DUSK.sl2\"\n",
    ),
    ("Duskfall/content/regulation.bin", "dusk"),
    ("Duskfall/content/event/common.emevd.dcx", "dusk"),
    (
        "Duskfall/content/settings.ini",
        "[game]\nscale = 1.5\nlimit = 99\nhints = true\n",
    ),
    ("Duskfall/launcher.exe", "MZ"),
];
/// Незнакомая структура: ни профиля, ни привычных имён папок.
pub const HOLLOW: &[(&str, &str)] = &[
    ("release/core data/regulation.bin", "hollow"),
    ("release/core data/map/m10.msb", "hollow"),
    ("release/extra/msg/item.msgbnd", "hollow"),
    ("release/bin/hollow.dll", "код"),
    ("release/bin/hollow.ini", "[ui]\nmode = dark\n"),
    ("release/update.bat", "echo"),
];

const INI: &str = "Duskfall/content/settings.ini";

fn new_mod(version: &str) -> ReviewChoice {
    ReviewChoice {
        recipe: None,
        mod_id: None,
        version: version.into(),
        variant: None,
    }
}

fn marks(review: &ReviewView) -> Vec<Marked> {
    let list = review.components.iter();
    list.map(|c| mark(&c.path, c.role, c.required)).collect()
}

fn mark(path: &str, role: Role, required: bool) -> Marked {
    Marked {
        path: path.into(),
        role,
        required,
    }
}

async fn plan_request(core: &Core, components: Vec<Marked>, needs: Needs) -> PlanRequest {
    PlanRequest {
        components,
        needs,
        overrides: Default::default(),
        installation_id: core.discover().await.unwrap().installations[0].id,
        runtime_id: core.runtimes().await.unwrap()[0].id,
    }
}

fn confirm(mod_name: &str, profile_name: &str) -> ConfirmRequest {
    ConfirmRequest {
        mod_name: mod_name.into(),
        profile_name: profile_name.into(),
        save_recipe: true,
    }
}

/// Большой мод с профилем автора, как его ставит человек без правок.
pub(super) async fn duskfall(core: &Core, fixture: &Fixture, profile: &str) -> CreatedView {
    let id = core.add_overhaul(zip(fixture, "duskfall.zip", DUSKFALL));
    core.inspect_overhaul(id, silent).await.unwrap();
    let review = core.review_overhaul(id, new_mod("1.0")).await.unwrap();
    let request = plan_request(core, marks(&review), review.needs).await;
    core.plan_overhaul(id, request).await.unwrap();
    core.confirm_overhaul(id, confirm("Сумеречный предел", profile))
        .await
        .unwrap()
}

fn code<T>(result: Result<T>) -> &'static str {
    result.err().unwrap().code
}

fn staging(fixture: &Fixture) -> usize {
    let folder = locations(fixture).library.join("staging");
    let entries = fs::read_dir(folder).unwrap().flatten();
    entries.filter(|e| e.path().is_dir()).count()
}

#[tokio::test]
async fn two_overhauls_live_apart_and_unknown_one_is_reused_by_recipe() {
    let _one = ONE_GAME.lock().await;
    let fixture = installed();
    let core = open(&fixture).await.unwrap();
    let first = duskfall(&core, &fixture, "Сумрак").await;
    assert!(first.recipe_saved && !first.reused);
    assert_eq!(
        core.profiles().await.unwrap().active_id,
        Some(first.profile_id)
    );

    // Незнакомый мод из папки: разметка руками.
    let folder = fixture.root.join("hollow-crown");
    for (path, text) in HOLLOW {
        common::write(folder.join(path), text);
    }
    let id = core.add_overhaul(folder.clone());
    let found = core.inspect_overhaul(id, silent).await.unwrap();
    assert_eq!(found.suggested_name, "hollow-crown");
    assert_eq!(found.excluded, ["release/update.bat"]);
    assert!(found.variants.is_empty() && found.recipes.is_empty());
    let tree = core.overhaul_folder(id, "release").await.unwrap();
    let names: Vec<_> = tree.folders.iter().map(|f| f.path.as_str()).collect();
    assert_eq!(names, ["release/bin", "release/core data", "release/extra"]);
    assert!(tree.files[0].excluded && tree.files[0].role.is_none());
    let bin = core.overhaul_folder(id, "release/bin").await.unwrap();
    let roles: Vec<_> = bin.files.iter().map(|f| f.role).collect();
    assert_eq!(roles, [Some(Role::Native), Some(Role::Config)]);

    let review = core.review_overhaul(id, new_mod("r7")).await.unwrap();
    assert_eq!(review.lookup, "missing");
    let mut needs = review.needs;
    needs.game_patches = vec![" 1.16 ".into(), "".into()];
    needs.save_policy = SaveMethod::DocumentedNative;
    let marked = || {
        vec![
            mark("release/core data", Role::Package, true),
            mark("release/extra", Role::OptionalAddon, false),
            mark("release/bin/hollow.dll", Role::Native, true),
        ]
    };
    // Ошибка разметки не стоит повторной распаковки.
    let bad = vec![mark("release/update.bat", Role::Unknown, true)];
    let request = plan_request(&core, bad, needs.clone()).await;
    assert_eq!(
        code(core.plan_overhaul(id, request).await),
        "INVALID_RECIPE"
    );
    assert_eq!(
        code(core.confirm_overhaul(id, confirm("Х", "Х")).await),
        "OVERHAUL_PLAN_REQUIRED"
    );
    let request = plan_request(&core, marked(), needs.clone()).await;
    let plan = core.plan_overhaul(id, request).await.unwrap();
    assert_eq!(plan.launch.as_str(), "import_only");
    assert_eq!(plan.needs.game_patches, ["1.16"]);
    assert!(plan.excluded.contains(&"release/update.bat".to_owned()));
    // Настройки рядом с DLL мастер находит сам.
    assert_eq!(plan.settings[0].file, "release/bin/hollow.ini");
    assert_eq!(plan.issues[0].severity, "blocker");
    let found: Vec<_> = plan.issues.iter().map(|i| i.code).collect();
    assert!(found.contains(&"OVERHAUL_SAVE_ISOLATION_UNVERIFIED"));
    assert!(found.contains(&"GAME_PATCH_UNCONFIRMED"));
    // Занятое имя не сбрасывает план.
    assert_eq!(
        code(core.confirm_overhaul(id, confirm("Х", "сумрак")).await),
        "PROFILE_NAME_TAKEN"
    );
    let second = core.confirm_overhaul(id, confirm("Полая корона", "Корона"));
    let second = second.await.unwrap();
    assert!(second.recipe_saved);
    assert_ne!(second.mod_id, first.mod_id);

    // Тот же источник: рецепт найден по хешу, файлы общие.
    let id = core.add_overhaul(folder);
    let found = core.inspect_overhaul(id, silent).await.unwrap();
    assert_eq!(found.recipes[0].name.as_deref(), Some("Полая корона"));
    assert_eq!(found.installed[0].mod_id, second.mod_id);
    let choice = ReviewChoice {
        recipe: Some(found.recipes[0].id.clone()),
        ..new_mod("")
    };
    let review = core.review_overhaul(id, choice).await.unwrap();
    assert_eq!(review.lookup, "exact");
    assert!(review.components.iter().all(|c| c.locked));
    // Подменить состав точного рецепта из окна нельзя.
    let request = plan_request(&core, vec![], review.needs).await;
    let plan = core.plan_overhaul(id, request).await.unwrap();
    assert_eq!(plan.components.len(), 4);
    let third = core.confirm_overhaul(id, confirm("", "Корона 2")).await;
    assert_eq!(code(third), "INVALID_VALUE");
    let third = core.confirm_overhaul(id, confirm("Полая корона", "Корона 2"));
    let third = third.await.unwrap();
    assert!(third.reused && !third.recipe_saved && third.notices.is_empty());
    assert_eq!(third.version_id, second.version_id);

    // Две основы вместе: отказ, профиль прежний, пересечения видны.
    let mixed = core
        .set_profile_mod(first.profile_id, second.mod_id, second.version_id)
        .await;
    assert_eq!(code(mixed), "OVERHAUL_BASE_CONFLICT");
    let list = core.profiles().await.unwrap().profiles;
    let kept = list.iter().find(|p| p.id == first.profile_id).unwrap();
    assert_eq!(kept.overhaul.unwrap().version_id, first.version_id);
    assert!(kept.mods.is_empty());
    let common = core.compare_bases(first.profile_id, second.version_id);
    let common = common.await.unwrap();
    assert_eq!(common[0].code, "MERGE_REQUIRED");

    let checks = core.analyze_profile(first.profile_id, quiet).await.unwrap();
    assert_eq!(checks[0].id, "overhaul");
    assert_eq!(checks[0].value.as_deref(), Some("Сумеречный предел, 1.0"));
    assert!(codes(&checks, "overhaul").contains(&"OVERHAUL_RECIPE_MISSING"));
    assert_eq!(
        codes(&checks, "saves"),
        ["OVERHAUL_SAVE_ISOLATION_UNVERIFIED"]
    );
    assert_eq!(staging(&fixture), 0);
}

#[tokio::test]
async fn settings_keep_layers_and_mandatory_values() {
    let _one = ONE_GAME.lock().await;
    let fixture = installed();
    let core = open(&fixture).await.unwrap();
    let id = core.add_overhaul(zip(&fixture, "duskfall.zip", DUSKFALL));
    let found = core.inspect_overhaul(id, silent).await.unwrap();
    assert!(found.variants[0].usable);
    let review = core.review_overhaul(id, new_mod("1.0")).await.unwrap();
    assert_eq!(
        review.save_hint.as_ref().unwrap().file_name.as_deref(),
        Some("DUSK.sl2")
    );
    // Обязательный пакет автора нельзя выбросить.
    let only = vec![mark(INI, Role::Config, false)];
    let request = plan_request(&core, only, review.needs.clone()).await;
    assert_eq!(
        code(core.plan_overhaul(id, request).await),
        "OVERHAUL_CONFIG_CONFLICT"
    );
    let request = plan_request(&core, marks(&review), review.needs.clone()).await;
    core.plan_overhaul(id, request).await.unwrap();
    // Из окна 2.0 приходит как целое 2.
    let mut request = plan_request(&core, marks(&review), review.needs).await;
    let value = |key: &str, v| [(INI.to_owned(), [(key.to_owned(), v)].into())].into();
    request.overrides = value("game.scale", Scalar::Integer(2));
    let plan = core.plan_overhaul(id, request).await.unwrap();
    let row = plan.settings.iter().find(|s| s.key == "game.scale");
    let row = row.unwrap();
    assert_eq!(row.layer, "user");
    assert_eq!(row.effective, Scalar::Float(2.0));
    let made = core.confirm_overhaul(id, confirm("Сумрак", "А")).await;
    let made = made.unwrap();

    // Обязательное значение рецепта выше настройки человека.
    let workspace = Workspace::open(locations(&fixture)).unwrap();
    let registry = RecipeRegistry::open(&workspace).unwrap();
    let hash = found.hash.parse().ok();
    let profile = core.db.profile(made.profile_id).await.unwrap();
    let mut recipe: er_core::managed::Recipe =
        serde_json::from_value(profile.settings["managed"]["recipe"].clone()).unwrap();
    assert_eq!(hash, Some(recipe.release.hash));
    assert_eq!(registry.by_hash(recipe.release.hash).count(), 1);
    recipe.recipe_version = 2;
    recipe.mandatory = value("game.limit", Scalar::Integer(10));
    RecipeRegistry::save(&workspace, &recipe).unwrap();

    let id = core.add_overhaul(fixture.root.join("duskfall.zip"));
    let found = core.inspect_overhaul(id, silent).await.unwrap();
    assert_eq!(found.recipes.len(), 1);
    assert_eq!(found.recipes[0].recipe_version, 2);
    let choice = ReviewChoice {
        recipe: Some(found.recipes[0].id.clone()),
        ..new_mod("")
    };
    let review = core.review_overhaul(id, choice).await.unwrap();
    let mut request = plan_request(&core, vec![], review.needs.clone()).await;
    request.overrides = value("game.limit", Scalar::Integer(50));
    assert_eq!(
        code(core.plan_overhaul(id, request).await),
        "OVERHAUL_SETTING_CONFLICT"
    );
    let request = plan_request(&core, vec![], review.needs).await;
    let plan = core.plan_overhaul(id, request).await.unwrap();
    let row = plan.settings.iter().find(|s| s.key == "game.limit");
    assert_eq!(row.unwrap().layer, "mandatory");
    core.discard_overhaul(id).await.unwrap();
    assert_eq!(staging(&fixture), 0);

    // У копии и у сборки из установленного свои файлы настроек.
    let copy = core.clone_profile(made.profile_id, "Копия").await.unwrap();
    let input = |name: &str| FromInstalled {
        name: name.into(),
        installation_id: profile.installation_id,
        runtime_id: profile.runtime_id,
        mod_id: made.mod_id,
        version_id: made.version_id,
    };
    let again = core.create_overhaul_profile(input("Ещё одна")).await;
    for id in [copy, again.unwrap()] {
        let checks = core.analyze_profile(id, quiet).await.unwrap();
        assert!(!codes(&checks, "overhaul").contains(&"OVERHAUL_CONFIG_DRIFT"));
        let own = workspace
            .profile_dir(id)
            .join("runtime-workspace")
            .join(INI);
        assert!(fs::read_to_string(&own).unwrap().contains("scale = 2.0"));
        fs::write(own, "чужая правка").unwrap();
        let checks = core.analyze_profile(id, quiet).await.unwrap();
        assert!(codes(&checks, "overhaul").contains(&"OVERHAUL_CONFIG_DRIFT"));
        core.remove_profile(id).await.unwrap();
    }
    let view = core.overhaul(made.profile_id).await.unwrap().unwrap();
    assert!(view.settings.iter().any(|s| s.layer == "user"));
    core.remove_profile(made.profile_id).await.unwrap();
    let lost = core.create_overhaul_profile(input("Без состава")).await;
    assert_eq!(code(lost), "OVERHAUL_SOURCE_REQUIRED");
}

#[tokio::test]
async fn purpose_is_chosen_by_hand_and_addon_names_its_base() {
    let _one = ONE_GAME.lock().await;
    let fixture = installed();
    let core = open(&fixture).await.unwrap();
    let base = duskfall(&core, &fixture, "Сумрак").await;
    let path = zip(&fixture, "a.zip", &[("parts/x", "1")]);
    let (addon, version) = install(&core, &path, "Дополнение").await;
    core.classify_mod(addon, ContentKind::OverhaulAddon)
        .await
        .unwrap();
    core.set_profile_mod(base.profile_id, addon, version)
        .await
        .unwrap();
    let dependencies = async || {
        let checks = core.analyze_profile(base.profile_id, quiet).await.unwrap();
        codes(&checks, "dependencies")
    };
    assert_eq!(dependencies().await, ["OVERHAUL_ADDON_UNKNOWN"]);
    let target = |version_ids| {
        Some(TargetInput {
            mod_id: base.mod_id,
            version_ids,
        })
    };
    core.set_addon_target(version, target(vec![Uuid::new_v4()]))
        .await
        .unwrap();
    assert_eq!(dependencies().await, ["OVERHAUL_ADDON_INCOMPATIBLE"]);
    core.set_addon_target(version, target(vec![base.version_id]))
        .await
        .unwrap();
    assert_eq!(dependencies().await, [""; 0]);
    let mods = core.mods().await.unwrap();
    let view = mods.iter().find(|m| m.id == addon).unwrap();
    assert_eq!(view.kind, "overhaul_addon");
    let target = view.versions[0].addon_target.as_ref().unwrap();
    assert_eq!(target.version_ids, [base.version_id]);
    assert!(mods.iter().any(|m| m.versions[0].managed));

    // Мод из обычного профиля основой не станет, пока его оттуда не убрали.
    let error = core.classify_mod(addon, ContentKind::Overhaul).await;
    let error = error.unwrap_err();
    assert_eq!(
        (error.code, error.detail.as_str()),
        ("MOD_IN_PROFILES", "Сумрак")
    );
    core.remove_profile_mod(base.profile_id, addon)
        .await
        .unwrap();
    core.classify_mod(addon, ContentKind::Overhaul)
        .await
        .unwrap();
    let back = core.classify_mod(addon, ContentKind::Ordinary).await;
    assert_eq!(code(back), "OVERHAUL_BASE_CONFLICT");
    let profile = core.db.profile(base.profile_id).await.unwrap();
    let own = FromInstalled {
        name: "Своя основа".into(),
        installation_id: profile.installation_id,
        runtime_id: profile.runtime_id,
        mod_id: addon,
        version_id: version,
    };
    let id = core.create_overhaul_profile(own).await.unwrap();
    assert!(core.overhaul(id).await.unwrap().is_none());
    let checks = core.analyze_profile(id, quiet).await.unwrap();
    assert_eq!(
        codes(&checks, "saves"),
        ["OVERHAUL_SAVE_ISOLATION_UNVERIFIED"]
    );
}

#[tokio::test]
async fn cancelled_inspection_leaves_no_snapshot() {
    let fixture = installed();
    let core = Arc::new(open(&fixture).await.unwrap());
    let id = core.add_overhaul(zip(&fixture, "duskfall.zip", DUSKFALL));
    let stop = core.clone();
    let cancel = move |_| stop.cancel_task(id).unwrap();
    assert_eq!(code(core.inspect_overhaul(id, cancel).await), "CANCELLED");
    assert_eq!(staging(&fixture), 0);
    let empty = fixture.root.join("пусто");
    fs::create_dir(&empty).unwrap();
    let nothing = core.add_overhaul(empty);
    assert_eq!(
        code(core.inspect_overhaul(nothing, silent).await),
        "OVERHAUL_SOURCE_INVALID"
    );
    let early = core.review_overhaul(id, new_mod("1")).await;
    assert_eq!(code(early), "OVERHAUL_NOT_INSPECTED");
    core.inspect_overhaul(id, silent).await.unwrap();
    assert_eq!(staging(&fixture), 1);
    core.discard_overhaul(id).await.unwrap();
    assert_eq!(staging(&fixture), 0);
    assert_eq!(
        code(core.overhaul_folder(id, "").await),
        "ARCHIVE_NOT_SELECTED"
    );
}
