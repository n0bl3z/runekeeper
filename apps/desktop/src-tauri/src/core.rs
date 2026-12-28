//! Операции приложения поверх crates ядра. О Tauri здесь ничего не известно.
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    ops::ControlFlow,
    path::PathBuf,
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
};

use er_core::{
    ActiveFile, ActiveMod, Error, FileRole, GameInstallation, InstallationStatus, Issue, Profile,
    ProfileMode, Result, Runtime, RuntimeKind, SavePolicy, Severity, Sha256, managed::Recipe,
    normalized_key,
};
use er_launch::{Launcher, VersionPlan, prepare_launch};
use er_platform::{Discovery, Sources, add_manual, refresh, save_runtime};
use er_providers::{
    FileHint, ImportPreview, ImportRequest, ImportedMod, LayoutChoice, Limits, ModsRequest,
    Outcome, Progress, Target, clean_staging, import, import_mods, preview,
};
use er_storage::{Integrity, Locations, RemovalPlan, SnapshotRemovalPlan, Storage, Workspace};
use serde::Deserialize;
use tokio::sync::Notify;
use uuid::Uuid;

use crate::{
    engine::Release,
    overhaul::{self, Source},
    play::Watched,
    settings::Settings,
    versions::{Shown, stuck},
    views::{self, *},
};

pub struct Core {
    pub(crate) workspace: Workspace,
    pub(crate) db: Storage,
    pub(crate) launcher: Launcher,
    pub(crate) watched: Watched,
    pub(crate) release: Release,
    /// Номер задачи установки ME3 и способ её отменить.
    pub(crate) engine_task: Uuid,
    pub(crate) engine_stop: Mutex<Option<Arc<Notify>>>,
    /// Подмена папки ME3 и запуск игры не идут одновременно.
    pub(crate) engine_swap: tokio::sync::Mutex<()>,
    sources: Sources,
    pub(crate) settings: Mutex<Settings>,
    /// Поиски идут по одному: `refresh` нельзя запускать параллельно.
    scanning: tokio::sync::Mutex<()>,
    scan: Mutex<Option<Arc<Scan>>>,
    archives: Mutex<HashMap<Uuid, Arc<Pending>>>,
    /// Источники, открытые в мастере большого мода.
    pub(crate) sources_open: Mutex<HashMap<Uuid, Arc<Source>>>,
    pub(crate) change_plan: Shown<VersionPlan>,
    pub(crate) removal_plan: Shown<(RemovalPlan, Integrity)>,
    pub(crate) snapshot_removal_plan: Shown<SnapshotRemovalPlan>,
    pub(crate) report: Shown<String>,
    /// Показанный рецепт из чужого файла.
    pub(crate) recipe: Shown<Recipe>,
    /// Файлы и папки, выбранные для своей DLL.
    pub(crate) own_picks: Mutex<HashMap<Uuid, PathBuf>>,
    /// Профиль последней проверки и её отчёт.
    pub(crate) last_report: Mutex<Option<(Uuid, String)>>,
    pub notices: Vec<Error>,
}

pub(crate) struct Scan {
    pub(crate) discovery: Discovery,
    /// Среды, которые пользователь ещё не выбирал. В БД попадают вместе с профилем.
    candidates: Vec<(Runtime, InstallationStatus)>,
}

/// Архив или папка, выбранные в системном диалоге. Окно знает только его номер, а не путь.
pub(crate) struct Pending {
    pub(crate) path: PathBuf,
    pub(crate) cancel: Arc<AtomicBool>,
    preview: Mutex<Option<Arc<ImportPreview>>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Template {
    Empty,
    Vanilla,
    Performance,
    Coop,
    Overhaul,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NewProfile {
    pub name: String,
    pub template: Template,
    pub installation_id: Uuid,
    pub runtime_id: Uuid,
    pub separate_save: bool,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ProfilePatch {
    pub name: Option<String>,
    pub installation_id: Option<Uuid>,
    pub runtime_id: Option<Uuid>,
    pub separate_save: Option<bool>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InstallRequest {
    pub layout: LayoutChoice,
    /// Мод из библиотеки, которому добавляется версия. `None` — новый мод.
    pub mod_id: Option<Uuid>,
    pub name: String,
    pub version: String,
}

/// Один из модов, на которые человек разделил папку.
#[derive(Deserialize)]
pub struct SplitMod {
    pub name: String,
    pub files: Vec<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InstallModsRequest {
    pub mods: Vec<SplitMod>,
    pub version: String,
    pub profile_id: Option<Uuid>,
}

pub(crate) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

pub(crate) fn not_found(what: &'static str, id: Uuid) -> Error {
    Error::new("NOT_FOUND", what, id, "Обновите список и повторите")
}

pub(crate) async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static,
) -> Result<T> {
    tauri::async_runtime::spawn_blocking(work)
        .await
        .map_err(|e| {
            Error::new(
                "TASK_FAILED",
                "Операция прервана внутренней ошибкой",
                e,
                "Повторите действие. Если ошибка повторяется, перезапустите приложение",
            )
        })
}

fn same_runtime(a: &Runtime, b: &Runtime) -> bool {
    a.kind == b.kind
        && a.runner_path == b.runner_path
        && a.prefix_path == b.prefix_path
        && a.steam_dir == b.steam_dir
}

/// Режим и политика сейва связаны правилом `Profile::validate`: без отдельного сейва остаётся Vanilla.
fn separate_save(profile: &mut Profile, on: bool) {
    if on == (profile.save_policy == SavePolicy::Isolated) {
        return;
    }
    (profile.mode, profile.save_policy) = if on {
        (ProfileMode::Modded, SavePolicy::Isolated)
    } else {
        (ProfileMode::Vanilla, SavePolicy::Vanilla)
    };
}

fn installation(game: &GameInstallation) -> InstallationView {
    InstallationView {
        id: game.id,
        name: game.display_name.clone(),
        source: game.source_kind.as_str(),
        path: game.game_root.display().to_string(),
        exe_version: game.version.clone(),
        status: game.status.as_str(),
    }
}

fn runtime(item: &Runtime, status: InstallationStatus) -> RuntimeView {
    let folder = |path: &PathBuf| Some(path.parent()?.file_name()?.to_string_lossy().into_owned());
    let name = match item.kind {
        RuntimeKind::WindowsNative => "Windows".into(),
        RuntimeKind::WineCustom if item.steam_dir.is_some() => format!(
            "{} · Windows ME3{}",
            item.runner_path
                .as_ref()
                .and_then(folder)
                .unwrap_or_else(|| "Proton".into()),
            if item.capabilities.contains("prefix_copy") {
                " · копия"
            } else {
                " · исходный префикс"
            }
        ),
        RuntimeKind::WineCustom => {
            let system = item
                .runner_path
                .as_deref()
                .is_some_and(|p| p.starts_with("/usr/") || p.starts_with("/bin/"));
            let prefix = item
                .prefix_path
                .as_ref()
                .and_then(|p| p.file_name())
                .map(|n| n.to_string_lossy())
                .filter(|n| !n.is_empty() && n != ".wine");
            let base = if system {
                "Системный Wine"
            } else {
                "Wine"
            };
            match prefix {
                Some(name) => format!("{base} · {name}"),
                None => base.into(),
            }
        }
        _ => (item.runner_path.as_ref().and_then(folder)).unwrap_or_else(|| "Proton".into()),
    };
    let status = if item.kind == RuntimeKind::WineCustom && status != InstallationStatus::Missing {
        if er_platform::check_wine(item).is_ok() {
            InstallationStatus::Experimental
        } else {
            InstallationStatus::Unsupported
        }
    } else {
        status
    };
    RuntimeView {
        id: item.id,
        kind: item.kind.as_str(),
        name,
        version: item.runner_version.clone(),
        plain_wine: item.kind == RuntimeKind::WineCustom && item.steam_dir.is_none(),
        runner: item.runner_path.as_ref().map(|p| p.display().to_string()),
        proton: None,
        unavailable: HashMap::new(),
        prefix: item.prefix_path.as_ref().map(|p| p.display().to_string()),
        status: status.as_str(),
    }
}

/// Раздел диагностики для кода ядра.
fn section(code: &str) -> &'static str {
    match code {
        "GAME_DIR_MODIFIED" | "GAME_UNKNOWN_DLL" | "EXTERNAL_CHANGE" | "PROXY_OCCUPIED" => "folder",
        "GAME_START_TIMEOUT" => "runtime",
        "REGULATION_VERSION_MISMATCH" => "game",
        "OVERHAUL_SAVE_ISOLATION_UNVERIFIED" => "saves",
        "OVERHAUL_BASE_CONFLICT" => "conflicts",
        c if c.starts_with("OVERHAUL_ADDON_") => "dependencies",
        c if overhaul::describes_base(c) => "overhaul",
        c if c.starts_with("GAME_") => "game",
        c if c.starts_with("ENGINE_") => "engine",
        c if c.starts_with("SAVE") || c.starts_with("ACCOUNT_") || c.starts_with("APPDATA_") => {
            "saves"
        }
        "FIRST_COPY_CONFIRMATION" | "EXTERNAL_SYNC_CONFLICT" | "DISK_FULL" => "saves",
        "MISSING_DEPENDENCY"
        | "INCOMPATIBLE_MODS"
        | "INCOMPATIBLE_VERSION"
        | "DEPENDENCY_UNKNOWN"
        | "DEPENDENCY_CYCLE"
        | "LOAD_ORDER_VIOLATION"
        | "LOAD_ORDER_CYCLE"
        | "MOD_FILES_MISSING"
        | "MOD_FILES_DAMAGED"
        | "LIBRARY_UNREADABLE" => "dependencies",
        "FILE_OVERWRITE" | "MERGE_REQUIRED" | "DUPLICATE_FILES" | "DUPLICATE_NATIVE"
        | "PROXY_COLLISION" | "PROXY_NOT_LOADED" | "PROXY_SAME_NAME" | "PROXY_ENV_CONFLICT" => {
            "conflicts"
        }
        _ => "runtime",
    }
}

impl Core {
    /// Готовит папки, открывает БД с миграциями.
    pub async fn open(locations: Locations, sources: Sources) -> Result<Self> {
        let workspace = blocking(move || Workspace::open(locations)).await??;
        let (settings, notice) = Settings::load(&workspace.locations().config)?;
        let notices: Vec<Error> = notice.into_iter().collect();
        let path = workspace.db_path();
        let db = Storage::open(&path).await.map_err(|e| Error {
            detail: format!("{}: {}", path.display(), e.detail),
            ..e
        })?;
        Ok(Self {
            launcher: Launcher::new(workspace.clone(), db.clone()),
            watched: Default::default(),
            release: Release::default(),
            engine_task: Uuid::new_v4(),
            engine_stop: Default::default(),
            engine_swap: Default::default(),
            workspace,
            db,
            sources,
            settings: Mutex::new(settings),
            scanning: Default::default(),
            scan: Default::default(),
            archives: Default::default(),
            sources_open: Default::default(),
            change_plan: Default::default(),
            removal_plan: Default::default(),
            snapshot_removal_plan: Default::default(),
            report: Default::default(),
            recipe: Default::default(),
            own_picks: Default::default(),
            last_report: Default::default(),
            notices,
        })
    }

    /// Уборка прерванного импорта идёт после восстановления папки игры.
    pub async fn recover_import(&self) -> (usize, Vec<Error>) {
        let mut notices = Vec::new();
        let recovered = match clean_staging(&self.workspace, &self.db).await {
            Ok(done) => {
                notices.extend(done.stuck.into_iter().map(|(_, error)| stuck(error)));
                done.finished
            }
            // Импорт идёт во второй копии приложения, он не прерван.
            Err(e) if e.code == "IMPORT_BUSY" => 0,
            Err(e) => {
                notices.push(e);
                0
            }
        };
        (recovered, notices)
    }

    pub async fn close(&self) {
        self.db.close().await;
    }

    pub async fn settings(&self) -> Result<SettingsView> {
        Ok(SettingsView {
            library_path: self.workspace.locations().library.display().to_string(),
            engine_version: self.installed_engine().await?.map(|e| e.version),
            backup_limit: self.settings_now().backup_limit,
        })
    }

    // Игра и среды

    pub(crate) async fn scan(&self, fresh: bool) -> Result<Arc<Scan>> {
        let _one = self.scanning.lock().await;
        let previous = lock(&self.scan).clone();
        if !fresh && let Some(scan) = previous {
            return Ok(scan);
        }
        let discovery = refresh(&self.db, self.sources.clone()).await?;
        let saved = self.db.runtimes().await?;
        let mut candidates = Vec::new();
        for runner in &discovery.runners {
            let prefixes = discovery.prefixes.iter();
            let mut options: Vec<_> = prefixes
                .filter_map(|p| runner.runtime(Some(p)).ok())
                .collect();
            if options.is_empty() {
                options.extend(runner.runtime(None).ok());
            }
            for mut option in options {
                if saved.iter().any(|r| same_runtime(r, &option)) {
                    continue;
                }
                // Номер не меняется при повторном поиске: он уже может быть выбран в окне.
                let known = previous.iter().flat_map(|scan| &scan.candidates);
                if let Some((old, _)) = known.clone().find(|(r, _)| same_runtime(r, &option)) {
                    option.id = old.id;
                }
                candidates.push((option, runner.status));
            }
        }
        let scan = Arc::new(Scan {
            discovery,
            candidates,
        });
        *lock(&self.scan) = Some(scan.clone());
        Ok(scan)
    }

    /// Первый поиск после запуска. Повторные вызовы ничего не делают.
    pub async fn ensure_scanned(&self) -> Result<()> {
        self.scan(false).await.map(drop)
    }

    pub async fn installations(&self) -> Result<Vec<InstallationView>> {
        Ok(self
            .db
            .installations()
            .await?
            .iter()
            .map(installation)
            .collect())
    }

    pub async fn discover(&self) -> Result<DiscoveryView> {
        let scan = self.scan(true).await?;
        Ok(DiscoveryView {
            installations: self.installations().await?,
            issues: errors(&scan.discovery.issues),
        })
    }

    pub async fn add_installation(&self, path: PathBuf) -> Result<InstallationView> {
        let found = {
            let _one = self.scanning.lock().await;
            add_manual(&self.db, &path).await?
        };
        self.scan(true).await?;
        Ok(installation(&found.installation))
    }

    pub async fn save_wine(&self, runtime: Runtime) -> Result<Uuid> {
        let saved = save_runtime(&self.db, runtime).await?;
        self.scan(true).await?;
        Ok(saved.id)
    }

    pub async fn runtimes(&self) -> Result<Vec<RuntimeView>> {
        let scan = lock(&self.scan).clone();
        let saved = self.db.runtimes().await?;
        // VDF, метаданные префикса и список сейвов могут быть на другом диске.
        blocking(move || {
            let status = |item: &Runtime| {
                let known = scan.iter().flat_map(|s| &s.discovery.runtimes);
                let mut found = known.filter(|r| r.runtime.id == item.id);
                found
                    .next()
                    .map_or(InstallationStatus::Configured, |r| r.status)
            };
            let view = |item: &Runtime, status| {
                let mut view = runtime(item, status);
                if let Some(scan) = &scan {
                    crate::proton::describe(&mut view, &scan.discovery, item);
                }
                view
            };
            let mut views: Vec<_> = saved.iter().map(|r| view(r, status(r))).collect();
            for (item, status) in scan.iter().flat_map(|s| &s.candidates) {
                if !saved.iter().any(|r| same_runtime(r, item)) {
                    views.push(view(item, *status));
                }
            }
            views
        })
        .await
    }

    pub(crate) async fn find_runtime(&self, id: Uuid) -> Result<Runtime> {
        if let Some(found) = self.db.runtimes().await?.into_iter().find(|r| r.id == id) {
            return Ok(found);
        }
        let scan = lock(&self.scan).clone();
        scan.iter()
            .flat_map(|s| &s.candidates)
            .find(|(r, _)| r.id == id)
            .map(|(r, _)| r.clone())
            .ok_or_else(|| not_found("Среда запуска не найдена", id))
    }

    pub async fn validate_runtime(
        &self,
        installation_id: Uuid,
        runtime_id: Uuid,
    ) -> Result<AssessmentView> {
        let scan = self.scan(false).await?;
        let game = self.find_game(installation_id).await?;
        let runtime = self.find_runtime(runtime_id).await?;
        let result = scan.discovery.assess(&game, &runtime);
        Ok(AssessmentView {
            status: result.status.as_str(),
            issues: errors(&result.reasons),
        })
    }

    pub(crate) async fn find_game(&self, id: Uuid) -> Result<GameInstallation> {
        let games = self.db.installations().await?;
        games
            .into_iter()
            .find(|g| g.id == id)
            .ok_or_else(|| not_found("Установка игры не найдена", id))
    }

    // Профили

    pub async fn profiles(&self) -> Result<ProfilesView> {
        let profiles = self.db.profile_views().await?;
        let chosen = self.settings_now().active_profile;
        let active = profiles.iter().find(|p| Some(p.id) == chosen);
        Ok(ProfilesView {
            active_id: active.or(profiles.first()).map(|p| p.id),
            profiles,
        })
    }

    pub async fn create_profile(&self, input: NewProfile) -> Result<Uuid> {
        let runtime = save_runtime(&self.db, self.find_runtime(input.runtime_id).await?).await?;
        let mut profile = Profile::new(
            input.name.trim(),
            input.installation_id,
            runtime.id,
            ProfileMode::Modded,
        );
        separate_save(&mut profile, input.separate_save);
        let template = match input.template {
            Template::Empty => "empty",
            Template::Vanilla => "vanilla",
            Template::Performance => "performance",
            Template::Coop => "coop",
            Template::Overhaul => "overhaul",
        };
        profile.settings = serde_json::json!({ "template": template });
        profile.engine_version_id = self.installed_engine().await?.map(|e| e.id);
        let first = self.profiles().await?.active_id.is_none();
        self.db.save_profile(&profile).await?;
        if first {
            // Профиль уже создан. Без записи активным всё равно станет первый по списку.
            let _ = self.set_active_profile(profile.id).await;
        }
        Ok(profile.id)
    }

    pub async fn clone_profile(&self, id: Uuid, name: &str) -> Result<Uuid> {
        let copy = self.db.clone_profile(id, name.trim()).await?;
        // Приватные настройки сборки лежат в папке профиля, ядро их не копирует.
        if let Err(e) = self.copy_private(id, &copy).await {
            self.db.delete_profile(copy.id).await?;
            return Err(e);
        }
        Ok(copy.id)
    }

    pub async fn update_profile(&self, id: Uuid, patch: ProfilePatch) -> Result<()> {
        let runtime = match patch.runtime_id {
            Some(id) => Some(save_runtime(&self.db, self.find_runtime(id).await?).await?),
            None => None,
        };
        self.edit(id, move |p| {
            if let Some(name) = patch.name {
                p.name = name.trim().into();
            }
            if let Some(id) = patch.installation_id {
                p.installation_id = id;
            }
            if let Some(runtime) = runtime {
                p.runtime_id = runtime.id;
            }
            if let Some(on) = patch.separate_save {
                separate_save(p, on);
            }
            Ok(())
        })
        .await
    }

    async fn edit(&self, id: Uuid, change: impl FnOnce(&mut Profile) -> Result<()>) -> Result<()> {
        self.db.edit_profile(id, change).await.map(drop)
    }

    pub async fn remove_profile(&self, id: Uuid) -> Result<()> {
        self.db.delete_profile(id).await?;
        if self.settings_now().active_profile == Some(id)
            && let Some(next) = self.profiles().await?.active_id
        {
            let _ = self.set_active_profile(next).await;
        }
        Ok(())
    }

    pub async fn set_active_profile(&self, id: Uuid) -> Result<()> {
        self.db.profile(id).await?;
        self.change_settings(|s| s.active_profile = Some(id))
    }

    /// Настройки из файла: их мог изменить другой процесс. Нечитаемый файл заменяют последние известные.
    pub(crate) fn settings_now(&self) -> Settings {
        let mut settings = lock(&self.settings);
        if let Ok((found, None)) = Settings::load(&self.workspace.locations().config) {
            *settings = found;
        }
        settings.clone()
    }

    /// Настройки в памяти меняются только вместе с файлом.
    pub(crate) fn change_settings(&self, change: impl FnOnce(&mut Settings)) -> Result<()> {
        let config = &self.workspace.locations().config;
        let _other_process = Settings::lock(config)?;
        let mut next = self.settings_now();
        change(&mut next);
        next.save(config)?;
        *lock(&self.settings) = next;
        Ok(())
    }

    pub async fn set_mod_enabled(&self, id: Uuid, mod_id: Uuid, enabled: bool) -> Result<()> {
        self.edit(id, |p| p.set_enabled(mod_id, enabled)).await
    }

    pub async fn set_load_order(&self, id: Uuid, mod_ids: &[Uuid]) -> Result<()> {
        self.edit(id, |p| p.set_load_order(mod_ids)).await
    }

    /// Добавляет мод последним. Другую версию ставит только план: он делает снимок сборки.
    pub async fn set_profile_mod(&self, id: Uuid, mod_id: Uuid, version_id: Uuid) -> Result<()> {
        self.edit(id, |p| add_to_profile(p, mod_id, version_id))
            .await
    }

    pub async fn remove_profile_mod(&self, id: Uuid, mod_id: Uuid) -> Result<()> {
        self.edit(id, |p| p.remove_mod(mod_id)).await
    }

    // Библиотека

    pub async fn mods(&self) -> Result<Vec<ModView>> {
        let mut views = Vec::new();
        for item in self.db.mods().await? {
            let mut versions = Vec::new();
            for version in self.db.mod_versions(item.id).await? {
                versions.push(VersionView {
                    dependencies: self.db.dependencies(version.id).await?,
                    source_file: version.manifest["source_file"].as_str().map(Into::into),
                    managed: version.manifest["managed_release"].is_object(),
                    folder: version.manifest["format"] == "folder",
                    addon_target: self.db.addon_target(version.id).await?.map(Into::into),
                    id: version.id,
                    label: version.version_label,
                    installed_at: version.installed_at,
                    compatibility: version.compatibility.as_str(),
                });
            }
            versions.sort_by_key(|v| std::cmp::Reverse(v.installed_at));
            if !versions.is_empty() {
                views.push(ModView {
                    id: item.id,
                    name: item.name,
                    author: item.author,
                    source: item.provider.as_str(),
                    kind: item.classification.content_kind.as_str(),
                    versions,
                });
            }
        }
        Ok(views)
    }

    pub async fn mod_files(&self, version_id: Uuid) -> Result<FilesView> {
        let files = self.db.mod_files(version_id).await?;
        Ok(FilesView {
            total: files.len(),
            size_bytes: files.iter().map(|f| f.size).sum(),
            paths: files
                .into_iter()
                .take(MAX_FILES)
                .map(|f| f.managed_path)
                .collect(),
        })
    }

    // Диагностика

    /// Все известные причины, по которым профиль нельзя запустить, и предупреждения.
    pub async fn analyze_profile(
        &self,
        id: Uuid,
        report: impl FnMut(&'static str, u64, u64),
    ) -> Result<Vec<CheckView>> {
        let profile = self.db.profile(id).await?;
        let mut scan = self.scan(false).await?;
        let mut game = self.find_game(profile.installation_id).await?;
        // Игру могли удалить или вернуть после поиска.
        let exe = game.exe_path.clone();
        let present = blocking(move || exe.is_file()).await?;
        if present == (game.status == InstallationStatus::Missing) {
            scan = self.scan(true).await?;
            game = self.find_game(profile.installation_id).await?;
        }
        let chosen = self.find_runtime(profile.runtime_id).await?;

        let total = self.profile_weight(id).await?;
        let work = self.launch_issues(&scan, id);
        let (mut found, text) = Self::verifying(total, report, work).await?;
        *lock(&self.last_report) = Some((id, text));
        let installed = scan.discovery.installations.iter();
        let mut extra: Vec<Error> = installed
            .filter(|f| f.installation.id == game.id)
            .flat_map(|f| f.issues.clone())
            .collect();
        extra.extend(scan.discovery.assess(&game, &chosen).reasons);
        let mut extra: Vec<Issue> = extra.into_iter().map(Issue::from).collect();
        if game.status == InstallationStatus::Missing && profile.mode != ProfileMode::Vanilla {
            // Без игры запуск дальше не проверяется, а собирать моды по-прежнему можно.
            extra.extend(
                prepare_launch(&self.db, &self.workspace, &profile)
                    .await?
                    .issues,
            );
        }
        for issue in extra {
            let same = |i: &Issue| i.error.code == issue.error.code && i.mod_ids == issue.mod_ids;
            if !found.iter().any(same) {
                found.push(issue);
            }
        }

        let base = self.base_issues(&profile).await?;
        // Манифест знает подробности: его причина заменяет общую с тем же кодом.
        found.retain(|i| !base.iter().any(|b| b.error.code == i.error.code));
        found.extend(base);

        let engines = self.db.engine_versions().await?;
        let engine = engines
            .iter()
            .find(|e| Some(e.id) == profile.engine_version_id);
        let view = runtime(&chosen, InstallationStatus::Configured);
        let version = view.version.unwrap_or_default();
        let base = match profile.overhaul {
            Some(base) => Some(("overhaul", self.base_label(base).await?)),
            None => None,
        };
        let checks = [
            ("game", game.version),
            ("engine", engine.map(|e| e.version.clone())),
            (
                "runtime",
                Some(format!("{} {version}", view.name).trim().into()),
            ),
            ("dependencies", None),
            ("conflicts", None),
            ("saves", None),
            ("folder", None),
        ];
        let checks = base.into_iter().chain(checks).map(|(id, value)| {
            let own: Vec<_> = found
                .extract_if(.., |i| section(i.error.code) == id)
                .collect();
            let rank = |s: Severity| s as u8;
            let worst = own
                .iter()
                .map(|i| i.error.severity)
                .max_by_key(|s| rank(*s));
            CheckView {
                id,
                severity: worst.map_or("ok", severity),
                value,
                issues: issues(own),
            }
        });
        Ok(checks.collect())
    }

    // Импорт

    /// Запоминает выбранный архив или папку. Содержимое проверит `inspect_archive`.
    pub fn add_archive(&self, path: PathBuf) -> Uuid {
        let id = Uuid::new_v4();
        let pending = Pending {
            path,
            cancel: Default::default(),
            preview: Default::default(),
        };
        lock(&self.archives).insert(id, Arc::new(pending));
        id
    }

    fn pending(&self, id: Uuid) -> Result<Arc<Pending>> {
        let found = lock(&self.archives).get(&id).cloned();
        found.ok_or_else(|| {
            Error::new(
                "ARCHIVE_NOT_SELECTED",
                "Архив больше не выбран",
                id,
                "Выберите файл заново",
            )
        })
    }

    pub(crate) fn inspected(&self, id: Uuid) -> Result<(Arc<Pending>, Arc<ImportPreview>)> {
        let pending = self.pending(id)?;
        let preview = lock(&pending.preview).clone();
        let preview = preview.ok_or_else(|| {
            Error::new(
                "ARCHIVE_NOT_INSPECTED",
                "Архив ещё не проверен",
                id,
                "Дождитесь окончания проверки",
            )
        })?;
        Ok((pending, preview))
    }

    pub async fn inspect_archive(
        &self,
        id: Uuid,
        report: impl FnMut(Progress) + Send + 'static,
    ) -> Result<ArchiveView> {
        let pending = self.pending(id)?;
        let progress = cancellable(&pending.cancel, report);
        let mut found = preview(&self.db, &pending.path, Limits::default(), progress).await?;
        let mut folders = BTreeSet::new();
        for entry in &found.entries {
            let mut path = entry.path.as_str();
            while let Some((parent, _)) = path.rsplit_once('/') {
                folders.insert(parent.to_owned());
                path = parent;
            }
        }
        folders.insert(String::new());
        let roots = |first: &[String]| {
            let rest = folders.iter().filter(|f| !first.contains(f)).cloned();
            first.iter().cloned().chain(rest).take(MAX_FILES).collect()
        };
        let view = ArchiveView {
            id,
            suggested_name: found.suggested_name.clone(),
            size_bytes: found.archive_size,
            format: found.format,
            package_roots: roots(&found.package_roots),
            native_roots: roots(&found.native_roots),
            recommended: found.recommended.as_ref().map(|l| l.choice.clone()),
            installed: found
                .installed
                .iter()
                .map(|v| InstalledView {
                    mod_id: v.mod_id,
                    version: v.version_label.clone(),
                })
                .collect(),
            optional: found.optional.clone(),
            split: found.split.take(),
        };
        *lock(&pending.preview) = Some(Arc::new(found));
        Ok(view)
    }

    pub async fn preview_install(
        &self,
        id: Uuid,
        choice: &LayoutChoice,
        mod_id: Option<Uuid>,
        profile_id: Option<Uuid>,
    ) -> Result<PlanView> {
        let (_, preview) = self.inspected(id)?;
        let layout = preview.layout(choice)?;
        let collisions = match profile_id {
            Some(profile_id) => {
                let files = layout
                    .files
                    .iter()
                    .map(|f| (f.managed_path.as_str(), f.role));
                self.collisions(profile_id, mod_id.unwrap_or(id), files)
                    .await?
            }
            None => vec![],
        };
        let warnings = layout.warnings.iter().map(|w| Issue {
            error: Error {
                severity: w.severity,
                ..Error::new(w.code, w.message, w.paths.first().map_or("", |p| p), "")
            },
            mod_ids: vec![],
            files: w.paths.clone(),
        });
        let warnings = views::issues(warnings);
        // Невыбранные необязательные файлы окно показывает отдельной группой.
        let optional: BTreeSet<_> = preview.optional.iter().map(|f| f.path.as_str()).collect();
        let planned = layout.files.into_iter().map(|f| PlanItemView {
            role: FileHint::new(&f.original_path, f.role).role,
            source: f.original_path,
            target: Some(f.managed_path),
        });
        let skipped = layout.skipped.into_iter();
        let skipped = skipped.filter(|path| !optional.contains(path.as_str()));
        let skipped = skipped.map(|source| PlanItemView {
            role: FileHint::new(&source, er_providers::file_role(&source)).role,
            source,
            target: None,
        });
        let mut counts = BTreeMap::new();
        let mut items = Vec::new();
        for item in planned.chain(skipped) {
            let count = counts.entry(item.role).or_insert(0);
            *count += 1;
            if *count <= MAX_FILES {
                items.push(item);
            }
        }
        Ok(PlanView {
            items,
            total: counts.values().sum(),
            counts,
            size_bytes: layout.total_size,
            warnings,
            collisions,
        })
    }

    /// Какие пути нового мода уже заняты включёнными модами профиля.
    async fn collisions(
        &self,
        profile_id: Uuid,
        new_id: Uuid,
        new_files: impl Iterator<Item = (&str, FileRole)>,
    ) -> Result<Vec<IssueView>> {
        let mut mods = Vec::new();
        let mut files = Vec::new();
        let active = |mod_id| ActiveMod {
            mod_id,
            name: String::new(),
            version_label: String::new(),
            dependencies: vec![],
        };
        let loaded = |role| matches!(role, FileRole::Package | FileRole::Native | FileRole::Proxy);
        let profile = self.db.profile(profile_id).await?;
        let others = profile
            .mods
            .iter()
            .filter(|m| m.enabled && m.mod_id != new_id);
        for item in others {
            for file in self.db.mod_files(item.version_id).await? {
                if loaded(file.role) {
                    files.push(ActiveFile {
                        order: mods.len(),
                        normalized_key: normalized_key(&file.managed_path)?,
                        managed_path: file.managed_path,
                        content_hash: file.content_hash,
                        role: file.role,
                    });
                }
            }
            mods.push(active(item.mod_id));
        }
        for (path, role) in new_files.filter(|(_, role)| loaded(*role)) {
            files.push(ActiveFile {
                order: mods.len(),
                normalized_key: normalized_key(path)?,
                managed_path: path.into(),
                // До распаковки хеша нет, поэтому файл считается отличающимся.
                content_hash: Sha256([0; 32]),
                role,
            });
        }
        mods.push(active(new_id));
        let found = er_core::analyze(&mods, files).into_iter().filter(|i| {
            // О незагруженных proxy-DLL говорят предупреждения раскладки.
            i.mod_ids.contains(&new_id) && i.error.code != "PROXY_NOT_LOADED"
        });
        Ok(issues(found))
    }

    pub async fn install_mod(
        &self,
        id: Uuid,
        request: InstallRequest,
        report: impl FnMut(Progress) + Send + 'static,
    ) -> Result<ImportedView> {
        let (pending, preview) = self.inspected(id)?;
        let target = match request.mod_id {
            Some(id) => Target::ExistingMod(id),
            None => Target::NewMod {
                name: request.name.trim().into(),
                author: None,
                source_url: None,
            },
        };
        let progress = cancellable(&pending.cancel, report);
        let request = ImportRequest {
            archive: pending.path.clone(),
            archive_hash: preview.archive_hash,
            layout: request.layout,
            target,
            version_label: request.version.trim().into(),
        };
        let outcome = import(
            &self.workspace,
            &self.db,
            request,
            Limits::default(),
            progress,
        )
        .await?;
        lock(&self.archives).remove(&id);
        Ok(imported(outcome))
    }

    /// Пересечения будущих модов с профилем. Заодно проверяет, что каждый мод можно собрать.
    pub async fn preview_mods(
        &self,
        id: Uuid,
        mods: &[SplitMod],
        profile_id: Option<Uuid>,
    ) -> Result<Vec<IssueView>> {
        let (_, preview) = self.inspected(id)?;
        let mut files = Vec::new();
        for item in mods {
            files.extend(preview.split_layout(&item.files)?.files);
        }
        let Some(profile_id) = profile_id else {
            return Ok(vec![]);
        };
        let files = files.iter().map(|f| (f.managed_path.as_str(), f.role));
        self.collisions(profile_id, id, files).await
    }

    /// Несколько модов из одной папки: в библиотеку и в профиль попадают все или ни одного.
    pub async fn install_mods(
        &self,
        id: Uuid,
        request: InstallModsRequest,
        report: impl FnMut(Progress) + Send + 'static,
    ) -> Result<ImportedModsView> {
        let (pending, preview) = self.inspected(id)?;
        let mods = request.mods.into_iter().map(|m| ImportedMod {
            name: m.name.trim().into(),
            files: m.files,
        });
        let import = ModsRequest {
            archive: pending.path.clone(),
            archive_hash: preview.archive_hash,
            version_label: request.version.trim().into(),
            mods: mods.collect(),
        };
        let progress = cancellable(&pending.cancel, report);
        let limits = Limits::default();
        let outcomes = import_mods(&self.workspace, &self.db, import, limits, progress).await?;
        lock(&self.archives).remove(&id);
        let mods: Vec<_> = outcomes.into_iter().map(imported).collect();
        let profile_error = match request.profile_id {
            Some(profile_id) => {
                let add = |p: &mut Profile| {
                    let mut each = mods.iter();
                    each.try_for_each(|m| add_to_profile(p, m.mod_id, m.version_id))
                };
                self.edit(profile_id, add).await.err()
            }
            None => None,
        };
        Ok(ImportedModsView {
            mods,
            profile_error,
        })
    }

    /// Прерывает проверку или импорт. Уборку сделает сам импорт.
    pub fn cancel_task(&self, id: Uuid) -> Result<()> {
        if self.cancel_engine(id) || self.cancel_overhaul(id) {
            return Ok(());
        }
        self.pending(id)?.cancel.store(true, Ordering::Relaxed);
        Ok(())
    }

    /// Окно импорта закрыто.
    pub fn discard_archive(&self, id: Uuid) {
        if let Some(pending) = lock(&self.archives).remove(&id) {
            pending.cancel.store(true, Ordering::Relaxed);
        }
    }
}

fn add_to_profile(p: &mut Profile, mod_id: Uuid, version_id: Uuid) -> Result<()> {
    if let Some(item) = p.mods.iter().find(|m| m.mod_id == mod_id) {
        if item.version_id == version_id {
            return Ok(());
        }
        return Err(Error::new(
            "VERSION_PLAN_REQUIRED",
            "В профиле уже есть другая версия этого мода",
            mod_id,
            "Смените версию на странице мода: Runekeeper покажет разницу и сохранит снимок",
        ));
    }
    let enabled = p.mode != ProfileMode::Vanilla;
    p.add_mod(mod_id, version_id, enabled)
}

fn imported(outcome: Outcome) -> ImportedView {
    let (version, already_installed) = match outcome {
        Outcome::Installed(version) => (version, false),
        Outcome::AlreadyInstalled(version) => (version, true),
    };
    ImportedView {
        mod_id: version.mod_id,
        version_id: version.id,
        already_installed,
    }
}

pub(crate) fn cancellable(
    cancel: &Arc<AtomicBool>,
    mut report: impl FnMut(Progress) + Send + 'static,
) -> impl FnMut(Progress) -> ControlFlow<()> + Send + 'static {
    let cancel = cancel.clone();
    cancel.store(false, Ordering::Relaxed);
    move |progress| {
        report(progress);
        if cancel.load(Ordering::Relaxed) {
            ControlFlow::Break(())
        } else {
            ControlFlow::Continue(())
        }
    }
}
