//! Операции приложения: ME3, запуск, сессии, копии сохранений. Правила — в `er-launch`.
use std::{
    collections::{BTreeSet, HashSet},
    fs,
    sync::{Arc, Mutex},
};

use er_core::{EngineStatus, EngineVersion, Error, Issue, Profile, Result};
use er_launch::{
    DiagnosticService, GameGuard, LaunchRequest, Recovered, Session,
    saves::{BackupSummary, profile_save_name},
    saves::{FsSyncChecker, RetentionPlan, SaveAccountCandidate, SaveLocation, SaveManager},
};
use er_storage::{SessionRecord, SessionStatus};
use serde_json::Value;
use tokio::sync::Notify;
use uuid::Uuid;

use crate::{
    core::{Core, Scan, blocking, lock},
    engine,
    settings::BACKUP_LIMITS,
    views::*,
};

/// Получает каждое новое состояние сессии: событие `session/state`.
pub type Emit = Arc<dyn Fn(SessionView) + Send + Sync>;
/// Сессии, за которыми следит этот процесс.
pub type Watched = Arc<Mutex<HashSet<Uuid>>>;

/// Сколько последних строк журнала отдаём в окно.
const MAX_LOG_LINES: usize = 500;

fn track(watched: &Watched, emit: &Emit, record: &SessionRecord) {
    let live = !record.status.is_finished() && record.status != SessionStatus::RecoveryRequired;
    {
        let mut watched = lock(watched);
        if live {
            watched.insert(record.id);
        } else {
            watched.remove(&record.id);
        }
    }
    emit(session(record, live));
}

fn session(record: &SessionRecord, watched: bool) -> SessionView {
    SessionView {
        id: record.id,
        profile_id: record.profile_id,
        installation_id: record.installation_id,
        status: record.status,
        started_at: record.started_at,
        error_code: record.error_code.clone(),
        closing: record.closing,
        needs_recovery: !record.status.is_finished() && !watched,
        proxy_files: vec![],
        proxy: None,
    }
}

/// Короткий сеанс сам по себе не доказывает сбой. Показываем подсказку,
/// но оставляем итог успешного выхода без исключения неизменным.
const EARLY_EXIT_SECONDS: i64 = 15;

fn parse_log(
    bytes: &[u8],
    session: SessionView,
    account: &str,
    launcher_exit: Option<i32>,
) -> LogView {
    let mut lines = Vec::new();
    let mut exception = None;
    let mut running = None;
    let mut cleaning = None;
    let mut seconds = None;
    let mut loaders = None;
    for row in String::from_utf8_lossy(bytes)
        .lines()
        .filter_map(|s| serde_json::from_str::<Value>(s).ok())
    {
        let text = |v: &Value| {
            v.as_str()
                .map(|s| er_launch::plain_log(s).replace(account, "<account>"))
        };
        match row["event"].as_str() {
            Some("game_exit") => {
                seconds = row["seconds"].as_i64();
                continue;
            }
            Some("loaders") => {
                loaders = row["names"]
                    .as_array()
                    .map(|names| names.iter().filter_map(text).collect());
                continue;
            }
            Some("state" | "me3") => {}
            _ => continue,
        }
        let line = LogLine {
            time: row["time"].as_i64(),
            status: text(&row["session"]["status"]),
            code: text(&row["session"]["errorCode"]),
            text: text(&row["line"]),
        };
        match line.status.as_deref() {
            Some("running") if running.is_none() => running = line.time,
            Some("cleaning") if cleaning.is_none() => cleaning = line.time,
            _ => {}
        }
        if let Some(code) = line.text.as_deref().and_then(er_launch::wine_exception) {
            exception = Some(code);
        }
        lines.push(line);
    }
    // Для прежних журналов берём верхнюю оценку, без времени запуска ME3.
    let duration = seconds.or_else(|| cleaning?.checked_sub(running?));
    let early = duration.is_some_and(|s| (0..EARLY_EXIT_SECONDS).contains(&s));
    // Игру закрыл лаунчер: короткий сеанс и ошибки Wine при этом ни о чём не говорят.
    let closed = session.error_code.as_deref() == Some(er_launch::CLOSED);
    let exit = if session.status.is_finished() && !closed && (early || exception.is_some()) {
        let mut recent: Vec<String> = lines
            .iter()
            .rev()
            .filter_map(|l| l.text.as_deref())
            .map(str::trim)
            .filter(|s| {
                !s.is_empty()
                    && !s.contains(":fixme:")
                    && !s.contains(":trace:")
                    && !s.contains("attach_request=")
                    && er_launch::wine_exception(s).is_none()
            })
            .take(3)
            .map(|s| s.chars().take(240).collect())
            .collect();
        recent.reverse();
        Some(ExitView {
            early,
            exception,
            launcher_exit,
            loaders,
            recent,
        })
    } else {
        None
    };
    lines.dedup_by(|next, last| {
        next.text.is_none() && (&next.status, &next.code) == (&last.status, &last.code)
    });
    let total = lines.len();
    lines.drain(..total.saturating_sub(MAX_LOG_LINES));
    LogView {
        session,
        lines,
        total,
        exit,
    }
}

fn account_not_found() -> Error {
    Error::new(
        "ACCOUNT_NOT_FOUND",
        "Папка аккаунта этой копии не найдена",
        "в prefix профиля нет такого аккаунта",
        "Выберите профиль с той же средой запуска или подключите диск с prefix",
    )
}

impl Core {
    // ME3

    pub async fn installed_engine(&self) -> Result<Option<EngineVersion>> {
        Ok(self.db.engine_versions().await?.into_iter().find(|e| {
            e.engine == engine::ENGINE
                && e.version == er_launch::ME3_VERSION
                && e.target == engine::TARGET
                && e.status == EngineStatus::Installed
        }))
    }

    pub async fn engine(&self) -> Result<EngineView> {
        let folder = engine::dir(&self.workspace);
        Ok(EngineView {
            id: self.engine_task,
            version: er_launch::ME3_VERSION,
            supported: engine::supported(),
            installed: self.installed_engine().await?.is_some() && folder.is_dir(),
            url: self.release.url.clone(),
            size_bytes: self.release.size,
            sha256: self.release.sha256.to_string(),
            folder: folder.display().to_string(),
        })
    }

    pub async fn install_engine(
        &self,
        report: impl FnMut(&'static str, u64, u64) + Send,
    ) -> Result<()> {
        if !engine::supported() {
            return Err(engine::unsupported());
        }
        let stop = Arc::new(Notify::new());
        {
            let mut slot = lock(&self.engine_stop);
            if slot.is_some() {
                return Err(Error::new(
                    "ENGINE_BUSY",
                    "ME3 уже устанавливается",
                    er_launch::ME3_VERSION,
                    "Дождитесь окончания или отмените установку",
                ));
            }
            *slot = Some(stop.clone());
        }
        let result = self.download_and_install(&stop, report).await;
        *lock(&self.engine_stop) = None;
        result
    }

    async fn download_and_install(
        &self,
        stop: &Notify,
        mut report: impl FnMut(&'static str, u64, u64) + Send,
    ) -> Result<()> {
        self.no_sessions().await?;
        let size = self.release.size;
        let archive = tokio::select! {
            archive = engine::fetch(&self.workspace, &self.release, |done, total| {
                report("downloading", done, total);
            }) => archive?,
            () = stop.notified() => return Err(Error::new(
                "CANCELLED",
                "Установка ME3 отменена",
                er_launch::ME3_VERSION,
                "Ничего не изменено",
            )),
        };
        report("extracting", 0, size);
        let _swap = self.engine_swap.lock().await;
        // Пока шла загрузка, могли запустить игру.
        self.no_sessions().await?;
        let folder = engine::dir(&self.workspace);
        let target = folder.clone();
        blocking(move || engine::unpack(&archive, &target)).await??;
        report("extracting", size, size);

        let known = self.db.engine_versions().await?.into_iter().find(|e| {
            e.engine == engine::ENGINE
                && e.version == er_launch::ME3_VERSION
                && e.target == engine::TARGET
        });
        let engine = EngineVersion {
            id: known.map_or_else(Uuid::new_v4, |e| e.id),
            engine: engine::ENGINE.into(),
            version: er_launch::ME3_VERSION.into(),
            target: engine::TARGET.into(),
            artifact_hash: self.release.sha256,
            path: folder,
            status: EngineStatus::Installed,
        };
        self.db.save_engine_version(&engine).await?;
        // Профили, собранные до установки, ещё не закрепили версию. Выбранную не меняем.
        for profile in self.db.profiles().await? {
            if profile.engine_version_id.is_none() {
                let bind = |p: &mut Profile| {
                    p.engine_version_id = Some(engine.id);
                    Ok(())
                };
                self.db.edit_profile(profile.id, bind).await?;
            }
        }
        Ok(())
    }

    /// `true`, если номер относится к установке ME3.
    pub fn cancel_engine(&self, id: Uuid) -> bool {
        if id != self.engine_task {
            return false;
        }
        if let Some(stop) = &*lock(&self.engine_stop) {
            stop.notify_one();
        }
        true
    }

    async fn no_sessions(&self) -> Result<()> {
        match self.db.unfinished_sessions().await?.first() {
            None => Ok(()),
            Some(active) => Err(Error::new(
                "SESSION_ACTIVE",
                "ME3 нельзя менять, пока сессия не завершена",
                active.id,
                "Закройте игру и дождитесь завершения сессии",
            )),
        }
    }

    // Запуск

    pub async fn preflight(
        &self,
        request: &LaunchRequest,
        report: impl FnMut(&'static str, u64, u64),
    ) -> Result<PreflightView> {
        let scan = self.scan(true).await?;
        let total = self.profile_weight(request.profile_id).await?;
        let work = self.launcher.preflight(&scan.discovery, request);
        let found = Self::verifying(total, report, work).await?;
        Ok(PreflightView {
            checks: issues(found.checks.into_iter().map(|c| c.issue)),
            plan: found.plan,
        })
    }

    /// Проверки для диагностики и текст отчёта по ним.
    pub(crate) async fn launch_issues(
        &self,
        scan: &Scan,
        id: Uuid,
    ) -> Result<(Vec<Issue>, String)> {
        let request = LaunchRequest {
            profile_id: id,
            account_ref: self.last_account(id).await?,
            confirm_first_copy: false,
            ..Default::default()
        };
        let service = DiagnosticService::new(&self.launcher);
        let found = service.diagnose(&scan.discovery, &request).await?;
        let mut list: Vec<_> = found.checks().iter().map(|c| c.issue.clone()).collect();
        let has = |code| list.iter().any(|i| i.error.code == code);
        // Невыбранный аккаунт — вопрос окна запуска. У основы и сессии есть свои, более точные причины.
        let isolation = has("ACCOUNT_NOT_SELECTED") || has("OVERHAUL_SAVE_ISOLATION_UNVERIFIED");
        let recovery = has("RECOVERY_REQUIRED");
        list.retain(|i| match i.error.code {
            "SAVE_ISOLATION_UNVERIFIED" => !isolation,
            "SESSION_UNFINISHED" => !recovery,
            _ => true,
        });
        Ok((
            list.into_iter().map(Self::soften).collect(),
            found.export()?,
        ))
    }

    /// Аккаунт, который пользователь выбрал при прошлом запуске этого профиля.
    pub(crate) async fn last_account(&self, profile_id: Uuid) -> Result<Option<String>> {
        let sessions = self.db.sessions(profile_id).await?;
        let Some(last) = sessions.into_iter().find(|s| s.account_ref.is_some()) else {
            return Ok(None);
        };
        let profile = self.db.profile(profile_id).await?;
        let same = last.installation_id == profile.installation_id
            && last.runtime_id == Some(profile.runtime_id);
        Ok(last.account_ref.filter(|_| same))
    }

    pub async fn start_session(&self, request: &LaunchRequest, emit: Emit) -> Result<SessionView> {
        let scan = self.scan(true).await?;
        let _swap = self.engine_swap.lock().await;
        let mut last = None;
        let watched = self.watched.clone();
        let mut observe = |record: &SessionRecord| {
            last = Some(record.id);
            track(&watched, &emit, record);
        };
        let started = self
            .launcher
            .start(&scan.discovery, request, &mut observe)
            .await;
        match started {
            Ok(session) => Ok(self.watch(session, emit)),
            Err(e) => {
                // Сессия могла остаться незавершённой, если состояние не записалось.
                if let Some(id) = last {
                    lock(&self.watched).remove(&id);
                }
                Err(e)
            }
        }
    }

    /// Следит за игрой в фоне. Если приложение закроют, сессию подхватит `recover`.
    fn watch(&self, active: Session, emit: Emit) -> SessionView {
        let id = active.record().id;
        lock(&self.watched).insert(id);
        let view = session(active.record(), true);
        let (db, watched) = (self.db.clone(), self.watched.clone());
        tauri::async_runtime::spawn(async move {
            let mut observe = |record: &SessionRecord| track(&watched, &emit, record);
            if active.wait(&mut observe).await.is_err() {
                lock(&watched).remove(&id);
                if let Ok(record) = db.session(id).await {
                    emit(session(&record, false));
                }
            }
        });
        view
    }

    pub(crate) fn is_watching(&self) -> bool {
        !lock(&self.watched).is_empty()
    }

    pub(crate) fn is_watched(&self, id: Uuid) -> bool {
        lock(&self.watched).contains(&id)
    }

    /// Незавершённые сессии.
    pub async fn sessions(&self) -> Result<Vec<SessionView>> {
        let found = self.db.unfinished_sessions().await?;
        let mut views = Vec::new();
        for record in found {
            // Сессию может вести и другой процесс: окно или сервер для ИИ. Восстанавливать её рано.
            let live = lock(&self.watched).contains(&record.id)
                || self.launcher.is_busy(record.installation_id)?;
            let mut view = session(&record, live);
            // Нечитаемая запись одной сессии не прячет остальные: о ней скажет отчёт.
            view.proxy_files = (self.launcher.pending_proxy(record.id).await).unwrap_or_default();
            if view.needs_recovery {
                view.proxy = self.launcher.proxy_report(record.id).await?;
            }
            views.push(view);
        }
        Ok(views)
    }

    /// Разбирает сессии, оставшиеся от прошлой работы приложения, и возвращает завершённые.
    pub async fn recover_sessions(&self, emit: Emit) -> Result<RecoveryView> {
        let watched = self.watched.clone();
        let mut observe = |record: &SessionRecord| track(&watched, &emit, record);
        let mut finished = Vec::new();
        let mut busy = Vec::new();
        for item in self.launcher.recover(&mut observe).await? {
            match item {
                Recovered::Finished(record) => finished.push(session(&record, false)),
                Recovered::Active(active) => {
                    self.watch(*active, emit.clone());
                }
                Recovered::Busy(record) if !lock(&self.watched).contains(&record.id) => {
                    busy.push(Error::new(
                        "SESSION_BUSY",
                        "Сессию ведёт другая копия Runekeeper",
                        record.id,
                        "Вернитесь в то окно или закройте его и повторите восстановление",
                    ));
                }
                // Состояние уже записано в сессию и видно в списке.
                Recovered::Unresolved(_, e) if e.code.starts_with("PROXY_") => busy.push(e),
                Recovered::Busy(_) | Recovered::Unresolved(..) => {}
            }
        }
        Ok(RecoveryView {
            finished,
            issues: errors(&busy),
        })
    }

    /// Закрывает игру. Сессию может вести и другой процесс: просьбу он прочитает из общей БД.
    pub async fn close_session(&self, id: Uuid) -> Result<()> {
        self.launcher.close_game(id).await
    }

    /// Останавливает отсчёт у игры, зависшей при выходе.
    pub async fn keep_session(&self, id: Uuid) -> Result<()> {
        self.launcher.keep_game(id).await
    }

    pub async fn dismiss_session(&self, id: Uuid, emit: Emit) -> Result<()> {
        let watched = self.watched.clone();
        let mut observe = |record: &SessionRecord| track(&watched, &emit, record);
        self.launcher.dismiss(id, &mut observe).await.map(drop)
    }

    /// Закрывает сессию, оставив показанные файлы в папке игры.
    pub async fn leave_session_files(&self, id: Uuid, digest: &str, emit: Emit) -> Result<()> {
        let watched = self.watched.clone();
        let mut observe = |record: &SessionRecord| track(&watched, &emit, record);
        let done = self.launcher.leave_files(id, digest, &mut observe).await;
        done.map(drop)
    }

    /// Следующий запуск возьмёт файлы модов вместо настроек, которые изменил плагин.
    pub async fn reset_proxy_settings(&self, profile_id: Uuid) -> Result<()> {
        self.db.reset_proxy_settings(profile_id).await
    }

    /// Журнал последней сессии профиля. Личные данные из него убраны ещё при записи.
    pub async fn session_log(&self, profile_id: Uuid) -> Result<Option<LogView>> {
        let Some(last) = self.db.sessions(profile_id).await?.into_iter().next() else {
            return Ok(None);
        };
        let logs = self.workspace.locations().data.join("logs");
        let path = logs.join(format!("session-{}.jsonl", last.id));
        let text = match blocking(move || fs::read(path)).await? {
            Ok(text) => text,
            // Хранятся только последние журналы.
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
            Err(e) => {
                return Err(Error::new(
                    "LOG_UNREADABLE",
                    "Не удалось прочитать журнал сессии",
                    e,
                    "Проверьте права на папку приложения",
                ));
            }
        };
        let watched = lock(&self.watched).contains(&last.id);
        blocking(move || {
            let account = last.account_ref.as_deref().unwrap_or("acct-");
            let view = session(&last, watched);
            Some(parse_log(&text, view, account, last.exit_code))
        })
        .await
    }

    // Сохранения

    fn saves(&self) -> SaveManager<'_, GameGuard, FsSyncChecker> {
        SaveManager::new(&self.workspace, &self.db, self.launcher.game_guard())
    }

    async fn candidates(&self, profile: &Profile) -> Result<Vec<SaveAccountCandidate>> {
        let runtime = self.find_runtime(profile.runtime_id).await?;
        let appdata = std::env::var_os("APPDATA").filter(|_| cfg!(windows));
        let place = SaveLocation::from_runtime(&runtime, appdata.as_deref().map(AsRef::as_ref))?;
        Ok(self.saves().discover(&place)?.candidates)
    }

    pub async fn accounts(&self, profile_id: Uuid) -> Result<AccountsView> {
        let profile = self.db.profile(profile_id).await?;
        let own = profile_save_name(&profile)?;
        let found = self.candidates(&profile).await?;
        let last = self.last_account(profile_id).await?;
        let view = |a: &SaveAccountCandidate| AccountView {
            id: a.account_ref.to_string(),
            modified_at: a.last_modified,
            has_own_save: a.files.iter().any(|f| f.name == own),
            has_vanilla_save: a.has_vanilla_save,
        };
        Ok(AccountsView {
            last_used: last.filter(|l| found.iter().any(|a| a.account_ref.as_str() == l)),
            accounts: found.iter().map(view).collect(),
        })
    }

    async fn all_backups(&self) -> Result<Vec<(BackupSummary, bool)>> {
        let saves = self.saves();
        let mut found = Vec::new();
        for profile in self.db.profiles().await? {
            let own = saves.list_backups(profile.id).await?;
            found.extend(own.into_iter().map(|b| (b, false)));
        }
        let lost = saves.orphaned_backups().await?;
        found.extend(lost.into_iter().map(|b| (b, true)));
        found.sort_by_key(|(b, _)| std::cmp::Reverse(b.created_at));
        Ok(found)
    }

    pub async fn backups(&self) -> Result<Vec<BackupView>> {
        let view = |(b, orphaned): (BackupSummary, bool)| BackupView {
            id: b.id,
            profile_id: b.profile_id,
            profile_name: b.profile_name,
            orphaned,
            vanilla: b.source_kind == er_storage::SaveOrigin::Vanilla,
            created_at: b.created_at,
            size_bytes: b.size,
            pinned: b.pinned,
            label: b.label,
        };
        Ok(self.all_backups().await?.into_iter().map(view).collect())
    }

    pub async fn create_backup(&self, profile_id: Uuid, account: &str) -> Result<Uuid> {
        let profile = self.db.profile(profile_id).await?;
        let game = self.find_game(profile.installation_id).await?;
        let candidates = self.candidates(&profile).await?;
        let account = candidates
            .iter()
            .find(|a| a.account_ref.as_str() == account)
            .ok_or_else(account_not_found)?;
        let saves = self.saves();
        let made = saves.backup(&game, &profile, account, false, None);
        Ok(made.await?.id)
    }

    /// Сверяет файлы копии с записанным SHA-256.
    pub async fn verify_backup(&self, id: Uuid) -> Result<()> {
        self.saves().verify(id).await.map(drop)
    }

    pub async fn pin_backup(&self, id: Uuid, pinned: bool, label: Option<&str>) -> Result<()> {
        let label = label.map(str::trim).filter(|l| !l.is_empty());
        self.saves().set_pin(id, pinned, label).await.map(drop)
    }

    /// Аккаунт берётся из самой копии: сейв привязан к нему.
    pub async fn restore_backup(&self, id: Uuid, profile_id: Uuid) -> Result<Vec<IssueView>> {
        let record = self.db.save_backup_by_id(id).await?;
        let profile = self.db.profile(profile_id).await?;
        let game = self.find_game(profile.installation_id).await?;
        let candidates = self.candidates(&profile).await?;
        let account = candidates
            .iter()
            .find(|a| a.account_ref.as_str() == record.account_ref)
            .ok_or_else(account_not_found)?;
        let saves = self.saves();
        let report = saves.restore_to_profile(&game, &profile, account, id);
        Ok(errors(&report.await?.warnings))
    }

    /// Копии сверх предела. Ничего не удаляет.
    pub async fn retention(&self) -> Result<RetentionView> {
        let limit = self.settings_now().backup_limit;
        let all = self.all_backups().await?;
        let owners: BTreeSet<Uuid> = all.iter().map(|(b, _)| b.profile_id).collect();
        let mut view = RetentionView::default();
        for owner in owners {
            let plan = self.saves().plan_retention(owner, limit).await?;
            view.size_bytes += plan.reclaimable_bytes;
            view.ids.extend(plan.to_delete.iter().map(|b| b.id));
        }
        Ok(view)
    }

    /// Удаляет ровно те копии, которые пользователь видел и подтвердил. Закреплённые остаются.
    pub async fn remove_backups(&self, ids: &[Uuid]) -> Result<usize> {
        let mut chosen = self.all_backups().await?;
        chosen.retain(|(b, _)| ids.contains(&b.id));
        let owners: BTreeSet<Uuid> = chosen.iter().map(|(b, _)| b.profile_id).collect();
        let mut removed = 0;
        for owner in owners {
            let own = chosen.iter().filter(|(b, _)| b.profile_id == owner);
            let plan = RetentionPlan {
                profile_id: owner,
                keep_unpinned_limit: 0,
                keep: vec![],
                to_delete: own.map(|(b, _)| b.clone()).collect(),
                reclaimable_bytes: 0,
            };
            removed += self.saves().apply_retention(&plan).await?.deleted_ids.len();
        }
        Ok(removed)
    }

    pub fn set_backup_limit(&self, limit: usize) -> Result<()> {
        if !BACKUP_LIMITS.contains(&limit) {
            return Err(Error::new(
                "INVALID_VALUE",
                "Недопустимое число копий",
                limit,
                "Введите целое число от 1 до 50",
            ));
        }
        self.change_settings(|s| s.backup_limit = limit)
    }
}

#[cfg(test)]
mod exit_tests {
    use super::*;

    fn read(body: &str) -> LogView {
        let session = SessionView {
            id: Uuid::new_v4(),
            profile_id: Uuid::new_v4(),
            installation_id: Uuid::new_v4(),
            status: SessionStatus::Completed,
            started_at: 0,
            error_code: None,
            closing: None,
            needs_recovery: false,
            proxy_files: vec![],
            proxy: None,
        };
        parse_log(body.as_bytes(), session, "acct-1", Some(0))
    }

    #[test]
    fn early_exit_is_a_notice_not_a_crash() {
        let log = read(
            r#"{"event":"loaders","names":["dxgi.dll"]}
{"event":"game_exit","seconds":9}
{"event":"me3","line":"Host successfully attached"}
{"event":"me3","line":"01ac:fixme:noise"}"#,
        );
        assert_eq!(log.session.status, SessionStatus::Completed);
        assert_eq!(log.session.error_code, None);
        let exit = log.exit.unwrap();
        assert!(exit.early && exit.exception.is_none());
        assert_eq!(exit.recent, ["Host successfully attached"]);
        assert_eq!(exit.loaders.unwrap(), ["dxgi.dll"]);
    }

    #[test]
    fn ordinary_short_session_and_noise_have_no_failure() {
        let log = read(
            r#"{"event":"game_exit","seconds":20}
{"event":"me3","line":"00b4:fixme:wineusb:query_id Unhandled ID query type 0x5."}"#,
        );
        assert!(log.exit.is_none());
        assert_eq!(log.session.status, SessionStatus::Completed);
    }

    #[test]
    fn legacy_zero_exit_still_explains_wine_exception() {
        let log = read(
            r#"{"event":"state","time":100,"session":{"status":"starting"}}
{"event":"state","time":116,"session":{"status":"running"}}
{"event":"state","time":124,"session":{"status":"cleaning"}}
{"event":"me3","line":"\u001b]0;me3\u0007\u001b[32mHost successfully attached\u001b[0m"}
{"event":"me3","line":"01ac:err:seh:NtRaiseException Unhandled exception code c0000409 flags 1"}
{"event":"state","time":124,"session":{"status":"completed","exitCode":0}}"#,
        );
        let exit = log.exit.unwrap();
        assert!(exit.early && exit.loaders.is_none());
        assert_eq!(exit.exception.as_deref(), Some("0xC0000409"));
        assert_eq!(exit.launcher_exit, Some(0));
        assert_eq!(
            log.lines[3].text.as_deref(),
            Some("Host successfully attached")
        );
    }

    #[test]
    fn late_exception_is_not_called_an_early_exit() {
        let log = read(
            r#"{"event":"game_exit","seconds":3600}
{"event":"me3","line":"wine: Unhandled exception code 0xc0000005 at address 0"}"#,
        );
        let exit = log.exit.unwrap();
        assert!(!exit.early);
        assert_eq!(exit.exception.as_deref(), Some("0xC0000005"));
    }
}
