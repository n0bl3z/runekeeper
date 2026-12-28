//! SQLite WAL с synchronous=FULL. Каждая запись возвращается после COMMIT.
use er_core::{Result, Sha256};
use uuid::Uuid;

use crate::{Storage, db::db_error};

impl Storage {
    pub async fn proxy_journal(&self, id: Uuid) -> Result<Option<String>> {
        sqlx::query_scalar("SELECT state FROM proxy_journal WHERE session_id=?")
            .bind(id)
            .fetch_optional(&self.pool)
            .await
            .map_err(db_error)
    }

    pub async fn record_proxy(&self, id: Uuid, state: &str) -> Result<()> {
        sqlx::query("INSERT INTO proxy_journal VALUES (?,?) ON CONFLICT(session_id) DO UPDATE SET state=excluded.state")
            .bind(id).bind(state).execute(&self.pool).await.map_err(db_error)?;
        Ok(())
    }

    pub async fn backup_proxy_config(&self, id: Uuid, name: &str, contents: &[u8]) -> Result<()> {
        sqlx::query("INSERT INTO proxy_backups VALUES (?,?,?,?)")
            .bind(id)
            .bind(name)
            .bind(Sha256::of(contents).to_string())
            .bind(contents)
            .execute(&self.pool)
            .await
            .map_err(db_error)?;
        Ok(())
    }

    pub async fn proxy_config(&self, id: Uuid, name: &str) -> Result<Option<Vec<u8>>> {
        sqlx::query_scalar("SELECT contents FROM proxy_backups WHERE session_id=? AND name=?")
            .bind(id)
            .bind(name)
            .fetch_optional(&self.pool)
            .await
            .map_err(db_error)
    }

    pub async fn finish_proxy(&self, id: Uuid) -> Result<()> {
        sqlx::query("DELETE FROM proxy_journal WHERE session_id=?")
            .bind(id)
            .execute(&self.pool)
            .await
            .map_err(db_error)?;
        Ok(())
    }
}
