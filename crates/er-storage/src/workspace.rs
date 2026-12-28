use std::{
    fs, io,
    path::{Path, PathBuf},
};

use er_core::{Error, Result};
use uuid::Uuid;

/// Рабочее название продукта (AGENTS.md). Смена имени потребует переноса папок.
const APP_DIR: &str = "Runekeeper";
/// Запас на создание БД, её журнал и миграции.
const MIN_FREE_BYTES: u64 = 32 * 1024 * 1024;

/// Корни рабочего пространства. Все пути абсолютные.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Locations {
    pub data: PathBuf,
    pub config: PathBuf,
    /// Содержимое можно удалить без потери данных пользователя.
    pub cache: PathBuf,
    /// Моды и staging. По умолчанию равно `data`, может быть на другом разделе.
    pub library: PathBuf,
}

impl Locations {
    /// XDG на Linux, LocalAppData на Windows. Только вычисляет пути, ничего не создаёт.
    pub fn system() -> Result<Self> {
        let dirs = directories::ProjectDirs::from("", "", APP_DIR).ok_or_else(|| {
            Error::new(
                "HOME_NOT_FOUND",
                "Не удалось определить папку пользователя",
                "HOME / LocalAppData",
                "Проверьте переменные среды и запустите приложение снова",
            )
        })?;
        let data = dirs.data_local_dir().to_path_buf();
        Ok(Self {
            library: data.clone(),
            data,
            config: dirs.config_local_dir().to_path_buf(),
            cache: dirs.cache_dir().to_path_buf(),
        })
    }
}

/// Подготовленные папки раздела 5.1.
#[derive(Clone, Debug)]
pub struct Workspace {
    locations: Locations,
}

impl Workspace {
    /// Создаёт недостающие папки, проверяет запись в каждую и минимальный запас места.
    pub fn open(locations: Locations) -> Result<Self> {
        let Locations {
            data,
            config,
            cache,
            library,
        } = &locations;
        for path in [data, config, cache, library] {
            if !path.is_absolute() {
                return Err(Error::new(
                    "INVALID_PATH",
                    "Нужен абсолютный путь к папке приложения",
                    path.display(),
                    "Укажите полный путь",
                ));
            }
        }
        // Иначе при отключённом диске библиотека молча появилась бы на системном разделе.
        if library != data && !library.is_dir() {
            return Err(Error::new(
                "LIBRARY_NOT_FOUND",
                "Папка библиотеки модов недоступна",
                library.display(),
                "Подключите диск или выберите другую папку",
            ));
        }
        let workspace = Self { locations };
        for dir in [
            workspace.locations.data.clone(),
            workspace.locations.config.clone(),
            workspace.locations.cache.clone(),
            workspace.locations.data.join("db"),
            workspace.locations.data.join("profiles"),
            workspace.locations.data.join("transactions"),
            workspace.locations.data.join("logs"),
            workspace.locations.data.join("reports"),
            workspace.tools_dir(),
            workspace.downloads_dir(),
            workspace.staging_dir(),
            workspace.locations.library.join("mods"),
            workspace.locations.library.join("proxies"),
        ] {
            prepare_dir(&dir).map_err(|e| io_error(&dir, &e))?;
        }
        ensure_space(&workspace.locations.data, MIN_FREE_BYTES)?;
        Ok(workspace)
    }

    pub fn locations(&self) -> &Locations {
        &self.locations
    }

    pub fn db_path(&self) -> PathBuf {
        self.locations.data.join("db").join("launcher.sqlite")
    }

    pub fn tools_dir(&self) -> PathBuf {
        self.locations.data.join("tools")
    }

    pub fn downloads_dir(&self) -> PathBuf {
        self.locations.cache.join("downloads")
    }

    /// На одном разделе с `mod_version_dir`: готовую версию можно перенести через `fs::rename`.
    pub fn staging_dir(&self) -> PathBuf {
        self.locations.library.join("staging")
    }

    pub fn mod_version_dir(&self, mod_id: Uuid, version_id: Uuid) -> PathBuf {
        let mods = self.locations.library.join("mods");
        mods.join(mod_id.to_string()).join(version_id.to_string())
    }

    pub fn profile_dir(&self, profile_id: Uuid) -> PathBuf {
        let profiles = self.locations.data.join("profiles");
        profiles.join(profile_id.to_string())
    }
}

/// Ошибка `DISK_FULL`, если на разделе с `dir` доступно меньше `needed` байт.
pub fn ensure_space(dir: &Path, needed: u64) -> Result<()> {
    let free = fs4::available_space(dir).map_err(|e| io_error(dir, &e))?;
    if free < needed {
        return Err(disk_full(format!(
            "{}: доступно {free} байт, нужно {needed}",
            dir.display()
        )));
    }
    Ok(())
}

fn prepare_dir(dir: &Path) -> io::Result<()> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700); // требование XDG
    builder.create(dir)?;
    let probe = dir.join(format!(".write-test-{}", Uuid::new_v4()));
    fs::File::create_new(&probe)?;
    fs::remove_file(probe)
}

pub(crate) fn disk_full(detail: String) -> Error {
    Error::new(
        "DISK_FULL",
        "Недостаточно места на диске",
        detail,
        "Освободите место и повторите",
    )
}

fn io_error(path: &Path, error: &io::Error) -> Error {
    let detail = format!("{}: {error}", path.display());
    match error.kind() {
        io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded => disk_full(detail),
        io::ErrorKind::PermissionDenied | io::ErrorKind::ReadOnlyFilesystem => Error::new(
            "WORKSPACE_ACCESS_DENIED",
            "Нет доступа на запись в папку приложения",
            detail,
            "Проверьте права на папку и что диск не защищён от записи",
        ),
        _ => Error::new(
            "WORKSPACE_IO",
            "Не удалось подготовить папку приложения",
            detail,
            "Проверьте путь, диск и не занято ли имя папки файлом",
        ),
    }
}
