//! Локальное рабочее пространство и SQLite. Правила данных — в `er-core`.
mod backup;
mod db;
mod overhaul;
mod path_blob;
mod profiles;
mod save_backups;
mod sessions;
mod workspace;

pub use db::Storage;
pub use profiles::{LoadPoints, ProfileModView, ProfileView, SnapshotView};
pub use save_backups::{SaveBackupRecord, SaveOrigin};
pub use sessions::{ProcessStamp, SessionRecord, SessionStatus};
pub use workspace::{Locations, Workspace, ensure_space};
