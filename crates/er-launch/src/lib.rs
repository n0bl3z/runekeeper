//! Запуск Elden Ring: план ME3 (A03), сохранения и сессии (B05).
//! Виртуальные пути в протоколе всегда POSIX, в том числе при запуске тестов на Windows.
mod input;
pub mod saves;
mod session;

use std::collections::{BTreeMap, HashSet};

use er_core::{Error, Result, RuntimeKind};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

pub use input::{Preparation, prepare_launch};
pub use session::{
    Action, AppliedChange, Check, DiagnosticReport, DiagnosticService, FileDiff, GameGuard,
    LaunchRequest, Launcher, Observer, Preflight, ProcessSource, Recovered, Session, SessionPlan,
    SystemProcesses, Timing, VersionChange, VersionEntry, VersionPlan,
};

pub const ME3_VERSION: &str = "0.14.0";

/// Вход плана. Из TOML его читает `TestBackend`, из профиля БД собирает `prepare_launch`.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LaunchInput {
    data_dir: String,
    /// Папка распакованного дистрибутива ME3. Без неё — стандартная папка в `data_dir`.
    #[serde(skip_serializing_if = "Option::is_none")]
    engine_dir: Option<String>,
    installation: Installation,
    profile: Profile,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Installation {
    runtime: RuntimeKind,
    steam_dir: Option<String>,
    exe: String,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Profile {
    id: Uuid,
    me3_version: String,
    #[serde(default)]
    packages: Vec<Package>,
    #[serde(default)]
    natives: Vec<String>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Package {
    id: String,
    path: String,
}

#[derive(Debug, Serialize)]
pub struct LaunchPlan {
    backend: &'static str,
    runtime: RuntimeKind,
    me3_version: String,
    program: String,
    argv: Vec<String>,
    cwd: String,
    env_overrides: BTreeMap<String, String>,
    profile_path: String,
    profile_toml: String,
    savefile: String,
    warnings: [&'static str; 2],
}

#[derive(Serialize)]
struct Me3Profile<'a> {
    #[serde(rename = "profileVersion")]
    version: &'static str,
    savefile: &'a str,
    start_online: bool,
    supports: [Support; 1],
    packages: Vec<Entry<'a>>,
    natives: Vec<Entry<'a>>,
}

#[derive(Serialize)]
struct Support {
    game: &'static str,
}

#[derive(Serialize)]
struct Entry<'a> {
    #[serde(skip_serializing_if = "Option::is_none")]
    id: Option<&'a str>,
    path: &'a str,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    load_after: Vec<Dependency<'a>>,
}

#[derive(Serialize)]
struct Dependency<'a> {
    id: &'a str,
    optional: bool,
}

fn validate_path(path: &str, field: &'static str) -> Result<()> {
    if !path.starts_with('/')
        || path
            .split('/')
            .skip(1)
            .any(|part| matches!(part, "" | "." | ".."))
        || path.contains('\\')
        || path.chars().any(char::is_control)
    {
        return Err(Error::new(
            "INVALID_PATH",
            "Некорректный путь в плане запуска",
            field,
            "Укажите абсолютный путь Linux без пустых компонентов, . и ..",
        ));
    }
    Ok(())
}

impl Profile {
    fn render(&self, savefile: &str) -> Result<String> {
        let mut ids = HashSet::new();
        for package in &self.packages {
            validate_path(&package.path, "packages.path")?;
            if package.id.trim().is_empty() || !ids.insert(package.id.to_lowercase()) {
                return Err(Error::new(
                    "INVALID_PACKAGE_ID",
                    "Пустой или повторяющийся ID пакета",
                    &package.id,
                    "Задайте каждому пакету уникальный ID",
                ));
            }
        }
        ids.clear();
        for path in &self.natives {
            validate_path(path, "natives")?;
            let name = basename(path).to_lowercase();
            if !name.ends_with(".dll") || name == ".dll" || !ids.insert(name) {
                return Err(Error::new(
                    "INVALID_NATIVE",
                    "Некорректное или повторяющееся имя DLL",
                    basename(path),
                    "Проверьте расширение и уникальность имени DLL",
                ));
            }
        }

        toml::to_string(&Me3Profile {
            version: "v1",
            savefile,
            start_online: false,
            supports: [Support { game: "eldenring" }],
            packages: ordered(
                self.packages
                    .iter()
                    .map(|p| (Some(p.id.as_str()), p.path.as_str())),
            ),
            natives: ordered(self.natives.iter().map(|p| (None, p.as_str()))),
        })
        .map_err(|e| {
            Error::new(
                "PROFILE_INVALID",
                "Ошибка генерации профиля ME3",
                e,
                "Проверьте данные профиля",
            )
        })
    }
}

fn basename(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or_default()
}

// В ME3 ID для native вычисляется из имени DLL. Для пакетов задаём ID явно.
fn ordered<'a>(sources: impl Iterator<Item = (Option<&'a str>, &'a str)>) -> Vec<Entry<'a>> {
    let mut previous = None;
    sources
        .map(|(id, path)| {
            let load_after = previous
                .into_iter()
                .map(|id| Dependency {
                    id,
                    optional: false,
                })
                .collect();
            previous = Some(id.unwrap_or_else(|| basename(path)));
            Entry {
                id,
                path,
                load_after,
            }
        })
        .collect()
}

/// Только подготовка плана. Метод запуска намеренно отсутствует.
pub struct TestBackend;

impl TestBackend {
    pub fn prepare(input: &str) -> Result<LaunchPlan> {
        let input: LaunchInput = toml::from_str(input).map_err(|e: toml::de::Error| {
            Error::new(
                "INVALID_FIXTURE",
                "Ошибка формата фикстуры",
                e.message(),
                "Сверьте поля и UUID с fixtures/steam.toml",
            )
        })?;
        input.plan()
    }
}

impl LaunchInput {
    /// План ME3 v0.14.0 для Linux Steam + Proton. Ничего не пишет и не запускает.
    pub fn plan(self) -> Result<LaunchPlan> {
        let Self {
            data_dir,
            engine_dir,
            installation,
            profile,
        } = self;
        if profile.me3_version != ME3_VERSION {
            return Err(Error::new(
                "ENGINE_UNSUPPORTED",
                "Непроверенная версия ME3",
                &profile.me3_version,
                "Используйте ME3 0.14.0",
            ));
        }
        if profile.id.is_nil() {
            return Err(Error::new(
                "INVALID_PROFILE_ID",
                "Пустой UUID профиля",
                profile.id,
                "Укажите уникальный ненулевой UUID",
            ));
        }
        let Installation {
            runtime,
            steam_dir,
            exe,
        } = installation;
        let Some(steam_dir) = steam_dir.filter(|_| runtime == RuntimeKind::SteamProton) else {
            return Err(Error::new(
                "RUNTIME_UNSUPPORTED",
                "Для Linux ME3 требуется Steam с Proton",
                runtime.as_str(),
                "Выберите steam_proton и укажите steam_dir",
            ));
        };
        validate_path(&steam_dir, "steam_dir")?;
        validate_path(&exe, "exe")?;
        validate_path(&data_dir, "data_dir")?;
        if basename(&exe) != "eldenring.exe" {
            return Err(Error::new(
                "INVALID_GAME_EXE",
                "Ожидается eldenring.exe",
                basename(&exe),
                "Укажите путь к EXE Elden Ring",
            ));
        }

        let engine_dir =
            engine_dir.unwrap_or_else(|| format!("{data_dir}/tools/me3/{ME3_VERSION}/linux-amd64"));
        validate_path(&engine_dir, "engine_dir")?;
        let bin = format!("{engine_dir}/bin");
        let cwd = format!("{data_dir}/profiles/{}/generated", profile.id);
        let profile_path = format!("{cwd}/profile.me3");
        let savefile = format!("rk-{}.sl2", profile.id.simple());
        let profile_toml = profile.render(&savefile)?;
        Ok(LaunchPlan {
            backend: "test-dry-run",
            runtime,
            me3_version: profile.me3_version,
            program: format!("{bin}/me3"),
            argv: vec![
                "--crash-reporting=false".into(),
                "--steam-dir".into(),
                steam_dir,
                "--windows-binaries-dir".into(),
                format!("{bin}/win64"),
                "launch".into(),
                "--game".into(),
                "eldenring".into(),
                "--exe".into(),
                exe,
                "--profile".into(),
                profile_path.clone(),
                "--online=false".into(),
            ],
            cwd,
            env_overrides: BTreeMap::new(),
            profile_path,
            profile_toml,
            savefile,
            warnings: [
                "План без запуска. Пути и Steam не проверялись, файлы не записаны, игра не запускалась.",
                "При первом запуске ME3 может скопировать исходный сейв в том же каталоге. Нужны согласие и резервная копия.",
            ],
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn toml_preserves_windows_paths() {
        let path = r"C:\Игры Steam\O'Brien\試験.dll";
        let entry = Entry {
            id: None,
            path,
            load_after: vec![],
        };
        let text = toml::to_string(&entry).unwrap();
        let decoded: toml::Value = toml::from_str(&text).unwrap();
        assert_eq!(decoded["path"].as_str(), Some(path));
    }
}
