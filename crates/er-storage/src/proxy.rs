//! SQLite WAL с synchronous=FULL. Каждая запись возвращается после COMMIT.
use er_core::{Result, Sha256};
use sqlx::Row;
use uuid::Uuid;

use crate::{
    Storage,
    db::{db_error, get, parse},
};

/// Настройки плагина после прошлой игры. Содержимое читается отдельно.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProxySettings {
    pub owner: Uuid,
    pub name: String,
    pub base: Sha256,
    pub sha256: Sha256,
    pub size: u64,
}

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

    /// Настройки, которые плагин изменил в этом профиле.
    pub async fn proxy_settings(&self, profile_id: Uuid) -> Result<Vec<ProxySettings>> {
        sqlx::query(
            "SELECT owner, name, base, sha256, length(contents) AS size FROM proxy_settings
             WHERE profile_id = ?",
        )
        .bind(profile_id)
        .fetch_all(&self.pool)
        .await
        .map_err(db_error)?
        .iter()
        .map(|row| {
            Ok(ProxySettings {
                owner: get(row, "owner")?,
                name: get(row, "name")?,
                base: parse(row, "base")?,
                sha256: parse(row, "sha256")?,
                size: row.try_get::<i64, _>("size").map_err(db_error)? as u64,
            })
        })
        .collect()
    }

    pub async fn proxy_settings_contents(
        &self,
        profile_id: Uuid,
        owner: Uuid,
        name: &str,
        base: Sha256,
    ) -> Result<Option<Vec<u8>>> {
        sqlx::query_scalar(
            "SELECT contents FROM proxy_settings
             WHERE profile_id = ? AND owner = ? AND name = ? AND base = ?",
        )
        .bind(profile_id)
        .bind(owner)
        .bind(name)
        .bind(base.to_string())
        .fetch_optional(&self.pool)
        .await
        .map_err(db_error)
    }

    /// Возвращается после COMMIT: только затем файл можно убирать из папки игры.
    pub async fn save_proxy_settings(
        &self,
        profile_id: Uuid,
        owner: Uuid,
        name: &str,
        base: Sha256,
        contents: &[u8],
    ) -> Result<()> {
        sqlx::query("INSERT OR REPLACE INTO proxy_settings VALUES (?, ?, ?, ?, ?, ?)")
            .bind(profile_id)
            .bind(owner)
            .bind(name)
            .bind(base.to_string())
            .bind(Sha256::of(contents).to_string())
            .bind(contents)
            .execute(&self.pool)
            .await
            .map_err(db_error)?;
        Ok(())
    }

    /// Следующий запуск профиля возьмёт файлы модов.
    pub async fn reset_proxy_settings(&self, profile_id: Uuid) -> Result<()> {
        sqlx::query("DELETE FROM proxy_settings WHERE profile_id = ?")
            .bind(profile_id)
            .execute(&self.pool)
            .await
            .map_err(db_error)?;
        Ok(())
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

#[cfg(test)]
mod tests {
    /// С NORMAL запись журнала могла бы пропасть после отключения питания.
    #[tokio::test]
    async fn every_commit_is_flushed() {
        let dir = tempfile::tempdir().unwrap();
        let db = crate::Storage::open(&dir.path().join("db")).await.unwrap();
        for (pragma, value) in [("PRAGMA synchronous", 2), ("PRAGMA foreign_keys", 1)] {
            let found: i64 = sqlx::query_scalar(pragma)
                .fetch_one(&db.pool)
                .await
                .unwrap();
            assert_eq!(found, value, "{pragma}");
        }
    }
}
