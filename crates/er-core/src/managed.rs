//! Декларативный контракт мастера. У рецепта нет способа подтвердить запуск.
use crate::{Error, Result, RuntimeKind, Sha256, normalized_key};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

pub fn invalid(detail: impl ToString) -> Error {
    Error::new(
        "INVALID_RECIPE",
        "Недопустимый рецепт сборки",
        detail,
        "Проверьте схему, компоненты и точный релиз",
    )
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Release {
    pub provider: String,
    pub game: String,
    pub mod_id: String,
    pub file_id: String,
    pub version: String,
    pub hash: Sha256,
}

impl Release {
    pub fn same_mod(&self, other: &Self) -> bool {
        (&self.provider, &self.game, &self.mod_id) == (&other.provider, &other.game, &other.mod_id)
    }

    pub fn validate(&self) -> Result<()> {
        for id in [
            &self.provider,
            &self.game,
            &self.mod_id,
            &self.file_id,
            &self.version,
        ] {
            if id.trim().is_empty() || id.trim() != id || id.chars().any(char::is_control) {
                return Err(invalid("Пустой или некорректный идентификатор релиза"));
            }
        }
        if self.provider == "local" && uuid::Uuid::parse_str(&self.mod_id).is_err() {
            return Err(invalid("Для локальной основы нужен UUID"));
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    Package,
    Native,
    Config,
    Proxy,
    OptionalAddon,
    ToolMetadata,
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Component {
    pub component_id: String,
    pub role: Role,
    pub relative_path: String,
    pub required: bool,
    pub source_evidence: String,
    #[serde(default)]
    pub hash: Option<Sha256>,
    #[serde(default)]
    pub load_before: Vec<String>,
    #[serde(default)]
    pub load_after: Vec<String>,
}

/// Стабильный топологический порядок. При равном приоритете сохраняем авторский порядок.
pub fn order(components: &[Component]) -> Result<Vec<usize>> {
    let mut ids = BTreeMap::new();
    let mut paths = BTreeSet::new();
    for (i, c) in components.iter().enumerate() {
        let id = c.component_id.to_lowercase();
        if id.trim().is_empty()
            || c.source_evidence.trim().is_empty()
            || ids.insert(id, i).is_some()
        {
            return Err(invalid(&c.component_id));
        }
        let key = if c.relative_path == "." && c.role == Role::Package {
            ".".into()
        } else {
            normalized_key(&c.relative_path)?
        };
        if !paths.insert(key) {
            return Err(invalid(&c.relative_path));
        }
    }
    let mut edges = vec![BTreeSet::new(); components.len()];
    let mut incoming = vec![0usize; components.len()];
    for (i, c) in components.iter().enumerate() {
        for (list, before) in [(&c.load_before, true), (&c.load_after, false)] {
            for target in list {
                let &j = ids
                    .get(&target.to_lowercase())
                    .ok_or_else(|| invalid(format!("Нет зависимости {target}")))?;
                let (a, b) = if before { (i, j) } else { (j, i) };
                if edges[a].insert(b) {
                    incoming[b] += 1;
                }
            }
        }
    }
    let mut ready: BTreeSet<_> = (0..components.len())
        .filter(|&i| incoming[i] == 0)
        .collect();
    let mut result = Vec::new();
    while let Some(i) = ready.pop_first() {
        result.push(i);
        for &j in &edges[i] {
            incoming[j] -= 1;
            if incoming[j] == 0 {
                ready.insert(j);
            }
        }
    }
    if result.len() != components.len() {
        return Err(invalid("Цикл зависимостей компонентов"));
    }
    Ok(result)
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Requirements {
    pub game_versions: Vec<String>,
    pub dlc: Vec<String>,
    /// Номер патча по документации автора не выводится из PE FILEVERSION.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub game_patches: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub optional_dlc: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub engine_features: Vec<String>,
    pub runtimes: Vec<RuntimeKind>,
    pub me3_versions: Vec<String>,
    /// Описание обязательной операции, которую нельзя выполнить декларативно.
    pub unsupported_step: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SaveMethod {
    Unknown,
    DocumentedNative,
    Me3Isolated,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rule {
    pub target: Release,
    pub relation: crate::Relation,
    pub patch: Option<Release>,
    pub game_version: String,
    pub components: Vec<String>,
    pub source: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TestReport {
    pub os: String,
    pub game_version: String,
    pub runtime: RuntimeKind,
    pub engine_version: String,
    pub result: String,
}

/// Заявление источника, без права чтения сейва или обещания независимости.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SaveHint {
    pub file_name: Option<String>,
    pub extensions: Vec<String>,
    pub evidence: String,
}
impl SaveHint {
    pub fn validate(&self) -> Result<()> {
        if self.evidence.trim().is_empty()
            || (self.file_name.is_none() && self.extensions.is_empty())
        {
            return Err(invalid("Нет основания или сведений о сейве"));
        }
        for part in self.file_name.iter().chain(&self.extensions) {
            normalized_key(part)?;
            if part.contains('/') || part.len() > 255 {
                return Err(invalid("Ожидалось имя сейва или расширение"));
            }
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Scalar {
    Boolean(bool),
    Integer(i64),
    Float(f64),
    Text(String),
}

pub type AllowedValues = BTreeMap<String, BTreeMap<String, Vec<Scalar>>>;
pub type Settings = BTreeMap<String, BTreeMap<String, Scalar>>;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Verification {
    Untested,
    Failed,
    Reported,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Recipe {
    pub schema_version: u32,
    pub recipe_version: u32,
    pub source_url: Option<String>,
    pub release: Release,
    pub created_at: i64,
    pub updated_at: i64,
    pub components: Vec<Component>,
    pub requirements: Requirements,
    pub launch: crate::LaunchStrategy,
    pub save_policy: SaveMethod,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub save_hint: Option<SaveHint>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub allowed_values: AllowedValues,
    pub mandatory: Settings,
    pub compatibility: Vec<Rule>,
    pub verification: Verification,
    pub tests: Vec<TestReport>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Classification {
    Overhaul,
    ProbableOverhaul,
    NonOverhaul,
    Unknown,
}

#[derive(Clone, Debug, Default)]
pub struct Signals {
    pub category: Option<String>,
    pub description: Option<String>,
    pub documentation: Option<String>,
    pub explicitly_ordinary: bool,
}

#[derive(Clone, Debug, Serialize)]
pub struct Assessment {
    pub status: Support,
    pub classification: Classification,
    pub confidence: u8,
    pub evidence: Vec<String>,
    pub proposed: Vec<Component>,
}

/// Переводит вложенные пакеты основы в пространство путей B04. При перекрытии
/// файлов одной основы в анализ с дополнениями попадает только последний слой.
pub fn active_files(
    manifest: &serde_json::Value,
    files: Vec<crate::ActiveFile>,
) -> Result<Vec<crate::ActiveFile>> {
    use crate::{ActiveFile, FileRole};
    let recipe: Recipe = serde_json::from_value(manifest["recipe"].clone()).map_err(invalid)?;
    let configs: BTreeMap<String, Sha256> =
        serde_json::from_value(manifest["config_hashes"].clone()).map_err(invalid)?;
    let mut base = BTreeMap::new();
    let mut active = vec![];
    for file in files {
        if file.order == 0 {
            base.insert(file.managed_path.clone(), file);
        } else {
            active.push(file);
        }
    }
    let mut winners = BTreeMap::new();
    for i in order(&recipe.components)? {
        let c = &recipe.components[i];
        match c.role {
            Role::Native | Role::Proxy => {
                // Вариант автора может требовать внешнюю DLL. Отсутствие проверяет preflight.
                let Some(mut file) = base.get(&c.relative_path).cloned() else {
                    continue;
                };
                file.role = if c.role == Role::Native {
                    FileRole::Native
                } else {
                    FileRole::Proxy
                };
                active.push(file);
            }
            Role::Package | Role::OptionalAddon => {
                let prefix = if c.relative_path == "." {
                    String::new()
                } else {
                    format!("{}/", c.relative_path)
                };
                for (path, file) in base.range(prefix.clone()..) {
                    let Some(rel) = path.strip_prefix(&prefix) else {
                        break;
                    };
                    if path.rsplit_once('.').is_some_and(|(_, ext)| {
                        ext.eq_ignore_ascii_case("dll") || ext.eq_ignore_ascii_case("me3")
                    }) {
                        continue;
                    }
                    let managed_path = format!("package/{rel}");
                    let normalized_key = normalized_key(&managed_path)?;
                    winners.insert(
                        normalized_key.clone(),
                        ActiveFile {
                            order: 0,
                            managed_path,
                            normalized_key,
                            role: FileRole::Package,
                            content_hash: configs.get(path).copied().unwrap_or(file.content_hash),
                        },
                    );
                }
            }
            _ => {}
        }
    }
    active.extend(winners.into_values());
    Ok(active)
}

pub struct OverhaulClassifier;
impl OverhaulClassifier {
    pub fn identify(
        signals: &Signals,
        exact_recipe: bool,
        config: Option<&str>,
        components: &[Component],
    ) -> Assessment {
        let mut evidence = Vec::new();
        for (source, text) in [
            ("category", &signals.category),
            ("description", &signals.description),
            ("documentation", &signals.documentation),
        ] {
            if let Some(text) = text {
                let lower = text.to_lowercase();
                if let Some(marker) = [
                    "total conversion",
                    "overhaul",
                    "rework",
                    "глобальная модификация",
                ]
                .iter()
                .find(|m| lower.contains(**m))
                {
                    evidence.push(format!("{source}: {marker}"));
                }
            }
        }
        let official = evidence.len();
        if exact_recipe {
            evidence.push("Точное совпадение рецепта".into());
        }
        if let Some(path) = config {
            evidence.push(format!("Профиль автора: {path}"));
        }
        if components
            .iter()
            .filter(|c| c.role == Role::Package)
            .count()
            > 1
        {
            evidence.push("Несколько пакетов".into());
        }
        if signals.explicitly_ordinary {
            evidence.push("Автор указал обычный мод".into());
        }
        let (classification, confidence) = match () {
            _ if signals.explicitly_ordinary && (official > 0 || exact_recipe) => {
                (Classification::Unknown, 0)
            }
            _ if signals.explicitly_ordinary => (Classification::NonOverhaul, 90),
            _ if exact_recipe || official >= 2 => (Classification::Overhaul, 90),
            _ if official > 0 || evidence.len() >= 2 => (Classification::ProbableOverhaul, 65),
            _ => (Classification::Unknown, 0),
        };
        Assessment {
            status: Support::Discovered,
            classification,
            confidence,
            evidence,
            proposed: components.to_vec(),
        }
    }
}

/// Только выходные данные. Статус теста из JSON не предоставляет право запуска.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Support {
    Discovered,
    Importable,
    Configured,
    Experimental,
    Verified,
    Unsupported,
    ImportOnly,
    Outdated,
}
