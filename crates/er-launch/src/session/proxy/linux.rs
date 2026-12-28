//! Пути в Game относительные, без ссылок внутри. Все изменения относительно проверенного дескриптора.
//! O_TMPFILE исчезает при падении до linkat. linkat никогда не заменяет занятую цель.
use er_core::{Error, FileRole, GameInstallation, ModFile, Result, Sha256, normalized_key};
use er_storage::{
    OwnProxy, Storage, Workspace, check_layout, ensure_space, inspect_own_proxy, same_name,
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

use super::{Journal, Operation, Placement, ProxyPlan, invalid, read};

#[cfg(test)]
mod crash;
const OWNER: &str = "user.runekeeper.session";
const GRAPHICS: &[&str] = &["dxgi.dll", "d3d9.dll", "d3d11.dll", "d3d12.dll"];
const CONFIG_LIMIT: u64 = 1024 * 1024;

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

fn valid_name(name: &str) -> bool {
    GRAPHICS.contains(&name)
        || (name.len() <= 100
            && name.starts_with(|c: char| c.is_ascii_alphanumeric())
            && name
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
            && (name.ends_with(".ini") || name.ends_with(".toml")))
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
                    if !GRAPHICS.contains(&dll.as_str()) || !recipe.files.contains_key(&dll) {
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
    versions: Vec<(PathBuf, Vec<ModFile>)>,
    workspace: &Workspace,
    own: &[OwnProxy],
) -> Result<(Vec<Placement>, Environment)> {
    let (dir, _) = root(game)?;
    let mut result = Vec::new();
    let mut env = Environment::new();
    for (base, files) in versions {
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
            || recipe.files.len() > 32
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
            let role = if GRAPHICS.contains(&name.as_str()) {
                FileRole::Proxy
            } else {
                FileRole::Config
            };
            let f = files
                .iter()
                .find(|f| f.managed_path == path && f.content_hash == sha256 && f.role == role)
                .ok_or_else(|| invalid(&name))?;
            if keep_existing && (role != FileRole::Config || f.size > CONFIG_LIMIT) {
                return Err(invalid(name));
            }
            result.push(Placement {
                source: base.join(path),
                name,
                sha256,
                size: f.size,
                keep_existing,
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
            changed(path)
        } else {
            io_error(e)
        }
    })?;
    #[cfg(test)]
    crash::checkpoint();
    up.sync_all().map_err(io_error)
}

fn stage(dir: &File, file: &Placement, id: Uuid) -> Result<File> {
    let mut source = open(&file.source, OFlags::RDONLY)?;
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

fn owned(dir: &File, name: &str, id: Uuid, inode: u64, hash: Sha256) -> Result<bool> {
    let Some(input) = lookup(dir, name)? else {
        return Ok(false);
    };
    let mut tag = [0; 16];
    let meta = input.metadata().map_err(io_error)?;
    if meta.ino() != inode
        || meta.nlink() != 1
        || fgetxattr(&input, OWNER, &mut tag[..]) != Ok(16)
        || tag != *id.as_bytes()
        || Sha256::read(&input).map_err(io_error)? != hash
    {
        return Err(changed(name));
    }
    Ok(true)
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
        inodes: vec![None; plan.files.len()],
        operation: Operation::Stage(0),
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
        let tmp = stage(&dir, file, id)?;
        #[cfg(test)]
        crash::checkpoint();
        let inode = tmp.metadata().map_err(io_error)?.ino();
        j.inodes[index] = Some(inode);
        j.save(db, id, Operation::Publish(index)).await?;
        publish(&dir, &tmp, &file.name)?;
        if !owned(&dir, &file.name, id, inode, file.sha256)? {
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
    if identity != j.identity
        || game.game_root != j.root
        || j.files.len() != j.inodes.len()
        || !matches!(j.operation, Operation::Verified)
    {
        return Err(changed("Game"));
    }
    for (file, inode) in j.files.iter().zip(j.inodes) {
        if normalized_key(&file.name).is_err() {
            return Err(invalid(&file.name));
        }
        if file.keep_existing {
            checked(&dir, file)?;
        } else if !owned(
            &dir,
            &file.name,
            id,
            inode.ok_or_else(|| changed(&file.name))?,
            file.sha256,
        )? {
            return Err(changed(&file.name));
        }
    }
    Ok(())
}

pub(in crate::session) async fn restore(
    db: &Storage,
    id: Uuid,
    game: &GameInstallation,
) -> Result<()> {
    let Some(mut j) = read(db, id).await? else {
        return Ok(());
    };
    let (dir, identity) = root(game)?;
    if identity != j.identity || game.game_root != j.root || j.files.len() != j.inodes.len() {
        return Err(changed("Game"));
    }
    while let Some(file) = j.files.last().cloned() {
        if normalized_key(&file.name).is_err() {
            return Err(invalid(&file.name));
        }
        if let Some(inode) = j.inodes.last().copied().flatten() {
            let mark = format!(".runekeeper-{id}-{}", j.files.len());
            let temp = match file.name.rsplit_once('/') {
                Some((folder, _)) => format!("{folder}/{mark}"),
                None => mark.clone(),
            };
            if owned(&dir, &file.name, id, inode, file.sha256)? {
                j.save(db, id, Operation::Quarantine).await?;
                let (up, name) = parent(&dir, &file.name).map_err(|_| changed(&file.name))?;
                renameat_with(&up, name, &up, &mark, RenameFlags::NOREPLACE).map_err(io_error)?;
                #[cfg(test)]
                crash::checkpoint();
                up.sync_all().map_err(io_error)?;
            }
            // После падения между rename и unlink продолжаем с временного имени.
            if owned(&dir, &temp, id, inode, file.sha256)? {
                j.save(db, id, Operation::Remove).await?;
                if owned(&dir, &temp, id, inode, file.sha256)? {
                    let (up, _) = parent(&dir, &temp).map_err(|_| changed(&file.name))?;
                    unlinkat(&up, &mark, AtFlags::empty()).map_err(io_error)?;
                    #[cfg(test)]
                    crash::checkpoint();
                    up.sync_all().map_err(io_error)?;
                }
            }
            if lookup(&dir, &file.name)?.is_some() || lookup(&dir, &temp)?.is_some() {
                return Err(changed(&file.name));
            }
        } else if file.keep_existing {
            if lookup(&dir, &file.name)?.is_some() {
                checked(&dir, &file)?;
            } else if let Some(bytes) = db.proxy_config(id, &file.name).await? {
                // Изменённый конфиг убрали вручную, место свободно: возвращаем оригинал.
                if Sha256::of(&bytes) != file.sha256 {
                    return Err(changed(&file.name));
                }
                j.save(db, id, Operation::Return).await?;
                let mut tmp = unnamed(&dir)?;
                tmp.write_all(&bytes).map_err(io_error)?;
                tmp.sync_all().map_err(io_error)?;
                publish(&dir, &tmp, &file.name)?;
                checked(&dir, &file)?;
            }
        }
        j.files.pop();
        j.inodes.pop();
    }
    while let Some(folder) = j.dirs.last().cloned() {
        if normalized_key(&folder).is_err() {
            return Err(invalid(&folder));
        }
        // Удаляется только пустая папка. С чужими файлами или подменённая остаётся как есть.
        if let Ok((up, name)) = parent(&dir, &folder) {
            use rustix::io::Errno;
            j.save(db, id, Operation::Rmdir).await?;
            match unlinkat(&up, name, AtFlags::REMOVEDIR) {
                Ok(()) | Err(Errno::NOENT | Errno::NOTEMPTY | Errno::EXIST | Errno::NOTDIR) => {}
                Err(e) => return Err(io_error(e)),
            }
            #[cfg(test)]
            crash::checkpoint();
            up.sync_all().map_err(io_error)?;
        }
        j.dirs.pop();
    }
    #[cfg(test)]
    crash::checkpoint();
    db.finish_proxy(id).await
}
