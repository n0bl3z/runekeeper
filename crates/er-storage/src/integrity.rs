//! Сверка неизменяемой версии с индексом. Внешние ссылки не открываем.
use er_core::{Error, Issue, ModFile, Result, Sha256};
use serde::Serialize;
use std::{
    collections::BTreeMap,
    fs, io,
    path::{Component, Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    time::UNIX_EPOCH,
};
use uuid::Uuid;

use crate::Workspace;

static VERIFIED: AtomicU64 = AtomicU64::new(0);

/// Сколько байтов сверки прочитали с начала процесса. Ход одной сверки — разница двух значений.
// shortcut: счётчик общий, одновременные сверки ускоряют показ хода друг друга; свой нужен, если их станет много.
pub fn verified_bytes() -> u64 {
    VERIFIED.load(Ordering::Relaxed)
}

struct Counted(fs::File);

impl io::Read for Counted {
    fn read(&mut self, block: &mut [u8]) -> io::Result<usize> {
        let n = self.0.read(block)?;
        VERIFIED.fetch_add(n as u64, Ordering::Relaxed);
        Ok(n)
    }
}

#[derive(Debug, Default, Clone, Eq, PartialEq, Serialize)]
pub struct Integrity {
    pub missing: Vec<String>,
    pub changed: Vec<String>,
    pub extra: Vec<String>,
}

impl Integrity {
    pub fn intact(&self) -> bool {
        self.missing.is_empty() && self.changed.is_empty() && self.extra.is_empty()
    }

    pub fn issue(self, mod_id: Uuid) -> Option<Issue> {
        if self.intact() {
            return None;
        }
        Some(Issue {
            error: Error::new(
                "MOD_FILES_DAMAGED",
                "Содержимое версии отличается от индекса",
                format!(
                    "Нет файлов: {}, изменено: {}, лишних: {}",
                    self.missing.len(),
                    self.changed.len(),
                    self.extra.len()
                ),
                "Повторите импорт исходного архива",
            ),
            mod_ids: vec![mod_id],
            files: self
                .missing
                .into_iter()
                .chain(self.changed)
                .chain(self.extra)
                .collect(),
        })
    }
}

fn invalid(detail: impl ToString) -> Error {
    Error::new(
        "LIBRARY_UNREADABLE",
        "Не удалось проверить библиотеку",
        detail,
        "Проверьте подключение диска, права и отсутствие ссылок",
    )
}

/// Симлинк или Windows reparse point (junction / symlink).
pub fn is_link_or_reparse(m: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if m.file_attributes() & 0x400 != 0 {
            return true;
        }
    }
    m.is_symlink()
}

fn linked(m: &fs::Metadata) -> bool {
    if is_link_or_reparse(m) {
        return true;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if m.is_file() && m.nlink() != 1 {
            return true;
        }
    }
    false
}

/// Настоящий каталог без симлинков и Windows junction/reparse point.
pub fn is_safe_dir(m: &fs::Metadata) -> bool {
    m.is_dir() && !linked(m)
}

/// Проверяет, что `depth` родительских каталогов над `root` — настоящие каталоги без ссылок.
pub fn check_dir_chain(root: &Path, depth: usize) -> Result<()> {
    for dir in root
        .ancestors()
        .skip(1)
        .take(depth)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
    {
        match dir.symlink_metadata() {
            Ok(m) if is_safe_dir(&m) => (),
            Err(e) if e.kind() == io::ErrorKind::NotFound => (),
            _ => return Err(invalid(dir.display())),
        }
    }
    Ok(())
}

/// Не следовать за подменёнными mods/ и mods/<uuid> при сверке, удалении и ремонте.
pub fn check_library_parent(root: &Path) -> Result<()> {
    check_dir_chain(root, 2)
}

/// Удаляет каталог целиком, не выходя за пределы `allowed_parent` и не следуя по симлинкам.
/// Симлинки внутри удаляемого дерева снимаются как ссылки без обхода их цели.
/// Если сам `path` или любой каталог между `allowed_parent` и `path` — ссылка, возвращает ошибку.
pub fn remove_dir_bounded(path: &Path, allowed_parent: &Path) -> Result<()> {
    let relative = path
        .strip_prefix(allowed_parent)
        .map_err(|_| invalid(path.display()))?;
    let mut segments = Vec::new();
    for component in relative.components() {
        match component {
            Component::Normal(seg) => segments.push(seg),
            _ => return Err(invalid(path.display())),
        }
    }
    if segments.is_empty() {
        return Err(invalid(path.display()));
    }
    match allowed_parent.symlink_metadata() {
        Ok(m) if is_safe_dir(&m) => (),
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        _ => return Err(invalid(allowed_parent.display())),
    }
    let mut cursor = allowed_parent.to_path_buf();
    for seg in segments {
        cursor.push(seg);
        match cursor.symlink_metadata() {
            Ok(m) if is_safe_dir(&m) => (),
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
            _ => return Err(invalid(cursor.display())),
        }
    }

    // std держит открытые папки и не идёт по ссылке, даже если папку подменили во время обхода.
    // Обход по путям такой гонки не выдерживает.
    match fs::remove_dir_all(path) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => {
            Err(invalid(format!("{}: {e}", path.display())))
        }
        _ => Ok(()),
    }
}

/// Чья копия сохранена.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeptOwner {
    /// `staging/damaged-<версия>-*`: повреждённая папка, которую заменил ремонт.
    Version(Uuid),
    /// `profiles/<профиль>/changed-config-*`: настройки с чужими правками.
    Profile(Uuid),
}

/// Папка, которую программа отложила, чтобы не стереть чужие файлы.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeptCopy {
    /// Из имени папки, поэтому не меняется между списками.
    pub id: Uuid,
    pub path: PathBuf,
    pub owner: KeptOwner,
    pub size: u64,
    /// Время последнего изменения папки, секунды Unix.
    pub modified: i64,
}

fn dirs(parent: &Path) -> Result<Vec<(PathBuf, String)>> {
    let mut found = vec![];
    let items = match parent.read_dir() {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(found),
        items => items.map_err(|e| invalid(format!("{}: {e}", parent.display())))?,
    };
    for item in items {
        let item = item.map_err(invalid)?;
        if is_safe_dir(&item.metadata().map_err(invalid)?)
            && let Ok(name) = item.file_name().into_string()
        {
            found.push((item.path(), name));
        }
    }
    Ok(found)
}

/// Недоступные вложенные папки в размер не входят: список важнее точного числа.
fn size(dir: &Path) -> u64 {
    let items = dir.read_dir().into_iter().flatten().flatten();
    let sizes = items.map(|item| match item.metadata() {
        Ok(m) if is_safe_dir(&m) => size(&item.path()),
        Ok(m) if m.is_file() => m.len(),
        _ => 0,
    });
    sizes.sum()
}

/// Блокирующая операция. Удаляет такие папки только [`remove_kept`].
pub fn kept_copies(workspace: &Workspace) -> Result<Vec<KeptCopy>> {
    let mut found = vec![];
    for (path, name) in dirs(&workspace.staging_dir())? {
        let id = name
            .strip_prefix("damaged-")
            .and_then(|rest| rest.get(..36));
        if let Some(id) = id.and_then(|id| Uuid::parse_str(id).ok()) {
            found.push((path, KeptOwner::Version(id)));
        }
    }
    for (profile, name) in dirs(&workspace.locations().data.join("profiles"))? {
        let Ok(id) = Uuid::parse_str(&name) else {
            continue;
        };
        for (path, name) in dirs(&profile)? {
            if name.starts_with("changed-config-") {
                found.push((path, KeptOwner::Profile(id)));
            }
        }
    }
    let copy = |(path, owner): (PathBuf, KeptOwner)| {
        let name = path.file_name()?.to_str()?;
        let id = Uuid::parse_str(name.get(name.len().checked_sub(36)?..)?).ok()?;
        let changed = path.metadata().and_then(|m| m.modified()).ok();
        let since = changed.and_then(|at| at.duration_since(UNIX_EPOCH).ok());
        Some(KeptCopy {
            id,
            size: size(&path),
            modified: since.map_or(0, |d| d.as_secs() as i64),
            path,
            owner,
        })
    };
    let mut found: Vec<_> = found.into_iter().filter_map(copy).collect();
    found.sort_by_key(|copy| std::cmp::Reverse(copy.modified));
    Ok(found)
}

/// Удаляет одну копию из списка [`kept_copies`] по решению пользователя.
pub fn remove_kept(copy: &KeptCopy) -> Result<()> {
    let parent = copy
        .path
        .parent()
        .ok_or_else(|| invalid(copy.path.display()))?;
    remove_dir_bounded(&copy.path, parent)
}

/// Блокирующая операция. Путь строится Rust через Workspace::mod_version_dir.
pub fn verify_files(root: &Path, files: &[ModFile]) -> Result<Integrity> {
    check_library_parent(root)?;
    let mut expected: BTreeMap<_, _> = files.iter().map(|f| (f.managed_path.as_str(), f)).collect();
    let mut report = Integrity::default();
    let mut pending = Vec::new();
    match root.symlink_metadata() {
        Ok(m) if m.is_dir() && !linked(&m) => pending.push(root.to_owned()),
        Ok(_) => return Err(invalid(root.display())),
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(invalid(e)),
    }
    while let Some(dir) = pending.pop() {
        for item in dir.read_dir().map_err(invalid)? {
            let item = item.map_err(invalid)?;
            let path = item.path();
            let meta = item.metadata().map_err(invalid)?;
            if meta.is_dir() && !linked(&meta) {
                pending.push(path);
                continue;
            }
            let relative = path.strip_prefix(root).map_err(invalid)?;
            let Some(name) = relative.to_str() else {
                report.extra.push(relative.to_string_lossy().into_owned());
                continue;
            };
            #[cfg(windows)]
            let name: &str = &name.replace('\\', "/");
            let Some(file) = expected.remove(name) else {
                report.extra.push(name.to_owned());
                continue;
            };
            if !meta.is_file() || linked(&meta) || meta.len() != file.size {
                report.changed.push(name.to_owned());
                continue;
            }
            let opened = fs::File::open(&path).map_err(invalid)?;
            let opened_meta = opened.metadata().map_err(invalid)?;
            if !opened_meta.is_file()
                || linked(&opened_meta)
                || opened_meta.len() != file.size
                || Sha256::read(Counted(opened)).map_err(invalid)? != file.content_hash
            {
                report.changed.push(name.to_owned());
            }
        }
    }
    report
        .missing
        .extend(expected.into_keys().map(str::to_owned));
    report.extra.sort();
    report.changed.sort();
    Ok(report)
}
