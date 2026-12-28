//! Пути в Game относительные, без ссылок внутри. Все изменения относительно проверенного дескриптора.
//! O_TMPFILE исчезает при падении до linkat. linkat никогда не заменяет занятую цель.
use er_core::{Error, FileRole, GameInstallation, ModFile, Result, Sha256, normalized_key};
use er_storage::{
    OwnProxy, ProxySettings, Storage, Workspace, check_layout, ensure_space, inspect_own_proxy,
    same_name,
};
use rustix::fs::{
    AtFlags, CWD, Mode, OFlags, RenameFlags, ResolveFlags, XattrFlags, fgetxattr, fsetxattr,
    linkat, mkdirat, openat2, renameat_with, unlinkat,
};
use serde::Deserialize;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, File},
    io::{self, Read, Seek, Write},
    os::{fd::AsRawFd, unix::fs::MetadataExt},
    path::{Path, PathBuf},
};
use uuid::Uuid;

use super::{
    FolderState, Journal, LeftFile, LeftState, Operation, Placement, ProxyPlan, ProxyReport,
    invalid, read,
};

#[cfg(test)]
mod crash;
const OWNER: &str = "user.runekeeper.session";
const CONFIG_LIMIT: u64 = 1024 * 1024;
/// Больше — уже не настройки: решает человек.
const SETTINGS_LIMIT: u64 = 16 * 1024 * 1024;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Recipe {
    requires_game_root: bool,
    files: BTreeMap<String, Sha256>,
    #[serde(default)]
    keep_existing: BTreeSet<String>,
    #[serde(default)]
    environment: BTreeMap<String, String>,
}

/// Только имя файла: путь вывел бы из папки игры. Занятое имя, включая EXE, не заменяется.
fn valid_name(name: &str) -> bool {
    name.len() <= 100
        && name.starts_with(|c: char| c.is_ascii_alphanumeric())
        && name
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
}

fn io_error(e: impl Into<io::Error>) -> Error {
    let e = e.into();
    Error::new(
        "PROXY_IO",
        "Не удалось безопасно обработать файл в папке игры",
        e,
        "Проверьте место, права, отсутствие ссылок и поддержку O_TMPFILE и user xattr. Повторите восстановление",
    )
}

fn changed(name: &str) -> Error {
    Error::new(
        "PROXY_CHANGED",
        "Файл занят или изменён извне",
        name,
        "Файл оставлен на диске. Закройте игру, сохраните конфликтные данные отдельно и повторите восстановление",
    )
}

fn open(path: &Path, flags: OFlags) -> Result<File> {
    openat2(
        CWD,
        path,
        flags | OFlags::CLOEXEC | OFlags::NONBLOCK,
        Mode::empty(),
        ResolveFlags::NO_SYMLINKS,
    )
    .map(File::from)
    .map_err(io_error)
}

fn root(game: &GameInstallation) -> Result<(File, (u64, u64))> {
    if !game.game_root.is_absolute()
        || game.exe_path.parent() != Some(&game.game_root)
        || !game
            .exe_path
            .file_name()
            .is_some_and(|s| s.eq_ignore_ascii_case("eldenring.exe"))
    {
        return Err(invalid("Game"));
    }
    let dir = open(&game.game_root, OFlags::RDONLY | OFlags::DIRECTORY)?;
    let exe = open(&game.exe_path, OFlags::RDONLY)?;
    if !exe.metadata().map_err(io_error)?.is_file() {
        return Err(invalid("eldenring.exe"));
    }
    let meta = dir.metadata().map_err(io_error)?;
    Ok((dir, (meta.dev(), meta.ino())))
}

const INSIDE: ResolveFlags = ResolveFlags::BENEATH
    .union(ResolveFlags::NO_SYMLINKS)
    .union(ResolveFlags::NO_XDEV);

fn open_dir(dir: &File, path: &str) -> rustix::io::Result<File> {
    let flags = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::CLOEXEC;
    openat2(dir, path, flags, Mode::empty(), INSIDE).map(File::from)
}

/// Папка файла и его имя в ней: изменения всегда идут через один компонент пути.
fn parent<'a>(dir: &File, path: &'a str) -> rustix::io::Result<(File, &'a str)> {
    let (folder, name) = path.rsplit_once('/').unwrap_or((".", path));
    Ok((open_dir(dir, folder)?, name))
}

fn lookup(dir: &File, name: &str) -> Result<Option<File>> {
    match openat2(
        dir,
        name,
        OFlags::RDONLY | OFlags::CLOEXEC | OFlags::NONBLOCK,
        Mode::empty(),
        INSIDE,
    ) {
        Ok(fd) => {
            let file = File::from(fd);
            if !file.metadata().map_err(io_error)?.is_file() {
                return Err(changed(name));
            }
            Ok(Some(file))
        }
        Err(rustix::io::Errno::NOENT) => Ok(None),
        Err(_) => Err(changed(name)),
    }
}

fn checked(dir: &File, file: &Placement) -> Result<File> {
    let mut input = lookup(dir, &file.name)?.ok_or_else(|| changed(&file.name))?;
    if Sha256::read(&mut input).map_err(io_error)? != file.sha256 {
        return Err(changed(&file.name));
    }
    input.rewind().map_err(io_error)?;
    Ok(input)
}

fn occupied(name: &str) -> Error {
    Error::new(
        "PROXY_OCCUPIED",
        "В папке игры уже есть чужой файл с таким именем",
        name,
        "Runekeeper его не заменит. Уберите этот файл сами или выключите DLL, которой нужно это место",
    )
}

/// Имена на диске, которые Windows считает тем же именем.
fn same_entries(dir: &File, name: &str) -> Result<Vec<String>> {
    let key = name.to_lowercase();
    let mut found = Vec::new();
    for entry in fs::read_dir(format!("/proc/self/fd/{}", dir.as_raw_fd())).map_err(io_error)? {
        let other = entry.map_err(io_error)?.file_name();
        let other = other.to_string_lossy();
        if other.to_lowercase() == key {
            found.push(other.into_owned());
        }
    }
    Ok(found)
}

/// Все места свободны. Возвращает папки, которых не хватает, родители раньше вложенных.
fn check_destinations(dir: &File, files: &[Placement]) -> Result<Vec<String>> {
    let mut missing = Vec::new();
    let mut checked_dirs = BTreeSet::new();
    for file in files {
        if file.keep_existing {
            checked(dir, file)?;
            continue;
        }
        for (end, _) in file.name.match_indices('/') {
            let folder = &file.name[..end];
            if !checked_dirs.insert(folder) {
                continue;
            }
            let (up, name) = folder.rsplit_once('/').unwrap_or((".", folder));
            if missing.iter().any(|m| m == up) {
                missing.push(folder.to_owned());
                continue;
            }
            let up = open_dir(dir, up).map_err(|_| occupied(folder))?;
            match &same_entries(&up, name)?[..] {
                [] => missing.push(folder.to_owned()),
                [same] if same == name && open_dir(&up, name).is_ok() => {}
                _ => return Err(occupied(folder)),
            }
        }
        let (up, name) = file.name.rsplit_once('/').unwrap_or((".", &file.name));
        if missing.iter().any(|m| m == up) {
            continue;
        }
        let up = open_dir(dir, up).map_err(|_| occupied(&file.name))?;
        if !same_entries(&up, name)?.is_empty() {
            return Err(occupied(&file.name));
        }
    }
    Ok(missing)
}

type Environment = BTreeMap<String, String>;

fn add_env(env: &mut Environment, recipe: &Recipe) -> Result<()> {
    for (key, val) in &recipe.environment {
        match key.as_str() {
            "WINEDLLOVERRIDES" => {
                for rule in val.split(';') {
                    let name = rule.strip_suffix("=n,b").ok_or_else(|| invalid(key))?;
                    let dll = format!("{name}.dll");
                    if !recipe.files.keys().any(|f| f.eq_ignore_ascii_case(&dll)) {
                        return Err(invalid(key));
                    }
                }
                let merged = super::merge(key, env.get(key).map(String::as_str), val)?;
                env.insert(key.clone(), merged);
            }
            "DXVK_LOG_LEVEL"
                if matches!(val.as_str(), "none" | "error" | "warn" | "info" | "debug") =>
            {
                if env
                    .insert(key.clone(), val.clone())
                    .is_some_and(|other| other != *val)
                {
                    return Err(super::conflict(key));
                }
            }
            _ => return Err(invalid(key)),
        }
    }
    Ok(())
}

pub(super) fn plan(
    game: &GameInstallation,
    versions: Vec<(Uuid, PathBuf, Vec<ModFile>)>,
    workspace: &Workspace,
    own: &[OwnProxy],
    settings: &[ProxySettings],
) -> Result<(Vec<Placement>, Environment)> {
    let (dir, _) = root(game)?;
    let mut result = Vec::new();
    let mut env = Environment::new();
    for (owner, base, files) in versions {
        let recipe = files
            .iter()
            .find(|f| f.managed_path == "natives/runekeeper-proxy.json" && f.size <= 65536)
            .ok_or_else(|| invalid("runekeeper-proxy.json"))?;
        let mut bytes = Vec::new();
        open(&base.join(&recipe.managed_path), OFlags::RDONLY)?
            .take(65537)
            .read_to_end(&mut bytes)
            .map_err(io_error)?;
        if Sha256::of(&bytes) != recipe.content_hash {
            return Err(invalid("SHA-256"));
        }
        let recipe: Recipe = serde_json::from_slice(&bytes).map_err(invalid)?;
        if !recipe.requires_game_root
            || !recipe
                .keep_existing
                .iter()
                .all(|n| recipe.files.contains_key(n))
            || files.iter().filter(|f| f.role == FileRole::Proxy).any(|f| {
                !f.managed_path
                    .strip_prefix("natives/")
                    .is_some_and(|n| recipe.files.contains_key(n))
            })
        {
            return Err(invalid("requiresGameRoot / files"));
        }
        add_env(&mut env, &recipe)?;
        for (name, sha256) in recipe.files {
            if !valid_name(&name) {
                return Err(invalid(name));
            }
            let path = format!("natives/{name}");
            let keep_existing = recipe.keep_existing.contains(&name);
            // Native загрузил бы и ME3: импорт помечает DLL рецепта как proxy.
            let f = files
                .iter()
                .find(|f| {
                    f.managed_path == path && f.content_hash == sha256 && f.role != FileRole::Native
                })
                .ok_or_else(|| invalid(&name))?;
            if keep_existing && (f.role != FileRole::Config || f.size > CONFIG_LIMIT) {
                return Err(invalid(name));
            }
            result.push(Placement {
                source: base.join(path),
                name,
                sha256,
                size: f.size,
                keep_existing,
                owner,
                base: None,
            });
        }
    }
    for item in own {
        let (changes, _) = inspect_own_proxy(workspace, item)?;
        if changes != Default::default() {
            return Err(Error::new(
                "PROXY_STORAGE_CHANGED",
                "Файлы своей DLL в хранилище изменились",
                &item.title,
                "Откройте Настройки, раздел «Свои proxy DLL»: примите новую версию или верните прежнюю",
            ));
        }
        for file in &item.files {
            result.push(Placement {
                source: item.files_dir(workspace).join(&file.path),
                name: file.path.clone(),
                sha256: file.sha256,
                size: file.size,
                keep_existing: false,
                owner: item.id,
                base: None,
            });
        }
        if let Some(order) = &item.load_order {
            let key = "WINEDLLOVERRIDES";
            let target = item.target.to_lowercase();
            let rule = format!("{}={order}", target.trim_end_matches(".dll"));
            let merged = super::merge(key, env.get(key).map(String::as_str), &rule)?;
            env.insert(key.into(), merged);
        }
    }
    if result.is_empty() {
        return Err(invalid("proxy"));
    }
    check_layout(result.iter().map(|f| f.name.as_str())).map_err(|e| same_name(e.detail))?;
    // Настройки с прошлой игры действуют, пока сам файл мода не обновился.
    for file in result.iter_mut().filter(|f| !f.keep_existing) {
        let saved = |s: &&ProxySettings| {
            s.owner == file.owner && s.name == file.name && s.base == file.sha256
        };
        if let Some(saved) = settings.iter().find(saved) {
            file.base = Some(file.sha256);
            file.sha256 = saved.sha256;
            file.size = saved.size;
        }
    }
    // Сначала настройки, при восстановлении первыми убираются DLL.
    result.sort_by_key(|f| f.name.to_lowercase().ends_with(".dll"));
    check_destinations(&dir, &result)?;
    ensure_space(
        &game.game_root,
        result
            .iter()
            .fold(1024 * 1024u64, |n, f| n.saturating_add(f.size)),
    )?;
    Ok((result, env))
}

impl Journal {
    async fn save(&mut self, db: &Storage, id: Uuid, op: Operation) -> Result<()> {
        self.operation = op;
        db.record_proxy(id, &serde_json::to_string(self).map_err(invalid)?)
            .await?;
        #[cfg(test)]
        crash::checkpoint();
        Ok(())
    }
}

fn unnamed(dir: &File) -> Result<File> {
    openat2(
        dir,
        ".",
        OFlags::TMPFILE | OFlags::RDWR | OFlags::CLOEXEC,
        Mode::RUSR | Mode::WUSR,
        ResolveFlags::BENEATH,
    )
    .map(File::from)
    .map_err(io_error)
}

fn publish(dir: &File, tmp: &File, path: &str) -> Result<()> {
    let (up, name) = parent(dir, path).map_err(|_| changed(path))?;
    linkat(
        CWD,
        format!("/proc/self/fd/{}", tmp.as_raw_fd()),
        &up,
        name,
        AtFlags::SYMLINK_FOLLOW,
    )
    .map_err(|e| {
        if e == rustix::io::Errno::EXIST {
            occupied(path)
        } else {
            io_error(e)
        }
    })?;
    #[cfg(test)]
    crash::checkpoint();
    up.sync_all().map_err(io_error)
}

/// `saved` — настройки с прошлой игры вместо файла мода.
fn stage(dir: &File, file: &Placement, id: Uuid, saved: Option<&[u8]>) -> Result<File> {
    let mut source: Box<dyn Read> = match saved {
        Some(bytes) => Box::new(bytes),
        None => Box::new(open(&file.source, OFlags::RDONLY)?),
    };
    let mut tmp = unnamed(dir)?;
    fsetxattr(&tmp, OWNER, id.as_bytes(), XattrFlags::CREATE).map_err(io_error)?;
    if io::copy(
        &mut (&mut source).take(file.size.saturating_add(1)),
        &mut tmp,
    )
    .map_err(io_error)?
        != file.size
    {
        return Err(invalid(&file.name));
    }
    tmp.sync_all().map_err(io_error)?;
    tmp.rewind().map_err(io_error)?;
    if Sha256::read(&tmp).map_err(io_error)? != file.sha256 {
        return Err(invalid(&file.name));
    }
    Ok(tmp)
}

fn tagged(file: &File, id: Uuid) -> bool {
    let mut tag = [0; 16];
    fgetxattr(file, OWNER, &mut tag[..]) == Ok(16) && tag == *id.as_bytes()
}

/// Файл поставили мы, и он не изменился. Число жёстких ссылок не важно: снимаем только своё имя.
fn ours(j: &Journal, index: usize, file: &File, id: Uuid) -> Result<bool> {
    Ok(
        Some(file.metadata().map_err(io_error)?.ino()) == j.inodes[index]
            && (j.absorbed.contains(&index) || tagged(file, id))
            && {
                let mut file = file;
                file.rewind().map_err(io_error)?;
                Sha256::read(file).map_err(io_error)? == j.files[index].sha256
            },
    )
}

pub(in crate::session) async fn deploy(
    db: &Storage,
    id: Uuid,
    game: &GameInstallation,
    plan: &ProxyPlan,
) -> Result<()> {
    let (dir, identity) = root(game)?;
    if plan.root != game.game_root {
        return Err(invalid("Game"));
    }
    let missing = check_destinations(&dir, &plan.files)?;
    let profile = db.session(id).await?.profile_id;
    // Для восстановления исходники не нужны.
    let files = plan.files.iter().cloned().map(|file| Placement {
        source: PathBuf::new(),
        ..file
    });
    let mut j = Journal {
        root: plan.root.clone(),
        identity,
        files: files.collect(),
        dirs: vec![],
        removed: BTreeSet::new(),
        absorbed: BTreeSet::new(),
        inodes: vec![None; plan.files.len()],
        operation: Operation::Stage(0),
        moved: None,
    };
    for folder in missing {
        let (up, name) = parent(&dir, &folder).map_err(|_| changed(&folder))?;
        j.dirs.push(folder.clone());
        j.save(db, id, Operation::Mkdir).await?;
        if let Err(e) = mkdirat(&up, name, Mode::from_raw_mode(0o755)) {
            // Папка не наша: убираем её из плана восстановления.
            j.dirs.pop();
            j.save(db, id, Operation::Mkdir).await?;
            return Err(if e == rustix::io::Errno::EXIST {
                changed(&folder)
            } else {
                io_error(e)
            });
        }
        #[cfg(test)]
        crash::checkpoint();
        up.sync_all().map_err(io_error)?;
    }
    for (index, file) in plan.files.iter().enumerate() {
        if file.keep_existing {
            j.save(db, id, Operation::Backup(index)).await?;
            let mut bytes = vec![];
            checked(&dir, file)?
                .take(CONFIG_LIMIT + 1)
                .read_to_end(&mut bytes)
                .map_err(io_error)?;
            if Sha256::of(&bytes) != file.sha256 {
                return Err(changed(&file.name));
            }
            db.backup_proxy_config(id, &file.name, &bytes).await?;
            #[cfg(test)]
            crash::checkpoint();
            continue;
        }
        j.save(db, id, Operation::Stage(index)).await?;
        let saved = match file.base {
            Some(base) => {
                let found = db.proxy_settings_contents(profile, file.owner, &file.name, base);
                Some(found.await?.ok_or_else(|| changed(&file.name))?)
            }
            None => None,
        };
        let tmp = stage(&dir, file, id, saved.as_deref())?;
        #[cfg(test)]
        crash::checkpoint();
        let inode = tmp.metadata().map_err(io_error)?.ino();
        j.inodes[index] = Some(inode);
        j.save(db, id, Operation::Publish(index)).await?;
        if let Err(e) = publish(&dir, &tmp, &file.name) {
            // Имя заняли в последний момент. Там чужой файл, а не наш изменённый.
            if e.code == "PROXY_OCCUPIED" {
                j.inodes[index] = None;
                j.save(db, id, Operation::Stage(index)).await?;
            }
            return Err(e);
        }
        let placed = lookup(&dir, &file.name)?.ok_or_else(|| changed(&file.name))?;
        if !ours(&j, index, &placed, id)? {
            return Err(changed(&file.name));
        }
    }
    j.save(db, id, Operation::Verified).await
}

/// Последняя сверка перед spawn. За время подготовки могли поменять корень или ранний файл.
pub(in crate::session) async fn verify(
    db: &Storage,
    id: Uuid,
    game: &GameInstallation,
) -> Result<()> {
    let j = read(db, id).await?.ok_or_else(|| invalid("journal"))?;
    let (dir, identity) = root(game)?;
    if identity != j.identity || game.game_root != j.root {
        return Err(folder_changed(&game.game_root));
    }
    if j.files.len() != j.inodes.len() || !matches!(j.operation, Operation::Verified) {
        return Err(changed("Game"));
    }
    for (index, file) in j.files.iter().enumerate() {
        if normalized_key(&file.name).is_err() {
            return Err(invalid(&file.name));
        }
        if file.keep_existing {
            checked(&dir, file)?;
            continue;
        }
        let placed = lookup(&dir, &file.name)?.ok_or_else(|| changed(&file.name))?;
        if !ours(&j, index, &placed, id)? {
            return Err(changed(&file.name));
        }
    }
    Ok(())
}

fn folder_changed(path: &Path) -> Error {
    Error::new(
        "PROXY_FOLDER_CHANGED",
        "На месте папки игры другая папка",
        path.display(),
        "Верните папку, в которую Runekeeper положил файлы, или подключите её диск. Если её больше нет, оставьте файлы и закройте сессию",
    )
}

/// Папка из журнала. Номер раздела меняется между загрузками, а путь — при переносе библиотеки,
/// поэтому узнаём её по inode, а файлы — по метке сессии.
/// `others` — папки других установок: перенесённая библиотека без ссылки заводит новую.
fn folder(
    j: &Journal,
    id: Uuid,
    game: &GameInstallation,
    others: &[GameInstallation],
) -> Result<(File, PathBuf)> {
    let mut failure = None;
    let known = [&game.game_root, &j.root];
    for path in known.into_iter().chain(others.iter().map(|g| &g.game_root)) {
        if !path.is_absolute() {
            continue;
        }
        let flags = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::CLOEXEC;
        match openat2(CWD, path, flags, Mode::empty(), ResolveFlags::NO_SYMLINKS) {
            Ok(dir) => {
                let dir = File::from(dir);
                let meta = dir.metadata().map_err(io_error)?;
                // Прежний путь, тот же inode и игра на месте: файлы мог убрать сам человек.
                let same = || -> Result<bool> {
                    Ok(meta.dev() == j.identity.0
                        || !lost_files(&dir, j, id)?
                        || known.contains(&path)
                            && matches!(lookup(&dir, "eldenring.exe"), Ok(Some(_))))
                };
                if meta.ino() == j.identity.1 && same()? {
                    return Ok((dir, path.clone()));
                }
                if known.contains(&path) {
                    failure.get_or_insert_with(|| folder_changed(path));
                }
            }
            Err(rustix::io::Errno::NOENT) => {}
            // Чужая установка, которую не открыть, не мешает ответу о нашей.
            Err(_) if !known.contains(&path) => {}
            Err(e) => {
                failure.get_or_insert_with(|| io_error(e));
            }
        }
    }
    Err(failure.unwrap_or_else(|| {
        Error::new(
            "PROXY_GAME_MISSING",
            "Папки игры нет на месте",
            game.game_root.display(),
            "Если диск отключён, подключите его и повторите. Если игра удалена, закройте сессию без копии",
        )
    }))
}

/// На другом разделе не нашлось ни одного нашего файла: inode мог совпасть случайно.
fn lost_files(dir: &File, j: &Journal, id: Uuid) -> Result<bool> {
    let mut expected = false;
    for (index, file) in j.files.iter().enumerate() {
        if j.inodes.get(index).copied().flatten().is_none() || j.removed.contains(&index) {
            continue;
        }
        expected = true;
        // Уборка могла прерваться после переименования во временное имя.
        let temp = quarantine(&file.name, index, id).1;
        if [&file.name, &temp]
            .into_iter()
            .any(|name| !matches!(lookup(dir, name), Ok(None)))
        {
            return Ok(false);
        }
    }
    Ok(expected)
}

/// Временное имя на время уборки: сам компонент и путь от папки игры.
fn quarantine(name: &str, index: usize, id: Uuid) -> (String, String) {
    let mark = format!(".runekeeper-{id}-{}", index + 1);
    let path = match name.rsplit_once('/') {
        Some((folder, _)) => format!("{folder}/{mark}"),
        None => mark.clone(),
    };
    (mark, path)
}

struct Cleanup<'a> {
    db: &'a Storage,
    id: Uuid,
    profile: Uuid,
    dir: File,
    j: Journal,
}

impl Cleanup<'_> {
    async fn save(&mut self, op: Operation) -> Result<()> {
        self.j.save(self.db, self.id, op).await
    }

    /// Наш файл или настройки, которые изменил плагин: их содержимое сначала сохраняется.
    /// Изменённая DLL и всё, что похоже на программу, остаётся человеку.
    async fn accept(&mut self, index: usize, mut file: File) -> Result<()> {
        if ours(&self.j, index, &file, self.id)? {
            return Ok(());
        }
        let item = self.j.files[index].clone();
        if item.owner.is_nil() || item.name.to_lowercase().ends_with(".dll") {
            return Err(changed(&item.name));
        }
        let inode = file.metadata().map_err(io_error)?.ino();
        let mut bytes = Vec::new();
        file.rewind().map_err(io_error)?;
        (&mut file)
            .take(SETTINGS_LIMIT + 1)
            .read_to_end(&mut bytes)
            .map_err(io_error)?;
        if bytes.len() as u64 > SETTINGS_LIMIT || bytes.starts_with(b"MZ") {
            return Err(changed(&item.name));
        }
        let base = item.base.unwrap_or(item.sha256);
        let hash = Sha256::of(&bytes);
        if hash != item.sha256 {
            self.db
                .save_proxy_settings(self.profile, item.owner, &item.name, base, &bytes)
                .await?;
            #[cfg(test)]
            crash::checkpoint();
        }
        // В журнал это попадёт вместе с намерением переименовать или удалить.
        let file = &mut self.j.files[index];
        file.sha256 = hash;
        file.base = Some(base);
        self.j.inodes[index] = Some(inode);
        self.j.absorbed.insert(index);
        Ok(())
    }

    async fn unlink(&mut self, index: usize) -> Result<()> {
        let (mark, temp) = quarantine(&self.j.files[index].name, index, self.id);
        let Some(file) = lookup(&self.dir, &temp)? else {
            return Ok(());
        };
        self.accept(index, file).await?;
        self.save(Operation::Remove).await?;
        let file = lookup(&self.dir, &temp)?.ok_or_else(|| changed(&temp))?;
        if !ours(&self.j, index, &file, self.id)? {
            return Err(changed(&temp));
        }
        let (up, _) = parent(&self.dir, &temp).map_err(|_| changed(&temp))?;
        unlinkat(&up, &mark, AtFlags::empty()).map_err(io_error)?;
        #[cfg(test)]
        crash::checkpoint();
        up.sync_all().map_err(io_error)
    }

    async fn clear(&mut self, index: usize) -> Result<()> {
        let item = self.j.files[index].clone();
        if normalized_key(&item.name).is_err() {
            return Err(invalid(&item.name));
        }
        if self.j.inodes[index].is_none() {
            return if item.keep_existing {
                self.return_kept(&item).await
            } else {
                Ok(())
            };
        }
        // Прошлая уборка могла прерваться между переименованием и удалением.
        self.unlink(index).await?;
        if let Some(file) = lookup(&self.dir, &item.name)? {
            self.accept(index, file).await?;
            self.save(Operation::Quarantine).await?;
            let (mark, _) = quarantine(&item.name, index, self.id);
            let (up, name) = parent(&self.dir, &item.name).map_err(|_| changed(&item.name))?;
            renameat_with(&up, name, &up, &mark, RenameFlags::NOREPLACE).map_err(io_error)?;
            #[cfg(test)]
            crash::checkpoint();
            up.sync_all().map_err(io_error)?;
            self.unlink(index).await?;
        }
        if lookup(&self.dir, &item.name)?.is_some() {
            return Err(changed(&item.name));
        }
        Ok(())
    }

    async fn return_kept(&mut self, item: &Placement) -> Result<()> {
        if lookup(&self.dir, &item.name)?.is_some() {
            return checked(&self.dir, item).map(drop);
        }
        let Some(bytes) = self.db.proxy_config(self.id, &item.name).await? else {
            return Ok(());
        };
        // Изменённый конфиг убрали вручную, место свободно: возвращаем оригинал.
        if Sha256::of(&bytes) != item.sha256 {
            return Err(changed(&item.name));
        }
        self.save(Operation::Return).await?;
        let mut tmp = unnamed(&self.dir)?;
        tmp.write_all(&bytes).map_err(io_error)?;
        tmp.sync_all().map_err(io_error)?;
        publish(&self.dir, &tmp, &item.name)?;
        checked(&self.dir, item).map(drop)
    }

    /// Удаляется только пустая папка. С чужими файлами или подменённая остаётся как есть.
    async fn remove_dirs(&mut self) -> Result<()> {
        use rustix::io::Errno;
        while let Some(folder) = self.j.dirs.last().cloned() {
            if normalized_key(&folder).is_err() {
                return Err(invalid(&folder));
            }
            if let Ok((up, name)) = parent(&self.dir, &folder) {
                self.save(Operation::Rmdir).await?;
                match unlinkat(&up, name, AtFlags::REMOVEDIR) {
                    Ok(()) | Err(Errno::NOENT | Errno::NOTEMPTY | Errno::EXIST | Errno::NOTDIR) => {
                    }
                    Err(e) => return Err(io_error(e)),
                }
                #[cfg(test)]
                crash::checkpoint();
                up.sync_all().map_err(io_error)?;
            }
            self.j.dirs.pop();
        }
        Ok(())
    }
}

pub(in crate::session) async fn restore(
    db: &Storage,
    id: Uuid,
    game: &GameInstallation,
) -> Result<()> {
    let Some(mut j) = read(db, id).await? else {
        return Ok(());
    };
    if j.files.len() != j.inodes.len() {
        return Err(super::damaged("files / inodes"));
    }
    let (dir, path) = folder(&j, id, game, &db.installations().await?)?;
    // Папка под другой установкой: сначала называем её, убираем только по повторной команде.
    if path != game.game_root && path != j.root && j.moved.as_ref() != Some(&path) {
        j.moved = Some(path.clone());
        db.record_proxy(id, &serde_json::to_string(&j).map_err(invalid)?)
            .await?;
        return Err(Error::new(
            "PROXY_GAME_MOVED",
            "Папка игры переехала, временные файлы лежат на новом месте",
            path.display(),
            "Проверьте путь и повторите восстановление: Runekeeper уберёт свои файлы оттуда",
        ));
    }
    disown_unpublished(&dir, &mut j, id);
    let mut work = Cleanup {
        db,
        id,
        profile: db.session(id).await?.profile_id,
        dir,
        j,
    };
    // Конфликт одного файла не оставляет в папке остальные.
    let mut failed: Vec<Error> = Vec::new();
    for index in (0..work.j.files.len()).rev() {
        if work.j.removed.contains(&index) {
            continue;
        }
        match work.clear(index).await {
            Ok(()) => {
                work.j.removed.insert(index);
            }
            Err(e) => failed.push(e),
        }
    }
    if let Some(first) = failed.first().cloned() {
        work.save(Operation::Conflict).await?;
        let names: Vec<_> = failed.into_iter().map(|e| e.detail).collect();
        return Err(Error {
            detail: names.join(", "),
            ..first
        });
    }
    work.remove_dirs().await?;
    #[cfg(test)]
    crash::checkpoint();
    db.finish_proxy(id).await
}

/// Обрыв между намерением и публикацией. Файл без нашей метки на этом месте — чужой.
fn disown_unpublished(dir: &File, j: &mut Journal, id: Uuid) {
    if let Operation::Publish(index) = j.operation
        && let Some(file) = j.files.get(index)
        && !matches!(lookup(dir, &file.name), Ok(Some(found)) if tagged(&found, id))
    {
        j.inodes[index] = None;
    }
}

pub(in crate::session) async fn inspect(
    db: &Storage,
    id: Uuid,
    game: &GameInstallation,
) -> Result<Option<ProxyReport>> {
    let Some(raw) = db.proxy_journal(id).await? else {
        return Ok(None);
    };
    let mut report = ProxyReport {
        folder: game.game_root.clone(),
        state: FolderState::JournalDamaged,
        files: vec![],
        digest: String::new(),
    };
    let journal = read(db, id).await.ok().flatten();
    if let Some(mut j) = journal.filter(|j| j.files.len() == j.inodes.len()) {
        let found = folder(&j, id, game, &db.installations().await?);
        report.state = match &found {
            Ok(_) => FolderState::Found,
            Err(e) if e.code == "PROXY_GAME_MISSING" => FolderState::Missing,
            Err(e) if e.code == "PROXY_FOLDER_CHANGED" => FolderState::Other,
            Err(_) => FolderState::Unreadable,
        };
        if let Ok((dir, path)) = found {
            report.folder = path;
            disown_unpublished(&dir, &mut j, id);
            for index in 0..j.files.len() {
                if !j.removed.contains(&index) {
                    report.files.extend(left(&dir, &j, index, id));
                }
            }
        } else {
            for (index, file) in j.files.iter().enumerate() {
                if !j.removed.contains(&index) && j.inodes[index].is_some() {
                    report.files.push(LeftFile {
                        path: file.name.clone(),
                        state: LeftState::Unknown,
                    });
                }
            }
        }
    }
    let seen = serde_json::to_vec(&(&report, raw)).map_err(invalid)?;
    report.digest = Sha256::of(&seen).to_string();
    Ok(Some(report))
}

fn left(dir: &File, j: &Journal, index: usize, id: Uuid) -> Vec<LeftFile> {
    let item = &j.files[index];
    if item.keep_existing {
        let state = LeftState::KeptChanged;
        let path = item.name.clone();
        let intact = checked(dir, item).is_ok();
        return (!intact)
            .then_some(LeftFile { path, state })
            .into_iter()
            .collect();
    }
    if j.inodes[index].is_none() {
        return vec![];
    }
    let (_, temp) = quarantine(&item.name, index, id);
    [item.name.clone(), temp]
        .into_iter()
        .filter_map(|path| {
            let state = match lookup(dir, &path) {
                Ok(None) => return None,
                Ok(Some(file)) if matches!(ours(j, index, &file, id), Ok(true)) => {
                    LeftState::Placed
                }
                _ => LeftState::Changed,
            };
            Some(LeftFile { path, state })
        })
        .collect()
}
