//! C04. Рецепт — часть проверенной версии мода, а не указание пути из IPC.
//! Обычные package/native остаются у ME3. Только явное requiresGameRoot допускает
//! временную публикацию графической DLL. Никаких команд или расширений списка имён.
use std::path::PathBuf;

use er_core::{Error, GameInstallation, Profile, Result, Sha256};
use er_storage::{Storage, Workspace};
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

/// Папки Game нет или на её месте другая. Только этот случай человек может закрыть без уборки.
pub(super) const FOLDER_MISSING: &str = "PROXY_FOLDER_MISSING";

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
    plan: &mut SessionPlan,
) -> Result<()> {
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (db, workspace, profile, game, plan);
        Err(unsupported())
    }
    #[cfg(target_os = "linux")]
    {
        let mut versions = Vec::new();
        for (m, v) in profile.active_versions() {
            let files = db.mod_files(v).await?;
            if files.iter().any(|f| f.role == er_core::FileRole::Proxy) {
                versions.push((workspace.mod_version_dir(m, v), files));
            }
        }
        let root = game.game_root.clone();
        let game = game.clone();
        let (files, env) = super::blocking(move || linux::plan(&game, versions)).await?;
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
            let (target, _) = rule.split_once('=').ok_or_else(|| invalid(key))?;
            let mut found = false;
            for item in old.split(';').filter(|s| !s.trim().is_empty()) {
                let (names, mode) = item.split_once('=').ok_or_else(|| conflict(key))?;
                for name in names.split(',') {
                    let name = name.trim().to_ascii_lowercase();
                    if name.trim_start_matches('*').trim_end_matches(".dll") == target
                        || name == "*"
                    {
                        if !native_first(mode) {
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

/// Wine различает режимы по первой букве: `native,builtin` — то же, что `n,b`.
#[cfg(target_os = "linux")]
fn native_first(mode: &str) -> bool {
    let first = |s: &str| s.trim().chars().next().map(|c| c.to_ascii_lowercase());
    mode.split(',').map(first).eq([Some('n'), Some('b')])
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
    operation: Operation,
}

#[derive(Serialize, Deserialize)]
enum Operation {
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
    /// Папка игры и имена файлов, которые в ней ещё не разобраны.
    pub async fn pending_proxy(&self, id: Uuid) -> Result<Option<(PathBuf, Vec<String>)>> {
        let journal = read(&self.db, id).await?;
        Ok(journal.map(|j| (j.root, j.files.into_iter().map(|p| p.name).collect())))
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
        assert!(merge("DXVK_LOG_LEVEL", Some("info"), "warn").is_err());
    }
}
