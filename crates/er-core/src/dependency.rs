//! DependencyResolver раздела 4.2: правила без БД. Ничего не ставит и не включает, только предлагает.
//! Данные собирает `Storage::resolve_dependencies`.
use std::{
    cmp::Ordering,
    collections::{BTreeMap, BTreeSet, HashSet},
};

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{
    ActiveMod, AddonTarget, Compatibility, ContentKind, Dependency, Error, Evidence, Issue,
    Profile, Relation, Result, Severity, addon_issue,
};

/// Условие, при котором действует зависимость.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Condition {
    /// Только вместе с этим включённым модом.
    ModActive { mod_id: Uuid },
    /// Диапазон FILEVERSION файла игры, а не номера патча.
    GameVersion { range: String },
    /// Условие автора, которое ядро проверить не умеет. Ответ всегда «неизвестно».
    Unverified { text: String },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Answer {
    Yes,
    No,
    Unknown,
}

impl Answer {
    /// `No` сильнее `Unknown`, `Unknown` сильнее `Yes`.
    fn and(self, other: Self) -> Self {
        match (self, other) {
            (Self::No, _) | (_, Self::No) => Self::No,
            (Self::Yes, Self::Yes) => Self::Yes,
            _ => Self::Unknown,
        }
    }
}

/// Только числа через точку, с `v` или без. Другие метки (`beta`, дата с дефисами) по порядку
/// не сравниваем.
fn numbers(label: &str) -> Option<Vec<u64>> {
    let label = label.trim();
    let label = label.strip_prefix(['v', 'V']).unwrap_or(label);
    let mut parts: Vec<u64> = label
        .split('.')
        .map(|part| {
            let digits = !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit());
            digits.then(|| part.parse().ok()).flatten()
        })
        .collect::<Option<_>>()?;
    while parts.len() > 1 && parts.last() == Some(&0) {
        parts.pop();
    }
    Some(parts)
}

/// Диапазон вида `>=1.2, <2`: все части должны выполняться. `None` — записан с ошибкой.
fn bounds(range: &str) -> Option<Vec<(&str, Vec<u64>)>> {
    range
        .split(',')
        .map(|part| {
            let part = part.trim();
            let op = [">=", "<=", ">", "<", "="]
                .into_iter()
                .find(|op| part.starts_with(op))?;
            Some((op, numbers(&part[op.len()..])?))
        })
        .collect()
}

fn in_range(label: &str, range: &str) -> Answer {
    let (Some(label), Some(bounds)) = (numbers(label), bounds(range)) else {
        return Answer::Unknown;
    };
    let fits = bounds.iter().all(|(op, bound)| {
        let order = label.cmp(bound);
        match *op {
            ">=" => order != Ordering::Less,
            "<=" => order != Ordering::Greater,
            ">" => order == Ordering::Greater,
            "<" => order == Ordering::Less,
            _ => order == Ordering::Equal,
        }
    });
    if fits { Answer::Yes } else { Answer::No }
}

impl Dependency {
    pub fn validate(&self) -> Result<()> {
        let ranges = self
            .conditions
            .iter()
            .filter_map(|c| match c {
                Condition::GameVersion { range } => Some(range),
                _ => None,
            })
            .chain(&self.version_range);
        for range in ranges {
            if bounds(range).is_none() {
                return Err(Error::new(
                    "INVALID_VALUE",
                    "Диапазон версий записан с ошибкой",
                    format!("{}: {range:?}", self.name),
                    "Используйте числа и знаки сравнения, например >=1.2, <2",
                ));
            }
        }
        Ok(())
    }

    fn accepts(&self, label: &str) -> Answer {
        let exact = match &self.version_label {
            Some(wanted) if wanted != label => Answer::No,
            _ => Answer::Yes,
        };
        exact.and(
            self.version_range
                .as_ref()
                .map_or(Answer::Yes, |range| in_range(label, range)),
        )
    }

    fn applies(&self, mods: &[ActiveMod], game: Option<&str>) -> Answer {
        self.conditions
            .iter()
            .map(|condition| match condition {
                Condition::ModActive { mod_id } => {
                    if mods.iter().any(|m| m.mod_id == *mod_id) {
                        Answer::Yes
                    } else {
                        Answer::No
                    }
                }
                Condition::GameVersion { range } => {
                    game.map_or(Answer::Unknown, |game| in_range(game, range))
                }
                Condition::Unverified { .. } => Answer::Unknown,
            })
            .fold(Answer::Yes, Answer::and)
    }

    fn wanted(&self) -> String {
        let parts = [self.version_label.as_deref(), self.version_range.as_deref()];
        parts.into_iter().flatten().collect::<Vec<_>>().join(", ")
    }
}

fn find(mods: &[ActiveMod], id: Option<Uuid>) -> Option<usize> {
    mods.iter().position(|m| Some(m.mod_id) == id)
}

/// Замечания по объявленным зависимостям. `mods` — включённые моды в порядке загрузки.
pub(crate) fn dependency_issues(mods: &[ActiveMod], game: Option<&str>) -> Vec<Issue> {
    let mut issues = Vec::new();
    for (place, item) in mods.iter().enumerate() {
        for rule in &item.dependencies {
            let found = find(mods, rule.mod_id);
            let applies = rule.applies(mods, game);
            let fits = found.map(|i| rule.accepts(&mods[i].version_label));
            // Без цели несовместимость и порядок ничего не требуют.
            let certain = match (rule.relation, fits) {
                (Relation::Incompatible | Relation::LoadBefore | Relation::LoadAfter, None) => {
                    continue;
                }
                (_, None) => applies,
                (_, Some(fits)) => match (rule.relation, fits) {
                    // Требование не той версии нарушено, если само требование действует.
                    (Relation::Required | Relation::Optional, Answer::No) => applies,
                    _ => applies.and(fits),
                },
            };
            let mut error = match (certain, rule.relation, found) {
                (Answer::No, ..) => continue,
                (Answer::Unknown, ..) => Error {
                    severity: Severity::Warning,
                    ..Error::new(
                        "DEPENDENCY_UNKNOWN",
                        "Не удалось проверить условие или версию связанного мода",
                        &rule.name,
                        "Сверьте требования на странице мода. Совместимость не подтверждена",
                    )
                },
                (_, Relation::Incompatible, _) => Error::new(
                    "INCOMPATIBLE_MODS",
                    "Моды объявлены несовместимыми",
                    &rule.name,
                    "Отключите один из этих модов",
                ),
                (_, Relation::LoadBefore | Relation::LoadAfter, Some(target)) => {
                    if (rule.relation == Relation::LoadBefore) == (place < target) {
                        continue;
                    }
                    Error {
                        severity: Severity::Warning,
                        ..Error::new(
                            "LOAD_ORDER_VIOLATION",
                            "Порядок загрузки отличается от указанного для мода",
                            &rule.name,
                            "Измените порядок загрузки модов",
                        )
                    }
                }
                (_, _, None) => Error::new(
                    "MISSING_DEPENDENCY",
                    "Нужный мод не установлен или выключен",
                    &rule.name,
                    "Установите этот мод, добавьте его в профиль и включите",
                ),
                (_, _, Some(target)) if fits == Some(Answer::No) => Error::new(
                    "INCOMPATIBLE_VERSION",
                    "Включена не та версия нужного мода",
                    format!(
                        "{}: нужна {}, включена {}",
                        rule.name,
                        rule.wanted(),
                        mods[target].version_label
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
                mod_ids: [Some(place), found]
                    .into_iter()
                    .flatten()
                    .map(|i| mods[i].mod_id)
                    .collect(),
                files: vec![],
            });
        }
    }
    for (edges, code, message, fix) in [
        (
            required_edges(mods, game),
            "DEPENDENCY_CYCLE",
            "Моды требуют друг друга по кругу",
            "Включайте и отключайте эти моды только вместе",
        ),
        (
            order_edges(mods, game),
            "LOAD_ORDER_CYCLE",
            "Указания о порядке загрузки противоречат друг другу",
            "Отключите один из этих модов или уточните порядок у авторов",
        ),
    ] {
        for group in cycles(&edges) {
            let ids = group.iter().map(|i| mods[*i].mod_id).collect();
            let names: Vec<_> = group.iter().map(|i| mods[*i].name.as_str()).collect();
            issues.push(Issue {
                error: Error {
                    severity: Severity::Warning,
                    ..Error::new(code, message, names.join(", "), fix)
                },
                mod_ids: ids,
                files: vec![],
            });
        }
    }
    issues
}

/// Для каждого мода — те, кого он требует. Сомнительные связи тоже считаются.
fn required_edges(mods: &[ActiveMod], game: Option<&str>) -> Vec<BTreeSet<usize>> {
    let needs = |item: &ActiveMod| {
        item.dependencies
            .iter()
            .filter(|r| r.relation == Relation::Required && r.applies(mods, game) != Answer::No)
            .filter_map(|r| find(mods, r.mod_id))
            .collect()
    };
    mods.iter().map(needs).collect()
}

/// Для каждого мода — те, кто загружается после него. `Required` порядка не задаёт: такого правила
/// у ME3 нет, а додумывать его нельзя.
fn order_edges(mods: &[ActiveMod], game: Option<&str>) -> Vec<BTreeSet<usize>> {
    let mut edges = vec![BTreeSet::new(); mods.len()];
    for (place, item) in mods.iter().enumerate() {
        for rule in &item.dependencies {
            let Some(target) = find(mods, rule.mod_id) else {
                continue;
            };
            let certain = rule
                .applies(mods, game)
                .and(rule.accepts(&mods[target].version_label));
            match rule.relation {
                _ if certain != Answer::Yes || target == place => continue,
                Relation::LoadBefore => edges[place].insert(target),
                Relation::LoadAfter => edges[target].insert(place),
                _ => continue,
            };
        }
    }
    edges
}

/// Всё, что достижимо по связям, без самой вершины, если она не входит в цикл.
fn reach(edges: &[BTreeSet<usize>], from: usize) -> BTreeSet<usize> {
    let mut seen = BTreeSet::new();
    let mut queue = vec![from];
    while let Some(next) = queue.pop() {
        queue.extend(edges[next].iter().copied().filter(|i| seen.insert(*i)));
    }
    seen
}

fn cycles(edges: &[BTreeSet<usize>]) -> Vec<BTreeSet<usize>> {
    let reached: Vec<_> = (0..edges.len()).map(|i| reach(edges, i)).collect();
    let mut groups: Vec<BTreeSet<usize>> = Vec::new();
    for (i, own) in reached.iter().enumerate() {
        if groups.iter().any(|g| g.contains(&i)) {
            continue;
        }
        let mut group: BTreeSet<_> = own
            .iter()
            .copied()
            .filter(|j| reached[*j].contains(&i))
            .collect();
        group.insert(i);
        if group.len() > 1 {
            groups.push(group);
        }
    }
    groups
}

/// Стабильная сортировка: из свободных модов первым идёт тот, что стоит раньше у пользователя.
/// `None` при противоречии.
fn sorted(edges: &[BTreeSet<usize>]) -> Option<Vec<usize>> {
    let mut order = Vec::with_capacity(edges.len());
    while order.len() < edges.len() {
        let next = (0..edges.len()).find(|i| {
            !order.contains(i)
                && (0..edges.len()).all(|j| order.contains(&j) || !edges[j].contains(i))
        })?;
        order.push(next);
    }
    Some(order)
}

/// Что каждый мод требует напрямую и через другие, без него самого.
pub(crate) fn requirements(
    mods: &[ActiveMod],
    game: Option<&str>,
) -> BTreeMap<Uuid, BTreeSet<Uuid>> {
    let edges = required_edges(mods, game);
    let needs = |i: usize| {
        let all = reach(&edges, i).into_iter().filter(move |j| *j != i);
        all.map(|j| mods[j].mod_id).collect()
    };
    (0..mods.len())
        .map(|i| (mods[i].mod_id, needs(i)))
        .collect()
}

/// Кого затронет выключение `removed`: и прямо, и через другие моды. Пустой ответ значит
/// «объявленных зависимостей нет», а не «выключать безопасно».
pub fn dependents(mods: &[ActiveMod], removed: Uuid, game: Option<&str>) -> Vec<Issue> {
    // Значение — точно ли мод пострадает.
    let mut affected = BTreeMap::from([(removed, true)]);
    loop {
        let before = affected.clone();
        for item in mods.iter().filter(|m| m.mod_id != removed) {
            for rule in &item.dependencies {
                let Some(certain) = rule.mod_id.and_then(|id| affected.get(&id).copied()) else {
                    continue;
                };
                let applies = rule.applies(mods, game);
                if rule.relation != Relation::Required || applies == Answer::No {
                    continue;
                }
                let certain =
                    certain && applies == Answer::Yes && rule.evidence != Evidence::Heuristic;
                *affected.entry(item.mod_id).or_default() |= certain;
            }
        }
        if affected == before {
            break;
        }
    }
    let ids = |wanted| {
        let hit = |m: &&ActiveMod| m.mod_id != removed && affected.get(&m.mod_id) == Some(&wanted);
        mods.iter().filter(hit).map(|m| m.mod_id).collect()
    };
    dependents_issues(removed, ids(true), ids(false))
}

/// Кто в библиотеке останется без подходящей версии, если удалить `version_id`.
pub fn library_dependents(library: &[LibraryVersion], version_id: Uuid) -> Vec<Issue> {
    let Some(gone) = library.iter().find(|v| v.version_id == version_id) else {
        return vec![];
    };
    let id = gone.item.mod_id;
    let (mut certain, mut unsure) = (vec![], vec![]);
    for user in library.iter().filter(|v| v.item.mod_id != id) {
        for rule in &user.item.dependencies {
            if rule.relation != Relation::Required || rule.mod_id != Some(id) {
                continue;
            }
            let fits = rule.accepts(&gone.item.version_label);
            let replaced = library.iter().any(|v| {
                v.item.mod_id == id
                    && v.version_id != version_id
                    && rule.accepts(&v.item.version_label) == Answer::Yes
            });
            if fits == Answer::No || replaced {
                continue;
            }
            let sure = fits == Answer::Yes
                && rule.conditions.is_empty()
                && rule.evidence != Evidence::Heuristic;
            let list = if sure { &mut certain } else { &mut unsure };
            if !list.contains(&user.item.mod_id) {
                list.push(user.item.mod_id);
            }
        }
    }
    unsure.retain(|id| !certain.contains(id));
    dependents_issues(id, certain, unsure)
}

fn dependents_issues(removed: Uuid, certain: Vec<Uuid>, unsure: Vec<Uuid>) -> Vec<Issue> {
    [
        (
            certain,
            "DEPENDENTS_AFFECTED",
            "Без этого мода перестанут работать другие",
            "Отключите и эти моды или оставьте нужный им включённым",
        ),
        (
            unsure,
            "DEPENDENTS_UNKNOWN",
            "От этого мода, возможно, зависят другие",
            "Сверьте требования на страницах этих модов",
        ),
    ]
    .into_iter()
    .filter(|(ids, ..)| !ids.is_empty())
    .map(|(mod_ids, code, message, fix)| Issue {
        error: Error {
            severity: Severity::Warning,
            ..Error::new(code, message, removed, fix)
        },
        mod_ids,
        files: vec![],
    })
    .collect()
}

/// Установленная версия мода.
#[derive(Clone, Debug)]
pub struct LibraryVersion {
    pub item: ActiveMod,
    pub version_id: Uuid,
    pub kind: ContentKind,
    pub compatibility: Compatibility,
    pub target: Option<AddonTarget>,
}

/// Предложение пользователю. Выполняется обычными командами профиля и библиотеки.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(
    tag = "kind",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub enum DependencyStep {
    /// Включить мод профиля.
    Enable {
        mod_id: Uuid,
    },
    /// Добавить в профиль уже установленную версию.
    Add {
        mod_id: Uuid,
        version_id: Uuid,
    },
    SwitchVersion {
        mod_id: Uuid,
        from: Uuid,
        to: Uuid,
    },
    /// Поставить мод: подходящей версии в библиотеке нет.
    Install {
        name: String,
        mod_id: Option<Uuid>,
        version_label: Option<String>,
        version_range: Option<String>,
    },
    /// Полный порядок загрузки после остальных шагов.
    Reorder {
        mod_ids: Vec<Uuid>,
    },
}

/// Списки замечаний описывают то, что останется после шагов. Пустые списки не означают,
/// что моды совместимы: известны только объявленные связи.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct DependencyPlan {
    pub steps: Vec<DependencyStep>,
    pub missing: Vec<Issue>,
    pub conflicts: Vec<Issue>,
    pub cycles: Vec<Issue>,
    pub unknown: Vec<Issue>,
}

/// Действующее обязательное требование. Догадки и необязательные моды в шаги не попадают.
fn demands<'a>(
    mods: &'a [ActiveMod],
    game: Option<&'a str>,
) -> impl Iterator<Item = &'a Dependency> {
    mods.iter().flat_map(|m| &m.dependencies).filter(move |r| {
        r.relation == Relation::Required
            && r.evidence != Evidence::Heuristic
            && r.applies(mods, game) == Answer::Yes
    })
}

fn clash(a: &ActiveMod, b: &ActiveMod, mods: &[ActiveMod], game: Option<&str>) -> bool {
    a.dependencies.iter().any(|r| {
        r.relation == Relation::Incompatible
            && r.evidence != Evidence::Heuristic
            && r.mod_id == Some(b.mod_id)
            && r.applies(mods, game).and(r.accepts(&b.version_label)) == Answer::Yes
    })
}

/// Предлагает, как закрыть обязательные зависимости включённых модов тем, что уже установлено.
/// Основа профиля закреплена и не меняется.
// shortcut: выбор жадный, без возврата к прежним решениям; при сложных сочетаниях версий решение
// может остаться ненайденным. Полный перебор — если это встретится у настоящих модов.
pub fn resolve(
    profile: &Profile,
    library: &[LibraryVersion],
    game: Option<&str>,
) -> DependencyPlan {
    let base = profile.overhaul;
    let version = |id: Uuid| library.iter().find(|v| v.version_id == id);
    let pinned = |id: Uuid| profile.mods.iter().find(|m| m.mod_id == id);
    let mut chosen = BTreeMap::<Uuid, &LibraryVersion>::new();
    let mut tried = HashSet::new();
    let mut stuck = BTreeSet::new();

    let active = loop {
        let mut active: Vec<ActiveMod> = base
            .iter()
            .map(|b| b.version_id)
            .chain(profile.mods.iter().filter(|m| m.enabled).map(|m| {
                let other = chosen.get(&m.mod_id);
                other.map_or(m.version_id, |v| v.version_id)
            }))
            .filter_map(version)
            .map(|v| v.item.clone())
            .collect();
        // Выбранное раньше берём, только пока оно ещё кому-то нужно.
        loop {
            let next = demands(&active, game)
                .filter_map(|r| r.mod_id)
                .find(|id| chosen.contains_key(id) && find(&active, Some(*id)).is_none());
            let Some(next) = next else { break };
            active.push(chosen[&next].item.clone());
        }

        let unmet = demands(&active, game)
            .filter(|r| {
                find(&active, r.mod_id)
                    .is_none_or(|i| r.accepts(&active[i].version_label) == Answer::No)
            })
            .filter_map(|r| r.mod_id)
            .find(|id| !stuck.contains(id) && base.is_none_or(|b| b.mod_id != *id));
        let Some(id) = unmet else { break active };

        let mut fitting: Vec<_> = library
            .iter()
            .filter(|v| {
                let blocked = addon_issue(base, id, v.kind, v.target.as_ref())
                    .is_some_and(|i| i.error.severity == Severity::Blocker);
                let others = || active.iter().filter(|m| m.mod_id != id);
                v.item.mod_id == id
                    && v.kind != ContentKind::Overhaul
                    && v.compatibility != Compatibility::Incompatible
                    && !blocked
                    && !tried.contains(&v.version_id)
                    && demands(&active, game)
                        .filter(|r| r.mod_id == Some(id))
                        .all(|r| r.accepts(&v.item.version_label) == Answer::Yes)
                    && !others().any(|m| {
                        clash(m, &v.item, &active, game) || clash(&v.item, m, &active, game)
                    })
            })
            .collect();
        // Версия из профиля важнее новой: её выбрал пользователь.
        fitting.sort_by_key(|v| pinned(id).is_some_and(|m| m.version_id == v.version_id));
        match fitting.pop() {
            Some(best) => {
                tried.insert(best.version_id);
                chosen.insert(id, best);
            }
            None => {
                stuck.insert(id);
            }
        }
    };
    plan(profile, library, game, active)
}

/// Сравнивает предложенный набор с профилем и записывает разницу шагами.
fn plan(
    profile: &Profile,
    library: &[LibraryVersion],
    game: Option<&str>,
    active: Vec<ActiveMod>,
) -> DependencyPlan {
    let mut result = DependencyPlan::default();
    let base = profile.overhaul;
    let first = base.iter().len().min(active.len());
    let version_of = |item: &ActiveMod| {
        library
            .iter()
            .find(|v| v.item.mod_id == item.mod_id && v.item.version_label == item.version_label)
            .expect("активные версии взяты из библиотеки")
    };
    for item in &active[first..] {
        let (mod_id, found) = (item.mod_id, version_of(item));
        let to = found.version_id;
        let Some(old) = profile.mods.iter().find(|m| m.mod_id == mod_id) else {
            result.steps.push(DependencyStep::Add {
                mod_id,
                version_id: to,
            });
            result
                .unknown
                .extend(addon_issue(base, mod_id, found.kind, found.target.as_ref()));
            continue;
        };
        if old.version_id != to {
            let from = old.version_id;
            result
                .steps
                .push(DependencyStep::SwitchVersion { mod_id, from, to });
        }
        if !old.enabled {
            result.steps.push(DependencyStep::Enable { mod_id });
        }
        if old.version_id != to || !old.enabled {
            result
                .unknown
                .extend(addon_issue(base, mod_id, found.kind, found.target.as_ref()));
        }
    }

    for rule in demands(&active, game) {
        if find(&active, rule.mod_id).is_some() {
            continue;
        }
        let step = DependencyStep::Install {
            name: rule.name.clone(),
            mod_id: rule.mod_id,
            version_label: rule.version_label.clone(),
            version_range: rule.version_range.clone(),
        };
        if !result.steps.contains(&step) {
            result.steps.push(step);
        }
        let unclear = library.iter().any(|v| {
            Some(v.item.mod_id) == rule.mod_id
                && rule.accepts(&v.item.version_label) == Answer::Unknown
        });
        if unclear {
            result.unknown.push(Issue {
                mod_ids: rule.mod_id.into_iter().collect(),
                ..Error {
                    severity: Severity::Warning,
                    ..Error::new(
                        "DEPENDENCY_UNKNOWN",
                        "Мод установлен, но подходит ли его версия, неизвестно",
                        &rule.name,
                        "Сверьте версию на странице мода",
                    )
                }
                .into()
            });
        }
    }

    // Как будет после шагов: включённые вернутся на своё место, новые встанут в конец.
    let place = |m: &ActiveMod| profile.mods.iter().position(|p| p.mod_id == m.mod_id);
    let mut mods = active;
    mods[first..].sort_by_key(|m| place(m).unwrap_or(usize::MAX));
    let mut edges = order_edges(&mods, game);
    // Основа всегда первая: правило «раньше основы» выполнить нельзя, оно останется замечанием.
    for next in &mut edges {
        next.retain(|j| *j >= first);
    }
    let wrong = (0..edges.len()).any(|i| edges[i].iter().any(|j| *j < i));
    if wrong && let Some(order) = sorted(&edges) {
        mods = order.iter().map(|i| mods[*i].clone()).collect();
        // Выключенные моды остаются на своих местах.
        let mut slots = mods[first..].iter().map(|m| m.mod_id);
        let mut mod_ids = Vec::new();
        for old in &profile.mods {
            let enabled = mods.iter().any(|m| m.mod_id == old.mod_id);
            mod_ids.extend(if enabled {
                slots.next()
            } else {
                Some(old.mod_id)
            });
        }
        mod_ids.extend(slots);
        result.steps.push(DependencyStep::Reorder { mod_ids });
    }

    for issue in dependency_issues(&mods, game) {
        match issue.error.code {
            "MISSING_DEPENDENCY" => &mut result.missing,
            "DEPENDENCY_CYCLE" | "LOAD_ORDER_CYCLE" => &mut result.cycles,
            "DEPENDENCY_UNKNOWN" => &mut result.unknown,
            _ => &mut result.conflicts,
        }
        .push(issue);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ProfileMode, Provenance};

    const V: fn(&str) -> LibraryVersion = |spec| {
        let (name, label) = spec.split_once(' ').unwrap();
        LibraryVersion {
            item: ActiveMod {
                mod_id: id(name),
                name: name.into(),
                version_label: label.into(),
                dependencies: vec![],
            },
            version_id: id(spec),
            kind: ContentKind::Ordinary,
            compatibility: Compatibility::Unknown,
            target: None,
        }
    };

    fn id(text: &str) -> Uuid {
        Uuid::from_slice(&crate::Sha256::of(text.as_bytes()).0[..16]).unwrap()
    }

    fn rule(relation: Relation, name: &str, range: &str) -> Dependency {
        Dependency {
            name: name.into(),
            mod_id: Some(id(name)),
            version_label: None,
            version_range: (!range.is_empty()).then(|| range.into()),
            conditions: vec![],
            relation,
            evidence: Evidence::Author,
        }
    }

    fn needs(name: &str, range: &str) -> Dependency {
        rule(Relation::Required, name, range)
    }

    fn with(spec: &str, rules: Vec<Dependency>) -> LibraryVersion {
        let mut v = V(spec);
        v.item.dependencies = rules;
        v
    }

    /// Моды профиля: `А 1`, выключенный — `-А 1`.
    fn profile(mods: &[&str]) -> Profile {
        let mut p = Profile::new("П", id("игра"), id("среда"), ProfileMode::Modded);
        for spec in mods {
            let name = spec.trim_start_matches('-');
            let mod_id = id(name.split_once(' ').unwrap().0);
            p.add_mod(mod_id, id(name), !spec.starts_with('-')).unwrap();
        }
        p
    }

    fn codes(issues: &[Issue]) -> Vec<&'static str> {
        issues.iter().map(|i| i.error.code).collect()
    }

    fn add(spec: &str) -> DependencyStep {
        DependencyStep::Add {
            mod_id: id(spec.split_once(' ').unwrap().0),
            version_id: id(spec),
        }
    }

    #[test]
    fn versions_compare_as_numbers_or_stay_unknown() {
        for (label, range, answer) in [
            ("1.10", ">=1.9", Answer::Yes),
            ("v1.2.0", "=1.2", Answer::Yes),
            ("2.0", ">=1.2, <2", Answer::No),
            ("1.2", ">1.2", Answer::No),
            ("1.2", "<=1.2", Answer::Yes),
            ("1.2-beta", ">=1", Answer::Unknown),
            ("2026-12-28", ">=1", Answer::Unknown),
            ("1..2", ">=1", Answer::Unknown),
            ("99999999999999999999", ">=1", Answer::Unknown),
        ] {
            assert_eq!(in_range(label, range), answer, "{label} {range}");
        }
        let broken = needs("А", ">=x").validate().unwrap_err();
        assert_eq!(broken.code, "INVALID_VALUE");
        for range in ["", "1.2", ">=", ">=1,", "~1.2", ">=+1"] {
            assert!(bounds(range).is_none(), "{range}");
        }
    }

    #[test]
    fn chain_is_proposed_without_changing_the_profile() {
        let library = [
            with("А 1", vec![needs("Б", ">=2")]),
            V("Б 1"),
            with("Б 2", vec![needs("В", "")]),
            with("В 1", vec![needs("Г", "")]),
        ];
        let p = profile(&["А 1", "-Б 1"]);
        let before = p.clone();
        let plan = resolve(&p, &library, None);
        assert_eq!(p, before);
        assert_eq!(
            plan.steps,
            [
                DependencyStep::SwitchVersion {
                    mod_id: id("Б"),
                    from: id("Б 1"),
                    to: id("Б 2")
                },
                DependencyStep::Enable { mod_id: id("Б") },
                add("В 1"),
                DependencyStep::Install {
                    name: "Г".into(),
                    mod_id: Some(id("Г")),
                    version_label: None,
                    version_range: None
                },
            ]
        );
        assert_eq!(codes(&plan.missing), ["MISSING_DEPENDENCY"]);
        assert!(plan.conflicts.is_empty() && plan.cycles.is_empty() && plan.unknown.is_empty());
    }

    #[test]
    fn version_conflicts_are_reported_and_shared_version_is_found() {
        let library = |a, b| {
            [
                with("А 1", vec![needs("В", a)]),
                with("Б 1", vec![needs("В", b)]),
                V("В 1"),
                V("В 2"),
                V("В 3"),
            ]
        };
        // Требования пересекаются: из трёх версий подходит одна.
        let plan = resolve(&profile(&["А 1", "Б 1"]), &library("<3", ">1"), None);
        assert_eq!(plan.steps, [add("В 2")]);
        // Не пересекаются.
        let plan = resolve(
            &profile(&["А 1", "Б 1", "В 1"]),
            &library("<2", ">=2"),
            None,
        );
        assert!(plan.steps.is_empty());
        assert_eq!(codes(&plan.conflicts), ["INCOMPATIBLE_VERSION"]);
        // Второй требующий появляется уже после выбора новейшей версии.
        let library = [
            with("А 1", vec![needs("В", ""), needs("Б", "")]),
            with("Б 1", vec![needs("В", "<3")]),
            V("В 2"),
            V("В 3"),
        ];
        let mut steps = resolve(&profile(&["А 1"]), &library, None).steps;
        steps.sort_by_key(|s| *s != add("Б 1"));
        assert_eq!(steps, [add("Б 1"), add("В 2")]);
    }

    #[test]
    fn cycles_end_and_are_named() {
        let library = [
            with("А 1", vec![needs("Б", "")]),
            with("Б 1", vec![needs("В", "")]),
            with("В 1", vec![needs("А", "")]),
        ];
        let plan = resolve(&profile(&["А 1"]), &library, None);
        assert_eq!(plan.steps, [add("Б 1"), add("В 1")]);
        assert_eq!(codes(&plan.cycles), ["DEPENDENCY_CYCLE"]);
        assert_eq!(plan.cycles[0].mod_ids, [id("А"), id("Б"), id("В")]);

        let before = |name| rule(Relation::LoadBefore, name, "");
        let library = [
            with("А 1", vec![before("Б")]),
            with("Б 1", vec![before("А")]),
        ];
        let plan = resolve(&profile(&["А 1", "Б 1"]), &library, None);
        assert!(plan.steps.is_empty());
        assert_eq!(codes(&plan.cycles), ["LOAD_ORDER_CYCLE"]);
        assert_eq!(codes(&plan.conflicts), ["LOAD_ORDER_VIOLATION"]);
    }

    #[test]
    fn order_is_proposed_with_the_least_change() {
        let library = [
            V("А 1"),
            V("Б 1"),
            V("В 1"),
            with("Г 1", vec![rule(Relation::LoadBefore, "Б", "")]),
        ];
        let p = profile(&["А 1", "Б 1", "-В 1", "Г 1"]);
        let plan = resolve(&p, &library, None);
        let ids = |names: [&str; 4]| names.map(id).to_vec();
        assert_eq!(
            plan.steps,
            [DependencyStep::Reorder {
                mod_ids: ids(["А", "Г", "В", "Б"])
            }]
        );
        assert!(plan.conflicts.is_empty());
        let mut fixed = p;
        fixed.set_load_order(&ids(["А", "Г", "В", "Б"])).unwrap();
        assert!(resolve(&fixed, &library, None).steps.is_empty());
    }

    #[test]
    fn unknown_is_never_called_compatible() {
        let conditional = |condition| Dependency {
            conditions: vec![condition],
            ..needs("Б", "")
        };
        let text = Condition::Unverified {
            text: "нужно DLC".into(),
        };
        let game = Condition::GameVersion {
            range: ">=2.6".into(),
        };
        let other = Condition::ModActive { mod_id: id("В") };
        for (condition, version, missing, unknown) in [
            (text, Some("2.6.1.0"), false, true),
            (game.clone(), None, false, true),
            (game.clone(), Some("2.6.1.0"), true, false),
            (game, Some("2.2.0.0"), false, false),
            (other, None, false, false),
        ] {
            let library = [with("А 1", vec![conditional(condition.clone())])];
            let plan = resolve(&profile(&["А 1"]), &library, version);
            assert_eq!(!plan.missing.is_empty(), missing, "{condition:?}");
            assert_eq!(!plan.unknown.is_empty(), unknown, "{condition:?}");
        }
        // Установлена версия с непонятной меткой: не предлагаем и не называем подходящей.
        let library = [with("А 1", vec![needs("Б", ">=1")]), V("Б beta")];
        let plan = resolve(&profile(&["А 1"]), &library, None);
        assert_eq!(codes(&plan.unknown), ["DEPENDENCY_UNKNOWN"]);
        assert!(matches!(plan.steps[..], [DependencyStep::Install { .. }]));
        let plan = resolve(&profile(&["А 1", "Б beta"]), &library, None);
        assert_eq!(codes(&plan.unknown), ["DEPENDENCY_UNKNOWN"]);
        assert!(plan.steps.is_empty() && plan.missing.is_empty());
    }

    #[test]
    fn incompatible_and_foreign_versions_are_not_proposed() {
        let base = with("Основа 1", vec![]);
        let mut addon = V("Б 1");
        addon.kind = ContentKind::OverhaulAddon;
        addon.target = Some(AddonTarget {
            mod_id: id("Другая"),
            version_ids: vec![],
            conditions: vec![],
            provenance: Provenance {
                source: Evidence::Author,
                basis: "страница мода".into(),
            },
        });
        let mut second = V("Г 1");
        second.kind = ContentKind::Overhaul;
        let library = [
            base,
            with("А 1", vec![needs("Б", ""), needs("В", ""), needs("Г", "")]),
            addon,
            with("В 1", vec![rule(Relation::Incompatible, "А", "")]),
            second,
            with("Д 1", vec![needs("Основа", ">=2")]),
        ];
        let mut p = profile(&["А 1", "Д 1"]);
        p.overhaul = Some(crate::OverhaulBase {
            mod_id: id("Основа"),
            version_id: id("Основа 1"),
            launch_strategy: crate::LaunchStrategy::Me3Managed,
        });
        let plan = resolve(&p, &library, None);
        assert!(
            plan.steps
                .iter()
                .all(|s| matches!(s, DependencyStep::Install { .. }))
        );
        assert_eq!(plan.steps.len(), 3);
        // Основа закреплена: её версию не предлагаем менять.
        assert_eq!(codes(&plan.conflicts), ["INCOMPATIBLE_VERSION"]);
    }

    #[test]
    fn dependents_are_found_through_other_mods() {
        let guess = Dependency {
            evidence: Evidence::Heuristic,
            ..needs("А", "")
        };
        let optional = rule(Relation::Optional, "А", "");
        let library = [
            V("А 1"),
            with("Б 1", vec![needs("А", "")]),
            with("В 1", vec![needs("Б", "")]),
            with("Г 1", vec![guess]),
            with("Д 1", vec![optional]),
        ];
        let mods: Vec<_> = library.iter().map(|v| v.item.clone()).collect();
        let found = dependents(&mods, id("А"), None);
        assert_eq!(codes(&found), ["DEPENDENTS_AFFECTED", "DEPENDENTS_UNKNOWN"]);
        assert_eq!(found[0].mod_ids, [id("Б"), id("В")]);
        assert_eq!(found[1].mod_ids, [id("Г")]);
        assert!(dependents(&mods, id("Д"), None).is_empty());

        // Удаление из библиотеки: пока есть другая подходящая версия, никто не страдает.
        let two = [
            V("А 1"),
            V("А 2"),
            with("Б 1", vec![needs("А", "<2")]),
            with("В 1", vec![needs("А", "")]),
        ];
        let hit = library_dependents(&two, id("А 1"));
        assert_eq!(hit[0].mod_ids, [id("Б")]);
        assert!(library_dependents(&two, id("А 2")).is_empty());
    }
}
