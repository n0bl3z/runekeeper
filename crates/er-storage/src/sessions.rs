//! Сессии запуска: журнал состояний раздела 6.2.
use std::str::FromStr;

use er_core::{Error, Result};
use serde::{Deserialize, Serialize};
use sqlx::sqlite::SqliteRow;
use uuid::Uuid;

use crate::{
    Storage,
    db::{bad_data, db_error, get, not_found, parse},
};

/// Состояния раздела 6.2. `Idle` — это отсутствие незавершённой сессии.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionStatus {
    Preflight,
    PlanReady,
    Preparing,
    /// Записывается до старта процесса: после падения запуск мог состояться.
    Starting,
    Running,
    Cleaning,
    Completed,
    RecoveryRequired,
    Failed,
}

impl SessionStatus {
    const ALL: [(Self, &'static str); 9] = [
        (Self::Preflight, "preflight"),
        (Self::PlanReady, "plan_ready"),
        (Self::Preparing, "preparing"),
        (Self::Starting, "starting"),
        (Self::Running, "running"),
        (Self::Cleaning, "cleaning"),
        (Self::Completed, "completed"),
        (Self::RecoveryRequired, "recovery_required"),
        (Self::Failed, "failed"),
    ];

    pub fn as_str(self) -> &'static str {
        Self::ALL[self as usize].1
    }

    pub fn is_finished(self) -> bool {
        matches!(self, Self::Completed | Self::Failed)
    }
}

impl FromStr for SessionStatus {
    type Err = Error;

    fn from_str(text: &str) -> Result<Self> {
        Self::ALL
            .iter()
            .find(|(_, name)| *name == text)
            .map(|(status, _)| *status)
            .ok_or_else(|| bad_data("status", text))
    }
}

/// Процесс, который не спутать с другим: PID повторяется, время старта внутри загрузки — нет.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProcessStamp {
    pub pid: u32,
    /// Такты от загрузки системы.
    pub start: u64,
    pub boot_id: String,
}

/// Что решено о закрытии игры из лаунчера.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CloseState {
    /// Окно игры исчезло, а процесс жив: идёт отсчёт до закрытия.
    Hung,
    /// Человек остановил отсчёт. Сам лаунчер эту игру больше не закроет.
    Kept,
    /// Игру нужно закрыть.
    Requested,
}

impl CloseState {
    fn as_str(self) -> &'static str {
        match self {
            Self::Hung => "hung",
            Self::Kept => "kept",
            Self::Requested => "requested",
        }
    }
}

impl FromStr for CloseState {
    type Err = Error;

    fn from_str(text: &str) -> Result<Self> {
        [Self::Hung, Self::Kept, Self::Requested]
            .into_iter()
            .find(|state| state.as_str() == text)
            .ok_or_else(|| bad_data("close_state", text))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Closing {
    pub state: CloseState,
    /// Для `Hung` — когда игра закроется сама, иначе — когда принято решение.
    pub at: i64,
}

/// Без путей и имени аккаунта: запись можно показывать и прикладывать к отчёту.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionRecord {
    pub id: Uuid,
    pub profile_id: Uuid,
    pub installation_id: Uuid,
    pub snapshot_id: Option<Uuid>,
    pub account_ref: Option<String>,
    pub status: SessionStatus,
    pub started_at: i64,
    pub launched_at: Option<i64>,
    pub ended_at: Option<i64>,
    pub error_code: Option<String>,
    /// Код выхода лаунчера ME3, а не игры.
    pub exit_code: Option<i32>,
    pub launcher: Option<ProcessStamp>,
    pub game: Option<ProcessStamp>,
    pub backup_before: Option<Uuid>,
    pub backup_after: Option<Uuid>,
    /// Среда из снимка. Хранится здесь, потому что снимок можно удалить.
    pub runtime_id: Option<Uuid>,
    /// Меняют только `request_close` и `move_close`: `update_session` его не записывает.
    pub closing: Option<Closing>,
}

impl Storage {
    /// `ALREADY_EXISTS`, если на установке есть незавершённая сессия.
    pub async fn add_session(&self, item: &SessionRecord) -> Result<()> {
        sqlx::query(
            "INSERT INTO launch_sessions (id, profile_id, installation_id, status, started_at)
             VALUES (?, ?, ?, ?, ?)",
        )
        .bind(item.id)
        .bind(item.profile_id)
        .bind(item.installation_id)
        .bind(item.status.as_str())
        .bind(item.started_at)
        .execute(&self.pool)
        .await
        .map_err(db_error)?;
        Ok(())
    }

    /// Записывает состояние незавершённой сессии. Завершённую не меняет: `NOT_FOUND`.
    pub async fn update_session(&self, item: &SessionRecord) -> Result<()> {
        let done = sqlx::query(
            "UPDATE launch_sessions SET snapshot_id = ?, account_ref = ?, status = ?,
                launched_at = ?, ended_at = ?, error_code = ?, exit_code = ?, launcher_json = ?,
                game_json = ?, backup_before = ?, backup_after = ?, runtime_id = ?
             WHERE id = ? AND status NOT IN ('completed', 'failed')",
        )
        .bind(item.snapshot_id)
        .bind(&item.account_ref)
        .bind(item.status.as_str())
        .bind(item.launched_at)
        .bind(item.ended_at)
        .bind(&item.error_code)
        .bind(item.exit_code)
        .bind(item.launcher.as_ref().map(stamp_json))
        .bind(item.game.as_ref().map(stamp_json))
        .bind(item.backup_before)
        .bind(item.backup_after)
        .bind(item.runtime_id)
        .bind(item.id)
        .execute(&self.pool)
        .await
        .map_err(db_error)?;
        if done.rows_affected() == 0 {
            return Err(not_found(item.id));
        }
        Ok(())
    }

    /// Просит закрыть игру. `false`, если в этом состоянии закрывать нечего.
    pub async fn request_close(&self, id: Uuid) -> Result<bool> {
        let done = sqlx::query(
            "UPDATE launch_sessions SET close_state = 'requested',
                close_at = CASE close_state WHEN 'requested' THEN close_at ELSE ? END
             WHERE id = ? AND status IN ('starting', 'running', 'recovery_required')",
        )
        .bind(er_core::now())
        .bind(id)
        .execute(&self.pool)
        .await
        .map_err(db_error)?;
        Ok(done.rows_affected() > 0)
    }

    /// Меняет решение, только если оно всё ещё `from`: человек и отсчёт могут сработать разом.
    pub async fn move_close(
        &self,
        id: Uuid,
        from: Option<CloseState>,
        to: Option<Closing>,
    ) -> Result<bool> {
        let done = sqlx::query(
            "UPDATE launch_sessions SET close_state = ?, close_at = ?
             WHERE id = ? AND close_state IS ? AND status NOT IN ('completed', 'failed')",
        )
        .bind(to.map(|c| c.state.as_str()))
        .bind(to.map(|c| c.at))
        .bind(id)
        .bind(from.map(CloseState::as_str))
        .execute(&self.pool)
        .await
        .map_err(db_error)?;
        Ok(done.rows_affected() > 0)
    }

    pub async fn session(&self, id: Uuid) -> Result<SessionRecord> {
        let row = sqlx::query("SELECT * FROM launch_sessions WHERE id = ?")
            .bind(id)
            .fetch_optional(&self.pool)
            .await
            .map_err(db_error)?
            .ok_or_else(|| not_found(id))?;
        decode(&row)
    }

    /// Сессии профиля от новых к старым.
    pub async fn sessions(&self, profile_id: Uuid) -> Result<Vec<SessionRecord>> {
        sqlx::query(
            "SELECT * FROM launch_sessions WHERE profile_id = ?
             ORDER BY started_at DESC, rowid DESC",
        )
        .bind(profile_id)
        .fetch_all(&self.pool)
        .await
        .map_err(db_error)?
        .iter()
        .map(decode)
        .collect()
    }

    pub async fn unfinished_sessions(&self) -> Result<Vec<SessionRecord>> {
        sqlx::query(
            "SELECT * FROM launch_sessions WHERE status NOT IN ('completed', 'failed')
             ORDER BY started_at, rowid",
        )
        .fetch_all(&self.pool)
        .await
        .map_err(db_error)?
        .iter()
        .map(decode)
        .collect()
    }
}

fn stamp_json(stamp: &ProcessStamp) -> String {
    serde_json::json!(stamp).to_string()
}

fn stamp(row: &SqliteRow, column: &str) -> Result<Option<ProcessStamp>> {
    get::<Option<&str>>(row, column)?
        .map(|text| serde_json::from_str(text).map_err(|e| bad_data(column, e)))
        .transpose()
}

fn decode(row: &SqliteRow) -> Result<SessionRecord> {
    Ok(SessionRecord {
        id: get(row, "id")?,
        profile_id: get(row, "profile_id")?,
        installation_id: get(row, "installation_id")?,
        snapshot_id: get(row, "snapshot_id")?,
        account_ref: get(row, "account_ref")?,
        status: parse(row, "status")?,
        started_at: get(row, "started_at")?,
        launched_at: get(row, "launched_at")?,
        ended_at: get(row, "ended_at")?,
        error_code: get(row, "error_code")?,
        exit_code: get(row, "exit_code")?,
        launcher: stamp(row, "launcher_json")?,
        game: stamp(row, "game_json")?,
        backup_before: get(row, "backup_before")?,
        backup_after: get(row, "backup_after")?,
        runtime_id: get(row, "runtime_id")?,
        closing: get::<Option<&str>>(row, "close_state")?
            .map(|text| {
                Ok::<_, Error>(Closing {
                    state: text.parse()?,
                    at: get(row, "close_at")?,
                })
            })
            .transpose()?,
    })
}
