//! A03. Модель Linux Steam + Proton без обращения к игровым файлам и процессам.
//! Виртуальные пути в протоколе всегда POSIX, в том числе при запуске тестов на Windows.
use std::collections::{BTreeMap, HashSet};

use serde::{Deserialize, Serialize};
use uuid::Uuid;

pub const ME3_VERSION: &str = "0.14.0";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Fixture {
    data_dir: String,
    installation: Installation,
    profile: Profile,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Installation {
    runtime: String,
    steam_dir: Option<String>,
    exe: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Profile {
    id: Uuid,
    me3_version: String,
    #[serde(default)]
    packages: Vec<Package>,
    #[serde(default)]
    natives: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Package {
    id: String,
    path: String,
}

#[derive(Debug, Serialize)]
pub struct Blocker {
    pub code: &'static str,
    severity: &'static str,
    message: &'static str,
    detail: String,
    fix: &'static str,
}

impl Blocker {
    pub fn new(
        code: &'static str,
        message: &'static str,
        detail: impl ToString,
        fix: &'static str,
    ) -> Self {
        Self {
            code,
            severity: "BLOCKER",
            message,
            detail: detail.to_string(),
            fix,
        }
    }
}

#[derive(Debug, Serialize)]
pub struct LaunchPlan {
    backend: &'static str,
    runtime: String,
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

fn validate_path(path: &str, field: &'static str) -> Result<(), Blocker> {
    if !path.starts_with('/')
        || path
            .split('/')
            .skip(1)
            .any(|part| matches!(part, "" | "." | ".."))
        || path.contains('\\')
        || path.chars().any(char::is_control)
    {
        return Err(Blocker::new(
            "INVALID_PATH",
            "Некорректный путь в фикстуре",
            field,
            "Укажите абсолютный путь Linux без пустых компонентов, . и ..",
        ));
    }
    Ok(())
}

impl Profile {
    fn render(&self, savefile: &str) -> Result<String, Blocker> {
        let mut ids = HashSet::new();
        for package in &self.packages {
            validate_path(&package.path, "packages.path")?;
            if package.id.trim().is_empty() || !ids.insert(package.id.to_lowercase()) {
                return Err(Blocker::new(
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
                return Err(Blocker::new(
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
            Blocker::new(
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
    pub fn prepare(input: &str) -> Result<LaunchPlan, Blocker> {
        let Fixture {
            data_dir,
            installation,
            profile,
        } = toml::from_str(input).map_err(|e: toml::de::Error| {
            Blocker::new(
                "INVALID_FIXTURE",
                "Ошибка формата фикстуры",
                e.message(),
                "Сверьте поля и UUID с fixtures/steam.toml",
            )
        })?;
        if profile.me3_version != ME3_VERSION {
            return Err(Blocker::new(
                "ENGINE_UNSUPPORTED",
                "Непроверенная версия ME3",
                &profile.me3_version,
                "Используйте ME3 0.14.0",
            ));
        }
        if profile.id.is_nil() {
            return Err(Blocker::new(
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
        let Some(steam_dir) = steam_dir.filter(|_| runtime == "steam_proton") else {
            return Err(Blocker::new(
                "RUNTIME_UNSUPPORTED",
                "Для Linux ME3 требуется Steam с Proton",
                &runtime,
                "Выберите steam_proton и укажите steam_dir",
            ));
        };
        validate_path(&steam_dir, "steam_dir")?;
        validate_path(&exe, "exe")?;
        validate_path(&data_dir, "data_dir")?;
        if basename(&exe) != "eldenring.exe" {
            return Err(Blocker::new(
                "INVALID_GAME_EXE",
                "Ожидается eldenring.exe",
                basename(&exe),
                "Укажите путь к EXE Elden Ring",
            ));
        }

        let bin = format!("{data_dir}/tools/me3/{ME3_VERSION}/linux-amd64/bin");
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
                "Тестовая фикстура. Пути и Steam не проверялись, файлы не записаны, игра не запускалась.",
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
