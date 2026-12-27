//! Локальное рабочее пространство и SQLite. Правила данных — в `er-core`.
mod db;
mod path_blob;
mod workspace;

pub use db::Storage;
pub use workspace::{Locations, Workspace, ensure_space};
