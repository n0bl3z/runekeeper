//! Источники модов. Сейчас только Local: импорт ZIP в библиотеку версий.
//! Содержимое архива не запускается, папка игры не используется.
mod archive;
mod import;
mod layout;
pub mod managed;

pub use archive::{ArchiveEntry, Limits, Progress, Stage};
pub use import::{
    Cleanup, ImportPreview, ImportRequest, Outcome, Target, clean_staging, import, preview,
    recover, remove_version, verify_version,
};
pub use layout::{Layout, LayoutChoice, Notice, PlannedFile, role as file_role};
