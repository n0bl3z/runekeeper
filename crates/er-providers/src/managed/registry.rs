use er_core::{FileRole, LaunchStrategy, Result, Sha256, managed::*};
use er_storage::Workspace;
use serde::Serialize;
use std::{
    fs,
    io::{Read, Write},
    path::Path,
};
use uuid::Uuid;

use super::{executable, io_error};
use crate::layout::{extension, role};

const MAX_JSON: u64 = 4 << 20;

// Только публичные параметры навигации. Не сохраняем учётные данные и подписанные ссылки.
fn public_url(s: &str) -> bool {
    let Ok(url) = url::Url::parse(s) else {
        return false;
    };
    let simple = |v: &str| {
        !v.is_empty()
            && v.len() <= 80
            && v.chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
    };
    s.starts_with("https://")
        && !s.contains(['@', '\\'])
        && !s.chars().any(|c| c.is_whitespace() || c.is_control())
        && url.host_str().is_some()
        && url.username().is_empty()
        && url.password().is_none()
        && url.fragment().is_none_or(simple)
        && url.query_pairs().all(|(key, v)| match key.as_ref() {
            "tab" => simple(&v),
            "topic_id" | "file_id" | "id" | "page" => {
                !v.is_empty() && v.bytes().all(|b| b.is_ascii_digit())
            }
            _ => false,
        })
}

pub fn validate(recipe: &Recipe) -> Result<()> {
    recipe.release.validate()?;
    if recipe.schema_version != 1
        || recipe.recipe_version == 0
        || recipe.components.is_empty()
        || recipe.created_at < 0
        || recipe.updated_at < recipe.created_at
        || recipe.launch == LaunchStrategy::Me2ManagedLegacy
        || recipe.source_url.as_ref().is_some_and(|s| !public_url(s))
    {
        return Err(invalid("Версия схемы, источник, стратегия или метаданные"));
    }
    order(&recipe.components)?;
    for c in &recipe.components {
        let path = &c.relative_path;
        crate::archive::check_length(path)?;
        let valid = match c.role {
            Role::Native => role(path) == FileRole::Native,
            Role::Proxy => role(path) == FileRole::Proxy,
            Role::Config => matches!(extension(path).as_str(), "toml" | "ini"),
            _ => !matches!(role(path), FileRole::Native | FileRole::Proxy),
        };
        if !valid || executable(path) {
            return Err(invalid(path));
        }
    }
    if let Some(hint) = &recipe.save_hint {
        hint.validate()?;
    }
    super::settings::validate(&recipe.mandatory, &recipe.allowed_values)?;
    for path in recipe.mandatory.keys().chain(recipe.allowed_values.keys()) {
        if !recipe
            .components
            .iter()
            .any(|c| c.role == Role::Config && &c.relative_path == path)
        {
            return Err(invalid(path));
        }
    }
    for rule in &recipe.compatibility {
        rule.target.validate()?;
        if rule.source.trim().is_empty() || rule.game_version.trim().is_empty() {
            return Err(invalid("Правило без источника или версии игры"));
        }
        if let Some(patch) = &rule.patch {
            patch.validate()?;
            if rule.components.is_empty() {
                return Err(invalid("Не заданы компоненты патча"));
            }
        }
    }
    Ok(())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Origin {
    Builtin,
    User,
}

#[derive(Clone, Debug, Serialize)]
pub enum Lookup {
    Exact { origin: Origin, recipe: Box<Recipe> },
    Outdated,
    Missing,
}

#[derive(Default)]
pub struct RecipeRegistry(Vec<(Origin, Recipe)>);

impl RecipeRegistry {
    /// Загружаем обе коллекции через одну строгую проверку.
    pub fn open(workspace: &Workspace) -> Result<Self> {
        let mut registry = Self::default();
        let builtins: Vec<Recipe> =
            serde_json::from_str(include_str!("recipes.json")).map_err(invalid)?;
        for recipe in builtins {
            registry.add(Origin::Builtin, recipe)?;
        }
        let dir = workspace.locations().data.join("recipes");
        if dir.try_exists().map_err(io_error)? {
            for file in fs::read_dir(dir).map_err(io_error)? {
                let file = file.map_err(io_error)?;
                if file.path().extension().is_some_and(|s| s == "json") {
                    if !file.file_type().map_err(io_error)?.is_file() {
                        return Err(invalid("Ссылка вместо рецепта"));
                    }
                    let recipe = Self::read(&file.path())?;
                    registry.add(Origin::User, recipe)?;
                }
            }
        }
        Ok(registry)
    }

    fn add(&mut self, origin: Origin, recipe: Recipe) -> Result<()> {
        validate(&recipe)?;
        if self.0.iter().any(|(src, r)| {
            *src == origin
                && r.release == recipe.release
                && r.recipe_version == recipe.recipe_version
        }) {
            return Err(invalid("Дубликат версии рецепта"));
        }
        self.0.push((origin, recipe));
        Ok(())
    }

    /// Рецепт из файла: та же строгая проверка, что у сохранённых. Ничего не записывает.
    pub fn read(path: &Path) -> Result<Recipe> {
        // До открытия: чтение FIFO повисло бы.
        if !fs::metadata(path).map_err(io_error)?.is_file() {
            return Err(io_error("Рецепт должен быть файлом"));
        }
        let mut data = Vec::new();
        fs::File::open(path)
            .map_err(io_error)?
            .take(MAX_JSON + 1)
            .read_to_end(&mut data)
            .map_err(io_error)?;
        Self::preview(&data)
    }

    pub fn preview(data: &[u8]) -> Result<Recipe> {
        if data.len() as u64 > MAX_JSON {
            return Err(invalid("Слишком большой рецепт"));
        }
        let recipe = serde_json::from_slice(data).map_err(invalid)?;
        validate(&recipe)?;
        Ok(recipe)
    }

    /// Только после явного подтверждения предпросмотра. Внешние ID в пути не попадают.
    pub fn save(workspace: &Workspace, recipe: &Recipe) -> Result<()> {
        validate(recipe)?;
        let data = serde_json::to_vec_pretty(recipe).map_err(invalid)?;
        if data.len() as u64 > MAX_JSON {
            return Err(invalid("Слишком большой рецепт"));
        }
        let key = serde_json::to_vec(&(&recipe.release, recipe.recipe_version)).map_err(invalid)?;
        let dir = workspace.locations().data.join("recipes");
        fs::create_dir_all(&dir).map_err(io_error)?;
        if !dir.symlink_metadata().map_err(io_error)?.is_dir() {
            return Err(invalid("Каталог рецептов не должен быть ссылкой"));
        }
        let guard = fs::File::options()
            .write(true)
            .create(true)
            .truncate(false)
            .open(dir.join("registry.lock"))
            .map_err(io_error)?;
        guard.try_lock().map_err(io_error)?;
        let _guard = crate::import::FileLock(guard);
        let target = dir.join(format!("{}.json", Sha256::of(&key)));
        if target.try_exists().map_err(io_error)? {
            return Err(invalid("Такая версия рецепта уже сохранена"));
        }
        let tmp = dir.join(format!("{}.tmp", Uuid::new_v4()));
        let mut file = fs::File::create_new(&tmp).map_err(io_error)?;
        let result = (|| {
            file.write_all(&data).map_err(io_error)?;
            file.sync_all().map_err(io_error)?;
            drop(file);
            // Атомарная публикация без замены существующей версии.
            fs::rename(&tmp, &target).map_err(io_error)
        })();
        let _ = fs::remove_file(tmp);
        result
    }

    /// Рецепты этого источника: по ним мастер узнаёт точный релиз до ввода его данных.
    pub fn by_hash(&self, hash: Sha256) -> impl Iterator<Item = (Origin, &Recipe)> {
        let same = self.0.iter().filter(move |(_, r)| r.release.hash == hash);
        same.map(|(origin, recipe)| (*origin, recipe))
    }

    pub fn lookup(&self, release: &Release) -> Lookup {
        let matching = self.0.iter().filter(|(_, r)| r.release.same_mod(release));
        if let Some((origin, r)) = matching
            .clone()
            .filter(|(_, r)| r.release == *release)
            .max_by_key(|(o, r)| (*o == Origin::Builtin, r.recipe_version))
        {
            Lookup::Exact {
                origin: *origin,
                recipe: Box::new(r.clone()),
            }
        } else if matching.count() > 0 {
            Lookup::Outdated
        } else {
            Lookup::Missing
        }
    }
}
