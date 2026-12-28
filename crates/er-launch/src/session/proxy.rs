//! C04. Рецепт — часть проверенной версии мода, а не указание пути из IPC.
//! Обычные package/native остаются у ME3. Только явное requiresGameRoot допускает
//! временную публикацию графической DLL. Никаких команд или расширений списка имён.
//! «Свои DLL» человек добавил и включил сам: рецепт собрал лаунчер, путь размещения тот же.
use std::{collections::BTreeSet, path::PathBuf};

use er_core::{Error, GameInstallation, Profile, Result, Sha256};
use er_storage::{OwnProxy, Storage, Workspace};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::SessionPlan;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
pub(super) use linux::{deploy, inspect, restore, verify};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Placement {
    pub source: PathBuf,
    pub name: String,
    pub sha256: Sha256,
    pub size: u64,
    /// Только явно закреплённый уже существующий конфиг: копируем и сверяем, не заменяем.
    pub keep_existing: bool,
    /// Мод или своя DLL: к ним привязаны сохранённые настройки.
    #[serde(default)]
    pub owner: Uuid,
    /// Ставятся настройки с прошлой игры вместо файла мода с этим хешем.
    #[serde(default)]
    pub base: Option<Sha256>,
}

/// Что сейчас с папкой игры незавершённой сессии. Только читает.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProxyReport {
    pub folder: PathBuf,
    pub state: FolderState,
    pub files: Vec<LeftFile>,
    /// Хеш увиденного. Оставить файлы можно только по показанному списку.
    pub digest: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FolderState {
    Found,
    /// Папки нет: игру удалили или диск отключён.
    Missing,
    /// По этому пути другая папка. Где файлы, неизвестно.
    Other,
    Unreadable,
    /// Запись о размещении не читается, список файлов неизвестен.
    JournalDamaged,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct LeftFile {
    pub path: String,
    pub state: LeftState,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LeftState {
    /// Лежит в том виде, в котором мы его поставили.
    Placed,
    /// На этом месте другой файл или наш изменился.
    Changed,
    /// Ваш файл, который мод просил не трогать, изменился или пропал.
    KeptChanged,
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProxyPlan {
    pub root: PathBuf,
    pub files: Vec<Placement>,
    pub confirmation: Sha256,
}

pub(super) fn invalid(detail: impl ToString) -> Error {
    Error::new(
        "PROXY_RECIPE",
        "Не удалось проверить рецепт временного размещения",
        detail,
        "Нужен runekeeper-proxy.json с точными хешами всех файлов. Если мод установлен раньше, установите его заново. Проверьте источник и версию мода",
    )
}

fn damaged(detail: impl ToString) -> Error {
    Error::new(
        "PROXY_JOURNAL",
        "Запись о временных файлах не читается",
        detail,
        "Сверьте папку игры сами, затем оставьте файлы и закройте сессию",
    )
}

#[cfg(not(target_os = "linux"))]
fn unsupported() -> Error {
    Error::new(
        "PROXY_UNSUPPORTED",
        "Временное размещение недоступно в этой среде",
        "proxy",
        "Нужна поддерживаемая файловая система Linux и профиль Wine или Proton",
    )
}

pub(super) async fn prepare(
    db: &Storage,
    workspace: &Workspace,
    profile: &Profile,
    game: &GameInstallation,
    own: Vec<OwnProxy>,
    mods: bool,
    plan: &mut SessionPlan,
) -> Result<()> {
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (db, workspace, profile, game, own, mods, plan);
        Err(unsupported())
    }
    #[cfg(target_os = "linux")]
    {
        let mut versions = Vec::new();
        for (m, v) in profile.active_versions().filter(|_| mods) {
            let files = db.mod_files(v).await?;
            if files.iter().any(|f| f.role == er_core::FileRole::Proxy) {
                versions.push((m, workspace.mod_version_dir(m, v), files));
            }
        }
        let settings = db.proxy_settings(profile.id).await?;
        let root = game.game_root.clone();
        let (game, workspace) = (game.clone(), workspace.clone());
        let (files, env) =
            super::blocking(move || linux::plan(&game, versions, &workspace, &own, &settings))
                .await?;
        for (key, value) in env {
            let old = plan.env_overrides.get(&key).cloned().or_else(|| {
                std::env::var_os(&key).map(|s| s.into_string().unwrap_or_else(|_| "\0".into()))
            });
            let merged = merge(&key, old.as_deref(), &value)?;
            plan.env_overrides.insert(key, merged);
        }

        let confirmation = Sha256::of(
            &serde_json::to_vec(&(
                profile.id,
                profile.runtime_id,
                profile.installation_id,
                &root,
                &files,
                &plan.env_overrides,
            ))
            .map_err(invalid)?,
        );
        plan.proxy = Some(ProxyPlan {
            root,
            files,
            confirmation,
        });
        Ok(())
    }
}

#[cfg(target_os = "linux")]
fn merge(key: &str, old: Option<&str>, value: &str) -> Result<String> {
    let Some(old) = old else {
        return Ok(value.into());
    };
    if old == value {
        return Ok(old.into());
    }
    if key == "WINEDLLOVERRIDES" && !old.contains('\0') {
        let mut result = old.to_owned();
        for rule in value.split(';') {
            let (target, wanted) = rule.split_once('=').ok_or_else(|| invalid(key))?;
            let mut found = false;
            for item in old.split(';').filter(|s| !s.trim().is_empty()) {
                // Неразборчивая запись — вопрос к среде человека, а не к моду.
                let (names, mode) = item.split_once('=').ok_or_else(|| conflict(key))?;
                for name in names.split(',') {
                    let name = name.trim().to_ascii_lowercase();
                    if name.trim_start_matches('*').trim_end_matches(".dll") == target
                        || name == "*"
                    {
                        if order(mode) != order(wanted) {
                            return Err(conflict(key));
                        }
                        found = true;
                    }
                }
            }
            if !found {
                if !result.is_empty() && !result.ends_with(';') {
                    result.push(';')
                }
                result.push_str(rule);
            }
        }
        return Ok(result);
    }
    Err(conflict(key))
}

/// Wine смотрит на первую букву каждого слова: `native,builtin` и `n,b` — одно и то же.
#[cfg(target_os = "linux")]
fn order(mode: &str) -> Vec<Option<char>> {
    let words = mode.split(',').map(str::trim);
    words
        .map(|w| w.chars().next().map(|c| c.to_ascii_lowercase()))
        .collect()
}

#[cfg(target_os = "linux")]
fn conflict(key: &str) -> Error {
    Error::new(
        "PROXY_ENV_CONFLICT",
        "Рецепт конфликтует с настройкой среды",
        key,
        "Проверьте переменные Wine. Runekeeper оставил существующие настройки без изменений",
    )
}

#[derive(Serialize, Deserialize)]
struct Journal {
    root: PathBuf,
    identity: (u64, u64),
    files: Vec<Placement>,
    inodes: Vec<Option<u64>>,
    /// Созданные папки, родители раньше вложенных.
    #[serde(default)]
    dirs: Vec<String>,
    /// Убранные файлы. Номера не сдвигаются: от них зависит временное имя.
    #[serde(default)]
    removed: BTreeSet<usize>,
    /// Настройки, которые плагин изменил: содержимое уже сохранено, метки сессии у файла может не быть.
    #[serde(default)]
    absorbed: BTreeSet<usize>,
    operation: Operation,
    /// Новое место папки, уже названное человеку.
    #[serde(default)]
    moved: Option<PathBuf>,
}

#[derive(Serialize, Deserialize)]
enum Operation {
    Mkdir,
    Rmdir,
    Backup(usize),
    Stage(usize),
    Publish(usize),
    Conflict,
    Quarantine,
    Return,
    Remove,
    Verified,
}

async fn read(db: &Storage, id: Uuid) -> Result<Option<Journal>> {
    db.proxy_journal(id)
        .await?
        .map(|s| serde_json::from_str(&s).map_err(damaged))
        .transpose()
}

impl super::Launcher {
    /// Для экрана восстановления. `None` — эта сессия ничего не размещала.
    pub async fn proxy_report(&self, id: Uuid) -> Result<Option<ProxyReport>> {
        if self.db.proxy_journal(id).await?.is_none() {
            return Ok(None);
        }
        let installation = self.db.session(id).await?.installation_id;
        inspect(&self.db, id, &self.installation(installation).await?).await
    }

    /// Что лежит в папке игры. Папка показана одной строкой.
    pub async fn pending_proxy(&self, id: Uuid) -> Result<Vec<String>> {
        let Some(journal) = read(&self.db, id).await? else {
            return Ok(vec![]);
        };
        let top = |name: String| match name.split_once('/') {
            Some((dir, _)) => format!("{dir}/"),
            None => name,
        };
        let removed = journal.removed;
        let names: BTreeSet<_> = journal
            .files
            .into_iter()
            .enumerate()
            .filter(|(i, _)| !removed.contains(i))
            .map(|(_, p)| p.name)
            .chain(journal.dirs.into_iter().map(|d| d + "/"))
            .map(top)
            .collect();
        Ok(names.into_iter().collect())
    }
}

#[cfg(not(target_os = "linux"))]
pub(super) async fn deploy(
    _: &Storage,
    _: Uuid,
    _: &GameInstallation,
    _: &ProxyPlan,
) -> Result<()> {
    Err(unsupported())
}
#[cfg(not(target_os = "linux"))]
pub(super) async fn verify(_: &Storage, _: Uuid, _: &GameInstallation) -> Result<()> {
    Err(unsupported())
}

#[cfg(not(target_os = "linux"))]
pub(super) async fn restore(_: &Storage, _: Uuid, _: &GameInstallation) -> Result<()> {
    Err(unsupported())
}

#[cfg(not(target_os = "linux"))]
pub(super) async fn inspect(
    _: &Storage,
    _: Uuid,
    _: &GameInstallation,
) -> Result<Option<ProxyReport>> {
    Ok(None)
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    #[test]
    fn environment_is_additive() {
        let key = "WINEDLLOVERRIDES";
        assert_eq!(
            merge(key, Some("foo=b;bar=n"), "dxgi=n,b").unwrap(),
            "foo=b;bar=n;dxgi=n,b"
        );
        assert_eq!(
            merge(key, Some("foo,DXGI.dll=n,b"), "dxgi=n,b").unwrap(),
            "foo,DXGI.dll=n,b"
        );
        assert!(merge(key, Some("*dxgi=b"), "dxgi=n,b").is_err());
        assert_eq!(merge(key, Some("dxgi=n"), "dxgi=n").unwrap(), "dxgi=n");
        assert!(merge(key, Some("dxgi=n,b"), "dxgi=n").is_err());
        assert!(merge("DXVK_LOG_LEVEL", Some("info"), "warn").is_err());
    }
}
