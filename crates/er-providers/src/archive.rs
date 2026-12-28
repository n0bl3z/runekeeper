//! Чтение ZIP. Каждая запись проверяется до того, как что-либо попадёт на диск.
use std::{
    collections::HashMap,
    fs::{self, File},
    io::{self, BufReader, Read, Seek, Write},
    ops::ControlFlow,
    path::Path,
};

use er_core::{Error, Result, Sha256, normalized_key};
use serde::Serialize;
use sha2::Digest;
use zip::{
    CompressionMethod, ZipReadOptions,
    read::{Config, ZipFileEntry},
    result::ZipError,
    unstable::read::ZipIterable,
};

use crate::layout::PlannedFile;

const CHUNK: usize = 128 * 1024;
const MAX_PATH_BYTES: usize = 512;
const MAX_DEPTH: usize = 32;
/// Предел длины одного имени в файловых системах Linux.
const MAX_NAME_BYTES: usize = 255;

/// Ограничения импорта. Значения по умолчанию рассчитаны на крупные overhaul-моды.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    /// Записей в архиве, включая папки.
    pub max_entries: usize,
    pub max_unpacked: u64,
    /// Во сколько раз содержимое может быть больше архива.
    pub max_ratio: u64,
    /// До этого размера степень сжатия не проверяется.
    pub ratio_from: u64,
    /// Сколько места должно остаться на диске после распаковки.
    pub min_free: u64,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_entries: 100_000,
            max_unpacked: 64 << 30,
            max_ratio: 200,
            ratio_from: 1 << 30,
            min_free: 256 << 20,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Stage {
    Hashing,
    Extracting,
}

/// Байты текущего этапа. Ответ `ControlFlow::Break` отменяет операцию.
#[derive(Clone, Copy, Debug, Serialize)]
pub struct Progress {
    pub stage: Stage,
    pub done: u64,
    pub total: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ArchiveEntry {
    pub path: String,
    /// Объявленный размер. При распаковке сверяется с фактическим.
    pub size: u64,
}

pub(crate) struct Archive {
    zip: ZipIterable<BufReader<File>>,
    pub hash: Sha256,
    pub size: u64,
    pub files: Vec<ArchiveEntry>,
}

impl Archive {
    /// Считает хеш и проверяет оглавление. Содержимое файлов не распаковывает.
    pub fn open(
        path: &Path,
        limits: &Limits,
        progress: &mut dyn FnMut(Progress) -> ControlFlow<()>,
    ) -> Result<Self> {
        let unreadable = |e: &dyn ToString| {
            Error::new(
                "ARCHIVE_UNREADABLE",
                "Не удалось открыть архив",
                format!("{}: {}", path.display(), e.to_string()),
                "Проверьте, что файл существует и доступен для чтения",
            )
        };
        // До открытия: чтение FIFO повисло бы.
        if !fs::metadata(path).map_err(|e| unreadable(&e))?.is_file() {
            return Err(unreadable(&"это не файл"));
        }
        let mut file = File::open(path).map_err(|e| unreadable(&e))?;
        let size = file.metadata().map_err(|e| unreadable(&e))?.len();

        let mut hasher = sha2::Sha256::new();
        let mut buffer = vec![0; CHUNK];
        let mut done = 0;
        loop {
            report(progress, Stage::Hashing, done, size)?;
            let n = read(&mut file, &mut buffer).map_err(|e| unreadable(&e))?;
            if n == 0 {
                break;
            }
            if done == 0
                && [&b"7z\xBC\xAF"[..], b"Rar!"]
                    .iter()
                    .any(|m| buffer.starts_with(m))
            {
                return Err(unsupported("7z / RAR"));
            }
            hasher.update(&buffer[..n]);
            done += n as u64;
        }
        file.rewind().map_err(|e| unreadable(&e))?;

        let mut zip = ZipIterable::try_new(BufReader::new(file), Config::default())
            .map_err(zip_error)?
            .enforce_header_consistency(true);
        if zip.len() > limits.max_entries {
            return Err(too_large(format!(
                "записей: {}, предел: {}",
                zip.len(),
                limits.max_entries
            )));
        }
        let files = check_entries(&mut zip, size, limits)?;
        Ok(Self {
            zip,
            hash: Sha256(hasher.finalize().into()),
            size,
            files,
        })
    }

    /// Короткие текстовые подсказки читаем без создания файлов на диске.
    pub fn read_notes(
        &mut self,
        selected: &HashMap<String, u64>,
        mut visit: impl FnMut(&str, &[u8]),
    ) -> Result<()> {
        if selected.is_empty() {
            return Ok(());
        }
        let entries = self.zip.files().map_err(zip_error)?;
        while let Some(entry) = entries.next() {
            let entry = entry.map_err(zip_error)?;
            let name = entry.name().map_err(zip_error)?.into_owned();
            let Some(&size) = selected.get(&name) else {
                continue;
            };
            let mut bytes = vec![];
            entry
                .with_reader(entries.reader_mut(), ZipReadOptions::new())
                .map_err(zip_error)?
                .take(size + 1)
                .read_to_end(&mut bytes)
                .map_err(damaged)?;
            if bytes.len() as u64 != size {
                return Err(changed());
            }
            visit(&name, &bytes);
        }
        Ok(())
    }

    /// Распаковывает файлы плана в новую пустую папку. Хеши — в порядке `plan`.
    pub fn extract(
        &mut self,
        plan: &[PlannedFile],
        root: &Path,
        progress: &mut dyn FnMut(Progress) -> ControlFlow<()>,
    ) -> Result<Vec<Sha256>> {
        let total = plan.iter().map(|f| f.size).sum();
        let by_name: HashMap<_, _> = plan
            .iter()
            .enumerate()
            .map(|(i, f)| (f.original_path.as_str(), i))
            .collect();
        let mut hashes = vec![None; plan.len()];
        let mut buffer = vec![0; CHUNK];
        let mut done = 0;
        let entries = self.zip.files().map_err(zip_error)?;
        while let Some(entry) = entries.next() {
            let entry = entry.map_err(zip_error)?;
            // Пишем только по проверенному плану, даже если файл архива изменили по ходу.
            let index = by_name.get(&*entry.name().map_err(zip_error)?).copied();
            let Some(index) = index else { continue };
            let planned = &plan[index];
            let target = root.join(&planned.managed_path);
            let parent = target.parent().expect("путь внутри root");
            fs::create_dir_all(parent).map_err(|e| write_error(parent, &e))?;
            let mut output = File::create_new(&target).map_err(|e| write_error(&target, &e))?;
            let mut input = entry
                .with_reader(entries.reader_mut(), ZipReadOptions::new())
                .map_err(zip_error)?;
            let mut hasher = sha2::Sha256::new();
            let mut written = 0;
            loop {
                report(progress, Stage::Extracting, done, total)?;
                // Последнее чтение (0 байт) проверяет CRC.
                let n = read(&mut input, &mut buffer)
                    .map_err(|e| damaged(format!("{}: {e}", planned.original_path)))?;
                if n == 0 {
                    break;
                }
                written += n as u64;
                if written > planned.size {
                    break;
                }
                output
                    .write_all(&buffer[..n])
                    .map_err(|e| write_error(&target, &e))?;
                hasher.update(&buffer[..n]);
                done += n as u64;
            }
            if written != planned.size {
                return Err(damaged(format!(
                    "{}: размер не совпадает с объявленным ({})",
                    planned.original_path, planned.size
                )));
            }
            output.sync_all().map_err(|e| write_error(&target, &e))?;
            hashes[index] = Some(Sha256(hasher.finalize().into()));
        }
        hashes
            .into_iter()
            .collect::<Option<_>>()
            .ok_or_else(changed)
    }
}

fn check_entries(
    zip: &mut ZipIterable<BufReader<File>>,
    archive_size: u64,
    limits: &Limits,
) -> Result<Vec<ArchiveEntry>> {
    let mut files = Vec::new();
    let mut file_keys = HashMap::new();
    let mut folder_keys = Vec::new();
    let mut total = 0_u64;
    for entry in zip.files().map_err(zip_error)? {
        let entry = entry.map_err(zip_error)?;
        let (path, is_folder) = check_entry(&entry)?;
        let key = normalized_key(&path)?;
        if is_folder {
            folder_keys.push((key, path));
            continue;
        }
        total = total.saturating_add(entry.size());
        if total > limits.max_unpacked {
            return Err(too_large(format!(
                "после распаковки больше {} байт",
                limits.max_unpacked
            )));
        }
        if let Some(other) = file_keys.insert(key, path.clone()) {
            return Err(collision(&other, &path));
        }
        files.push(ArchiveEntry {
            path,
            size: entry.size(),
        });
    }
    if total > limits.ratio_from && total / archive_size.max(1) >= limits.max_ratio {
        return Err(too_large(format!(
            "{archive_size} байт распаковываются в {total}: похоже на ZIP-бомбу"
        )));
    }
    // Одно имя не может быть и файлом, и папкой.
    for (key, path) in &folder_keys {
        if let Some(file) = file_keys.get(key) {
            return Err(collision(file, path));
        }
    }
    for (key, path) in file_keys
        .iter()
        .chain(folder_keys.iter().map(|(k, p)| (k, p)))
    {
        for (end, _) in key.match_indices('/') {
            if let Some(file) = file_keys.get(&key[..end]) {
                return Err(collision(file, path));
            }
        }
    }
    Ok(files)
}

/// Единые пределы длины и вложенности ZIP, каталога и рецепта.
pub(crate) fn check_length(path: &str) -> Result<()> {
    if path.len() > MAX_PATH_BYTES
        || path.split('/').count() > MAX_DEPTH
        || path.split('/').any(|part| part.len() > MAX_NAME_BYTES)
    {
        return Err(Error::new(
            "INVALID_MOD_PATH",
            "Слишком длинный путь в архиве",
            path.chars().take(200).collect::<String>(),
            "Переупакуйте архив с более короткими именами",
        ));
    }
    Ok(())
}

/// Имя записи без завершающего `/` и признак папки.
fn check_entry(entry: &ZipFileEntry<'_>) -> Result<(String, bool)> {
    let name = entry.name().map_err(zip_error)?;
    let path = name.strip_suffix('/').unwrap_or(&name);
    check_length(path)?;
    // Тип из Unix-прав (0 — не указан) и Windows-атрибут reparse point.
    let kind = entry.unix_mode().unwrap_or(0) & 0o170_000;
    if !matches!(kind, 0 | 0o100_000 | 0o040_000) || entry.external_attributes() & 0x400 != 0 {
        return Err(Error::new(
            "ARCHIVE_LINK",
            "В архиве есть ссылка или специальный файл",
            path,
            "Такие архивы не импортируются. Найдите версию мода без ссылок",
        ));
    }
    if entry.encrypted() {
        return Err(Error::new(
            "ARCHIVE_ENCRYPTED",
            "Архив защищён паролем",
            path,
            "Распакуйте архив сами и упакуйте в ZIP без пароля",
        ));
    }
    if !matches!(
        entry.compression(),
        CompressionMethod::Stored | CompressionMethod::Deflated | CompressionMethod::Deflate64
    ) {
        return Err(unsupported(format!("{path}: {}", entry.compression())));
    }
    Ok((path.to_owned(), name.ends_with('/')))
}

fn read(input: &mut impl Read, buffer: &mut [u8]) -> io::Result<usize> {
    loop {
        match input.read(buffer) {
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            result => return result,
        }
    }
}

pub(crate) fn report(
    progress: &mut dyn FnMut(Progress) -> ControlFlow<()>,
    stage: Stage,
    done: u64,
    total: u64,
) -> Result<()> {
    match progress(Progress { stage, done, total }) {
        ControlFlow::Continue(()) => Ok(()),
        ControlFlow::Break(()) => Err(Error::new(
            "CANCELLED",
            "Операция отменена",
            "",
            "Начните импорт заново, когда будете готовы",
        )),
    }
}

fn collision(a: &str, b: &str) -> Error {
    if a == b {
        return Error::new(
            "ARCHIVE_DUPLICATE_PATH",
            "В архиве повторяется один и тот же путь",
            a,
            "Скачайте архив заново или переупакуйте его",
        );
    }
    Error::new(
        "MOD_FILE_COLLISION",
        "Два пути в архиве несовместимы в Windows",
        format!("{a} / {b}"),
        "Оставьте в архиве один из них и повторите импорт",
    )
}

fn damaged(detail: impl ToString) -> Error {
    Error::new(
        "ARCHIVE_DAMAGED",
        "Архив повреждён или это не ZIP",
        detail,
        "Скачайте архив заново",
    )
}

fn unsupported(detail: impl ToString) -> Error {
    Error::new(
        "ARCHIVE_UNSUPPORTED",
        "Формат архива не поддерживается",
        detail,
        "Распакуйте архив сами и упакуйте в обычный ZIP",
    )
}

fn too_large(detail: String) -> Error {
    Error::new(
        "ARCHIVE_TOO_LARGE",
        "Архив превышает допустимые размеры",
        detail,
        "Проверьте источник архива",
    )
}

pub(crate) fn changed() -> Error {
    Error::new(
        "ARCHIVE_CHANGED",
        "Архив изменился после предпросмотра",
        "",
        "Откройте предпросмотр ещё раз",
    )
}

fn zip_error(error: ZipError) -> Error {
    match error {
        ZipError::UnsupportedArchive(_) | ZipError::CompressionMethodNotSupported(_) => {
            unsupported(error)
        }
        _ => damaged(error),
    }
}

pub(crate) fn write_error(path: &Path, error: &io::Error) -> Error {
    let detail = format!("{}: {error}", path.display());
    match error.kind() {
        io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded => Error::new(
            "DISK_FULL",
            "Недостаточно места на диске",
            detail,
            "Освободите место и повторите",
        ),
        io::ErrorKind::PermissionDenied | io::ErrorKind::ReadOnlyFilesystem => Error::new(
            "WORKSPACE_ACCESS_DENIED",
            "Нет доступа на запись в папку приложения",
            detail,
            "Проверьте права на папку и что диск не защищён от записи",
        ),
        _ => Error::new(
            "WORKSPACE_IO",
            "Не удалось записать файлы мода",
            detail,
            "Проверьте диск и повторите импорт",
        ),
    }
}
