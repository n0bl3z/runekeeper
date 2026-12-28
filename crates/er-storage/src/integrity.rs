//! Сверка неизменяемой версии с индексом. Внешние ссылки не открываем.
use er_core::{Error, Issue, ModFile, Result, Sha256};
use serde::Serialize;
use std::{
    collections::BTreeMap,
    fs, io,
    path::{Component, Path, PathBuf},
};
use uuid::Uuid;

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

    // Итеративный обход в обратном порядке без рекурсии и без перехода по симлинкам.
    let mut stack: Vec<(PathBuf, bool)> = vec![(path.to_path_buf(), false)];
    while let Some((dir, visited)) = stack.pop() {
        if visited {
            match fs::remove_dir(&dir) {
                Ok(()) => (),
                Err(e) if e.kind() == io::ErrorKind::NotFound => (),
                Err(e) => return Err(invalid(format!("{}: {e}", dir.display()))),
            }
            continue;
        }
        stack.push((dir.clone(), true));
        let entries = match fs::read_dir(&dir) {
            Ok(entries) => entries,
            Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
            Err(e) => return Err(invalid(format!("{}: {e}", dir.display()))),
        };
        for item in entries {
            let item = item.map_err(|e| invalid(format!("{}: {e}", dir.display())))?;
            let entry_path = item.path();
            let meta = item
                .metadata()
                .map_err(|e| invalid(format!("{}: {e}", entry_path.display())))?;
            if is_link_or_reparse(&meta) {
                #[cfg(windows)]
                let removed = if meta.is_dir() {
                    fs::remove_dir(&entry_path)
                } else {
                    fs::remove_file(&entry_path)
                };
                #[cfg(not(windows))]
                let removed = fs::remove_file(&entry_path);
                match removed {
                    Ok(()) => (),
                    Err(e) if e.kind() == io::ErrorKind::NotFound => (),
                    Err(e) => return Err(invalid(format!("{}: {e}", entry_path.display()))),
                }
            } else if meta.is_dir() {
                stack.push((entry_path, false));
            } else {
                match fs::remove_file(&entry_path) {
                    Ok(()) => (),
                    Err(e) if e.kind() == io::ErrorKind::NotFound => (),
                    Err(e) => return Err(invalid(format!("{}: {e}", entry_path.display()))),
                }
            }
        }
    }
    Ok(())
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
                || Sha256::read(opened).map_err(invalid)? != file.content_hash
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
