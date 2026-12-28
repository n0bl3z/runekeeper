//! Раздел «Свои proxy DLL». Рецепт и копию файлов хранит er-storage, в папку игры их кладёт только
//! er-launch через журнал C04.
use std::{
    collections::HashMap,
    fs::File,
    io::{Read, Seek, SeekFrom},
    path::{Path, PathBuf},
};

use er_core::{Error, FileRole, Result};
use er_storage::{
    OwnChanges, OwnProxy, Workspace, build_own_proxy, inspect_own_proxy, list_files,
    remove_own_files, remove_revision,
};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{
    core::{Core, blocking, lock, not_found},
    views::{IssueView, errors},
};

#[derive(Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PickKind {
    Dll,
    File,
    Folder,
}

/// Выбранное в системном диалоге. Пути окно не получает и не присылает.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PickedView {
    pub id: Uuid,
    pub name: String,
    pub folder: bool,
    pub files: usize,
    pub size_bytes: u64,
    /// Подсказка по имени файла. `None` — имя подмены вводит человек, а DLL, возможно, обычная.
    pub target: Option<String>,
    pub pe_x64: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OwnProxyInput {
    pub id: Option<Uuid>,
    pub title: String,
    pub target: String,
    pub load_order: Option<String>,
    /// Номер выбранной DLL. При правке `None` оставляет прежнюю.
    pub dll: Option<Uuid>,
    /// Номера добавленных файлов и папок.
    pub add: Vec<Uuid>,
    /// Прежние сопутствующие файлы, которые нужно убрать.
    pub remove: Vec<String>,
    /// Человек подтвердил, что доверяет этой DLL.
    pub trusted: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OwnProxyView {
    pub id: Uuid,
    pub title: String,
    pub target: String,
    pub load_order: Option<String>,
    /// Все файлы, кроме самой DLL.
    pub files: Vec<String>,
    pub size_bytes: u64,
    pub sha256: Option<String>,
    pub folder: String,
    pub pe_x64: bool,
    /// Профили, где она включена.
    pub profiles: Vec<Uuid>,
    /// Папка в хранилище отличается от принятой.
    pub changes: Option<ChangesView>,
    /// Папку не удалось сверить.
    pub issue: Option<IssueView>,
}

#[derive(Debug, Serialize)]
pub struct ChangesView {
    /// Состав, который показали. Принять можно только его.
    pub digest: String,
    #[serde(flatten)]
    pub list: OwnChanges,
}

/// Заголовок PE с машиной x64. Неожиданный формат только показываем.
fn pe_x64(path: &Path) -> bool {
    let read = || -> std::io::Result<bool> {
        let mut file = File::open(path)?;
        let (mut dos, mut pe) = ([0; 64], [0; 6]);
        file.read_exact(&mut dos)?;
        let at = u32::from_le_bytes([dos[60], dos[61], dos[62], dos[63]]);
        file.seek(SeekFrom::Start(at.into()))?;
        file.read_exact(&mut pe)?;
        Ok(dos.starts_with(b"MZ") && pe == *b"PE\0\0\x64\x86")
    };
    read().unwrap_or(false)
}

/// «dxgi (1).dll» — скорее всего, dxgi.dll. Это подсказка, решает человек.
fn suggest(name: &str) -> Option<String> {
    let name = name.to_ascii_lowercase();
    name.strip_suffix(".dll")?
        .split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
        .map(|part| format!("{part}.dll"))
        .find(|dll| er_providers::file_role(dll) == FileRole::Proxy)
}

fn view(workspace: &Workspace, item: OwnProxy, profiles: Vec<Uuid>) -> Result<OwnProxyView> {
    let folder = item.files_dir(workspace);
    // Одна нечитаемая папка не прячет остальные: её можно вернуть к прежней версии или удалить.
    let (changes, issue) = match inspect_own_proxy(workspace, &item) {
        Ok((list, digest)) => {
            let digest = digest.to_string();
            let changed = list != OwnChanges::default();
            (changed.then_some(ChangesView { digest, list }), None)
        }
        Err(e) => (
            Some(ChangesView {
                digest: String::new(),
                list: OwnChanges::default(),
            }),
            errors(&[e]).pop(),
        ),
    };
    let dll = item.files.iter().find(|f| f.path == item.target);
    Ok(OwnProxyView {
        sha256: dll.map(|f| f.sha256.to_string()),
        pe_x64: pe_x64(&folder.join(&item.target)),
        size_bytes: item.files.iter().map(|f| f.size).sum(),
        files: (item.files.into_iter().map(|f| f.path))
            .filter(|p| *p != item.target)
            .collect(),
        folder: folder.display().to_string(),
        changes,
        issue,
        id: item.id,
        title: item.title,
        target: item.target,
        load_order: item.load_order,
        profiles,
    })
}

/// Файлы новой ревизии: оставшиеся прежние и только что выбранные.
fn sources(
    workspace: &Workspace,
    old: Option<&OwnProxy>,
    input: &OwnProxyInput,
    picked: &HashMap<Uuid, PathBuf>,
) -> Result<Vec<(PathBuf, String)>> {
    let mut found = Vec::new();
    if let Some(old) = old {
        if inspect_own_proxy(workspace, old)?.0 != OwnChanges::default() {
            return Err(changed(&old.title));
        }
        // Эта папка только что сверена с рецептом.
        let dir = old.files_dir(workspace);
        for file in &old.files {
            let from = dir.join(&file.path);
            if file.path != old.target {
                if !input.remove.contains(&file.path) {
                    found.push((from, file.path.clone()));
                }
            } else if input.dll.is_none() {
                found.push((from, input.target.clone()));
            }
        }
    }
    let path = |id: &Uuid| {
        let path = picked.get(id);
        path.ok_or_else(|| not_found("Выбранный файл уже недоступен, выберите его снова", *id))
    };
    if let Some(id) = &input.dll {
        found.push((path(id)?.clone(), input.target.clone()));
    }
    for id in &input.add {
        let from = path(id)?;
        let name = file_name(from)?;
        if from.is_dir() {
            let inside = list_files(from)?.into_iter();
            found.extend(inside.map(|(path, rest)| (path, format!("{name}/{rest}"))));
        } else {
            found.push((from.clone(), name));
        }
    }
    Ok(found)
}

fn file_name(path: &Path) -> Result<String> {
    let name = path.file_name().and_then(|n| n.to_str());
    name.map(Into::into).ok_or_else(|| {
        Error::new(
            "PROXY_INPUT",
            "Имя файла не подходит",
            path.display(),
            "Переименуйте файл и выберите его снова",
        )
    })
}

fn changed(title: &str) -> Error {
    Error::new(
        "PROXY_STORAGE_CHANGED",
        "Файлы своей DLL в хранилище изменились",
        title,
        "Сначала примите новую версию или верните прежнюю",
    )
}

impl Core {
    pub async fn own_proxies(&self) -> Result<Vec<OwnProxyView>> {
        let links = self.db.proxy_links().await?;
        let mut views = Vec::new();
        for item in self.db.own_proxies().await? {
            let used = links.iter().filter(|(_, proxy)| *proxy == item.id);
            let profiles = used.map(|(profile, _)| *profile).collect();
            let workspace = self.workspace.clone();
            views.push(blocking(move || view(&workspace, item, profiles)).await??);
        }
        Ok(views)
    }

    pub async fn pick_own_proxy(&self, kind: PickKind, path: PathBuf) -> Result<PickedView> {
        let from = path.clone();
        let view = blocking(move || {
            let name = file_name(&from)?;
            let files = if kind == PickKind::Folder {
                list_files(&from)?
            } else {
                vec![(from.clone(), name.clone())]
            };
            let size = files.iter().filter_map(|(p, _)| p.metadata().ok());
            Ok::<_, Error>(PickedView {
                id: Uuid::new_v4(),
                folder: kind == PickKind::Folder,
                files: files.len(),
                size_bytes: size.map(|m| m.len()).sum(),
                target: suggest(&name),
                pe_x64: kind == PickKind::Dll && pe_x64(&from),
                name,
            })
        })
        .await??;
        lock(&self.own_picks).insert(view.id, path);
        Ok(view)
    }

    /// Добавляет DLL или правит существующую. Ошибка ничего не меняет.
    pub async fn save_own_proxy(&self, mut input: OwnProxyInput) -> Result<Uuid> {
        if input.dll.is_some() && !input.trusted {
            return Err(Error::new(
                "PROXY_RISK",
                "Нужно подтвердить, что вы доверяете этой DLL",
                &input.target,
                "Отметьте согласие и повторите",
            ));
        }
        input.target = input.target.trim().to_owned();
        let old = match input.id {
            Some(id) => Some(self.db.own_proxy(id).await?),
            None => None,
        };
        let picked = lock(&self.own_picks).clone();
        let mut item = OwnProxy {
            id: input.id.unwrap_or_else(Uuid::new_v4),
            title: input.title.trim().to_owned(),
            target: input.target.clone(),
            load_order: input.load_order.clone(),
            revision: Uuid::nil(),
            files: vec![],
            created_at: 0,
        };
        let workspace = self.workspace.clone();
        let before = old.clone();
        let item = blocking(move || {
            let files = sources(&workspace, before.as_ref(), &input, &picked)?;
            build_own_proxy(&workspace, &mut item, &files)?;
            Ok::<_, Error>(item)
        })
        .await??;
        self.commit_own(old, &item).await?;
        lock(&self.own_picks).clear();
        Ok(item.id)
    }

    /// Папка в хранилище изменилась: принять её (хеши пересчитываются) или вернуть прежнюю.
    pub async fn resolve_own_proxy(&self, id: Uuid, digest: String, accept: bool) -> Result<()> {
        let old = self.db.own_proxy(id).await?;
        let (workspace, before) = (self.workspace.clone(), old.clone());
        let item = blocking(move || {
            let mut item = before.clone();
            let seen = inspect_own_proxy(&workspace, &before);
            if seen.map_or_else(|_| String::new(), |(_, d)| d.to_string()) != digest {
                return Err(Error::new(
                    "PLAN_EXPIRED",
                    "Файлы изменились ещё раз",
                    &before.title,
                    "Посмотрите новый список и повторите",
                ));
            }
            let files = if accept {
                list_files(&before.files_dir(&workspace))?
            } else {
                let dir = before.dir(&workspace).join("original");
                let kept = before.files.iter();
                kept.map(|f| (dir.join(&f.path), f.path.clone())).collect()
            };
            build_own_proxy(&workspace, &mut item, &files)?;
            if !accept && item.files != before.files {
                remove_revision(&workspace, item.id, item.revision)?;
                return Err(Error::new(
                    "PROXY_ORIGINAL_DAMAGED",
                    "Прежняя копия тоже изменена, вернуть её нельзя",
                    &before.title,
                    "Примите новую версию или выберите файлы заново",
                ));
            }
            Ok(item)
        })
        .await??;
        self.commit_own(Some(old), &item).await
    }

    /// Запись переключается на новую ревизию, затем стирается ненужная папка.
    async fn commit_own(&self, old: Option<OwnProxy>, item: &OwnProxy) -> Result<()> {
        let saved = self
            .db
            .save_own_proxy(item, old.as_ref().map(|o| o.revision))
            .await;
        let unused = if saved.is_ok() {
            old.map(|o| o.revision)
        } else {
            Some(item.revision)
        };
        if let Some(revision) = unused {
            let (workspace, id) = (self.workspace.clone(), item.id);
            // Лишняя папка места в игре не занимает и запуску не мешает.
            let _ = blocking(move || remove_revision(&workspace, id, revision)).await?;
        }
        saved
    }

    pub async fn remove_own_proxy(&self, id: Uuid) -> Result<()> {
        self.db.delete_own_proxy(id).await?;
        let workspace = self.workspace.clone();
        blocking(move || remove_own_files(&workspace, id)).await?
    }

    pub async fn set_own_proxy(&self, input: OwnProxySwitch) -> Result<()> {
        self.db
            .set_profile_proxy(input.profile_id, input.id, input.enabled, input.replace)
            .await
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OwnProxySwitch {
    pub id: Uuid,
    pub profile_id: Uuid,
    pub enabled: bool,
    /// Выключить в этом профиле другую DLL с тем же именем.
    #[serde(default)]
    pub replace: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn target_is_only_a_hint() {
        for (name, hint) in [
            ("dxgi.dll", Some("dxgi.dll")),
            ("DXGI (1).dll", Some("dxgi.dll")),
            ("my-winmm-2.dll", Some("winmm.dll")),
            ("my_mod.dll", None),
            ("dxgi.txt", None),
        ] {
            assert_eq!(suggest(name).as_deref(), hint, "{name}");
        }
    }
}
