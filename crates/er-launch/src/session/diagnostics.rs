//! Mod Doctor. Локальные детали отделены от предназначенного для экспорта списка.
use super::{Action, Check, LaunchRequest, Launcher, Status};
use er_core::{Error, Issue, ProfileMode, Result, Severity};
use er_platform::Discovery;
use serde::Serialize;

pub struct DiagnosticService<'a> {
    launcher: &'a Launcher,
}

#[derive(Debug)]
pub struct DiagnosticReport {
    checks: Vec<Check>,
}

#[derive(Serialize)]
struct PublicCheck<'a> {
    code: &'static str,
    severity: Severity,
    message: &'static str,
    fix: &'static str,
    actions: &'a [Action],
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ExportedReport<'a> {
    schema_version: u32,
    os: &'static str,
    arch: &'static str,
    checks: Vec<PublicCheck<'a>>,
}

impl DiagnosticReport {
    /// Только для локального просмотра. В detail и files могут быть пути и имена.
    pub fn checks(&self) -> &[Check] {
        &self.checks
    }

    /// Разрешены только статические строки ядра и перечисления. Никаких данных
    /// из профиля, процесса, журналов, аккаунта, файлов и манифестов.
    pub fn export(&self) -> Result<String> {
        let checks = self
            .checks
            .iter()
            .map(|check| {
                let error = &check.issue.error;
                PublicCheck {
                    code: error.code,
                    severity: error.severity,
                    message: error.message,
                    fix: error.fix,
                    actions: &check.actions,
                }
            })
            .collect();
        let report = ExportedReport {
            schema_version: 1,
            os: std::env::consts::OS,
            arch: std::env::consts::ARCH,
            checks,
        };
        serde_json::to_string_pretty(&report).map_err(|e| {
            Error::new(
                "REPORT_FAILED",
                "Не удалось создать отчёт",
                e,
                "Повторите проверку",
            )
        })
    }
}

impl<'a> DiagnosticService<'a> {
    pub fn new(launcher: &'a Launcher) -> Self {
        Self { launcher }
    }

    pub async fn diagnose(
        &self,
        discovery: &Discovery,
        request: &LaunchRequest,
    ) -> Result<DiagnosticReport> {
        let db = &self.launcher.db;
        let profile = db.profile(request.profile_id).await?;
        let mut checks = self.launcher.preflight(discovery, request).await?.checks;
        let mut extra: Vec<Issue> = vec![];
        // Отсутствующая игра не должна скрывать ошибки состава профиля.
        if profile.mode != ProfileMode::Modded
            || checks
                .iter()
                .any(|c| matches!(c.issue.error.code, "GAME_NOT_FOUND" | "RUNTIME_MISSING"))
        {
            extra.extend(db.analyze_profile(&profile).await?);
        }
        if checks
            .iter()
            .any(|c| c.issue.error.code == "SESSION_UNFINISHED")
        {
            extra.push(
                Error::new(
                    "RECOVERY_REQUIRED",
                    "Осталась незавершённая сессия",
                    profile.installation_id,
                    "Проверьте состояние игры и выполните восстановление",
                )
                .into(),
            );
        }
        if let Some(last) = db.sessions(profile.id).await?.first() {
            if last.error_code.as_deref() == Some("GAME_START_TIMEOUT") {
                extra.push(
                    Error {
                        severity: Severity::Warning,
                        ..Error::new(
                            "GAME_START_TIMEOUT",
                            "При последнем запуске игра не появилась вовремя",
                            last.id,
                            "Проверьте журнал и отдельный чистый профиль",
                        )
                    }
                    .into(),
                );
            } else if last.status == Status::Failed {
                extra.push(
                    Error {
                        severity: Severity::Warning,
                        ..Error::new(
                            "LAST_SESSION_FAILED",
                            "Последняя сессия завершилась с ошибкой",
                            last.id,
                            "Проверьте журнал запуска",
                        )
                    }
                    .into(),
                );
            }
        }
        if profile.mode != ProfileMode::Vanilla
            && checks.iter().any(|c| {
                matches!(
                    c.issue.error.code,
                    "OVERHAUL_SAVE_ISOLATION_UNVERIFIED"
                        | "COOP_LAUNCH_UNSUPPORTED"
                        | "SAVE_SYMLINK_UNSUPPORTED"
                        | "ACCOUNT_NOT_SELECTED"
                        | "ACCOUNT_NOT_FOUND"
                        | "PREFIX_NOT_FOUND"
                        | "SAVE_DIR_UNREADABLE"
                )
            })
        {
            extra.push(
                Error::new(
                    "SAVE_ISOLATION_UNVERIFIED",
                    "Не подтверждено отдельное сохранение профиля",
                    profile.id,
                    "Проверьте среду, аккаунт и способ изоляции",
                )
                .into(),
            );
        }
        if let Some(game) = discovery
            .installations
            .iter()
            .map(|i| &i.installation)
            .find(|g| g.id == profile.installation_id)
        {
            if let Some(last) = db.snapshots(profile.id).await?.last() {
                let old = db.snapshot_game(last.id).await?;
                if old
                    .regulation_hash
                    .zip(game.regulation_hash)
                    .is_some_and(|(a, b)| a != b)
                    || old
                        .version
                        .as_ref()
                        .zip(game.version.as_ref())
                        .is_some_and(|(a, b)| a != b)
                {
                    extra.push(
                        Error {
                            severity: Severity::Warning,
                            ..Error::new(
                                "EXTERNAL_CHANGE",
                                "Игра или regulation.bin изменились после снапшота",
                                last.id,
                                "Сверьте требования модов с текущей игрой",
                            )
                        }
                        .into(),
                    );
                }
            }
            // Отличие хешей само по себе не доказывает несовместимость форматов.
            if let (Some(base), Some(manifest), Some(version)) = (
                profile.overhaul,
                profile.settings.get("managed"),
                &game.version,
            ) {
                let recipe: er_core::managed::Recipe =
                    serde_json::from_value(manifest["recipe"].clone())
                        .map_err(er_core::managed::invalid)?;
                let required = &recipe.requirements.game_versions;
                if !required.is_empty()
                    && !required.contains(version)
                    && db.mod_files(base.version_id).await?.iter().any(|f| {
                        f.managed_path
                            .rsplit('/')
                            .next()
                            .is_some_and(|s| s.eq_ignore_ascii_case("regulation.bin"))
                    })
                {
                    extra.push(
                        Error::new(
                            "REGULATION_VERSION_MISMATCH",
                            "Основа с regulation.bin требует другую версию игры",
                            version,
                            "Выберите совместимую версию основы или проверенный патч",
                        )
                        .into(),
                    );
                }
            }
        }
        if checks.iter().any(|c| {
            matches!(
                c.issue.error.code,
                "MOD_FILES_DAMAGED" | "OVERHAUL_CONFIG_DRIFT"
            ) || c.issue.error.code == "GAME_DIR_MODIFIED"
                && c.issue.error.severity == Severity::Blocker
        }) {
            extra.push(
                Error::new(
                    "EXTERNAL_CHANGE",
                    "Файлы отличаются от ожидаемого состава",
                    profile.id,
                    "Сверьте изменения перед восстановлением",
                )
                .into(),
            );
        }
        for issue in extra {
            if !checks.iter().any(|c| c.issue == issue) {
                checks.push(issue.into());
            }
        }
        Ok(DiagnosticReport { checks })
    }
}
