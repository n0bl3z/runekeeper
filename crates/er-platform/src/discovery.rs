use std::path::{Path, PathBuf};

use er_core::{
    ELDEN_RING, Error, GameInstallation, InstallationStatus as Status, Result, Runtime,
    RuntimeKind, Severity, SourceKind,
};
use er_storage::Storage;

use crate::{
    APP_ID, FLATPAK, Found, Prefix, Runner, Sources, SteamClient, files::warning, inspect, runtime,
    steam,
};

/// Результат поиска. `runners` и `prefixes` — только кандидаты: среду создаёт `Runner::runtime`
/// после выбора пользователя.
#[derive(Clone, Debug)]
pub struct Discovery {
    pub installations: Vec<Found>,
    pub clients: Vec<SteamClient>,
    pub runners: Vec<Runner>,
    pub prefixes: Vec<Prefix>,
    /// Ранее сохранённые среды: `Configured` или `Missing`.
    pub runtimes: Vec<SavedRuntime>,
    pub issues: Vec<Error>,
}

#[derive(Clone, Debug)]
pub struct SavedRuntime {
    pub runtime: Runtime,
    pub status: Status,
    pub issues: Vec<Error>,
}

/// Состояние пары «установка + среда» и его причины.
#[derive(Clone, Debug)]
pub struct Assessment {
    pub status: Status,
    pub reasons: Vec<Error>,
}

/// Ищет игру и среды, сверяя результат с уже сохранёнными записями. Блокирует поток на время
/// хеширования игры, ничего не пишет.
pub fn discover(sources: &Sources, known: &[GameInstallation], saved: &[Runtime]) -> Discovery {
    let mut issues = Vec::new();
    let clients = steam::clients(&sources.steam_dirs, &mut issues);
    if clients.is_empty() {
        issues.push(warning(
            "STEAM_NOT_FOUND",
            "Steam не найден в стандартных местах",
            "",
            "Укажите папку игры вручную",
        ));
    }

    let mut installations: Vec<Found> = Vec::new();
    let mut libraries: Vec<&PathBuf> = Vec::new();
    for library in clients.iter().flat_map(|client| &client.libraries) {
        if libraries.contains(&library) {
            continue;
        }
        libraries.push(library);
        let Some(found) = steam::game(library, &mut issues) else {
            continue;
        };
        let exe = &found.installation.exe_path;
        if installations
            .iter()
            .all(|other| other.installation.exe_path != *exe)
        {
            installations.push(found);
        }
    }
    let mut matched = Vec::new();
    for found in &mut installations {
        if let Some(old) = same_game(known, &found.installation) {
            matched.push(old.id);
            keep_identity(old, &mut found.installation);
        }
    }
    let rest = known
        .iter()
        .filter(|old| old.game_id == ELDEN_RING && !matched.contains(&old.id));
    installations.extend(rest.map(recheck));

    Discovery {
        runners: runtime::runners(sources, &clients, &mut issues),
        prefixes: runtime::prefixes(sources, &clients, &mut issues),
        runtimes: saved.iter().map(check_runtime).collect(),
        installations,
        clients,
        issues,
    }
}

/// Запись той же игры. Старый путь мог стать ссылкой на новый.
fn same_game<'a>(
    known: &'a [GameInstallation],
    game: &GameInstallation,
) -> Option<&'a GameInstallation> {
    known
        .iter()
        .find(|old| old.exe_path == game.exe_path)
        .or_else(|| {
            known.iter().find(|old| {
                dunce::canonicalize(&old.exe_path).is_ok_and(|path| path == game.exe_path)
            })
        })
}

/// Переносит в свежий результат то, на что ссылаются профили и что задал пользователь.
fn keep_identity(old: &GameInstallation, new: &mut GameInstallation) {
    new.id = old.id;
    new.display_name.clone_from(&old.display_name);
    if new.status == Status::Detected && old.status == Status::Configured {
        new.status = Status::Configured;
    }
    if new.source_kind == SourceKind::Manual && old.source_kind == SourceKind::Steam {
        new.source_kind = SourceKind::Steam;
        new.steam_library.clone_from(&old.steam_library);
        new.steam_app_id = old.steam_app_id;
    }
}

/// Проверяет запись, которую поиск Steam не вернул: ручную, удалённую или на отключённом диске.
fn recheck(old: &GameInstallation) -> Found {
    let mut installation = old.clone();
    let issues = match inspect(&old.exe_path) {
        Ok(found) => {
            let new = found.installation;
            installation.version = new.version;
            installation.exe_hash = new.exe_hash;
            installation.regulation_hash = new.regulation_hash;
            installation.status = match (new.status, old.source_kind) {
                (Status::Unsupported, _) => Status::Unsupported,
                (_, SourceKind::Manual) => Status::Configured,
                _ if old.status == Status::Configured => Status::Configured,
                _ => Status::Detected,
            };
            found.issues
        }
        Err(e) => {
            match e.code {
                "GAME_NOT_FOUND" => installation.status = Status::Missing,
                // Сбой чтения не доказывает, что игра изменилась.
                "GAME_UNREADABLE" => {}
                _ => {
                    installation.status = Status::Unsupported;
                    installation.version = None;
                    installation.exe_hash = None;
                }
            }
            vec![e]
        }
    };
    Found {
        installation,
        issues,
    }
}

fn check_runtime(runtime: &Runtime) -> SavedRuntime {
    let issues: Vec<Error> = [
        &runtime.runner_path,
        &runtime.prefix_path,
        &runtime.steam_dir,
    ]
    .into_iter()
    .flatten()
    .filter(|path| !path.exists())
    .map(|path| {
        Error::new(
            "RUNTIME_MISSING",
            "Часть выбранной среды запуска не найдена",
            path.display(),
            "Подключите диск, восстановите среду или выберите другую",
        )
    })
    .collect();
    SavedRuntime {
        runtime: runtime.clone(),
        status: if issues.is_empty() {
            Status::Configured
        } else {
            Status::Missing
        },
        issues,
    }
}

impl Discovery {
    /// Можно ли запускать эту установку в этой среде по матрице раздела 3.2 и ADR 0001.
    /// `Supported` означает документированный сценарий ME3, а не проверенный запуск.
    pub fn assess(&self, game: &GameInstallation, runtime: &Runtime) -> Assessment {
        let mut assessment = self.assess_on(cfg!(windows), game, runtime);
        if runtime.kind == RuntimeKind::WineCustom
            && let Err(e) = runtime::check_wine(runtime)
        {
            assessment.status = Status::Unsupported;
            assessment.reasons.push(e);
        }
        assessment
    }

    fn assess_on(&self, windows: bool, game: &GameInstallation, runtime: &Runtime) -> Assessment {
        let mut reasons = check_runtime(runtime).issues;
        if game.status == Status::Missing {
            reasons.push(Error::new(
                "GAME_NOT_FOUND",
                "Файл игры не найден",
                game.exe_path.display(),
                "Подключите диск с игрой или укажите её папку заново",
            ));
        }
        if !reasons.is_empty() {
            return Assessment {
                status: Status::Missing,
                reasons,
            };
        }
        let unsupported = |reason| Assessment {
            status: Status::Unsupported,
            reasons: vec![reason],
        };
        if game.status == Status::Unsupported {
            return unsupported(Error::new(
                "GAME_NOT_USABLE",
                "Установка игры не прошла проверку",
                game.game_root.display(),
                "Проверьте целостность файлов игры и повторите поиск",
            ));
        }

        let status = match (windows, runtime.kind) {
            (true, RuntimeKind::WindowsNative) => match game.source_kind {
                SourceKind::Steam => Status::Supported,
                SourceKind::Manual => Status::Experimental,
            },
            (false, RuntimeKind::SteamProton) => {
                let Some(status) = self.assess_proton(game, runtime, &mut reasons) else {
                    return unsupported(Error::new(
                        "STEAM_GAME_REQUIRED",
                        "ME3 для Linux запускает только игру, установленную в выбранном Steam",
                        game.exe_path.display(),
                        "Установите игру в этом Steam или попробуйте отдельный Wine (экспериментально)",
                    ));
                };
                status
            }
            (false, RuntimeKind::WineCustom) => Status::Experimental,
            _ => {
                return unsupported(Error::new(
                    "RUNTIME_UNSUPPORTED",
                    "Эта среда запуска не поддерживается в вашей системе",
                    runtime.kind.as_str(),
                    "Выберите другую среду запуска",
                ));
            }
        };
        reasons.push(warning(
            "LAUNCH_NOT_VERIFIED",
            "Запуск с модами в этом сценарии ещё не проверен",
            runtime.kind.as_str(),
            "Перед первым запуском сделайте резервную копию сохранения",
        ));
        Assessment { status, reasons }
    }

    /// `None`, если игра не зарегистрирована в выбранном Steam.
    fn assess_proton(
        &self,
        game: &GameInstallation,
        runtime: &Runtime,
        reasons: &mut Vec<Error>,
    ) -> Option<Status> {
        let client = self
            .clients
            .iter()
            .find(|client| Some(&client.dir) == runtime.steam_dir.as_ref())?;
        let registered = |game: &GameInstallation| {
            let library = game.steam_library.as_ref();
            game.status != Status::Missing
                && library.is_some_and(|library| client.libraries.contains(library))
        };
        // ME3 принимает и другой EXE, но только если Steam знает саму игру.
        if !registered(game)
            && !self
                .installations
                .iter()
                .any(|f| registered(&f.installation))
        {
            return None;
        }
        reasons.push(Error {
            severity: Severity::Info,
            ..Error::new(
                "RUNNER_CHOSEN_BY_STEAM",
                "ME3 возьмёт Proton, назначенный игре в Steam",
                runtime.runner_version.as_deref().unwrap_or_default(),
                "Назначьте выбранную версию Proton в свойствах игры в Steam",
            )
        });
        let prefixes = self.prefixes.iter().filter(|prefix| {
            prefix.compat_id == Some(APP_ID) && prefix.steam_dir.as_ref() == Some(&client.dir)
        });
        let count = prefixes.count();
        if count > 1 {
            reasons.push(warning(
                "MULTIPLE_PREFIXES",
                "У игры несколько prefix, ME3 может взять не тот, что выбран",
                count,
                "Проверьте, в каком prefix лежат нужные сохранения",
            ));
        }
        if runtime.capabilities.contains(FLATPAK) {
            reasons.push(runtime::flatpak_issue());
        }
        if registered(game) && !client.flatpak {
            Some(Status::Supported)
        } else {
            Some(Status::Experimental)
        }
    }
}

/// Повторный поиск с сохранением установок. Прежние записи обновляются по `id`, пропавшие
/// получают статус `Missing` и не удаляются. Среды не сохраняются: их выбирает пользователь.
/// Не вызывать параллельно с другими правками установок.
pub async fn refresh(db: &Storage, sources: Sources) -> Result<Discovery> {
    let known = db.installations().await?;
    let saved = db.runtimes().await?;
    let found = blocking(move || discover(&sources, &known, &saved)).await?;
    for game in &found.installations {
        db.save_installation(&game.installation).await?;
    }
    Ok(found)
}

/// Проверяет указанный пользователем путь и сохраняет установку. Повтор обновляет ту же запись.
pub async fn add_manual(db: &Storage, path: &Path) -> Result<Found> {
    let path = path.to_path_buf();
    let known = db.installations().await?;
    let found = blocking(move || {
        let mut found = inspect(&path)?;
        if let Some(old) = same_game(&known, &found.installation) {
            keep_identity(old, &mut found.installation);
        }
        Ok(found)
    })
    .await??;
    db.save_installation(&found.installation).await?;
    Ok(found)
}

/// Сохраняет выбранную пользователем среду. Такая же среда получает прежний `id`.
pub async fn save_runtime(db: &Storage, mut runtime: Runtime) -> Result<Runtime> {
    let identity = |r: &Runtime| {
        (
            r.kind,
            r.runner_path.clone(),
            r.prefix_path.clone(),
            r.steam_dir.clone(),
        )
    };
    let saved = db.runtimes().await?;
    if let Some(old) = saved.iter().find(|r| identity(r) == identity(&runtime)) {
        runtime.id = old.id;
    }
    db.save_runtime(&runtime).await?;
    Ok(runtime)
}

async fn blocking<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> Result<T> {
    tokio::task::spawn_blocking(work).await.map_err(|e| {
        Error::new(
            "DISCOVERY_FAILED",
            "Проверка файлов прервалась",
            e,
            "Повторите поиск. Если ошибка повторяется, приложите отчёт диагностики",
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use uuid::Uuid;

    #[test]
    fn support_depends_on_system_and_runtime() {
        let root = std::env::temp_dir();
        let mut game = GameInstallation {
            id: Uuid::new_v4(),
            game_id: ELDEN_RING.into(),
            source_kind: SourceKind::Steam,
            exe_path: root.join("eldenring.exe"),
            game_root: root,
            display_name: "ELDEN RING".into(),
            version: None,
            exe_hash: None,
            regulation_hash: None,
            steam_library: None,
            steam_app_id: Some(APP_ID),
            status: Status::Detected,
        };
        let runtime = |kind| Runtime {
            id: Uuid::new_v4(),
            kind,
            runner_path: None,
            runner_version: None,
            prefix_path: None,
            work_dir: None,
            steam_dir: None,
            steam_runtime: None,
            capabilities: Default::default(),
        };
        let empty = Discovery {
            installations: vec![],
            clients: vec![],
            runners: vec![],
            prefixes: vec![],
            runtimes: vec![],
            issues: vec![],
        };
        for (windows, kind, status) in [
            (true, RuntimeKind::WindowsNative, Status::Supported),
            (true, RuntimeKind::SteamProton, Status::Unsupported),
            (false, RuntimeKind::WindowsNative, Status::Unsupported),
            (false, RuntimeKind::SteamProton, Status::Unsupported),
            (false, RuntimeKind::WineCustom, Status::Experimental),
            (false, RuntimeKind::ExternalSupported, Status::Unsupported),
        ] {
            let result = empty.assess_on(windows, &game, &runtime(kind));
            assert_eq!(result.status, status, "{windows} {kind:?}");
            assert!(!result.reasons.is_empty());
        }
        let native = runtime(RuntimeKind::WindowsNative);
        game.source_kind = SourceKind::Manual;
        let mut check = |status, expected| {
            game.status = status;
            assert_eq!(empty.assess_on(true, &game, &native).status, expected);
        };
        check(Status::Configured, Status::Experimental);
        check(Status::Unsupported, Status::Unsupported);
        check(Status::Missing, Status::Missing);
    }
}
