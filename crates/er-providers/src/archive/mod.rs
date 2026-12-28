//! Общий слой чтения источников: ZIP, 7z и распакованная папка. RAR отклоняется с `RAR_UNSUPPORTED`.
//! Формат определяется по сигнатуре содержимого, а не по расширению файла.
//! Все форматы проходят через единые проверки путей, ссылок, дубликатов, имён Windows,
//! лимитов, числа файлов, места на диске и отмены до записи чего-либо на диск.
mod folder_fmt;
mod sevenz_fmt;
mod zip_fmt;

use std::{
    collections::HashMap,
    fs::{self, File},
    io::{self, Read, Seek, SeekFrom, Write},
    ops::ControlFlow,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::SystemTime,
};

use er_core::{Error, Result, Sha256, normalized_key};
use serde::Serialize;
use sha2::Digest;

use crate::layout::PlannedFile;
pub(crate) use folder_fmt::regular;

pub(super) const CHUNK: usize = 128 * 1024;
const MAX_PATH_BYTES: usize = 512;
const MAX_DEPTH: usize = 32;
/// Предел длины одного имени в файловых системах Linux.
const MAX_NAME_BYTES: usize = 255;

const MAGIC_7Z: &[u8] = b"7z\xBC\xAF\x27\x1C";
const MAGIC_RAR: &[u8] = b"Rar!\x1A\x07";
const MAGIC_ZIP_LOCAL: &[u8] = b"PK\x03\x04";
const MAGIC_ZIP_EMPTY: &[u8] = b"PK\x05\x06";
const MAGIC_ZIP_SPANNED: &[u8] = b"PK\x07\x08";
const MAGIC_ZIP_SINGLE_SEG: &[u8] = b"PK00";

/// Словарь `7z -mx9` — 256 МиБ, запас — на модель и служебные буферы.
const MAX_MEMORY: u64 = (256 + 16) << 20;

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
    /// Предел памяти на заголовок и словарь/модель распаковщика (7z) до выделения.
    pub max_memory: u64,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_entries: 100_000,
            max_unpacked: 64 << 30,
            max_ratio: 200,
            ratio_from: 1 << 30,
            min_free: 256 << 20,
            max_memory: MAX_MEMORY,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ArchiveFormat {
    Zip,
    SevenZ,
    Folder,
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

/// Нормализованное описание одной записи из любого формата для общих проверок.
pub(super) struct RawEntry {
    pub name: String,
    pub size: u64,
    pub is_dir: bool,
    pub is_link_or_special: bool,
    pub encrypted: bool,
    pub unsupported_method: Option<String>,
}

enum Backend {
    Zip(zip_fmt::ZipBackend),
    SevenZ(Box<sevenz_fmt::SevenZBackend>),
    Folder(folder_fmt::FolderBackend),
}

pub(crate) struct Archive {
    backend: Backend,
    /// Тот же открытый файл и его состояние до подсчёта хеша. У папки сверяется каждый файл.
    source: Option<(File, SystemTime)>,
    /// `Source` прочитал не то, что вошло в хеш.
    mismatch: Arc<AtomicBool>,
    pub format: ArchiveFormat,
    pub hash: Sha256,
    pub size: u64,
    pub files: Vec<ArchiveEntry>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Detected {
    Zip,
    SevenZ,
}

impl Archive {
    /// Считает хеш, определяет формат по содержимому и проверяет оглавление.
    /// Содержимое файлов не распаковывает.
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
        let meta = fs::metadata(path).map_err(|e| unreadable(&e))?;
        if meta.is_dir() {
            return Self::open_folder(path, limits, progress);
        }
        if !meta.is_file() {
            return Err(unreadable(&"это не файл"));
        }
        let mut file = File::open(path).map_err(|e| unreadable(&e))?;
        let meta = file.metadata().map_err(|e| unreadable(&e))?;
        let size = meta.len();
        let modified = meta.modified().map_err(|e| unreadable(&e))?;
        let source = file.try_clone().map_err(|e| unreadable(&e))?;

        let mut hasher = sha2::Sha256::new();
        let mut blocks = Vec::new();
        let mut buffer = vec![0; CHUNK];
        let mut head = [0u8; 64];
        let mut head_len = 0usize;
        let mut done = 0u64;
        loop {
            report(progress, Stage::Hashing, done, size)?;
            // Блок заполняем целиком: по тем же границам его сверит `Source`.
            let mut n = 0;
            while n < CHUNK {
                match read(&mut file, &mut buffer[n..]).map_err(|e| unreadable(&e))? {
                    0 => break,
                    part => n += part,
                }
            }
            if n == 0 {
                break;
            }
            if done == 0 {
                head_len = head.len().min(n);
                head[..head_len].copy_from_slice(&buffer[..head_len]);
                reject_known_unsupported_prefix(&head[..head_len])?;
            }
            hasher.update(&buffer[..n]);
            blocks.push(Sha256::of(&buffer[..n]));
            done += n as u64;
        }

        let detected = detect_format(path, &head[..head_len])?;
        let mismatch = Arc::new(AtomicBool::new(false));
        let file = Source {
            file,
            len: done,
            blocks,
            block: Vec::new(),
            loaded: None,
            pos: 0,
            mismatch: mismatch.clone(),
        };
        let opened = match detected {
            Detected::Zip => zip_fmt::ZipBackend::open(file, path, size, limits)
                .map(|(zip, raw)| (Backend::Zip(zip), ArchiveFormat::Zip, raw)),
            Detected::SevenZ => sevenz_fmt::SevenZBackend::open(file, path, size, limits)
                .map(|(sz, raw)| (Backend::SevenZ(Box::new(sz)), ArchiveFormat::SevenZ, raw)),
        };
        // Разбор подменённого файла мог кончиться чем угодно.
        if mismatch.load(Ordering::Relaxed) {
            return Err(changed());
        }
        let (backend, format, raw_entries) = opened?;
        let files = validate_entries(raw_entries, size, limits)?;
        let archive = Self {
            backend,
            source: Some((source, modified)),
            mismatch,
            format,
            hash: Sha256(hasher.finalize().into()),
            size,
            files,
        };
        archive.check_unchanged()?;
        Ok(archive)
    }

    fn open_folder(
        path: &Path,
        limits: &Limits,
        progress: &mut dyn FnMut(Progress) -> ControlFlow<()>,
    ) -> Result<Self> {
        let root = path.canonicalize().map_err(|_| changed())?;
        let entries = folder_fmt::list(&root, limits)?;
        // Папка не сжата, поэтому на степень сжатия её размер не проверяется.
        let size = entries.iter().map(|e| e.size).fold(0, u64::saturating_add);
        let files = validate_entries(entries, size, limits)?;
        let (backend, hash) = folder_fmt::FolderBackend::open(&root, &files, progress)?;
        Ok(Self {
            backend: Backend::Folder(backend),
            source: None,
            mismatch: Arc::default(),
            format: ArchiveFormat::Folder,
            hash,
            size,
            files,
        })
    }

    /// Файл не переписали на месте с начала подсчёта хеша.
    fn check_unchanged(&self) -> Result<()> {
        if self.mismatch.load(Ordering::Relaxed) {
            return Err(changed());
        }
        let Some((source, modified)) = &self.source else {
            return Ok(());
        };
        let meta = source.metadata().map_err(|_| changed())?;
        if meta.len() != self.size || meta.modified().ok() != Some(*modified) {
            return Err(changed());
        }
        Ok(())
    }

    /// Короткие текстовые подсказки читаем без создания файлов на диске.
    pub fn read_notes(
        &mut self,
        selected: &HashMap<String, u64>,
        progress: &mut dyn FnMut(Progress) -> ControlFlow<()>,
        mut visit: impl FnMut(&str, &[u8]),
    ) -> Result<()> {
        if selected.is_empty() {
            return Ok(());
        }
        let result = match &mut self.backend {
            Backend::Zip(zip) => zip.read_notes(selected, &mut visit),
            Backend::SevenZ(sz) => {
                // Перед заметкой в solid-блоке может лежать весь мод.
                let total = self.files.iter().map(|f| f.size).sum();
                sz.read_notes(selected, total, progress, &mut visit)
            }
            // Заметки папки мастер читает сам.
            Backend::Folder(_) => Ok(()),
        };
        if self.mismatch.load(Ordering::Relaxed) {
            return Err(changed());
        }
        result
    }

    /// Распаковывает файлы плана в новую пустую папку. Хеши — в порядке `plan`.
    pub fn extract(
        &mut self,
        plan: &[PlannedFile],
        root: &Path,
        progress: &mut dyn FnMut(Progress) -> ControlFlow<()>,
    ) -> Result<Vec<Sha256>> {
        let result = match &mut self.backend {
            Backend::Zip(zip) => zip.extract(plan, root, progress),
            Backend::SevenZ(sz) => sz.extract(plan, root, progress),
            Backend::Folder(folder) => folder.extract(plan, root, progress),
        };
        // Подмену сообщаем и вместо ошибки распаковки: она лишь её следствие.
        match &result {
            Err(e) if e.code != "ARCHIVE_DAMAGED" && !self.mismatch.load(Ordering::Relaxed) => {}
            _ => self.check_unchanged()?,
        }
        result
    }
}

/// Открытый архив, отдающий только те байты, что вошли в `Archive::hash`. Размер и время
/// изменения могут совпасть и у переписанного файла, поэтому сверяется содержимое каждого блока.
pub(super) struct Source {
    file: File,
    len: u64,
    /// SHA-256 каждых `CHUNK` байт.
    blocks: Vec<Sha256>,
    block: Vec<u8>,
    loaded: Option<u64>,
    pos: u64,
    mismatch: Arc<AtomicBool>,
}

impl Source {
    fn load(&mut self, index: u64) -> io::Result<()> {
        let start = index * CHUNK as u64;
        self.loaded = None;
        self.block
            .resize((self.len - start).min(CHUNK as u64) as usize, 0);
        self.file.seek(SeekFrom::Start(start))?;
        let read = self.file.read_exact(&mut self.block);
        let short = matches!(&read, Err(e) if e.kind() == io::ErrorKind::UnexpectedEof);
        if short || read.is_ok() && Sha256::of(&self.block) != self.blocks[index as usize] {
            self.mismatch.store(true, Ordering::Relaxed);
            return Err(io::Error::other("архив изменён во время чтения"));
        }
        read?;
        self.loaded = Some(index);
        Ok(())
    }
}

impl Read for Source {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if self.pos >= self.len {
            return Ok(0);
        }
        let index = self.pos / CHUNK as u64;
        if self.loaded != Some(index) {
            self.load(index)?;
        }
        let rest = &self.block[(self.pos % CHUNK as u64) as usize..];
        let n = rest.len().min(buffer.len());
        buffer[..n].copy_from_slice(&rest[..n]);
        self.pos += n as u64;
        Ok(n)
    }
}

impl Seek for Source {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        let pos = match to {
            SeekFrom::Start(pos) => Some(pos),
            SeekFrom::End(offset) => self.len.checked_add_signed(offset),
            SeekFrom::Current(offset) => self.pos.checked_add_signed(offset),
        };
        self.pos = pos.ok_or(io::ErrorKind::InvalidInput)?;
        Ok(self.pos)
    }
}

/// Быстрый отказ на первом блоке чтения, чтобы не хешировать многогигабайтный RAR или том ZIP.
fn reject_known_unsupported_prefix(head: &[u8]) -> Result<()> {
    if head.starts_with(MAGIC_RAR) {
        return Err(rar_unsupported());
    }
    if head.starts_with(MAGIC_ZIP_SPANNED) {
        return Err(multivolume("разделённый архив ZIP (PK0708)"));
    }
    Ok(())
}

/// Определяет формат строго по содержимому файла. Расширение используется только как
/// вспомогательная подсказка, чтобы найти первый том и отличить его продолжение от мусора.
fn detect_format(path: &Path, head: &[u8]) -> Result<Detected> {
    if head.is_empty() {
        return Err(damaged("пустой файл"));
    }
    reject_known_unsupported_prefix(head)?;
    if head.starts_with(MAGIC_7Z) {
        return Ok(Detected::SevenZ);
    }
    if head.starts_with(MAGIC_ZIP_LOCAL)
        || head.starts_with(MAGIC_ZIP_EMPTY)
        || head.starts_with(MAGIC_ZIP_SINGLE_SEG)
    {
        return Ok(Detected::Zip);
    }
    if head.starts_with(b"MZ") || head.starts_with(b"\x7FELF") {
        return Err(Error::new(
            "ARCHIVE_SELF_EXTRACTING",
            "Это программа или самораспаковывающийся архив",
            path.file_name().unwrap_or_default().to_string_lossy(),
            "Runekeeper не запускает программы. Распакуйте архив сами и импортируйте папку",
        ));
    }
    // Продолжение многотомного архива (`.002`, `.z02`, `.r00` и т.п.) не имеет заголовка в начале.
    if let Some(err) = check_continuation_volume(path) {
        return Err(err);
    }
    Err(damaged(
        "неподдерживаемый или повреждённый заголовок архива",
    ))
}

/// Проверяет, лежит ли рядом с файлом первый том многотомного архива, читая его сигнатуру.
fn check_continuation_volume(path: &Path) -> Option<Error> {
    let name = path.file_name()?.to_str()?;
    let (stem, ext) = name.rsplit_once('.')?;
    let lower = ext.to_ascii_lowercase();
    let dir = path.parent()?;

    // .002..999 (7z, ZIP, RAR)
    if lower.len() == 3 && lower.bytes().all(|b| b.is_ascii_digit()) && lower != "001" {
        let first = dir.join(format!("{stem}.001"));
        if let Some(err) = inspect_first_volume(&first, "многотомный архив (.001/.002)")
        {
            return Some(err);
        }
        let stem_lower = stem.to_ascii_lowercase();
        if stem_lower.ends_with(".rar") {
            return Some(rar_unsupported());
        }
        if stem_lower.ends_with(".7z") || stem_lower.ends_with(".zip") {
            return Some(multivolume("том многотомного архива"));
        }
    }

    // .z01..z99 (разделённый ZIP)
    if lower.len() == 3
        && lower.starts_with('z')
        && lower.as_bytes()[1..].iter().all(u8::is_ascii_digit)
    {
        let first = dir.join(format!("{stem}.z01"));
        let last = dir.join(format!("{stem}.zip"));
        if first.is_file() || last.is_file() {
            return Some(multivolume("том разделённого ZIP"));
        }
    }

    // .r00..r99 (старые многотомные RAR)
    if lower.len() == 3
        && lower.starts_with('r')
        && lower.as_bytes()[1..].iter().all(u8::is_ascii_digit)
    {
        let first = dir.join(format!("{stem}.rar"));
        if first.is_file() {
            return Some(rar_unsupported());
        }
    }

    None
}

fn inspect_first_volume(first: &Path, detail: &str) -> Option<Error> {
    // Как и в `open`: чтение FIFO повисло бы.
    if !first.is_file() {
        return None;
    }
    let mut file = File::open(first).ok()?;
    let mut buf = [0u8; 16];
    let n = file.read(&mut buf).ok()?;
    let head = &buf[..n];
    if head.starts_with(MAGIC_RAR) {
        Some(rar_unsupported())
    } else if head.starts_with(MAGIC_7Z)
        || head.starts_with(MAGIC_ZIP_LOCAL)
        || head.starts_with(MAGIC_ZIP_SPANNED)
    {
        Some(multivolume(detail))
    } else {
        None
    }
}

/// Проверяет, похож ли обрезанный первый файл на первый том разбиения (`.001` или рядом есть `.002`).
pub(super) fn looks_like_first_volume(path: &Path) -> bool {
    let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
        return false;
    };
    let Some((stem, ext)) = name.rsplit_once('.') else {
        return false;
    };
    if ext == "001" {
        return true;
    }
    let next: PathBuf = path.with_file_name(format!("{stem}.002"));
    next.is_file()
}

/// Единая проверка оглавления для ZIP и 7z: лимиты, пути, ссылки, пароли, коллизии и бомбы.
fn validate_entries(
    entries: Vec<RawEntry>,
    archive_size: u64,
    limits: &Limits,
) -> Result<Vec<ArchiveEntry>> {
    if entries.len() > limits.max_entries {
        return Err(too_large(format!(
            "записей: {}, предел: {}",
            entries.len(),
            limits.max_entries
        )));
    }
    let mut files = Vec::new();
    let mut file_keys: HashMap<String, String> = HashMap::new();
    let mut folder_keys: Vec<(String, String)> = Vec::new();
    let mut total = 0_u64;

    for entry in entries {
        let path = if entry.is_dir {
            entry.name.strip_suffix('/').unwrap_or(&entry.name)
        } else {
            entry.name.as_str()
        };
        check_length(path)?;
        if entry.is_link_or_special {
            return Err(Error::new(
                "ARCHIVE_LINK",
                "В источнике есть ссылка или специальный файл",
                path,
                "Такие источники не импортируются. Найдите версию мода без ссылок",
            ));
        }
        if entry.encrypted {
            return Err(encrypted(path));
        }
        if let Some(method) = entry.unsupported_method {
            return Err(unsupported(format!("{path}: {method}")));
        }
        let key = normalized_key(path)?;
        if entry.is_dir {
            folder_keys.push((key, path.to_owned()));
            continue;
        }
        total = total.saturating_add(entry.size);
        if total > limits.max_unpacked {
            return Err(too_large(format!(
                "после распаковки больше {} байт",
                limits.max_unpacked
            )));
        }
        if let Some(other) = file_keys.insert(key, path.to_owned()) {
            return Err(collision(&other, path));
        }
        files.push(ArchiveEntry {
            path: path.to_owned(),
            size: entry.size,
        });
    }

    if total > limits.ratio_from && total / archive_size.max(1) >= limits.max_ratio {
        return Err(too_large(format!(
            "{archive_size} байт распаковываются в {total}: похоже на архивную бомбу"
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

/// Единая запись одного запланированного файла на диск с проверкой размера, отмены и SHA-256.
pub(super) fn extract_one(
    planned: &PlannedFile,
    root: &Path,
    input: &mut dyn Read,
    buffer: &mut [u8],
    done: &mut u64,
    total: u64,
    progress: &mut dyn FnMut(Progress) -> ControlFlow<()>,
) -> Result<Sha256> {
    let target = root.join(&planned.managed_path);
    let parent = target.parent().expect("путь внутри root");
    fs::create_dir_all(parent).map_err(|e| write_error(parent, &e))?;
    let mut output = File::create_new(&target).map_err(|e| write_error(&target, &e))?;
    let mut hasher = sha2::Sha256::new();
    let mut written = 0u64;
    loop {
        report(progress, Stage::Extracting, *done, total)?;
        // Последнее чтение (0 байт) проверяет CRC в потоке распаковщика.
        let n =
            read(input, buffer).map_err(|e| damaged(format!("{}: {e}", planned.original_path)))?;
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
        *done += n as u64;
    }
    if written != planned.size {
        return Err(damaged(format!(
            "{}: размер не совпадает с объявленным ({})",
            planned.original_path, planned.size
        )));
    }
    output.sync_all().map_err(|e| write_error(&target, &e))?;
    Ok(Sha256(hasher.finalize().into()))
}

/// Единое чтение короткой текстовой заметки без записи на диск.
pub(super) fn read_note_stream(input: &mut dyn Read, expected_size: u64) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    input
        .take(expected_size.saturating_add(1))
        .read_to_end(&mut bytes)
        .map_err(damaged)?;
    if bytes.len() as u64 != expected_size {
        return Err(changed());
    }
    Ok(bytes)
}

/// Единые пределы длины и вложенности ZIP, 7z, каталога и рецепта.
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

pub(super) fn read(input: &mut (impl Read + ?Sized), buffer: &mut [u8]) -> io::Result<usize> {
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

pub(super) fn encrypted(detail: impl ToString) -> Error {
    Error::new(
        "ARCHIVE_ENCRYPTED",
        "Архив защищён паролем",
        detail,
        "Распакуйте архив сами и импортируйте папку или переупакуйте в ZIP/7z без пароля",
    )
}

pub(super) fn multivolume(detail: impl ToString) -> Error {
    Error::new(
        "ARCHIVE_MULTIVOLUME",
        "Многотомные архивы не поддерживаются",
        detail,
        "Соберите все тома, распакуйте архив самостоятельно и импортируйте папку",
    )
}

pub(super) fn rar_unsupported() -> Error {
    Error::new(
        "RAR_UNSUPPORTED",
        "Архивы RAR не поддерживаются",
        "RAR",
        "Распакуйте архив самостоятельно и импортируйте распакованную папку (или переупакуйте в ZIP/7z)",
    )
}

pub(super) fn damaged(detail: impl ToString) -> Error {
    Error::new(
        "ARCHIVE_DAMAGED",
        "Архив повреждён или имеет неподдерживаемый формат",
        detail,
        "Скачайте архив заново",
    )
}

pub(super) fn unsupported(detail: impl ToString) -> Error {
    Error::new(
        "ARCHIVE_UNSUPPORTED",
        "Формат или метод сжатия архива не поддерживается",
        detail,
        "Распакуйте архив сами и импортируйте папку или переупакуйте в ZIP/7z",
    )
}

pub(super) fn too_large(detail: String) -> Error {
    Error::new(
        "ARCHIVE_TOO_LARGE",
        "Архив превышает допустимые размеры или лимит памяти",
        detail,
        "Проверьте источник архива",
    )
}

pub(crate) fn changed() -> Error {
    Error::new(
        "ARCHIVE_CHANGED",
        "Источник изменился после предпросмотра",
        "",
        "Откройте предпросмотр ещё раз",
    )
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
