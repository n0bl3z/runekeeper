//! Журнал действий ИИ-агента и запросы согласия. Процессы агента и окна видят их через общую БД.
use er_core::{Result, now};
use serde::Serialize;
use sqlx::Row;
use uuid::Uuid;

use crate::{
    Storage,
    db::{bad_data, db_error, not_found},
};

/// Сколько записей журнала хранится.
const MAX_LOG: i64 = 500;
/// Сколько секунд действуют план агента и запрос согласия на него.
pub const AGENT_PLAN_TTL: i64 = 15 * 60;

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct AgentEntry {
    pub id: i64,
    pub at: i64,
    pub tool: String,
    /// Профиль, мод или файл, к которому относится действие.
    pub subject: String,
    /// Код ошибки. `None` — действие удалось.
    pub code: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct AgentRequest {
    pub id: Uuid,
    pub title: String,
    /// Последствия и то, на что нужно согласие.
    pub details: Vec<String>,
}

impl Storage {
    /// `changed` — действие могло изменить данные, и окну нужно их перечитать.
    pub async fn log_agent(
        &self,
        tool: &str,
        subject: &str,
        code: Option<&str>,
        changed: bool,
    ) -> Result<()> {
        let mut tx = self.write().await?;
        sqlx::query(
            "INSERT INTO agent_log (at, tool, subject, code, changed) VALUES (?, ?, ?, ?, ?)",
        )
        .bind(now())
        .bind(tool)
        .bind(subject)
        .bind(code)
        .bind(changed)
        .execute(&mut *tx)
        .await
        .map_err(db_error)?;
        // Последнее изменение остаётся: по его номеру окно понимает, что видело его.
        sqlx::query(
            "DELETE FROM agent_log WHERE id <= (SELECT max(id) FROM agent_log) - ?
                AND id < (SELECT max(id) FROM agent_log WHERE changed)",
        )
        .bind(MAX_LOG)
        .execute(&mut *tx)
        .await
        .map_err(db_error)?;
        tx.commit().await.map_err(db_error)
    }

    /// От новых к старым.
    pub async fn agent_log(&self, limit: u32) -> Result<Vec<AgentEntry>> {
        let rows = sqlx::query(
            "SELECT id, at, tool, subject, code FROM agent_log ORDER BY id DESC LIMIT ?",
        )
        .bind(limit)
        .fetch_all(&self.pool)
        .await
        .map_err(db_error)?;
        let entry = |row: &sqlx::sqlite::SqliteRow| {
            Ok(AgentEntry {
                id: row.try_get("id")?,
                at: row.try_get("at")?,
                tool: row.try_get("tool")?,
                subject: row.try_get("subject")?,
                code: row.try_get("code")?,
            })
        };
        let entries: std::result::Result<_, sqlx::Error> = rows.iter().map(entry).collect();
        entries.map_err(db_error)
    }

    /// Номер последнего изменения, сделанного агентом. 0, если их не было.
    pub async fn last_agent_change(&self) -> Result<i64> {
        sqlx::query_scalar("SELECT coalesce(max(id), 0) FROM agent_log WHERE changed")
            .fetch_one(&self.pool)
            .await
            .map_err(db_error)
    }

    /// Просит согласия человека и убирает просроченные запросы. Повтор ответа не меняет.
    pub async fn ask_human(&self, item: &AgentRequest) -> Result<()> {
        let mut tx = self.write().await?;
        sqlx::query("DELETE FROM agent_requests WHERE created_at < ?")
            .bind(now() - AGENT_PLAN_TTL)
            .execute(&mut *tx)
            .await
            .map_err(db_error)?;
        sqlx::query(
            "INSERT INTO agent_requests (id, created_at, title, details_json) VALUES (?, ?, ?, ?)
             ON CONFLICT (id) DO NOTHING",
        )
        .bind(item.id)
        .bind(now())
        .bind(&item.title)
        .bind(serde_json::json!(item.details).to_string())
        .execute(&mut *tx)
        .await
        .map_err(db_error)?;
        tx.commit().await.map_err(db_error)
    }

    /// Запросы без ответа, от старых к новым.
    pub async fn agent_requests(&self) -> Result<Vec<AgentRequest>> {
        let rows: Vec<(Uuid, String, String)> = sqlx::query_as(
            "SELECT id, title, details_json FROM agent_requests
             WHERE approved IS NULL AND created_at >= ? ORDER BY created_at, rowid",
        )
        .bind(now() - AGENT_PLAN_TTL)
        .fetch_all(&self.pool)
        .await
        .map_err(db_error)?;
        let request = |(id, title, details): (Uuid, String, String)| {
            let details = serde_json::from_str(&details);
            Ok(AgentRequest {
                id,
                title,
                details: details.map_err(|e| bad_data("details_json", e))?,
            })
        };
        rows.into_iter().map(request).collect()
    }

    /// Ответ человека. Второй раз ответить нельзя.
    pub async fn answer_agent(&self, id: Uuid, approved: bool) -> Result<()> {
        let done = sqlx::query(
            "UPDATE agent_requests SET approved = ?
             WHERE id = ? AND approved IS NULL AND created_at >= ?",
        )
        .bind(approved)
        .bind(id)
        .bind(now() - AGENT_PLAN_TTL)
        .execute(&self.pool)
        .await
        .map_err(db_error)?;
        if done.rows_affected() == 0 {
            return Err(not_found(id));
        }
        Ok(())
    }

    /// Забирает ответ: согласие действует один раз. `None` — ответа ещё нет.
    pub async fn take_answer(&self, id: Uuid) -> Result<Option<bool>> {
        sqlx::query_scalar(
            "DELETE FROM agent_requests WHERE id = ? AND approved IS NOT NULL RETURNING approved",
        )
        .bind(id)
        .fetch_optional(&self.pool)
        .await
        .map_err(db_error)
    }

    /// Запрос больше не нужен: план выполнен, заменён или устарел.
    pub async fn forget_request(&self, id: Uuid) -> Result<()> {
        sqlx::query("DELETE FROM agent_requests WHERE id = ?")
            .bind(id)
            .execute(&self.pool)
            .await
            .map(drop)
            .map_err(db_error)
    }
}
