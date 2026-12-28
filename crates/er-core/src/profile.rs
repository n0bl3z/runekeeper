//! Правки профиля. Правила целиком проверяет `Profile::validate` при сохранении.
use std::collections::HashSet;

use serde_json::json;
use uuid::Uuid;

use crate::{Error, Profile, ProfileMod, ProfileMode, Result, SavePolicy};

impl Profile {
    /// Пустой профиль без версии ME3. Политика сейва следует из режима.
    pub fn new(
        name: impl Into<String>,
        installation_id: Uuid,
        runtime_id: Uuid,
        mode: ProfileMode,
    ) -> Self {
        Self {
            id: Uuid::new_v4(),
            name: name.into(),
            installation_id,
            runtime_id,
            engine_version_id: None,
            mode,
            overhaul: None,
            save_policy: match mode {
                ProfileMode::Vanilla => SavePolicy::Vanilla,
                _ => SavePolicy::Isolated,
            },
            settings: json!({}),
            mods: vec![],
        }
    }

    /// Ставит мод последним в порядке загрузки.
    pub fn add_mod(&mut self, mod_id: Uuid, version_id: Uuid, enabled: bool) -> Result<()> {
        self.check_not_base(mod_id)?;
        if self.mods.iter().any(|m| m.mod_id == mod_id) {
            return Err(Error::new(
                "DUPLICATE_PROFILE_MOD",
                "Мод уже есть в профиле",
                mod_id,
                "Уберите прежнюю версию мода и повторите",
            ));
        }
        self.mods.push(ProfileMod {
            mod_id,
            version_id,
            enabled,
            options: json!({}),
        });
        Ok(())
    }

    /// Убирает мод из профиля, но не из библиотеки.
    pub fn remove_mod(&mut self, mod_id: Uuid) -> Result<()> {
        let index = self.position(mod_id)?;
        self.mods.remove(index);
        Ok(())
    }

    pub fn set_enabled(&mut self, mod_id: Uuid, enabled: bool) -> Result<()> {
        let index = self.position(mod_id)?;
        self.mods[index].enabled = enabled;
        Ok(())
    }

    /// Новый порядок загрузки. Каждый мод профиля, в том числе выключенный, указан ровно один раз.
    pub fn set_load_order(&mut self, mod_ids: &[Uuid]) -> Result<()> {
        for id in mod_ids {
            self.check_not_base(*id)?;
        }
        let unique: HashSet<_> = mod_ids.iter().collect();
        if mod_ids.len() != self.mods.len() || unique.len() != mod_ids.len() {
            return Err(Error::new(
                "LOAD_ORDER_INVALID",
                "Порядок должен содержать каждый мод профиля один раз",
                format!("модов {}, в порядке {}", self.mods.len(), mod_ids.len()),
                "Обновите профиль и повторите перестановку",
            ));
        }
        let order = mod_ids
            .iter()
            .map(|id| Ok(self.mods[self.position(*id)?].clone()))
            .collect::<Result<_>>()?;
        self.mods = order;
        Ok(())
    }

    fn check_not_base(&self, mod_id: Uuid) -> Result<()> {
        if self.overhaul.is_some_and(|base| base.mod_id == mod_id) {
            return Err(crate::base_conflict(mod_id));
        }
        Ok(())
    }

    fn position(&self, mod_id: Uuid) -> Result<usize> {
        self.check_not_base(mod_id)?;
        let found = self.mods.iter().position(|m| m.mod_id == mod_id);
        found.ok_or_else(|| {
            Error::new(
                "MOD_NOT_IN_PROFILE",
                "Мода нет в профиле",
                mod_id,
                "Обновите профиль и повторите",
            )
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn load_order_must_be_a_permutation() {
        let ids = [Uuid::new_v4(), Uuid::new_v4()];
        let mut p = Profile::new("П", Uuid::new_v4(), Uuid::new_v4(), ProfileMode::Modded);
        for id in ids {
            p.add_mod(id, Uuid::new_v4(), true).unwrap();
        }
        let before = p.clone();
        for (order, code) in [
            (vec![ids[0]], "LOAD_ORDER_INVALID"),
            (vec![ids[0], ids[0]], "LOAD_ORDER_INVALID"),
            (vec![ids[0], Uuid::new_v4()], "MOD_NOT_IN_PROFILE"),
        ] {
            assert_eq!(p.set_load_order(&order).unwrap_err().code, code);
            assert_eq!(p, before);
        }
        p.set_load_order(&[ids[1], ids[0]]).unwrap();
        assert_eq!(p.mods[0], before.mods[1]);
        assert_eq!(p.mods[1], before.mods[0]);
    }
}
