//! Проверенная копия БД перед миграцией.
use std::{
    fs,
    path::{Path, PathBuf},
};

use er_core::{Error, Result};
use sqlx::{
    ConnectOptions, Connection, SqliteConnection, SqlitePool, sqlite::SqliteConnectOptions,
};
use uuid::Uuid;

use crate::{
    db::{MIGRATOR, db_error},
    workspace::ensure_space,
};

/// Копирует существующую БД, если её ждут миграции. Без проверенной копии миграции не начинаются.
/// Копия лежит рядом: `launcher.sqlite.before-0002.bak`, где 0002 — первая из новых миграций.
pub(crate) async fn before_migration(pool: &SqlitePool, path: &Path) -> Result<()> {
    let tracked: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM sqlite_schema WHERE name = '_sqlx_migrations')",
    )
    .fetch_one(pool)
    .await
    .map_err(db_error)?;
    if !tracked {
        return Ok(());
    }
    let applied: Vec<i64> = sqlx::query_scalar("SELECT version FROM _sqlx_migrations")
        .fetch_all(pool)
        .await
        .map_err(db_error)?;
    let unknown = applied.iter().any(|v| !MIGRATOR.version_exists(*v));
    let pending = MIGRATOR.iter().find(|m| !applied.contains(&m.version));
    // Чужую схему миграции отклонят сами.
    let Some(pending) = pending.filter(|_| !applied.is_empty() && !unknown) else {
        return Ok(());
    };

    let sibling = |suffix: String| {
        let mut name = path.as_os_str().to_owned();
        name.push(suffix);
        PathBuf::from(name)
    };
    let target = sibling(format!(".before-{:04}.bak", pending.version));
    let draft = sibling(format!(".{}.tmp", Uuid::new_v4()));
    let result = copy(pool, path, &draft, &target).await;
    if result.is_err() {
        // Черновик создан здесь же. Если удалить не вышло, важнее исходная ошибка.
        let _ = fs::remove_file(&draft);
    }
    result
}

async fn copy(pool: &SqlitePool, path: &Path, draft: &Path, target: &Path) -> Result<()> {
    let size: i64 = sqlx::query_scalar(
        "SELECT page_count * page_size FROM pragma_page_count, pragma_page_size",
    )
    .fetch_one(pool)
    .await
    .map_err(db_error)?;
    let dir = path.parent().unwrap_or(path);
    ensure_space(dir, size.unsigned_abs())?;

    // Обычное копирование файла потеряло бы записи из WAL.
    sqlx::query("VACUUM INTO ?")
        .bind(draft.to_str())
        .execute(pool)
        .await
        .map_err(db_error)?;
    verify(pool, draft).await?;
    let io = |e: std::io::Error| failed(format!("{}: {e}", target.display()));
    fs::File::options()
        .write(true)
        .open(draft)
        .and_then(|file| file.sync_all())
        .map_err(io)?;
    fs::rename(draft, target).map_err(io)?;
    // Запись о файле в папке тоже должна пережить отключение питания.
    #[cfg(unix)]
    fs::File::open(dir).and_then(|d| d.sync_all()).map_err(io)?;
    Ok(())
}

async fn verify(pool: &SqlitePool, draft: &Path) -> Result<()> {
    let mut copy = SqliteConnectOptions::new()
        .filename(draft)
        .read_only(true)
        .connect()
        .await
        .map_err(db_error)?;
    let check: String = sqlx::query_scalar("PRAGMA integrity_check(1)")
        .fetch_one(&mut copy)
        .await
        .map_err(db_error)?;
    if check != "ok" {
        return Err(failed(check));
    }
    let mut source = pool.acquire().await.map_err(db_error)?;
    let (expected, found) = (counts(&mut source).await?, counts(&mut copy).await?);
    if expected != found {
        return Err(failed(format!(
            "строк в таблицах: {expected:?}, в копии {found:?}"
        )));
    }
    copy.close().await.map_err(db_error)
}

/// Число строк в каждой таблице.
async fn counts(db: &mut SqliteConnection) -> Result<Vec<(String, i64)>> {
    let tables: Vec<String> = sqlx::query_scalar(
        "SELECT name FROM sqlite_schema WHERE type = 'table' AND name NOT LIKE 'sqlite\\_%' ESCAPE '\\'
         ORDER BY name",
    )
    .fetch_all(&mut *db)
    .await
    .map_err(db_error)?;
    let mut result = Vec::with_capacity(tables.len());
    for table in tables {
        let sql = format!("SELECT count(*) FROM \"{}\"", table.replace('"', "\"\""));
        // Имя таблицы взято из схемы и экранировано.
        let count = sqlx::query_scalar(sqlx::AssertSqlSafe(sql))
            .fetch_one(&mut *db)
            .await
            .map_err(db_error)?;
        result.push((table, count));
    }
    Ok(result)
}

fn failed(detail: String) -> Error {
    Error::new(
        "DB_BACKUP_FAILED",
        "Не удалось сделать копию базы перед обновлением",
        detail,
        "База не изменена. Проверьте место и права на папку базы и запустите приложение снова",
    )
}
