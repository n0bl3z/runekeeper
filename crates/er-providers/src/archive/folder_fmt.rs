//! Распакованная папка как источник. Оглавление и запись файлов проходят те же проверки,
//! что у архивов: `validate_entries` и `extract_one`.
use std::{
    collections::HashMap,
    fs::{self, File},
    io,
    ops::ControlFlow,
    path::{Path, PathBuf},
};

use er_core::{Error, Result, Sha256};
use sha2::Digest;

use super::{
    ArchiveEntry, CHUNK, Limits, Progress, RawEntry, Stage, changed, check_length, extract_one,
    read, report, too_large,
};
use crate::layout::PlannedFile;

pub(super) struct FolderBackend {
    root: PathBuf,
    hashes: HashMap<String, Sha256>,
}

fn unreadable(path: &Path, error: &io::Error) -> Error {
    Error::new(
        "FOLDER_UNREADABLE",
        "Не удалось прочитать папку мода",
        format!("{}: {error}", path.display()),
        "Проверьте, что папка существует и доступна для чтения",
    )
}

/// Обычный файл или каталог: не ссылка, не жёсткая ссылка, не устройство.
pub(crate) fn regular(meta: &fs::Metadata) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if meta.is_file() && meta.nlink() != 1 {
            return false;
        }
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if meta.file_attributes() & 0x400 != 0 {
            return false;
        }
    }
    meta.is_file() || meta.is_dir()
}

/// Оглавление папки. По ссылкам не ходит, содержимое не читает.
pub(super) fn list(root: &Path, limits: &Limits) -> Result<Vec<RawEntry>> {
    let mut entries = Vec::new();
    let mut pending = vec![String::new()];
    while let Some(parent) = pending.pop() {
        let dir = root.join(&parent);
        for item in fs::read_dir(&dir).map_err(|e| unreadable(&dir, &e))? {
            let item = item.map_err(|e| unreadable(&dir, &e))?;
            let name = item.file_name().into_string().map_err(|name| {
                Error::new(
                    "INVALID_MOD_PATH",
                    "Имя файла не в UTF-8",
                    name.to_string_lossy(),
                    "Переименуйте файл и повторите импорт",
                )
            })?;
            let path = format!("{parent}{name}");
            check_length(&path)?;
            if entries.len() == limits.max_entries {
                return Err(too_large(format!("записей больше {}", limits.max_entries)));
            }
            let meta = item.metadata().map_err(|e| unreadable(&item.path(), &e))?;
            let ordinary = regular(&meta);
            if ordinary && meta.is_dir() {
                pending.push(format!("{path}/"));
            }
            entries.push(RawEntry {
                name: path,
                size: if meta.is_file() { meta.len() } else { 0 },
                is_dir: meta.is_dir(),
                is_link_or_special: !ordinary,
                encrypted: false,
                unsupported_method: None,
            });
        }
    }
    entries.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(entries)
}

/// Файл из оглавления. С тех пор его или папку над ним могли подменить ссылкой.
fn open(root: &Path, name: &str) -> Result<File> {
    let path = root.join(name);
    let meta = path.symlink_metadata().map_err(|_| changed())?;
    let real = path.canonicalize().map_err(|_| changed())?;
    if !meta.is_file() || !regular(&meta) || !real.starts_with(root) {
        return Err(changed());
    }
    File::open(&path).map_err(|e| unreadable(&path, &e))
}

impl FolderBackend {
    /// Хеш упорядоченного дерева: тот же, что у папки в мастере большого мода.
    pub fn open(
        root: &Path,
        files: &[ArchiveEntry],
        progress: &mut dyn FnMut(Progress) -> ControlFlow<()>,
    ) -> Result<(Self, Sha256)> {
        let total = files.iter().map(|f| f.size).sum();
        let mut tree = sha2::Sha256::new();
        tree.update(b"runekeeper-folder-v1");
        let mut hashes = HashMap::with_capacity(files.len());
        let mut buffer = vec![0; CHUNK];
        let mut done = 0;
        for file in files {
            let mut input = open(root, &file.path)?;
            let mut hash = sha2::Sha256::new();
            let mut size = 0;
            loop {
                report(progress, Stage::Hashing, done, total)?;
                let n = read(&mut input, &mut buffer)
                    .map_err(|e| unreadable(&root.join(&file.path), &e))?;
                if n == 0 {
                    break;
                }
                size += n as u64;
                if size > file.size {
                    break;
                }
                hash.update(&buffer[..n]);
                done += n as u64;
            }
            if size != file.size {
                return Err(changed());
            }
            let digest = Sha256(hash.finalize().into());
            tree.update((file.path.len() as u64).to_le_bytes());
            tree.update(file.path.as_bytes());
            tree.update(digest.0);
            hashes.insert(file.path.clone(), digest);
        }
        let root = root.to_owned();
        Ok((Self { root, hashes }, Sha256(tree.finalize().into())))
    }

    /// Копирует файлы и сверяет каждый с хешем, по которому посчитан хеш папки.
    pub fn extract(
        &mut self,
        plan: &[PlannedFile],
        target: &Path,
        progress: &mut dyn FnMut(Progress) -> ControlFlow<()>,
    ) -> Result<Vec<Sha256>> {
        let total = plan.iter().map(|f| f.size).sum();
        let mut buffer = vec![0; CHUNK];
        let mut done = 0;
        let copy = |file: &PlannedFile| {
            let mut input = open(&self.root, &file.original_path)?;
            let digest = extract_one(
                file,
                target,
                &mut input,
                &mut buffer,
                &mut done,
                total,
                progress,
            )
            .map_err(|e| match e.code {
                // У папки нет объявленного размера: другой размер значит, что файл изменился.
                "ARCHIVE_DAMAGED" => changed(),
                _ => e,
            })?;
            if self.hashes.get(&file.original_path) != Some(&digest) {
                return Err(changed());
            }
            Ok(digest)
        };
        plan.iter().map(copy).collect()
    }
}
