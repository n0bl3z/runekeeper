//! Среды запуска. Поиск только предлагает варианты, выбирает пользователь.
use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
};

use er_core::{Error, InstallationStatus, Result, Runtime, RuntimeKind};
use uuid::Uuid;

use crate::{
    APP_ID, Sources, SteamClient,
    files::{children, first_line, read_vdf, warning},
};

/// Флаг `Runtime::capabilities`: среда принадлежит Steam во Flatpak.
pub const FLATPAK: &str = "flatpak";

/// Найденный Proton, Wine или прямой запуск в Windows.
#[derive(Clone, Debug)]
pub struct Runner {
    pub kind: RuntimeKind,
    pub name: String,
    /// Скрипт `proton` или файл `wine`.
    pub path: Option<PathBuf>,
    pub version: Option<String>,
    pub steam_dir: Option<PathBuf>,
    /// Steam Linux Runtime, который нужен этому Proton.
    pub steam_runtime: Option<String>,
    pub flatpak: bool,
    pub status: InstallationStatus,
    pub issues: Vec<Error>,
}

/// Найденный prefix. `path` — папка с `drive_c`, для Proton это `compatdata/<id>/pfx`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Prefix {
    pub kind: RuntimeKind,
    pub path: PathBuf,
    pub steam_dir: Option<PathBuf>,
    /// Имя папки в `compatdata`. У ярлыков Steam оно не равно AppID игры.
    pub compat_id: Option<u32>,
    /// Версия Proton, которая последней обновляла prefix.
    pub proton_version: Option<String>,
    /// В prefix есть папка данных Elden Ring.
    pub has_game_data: bool,
}

impl Runner {
    /// Среда из явно выбранных частей. Proton создаст prefix сам, Wine нужен готовый.
    pub fn runtime(&self, prefix: Option<&Prefix>) -> Result<Runtime> {
        let fits = match prefix {
            Some(prefix) => prefix.kind == self.kind && prefix.steam_dir == self.steam_dir,
            None => self.kind != RuntimeKind::WineCustom,
        };
        if !fits {
            return Err(Error::new(
                "RUNTIME_PREFIX_MISMATCH",
                "Prefix не подходит к выбранной среде",
                format!("{}: {:?}", self.name, prefix.map(|p| &p.path)),
                "Для Proton выберите prefix того же Steam, для Wine — готовый prefix Wine",
            ));
        }
        Ok(Runtime {
            id: Uuid::new_v4(),
            kind: self.kind,
            runner_path: self.path.clone(),
            runner_version: self.version.clone(),
            prefix_path: prefix.map(|p| p.path.clone()),
            work_dir: None,
            steam_dir: self.steam_dir.clone(),
            steam_runtime: self.steam_runtime.clone(),
            capabilities: if self.flatpak {
                BTreeSet::from([FLATPAK.to_owned()])
            } else {
                BTreeSet::new()
            },
        })
    }
}

/// Wine, указанный вручную или найденный в `PATH`. Файл не запускается, версия неизвестна.
pub fn wine_runner(path: &Path) -> Result<Runner> {
    let path = std::path::absolute(path)
        .ok()
        .filter(|path| path.is_file())
        .ok_or_else(|| {
            Error::new(
                "RUNNER_NOT_FOUND",
                "Файл среды запуска не найден",
                path.display(),
                "Укажите исполняемый файл wine",
            )
        })?;
    Ok(Runner {
        kind: RuntimeKind::WineCustom,
        name: "Wine".into(),
        path: Some(path),
        version: None,
        steam_dir: None,
        steam_runtime: None,
        flatpak: false,
        status: InstallationStatus::Experimental,
        issues: vec![warning(
            "WINE_EXPERIMENTAL",
            "Запуск через отдельный Wine пока не проверен",
            "",
            "Для проверенного сценария используйте игру и Proton из Steam",
        )],
    })
}

/// Отдельный префикс должен быть уже инициализирован. Проверка не запускает Wine.
pub fn check_wine(runtime: &Runtime) -> Result<()> {
    use std::io::Read;
    let proton = runtime.steam_dir.is_some();
    if !proton
        && runtime.runner_path.as_deref().is_some_and(|path| {
            path.parent().is_some_and(|bin| bin.ends_with("files/bin"))
                && path
                    .ancestors()
                    .nth(3)
                    .is_some_and(|tool| tool.join("proton").is_file())
        })
    {
        return Err(Error::new(
            "RUNTIME_UNSUPPORTED",
            "Выбран встроенный Wine без скрипта Proton",
            "files/bin/wine",
            "На Главной выберите Proton с Windows ME3 или укажите отдельный Wine",
        ));
    }
    let executable = runtime.runner_path.as_deref().is_some_and(|path| {
        if !path.is_absolute()
            || !matches!(
                (proton, path.file_name().and_then(|s| s.to_str())),
                (false, Some("wine" | "wine64")) | (true, Some("proton"))
            )
        {
            return false;
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            path.metadata()
                .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
        }
        #[cfg(not(unix))]
        {
            false
        }
    });
    if proton
        && (!executable
            || !runtime.steam_dir.as_ref().is_some_and(|p| p.is_dir())
            || !runtime
                .prefix_path
                .as_deref()
                .is_some_and(|p| p.ends_with("pfx")))
    {
        return Err(Error::new(
            "RUNTIME_UNSUPPORTED",
            "Не найден исполняемый скрипт Proton, клиент Steam или папка pfx",
            "proton run",
            "Подключите диск с Proton и префиксом, повторите поиск или настройте отдельный Wine",
        ));
    }
    if !executable || runtime.kind != RuntimeKind::WineCustom {
        return Err(Error::new(
            "RUNTIME_UNSUPPORTED",
            "Нужен исполняемый файл Wine для Linux",
            "wine или wine64",
            "Выберите доверенный Wine или готовую среду Proton в мастере",
        ));
    }
    let valid = runtime.prefix_path.as_deref().is_some_and(|p| {
        let mut header = [0; 256];
        p.is_absolute()
            && p.canonicalize().is_ok_and(|real| real == p)
            && p.join("drive_c/users")
                .symlink_metadata()
                .is_ok_and(|m| m.is_dir())
            && p.join("drive_c")
                .symlink_metadata()
                .is_ok_and(|m| m.is_dir())
            && p.join("dosdevices/c:")
                .canonicalize()
                .is_ok_and(|c| c == p.join("drive_c"))
            && p.join("dosdevices/z:")
                .canonicalize()
                .is_ok_and(|z| z == Path::new("/"))
            && ["system.reg", "user.reg"]
                .iter()
                .all(|name| p.join(name).symlink_metadata().is_ok_and(|m| m.is_file()))
            && std::fs::File::open(p.join("system.reg"))
                .and_then(|mut f| f.read(&mut header))
                .is_ok_and(|n| {
                    header[..n]
                        .split(|&b| b == b'\n')
                        .any(|line| line == b"#arch=win64")
                })
    });
    if !valid {
        return Err(Error::new(
            "PREFIX_MISMATCH",
            "Префикс Wine не готов к запуску",
            "Нужны win64, реестр, drive_c/users, C: → drive_c и Z: → /",
            "Выберите готовый 64-битный префикс игры с дисками C: и Z:",
        ));
    }
    Ok(())
}

/// Prefix Wine, указанный вручную или стандартный. Не создаётся, если его нет.
pub fn wine_prefix(path: &Path) -> Result<Prefix> {
    let path = dunce::canonicalize(path)
        .ok()
        .filter(|path| path.join("drive_c").is_dir())
        .ok_or_else(|| {
            Error::new(
                "PREFIX_NOT_FOUND",
                "Папка не является prefix Wine",
                path.display(),
                "Укажите папку, в которой есть drive_c",
            )
        })?;
    Ok(Prefix {
        kind: RuntimeKind::WineCustom,
        has_game_data: has_game_data(&path),
        path,
        steam_dir: None,
        compat_id: None,
        proton_version: None,
    })
}

pub(crate) fn runners(
    sources: &Sources,
    clients: &[SteamClient],
    issues: &mut Vec<Error>,
) -> Vec<Runner> {
    let mut found: Vec<Runner> = Vec::new();
    if cfg!(windows) {
        found.push(Runner {
            kind: RuntimeKind::WindowsNative,
            name: "Windows".into(),
            path: None,
            version: None,
            steam_dir: None,
            steam_runtime: None,
            flatpak: false,
            status: InstallationStatus::Detected,
            issues: Vec::new(),
        });
        return found;
    }
    for client in clients {
        let mut tools = Vec::new();
        for library in &client.libraries {
            for dir in children(&library.join("steamapps/common"), issues) {
                if dir.join("toolmanifest.vdf").is_file() {
                    let name = dir.file_name().unwrap_or_default().to_string_lossy();
                    tools.push((name.into_owned(), dir.clone()));
                }
            }
        }
        let mut tool_dirs = vec![client.dir.join("compatibilitytools.d")];
        if !client.flatpak {
            tool_dirs.extend(sources.tool_dirs.iter().cloned());
        }
        for dir in tool_dirs {
            for entry in children(&dir, issues) {
                custom_tools(&entry, &mut tools, issues);
            }
        }
        for (name, dir) in tools {
            // Без скрипта proton это Steam Linux Runtime или инструмент для нативных игр.
            let Ok(path) = dunce::canonicalize(dir.join("proton")) else {
                continue;
            };
            let known = |r: &Runner| {
                r.path.as_ref() == Some(&path) && r.steam_dir.as_ref() == Some(&client.dir)
            };
            if path.is_file() && !found.iter().any(known) {
                found.push(proton(client, name, &dir, path));
            }
        }
    }
    // Как и в оболочке, действует первый wine из PATH.
    found.extend(
        sources
            .path_dirs
            .iter()
            .find_map(|dir| wine_runner(&dir.join("wine")).ok()),
    );
    found
}

/// Описание стороннего инструмента: папка с `compatibilitytool.vdf` или отдельный `.vdf`.
fn custom_tools(entry: &Path, tools: &mut Vec<(String, PathBuf)>, issues: &mut Vec<Error>) {
    let file = if entry.is_dir() {
        entry.join("compatibilitytool.vdf")
    } else if entry.extension().is_some_and(|ext| ext == "vdf") {
        entry.to_path_buf()
    } else {
        return;
    };
    let base = file.parent().expect("у файла есть папка");
    let doc = match read_vdf(&file) {
        Ok(Some(doc)) => doc,
        Ok(None) => return,
        Err(e) => {
            issues.push(warning(
                "TOOL_MANIFEST_BROKEN",
                "Не удалось прочитать описание Proton",
                e,
                "Переустановите этот инструмент совместимости",
            ));
            return;
        }
    };
    let list = doc
        .get("compatibilitytools")
        .and_then(|doc| doc.get("compat_tools"));
    for (id, tool) in list.map_or(&[][..], |list| list.entries()) {
        let name = tool.text("display_name").unwrap_or(id).to_owned();
        tools.push((name, base.join(tool.text("install_path").unwrap_or("."))));
    }
}

fn proton(client: &SteamClient, name: String, dir: &Path, path: PathBuf) -> Runner {
    let mut issues = Vec::new();
    let mut steam_runtime = None;
    match read_vdf(&dir.join("toolmanifest.vdf")) {
        Ok(doc) => {
            let app_id = doc
                .as_ref()
                .and_then(|doc| doc.get("manifest"))
                .and_then(|manifest| manifest.text("require_tool_appid"))
                .and_then(|id| id.parse::<u32>().ok());
            if let Some(app_id) = app_id {
                steam_runtime = client.libraries.iter().find_map(|library| {
                    let acf = library.join(format!("steamapps/appmanifest_{app_id}.acf"));
                    let doc = read_vdf(&acf).ok()??;
                    doc.get("AppState")?.text("name").map(str::to_owned)
                });
                if steam_runtime.is_none() {
                    issues.push(warning(
                        "STEAM_RUNTIME_MISSING",
                        "Не найден Steam Linux Runtime, нужный этому Proton",
                        format!("AppID {app_id}"),
                        "Установите его в Steam: он есть в разделе «Инструменты»",
                    ));
                }
            }
        }
        Err(e) => issues.push(warning(
            "TOOL_MANIFEST_BROKEN",
            "Не удалось прочитать описание Proton",
            e,
            "Переустановите этот инструмент совместимости",
        )),
    }
    if client.flatpak {
        issues.push(flatpak_issue());
    }
    // Формат файла: «<время сборки> <версия>».
    let version = first_line(&dir.join("version"))
        .and_then(|line| line.split_whitespace().nth(1).map(str::to_owned));
    Runner {
        kind: RuntimeKind::SteamProton,
        name,
        path: Some(path),
        version,
        steam_dir: Some(client.dir.clone()),
        steam_runtime,
        flatpak: client.flatpak,
        status: if client.flatpak {
            InstallationStatus::Experimental
        } else {
            InstallationStatus::Detected
        },
        issues,
    }
}

pub(crate) fn flatpak_issue() -> Error {
    warning(
        "FLATPAK_EXPERIMENTAL",
        "Запуск через Steam из Flatpak пока не проверен",
        "",
        "Для проверенного сценария используйте обычный Steam",
    )
}

/// Prefix игры из всех библиотек, prefix ярлыков с данными Elden Ring и prefix Wine.
pub(crate) fn prefixes(
    sources: &Sources,
    clients: &[SteamClient],
    issues: &mut Vec<Error>,
) -> Vec<Prefix> {
    let mut found: Vec<Prefix> = Vec::new();
    let mut seen = Vec::new();
    for client in clients {
        for library in &client.libraries {
            for dir in children(&library.join("steamapps/compatdata"), issues) {
                let name = dir.file_name().and_then(|name| name.to_str());
                let Some(id) = name.and_then(|name| name.parse::<u32>().ok()) else {
                    continue;
                };
                let path = dir.join("pfx");
                let has_game_data = has_game_data(&path);
                if !path.is_dir() || (id != APP_ID && !has_game_data) {
                    continue;
                }
                // compatdata двух библиотек может быть ссылкой на одну папку.
                let real = (client.dir.clone(), dunce::canonicalize(&path).ok());
                if seen.contains(&real) {
                    continue;
                }
                seen.push(real);
                found.push(Prefix {
                    kind: RuntimeKind::SteamProton,
                    path,
                    steam_dir: Some(client.dir.clone()),
                    compat_id: Some(id),
                    proton_version: first_line(&dir.join("version")),
                    has_game_data,
                });
            }
        }
    }
    for path in &sources.wine_prefixes {
        if let Ok(prefix) = wine_prefix(path)
            && !found.contains(&prefix)
        {
            found.push(prefix);
        }
    }
    found
}

/// Подпись ярлыка Steam из бинарного shortcuts.vdf. Для подписи читаем только
/// соседние поля appid (int32) и AppName (строка), никогда команду ярлыка.
pub fn proton_label(client: &Path, id: u32) -> Option<String> {
    if id == APP_ID {
        return Some("Elden Ring · Steam".into());
    }
    let mut key = b"\x02appid\0".to_vec();
    key.extend(id.to_le_bytes());
    key.extend(b"\x01AppName\0");
    for user in children(&client.join("userdata"), &mut vec![]) {
        let Ok(bytes) = crate::files::read(&user.join("config/shortcuts.vdf"), 16 << 20) else {
            continue;
        };
        if let Some(i) = bytes
            .windows(key.len())
            .position(|w| w.eq_ignore_ascii_case(&key))
        {
            let tail = &bytes[i + key.len()..];
            let name = std::str::from_utf8(&tail[..tail.iter().position(|b| *b == 0)?])
                .ok()?
                .trim();
            if !name.is_empty() && name.len() <= 256 && !name.chars().any(char::is_control) {
                return Some(name.to_owned());
            }
        }
    }
    None
}

fn has_game_data(prefix: &Path) -> bool {
    children(&prefix.join("drive_c/users"), &mut Vec::new())
        .iter()
        .any(|user| user.join("AppData/Roaming/EldenRing").is_dir())
}
