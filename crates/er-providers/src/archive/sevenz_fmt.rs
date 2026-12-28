//! Адаптер чтения 7z поверх `sevenz-rust2` (чистый Rust, Apache-2.0, ADR 0004).
//! Пределы памяти заголовка и словарей проверяются ДО выделения памяти распаковщика.
use std::{
    collections::HashMap,
    fs::File,
    io::{self, BufReader, Read, Seek},
    ops::ControlFlow,
    path::Path,
};

use er_core::{Error, Result, Sha256};
use sevenz_rust2::{
    Archive as SevenZArchive, BlockDecoder, Coder, EncoderMethod, Error as SevenZError, Password,
    SIGNATURE_HEADER_SIZE,
};

use super::{
    CHUNK, Limits, MAGIC_7Z, Progress, RawEntry, Stage, changed, damaged, encrypted, extract_one,
    looks_like_first_volume, multivolume, read, read_note_stream, report, too_large, unsupported,
};
use crate::layout::PlannedFile;

/// Поддерживаемые методы 7z, собранные в чистом Rust без FFI.
const SUPPORTED_METHODS: &[&[u8]] = &[
    EncoderMethod::ID_COPY,
    EncoderMethod::ID_LZMA,
    EncoderMethod::ID_LZMA2,
    EncoderMethod::ID_BZIP2,
    EncoderMethod::ID_DEFLATE,
    EncoderMethod::ID_PPMD,
    EncoderMethod::ID_BCJ_X86,
    EncoderMethod::ID_BCJ_PPC,
    EncoderMethod::ID_BCJ_IA64,
    EncoderMethod::ID_BCJ_ARM,
    EncoderMethod::ID_BCJ_ARM_THUMB,
    EncoderMethod::ID_BCJ_SPARC,
    EncoderMethod::ID_BCJ_ARM64,
    EncoderMethod::ID_BCJ_RISCV,
    EncoderMethod::ID_BCJ2,
    EncoderMethod::ID_DELTA,
];

/// Windows FILE_ATTRIBUTE_DEVICE | FILE_ATTRIBUTE_REPARSE_POINT.
const WIN_ATTR_SPECIAL: u32 = 0x0040 | 0x0400;

pub(super) struct SevenZBackend {
    archive: SevenZArchive,
    source: BufReader<File>,
    memory_limit_kb: usize,
}

impl SevenZBackend {
    pub fn open(
        mut file: File,
        path: &Path,
        size: u64,
        limits: &Limits,
    ) -> Result<(Self, Vec<RawEntry>)> {
        check_start_header(&mut file, path, size, limits)?;
        file.rewind().map_err(damaged)?;

        let memory_limit_kb = memory_limit_kb(limits);
        let mut source = BufReader::new(file);
        let archive =
            SevenZArchive::read_with_memory_limit(&mut source, &Password::empty(), memory_limit_kb)
                .map_err(sevenz_error)?;

        if archive.files.len() > limits.max_entries {
            return Err(too_large(format!(
                "записей: {}, предел: {}",
                archive.files.len(),
                limits.max_entries
            )));
        }

        // Проверяем все блоки и кодеки ДО распаковки и ДО выделения словарей.
        check_blocks(&archive, size, limits)?;

        let mut raw = Vec::with_capacity(archive.files.len());
        for (index, entry) in archive.files.iter().enumerate() {
            if entry.is_directory && entry.has_stream {
                return Err(damaged(format!(
                    "{}: каталог не может содержать поток данных",
                    entry.name
                )));
            }
            let is_link_or_special = entry.is_anti_item || is_special_attrs(entry);
            let is_encrypted = archive.is_file_encrypted(index);
            raw.push(RawEntry {
                name: entry.name.clone(),
                size: entry.size,
                is_dir: entry.is_directory,
                is_link_or_special,
                encrypted: is_encrypted,
                unsupported_method: None,
            });
        }

        Ok((
            Self {
                archive,
                source,
                memory_limit_kb,
            },
            raw,
        ))
    }

    pub fn read_notes(
        &mut self,
        selected: &HashMap<String, u64>,
        visit: &mut dyn FnMut(&str, &[u8]),
    ) -> Result<()> {
        let mut block_counts = vec![0usize; self.archive.blocks.len()];
        let mut streamless = Vec::new();
        for (index, entry) in self.archive.files.iter().enumerate() {
            if entry.is_directory || !selected.contains_key(&entry.name) {
                continue;
            }
            match self.archive.stream_map.file_block_index[index] {
                Some(block_index) => block_counts[block_index] += 1,
                None => streamless.push(index),
            }
        }

        let empty_password = Password::empty();
        let mut drain_buf = vec![0u8; CHUNK];
        for (block_index, mut remaining) in block_counts.into_iter().enumerate() {
            if remaining == 0 {
                continue;
            }
            let mut failed: Option<Error> = None;
            let decoder = BlockDecoder::new_with_memory_limit(
                1,
                self.memory_limit_kb,
                block_index,
                &self.archive,
                &empty_password,
                &mut self.source,
            );
            let result = decoder.for_each_entries(&mut |entry, input| {
                if entry.is_directory {
                    return Ok(true);
                }
                if let Some(&expected_size) = selected.get(&entry.name) {
                    match read_note_stream(input, expected_size) {
                        Ok(bytes) => {
                            visit(&entry.name, &bytes);
                            remaining -= 1;
                            Ok(remaining > 0)
                        }
                        Err(err) => {
                            failed = Some(err);
                            Ok(false)
                        }
                    }
                } else if entry.has_stream {
                    match drain_bounded(input, entry.size, &mut drain_buf, None) {
                        Ok(()) => Ok(true),
                        Err(err) => {
                            failed = Some(err);
                            Ok(false)
                        }
                    }
                } else {
                    Ok(true)
                }
            });
            if let Some(err) = failed {
                return Err(err);
            }
            result.map_err(sevenz_error)?;
        }

        for index in streamless {
            let entry = &self.archive.files[index];
            let expected_size = selected[&entry.name];
            let mut empty = io::empty();
            let bytes = read_note_stream(&mut empty, expected_size)?;
            visit(&entry.name, &bytes);
        }
        Ok(())
    }

    pub fn extract(
        &mut self,
        plan: &[PlannedFile],
        root: &Path,
        progress: &mut dyn FnMut(Progress) -> ControlFlow<()>,
    ) -> Result<Vec<Sha256>> {
        let total: u64 = plan.iter().map(|f| f.size).sum();
        let by_name: HashMap<&str, usize> = plan
            .iter()
            .enumerate()
            .map(|(i, f)| (f.original_path.as_str(), i))
            .collect();

        let mut block_counts = vec![0usize; self.archive.blocks.len()];
        let mut streamless = Vec::new();
        for (file_index, entry) in self.archive.files.iter().enumerate() {
            if entry.is_directory {
                continue;
            }
            let Some(&plan_index) = by_name.get(entry.name.as_str()) else {
                continue;
            };
            match self.archive.stream_map.file_block_index[file_index] {
                Some(block_index) => block_counts[block_index] += 1,
                None => streamless.push(plan_index),
            }
        }

        let empty_password = Password::empty();
        let mut hashes: Vec<Option<Sha256>> = vec![None; plan.len()];
        let mut buffer = vec![0u8; CHUNK];
        let mut done = 0u64;

        for (block_index, mut remaining) in block_counts.into_iter().enumerate() {
            if remaining == 0 {
                continue;
            }
            let mut failed: Option<Error> = None;
            let decoder = BlockDecoder::new_with_memory_limit(
                1,
                self.memory_limit_kb,
                block_index,
                &self.archive,
                &empty_password,
                &mut self.source,
            );
            let result = decoder.for_each_entries(&mut |entry, input| {
                if entry.is_directory {
                    return Ok(true);
                }
                if let Some(&plan_index) = by_name.get(entry.name.as_str()) {
                    if hashes[plan_index].is_some() {
                        failed = Some(changed());
                        return Ok(false);
                    }
                    let planned = &plan[plan_index];
                    match extract_one(
                        planned,
                        root,
                        input,
                        &mut buffer,
                        &mut done,
                        total,
                        progress,
                    ) {
                        Ok(digest) => {
                            hashes[plan_index] = Some(digest);
                            remaining -= 1;
                            Ok(remaining > 0)
                        }
                        Err(err) => {
                            failed = Some(err);
                            Ok(false)
                        }
                    }
                } else if entry.has_stream {
                    // Пропущенный файл внутри solid-блока: дочитываем ограниченно с проверкой отмены.
                    match drain_bounded(
                        input,
                        entry.size,
                        &mut buffer,
                        Some((progress, done, total)),
                    ) {
                        Ok(()) => Ok(true),
                        Err(err) => {
                            failed = Some(err);
                            Ok(false)
                        }
                    }
                } else {
                    Ok(true)
                }
            });
            if let Some(err) = failed {
                return Err(err);
            }
            result.map_err(sevenz_error)?;
        }

        // Пустые файлы (0 байт) в 7z не привязаны ни к одному блоку.
        for plan_index in streamless {
            if hashes[plan_index].is_some() {
                return Err(changed());
            }
            let planned = &plan[plan_index];
            let mut empty = io::empty();
            let digest = extract_one(
                planned,
                root,
                &mut empty,
                &mut buffer,
                &mut done,
                total,
                progress,
            )?;
            hashes[plan_index] = Some(digest);
        }

        hashes
            .into_iter()
            .collect::<Option<_>>()
            .ok_or_else(changed)
    }
}

/// Читает 32-байтный стартовый заголовок 7z ДО передачи в библиотеку:
/// отличает многотомный `.7z.001` от обрезанного файла и отклоняет гигантский `next_header_size`
/// до выделения памяти.
fn check_start_header(file: &mut File, path: &Path, size: u64, limits: &Limits) -> Result<()> {
    if size < SIGNATURE_HEADER_SIZE {
        return Err(damaged("слишком короткий заголовок 7z"));
    }
    let mut header = [0u8; SIGNATURE_HEADER_SIZE as usize];
    file.read_exact(&mut header).map_err(damaged)?;
    if !header.starts_with(MAGIC_7Z) {
        return Err(damaged("неверная сигнатура 7z"));
    }
    let major = header[6];
    if major != 0 {
        return Err(unsupported(format!(
            "неподдерживаемая версия формата 7z: {major}.{}",
            header[7]
        )));
    }
    let start_crc = u32::from_le_bytes([header[8], header[9], header[10], header[11]]);
    let body = &header[12..32];
    if start_crc != 0 {
        if crc32fast::hash(body) != start_crc {
            return Err(damaged(
                "повреждена контрольная сумма стартового заголовка 7z",
            ));
        }
        let next_offset = u64::from_le_bytes(body[0..8].try_into().unwrap());
        let next_size = u64::from_le_bytes(body[8..16].try_into().unwrap());
        if next_size > limits.max_memory {
            return Err(too_large(format!(
                "размер заголовка 7z ({next_size} байт) превышает лимит памяти ({} байт)",
                limits.max_memory
            )));
        }
        let end = SIGNATURE_HEADER_SIZE
            .checked_add(next_offset)
            .and_then(|o| o.checked_add(next_size));
        if end.is_none_or(|e| e > size) {
            if looks_like_first_volume(path) {
                return Err(multivolume("многотомный архив 7z"));
            }
            return Err(damaged(
                "архив 7z обрезан (конец заголовка за пределами файла)",
            ));
        }
    }
    Ok(())
}

/// Проверяет все блоки архива ДО запуска декодеров:
/// шифрование, неподдерживаемые кодеки, суммарный объём блоков и объявленная память словарей.
fn check_blocks(archive: &SevenZArchive, archive_size: u64, limits: &Limits) -> Result<()> {
    let mut total_blocks_unpacked = 0u64;
    for (block_idx, block) in archive.blocks.iter().enumerate() {
        let block_unpacked = block.get_unpack_size();
        total_blocks_unpacked = total_blocks_unpacked.saturating_add(block_unpacked);
        if total_blocks_unpacked > limits.max_unpacked {
            return Err(too_large(format!(
                "суммарный распакованный объём блоков превышает {} байт",
                limits.max_unpacked
            )));
        }

        let mut block_mem = 0u64;
        for coder in &block.coders {
            let id = coder.encoder_method_id();
            if id == EncoderMethod::ID_AES256_SHA256 {
                return Err(encrypted(format!("зашифрованный блок #{block_idx}")));
            }
            if !SUPPORTED_METHODS.contains(&id) {
                let name = EncoderMethod::by_id(id)
                    .map(|m| m.name().to_owned())
                    .unwrap_or_else(|| format!("{id:02X?}"));
                return Err(unsupported(format!("метод сжатия 7z: {name}")));
            }
            let coder_mem = declared_coder_memory(coder)?;
            if coder_mem > limits.max_memory {
                return Err(too_large(format!(
                    "словарь 7z ({coder_mem} байт) превышает лимит памяти ({} байт)",
                    limits.max_memory
                )));
            }
            block_mem = block_mem.saturating_add(coder_mem);
            if block_mem > limits.max_memory {
                return Err(too_large(format!(
                    "память цепочки декодеров 7z ({block_mem} байт) превышает лимит ({} байт)",
                    limits.max_memory
                )));
            }
        }
    }
    if total_blocks_unpacked > limits.ratio_from
        && total_blocks_unpacked / archive_size.max(1) >= limits.max_ratio
    {
        return Err(too_large(format!(
            "{archive_size} байт блоков распаковываются в {total_blocks_unpacked}: похоже на архивную бомбу"
        )));
    }
    Ok(())
}

/// Оценивает объявленный размер словаря/модели кодека по его свойствам до выделения памяти.
fn declared_coder_memory(coder: &Coder) -> Result<u64> {
    let props = coder.properties();
    match coder.encoder_method_id() {
        EncoderMethod::ID_LZMA => {
            if props.len() < 5 {
                return Err(damaged("неполные свойства кодека LZMA"));
            }
            let lead = props[0];
            if lead >= 9 * 5 * 5 {
                return Err(damaged("некорректные параметры LZMA"));
            }
            let dict = u32::from_le_bytes([props[1], props[2], props[3], props[4]]) as u64;
            let lc = (lead % 9) as u32;
            let lp = ((lead / 9) % 5) as u32;
            let probs = (768u64 << (lc + lp)).saturating_mul(2);
            Ok(dict.saturating_add(probs).saturating_add(16 * 1024))
        }
        EncoderMethod::ID_LZMA2 => {
            if props.is_empty() {
                return Err(damaged("отсутствуют свойства кодека LZMA2"));
            }
            let bits = props[0] as u32;
            if (bits & !0x3F) != 0 || bits > 40 {
                return Err(damaged("некорректный размер словаря LZMA2"));
            }
            let dict = if bits == 40 {
                u32::MAX as u64
            } else {
                ((2 | (bits & 1)) as u64) << (bits / 2 + 11)
            };
            Ok(dict.saturating_add(64 * 1024))
        }
        EncoderMethod::ID_PPMD => {
            if props.len() < 5 {
                return Err(damaged("неполные свойства кодека PPMd"));
            }
            let mem = u32::from_le_bytes([props[1], props[2], props[3], props[4]]) as u64;
            Ok(mem)
        }
        EncoderMethod::ID_BCJ2 => Ok(1024 * 1024),
        _ => Ok(0),
    }
}

/// Симлинки, устройства и Windows reparse points в атрибутах 7z.
fn is_special_attrs(entry: &sevenz_rust2::ArchiveEntry) -> bool {
    if !entry.has_windows_attributes {
        return false;
    }
    let attrs = entry.windows_attributes;
    if attrs & WIN_ATTR_SPECIAL != 0 {
        return true;
    }
    let unix_kind = (attrs >> 16) & 0o170_000;
    !matches!(unix_kind, 0 | 0o100_000 | 0o040_000)
}

fn memory_limit_kb(limits: &Limits) -> usize {
    let kb = (limits.max_memory / 1024).max(1);
    usize::try_from(kb)
        .unwrap_or(usize::MAX / 1024)
        .min(usize::MAX / 1024)
}

type DrainProgress<'a> = (&'a mut dyn FnMut(Progress) -> ControlFlow<()>, u64, u64);

/// Ограниченное дочитывание пропущенного файла внутри solid-блока с поддержкой отмены.
fn drain_bounded(
    input: &mut dyn Read,
    expected_size: u64,
    buffer: &mut [u8],
    mut progress: Option<DrainProgress<'_>>,
) -> Result<()> {
    let mut drained = 0u64;
    loop {
        if let Some((cb, done, total)) = &mut progress {
            report(*cb, Stage::Extracting, *done, *total)?;
        }
        let n = read(input, buffer).map_err(damaged)?;
        if n == 0 {
            break;
        }
        drained = drained.saturating_add(n as u64);
        if drained > expected_size {
            return Err(damaged(
                "пропущенный файл внутри блока 7z превышает объявленный размер",
            ));
        }
    }
    if drained != expected_size {
        return Err(damaged(
            "пропущенный файл внутри блока 7z короче объявленного размера",
        ));
    }
    Ok(())
}

fn sevenz_error(error: SevenZError) -> Error {
    match error {
        SevenZError::PasswordRequired | SevenZError::MaybeBadPassword(_) => encrypted(error),
        SevenZError::MaxMemLimited { max_kb, actaul_kb } => too_large(format!(
            "превышен лимит памяти 7z: требуется {actaul_kb} КиБ, предел {max_kb} КиБ"
        )),
        SevenZError::EntryLimitExceeded { max, actual } => {
            too_large(format!("записей: {actual}, предел: {max}"))
        }
        SevenZError::TotalSizeLimitExceeded { max, actual } => {
            too_large(format!("размер: {actual} байт, предел: {max} байт"))
        }
        SevenZError::UnsupportedCompressionMethod(_)
        | SevenZError::Unsupported(_)
        | SevenZError::UnsupportedVersion { .. } => unsupported(error),
        _ => damaged(error),
    }
}
