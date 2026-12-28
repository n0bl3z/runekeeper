//! Локальное рабочее пространство и SQLite. Правила данных — в `er-core`.
mod agent;
mod backup;
mod db;
mod integrity;
mod overhaul;
mod own_proxy;
mod path_blob;
mod profiles;
mod proxy;
mod safe_mode;
mod save_backups;
mod sessions;
mod versions;
mod workspace;
pub use agent::{AGENT_PLAN_TTL, AgentEntry, AgentRequest};
pub use db::Storage;
pub use integrity::{
    Integrity, KeptCopy, KeptOwner, check_dir_chain, check_library_parent, is_link_or_reparse,
    is_safe_dir, kept_copies, remove_dir_bounded, remove_kept, verified_bytes, verify_files,
};
pub use own_proxy::{
    OwnChanges, OwnFile, OwnProxy, build_own_proxy, check_layout, inspect_own_proxy, list_files,
    remove_own_files, remove_revision, same_name,
};
pub use profiles::{LoadPoints, ProfileModView, ProfileView, SnapshotView};
pub use proxy::ProxySettings;
pub use safe_mode::{SafeModeRun, closing_error};
pub use save_backups::{SaveBackupRecord, SaveOrigin};
pub use sessions::{CloseState, Closing, ProcessStamp, SessionRecord, SessionStatus};
pub use versions::{FreedVersion, GameRevision, RemovalPlan, SnapshotRemovalPlan};
pub use workspace::{Locations, Workspace, ensure_space};
