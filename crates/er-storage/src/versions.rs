use crate::{
    Storage,
    db::{db_error, not_found},
};
use er_core::{Error, Result};
use serde::Serialize;
use sqlx::{Sqlite, Transaction};
use uuid::Uuid;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemovalPlan {
    pub mod_id: Uuid,
    pub version_id: Uuid,
    pub profiles: Vec<Uuid>,
    pub snapshots: Vec<Uuid>,
    pub sessions: Vec<Uuid>,
}

impl RemovalPlan {
    pub fn removable(&self) -> bool {
        self.profiles.is_empty() && self.snapshots.is_empty() && self.sessions.is_empty()
    }
}

async fn references(tx: &mut Transaction<'_, Sqlite>, id: Uuid) -> Result<RemovalPlan> {
    let mod_id = sqlx::query_scalar("SELECT mod_id FROM mod_versions WHERE id=?")
        .bind(id)
        .fetch_optional(&mut **tx)
        .await
        .map_err(db_error)?
        .ok_or_else(|| not_found(id))?;
    let profiles = sqlx::query_scalar(
        "SELECT profile_id FROM profile_mods WHERE version_id=?1
        UNION SELECT id FROM profiles WHERE overhaul_base_version_id=?1 ORDER BY 1",
    )
    .bind(id)
    .fetch_all(&mut **tx)
    .await
    .map_err(db_error)?;
    let snapshots =
        sqlx::query_scalar("SELECT snapshot_id FROM snapshot_mods WHERE version_id=? ORDER BY 1")
            .bind(id)
            .fetch_all(&mut **tx)
            .await
            .map_err(db_error)?;
    // В Preflight ещё нет snapshot_id. Позже учитываем и фактический снапшот.
    let sessions = sqlx::query_scalar("SELECT id FROM launch_sessions WHERE status NOT IN ('completed','failed')
        AND (profile_id IN (SELECT profile_id FROM profile_mods WHERE version_id=?1
            UNION SELECT id FROM profiles WHERE overhaul_base_version_id=?1)
            OR snapshot_id IN (SELECT snapshot_id FROM snapshot_mods WHERE version_id=?1)) ORDER BY 1")
        .bind(id).fetch_all(&mut **tx).await.map_err(db_error)?;
    Ok(RemovalPlan {
        mod_id,
        version_id: id,
        profiles,
        snapshots,
        sessions,
    })
}

impl Storage {
    pub async fn plan_removal(&self, version: Uuid) -> Result<RemovalPlan> {
        let mut tx = self.pool.begin().await.map_err(db_error)?;
        references(&mut tx, version).await
    }

    /// Вызывается с уже записанным журналом уборки библиотеки.
    pub async fn commit_removal(&self, plan: &RemovalPlan) -> Result<()> {
        let mut tx = self.write().await?;
        let current = references(&mut tx, plan.version_id).await?;
        if current != *plan || !current.removable() {
            return Err(Error::new(
                "REFERENCE_VIOLATION",
                "Версия используется или план устарел",
                plan.version_id,
                "Обновите план удаления",
            ));
        }
        sqlx::query("DELETE FROM mod_versions WHERE id=?")
            .bind(plan.version_id)
            .execute(&mut *tx)
            .await
            .map_err(db_error)?;
        tx.commit().await.map_err(db_error)
    }

    /// Пока меняем имена двух папок, другая сессия не должна успеть записать Preflight.
    pub async fn repair_version(
        &self,
        mod_id: Uuid,
        id: Uuid,
        swap: impl FnOnce() -> Result<()>,
    ) -> Result<()> {
        let mut tx = self.write().await?;
        let plan = references(&mut tx, id).await?;
        if plan.mod_id != mod_id {
            return Err(not_found(id));
        }
        if !plan.sessions.is_empty() {
            return Err(Error::new(
                "PROFILE_IN_SESSION",
                "Версия занята сессией",
                id,
                "Завершите игру и восстановление",
            ));
        }
        swap()?;
        tx.commit().await.map_err(db_error)
    }
}

use crate::db::{find_profile, get, insert_snapshot, maybe_hash, write_profile};
use er_core::{Profile, Severity, Sha256, Snapshot};

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GameRevision {
    pub version: Option<String>,
    pub regulation_hash: Option<Sha256>,
}

impl Storage {
    pub async fn snapshot_game(&self, id: Uuid) -> Result<GameRevision> {
        let row =
            sqlx::query("SELECT game_version, regulation_hash FROM profile_snapshots WHERE id=?")
                .bind(id)
                .fetch_optional(&self.pool)
                .await
                .map_err(db_error)?
                .ok_or_else(|| not_found(id))?;
        Ok(GameRevision {
            version: get(&row, "game_version")?,
            regulation_hash: maybe_hash(&row, "regulation_hash")?,
        })
    }

    /// Внутренняя операция Launcher. Не отдавать в IPC: профили строит ядро.
    pub async fn commit_version_change(
        &self,
        before: &Profile,
        after: &Profile,
        game: &GameRevision,
    ) -> Result<Snapshot> {
        let mut tx = self.write().await?;
        let id = before.id;
        let current = find_profile(&mut tx, id).await?;
        let Some(row) =
            sqlx::query("SELECT version, regulation_hash FROM installations WHERE id=?")
                .bind(after.installation_id)
                .fetch_optional(&mut *tx)
                .await
                .map_err(db_error)?
        else {
            return Err(Error::new(
                "PROFILE_CHANGED",
                "Профиль или игра изменились",
                id,
                "Повторите предпросмотр",
            ));
        };
        if before != &current
            || after.id != id
            || get::<Option<String>>(&row, "version")? != game.version
            || maybe_hash(&row, "regulation_hash")? != game.regulation_hash
        {
            return Err(Error::new(
                "PROFILE_CHANGED",
                "Профиль или игра изменились",
                id,
                "Повторите предпросмотр",
            ));
        }
        let busy: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM launch_sessions
             WHERE (installation_id IN (?,?) OR profile_id = ?)
             AND status NOT IN ('completed','failed'))",
        )
        .bind(before.installation_id)
        .bind(after.installation_id)
        .bind(id)
        .fetch_one(&mut *tx)
        .await
        .map_err(db_error)?;
        if busy {
            return Err(Error::new(
                "PROFILE_IN_SESSION",
                "Установка занята сессией",
                id,
                "Завершите сессию",
            ));
        }
        if let Some(issue) = crate::profiles::analyze_in(&mut tx, after)
            .await?
            .into_iter()
            .find(|i| i.error.severity == Severity::Blocker)
        {
            return Err(issue.error);
        }

        let snapshot = insert_snapshot(&mut tx, &current).await?;
        if let Some(base) = after.overhaul
            && before.overhaul != after.overhaul
        {
            sqlx::query("INSERT INTO base_transition VALUES (?,?)")
                .bind(id)
                .bind(base.version_id)
                .execute(&mut *tx)
                .await
                .map_err(db_error)?;
        }
        write_profile(&mut tx, after).await?;
        sqlx::query("DELETE FROM base_transition WHERE profile_id=?")
            .bind(id)
            .execute(&mut *tx)
            .await
            .map_err(db_error)?;
        tx.commit().await.map_err(db_error)?;
        Ok(snapshot)
    }
}
