//! Правка настроек готовой сборки: приватные конфиги заново собираются из библиотеки.
//!
//! Новые файлы ложатся в новый слот `runtime-<хеш>` до транзакции профиля. Поэтому после сбоя
//! профиль указывает на прежние файлы, а снимок возвращает прежние настройки без перезаписи.
use std::{
    collections::BTreeMap,
    fs::{self, File},
    io::{Read, Write},
    path::{Path, PathBuf},
};

use er_core::{
    Error, Profile, Result, Sha256, Snapshot,
    managed::{Recipe, Role, Settings, invalid},
    normalized_key,
};
use er_storage::{
    GameRevision, Storage, Workspace, check_dir_chain, check_library_parent, ensure_space,
    is_safe_dir, remove_dir_bounded,
};
use uuid::Uuid;

use super::{Diff, io_error, settings};
use crate::{
    archive::{regular, write_error},
    import,
};

/// Предел одного конфига: тот же, что при проверке запуска.
const MAX_CONFIG: u64 = 8 << 20;

type Configs = BTreeMap<String, Vec<u8>>;

#[derive(Debug)]
pub struct Reconfigured {
    /// Сборка до правки. `None` — менять было нечего.
    pub snapshot: Option<Snapshot>,
    /// Файлы, изменённые вручную, отложены в `changed-config-*` рядом с новыми.
    pub kept: bool,
}

/// Папка приватных конфигов профиля. То же правило, что у проверки запуска в er-launch.
pub fn config_dir(ws: &Workspace, profile: &Profile) -> Result<PathBuf> {
    let root = ws.profile_dir(profile.id);
    match profile.settings["config_slot"].as_str() {
        None => Ok(root.join("runtime-workspace")),
        Some(slot) => {
            let hash: Sha256 = slot.parse()?;
            Ok(root.join(format!("runtime-{hash}")))
        }
    }
}

fn config_hashes(profile: &Profile) -> Result<BTreeMap<String, Sha256>> {
    let hashes = profile.settings["managed"]["config_hashes"].clone();
    let hashes: BTreeMap<String, Sha256> = serde_json::from_value(hashes).map_err(invalid)?;
    for name in hashes.keys() {
        normalized_key(name)?;
    }
    Ok(hashes)
}

/// Файл с этим хешем, до которого не ведёт ни одна ссылка.
fn read_checked(root: &Path, name: &str, expected: Sha256) -> Option<Vec<u8>> {
    let mut path = root.to_owned();
    for part in name.split('/') {
        is_safe_dir(&path.symlink_metadata().ok()?).then_some(())?;
        path.push(part);
    }
    let meta = path.symlink_metadata().ok()?;
    if !meta.is_file() || !regular(&meta) || meta.len() > MAX_CONFIG {
        return None;
    }
    let mut bytes = vec![];
    let file = File::open(path).ok()?;
    file.take(MAX_CONFIG + 1).read_to_end(&mut bytes).ok()?;
    (Sha256::of(&bytes) == expected).then_some(bytes)
}

/// Приватные конфиги, которые изменились или пропали после создания сборки.
/// Блокирующая операция.
pub fn config_drift(ws: &Workspace, profile: &Profile) -> Result<Vec<String>> {
    let dir = config_dir(ws, profile)?;
    let changed = config_hashes(profile)?.into_iter();
    let changed = changed.filter(|(name, hash)| read_checked(&dir, name, *hash).is_none());
    Ok(changed.map(|(name, _)| name).collect())
}

/// Записывает конфиги в новую папку. Её имена сохраняет на диск вызывающий.
pub(super) fn write_configs(dir: &Path, configs: &Configs) -> Result<()> {
    for (name, bytes) in configs {
        let path = dir.join(name);
        let error = |e| write_error(&path, &e);
        fs::create_dir_all(path.parent().unwrap()).map_err(error)?;
        let mut file = File::create_new(&path).map_err(error)?;
        file.write_all(bytes).map_err(error)?;
        file.sync_all().map_err(error)?;
    }
    Ok(())
}

/// Публикует слот одним переименованием. `slot` ещё не существует.
fn publish(slot: &Path, configs: &Configs) -> Result<()> {
    let parent = slot.parent().expect("слот внутри папки профиля");
    check_dir_chain(slot, 2)?;
    fs::create_dir_all(parent).map_err(|e| write_error(parent, &e))?;
    let stage = parent.join(format!(".config-{}", Uuid::new_v4()));
    let result = (|| {
        fs::create_dir(&stage).map_err(|e| write_error(&stage, &e))?;
        write_configs(&stage, configs)?;
        import::sync_dirs(&stage, configs.keys().map(String::as_str))?;
        fs::rename(&stage, slot).map_err(|e| write_error(slot, &e))?;
        import::sync_dir(parent)
    })();
    if result.is_err() {
        let _ = remove_dir_bounded(&stage, parent);
    }
    result
}

fn render(recipe: &Recipe, library: &Configs, user: &Settings) -> Result<(Configs, Diff)> {
    settings::validate(user, &recipe.allowed_values)?;
    if user.keys().any(|path| !library.contains_key(path)) {
        return Err(invalid("Настройки вне выбранных конфигов"));
    }
    let mut diff = Diff::new();
    let mut configs = Configs::new();
    for (path, data) in library {
        let bytes = settings::render(
            path,
            data.clone(),
            user,
            &recipe.mandatory,
            &recipe.allowed_values,
            &mut diff,
        )?;
        configs.insert(path.clone(), bytes);
    }
    Ok((configs, diff))
}

/// Заменяет пользовательские настройки сборки. `user` — все значения, а не только новые.
///
/// Профиль и снимок прежней сборки записываются одной транзакцией. Обязательные значения релиза
/// по-прежнему отклоняют противоречащую им настройку. Если прежние файлы меняли вручную,
/// они целиком откладываются, а для снимка заново собираются исходные.
pub async fn reconfigure(
    ws: &Workspace,
    db: &Storage,
    profile_id: Uuid,
    mut user: Settings,
) -> Result<Reconfigured> {
    let _guard = import::lock(ws)?;
    let before = db.profile(profile_id).await?;
    let base = before
        .overhaul
        .filter(|_| before.settings["managed"].is_object());
    let base = base.ok_or_else(|| invalid("У профиля нет манифеста основы"))?;
    let recipe = before.settings["managed"]["recipe"].clone();
    let recipe: Recipe = serde_json::from_value(recipe).map_err(invalid)?;
    let old: Settings =
        serde_json::from_value(before.settings["overrides"].clone()).unwrap_or_default();
    user.retain(|_, keys| !keys.is_empty());

    let root = ws.mod_version_dir(base.mod_id, base.version_id);
    let files = db.mod_files(base.version_id).await?;
    let (workspace, profile) = (ws.clone(), before.clone());
    let work = move || {
        let drift = config_drift(&workspace, &profile)?;
        if drift.is_empty() && user == old {
            return Ok(None);
        }
        check_library_parent(&root)?;
        let mut library = Configs::new();
        for item in recipe.components.iter().filter(|c| c.role == Role::Config) {
            let path = &item.relative_path;
            let known = files.iter().find(|f| f.managed_path == *path);
            let data = known.and_then(|f| read_checked(&root, path, f.content_hash));
            let data = data.ok_or_else(|| {
                Error::new(
                    "MOD_FILES_DAMAGED",
                    "Файлы основы в библиотеке изменились или пропали",
                    path,
                    "Восстановите версию на странице мода и повторите",
                )
            })?;
            library.insert(path.clone(), data);
        }
        let (configs, diff) = render(&recipe, &library, &user)?;
        let size = configs.values().map(|v| v.len() as u64).sum();
        ensure_space(&workspace.locations().data, size)?;

        let hashes: BTreeMap<_, _> = configs
            .iter()
            .map(|(path, bytes)| (path, Sha256::of(bytes)))
            .collect();
        let mut after = profile.clone();
        after.settings["managed"]["diff"] = serde_json::to_value(diff).map_err(invalid)?;
        after.settings["managed"]["config_hashes"] =
            serde_json::to_value(hashes).map_err(invalid)?;
        after.settings["overrides"] = serde_json::to_value(user).map_err(invalid)?;
        // Слот всегда новый: прежние файлы остаются снимку, даже если значения те же.
        let slot = Sha256::of(Uuid::new_v4().as_bytes());
        after.settings["config_slot"] = slot.to_string().into();
        publish(&config_dir(&workspace, &after)?, &configs)?;
        // Исходные файлы снимка нужны, только если нынешние меняли вручную.
        let original = (!drift.is_empty())
            .then(|| render(&recipe, &library, &old).ok())
            .flatten();
        Ok(Some((after, original.map(|(configs, _)| configs))))
    };
    let done = tokio::task::spawn_blocking(work)
        .await
        .map_err(io_error)??;
    let Some((after, original)) = done else {
        return Ok(Reconfigured {
            snapshot: None,
            kept: false,
        });
    };

    let committed = async {
        let games = db.installations().await?;
        let game = games.into_iter().find(|g| g.id == before.installation_id);
        let game = game.ok_or_else(|| invalid("Не найдена игра"))?;
        let game = GameRevision {
            version: game.version,
            regulation_hash: game.regulation_hash,
        };
        db.commit_version_change(&before, &after, &game).await
    };
    let snapshot = match committed.await {
        Ok(snapshot) => snapshot,
        Err(error) => {
            // Ошибка могла прийти и после записи: слот, на который смотрит профиль, не трогаем.
            if db.profile(profile_id).await.is_ok_and(|now| now == before) {
                let slot = config_dir(ws, &after)?;
                let _ = remove_dir_bounded(&slot, &ws.profile_dir(profile_id));
            }
            return Err(error);
        }
    };

    // Профиль уже на новых файлах. Если отложить прежние не удалось, правки остаются в их папке.
    let previous = config_dir(ws, &before)?;
    let kept = original.is_some_and(|original| {
        let copy = ws
            .profile_dir(profile_id)
            .join(format!("changed-config-{}", Uuid::new_v4()));
        let moved = fs::rename(&previous, copy).is_ok();
        if moved {
            let _ = publish(&previous, &original);
        }
        moved
    });
    Ok(Reconfigured {
        snapshot: Some(snapshot),
        kept,
    })
}
