use std::{
    path::{Component, Path, PathBuf},
    str::FromStr,
};

use er_core::{Error, ProfileMode, Result, Sha256};
use serde::{Deserialize, Serialize};
use sqlx::sqlite::SqliteRow;
use uuid::Uuid;

use crate::{
    Storage,
    db::{bad_data, db_error, get, hash, hash_blob, maybe_hash, not_found, path},
    path_blob,
};

/// Происхождение сохранённого файла. Нужен для запрета переноса modded/.co2 в Vanilla.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SaveOrigin {
    Vanilla,
    Modded,
    SeamlessCoop,
}

impl SaveOrigin {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Vanilla => "vanilla",
            Self::Modded => "modded",
            Self::SeamlessCoop => "seamless_coop",
        }
    }
}

impl From<ProfileMode> for SaveOrigin {
    fn from(mode: ProfileMode) -> Self {
        match mode {
            ProfileMode::Vanilla => Self::Vanilla,
            ProfileMode::Modded => Self::Modded,
            ProfileMode::SeamlessCoop => Self::SeamlessCoop,
        }
    }
}

impl FromStr for SaveOrigin {
    type Err = Error;

    fn from_str(text: &str) -> Result<Self> {
        match text {
            "vanilla" => Ok(Self::Vanilla),
            "modded" => Ok(Self::Modded),
            "seamless_coop" => Ok(Self::SeamlessCoop),
            _ => Err(invalid("source_kind", text)),
        }
    }
}

/// Запись о резервной копии сохранения в БД (`save_backups`).
/// Намеренно без `Serialize`: `path` может быть не в UTF-8 и не должен попадать в отчёты.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SaveBackupRecord {
    pub id: Uuid,
    pub profile_id: Uuid,
    /// Имя профиля на момент копирования: запись переживает удаление профиля.
    pub profile_name: String,
    pub installation_id: Uuid,
    /// Обезличенная стабильная ссылка на аккаунт (не сырой SteamID/имя папки).
    pub account_ref: String,
    /// Имя файла сохранения (например `ER0000.sl2`, `rk-<uuid>.sl2`, `rk-<uuid>.co2`).
    pub save_name: String,
    pub source_kind: SaveOrigin,
    pub save_hash: Sha256,
    /// SHA-256 сопутствующего `.bak`, если он существовал на момент копирования.
    pub bak_hash: Option<Sha256>,
    /// Полный путь к основному файлу копии внутри папки бэкапов профиля.
    pub path: PathBuf,
    pub size: u64,
    pub created_at: i64,
    pub pinned: bool,
    pub label: Option<String>,
}

impl SaveBackupRecord {
    pub fn validate(&self) -> Result<()> {
        check_id(self.id, "id")?;
        check_id(self.profile_id, "profile_id")?;
        check_text(&self.profile_name, "profile_name")?;
        check_id(self.installation_id, "installation_id")?;
        check_text(&self.account_ref, "account_ref")?;
        check_save_name(&self.save_name)?;
        check_path(&self.path, "path")?;
        if let Some(label) = &self.label {
            check_text(label, "label")?;
        }
        Ok(())
    }
}

impl Storage {
    /// Добавляет запись о резервной копии или обновляет существующую по `id`.
    /// Профиль должен существовать, но его последующее удаление запись не затронет.
    pub async fn save_backup(&self, item: &SaveBackupRecord) -> Result<()> {
        item.validate()?;
        let size = i64::try_from(item.size)
            .map_err(|_| bad_data("size", format!("{}: {}", item.id, item.size)))?;
        let mut tx = self.write().await?;
        // Внешнего ключа нет намеренно, поэтому связь при записи проверяется здесь.
        let known: Option<i64> = sqlx::query_scalar("SELECT 1 FROM profiles WHERE id = ?")
            .bind(item.profile_id)
            .fetch_optional(&mut *tx)
            .await
            .map_err(db_error)?;
        if known.is_none() {
            return Err(Error::new(
                "REFERENCE_VIOLATION",
                "Нарушена связь между записями",
                format!("profile_id: {}", item.profile_id),
                "Проверьте, что профиль резервной копии существует",
            ));
        }
        sqlx::query(
            "INSERT INTO save_backups (id, profile_id, profile_name, installation_id, account_ref, save_name,
                source_kind, save_hash, bak_hash, path, size, created_at, pinned, label)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
             ON CONFLICT (id) DO UPDATE SET profile_id = excluded.profile_id,
                profile_name = excluded.profile_name,
                installation_id = excluded.installation_id, account_ref = excluded.account_ref,
                save_name = excluded.save_name, source_kind = excluded.source_kind,
                save_hash = excluded.save_hash, bak_hash = excluded.bak_hash,
                path = excluded.path, size = excluded.size, created_at = excluded.created_at,
                pinned = excluded.pinned, label = excluded.label",
        )
        .bind(item.id)
        .bind(item.profile_id)
        .bind(&item.profile_name)
        .bind(item.installation_id)
        .bind(&item.account_ref)
        .bind(&item.save_name)
        .bind(item.source_kind.as_str())
        .bind(item.save_hash.0.to_vec())
        .bind(hash_blob(&item.bak_hash))
        .bind(path_blob::encode(&item.path))
        .bind(size)
        .bind(item.created_at)
        .bind(item.pinned)
        .bind(&item.label)
        .execute(&mut *tx)
        .await
        .map_err(db_error)?;
        tx.commit().await.map_err(db_error)
    }

    pub async fn save_backup_by_id(&self, id: Uuid) -> Result<SaveBackupRecord> {
        let row = sqlx::query("SELECT * FROM save_backups WHERE id = ?")
            .bind(id)
            .fetch_optional(&self.pool)
            .await
            .map_err(db_error)?
            .ok_or_else(|| not_found(id))?;
        decode_backup(&row)
    }

    /// Копии профиля от новых к старым.
    pub async fn save_backups(&self, profile_id: Uuid) -> Result<Vec<SaveBackupRecord>> {
        sqlx::query(
            "SELECT * FROM save_backups WHERE profile_id = ? ORDER BY created_at DESC, rowid DESC",
        )
        .bind(profile_id)
        .fetch_all(&self.pool)
        .await
        .map_err(db_error)?
        .iter()
        .map(decode_backup)
        .collect()
    }

    /// Копии, профиль которых удалён, от новых к старым.
    pub async fn orphaned_save_backups(&self) -> Result<Vec<SaveBackupRecord>> {
        sqlx::query(
            "SELECT * FROM save_backups WHERE profile_id NOT IN (SELECT id FROM profiles)
             ORDER BY created_at DESC, rowid DESC",
        )
        .fetch_all(&self.pool)
        .await
        .map_err(db_error)?
        .iter()
        .map(decode_backup)
        .collect()
    }

    /// Закрепляет или открепляет копию и задаёт её необязательную метку.
    pub async fn set_save_backup_pin(
        &self,
        id: Uuid,
        pinned: bool,
        label: Option<&str>,
    ) -> Result<SaveBackupRecord> {
        if let Some(label) = label {
            check_text(label, "label")?;
        }
        let done = sqlx::query("UPDATE save_backups SET pinned = ?, label = ? WHERE id = ?")
            .bind(pinned)
            .bind(label)
            .bind(id)
            .execute(&self.pool)
            .await
            .map_err(db_error)?;
        if done.rows_affected() == 0 {
            return Err(not_found(id));
        }
        self.save_backup_by_id(id).await
    }

    /// Удаляет запись, если копия не закреплена. `false` — закреплена или записи уже нет.
    pub async fn delete_unpinned_save_backup(&self, id: Uuid) -> Result<bool> {
        let done = sqlx::query("DELETE FROM save_backups WHERE id = ? AND pinned = 0")
            .bind(id)
            .execute(&self.pool)
            .await
            .map_err(db_error)?;
        Ok(done.rows_affected() == 1)
    }

    /// Удаляет запись из БД. Файлы копии на диске не трогает.
    pub async fn delete_save_backup(&self, id: Uuid) -> Result<()> {
        let done = sqlx::query("DELETE FROM save_backups WHERE id = ?")
            .bind(id)
            .execute(&self.pool)
            .await
            .map_err(db_error)?;
        if done.rows_affected() == 0 {
            return Err(not_found(id));
        }
        Ok(())
    }
}

fn decode_backup(row: &SqliteRow) -> Result<SaveBackupRecord> {
    let size: i64 = get(row, "size")?;
    let source_kind: &str = get(row, "source_kind")?;
    Ok(SaveBackupRecord {
        id: get(row, "id")?,
        profile_id: get(row, "profile_id")?,
        profile_name: get(row, "profile_name")?,
        installation_id: get(row, "installation_id")?,
        account_ref: get(row, "account_ref")?,
        save_name: get(row, "save_name")?,
        source_kind: source_kind
            .parse()
            .map_err(|e: Error| bad_data("source_kind", e.detail))?,
        save_hash: hash(row, "save_hash")?,
        bak_hash: maybe_hash(row, "bak_hash")?,
        path: path(row, "path")?,
        size: size.try_into().map_err(|e| bad_data("size", e))?,
        created_at: get(row, "created_at")?,
        pinned: get(row, "pinned")?,
        label: get(row, "label")?,
    })
}

fn invalid(field: &str, value: &str) -> Error {
    Error::new(
        "INVALID_VALUE",
        "Недопустимое значение поля",
        format!("{field}: {value:?}"),
        "Проверьте введённые данные",
    )
}

fn check_id(id: Uuid, field: &str) -> Result<()> {
    if id.is_nil() {
        return Err(invalid(field, "00000000-0000-0000-0000-000000000000"));
    }
    Ok(())
}

fn check_text(text: &str, field: &str) -> Result<()> {
    if text.trim().is_empty() || text.chars().any(char::is_control) {
        return Err(invalid(field, text));
    }
    Ok(())
}

fn check_save_name(name: &str) -> Result<()> {
    check_text(name, "save_name")?;
    if name == "." || name == ".." || name.contains('/') || name.contains('\\') {
        return Err(invalid("save_name", name));
    }
    Ok(())
}

fn check_path(path: &Path, field: &str) -> Result<()> {
    if !path.is_absolute() || path.components().any(|c| c == Component::ParentDir) {
        return Err(Error::new(
            "INVALID_PATH",
            "Нужен абсолютный путь без переходов ..",
            format!("{field}: {}", path.display()),
            "Укажите полный путь",
        ));
    }
    Ok(())
}
