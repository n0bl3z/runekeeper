//! Мастер O02. Дескрипторы Inspection, Review и InstallPlan остаются в Rust.
//! Файловые операции inspect и plan выполняйте в spawn_blocking.
mod configure;
mod discover;
mod install;
mod plan;
mod registry;
mod settings;
mod stage;

use er_core::{Error, LaunchStrategy, Result, Sha256, managed::*, now};
use er_storage::Workspace;
use serde::Serialize;
use std::ops::ControlFlow;
use std::path::Path;
use std::sync::Arc;

use crate::{
    ArchiveEntry, Limits, Progress,
    layout::{EXECUTABLES, extension},
};
pub use configure::{Reconfigured, config_dir, config_drift, reconfigure};
pub use discover::{Discovery, Method};
pub use install::Installed;
pub(crate) use install::recover;
pub use plan::{Collision, Environment, InstallPlan, ManagedOverhaulManifest};
pub use registry::{Lookup, Origin, RecipeRegistry};
pub use settings::{Diff, Layer};
use stage::Staged;

fn io_error(detail: impl ToString) -> Error {
    Error::new(
        "OVERHAUL_IO",
        "Не удалось прочитать или записать данные сборки",
        detail,
        "Проверьте доступ и место на диске",
    )
}
fn executable(path: &str) -> bool {
    let ext = extension(path);
    EXECUTABLES.contains(&ext.as_str())
        || matches!(
            ext.as_str(),
            "py" | "psd1" | "bash" | "zsh" | "msix" | "jar" | "run" | "appimage"
        )
}

/// Копия делит тот же снимок: после ошибки или правки настроек источник не распаковывается заново.
#[derive(Clone)]
pub struct Inspection {
    ws: Workspace,
    stage: Arc<Staged>,
    candidates: Vec<Discovery>,
}

#[derive(Serialize)]
pub struct Inventory<'a> {
    pub hash: Sha256,
    pub bytes: u64,
    pub free_before: u64,
    pub files: &'a [ArchiveEntry],
    pub excluded_executables: &'a [String],
    pub candidates: &'a [Discovery],
    pub status: Support,
}

pub fn inspect(
    ws: &Workspace,
    path: &Path,
    limits: Limits,
    mut progress: impl FnMut(Progress) -> ControlFlow<()>,
) -> Result<Inspection> {
    let stage = Staged::open(ws, path, limits, &mut progress)?;
    let candidates = discover::inspect(&stage)?;
    Ok(Inspection {
        ws: ws.clone(),
        stage: Arc::new(stage),
        candidates,
    })
}

#[derive(Serialize)]
pub struct Review {
    #[serde(skip)]
    inspection: Inspection,
    selected: Discovery,
    assessment: Assessment,
    lookup: Lookup,
    draft: Recipe,
    differences: Vec<String>,
    conflict: bool,
}

impl Inspection {
    pub fn inventory(&self) -> Inventory<'_> {
        let s = &self.stage;
        Inventory {
            hash: s.hash,
            bytes: s.size,
            free_before: s.free,
            files: &s.entries,
            excluded_executables: &s.excluded,
            candidates: &self.candidates,
            status: Support::Importable,
        }
    }

    /// variant — путь из inventory при нескольких профилях равного приоритета.
    pub fn review(
        self,
        release: Release,
        registry: &RecipeRegistry,
        signals: &Signals,
        variant: Option<&str>,
    ) -> Result<Review> {
        release.validate()?;
        if release.hash != self.stage.hash {
            return Err(crate::archive::changed());
        }
        let lookup = registry.lookup(&release);
        let exact = match &lookup {
            Lookup::Exact { recipe, .. } => Some(recipe.as_ref()),
            _ => None,
        };
        let supported: Vec<_> = self
            .candidates
            .iter()
            .filter(|c| c.blockers.is_empty() && !c.components.is_empty())
            .collect();
        let author = if let Some(first) = supported.first() {
            let mut same = supported
                .iter()
                .copied()
                .filter(|c| c.method == first.method);
            Some(if let Some(path) = variant {
                same.find(|c| c.evidence == path)
                    .ok_or_else(|| invalid("Выберите доступный вариант профиля"))?
            } else if same.count() == 1 {
                first
            } else {
                return Err(Error::new(
                    "OVERHAUL_VARIANT_REQUIRED",
                    "В источнике несколько профилей",
                    first.evidence.clone(),
                    "Выберите вариант из дерева файлов",
                ));
            })
        } else {
            None
        };
        let mut selected = if let Some(c) = author {
            c.clone()
        } else if let Some(recipe) = exact {
            Discovery {
                method: Method::Recipe,
                schema_version: recipe.schema_version,
                evidence: format!("Рецепт {} / {}", recipe.recipe_version, release.hash),
                components: recipe.components.clone(),
                blockers: vec![],
                savefile_hint: None,
                me3: None,
            }
        } else {
            discover::heuristic(&self.stage)
        };
        for c in &self.candidates {
            selected
                .blockers
                .extend(c.blockers.iter().map(|b| format!("{}: {b}", c.evidence)));
        }
        let mut assessment = OverhaulClassifier::identify(
            signals,
            exact.is_some(),
            author.map(|c| c.evidence.as_str()),
            &selected.components,
        );
        assessment.evidence.extend(self.stage.hints.iter().cloned());
        let mut differences = vec![];
        let mut conflict = false;
        if let (Some(author), Some(recipe)) = (author, exact) {
            let (delta, mandatory) = compare(&author.components, &recipe.components);
            differences = delta;
            conflict = mandatory;
        }
        let mut draft = exact.cloned().unwrap_or_else(|| Recipe {
            schema_version: 1,
            recipe_version: 1,
            release,
            source_url: None,
            created_at: now(),
            updated_at: now(),
            components: selected.components.clone(),
            requirements: Requirements::default(),
            launch: LaunchStrategy::Me3Managed,
            save_policy: SaveMethod::Unknown,
            mandatory: Default::default(),
            allowed_values: Default::default(),
            save_hint: None,
            compatibility: vec![],
            verification: Verification::Untested,
            tests: vec![],
        });
        if let Some(hint) = selected.save_hint() {
            if let Some(existing) = &draft.save_hint
                && (existing.file_name != hint.file_name || existing.extensions != hint.extensions)
            {
                conflict = true;
                differences.push("Рецепт и профиль указывают разные сведения о сейве".into());
            }
            draft.save_hint = Some(hint);
        }
        if author.is_some() {
            draft.components = selected.components.clone();
            if let Some(recipe) = exact {
                for component in &mut draft.components {
                    if let Some(expected) = recipe.components.iter().find(|c| {
                        c.role == component.role && c.relative_path == component.relative_path
                    }) {
                        component.hash = expected.hash;
                    }
                }
                draft.components.extend(
                    recipe
                        .components
                        .iter()
                        .filter(|c| !loadable(c.role))
                        .cloned(),
                );
            }
        }
        discover::adjacent(&self.stage, &self.candidates, &mut draft.components);
        Ok(Review {
            inspection: self,
            selected,
            assessment,
            lookup,
            draft,
            differences,
            conflict,
        })
    }
}

fn loadable(role: Role) -> bool {
    matches!(
        role,
        Role::Package | Role::Native | Role::Proxy | Role::OptionalAddon
    )
}

fn compare(author: &[Component], recipe: &[Component]) -> (Vec<String>, bool) {
    let mut differences = vec![];
    let mut conflict = false;
    for (source, left, right) in [("Автор", author, recipe), ("Рецепт", recipe, author)]
    {
        for c in left.iter().filter(|c| loadable(c.role)) {
            if !right.iter().any(|r| {
                r.component_id == c.component_id
                    && r.role == c.role
                    && r.relative_path == c.relative_path
                    && r.required == c.required
                    && r.load_before == c.load_before
                    && r.load_after == c.load_after
            }) {
                differences.push(format!(
                    "{source}: {:?} / {} / {}",
                    c.role, c.component_id, c.relative_path
                ));
                conflict |= c.required;
            }
        }
    }
    let sequence = |list: &[Component]| {
        list.iter()
            .filter(|c| loadable(c.role) && c.required)
            .map(|c| c.relative_path.clone())
            .collect::<Vec<_>>()
    };
    if sequence(author) != sequence(recipe) {
        differences.push("Обязательный состав или порядок загрузки различается".into());
        conflict = true;
    }
    (differences, conflict)
}

impl Review {
    pub fn selected(&self) -> &Discovery {
        &self.selected
    }
    pub fn assessment(&self) -> &Assessment {
        &self.assessment
    }
    pub fn draft(&self) -> Recipe {
        self.draft.clone()
    }
    pub fn differences(&self) -> &[String] {
        &self.differences
    }
}
