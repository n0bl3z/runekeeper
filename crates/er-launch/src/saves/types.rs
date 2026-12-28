//! Типы, контракты и обезличивание идентификаторов аккаунтов для `SaveManager`.
use std::{
    ffi::OsStr,
    fmt,
    path::{Component, Path, PathBuf},
    sync::Arc,
};

use er_core::{
    Error, GameInstallation, Profile, ProfileMode, Result, Runtime, RuntimeKind, SavePolicy, Sha256,
};
use er_storage::{SaveBackupRecord, SaveOrigin};
use serde::{Deserialize, Serialize};
use sha2::Digest;
use uuid::Uuid;

/// Число незакреплённых резервных копий на профиль по умолчанию (SPEC, раздел 7).
pub const DEFAULT_RETENTION_LIMIT: usize = 10;

/// Штатное имя ванильного сохранения Elden Ring.
pub const VANILLA_SAVE_NAME: &str = "ER0000.sl2";

/// Имя основного файла сохранения для профиля.
/// Для `Vanilla` — `ER0000.sl2`, для `Modded` — `rk-<uuid>.sl2`, для `SeamlessCoop` — `rk-<uuid>.co2`.
pub fn profile_save_name(profile: &Profile) -> Result<String> {
    profile.validate()?;
    if let Some(base) = profile.overhaul {
        return Err(crate::input::isolation_unverified(base));
    }
    Ok(match profile.mode {
        ProfileMode::Vanilla => VANILLA_SAVE_NAME.to_owned(),
        ProfileMode::Modded => format!("rk-{}.sl2", profile.id.simple()),
        ProfileMode::SeamlessCoop => format!("rk-{}.co2", profile.id.simple()),
    })
}

/// Имя сопутствующего `.bak` файла (ADR 0001: ME3 перенаправляет оба файла).
pub fn companion_bak_name(save_name: &str) -> String {
    format!("{save_name}.bak")
}

/// Обезличенная стабильная ссылка на папку аккаунта (`acct-<16 hex>`).
/// Вычисляется по SHA-256 и безопасна для БД, логов и отчётов.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct AccountRef(String);

impl AccountRef {
    pub(crate) fn from_dir(scope: &str, raw_dir_name: &OsStr) -> Self {
        let mut hasher = sha2::Sha256::new();
        hasher.update(b"runekeeper:account:v1\0");
        hasher.update(scope.as_bytes());
        hasher.update(b"\0");
        hasher.update(os_str_bytes(raw_dir_name));
        let digest = hasher.finalize();
        let mut hex = String::with_capacity(21);
        hex.push_str("acct-");
        for byte in &digest[..8] {
            use fmt::Write;
            let _ = write!(&mut hex, "{byte:02x}");
        }
        Self(hex)
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for AccountRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Источник поиска сохранений. AppID здесь не используется.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SaveLocation {
    /// Wine вне Steam. Даже одноимённые пользователи в разных префиксах независимы.
    WinePrefix(PathBuf),
    /// Linux (Proton): выбранный пользователем prefix, содержащий `drive_c`.
    Prefix(PathBuf),
    /// Windows: каталог `%APPDATA%` выбранного профиля пользователя (внутри ищется `EldenRing`).
    WindowsAppData(PathBuf),
}

impl SaveLocation {
    /// Строит источник поиска из выбранного `Runtime`.
    /// Для Linux требует явно заданный `runtime.prefix_path`; AppID не используется.
    /// Для Windows требует `windows_appdata` (`%APPDATA%` пользователя или временную фикстуру).
    pub fn from_runtime(runtime: &Runtime, windows_appdata: Option<&Path>) -> Result<Self> {
        runtime.validate()?;
        match runtime.kind {
            RuntimeKind::WindowsNative => {
                let path = windows_appdata.ok_or_else(|| {
                    Error::new(
                        "APPDATA_REQUIRED",
                        "Не указана папка профиля пользователя (APPDATA)",
                        "windows_native",
                        "Укажите каталог %APPDATA% для поиска сохранений Elden Ring",
                    )
                })?;
                validate_abs_path(path, "windows_appdata")?;
                Ok(Self::WindowsAppData(path.to_path_buf()))
            }
            RuntimeKind::SteamProton | RuntimeKind::WineCustom | RuntimeKind::ExternalSupported => {
                let prefix = runtime.prefix_path.as_deref().ok_or_else(|| {
                    Error::new(
                        "PREFIX_REQUIRED",
                        "Для поиска сохранений нужен явно выбранный prefix",
                        runtime.kind.as_str(),
                        "Выберите prefix среды запуска (папку с drive_c)",
                    )
                })?;
                validate_abs_path(prefix, "prefix_path")?;
                Ok(if runtime.kind == RuntimeKind::WineCustom {
                    Self::WinePrefix(prefix.to_path_buf())
                } else {
                    Self::Prefix(prefix.to_path_buf())
                })
            }
        }
    }
}

/// Сведения о найденном файле сохранения внутри папки аккаунта.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct DiscoveredSaveFile {
    pub name: String,
    pub size: u64,
    pub modified_at: Option<i64>,
    pub has_bak: bool,
    pub bak_size: Option<u64>,
}

/// Кандидат аккаунта, найденный при поиске. Выбор аккаунта всегда явный.
/// Сырой путь и имя папки аккаунта не попадают в `Debug`, `Display` и `Serialize`.
#[derive(Clone, PartialEq, Eq, Serialize)]
pub struct SaveAccountCandidate {
    pub account_ref: AccountRef,
    pub files: Vec<DiscoveredSaveFile>,
    pub has_vanilla_save: bool,
    pub has_coop_save: bool,
    pub last_modified: Option<i64>,
    pub sync_warnings: Vec<Error>,
    #[serde(skip)]
    pub(crate) save_dir: PathBuf,
    #[serde(skip)]
    pub(crate) raw_dir_name: std::ffi::OsString,
}

impl SaveAccountCandidate {
    /// Фактический путь папки сохранений аккаунта. Только для операций ядра, не для логов/отчётов.
    pub fn save_dir(&self) -> &Path {
        &self.save_dir
    }

    /// Обезличивает путь, заменяя сегмент с идентификатором аккаунта на `account_ref`.
    pub(crate) fn redact_path(&self, path: &Path) -> String {
        redact_os_path(path, &self.raw_dir_name, &self.account_ref)
    }

    /// Обезличивает произвольную строку (например текст системной ошибки).
    pub(crate) fn redact_text(&self, text: &str) -> String {
        let raw_lossy = self.raw_dir_name.to_string_lossy();
        if raw_lossy.is_empty() {
            return text.to_owned();
        }
        text.replace(raw_lossy.as_ref(), self.account_ref.as_str())
    }
}

impl fmt::Debug for SaveAccountCandidate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SaveAccountCandidate")
            .field("account_ref", &self.account_ref)
            .field("files", &self.files)
            .field("has_vanilla_save", &self.has_vanilla_save)
            .field("has_coop_save", &self.has_coop_save)
            .field("last_modified", &self.last_modified)
            .field("sync_warnings", &self.sync_warnings)
            .finish()
    }
}

/// Итог поиска сохранений: список кандидатов и некритичные замечания.
/// Даже при одном кандидате выбор не делается автоматически.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct DiscoveryReport {
    pub candidates: Vec<SaveAccountCandidate>,
    pub warnings: Vec<Error>,
}

/// Состояние игрового процесса для конкретной установки.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum GameProcessState {
    /// Подтверждено, что игра закрыта.
    NotRunning,
    /// Обнаружен активный игровой процесс.
    Running,
    /// Не удалось достоверно проверить, закрыта ли игра.
    Unknown,
}

/// Интерфейс проверки, запущена ли игра. Реализация — `er_launch::GameGuard`.
pub trait GameProcessChecker: Send + Sync {
    fn check_game_process(&self, installation: &GameInstallation) -> Result<GameProcessState>;
}

impl<T: GameProcessChecker + ?Sized> GameProcessChecker for &T {
    fn check_game_process(&self, installation: &GameInstallation) -> Result<GameProcessState> {
        (**self).check_game_process(installation)
    }
}

impl<T: GameProcessChecker + ?Sized> GameProcessChecker for Box<T> {
    fn check_game_process(&self, installation: &GameInstallation) -> Result<GameProcessState> {
        (**self).check_game_process(installation)
    }
}

impl<T: GameProcessChecker + ?Sized> GameProcessChecker for Arc<T> {
    fn check_game_process(&self, installation: &GameInstallation) -> Result<GameProcessState> {
        (**self).check_game_process(installation)
    }
}

/// Интерфейс проверки признаков внешней синхронизации (Steam Cloud, Syncthing, OneDrive и др.).
pub trait ExternalSyncChecker: Send + Sync {
    /// Возвращает `Err` с кодом `EXTERNAL_SYNC_CONFLICT`, если обнаружена активная
    /// синхронизация или конфликт. В `Error::detail` запрещено включать сырой ID аккаунта.
    fn check_sync(
        &self,
        save_dir: &Path,
        target_file: Option<&Path>,
        account_ref: &AccountRef,
    ) -> Result<()>;
}

impl<T: ExternalSyncChecker + ?Sized> ExternalSyncChecker for &T {
    fn check_sync(
        &self,
        save_dir: &Path,
        target_file: Option<&Path>,
        account_ref: &AccountRef,
    ) -> Result<()> {
        (**self).check_sync(save_dir, target_file, account_ref)
    }
}

impl<T: ExternalSyncChecker + ?Sized> ExternalSyncChecker for Box<T> {
    fn check_sync(
        &self,
        save_dir: &Path,
        target_file: Option<&Path>,
        account_ref: &AccountRef,
    ) -> Result<()> {
        (**self).check_sync(save_dir, target_file, account_ref)
    }
}

impl<T: ExternalSyncChecker + ?Sized> ExternalSyncChecker for Arc<T> {
    fn check_sync(
        &self,
        save_dir: &Path,
        target_file: Option<&Path>,
        account_ref: &AccountRef,
    ) -> Result<()> {
        (**self).check_sync(save_dir, target_file, account_ref)
    }
}

/// Безопасное представление копии для UI, логов и отчётов (без локальных путей и сырых ID).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct BackupSummary {
    pub id: Uuid,
    pub profile_id: Uuid,
    /// Имя профиля на момент копирования: сам профиль мог быть удалён.
    pub profile_name: String,
    pub installation_id: Uuid,
    pub account_ref: String,
    pub save_name: String,
    pub source_kind: SaveOrigin,
    pub save_hash: Sha256,
    pub bak_hash: Option<Sha256>,
    pub size: u64,
    pub created_at: i64,
    pub pinned: bool,
    pub label: Option<String>,
}

impl From<&SaveBackupRecord> for BackupSummary {
    fn from(record: &SaveBackupRecord) -> Self {
        Self {
            id: record.id,
            profile_id: record.profile_id,
            profile_name: record.profile_name.clone(),
            installation_id: record.installation_id,
            account_ref: record.account_ref.clone(),
            save_name: record.save_name.clone(),
            source_kind: record.source_kind,
            save_hash: record.save_hash,
            bak_hash: record.bak_hash,
            size: record.size,
            created_at: record.created_at,
            pinned: record.pinned,
            label: record.label.clone(),
        }
    }
}

impl From<SaveBackupRecord> for BackupSummary {
    fn from(record: SaveBackupRecord) -> Self {
        Self::from(&record)
    }
}

/// Итог проверки целостности резервной копии на диске.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct BackupVerification {
    pub backup_id: Uuid,
    pub account_ref: String,
    pub save_name: String,
    pub save_hash: Sha256,
    pub size: u64,
    /// `Some(true)` если `.bak` есть и совпал по хешу; `None` если `.bak` не было при бэкапе.
    pub bak_verified: Option<bool>,
}

/// План ротации резервных копий. Сама ротация выполняется только после явного подтверждения.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct RetentionPlan {
    pub profile_id: Uuid,
    pub keep_unpinned_limit: usize,
    pub keep: Vec<BackupSummary>,
    pub to_delete: Vec<BackupSummary>,
    pub reclaimable_bytes: u64,
}

/// Фактический результат применения `RetentionPlan`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct RetentionOutcome {
    pub profile_id: Uuid,
    pub deleted_ids: Vec<Uuid>,
    /// Копии, которые были закреплены между построением плана и его применением и не удалены.
    pub skipped_pinned_ids: Vec<Uuid>,
    pub freed_bytes: u64,
}

/// Отчёт о восстановлении резервной копии в профиль.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct RestoreReport {
    pub restored_backup: BackupSummary,
    pub pre_restore_backup: Option<BackupSummary>,
    pub target_profile_id: Uuid,
    pub target_save_name: String,
    pub account_ref: String,
    pub verified_hash: Sha256,
    pub verified_bak_hash: Option<Sha256>,
    pub warnings: Vec<Error>,
}

/// Состояние изоляции сохранения профиля в выбранном аккаунте.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum IsolationState {
    /// Профиль Vanilla использует штатный `ER0000.sl2`.
    Vanilla,
    /// Отдельный файл сохранения профиля уже создан.
    IsolatedReady,
    /// Отдельного файла ещё нет, но есть ванильный `ER0000.sl2`:
    /// при первом запуске ME3 скопирует его; нужны подтверждение и бэкап.
    NeedsFirstCopy,
    /// В аккаунте нет ни отдельного, ни ванильного файла: игра создаст новый сейв.
    IsolatedFresh,
}

/// Отчёт проверки изоляции сохранения для профиля и выбранного аккаунта.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct IsolationReport {
    pub profile_id: Uuid,
    pub mode: ProfileMode,
    pub save_policy: SavePolicy,
    pub account_ref: AccountRef,
    pub target_save_name: String,
    pub companion_bak_name: String,
    pub state: IsolationState,
    pub target_exists: bool,
    pub target_bak_exists: bool,
    pub vanilla_exists: bool,
    pub warnings: Vec<Error>,
}

/// Отчёт о явном копировании ванильного сохранения в изолированный модовый профиль.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct CopyToProfileReport {
    pub target_profile_id: Uuid,
    pub account_ref: AccountRef,
    pub source_save_name: String,
    pub target_save_name: String,
    pub save_hash: Sha256,
    pub bak_hash: Option<Sha256>,
    pub size: u64,
    pub warnings: Vec<Error>,
}

pub(crate) fn validate_abs_path(path: &Path, field: &str) -> Result<()> {
    if !path.is_absolute() || path.components().any(|c| c == Component::ParentDir) {
        return Err(Error::new(
            "INVALID_PATH",
            "Нужен абсолютный путь без переходов ..",
            format!("{field}: {}", path.display()),
            "Укажите полный путь",
        ));
    }
    Ok(())
}

pub(crate) fn redact_os_path(
    path: &Path,
    raw_dir_name: &OsStr,
    account_ref: &AccountRef,
) -> String {
    let mut parts = Vec::new();
    for comp in path.components() {
        match comp {
            Component::Normal(name) if name == raw_dir_name => {
                parts.push(account_ref.as_str().to_owned());
            }
            other => {
                let text = other.as_os_str().to_string_lossy();
                let raw_lossy = raw_dir_name.to_string_lossy();
                if !raw_lossy.is_empty() && text.contains(raw_lossy.as_ref()) {
                    parts.push(text.replace(raw_lossy.as_ref(), account_ref.as_str()));
                } else {
                    parts.push(text.into_owned());
                }
            }
        }
    }
    if parts.is_empty() {
        return account_ref.as_str().to_owned();
    }
    let mut out = String::new();
    for (idx, part) in parts.iter().enumerate() {
        if idx > 0 && !out.ends_with('/') && !out.ends_with('\\') {
            out.push('/');
        }
        out.push_str(part);
    }
    out
}

#[cfg(unix)]
fn os_str_bytes(s: &OsStr) -> Vec<u8> {
    use std::os::unix::ffi::OsStrExt;
    s.as_bytes().to_vec()
}

#[cfg(windows)]
fn os_str_bytes(s: &OsStr) -> Vec<u8> {
    use std::os::windows::ffi::OsStrExt;
    s.encode_wide().flat_map(u16::to_le_bytes).collect()
}
