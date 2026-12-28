//! Адаптер чтения ZIP поверх `zip::unstable::read::ZipIterable`.
use std::{
    collections::HashMap,
    io::{BufReader, Read, Seek, SeekFrom},
    ops::ControlFlow,
    path::Path,
};

use er_core::{Result, Sha256};
use zip::{
    CompressionMethod, ZipReadOptions, read::Config, result::ZipError, unstable::read::ZipIterable,
};

use super::Source;
use super::{
    CHUNK, Limits, Progress, RawEntry, changed, damaged, extract_one, looks_like_first_volume,
    multivolume, read_note_stream, too_large, unsupported,
};
use crate::layout::PlannedFile;

const EOCD_SIG: &[u8] = b"PK\x05\x06";
const ZIP64_LOCATOR_SIG: &[u8] = b"PK\x06\x07";
/// EOCD (22 байта) + максимальный комментарий (65 535 байт) + локатор ZIP64 (20 байт).
const MAX_EOCD_SCAN: u64 = 65_535 + 22 + 20;

pub(super) struct ZipBackend {
    zip: ZipIterable<BufReader<Source>>,
}

impl ZipBackend {
    pub fn open(
        mut file: Source,
        path: &Path,
        size: u64,
        limits: &Limits,
    ) -> Result<(Self, Vec<RawEntry>)> {
        check_zip_multivolume(&mut file, size)?;
        file.rewind().map_err(damaged)?;

        let mut zip = match ZipIterable::try_new(BufReader::new(file), Config::default()) {
            Ok(zip) => zip.enforce_header_consistency(true),
            Err(err) => {
                if looks_like_first_volume(path) {
                    return Err(multivolume("многотомный ZIP"));
                }
                return Err(zip_error(err));
            }
        };
        if zip.len() > limits.max_entries {
            return Err(too_large(format!(
                "записей: {}, предел: {}",
                zip.len(),
                limits.max_entries
            )));
        }

        let mut raw = Vec::with_capacity(zip.len());
        for entry in zip.files().map_err(zip_error)? {
            let entry = entry.map_err(zip_error)?;
            let name = entry.name().map_err(zip_error)?.into_owned();
            // Тип из Unix-прав (0 — не указан) и Windows-атрибут reparse point.
            let kind = entry.unix_mode().unwrap_or(0) & 0o170_000;
            let is_link_or_special = !matches!(kind, 0 | 0o100_000 | 0o040_000)
                || entry.external_attributes() & 0x400 != 0;
            let unsupported_method = (!matches!(
                entry.compression(),
                CompressionMethod::Stored
                    | CompressionMethod::Deflated
                    | CompressionMethod::Deflate64
            ))
            .then(|| entry.compression().to_string());
            raw.push(RawEntry {
                is_dir: name.ends_with('/'),
                name,
                size: entry.size(),
                is_link_or_special,
                encrypted: entry.encrypted(),
                unsupported_method,
            });
        }
        Ok((Self { zip }, raw))
    }

    pub fn read_notes(
        &mut self,
        selected: &HashMap<String, u64>,
        visit: &mut dyn FnMut(&str, &[u8]),
    ) -> Result<()> {
        let entries = self.zip.files().map_err(zip_error)?;
        while let Some(entry) = entries.next() {
            let entry = entry.map_err(zip_error)?;
            let name = entry.name().map_err(zip_error)?.into_owned();
            let Some(&size) = selected.get(&name) else {
                continue;
            };
            let mut input = entry
                .with_reader(entries.reader_mut(), ZipReadOptions::new())
                .map_err(zip_error)?;
            let bytes = read_note_stream(&mut input, size)?;
            visit(&name, &bytes);
        }
        Ok(())
    }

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
            if hashes[index].is_some() {
                return Err(changed());
            }
            let planned = &plan[index];
            let mut input = entry
                .with_reader(entries.reader_mut(), ZipReadOptions::new())
                .map_err(zip_error)?;
            let digest = extract_one(
                planned,
                root,
                &mut input,
                &mut buffer,
                &mut done,
                total,
                progress,
            )?;
            hashes[index] = Some(digest);
        }
        hashes
            .into_iter()
            .collect::<Option<_>>()
            .ok_or_else(changed)
    }
}

/// Проверяет поля номера диска в EOCD / ZIP64 EOCD Locator по содержимому файла.
fn check_zip_multivolume(file: &mut Source, size: u64) -> Result<()> {
    if size < 22 {
        return Ok(());
    }
    let scan = size.min(MAX_EOCD_SCAN);
    file.seek(SeekFrom::Start(size - scan)).map_err(damaged)?;
    let mut tail = vec![0u8; scan as usize];
    file.read_exact(&mut tail).map_err(damaged)?;

    // Ищем валидный EOCD с конца (длина комментария должна сходиться с концом файла).
    let mut pos = tail.len().saturating_sub(22);
    loop {
        if tail[pos..].starts_with(EOCD_SIG) {
            let comment_len = u16::from_le_bytes([tail[pos + 20], tail[pos + 21]]) as usize;
            if pos + 22 + comment_len == tail.len() {
                let disk_no = u16::from_le_bytes([tail[pos + 4], tail[pos + 5]]);
                let cd_disk = u16::from_le_bytes([tail[pos + 6], tail[pos + 7]]);
                let entries_disk = u16::from_le_bytes([tail[pos + 8], tail[pos + 9]]);
                let entries_total = u16::from_le_bytes([tail[pos + 10], tail[pos + 11]]);

                if pos >= 20 && tail[pos - 20..pos].starts_with(ZIP64_LOCATOR_SIG) {
                    let loc = &tail[pos - 20..pos];
                    let z64_disk = u32::from_le_bytes([loc[4], loc[5], loc[6], loc[7]]);
                    let z64_total_disks = u32::from_le_bytes([loc[16], loc[17], loc[18], loc[19]]);
                    if z64_disk > 0 || z64_total_disks > 1 {
                        return Err(multivolume("многотомный ZIP64"));
                    }
                }
                if (disk_no != 0 && disk_no != u16::MAX)
                    || (cd_disk != 0 && cd_disk != u16::MAX)
                    || (entries_disk != entries_total
                        && entries_disk != u16::MAX
                        && entries_total != u16::MAX)
                {
                    return Err(multivolume(format!(
                        "многотомный ZIP (диск {}, каталог на диске {})",
                        u32::from(disk_no) + 1,
                        u32::from(cd_disk) + 1
                    )));
                }
                return Ok(());
            }
        }
        if pos == 0 {
            break;
        }
        pos -= 1;
    }
    Ok(())
}

fn zip_error(error: ZipError) -> er_core::Error {
    match error {
        ZipError::UnsupportedArchive(_) | ZipError::CompressionMethodNotSupported(_) => {
            unsupported(error)
        }
        _ => damaged(error),
    }
}
