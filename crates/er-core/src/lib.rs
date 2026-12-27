//! Доменные модели и правила. Без БД, Tauri и обращения к файлам.
mod conflict;
mod error;
mod mod_path;
mod model;
mod profile;

pub use conflict::*;
pub use error::{Error, Result, Severity};
pub use mod_path::{index_files, normalized_key};
pub use model::*;
