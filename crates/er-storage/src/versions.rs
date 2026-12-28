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

use crate::db::{
    bad_data, find_profile, get, insert_snapshot, load_snapshot, maybe_hash, write_profile,
};
use crate::profiles::is_current_snapshot;
use er_core::{Profile, Severity, Sha256, Snapshot};
use std::collections::BTreeSet;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FreedVersion {
    pub mod_id: Uuid,
    pub version_id: Uuid,
    pub name: String,
    pub label: String,
    pub size_bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SnapshotRemovalPlan {
    pub profile_id: Uuid,
    pub snapshot_id: Uuid,
    pub blocker: Option<Error>,
    pub freed_versions: Vec<FreedVersion>,
    /// Имя папки приватных настроек внутри `profiles/<id>/`, на которую ссылался только этот снимок.
    #[serde(skip)]
    pub orphan_config_slot: Option<String>,
}

impl SnapshotRemovalPlan {
    pub fn removable(&self) -> bool {
        self.blocker.is_none()
    }
}

/// Имя папки приватных настроек управляемой основы (`runtime-workspace` или `runtime-<sha256>`).
fn config_slot_name(profile: &Profile) -> Option<String> {
    if profile.overhaul.is_none() || !profile.settings["managed"].is_object() {
        return None;
    }
    match profile.settings["config_slot"].as_str() {
        None => Some("runtime-workspace".into()),
        Some(slot) => slot
            .parse::<Sha256>()
            .ok()
            .map(|hash| format!("runtime-{hash}")),
    }
}

async fn active_slots_in(
    tx: &mut Transaction<'_, Sqlite>,
    profile: &Profile,
    exclude_snapshot: Option<Uuid>,
) -> Result<BTreeSet<String>> {
    let mut slots = BTreeSet::new();
    if let Some(slot) = config_slot_name(profile) {
        slots.insert(slot);
    }
    let rows = sqlx::query("SELECT * FROM profile_snapshots WHERE profile_id = ?")
        .bind(profile.id)
        .fetch_all(&mut **tx)
        .await
        .map_err(db_error)?;
    for row in &rows {
        let id: Uuid = get(row, "id")?;
        if Some(id) == exclude_snapshot {
            continue;
        }
        let saved = load_snapshot(row)?.manifest()?.profile;
        if let Some(slot) = config_slot_name(&saved) {
            slots.insert(slot);
        }
    }
    Ok(slots)
}

async fn snapshot_removal_in(
    tx: &mut Transaction<'_, Sqlite>,
    profile_id: Uuid,
    snapshot_id: Uuid,
) -> Result<SnapshotRemovalPlan> {
    let profile = find_profile(tx, profile_id).await?;
    let row = sqlx::query("SELECT * FROM profile_snapshots WHERE id = ? AND profile_id = ?")
        .bind(snapshot_id)
        .bind(profile_id)
        .fetch_optional(&mut **tx)
        .await
        .map_err(db_error)?
        .ok_or_else(|| not_found(snapshot_id))?;
    let snapshot = load_snapshot(&row)?;

    let safe_mode = sqlx::query("SELECT id, closing FROM safe_mode_runs WHERE copy_profile_id = ?")
        .bind(profile_id)
        .fetch_optional(&mut **tx)
        .await
        .map_err(db_error)?;
    if let Some(run) = safe_mode {
        let run_id: Uuid = get(&run, "id")?;
        let closing: bool = get(&run, "closing")?;
        let err = if closing {
            crate::safe_mode::closing_error(run_id)
        } else {
            Error::new(
                "SAFE_MODE_ACTIVE",
                "Снимок принадлежит открытой проверке безопасного режима",
                snapshot_id,
                "Завершите проверку безопасного режима",
            )
        };
        return Ok(SnapshotRemovalPlan {
            profile_id,
            snapshot_id,
            blocker: Some(err),
            freed_versions: vec![],
            orphan_config_slot: None,
        });
    }

    let unfinished: Vec<String> = sqlx::query_scalar(
        "SELECT status FROM launch_sessions
         WHERE status NOT IN ('completed', 'failed')
           AND (snapshot_id = ?1 OR profile_id = ?2 OR installation_id = ?3)",
    )
    .bind(snapshot_id)
    .bind(profile_id)
    .bind(profile.installation_id)
    .fetch_all(&mut **tx)
    .await
    .map_err(db_error)?;
    if !unfinished.is_empty() {
        let err = if unfinished.iter().any(|s| s == "recovery_required") {
            Error::new(
                "RECOVERY_REQUIRED",
                "Сначала завершите восстановление после сбоя",
                snapshot_id,
                "Перейдите на экран восстановления и завершите прошлую сессию",
            )
        } else {
            Error::new(
                "PROFILE_IN_SESSION",
                "Профиль или установка заняты незавершённой сессией",
                snapshot_id,
                "Закройте игру и дождитесь завершения сессии",
            )
        };
        return Ok(SnapshotRemovalPlan {
            profile_id,
            snapshot_id,
            blocker: Some(err),
            freed_versions: vec![],
            orphan_config_slot: None,
        });
    }

    let saved = snapshot.manifest()?.profile;
    let config_slot = config_slot_name(&saved);
    if is_current_snapshot(&profile, saved) {
        return Ok(SnapshotRemovalPlan {
            profile_id,
            snapshot_id,
            blocker: Some(Error::new(
                "SNAPSHOT_IS_CURRENT",
                "Нельзя удалить снимок текущей сборки",
                snapshot_id,
                "Этот снимок совпадает с нынешним состоянием профиля",
            )),
            freed_versions: vec![],
            orphan_config_slot: None,
        });
    }

    let candidates = sqlx::query(
        "SELECT m.id AS mod_id, v.id AS version_id, m.name, v.version_label,
            coalesce((SELECT sum(f.size) FROM mod_files f WHERE f.version_id = v.id), 0) AS size_bytes
         FROM snapshot_mods sm
         JOIN mod_versions v ON v.id = sm.version_id AND v.mod_id = sm.mod_id
         JOIN mods m ON m.id = v.mod_id
         WHERE sm.snapshot_id = ?
         ORDER BY m.name, v.installed_at, v.id",
    )
    .bind(snapshot_id)
    .fetch_all(&mut **tx)
    .await
    .map_err(db_error)?;

    let mut freed_versions = Vec::new();
    for cand in &candidates {
        let version_id: Uuid = get(cand, "version_id")?;
        let refs = references(tx, version_id).await?;
        if refs.profiles.is_empty() && refs.sessions.is_empty() && refs.snapshots == [snapshot_id] {
            let size: i64 = get(cand, "size_bytes")?;
            freed_versions.push(FreedVersion {
                mod_id: get(cand, "mod_id")?,
                version_id,
                name: get(cand, "name")?,
                label: get(cand, "version_label")?,
                size_bytes: size.try_into().map_err(|e| bad_data("size_bytes", e))?,
            });
        }
    }

    let orphan_config_slot = match config_slot {
        Some(slot) => {
            let active = active_slots_in(tx, &profile, Some(snapshot_id)).await?;
            (!active.contains(&slot)).then_some(slot)
        }
        None => None,
    };

    Ok(SnapshotRemovalPlan {
        profile_id,
        snapshot_id,
        blocker: None,
        freed_versions,
        orphan_config_slot,
    })
}

impl Storage {
    pub async fn plan_snapshot_removal(
        &self,
        profile_id: Uuid,
        snapshot_id: Uuid,
    ) -> Result<SnapshotRemovalPlan> {
        let mut tx = self.pool.begin().await.map_err(db_error)?;
        snapshot_removal_in(&mut tx, profile_id, snapshot_id).await
    }

    /// Папки приватных настроек (`runtime-*`), которые сейчас использует профиль или его снимки.
    pub async fn active_config_slots(&self, profile_id: Uuid) -> Result<BTreeSet<String>> {
        let mut tx = self.pool.begin().await.map_err(db_error)?;
        match find_profile(&mut tx, profile_id).await {
            Ok(profile) => active_slots_in(&mut tx, &profile, None).await,
            Err(e) if e.code == "NOT_FOUND" => Ok(BTreeSet::new()),
            Err(e) => Err(e),
        }
    }

    /// Удаляет старый снимок профиля. Вызывается с записанным журналом уборки слота настроек.
    pub async fn commit_snapshot_removal(
        &self,
        plan: &SnapshotRemovalPlan,
    ) -> Result<Vec<FreedVersion>> {
        let mut tx = self.write().await?;
        let current = snapshot_removal_in(&mut tx, plan.profile_id, plan.snapshot_id).await?;
        if let Some(blocker) = current.blocker {
            return Err(blocker);
        }
        if current != *plan {
            return Err(Error::new(
                "PROFILE_CHANGED",
                "Состояние профиля или истории изменилось",
                plan.snapshot_id,
                "Откройте подтверждение удаления ещё раз",
            ));
        }
        let done = sqlx::query("DELETE FROM profile_snapshots WHERE id = ? AND profile_id = ?")
            .bind(plan.snapshot_id)
            .bind(plan.profile_id)
            .execute(&mut *tx)
            .await
            .map_err(db_error)?;
        if done.rows_affected() == 0 {
            return Err(not_found(plan.snapshot_id));
        }
        for item in &plan.freed_versions {
            if !references(&mut tx, item.version_id).await?.removable() {
                return Err(Error::new(
                    "PROFILE_CHANGED",
                    "Ссылки на версии модов изменились",
                    item.version_id,
                    "Откройте подтверждение удаления ещё раз",
                ));
            }
        }
        tx.commit().await.map_err(db_error)?;
        Ok(plan.freed_versions.clone())
    }
}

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
