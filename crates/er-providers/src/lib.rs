//! Источники модов. Сейчас Local: безопасный импорт ZIP/7z и папок в библиотеку версий.
//! Содержимое архива не запускается, папка игры не используется.
mod archive;
mod import;
mod layout;
pub mod managed;
mod split;

pub use archive::{ArchiveEntry, ArchiveFormat, Limits, Progress, Stage};
pub use import::{
    Cleanup, ImportPreview, ImportRequest, ImportedMod, ModsRequest, Outcome, Target,
    clean_staging, import, import_mods, plan_snapshot_removal, preview, recover, remove_snapshot,
    remove_version, verify_version,
};
pub use layout::{FileHint, Layout, LayoutChoice, Notice, PlannedFile, role as file_role};
pub use split::{Split, SuggestedMod};
