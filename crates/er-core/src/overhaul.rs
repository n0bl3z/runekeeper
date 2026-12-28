//! Назначение мода независимо от ролей файлов и способа его установки.
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{
    ContentKind, Error, ErrorAction, Evidence, Issue, LaunchStrategy, ModVersion, Profile,
    ProfileKind, ProfileMode, Result, Severity,
};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Provenance {
    pub source: Evidence,
    /// Например, ссылка на документацию или описание выбора пользователя.
    pub basis: String,
}

impl Provenance {
    pub fn validate(&self) -> Result<()> {
        if self.source == Evidence::Heuristic || self.basis.trim().is_empty() {
            return Err(Error::new(
                "EVIDENCE_REQUIRED",
                "Нужно явное основание",
                self.source.as_str(),
                "Укажите документацию, рецепт или решение пользователя",
            ));
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Classification {
    pub content_kind: ContentKind,
    pub provenance: Option<Provenance>,
}

impl Default for Classification {
    fn default() -> Self {
        Self {
            content_kind: ContentKind::Unknown,
            provenance: None,
        }
    }
}

impl Classification {
    pub fn validate(&self) -> Result<()> {
        match &self.provenance {
            Some(source) => source.validate(),
            None if self.content_kind == ContentKind::Unknown => Ok(()),
            None => Err(Error::new(
                "EVIDENCE_REQUIRED",
                "Не указано основание классификации",
                self.content_kind.as_str(),
                "Подтвердите назначение мода",
            )),
        }
    }
}

/// Цель одной версии дополнения. Пустой список означает неизвестные версии.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AddonTarget {
    pub mod_id: Uuid,
    pub version_ids: Vec<Uuid>,
    /// Непроверенные дополнительные условия не дают подтвердить совместимость.
    pub conditions: Vec<String>,
    pub provenance: Provenance,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OverhaulBase {
    pub mod_id: Uuid,
    pub version_id: Uuid,
    pub launch_strategy: LaunchStrategy,
}

impl Profile {
    pub fn new_overhaul(
        name: impl Into<String>,
        installation_id: Uuid,
        runtime_id: Uuid,
        version: &ModVersion,
        launch_strategy: LaunchStrategy,
    ) -> Self {
        let mut profile = Self::new(name, installation_id, runtime_id, ProfileMode::Modded);
        profile.overhaul = Some(OverhaulBase {
            mod_id: version.mod_id,
            version_id: version.id,
            launch_strategy,
        });
        profile
    }

    pub fn kind(&self) -> ProfileKind {
        if self.overhaul.is_some() {
            ProfileKind::Overhaul
        } else if self.mode == ProfileMode::Vanilla {
            ProfileKind::Vanilla
        } else {
            ProfileKind::ModdedVanilla
        }
    }

    /// Общий порядок для анализа, проверки файлов и сборки плана.
    pub fn active_versions(&self) -> impl Iterator<Item = (Uuid, Uuid)> + '_ {
        self.overhaul
            .iter()
            .map(|b| (b.mod_id, b.version_id))
            .chain(
                self.mods
                    .iter()
                    .filter(|m| m.enabled)
                    .map(|m| (m.mod_id, m.version_id)),
            )
    }
}

pub fn base_conflict(detail: impl ToString) -> Error {
    Error {
        action: Some(ErrorAction::CreateSeparateProfile),
        ..Error::new(
            "OVERHAUL_BASE_CONFLICT",
            "Основу нельзя заменить или добавить как обычный мод",
            detail,
            "Создайте отдельный профиль для этой основы",
        )
    }
}

/// Даже совпадение цели не подтверждает патч двух основ или работоспособность всей сборки.
pub fn addon_issue(
    base: Option<OverhaulBase>,
    mod_id: Uuid,
    kind: ContentKind,
    target: Option<&AddonTarget>,
) -> Option<Issue> {
    if base.is_none()
        && !matches!(
            kind,
            ContentKind::OverhaulAddon | ContentKind::CompatibilityPatch
        )
    {
        return None;
    }
    let incompatible = match (base, target) {
        (None, Some(_)) => true,
        (Some(b), Some(t)) if b.mod_id != t.mod_id => true,
        (Some(_), Some(t)) if t.version_ids.is_empty() => false,
        (Some(b), Some(t)) if !t.version_ids.contains(&b.version_id) => true,
        (Some(_), Some(t)) if t.conditions.is_empty() && kind == ContentKind::OverhaulAddon => {
            return None;
        }
        _ => false,
    };
    let error = if incompatible {
        Error::new(
            "OVERHAUL_ADDON_INCOMPATIBLE",
            "Дополнение требует другую основу или версию",
            mod_id,
            "Выключите дополнение или выберите профиль с нужной основой",
        )
    } else {
        Error {
            severity: Severity::Warning,
            ..Error::new(
                "OVERHAUL_ADDON_UNKNOWN",
                "Совместимость дополнения не подтверждена",
                mod_id,
                "Для проверки нужен отдельный тестовый профиль с проверенным сейвом",
            )
        }
    };
    Some(Issue {
        error,
        mod_ids: base.iter().map(|b| b.mod_id).chain([mod_id]).collect(),
        files: vec![],
    })
}
