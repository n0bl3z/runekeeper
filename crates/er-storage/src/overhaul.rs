//! Назначение задаётся для мода, цель дополнения — для конкретного релиза.
use er_core::{AddonTarget, Classification, ContentKind, Error, Result, base_conflict};
use sqlx::{Sqlite, Transaction, sqlite::SqliteRow};
use uuid::Uuid;

use crate::{
    Storage,
    db::{bad_data, db_error, get, not_found, parse},
};

pub(crate) fn provenance_json(value: &Classification) -> Option<String> {
    value
        .provenance
        .as_ref()
        .map(|p| serde_json::to_string(p).expect("источник и текст"))
}

pub(crate) fn classification(row: &SqliteRow) -> Result<Classification> {
    let value = Classification {
        content_kind: parse(row, "content_kind")?,
        provenance: get::<Option<&str>>(row, "classification_json")?
            .map(serde_json::from_str)
            .transpose()
            .map_err(|e| bad_data("classification_json", e))?,
    };
    value.validate()?;
    Ok(value)
}

pub(crate) fn target(row: &SqliteRow) -> Result<Option<AddonTarget>> {
    let value: Option<AddonTarget> = get::<Option<&str>>(row, "addon_target_json")?
        .map(serde_json::from_str)
        .transpose()
        .map_err(|e| bad_data("addon_target_json", e))?;
    if let Some(target) = &value {
        target.provenance.validate()?;
    }
    Ok(value)
}

pub(crate) async fn base_mod_id(
    tx: &mut Transaction<'_, Sqlite>,
    version_id: Uuid,
) -> Result<Uuid> {
    sqlx::query_scalar(
        "SELECT v.mod_id FROM mod_versions v JOIN mods m ON m.id = v.mod_id
         WHERE v.id = ? AND m.content_kind = 'overhaul'",
    )
    .bind(version_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(db_error)?
    .ok_or_else(|| base_conflict(version_id))
}

impl Storage {
    pub async fn classify_mod(&self, mod_id: Uuid, value: &Classification) -> Result<()> {
        value.validate()?;
        let mut tx = self.write().await?;
        let done =
            sqlx::query("UPDATE mods SET content_kind = ?, classification_json = ? WHERE id = ?")
                .bind(value.content_kind.as_str())
                .bind(provenance_json(value))
                .bind(mod_id)
                .execute(&mut *tx)
                .await
                .map_err(db_error)?;
        if done.rows_affected() == 0 {
            return Err(not_found(mod_id));
        }
        if !matches!(
            value.content_kind,
            ContentKind::OverhaulAddon | ContentKind::CompatibilityPatch
        ) {
            sqlx::query("UPDATE mod_versions SET addon_target_json = NULL WHERE mod_id = ? AND addon_target_json IS NOT NULL")
                .bind(mod_id).execute(&mut *tx).await.map_err(db_error)?;
        }
        tx.commit().await.map_err(db_error)
    }

    pub async fn addon_target(&self, version_id: Uuid) -> Result<Option<AddonTarget>> {
        let row = sqlx::query("SELECT addon_target_json FROM mod_versions WHERE id = ?")
            .bind(version_id)
            .fetch_optional(&self.pool)
            .await
            .map_err(db_error)?
            .ok_or_else(|| not_found(version_id))?;
        target(&row)
    }

    /// Ссылка на ещё не установленную основу допустима. При анализе сверяются оба UUID.
    pub async fn set_addon_target(
        &self,
        version_id: Uuid,
        value: Option<&AddonTarget>,
    ) -> Result<()> {
        if let Some(target) = value {
            target.provenance.validate()?;
            if target.mod_id.is_nil() || target.version_ids.iter().any(Uuid::is_nil) {
                return Err(Error::new(
                    "INVALID_VALUE",
                    "Не задана цель дополнения",
                    version_id,
                    "Укажите ID основы и поддерживаемые версии",
                ));
            }
        }
        let mut tx = self.write().await?;
        let done = sqlx::query(
            "UPDATE mod_versions SET addon_target_json = ? WHERE id = ? AND mod_id IN
             (SELECT id FROM mods WHERE content_kind IN ('overhaul_addon','compatibility_patch'))",
        )
        .bind(value.map(|t| serde_json::to_string(t).expect("цель состоит из UUID и строк")))
        .bind(version_id)
        .execute(&mut *tx)
        .await
        .map_err(db_error)?;
        if done.rows_affected() == 0 {
            return Err(Error::new(
                "ADDON_REQUIRED",
                "Нет такой версии дополнения или патча",
                version_id,
                "Проверьте назначение мода и версию",
            ));
        }
        tx.commit().await.map_err(db_error)
    }
}
