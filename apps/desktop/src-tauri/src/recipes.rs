//! Рецепт из чужого файла: предпросмотр, затем сохранение по одноразовому номеру.
//! Окно не видит путь и не может подправить рецепт: сохраняется ровно то, что показано.
use std::path::PathBuf;

use er_core::{
    Error, Result,
    managed::{Recipe, Scalar, Verification},
};
use er_providers::managed::{Origin, RecipeRegistry};
use serde::Serialize;
use uuid::Uuid;

use crate::{
    core::{Core, blocking},
    overhaul::{ComponentView, Needs, RecipeView, component, key, needs},
};

/// Обязательное значение или список разрешённых.
#[derive(Debug, Serialize)]
pub struct RuleView {
    pub file: String,
    pub key: String,
    pub values: Vec<Scalar>,
    pub mandatory: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecipePreview {
    /// Одноразовый номер для `save_recipe`.
    pub id: Uuid,
    /// Хеш источника, для которого написан рецепт.
    pub hash: String,
    pub provider: String,
    pub mod_id: String,
    /// Название мода, если он уже в библиотеке.
    pub name: Option<String>,
    pub version: String,
    pub recipe_version: u32,
    pub components: Vec<ComponentView>,
    pub needs: Needs,
    pub rules: Vec<RuleView>,
    /// Сколько испытаний заявляет автор рецепта. Runekeeper их не проверял.
    pub claims: usize,
    /// Старшая сохранённая редакция для того же релиза: применяется всегда старшая.
    pub current: Option<u32>,
    /// Именно эта редакция уже сохранена.
    pub saved: bool,
}

fn rejected(e: Error) -> Error {
    match e.code {
        "OVERHAUL_IO" => Error::new(
            "RECIPE_UNREADABLE",
            "Файл рецепта не читается",
            e.detail,
            "Проверьте, что файл существует и доступен для чтения",
        ),
        _ => Error::new(
            "RECIPE_REJECTED",
            "Рецепт отклонён",
            e.detail,
            "В нём есть недопустимое поле, путь или значение. Ничего не сохранено. Попросите у автора исправленный файл",
        ),
    }
}

fn rules(recipe: &Recipe) -> Vec<RuleView> {
    let mandatory = recipe.mandatory.iter().flat_map(|(file, keys)| {
        keys.iter().map(move |(key, value)| RuleView {
            file: file.clone(),
            key: key.clone(),
            values: vec![value.clone()],
            mandatory: true,
        })
    });
    let allowed = recipe.allowed_values.iter().flat_map(|(file, keys)| {
        keys.iter().map(move |(key, values)| RuleView {
            file: file.clone(),
            key: key.clone(),
            values: values.clone(),
            mandatory: false,
        })
    });
    mandatory.chain(allowed).collect()
}

impl Core {
    /// Проверяет файл и показывает содержимое. Ничего не записывает.
    pub async fn preview_recipe(&self, path: PathBuf) -> Result<RecipePreview> {
        let read = blocking(move || RecipeRegistry::read(&path)).await?;
        let mut recipe = read.map_err(rejected)?;
        // Слова автора рецепта об успешном испытании статуса не дают.
        recipe.verification = Verification::Untested;
        let registry = self.recipes().await?;
        let same = registry.by_hash(recipe.release.hash);
        let same = same.filter(|(_, r)| r.release == recipe.release);
        let versions: Vec<_> = same.map(|(_, r)| r.recipe_version).collect();
        Ok(RecipePreview {
            hash: recipe.release.hash.to_string(),
            provider: recipe.release.provider.clone(),
            mod_id: recipe.release.mod_id.clone(),
            name: self.recipe_mod(&recipe).await?,
            version: recipe.release.version.clone(),
            recipe_version: recipe.recipe_version,
            components: recipe
                .components
                .iter()
                .map(|c| component(c, true))
                .collect(),
            needs: needs(&recipe),
            rules: rules(&recipe),
            claims: recipe.tests.len(),
            saved: versions.contains(&recipe.recipe_version),
            current: versions.into_iter().max(),
            id: self.recipe.put(recipe),
        })
    }

    pub async fn save_recipe(&self, id: Uuid) -> Result<RecipeView> {
        let recipe = self.recipe.take(id)?;
        let view = RecipeView {
            id: key(&recipe.release),
            name: self.recipe_mod(&recipe).await?,
            version: recipe.release.version.clone(),
            recipe_version: recipe.recipe_version,
            origin: Origin::User,
        };
        let workspace = self.workspace.clone();
        blocking(move || RecipeRegistry::save(&workspace, &recipe)).await??;
        Ok(view)
    }

    async fn recipe_mod(&self, recipe: &Recipe) -> Result<Option<String>> {
        let mods = self.db.mods().await?.into_iter();
        let mut same = mods.filter(|m| m.provider_mod_id.as_ref() == Some(&recipe.release.mod_id));
        Ok(same.next().map(|m| m.name))
    }
}
