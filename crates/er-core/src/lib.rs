//! Доменные модели и правила. Без БД, Tauri и обращения к файлам.
mod conflict;
mod error;
pub mod managed;
mod mod_path;
mod model;
mod overhaul;
mod profile;
pub use overhaul::*;

pub use conflict::*;
pub use error::{Error, ErrorAction, Result, Severity};
pub use mod_path::{index_files, normalized_key};
pub use model::*;
