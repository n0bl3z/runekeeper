//! Локальное рабочее пространство и SQLite. Правила данных — в `er-core`.
mod backup;
mod db;
mod integrity;
mod overhaul;
mod path_blob;
mod profiles;
mod safe_mode;
mod save_backups;
mod sessions;
mod versions;
mod workspace;
pub use db::Storage;
pub use integrity::{
    Integrity, KeptCopy, KeptOwner, check_dir_chain, check_library_parent, is_link_or_reparse,
    is_safe_dir, kept_copies, remove_dir_bounded, remove_kept, verified_bytes, verify_files,
};
pub use profiles::{LoadPoints, ProfileModView, ProfileView, SnapshotView};
pub use safe_mode::{SafeModeRun, closing_error};
pub use save_backups::{SaveBackupRecord, SaveOrigin};
pub use sessions::{ProcessStamp, SessionRecord, SessionStatus};
pub use versions::{FreedVersion, GameRevision, RemovalPlan, SnapshotRemovalPlan};
pub use workspace::{Locations, Workspace, ensure_space};
