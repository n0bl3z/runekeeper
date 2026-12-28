//! Проверки до старта и план, который видит пользователь (раздел 6.2, пп. 1–3).
use std::{
    fs,
    path::{Path, PathBuf},
    process::Stdio,
    time::{Duration, Instant},
};

use er_core::{
    Error, GameInstallation, InstallationStatus, Issue, Profile, ProfileMode, Result, Runtime,
    Severity, Sha256,
};
use er_platform::{APP_ID, Discovery, FLATPAK};
use er_storage::{Storage, Workspace, ensure_space};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::{
    Launcher, blocking,
    process::{ProcessChecker, ProcessSource, steam_is_running},
};
use crate::{
    ME3_VERSION, prepare_launch,
    saves::{
        FsSyncChecker, GameProcessChecker, GameProcessState, IsolationReport, SaveAccountCandidate,
        SaveLocation, SaveManager, profile_save_name,
    },
};

/// Запас сверх двух копий сейва: профиль ME3, журнал, БД.
const SPACE_RESERVE: u64 = 64 * 1024 * 1024;
/// Имена системных DLL, которые игра подхватит из своей папки и без ME3. Тот же список, что
/// у импорта (`PROXY_DLLS` в er-providers).
const PROXY_DLLS: &[&str] = &[
    "d3d11.dll",
    "d3d12.dll",
    "d3d9.dll",
    "dinput8.dll",
    "dsound.dll",
    "dxgi.dll",
    "version.dll",
    "winhttp.dll",
    "wininet.dll",
    "winmm.dll",
    "xinput1_3.dll",
    "xinput1_4.dll",
    "xinput9_1_0.dll",
];

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LaunchRequest {
    pub profile_id: Uuid,
    /// `account_ref` из `SaveManager::discover`. Выбор всегда явный.
    pub account_ref: Option<String>,
    /// Согласие на первое копирование `ER0000.sl2` в отдельный сейв профиля.
    #[serde(default)]
    pub confirm_first_copy: bool,
    /// Разместить и proxy-DLL модов по их рецептам. Свои DLL включаются в профиле.
    #[serde(default)]
    pub mod_proxies: bool,
    /// Хеш показанного плана размещения. Для проверки не нужен, без него запуска нет.
    #[serde(default)]
    pub proxy: Option<String>,
    /// «Всё равно запустить»: хеш показанного списка чужих DLL.
    #[serde(default)]
    pub foreign_dlls: Option<String>,
    /// Запомнить этот ответ для профиля. Без него прежний ответ забывается.
    #[serde(default)]
    pub remember_foreign_dlls: bool,
}

/// Что пользователь может сделать с замечанием.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    Retry,
    EditProfile,
    CreateSeparateProfile,
    RefreshInstallations,
    InstallEngine,
    ReinstallMod,
    SelectAccount,
    ConfirmFirstCopy,
    RestoreBackup,
    FreeSpace,
    CloseGame,
    RecoverSession,
    CleanGameFolder,
    ViewLog,
    InstallDependency,
    /// Настройки, раздел «Свои proxy DLL».
    OpenProxies,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Check {
    #[serde(flatten)]
    pub issue: Issue,
    pub actions: Vec<Action>,
}

impl From<Issue> for Check {
    fn from(issue: Issue) -> Self {
        use Action::*;
        let actions: &[Action] = match issue.error.code {
            "OVERHAUL_BASE_CONFLICT" => &[CreateSeparateProfile],
            "GAME_NOT_FOUND" | "GAME_NOT_USABLE" | "GAME_INCOMPLETE" | "GAME_UNREADABLE" => {
                &[RefreshInstallations, EditProfile]
            }
            "RUNTIME_MISSING"
            | "RUNTIME_UNSUPPORTED"
            | "STEAM_GAME_REQUIRED"
            | "LAUNCH_NOT_SUPPORTED"
            | "PREFIX_REQUIRED"
            | "PREFIX_NOT_FOUND"
            | "PREFIX_MISMATCH"
            | "MULTIPLE_PREFIXES" => &[EditProfile, RefreshInstallations],
            code if code.starts_with("ENGINE_") => &[InstallEngine, EditProfile],
            "MOD_FILES_MISSING" | "MOD_FILES_DAMAGED" => &[ReinstallMod, EditProfile],
            "LIBRARY_UNREADABLE" => &[Retry, EditProfile],
            "ACCOUNT_NOT_SELECTED" | "ACCOUNT_NOT_FOUND" => &[SelectAccount],
            "FIRST_COPY_CONFIRMATION" => &[ConfirmFirstCopy],
            "SAVE_ONLY_BAK" => &[RestoreBackup],
            "DISK_FULL" => &[FreeSpace, Retry],
            "GAME_RUNNING" | "GAME_STATE_UNKNOWN" | "SESSION_ACTIVE" => &[CloseGame, Retry],
            "SESSION_UNFINISHED" | "RECOVERY_REQUIRED" => &[RecoverSession],
            "WINE_GRAPHICS_UNVERIFIED" => &[EditProfile],
            "GAME_START_TIMEOUT" | "LAST_SESSION_FAILED" => &[ViewLog, CreateSeparateProfile],
            "MISSING_DEPENDENCY" => &[InstallDependency, EditProfile],
            "PROXY_COLLISION"
            | "REGULATION_VERSION_MISMATCH"
            | "SAVE_ISOLATION_UNVERIFIED"
            | "OVERHAUL_UPDATE_BLOCKED"
            | "OVERHAUL_CONFIG_DRIFT"
            | "OVERHAUL_RECIPE_MISSING"
            | "OVERHAUL_REQUIREMENT_UNKNOWN" => &[EditProfile],
            "EXTERNAL_CHANGE" => &[RefreshInstallations, EditProfile],
            "GAME_DIR_MODIFIED" | "GAME_UNKNOWN_DLL" | "PROXY_OCCUPIED" => {
                &[CleanGameFolder, Retry]
            }
            "PROXY_STORAGE_CHANGED" | "PROXY_SAME_NAME" => &[OpenProxies, Retry],
            "EXTERNAL_SYNC_CONFLICT" | "SAFE_MODE_CLOSING" => &[Retry],
            _ if issue.error.severity == Severity::Blocker => &[EditProfile, Retry],
            _ => &[],
        };
        Self {
            actions: actions.to_vec(),
            issue,
        }
    }
}

/// Полный план: что будет запущено и что изменится на диске. Содержит локальные пути.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionPlan {
    pub mode: ProfileMode,
    pub proxy: Option<super::proxy::ProxyPlan>,
    /// Чужие DLL в папке игры. Лаунчер их не трогает, но запуск с ними требует согласия.
    pub foreign_dlls: Option<ForeignDlls>,
    pub program: PathBuf,
    pub argv: Vec<String>,
    pub env_overrides: std::collections::BTreeMap<String, String>,
    pub cwd: PathBuf,
    /// Профиль ME3 и его текст. У Vanilla его нет.
    pub generated_profile: Option<(PathBuf, String)>,
    pub save_name: String,
    /// Перед стартом будет сделана копия сейва.
    pub backs_up_save: bool,
    /// `ER0000.sl2` будет скопирован в отдельный сейв профиля. Исходник не меняется.
    pub copies_vanilla_save: bool,
    /// Только safe mode: имя сейва основного профиля, с которого начнётся тестовый.
    pub copies_profile_save: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ForeignDlls {
    /// Имя и SHA-256.
    pub files: Vec<(String, Sha256)>,
    pub confirmation: Sha256,
    /// Человек уже согласился именно на эти файлы.
    pub remembered: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Preflight {
    pub checks: Vec<Check>,
    /// `None`, если среди `checks` есть `Blocker`.
    pub plan: Option<SessionPlan>,
}

impl Preflight {
    pub fn blocker(&self) -> Option<&Error> {
        self.checks
            .iter()
            .map(|c| &c.issue.error)
            .find(|e| e.severity == Severity::Blocker)
    }
}

/// Проверенные участники запуска.
pub(super) struct Target {
    pub profile: Profile,
    pub game: GameInstallation,
    pub account: Option<SaveAccountCandidate>,
}

impl Launcher {
    /// Все проверки сразу. Ничего не пишет и не запускает, кроме `me3 --version`.
    /// `discovery` должен быть свежим: `er_platform::refresh` перечитывает файлы игры.
    pub async fn preflight(
        &self,
        discovery: &Discovery,
        request: &LaunchRequest,
    ) -> Result<Preflight> {
        let profile = self.db.profile(request.profile_id).await?;
        let mut sessions = Vec::new();
        if super::session_is_locked(&self.workspace, profile.installation_id)? {
            sessions.push(super::session_active(profile.installation_id));
        } else if let Some(old) = self
            .db
            .unfinished_sessions()
            .await?
            .iter()
            .find(|s| s.installation_id == profile.installation_id)
        {
            sessions.push(super::session_unfinished(old));
        }
        let (mut result, _) = self.check(discovery, request).await?;
        if !sessions.is_empty() {
            result.plan = None;
            let sessions = sessions.into_iter().map(|e| Check::from(Issue::from(e)));
            result.checks.splice(0..0, sessions);
        }
        Ok(result)
    }

    /// Проверки без учёта сессий: ими занимается вызывающий.
    pub(super) async fn check(
        &self,
        discovery: &Discovery,
        request: &LaunchRequest,
    ) -> Result<(Preflight, Option<Target>)> {
        let profile = self.db.profile(request.profile_id).await?;
        let runtimes = self.db.runtimes().await?;
        let runtime = runtimes.iter().find(|r| r.id == profile.runtime_id);
        let found = discovery
            .installations
            .iter()
            .find(|f| f.installation.id == profile.installation_id);

        let mut issues = Issues::default();
        let mut main = None;
        if let Some(run) = self.db.safe_mode_by_copy(profile.id).await? {
            if run.closing {
                issues.push(er_storage::closing_error(run.id));
            }
            if let Some(id) = run.source_profile_id {
                main = Some(self.db.profile(id).await?);
            }
        }
        if let Some(base) = profile.overhaul {
            issues.extend(crate::input::overhaul_blockers(base));
        }
        let mut plan = None;
        let mut target = None;
        if let Some(found) = found {
            issues.extend(found.issues.iter().cloned());
        }
        match (found.map(|f| &f.installation), runtime) {
            (Some(game), Some(runtime)) => {
                check_support(
                    discovery,
                    game,
                    runtime,
                    self.processes.as_ref(),
                    &mut issues,
                );
                let foreign = check_game(game, profile.mode == ProfileMode::Vanilla, &mut issues);
                plan = match profile.mode {
                    ProfileMode::Vanilla => vanilla_plan(game, runtime, &mut issues),
                    ProfileMode::Modded => {
                        modded_plan(&self.db, &self.workspace, &profile, &mut issues).await?
                    }
                    ProfileMode::SeamlessCoop => {
                        issues.push(Error::new(
                            "COOP_LAUNCH_UNSUPPORTED",
                            "Запуск Seamless Co-op ещё не поддерживается",
                            "отдельный сейв .co2 не проверен",
                            "Выберите обычный профиль с модами",
                        ));
                        None
                    }
                };
                if !foreign.is_empty()
                    && let Some(plan) = &mut plan
                {
                    // Согласие основного профиля действует и для его диагностической копии.
                    let owner = main.as_ref().map_or(profile.id, |main| main.id);
                    let saved = self.db.accepted_dlls(owner).await?;
                    let game = game.clone();
                    match blocking(move || foreign_dlls(&game, foreign)).await {
                        Ok(mut found) => {
                            found.remembered = saved == Some(found.confirmation.to_string());
                            plan.foreign_dlls = Some(found);
                        }
                        Err(e) => issues.push(e),
                    }
                }
                let own = if profile.mode == ProfileMode::Modded && profile.overhaul.is_none() {
                    self.db.profile_proxies(profile.id).await?
                } else {
                    vec![]
                };
                if (request.mod_proxies || !own.is_empty())
                    && let Some(plan) = &mut plan
                {
                    let mods = request.mod_proxies;
                    if profile.mode != ProfileMode::Modded
                        || profile.overhaul.is_some()
                        || main.is_some()
                    {
                        issues.push(super::proxy::invalid("profile"));
                    } else {
                        match super::proxy::prepare(
                            &self.db,
                            &self.workspace,
                            &profile,
                            game,
                            own,
                            mods,
                            plan,
                        )
                        .await
                        {
                            Ok(()) => issues
                                .0
                                .retain(|i| !mods || i.error.code != "PROXY_NOT_LOADED"),
                            Err(e) => issues.push(e),
                        }
                    }
                }
                let account = if profile.overhaul.is_none() {
                    self.check_save(request, &profile, main.as_ref(), game, runtime, &mut issues)?
                } else {
                    None
                };
                if let (Some(plan), Some((_, report, main_save))) = (&mut plan, &account) {
                    plan.save_name.clone_from(&report.target_save_name);
                    plan.copies_vanilla_save =
                        !report.target_exists && report.mode != ProfileMode::Vanilla;
                    plan.copies_vanilla_save &= report.vanilla_exists && main_save.is_none();
                    plan.copies_profile_save.clone_from(main_save);
                    plan.backs_up_save = report.target_exists || plan.copies_vanilla_save;
                }
                target = Some(Target {
                    game: game.clone(),
                    account: account.map(|(account, ..)| account),
                    profile,
                });
            }
            (None, _) => issues.push(Error::new(
                "GAME_NOT_FOUND",
                "Файл игры не найден",
                profile.installation_id,
                "Подключите диск с игрой или выберите в профиле другую установку",
            )),
            (_, None) => issues.push(Error::new(
                "RUNTIME_MISSING",
                "Среда запуска профиля не найдена",
                profile.runtime_id,
                "Выберите в профиле другую среду",
            )),
        }
        let checks: Vec<Check> = issues.0.into_iter().map(Check::from).collect();
        let mut result = Preflight { checks, plan };
        if result.blocker().is_some() {
            result.plan = None;
        }
        let target = target.filter(|_| result.plan.is_some());
        Ok((result, target))
    }

    /// `main` — основной профиль, если `profile` — его диагностическая копия. Третье поле ответа —
    /// сейв основного профиля, с которого начнётся тестовый.
    fn check_save(
        &self,
        request: &LaunchRequest,
        profile: &Profile,
        main: Option<&Profile>,
        game: &GameInstallation,
        runtime: &Runtime,
        issues: &mut Issues,
    ) -> Result<Option<(SaveAccountCandidate, IsolationReport, Option<String>)>> {
        let checker = self.process_checker();
        check_process(&checker, game, issues)?;
        let manager = SaveManager::with_sync_checker(
            &self.workspace,
            &self.db,
            checker,
            FsSyncChecker::with_steam_dir(runtime.steam_dir.clone()),
        );
        let found =
            SaveLocation::from_runtime(runtime, None).and_then(|place| manager.discover(&place));
        let discovery = match found {
            Ok(report) => report,
            Err(e) => {
                issues.push(e);
                return Ok(None);
            }
        };
        let accounts = discovery.candidates;
        let discover_warnings = discovery.warnings;
        let Some(wanted) = &request.account_ref else {
            if accounts.is_empty() {
                let mut blocked_discover = false;
                for mut warn in discover_warnings {
                    match warn.code {
                        "SAVE_DIR_UNREADABLE" => {
                            warn.severity = Severity::Blocker;
                            issues.push(warn);
                            blocked_discover = true;
                        }
                        "SAVE_SYMLINK_SKIPPED" => {
                            issues.push(Error::new(
                                "SAVE_SYMLINK_UNSUPPORTED",
                                "Папка сохранений является символической ссылкой",
                                warn.detail,
                                "Используйте обычную папку сохранений без символических ссылок",
                            ));
                            blocked_discover = true;
                        }
                        _ => {}
                    }
                }
                if !blocked_discover {
                    issues.push(warning(
                        "SAVE_NOT_CREATED",
                        "Сохранений ещё нет, копия перед запуском не нужна",
                        "",
                        "Игра создаст новое сохранение",
                    ));
                }
            } else {
                for warn in discover_warnings {
                    if warn.code != "SAVE_ROOT_NOT_FOUND" {
                        issues.push(warn);
                    }
                }
                issues.push(Error::new(
                    "ACCOUNT_NOT_SELECTED",
                    "Не выбран аккаунт с сохранениями",
                    format!("найдено: {}", accounts.len()),
                    "Выберите аккаунт, которым вы играете",
                ));
            }
            return Ok(None);
        };
        for warn in discover_warnings {
            if warn.code != "SAVE_ROOT_NOT_FOUND" {
                issues.push(warn);
            }
        }
        let Some(account) = accounts
            .into_iter()
            .find(|a| a.account_ref.as_str() == wanted)
        else {
            issues.push(Error::new(
                "ACCOUNT_NOT_FOUND",
                "Папка выбранного аккаунта не найдена",
                wanted,
                "Обновите список аккаунтов и выберите заново",
            ));
            return Ok(None);
        };
        let report = match manager.profile_isolation(profile, &account) {
            Ok(report) => report,
            Err(e) => {
                issues.push(e);
                return Ok(None);
            }
        };
        let mut main_save = None;
        if let Some(name) = main
            .filter(|main| !report.target_exists && main.mode == profile.mode)
            .and_then(|main| profile_save_name(main).ok())
        {
            let main_path = account.save_dir().join(&name);
            if let Ok(meta) = fs::symlink_metadata(&main_path) {
                if meta.file_type().is_symlink() {
                    issues.push(Error::new(
                        "SAVE_SYMLINK_UNSUPPORTED",
                        "Файл сохранения является символической ссылкой",
                        account.redact_path(&main_path),
                        "Удалите символическую ссылку и используйте обычный файл сохранения",
                    ));
                } else if meta.is_file() {
                    main_save = Some(name);
                }
            }
        }
        for mut warning in report.warnings.iter().cloned() {
            if warning.code == "FIRST_COPY_FROM_VANILLA" && main_save.is_some() {
                continue;
            }
            // С незаконченной синхронизацией копию перед запуском сделать нельзя.
            if warning.code == "EXTERNAL_SYNC_CONFLICT" {
                warning.severity = Severity::Blocker;
            }
            issues.push(warning);
        }
        if !report.target_exists && report.target_bak_exists {
            issues.push(Error::new(
                "SAVE_ONLY_BAK",
                "Основного файла сохранения нет, остался только .bak",
                format!("{}: {}", account.account_ref, report.companion_bak_name),
                "Сделайте резервную копию и восстановите сейв из неё",
            ));
        } else if let Some(name) = &main_save
            && !request.confirm_first_copy
        {
            issues.push(Error::new(
                "FIRST_COPY_CONFIRMATION",
                "Для проверки будет создана копия сохранения основного профиля",
                format!("{name} -> {}", report.target_save_name),
                "Подтвердите копирование. Сохранение основного профиля не изменится",
            ));
        } else if !report.target_exists
            && report.vanilla_exists
            && profile.mode != ProfileMode::Vanilla
            && !request.confirm_first_copy
        {
            issues.push(Error::new(
                "FIRST_COPY_CONFIRMATION",
                "Для профиля будет создана копия обычного сохранения",
                format!("ER0000.sl2 -> {}", report.target_save_name),
                "Подтвердите копирование. Обычное сохранение не изменится",
            ));
        }
        let size: u64 = account
            .files
            .iter()
            .map(|f| f.size + f.bak_size.unwrap_or(0))
            .sum();
        for dir in [
            self.workspace.locations().data.as_path(),
            account.save_dir(),
        ] {
            if let Err(mut e) = ensure_space(dir, size.saturating_mul(2) + SPACE_RESERVE) {
                e.detail = account.redact_text(&e.detail);
                issues.push(e);
            }
        }
        Ok(Some((account, report, main_save)))
    }
}

/// Замечания без повторов: одну причину видят и поиск игры, и сборка плана.
#[derive(Default)]
struct Issues(Vec<Issue>);

impl Issues {
    fn push(&mut self, issue: impl Into<Issue>) {
        let issue = issue.into();
        let same = |old: &Issue| {
            old.error.code == issue.error.code
                && old.mod_ids == issue.mod_ids
                && old.error.severity == issue.error.severity
        };
        if !self.0.iter().any(same) {
            self.0.push(issue);
        }
    }

    fn extend(&mut self, issues: impl IntoIterator<Item = impl Into<Issue>>) {
        issues.into_iter().for_each(|issue| self.push(issue));
    }
}

/// Запускаем только документированный ME3 сценарий. Остальное — честный отказ (раздел 1, п. 5).
fn check_support(
    discovery: &Discovery,
    game: &GameInstallation,
    runtime: &Runtime,
    processes: &dyn ProcessSource,
    issues: &mut Issues,
) {
    let assessment = discovery.assess(game, runtime);
    let status = assessment.status;
    for mut reason in assessment.reasons {
        // ME3 берёт первый найденный prefix, и копия могла бы относиться не к тому сейву (ADR 0001).
        if reason.code == "MULTIPLE_PREFIXES" {
            reason.severity = Severity::Blocker;
        }
        issues.push(reason);
    }
    if runtime.kind == er_core::RuntimeKind::WineCustom && runtime.steam_dir.is_none() {
        issues.push(warning(
            "WINE_GRAPHICS_UNVERIFIED",
            "Для отдельного Wine не подтверждены DXVK и VKD3D-Proton",
            "Direct3D 12",
            "Обычный Wine может не запустить игру. Выберите Proton в настройках профиля или проверьте графические библиотеки в этом префиксе",
        ));
    }
    if runtime.kind != er_core::RuntimeKind::SteamProton {
        return;
    }
    if status == InstallationStatus::Experimental {
        issues.push(Error::new(
            "LAUNCH_NOT_SUPPORTED",
            "Запуск этой установки ещё не проверен и отключён",
            runtime.kind.as_str(),
            "Используйте игру, установленную в обычном Steam",
        ));
    }
    if let Some(prefix) = &runtime.prefix_path
        && status == InstallationStatus::Supported
        && !discovery.prefixes.iter().any(|p| {
            p.path == *prefix && p.compat_id == Some(APP_ID) && p.steam_dir == runtime.steam_dir
        })
    {
        issues.push(Error::new(
            "PREFIX_MISMATCH",
            "Выбран не тот prefix, с которым Steam запускает игру",
            prefix.display(),
            "Выберите в профиле prefix 1245620 этого же Steam",
        ));
    }
    if !steam_is_running(processes) {
        issues.push(warning(
            "STEAM_NOT_RUNNING",
            "Steam не запущен",
            "",
            "Запустите Steam и войдите в аккаунт",
        ));
    }
}

fn check_process(
    checker: &ProcessChecker,
    game: &GameInstallation,
    issues: &mut Issues,
) -> Result<()> {
    match checker.check_game_process(game)? {
        GameProcessState::NotRunning => {}
        GameProcessState::Running => issues.push(Error::new(
            "GAME_RUNNING",
            "Игра уже запущена",
            game.id,
            "Закройте Elden Ring и повторите",
        )),
        GameProcessState::Unknown => issues.push(Error::new(
            "GAME_STATE_UNKNOWN",
            "Не удалось подтвердить, что игра закрыта",
            game.id,
            "Закройте все копии Elden Ring и повторите",
        )),
    }
    Ok(())
}

pub(super) fn update_checks(
    checker: &ProcessChecker,
    game: &GameInstallation,
) -> Result<Vec<Issue>> {
    let mut issues = Issues::default();
    check_game(game, false, &mut issues);
    check_process(checker, game, &mut issues)?;
    Ok(issues.0)
}

/// Возвращает имена чужих DLL, которые игра загрузит из своей папки.
fn check_game(game: &GameInstallation, vanilla: bool, issues: &mut Issues) -> Vec<String> {
    if !game.exe_path.is_file() {
        issues.push(Error::new(
            "GAME_NOT_FOUND",
            "Файл игры не найден",
            game.exe_path.display(),
            "Подключите диск с игрой или выберите в профиле другую установку",
        ));
    }
    let entries =
        fs::read_dir(&game.game_root).and_then(|it| it.collect::<std::io::Result<Vec<_>>>());
    let Ok(entries) = entries else {
        if game.exe_path.is_file() {
            issues.push(Error::new(
                "GAME_UNREADABLE",
                "Не удалось проверить папку игры",
                game.id,
                "Проверьте права чтения",
            ));
        }
        return vec![];
    };
    let mut foreign = Vec::new();
    let mut unknown = Vec::new();
    for entry in entries {
        let name = entry.file_name().to_string_lossy().into_owned();
        let key = name.to_ascii_lowercase();
        if PROXY_DLLS.contains(&key.as_str()) {
            foreign.push(name);
        } else if key.ends_with(".dll")
            && !matches!(key.as_str(), "oo2core_6_win64.dll" | "steam_api64.dll")
        {
            unknown.push(name);
        }
    }
    if !unknown.is_empty() {
        unknown.sort();
        let mut issue = warning(
            "GAME_UNKNOWN_DLL",
            "В папке игры обнаружены неизвестные DLL",
            &unknown.join(", "),
            "Проверьте происхождение файлов. Runekeeper не будет их менять. Vanilla недоступна",
        );
        if vanilla {
            issue.severity = Severity::Blocker;
        }
        issues.push(issue);
    }
    if !foreign.is_empty() {
        foreign.sort();
        let names = foreign.join(", ");
        issues.push(if vanilla {
            Error::new(
                "GAME_DIR_MODIFIED",
                "В папке игры лежат посторонние DLL. Vanilla закрыта",
                names,
                "Уберите эти файлы из папки игры. Лаунчер их не ставил и сам не удаляет",
            )
        } else {
            warning(
                "GAME_DIR_MODIFIED",
                "В папке игры лежат посторонние DLL. Они могут загружаться вместе с ME3 даже при пустом профиле",
                &names,
                "Сравните запуск с чистой копией игры без этих загрузчиков. Runekeeper их не изменяет",
            )
        });
    }
    foreign
}

/// Хеши: согласие относится к содержимому, а не к именам.
fn foreign_dlls(game: &GameInstallation, names: Vec<String>) -> Result<ForeignDlls> {
    let mut files = Vec::new();
    for name in names {
        let path = game.game_root.join(&name);
        let read = || {
            if !path.metadata()?.is_file() {
                return Err(std::io::ErrorKind::InvalidInput.into());
            }
            Sha256::read(fs::File::open(&path)?)
        };
        let hash = read().map_err(|e| {
            Error::new(
                "GAME_UNREADABLE",
                "Не удалось проверить DLL в папке игры",
                format!("{name}: {e}"),
                "Проверьте права чтения и что это обычный файл",
            )
        })?;
        files.push((name, hash));
    }
    let seen: String = files.iter().map(|(n, h)| format!("{h} {n}\n")).collect();
    Ok(ForeignDlls {
        confirmation: Sha256::of(format!("{}\n{seen}", game.id).as_bytes()),
        files,
        remembered: false,
    })
}

/// Прямо перед стартом: чужие DLL те же, на которые согласились. Только что размещённые — наши.
pub(super) fn recheck_dlls(game: &GameInstallation, plan: &SessionPlan) -> Result<()> {
    let mut issues = Issues::default();
    let mut names = check_game(game, false, &mut issues);
    if let Some(e) = issues
        .0
        .into_iter()
        .map(|i| i.error)
        .find(|e| e.severity == Severity::Blocker)
    {
        return Err(e);
    }
    if let Some(proxy) = &plan.proxy {
        names.retain(|name| {
            !proxy
                .files
                .iter()
                .any(|f| f.name.eq_ignore_ascii_case(name))
        });
    }
    let agreed = plan.foreign_dlls.as_ref().map_or(&[][..], |f| &f.files);
    if foreign_dlls(game, names)?.files != agreed {
        return Err(Error::new(
            "FOREIGN_DLL_CONFIRMATION",
            "Посторонние DLL в папке игры изменились во время подготовки",
            game.id,
            "Сверьте список файлов и подтвердите запуск ещё раз",
        ));
    }
    Ok(())
}

/// Vanilla запускает сам Steam, со своими проверками и античитом. ME3 не участвует.
fn vanilla_plan(
    game: &GameInstallation,
    runtime: &Runtime,
    issues: &mut Issues,
) -> Option<SessionPlan> {
    let Some(steam_dir) = runtime
        .steam_dir
        .as_ref()
        .filter(|_| runtime.kind == er_core::RuntimeKind::SteamProton)
    else {
        issues.push(Error::new(
            "VANILLA_LAUNCH_UNAVAILABLE",
            "Vanilla требует штатного запуска Steam",
            runtime.kind.as_str(),
            "Для ME3 выберите профиль с отдельным сохранением",
        ));
        return None;
    };
    let program = steam_dir.join("steam.sh");
    if runtime.capabilities.contains(FLATPAK) || !program.is_file() {
        issues.push(Error::new(
            "RUNTIME_UNSUPPORTED",
            "Не найден обычный клиент Steam для запуска Vanilla",
            program.display(),
            "Запустите игру из библиотеки Steam",
        ));
        return None;
    }
    // Steam запустит свою копию, а не любую другую папку.
    if game.steam_app_id != Some(APP_ID) || game.steam_library.is_none() {
        issues.push(Error::new(
            "STEAM_GAME_REQUIRED",
            "Vanilla запускается только для игры, установленной в Steam",
            game.exe_path.display(),
            "Выберите в профиле установку из библиотеки Steam",
        ));
        return None;
    }
    Some(SessionPlan {
        mode: ProfileMode::Vanilla,
        program,
        argv: vec!["-applaunch".into(), APP_ID.to_string()],
        cwd: steam_dir.clone(),
        env_overrides: Default::default(),
        generated_profile: None,
        save_name: String::new(),
        backs_up_save: false,
        copies_vanilla_save: false,
        copies_profile_save: None,
        proxy: None,
        foreign_dlls: None,
    })
}

async fn modded_plan(
    db: &Storage,
    workspace: &Workspace,
    profile: &Profile,
    issues: &mut Issues,
) -> Result<Option<SessionPlan>> {
    let ready = prepare_launch(db, workspace, profile).await?;
    issues.extend(ready.issues);
    for (mod_id, version_id) in profile.active_versions() {
        let dir = workspace.mod_version_dir(mod_id, version_id);
        let files = db.mod_files(version_id).await?;
        match blocking(move || er_storage::verify_files(&dir, &files)).await {
            Ok(report) => {
                if let Some(issue) = report.issue(mod_id) {
                    issues.push(issue);
                }
            }
            Err(error) => issues.push(Issue {
                error,
                mod_ids: vec![mod_id],
                files: vec![],
            }),
        }
    }
    let Some(input) = ready.input else {
        return Ok(None);
    };
    let plan = match input.plan() {
        Ok(plan) => plan,
        Err(e) => {
            issues.push(e);
            return Ok(None);
        }
    };
    let program = PathBuf::from(&plan.program);
    let wine = plan.runtime == er_core::RuntimeKind::WineCustom;
    let probe = if wine {
        PathBuf::from(&plan.argv[usize::from(plan.argv[0] == "run")])
    } else {
        program.clone()
    };
    if let Err(e) = blocking(move || {
        if wine {
            check_windows_engine(&probe)
        } else {
            check_engine(&probe)
        }
    })
    .await
    {
        issues.push(e);
    }
    Ok(Some(SessionPlan {
        mode: profile.mode,
        program,
        argv: plan.argv,
        env_overrides: plan.env_overrides,
        cwd: plan.cwd.into(),
        generated_profile: Some((plan.profile_path.into(), plan.profile_toml)),
        save_name: plan.savefile,
        backs_up_save: false,
        copies_vanilla_save: false,
        copies_profile_save: None,
        proxy: None,
        foreign_dlls: None,
    }))
}

/// ADR 0005. Не запускаем выбранный Wine во время фоновой диагностики.
fn check_windows_engine(program: &Path) -> Result<()> {
    for (name, expected) in [
        (
            "me3.exe",
            "47c9bbe830516748ac36218b58be0ea57821cb6c0a5c2740b3b72164fbdb3c71",
        ),
        (
            "me3-launcher.exe",
            "b939b57a57b4c61a46341b89e05f84c809784374420f17f953942b80ff4be1bb",
        ),
        (
            "me3_mod_host.dll",
            "c54b9401ead5fced52981ed7c0a7001d7934a99a4c45e1b84cc9b2cfa98d9041",
        ),
    ] {
        let path = program.with_file_name(name);
        if !path.symlink_metadata().is_ok_and(|m| m.is_file())
            || !fs::File::open(path)
                .and_then(er_core::Sha256::read)
                .is_ok_and(|hash| hash.to_string() == expected)
        {
            return Err(Error::new(
                "ENGINE_DAMAGED",
                "Не подтверждён SHA-256 Windows ME3",
                name,
                "Переустановите ME3 0.14.0",
            ));
        }
    }
    Ok(())
}

/// Состав дистрибутива из ADR 0001 и фактическая версия программы, а не запись в БД.
fn check_engine(program: &Path) -> Result<()> {
    let damaged = |detail: String| {
        Error::new(
            "ENGINE_DAMAGED",
            "Файлы ME3 повреждены или не запускаются",
            detail,
            "Установите закреплённую версию ME3 заново",
        )
    };
    let bin = program.parent().unwrap_or(program);
    for name in [
        "me3",
        "win64/me3.exe",
        "win64/me3-launcher.exe",
        "win64/me3_mod_host.dll",
    ] {
        if !bin.join(name).is_file() {
            return Err(damaged(format!("нет файла {name}")));
        }
    }
    let mut child = er_platform::host_command(program)
        .arg("--version")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| damaged(e.to_string()))?;
    let deadline = Instant::now() + Duration::from_secs(10);
    while matches!(child.try_wait(), Ok(None)) {
        if Instant::now() > deadline {
            let _ = child.kill();
            let _ = child.wait();
            return Err(damaged("me3 --version не ответил за 10 с".into()));
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let output = child
        .wait_with_output()
        .map_err(|e| damaged(e.to_string()))?;
    let text = String::from_utf8_lossy(&output.stdout);
    if !output.status.success() || text.trim() != format!("me3 {ME3_VERSION}") {
        return Err(Error::new(
            "ENGINE_VERSION_MISMATCH",
            "Программа ME3 сообщает другую версию",
            text.trim().chars().take(100).collect::<String>(),
            "Установите ME3 0.14.0 заново",
        ));
    }
    Ok(())
}

fn warning(code: &'static str, message: &'static str, detail: &str, fix: &'static str) -> Error {
    Error {
        severity: Severity::Warning,
        ..Error::new(code, message, detail, fix)
    }
}
