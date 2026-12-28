//! Safe mode раздела 10: диагностическая копия профиля и ход поиска. Основной профиль только читается.
use er_core::{
    Error, Profile, ProfileMode, Result, now,
    search::{Outcome, Search, Step, Trial, Verdict},
};
use serde::Serialize;
use sqlx::{Sqlite, Transaction, sqlite::SqliteRow};
use uuid::Uuid;

use crate::{
    Storage,
    db::{db_error, find_profile, get, json, not_found, write_profile},
    profiles::{active_mods, game_version, library},
};

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SafeModeRun {
    pub id: Uuid,
    /// `None`, если основной профиль удалён.
    pub source_profile_id: Option<Uuid>,
    /// Этот профиль передаётся в `Launcher::preflight` и `Launcher::start`.
    pub copy_profile_id: Uuid,
    /// Уборка начата. Запускать и оценивать больше нельзя, нужно завершить уборку.
    pub closing: bool,
    /// Что проверить сейчас. Состав копии уже соответствует этому шагу.
    pub step: Option<Step>,
    pub outcome: Option<Outcome>,
    pub trials: Vec<Trial>,
    pub created_at: i64,
}

impl Storage {
    /// Создаёт копию профиля и начинает поиск одной транзакцией. Состав копии — первый шаг.
    pub async fn start_safe_mode(&self, source_id: Uuid) -> Result<SafeModeRun> {
        let mut tx = self.write().await?;
        let source = find_profile(&mut tx, source_id).await?;
        // У копии Vanilla был бы настоящий ER0000.sl2, а не тестовый сейв.
        if source.mode == ProfileMode::Vanilla {
            return Err(Error::new(
                "SAFE_MODE_UNAVAILABLE",
                "Для профиля Vanilla проверка модов не нужна",
                source_id,
                "Выберите профиль с модами",
            ));
        }
        let taken: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM safe_mode_runs
             WHERE source_profile_id = ?1 OR copy_profile_id = ?1)",
        )
        .bind(source_id)
        .fetch_one(&mut *tx)
        .await
        .map_err(db_error)?;
        if taken {
            return Err(Error::new(
                "SAFE_MODE_ACTIVE",
                "Проверка этого профиля уже начата",
                source_id,
                "Продолжите её или завершите",
            ));
        }
        let mods = active_mods(&library(&mut tx).await?, &source);
        let game = game_version(&mut tx, source.installation_id).await?;
        let base = source.overhaul.map(|b| b.mod_id);
        let search = Search::new(&mods, base, game.as_deref())?;

        let id = Uuid::new_v4();
        let mut copy = source;
        copy.id = Uuid::new_v4();
        copy.name = format!("Диагностика {}: {}", &id.to_string()[..8], copy.name);
        write_profile(&mut tx, &copy).await?;
        sqlx::query(
            "INSERT INTO safe_mode_runs
                (id, source_profile_id, copy_profile_id, state_json, created_at)
             VALUES (?, ?, ?, ?, ?)",
        )
        .bind(id)
        .bind(source_id)
        .bind(copy.id)
        .bind(state(&search))
        .bind(now())
        .execute(&mut *tx)
        .await
        .map_err(db_error)?;
        let run = find(&mut tx, id).await?.0;
        tx.commit().await.map_err(db_error)?;
        Ok(run)
    }

    pub async fn safe_mode_run(&self, id: Uuid) -> Result<SafeModeRun> {
        let mut tx = self.pool.begin().await.map_err(db_error)?;
        Ok(find(&mut tx, id).await?.0)
    }

    pub async fn safe_mode_runs(&self) -> Result<Vec<SafeModeRun>> {
        sqlx::query("SELECT * FROM safe_mode_runs ORDER BY created_at, rowid")
            .fetch_all(&self.pool)
            .await
            .map_err(db_error)?
            .iter()
            .map(|row| Ok(decode(row)?.0))
            .collect()
    }

    /// Следующим шагом отключить группу модов и всех, кому она нужна. Пустая группа возвращает
    /// обычный порядок поиска.
    pub async fn set_safe_mode_group(&self, id: Uuid, disable: &[Uuid]) -> Result<SafeModeRun> {
        let mut tx = self.write().await?;
        let (run, mut search) = open(&mut tx, id).await?;
        search.disable_group(disable)?;
        self.advance(tx, run, search).await
    }

    /// Записывает оценку последнего запуска копии и готовит следующий шаг.
    pub async fn rate_safe_mode(&self, id: Uuid, verdict: Verdict) -> Result<SafeModeRun> {
        let mut tx = self.write().await?;
        let (run, mut search) = open(&mut tx, id).await?;
        let rated = unrated(&mut tx, &run).await?;
        // Законченному поиску ответит `record`.
        if rated.is_none() && run.step.is_some() {
            return Err(Error::new(
                "SAFE_MODE_NOT_LAUNCHED",
                "Этот шаг ещё не запускали",
                id,
                "Запустите проверку, закройте игру и оцените результат",
            ));
        }
        search.record(verdict, rated.unwrap_or_default())?;
        self.advance(tx, run, search).await
    }

    /// Можно ли оценить текущий шаг: он запущен, и сессия закончилась.
    pub async fn safe_mode_launched(&self, id: Uuid) -> Result<bool> {
        let mut tx = self.pool.begin().await.map_err(db_error)?;
        let (run, _) = find(&mut tx, id).await?;
        match unrated(&mut tx, &run).await {
            Err(e) if e.code == "SESSION_UNFINISHED" => Ok(false),
            found => Ok(found?.is_some()),
        }
    }

    /// Сохраняет поиск и состав копии вместе: по отдельности они не меняются.
    async fn advance(
        &self,
        mut tx: Transaction<'static, Sqlite>,
        run: SafeModeRun,
        search: Search,
    ) -> Result<SafeModeRun> {
        sqlx::query("UPDATE safe_mode_runs SET state_json = ? WHERE id = ?")
            .bind(state(&search))
            .bind(run.id)
            .execute(&mut *tx)
            .await
            .map_err(db_error)?;
        // Без нового шага тоже пишем: это не даёт менять ответ посреди сессии.
        let mut copy = find_profile(&mut tx, run.copy_profile_id).await?;
        if let Some(step) = search.step() {
            for item in &mut copy.mods {
                item.enabled = step.enabled.contains(&item.mod_id);
            }
        }
        write_profile(&mut tx, &copy).await?;
        let run = find(&mut tx, run.id).await?.0;
        tx.commit().await.map_err(db_error)?;
        Ok(run)
    }

    /// Проверка, которой принадлежит эта копия.
    pub async fn safe_mode_by_copy(&self, copy_id: Uuid) -> Result<Option<SafeModeRun>> {
        sqlx::query("SELECT * FROM safe_mode_runs WHERE copy_profile_id = ?")
            .bind(copy_id)
            .fetch_optional(&self.pool)
            .await
            .map_err(db_error)?
            .map(|row| Ok(decode(&row)?.0))
            .transpose()
    }

    /// Журнал уборки: вызывать до удаления сейва и файлов копии.
    pub async fn close_safe_mode(&self, id: Uuid) -> Result<()> {
        let mut tx = self.write().await?;
        let (run, _) = find(&mut tx, id).await?;
        let busy: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM launch_sessions
             WHERE profile_id = ? AND status NOT IN ('completed', 'failed'))",
        )
        .bind(run.copy_profile_id)
        .fetch_one(&mut *tx)
        .await
        .map_err(db_error)?;
        if busy {
            return Err(Error::new(
                "SESSION_UNFINISHED",
                "Проверочный запуск ещё не завершён",
                id,
                "Закройте игру и дождитесь завершения сессии или выполните восстановление",
            ));
        }
        sqlx::query("UPDATE safe_mode_runs SET closing = 1 WHERE id = ?")
            .bind(id)
            .execute(&mut *tx)
            .await
            .map_err(db_error)?;
        tx.commit().await.map_err(db_error)
    }

    /// Последний шаг уборки: копия, её снапшоты, сессии и сама проверка исчезают вместе.
    pub async fn delete_safe_mode(&self, id: Uuid) -> Result<()> {
        let mut tx = self.write().await?;
        let (run, _) = find(&mut tx, id).await?;
        if !run.closing {
            return Err(Error::new(
                "SAFE_MODE_ACTIVE",
                "Проверка ещё не завершена",
                id,
                "Сначала завершите проверку",
            ));
        }
        for (sql, id) in [
            ("DELETE FROM safe_mode_runs WHERE id = ?", id),
            ("DELETE FROM profiles WHERE id = ?", run.copy_profile_id),
        ] {
            sqlx::query(sql)
                .bind(id)
                .execute(&mut *tx)
                .await
                .map_err(db_error)?;
        }
        tx.commit().await.map_err(db_error)
    }
}

fn enabled(profile: &Profile) -> impl Iterator<Item = Uuid> {
    let ids: std::collections::BTreeSet<_> = profile
        .mods
        .iter()
        .filter(|m| m.enabled)
        .map(|m| m.mod_id)
        .collect();
    ids.into_iter()
}

fn state(search: &Search) -> String {
    serde_json::to_string(search).expect("в поиске только UUID и перечисления")
}

async fn find(tx: &mut Transaction<'_, Sqlite>, id: Uuid) -> Result<(SafeModeRun, Search)> {
    let row = sqlx::query("SELECT * FROM safe_mode_runs WHERE id = ?")
        .bind(id)
        .fetch_optional(&mut **tx)
        .await
        .map_err(db_error)?
        .ok_or_else(|| not_found(id))?;
    decode(&row)
}

/// Законченный и ещё не оценённый запуск текущего шага. Состав копии меняется только вместе с шагом
/// и не во время сессии, поэтому к шагу относится последний запуск с тем же набором.
async fn unrated(tx: &mut Transaction<'_, Sqlite>, run: &SafeModeRun) -> Result<Option<Uuid>> {
    let last = sqlx::query(
        "SELECT s.id, s.status, p.manifest_json FROM launch_sessions s
         JOIN profile_snapshots p ON p.id = s.snapshot_id
         WHERE s.profile_id = ? AND s.launched_at IS NOT NULL
            AND ifnull(s.error_code, '') <> 'LAUNCHER_SPAWN_FAILED'
         ORDER BY s.started_at DESC, s.rowid DESC LIMIT 1",
    )
    .bind(run.copy_profile_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(db_error)?;
    let Some(row) = &last else { return Ok(None) };
    let session: Uuid = get(row, "id")?;
    if !matches!(get::<&str>(row, "status")?, "completed" | "failed") {
        return Err(Error::new(
            "SESSION_UNFINISHED",
            "Проверочный запуск ещё не завершён",
            session,
            "Закройте игру и дождитесь завершения сессии",
        ));
    }
    let tested: er_core::SnapshotManifest = json(row, "manifest_json")?;
    let same = run
        .step
        .as_ref()
        .is_some_and(|step| enabled(&tested.profile).eq(step.enabled.iter().copied()));
    Ok((same && run.trials.iter().all(|t| t.session_id != session)).then_some(session))
}

async fn open(tx: &mut Transaction<'_, Sqlite>, id: Uuid) -> Result<(SafeModeRun, Search)> {
    let found = find(tx, id).await?;
    if found.0.closing {
        return Err(closing_error(id));
    }
    Ok(found)
}

/// Копия уже убирается: её нельзя ни запускать, ни менять.
pub fn closing_error(id: Uuid) -> Error {
    Error::new(
        "SAFE_MODE_CLOSING",
        "Проверка завершается, её копия убирается",
        id,
        "Повторите завершение проверки",
    )
}

fn decode(row: &SqliteRow) -> Result<(SafeModeRun, Search)> {
    let search: Search = json(row, "state_json")?;
    let run = SafeModeRun {
        id: get(row, "id")?,
        source_profile_id: get(row, "source_profile_id")?,
        copy_profile_id: get(row, "copy_profile_id")?,
        closing: get(row, "closing")?,
        step: search.step(),
        outcome: search.outcome(),
        trials: search.trials().to_vec(),
        created_at: get(row, "created_at")?,
    };
    Ok((run, search))
}
