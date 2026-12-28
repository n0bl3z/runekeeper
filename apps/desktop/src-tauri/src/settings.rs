//! Настройки приложения в `config/settings.json`. Секретов здесь нет.
use std::{
    fs, io,
    ops::RangeInclusive,
    path::{Path, PathBuf},
};

use er_core::{Error, Result, Severity};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// Что разрешено ИИ-агенту. Каждый уровень включает предыдущие.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentLevel {
    #[default]
    Read,
    Change,
    Launch,
}

/// Управление через ИИ (docs/MCP.md). По умолчанию выключено.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentAccess {
    pub enabled: bool,
    pub level: AgentLevel,
    /// Агент сам подтверждает то, на что обычно соглашается человек в окне.
    pub consent: bool,
}

const SCHEMA_VERSION: u32 = 1;
/// Сколько незакреплённых копий сохранений можно хранить на профиль.
pub const BACKUP_LIMITS: RangeInclusive<usize> = 1..=50;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Settings {
    schema_version: u32,
    pub active_profile: Option<Uuid>,
    /// Поля не было в первых файлах настроек.
    #[serde(default = "default_limit")]
    pub backup_limit: usize,
    #[serde(default)]
    pub agent: AgentAccess,
}

fn default_limit() -> usize {
    er_launch::saves::DEFAULT_RETENTION_LIMIT
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            schema_version: SCHEMA_VERSION,
            active_profile: None,
            backup_limit: default_limit(),
            agent: AgentAccess::default(),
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
            Ok(found) if found.schema_version != SCHEMA_VERSION => {
                format!("schema_version {}", found.schema_version)
            }
            Ok(found) if BACKUP_LIMITS.contains(&found.backup_limit) => return Ok((found, None)),
            Ok(found) => format!("backup_limit {}", found.backup_limit),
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

    /// Очередь на изменение настроек между окном и сервером для ИИ. Снимается вместе с файлом.
    pub fn lock(config: &Path) -> Result<fs::File> {
        let path = config.join("settings.lock");
        let file = fs::File::create(&path).and_then(|file| file.lock().map(|()| file));
        file.map_err(|e| failed(&path, &e))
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
