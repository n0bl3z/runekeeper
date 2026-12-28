//! C04. Рецепт — часть проверенной версии мода, а не указание пути из IPC.
//! Обычные package/native остаются у ME3. Только явное requiresGameRoot допускает
//! временную публикацию графической DLL. Никаких команд или расширений списка имён.
//! «Свои DLL» человек добавил и включил сам: рецепт собрал лаунчер, путь размещения тот же.
use std::path::PathBuf;

use er_core::{Error, GameInstallation, Profile, Result, Sha256};
use er_storage::{OwnProxy, Storage, Workspace};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::SessionPlan;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
pub(super) use linux::{deploy, restore, verify};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Placement {
    pub source: PathBuf,
    pub name: String,
    pub sha256: Sha256,
    pub size: u64,
    /// Только явно закреплённый уже существующий конфиг: копируем и сверяем, не заменяем.
    pub keep_existing: bool,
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
        "Нужен runekeeper-proxy.json с точными хешами графической DLL и её настроек. Проверьте источник и версию мода",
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
                versions.push((workspace.mod_version_dir(m, v), files));
            }
        }
        let root = game.game_root.clone();
        let (game, workspace) = (game.clone(), workspace.clone());
        let (files, env) =
            super::blocking(move || linux::plan(&game, versions, &workspace, &own)).await?;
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
                let (names, mode) = item.split_once('=').ok_or_else(|| invalid(key))?;
                for name in names.split(',') {
                    let name = name.trim().to_ascii_lowercase();
                    if name.trim_start_matches('*').trim_end_matches(".dll") == target
                        || name == "*"
                    {
                        if mode.trim() != wanted {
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
    operation: Operation,
}

#[derive(Serialize, Deserialize)]
enum Operation {
    Mkdir,
    Rmdir,
    Backup(usize),
    Stage(usize),
    Publish(usize),
    Quarantine,
    Return,
    Remove,
    Verified,
}

async fn read(db: &Storage, id: Uuid) -> Result<Option<Journal>> {
    db.proxy_journal(id)
        .await?
        .map(|s| serde_json::from_str(&s).map_err(invalid))
        .transpose()
}

impl super::Launcher {
    /// Что лежит в папке игры. Папка показана одной строкой.
    pub async fn pending_proxy(&self, id: Uuid) -> Result<Vec<String>> {
        let Some(journal) = read(&self.db, id).await? else {
            return Ok(vec![]);
        };
        let top = |name: String| match name.split_once('/') {
            Some((dir, _)) => format!("{dir}/"),
            None => name,
        };
        let names: std::collections::BTreeSet<_> = journal
            .files
            .into_iter()
            .map(|p| p.name)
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
