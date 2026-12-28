//! B05 (часть 1): управление сохранениями Elden Ring (`SaveManager`, разделы 4.2 и 7 SPEC).
//!
//! Обеспечивает поиск аккаунтов-кандидатов без привязки к AppID, резервное копирование с SHA-256
//! и проверкой после записи, ротацию с показом плана удаления, атомарное восстановление с защитой
//! от работающей игры/внешней синхронизации/меняющегося файла, изоляцию сохранений по профилям
//! и обезличивание идентификаторов аккаунтов в логах и отчётах.

mod discover;
mod ops;
mod types;

pub use discover::FsSyncChecker;
pub use ops::SaveManager;
pub use types::{
    AccountRef, BackupSummary, BackupVerification, CopyToProfileReport, DEFAULT_RETENTION_LIMIT,
    DiscoveredSaveFile, DiscoveryReport, ExternalSyncChecker, GameProcessChecker, GameProcessState,
    IsolationReport, IsolationState, RestoreReport, RetentionOutcome, RetentionPlan,
    SaveAccountCandidate, SaveLocation, VANILLA_SAVE_NAME, companion_bak_name, profile_save_name,
};

/// Поиск для сортировки префиксов. Имена пользователей и аккаунтов наружу не передаются.
pub fn has_saves(prefix: &std::path::Path) -> bool {
    discover::discover_accounts(
        &SaveLocation::Prefix(prefix.to_owned()),
        &FsSyncChecker::new(),
    )
    .is_ok_and(|report| report.candidates.iter().any(|c| !c.files.is_empty()))
}

impl<'a, G: GameProcessChecker> SaveManager<'a, G, FsSyncChecker> {
    /// Создаёт `SaveManager` со стандартной файловой проверкой внешней синхронизации.
    pub fn new(
        workspace: &'a er_storage::Workspace,
        db: &'a er_storage::Storage,
        game_checker: G,
    ) -> Self {
        Self::with_sync_checker(workspace, db, game_checker, FsSyncChecker::new())
    }
}

#[cfg(test)]
mod tests;
