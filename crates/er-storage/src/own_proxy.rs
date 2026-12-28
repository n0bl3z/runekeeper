//! «Свои proxy DLL»: рецепт, который собрал сам лаунчер, и файлы в его хранилище.
//! Каждая правка собирает новую папку ревизии, запись переключается на неё одной командой.
use std::{
    collections::BTreeMap,
    fs::{self, File},
    io,
    path::{Path, PathBuf},
};

use er_core::{Error, ProfileMode, Result, Sha256, normalized_key, now};
use serde::{Deserialize, Serialize};
use sqlx::{Sqlite, Transaction, sqlite::SqliteRow};
use uuid::Uuid;

use crate::{
    Storage, Workspace,
    db::{db_error, find_profile, get, json, not_found},
    ensure_space, is_link_or_reparse, remove_dir_bounded,
};

/// shortcut: журнал C04 целиком переписывается на каждом шаге, больше файлов — отдельная таблица.
const MAX_FILES: usize = 500;

/// Путь относительно папки игры, разделитель `/`. Сама DLL лежит под именем `target`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OwnFile {
    pub path: String,
    pub sha256: Sha256,
    pub size: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OwnProxy {
    pub id: Uuid,
    pub title: String,
    pub target: String,
    /// Правило WINEDLLOVERRIDES. `None` — не добавлять.
    pub load_order: Option<String>,
    pub revision: Uuid,
    pub files: Vec<OwnFile>,
    pub created_at: i64,
}

/// Чем папка в хранилище отличается от рецепта.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct OwnChanges {
    pub changed: Vec<String>,
    pub missing: Vec<String>,
    pub added: Vec<String>,
}

fn io_error(path: &Path, e: &io::Error) -> Error {
    if matches!(
        e.kind(),
        io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded
    ) {
        return crate::workspace::disk_full(path.display().to_string());
    }
    Error::new(
        "PROXY_STORAGE",
        "Не удалось обработать файлы своей DLL",
        format!("{}: {e}", path.display()),
        "Проверьте, что файл существует, это не ссылка и к нему есть доступ",
    )
}

fn invalid(detail: impl ToString, fix: &'static str) -> Error {
    Error::new("PROXY_INPUT", "Проверьте данные своей DLL", detail, fix)
}

/// Два файла на одном месте папки игры.
pub fn same_name(detail: impl ToString) -> Error {
    Error::new(
        "PROXY_SAME_NAME",
        "На одно имя в папке игры претендуют несколько файлов",
        detail,
        "Оставьте для этого профиля что-то одно",
    )
}

impl OwnProxy {
    pub fn dir(&self, workspace: &Workspace) -> PathBuf {
        root(workspace, self.id).join(self.revision.to_string())
    }

    /// Папка, которую видит человек. Рядом в `original` лежит принятая копия.
    pub fn files_dir(&self, workspace: &Workspace) -> PathBuf {
        self.dir(workspace).join("files")
    }

    /// Правила имени DLL. Списков имён нет: проверяется только то, что это имя файла.
    fn validate(&self) -> Result<()> {
        if self.title.trim().is_empty() || self.title.chars().count() > 100 {
            return Err(invalid("название", "Введите название до 100 знаков"));
        }
        let key = normalized_key(&self.target)?;
        if self.target.contains('/') || !key.ends_with(".dll") || key == ".dll" {
            return Err(invalid(
                &self.target,
                "Укажите имя файла с окончанием .dll, без папок",
            ));
        }
        if self.load_order.is_some()
            && key.contains(|c: char| c.is_whitespace() || ",;=".contains(c))
        {
            return Err(invalid(
                &self.target,
                "С таким именем порядок загрузки Wine не задать. Выберите «Не задавать»",
            ));
        }
        check_layout(self.files.iter().map(|f| f.path.as_str()))?;
        if !self.files.iter().any(|f| f.path == self.target) {
            return Err(invalid(&self.target, "Выберите файл DLL"));
        }
        Ok(())
    }
}

/// Windows не различает регистр: имена не повторяются, файл не совпадает с папкой, а папка
/// везде написана одинаково.
pub fn check_layout<'a>(paths: impl IntoIterator<Item = &'a str>) -> Result<()> {
    let mut seen = BTreeMap::<String, (String, bool)>::new();
    for path in paths {
        normalized_key(path)?;
        let ends = path.match_indices('/').map(|(i, _)| (i, false));
        for (end, file) in ends.chain([(path.len(), true)]) {
            let part = &path[..end];
            let old = seen.insert(normalized_key(part)?, (part.into(), file));
            if old.is_some_and(|(name, was_file)| file || was_file || name != part) {
                return Err(same_name(path));
            }
        }
    }
    Ok(())
}

fn root(workspace: &Workspace, id: Uuid) -> PathBuf {
    let proxies = workspace.locations().library.join("proxies");
    proxies.join(id.to_string())
}

/// Файлы папки с путями относительно неё. Ссылка внутри — ошибка: за ней чужие данные.
pub fn list_files(dir: &Path) -> Result<Vec<(PathBuf, String)>> {
    let mut found = Vec::new();
    let mut queue = vec![(dir.to_path_buf(), String::new())];
    while let Some((dir, prefix)) = queue.pop() {
        for entry in dir.read_dir().map_err(|e| io_error(&dir, &e))? {
            let path = entry.map_err(|e| io_error(&dir, &e))?.path();
            let meta = path.symlink_metadata().map_err(|e| io_error(&path, &e))?;
            let name = path.file_name().and_then(|n| n.to_str());
            let Some(name) = name.filter(|_| !is_link_or_reparse(&meta)) else {
                return Err(invalid(
                    path.display(),
                    "Уберите из папки ссылки и имена не в UTF-8",
                ));
            };
            let relative = format!("{prefix}{name}");
            if meta.is_dir() {
                queue.push((path, format!("{relative}/")));
            } else if meta.is_file() {
                found.push((path, relative));
            } else {
                return Err(invalid(path.display(), "Нужны обычные файлы"));
            }
            if found.len() > MAX_FILES || queue.len() > MAX_FILES {
                return Err(invalid(
                    dir.display(),
                    "Слишком много файлов: можно не больше 500. Оставьте только нужные DLL",
                ));
            }
        }
    }
    found.sort_by(|a, b| a.1.cmp(&b.1));
    Ok(found)
}

fn copy(from: &Path, to: &Path) -> Result<(Sha256, u64)> {
    let meta = from.symlink_metadata().map_err(|e| io_error(from, &e))?;
    if !meta.is_file() || is_link_or_reparse(&meta) {
        return Err(invalid(
            from.display(),
            "Выберите обычный файл, а не ссылку",
        ));
    }
    if let Some(dir) = to.parent() {
        fs::create_dir_all(dir).map_err(|e| io_error(dir, &e))?;
    }
    let work = || {
        let mut target = File::create_new(to)?;
        let size = io::copy(&mut File::open(from)?, &mut target)?;
        target.sync_all()?;
        Ok((Sha256::read(File::open(to)?)?, size))
    };
    work().map_err(|e| io_error(from, &e))
}

/// Блокирующая операция. Собирает новую ревизию из `sources` и записывает её рецепт в `item`.
/// Прежняя ревизия остаётся, пока запись не сохранена.
pub fn build_own_proxy(
    workspace: &Workspace,
    item: &mut OwnProxy,
    sources: &[(PathBuf, String)],
) -> Result<()> {
    if sources.len() > MAX_FILES {
        return Err(invalid(
            sources.len(),
            "Можно добавить не больше 500 файлов",
        ));
    }
    check_layout(sources.iter().map(|(_, path)| path.as_str()))?;
    let mut size = 0u64;
    for (from, _) in sources {
        size = size.saturating_add(from.metadata().map_err(|e| io_error(from, &e))?.len());
    }
    ensure_space(&workspace.locations().library, size.saturating_mul(2))?;
    item.revision = Uuid::new_v4();
    item.files.clear();
    let dir = item.dir(workspace);
    let mut work = || {
        for (from, path) in sources {
            let original = dir.join("original").join(path);
            let (sha256, size) = copy(from, &original)?;
            if copy(&original, &dir.join("files").join(path))? != (sha256, size) {
                return Err(io_error(from, &io::Error::other("копия не совпала")));
            }
            item.files.push(OwnFile {
                path: path.clone(),
                sha256,
                size,
            });
        }
        item.validate()
    };
    let done = work();
    if done.is_err() {
        let _ = remove_revision(workspace, item.id, item.revision);
    }
    done
}

pub fn remove_revision(workspace: &Workspace, id: Uuid, revision: Uuid) -> Result<()> {
    let library = &workspace.locations().library;
    remove_dir_bounded(&root(workspace, id).join(revision.to_string()), library)
}

/// Блокирующая операция.
pub fn remove_own_files(workspace: &Workspace, id: Uuid) -> Result<()> {
    remove_dir_bounded(&root(workspace, id), &workspace.locations().library)
}

/// Блокирующая операция. Сверяет папку с рецептом. Второе значение — хеш увиденного состава:
/// принять можно только то, что показали.
pub fn inspect_own_proxy(workspace: &Workspace, item: &OwnProxy) -> Result<(OwnChanges, Sha256)> {
    let dir = item.files_dir(workspace);
    let mut known: BTreeMap<_, _> = item.files.iter().map(|f| (f.path.as_str(), f)).collect();
    let mut result = OwnChanges::default();
    let mut seen = Vec::new();
    let found = if dir.is_dir() {
        list_files(&dir)?
    } else {
        vec![]
    };
    for (path, name) in found {
        let hash = File::open(&path)
            .and_then(Sha256::read)
            .map_err(|e| io_error(&path, &e))?;
        match known.remove(name.as_str()) {
            Some(file) if file.sha256 == hash => {}
            Some(_) => result.changed.push(name.clone()),
            None => result.added.push(name.clone()),
        }
        seen.push(format!("{hash} {name}"));
    }
    result.missing = known.into_keys().map(Into::into).collect();
    Ok((result, Sha256::of(seen.join("\n").as_bytes())))
}

fn decode(row: &SqliteRow) -> Result<OwnProxy> {
    Ok(OwnProxy {
        id: get(row, "id")?,
        title: get(row, "title")?,
        target: get(row, "target")?,
        load_order: get(row, "load_order")?,
        revision: get(row, "revision")?,
        files: json(row, "files")?,
        created_at: get(row, "created_at")?,
    })
}

async fn enabled(tx: &mut Transaction<'_, Sqlite>, profile_id: Uuid) -> Result<Vec<OwnProxy>> {
    sqlx::query(
        "SELECT p.* FROM own_proxies p JOIN profile_proxies e ON e.proxy_id = p.id
         WHERE e.profile_id = ? ORDER BY p.created_at, p.rowid",
    )
    .bind(profile_id)
    .fetch_all(&mut **tx)
    .await
    .map_err(db_error)?
    .iter()
    .map(decode)
    .collect()
}

fn rivals<'a>(item: &OwnProxy, others: &'a [OwnProxy]) -> Result<Vec<&'a OwnProxy>> {
    let key = normalized_key(&item.target)?;
    Ok(others
        .iter()
        .filter(|o| o.id != item.id && normalized_key(&o.target).is_ok_and(|k| k == key))
        .collect())
}

impl Storage {
    pub async fn own_proxies(&self) -> Result<Vec<OwnProxy>> {
        sqlx::query("SELECT * FROM own_proxies ORDER BY created_at, rowid")
            .fetch_all(&self.pool)
            .await
            .map_err(db_error)?
            .iter()
            .map(decode)
            .collect()
    }

    pub async fn own_proxy(&self, id: Uuid) -> Result<OwnProxy> {
        let found = self.own_proxies().await?.into_iter().find(|p| p.id == id);
        found.ok_or_else(|| not_found(id))
    }

    /// Включённые в профиле.
    pub async fn profile_proxies(&self, profile_id: Uuid) -> Result<Vec<OwnProxy>> {
        let mut tx = self.pool.begin().await.map_err(db_error)?;
        enabled(&mut tx, profile_id).await
    }

    /// Пары «профиль, DLL».
    pub async fn proxy_links(&self) -> Result<Vec<(Uuid, Uuid)>> {
        sqlx::query_as("SELECT profile_id, proxy_id FROM profile_proxies")
            .fetch_all(&self.pool)
            .await
            .map_err(db_error)
    }

    /// Добавляет или обновляет. `expected` — прежняя ревизия: правка поверх чужой правки не пройдёт.
    pub async fn save_own_proxy(&self, item: &OwnProxy, expected: Option<Uuid>) -> Result<()> {
        item.validate()?;
        let mut tx = self.write().await?;
        let profiles: Vec<Uuid> =
            sqlx::query_scalar("SELECT profile_id FROM profile_proxies WHERE proxy_id = ?")
                .bind(item.id)
                .fetch_all(&mut *tx)
                .await
                .map_err(db_error)?;
        for profile in profiles {
            if let Some(other) = rivals(item, &enabled(&mut tx, profile).await?)?.first() {
                return Err(same_name(format!("{}: {}", item.target, other.title)));
            }
        }
        let files = serde_json::json!(item.files).to_string();
        let done = if let Some(expected) = expected {
            sqlx::query(
                "UPDATE own_proxies SET title = ?, target = ?, load_order = ?, revision = ?, files = ?
                 WHERE id = ? AND revision = ?",
            )
            .bind(item.title.trim())
            .bind(&item.target)
            .bind(&item.load_order)
            .bind(item.revision)
            .bind(files)
            .bind(item.id)
            .bind(expected)
            .execute(&mut *tx)
            .await
        } else {
            sqlx::query("INSERT INTO own_proxies VALUES (?, ?, ?, ?, ?, ?, ?)")
                .bind(item.id)
                .bind(item.title.trim())
                .bind(&item.target)
                .bind(&item.load_order)
                .bind(item.revision)
                .bind(files)
                .bind(now())
                .execute(&mut *tx)
                .await
        };
        if done.map_err(db_error)?.rows_affected() == 0 {
            return Err(not_found(item.id));
        }
        tx.commit().await.map_err(db_error)
    }

    pub async fn delete_own_proxy(&self, id: Uuid) -> Result<()> {
        sqlx::query("DELETE FROM own_proxies WHERE id = ?")
            .bind(id)
            .execute(&self.pool)
            .await
            .map_err(db_error)?;
        Ok(())
    }

    /// `replace` — человек выбрал эту DLL вместо другой с тем же именем.
    pub async fn set_profile_proxy(
        &self,
        profile_id: Uuid,
        proxy_id: Uuid,
        on: bool,
        replace: bool,
    ) -> Result<()> {
        let mut tx = self.write().await?;
        if on {
            let profile = find_profile(&mut tx, profile_id).await?;
            if profile.mode != ProfileMode::Modded || profile.overhaul.is_some() {
                return Err(Error::new(
                    "PROXY_PROFILE",
                    "В этом профиле свою DLL включить нельзя",
                    profile.name,
                    "Выберите обычный профиль с модами. Vanilla запускается без посторонних DLL",
                ));
            }
            let row = sqlx::query("SELECT * FROM own_proxies WHERE id = ?")
                .bind(proxy_id)
                .fetch_optional(&mut *tx)
                .await
                .map_err(db_error)?
                .ok_or_else(|| not_found(proxy_id))?;
            let item = decode(&row)?;
            let active = enabled(&mut tx, profile_id).await?;
            for other in rivals(&item, &active)? {
                if !replace {
                    return Err(same_name(format!("{}: {}", item.target, other.title)));
                }
                unlink(&mut tx, profile_id, other.id).await?;
            }
            sqlx::query("INSERT OR IGNORE INTO profile_proxies VALUES (?, ?)")
                .bind(profile_id)
                .bind(proxy_id)
                .execute(&mut *tx)
                .await
                .map_err(db_error)?;
        } else {
            unlink(&mut tx, profile_id, proxy_id).await?;
        }
        tx.commit().await.map_err(db_error)
    }

    /// Запомненное согласие на чужие DLL в папке игры.
    pub async fn accepted_dlls(&self, profile_id: Uuid) -> Result<Option<String>> {
        sqlx::query_scalar("SELECT fingerprint FROM accepted_dlls WHERE profile_id = ?")
            .bind(profile_id)
            .fetch_optional(&self.pool)
            .await
            .map_err(db_error)
    }

    /// `None` — забыть.
    pub async fn accept_dlls(&self, profile_id: Uuid, fingerprint: Option<&str>) -> Result<()> {
        let query = match fingerprint {
            Some(hash) => sqlx::query("INSERT OR REPLACE INTO accepted_dlls VALUES (?, ?)")
                .bind(profile_id)
                .bind(hash),
            None => sqlx::query("DELETE FROM accepted_dlls WHERE profile_id = ?").bind(profile_id),
        };
        query.execute(&self.pool).await.map_err(db_error)?;
        Ok(())
    }
}

async fn unlink(tx: &mut Transaction<'_, Sqlite>, profile_id: Uuid, proxy_id: Uuid) -> Result<()> {
    sqlx::query("DELETE FROM profile_proxies WHERE profile_id = ? AND proxy_id = ?")
        .bind(profile_id)
        .bind(proxy_id)
        .execute(&mut **tx)
        .await
        .map_err(db_error)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_ignores_case_like_windows() {
        check_layout(["a.dll", "fx/a.fx", "fx/sub/b.fx", "fx.ini"]).unwrap();
        for bad in [
            ["a.dll", "A.DLL"],
            ["fx/a", "FX/b"],
            ["fx", "fx/a"],
            ["fx/a", "fx"],
            ["../a", "b"],
        ] {
            assert!(check_layout(bad).is_err(), "{bad:?}");
        }
    }
}
