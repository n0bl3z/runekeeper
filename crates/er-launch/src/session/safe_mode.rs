//! Safe mode раздела 10: создание копии и её уборка. Шаги и ответы ведёт `Storage`, запускает
//! копию обычный `Launcher::start` со всеми проверками.
use er_core::{Error, GameInstallation, Profile, Result, Runtime};
use er_storage::{SafeModeRun, remove_dir_bounded};
use uuid::Uuid;

use super::{Launcher, blocking, lock_session, session_active};
use crate::saves::{GameProcessChecker, GameProcessState, SaveLocation, SaveManager};

impl Launcher {
    /// Начинает проверку профиля в отдельной копии. Игру не запускает.
    pub async fn start_safe_mode(&self, source_id: Uuid) -> Result<SafeModeRun> {
        let run = self.db.start_safe_mode(source_id).await?;
        let copy = self.db.profile(run.copy_profile_id).await?;
        if copy.overhaul.is_some() && copy.settings.get("managed").is_some() {
            let (workspace, source) = (self.workspace.clone(), self.db.profile(source_id).await?);
            let copied =
                blocking(move || super::versions::copy_configs(&workspace, &source, &copy, false));
            if let Err(e) = copied.await {
                self.finish_safe_mode(run.id, false).await?;
                return Err(e);
            }
        }
        Ok(run)
    }

    /// Завершает или отменяет проверку: удаляет тестовый сейв, его незакреплённые копии, файлы и
    /// запись диагностического профиля. Основной профиль не трогает. После сбоя повторить вызов.
    ///
    /// `leave_save` — решение пользователя закончить без удаления сейва, если папка prefix
    /// больше недоступна. Без него такая уборка остаётся незавершённой.
    pub async fn finish_safe_mode(&self, id: Uuid, leave_save: bool) -> Result<()> {
        let run = self.db.safe_mode_run(id).await?;
        let copy = self.db.profile(run.copy_profile_id).await?;
        let _lock = lock_session(&self.workspace, copy.installation_id)?
            .ok_or_else(|| session_active(copy.installation_id))?;
        let game = self.installation(copy.installation_id).await?;
        if self.process_checker().check_game_process(&game)? != GameProcessState::NotRunning {
            return Err(Error::new(
                "GAME_RUNNING",
                "Проверку нельзя завершить, пока работает игра",
                game.id,
                "Закройте Elden Ring и повторите",
            ));
        }
        self.db.close_safe_mode(id).await?;

        match self.remove_test_saves(&game, &copy).await {
            Err(e) if !leave_save => return Err(e),
            _ => {}
        }
        let saves = SaveManager::new(&self.workspace, &self.db, self.process_checker());
        let backups = saves.plan_retention(copy.id, 0).await?;
        saves.apply_retention(&backups).await?;
        let mut dir = self.workspace.profile_dir(copy.id);
        // Копию сейва, которую пользователь закрепил сам, оставляем вместе с её записью.
        if !self.db.save_backups(copy.id).await?.is_empty() {
            dir.push("generated");
        }
        let profiles = self.workspace.locations().data.join("profiles");
        blocking(move || remove_dir_bounded(&dir, &profiles)).await?;
        self.db.delete_safe_mode(id).await
    }

    /// Доводит до конца прерванную уборку. Вызывать при старте после `recover`. Возвращает причины,
    /// по которым уборка не закончена. Начатые проверки не трогает: их продолжает пользователь.
    pub async fn recover_safe_mode(&self) -> Result<Vec<Error>> {
        let mut failed = Vec::new();
        for run in self.db.safe_mode_runs().await? {
            if run.closing
                && let Err(e) = self.finish_safe_mode(run.id, false).await
            {
                failed.push(e);
            }
        }
        Ok(failed)
    }

    async fn remove_test_saves(&self, game: &GameInstallation, copy: &Profile) -> Result<()> {
        let sessions = self.db.sessions(copy.id).await?;
        if !sessions
            .iter()
            .any(|s| s.account_ref.is_some() || s.launched_at.is_some())
        {
            return Ok(()); // До сейва дело не дошло.
        }
        let runtimes = self.db.runtimes().await?;
        let runtime: &Runtime = runtimes
            .iter()
            .find(|r| r.id == copy.runtime_id)
            .ok_or_else(|| save_unavailable(copy.id))?;
        let saves = SaveManager::new(&self.workspace, &self.db, self.process_checker());
        let place = SaveLocation::from_runtime(runtime, None)?;
        let report = saves.discover(&place)?;
        if report
            .warnings
            .iter()
            .any(|w| matches!(w.code, "SAVE_DIR_UNREADABLE" | "SAVE_SYMLINK_SKIPPED"))
        {
            return Err(save_unavailable(copy.id));
        }
        let accounts = report.candidates;
        let used = sessions.iter().filter_map(|s| s.account_ref.as_deref());
        for wanted in used {
            if !accounts.iter().any(|a| a.account_ref.as_str() == wanted) {
                return Err(save_unavailable(wanted));
            }
        }
        // Игра могла создать папку аккаунта сама, поэтому смотрим все. Имя файла есть только у копии.
        accounts
            .iter()
            .try_for_each(|account| saves.remove_test_save(game, copy, account))
    }
}

fn save_unavailable(detail: impl ToString) -> Error {
    Error::new(
        "SAFE_MODE_SAVE_UNAVAILABLE",
        "Папка с тестовым сейвом недоступна, удалить его не удалось",
        detail,
        "Подключите диск с prefix игры и повторите или завершите проверку, оставив этот файл",
    )
}
