//! Локальное рабочее пространство и SQLite. Правила данных — в `er-core`.
mod db;
mod path_blob;
mod save_backups;
mod workspace;

pub use db::Storage;
pub use save_backups::{SaveBackupRecord, SaveOrigin};
pub use workspace::{Locations, Workspace, ensure_space};
