//! B05, часть 2: запуск игры, жизненный цикл сессии и восстановление (раздел 6.2 SPEC).
//!
//! Правило журнала: состояние записывается в БД до действия. Поэтому после падения лаунчера
//! `Preparing` означает «игра точно не запускалась», а `Starting` — «могла запуститься».
mod close;
pub use close::CLOSED;
mod diagnostics;
mod log;
pub use diagnostics::{DiagnosticReport, DiagnosticService};
pub use log::{plain_log, wine_exception};
mod preflight;
mod process;
mod proxy;
mod safe_mode;
mod versions;
mod window;
pub use versions::{AppliedChange, FileDiff, VersionChange, VersionEntry, VersionPlan};

use std::{
    fs::{self, File, TryLockError},
    io::{self, Write},
    path::Path,
    process::{Child, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use er_core::{Error, GameInstallation, Profile, ProfileMode, Result, Runtime, Snapshot, now};
use er_platform::Discovery;
use er_storage::{
    CloseState, ProcessStamp, SaveOrigin, SessionRecord, SessionStatus as Status, Storage,
    Workspace,
};
use uuid::Uuid;

pub use preflight::{Action, Check, LaunchRequest, Preflight, SessionPlan};
pub use process::{GameGuard, ProcessSource, SystemProcesses};
pub use proxy::{FolderState, LeftFile, LeftState, ProxyReport};

use crate::saves::{
    FsSyncChecker, GameProcessChecker, GameProcessState, SaveAccountCandidate, SaveLocation,
    SaveManager, VANILLA_SAVE_NAME,
};
use close::{Closer, Hang};
use preflight::Target;
use process::{ProcessChecker, SESSION_ENV, Scan, is_alive, scan, stamp};

/// Получает каждое записанное состояние сессии. Для события `session/state`.
pub type Observer<'a> = &'a mut (dyn FnMut(&SessionRecord) + Send);

#[derive(Clone, Copy, Debug)]
pub struct Timing {
    /// Как часто смотреть на процессы.
    pub poll: Duration,
    /// Сколько процесса игры не должно быть, чтобы считать её закрытой: Steam и загрузчик
    /// античита иногда перезапускают игру.
    pub settle: Duration,
    /// Сколько ждать появления игры. Первый запуск Proton создаёт prefix и бывает долгим.
    pub start_timeout: Duration,
    /// Сколько ждать после мягкого закрытия, прежде чем закрыть принудительно.
    pub close_grace: Duration,
    /// Сколько игра живёт без окна, прежде чем считать её зависшей при выходе.
    pub hang_after: Duration,
    /// Видимый отсчёт до закрытия зависшей игры.
    pub hang_countdown: Duration,
}

impl Default for Timing {
    fn default() -> Self {
        Self {
            poll: Duration::from_millis(500),
            settle: Duration::from_secs(5),
            start_timeout: Duration::from_secs(180),
            close_grace: Duration::from_secs(10),
            hang_after: Duration::from_secs(30),
            hang_countdown: Duration::from_secs(30),
        }
    }
}

/// Запускает игру и ведёт сессии. Держать один на приложение.
#[derive(Clone, Debug)]
pub struct Launcher {
    workspace: Workspace,
    db: Storage,
    timing: Timing,
    processes: Arc<dyn ProcessSource>,
    auto_close: Arc<AtomicBool>,
}

/// Что стало с незавершённой сессией при старте приложения.
#[derive(Debug)]
pub enum Recovered {
    /// Игра закрыта, сессия завершена.
    Finished(SessionRecord),
    /// Игра ещё работает или запускается: наблюдение продолжает `Session::wait`.
    Active(Box<Session>),
    /// Состояние неоднозначно. Ничего не изменено, вызвать `recover` ещё раз позже.
    Unresolved(SessionRecord, Error),
    /// Сессию ведёт другая копия лаунчера.
    Busy(SessionRecord),
}

/// Живая сессия. Владеет блокировкой установки. Если значение отбросить, игра продолжит работать,
/// а сессию подхватит `Launcher::recover`.
#[derive(Debug)]
pub struct Session {
    launcher: Launcher,
    record: SessionRecord,
    game: GameInstallation,
    child: Option<Child>,
    _lock: SessionLock,
}

/// Явно снимает блокировку при освобождении: дочерний процесс до `exec` может унаследовать
/// дескриптор, и одного закрытия `File` недостаточно.
#[derive(Debug)]
pub(super) struct SessionLock(File);

impl Drop for SessionLock {
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}

impl Launcher {
    pub fn new(workspace: Workspace, db: Storage) -> Self {
        Self::with_timing(workspace, db, Timing::default())
    }

    pub fn with_timing(workspace: Workspace, db: Storage, timing: Timing) -> Self {
        Self {
            workspace,
            db,
            timing,
            processes: Arc::new(SystemProcesses),
            auto_close: Default::default(),
        }
    }

    /// Подменяет источник списка PID (для изоляции тестов от чужих процессов на машине).
    pub fn with_process_source(mut self, processes: Arc<dyn ProcessSource>) -> Self {
        self.processes = processes;
        self
    }

    pub(super) fn process_checker(&self) -> ProcessChecker {
        ProcessChecker {
            processes: self.processes.clone(),
        }
    }

    /// Проверка процесса для `SaveManager` в остальном приложении.
    pub fn game_guard(&self) -> GameGuard {
        GameGuard {
            workspace: self.workspace.clone(),
            processes: self.processes.clone(),
        }
    }

    /// Сессию этой установки сейчас ведёт этот или другой процесс.
    pub fn is_busy(&self, installation_id: Uuid) -> Result<bool> {
        session_is_locked(&self.workspace, installation_id)
    }

    /// Проверяет, делает копию сейва и запускает. Возвращается сразу после старта процесса;
    /// дальше нужен `Session::wait`. При отказе возвращает первую блокирующую причину, полный
    /// список даёт `preflight`.
    pub async fn start(
        &self,
        discovery: &Discovery,
        request: &LaunchRequest,
        observe: Observer<'_>,
    ) -> Result<Session> {
        let profile = self.db.profile(request.profile_id).await?;
        let lock = lock_session(&self.workspace, profile.installation_id)?
            .ok_or_else(|| session_active(profile.installation_id))?;
        if let Some(old) = self
            .db
            .unfinished_sessions()
            .await?
            .iter()
            .find(|s| s.installation_id == profile.installation_id)
        {
            return Err(session_unfinished(old));
        }
        let mut record = SessionRecord {
            id: Uuid::new_v4(),
            profile_id: profile.id,
            installation_id: profile.installation_id,
            snapshot_id: None,
            account_ref: None,
            status: Status::Preflight,
            started_at: now(),
            launched_at: None,
            ended_at: None,
            error_code: None,
            exit_code: None,
            launcher: None,
            game: None,
            backup_before: None,
            backup_after: None,
            runtime_id: None,
            closing: None,
        };
        // С этой записи профиль нельзя изменить: проверяется и запускается одно и то же.
        self.db.add_session(&record).await?;
        log::rotate(&self.workspace);
        log::state(&self.workspace, &record);
        observe(&record);

        let ready = match self.prepare(discovery, request, &mut record, observe).await {
            Ok(ready) => ready,
            Err(e) => {
                self.finish(&mut record, Status::Failed, Some(e.code), observe)
                    .await?;
                return Err(e);
            }
        };
        let (game, child) = ready;
        let mut session = Session {
            launcher: self.clone(),
            record,
            game,
            child: Some(child),
            _lock: lock,
        };
        session.record.launcher = session.child.as_ref().and_then(|c| stamp(c.id()));
        // Процесс уже работает: ошибка записи здесь не делает сессию неудачной, её разберёт recover.
        self.save(&session.record, observe).await?;
        Ok(session)
    }

    async fn prepare(
        &self,
        discovery: &Discovery,
        request: &LaunchRequest,
        record: &mut SessionRecord,
        observe: Observer<'_>,
    ) -> Result<(GameInstallation, Child)> {
        let (preflight, target) = self.check(discovery, request).await?;
        if let Some(e) = preflight.blocker() {
            return Err(e.clone());
        }
        let (Some(plan), Some(target)) = (preflight.plan, target) else {
            return Err(Error::new(
                "PLAN_UNAVAILABLE",
                "План запуска не построен",
                request.profile_id,
                "Повторите проверку профиля",
            ));
        };
        let Target {
            profile,
            game,
            account,
        } = target;
        if let Some(proxy) = &plan.proxy
            && request.proxy.as_deref() != Some(proxy.confirmation.to_string().as_str())
        {
            return Err(Error::new(
                "PROXY_CONFIRMATION",
                "Нужно подтвердить точный план размещения",
                profile.id,
                "Сверьте файлы и подтвердите временное размещение ещё раз",
            ));
        }
        if let Some(foreign) = &plan.foreign_dlls {
            let shown = foreign.confirmation.to_string();
            let agreed = request.foreign_dlls.as_ref() == Some(&shown);
            if !agreed && !foreign.remembered {
                return Err(Error::new(
                    "FOREIGN_DLL_CONFIRMATION",
                    "В папке игры посторонние DLL, и согласия на их нынешний состав нет",
                    profile.id,
                    "Сверьте список файлов и отметьте «Всё равно запустить» ещё раз",
                ));
            }
            if agreed {
                let run = self.db.safe_mode_by_copy(profile.id).await?;
                let owner = run.and_then(|r| r.source_profile_id).unwrap_or(profile.id);
                let keep = request.remember_foreign_dlls.then_some(shown.as_str());
                self.db.accept_dlls(owner, keep).await?;
            }
        }
        record.snapshot_id = Some(self.snapshot(&profile).await?);
        record.runtime_id = Some(profile.runtime_id);
        record.account_ref = account.as_ref().map(|a| a.account_ref.as_str().to_owned());
        record.status = Status::PlanReady;
        self.save(record, observe).await?;

        record.status = Status::Preparing;
        self.save(record, observe).await?;
        if let Some(account) = &account {
            let steam_dir = self
                .db
                .runtimes()
                .await?
                .into_iter()
                .find(|r| r.id == profile.runtime_id)
                .and_then(|r| r.steam_dir);
            let saves = SaveManager::with_sync_checker(
                &self.workspace,
                &self.db,
                self.process_checker(),
                FsSyncChecker::with_steam_dir(steam_dir),
            );
            record.backup_before = saves
                .backup_if_changed(&game, &profile, account, plan.copies_vanilla_save)
                .await?
                .map(|b| b.id);
            self.save(record, observe).await?;
            let source = match &plan.copies_profile_save {
                Some(name) => Some((SaveOrigin::Modded, name.as_str())),
                None => plan
                    .copies_vanilla_save
                    .then_some((SaveOrigin::Vanilla, VANILLA_SAVE_NAME)),
            };
            if let Some((origin, name)) = source {
                // Копируем сами, с проверкой: ME3 нашёл бы готовый файл и исходник не тронул.
                saves
                    .copy_save_to_profile_for_session(&game, &profile, account, origin, name)
                    .await?;
            }
        }
        if let Some((path, text)) = &plan.generated_profile {
            write_atomic(path, text)?;
        }
        if self.process_checker().check_game_process(&game)? != GameProcessState::NotRunning {
            return Err(Error::new(
                "GAME_RUNNING",
                "Игра запустилась во время подготовки",
                game.id,
                "Закройте Elden Ring и повторите",
            ));
        }

        if let Some(proxy) = &plan.proxy {
            proxy::deploy(&self.db, record.id, &game, proxy).await?;
            self.require_stopped(&game)?;
        }
        record.status = Status::Starting;
        record.launched_at = Some(now());
        self.save(record, observe).await?;
        if plan.proxy.is_some() {
            proxy::verify(&self.db, record.id, &game).await?;
            self.require_stopped(&game)?;
        }
        preflight::recheck_dlls(&game, &plan)?;
        log::loaders(&self.workspace, record, &plan);
        let child = spawn(&plan, record.id, &log::raw_path(&self.workspace, record))?;
        Ok((game, child))
    }

    /// Разбирает незавершённые сессии. Вызывать при старте приложения и по кнопке восстановления.
    /// Повторный вызов безопасен: завершённые сессии он не трогает.
    pub async fn recover(&self, observe: Observer<'_>) -> Result<Vec<Recovered>> {
        let mut results = Vec::new();
        for old in self.db.unfinished_sessions().await? {
            let Some(lock) = lock_session(&self.workspace, old.installation_id)? else {
                results.push(Recovered::Busy(old));
                continue;
            };
            // Пока ждали блокировку, другая копия лаунчера могла закончить работу.
            let record = self.db.session(old.id).await?;
            if record.status.is_finished() {
                results.push(Recovered::Finished(record));
                continue;
            }
            let id = record.id;
            results.push(match self.recover_one(record, lock, observe).await {
                Ok(result) => result,
                Err(e) => Recovered::Unresolved(self.db.session(id).await?, e),
            });
        }
        Ok(results)
    }

    /// Закрывает сессию без копии сейва по явному решению пользователя, например когда prefix удалён
    /// и `recover` завершить её не может. Отказывает, если игра или ME3 ещё могут работать.
    pub async fn dismiss(&self, id: Uuid, observe: Observer<'_>) -> Result<SessionRecord> {
        self.close(id, None, observe).await
    }

    /// Закрывает сессию, а временные файлы оставляет в папке игры. `digest` — из показанного
    /// `proxy_report`: если с тех пор что-то изменилось, решение нужно принять заново.
    pub async fn leave_files(
        &self,
        id: Uuid,
        digest: &str,
        observe: Observer<'_>,
    ) -> Result<SessionRecord> {
        self.close(id, Some(digest), observe).await
    }

    async fn close(
        &self,
        id: Uuid,
        leave: Option<&str>,
        observe: Observer<'_>,
    ) -> Result<SessionRecord> {
        let installation_id = self.db.session(id).await?.installation_id;
        let lock = lock_session(&self.workspace, installation_id)?
            .ok_or_else(|| session_active(installation_id))?;
        let record = self.db.session(id).await?;
        if record.status.is_finished() {
            return Ok(record);
        }
        if record.game.is_none()
            && record.launched_at.is_some()
            && record.launch_age() <= self.timing.start_timeout
            && self.db.proxy_journal(id).await?.is_some()
        {
            return Err(start_timeout_error(id));
        }
        let game = self.installation(record.installation_id).await?;
        let seen = scan_game(&self.processes, &game, id).await?;
        let known = [&record.game, &record.launcher];
        if !seen.owned.is_empty() || seen.uncertain || known.into_iter().flatten().any(is_alive) {
            return Err(Error::new(
                "GAME_RUNNING",
                "Сессию нельзя закрыть, пока работают игра или ME3",
                id,
                "Закройте Elden Ring и ME3 и повторите",
            ));
        }
        if let Some(report) = proxy::inspect(&self.db, id, &game).await? {
            if leave.is_some_and(|digest| digest != report.digest) {
                return Err(Error::new(
                    "PLAN_EXPIRED",
                    "Папка игры изменилась",
                    id,
                    "Посмотрите новый список файлов и повторите",
                ));
            }
            // Файлы в папке другой установки «закрыть» не убирает: для этого есть повтор.
            if leave.is_none()
                && report.state == proxy::FolderState::Found
                && report.folder != game.game_root
            {
                return Err(Error::new(
                    "PROXY_GAME_MOVED",
                    "Папка игры переехала, временные файлы лежат на новом месте",
                    report.folder.display(),
                    "Повторите восстановление: Runekeeper уберёт свои файлы оттуда",
                ));
            }
            // Папки нет, убирать нечего. Это явное решение человека, а не вывод программы.
            if leave.is_some() || report.state == proxy::FolderState::Missing {
                self.db.finish_proxy(id).await?;
            }
        }
        let code = if leave.is_some() {
            "FILES_LEFT"
        } else {
            "DISMISSED"
        };
        let mut session = Session {
            launcher: self.clone(),
            record,
            game,
            child: None,
            _lock: lock,
        };
        session.end(Status::Failed, Some(code), observe).await?;
        Ok(session.record)
    }

    async fn installation(&self, id: Uuid) -> Result<GameInstallation> {
        self.db
            .installations()
            .await?
            .into_iter()
            .find(|g| g.id == id)
            .ok_or_else(|| {
                Error::new(
                    "GAME_NOT_FOUND",
                    "Установка незавершённой сессии не найдена",
                    id,
                    "Обновите список установок",
                )
            })
    }

    async fn recover_one(
        &self,
        mut record: SessionRecord,
        lock: SessionLock,
        observe: Observer<'_>,
    ) -> Result<Recovered> {
        if matches!(
            record.status,
            Status::Preflight | Status::PlanReady | Status::Preparing
        ) || record.launched_at.is_none() && self.db.proxy_journal(record.id).await?.is_some()
        {
            self.finish(&mut record, Status::Failed, Some("INTERRUPTED"), observe)
                .await?;
            return Ok(Recovered::Finished(record));
        }
        let game = self.installation(record.installation_id).await?;
        let seen = scan_game(&self.processes, &game, record.id).await?;
        let vanilla = self.is_vanilla(&record).await?;
        let left = self.me3_left(&record).await?;
        // Отсчёт прошлого лаунчера не продолжаем: окна этот ещё не видел, человек — отсчёта.
        if (record.closing).is_some_and(|c| c.state == CloseState::Hung) {
            self.db
                .move_close(record.id, Some(CloseState::Hung), None)
                .await?;
            record.closing = None;
        }
        let mut session = Session {
            launcher: self.clone(),
            record,
            game,
            child: None,
            _lock: lock,
        };
        let closing = session.is_closing();
        let record = &mut session.record;
        if !record.game.as_ref().is_some_and(is_alive) {
            // Лаунчер упал, пока игра загружалась. Игру из Steam метка не отличает: берём ту, что есть.
            let found = if vanilla && record.game.is_none() {
                &seen.owned
            } else {
                &seen.ours
            };
            record.game = found.first().cloned().or(record.game.take());
        }
        let same_game = record.game.as_ref().is_some_and(is_alive);
        let quiet = seen.owned.is_empty() && !seen.uncertain;
        let unclear = if same_game {
            None
        } else if !left.is_empty() && (closing || quiet && record.game.is_some()) {
            // Игры уже нет, а ME3 работает: сессия ждёт его или закрывает по просьбе.
            if record.game.is_none() {
                record.launcher = left.first().cloned();
                record.status = Status::Starting;
                record.error_code = None;
                self.save(record, observe).await?;
                return Ok(Recovered::Active(Box::new(session)));
            }
            None
        } else if !seen.owned.is_empty() {
            Some(Error::new(
                "GAME_RUNNING_UNCONFIRMED",
                "Игра запущена, но не доказано, что этой сессией",
                record.id,
                "Закройте Elden Ring сами и повторите восстановление",
            ))
        } else if seen.uncertain {
            Some(Error::new(
                "GAME_STATE_UNKNOWN",
                "Не удалось подтвердить, что игра закрыта",
                record.id,
                "Закройте Elden Ring и повторите восстановление",
            ))
        } else if record.game.is_some() {
            // Игра этой сессии закрыта: остаётся завершение.
            session.clean(observe).await?;
            return Ok(session.recovered());
        } else {
            let expired = record.launch_age() > self.timing.start_timeout;
            let alive = if vanilla {
                // Steam живёт и без игры, после срока он ничего не значит.
                record.launcher.clone().filter(|l| !expired && is_alive(l))
            } else {
                left.into_iter().next()
            };
            match alive {
                Some(launcher) if !expired => {
                    record.launcher = Some(launcher);
                    record.status = Status::Starting;
                    record.error_code = None;
                    self.save(record, observe).await?;
                    return Ok(Recovered::Active(Box::new(session)));
                }
                Some(_) => Some(start_timeout_error(record.id)),
                None if expired => {
                    let code = match record.error_code.as_deref() {
                        // Причина ожидания, а не итог: игры этой сессии так и не увидели.
                        Some("GAME_RUNNING_UNCONFIRMED" | "GAME_STATE_UNKNOWN") => {
                            "GAME_NOT_STARTED".to_owned()
                        }
                        Some(code) => code.to_owned(),
                        None => "INTERRUPTED".to_owned(),
                    };
                    session.fail(&code, observe).await?;
                    return Ok(session.recovered());
                }
                // Steam или Proton могли принять запуск и ещё не показать процесс.
                None => Some(Error::new(
                    "LAUNCH_UNCONFIRMED",
                    "Неизвестно, успела ли запуститься игра",
                    record.id,
                    "Подождите несколько минут и повторите восстановление",
                )),
            }
        };
        if let Some(e) = unclear {
            record.status = Status::RecoveryRequired;
            record.error_code = Some(e.code.to_owned());
            self.save(record, observe).await?;
            return Ok(Recovered::Unresolved(session.record, e));
        }
        record.status = Status::Running;
        record.error_code = None;
        self.save(record, observe).await?;
        Ok(Recovered::Active(Box::new(session)))
    }

    /// Снапшот точных версий. Неизменённый профиль на той же игре использует прежний,
    /// чтобы не копить записи.
    async fn snapshot(&self, profile: &Profile) -> Result<Uuid> {
        let current = Snapshot::new(profile)?.manifest_hash;
        let last = self.db.snapshots(profile.id).await?.pop();
        if let Some(last) = last.filter(|s| s.manifest_hash == current) {
            let old = self.db.snapshot_game(last.id).await?;
            let games = self.db.installations().await?;
            if games.iter().any(|g| {
                g.id == profile.installation_id
                    && g.version == old.version
                    && g.regulation_hash == old.regulation_hash
            }) {
                return Ok(last.id);
            }
        }
        let new = self.db.create_snapshot(profile.id).await?;
        if new.manifest_hash != current {
            return Err(Error::new(
                "PROFILE_CHANGED",
                "Профиль изменился во время проверки",
                profile.id,
                "Повторите запуск",
            ));
        }
        Ok(new.id)
    }

    async fn save(&self, record: &SessionRecord, observe: Observer<'_>) -> Result<()> {
        self.db.update_session(record).await?;
        log::state(&self.workspace, record);
        observe(record);
        Ok(())
    }

    fn require_stopped(&self, game: &GameInstallation) -> Result<()> {
        if self.process_checker().check_game_process(game)? != GameProcessState::NotRunning {
            return Err(Error::new(
                "GAME_STATE_UNKNOWN",
                "Нельзя подтвердить закрытие игры",
                game.id,
                "Закройте игру и повторите восстановление",
            ));
        }
        Ok(())
    }

    /// Условие завершения сессии: её игра и ME3 доказанно закрыты, файлы игры возвращены.
    async fn release(&self, record: &SessionRecord) -> Result<()> {
        let placed = match self.db.proxy_journal(record.id).await? {
            Some(_) => Some(self.installation(record.installation_id).await?),
            None => None,
        };
        if let Some(game) = &placed {
            self.require_stopped(game)?;
        }
        if record.game.as_ref().is_some_and(is_alive) || !self.me3_left(record).await?.is_empty() {
            return Err(Error::new(
                "LAUNCHER_STILL_RUNNING",
                "Игра или ME3 этой сессии ещё работает",
                record.id,
                "Дождитесь завершения и повторите восстановление или попросите Runekeeper закрыть их",
            ));
        }
        if let Some(game) = &placed {
            proxy::restore(&self.db, record.id, game).await?;
        }
        Ok(())
    }

    async fn finish(
        &self,
        record: &mut SessionRecord,
        status: Status,
        code: Option<&str>,
        observe: Observer<'_>,
    ) -> Result<()> {
        if status.is_finished()
            && let Err(e) = self.release(record).await
        {
            record.status = Status::RecoveryRequired;
            record.error_code = Some(e.code.to_owned());
            self.save(record, observe).await?;
            return Err(e);
        }
        record.status = status;
        record.error_code = code.map(str::to_owned);
        record.ended_at = status.is_finished().then(now);
        self.save(record, observe).await
    }
}

/// Возраст запуска по часам системы: монотонные часы не переживают падение лаунчера.
trait LaunchAge {
    fn launch_age(&self) -> Duration;
}

impl LaunchAge for SessionRecord {
    fn launch_age(&self) -> Duration {
        let since = self.launched_at.unwrap_or(self.started_at);
        Duration::from_secs(now().saturating_sub(since).max(0) as u64)
    }
}

impl Session {
    pub fn record(&self) -> &SessionRecord {
        &self.record
    }

    /// Ждёт появления игры, её закрытия и завершает сессию. Итог — `Completed`, `Failed` или
    /// `RecoveryRequired`. Процессы закрывает только по просьбе (`Launcher::close_game`) и после
    /// отсчёта у зависшей при выходе игры.
    pub async fn wait(mut self, observe: Observer<'_>) -> Result<SessionRecord> {
        let timing = self.launcher.timing;
        let began = Instant::now();
        let before = self.record.launch_age();
        let mut launcher_gone: Option<Instant> = None;
        let mut game_gone: Option<Instant> = None;
        let mut running_since = None;
        let mut closer = Closer::default();
        let mut hang = Hang::default();
        let mut unclaimed: Option<Instant> = None;
        let vanilla = self.launcher.is_vanilla(&self.record).await?;
        loop {
            tokio::time::sleep(timing.poll).await;
            if launcher_gone.is_none() && !self.launcher_alive() {
                launcher_gone = Some(Instant::now());
            }
            let seen = scan_game(&self.launcher.processes, &self.game, self.record.id).await?;
            self.read_closing(observe).await?;
            let closing = self.is_closing();
            // Свою игру узнаём по метке. Обычную запускает Steam, поэтому за ней только следим.
            let found = if vanilla { &seen.owned } else { &seen.ours };
            let lost = !self.record.game.as_ref().is_some_and(is_alive);
            if let Some(game) = found.first().filter(|_| lost) {
                self.record.game = Some(game.clone());
                self.record.status = Status::Running;
                running_since.get_or_insert_with(Instant::now);
                self.launcher.save(&self.record, observe).await?;
                continue;
            }
            if closing {
                // Сначала игра, затем ME3. Остальное не трогаем, даже если папка и prefix те же.
                let mut targets = seen.ours.clone();
                if targets.is_empty() {
                    targets = self.me3_left().await?;
                }
                if !targets.is_empty() {
                    unclaimed = None;
                    if closer.press(&targets, timing.close_grace) {
                        let code = Some("GAME_CLOSE_FAILED");
                        self.end(Status::RecoveryRequired, code, observe).await?;
                        return Ok(self.record);
                    }
                    continue;
                }
            }
            if self.record.status == Status::Starting {
                let failed = (self.record.exit_code.is_some_and(|code| code != 0)
                    || closer.is_used())
                    && launcher_gone.is_some_and(|at| at.elapsed() >= timing.settle);
                let expired = before + began.elapsed() >= timing.start_timeout;
                if !failed && !expired {
                    continue;
                }
                let left = launcher_gone.is_none() || !self.me3_left().await?.is_empty();
                if left && !expired {
                    continue;
                }
                let code = match (left, failed) {
                    _ if seen.uncertain => Err("GAME_STATE_UNKNOWN"),
                    (true, _) => Err("GAME_START_TIMEOUT"),
                    _ if !seen.owned.is_empty() => Err("GAME_RUNNING_UNCONFIRMED"),
                    (_, true) => Ok("LAUNCHER_FAILED"),
                    _ => Ok("GAME_NOT_STARTED"),
                };
                match code {
                    Ok(code) => self.fail(code, observe).await?,
                    Err(code) => {
                        self.end(Status::RecoveryRequired, Some(code), observe)
                            .await?;
                    }
                }
                return Ok(self.record);
            }
            let alive = !seen.owned.is_empty()
                || seen.uncertain
                || self.record.game.as_ref().is_some_and(is_alive);
            if alive {
                game_gone = None;
                if !closing {
                    self.watch_hang(&mut hang, &seen).await?;
                    continue;
                }
                // Своего больше нет, а игра работает: чья она, не доказано.
                if unclaimed.get_or_insert_with(Instant::now).elapsed() < timing.settle {
                    continue;
                }
                let code = if seen.uncertain {
                    "GAME_STATE_UNKNOWN"
                } else {
                    "GAME_RUNNING_UNCONFIRMED"
                };
                self.end(Status::RecoveryRequired, Some(code), observe)
                    .await?;
                return Ok(self.record);
            }
            unclaimed = None;
            let gone = game_gone.get_or_insert_with(Instant::now).elapsed();
            if gone >= timing.settle {
                // ME3 и Proton могут дорабатывать после игры, а завершать сессию можно только после них.
                if gone < timing.start_timeout && !self.me3_left().await?.is_empty() {
                    continue;
                }
                if let (Some(start), Some(stop)) = (running_since, game_gone) {
                    log::game_exit(
                        &self.launcher.workspace,
                        &self.record,
                        stop.duration_since(start),
                    );
                }
                self.clean(observe).await?;
                return Ok(self.record);
            }
        }
    }

    /// Запоминает код выхода. Выход лаунчера ME3 сам по себе ничего не говорит об игре.
    fn launcher_alive(&mut self) -> bool {
        let Some(child) = &mut self.child else {
            return self.record.launcher.as_ref().is_some_and(is_alive);
        };
        match child.try_wait() {
            Ok(None) => true,
            Ok(Some(status)) => {
                // Убитый сигналом процесс кода не имеет. Записываем как оболочка: 128 + номер.
                #[cfg(unix)]
                let signal =
                    std::os::unix::process::ExitStatusExt::signal(&status).map(|s| 128 + s);
                #[cfg(not(unix))]
                let signal = None;
                self.record.exit_code = status.code().or(signal);
                false
            }
            Err(_) => false,
        }
    }

    /// Игра закрыта: копия сейва, журнал, итог. Повторяется с начала после любого сбоя.
    async fn clean(&mut self, observe: Observer<'_>) -> Result<()> {
        if !self.me3_left().await?.is_empty() {
            let code = Some("LAUNCHER_STILL_RUNNING");
            return self.end(Status::RecoveryRequired, code, observe).await;
        }
        self.record.status = Status::Cleaning;
        self.record.error_code = None;
        self.launcher.save(&self.record, observe).await?;
        let restored = self.launcher.release(&self.record).await;
        let backup = self.backup_after().await;
        if let Err(e) = restored {
            self.record.backup_after = backup.ok().flatten();
            return self
                .end(Status::RecoveryRequired, Some(e.code), observe)
                .await;
        }
        match backup {
            Ok(id) => self.record.backup_after = id,
            Err(e) => {
                return self
                    .end(Status::RecoveryRequired, Some(e.code), observe)
                    .await;
            }
        }
        let crashed = self.record.exit_code.is_some_and(|code| code != 0);
        if crashed {
            self.fail("GAME_CRASHED", observe).await
        } else {
            let code = self.is_closing().then_some(CLOSED);
            self.end(Status::Completed, code, observe).await
        }
    }

    /// Неудача, если игру не закрыл сам лаунчер: тогда код выхода говорит только о сигнале.
    async fn fail(&mut self, code: &str, observe: Observer<'_>) -> Result<()> {
        if self.is_closing() {
            return self.end(Status::Completed, Some(CLOSED), observe).await;
        }
        self.end(Status::Failed, Some(code), observe).await
    }

    async fn end(
        &mut self,
        status: Status,
        code: Option<&str>,
        observe: Observer<'_>,
    ) -> Result<()> {
        // Пока лаунчер ME3 может писать в файл, вывод остаётся на месте.
        if status.is_finished() {
            let redactor = self.redactor().await?;
            let seen = log::harvest(&self.launcher.workspace, &self.record, &redactor);
            let cause = if code == Some(CLOSED) {
                None
            } else if seen.exception && self.record.game.is_some() {
                Some("WINE_UNHANDLED_EXCEPTION")
            } else if seen.script_crash && code == Some("LAUNCHER_FAILED") {
                Some("RUNNER_SCRIPT_FAILED")
            } else {
                None
            };
            if let Some(cause) = cause {
                return self
                    .launcher
                    .finish(&mut self.record, Status::Failed, Some(cause), observe)
                    .await;
            }
        }
        self.launcher
            .finish(&mut self.record, status, code, observe)
            .await
    }

    async fn backup_after(&self) -> Result<Option<Uuid>> {
        let Some(wanted) = &self.record.account_ref else {
            return Ok(None);
        };
        let launcher = &self.launcher;
        let profile = launcher.db.profile(self.record.profile_id).await?;
        let account = self
            .accounts(&profile)
            .await?
            .into_iter()
            .find(|a| a.account_ref.as_str() == wanted)
            .ok_or_else(|| {
                Error::new(
                    "ACCOUNT_NOT_FOUND",
                    "Папка аккаунта этой сессии не найдена",
                    wanted,
                    "Подключите диск с prefix игры и повторите восстановление",
                )
            })?;
        let steam_dir = self
            .runtime(&profile)
            .await?
            .and_then(|runtime| runtime.steam_dir);
        let saves = SaveManager::with_sync_checker(
            &launcher.workspace,
            &launcher.db,
            launcher.process_checker(),
            FsSyncChecker::with_steam_dir(steam_dir),
        );
        Ok(saves
            .backup_if_changed(&self.game, &profile, &account, false)
            .await?
            .map(|b| b.id))
    }

    async fn runtime(&self, profile: &Profile) -> Result<Option<Runtime>> {
        let runtimes = self.launcher.db.runtimes().await?;
        Ok(runtimes.into_iter().find(|r| r.id == profile.runtime_id))
    }

    async fn accounts(&self, profile: &Profile) -> Result<Vec<SaveAccountCandidate>> {
        let Some(runtime) = self.runtime(profile).await? else {
            return Ok(vec![]);
        };
        let launcher = &self.launcher;
        let place = SaveLocation::from_runtime(&runtime, None)?;
        Ok(SaveManager::with_sync_checker(
            &launcher.workspace,
            &launcher.db,
            launcher.process_checker(),
            FsSyncChecker::with_steam_dir(runtime.steam_dir.clone()),
        )
        .discover(&place)?
        .candidates)
    }

    async fn redactor(&self) -> Result<log::Redactor> {
        let mut hide = log::Redactor::default();
        let profile = self.launcher.db.profile(self.record.profile_id).await?;
        // Без списка аккаунтов остаётся общее правило для SteamID.
        for account in self.accounts(&profile).await.unwrap_or_default() {
            if let Some(name) = account.save_dir().file_name() {
                hide.hide(&name.to_string_lossy(), account.account_ref.as_str());
            }
        }
        let mut hide_path = |path: &Path, label| hide.hide(&path.to_string_lossy(), label);
        hide_path(&self.game.game_root, "<game>");
        hide_path(&self.launcher.workspace.locations().data, "<data>");
        hide_path(&self.launcher.workspace.locations().library, "<library>");
        if let Some(runtime) = self.runtime(&profile).await? {
            if let Some(path) = &runtime.runner_path {
                hide_path(path, "<runner>");
            }
            if let Some(path) = &runtime.prefix_path {
                hide_path(path, "<prefix>");
            }
            if let Some(path) = &runtime.steam_dir {
                hide_path(path, "<steam>");
            }
        }
        if let Some(home) = std::env::home_dir() {
            hide_path(&home, "<home>");
            if let Some(name) = home.file_name() {
                hide_path(Path::new(name), "<user>");
            }
        }
        Ok(hide)
    }

    fn recovered(self) -> Recovered {
        if self.record.status.is_finished() {
            return Recovered::Finished(self.record);
        }
        let code = self.record.error_code.clone().unwrap_or_default();
        Recovered::Unresolved(
            self.record,
            Error::new(
                "RECOVERY_REQUIRED",
                "Игра закрыта, но завершить сессию не удалось",
                code,
                "Устраните причину и повторите восстановление",
            ),
        )
    }
}

fn session_lock_file(workspace: &Workspace, installation_id: Uuid) -> Result<File> {
    let dir = workspace.locations().data.join("locks");
    let path = dir.join(format!("session-{installation_id}.lock"));
    fs::create_dir_all(dir)
        .and_then(|()| File::create(path))
        .map_err(|e| session_io("Не удалось открыть блокировку сессии", &e))
}

/// `None`, если сессию этой установки ведёт другой процесс или другое значение `Session`.
fn lock_session(workspace: &Workspace, installation_id: Uuid) -> Result<Option<SessionLock>> {
    let file = session_lock_file(workspace, installation_id)?;
    // `session_is_locked` берёт общую блокировку на мгновение, поэтому одна неудача ничего не значит.
    for _ in 0..10 {
        match file.try_lock() {
            Ok(()) => return Ok(Some(SessionLock(file))),
            Err(TryLockError::WouldBlock) => std::thread::sleep(Duration::from_millis(5)),
            Err(TryLockError::Error(e)) => {
                return Err(session_io("Ошибка блокировки сессии", &e));
            }
        }
    }
    Ok(None)
}

fn session_is_locked(workspace: &Workspace, installation_id: Uuid) -> Result<bool> {
    match session_lock_file(workspace, installation_id)?.try_lock_shared() {
        Ok(()) => Ok(false),
        Err(TryLockError::WouldBlock) => Ok(true),
        Err(TryLockError::Error(e)) => Err(session_io("Ошибка блокировки сессии", &e)),
    }
}

fn session_active(installation_id: Uuid) -> Error {
    Error::new(
        "SESSION_ACTIVE",
        "Игра уже запускается или работает",
        installation_id,
        "Дождитесь завершения текущей сессии",
    )
}

fn session_unfinished(old: &SessionRecord) -> Error {
    Error::new(
        "SESSION_UNFINISHED",
        "Прошлая сессия не завершена",
        format!("{}: {}", old.id, old.status.as_str()),
        "Выполните восстановление сессии",
    )
}

fn start_timeout_error(id: Uuid) -> Error {
    Error::new(
        "GAME_START_TIMEOUT",
        "ME3 работает, но игра не появилась",
        id,
        "Закройте окна ME3 и Proton, затем повторите восстановление",
    )
}

fn session_io(message: &'static str, error: &io::Error) -> Error {
    match error.kind() {
        io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded => Error::new(
            "DISK_FULL",
            "Недостаточно места на диске",
            error.kind(),
            "Освободите место и повторите",
        ),
        _ => Error::new(
            "SESSION_IO_ERROR",
            message,
            error.kind(),
            "Проверьте права доступа к папке приложения и повторите",
        ),
    }
}

/// Профиль ME3 никогда не бывает записан наполовину.
fn write_atomic(path: &Path, text: &str) -> Result<()> {
    let temp = path.with_extension("me3.tmp");
    let write = || -> io::Result<()> {
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir)?;
        }
        let mut file = File::create(&temp)?;
        file.write_all(text.as_bytes())?;
        file.sync_all()?;
        fs::rename(&temp, path)
    };
    write().map_err(|e| session_io("Не удалось записать профиль ME3", &e))
}

/// Без оболочки: аргументы передаются списком. Своя группа процессов, чтобы Ctrl+C в терминале
/// лаунчера не закрыл игру. Для Wine передаём выбранный префикс (ADR 0005).
fn spawn(plan: &SessionPlan, session: Uuid, output: &Path) -> Result<Child> {
    let start = || -> io::Result<Child> {
        let out = log::create_raw(output)?;
        let mut command = er_platform::host_command(&plan.program);
        if plan.env_overrides.contains_key("STEAM_COMPAT_DATA_PATH") {
            // Чужой AppID и параметры другого префикса не должны влиять на Proton.
            for key in std::env::vars_os().map(|(k, _)| k) {
                if key.to_string_lossy().starts_with("STEAM_COMPAT_")
                    || matches!(
                        key.to_str(),
                        Some("SteamAppId" | "SteamGameId" | "SteamOverlayGameId" | "WINEPREFIX")
                    )
                {
                    command.env_remove(key);
                }
            }
        }
        command
            .args(&plan.argv)
            .envs(&plan.env_overrides)
            .env_remove(SESSION_ENV)
            .current_dir(&plan.cwd)
            .stdin(Stdio::null())
            .stderr(out.try_clone()?)
            .stdout(out);
        // Steam передал бы метку всему, что человек откроет из него позже.
        if plan.mode != ProfileMode::Vanilla {
            command.env(SESSION_ENV, session.to_string());
        }
        #[cfg(unix)]
        std::os::unix::process::CommandExt::process_group(&mut command, 0);
        command.spawn()
    };
    start().map_err(|e| {
        let _ = fs::remove_file(output);
        let _ = output.parent().map(fs::remove_dir);
        Error::new(
            "LAUNCHER_SPAWN_FAILED",
            "Не удалось запустить программу запуска",
            e.kind(),
            "Проверьте установку ME3 и Steam",
        )
    })
}

async fn scan_game(
    processes: &Arc<dyn ProcessSource>,
    game: &GameInstallation,
    session: Uuid,
) -> Result<Scan> {
    let (processes, root, exe) = (
        processes.clone(),
        game.game_root.clone(),
        game.exe_path.clone(),
    );
    blocking(move || Ok(scan(processes.as_ref(), &root, &exe, Some(session)))).await
}

async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T> + Send + 'static,
) -> Result<T> {
    tokio::task::spawn_blocking(work).await.unwrap_or_else(|e| {
        Err(Error::new(
            "SESSION_TASK_FAILED",
            "Проверка сессии прервана внутренней ошибкой",
            e,
            "Повторите действие",
        ))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use er_storage::Locations;

    #[test]
    fn inherited_session_lock_descriptor_does_not_block_next_session() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let ws = Workspace::open(Locations {
            data: root.join("data"),
            config: root.join("config"),
            cache: root.join("cache"),
            library: root.join("data"),
        })
        .unwrap();
        let id = Uuid::new_v4();
        let lock = lock_session(&ws, id).unwrap().unwrap();
        let _inherited = lock.0.try_clone().unwrap();
        drop(lock);
        assert!(lock_session(&ws, id).unwrap().is_some());
    }
}
