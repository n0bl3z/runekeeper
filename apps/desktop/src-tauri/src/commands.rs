//! Команды и события Tauri. Проверки и правила — в `core.rs` и crates ядра.
use std::{
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};

use er_core::{ContentKind, Error, Result, search::Verdict};
use er_launch::LaunchRequest;
use er_platform::Sources;
use er_providers::{LayoutChoice, Progress, Stage};
use er_storage::Locations;
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Builder, Emitter, Manager, Runtime, State, WebviewWindow};
use tauri_plugin_dialog::{DialogExt, FileDialogBuilder, FilePath};
use tokio::sync::{OnceCell, oneshot};
use uuid::Uuid;

use crate::{
    agent::{AgentState, AgentView},
    core::{Core, InstallModsRequest, InstallRequest, NewProfile, ProfilePatch, SplitMod},
    overhaul::*,
    own_proxy::*,
    play::Emit,
    recipes::RecipePreview,
    safe_mode::*,
    settings::AgentAccess,
    versions::*,
    views::*,
};

const TASK_PROGRESS: &str = "task/progress";
const INSTALLATION_CHANGED: &str = "installation/changed";
const SESSION_STATE: &str = "session/state";
const RECOVERY_REQUIRED: &str = "recovery/required";

type Places = Box<dyn Fn() -> Result<(Locations, Sources)> + Send + Sync>;

/// Ядро открывается первой командой. После ошибки следующая команда пробует снова.
pub struct App {
    places: Places,
    core: OnceCell<Arc<Core>>,
}

impl App {
    pub fn new(places: impl Fn() -> Result<(Locations, Sources)> + Send + Sync + 'static) -> Self {
        Self {
            places: Box::new(places),
            core: OnceCell::new(),
        }
    }

    #[cfg(all(test, target_os = "linux"))]
    pub(crate) fn with_core(self, core: Arc<Core>) -> Self {
        Self {
            core: OnceCell::from(core),
            ..self
        }
    }

    /// Папки приложения. Ничего не создаёт и не открывает.
    pub(crate) fn locations(&self) -> Result<Locations> {
        (self.places)().map(|(locations, _)| locations)
    }

    pub(crate) fn opened(&self) -> Option<&Arc<Core>> {
        self.core.get()
    }

    pub(crate) async fn core(&self) -> Result<&Arc<Core>> {
        let open = async || {
            let (locations, sources) = (self.places)()?;
            Core::open(locations, sources).await.map(Arc::new)
        };
        self.core.get_or_try_init(open).await
    }

    pub async fn close(&self) {
        if let Some(core) = self.core.get() {
            core.close().await;
        }
    }
}

pub fn register<R: Runtime>(builder: Builder<R>) -> Builder<R> {
    builder
        .manage(App::new(|| Ok((Locations::system()?, Sources::system()?))))
        .invoke_handler(handler())
}

pub fn handler<R: Runtime>() -> impl Fn(tauri::ipc::Invoke<R>) -> bool + Send + Sync + 'static {
    tauri::generate_handler![
        get_app_info,
        get_settings,
        list_installations,
        discover_installations,
        add_manual_installation,
        list_runtimes,
        configure_wine,
        proton_space,
        configure_proton,
        validate_runtime,
        list_profiles,
        create_profile,
        clone_profile,
        update_profile,
        remove_profile,
        set_active_profile,
        set_mod_enabled,
        set_load_order,
        set_profile_mod,
        remove_profile_mod,
        list_mods,
        list_mod_files,
        analyze_profile,
        plan_version_change,
        apply_version_change,
        verify_mod_version,
        repair_mod_version,
        plan_version_removal,
        remove_mod_version,
        plan_snapshot_removal,
        remove_snapshot,
        list_leftovers,
        remove_leftover,
        preview_report,
        save_report,
        pick_archive,
        inspect_archive,
        preview_install,
        install_mod,
        preview_mods,
        install_mods,
        cancel_task,
        discard_archive,
        update_settings,
        get_engine,
        install_engine,
        preflight,
        start_session,
        list_sessions,
        recover_session,
        close_session,
        keep_session,
        dismiss_session,
        leave_session_files,
        reset_proxy_settings,
        get_session_log,
        list_accounts,
        list_backups,
        create_backup,
        verify_backup,
        pin_backup,
        restore_backup,
        plan_retention,
        remove_backups,
        pick_overhaul,
        inspect_overhaul,
        list_overhaul_folder,
        review_overhaul,
        plan_overhaul,
        confirm_overhaul,
        discard_overhaul,
        create_overhaul_profile,
        get_overhaul,
        configure_overhaul,
        pick_recipe,
        save_recipe,
        compare_bases,
        classify_mod,
        set_addon_target,
        resolve_dependencies,
        disable_impact,
        add_dependency,
        remove_dependency,
        list_safe_modes,
        start_safe_mode,
        rate_safe_mode,
        set_safe_mode_group,
        finish_safe_mode,
        list_own_proxies,
        pick_own_proxy,
        save_own_proxy,
        resolve_own_proxy,
        remove_own_proxy,
        set_own_proxy,
        get_agent_access,
        set_agent_access,
        agent_state,
        answer_agent,
    ]
}

/// Открывает ядро и один раз запускает поиск игры в фоне.
#[tauri::command]
async fn get_app_info<R: Runtime>(app: AppHandle<R>) -> Result<AppInfo> {
    let state = app.state::<App>();
    let core = state.core().await?;
    let mut notices = errors(&core.notices);
    // Отсчёт до закрытия зависшей игры есть кому показать. У сервера для ИИ окна нет.
    core.launcher.allow_auto_close();
    // До первого показа: окно сразу знает, идёт ли игра. Ошибка здесь не мешает открыть приложение.
    let finished = match core.recover_sessions(emitter(app.clone())).await {
        Ok(done) => {
            notices.extend(done.issues);
            done.finished
        }
        Err(e) => {
            notices.extend(errors(&[e]));
            vec![]
        }
    };
    let (recovered, warnings) = core.recover_import().await;
    notices.extend(errors(&warnings));
    match core.recover_safe_mode().await {
        Ok(left) => notices.extend(left),
        Err(e) => notices.extend(errors(&[e])),
    }
    let info = AppInfo {
        version: app.package_info().version.to_string(),
        platform: if cfg!(windows) { "Windows" } else { "Linux" },
        features: &[
            "install",
            "filePicker",
            "wine",
            "launch",
            "saves",
            "engine",
            "logs",
            "rollback",
            "snapshotRemoval",
            "report",
            "folderImport",
            "safeMode",
            // На Windows размещения в папке игры пока нет.
            #[cfg(target_os = "linux")]
            "ownProxy",
        ],
        recovered,
        notices,
        finished,
    };
    let handle = app.clone();
    tauri::async_runtime::spawn(async move {
        let state = handle.state::<App>();
        // Об ошибке поиска сообщат диагностика и кнопка «Найти снова»: они повторят его.
        if let Ok(core) = state.core().await
            && core.ensure_scanned().await.is_ok()
        {
            let _ = handle.emit(INSTALLATION_CHANGED, ());
        }
    });
    Ok(info)
}

#[tauri::command]
async fn get_settings(app: State<'_, App>) -> Result<SettingsView> {
    app.core().await?.settings().await
}

#[tauri::command]
async fn list_installations(app: State<'_, App>) -> Result<Vec<InstallationView>> {
    app.core().await?.installations().await
}

#[tauri::command]
async fn discover_installations(app: State<'_, App>) -> Result<DiscoveryView> {
    app.core().await?.discover().await
}

/// Путь выбирается только в системном диалоге. `None` — пользователь передумал.
#[tauri::command]
async fn add_manual_installation<R: Runtime>(
    window: WebviewWindow<R>,
    app: State<'_, App>,
) -> Result<Option<InstallationView>> {
    let core = app.core().await?;
    match ask(&window, |dialog, done| dialog.pick_folder(done)).await? {
        Some(path) => core.add_installation(path).await.map(Some),
        None => Ok(None),
    }
}

/// WebView не может прислать путь к произвольной программе.
#[tauri::command]
async fn configure_wine<R: Runtime>(
    window: WebviewWindow<R>,
    app: State<'_, App>,
) -> Result<Option<Uuid>> {
    let Some(runner) = ask(&window, |dialog, done| {
        dialog
            .set_title("Выберите wine или wine64 из доверенной сборки")
            .pick_file(done)
    })
    .await?
    else {
        return Ok(None);
    };
    let Some(prefix) = ask(&window, |dialog, done| {
        dialog
            .set_title("Выберите префикс игры с папкой drive_c")
            .pick_folder(done)
    })
    .await?
    else {
        return Ok(None);
    };
    let core = app.core().await?;
    let runtime =
        er_platform::wine_runner(&runner)?.runtime(Some(&er_platform::wine_prefix(&prefix)?))?;
    er_platform::check_wine(&runtime)?;
    core.save_wine(runtime).await.map(Some)
}

#[tauri::command]
async fn proton_space(app: State<'_, App>, runtime_id: Uuid) -> Result<crate::proton::Space> {
    app.core().await?.proton_space(runtime_id).await
}

#[tauri::command]
async fn configure_proton(app: State<'_, App>, runtime_id: Uuid, copy: bool) -> Result<Uuid> {
    app.core().await?.configure_proton(runtime_id, copy).await
}

#[tauri::command]
async fn list_runtimes(app: State<'_, App>) -> Result<Vec<RuntimeView>> {
    app.core().await?.runtimes().await
}

#[tauri::command]
async fn validate_runtime(
    app: State<'_, App>,
    installation_id: Uuid,
    runtime_id: Uuid,
) -> Result<AssessmentView> {
    let core = app.core().await?;
    core.validate_runtime(installation_id, runtime_id).await
}

#[tauri::command]
async fn list_profiles(app: State<'_, App>) -> Result<ProfilesView> {
    app.core().await?.profiles().await
}

#[tauri::command]
async fn create_profile(app: State<'_, App>, input: NewProfile) -> Result<Uuid> {
    app.core().await?.create_profile(input).await
}

#[tauri::command]
async fn clone_profile(app: State<'_, App>, id: Uuid, name: String) -> Result<Uuid> {
    app.core().await?.clone_profile(id, &name).await
}

#[tauri::command]
async fn update_profile(app: State<'_, App>, id: Uuid, patch: ProfilePatch) -> Result<()> {
    app.core().await?.update_profile(id, patch).await
}

#[tauri::command]
async fn remove_profile(app: State<'_, App>, id: Uuid) -> Result<()> {
    app.core().await?.remove_profile(id).await
}

#[tauri::command]
async fn set_active_profile(app: State<'_, App>, id: Uuid) -> Result<()> {
    app.core().await?.set_active_profile(id).await
}

#[tauri::command]
async fn set_mod_enabled(
    app: State<'_, App>,
    profile_id: Uuid,
    mod_id: Uuid,
    enabled: bool,
) -> Result<()> {
    let core = app.core().await?;
    core.set_mod_enabled(profile_id, mod_id, enabled).await
}

#[tauri::command]
async fn set_load_order(app: State<'_, App>, profile_id: Uuid, mod_ids: Vec<Uuid>) -> Result<()> {
    let core = app.core().await?;
    core.set_load_order(profile_id, &mod_ids).await
}

#[tauri::command]
async fn set_profile_mod(
    app: State<'_, App>,
    profile_id: Uuid,
    mod_id: Uuid,
    version_id: Uuid,
) -> Result<()> {
    let core = app.core().await?;
    core.set_profile_mod(profile_id, mod_id, version_id).await
}

#[tauri::command]
async fn remove_profile_mod(app: State<'_, App>, profile_id: Uuid, mod_id: Uuid) -> Result<()> {
    let core = app.core().await?;
    core.remove_profile_mod(profile_id, mod_id).await
}

#[tauri::command]
async fn list_mods(app: State<'_, App>) -> Result<Vec<ModView>> {
    app.core().await?.mods().await
}

#[tauri::command]
async fn list_mod_files(app: State<'_, App>, version_id: Uuid) -> Result<FilesView> {
    app.core().await?.mod_files(version_id).await
}

#[tauri::command]
async fn analyze_profile<R: Runtime>(
    handle: AppHandle<R>,
    app: State<'_, App>,
    profile_id: Uuid,
) -> Result<Vec<CheckView>> {
    let core = app.core().await?;
    core.analyze_profile(profile_id, reporter(handle, profile_id))
        .await
}

#[tauri::command]
async fn plan_version_change<R: Runtime>(
    handle: AppHandle<R>,
    app: State<'_, App>,
    profile_id: Uuid,
    change: ChangeInput,
) -> Result<ChangePlanView> {
    let core = app.core().await?;
    core.plan_change(profile_id, change, reporter(handle, profile_id))
        .await
}

#[tauri::command]
async fn apply_version_change<R: Runtime>(
    handle: AppHandle<R>,
    app: State<'_, App>,
    profile_id: Uuid,
    plan_id: Uuid,
) -> Result<Vec<IssueView>> {
    let core = app.core().await?;
    core.apply_change(profile_id, plan_id, reporter(handle, profile_id))
        .await
}

#[tauri::command]
async fn verify_mod_version<R: Runtime>(
    handle: AppHandle<R>,
    app: State<'_, App>,
    version_id: Uuid,
) -> Result<IntegrityView> {
    let core = app.core().await?;
    core.verify_version(version_id, reporter(handle, version_id))
        .await
}

/// Источник — архив из `pick_archive` или, у большого мода, источник из `pick_overhaul`.
#[tauri::command]
async fn repair_mod_version<R: Runtime>(
    handle: AppHandle<R>,
    app: State<'_, App>,
    version_id: Uuid,
    source_id: Uuid,
    managed: bool,
) -> Result<()> {
    let core = app.core().await?;
    if managed {
        return core.repair_overhaul(version_id, source_id).await;
    }
    core.repair_version(version_id, source_id, stages(reporter(handle, source_id)))
        .await
}

#[tauri::command]
async fn plan_version_removal<R: Runtime>(
    handle: AppHandle<R>,
    app: State<'_, App>,
    version_id: Uuid,
) -> Result<RemovalView> {
    let core = app.core().await?;
    core.plan_removal(version_id, reporter(handle, version_id))
        .await
}

#[tauri::command]
async fn remove_mod_version<R: Runtime>(
    handle: AppHandle<R>,
    app: State<'_, App>,
    plan_id: Uuid,
) -> Result<Option<IssueView>> {
    let core = app.core().await?;
    core.remove_version(plan_id, reporter(handle, plan_id))
        .await
}

#[tauri::command]
async fn plan_snapshot_removal(
    app: State<'_, App>,
    profile_id: Uuid,
    snapshot_id: Uuid,
) -> Result<SnapshotRemovalView> {
    app.core()
        .await?
        .plan_snapshot_removal(profile_id, snapshot_id)
        .await
}

#[tauri::command]
async fn remove_snapshot(app: State<'_, App>, plan_id: Uuid) -> Result<SnapshotRemovedView> {
    app.core().await?.remove_snapshot(plan_id).await
}

#[tauri::command]
async fn list_leftovers(app: State<'_, App>) -> Result<Vec<LeftoverView>> {
    app.core().await?.leftovers().await
}

#[tauri::command]
async fn remove_leftover(app: State<'_, App>, id: Uuid) -> Result<()> {
    app.core().await?.remove_leftover(id).await
}

#[tauri::command]
async fn preview_report<R: Runtime>(
    handle: AppHandle<R>,
    app: State<'_, App>,
    profile_id: Uuid,
) -> Result<ReportView> {
    let core = app.core().await?;
    core.preview_report(profile_id, reporter(handle, profile_id))
        .await
}

/// `false` — пользователь передумал.
#[tauri::command]
async fn save_report<R: Runtime>(
    window: WebviewWindow<R>,
    app: State<'_, App>,
    id: Uuid,
) -> Result<bool> {
    let core = app.core().await?;
    let path = ask(&window, |dialog, done| {
        dialog
            .set_file_name("runekeeper-report.json")
            .add_filter("JSON", &["json"])
            .save_file(done);
    })
    .await?;
    match path {
        Some(path) => core.save_report(id, path).await.map(|()| true),
        None => Ok(false),
    }
}

/// Обычный мод: архив или распакованная папка. Путь остаётся в ядре.
#[tauri::command]
async fn pick_archive<R: Runtime>(
    window: WebviewWindow<R>,
    app: State<'_, App>,
    folder: bool,
) -> Result<Option<Uuid>> {
    let core = app.core().await?;
    let path = ask_source(&window, folder).await?;
    Ok(path.map(|path| core.add_archive(path)))
}

#[tauri::command]
async fn inspect_archive<R: Runtime>(
    handle: AppHandle<R>,
    app: State<'_, App>,
    id: Uuid,
) -> Result<ArchiveView> {
    let core = app.core().await?;
    core.inspect_archive(id, stages(reporter(handle, id))).await
}

#[tauri::command]
async fn preview_install(
    app: State<'_, App>,
    id: Uuid,
    layout: LayoutChoice,
    mod_id: Option<Uuid>,
    profile_id: Option<Uuid>,
) -> Result<PlanView> {
    let core = app.core().await?;
    core.preview_install(id, &layout, mod_id, profile_id).await
}

#[tauri::command]
async fn install_mod<R: Runtime>(
    handle: AppHandle<R>,
    app: State<'_, App>,
    id: Uuid,
    request: InstallRequest,
) -> Result<ImportedView> {
    let core = app.core().await?;
    core.install_mod(id, request, stages(reporter(handle, id)))
        .await
}

#[tauri::command]
async fn preview_mods(
    app: State<'_, App>,
    id: Uuid,
    mods: Vec<SplitMod>,
    profile_id: Option<Uuid>,
) -> Result<Vec<IssueView>> {
    app.core().await?.preview_mods(id, &mods, profile_id).await
}

#[tauri::command]
async fn install_mods<R: Runtime>(
    handle: AppHandle<R>,
    app: State<'_, App>,
    id: Uuid,
    request: InstallModsRequest,
) -> Result<ImportedModsView> {
    let core = app.core().await?;
    core.install_mods(id, request, stages(reporter(handle, id)))
        .await
}

#[tauri::command]
async fn cancel_task(app: State<'_, App>, id: Uuid) -> Result<()> {
    app.core().await?.cancel_task(id)
}

#[tauri::command]
async fn discard_archive(app: State<'_, App>, id: Uuid) -> Result<()> {
    app.core().await?.discard_archive(id);
    Ok(())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SettingsPatch {
    backup_limit: Option<usize>,
}

#[tauri::command]
async fn update_settings(app: State<'_, App>, patch: SettingsPatch) -> Result<()> {
    let core = app.core().await?;
    patch
        .backup_limit
        .map_or(Ok(()), |n| core.set_backup_limit(n))
}

#[tauri::command]
async fn get_engine(app: State<'_, App>) -> Result<EngineView> {
    app.core().await?.engine().await
}

#[tauri::command]
async fn install_engine<R: Runtime>(handle: AppHandle<R>, app: State<'_, App>) -> Result<()> {
    let core = app.core().await?;
    let report = reporter(handle, core.engine_task);
    core.install_engine(report).await
}

#[tauri::command]
async fn preflight<R: Runtime>(
    handle: AppHandle<R>,
    app: State<'_, App>,
    request: LaunchRequest,
) -> Result<PreflightView> {
    let core = app.core().await?;
    let report = reporter(handle, request.profile_id);
    core.preflight(&request, report).await
}

#[tauri::command]
async fn start_session<R: Runtime>(
    handle: AppHandle<R>,
    app: State<'_, App>,
    request: LaunchRequest,
) -> Result<SessionView> {
    let core = app.core().await?;
    core.start_session(&request, emitter(handle)).await
}

#[tauri::command]
async fn list_sessions(app: State<'_, App>) -> Result<Vec<SessionView>> {
    app.core().await?.sessions().await
}

#[tauri::command]
async fn recover_session<R: Runtime>(
    handle: AppHandle<R>,
    app: State<'_, App>,
) -> Result<RecoveryView> {
    app.core().await?.recover_sessions(emitter(handle)).await
}

#[tauri::command]
async fn close_session(app: State<'_, App>, id: Uuid) -> Result<()> {
    app.core().await?.close_session(id).await
}

#[tauri::command]
async fn keep_session(app: State<'_, App>, id: Uuid) -> Result<()> {
    app.core().await?.keep_session(id).await
}

#[tauri::command]
async fn dismiss_session<R: Runtime>(
    handle: AppHandle<R>,
    app: State<'_, App>,
    id: Uuid,
) -> Result<()> {
    app.core().await?.dismiss_session(id, emitter(handle)).await
}

/// `digest` — из показанного отчёта о папке игры.
#[tauri::command]
async fn leave_session_files<R: Runtime>(
    handle: AppHandle<R>,
    app: State<'_, App>,
    id: Uuid,
    digest: String,
) -> Result<()> {
    let core = app.core().await?;
    core.leave_session_files(id, &digest, emitter(handle)).await
}

#[tauri::command]
async fn reset_proxy_settings(app: State<'_, App>, profile_id: Uuid) -> Result<()> {
    app.core().await?.reset_proxy_settings(profile_id).await
}

#[tauri::command]
async fn get_session_log(
    app: State<'_, App>,
    profile_id: Uuid,
    summary_only: Option<bool>,
) -> Result<Option<LogView>> {
    let mut view = app.core().await?.session_log(profile_id).await?;
    if summary_only == Some(true)
        && let Some(log) = &mut view
    {
        log.lines.clear();
    }
    Ok(view)
}

#[tauri::command]
async fn list_accounts(app: State<'_, App>, profile_id: Uuid) -> Result<AccountsView> {
    app.core().await?.accounts(profile_id).await
}

#[tauri::command]
async fn list_backups(app: State<'_, App>) -> Result<Vec<BackupView>> {
    app.core().await?.backups().await
}

#[tauri::command]
async fn create_backup(app: State<'_, App>, profile_id: Uuid, account_id: String) -> Result<Uuid> {
    let core = app.core().await?;
    core.create_backup(profile_id, &account_id).await
}

#[tauri::command]
async fn verify_backup(app: State<'_, App>, id: Uuid) -> Result<()> {
    app.core().await?.verify_backup(id).await
}

#[tauri::command]
async fn pin_backup(
    app: State<'_, App>,
    id: Uuid,
    pinned: bool,
    label: Option<String>,
) -> Result<()> {
    let core = app.core().await?;
    core.pin_backup(id, pinned, label.as_deref()).await
}

#[tauri::command]
async fn restore_backup(app: State<'_, App>, id: Uuid, profile_id: Uuid) -> Result<Vec<IssueView>> {
    app.core().await?.restore_backup(id, profile_id).await
}

#[tauri::command]
async fn plan_retention(app: State<'_, App>) -> Result<RetentionView> {
    app.core().await?.retention().await
}

#[tauri::command]
async fn remove_backups(app: State<'_, App>, ids: Vec<Uuid>) -> Result<usize> {
    app.core().await?.remove_backups(&ids).await
}

/// Большой мод: архив или распакованная папка. Путь остаётся в ядре.
#[tauri::command]
async fn pick_overhaul<R: Runtime>(
    window: WebviewWindow<R>,
    app: State<'_, App>,
    folder: bool,
) -> Result<Option<Uuid>> {
    let core = app.core().await?;
    let path = ask_source(&window, folder).await?;
    Ok(path.map(|path| core.add_overhaul(path)))
}

#[tauri::command]
async fn inspect_overhaul<R: Runtime>(
    handle: AppHandle<R>,
    app: State<'_, App>,
    id: Uuid,
) -> Result<InventoryView> {
    let core = app.core().await?;
    core.inspect_overhaul(id, stages(reporter(handle, id)))
        .await
}

#[tauri::command]
async fn list_overhaul_folder(app: State<'_, App>, id: Uuid, folder: String) -> Result<FolderView> {
    app.core().await?.overhaul_folder(id, &folder).await
}

#[tauri::command]
async fn review_overhaul(
    app: State<'_, App>,
    id: Uuid,
    choice: ReviewChoice,
) -> Result<ReviewView> {
    app.core().await?.review_overhaul(id, choice).await
}

#[tauri::command]
async fn plan_overhaul(
    app: State<'_, App>,
    id: Uuid,
    request: PlanRequest,
) -> Result<ManifestView> {
    app.core().await?.plan_overhaul(id, request).await
}

#[tauri::command]
async fn confirm_overhaul(
    app: State<'_, App>,
    id: Uuid,
    request: ConfirmRequest,
) -> Result<CreatedView> {
    app.core().await?.confirm_overhaul(id, request).await
}

#[tauri::command]
async fn discard_overhaul(app: State<'_, App>, id: Uuid) -> Result<()> {
    app.core().await?.discard_overhaul(id).await
}

#[tauri::command]
async fn create_overhaul_profile(app: State<'_, App>, input: FromInstalled) -> Result<Uuid> {
    app.core().await?.create_overhaul_profile(input).await
}

#[tauri::command]
async fn get_overhaul(app: State<'_, App>, profile_id: Uuid) -> Result<Option<ManifestView>> {
    app.core().await?.overhaul(profile_id).await
}

#[tauri::command]
async fn configure_overhaul(
    app: State<'_, App>,
    profile_id: Uuid,
    overrides: er_core::managed::Settings,
) -> Result<ConfiguredView> {
    let core = app.core().await?;
    core.configure_overhaul(profile_id, overrides).await
}

/// Чужой рецепт: выбор файла и предпросмотр. `None` — пользователь передумал.
#[tauri::command]
async fn pick_recipe<R: Runtime>(
    window: WebviewWindow<R>,
    app: State<'_, App>,
) -> Result<Option<RecipePreview>> {
    let core = app.core().await?;
    let path = ask(&window, |dialog, done| {
        dialog
            .add_filter("Рецепт (JSON)", &["json", "JSON"])
            .pick_file(done);
    })
    .await?;
    match path {
        Some(path) => core.preview_recipe(path).await.map(Some),
        None => Ok(None),
    }
}

#[tauri::command]
async fn save_recipe(app: State<'_, App>, id: Uuid) -> Result<RecipeView> {
    app.core().await?.save_recipe(id).await
}

#[tauri::command]
async fn compare_bases(
    app: State<'_, App>,
    profile_id: Uuid,
    version_id: Uuid,
) -> Result<Vec<IssueView>> {
    let core = app.core().await?;
    core.compare_bases(profile_id, version_id).await
}

#[tauri::command]
async fn classify_mod(app: State<'_, App>, mod_id: Uuid, kind: ContentKind) -> Result<()> {
    app.core().await?.classify_mod(mod_id, kind).await
}

#[tauri::command]
async fn set_addon_target(
    app: State<'_, App>,
    version_id: Uuid,
    target: Option<TargetInput>,
) -> Result<()> {
    app.core().await?.set_addon_target(version_id, target).await
}

#[tauri::command]
async fn resolve_dependencies(app: State<'_, App>, profile_id: Uuid) -> Result<DependencyPlanView> {
    app.core().await?.resolve_dependencies(profile_id).await
}

#[tauri::command]
async fn disable_impact(
    app: State<'_, App>,
    profile_id: Uuid,
    mod_id: Uuid,
) -> Result<Vec<IssueView>> {
    app.core().await?.disable_impact(profile_id, mod_id).await
}

#[tauri::command]
async fn add_dependency(
    app: State<'_, App>,
    version_id: Uuid,
    item: DependencyInput,
) -> Result<()> {
    app.core().await?.add_dependency(version_id, item).await
}

#[tauri::command]
async fn remove_dependency(
    app: State<'_, App>,
    version_id: Uuid,
    item: DependencyInput,
) -> Result<()> {
    app.core().await?.remove_dependency(version_id, item).await
}

#[tauri::command]
async fn list_safe_modes(app: State<'_, App>) -> Result<Vec<SafeModeView>> {
    app.core().await?.safe_modes().await
}

#[tauri::command]
async fn start_safe_mode(app: State<'_, App>, profile_id: Uuid) -> Result<SafeModeView> {
    app.core().await?.start_safe_mode(profile_id).await
}

#[tauri::command]
async fn rate_safe_mode(app: State<'_, App>, id: Uuid, verdict: Verdict) -> Result<SafeModeView> {
    app.core().await?.rate_safe_mode(id, verdict).await
}

#[tauri::command]
async fn set_safe_mode_group(
    app: State<'_, App>,
    id: Uuid,
    mod_ids: Vec<Uuid>,
) -> Result<SafeModeView> {
    app.core().await?.set_safe_mode_group(id, &mod_ids).await
}

/// И завершение, и отмена. `leave_save` — человек решил оставить недоступный тестовый сейв.
#[tauri::command]
async fn finish_safe_mode(app: State<'_, App>, id: Uuid, leave_save: bool) -> Result<()> {
    app.core().await?.finish_safe_mode(id, leave_save).await
}

#[tauri::command]
async fn list_own_proxies(app: State<'_, App>) -> Result<Vec<OwnProxyView>> {
    app.core().await?.own_proxies().await
}

/// `None` — пользователь передумал.
#[tauri::command]
async fn pick_own_proxy<R: Runtime>(
    window: WebviewWindow<R>,
    app: State<'_, App>,
    kind: PickKind,
) -> Result<Option<PickedView>> {
    let core = app.core().await?;
    let path = ask(&window, |dialog, done| match kind {
        PickKind::Dll => dialog
            .add_filter("DLL", &["dll", "DLL"])
            .add_filter("Все файлы", &["*"])
            .pick_file(done),
        PickKind::File => dialog.pick_file(done),
        PickKind::Folder => dialog.pick_folder(done),
    })
    .await?;
    match path {
        Some(path) => core.pick_own_proxy(kind, path).await.map(Some),
        None => Ok(None),
    }
}

#[tauri::command]
async fn save_own_proxy(app: State<'_, App>, input: OwnProxyInput) -> Result<Uuid> {
    app.core().await?.save_own_proxy(input).await
}

#[tauri::command]
async fn resolve_own_proxy(
    app: State<'_, App>,
    id: Uuid,
    digest: String,
    accept: bool,
) -> Result<()> {
    let core = app.core().await?;
    core.resolve_own_proxy(id, digest, accept).await
}

#[tauri::command]
async fn remove_own_proxy(app: State<'_, App>, id: Uuid) -> Result<()> {
    app.core().await?.remove_own_proxy(id).await
}

#[tauri::command]
async fn set_own_proxy(app: State<'_, App>, input: OwnProxySwitch) -> Result<()> {
    app.core().await?.set_own_proxy(input).await
}

#[tauri::command]
async fn get_agent_access(app: State<'_, App>) -> Result<AgentView> {
    app.core().await?.agent_access().await
}

#[tauri::command]
async fn set_agent_access(app: State<'_, App>, access: AgentAccess) -> Result<()> {
    app.core().await?.set_agent_access(access)
}

/// Окно спрашивает раз в секунду: сервер для ИИ работает в другом процессе.
#[tauri::command]
async fn agent_state(app: State<'_, App>) -> Result<AgentState> {
    app.core().await?.agent_state().await
}

#[tauri::command]
async fn answer_agent(app: State<'_, App>, id: Uuid, approved: bool) -> Result<()> {
    app.core().await?.db.answer_agent(id, approved).await
}

/// Состояния сессии для окна. О необходимости восстановления сообщает отдельное событие.
fn emitter<R: Runtime>(app: AppHandle<R>) -> Emit {
    Arc::new(move |session: SessionView| {
        if session.needs_recovery {
            let _ = app.emit(RECOVERY_REQUIRED, &session);
        }
        let _ = app.emit(SESSION_STATE, session);
    })
}

/// Архив или папка мода. RAR и тома показываем, чтобы объяснить отказ, а не прятать файл.
async fn ask_source<R: Runtime>(
    window: &WebviewWindow<R>,
    folder: bool,
) -> Result<Option<PathBuf>> {
    let archives = ["zip", "ZIP", "7z", "7Z", "rar", "RAR", "001"];
    ask(window, |dialog, done| {
        if folder {
            dialog.pick_folder(done);
        } else {
            dialog
                .add_filter("Архивы модов", &archives)
                .add_filter("Все файлы", &["*"])
                .pick_file(done);
        }
    })
    .await
}

type Picked = Box<dyn FnOnce(Option<FilePath>) + Send>;

/// Системный диалог поверх окна. Не блокирует ни окно, ни поток команд.
async fn ask<R: Runtime>(
    window: &WebviewWindow<R>,
    show: impl FnOnce(FileDialogBuilder<R>, Picked),
) -> Result<Option<PathBuf>> {
    let (send, receive) = oneshot::channel();
    let dialog = window.dialog().file().set_parent(window);
    show(
        dialog,
        Box::new(move |path| {
            let _ = send.send(path);
        }),
    );
    let failed = |detail: String| {
        Error::new(
            "FILE_DIALOG_FAILED",
            "Не удалось открыть окно выбора файла",
            detail,
            "Повторите. На Linux проверьте, что установлен GTK 3",
        )
    };
    let path = receive.await.map_err(|e| failed(e.to_string()))?;
    path.map(|path| path.into_path().map_err(|e| failed(e.to_string())))
        .transpose()
}

#[derive(Clone, Serialize)]
struct TaskProgress {
    id: Uuid,
    sequence: u64,
    stage: &'static str,
    done: u64,
    total: u64,
}

/// Отправляет ход задачи в окно не чаще десяти раз в секунду и в конце этапа.
fn reporter<R: Runtime>(
    app: AppHandle<R>,
    id: Uuid,
) -> impl FnMut(&'static str, u64, u64) + Send + 'static {
    let mut last: Option<Instant> = None;
    let mut sequence = 0;
    move |stage, done, total| {
        if done < total && last.is_some_and(|at| at.elapsed() < Duration::from_millis(100)) {
            return;
        }
        last = Some(Instant::now());
        sequence += 1;
        let progress = TaskProgress {
            id,
            sequence,
            stage,
            done,
            total,
        };
        let _ = app.emit(TASK_PROGRESS, progress);
    }
}

/// Этапы импорта теми же словами, что в er-providers.
fn stages(
    mut report: impl FnMut(&'static str, u64, u64) + Send + 'static,
) -> impl FnMut(Progress) + Send + 'static {
    move |Progress { stage, done, total }| {
        let stage = match stage {
            Stage::Hashing => "hashing",
            Stage::Extracting => "extracting",
        };
        report(stage, done, total);
    }
}
