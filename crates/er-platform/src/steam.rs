//! Клиенты Steam, библиотеки и игра в них. Только чтение.
use std::path::{Component, Path, PathBuf};

use er_core::{Error, InstallationStatus, SourceKind};

use crate::{
    Found,
    files::{is_absent, read_vdf, warning},
    inspect,
};

pub const APP_ID: u32 = 1_245_620;
const FLATPAK_ID: &str = "com.valvesoftware.Steam";

/// Где искать. Для тестов задаётся вручную, для системы — `Sources::system`.
#[derive(Clone, Debug, Default)]
pub struct Sources {
    pub steam_dirs: Vec<PathBuf>,
    /// Общесистемные папки `compatibilitytools.d`. Steam во Flatpak их не видит.
    pub tool_dirs: Vec<PathBuf>,
    /// Папки из `PATH`, где ищется `wine`.
    pub path_dirs: Vec<PathBuf>,
    pub wine_prefixes: Vec<PathBuf>,
}

impl Sources {
    /// Стандартные пути Linux, включая SteamOS и Flatpak.
    pub fn linux(home: &Path, data_home: &Path) -> Self {
        let flatpak = home.join(".var/app").join(FLATPAK_ID);
        Self {
            steam_dirs: vec![
                data_home.join("Steam"),
                home.join(".local/share/Steam"),
                home.join(".steam/steam"),
                home.join(".steam/root"),
                home.join(".steam/debian-installation"),
                flatpak.join(".local/share/Steam"),
                flatpak.join("data/Steam"),
            ],
            wine_prefixes: vec![home.join(".wine")],
            ..Self::default()
        }
    }

    #[cfg(not(windows))]
    pub fn system() -> er_core::Result<Self> {
        use std::env;

        let home = env::home_dir()
            .filter(|home| home.is_absolute())
            .ok_or_else(|| {
                Error::new(
                    "HOME_NOT_FOUND",
                    "Не удалось определить папку пользователя",
                    "HOME",
                    "Проверьте переменные среды и запустите приложение снова",
                )
            })?;
        // По спецификации XDG относительные пути игнорируются.
        let absolute = |name| {
            env::var_os(name)
                .map(PathBuf::from)
                .filter(|p| p.is_absolute())
        };
        let list = |name| {
            let value = env::var_os(name).unwrap_or_default();
            env::split_paths(&value)
                .filter(|p| p.is_absolute())
                .collect::<Vec<_>>()
        };
        let data_home = absolute("XDG_DATA_HOME").unwrap_or_else(|| home.join(".local/share"));
        let mut sources = Self::linux(&home, &data_home);
        sources.tool_dirs = list("STEAM_EXTRA_COMPAT_TOOLS_PATHS");
        sources.tool_dirs.extend([
            "/usr/share/steam/compatibilitytools.d".into(),
            "/usr/local/share/steam/compatibilitytools.d".into(),
        ]);
        sources.path_dirs = list("PATH");
        sources.wine_prefixes.extend(absolute("WINEPREFIX"));
        Ok(sources)
    }

    #[cfg(windows)]
    pub fn system() -> er_core::Result<Self> {
        let path = winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER)
            .open_subkey(r"Software\Valve\Steam")
            .and_then(|key| key.get_value::<String, _>("SteamPath"));
        match path {
            Ok(path) => Ok(Self {
                steam_dirs: vec![path.into()],
                ..Self::default()
            }),
            Err(e) if is_absent(&e) => Ok(Self::default()),
            Err(e) => Err(Error::new(
                "STEAM_REGISTRY",
                "Не удалось прочитать путь Steam из реестра",
                e,
                "Укажите папку игры вручную",
            )),
        }
    }
}

/// Папка одного клиента Steam и его библиотеки в порядке `libraryfolders.vdf`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SteamClient {
    pub dir: PathBuf,
    pub flatpak: bool,
    pub libraries: Vec<PathBuf>,
}

pub(crate) fn clients(dirs: &[PathBuf], issues: &mut Vec<Error>) -> Vec<SteamClient> {
    let mut clients: Vec<SteamClient> = Vec::new();
    for raw in dirs {
        let dir = match dunce::canonicalize(raw) {
            Ok(dir) => dir,
            Err(e) if is_absent(&e) => continue,
            Err(e) => {
                issues.push(warning(
                    "STEAM_UNREADABLE",
                    "Не удалось прочитать папку Steam",
                    format!("{}: {e}", raw.display()),
                    "Проверьте права на папку или укажите игру вручную",
                ));
                continue;
            }
        };
        // ~/.steam/steam и ~/.steam/root обычно ведут в одну и ту же папку.
        if clients.iter().any(|client| client.dir == dir) || !dir.join("steamapps").is_dir() {
            continue;
        }
        let sandbox_home = sandbox_home(raw).or_else(|| sandbox_home(&dir));
        clients.push(SteamClient {
            libraries: libraries(&dir, sandbox_home.as_deref(), issues),
            flatpak: sandbox_home.is_some(),
            dir,
        });
    }
    clients
}

/// `…/.var/app/com.valvesoftware.Steam`: внутри песочницы это домашняя папка.
fn sandbox_home(dir: &Path) -> Option<PathBuf> {
    dir.ancestors()
        .find(|p| p.ends_with(Path::new(".var/app").join(FLATPAK_ID)))
        .map(Path::to_path_buf)
}

fn libraries(dir: &Path, sandbox_home: Option<&Path>, issues: &mut Vec<Error>) -> Vec<PathBuf> {
    let mut found = vec![dir.to_path_buf()];
    let mut files_read = 0;
    for file in ["steamapps", "config"].map(|sub| dir.join(sub).join("libraryfolders.vdf")) {
        let entries = match read_vdf(&file) {
            Ok(None) => continue,
            Ok(Some(doc)) => match doc.get("libraryfolders") {
                Some(folders) => library_paths(folders),
                None => Err(format!("{}: нет блока libraryfolders", file.display())),
            },
            Err(e) => Err(e),
        };
        files_read += 1;
        let entries = match entries {
            Ok(entries) => entries,
            Err(e) => {
                issues.push(unknown_libraries(e));
                continue;
            }
        };
        for path in entries {
            let library = resolve(&path, sandbox_home);
            if let Some(library) = library {
                if !found.contains(&library) {
                    found.push(library);
                }
                continue;
            }
            let issue = warning(
                "STEAM_LIBRARY_UNAVAILABLE",
                "Библиотека Steam недоступна",
                path.display(),
                "Подключите диск с библиотекой и повторите поиск",
            );
            if !issues.contains(&issue) {
                issues.push(issue);
            }
        }
    }
    if files_read == 0 {
        issues.push(unknown_libraries(format!(
            "{}: нет libraryfolders.vdf",
            dir.display()
        )));
    }
    found
}

/// Новый формат — блок с `path`, старый — сразу путь. Остальные ключи не являются номерами.
fn library_paths(folders: &crate::vdf::Value) -> Result<Vec<PathBuf>, String> {
    folders
        .entries()
        .iter()
        .filter(|(key, _)| key.bytes().all(|b| b.is_ascii_digit()))
        .map(|(key, value)| match value {
            crate::vdf::Value::Text(path) => Ok(path.into()),
            map => map
                .text("path")
                .map(PathBuf::from)
                .ok_or_else(|| format!("у библиотеки {key} нет path")),
        })
        .collect()
}

fn resolve(path: &Path, sandbox_home: Option<&Path>) -> Option<PathBuf> {
    if !path.is_absolute() {
        return None;
    }
    let usable = |path: &Path| {
        dunce::canonicalize(path)
            .ok()
            .filter(|p| p.join("steamapps").is_dir())
    };
    // Steam во Flatpak пишет пути так, как видит их сам: его ~ — это папка песочницы.
    let inside = sandbox_home.and_then(|sandbox| {
        let home = sandbox.ancestors().nth(3)?;
        usable(&sandbox.join(path.strip_prefix(home).ok()?))
    });
    inside.or_else(|| usable(path))
}

fn unknown_libraries(detail: String) -> Error {
    warning(
        "STEAM_LIBRARIES_UNKNOWN",
        "Список библиотек Steam не прочитан, результат поиска может быть неполным",
        detail,
        "Запустите и закройте Steam, затем повторите поиск, или укажите игру вручную",
    )
}

/// Игра из `appmanifest_1245620.acf`. Без манифеста игра в этой библиотеке не установлена.
pub(crate) fn game(library: &Path, issues: &mut Vec<Error>) -> Option<Found> {
    let steamapps = library.join("steamapps");
    let acf = steamapps.join(format!("appmanifest_{APP_ID}.acf"));
    let broken = |detail: String| {
        warning(
            "APPMANIFEST_BROKEN",
            "Запись Steam об игре повреждена",
            detail,
            "Проверьте целостность файлов игры в Steam или укажите папку игры вручную",
        )
    };
    let doc = match read_vdf(&acf) {
        Ok(doc) => doc?,
        Err(e) => {
            issues.push(broken(e));
            return None;
        }
    };
    let state = doc.get("AppState");
    let field = |name| state.and_then(|state| state.text(name));
    let dir = field("installdir").map(Path::new).filter(|dir| {
        // Путь из файла не должен вывести за пределы steamapps/common.
        let mut parts = dir.components();
        matches!(
            (parts.next(), parts.next()),
            (Some(Component::Normal(_)), None)
        )
    });
    let (Some(dir), true) = (dir, field("appid") == Some(&APP_ID.to_string())) else {
        issues.push(broken(format!(
            "{}: неверный appid или installdir",
            acf.display()
        )));
        return None;
    };
    let mut found = match inspect(&steamapps.join("common").join(dir)) {
        Ok(found) => found,
        Err(e) => {
            issues.push(e);
            return None;
        }
    };
    let game = &mut found.installation;
    game.source_kind = SourceKind::Steam;
    game.steam_library = Some(library.to_path_buf());
    game.steam_app_id = Some(APP_ID);
    if game.status == InstallationStatus::Configured {
        game.status = InstallationStatus::Detected;
    }
    // 4 — StateFullyInstalled. Любой другой бит означает незавершённую операцию Steam.
    if field("StateFlags") != Some("4") {
        found.issues.push(warning(
            "GAME_UPDATE_PENDING",
            "Steam ещё не закончил установку или обновление игры",
            format!("StateFlags {}", field("StateFlags").unwrap_or("нет")),
            "Дождитесь окончания обновления в Steam и повторите поиск",
        ));
    }
    Some(found)
}
