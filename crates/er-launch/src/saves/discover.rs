//! Поиск кандидатов аккаунтов сохранений и проверка признаков внешней синхронизации.
use std::{
    ffi::OsStr,
    fs::{self, File, TryLockError},
    path::{Path, PathBuf},
    time::UNIX_EPOCH,
};

use er_core::{Error, Result, Severity};

use crate::saves::types::{
    AccountRef, DiscoveredSaveFile, DiscoveryReport, ExternalSyncChecker, SaveAccountCandidate,
    SaveLocation, VANILLA_SAVE_NAME, companion_bak_name, validate_abs_path,
};

/// Префикс собственных временных файлов подготовки замены (не считается внешней синхронизацией).
pub(crate) const STAGE_PREFIX: &str = ".rk-stage-";
/// Верхние 32 бита индивидуального SteamID64 (Universe=1, Type=1, Instance=1).
const STEAM_ID64_PREFIX: u64 = 0x0110_0001;
const ELDEN_RING_APP_ID: &str = "1245620";

/// Файловая проверка признаков внешней синхронизации (Steam Cloud, Syncthing, OneDrive и др.).
#[derive(Clone, Debug, Default)]
pub struct FsSyncChecker {
    /// Необязательные явные пути к файлам `remotecache.vdf` для проверки `syncstate`.
    remotecache_files: Vec<PathBuf>,
    /// Корень клиента Steam для поиска `userdata/<steam3>/1245620/remotecache.vdf`.
    steam_dir: Option<PathBuf>,
}

impl FsSyncChecker {
    pub fn new() -> Self {
        Self::default()
    }

    /// Добавляет явные файлы `remotecache.vdf` (например, из фикстуры или userdata Steam).
    pub fn with_remotecache_files(remotecache_files: Vec<PathBuf>) -> Self {
        Self {
            remotecache_files,
            steam_dir: None,
        }
    }

    /// Проверяет `userdata/<steam3>/1245620/remotecache.vdf` в указанном клиенте Steam.
    pub fn with_steam_dir(steam_dir: Option<PathBuf>) -> Self {
        Self {
            remotecache_files: Vec::new(),
            steam_dir,
        }
    }
}

/// Путь к `remotecache.vdf` конкретного аккаунта Steam в `<steam_dir>/userdata/<steam3>/1245620/`.
pub(crate) fn steam_remotecache_path(steam_dir: &Path, save_dir: &Path) -> Option<PathBuf> {
    let raw = save_dir.file_name()?.to_str()?;
    let id64: u64 = raw.parse().ok()?;
    if (id64 >> 32) != STEAM_ID64_PREFIX {
        return None;
    }
    let steam3 = (id64 & 0xffff_ffff) as u32;
    Some(
        steam_dir
            .join("userdata")
            .join(steam3.to_string())
            .join(ELDEN_RING_APP_ID)
            .join("remotecache.vdf"),
    )
}

/// Проверяет `remotecache.vdf` аккаунта в папке Steam, если такой файл существует.
pub(crate) fn check_steam_remotecache(
    steam_dir: &Path,
    save_dir: &Path,
    account_ref: &AccountRef,
) -> Result<()> {
    if let Some(path) = steam_remotecache_path(steam_dir, save_dir)
        && path.is_file()
    {
        check_remotecache_vdf(&path, account_ref)?;
    }
    Ok(())
}

impl ExternalSyncChecker for FsSyncChecker {
    fn check_sync(
        &self,
        save_dir: &Path,
        target_file: Option<&Path>,
        account_ref: &AccountRef,
    ) -> Result<()> {
        scan_dir_for_sync_markers(save_dir, account_ref)?;
        if let Some(parent) = save_dir.parent() {
            scan_dir_for_conflict_only(parent, account_ref)?;
        }
        // Если remotecache.vdf лежит рядом (в папке сейвов или родительской) либо передан явно.
        for candidate in [
            Some(save_dir.join("remotecache.vdf")),
            save_dir.parent().map(|p| p.join("remotecache.vdf")),
        ]
        .into_iter()
        .flatten()
        {
            if candidate.is_file() {
                check_remotecache_vdf(&candidate, account_ref)?;
            }
        }
        for path in &self.remotecache_files {
            if path.is_file() {
                check_remotecache_vdf(path, account_ref)?;
            }
        }
        if let Some(steam_dir) = &self.steam_dir {
            check_steam_remotecache(steam_dir, save_dir, account_ref)?;
        }
        if let Some(file) = target_file
            && file.is_file()
        {
            check_file_unlocked(file, account_ref)?;
        }
        Ok(())
    }
}

/// Ищет папки аккаунтов Elden Ring в выбранном prefix (Linux) или `%APPDATA%` (Windows).
/// AppID не используется. Выбор аккаунта всегда остаётся за пользователем.
pub(crate) fn discover_accounts(
    location: &SaveLocation,
    sync_checker: &dyn ExternalSyncChecker,
) -> Result<DiscoveryReport> {
    let mut warnings = Vec::new();
    let elden_roots = resolve_elden_ring_roots(location, &mut warnings)?;
    let mut candidates = Vec::new();

    for (scope, root) in elden_roots {
        let mut entries = read_dir_sorted(&root, &mut warnings)?;
        entries.sort_by(|a, b| a.file_name().cmp(&b.file_name()));

        for entry_path in entries {
            let Some(raw_name) = entry_path.file_name() else {
                continue;
            };
            let meta = match fs::symlink_metadata(&entry_path) {
                Ok(m) => m,
                Err(_) => continue,
            };
            if meta.file_type().is_symlink() {
                let redacted_ref = AccountRef::from_dir(&scope, raw_name);
                warnings.push(warning(
                    "SAVE_SYMLINK_SKIPPED",
                    "Символическая ссылка в папке сохранений пропущена",
                    redacted_ref.as_str(),
                    "Используйте обычную папку сохранений без символических ссылок",
                ));
                continue;
            }
            if !meta.is_dir() {
                continue;
            }

            let account_ref = AccountRef::from_dir(&scope, raw_name);
            let mut files = collect_save_files(&entry_path, &account_ref, &mut warnings);
            files.sort_by(|a, b| a.name.cmp(&b.name));

            let has_vanilla_save = files
                .iter()
                .any(|f| f.name.eq_ignore_ascii_case(VANILLA_SAVE_NAME));
            let has_coop_save = files
                .iter()
                .any(|f| f.name.to_ascii_lowercase().ends_with(".co2"));
            let last_modified = files.iter().filter_map(|f| f.modified_at).max();

            let mut sync_warnings = Vec::new();
            if let Err(mut err) = sync_checker.check_sync(&entry_path, None, &account_ref) {
                err.severity = Severity::Warning;
                sync_warnings.push(err);
            }

            tracing::debug!(
                account_ref = %account_ref,
                file_count = files.len(),
                has_vanilla = has_vanilla_save,
                has_coop = has_coop_save,
                sync_warnings = sync_warnings.len(),
                "обнаружен кандидат аккаунта сохранений"
            );

            let raw_dir_name = raw_name.to_os_string();
            candidates.push(SaveAccountCandidate {
                account_ref,
                files,
                has_vanilla_save,
                has_coop_save,
                last_modified,
                sync_warnings,
                save_dir: entry_path,
                raw_dir_name,
            });
        }
    }

    candidates.sort_by(|a, b| a.account_ref.cmp(&b.account_ref));
    Ok(DiscoveryReport {
        candidates,
        warnings,
    })
}

fn resolve_elden_ring_roots(
    location: &SaveLocation,
    warnings: &mut Vec<Error>,
) -> Result<Vec<(String, PathBuf)>> {
    match location {
        SaveLocation::WindowsAppData(appdata) => {
            validate_abs_path(appdata, "windows_appdata")?;
            if !appdata.is_dir() {
                return Err(Error::new(
                    "APPDATA_NOT_FOUND",
                    "Папка APPDATA пользователя не найдена",
                    appdata.display(),
                    "Проверьте путь к профилю пользователя Windows",
                ));
            }
            let Some(er_dir) = find_child_dir_ci(appdata, "EldenRing", warnings) else {
                if !warnings
                    .iter()
                    .any(|w| matches!(w.code, "SAVE_SYMLINK_SKIPPED" | "SAVE_DIR_UNREADABLE"))
                {
                    warnings.push(warning(
                        "SAVE_ROOT_NOT_FOUND",
                        "Папка EldenRing в APPDATA ещё не создана",
                        "EldenRing",
                        "Запустите игру хотя бы один раз или выберите другую папку",
                    ));
                }
                return Ok(Vec::new());
            };
            Ok(vec![("windows-appdata".to_owned(), er_dir)])
        }
        SaveLocation::Prefix(prefix) | SaveLocation::WinePrefix(prefix) => {
            validate_abs_path(prefix, "prefix_path")?;
            let Some(drive_c) = find_child_dir_ci(prefix, "drive_c", warnings) else {
                return Err(Error::new(
                    "PREFIX_NOT_FOUND",
                    "Выбранная папка не является корректным prefix (нет drive_c)",
                    prefix.display(),
                    "Выберите существующий prefix Proton или Wine с папкой drive_c",
                ));
            };
            let Some(users_dir) = find_child_dir_ci(&drive_c, "users", warnings) else {
                if !warnings
                    .iter()
                    .any(|w| matches!(w.code, "SAVE_SYMLINK_SKIPPED" | "SAVE_DIR_UNREADABLE"))
                {
                    warnings.push(warning(
                        "SAVE_ROOT_NOT_FOUND",
                        "В выбранном prefix нет папки users",
                        "drive_c/users",
                        "Проверьте, что prefix инициализирован",
                    ));
                }
                return Ok(Vec::new());
            };
            let mut roots = Vec::new();
            for user_dir in read_dir_sorted(&users_dir, warnings)? {
                let Ok(meta) = fs::symlink_metadata(&user_dir) else {
                    continue;
                };
                if meta.file_type().is_symlink() {
                    if user_dir.is_dir() {
                        warnings.push(warning(
                            "SAVE_SYMLINK_SKIPPED",
                            "Символическая ссылка в папке сохранений пропущена",
                            "drive_c/users",
                            "Используйте обычную папку сохранений без символических ссылок",
                        ));
                    }
                    continue;
                }
                if !meta.is_dir() {
                    continue;
                }
                let Some(appdata) = find_child_dir_ci(&user_dir, "AppData", warnings) else {
                    continue;
                };
                let Some(roaming) = find_child_dir_ci(&appdata, "Roaming", warnings) else {
                    continue;
                };
                let Some(er_dir) = find_child_dir_ci(&roaming, "EldenRing", warnings) else {
                    continue;
                };
                let user_name = user_dir
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                let scope = if matches!(location, SaveLocation::WinePrefix(_)) {
                    let id = er_core::Sha256::of(prefix.as_os_str().as_encoded_bytes());
                    format!("wine:{id}:{user_name}")
                } else {
                    format!("prefix-user:{user_name}")
                };
                roots.push((scope, er_dir));
            }
            Ok(roots)
        }
    }
}

fn find_child_dir_ci(parent: &Path, expected: &str, warnings: &mut Vec<Error>) -> Option<PathBuf> {
    let direct = parent.join(expected);
    match fs::symlink_metadata(&direct) {
        Ok(meta) if meta.file_type().is_symlink() => {
            warnings.push(warning(
                "SAVE_SYMLINK_SKIPPED",
                "Символическая ссылка на папку сохранений пропущена",
                expected,
                "Используйте обычную папку сохранений без символических ссылок",
            ));
            return None;
        }
        Ok(meta) if meta.is_dir() => return Some(direct),
        Ok(_) => {}
        Err(e)
            if !matches!(
                e.kind(),
                std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory
            ) =>
        {
            warnings.push(warning(
                "SAVE_DIR_UNREADABLE",
                "Не удалось прочитать каталог при поиске сохранений",
                format!("{expected}: {}", e.kind()),
                "Проверьте права доступа к папке сохранений",
            ));
            return None;
        }
        Err(_) => {}
    }
    let entries = match fs::read_dir(parent) {
        Ok(it) => it,
        Err(e) => {
            if !matches!(
                e.kind(),
                std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory
            ) {
                warnings.push(warning(
                    "SAVE_DIR_UNREADABLE",
                    "Не удалось прочитать каталог при поиске сохранений",
                    format!("{expected}: {}", e.kind()),
                    "Проверьте права доступа к папке сохранений",
                ));
            }
            return None;
        }
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        if name.to_string_lossy().eq_ignore_ascii_case(expected) {
            let path = entry.path();
            if let Ok(meta) = fs::symlink_metadata(&path) {
                if meta.file_type().is_symlink() {
                    warnings.push(warning(
                        "SAVE_SYMLINK_SKIPPED",
                        "Символическая ссылка на папку сохранений пропущена",
                        expected,
                        "Используйте обычную папку сохранений без символических ссылок",
                    ));
                    return None;
                }
                if meta.is_dir() {
                    return Some(path);
                }
            }
        }
    }
    None
}

fn read_dir_sorted(dir: &Path, warnings: &mut Vec<Error>) -> Result<Vec<PathBuf>> {
    let entries = match fs::read_dir(dir) {
        Ok(it) => it,
        Err(e) => {
            warnings.push(warning(
                "SAVE_DIR_UNREADABLE",
                "Не удалось прочитать каталог при поиске сохранений",
                e.kind().to_string(),
                "Проверьте права доступа к папке сохранений",
            ));
            return Ok(Vec::new());
        }
    };
    let mut out = Vec::new();
    for entry in entries.flatten() {
        out.push(entry.path());
    }
    out.sort();
    Ok(out)
}

fn collect_save_files(
    account_dir: &Path,
    account_ref: &AccountRef,
    warnings: &mut Vec<Error>,
) -> Vec<DiscoveredSaveFile> {
    let Ok(entries) = fs::read_dir(account_dir) else {
        warnings.push(warning(
            "SAVE_DIR_UNREADABLE",
            "Не удалось прочитать папку аккаунта",
            account_ref.as_str(),
            "Проверьте права доступа к папке сохранений",
        ));
        return Vec::new();
    };
    let mut files = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if meta.file_type().is_symlink() || !meta.is_file() {
            continue;
        }
        let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        if !is_primary_save_filename(&name) {
            continue;
        }
        let bak_path = account_dir.join(companion_bak_name(&name));
        let bak_meta = fs::symlink_metadata(&bak_path)
            .ok()
            .filter(|m| !m.file_type().is_symlink() && m.is_file());
        let modified_at = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_secs() as i64);

        files.push(DiscoveredSaveFile {
            name,
            size: meta.len(),
            modified_at,
            has_bak: bak_meta.is_some(),
            bak_size: bak_meta.map(|m| m.len()),
        });
    }
    files
}

fn is_primary_save_filename(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    (lower.ends_with(".sl2") || lower.ends_with(".co2")) && !lower.starts_with(STAGE_PREFIX)
}

fn scan_dir_for_sync_markers(dir: &Path, account_ref: &AccountRef) -> Result<()> {
    let entries = match fs::read_dir(dir) {
        Ok(it) => it,
        Err(e) => {
            return Err(Error::new(
                "SAVE_IO_ERROR",
                "Не удалось проверить папку сохранений на внешнюю синхронизацию",
                format!("{account_ref}: {}", e.kind()),
                "Проверьте права доступа к папке сохранений",
            ));
        }
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        if let Some(reason) = classify_sync_marker(&name, true) {
            return Err(sync_conflict_error(account_ref, reason));
        }
    }
    Ok(())
}

fn scan_dir_for_conflict_only(dir: &Path, account_ref: &AccountRef) -> Result<()> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Ok(());
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        if let Some(reason) = classify_sync_marker(&name, false) {
            return Err(sync_conflict_error(account_ref, reason));
        }
    }
    Ok(())
}

fn classify_sync_marker(name: &OsStr, include_temp_files: bool) -> Option<&'static str> {
    let lower = name.to_string_lossy().to_ascii_lowercase();
    if lower.starts_with(STAGE_PREFIX) {
        return None;
    }
    if lower.contains("conflict") {
        return Some("обнаружен файл конфликта синхронизации");
    }
    if !include_temp_files {
        return None;
    }
    if lower.starts_with(".syncthing.")
        || lower.starts_with("~$")
        || lower.starts_with(".cloudsync")
    {
        return Some("обнаружен служебный файл активной внешней синхронизации");
    }
    for ext in [
        ".tmp",
        ".part",
        ".crdownload",
        ".downloading",
        ".uploading",
        ".sync",
        ".syncing",
        ".cloud",
    ] {
        if lower.ends_with(ext) {
            return Some("обнаружен временный файл активной синхронизации");
        }
    }
    None
}

/// Проверяет Valve `remotecache.vdf`: любой `syncstate` != `"1"` означает активную
/// синхронизацию или конфликт Steam Cloud (2 — pending upload, 3 — pending download, 4 — conflict).
fn check_remotecache_vdf(path: &Path, account_ref: &AccountRef) -> Result<()> {
    let content = fs::read_to_string(path).map_err(|e| {
        Error::new(
            "EXTERNAL_SYNC_CONFLICT",
            "Не удалось прочитать метаданные Steam Cloud (remotecache.vdf)",
            format!("{account_ref}: {}", e.kind()),
            "Дождитесь завершения синхронизации Steam Cloud и повторите",
        )
    })?;
    for line in content.lines() {
        let tokens = extract_quoted_tokens(line);
        if tokens.len() >= 2 {
            let key = tokens[0].to_ascii_lowercase();
            let val = tokens[1];
            if key == "syncstate" && val != "1" {
                return Err(sync_conflict_error(
                    account_ref,
                    &format!(
                        "Steam Cloud syncstate={val} (синхронизация не завершена или конфликт)"
                    ),
                ));
            }
            if key == "conflict" && val != "0" && !val.is_empty() {
                return Err(sync_conflict_error(
                    account_ref,
                    "Steam Cloud сообщает о конфликте синхронизации",
                ));
            }
        }
    }
    Ok(())
}

fn extract_quoted_tokens(line: &str) -> Vec<&str> {
    let mut tokens = Vec::new();
    let mut rest = line;
    while let Some(start) = rest.find('"') {
        rest = &rest[start + 1..];
        let Some(end) = rest.find('"') else {
            break;
        };
        tokens.push(&rest[..end]);
        rest = &rest[end + 1..];
    }
    tokens
}

fn check_file_unlocked(path: &Path, account_ref: &AccountRef) -> Result<()> {
    let file = File::open(path).map_err(|e| {
        Error::new(
            "EXTERNAL_SYNC_CONFLICT",
            "Файл сохранения занят другим процессом или недоступен",
            format!("{account_ref}: {}", e.kind()),
            "Закройте игру и клиенты облачной синхронизации и повторите",
        )
    })?;
    match file.try_lock_shared() {
        Ok(()) => {
            let _ = file.unlock();
            Ok(())
        }
        Err(TryLockError::WouldBlock) => Err(sync_conflict_error(
            account_ref,
            "файл сохранения заблокирован другим процессом",
        )),
        Err(TryLockError::Error(e)) => Err(Error::new(
            "EXTERNAL_SYNC_CONFLICT",
            "Не удалось проверить блокировку файла сохранения",
            format!("{account_ref}: {}", e.kind()),
            "Закройте игру и внешние сервисы синхронизации и повторите",
        )),
    }
}

fn sync_conflict_error(account_ref: &AccountRef, reason: &str) -> Error {
    Error::new(
        "EXTERNAL_SYNC_CONFLICT",
        "Обнаружены признаки внешней синхронизации или конфликта Steam Cloud",
        format!("{account_ref}: {reason}"),
        "Дождитесь окончания синхронизации, разрешите конфликт вручную и повторите",
    )
}

fn warning(
    code: &'static str,
    message: &'static str,
    detail: impl ToString,
    fix: &'static str,
) -> Error {
    let mut err = Error::new(code, message, detail, fix);
    err.severity = Severity::Warning;
    err
}
