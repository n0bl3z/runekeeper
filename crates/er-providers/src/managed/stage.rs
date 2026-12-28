//! Одна проверенная копия источника. Мастер и установка читают один снимок.
use er_core::{FileRole, ModFile, Result, Sha256, managed::invalid, normalized_key};
use er_storage::{Workspace, ensure_space};
use sha2::Digest;
use std::{
    collections::HashSet,
    fs::{self, File},
    io::{Read, Write},
    ops::ControlFlow,
    path::{Path, PathBuf},
};
use uuid::Uuid;

use super::{executable, io_error};
use crate::{
    ArchiveEntry, Limits, PlannedFile, Progress, Stage,
    archive::{Archive, changed, check_length, report, write_error},
    import,
    layout::role,
};

pub(super) const PREFIX: &str = "inspect-";
pub(super) struct Staged {
    pub dir: PathBuf,
    pub files: Vec<ModFile>,
    pub entries: Vec<ArchiveEntry>,
    pub hash: Sha256,
    pub free: u64,
    pub size: u64,
    pub excluded: Vec<String>,
    pub hints: Vec<String>,
    pub pending: bool,
    lease: Option<File>,
}
impl Drop for Staged {
    fn drop(&mut self) {
        self.lease.take();
        if !self.pending
            && let Some(parent) = self.dir.parent()
        {
            let _ = er_storage::remove_dir_bounded(&self.dir, parent);
        }
    }
}

fn regular(meta: &fs::Metadata) -> bool {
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

fn folder(root: &Path, limits: Limits) -> Result<Vec<ArchiveEntry>> {
    let mut stack = vec![String::new()];
    let mut entries = Vec::new();
    let mut seen = HashSet::new();
    let mut total = 0u64;
    while let Some(parent) = stack.pop() {
        for entry in fs::read_dir(root.join(&parent)).map_err(io_error)? {
            let entry = entry.map_err(io_error)?;
            let name = entry
                .file_name()
                .into_string()
                .map_err(|_| invalid("Нужно имя в UTF-8"))?;
            let path = format!("{parent}{name}");
            check_length(&path)?;
            if !seen.insert(normalized_key(&path)?) || seen.len() > limits.max_entries {
                return Err(invalid(format!(
                    "Повтор пути или превышен лимит записей: {path}"
                )));
            }
            let meta = entry.metadata().map_err(io_error)?;
            if !regular(&meta) {
                return Err(invalid(format!("Ссылка или специальный файл: {path}")));
            }
            if meta.is_dir() {
                stack.push(format!("{path}/"));
                continue;
            }
            total = total.checked_add(meta.len()).ok_or_else(changed)?;
            if total > limits.max_unpacked {
                return Err(invalid("Превышен лимит размера папки"));
            }
            entries.push(ArchiveEntry {
                path,
                size: meta.len(),
            });
        }
    }
    entries.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(entries)
}

/// Из заметок и скриптов наружу выходят только имена и известные маркеры.
#[derive(Default)]
struct Notes {
    selected: std::collections::HashMap<String, u64>,
    hints: Vec<String>,
}
impl Notes {
    fn select(entries: &[ArchiveEntry]) -> Self {
        let mut notes = Self::default();
        let mut budget = 1 << 20;
        for e in entries {
            if e.size > 65536 || e.size > budget || notes.selected.len() >= 128 {
                continue;
            }
            let name = e.path.rsplit('/').next().unwrap().to_ascii_lowercase();
            if name.starts_with("readme")
                || matches!(
                    crate::layout::extension(&name).as_str(),
                    "bat" | "cmd" | "ps1" | "sh"
                )
            {
                notes.selected.insert(e.path.clone(), e.size);
                budget -= e.size;
            }
        }
        notes
    }
    fn record(hints: &mut Vec<String>, name: &str, data: &[u8]) {
        let Ok(text) = std::str::from_utf8(data) else {
            return;
        };
        let text = text.to_lowercase();
        for marker in [
            ".me3",
            ".toml",
            "modengine2",
            "total conversion",
            "overhaul",
        ] {
            if text.contains(marker) {
                hints.push(format!("{name}: {marker}"));
            }
        }
    }
}

fn copy_folder(
    root: &Path,
    output: &Path,
    entries: &[ArchiveEntry],
    notes: &mut Notes,
    progress: &mut dyn FnMut(Progress) -> ControlFlow<()>,
) -> Result<(Sha256, Vec<Sha256>)> {
    let mut tree = sha2::Sha256::new();
    tree.update(b"runekeeper-folder-v1");
    let mut hashes = vec![];
    let total = entries.iter().map(|f| f.size).sum();
    let mut done = 0;
    let mut buf = vec![0; 128 * 1024];
    for f in entries {
        let path = root.join(&f.path);
        if !regular(&path.symlink_metadata().map_err(io_error)?)
            || !path.canonicalize().map_err(io_error)?.starts_with(root)
        {
            return Err(changed());
        }
        let mut src = File::open(&path).map_err(io_error)?;
        let target = output.join(&f.path);
        let write = |e| write_error(&target, &e);
        let mut dest = if executable(&f.path) {
            None
        } else {
            fs::create_dir_all(target.parent().unwrap()).map_err(write)?;
            Some(File::create_new(&target).map_err(write)?)
        };
        let mut hash = sha2::Sha256::new();
        let mut size = 0;
        loop {
            report(progress, Stage::Extracting, done, total)?;
            let n = src.read(&mut buf).map_err(io_error)?;
            if n == 0 {
                break;
            }
            size += n as u64;
            if size > f.size {
                return Err(changed());
            }
            if let Some(file) = &mut dest {
                file.write_all(&buf[..n]).map_err(write)?;
            }
            done += n as u64;
            hash.update(&buf[..n]);
        }
        if size != f.size {
            return Err(changed());
        }
        if notes.selected.contains_key(&f.path) {
            // Дескриптор уже проверен и открыт, путь второй раз не разрешаем.
            std::io::Seek::rewind(&mut src).map_err(io_error)?;
            src.read_exact(&mut buf[..size as usize])
                .map_err(io_error)?;
            Notes::record(&mut notes.hints, &f.path, &buf[..size as usize]);
        }
        let digest = Sha256(hash.finalize().into());
        tree.update((f.path.len() as u64).to_le_bytes());
        tree.update(f.path.as_bytes());
        tree.update(digest.0);
        if let Some(file) = dest {
            file.sync_all().map_err(write)?;
            hashes.push(digest);
        }
    }
    Ok((Sha256(tree.finalize().into()), hashes))
}

impl Staged {
    /// Между предпросмотром и подтверждением каталог мог измениться.
    /// Для повторной установки сверяем фактически используемую версию в библиотеке.
    pub fn verify(&self, root: &Path) -> Result<()> {
        if !root.symlink_metadata().map_err(io_error)?.is_dir() {
            return Err(changed());
        }
        let actual = folder(
            root,
            Limits {
                max_entries: self.files.len().saturating_mul(32),
                max_unpacked: self.size,
                ..Default::default()
            },
        )?;
        if actual.len() != self.files.len() {
            return Err(changed());
        }
        let by_name: std::collections::HashMap<_, _> =
            self.files.iter().map(|f| (&f.managed_path, f)).collect();
        let mut buffer = vec![0; 128 * 1024];
        for entry in actual {
            let expected = by_name.get(&entry.path).ok_or_else(changed)?;
            if entry.size != expected.size {
                return Err(changed());
            }
            let mut file = File::open(root.join(entry.path))
                .map_err(io_error)?
                .take(entry.size.saturating_add(1));
            let mut digest = sha2::Sha256::new();
            loop {
                let n = file.read(&mut buffer).map_err(io_error)?;
                if n == 0 {
                    break;
                }
                digest.update(&buffer[..n]);
            }
            if Sha256(digest.finalize().into()) != expected.content_hash {
                return Err(changed());
            }
        }
        Ok(())
    }

    pub fn open(
        ws: &Workspace,
        source: &Path,
        limits: Limits,
        progress: &mut dyn FnMut(Progress) -> ControlFlow<()>,
    ) -> Result<Self> {
        let meta = source.symlink_metadata().map_err(io_error)?;
        if !regular(&meta) {
            return Err(invalid("Ожидался архив (ZIP/7z) или каталог без ссылок"));
        }
        let root = source.canonicalize().map_err(io_error)?;
        let staging = ws.staging_dir();
        let mut zip = if meta.is_file() {
            Some(Archive::open(&root, &limits, progress)?)
        } else {
            None
        };
        let entries = if let Some(archive) = &zip {
            archive.files.clone()
        } else {
            if staging.canonicalize().map_err(io_error)?.starts_with(&root) {
                return Err(invalid("Папка содержит staging приложения"));
            }
            folder(&root, limits)?
        };
        let (blocked, allowed): (Vec<_>, Vec<_>) =
            entries.iter().partition(|e| executable(&e.path));
        let excluded = blocked.into_iter().map(|e| e.path.clone()).collect();
        let plan: Vec<_> = allowed
            .into_iter()
            .map(|e| PlannedFile {
                original_path: e.path.clone(),
                managed_path: e.path.clone(),
                size: e.size,
                role: match role(&e.path) {
                    FileRole::Native | FileRole::Proxy => FileRole::Unknown,
                    r => r,
                },
            })
            .collect();
        if plan.is_empty() {
            return Err(invalid("Нет файлов для импорта"));
        }
        let size = plan.iter().map(|e| e.size).sum::<u64>();
        let free = fs4::available_space(&staging).map_err(io_error)?;
        ensure_space(&staging, size.saturating_add(limits.min_free))?;
        let guard = import::lock(ws)?;
        let dir = staging.join(format!("{PREFIX}{}", Uuid::new_v4()));
        fs::create_dir(&dir).map_err(io_error)?;
        let mut stage = Self {
            dir,
            entries,
            files: vec![],
            hash: Sha256::of(&[]),
            free,
            size,
            excluded,
            hints: vec![],
            pending: false,
            lease: None,
        };
        let lease = File::create_new(stage.dir.join("lease")).map_err(io_error)?;
        lease.try_lock().map_err(io_error)?;
        stage.lease = Some(lease);
        drop(guard);
        let content = stage.dir.join("payload");
        fs::create_dir(&content).map_err(io_error)?;
        let mut notes = Notes::select(&stage.entries);
        let (hash, hashes) = if let Some(archive) = &mut zip {
            archive.read_notes(&notes.selected, progress, |name, bytes| {
                Notes::record(&mut notes.hints, name, bytes)
            })?;
            (archive.hash, archive.extract(&plan, &content, progress)?)
        } else {
            copy_folder(&root, &content, &stage.entries, &mut notes, progress)?
        };
        stage.hints = notes.hints;
        stage.hash = hash;
        stage.files = plan
            .into_iter()
            .zip(hashes)
            .map(|(p, content_hash)| ModFile {
                original_path: p.original_path,
                managed_path: p.managed_path,
                role: p.role,
                size: p.size,
                content_hash,
            })
            .collect();
        Ok(stage)
    }
}
