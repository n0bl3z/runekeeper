use std::fmt;

use serde::Serialize;

pub type Result<T, E = Error> = std::result::Result<T, E>;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum Severity {
    Info,
    Warning,
    Blocker,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorAction {
    CreateSeparateProfile,
}

/// Ошибка раздела 4.2. UI выбирает поведение и перевод по `code`, а не по тексту.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Error {
    pub code: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub action: Option<ErrorAction>,
    pub severity: Severity,
    pub message: &'static str,
    /// Технические детали. Могут содержать локальные пути, но не секреты.
    pub detail: String,
    pub fix: &'static str,
}

impl Error {
    /// Блокирующая ошибка. Для других уровней измените `severity`.
    pub fn new(
        code: &'static str,
        message: &'static str,
        detail: impl ToString,
        fix: &'static str,
    ) -> Self {
        Self {
            code,
            action: None,
            severity: Severity::Blocker,
            message,
            detail: detail.to_string(),
            fix,
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {} ({})", self.code, self.message, self.detail)
    }
}

impl std::error::Error for Error {}
