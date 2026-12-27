//! ConflictAnalyzer раздела 4.2: правила без БД. Данные собирает `Storage::analyze_profile`.
use std::collections::{BTreeMap, BTreeSet};

use serde::Serialize;
use uuid::Uuid;

use crate::{Dependency, Error, Evidence, FileRole, Relation, Severity, Sha256};

/// Замечание к профилю. `error.detail` — файл или мод, о котором идёт речь.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Issue {
    #[serde(flatten)]
    pub error: Error,
    /// В порядке загрузки.
    #[serde(rename = "modIds")]
    pub mod_ids: Vec<Uuid>,
    pub files: Vec<String>,
}

impl From<Error> for Issue {
    fn from(error: Error) -> Self {
        Self {
            error,
            mod_ids: vec![],
            files: vec![],
        }
    }
}

/// Включённый мод профиля.
#[derive(Clone, Debug)]
pub struct ActiveMod {
    pub mod_id: Uuid,
    pub name: String,
    pub version_label: String,
    pub dependencies: Vec<Dependency>,
}

/// Файл включённого мода.
#[derive(Clone, Debug)]
pub struct ActiveFile {
    /// Место мода в `mods`.
    pub order: usize,
    pub managed_path: String,
    pub normalized_key: String,
    pub content_hash: Sha256,
    pub role: FileRole,
}

/// `mods` — в порядке загрузки. Из файлов учитываются роли package, native и proxy.
/// Пустой ответ значит «известных конфликтов нет», а не «сборка совместима».
pub fn analyze(mods: &[ActiveMod], mut files: Vec<ActiveFile>) -> Vec<Issue> {
    files.sort_unstable_by(|a, b| (&a.normalized_key, a.order).cmp(&(&b.normalized_key, b.order)));
    let mut issues = dependencies(mods);
    issues.extend(overwrites(mods, &files));
    issues.extend(dlls(mods, &files));
    issues
}

fn dependencies(mods: &[ActiveMod]) -> Vec<Issue> {
    let mut issues = Vec::new();
    for item in mods {
        for rule in &item.dependencies {
            let target = mods.iter().find(|m| Some(m.mod_id) == rule.mod_id);
            let version_fits = target.is_some_and(|m| {
                let label = rule.version_label.as_ref();
                label.is_none_or(|label| *label == m.version_label)
            });
            let mut error = match (rule.relation, target) {
                (Relation::Incompatible, _) if version_fits => Error::new(
                    "INCOMPATIBLE_MODS",
                    "Моды объявлены несовместимыми",
                    &rule.name,
                    "Отключите один из этих модов",
                ),
                (Relation::Incompatible, _) => continue,
                (_, None) => Error::new(
                    "MISSING_DEPENDENCY",
                    "Нужный мод не установлен или выключен",
                    &rule.name,
                    "Установите этот мод, добавьте его в профиль и включите",
                ),
                (_, Some(found)) if !version_fits => Error::new(
                    "INCOMPATIBLE_VERSION",
                    "Включена не та версия нужного мода",
                    format!(
                        "{}: нужна {}, включена {}",
                        rule.name,
                        rule.version_label.as_deref().unwrap_or_default(),
                        found.version_label
                    ),
                    "Выберите в профиле указанную версию",
                ),
                _ => continue,
            };
            if rule.relation == Relation::Optional || rule.evidence == Evidence::Heuristic {
                error.severity = Severity::Warning;
            }
            issues.push(Issue {
                error,
                mod_ids: [Some(item), target]
                    .into_iter()
                    .flatten()
                    .map(|m| m.mod_id)
                    .collect(),
                files: vec![],
            });
        }
    }
    issues
}

#[derive(PartialEq, Eq, PartialOrd, Ord)]
enum Overlap {
    Regulation,
    Different,
    Same,
}

/// Одно замечание на каждый набор модов, а не на каждый файл: общих файлов бывают тысячи.
fn overwrites(mods: &[ActiveMod], files: &[ActiveFile]) -> Vec<Issue> {
    let packages: Vec<_> = files
        .iter()
        .filter(|f| f.role == FileRole::Package)
        .collect();
    let mut groups = BTreeMap::<(Overlap, Vec<usize>), Vec<String>>::new();
    for same_key in packages.chunk_by(|a, b| a.normalized_key == b.normalized_key) {
        let [first, rest @ ..] = same_key else {
            continue;
        };
        if rest.is_empty() {
            continue;
        }
        let kind = if rest.iter().all(|f| f.content_hash == first.content_hash) {
            Overlap::Same
        } else if first.normalized_key == "package/regulation.bin" {
            Overlap::Regulation
        } else {
            Overlap::Different
        };
        let orders = same_key.iter().map(|f| f.order).collect();
        let path = &first.managed_path["package/".len()..];
        groups.entry((kind, orders)).or_default().push(path.into());
    }
    groups
        .into_iter()
        .map(|((kind, orders), files)| {
            let subject = &files[0];
            // Победителя не называем: ADR 0001 знает правило только по исходникам ME3.
            let error = match kind {
                Overlap::Regulation => Error::new(
                    "MERGE_REQUIRED",
                    "Моды меняют regulation.bin. Игра возьмёт только один файл, порядок не объединяет изменения. Порядок не подтверждён",
                    subject,
                    "Оставьте включённым один из этих модов или установите готовый патч совместимости",
                ),
                Overlap::Different => Error {
                    severity: Severity::Warning,
                    ..Error::new(
                        "FILE_OVERWRITE",
                        "Моды заменяют одни и те же файлы. Порядок не подтверждён: чей файл возьмёт игра, не проверено",
                        subject,
                        "Отключите один из модов или проверьте порядок загрузки в игре",
                    )
                },
                Overlap::Same => Error {
                    severity: Severity::Info,
                    ..Error::new(
                        "DUPLICATE_FILES",
                        "В модах есть одинаковые файлы. Это не конфликт",
                        subject,
                        "Ничего делать не нужно",
                    )
                },
            };
            Issue {
                error,
                mod_ids: orders.iter().map(|i| mods[*i].mod_id).collect(),
                files,
            }
        })
        .collect()
}

fn dlls(mods: &[ActiveMod], files: &[ActiveFile]) -> Vec<Issue> {
    let by_name = |role| {
        let mut names = BTreeMap::<&str, Vec<&ActiveFile>>::new();
        for file in files.iter().filter(|f| f.role == role) {
            let name = file.normalized_key.rsplit('/').next().unwrap_or_default();
            names.entry(name).or_default().push(file);
        }
        names
    };
    let issue = |error, group: &[&ActiveFile]| {
        let orders: BTreeSet<_> = group.iter().map(|f| f.order).collect();
        Issue {
            error,
            mod_ids: orders.iter().map(|i| mods[*i].mod_id).collect(),
            files: group.iter().map(|f| f.managed_path.clone()).collect(),
        }
    };
    let mut issues = Vec::new();
    for (name, group) in by_name(FileRole::Native) {
        if group.len() > 1 {
            let error = Error::new(
                "DUPLICATE_NATIVE",
                "Несколько DLL с одним именем. ME3 различает DLL только по имени",
                name,
                "Отключите один из модов с этой DLL",
            );
            issues.push(issue(error, &group));
        }
    }
    let proxies = by_name(FileRole::Proxy);
    for (name, group) in &proxies {
        if group
            .iter()
            .any(|f| f.content_hash != group[0].content_hash)
        {
            let error = Error::new(
                "PROXY_COLLISION",
                "Разные моды подменяют одну системную DLL",
                name,
                "Оставьте включённым один из этих модов",
            );
            issues.push(issue(error, group));
        }
    }
    let mut by_mod = BTreeMap::<usize, Vec<&ActiveFile>>::new();
    for file in proxies.into_values().flatten() {
        by_mod.entry(file.order).or_default().push(file);
    }
    for (order, group) in by_mod {
        let error = Error {
            severity: Severity::Warning,
            ..Error::new(
                "PROXY_NOT_LOADED",
                "DLL с именем системной не будет загружена: для неё нужна запись в папку игры, это пока не поддерживается",
                &mods[order].name,
                "Остальные файлы мода загрузятся. Если мод без этой DLL не работает, отключите его",
            )
        };
        issues.push(issue(error, &group));
    }
    issues
}
