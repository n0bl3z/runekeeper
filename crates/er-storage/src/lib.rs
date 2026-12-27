//! Локальное рабочее пространство и SQLite. Правила данных — в `er-core`.
mod backup;
mod db;
mod path_blob;
mod profiles;
mod workspace;

pub use db::Storage;
pub use profiles::{LoadPoints, ProfileModView, ProfileView, SnapshotView};
pub use workspace::{Locations, Workspace, ensure_space};
