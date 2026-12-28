//! Профиль из БД → вход плана или причины, почему запускать нельзя.
use std::path::Path;

use er_core::{
    EngineStatus, EngineVersion, Error, GameInstallation, InstallationStatus, Issue,
    LaunchStrategy, OverhaulBase, Profile, ProfileMode, Result, Runtime, RuntimeKind, Severity,
};
use er_storage::{Storage, Workspace};

use crate::{Installation, LaunchInput, ME3_VERSION, Package, Profile as InputProfile};

const TARGET: &str = "linux-amd64";
/// SHA-256 архива ME3 v0.14.0 для Linux из ADR 0001.
const ARCHIVE_SHA256: &str = "0284fe3e7b223f3f8d7cfbd6011915f3916375e94f417dc266613a10adcfba17";

#[derive(Debug)]
pub struct Preparation {
    /// Все причины отказа и предупреждения.
    pub issues: Vec<Issue>,
    /// `None`, если среди `issues` есть `Blocker`.
    pub input: Option<LaunchInput>,
}

/// В O01 нет проверенной привязки сейва к релизу, среде и аккаунту.
/// Флаг в settings и стандартное имя ME3 такой проверкой служить не могут.
pub(crate) fn isolation_unverified(base: OverhaulBase) -> Error {
    Error::new(
        "OVERHAUL_SAVE_ISOLATION_UNVERIFIED",
        "Изоляция сохранения основы не проверена",
        base.version_id,
        "Дождитесь проверки способа сохранения для этого релиза и среды",
    )
}

pub(crate) fn overhaul_blockers(base: OverhaulBase) -> Vec<Error> {
    let mut errors = vec![isolation_unverified(base)];
    if base.launch_strategy != LaunchStrategy::Me3Managed {
        errors.push(Error::new(
            "OVERHAUL_MANAGED_LAUNCH_UNSUPPORTED",
            "Стратегия запуска основы не поддерживается",
            base.launch_strategy.as_str(),
            "Оставьте сборку в библиотеке до появления проверенного способа запуска",
        ));
    }
    errors
}

/// Проверяет профиль и собирает вход плана. Для запуска передавать профиль из снапшота:
/// `snapshot.manifest()?.profile`. Файлы игры, сейв, активную сессию и состояние Steam
/// не проверяет: это делает `Launcher::preflight`.
pub async fn prepare_launch(
    db: &Storage,
    workspace: &Workspace,
    profile: &Profile,
) -> Result<Preparation> {
    profile.validate()?;
    let games = db.installations().await?;
    let runtimes = db.runtimes().await?;
    let engines = db.engine_versions().await?;
    let game = games.iter().find(|g| g.id == profile.installation_id);
    let runtime = runtimes.iter().find(|r| r.id == profile.runtime_id);
    let engine = engines
        .iter()
        .find(|e| Some(e.id) == profile.engine_version_id);

    let mut issues: Vec<Issue> = check(profile, game, runtime, engine)
        .into_iter()
        .map(Issue::from)
        .collect();
    if let Some(base) = profile.overhaul {
        issues.extend(overhaul_blockers(base).into_iter().map(Issue::from));
    }
    issues.extend(db.analyze_profile(profile).await?);
    if profile.overhaul.is_none()
        && issues
            .iter()
            .any(|i| i.error.code == "OVERHAUL_ADDON_UNKNOWN")
    {
        issues.push(
            Error::new(
                "OVERHAUL_ADDON_TEST_REQUIRED",
                "Дополнение нельзя проверить в обычном профиле",
                profile.id,
                "Отключите дополнение до проверки в отдельном тестовом профиле",
            )
            .into(),
        );
    }

    let mut packages = Vec::new();
    let mut natives = Vec::new();
    for (mod_id, version_id) in profile.active_versions() {
        let dir = workspace.mod_version_dir(mod_id, version_id);
        if let Some(base) = profile.overhaul.filter(|b| b.version_id == version_id)
            && let Some(manifest) = profile.settings.get("managed")
        {
            let private = config_dir(workspace, profile)?;
            let input: ManagedFiles =
                serde_json::from_value(manifest.clone()).map_err(er_core::managed::invalid)?;
            issues.extend(
                tokio::task::spawn_blocking(move || input.inspect(base, &dir, &private))
                    .await
                    .map_err(er_core::managed::invalid)??,
            );
            // До проверки изоляции не передаём в обычный LaunchInput ни DLL, ни имя сейва.
            continue;
        }
        let points = db.load_points(version_id).await?;
        let mut missing = Vec::new();
        if points.package {
            let path = dir.join("package");
            if !path.is_dir() {
                missing.push("package".to_owned());
            }
            packages.push(Package {
                id: mod_id.to_string(),
                path: text(&path)?,
            });
        }
        for name in points.natives {
            let path = dir.join(&name);
            if !path.is_file() {
                missing.push(name);
            }
            natives.push(text(&path)?);
        }
        // ME3 пропустил бы такой мод, оставив только предупреждение в логе.
        if !missing.is_empty() {
            issues.push(Issue {
                error: Error::new(
                    "MOD_FILES_MISSING",
                    "Файлов мода нет в библиотеке",
                    dir.display(),
                    "Подключите диск с библиотекой или установите мод заново",
                ),
                mod_ids: vec![mod_id],
                files: missing,
            });
        }
    }

    let blocked = issues.iter().any(|i| i.error.severity == Severity::Blocker);
    let input = match (game, runtime, engine) {
        (Some(game), Some(runtime), Some(engine)) if !blocked => Some(LaunchInput {
            data_dir: text(&workspace.locations().data)?,
            engine_dir: Some(text(&engine.path)?),
            installation: Installation {
                runtime: runtime.kind,
                steam_dir: runtime.steam_dir.as_deref().map(text).transpose()?,
                exe: text(&game.exe_path)?,
                runner: runtime.runner_path.as_deref().map(text).transpose()?,
                prefix: runtime.prefix_path.as_deref().map(text).transpose()?,
            },
            profile: InputProfile {
                id: profile.id,
                me3_version: engine.version.clone(),
                packages,
                natives,
            },
        }),
        _ => None,
    };
    Ok(Preparation { issues, input })
}

/// Только диагностическая проекция манифеста O02. Статусы и разрешения из JSON не читаем.
#[derive(serde::Deserialize)]
struct ManagedFiles {
    recipe: er_core::managed::Recipe,
    config_hashes: std::collections::BTreeMap<String, er_core::Sha256>,
    ordered_components: std::collections::BTreeSet<String>,
}

impl ManagedFiles {
    fn inspect(&self, base: OverhaulBase, library: &Path, private: &Path) -> Result<Vec<Issue>> {
        use er_core::managed::Role;
        let mut missing = vec![];
        let mut drift = vec![];
        for c in &self.recipe.components {
            let name = &c.relative_path;
            if !c.required && !self.ordered_components.contains(&c.component_id) {
                continue;
            }
            let package = matches!(c.role, Role::Package | Role::OptionalAddon);
            if !(name == "." && package) {
                er_core::normalized_key(name)?;
            }
            let path = library.join(name);
            if (package && !path.is_dir()) || (!package && !path.is_file()) {
                missing.push(name.clone());
            }
            if c.role == Role::Config
                && !self
                    .config_hashes
                    .get(name)
                    .is_some_and(|hash| private_matches(private, name, *hash))
            {
                drift.push(name.clone());
            }
        }
        let mut issues = vec![];
        for (files, code, message) in [
            (missing, "MOD_FILES_MISSING", "Не найдены компоненты основы"),
            (
                drift,
                "OVERHAUL_CONFIG_DRIFT",
                "Приватные настройки сборки отсутствуют или изменились",
            ),
        ] {
            if !files.is_empty() {
                issues.push(Issue {
                    error: Error::new(
                        code,
                        message,
                        base.version_id,
                        "Сверьте состав и настройки с планом установки",
                    ),
                    mod_ids: vec![base.mod_id],
                    files,
                });
            }
        }
        Ok(issues)
    }
}

pub(crate) fn config_dir(ws: &Workspace, profile: &Profile) -> Result<std::path::PathBuf> {
    let root = ws.profile_dir(profile.id);
    match profile.settings.get("config_slot") {
        None => Ok(root.join("runtime-workspace")),
        Some(slot) => {
            let hash: er_core::Sha256 =
                serde_json::from_value(slot.clone()).map_err(er_core::managed::invalid)?;
            Ok(root.join(format!("runtime-{hash}")))
        }
    }
}

pub(crate) fn private_matches(root: &Path, name: &str, expected: er_core::Sha256) -> bool {
    use std::io::Read;
    let mut path = root.to_owned();
    for part in name.split('/') {
        if !path
            .symlink_metadata()
            .is_ok_and(|m| er_storage::is_safe_dir(&m))
        {
            return false;
        }
        path.push(part);
    }
    const MAX: u64 = 8 << 20;
    let Ok(meta) = path.symlink_metadata() else {
        return false;
    };
    if !meta.is_file() || er_storage::is_link_or_reparse(&meta) || meta.len() > MAX {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if meta.nlink() != 1 {
            return false;
        }
    }
    let mut bytes = vec![];
    std::fs::File::open(path)
        .and_then(|f| f.take(MAX + 1).read_to_end(&mut bytes))
        .is_ok()
        && er_core::Sha256::of(&bytes) == expected
}

/// Установка, среда и движок. Коды те же, что у `er-platform`, если смысл совпадает.
fn check(
    profile: &Profile,
    game: Option<&GameInstallation>,
    runtime: Option<&Runtime>,
    engine: Option<&EngineVersion>,
) -> Vec<Error> {
    let mut errors = Vec::new();
    match game {
        Some(game) if game.status == InstallationStatus::Unsupported => errors.push(Error::new(
            "GAME_NOT_USABLE",
            "Установка игры не прошла проверку",
            game.game_root.display(),
            "Проверьте целостность файлов игры и повторите поиск",
        )),
        Some(game) if game.status != InstallationStatus::Missing => {}
        _ => errors.push(Error::new(
            "GAME_NOT_FOUND",
            "Файл игры не найден",
            game.map_or(profile.installation_id.to_string(), |g| {
                g.exe_path.display().to_string()
            }),
            "Подключите диск с игрой или выберите в профиле другую установку",
        )),
    }
    if profile.mode == ProfileMode::Vanilla {
        errors.push(Error::new(
            "VANILLA_LAUNCH_UNAVAILABLE",
            "Vanilla запускается без ME3, план ME3 для неё не строится",
            &profile.name,
            "Используйте обычный запуск профиля",
        ));
        return errors;
    }
    if runtime.is_some_and(|r| r.kind == RuntimeKind::WindowsNative) {
        errors.push(Error::new("LAUNCH_NOT_SUPPORTED","Запуск на Windows пока недоступен",
            "ME3 принимает явный путь, но наблюдение за процессом и резервирование сейва здесь не проверены",
            "Можно проверить папку игры и собрать профиль"));
    } else if !runtime.is_some_and(|r| {
        (r.kind == RuntimeKind::SteamProton && r.steam_dir.is_some())
            || (r.kind == RuntimeKind::WineCustom
                && r.steam_dir.is_none()
                && r.runner_path.is_some()
                && r.prefix_path.is_some())
    }) {
        errors.push(Error::new(
            "RUNTIME_UNSUPPORTED",
            "Для запуска нужны Steam с Proton или настроенный Wine на Linux",
            runtime.map_or("среда не найдена", |r| r.kind.as_str()),
            "Проверьте среду запуска в профиле",
        ));
    }
    let engine_error = match engine {
        None => Some((
            "ENGINE_NOT_SELECTED",
            "В профиле не выбрана версия ME3",
            "Выберите в профиле ME3 0.14.0",
        )),
        Some(e)
            if e.engine != "me3"
                || e.version != ME3_VERSION
                || e.target != TARGET
                || e.artifact_hash.to_string() != ARCHIVE_SHA256 =>
        {
            Some((
                "ENGINE_UNSUPPORTED",
                "Непроверенная версия ME3",
                "Выберите официальный выпуск ME3 0.14.0 для Linux",
            ))
        }
        Some(e) => match e.status {
            EngineStatus::Installed => None,
            EngineStatus::Missing => Some((
                "ENGINE_MISSING",
                "Закреплённая версия ME3 не установлена",
                "Установите закреплённую версию ME3",
            )),
            EngineStatus::Damaged => Some((
                "ENGINE_DAMAGED",
                "Файлы ME3 повреждены",
                "Установите закреплённую версию ME3 заново",
            )),
        },
    };
    if let Some((code, message, fix)) = engine_error {
        let detail = engine.map_or(profile.name.clone(), |e| {
            format!("{} {} {}", e.engine, e.version, e.target)
        });
        errors.push(Error::new(code, message, detail, fix));
    }
    errors
}

fn text(path: &Path) -> Result<String> {
    path.to_str().map(Into::into).ok_or_else(|| {
        Error::new(
            "PATH_UNSUPPORTED",
            "Путь нельзя записать в профиль ME3: он не в UTF-8",
            path.display(),
            "Переименуйте папку, используя обычные символы",
        )
    })
}
