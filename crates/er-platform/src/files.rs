use std::{
    fs,
    io::{self, Read},
    path::{Path, PathBuf},
};

use er_core::{Error, Severity};

use crate::vdf::{self, Value};

/// Больше настоящих файлов Steam на порядки.
const MAX_TEXT: u64 = 16 * 1024 * 1024;

/// Читает обычный файл не больше `max` байт. Канал или устройство не открывает: чтение зависло бы.
pub(crate) fn read(path: &Path, max: u64) -> io::Result<Vec<u8>> {
    let meta = fs::metadata(path)?;
    if !meta.is_file() {
        return Err(io::Error::other("не обычный файл"));
    }
    let mut bytes = Vec::with_capacity(meta.len().min(max) as usize);
    fs::File::open(path)?
        .take(max + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > max {
        return Err(io::ErrorKind::FileTooLarge.into());
    }
    Ok(bytes)
}

/// `None`, если файла нет.
pub(crate) fn read_vdf(path: &Path) -> Result<Option<Value>, String> {
    match read(path, MAX_TEXT) {
        Ok(bytes) => vdf::parse(&bytes)
            .map(Some)
            .map_err(|e| format!("{}: {e}", path.display())),
        Err(e) if is_absent(&e) => Ok(None),
        Err(e) => Err(format!("{}: {e}", path.display())),
    }
}

/// Первая строка небольшого служебного файла.
pub(crate) fn first_line(path: &Path) -> Option<String> {
    let bytes = read(path, MAX_TEXT).ok()?;
    let text = String::from_utf8(bytes).ok()?;
    let line = text.lines().next()?.trim();
    (!line.is_empty()).then(|| line.to_owned())
}

/// Содержимое папки по порядку имён. Отсутствие папки — не ошибка.
pub(crate) fn children(dir: &Path, issues: &mut Vec<Error>) -> Vec<PathBuf> {
    let entries = fs::read_dir(dir)
        .and_then(|entries| {
            entries
                .map(|entry| Ok(entry?.path()))
                .collect::<io::Result<Vec<_>>>()
        })
        .map(|mut paths| {
            paths.sort();
            paths
        });
    match entries {
        Ok(paths) => paths,
        Err(e) if is_absent(&e) => Vec::new(),
        Err(e) => {
            issues.push(warning(
                "FOLDER_UNREADABLE",
                "Не удалось прочитать папку, результат поиска неполный",
                format!("{}: {e}", dir.display()),
                "Проверьте права на папку и подключение диска",
            ));
            Vec::new()
        }
    }
}

pub(crate) fn is_absent(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
    )
}

pub(crate) fn warning(
    code: &'static str,
    message: &'static str,
    detail: impl ToString,
    fix: &'static str,
) -> Error {
    Error {
        severity: Severity::Warning,
        ..Error::new(code, message, detail, fix)
    }
}
