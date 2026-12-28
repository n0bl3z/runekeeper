//! Выбор Windows ME3 для ручной установки. В IPC передаётся только UUID уже найденной пары.
use std::{
    fs, io,
    path::{Path, PathBuf},
};

use er_core::{Error, InstallationStatus, Result, Runtime, RuntimeKind, SourceKind};
use er_platform::{APP_ID, Discovery, check_wine};
use serde::Serialize;
use uuid::Uuid;

use crate::{
    core::{Core, blocking},
    views::RuntimeView,
};

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OptionView {
    label: String,
    has_saves: bool,
    preferred: bool,
    problem: Option<String>,
}

#[derive(Serialize)]
pub struct Space {
    bytes: u64,
    free: u64,
}

fn for_windows(mut r: Runtime) -> Result<Runtime> {
    if r.kind != RuntimeKind::SteamProton || r.steam_dir.is_none() || r.prefix_path.is_none() {
        return Err(Error::new(
            "PREFIX_REQUIRED",
            "Для Proton нужен готовый префикс игры",
            "pfx",
            "Выберите префикс с сохранениями или настройте отдельный Wine",
        ));
    }
    // У двух библиотек бывает общий compatdata через ссылку. Запоминаем
    // фактический путь, чтобы смена ссылки не перенаправила запись сейва.
    if let Some(path) = &mut r.prefix_path
        && let Ok(real) = path.canonicalize()
    {
        *path = real;
    }
    r.id = Uuid::new_v4();
    r.kind = RuntimeKind::WineCustom;
    check_wine(&r)?;
    Ok(r)
}

pub fn describe(view: &mut RuntimeView, d: &Discovery, r: &Runtime) {
    let prefix = d
        .prefixes
        .iter()
        .find(|p| Some(&p.path) == r.prefix_path.as_ref() && p.steam_dir == r.steam_dir);
    if r.kind == RuntimeKind::SteamProton {
        let path = r.prefix_path.as_deref();
        let label = prefix
            .and_then(|p| er_platform::proton_label(p.steam_dir.as_ref()?, p.compat_id?))
            .unwrap_or_else(|| "Префикс Elden Ring".into());
        // config_info хранит путь к библиотекам последней использованной сборки.
        let preferred = path
            .and_then(Path::parent)
            .zip(r.runner_path.as_deref().and_then(Path::parent))
            .is_some_and(|(dir, tool)| {
                let info = dir.join("config_info");
                info.symlink_metadata()
                    .is_ok_and(|m| m.is_file() && m.len() <= 65536)
                    && fs::read_to_string(info)
                        .is_ok_and(|s| s.lines().any(|line| Path::new(line).starts_with(tool)))
            });
        let problem = for_windows(r.clone())
            .err()
            .map(|e| format!("{}. {}", e.message, e.fix));
        view.proton = Some(OptionView {
            label,
            preferred,
            problem,
            has_saves: path.is_some_and(er_launch::saves::has_saves),
        });
    }
    for game in d.installations.iter().map(|g| &g.installation) {
        let a = d.assess(game, r);
        let reason = match r.kind {
            RuntimeKind::SteamProton if game.source_kind == SourceKind::Manual =>
                Some("Для игры вне Steam выберите Proton с Windows ME3 или настройте Wine".to_owned()),
            RuntimeKind::SteamProton if prefix.and_then(|p| p.compat_id) != Some(APP_ID) =>
                Some("Steam использует собственный префикс игры. Выберите его или запустите игру в Steam для его создания".to_owned()),
            RuntimeKind::SteamProton if a.status != InstallationStatus::Supported =>
                Some("Для нативного ME3 выберите клиент Steam, в котором установлена игра, без Flatpak".to_owned()),
            RuntimeKind::SteamProton if a.reasons.iter().any(|e| e.code == "MULTIPLE_PREFIXES") =>
                Some("В библиотеках несколько префиксов игры. Оставьте подключённой библиотеку с нужным сохранением".to_owned()),
            RuntimeKind::WineCustom if game.source_kind == SourceKind::Steam =>
                Some("Для этой установки выберите Proton из Steam с нативным ME3".to_owned()),
            _ if matches!(a.status, InstallationStatus::Unsupported | InstallationStatus::Missing) =>
                a.reasons.first().map(|e| format!("{}. {}", e.message, e.fix)),
            _ => None
        };
        if let Some(reason) = reason {
            view.unavailable.insert(game.id, reason);
        }
    }
}

impl Core {
    pub async fn proton_space(&self, id: Uuid) -> Result<Space> {
        let runtime = for_windows(self.find_runtime(id).await?)?;
        let data = self.workspace.locations().data.clone();
        blocking(move || estimate(&runtime, &data)).await?
    }

    pub async fn configure_proton(&self, id: Uuid, copy: bool) -> Result<Uuid> {
        let mut runtime = for_windows(self.find_runtime(id).await?)?;
        let data = self.workspace.locations().data.clone();
        let mut staged = None;
        if copy {
            let (dir, updated) = blocking(move || duplicate(runtime, &data)).await??;
            staged = Some(dir);
            runtime = updated;
        }
        let saved = er_platform::save_runtime(&self.db, runtime).await?;
        if let Some(dir) = staged {
            let _ = dir.keep();
        }
        self.scan(true).await?;
        Ok(saved.id)
    }
}

fn copy_error(e: io::Error) -> Error {
    Error::new(
        "PREFIX_COPY_FAILED",
        "Не удалось подготовить отдельный префикс",
        e,
        "Закройте игру и Wine, проверьте место, доступ и ссылки в префиксе или выберите другой префикс",
    )
}

fn estimate(runtime: &Runtime, data: &Path) -> Result<Space> {
    let source = runtime
        .prefix_path
        .as_deref()
        .expect("проверено for_windows");
    let data = data.canonicalize().map_err(copy_error)?;
    if data.starts_with(source.parent().expect("абсолютный pfx")) {
        return Err(copy_error(io::Error::other(
            "Данные Runekeeper внутри compatdata",
        )));
    }
    Ok(Space {
        bytes: transfer(source, None).map_err(copy_error)?,
        free: fs4::available_space(&data).map_err(copy_error)?,
    })
}

fn duplicate(mut runtime: Runtime, data: &Path) -> Result<(tempfile::TempDir, Runtime)> {
    let space = estimate(&runtime, data)?;
    er_storage::ensure_space(data, space.bytes)?;
    let root = tempfile::Builder::new()
        .prefix("proton-")
        .tempdir_in(data.canonicalize().map_err(copy_error)?)
        .map_err(copy_error)?;
    let source = runtime
        .prefix_path
        .as_deref()
        .expect("проверено for_windows");
    if transfer(source, Some(root.path())).map_err(copy_error)? != space.bytes {
        return Err(copy_error(io::Error::other("Размер префикса изменился")));
    }
    runtime.prefix_path = Some(root.path().join("pfx"));
    runtime.capabilities.insert("prefix_copy".into());
    check_wine(&runtime)?;
    Ok((root, runtime))
}

// При оценке и копировании обходим только pfx и метаданные Proton. Никогда не обходим
// ссылки (в том числе Z:), не создаём жёстких ссылок и не копируем lock или шейдеры.
fn transfer(pfx: &Path, to: Option<&Path>) -> io::Result<u64> {
    let root = pfx.parent().expect("абсолютный pfx");
    let mut files = vec![PathBuf::from("pfx")];
    for name in ["version", "config_info", "tracked_files"] {
        let file = root.join(name);
        if file.try_exists()? {
            if !file.symlink_metadata()?.is_file() {
                return Err(io::Error::other("Ссылка вместо метаданных Proton"));
            }
            if name == "tracked_files" {
                use std::io::BufRead;
                for line in io::BufReader::new(fs::File::open(file)?).lines() {
                    if Path::new(line?.trim())
                        .components()
                        .any(|c| !matches!(c, std::path::Component::Normal(_)))
                    {
                        return Err(io::Error::other("Небезопасный путь в tracked_files"));
                    }
                }
            }
            files.push(name.into());
        }
    }
    let mut bytes = 0u64;
    while let Some(relative) = files.pop() {
        let from = root.join(&relative);
        let dest = to.map(|path| path.join(&relative));
        let meta = from.symlink_metadata()?;
        if meta.is_symlink() {
            let Some(new) = dest else { continue };
            copy_link(pfx, &from, &new)?;
        } else if meta.is_dir() {
            if let Some(new) = dest {
                fs::create_dir(new)?;
            }
            for entry in fs::read_dir(&from)? {
                let name = entry?.file_name();
                // Остальные диски могут вести в исходный префикс или на устройства.
                if relative == Path::new("pfx/dosdevices") && name != "c:" && name != "z:" {
                    continue;
                }
                files.push(relative.join(name));
            }
        } else if meta.is_file() {
            bytes = bytes.saturating_add(meta.len());
            if let Some(new) = dest
                && (fs::copy(&from, new)? != meta.len()
                    || from.symlink_metadata()?.modified()? != meta.modified()?)
            {
                return Err(io::Error::other("Файл изменился во время копирования"));
            }
        } else {
            return Err(io::Error::other("В префиксе есть специальный файл"));
        }
    }
    Ok(bytes)
}

#[cfg(unix)]
fn copy_link(pfx: &Path, from: &Path, dest: &Path) -> io::Result<()> {
    use std::os::unix::fs::symlink;
    let target = from.canonicalize()?;
    if from == pfx.join("dosdevices/z:") && target == Path::new("/") {
        return symlink("/", dest);
    }
    if let Ok(inside) = target.strip_prefix(pfx) {
        // Даже абсолютная ссылка C: должна указывать внутрь новой копии.
        let depth = from.strip_prefix(pfx).unwrap().components().count();
        return symlink(dest.ancestors().nth(depth).unwrap().join(inside), dest);
    }
    // У Proton DLL и шрифты обычно являются ссылками на установленный дистрибутив.
    if !target.starts_with(pfx.parent().expect("абсолютный pfx"))
        && target.is_file()
        && target.ancestors().any(|root| {
            root.ends_with("files")
                && root
                    .parent()
                    .is_some_and(|dir| dir.join("proton").is_file())
        })
    {
        return symlink(target, dest);
    }
    Err(io::Error::other("Внешняя ссылка в префиксе"))
}

#[cfg(not(unix))]
fn copy_link(_: &Path, _: &Path, _: &Path) -> io::Result<()> {
    Err(io::Error::other("Proton поддерживается только на Linux"))
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use std::os::unix::fs::{PermissionsExt, symlink};

    #[test]
    fn copy_is_independent_and_preserves_only_safe_links() {
        let base = tempfile::tempdir().unwrap();
        let path = base.path().canonicalize().unwrap();
        let pfx = path.join("compat/pfx");
        for dir in ["drive_c/users", "dosdevices"] {
            fs::create_dir_all(pfx.join(dir)).unwrap();
        }
        let runner = path.join("proton");
        fs::write(&runner, "").unwrap();
        fs::set_permissions(&runner, fs::Permissions::from_mode(0o700)).unwrap();
        fs::write(pfx.join("system.reg"), "#arch=win64\n").unwrap();
        fs::write(pfx.join("user.reg"), "source").unwrap();
        fs::write(path.join("compat/version"), "11.0-100").unwrap();
        fs::write(path.join("compat/pfx.lock"), "lock").unwrap();
        symlink(pfx.join("drive_c"), pfx.join("dosdevices/c:")).unwrap();
        symlink("/", pfx.join("dosdevices/z:")).unwrap();
        symlink("../drive_c", pfx.join("dosdevices/d:")).unwrap();
        let source = Runtime {
            id: Uuid::new_v4(),
            kind: RuntimeKind::SteamProton,
            runner_path: Some(runner),
            runner_version: None,
            prefix_path: Some(pfx.clone()),
            steam_dir: Some(path.clone()),
            steam_runtime: None,
            work_dir: None,
            capabilities: Default::default(),
        };
        let r = for_windows(source).unwrap();
        assert_eq!(estimate(&r, &path).unwrap().bytes, 26);
        let (temp, copied) = duplicate(r.clone(), &path).unwrap();
        let target = copied.prefix_path.unwrap();
        fs::write(target.join("user.reg"), "modified").unwrap();
        assert_eq!(fs::read_to_string(pfx.join("user.reg")).unwrap(), "source");
        assert_eq!(
            target.join("dosdevices/c:").canonicalize().unwrap(),
            target.join("drive_c")
        );
        assert!(!target.join("dosdevices/d:").exists());
        assert!(!temp.path().join("pfx.lock").exists());
        symlink(&path, pfx.join("outside")).unwrap();
        assert!(duplicate(r.clone(), &path).is_err());
        fs::write(path.join("compat/tracked_files"), "../user.reg\n").unwrap();
        assert!(estimate(&r, &path).is_err());
    }
}
