//! Зависимости и безопасный режим поверх `er-storage` и `er-launch`: виды для окна и правки связей.
use er_core::{
    Dependency, DependencyStep, Error, Evidence, OverhaulBase, Relation, Result, search::Verdict,
};
use er_storage::SafeModeRun;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{
    core::{Core, not_found},
    views::{IssueView, errors, issues},
};

/// Название мода, которого нет в библиотеке.
const MAX_NAME: usize = 200;

/// Списки замечаний — то, что останется после шагов.
#[derive(Debug, Serialize)]
pub struct DependencyPlanView {
    pub steps: Vec<DependencyStep>,
    pub missing: Vec<IssueView>,
    pub conflicts: Vec<IssueView>,
    pub cycles: Vec<IssueView>,
    pub unknown: Vec<IssueView>,
}

/// Связь, которую указал человек. Две такие связи различаются отношением и модом.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DependencyInput {
    pub relation: Relation,
    /// `None` — мода нет в библиотеке, известно только название.
    pub mod_id: Option<Uuid>,
    pub name: String,
    pub version_range: Option<String>,
}

impl DependencyInput {
    fn is(&self, other: &Dependency) -> bool {
        other.evidence == Evidence::User
            && other.relation == self.relation
            && other.mod_id == self.mod_id
            && (self.mod_id.is_some() || other.name == self.name.trim())
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SafeModeView {
    #[serde(flatten)]
    pub run: SafeModeRun,
    /// Имя копии: нужно, когда основной профиль удалён.
    pub name: String,
    pub installation_id: Uuid,
    pub overhaul: Option<OverhaulBase>,
    /// Моды копии в порядке загрузки, включая те, что не проверяются.
    pub mods: Vec<Uuid>,
    /// Текущий шаг запускали, и его можно оценить.
    pub launched: bool,
}

fn invalid(message: &'static str, detail: impl ToString, fix: &'static str) -> Error {
    Error::new("INVALID_VALUE", message, detail, fix)
}

impl Core {
    // Зависимости

    pub async fn resolve_dependencies(&self, profile_id: Uuid) -> Result<DependencyPlanView> {
        let profile = self.db.profile(profile_id).await?;
        let plan = self.db.resolve_dependencies(&profile).await?;
        Ok(DependencyPlanView {
            steps: plan.steps,
            missing: issues(plan.missing),
            conflicts: issues(plan.conflicts),
            cycles: issues(plan.cycles),
            unknown: issues(plan.unknown),
        })
    }

    pub async fn disable_impact(&self, profile_id: Uuid, mod_id: Uuid) -> Result<Vec<IssueView>> {
        Ok(issues(self.db.disable_impact(profile_id, mod_id).await?))
    }

    /// Такая же связь, указанная раньше, заменяется. Связи автора и рецепта не меняются.
    pub async fn add_dependency(&self, version_id: Uuid, input: DependencyInput) -> Result<()> {
        let owner = self.db.plan_removal(version_id).await?.mod_id;
        let name = match input.mod_id {
            Some(id) if id == owner => {
                return Err(invalid(
                    "Мод не может зависеть от самого себя",
                    id,
                    "Выберите другой мод",
                ));
            }
            Some(id) => {
                let mods = self.db.mods().await?;
                let found = mods.into_iter().find(|m| m.id == id);
                found.ok_or_else(|| not_found("Мод не найден", id))?.name
            }
            None if !matches!(input.relation, Relation::Required | Relation::Optional) => {
                return Err(invalid(
                    "Такую связь можно указать только с модом из библиотеки",
                    &input.name,
                    "Установите второй мод и выберите его из списка",
                ));
            }
            None => input.name.trim().to_owned(),
        };
        if name.is_empty() || name.chars().count() > MAX_NAME {
            return Err(invalid(
                "Название мода пустое или слишком длинное",
                name.chars().count(),
                "Введите название как на странице мода",
            ));
        }
        let range = input.version_range.as_deref().map(str::trim);
        let new = Dependency {
            name,
            mod_id: input.mod_id,
            version_label: None,
            version_range: range.filter(|r| !r.is_empty()).map(Into::into),
            conditions: vec![],
            relation: input.relation,
            evidence: Evidence::User,
        };
        self.edit_dependencies(owner, version_id, |list| {
            list.retain(|d| !input.is(d));
            list.push(new);
            Ok(())
        })
        .await
    }

    /// Убирает связь, которую указал человек.
    pub async fn remove_dependency(&self, version_id: Uuid, item: DependencyInput) -> Result<()> {
        let owner = self.db.plan_removal(version_id).await?.mod_id;
        self.edit_dependencies(owner, version_id, |list| {
            let before = list.len();
            list.retain(|d| !item.is(d));
            if list.len() == before {
                return Err(not_found("Связь не найдена", version_id));
            }
            Ok(())
        })
        .await
    }

    async fn edit_dependencies(
        &self,
        owner: Uuid,
        version_id: Uuid,
        change: impl FnOnce(&mut Vec<Dependency>) -> Result<()>,
    ) -> Result<()> {
        // Поиск запомнил связи при создании: с другими шаг мог бы не запуститься.
        for run in self.db.safe_mode_runs().await? {
            let copy = self.db.profile(run.copy_profile_id).await?;
            if copy.active_versions().any(|(id, _)| id == owner)
                || copy.mods.iter().any(|m| m.mod_id == owner)
            {
                return Err(Error::new(
                    "SAFE_MODE_ACTIVE",
                    "Мод участвует в безопасном режиме, его связи сейчас менять нельзя",
                    run.id,
                    "Завершите или отмените проверку",
                ));
            }
        }
        let mut list = self.db.dependencies(version_id).await?;
        change(&mut list)?;
        self.db.set_dependencies(version_id, &list).await
    }

    // Безопасный режим

    async fn safe_mode_view(&self, run: SafeModeRun) -> Result<SafeModeView> {
        let copy = self.db.profile(run.copy_profile_id).await?;
        Ok(SafeModeView {
            launched: self.db.safe_mode_launched(run.id).await?,
            name: copy.name,
            installation_id: copy.installation_id,
            overhaul: copy.overhaul,
            mods: copy.mods.iter().map(|m| m.mod_id).collect(),
            run,
        })
    }

    pub async fn safe_modes(&self) -> Result<Vec<SafeModeView>> {
        let mut views = Vec::new();
        for run in self.db.safe_mode_runs().await? {
            views.push(self.safe_mode_view(run).await?);
        }
        Ok(views)
    }

    pub async fn start_safe_mode(&self, profile_id: Uuid) -> Result<SafeModeView> {
        let run = self.launcher.start_safe_mode(profile_id).await?;
        self.safe_mode_view(run).await
    }

    pub async fn rate_safe_mode(&self, id: Uuid, verdict: Verdict) -> Result<SafeModeView> {
        let run = self.db.rate_safe_mode(id, verdict).await?;
        self.safe_mode_view(run).await
    }

    pub async fn set_safe_mode_group(&self, id: Uuid, mod_ids: &[Uuid]) -> Result<SafeModeView> {
        let run = self.db.set_safe_mode_group(id, mod_ids).await?;
        self.safe_mode_view(run).await
    }

    pub async fn finish_safe_mode(&self, id: Uuid, leave_save: bool) -> Result<()> {
        self.launcher.finish_safe_mode(id, leave_save).await
    }

    /// Доводит прерванную уборку. Вызывать при старте после `recover_sessions`.
    pub async fn recover_safe_mode(&self) -> Result<Vec<IssueView>> {
        Ok(errors(&self.launcher.recover_safe_mode().await?))
    }
}
