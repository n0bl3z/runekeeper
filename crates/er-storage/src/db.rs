use std::{
    path::{Path, PathBuf},
    str::FromStr,
};

use er_core::{
    EngineVersion, Error, GameInstallation, Mod, ModFile, ModVersion, Profile, ProfileMod, Result,
    Runtime, Sha256, Snapshot, index_files, now,
};
use serde_json::Value;
use sqlx::{
    QueryBuilder, Row, Sqlite, SqlitePool, Transaction,
    error::ErrorKind,
    migrate::{MigrateError, Migrator},
    sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions, SqliteRow},
};
use uuid::Uuid;

use crate::{
    backup,
    overhaul::{base_mod_id, classification, provenance_json},
    path_blob,
    workspace::disk_full,
};

pub(crate) static MIGRATOR: Migrator = sqlx::migrate!();

/// База лаунчера. Каждый метод записи — одна транзакция.
#[derive(Clone, Debug)]
pub struct Storage {
    pub(crate) pool: SqlitePool,
}

impl Storage {
    /// Открывает или создаёт БД, проверяет целостность и применяет миграции.
    /// Перед миграцией существующей БД рядом с ней сохраняется проверенная копия.
    /// Повреждённый файл не удаляет и не заменяет.
    pub async fn open(path: &Path) -> Result<Self> {
        if path.to_str().is_none() {
            return Err(Error::new(
                "DB_PATH_UNSUPPORTED",
                "Путь к базе данных должен быть в UTF-8",
                path.display(),
                "Выберите папку данных с именем в UTF-8",
            ));
        }
        let options = SqliteConnectOptions::new()
            .filename(path)
            .create_if_missing(true)
            .foreign_keys(true)
            .synchronous(sqlx::sqlite::SqliteSynchronous::Full)
            .journal_mode(SqliteJournalMode::Wal);
        // Миграции идут в отдельном пуле: соединение, открытое до ALTER TABLE, держит старую схему,
        // и sqlx паникует на `SELECT *` с новым столбцом.
        let setup = SqlitePoolOptions::new()
            .max_connections(1)
            .connect_with(options.clone())
            .await
            .map_err(db_error)?;
        let prepared = prepare(&setup, path).await;
        setup.close().await;
        prepared?;
        let pool = SqlitePoolOptions::new()
            .max_connections(4)
            .connect_with(options)
            .await
            .map_err(db_error)?;
        Ok(Self { pool })
    }

    /// Дожидается соединений и сбрасывает WAL. Вызывать при выходе.
    pub async fn close(&self) {
        self.pool.close().await;
    }

    // IMMEDIATE: иначе чтение с последующей записью может получить SQLITE_BUSY без ожидания.
    pub(crate) async fn write(&self) -> Result<Transaction<'static, Sqlite>> {
        self.pool
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(db_error)
    }

    async fn delete(&self, sql: &'static str, id: Uuid) -> Result<()> {
        let done = sqlx::query(sql)
            .bind(id)
            .execute(&self.pool)
            .await
            .map_err(db_error)?;
        if done.rows_affected() == 0 {
            return Err(not_found(id));
        }
        Ok(())
    }

    /// Добавляет установку или обновляет запись с тем же `id`.
    pub async fn save_installation(&self, item: &GameInstallation) -> Result<()> {
        item.validate()?;
        sqlx::query(
            "INSERT INTO installations (id, game_id, source_kind, exe_path, game_root,
                display_name, version, exe_hash, regulation_hash, steam_library, steam_app_id, status)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
             ON CONFLICT (id) DO UPDATE SET game_id = excluded.game_id,
                source_kind = excluded.source_kind, exe_path = excluded.exe_path,
                game_root = excluded.game_root, display_name = excluded.display_name,
                version = excluded.version, exe_hash = excluded.exe_hash,
                regulation_hash = excluded.regulation_hash, steam_library = excluded.steam_library,
                steam_app_id = excluded.steam_app_id, status = excluded.status",
        )
        .bind(item.id)
        .bind(&item.game_id)
        .bind(item.source_kind.as_str())
        .bind(path_blob::encode(&item.exe_path))
        .bind(path_blob::encode(&item.game_root))
        .bind(&item.display_name)
        .bind(&item.version)
        .bind(hash_blob(&item.exe_hash))
        .bind(hash_blob(&item.regulation_hash))
        .bind(opt_path(&item.steam_library))
        .bind(item.steam_app_id)
        .bind(item.status.as_str())
        .execute(&self.pool)
        .await
        .map_err(db_error)?;
        Ok(())
    }

    pub async fn installations(&self) -> Result<Vec<GameInstallation>> {
        sqlx::query("SELECT * FROM installations ORDER BY display_name, id")
            .fetch_all(&self.pool)
            .await
            .map_err(db_error)?
            .iter()
            .map(|row| {
                Ok(GameInstallation {
                    id: get(row, "id")?,
                    game_id: get(row, "game_id")?,
                    source_kind: parse(row, "source_kind")?,
                    exe_path: path(row, "exe_path")?,
                    game_root: path(row, "game_root")?,
                    display_name: get(row, "display_name")?,
                    version: get(row, "version")?,
                    exe_hash: maybe_hash(row, "exe_hash")?,
                    regulation_hash: maybe_hash(row, "regulation_hash")?,
                    steam_library: maybe_path(row, "steam_library")?,
                    steam_app_id: get(row, "steam_app_id")?,
                    status: parse(row, "status")?,
                })
            })
            .collect()
    }

    /// Отказ `REFERENCE_VIOLATION`, если установку использует профиль. Файлы игры не трогает.
    pub async fn delete_installation(&self, id: Uuid) -> Result<()> {
        self.delete("DELETE FROM installations WHERE id = ?", id)
            .await
    }

    /// Добавляет среду или обновляет запись с тем же `id`.
    pub async fn save_runtime(&self, item: &Runtime) -> Result<()> {
        item.validate()?;
        sqlx::query(
            "INSERT INTO runtimes (id, kind, runner_path, runner_version, prefix_path, work_dir,
                steam_dir, steam_runtime, capabilities_json)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)
             ON CONFLICT (id) DO UPDATE SET kind = excluded.kind,
                runner_path = excluded.runner_path, runner_version = excluded.runner_version,
                prefix_path = excluded.prefix_path, work_dir = excluded.work_dir,
                steam_dir = excluded.steam_dir, steam_runtime = excluded.steam_runtime,
                capabilities_json = excluded.capabilities_json",
        )
        .bind(item.id)
        .bind(item.kind.as_str())
        .bind(opt_path(&item.runner_path))
        .bind(&item.runner_version)
        .bind(opt_path(&item.prefix_path))
        .bind(opt_path(&item.work_dir))
        .bind(opt_path(&item.steam_dir))
        .bind(&item.steam_runtime)
        .bind(serde_json::json!(item.capabilities).to_string())
        .execute(&self.pool)
        .await
        .map_err(db_error)?;
        Ok(())
    }

    pub async fn runtimes(&self) -> Result<Vec<Runtime>> {
        sqlx::query("SELECT * FROM runtimes ORDER BY kind, id")
            .fetch_all(&self.pool)
            .await
            .map_err(db_error)?
            .iter()
            .map(|row| {
                Ok(Runtime {
                    id: get(row, "id")?,
                    kind: parse(row, "kind")?,
                    runner_path: maybe_path(row, "runner_path")?,
                    runner_version: get(row, "runner_version")?,
                    prefix_path: maybe_path(row, "prefix_path")?,
                    work_dir: maybe_path(row, "work_dir")?,
                    steam_dir: maybe_path(row, "steam_dir")?,
                    steam_runtime: get(row, "steam_runtime")?,
                    capabilities: json(row, "capabilities_json")?,
                })
            })
            .collect()
    }

    pub async fn delete_runtime(&self, id: Uuid) -> Result<()> {
        self.delete("DELETE FROM runtimes WHERE id = ?", id).await
    }

    /// Добавляет версию движка или обновляет путь и состояние записи с тем же `id`.
    /// Саму версию заменить нельзя: на неё закреплены профили и снапшоты.
    pub async fn save_engine_version(&self, item: &EngineVersion) -> Result<()> {
        item.validate()?;
        let done = sqlx::query(
            "INSERT INTO engine_versions (id, engine, version, target, artifact_hash, path, status)
             VALUES (?, ?, ?, ?, ?, ?, ?)
             ON CONFLICT (id) DO UPDATE SET path = excluded.path, status = excluded.status
             WHERE engine = excluded.engine AND version = excluded.version
                AND target = excluded.target AND artifact_hash = excluded.artifact_hash",
        )
        .bind(item.id)
        .bind(&item.engine)
        .bind(&item.version)
        .bind(&item.target)
        .bind(item.artifact_hash.0.to_vec())
        .bind(path_blob::encode(&item.path))
        .bind(item.status.as_str())
        .execute(&self.pool)
        .await
        .map_err(db_error)?;
        if done.rows_affected() == 0 {
            return Err(Error::new(
                "ENGINE_VERSION_IMMUTABLE",
                "Закреплённую версию движка нельзя заменить",
                format!("{} {} {}", item.engine, item.version, item.target),
                "Добавьте новую версию отдельно и выберите её в профиле",
            ));
        }
        Ok(())
    }

    pub async fn engine_versions(&self) -> Result<Vec<EngineVersion>> {
        sqlx::query("SELECT * FROM engine_versions ORDER BY engine, version, target")
            .fetch_all(&self.pool)
            .await
            .map_err(db_error)?
            .iter()
            .map(|row| {
                Ok(EngineVersion {
                    id: get(row, "id")?,
                    engine: get(row, "engine")?,
                    version: get(row, "version")?,
                    target: get(row, "target")?,
                    artifact_hash: hash(row, "artifact_hash")?,
                    path: path(row, "path")?,
                    status: parse(row, "status")?,
                })
            })
            .collect()
    }

    /// Записывает версию и индекс её файлов целиком или не записывает ничего.
    /// `new_mod` нужен, если мода ещё нет в библиотеке.
    pub async fn add_mod_version(
        &self,
        new_mod: Option<&Mod>,
        version: &ModVersion,
        files: &[ModFile],
    ) -> Result<()> {
        self.record_install(new_mod, version, files, None).await
    }

    /// Публикуем основу вместе с новым профилем в одной транзакции.
    pub async fn record_install(
        &self,
        new_mod: Option<&Mod>,
        version: &ModVersion,
        files: &[ModFile],
        profile: Option<&Profile>,
    ) -> Result<()> {
        let mut tx = self.write().await?;
        insert_version(&mut tx, new_mod, version, files).await?;
        if let Some(profile) = profile {
            if profile.overhaul.map(|b| (b.mod_id, b.version_id))
                != Some((version.mod_id, version.id))
            {
                return Err(er_core::base_conflict(version.id));
            }
            write_profile(&mut tx, profile).await?;
        }
        tx.commit().await.map_err(db_error)
    }

    /// Несколько новых модов одной транзакцией: в библиотеке окажутся все или ни одного.
    pub async fn add_mods(&self, items: &[(Mod, ModVersion, Vec<ModFile>)]) -> Result<()> {
        let mut tx = self.write().await?;
        for (item, version, files) in items {
            insert_version(&mut tx, Some(item), version, files).await?;
        }
        tx.commit().await.map_err(db_error)
    }
    pub async fn mods(&self) -> Result<Vec<Mod>> {
        sqlx::query("SELECT * FROM mods ORDER BY name, id")
            .fetch_all(&self.pool)
            .await
            .map_err(db_error)?
            .iter()
            .map(|row| {
                Ok(Mod {
                    classification: classification(row)?,
                    id: get(row, "id")?,
                    name: get(row, "name")?,
                    author: get(row, "author")?,
                    provider: parse(row, "provider")?,
                    provider_game: get(row, "provider_game")?,
                    provider_mod_id: get(row, "provider_mod_id")?,
                    source_url: get(row, "source_url")?,
                    created_at: get(row, "created_at")?,
                })
            })
            .collect()
    }

    pub async fn mod_versions(&self, mod_id: Uuid) -> Result<Vec<ModVersion>> {
        sqlx::query("SELECT * FROM mod_versions WHERE mod_id = ? ORDER BY installed_at, id")
            .bind(mod_id)
            .fetch_all(&self.pool)
            .await
            .map_err(db_error)?
            .iter()
            .map(mod_version)
            .collect()
    }

    /// Версии, уже установленные из этого архива.
    pub async fn versions_by_archive(&self, archive_hash: Sha256) -> Result<Vec<ModVersion>> {
        sqlx::query("SELECT * FROM mod_versions WHERE archive_hash = ? ORDER BY installed_at, id")
            .bind(archive_hash.0.to_vec())
            .fetch_all(&self.pool)
            .await
            .map_err(db_error)?
            .iter()
            .map(mod_version)
            .collect()
    }

    pub async fn mod_files(&self, version_id: Uuid) -> Result<Vec<ModFile>> {
        sqlx::query("SELECT * FROM mod_files WHERE version_id = ? ORDER BY normalized_key")
            .bind(version_id)
            .fetch_all(&self.pool)
            .await
            .map_err(db_error)?
            .iter()
            .map(|row| {
                let size: i64 = get(row, "size")?;
                Ok(ModFile {
                    original_path: get(row, "original_path")?,
                    managed_path: get(row, "managed_path")?,
                    content_hash: hash(row, "content_hash")?,
                    size: size.try_into().map_err(|e| bad_data("size", e))?,
                    role: parse(row, "role")?,
                })
            })
            .collect()
    }

    /// Удаляет запись и индекс файлов, но не папку версии.
    /// Отказ `REFERENCE_VIOLATION`, если версия нужна профилю или снапшоту.
    pub async fn delete_mod_version(&self, id: Uuid) -> Result<()> {
        self.delete("DELETE FROM mod_versions WHERE id = ?", id)
            .await
    }

    /// Отказ `REFERENCE_VIOLATION`, пока у мода есть версии.
    pub async fn delete_mod(&self, id: Uuid) -> Result<()> {
        self.delete("DELETE FROM mods WHERE id = ?", id).await
    }

    /// Создаёт или обновляет профиль вместе со списком модов.
    pub async fn save_profile(&self, profile: &Profile) -> Result<()> {
        let mut tx = self.write().await?;
        write_profile(&mut tx, profile).await?;
        tx.commit().await.map_err(db_error)
    }

    pub async fn profiles(&self) -> Result<Vec<Profile>> {
        // Одна транзакция чтения: список и моды из одного состояния БД.
        let mut tx = self.pool.begin().await.map_err(db_error)?;
        let rows = sqlx::query("SELECT * FROM profiles ORDER BY name, id")
            .fetch_all(&mut *tx)
            .await
            .map_err(db_error)?;
        let mut profiles = Vec::with_capacity(rows.len());
        for row in &rows {
            profiles.push(load_profile(&mut tx, row).await?);
        }
        Ok(profiles)
    }

    pub async fn profile(&self, id: Uuid) -> Result<Profile> {
        let mut tx = self.pool.begin().await.map_err(db_error)?;
        find_profile(&mut tx, id).await
    }

    /// Удаляет профиль и его снапшоты из БД. Папку профиля с сейвами не трогает.
    pub async fn delete_profile(&self, id: Uuid) -> Result<()> {
        self.delete("DELETE FROM profiles WHERE id = ?", id).await
    }

    /// Сохраняет текущее состояние профиля. Его версии модов и движка нельзя удалить, пока жив снапшот.
    pub async fn create_snapshot(&self, profile_id: Uuid) -> Result<Snapshot> {
        let mut tx = self.write().await?;
        let profile = find_profile(&mut tx, profile_id).await?;
        let snapshot = insert_snapshot(&mut tx, &profile).await?;
        tx.commit().await.map_err(db_error)?;
        Ok(snapshot)
    }

    /// Снапшоты от старых к новым. Целостность проверяет `Snapshot::manifest`.
    pub async fn snapshots(&self, profile_id: Uuid) -> Result<Vec<Snapshot>> {
        sqlx::query(
            "SELECT * FROM profile_snapshots WHERE profile_id = ? ORDER BY created_at, rowid",
        )
        .bind(profile_id)
        .fetch_all(&self.pool)
        .await
        .map_err(db_error)?
        .iter()
        .map(load_snapshot)
        .collect()
    }
}

pub(crate) fn load_snapshot(row: &SqliteRow) -> Result<Snapshot> {
    Ok(Snapshot {
        id: get(row, "id")?,
        profile_id: get(row, "profile_id")?,
        manifest_hash: hash(row, "manifest_hash")?,
        manifest_json: get(row, "manifest_json")?,
        created_at: get(row, "created_at")?,
    })
}

async fn prepare(pool: &SqlitePool, path: &Path) -> Result<()> {
    let check: String = sqlx::query_scalar("PRAGMA quick_check(1)")
        .fetch_one(pool)
        .await
        .map_err(db_error)?;
    if check != "ok" {
        return Err(corrupt(check));
    }
    backup::before_migration(pool, path).await?;
    // 0008 пересоздаёт launch_sessions. Если 0009 уже применена, DROP TABLE каскадом стёр бы
    // журнал размещения, поэтому на время миграций внешние ключи выключены. Соединение в этом
    // пуле одно, и PRAGMA действует на все миграции.
    let late = late_0008(pool).await?;
    if late {
        foreign_keys(pool, false).await?;
    }
    let done = MIGRATOR.run(pool).await;
    if late {
        foreign_keys(pool, true).await?;
    }
    done.map_err(|error| match error {
        MigrateError::Execute(e) | MigrateError::ExecuteMigration(e, _) => db_error(e),
        MigrateError::VersionMissing(version)
            if MIGRATOR.iter().all(|known| known.version < version) =>
        {
            Error::new(
                "DB_TOO_NEW",
                "База создана более новой версией приложения",
                error,
                "Обновите приложение. База не изменена",
            )
        }
        error => Error::new(
            "DB_SCHEMA_MISMATCH",
            "Схема базы не подходит этой версии приложения",
            error,
            "Сохраните копию файла базы и установите версию приложения, которая её создала",
        ),
    })
}

async fn late_0008(pool: &SqlitePool) -> Result<bool> {
    let known: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM sqlite_schema WHERE name = '_sqlx_migrations')",
    )
    .fetch_one(pool)
    .await
    .map_err(db_error)?;
    if !known {
        return Ok(false);
    }
    sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM _sqlx_migrations WHERE version = 9)
            AND NOT EXISTS (SELECT 1 FROM _sqlx_migrations WHERE version = 8)",
    )
    .fetch_one(pool)
    .await
    .map_err(db_error)
}

async fn foreign_keys(pool: &SqlitePool, on: bool) -> Result<()> {
    let sql = if on {
        "PRAGMA foreign_keys = ON"
    } else {
        "PRAGMA foreign_keys = OFF"
    };
    sqlx::query(sql)
        .execute(pool)
        .await
        .map(drop)
        .map_err(db_error)
}

pub(crate) async fn write_profile(
    tx: &mut Transaction<'_, Sqlite>,
    profile: &Profile,
) -> Result<()> {
    profile.validate()?;
    if let Some(base) = profile.overhaul
        && base_mod_id(tx, base.version_id).await? != base.mod_id
    {
        return Err(er_core::base_conflict(base.version_id));
    }
    // Уникальность держит блокировка записи. SQLite не умеет сравнивать кириллицу без регистра.
    let names: Vec<(Uuid, String)> = sqlx::query_as("SELECT id, name FROM profiles")
        .fetch_all(&mut **tx)
        .await
        .map_err(db_error)?;
    let key = |name: &str| name.trim().to_lowercase();
    if names
        .iter()
        .any(|(id, name)| *id != profile.id && key(name) == key(&profile.name))
    {
        return Err(Error::new(
            "PROFILE_NAME_TAKEN",
            "Профиль с таким именем уже есть",
            &profile.name,
            "Выберите другое имя",
        ));
    }
    sqlx::query(
        "INSERT INTO profiles (id, name, installation_id, runtime_id, engine_version_id, mode,
            save_policy, settings_json, updated_at, overhaul_base_version_id, launch_strategy_kind)
            VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
         ON CONFLICT (id) DO UPDATE SET name = excluded.name,
            installation_id = excluded.installation_id, runtime_id = excluded.runtime_id,
            engine_version_id = excluded.engine_version_id, mode = excluded.mode,
            save_policy = excluded.save_policy, settings_json = excluded.settings_json,
            updated_at = excluded.updated_at,
            overhaul_base_version_id = excluded.overhaul_base_version_id,
            launch_strategy_kind = excluded.launch_strategy_kind",
    )
    .bind(profile.id)
    .bind(&profile.name)
    .bind(profile.installation_id)
    .bind(profile.runtime_id)
    .bind(profile.engine_version_id)
    .bind(profile.mode.as_str())
    .bind(profile.save_policy.as_str())
    .bind(profile.settings.to_string())
    .bind(now())
    .bind(profile.overhaul.map(|b| b.version_id))
    .bind(profile.overhaul.map(|b| b.launch_strategy.as_str()))
    .execute(&mut **tx)
    .await
    .map_err(db_error)?;
    sqlx::query("DELETE FROM profile_mods WHERE profile_id = ?")
        .bind(profile.id)
        .execute(&mut **tx)
        .await
        .map_err(db_error)?;
    for (priority, item) in (0i64..).zip(&profile.mods) {
        sqlx::query(
            "INSERT INTO profile_mods (profile_id, mod_id, version_id, enabled, priority,
                options_json) VALUES (?, ?, ?, ?, ?, ?)",
        )
        .bind(profile.id)
        .bind(item.mod_id)
        .bind(item.version_id)
        .bind(item.enabled)
        .bind(priority)
        .bind(item.options.to_string())
        .execute(&mut **tx)
        .await
        .map_err(db_error)?;
    }
    Ok(())
}

pub(crate) async fn find_profile(tx: &mut Transaction<'_, Sqlite>, id: Uuid) -> Result<Profile> {
    let row = sqlx::query("SELECT * FROM profiles WHERE id = ?")
        .bind(id)
        .fetch_optional(&mut **tx)
        .await
        .map_err(db_error)?
        .ok_or_else(|| not_found(id))?;
    load_profile(tx, &row).await
}

pub(crate) async fn load_profile(
    tx: &mut Transaction<'_, Sqlite>,
    row: &SqliteRow,
) -> Result<Profile> {
    let id: Uuid = get(row, "id")?;
    let mods = sqlx::query("SELECT * FROM profile_mods WHERE profile_id = ? ORDER BY priority")
        .bind(id)
        .fetch_all(&mut **tx)
        .await
        .map_err(db_error)?
        .iter()
        .map(|row| {
            Ok(ProfileMod {
                mod_id: get(row, "mod_id")?,
                version_id: get(row, "version_id")?,
                enabled: get(row, "enabled")?,
                options: json(row, "options_json")?,
            })
        })
        .collect::<Result<_>>()?;
    let overhaul = match get(row, "overhaul_base_version_id")? {
        Some(version_id) => Some(er_core::OverhaulBase {
            version_id,
            mod_id: base_mod_id(tx, version_id).await?,
            launch_strategy: parse(row, "launch_strategy_kind")?,
        }),
        None => None,
    };
    Ok(Profile {
        overhaul,
        id,
        name: get(row, "name")?,
        installation_id: get(row, "installation_id")?,
        runtime_id: get(row, "runtime_id")?,
        engine_version_id: get(row, "engine_version_id")?,
        mode: parse(row, "mode")?,
        save_policy: parse(row, "save_policy")?,
        settings: json(row, "settings_json")?,
        mods,
    })
}

fn mod_version(row: &SqliteRow) -> Result<ModVersion> {
    Ok(ModVersion {
        id: get(row, "id")?,
        mod_id: get(row, "mod_id")?,
        version_label: get(row, "version_label")?,
        provider_file_id: get(row, "provider_file_id")?,
        archive_hash: maybe_hash(row, "archive_hash")?,
        manifest: json::<Value>(row, "manifest")?,
        installed_at: get(row, "installed_at")?,
        compatibility: parse(row, "compatibility")?,
    })
}

pub(crate) fn get<'r, T>(row: &'r SqliteRow, column: &str) -> Result<T>
where
    T: sqlx::Decode<'r, Sqlite> + sqlx::Type<Sqlite>,
{
    row.try_get(column).map_err(|e| bad_data(column, e))
}

pub(crate) fn parse<T: FromStr<Err = Error>>(row: &SqliteRow, column: &str) -> Result<T> {
    get::<&str>(row, column)?
        .parse()
        .map_err(|e: Error| bad_data(column, e.detail))
}

pub(crate) fn json<T: serde::de::DeserializeOwned>(row: &SqliteRow, column: &str) -> Result<T> {
    serde_json::from_str(get(row, column)?).map_err(|e| bad_data(column, e))
}

fn maybe_path(row: &SqliteRow, column: &str) -> Result<Option<PathBuf>> {
    get::<Option<Vec<u8>>>(row, column)?
        .map(|blob| {
            path_blob::decode(blob).ok_or_else(|| bad_data(column, "нечётная длина UTF-16"))
        })
        .transpose()
}

pub(crate) fn path(row: &SqliteRow, column: &str) -> Result<PathBuf> {
    maybe_path(row, column)?.ok_or_else(|| bad_data(column, "NULL"))
}

pub(crate) fn maybe_hash(row: &SqliteRow, column: &str) -> Result<Option<Sha256>> {
    get::<Option<&[u8]>>(row, column)?
        .map(|bytes| bytes.try_into().map(Sha256))
        .transpose()
        .map_err(|e| bad_data(column, e))
}

pub(crate) fn hash(row: &SqliteRow, column: &str) -> Result<Sha256> {
    maybe_hash(row, column)?.ok_or_else(|| bad_data(column, "NULL"))
}

fn opt_path(path: &Option<PathBuf>) -> Option<Vec<u8>> {
    path.as_deref().map(path_blob::encode)
}

pub(crate) fn hash_blob(hash: &Option<Sha256>) -> Option<Vec<u8>> {
    hash.map(|hash| hash.0.to_vec())
}

pub(crate) fn not_found(id: Uuid) -> Error {
    Error::new(
        "NOT_FOUND",
        "Запись не найдена",
        id,
        "Обновите список и повторите",
    )
}

pub(crate) fn bad_data(column: &str, detail: impl std::fmt::Display) -> Error {
    Error::new(
        "DB_DATA_INVALID",
        "Недопустимое значение в базе",
        format!("{column}: {detail}"),
        "Сохраните копию базы и создайте отчёт о проблеме",
    )
}

fn corrupt(detail: impl ToString) -> Error {
    Error::new(
        "DB_CORRUPT",
        "База данных повреждена",
        detail,
        "Файл не изменён. Сохраните его копию и восстановите базу из резервной копии",
    )
}

pub(crate) fn db_error(error: sqlx::Error) -> Error {
    let Some(db) = error.as_database_error() else {
        return Error::new(
            "DB_ERROR",
            "Ошибка базы данных",
            error,
            "Повторите действие или перезапустите приложение",
        );
    };
    if db.message().contains("OVERHAUL_BASE_CONFLICT") {
        return er_core::base_conflict(db);
    }
    // Текст триггеров миграций 0004, 0005, 0008 и 0012.
    if db.message().contains("PROFILE_IN_SESSION") {
        return Error::new(
            "PROFILE_IN_SESSION",
            "Профиль занят незавершённой сессией игры",
            db,
            "Закройте игру и дождитесь завершения сессии, затем повторите",
        );
    }
    if db.message().contains("SAFE_MODE_ACTIVE") {
        return Error::new(
            "SAFE_MODE_ACTIVE",
            "Снимок принадлежит открытой проверке безопасного режима",
            db,
            "Завершите проверку безопасного режима, затем повторите",
        );
    }
    match db.kind() {
        ErrorKind::UniqueViolation => {
            return Error::new(
                "ALREADY_EXISTS",
                "Такая запись уже есть",
                db,
                "Используйте существующую запись",
            );
        }
        ErrorKind::ForeignKeyViolation => {
            return Error::new(
                "REFERENCE_VIOLATION",
                "Нарушена связь между записями",
                db,
                "Проверьте, что связанная запись существует. При удалении сначала уберите ссылки на неё",
            );
        }
        _ => {}
    }
    // Младший байт расширенного кода — основной код SQLite.
    let code = db.code().and_then(|code| code.parse::<i32>().ok());
    match code.map(|code| code & 0xff) {
        Some(11 | 26) => corrupt(db),
        Some(5 | 6) => Error::new(
            "DB_BUSY",
            "База занята другим процессом",
            db,
            "Закройте вторую копию приложения и повторите",
        ),
        Some(8 | 14) => Error::new(
            "DB_ACCESS_DENIED",
            "Нет доступа к файлу базы",
            db,
            "Проверьте права на файл и папку базы",
        ),
        Some(13) => disk_full(db.to_string()),
        _ => Error::new(
            "DB_ERROR",
            "Ошибка базы данных",
            db,
            "Повторите действие или перезапустите приложение",
        ),
    }
}

pub(crate) async fn insert_snapshot(
    tx: &mut Transaction<'_, Sqlite>,
    profile: &Profile,
) -> Result<Snapshot> {
    let profile_id = profile.id;
    let snapshot = Snapshot::new(profile)?;
    sqlx::query(
        "INSERT INTO profile_snapshots (id, profile_id, engine_version_id, manifest_hash,
                manifest_json, created_at, game_version, regulation_hash)
                SELECT ?, ?, ?, ?, ?, ?, version, regulation_hash FROM installations WHERE id=?",
    )
    .bind(snapshot.id)
    .bind(profile_id)
    .bind(profile.engine_version_id)
    .bind(snapshot.manifest_hash.0.to_vec())
    .bind(&snapshot.manifest_json)
    .bind(snapshot.created_at)
    .bind(profile.installation_id)
    .execute(&mut **tx)
    .await
    .map_err(db_error)?;
    sqlx::query(
        "INSERT INTO snapshot_mods (snapshot_id, mod_id, version_id)
             SELECT ?1, mod_id, version_id FROM profile_mods WHERE profile_id = ?2
             UNION ALL SELECT ?1, v.mod_id, v.id FROM profiles p
             JOIN mod_versions v ON v.id = p.overhaul_base_version_id WHERE p.id = ?2",
    )
    .bind(snapshot.id)
    .bind(profile_id)
    .execute(&mut **tx)
    .await
    .map_err(db_error)?;
    Ok(snapshot)
}

/// Версия и индекс её файлов. `new_mod` нужен, если мода ещё нет в библиотеке.
async fn insert_version(
    tx: &mut Transaction<'static, Sqlite>,
    new_mod: Option<&Mod>,
    version: &ModVersion,
    files: &[ModFile],
) -> Result<()> {
    version.validate()?;
    let keys = index_files(files)?;
    let mut rows = Vec::with_capacity(files.len());
    for (file, key) in files.iter().zip(keys) {
        let size = i64::try_from(file.size)
            .map_err(|_| bad_data("size", format!("{}: {}", file.managed_path, file.size)))?;
        rows.push((file, key, size));
    }

    if let Some(item) = new_mod {
        item.validate()?;
        sqlx::query(
                "INSERT INTO mods (id, name, author, provider, provider_game, provider_mod_id,
                    source_url, created_at, content_kind, classification_json) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
            )
            .bind(item.id)
            .bind(&item.name)
            .bind(&item.author)
            .bind(item.provider.as_str())
            .bind(&item.provider_game)
            .bind(&item.provider_mod_id)
            .bind(&item.source_url)
            .bind(item.created_at)
            .bind(item.classification.content_kind.as_str())
            .bind(provenance_json(&item.classification))
            .execute(&mut **tx)
            .await
            .map_err(db_error)?;
    }
    sqlx::query(
        "INSERT INTO mod_versions (id, mod_id, version_label, provider_file_id, archive_hash,
                manifest, installed_at, compatibility) VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(version.id)
    .bind(version.mod_id)
    .bind(&version.version_label)
    .bind(&version.provider_file_id)
    .bind(hash_blob(&version.archive_hash))
    .bind(version.manifest.to_string())
    .bind(version.installed_at)
    .bind(version.compatibility.as_str())
    .execute(&mut **tx)
    .await
    .map_err(db_error)?;
    // 7 параметров на строку при лимите SQLite 32766.
    for chunk in rows.chunks(1000) {
        QueryBuilder::<Sqlite>::new(
            "INSERT INTO mod_files (version_id, original_path, managed_path, normalized_key,
                    content_hash, size, role) ",
        )
        .push_values(chunk, |mut row, (file, key, size)| {
            row.push_bind(version.id)
                .push_bind(&file.original_path)
                .push_bind(&file.managed_path)
                .push_bind(key)
                .push_bind(file.content_hash.0.to_vec())
                .push_bind(size)
                .push_bind(file.role.as_str());
        })
        .build()
        .execute(&mut **tx)
        .await
        .map_err(db_error)?;
    }
    Ok(())
}
