//! Safe mode раздела 10: пошаговый поиск причины сбоя. Следующий шаг каждый раз вычисляется
//! из списка ответов, поэтому поиск продолжается с того же места после перезапуска.
//!
//! Каждый вывод опирается на пару проверенных наборов: меньший работает, больший сломан.
use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{ActiveMod, Error, Result, dependency::requirements};

type Set = BTreeSet<Uuid>;

/// После стольких ответов «непонятно» набор больше не предлагается.
const UNCLEAR_LIMIT: usize = 2;

/// Оценка запуска. Её даёт только пользователь.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    Works,
    Broken,
    Unclear,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Trial {
    pub enabled: Set,
    pub verdict: Verdict,
    /// Запуск, который оценил пользователь.
    pub session_id: Uuid,
}

/// Зачем нужен шаг.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Stage {
    /// Все моды: сбой повторяется в копии?
    AllMods,
    /// Ни одного мода, только закреплённая основа, если она есть.
    NoMods,
    /// Часть модов.
    Narrow,
    /// Только найденные моды и то, что им нужно.
    SuspectsOnly,
    /// Всё, кроме найденного мода и зависящих от него.
    WithoutSuspect,
    /// Группу выбрал пользователь.
    Custom,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Step {
    pub stage: Stage,
    /// Включённые моды. Набор всегда содержит их обязательные зависимости.
    pub enabled: Set,
    pub disabled: Set,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Uncertainty {
    /// Сбой виден только при сочетании модов, или их нельзя разделить из-за зависимостей.
    Combination,
    /// Без подозреваемого сбой остаётся: причин больше одной.
    SeveralCauses,
    /// Ответов «непонятно» или противоречивых ответов слишком много.
    UnclearAnswers,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(
    tag = "kind",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub enum Outcome {
    /// Со всеми модами копия работает.
    NotReproduced,
    /// Сбой есть и без модов: дело в основе, игре, ME3 или сейве.
    NotInMods,
    /// Вероятная причина: с этим модом сбой есть, без него нет.
    /// `dependencies` были включены вместе с ним, их вклад не исключён.
    Suspect { mod_id: Uuid, dependencies: Set },
    /// Точного виновника назвать нельзя.
    Undetermined { reason: Uncertainty, suspects: Set },
}

/// Сохраняемое состояние поиска.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Search {
    /// Включённые моды профиля без основы, в порядке загрузки.
    mods: Vec<Uuid>,
    /// Зависимости на момент создания: прямые и через другие моды.
    needs: BTreeMap<Uuid, Set>,
    trials: Vec<Trial>,
    custom: Option<Set>,
}

/// Поиск прерывается на первом наборе, о котором ещё нет ответа.
enum Stop {
    Ask(Stage, Set),
    Done(Outcome),
}

impl Search {
    /// `mods` — все включённые моды, `base` — закреплённая основа. Она включена всегда.
    pub fn new(mods: &[ActiveMod], base: Option<Uuid>, game: Option<&str>) -> Result<Self> {
        let needs = requirements(mods, game);
        let mods: Vec<_> = mods
            .iter()
            .map(|m| m.mod_id)
            .filter(|id| Some(*id) != base)
            .collect();
        if mods.is_empty() {
            return Err(Error::new(
                "SAFE_MODE_NO_MODS",
                "В профиле нет включённых модов, проверять нечего",
                "",
                "Включите моды или проверьте игру и ME3 в разделе диагностики",
            ));
        }
        let own: Set = mods.iter().copied().collect();
        Ok(Self {
            needs: needs
                .into_iter()
                .filter(|(id, _)| own.contains(id))
                .map(|(id, needs)| (id, &needs & &own))
                .collect(),
            mods,
            trials: vec![],
            custom: None,
        })
    }

    pub fn trials(&self) -> &[Trial] {
        &self.trials
    }

    /// Что проверить сейчас. `None`, если поиск закончен.
    pub fn step(&self) -> Option<Step> {
        let (stage, enabled) = match (&self.custom, self.run()) {
            (Some(set), _) => (Stage::Custom, set.clone()),
            (None, Stop::Ask(stage, set)) => (stage, set),
            (None, Stop::Done(_)) => return None,
        };
        Some(Step {
            stage,
            disabled: &self.all() - &enabled,
            enabled,
        })
    }

    pub fn outcome(&self) -> Option<Outcome> {
        match self.run() {
            Stop::Done(outcome) => Some(outcome),
            Stop::Ask(..) => None,
        }
    }

    /// Следующим шагом отключить эту группу и всех, кому она нужна. Пустая группа возвращает
    /// обычный порядок поиска.
    pub fn disable_group(&mut self, group: &[Uuid]) -> Result<()> {
        if let Some(id) = group.iter().find(|id| !self.mods.contains(id)) {
            return Err(Error::new(
                "MOD_NOT_IN_PROFILE",
                "Мода нет среди проверяемых",
                id,
                "Выберите моды из списка этой проверки. Основу отключить нельзя",
            ));
        }
        let group = group.iter().copied().collect::<Set>();
        self.custom = (!group.is_empty()).then(|| self.without(&group));
        Ok(())
    }

    /// Записывает ответ о текущем шаге.
    pub fn record(&mut self, verdict: Verdict, session_id: Uuid) -> Result<()> {
        let Some(step) = self.step() else {
            return Err(Error::new(
                "SAFE_MODE_FINISHED",
                "Поиск уже закончен",
                "",
                "Посмотрите итог или выберите группу модов вручную",
            ));
        };
        self.trials.push(Trial {
            enabled: step.enabled,
            verdict,
            session_id,
        });
        self.custom = None;
        Ok(())
    }

    fn all(&self) -> Set {
        self.mods.iter().copied().collect()
    }

    fn closure(&self, of: &Set) -> Set {
        let needs = of.iter().flat_map(|id| &self.needs[id]);
        needs.chain(of).copied().collect()
    }

    /// Всё, кроме `group` и тех, кому она нужна.
    fn without(&self, group: &Set) -> Set {
        self.mods
            .iter()
            .copied()
            .filter(|id| !group.contains(id) && self.needs[id].is_disjoint(group))
            .collect()
    }

    /// `None` — ответа нет или нужен повтор. Противоречивые ответы равны «непонятно».
    fn verdict(&self, set: &Set) -> Option<Verdict> {
        let given = |v| {
            let same = |t: &&Trial| t.enabled == *set && t.verdict == v;
            self.trials.iter().filter(same).count()
        };
        match (given(Verdict::Works), given(Verdict::Broken)) {
            (0, 0) => (given(Verdict::Unclear) >= UNCLEAR_LIMIT).then_some(Verdict::Unclear),
            (_, 0) => Some(Verdict::Works),
            (0, _) => Some(Verdict::Broken),
            _ => Some(Verdict::Unclear),
        }
    }

    fn ask(&self, stage: Stage, set: &Set) -> Result<Verdict, Stop> {
        self.verdict(set)
            .ok_or_else(|| Stop::Ask(stage, set.clone()))
    }

    fn run(&self) -> Stop {
        match self.search() {
            Ok(outcome) => Stop::Done(outcome),
            Err(stop) => stop,
        }
    }

    fn search(&self) -> Result<Outcome, Stop> {
        let unclear = |suspects| {
            Ok(Outcome::Undetermined {
                reason: Uncertainty::UnclearAnswers,
                suspects,
            })
        };
        let all = self.all();
        match self.ask(Stage::AllMods, &all)? {
            Verdict::Works => return Ok(Outcome::NotReproduced),
            Verdict::Unclear => return unclear(all),
            Verdict::Broken => {}
        }
        match self.ask(Stage::NoMods, &Set::new())? {
            Verdict::Broken => return Ok(Outcome::NotInMods),
            Verdict::Unclear => return unclear(all),
            Verdict::Works => {}
        }

        // `low` работает, `bad` сломан. Каждый круг находит ещё один мод, без которого сбоя нет.
        let (mut low, mut bad, mut found) = (Set::new(), all.clone(), Set::new());
        while low != bad {
            let mut good = low.clone();
            'narrow: loop {
                let middle = self.between(&good, &bad);
                if middle.is_empty() {
                    break;
                }
                for set in middle {
                    match self.ask(Stage::Narrow, &set)? {
                        Verdict::Works => good = set,
                        Verdict::Broken => bad = set,
                        Verdict::Unclear => continue,
                    }
                    continue 'narrow;
                }
                return unclear(&found | &(&bad - &good));
            }
            found.extend(&bad - &good);
            low = self.closure(&found);
            if low == bad {
                break;
            }
            match self.ask(Stage::SuspectsOnly, &low)? {
                Verdict::Works => {}
                Verdict::Broken => bad = low.clone(),
                Verdict::Unclear => return unclear(found),
            }
        }

        let undetermined = |reason, suspects| Ok(Outcome::Undetermined { reason, suspects });
        let [mod_id] = found.iter().copied().collect::<Vec<_>>()[..] else {
            return undetermined(Uncertainty::Combination, found);
        };
        match self.ask(Stage::WithoutSuspect, &self.without(&found))? {
            Verdict::Works => Ok(Outcome::Suspect {
                mod_id,
                dependencies: &bad - &found,
            }),
            Verdict::Broken => undetermined(Uncertainty::SeveralCauses, found),
            Verdict::Unclear => unclear(found),
        }
    }

    /// Наборы строго между `good` и `bad`, замкнутые по зависимостям; ближайшие к середине первыми.
    /// Пусто, только если таких наборов нет вообще.
    fn between(&self, good: &Set, bad: &Set) -> Vec<Set> {
        let extra: Vec<_> = self
            .mods
            .iter()
            .filter(|id| bad.contains(id) && !good.contains(id))
            .collect();
        let mut sets: Vec<Set> = Vec::new();
        let mut sum = good.clone();
        for id in &extra {
            let own = self.closure(&Set::from([**id]));
            sum = &sum | &own;
            for set in [sum.clone(), good | &own] {
                if set != *bad && !sets.contains(&set) {
                    sets.push(set);
                }
            }
        }
        sets.sort_by_key(|set| (2 * (set.len() - good.len())).abs_diff(extra.len()));
        sets
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Dependency, Evidence, Relation};

    fn id(n: usize) -> Uuid {
        Uuid::from_u128(n as u128 + 1)
    }

    fn set(ids: &[usize]) -> Set {
        ids.iter().map(|n| id(*n)).collect()
    }

    /// `links`: первый мод требует второй.
    fn search(count: usize, links: &[(usize, usize)]) -> Search {
        let mods: Vec<_> = (0..count)
            .map(|n| ActiveMod {
                mod_id: id(n),
                name: n.to_string(),
                version_label: "1".into(),
                dependencies: links
                    .iter()
                    .filter(|(from, _)| *from == n)
                    .map(|(_, to)| Dependency {
                        name: to.to_string(),
                        mod_id: Some(id(*to)),
                        version_label: None,
                        version_range: None,
                        conditions: vec![],
                        relation: Relation::Required,
                        evidence: Evidence::Author,
                    })
                    .collect(),
            })
            .collect();
        Search::new(&mods, None, None).unwrap()
    }

    /// Отвечает за пользователя. Каждый шаг проходит через JSON, как после перезапуска.
    fn play(mut s: Search, mut answer: impl FnMut(&Set) -> Verdict) -> (Outcome, usize) {
        while let Some(step) = s.step() {
            for id in &step.enabled {
                assert!(s.needs[id].is_subset(&step.enabled), "порваны зависимости");
            }
            assert_eq!(&step.enabled | &step.disabled, s.all());
            s.record(answer(&step.enabled), Uuid::new_v4()).unwrap();
            assert!(s.trials.len() < 60, "поиск не сходится");
            s = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
        }
        (s.outcome().unwrap(), s.trials.len())
    }

    /// Сбой возникает, когда вместе включены все моды одной из групп.
    fn breaks(groups: &[&[usize]]) -> impl Fn(&Set) -> Verdict {
        let groups: Vec<_> = groups.iter().map(|g| set(g)).collect();
        move |on| {
            if groups.iter().any(|g| g.is_subset(on)) {
                Verdict::Broken
            } else {
                Verdict::Works
            }
        }
    }

    fn undetermined(reason: Uncertainty, suspects: &[usize]) -> Outcome {
        Outcome::Undetermined {
            reason,
            suspects: set(suspects),
        }
    }

    #[test]
    fn every_single_culprit_is_found_in_few_steps() {
        // 1 → 0, 3 → 2 → 0, 5 ↔ 6 требуют друг друга.
        let links = [(1, 0), (3, 2), (2, 0), (5, 6), (6, 5)];
        for culprit in 0..16 {
            let (outcome, steps) = play(search(16, &links), breaks(&[&[culprit]]));
            let expected = match culprit {
                5 | 6 => undetermined(Uncertainty::Combination, &[5, 6]),
                _ => Outcome::Suspect {
                    mod_id: id(culprit),
                    dependencies: match culprit {
                        1 | 2 => set(&[0]),
                        3 => set(&[0, 2]),
                        _ => set(&[]),
                    },
                },
            };
            assert_eq!(outcome, expected);
            assert!(steps <= 10, "{culprit}: {steps}");
        }
    }

    #[test]
    fn interacting_mods_never_become_one_culprit() {
        for a in 0..8 {
            for b in a + 1..8 {
                let (outcome, steps) = play(search(8, &[]), breaks(&[&[a, b]]));
                assert_eq!(outcome, undetermined(Uncertainty::Combination, &[a, b]));
                assert!(steps <= 12, "{a} {b}: {steps}");
            }
        }
        let (outcome, _) = play(search(8, &[]), breaks(&[&[1, 4, 6]]));
        assert_eq!(outcome, undetermined(Uncertainty::Combination, &[1, 4, 6]));
        // Мод ломается только вместе со своей зависимостью: отделить её нельзя, она названа.
        let (outcome, _) = play(search(8, &[(4, 2)]), breaks(&[&[2, 4]]));
        assert_eq!(
            outcome,
            Outcome::Suspect {
                mod_id: id(4),
                dependencies: set(&[2])
            }
        );
    }

    #[test]
    fn two_independent_causes_are_not_reduced_to_one() {
        for a in 0..6 {
            for b in a + 1..6 {
                let (outcome, _) = play(search(6, &[]), breaks(&[&[a], &[b]]));
                let Outcome::Undetermined { reason, suspects } = outcome else {
                    panic!("{outcome:?}");
                };
                assert_eq!(reason, Uncertainty::SeveralCauses);
                assert!(suspects == set(&[a]) || suspects == set(&[b]));
            }
        }
    }

    #[test]
    fn no_culprit_among_mods() {
        assert_eq!(
            play(search(5, &[]), |_| Verdict::Works),
            (Outcome::NotReproduced, 1)
        );
        assert_eq!(
            play(search(5, &[]), |_| Verdict::Broken),
            (Outcome::NotInMods, 2)
        );
        let one = play(search(1, &[]), breaks(&[&[0]]));
        assert_eq!(one.1, 2);
        assert!(matches!(one.0, Outcome::Suspect { .. }));
    }

    #[test]
    fn unclear_answers_are_repeated_then_avoided() {
        // Один непонятный набор: шаг повторяется, потом поиск идёт в обход.
        let skipped = std::cell::RefCell::new(None);
        let real = breaks(&[&[3]]);
        let (outcome, _) = play(search(8, &[]), |on| {
            if !on.is_empty() && on.len() < 8 && skipped.borrow().is_none() {
                *skipped.borrow_mut() = Some(on.clone());
            }
            if skipped.borrow().as_ref() == Some(on) {
                return Verdict::Unclear;
            }
            real(on)
        });
        assert!(matches!(outcome, Outcome::Suspect { mod_id, .. } if mod_id == id(3)));

        let all: Vec<_> = (0..4).collect();
        let (outcome, steps) = play(search(4, &[]), |_| Verdict::Unclear);
        assert_eq!(outcome, undetermined(Uncertainty::UnclearAnswers, &all));
        assert_eq!(steps, 2);
        // Крайние наборы ясны, середина нет.
        let (outcome, _) = play(search(4, &[]), |on| match on.len() {
            0 => Verdict::Works,
            4 => Verdict::Broken,
            _ => Verdict::Unclear,
        });
        assert_eq!(outcome, undetermined(Uncertainty::UnclearAnswers, &all));
    }

    #[test]
    fn user_group_keeps_dependencies_and_counts_as_an_answer() {
        let mut s = search(4, &[(1, 0), (2, 1)]);
        assert_eq!(
            s.disable_group(&[id(9)]).unwrap_err().code,
            "MOD_NOT_IN_PROFILE"
        );
        s.disable_group(&[id(0)]).unwrap();
        let step = s.step().unwrap();
        assert_eq!((step.stage, step.enabled), (Stage::Custom, set(&[3])));
        assert_eq!(step.disabled, set(&[0, 1, 2]));
        s.record(Verdict::Works, Uuid::new_v4()).unwrap();
        assert_eq!(s.step().unwrap().stage, Stage::AllMods);
        s.disable_group(&[id(3)]).unwrap();
        s.disable_group(&[]).unwrap();
        assert_eq!(s.step().unwrap().stage, Stage::AllMods);

        // Противоречивые ответы об одном наборе не дают уверенного итога.
        let mut s = search(1, &[]);
        s.record(Verdict::Broken, Uuid::new_v4()).unwrap();
        s.record(Verdict::Works, Uuid::new_v4()).unwrap();
        assert!(matches!(s.outcome(), Some(Outcome::Suspect { .. })));
        assert_eq!(
            s.record(Verdict::Works, Uuid::new_v4()).unwrap_err().code,
            "SAFE_MODE_FINISHED"
        );
        s.disable_group(&[id(0)]).unwrap();
        s.record(Verdict::Broken, Uuid::new_v4()).unwrap();
        assert_eq!(
            s.outcome(),
            Some(undetermined(Uncertainty::UnclearAnswers, &[0]))
        );
    }
}
