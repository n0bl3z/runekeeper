//! Мастер большого мода и сборки на его основе. Снимок источника, рецепт и план остаются здесь:
//! окно знает номер источника и присылает только выбор человека.
use std::{
    collections::{BTreeMap, BTreeSet},
    fs, io,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

use er_core::{
    ActiveFile, ActiveMod, AddonTarget, Classification, ContentKind, ELDEN_RING, Error, Evidence,
    FileRole, Issue, LaunchStrategy, ModVersion, OverhaulBase, Profile, Provenance, Result,
    RuntimeKind, Severity, Sha256,
    managed::{
        AllowedValues, Classification as Guess, Component, Recipe, Release, Role, SaveHint,
        SaveMethod, Scalar, Settings, Signals, active_files,
    },
    normalized_key,
};
use er_platform::save_runtime;
use er_providers::{
    Limits, Progress, file_role,
    managed::{
        Environment, Inspection, InstallPlan, Lookup, Method, Origin, RecipeRegistry, config_dir,
        config_drift, inspect, reconfigure,
    },
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

use crate::{
    core::{Core, blocking, cancellable, lock, not_found},
    views::{self, InstalledView, IssueView, MAX_FILES},
};

/// Файл или папка, выбранные в системном диалоге.
pub(crate) struct Source {
    path: PathBuf,
    cancel: Arc<AtomicBool>,
    /// UUID нового локального мода. Не меняется, пока мастер открыт.
    mod_id: Uuid,
    pub(crate) state: tokio::sync::Mutex<State>,
}

#[derive(Default)]
pub(crate) struct State {
    pub(crate) inspection: Option<Inspection>,
    /// Релиз и вариант, по которым построена разметка.
    chosen: Option<(Release, Option<String>)>,
    /// Дробные параметры: JavaScript присылает 3.0 как целое 3.
    floats: BTreeSet<(String, String)>,
    plan: Option<InstallPlan>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReviewChoice {
    /// Сохранённый рецепт этого источника: `RecipeView::id`.
    pub recipe: Option<String>,
    /// Большой мод из библиотеки, которому добавляется версия.
    pub mod_id: Option<Uuid>,
    pub version: String,
    pub variant: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Marked {
    pub path: String,
    pub role: Role,
    pub required: bool,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Needs {
    pub game_versions: Vec<String>,
    pub game_patches: Vec<String>,
    pub dlc: Vec<String>,
    pub me3_versions: Vec<String>,
    pub runtimes: Vec<RuntimeKind>,
    pub unsupported_step: Option<String>,
    pub save_policy: SaveMethod,
    pub source_url: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanRequest {
    /// Порядок списка — порядок загрузки.
    pub components: Vec<Marked>,
    pub needs: Needs,
    pub overrides: Settings,
    pub installation_id: Uuid,
    pub runtime_id: Uuid,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConfirmRequest {
    pub mod_name: String,
    pub profile_name: String,
    pub save_recipe: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FromInstalled {
    pub name: String,
    pub installation_id: Uuid,
    pub runtime_id: Uuid,
    pub mod_id: Uuid,
    pub version_id: Uuid,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TargetInput {
    pub mod_id: Uuid,
    pub version_ids: Vec<Uuid>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VariantView {
    pub path: String,
    pub method: Method,
    pub components: usize,
    pub blockers: Vec<String>,
    /// Профиль можно взять за основу разметки.
    pub usable: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecipeView {
    pub id: String,
    /// Название мода, если он уже в библиотеке.
    pub name: Option<String>,
    pub version: String,
    pub recipe_version: u32,
    pub origin: Origin,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InventoryView {
    pub id: Uuid,
    pub suggested_name: String,
    pub hash: String,
    pub size_bytes: u64,
    pub free_bytes: u64,
    pub file_count: usize,
    pub excluded: Vec<String>,
    pub variants: Vec<VariantView>,
    pub recipes: Vec<RecipeView>,
    /// Версии, уже установленные из этого источника.
    pub installed: Vec<InstalledView>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FolderView {
    pub folders: Vec<EntryView>,
    pub files: Vec<EntryView>,
    /// Сколько всего записей в папке: списки ограничены.
    pub total: usize,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EntryView {
    pub path: String,
    pub size_bytes: u64,
    /// Файлов внутри папки, у файла 1.
    pub files: usize,
    /// Подходящая роль. `None` — файл отдельно не размечается.
    pub role: Option<Role>,
    /// Программы и скрипты не устанавливаются.
    pub excluded: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ComponentView {
    pub path: String,
    pub role: Role,
    pub required: bool,
    pub evidence: String,
    /// Состав задан автором или рецептом.
    pub locked: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReviewView {
    pub classification: Guess,
    pub confidence: u8,
    pub evidence: Vec<String>,
    pub method: Method,
    pub source: String,
    /// `exact`, `outdated` или `missing`.
    pub lookup: &'static str,
    pub differences: Vec<String>,
    pub components: Vec<ComponentView>,
    pub needs: Needs,
    pub save_hint: Option<SaveHint>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingView {
    pub file: String,
    pub key: String,
    pub author: Scalar,
    pub effective: Scalar,
    /// `author`, `user` или `mandatory`.
    pub layer: String,
    pub allowed: Option<Vec<Scalar>>,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct CollisionView {
    pub path: String,
    pub previous: String,
    pub winner: String,
    pub identical: bool,
}

/// Манифест сборки: перед установкой и в готовом профиле.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ManifestView {
    pub version: String,
    pub hash: String,
    pub recipe_version: u32,
    pub launch: LaunchStrategy,
    pub support: Vec<Value>,
    pub issues: Vec<IssueView>,
    pub components: Vec<ComponentView>,
    pub collisions: Vec<CollisionView>,
    pub collision_count: usize,
    pub excluded: Vec<String>,
    pub excluded_count: usize,
    pub settings: Vec<SettingView>,
    /// Файлы настроек готовой сборки, которые изменились или пропали.
    pub drift: Vec<String>,
    pub needs: Needs,
    pub save_hint: Option<SaveHint>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CreatedView {
    pub profile_id: Uuid,
    pub mod_id: Uuid,
    pub version_id: Uuid,
    /// Файлы уже были в библиотеке и второй раз не копировались.
    pub reused: bool,
    pub recipe_saved: bool,
    /// Сборка создана, а рецепт записать не удалось.
    pub notices: Vec<IssueView>,
}

#[derive(Debug, Serialize)]
pub struct ConfiguredView {
    /// `false` — значения и файлы уже такие, снимок не делался.
    pub changed: bool,
    /// Файлы, изменённые вручную, отложены.
    pub kept: bool,
}

/// Разбор `profiles.settings.managed`. Пишет его er-providers.
#[derive(Deserialize)]
struct Managed {
    recipe: Recipe,
    ordered_components: Vec<String>,
    collisions: Vec<CollisionView>,
    excluded: Vec<String>,
    diff: BTreeMap<String, BTreeMap<String, Setting>>,
    config_hashes: BTreeMap<String, Sha256>,
    support: Vec<Value>,
    blockers: Vec<String>,
    launch: LaunchStrategy,
}

#[derive(Deserialize)]
struct Setting {
    author: Scalar,
    effective: Scalar,
    source: String,
}

fn managed(value: &Value) -> Result<Managed> {
    serde_json::from_value(value.clone()).map_err(|e| {
        Error::new(
            "OVERHAUL_MANIFEST_INVALID",
            "Манифест сборки не читается",
            e,
            "Импортируйте источник заново и создайте новый профиль",
        )
    })
}

/// Возвращает дробный тип значениям, которые JavaScript прислал целыми.
fn restore_floats(overrides: &mut Settings, floats: &BTreeSet<(String, String)>) {
    for (file, keys) in overrides {
        for (name, value) in keys {
            if let Scalar::Integer(n) = *value
                && floats.contains(&(file.clone(), name.clone()))
            {
                *value = Scalar::Float(n as f64);
            }
        }
    }
}

/// Игра, среда и движок профиля сейчас. Манифест помнит только те, что были при создании.
struct Now {
    game: Option<String>,
    runtime: RuntimeKind,
    engine: Option<String>,
}

const UNCHECKED: &str = "Сверьте требование с описанием автора. До проверки запуск закрыт";

/// Причины, которые относятся к самой основе, а не к игре или модам профиля.
pub fn describes_base(code: &str) -> bool {
    code.starts_with("OVERHAUL_") || BASE_CODES.contains(&code)
}

const BASE_CODES: &[&str] = &[
    "GAME_VERSION_UNCONFIRMED",
    "GAME_PATCH_UNCONFIRMED",
    "ME3_VERSION_UNCONFIRMED",
    "ENGINE_FEATURE_UNCONFIRMED",
    "DLC_UNCONFIRMED",
    "AUTHOR_VERSION_UNCONFIRMED",
    "ME3_OPTION_UNSUPPORTED",
    "NATIVE_DLL_UNVERIFIED",
];

/// Запись `blockers` вида `КОД: подробность` → замечание с причиной и советом.
fn explain(entry: &str) -> (Error, String) {
    let (code, detail) = entry.split_once(": ").unwrap_or((entry, ""));
    let blocker = |code, message, fix| Error::new(code, message, detail, fix);
    let warning = |code, message| Error {
        severity: Severity::Warning,
        ..Error::new(code, message, detail, UNCHECKED)
    };
    let error = match code {
        "OVERHAUL_SAVE_ISOLATION_UNVERIFIED" => blocker(
            "OVERHAUL_SAVE_ISOLATION_UNVERIFIED",
            "Не доказано, что у сборки отдельное сохранение",
            "Дождитесь проверки способа сохранения для этого релиза и среды",
        ),
        "OVERHAUL_UNSUPPORTED_STEP" | "OVERHAUL_MANAGED_LAUNCH_UNSUPPORTED" => blocker(
            "OVERHAUL_MANAGED_LAUNCH_UNSUPPORTED",
            "Обязательный шаг автора Runekeeper не выполняет",
            "Храните сборку в библиотеке. Программы автора Runekeeper не запускает",
        ),
        "OVERHAUL_UNSUPPORTED_COMPONENT" => blocker(
            "OVERHAUL_UNSUPPORTED_COMPONENT",
            "Обязательный компонент не поддерживается",
            "Храните сборку в библиотеке или уточните разметку по описанию автора",
        ),
        "MOD_FILES_MISSING" => blocker(
            "MOD_FILES_MISSING",
            "В источнике нет обязательного файла",
            "Скачайте полный релиз у автора и импортируйте его",
        ),
        "ME3_OPTION_UNSUPPORTED" => blocker(
            "ME3_OPTION_UNSUPPORTED",
            "Профиль автора требует параметр ME3, который не проверен",
            "Храните сборку в библиотеке до поддержки этого параметра",
        ),
        "RUNTIME_UNCONFIRMED" => warning(
            "OVERHAUL_RUNTIME_UNSUPPORTED",
            "Среда запуска для этого релиза не подтверждена",
        ),
        "GAME_VERSION_UNCONFIRMED" => warning(
            "GAME_VERSION_UNCONFIRMED",
            "Версия игры для этого релиза не подтверждена",
        ),
        "ME3_VERSION_UNCONFIRMED" => warning(
            "ME3_VERSION_UNCONFIRMED",
            "Версия ME3 для этого релиза не подтверждена",
        ),
        "GAME_PATCH_UNCONFIRMED" => {
            warning("GAME_PATCH_UNCONFIRMED", "Нужный патч игры не проверен")
        }
        "ENGINE_FEATURE_UNCONFIRMED" => warning(
            "ENGINE_FEATURE_UNCONFIRMED",
            "Нужная возможность ME3 не проверена",
        ),
        "DLC_UNCONFIRMED" => warning("DLC_UNCONFIRMED", "Наличие нужного DLC не проверено"),
        "AUTHOR_VERSION_UNCONFIRMED" => warning(
            "AUTHOR_VERSION_UNCONFIRMED",
            "Автор указал минимальную версию игры, она не проверена",
        ),
        "NATIVE_DLL_UNVERIFIED" => {
            warning("NATIVE_DLL_UNVERIFIED", "Сборка загружает сторонние DLL")
        }
        _ => {
            let unread = Error::new(
                "OVERHAUL_PROFILE_UNREADABLE",
                "Профиль автора прочитан не полностью",
                entry,
                "Сверьте состав сборки с описанием автора",
            );
            return (unread, entry.into());
        }
    };
    (error, detail.into())
}

impl Managed {
    fn floats(&self) -> BTreeSet<(String, String)> {
        let rows = self.diff.iter();
        rows.flat_map(|(file, keys)| keys.iter().map(move |(key, v)| (file, key, v)))
            .filter(|(_, _, v)| matches!(v.author, Scalar::Float(_)))
            .map(|(file, key, _)| (file.clone(), key.clone()))
            .collect()
    }

    /// Одно замечание на код: подробности собраны в `files`.
    fn issues(&self, now: &Now, base: Option<Uuid>) -> Vec<Issue> {
        let needs = &self.recipe.requirements;
        let mut entries: Vec<String> = self.blockers.clone();
        // Эти три ответа зависят от текущих настроек профиля.
        let known = |list: &[String], value: &Option<String>| {
            value.as_ref().is_some_and(|value| list.contains(value))
        };
        for (code, confirmed, value) in [
            (
                "GAME_VERSION_UNCONFIRMED",
                known(&needs.game_versions, &now.game),
                now.game.as_deref(),
            ),
            (
                "ME3_VERSION_UNCONFIRMED",
                known(&needs.me3_versions, &now.engine),
                now.engine.as_deref(),
            ),
            (
                "RUNTIME_UNCONFIRMED",
                needs.runtimes.contains(&now.runtime),
                Some(now.runtime.as_str()),
            ),
        ] {
            entries.retain(|entry| entry != code);
            if !confirmed {
                entries.push(format!("{code}: {}", value.unwrap_or("не определена")));
            }
        }
        let mut issues: Vec<Issue> = vec![];
        for entry in &entries {
            let (error, detail) = explain(entry);
            let found = issues.iter_mut().find(|i| i.error.code == error.code);
            let issue = match found {
                Some(issue) => issue,
                None => {
                    issues.push(Issue {
                        error,
                        mod_ids: base.into_iter().collect(),
                        files: vec![],
                    });
                    issues.last_mut().expect("только что добавлено")
                }
            };
            if !detail.is_empty() {
                if issue.error.detail.is_empty() {
                    issue.error.detail.clone_from(&detail);
                }
                issue.files.push(detail);
            }
        }
        // Отчёт об испытании в рецепте — слова автора рецепта, а не проверка.
        issues.push(Issue {
            error: Error {
                severity: Severity::Warning,
                ..Error::new(
                    "OVERHAUL_RECIPE_MISSING",
                    "Проверенного рецепта для этого релиза нет",
                    &self.recipe.release.version,
                    "Сборку можно хранить и настраивать. Запуск откроется после проверки релиза",
                )
            },
            mod_ids: base.into_iter().collect(),
            files: vec![],
        });
        issues
    }

    fn view(self, now: &Now, base: Option<Uuid>) -> ManifestView {
        let issues = views::issues(self.issues(now, base));
        let Self {
            recipe,
            ordered_components,
            mut collisions,
            mut excluded,
            diff,
            ..
        } = self;
        let (collision_count, excluded_count) = (collisions.len(), excluded.len());
        collisions.truncate(MAX_FILES);
        excluded.truncate(MAX_FILES);
        let find = |id: &String| recipe.components.iter().find(|c| c.component_id == *id);
        ManifestView {
            version: recipe.release.version.clone(),
            hash: recipe.release.hash.to_string(),
            recipe_version: recipe.recipe_version,
            launch: self.launch,
            support: self.support,
            issues,
            components: ordered_components
                .iter()
                .filter_map(find)
                .map(|c| component(c, true))
                .collect(),
            collisions,
            collision_count,
            excluded,
            excluded_count,
            settings: settings(diff, &recipe.allowed_values),
            drift: vec![],
            needs: needs(&recipe),
            save_hint: recipe.save_hint,
        }
    }
}

fn settings(
    diff: BTreeMap<String, BTreeMap<String, Setting>>,
    allowed: &AllowedValues,
) -> Vec<SettingView> {
    let rows = diff.into_iter().flat_map(|(file, keys)| {
        keys.into_iter().map(move |(key, value)| SettingView {
            allowed: allowed.get(&file).and_then(|k| k.get(&key)).cloned(),
            file: file.clone(),
            key,
            author: value.author,
            effective: value.effective,
            layer: value.source,
        })
    });
    rows.collect()
}

pub(crate) fn component(item: &Component, locked: bool) -> ComponentView {
    ComponentView {
        path: item.relative_path.clone(),
        role: item.role,
        required: item.required,
        evidence: item.source_evidence.clone(),
        locked,
    }
}

pub(crate) fn needs(recipe: &Recipe) -> Needs {
    let r = &recipe.requirements;
    Needs {
        game_versions: r.game_versions.clone(),
        game_patches: r.game_patches.clone(),
        dlc: r.dlc.clone(),
        me3_versions: r.me3_versions.clone(),
        runtimes: r.runtimes.clone(),
        unsupported_step: r.unsupported_step.clone(),
        save_policy: recipe.save_policy,
        source_url: recipe.source_url.clone(),
    }
}

/// Выбор человека поверх черновика. Релиз, статус и разрешения из окна не приходят.
fn edit(mut recipe: Recipe, marked: Vec<Marked>, needs: Needs) -> Recipe {
    let old = std::mem::take(&mut recipe.components);
    let marked = marked.into_iter().map(|item| {
        let same = |c: &&Component| c.relative_path == item.path && c.role == item.role;
        match old.iter().find(same) {
            Some(c) => Component {
                required: item.required,
                ..c.clone()
            },
            None => Component {
                component_id: item.path.clone(),
                role: item.role,
                relative_path: item.path,
                required: item.required,
                source_evidence: "Выбрано пользователем в мастере".into(),
                hash: None,
                load_before: vec![],
                load_after: vec![],
            },
        }
    });
    recipe.components = marked.collect();
    let clean = |list: Vec<String>| -> Vec<String> {
        let list = list.into_iter().map(|v| v.trim().to_owned());
        list.filter(|v| !v.is_empty()).collect()
    };
    let text = |value: Option<String>| clean(value.into_iter().collect()).pop();
    let r = &mut recipe.requirements;
    r.game_versions = clean(needs.game_versions);
    r.game_patches = clean(needs.game_patches);
    r.dlc = clean(needs.dlc);
    r.me3_versions = clean(needs.me3_versions);
    r.runtimes = needs.runtimes;
    r.unsupported_step = text(needs.unsupported_step);
    recipe.save_policy = needs.save_policy;
    recipe.source_url = text(needs.source_url);
    recipe
}

pub(crate) fn key(release: &Release) -> String {
    let text = serde_json::to_vec(release).expect("релиз состоит из строк");
    Sha256::of(&text).to_string()
}

fn chosen_by_user(basis: &str) -> Provenance {
    Provenance {
        source: Evidence::User,
        basis: basis.into(),
    }
}

pub(crate) fn not_inspected(id: Uuid) -> Error {
    Error::new(
        "OVERHAUL_NOT_INSPECTED",
        "Источник нужно проверить заново",
        id,
        "Повторите проверку источника",
    )
}

impl Core {
    pub fn add_overhaul(&self, path: PathBuf) -> Uuid {
        let id = Uuid::new_v4();
        let source = Source {
            path,
            cancel: Default::default(),
            mod_id: Uuid::new_v4(),
            state: Default::default(),
        };
        lock(&self.sources_open).insert(id, Arc::new(source));
        id
    }

    pub(crate) fn source(&self, id: Uuid) -> Result<Arc<Source>> {
        let found = lock(&self.sources_open).get(&id).cloned();
        found.ok_or_else(|| {
            Error::new(
                "ARCHIVE_NOT_SELECTED",
                "Источник больше не выбран",
                id,
                "Выберите архив или папку заново",
            )
        })
    }

    pub(crate) fn cancel_overhaul(&self, id: Uuid) -> bool {
        let source = lock(&self.sources_open).get(&id).cloned();
        source.is_some_and(|source| {
            source.cancel.store(true, Ordering::Relaxed);
            true
        })
    }

    /// Окно мастера закрыто. Временный снимок удаляется вне потока команд.
    pub async fn discard_overhaul(&self, id: Uuid) -> Result<()> {
        self.cancel_overhaul(id);
        let source = lock(&self.sources_open).remove(&id);
        blocking(move || drop(source)).await
    }

    pub(crate) async fn recipes(&self) -> Result<RecipeRegistry> {
        let workspace = self.workspace.clone();
        blocking(move || RecipeRegistry::open(&workspace)).await?
    }

    pub async fn inspect_overhaul(
        &self,
        id: Uuid,
        report: impl FnMut(Progress) + Send + 'static,
    ) -> Result<InventoryView> {
        let source = self.source(id)?;
        let mut state = source.state.lock().await;
        *state = State::default();
        let (workspace, path) = (self.workspace.clone(), source.path.clone());
        let progress = cancellable(&source.cancel, report);
        let found = blocking(move || inspect(&workspace, &path, Limits::default(), progress));
        let found = found.await?.map_err(|e| match e.code {
            // Общий код ядра говорит о рецепте, а человек ещё только выбрал файл.
            "INVALID_RECIPE" => Error::new(
                "OVERHAUL_SOURCE_INVALID",
                "Этот источник импортировать нельзя",
                e.detail,
                "Выберите архив автора или распакованную папку мода. Пустые папки, ссылки и повторы имён не подходят",
            ),
            _ => e,
        })?;

        let mods = self.db.mods().await?;
        let inventory = found.inventory();
        let usable = |c: &er_providers::managed::Discovery| {
            c.blockers.is_empty() && !c.components.is_empty()
        };
        let best = inventory.candidates.iter().find(|c| usable(c));
        let best = best.map(|c| c.method);
        let mut recipes: Vec<RecipeView> = vec![];
        for (origin, recipe) in self.recipes().await?.by_hash(inventory.hash) {
            let release = &recipe.release;
            let id = key(release);
            // Из редакций одного рецепта ядро само берёт старшую.
            if let Some(old) = recipes.iter_mut().find(|r| r.id == id) {
                old.recipe_version = old.recipe_version.max(recipe.recipe_version);
                continue;
            }
            let mut known = mods.iter();
            let known = known.find(|m| m.provider_mod_id.as_ref() == Some(&release.mod_id));
            recipes.push(RecipeView {
                id,
                name: known.map(|m| m.name.clone()),
                version: release.version.clone(),
                recipe_version: recipe.recipe_version,
                origin,
            });
        }
        let mut installed = vec![];
        for item in &mods {
            for version in self.db.mod_versions(item.id).await? {
                if version.archive_hash == Some(inventory.hash) {
                    installed.push(InstalledView {
                        mod_id: item.id,
                        version: version.version_label,
                    });
                }
            }
        }
        let name = if source.path.is_dir() {
            source.path.file_name()
        } else {
            source.path.file_stem()
        };
        let view = InventoryView {
            id,
            suggested_name: name.unwrap_or_default().to_string_lossy().into_owned(),
            hash: inventory.hash.to_string(),
            size_bytes: inventory.bytes,
            free_bytes: inventory.free_before,
            file_count: inventory.files.len(),
            excluded: inventory
                .excluded_executables
                .iter()
                .take(MAX_FILES)
                .cloned()
                .collect(),
            variants: inventory
                .candidates
                .iter()
                .map(|c| VariantView {
                    path: c.evidence.clone(),
                    method: c.method,
                    components: c.components.len(),
                    blockers: c.blockers.clone(),
                    usable: usable(c) && Some(c.method) == best,
                })
                .collect(),
            recipes,
            installed,
        };
        state.inspection = Some(found);
        Ok(view)
    }

    /// Содержимое одной папки источника: дерево раскрывается по частям.
    pub async fn overhaul_folder(&self, id: Uuid, folder: &str) -> Result<FolderView> {
        let source = self.source(id)?;
        let state = source.state.lock().await;
        let found = state.inspection.as_ref().ok_or_else(|| not_inspected(id))?;
        let inventory = found.inventory();
        let prefix = match folder {
            "" => String::new(),
            path => format!("{path}/"),
        };
        let mut folders: BTreeMap<&str, EntryView> = BTreeMap::new();
        let mut files = vec![];
        for entry in inventory.files {
            let Some(rest) = entry.path.strip_prefix(&prefix) else {
                continue;
            };
            if let Some((name, _)) = rest.split_once('/') {
                let item = folders.entry(name).or_insert_with(|| EntryView {
                    path: format!("{prefix}{name}"),
                    size_bytes: 0,
                    files: 0,
                    role: Some(Role::Package),
                    excluded: false,
                });
                item.size_bytes += entry.size;
                item.files += 1;
                continue;
            }
            let excluded = inventory.excluded_executables.contains(&entry.path);
            let lower = entry.path.to_lowercase();
            let role = match file_role(&entry.path) {
                _ if excluded => None,
                FileRole::Native => Some(Role::Native),
                FileRole::Proxy => Some(Role::Proxy),
                FileRole::Config if lower.ends_with(".ini") || lower.ends_with(".toml") => {
                    Some(Role::Config)
                }
                _ => None,
            };
            files.push(EntryView {
                path: entry.path.clone(),
                size_bytes: entry.size,
                files: 1,
                role,
                excluded,
            });
        }
        let total = folders.len() + files.len();
        // Размечаемые файлы не должны пропасть за пределом списка.
        files.sort_by(|a, b| (a.role.is_none(), &a.path).cmp(&(b.role.is_none(), &b.path)));
        files.truncate(MAX_FILES);
        Ok(FolderView {
            folders: folders.into_values().take(MAX_FILES).collect(),
            files,
            total,
        })
    }

    async fn release(
        &self,
        source: &Source,
        hash: Sha256,
        choice: &ReviewChoice,
        registry: &RecipeRegistry,
    ) -> Result<Release> {
        if let Some(id) = &choice.recipe {
            let mut same = registry.by_hash(hash).map(|(_, r)| &r.release);
            return same.find(|r| key(r) == *id).cloned().ok_or_else(|| {
                Error::new(
                    "OVERHAUL_RECIPE_MISSING",
                    "Сохранённый рецепт больше не найден",
                    id,
                    "Повторите проверку источника",
                )
            });
        }
        let mut release = Release {
            provider: "local".into(),
            game: ELDEN_RING.into(),
            mod_id: source.mod_id.to_string(),
            file_id: hash.to_string(),
            version: choice.version.trim().into(),
            hash,
        };
        if let Some(id) = choice.mod_id {
            let mut known: Option<Release> = None;
            for version in self.db.mod_versions(id).await? {
                let stored = version.manifest["managed_release"].clone();
                let Ok(stored) = serde_json::from_value::<Release>(stored) else {
                    continue;
                };
                if stored.hash == hash {
                    return Ok(stored);
                }
                known = Some(stored);
            }
            let known = known.ok_or_else(|| not_found("Большой мод не найден в библиотеке", id))?;
            release.provider = known.provider;
            release.game = known.game;
            release.mod_id = known.mod_id;
        }
        Ok(release)
    }

    /// Предлагает назначение, состав и требования. Ничего не записывает.
    pub async fn review_overhaul(&self, id: Uuid, choice: ReviewChoice) -> Result<ReviewView> {
        let source = self.source(id)?;
        let mut state = source.state.lock().await;
        let found = state.inspection.clone().ok_or_else(|| not_inspected(id))?;
        let registry = self.recipes().await?;
        let hash = found.inventory().hash;
        let release = self.release(&source, hash, &choice, &registry).await?;
        let lookup = match registry.lookup(&release) {
            Lookup::Exact { .. } => "exact",
            Lookup::Outdated => "outdated",
            Lookup::Missing => "missing",
        };
        let review = found.review(
            release.clone(),
            &registry,
            &Signals::default(),
            choice.variant.as_deref(),
        )?;
        let (draft, selected) = (review.draft(), review.selected());
        let author = matches!(selected.method, Method::Me2 | Method::Me3);
        let locked = |c: &Component| {
            lookup == "exact"
                || author && c.required && matches!(c.role, Role::Package | Role::Native)
        };
        let guess = review.assessment();
        let view = ReviewView {
            classification: guess.classification,
            confidence: guess.confidence,
            evidence: guess.evidence.clone(),
            method: selected.method,
            source: selected.evidence.clone(),
            lookup,
            differences: review.differences().to_vec(),
            components: draft
                .components
                .iter()
                .map(|c| component(c, locked(c)))
                .collect(),
            needs: needs(&draft),
            save_hint: draft.save_hint,
        };
        state.chosen = Some((release, choice.variant));
        state.plan = None;
        state.floats.clear();
        Ok(view)
    }

    /// Предпросмотр манифеста. Повторный вызов с другими настройками источник не распаковывает.
    pub async fn plan_overhaul(&self, id: Uuid, request: PlanRequest) -> Result<ManifestView> {
        let source = self.source(id)?;
        let mut state = source.state.lock().await;
        let found = state.inspection.clone().ok_or_else(|| not_inspected(id))?;
        let (release, variant) = state.chosen.clone().ok_or_else(|| not_inspected(id))?;
        state.plan = None;

        let runtime = save_runtime(&self.db, self.find_runtime(request.runtime_id).await?).await?;
        let engine = self.installed_engine().await?;
        let environment = Environment::load(
            &self.db,
            request.installation_id,
            runtime.id,
            engine.as_ref().map(|e| e.id),
        )
        .await?;
        let mut overrides = request.overrides;
        restore_floats(&mut overrides, &state.floats);
        let registry = self.recipes().await?;
        let (components, wanted) = (request.components, request.needs);
        let plan = blocking(move || {
            let exact = matches!(registry.lookup(&release), Lookup::Exact { .. });
            let review =
                found.review(release, &registry, &Signals::default(), variant.as_deref())?;
            let draft = review.draft();
            // Условия точного рецепта в мастере не меняются.
            let recipe = if exact {
                draft
            } else {
                edit(draft, components, wanted)
            };
            review.plan(recipe, overrides, environment)
        });
        let plan = plan.await??;
        let manifest = serde_json::to_value(plan.manifest()).expect("манифест из строк и чисел");
        let manifest = managed(&manifest)?;
        state.floats = manifest.floats();
        state.plan = Some(plan);
        let now = Now {
            game: self.find_game(request.installation_id).await?.version,
            runtime: runtime.kind,
            engine: engine.map(|e| e.version),
        };
        Ok(manifest.view(&now, None))
    }

    /// Человек подтвердил назначение и план: версия, приватные настройки и профиль.
    pub async fn confirm_overhaul(&self, id: Uuid, request: ConfirmRequest) -> Result<CreatedView> {
        let source = self.source(id)?;
        let mut state = source.state.lock().await;
        let (mod_name, name) = (request.mod_name.trim(), request.profile_name.trim());
        // Ошибка в имени не должна стоить повторной распаковки.
        if mod_name.is_empty() || name.is_empty() {
            return Err(Error::new(
                "INVALID_VALUE",
                "Не заполнено название",
                "",
                "Введите названия мода и профиля",
            ));
        }
        self.check_name(name).await?;
        let plan = state.plan.take().ok_or_else(|| {
            Error::new(
                "OVERHAUL_PLAN_REQUIRED",
                "План сборки устарел",
                id,
                "Откройте предпросмотр ещё раз",
            )
        })?;
        state.inspection = None;
        let first = self.profiles().await?.active_id.is_none();
        let basis = "Подтверждено в мастере импорта Runekeeper";
        let done = plan.install(&self.db, mod_name, name, basis).await?;
        if first {
            let _ = self.set_active_profile(done.profile.id).await;
        }
        let mut notices = vec![];
        let mut recipe_saved = false;
        if request.save_recipe {
            let (workspace, recipe) = (self.workspace.clone(), done.manifest.recipe);
            // Рецепт, по которому сборка создана, уже сохранён.
            let saved = blocking(move || {
                let registry = RecipeRegistry::open(&workspace)?;
                match registry.lookup(&recipe.release) {
                    Lookup::Exact { .. } => Ok(false),
                    _ => RecipeRegistry::save(&workspace, &recipe).map(|()| true),
                }
            });
            match saved.await.and_then(|saved| saved) {
                Ok(saved) => recipe_saved = saved,
                Err(e) => notices = views::errors(&[e]),
            }
        }
        lock(&self.sources_open).remove(&id);
        Ok(CreatedView {
            profile_id: done.profile.id,
            mod_id: done.version.mod_id,
            version_id: done.version.id,
            reused: done.reused,
            recipe_saved,
            notices,
        })
    }

    async fn check_name(&self, name: &str) -> Result<()> {
        let taken = |p: &Profile| p.name.to_lowercase() == name.to_lowercase();
        if self.db.profiles().await?.iter().any(taken) {
            return Err(Error::new(
                "PROFILE_NAME_TAKEN",
                "Профиль с таким именем уже есть",
                name,
                "Выберите другое имя",
            ));
        }
        Ok(())
    }

    /// Профиль на уже установленной основе. Состав и настройки берутся у сборки с той же версией.
    pub async fn create_overhaul_profile(&self, input: FromInstalled) -> Result<Uuid> {
        self.check_name(input.name.trim()).await?;
        let version = self.version(input.mod_id, input.version_id).await?;
        let donor = self.donor(version.id).await?;
        if donor.is_none() && version.manifest["managed_release"].is_object() {
            return Err(Error::new(
                "OVERHAUL_SOURCE_REQUIRED",
                "Состав этой сборки хранился в удалённом профиле",
                &version.version_label,
                "Импортируйте тот же архив или папку ещё раз: файлы второй раз не копируются",
            ));
        }
        let runtime = save_runtime(&self.db, self.find_runtime(input.runtime_id).await?).await?;
        let mut profile = Profile::new_overhaul(
            input.name.trim(),
            input.installation_id,
            runtime.id,
            &version,
            LaunchStrategy::ImportOnly,
        );
        profile.engine_version_id = self.installed_engine().await?.map(|e| e.id);
        if let Some(donor) = &donor {
            profile.settings = donor.settings.clone();
        }
        let first = self.profiles().await?.active_id.is_none();
        self.db.save_profile(&profile).await?;
        if let Some(donor) = donor
            && let Err(e) = self.copy_private(donor.id, &profile).await
        {
            self.db.delete_profile(profile.id).await?;
            return Err(e);
        }
        if first {
            let _ = self.set_active_profile(profile.id).await;
        }
        Ok(profile.id)
    }

    pub(crate) async fn version(&self, mod_id: Uuid, version_id: Uuid) -> Result<ModVersion> {
        let versions = self.db.mod_versions(mod_id).await?;
        let mut versions = versions.into_iter();
        versions
            .find(|v| v.id == version_id)
            .ok_or_else(|| not_found("Версия мода не найдена", version_id))
    }

    /// Сборка, у которой есть манифест этой версии.
    pub(crate) async fn donor(&self, version_id: Uuid) -> Result<Option<Profile>> {
        let fits = |p: &Profile| {
            p.overhaul.is_some_and(|b| b.version_id == version_id)
                && p.settings["managed"].is_object()
        };
        Ok(self.db.profiles().await?.into_iter().find(fits))
    }

    /// Копирует приватные настройки сборки. Изменённый файл копируется как есть: о нём скажет диагностика.
    pub(crate) async fn copy_private(&self, from: Uuid, to: &Profile) -> Result<()> {
        if !to.settings["managed"].is_object() {
            return Ok(());
        }
        let files = managed(&to.settings["managed"])?.config_hashes;
        // Имя папки у копии то же, что у исходной сборки.
        let origin = Profile {
            id: from,
            ..to.clone()
        };
        let source = config_dir(&self.workspace, &origin)?;
        let target = config_dir(&self.workspace, to)?;
        let copy = move || -> io::Result<()> {
            for name in files.keys() {
                if normalized_key(name).is_err() || !source.join(name).is_file() {
                    continue;
                }
                let path = target.join(name);
                fs::create_dir_all(path.parent().expect("файл внутри папки профиля"))?;
                fs::copy(source.join(name), path)?;
            }
            Ok(())
        };
        blocking(copy).await?.map_err(|e| {
            Error::new(
                "OVERHAUL_IO",
                "Не удалось скопировать настройки сборки",
                e,
                "Проверьте свободное место и доступ к папке данных",
            )
        })
    }

    async fn now(&self, profile: &Profile) -> Result<Now> {
        let engines = self.db.engine_versions().await?;
        let mut engines = engines.into_iter();
        let engine = engines.find(|e| Some(e.id) == profile.engine_version_id);
        Ok(Now {
            game: self.find_game(profile.installation_id).await?.version,
            runtime: self.find_runtime(profile.runtime_id).await?.kind,
            engine: engine.map(|e| e.version),
        })
    }

    pub(crate) async fn base_issues(&self, profile: &Profile) -> Result<Vec<Issue>> {
        let Some(base) = profile.overhaul else {
            return Ok(vec![]);
        };
        if !profile.settings["managed"].is_object() {
            return Ok(vec![]);
        }
        let now = self.now(profile).await?;
        Ok(managed(&profile.settings["managed"])?.issues(&now, Some(base.mod_id)))
    }

    pub(crate) async fn base_label(&self, base: OverhaulBase) -> Result<Option<String>> {
        let version = self.version(base.mod_id, base.version_id).await?;
        let mods = self.db.mods().await?;
        let item = mods.into_iter().find(|m| m.id == base.mod_id);
        Ok(item.map(|m| format!("{}, {}", m.name, version.version_label)))
    }

    /// Состав и слои настроек сборки. `None` — основа назначена вручную, манифеста у неё нет.
    pub async fn overhaul(&self, profile_id: Uuid) -> Result<Option<ManifestView>> {
        let profile = self.db.profile(profile_id).await?;
        let Some(base) = profile.overhaul else {
            return Ok(None);
        };
        if !profile.settings["managed"].is_object() {
            return Ok(None);
        }
        let now = self.now(&profile).await?;
        let mut view = managed(&profile.settings["managed"])?.view(&now, Some(base.mod_id));
        let workspace = self.workspace.clone();
        view.drift = blocking(move || config_drift(&workspace, &profile)).await??;
        Ok(Some(view))
    }

    /// Заменяет ваши значения в готовой сборке. Прежняя сборка остаётся в истории.
    pub async fn configure_overhaul(
        &self,
        profile_id: Uuid,
        mut overrides: Settings,
    ) -> Result<ConfiguredView> {
        let profile = self.db.profile(profile_id).await?;
        let manifest = managed(&profile.settings["managed"])?;
        restore_floats(&mut overrides, &manifest.floats());
        let done = reconfigure(&self.workspace, &self.db, profile_id, overrides);
        let done = done.await.map_err(|e| match e.code {
            // Общий код ядра говорит о рецепте, а человек менял значение.
            "INVALID_RECIPE" => Error::new(
                "SETTING_INVALID",
                "Значение не подходит",
                e.detail,
                "Проверьте тип и допустимые значения. Настройки сборки не изменены",
            ),
            _ => e,
        })?;
        Ok(ConfiguredView {
            changed: done.snapshot.is_some(),
            kept: done.kept,
        })
    }

    /// Какие файлы пересеклись бы, если бы обе основы загружались вместе. Профиль не меняется.
    pub async fn compare_bases(
        &self,
        profile_id: Uuid,
        version_id: Uuid,
    ) -> Result<Vec<IssueView>> {
        let profile = self.db.profile(profile_id).await?;
        let Some(base) = profile.overhaul else {
            return Ok(vec![]);
        };
        let other = self.donor(version_id).await?;
        let mut files = vec![];
        for (order, version, settings) in [
            (0, base.version_id, Some(&profile.settings)),
            (1, version_id, other.as_ref().map(|p| &p.settings)),
        ] {
            let list = self.db.mod_files(version).await?.into_iter().map(|f| {
                Ok(ActiveFile {
                    order: 0,
                    normalized_key: normalized_key(&f.managed_path)?,
                    managed_path: f.managed_path,
                    content_hash: f.content_hash,
                    role: f.role,
                })
            });
            let mut list = list.collect::<Result<Vec<_>>>()?;
            if let Some(manifest) = settings.map(|s| &s["managed"]).filter(|m| m.is_object()) {
                list = active_files(manifest, list)?;
            }
            let loaded = |f: &ActiveFile| {
                matches!(
                    f.role,
                    FileRole::Package | FileRole::Native | FileRole::Proxy
                )
            };
            files.extend(
                list.into_iter()
                    .filter(loaded)
                    .map(|f| ActiveFile { order, ..f }),
            );
        }
        let mods = self.db.mods().await?;
        let mut active = vec![];
        for item in mods {
            for version in self.db.mod_versions(item.id).await? {
                let order = [base.version_id, version_id];
                if let Some(at) = order.iter().position(|v| *v == version.id) {
                    let found = ActiveMod {
                        mod_id: item.id,
                        name: item.name.clone(),
                        version_label: version.version_label,
                        dependencies: vec![],
                    };
                    active.push((at, found));
                }
            }
        }
        active.sort_by_key(|(at, _)| *at);
        if active.len() != 2 {
            return Err(not_found("Версия мода не найдена", version_id));
        }
        let active: Vec<_> = active.into_iter().map(|(_, found)| found).collect();
        Ok(views::issues(er_core::analyze(&active, files)))
    }

    /// Назначение мода по решению пользователя.
    pub async fn classify_mod(&self, mod_id: Uuid, kind: ContentKind) -> Result<()> {
        if kind == ContentKind::Overhaul {
            let profiles = self.db.profiles().await?;
            let users = profiles
                .iter()
                .filter(|p| p.mods.iter().any(|m| m.mod_id == mod_id));
            let users: Vec<_> = users.map(|p| p.name.as_str()).collect();
            if !users.is_empty() {
                return Err(Error::new(
                    "MOD_IN_PROFILES",
                    "Мод ещё входит в обычные профили",
                    users.join(", "),
                    "Уберите мод из этих профилей и повторите",
                ));
            }
        }
        let value = Classification {
            content_kind: kind,
            provenance: (kind != ContentKind::Unknown)
                .then(|| chosen_by_user("Выбрано пользователем в Runekeeper")),
        };
        self.db.classify_mod(mod_id, &value).await
    }

    pub async fn set_addon_target(
        &self,
        version_id: Uuid,
        target: Option<TargetInput>,
    ) -> Result<()> {
        let target = target.map(|t| AddonTarget {
            mod_id: t.mod_id,
            version_ids: t.version_ids,
            conditions: vec![],
            provenance: chosen_by_user("Выбрано пользователем в Runekeeper"),
        });
        self.db.set_addon_target(version_id, target.as_ref()).await
    }
}
