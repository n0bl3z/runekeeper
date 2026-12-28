use super::{
    Diff, Discovery, Inspection, Lookup, Method, Review, compare, io_error, registry, settings,
};
use crate::layout::{extension, role};
use er_core::{
    EngineStatus, Error, FileRole, LaunchStrategy, Result, RuntimeKind, Sha256, managed::*,
    normalized_key,
};
use er_storage::Storage;
use serde::Serialize;
use sha2::Digest;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
};
use uuid::Uuid;

#[derive(Debug, Serialize)]
pub struct Environment {
    pub(super) installation_id: Uuid,
    pub(super) runtime_id: Uuid,
    pub(super) engine_version_id: Option<Uuid>,
    game_version: Option<String>,
    runtime: RuntimeKind,
    engine_version: Option<String>,
}

impl Environment {
    pub async fn load(
        db: &Storage,
        installation: Uuid,
        runtime: Uuid,
        engine: Option<Uuid>,
    ) -> Result<Self> {
        let game = db
            .installations()
            .await?
            .into_iter()
            .find(|i| i.id == installation && i.game_id == er_core::ELDEN_RING)
            .ok_or_else(|| invalid("Не найдена игра"))?;
        let env = db
            .runtimes()
            .await?
            .into_iter()
            .find(|r| r.id == runtime)
            .ok_or_else(|| invalid("Не найдена среда запуска"))?;
        let engine_version = if let Some(id) = engine {
            let item = db
                .engine_versions()
                .await?
                .into_iter()
                .find(|e| e.id == id && e.engine.eq_ignore_ascii_case("me3"))
                .ok_or_else(|| invalid("Не найден ME3"))?;
            (item.status == EngineStatus::Installed).then_some(item.version)
        } else {
            None
        };
        Ok(Self {
            installation_id: installation,
            runtime_id: runtime,
            engine_version_id: engine,
            game_version: game.version,
            runtime: env.kind,
            engine_version,
        })
    }
}

#[derive(Debug, Serialize)]
pub struct Collision {
    pub path: String,
    pub previous: String,
    pub winner: String,
    pub identical: bool,
}

#[derive(Debug, Serialize)]
pub struct ManagedOverhaulManifest {
    pub schema_version: u32,
    pub recipe: Recipe,
    pub discovery: Discovery,
    pub environment: Environment,
    pub ordered_components: Vec<String>,
    pub collisions: Vec<Collision>,
    pub excluded: Vec<String>,
    pub diff: Diff,
    pub config_hashes: BTreeMap<String, Sha256>,
    pub support: Vec<Support>,
    pub blockers: Vec<String>,
    pub launch: LaunchStrategy,
}

pub struct InstallPlan {
    pub(super) inspection: Inspection,
    pub(super) manifest: ManagedOverhaulManifest,
    pub(super) configs: BTreeMap<String, Vec<u8>>,
    pub(super) user: Settings,
}
impl InstallPlan {
    pub fn manifest(&self) -> &ManagedOverhaulManifest {
        &self.manifest
    }
}

fn requirements(recipe: &Recipe, env: &Environment) -> Vec<String> {
    let mut blockers = vec!["OVERHAUL_SAVE_ISOLATION_UNVERIFIED".into()];
    let req = &recipe.requirements;
    if let Some(step) = &req.unsupported_step {
        blockers.push(format!("OVERHAUL_UNSUPPORTED_STEP: {step}"));
    }
    if recipe.launch != LaunchStrategy::Me3Managed {
        blockers.push("OVERHAUL_MANAGED_LAUNCH_UNSUPPORTED".into());
    }
    if !env
        .game_version
        .as_ref()
        .is_some_and(|v| req.game_versions.contains(v))
    {
        blockers.push("GAME_VERSION_UNCONFIRMED".into());
    }
    if !req.runtimes.contains(&env.runtime) {
        blockers.push("RUNTIME_UNCONFIRMED".into());
    }
    if !env
        .engine_version
        .as_ref()
        .is_some_and(|v| req.me3_versions.contains(v))
    {
        blockers.push("ME3_VERSION_UNCONFIRMED".into());
    }
    if !req.game_patches.is_empty() {
        blockers.push("GAME_PATCH_UNCONFIRMED".into());
    }
    if !req.engine_features.is_empty() {
        blockers.push("ENGINE_FEATURE_UNCONFIRMED".into());
    }
    if !req.dlc.is_empty() {
        blockers.push("DLC_UNCONFIRMED".into());
    }
    blockers
}

impl Review {
    /// Подготовить неизменяемый предпросмотр. Правила рецепта и ограничения автора
    /// нельзя снять настройками текущего профиля.
    pub fn plan(
        self,
        mut recipe: Recipe,
        user: Settings,
        environment: Environment,
    ) -> Result<InstallPlan> {
        super::discover::adjacent(
            &self.inspection.stage,
            &self.inspection.candidates,
            &mut recipe.components,
        );
        registry::validate(&recipe)?;
        settings::validate(&user, &recipe.allowed_values)?;
        if recipe.release != self.draft.release {
            return Err(invalid("Подмена релиза"));
        }
        if self.conflict
            || (self.draft.save_hint.is_some() && self.draft.save_hint != recipe.save_hint)
            || (matches!(self.selected.method, Method::Me2 | Method::Me3)
                && compare(&self.selected.components, &recipe.components).1)
        {
            return Err(Error::new(
                "OVERHAUL_CONFIG_CONFLICT",
                "Рецепт противоречит обязательному составу профиля",
                self.differences.join(", "),
                "Сверьте пути и порядок с документацией автора",
            ));
        }
        if let Lookup::Exact { recipe: exact, .. } = &self.lookup
            && (exact.mandatory != recipe.mandatory
                || exact.allowed_values != recipe.allowed_values
                || exact.requirements != recipe.requirements
                || exact.launch != recipe.launch
                || exact.save_policy != recipe.save_policy
                || exact.compatibility != recipe.compatibility
                || exact.components.iter().filter(|c| c.required).any(|c| {
                    !recipe.components.iter().any(|r| {
                        r.relative_path == c.relative_path
                            && r.role == c.role
                            && r.required
                            && (c.hash.is_none() || c.hash == r.hash)
                    })
                })
                || compare(&exact.components, &recipe.components).1)
        {
            return Err(invalid("Изменено обязательное условие рецепта"));
        }
        let mut blockers = requirements(&recipe, &environment);
        blockers.extend(self.selected.blockers.iter().cloned());
        let mut support = vec![
            Support::Importable,
            Support::Configured,
            Support::ImportOnly,
        ];
        if matches!(self.lookup, Lookup::Outdated) {
            support.push(Support::Outdated);
        }
        if recipe.requirements.unsupported_step.is_some() || !self.selected.blockers.is_empty() {
            support.push(Support::Unsupported);
        }
        if self.selected.unsupported_options() {
            blockers.push("ME3_OPTION_UNSUPPORTED".into());
            if !support.contains(&Support::Unsupported) {
                support.push(Support::Unsupported);
            }
        }
        if self.selected.has_since() {
            blockers.push("AUTHOR_VERSION_UNCONFIRMED".into());
        }
        let stage = &self.inspection.stage;
        let files: BTreeMap<_, _> = stage
            .files
            .iter()
            .map(|f| (f.original_path.as_str(), f))
            .collect();
        let mut selected = BTreeSet::new();
        let mut winners = BTreeMap::new();
        let mut collisions = vec![];
        let mut ordered_components = vec![];
        let mut configs = BTreeMap::new();
        let mut diff = Diff::new();
        let mut config_bytes = 0;
        let mut absent = vec![];
        let mut native_names = BTreeSet::new();
        for i in order(&recipe.components)? {
            let c = &mut recipe.components[i];
            let path = c.relative_path.as_str();
            if c.role == Role::Native
                && !files.contains_key(path)
                && (!c.required || self.selected.method == Method::Me3)
            {
                if c.required {
                    blockers.push(format!("MOD_FILES_MISSING: {path}"));
                }
                absent.push(path.to_owned());
                continue;
            }
            let hash = match c.role {
                Role::Package | Role::OptionalAddon => {
                    let prefix = if path == "." {
                        String::new()
                    } else {
                        format!("{path}/")
                    };
                    let mut hash = sha2::Sha256::new();
                    let mut found = false;
                    for (&name, file) in files.range::<str, _>((
                        std::ops::Bound::Included(prefix.as_str()),
                        std::ops::Bound::Unbounded,
                    )) {
                        let Some(rel) = name.strip_prefix(&prefix) else {
                            break;
                        };
                        if matches!(role(name), FileRole::Native | FileRole::Proxy)
                            || extension(name) == "me3"
                        {
                            continue;
                        }
                        found = true;
                        selected.insert(name);
                        hash.update((rel.len() as u64).to_le_bytes());
                        hash.update(rel.as_bytes());
                        hash.update(file.content_hash.0);
                        if let Some((previous, prior_hash)) = winners.insert(
                            normalized_key(rel)?,
                            (c.component_id.clone(), file.content_hash),
                        ) {
                            collisions.push(Collision {
                                path: rel.into(),
                                previous,
                                winner: c.component_id.clone(),
                                identical: prior_hash == file.content_hash,
                            });
                        }
                    }
                    if !found {
                        return Err(invalid(format!("Пустой или отсутствующий пакет {path}")));
                    }
                    Sha256(hash.finalize().into())
                }
                _ => {
                    let f = files
                        .get(path)
                        .ok_or_else(|| invalid(format!("Нет файла {path}")))?;
                    selected.insert(f.original_path.as_str());
                    match c.role {
                        Role::Config => {
                            config_bytes += f.size;
                            if config_bytes > 8 << 20 {
                                return Err(invalid("Превышен лимит конфигов"));
                            }
                            let data =
                                fs::read(stage.dir.join("payload").join(path)).map_err(io_error)?;
                            if Sha256::of(&data) != f.content_hash {
                                return Err(crate::archive::changed());
                            }
                            configs.insert(
                                path.to_owned(),
                                settings::render(
                                    path,
                                    data,
                                    &user,
                                    &recipe.mandatory,
                                    &recipe.allowed_values,
                                    &mut diff,
                                )?,
                            );
                        }
                        Role::Native => {
                            if !native_names
                                .insert(normalized_key(path.rsplit('/').next().unwrap())?)
                            {
                                return Err(invalid("Дублирование имени DLL"));
                            }
                            blockers.push(format!("NATIVE_DLL_UNVERIFIED: {path}"));
                        }
                        Role::Unknown | Role::ToolMetadata | Role::Proxy if c.required => {
                            blockers.push(format!("OVERHAUL_UNSUPPORTED_COMPONENT: {path}"));
                            if !support.contains(&Support::Unsupported) {
                                support.push(Support::Unsupported);
                            }
                        }
                        _ => {}
                    }
                    f.content_hash
                }
            };
            if c.hash.is_some_and(|expected| expected != hash) {
                return Err(invalid(format!("Хеш компонента изменён: {path}")));
            }
            c.hash = Some(hash);
            ordered_components.push(c.component_id.clone());
        }
        if user.keys().any(|path| !configs.contains_key(path)) {
            return Err(invalid("Настройки вне выбранных конфигов"));
        }
        let excluded = stage
            .entries
            .iter()
            .filter(|f| !selected.contains(f.path.as_str()))
            .map(|f| f.path.clone())
            .chain(absent)
            .collect();
        let config_hashes = configs
            .iter()
            .map(|(p, bytes)| (p.clone(), Sha256::of(bytes)))
            .collect();
        let manifest = ManagedOverhaulManifest {
            schema_version: 1,
            recipe,
            discovery: self.selected,
            environment,
            ordered_components,
            collisions,
            excluded,
            diff,
            config_hashes,
            support,
            blockers,
            launch: LaunchStrategy::ImportOnly,
        };
        Ok(InstallPlan {
            inspection: self.inspection,
            manifest,
            configs,
            user,
        })
    }
}
