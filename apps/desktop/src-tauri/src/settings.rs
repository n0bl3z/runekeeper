//! Настройки приложения в `config/settings.json`. Секретов здесь нет.
use std::{
    fs, io,
    path::{Path, PathBuf},
};

use er_core::{Error, Result, Severity};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

const SCHEMA_VERSION: u32 = 1;

#[derive(Debug, PartialEq, Serialize, Deserialize)]
pub struct Settings {
    schema_version: u32,
    pub active_profile: Option<Uuid>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            schema_version: SCHEMA_VERSION,
            active_profile: None,
        }
    }
}

fn file(config: &Path) -> PathBuf {
    config.join("settings.json")
}

fn failed(path: &Path, error: &io::Error) -> Error {
    Error::new(
        "SETTINGS_IO",
        "Не удалось прочитать или сохранить настройки",
        format!("{}: {error}", path.display()),
        "Проверьте права на папку настроек и свободное место",
    )
}

impl Settings {
    /// Непонятный файл откладывается в сторону, чтобы не потерять его при следующей записи.
    pub fn load(config: &Path) -> Result<(Self, Option<Error>)> {
        let path = file(config);
        let text = match fs::read(&path) {
            Ok(text) => text,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Default::default()),
            Err(e) => return Err(failed(&path, &e)),
        };
        let detail = match serde_json::from_slice::<Self>(&text) {
            Ok(found) if found.schema_version == SCHEMA_VERSION => return Ok((found, None)),
            Ok(found) => format!("schema_version {}", found.schema_version),
            Err(e) => e.to_string(),
        };
        let aside = config.join("settings.invalid.json");
        fs::rename(&path, &aside).map_err(|e| failed(&path, &e))?;
        let notice = Error {
            severity: Severity::Warning,
            ..Error::new(
                "SETTINGS_INVALID",
                "Файл настроек не прочитан, действуют стандартные настройки",
                format!("{}: {detail}", aside.display()),
                "Профили и моды не затронуты. Прежний файл сохранён рядом",
            )
        };
        Ok((Self::default(), Some(notice)))
    }

    pub fn save(&self, config: &Path) -> Result<()> {
        let path = file(config);
        let draft = path.with_extension("json.tmp");
        let text = serde_json::to_vec_pretty(self).expect("в настройках только простые поля");
        fs::write(&draft, text)
            .and_then(|()| fs::rename(&draft, &path))
            .map_err(|e| failed(&path, &e))
    }
}
