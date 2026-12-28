//! Сверка неизменяемой версии с индексом. Внешние ссылки не открываем.
use er_core::{Error, Issue, ModFile, Result, Sha256};
use serde::Serialize;
use std::{collections::BTreeMap, fs, io, path::Path};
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

fn linked(m: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if m.file_attributes() & 0x400 != 0 {
            return true;
        }
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if m.is_file() && m.nlink() != 1 {
            return true;
        }
    }
    m.is_symlink()
}

/// Не следовать за подменёнными mods/ и mods/<uuid> при сверке, удалении и ремонте.
pub fn check_library_parent(root: &Path) -> Result<()> {
    for dir in root
        .ancestors()
        .skip(1)
        .take(2)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
    {
        match dir.symlink_metadata() {
            Ok(m) if !linked(&m) && m.is_dir() => (),
            Err(e) if e.kind() == io::ErrorKind::NotFound => (),
            _ => return Err(invalid(dir.display())),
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
            if !meta.is_file()
                || linked(&meta)
                || meta.len() != file.size
                || Sha256::read(fs::File::open(&path).map_err(invalid)?).map_err(invalid)?
                    != file.content_hash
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
