//! Предпросмотр и импорт. Порядок: staging → библиотека → запись в БД.
//!
//! Папка `staging/import-<мод>_<версия>` существует от начала распаковки до записи в БД
//! и служит журналом: по ней `recover` находит и убирает незавершённый импорт.
use std::{
    collections::BTreeSet,
    fs::{self, File, TryLockError},
    io,
    ops::ControlFlow,
    path::{Path, PathBuf},
    sync::Arc,
};

use er_core::{
    Compatibility, Error, FileRole, Mod, ModFile, ModVersion, Provider, Result, Sha256, now,
};
use er_storage::{
    FreedVersion, Integrity, RemovalPlan, SnapshotRemovalPlan, Storage, Workspace, check_dir_chain,
    check_library_parent, ensure_space, is_safe_dir, remove_dir_bounded, verify_files,
};
use serde::Serialize;
use serde_json::json;
use uuid::Uuid;

use crate::{
    archive::{Archive, ArchiveEntry, ArchiveFormat, Limits, Progress, changed, write_error},
    layout::{FileHint, Layout, LayoutChoice, Roots, layout, optional_kind, role},
    split::{self, Split},
};

const PREFIX: &str = "import-";
const SNAPSHOT_PREFIX: &str = "snapshot-";
const CONTENT: &str = "content";

/// Снимает блокировку явно: закрытия файла мало, пока копия дескриптора есть у процесса,
/// запущенного параллельно и ещё не дошедшего до `exec`.
pub(crate) struct FileLock(pub(crate) File);

impl Drop for FileLock {
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}

/// Данные для окна установки. На диск ничего не записано.
#[derive(Debug, Serialize)]
pub struct ImportPreview {
    pub format: ArchiveFormat,
    pub archive_hash: Sha256,
    pub archive_size: u64,
    /// Имя файла без расширения или имя папки.
    pub suggested_name: String,
    pub entries: Vec<ArchiveEntry>,
    /// Варианты папок. Пользователь может указать и любую другую папку архива.
    pub package_roots: Vec<String>,
    pub native_roots: Vec<String>,
    /// `None` — уверенности нет, раскладку выбирает пользователь.
    pub recommended: Option<Layout>,
    /// Версии, уже установленные из этого архива.
    pub installed: Vec<ModVersion>,
    /// Журналы, копии, дампы и другие загрузчики: по умолчанию не ставятся.
    pub optional: Vec<FileHint>,
    /// В папке несколько независимых модов.
    pub split: Option<Split>,
}

impl ImportPreview {
    /// Файлы, роли и предупреждения для выбранных папок.
    pub fn layout(&self, choice: &LayoutChoice) -> Result<Layout> {
        layout(&self.entries, choice)
    }

    /// Раскладка одного мода из набора файлов, который собрал человек.
    pub fn split_layout(&self, files: &[String]) -> Result<Layout> {
        layout(
            &self.entries,
            &split::choice(files.iter().cloned().collect())?,
        )
    }
}

#[derive(Clone, Debug)]
pub enum Target {
    NewMod {
        name: String,
        author: Option<String>,
        source_url: Option<String>,
    },
    /// Новая версия мода из библиотеки. Прежние версии не меняются.
    ExistingMod(Uuid),
}

#[derive(Clone, Debug)]
pub struct ImportRequest {
    /// Архив или распакованная папка.
    pub archive: PathBuf,
    /// Из предпросмотра: другой файл с тем же именем установлен не будет.
    pub archive_hash: Sha256,
    pub layout: LayoutChoice,
    pub target: Target,
    pub version_label: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "status", content = "version", rename_all = "snake_case")]
pub enum Outcome {
    Installed(ModVersion),
    /// Та же версия уже установлена. Повреждённые файлы восстановлены при необходимости.
    AlreadyInstalled(ModVersion),
}

/// Осматривает архив или папку, ничего не записывая.
pub async fn preview(
    db: &Storage,
    path: &Path,
    limits: Limits,
    progress: impl FnMut(Progress) -> ControlFlow<()> + Send + 'static,
) -> Result<ImportPreview> {
    let (archive, _) = open(path.to_owned(), limits, progress).await?;
    let roots = Roots::find(&archive.files);
    let name = match archive.format {
        ArchiveFormat::Folder => path.file_name(),
        _ => path.file_stem(),
    };
    let name = name.unwrap_or_default().to_string_lossy();
    let optional = archive.files.iter().map(|f| f.path.as_str());
    let optional = optional.filter(|p| optional_kind(p).is_some());
    Ok(ImportPreview {
        optional: optional.map(|p| FileHint::new(p, role(p))).collect(),
        // Архив — это один мод со всеми своими DLL, папка может быть общей.
        split: (archive.format == ArchiveFormat::Folder)
            .then(|| split::suggest(&archive.files, &name))
            .flatten(),
        format: archive.format,
        archive_hash: archive.hash,
        archive_size: archive.size,
        suggested_name: name.into_owned(),
        recommended: roots.recommended(&archive.files),
        package_roots: roots.package.into_iter().collect(),
        native_roots: roots.native.into_iter().collect(),
        installed: db.versions_by_archive(archive.hash).await?,
        entries: archive.files,
    })
}

/// Устанавливает архив или папку в библиотеку. Одновременно идёт только один импорт.
/// Отменять через `progress`, а не сбросом future: иначе уборка отложится до `recover`.
pub async fn import(
    workspace: &Workspace,
    db: &Storage,
    request: ImportRequest,
    limits: Limits,
    progress: impl FnMut(Progress) -> ControlFlow<()> + Send + 'static,
) -> Result<Outcome> {
    let lock = Arc::new(lock(workspace)?);
    clean_locked(workspace, db).await?;

    let version_id = Uuid::new_v4();
    let (new_mod, mod_id) = match request.target {
        Target::NewMod {
            name,
            author,
            source_url,
        } => {
            let item = Mod {
                classification: Default::default(),
                id: Uuid::new_v4(),
                name,
                author,
                provider: Provider::Local,
                provider_game: None,
                provider_mod_id: None,
                source_url,
                created_at: now(),
            };
            item.validate()?;
            let id = item.id;
            (Some(item), id)
        }
        Target::ExistingMod(id) => (None, id),
    };
    let source = request.archive.file_name().unwrap_or_default();
    let mut version = ModVersion {
        id: version_id,
        mod_id,
        version_label: request.version_label,
        provider_file_id: None,
        archive_hash: Some(request.archive_hash),
        manifest: json!({
            "schema_version": 1,
            "source_file": source.to_string_lossy(),
        }),
        installed_at: now(),
        compatibility: Compatibility::Unknown,
    };
    version.validate()?;

    let (mut archive, mut progress) = open(request.archive, limits, progress).await?;
    if archive.hash != request.archive_hash {
        return Err(changed());
    }
    version.manifest["format"] = json!(archive.format);
    let mut choice = request.layout;
    choice.normalize(&archive.files);
    version.manifest["layout"] = json!(choice);
    let same = db.versions_by_archive(archive.hash).await?;
    let repair = same
        .into_iter()
        .find(|v| v.manifest["layout"] == version.manifest["layout"]);
    let (mod_id, version_id) = if let Some(found) = &repair {
        if verify_version(workspace, db, found.id).await?.intact() {
            return Ok(Outcome::AlreadyInstalled(found.clone()));
        }
        if !db.plan_removal(found.id).await?.sessions.is_empty() {
            return Err(Error::new(
                "PROFILE_IN_SESSION",
                "Версия занята сессией",
                found.id,
                "Завершите игру и восстановление",
            ));
        }
        (found.mod_id, found.id)
    } else {
        (mod_id, version_id)
    };
    if repair.is_none() && new_mod.is_none() {
        check_existing(db, &version).await?;
    }
    let layout = layout(&archive.files, &choice)?;

    let staging = workspace.staging_dir();
    let job = staging.join(format!("{PREFIX}{mod_id}_{version_id}"));
    let target = workspace.mod_version_dir(mod_id, version_id);
    let repairing = repair.is_some();
    check_library_parent(&target)?;
    // Чужая застрявшая уборка не мешает, своя должна закончиться до ремонта.
    finish(workspace, db, &job, mod_id, version_id).await?;
    let work = {
        let (job, lock) = (job.clone(), lock.clone());
        blocking(move || {
            let _lock = lock; // держим, даже если future сбросили
            ensure_space(&staging, layout.total_size.saturating_add(limits.min_free))?;
            let files = unpack(&mut archive, layout, &job, &mut progress)?;
            if !repairing {
                publish(&job.join(CONTENT), &target)?;
            }
            Ok(files)
        })
        .await
    };
    if let Some(found) = repair {
        let result = match work {
            Ok(files) => replace(db, workspace, &found, &files, &job.join(CONTENT)).await,
            Err(e) => Err(e),
        };
        finish(workspace, db, &job, mod_id, version_id).await?;
        result?;
        return Ok(Outcome::AlreadyInstalled(found));
    }
    let result = match work {
        Ok(files) => db.add_mod_version(new_mod.as_ref(), &version, &files).await,
        Err(error) => Err(error),
    };
    // Успех или нет, решает запись в БД. Если уборка не удалась, её повторит `recover`.
    let finished = finish(workspace, db, &job, mod_id, version_id).await;
    match (result, finished) {
        (Ok(()), _) | (Err(_), Ok(true)) => Ok(Outcome::Installed(version)),
        (Err(error), _) => Err(error),
    }
}

/// Один мод из общей папки: название и файлы, которые собрал человек.
#[derive(Clone, Debug)]
pub struct ImportedMod {
    pub name: String,
    pub files: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct ModsRequest {
    pub archive: PathBuf,
    /// Из предпросмотра, как в `ImportRequest`.
    pub archive_hash: Sha256,
    pub version_label: String,
    pub mods: Vec<ImportedMod>,
}

/// Ставит несколько новых модов из одного источника: либо все, либо ни одного.
/// Каждый мод ведёт свой журнал в staging, а точка фиксации у всех одна — запись в БД.
pub async fn import_mods(
    workspace: &Workspace,
    db: &Storage,
    request: ModsRequest,
    limits: Limits,
    progress: impl FnMut(Progress) -> ControlFlow<()> + Send + 'static,
) -> Result<Vec<Outcome>> {
    let lock = Arc::new(lock(workspace)?);
    clean_locked(workspace, db).await?;
    let source_file = request.archive.file_name().unwrap_or_default().to_owned();
    let (mut archive, mut progress) = open(request.archive, limits, progress).await?;
    if archive.hash != request.archive_hash {
        return Err(changed());
    }

    let same = db.versions_by_archive(archive.hash).await?;
    let mut taken = BTreeSet::new();
    let mut outcomes = Vec::new();
    let mut parts = Vec::new();
    for part in request.mods {
        if let Some(twice) = part.files.iter().find(|f| !taken.insert((*f).clone())) {
            return Err(Error::new(
                "LAYOUT_FILE_TWICE",
                "Один файл попал в два мода",
                twice,
                "Оставьте его в одном из модов",
            ));
        }
        let choice = split::choice(part.files.into_iter().collect())?;
        let layout = layout(&archive.files, &choice)?;
        let choice = json!(choice);
        if let Some(found) = same.iter().find(|v| v.manifest["layout"] == choice) {
            if !verify_version(workspace, db, found.id).await?.intact() {
                return Err(Error::new(
                    "MOD_FILES_DAMAGED",
                    "Этот мод уже установлен, но его файлы повреждены",
                    &part.name,
                    "Восстановите мод на его странице или уберите его из этой установки",
                ));
            }
            outcomes.push(Outcome::AlreadyInstalled(found.clone()));
            continue;
        }
        let item = Mod {
            classification: Default::default(),
            id: Uuid::new_v4(),
            name: part.name,
            author: None,
            provider: Provider::Local,
            provider_game: None,
            provider_mod_id: None,
            source_url: None,
            created_at: now(),
        };
        item.validate()?;
        let version = ModVersion {
            id: Uuid::new_v4(),
            mod_id: item.id,
            version_label: request.version_label.clone(),
            provider_file_id: None,
            archive_hash: Some(archive.hash),
            manifest: json!({
                "schema_version": 1,
                "source_file": source_file.to_string_lossy(),
                "format": archive.format,
                "layout": choice,
            }),
            installed_at: now(),
            compatibility: Compatibility::Unknown,
        };
        version.validate()?;
        let target = workspace.mod_version_dir(item.id, version.id);
        check_library_parent(&target)?;
        outcomes.push(Outcome::Installed(version.clone()));
        parts.push((item, version, layout, target));
    }
    if parts.is_empty() {
        return Ok(outcomes);
    }

    let jobs: Vec<_> = parts
        .iter()
        .map(|(_, version, ..)| (repair_job(workspace, version), version.mod_id, version.id))
        .collect();
    let staging = workspace.staging_dir();
    let work = {
        let (jobs, lock) = (jobs.clone(), lock.clone());
        blocking(move || {
            let _lock = lock; // держим, даже если future сбросили
            let total: u64 = parts
                .iter()
                .map(|(_, _, layout, _)| layout.total_size)
                .sum();
            ensure_space(&staging, total.saturating_add(limits.min_free))?;
            let mut before = 0;
            let mut ready = Vec::new();
            for ((item, version, layout, target), (job, ..)) in parts.into_iter().zip(&jobs) {
                let size = layout.total_size;
                let mut whole = |p: Progress| {
                    progress(Progress {
                        done: before + p.done,
                        total,
                        ..p
                    })
                };
                let files = unpack(&mut archive, layout, job, &mut whole)?;
                before += size;
                ready.push(((item, version, files), target));
            }
            for ((_, target), (job, ..)) in ready.iter().zip(&jobs) {
                publish(&job.join(CONTENT), target)?;
            }
            Ok(ready.into_iter().map(|(row, _)| row).collect::<Vec<_>>())
        })
        .await
    };
    let result = match work {
        Ok(rows) => db.add_mods(&rows).await,
        Err(error) => Err(error),
    };
    // Как и в `import`: результат решает запись в БД, оставшуюся уборку повторит `recover`.
    let mut recorded = true;
    for (job, mod_id, version_id) in &jobs {
        let finished = finish(workspace, db, job, *mod_id, *version_id).await;
        recorded &= matches!(finished, Ok(true));
    }
    match result {
        Err(error) if !recorded => Err(error),
        _ => Ok(outcomes),
    }
}

/// Распаковывает файлы раскладки в `job/content` и возвращает их индекс.
fn unpack(
    archive: &mut Archive,
    layout: Layout,
    job: &Path,
    progress: &mut dyn FnMut(Progress) -> ControlFlow<()>,
) -> Result<Vec<ModFile>> {
    let content = job.join(CONTENT);
    fs::create_dir_all(&content).map_err(|e| write_error(&content, &e))?;
    sync_dir(job.parent().expect("staging"))?;
    let hashes = archive.extract(&layout.files, &content, progress)?;
    let mut files: Vec<_> = layout
        .files
        .into_iter()
        .zip(hashes)
        .map(|(file, content_hash)| ModFile {
            original_path: file.original_path,
            managed_path: file.managed_path,
            content_hash,
            size: file.size,
            role: file.role,
        })
        .collect();
    mark_recipe_proxies(&content, &mut files)?;
    sync_tree(&content, &files)?;
    Ok(files)
}

pub async fn verify_version(ws: &Workspace, db: &Storage, id: Uuid) -> Result<Integrity> {
    let plan = db.plan_removal(id).await?;
    let dir = ws.mod_version_dir(plan.mod_id, id);
    let files = db.mod_files(id).await?;
    blocking(move || verify_files(&dir, &files)).await
}

/// Точка фиксации — DELETE в SQLite. До неё recover оставит версию, после — дочистит.
pub async fn remove_version(ws: &Workspace, db: &Storage, plan: &RemovalPlan) -> Result<()> {
    let _lock = lock(ws)?;
    clean_locked(ws, db).await?;
    let (m, v) = (plan.mod_id, plan.version_id);
    let target = ws.mod_version_dir(m, v);
    check_library_parent(&target)?;
    if exists(&target)?
        && !is_safe_dir(
            &target
                .symlink_metadata()
                .map_err(|e| write_error(&target, &e))?,
        )
    {
        return Err(changed());
    }
    if !plan.removable() || db.plan_removal(v).await? != *plan {
        return Err(Error::new(
            "REFERENCE_VIOLATION",
            "Версия используется или план устарел",
            v,
            "Обновите план удаления",
        ));
    }
    let job = ws.staging_dir().join(format!("{PREFIX}{m}_{v}"));
    finish(ws, db, &job, m, v).await?;
    fs::create_dir(&job).map_err(|e| write_error(&job, &e))?;
    sync_dir(&ws.staging_dir())?;
    let result = db.commit_removal(plan).await;
    finish(ws, db, &job, m, v).await?;
    result
}

/// Удерживаем общую блокировку до конца удаления, чтобы запуск или откат
/// не успел занять установку между проверкой и уборкой настроек.
fn snapshot_lock(ws: &Workspace, installation_id: Uuid) -> Result<FileLock> {
    let dir = ws.locations().data.join("locks");
    fs::create_dir_all(&dir).map_err(|e| write_error(&dir, &e))?;
    let path = dir.join(format!("session-{installation_id}.lock"));
    let file = File::options()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(&path)
        .map_err(|e| write_error(&path, &e))?;
    match file.try_lock_shared() {
        Ok(()) => Ok(FileLock(file)),
        Err(TryLockError::WouldBlock) => Err(session_active_error(installation_id)),
        Err(TryLockError::Error(e)) => Err(write_error(&path, &e)),
    }
}

fn session_active_error(installation_id: Uuid) -> Error {
    Error::new(
        "SESSION_ACTIVE",
        "Игра уже запускается или работает",
        installation_id,
        "Дождитесь завершения текущей сессии",
    )
}

fn valid_slot_name(slot: &str) -> bool {
    slot == "runtime-workspace"
        || slot
            .strip_prefix("runtime-")
            .is_some_and(|hash| hash.parse::<Sha256>().is_ok())
}

/// Строит план удаления снимка истории с проверкой живой файловой блокировки сессии.
pub async fn plan_snapshot_removal(
    ws: &Workspace,
    db: &Storage,
    profile_id: Uuid,
    snapshot_id: Uuid,
) -> Result<SnapshotRemovalPlan> {
    let mut plan = db.plan_snapshot_removal(profile_id, snapshot_id).await?;
    if plan.blocker.is_none() {
        let profile = db.profile(profile_id).await?;
        if let Err(error) = snapshot_lock(ws, profile.installation_id) {
            plan.blocker = Some(error);
            plan.freed_versions.clear();
            plan.orphan_config_slot = None;
        }
    }
    Ok(plan)
}

/// Точка фиксации — DELETE снимка в SQLite. До неё recover оставит снимок и настройки, после — дочистит слот.
pub async fn remove_snapshot(
    ws: &Workspace,
    db: &Storage,
    plan: &SnapshotRemovalPlan,
) -> Result<(Vec<FreedVersion>, Option<Error>)> {
    let _lock = lock(ws)?;
    clean_locked(ws, db).await?;
    let (p, s) = (plan.profile_id, plan.snapshot_id);
    let profile = db.profile(p).await?;
    let _session = snapshot_lock(ws, profile.installation_id)?;
    let current = db.plan_snapshot_removal(p, s).await?;
    if let Some(blocker) = current.blocker {
        return Err(blocker);
    }
    if !plan.removable() || current != *plan {
        return Err(Error::new(
            "PROFILE_CHANGED",
            "Состояние профиля или истории изменилось",
            s,
            "Откройте подтверждение удаления ещё раз",
        ));
    }
    if let Some(slot) = &plan.orphan_config_slot {
        if !valid_slot_name(slot) {
            return Err(changed());
        }
        let profile_dir = ws.profile_dir(p);
        check_dir_chain(&profile_dir, 1)?;
        if exists(&profile_dir)?
            && !is_safe_dir(
                &profile_dir
                    .symlink_metadata()
                    .map_err(|e| write_error(&profile_dir, &e))?,
            )
        {
            return Err(changed());
        }
        let slot_dir = profile_dir.join(slot);
        if exists(&slot_dir)?
            && !is_safe_dir(
                &slot_dir
                    .symlink_metadata()
                    .map_err(|e| write_error(&slot_dir, &e))?,
            )
        {
            return Err(changed());
        }
    }
    let job = ws.staging_dir().join(format!("{SNAPSHOT_PREFIX}{p}_{s}"));
    finish_snapshot(ws, db, &job, p, s).await?;
    fs::create_dir(&job).map_err(|e| write_error(&job, &e))?;
    if let Some(slot) = &plan.orphan_config_slot {
        use std::io::Write;
        let tmp = job.join("slot.tmp");
        let mut file = File::create_new(&tmp).map_err(|e| write_error(&tmp, &e))?;
        file.write_all(slot.as_bytes())
            .map_err(|e| write_error(&tmp, &e))?;
        file.sync_all().map_err(|e| write_error(&tmp, &e))?;
        drop(file);
        let final_slot = job.join("slot");
        fs::rename(&tmp, &final_slot).map_err(|e| write_error(&final_slot, &e))?;
        sync_dir(&job)?;
    }
    sync_dir(&ws.staging_dir())?;
    let result = db.commit_snapshot_removal(plan).await;
    let cleanup = finish_snapshot(ws, db, &job, p, s).await;
    Ok((result?, cleanup.err()))
}

fn exists(path: &Path) -> Result<bool> {
    match path.symlink_metadata() {
        Ok(_) => Ok(true),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(write_error(path, &e)),
    }
}

fn move_dir(from: &Path, to: &Path) -> Result<()> {
    if exists(to)? {
        return Err(changed());
    }
    fs::rename(from, to).map_err(|e| write_error(to, &e))?;
    sync_dir(to.parent().unwrap())?;
    sync_dir(from.parent().unwrap())
}

pub(crate) fn repair_job(ws: &Workspace, version: &ModVersion) -> PathBuf {
    ws.staging_dir()
        .join(format!("{PREFIX}{}_{}", version.mod_id, version.id))
}

/// Подмена готовой копией. Журнал B03 хранит старую папку до публикации новой.
pub(crate) async fn replace(
    db: &Storage,
    ws: &Workspace,
    version: &ModVersion,
    files: &[ModFile],
    content: &Path,
) -> Result<()> {
    let id = version.id;
    let m = version.mod_id;
    let mut expected = db.mod_files(id).await?;
    let mut actual = files.to_vec();
    expected.sort_by(|a, b| a.managed_path.cmp(&b.managed_path));
    actual.sort_by(|a, b| a.managed_path.cmp(&b.managed_path));
    if actual != expected {
        return Err(changed());
    }
    let target = ws.mod_version_dir(m, id);
    check_library_parent(&target)?;
    let job = repair_job(ws, version);
    fs::create_dir_all(&job).map_err(|e| write_error(&job, &e))?;
    sync_dir(&ws.staging_dir())?;
    db.repair_version(m, id, || {
        if exists(&target)? {
            let meta = target
                .symlink_metadata()
                .map_err(|e| write_error(&target, &e))?;
            if !is_safe_dir(&meta) {
                return Err(changed());
            }
            move_dir(&target, &job.join("previous"))?;
        }
        publish(content, &target)
    })
    .await
}

/// Итог уборки `staging`.
#[derive(Debug, Default)]
pub struct Cleanup {
    pub finished: usize,
    /// Папки, которые убрать не удалось, и причина. Остальным модам они не мешают:
    /// у каждого журнала свои мод и версия. Следующая уборка попробует снова.
    pub stuck: Vec<(PathBuf, Error)>,
}

/// Убирает следы прерванных импортов. Вызывать при старте приложения.
/// Возвращает число убранных импортов; `IMPORT_BUSY`, если импорт идёт сейчас.
pub async fn recover(workspace: &Workspace, db: &Storage) -> Result<usize> {
    Ok(clean_staging(workspace, db).await?.finished)
}

/// То же, но с папками, которые застряли.
pub async fn clean_staging(workspace: &Workspace, db: &Storage) -> Result<Cleanup> {
    let _lock = lock(workspace)?;
    clean_locked(workspace, db).await
}

pub(crate) async fn recover_locked(workspace: &Workspace, db: &Storage) -> Result<usize> {
    Ok(clean_locked(workspace, db).await?.finished)
}

async fn clean_locked(workspace: &Workspace, db: &Storage) -> Result<Cleanup> {
    let staging = workspace.staging_dir();
    let read = |e: io::Error| write_error(&staging, &e);
    let mut done = Cleanup {
        finished: crate::managed::recover(workspace, db).await?,
        stuck: vec![],
    };
    for item in fs::read_dir(&staging).map_err(read)? {
        let item = item.map_err(read)?;
        let name = item.file_name();
        let parse_pair = |prefix: &str| {
            name.to_str()
                .and_then(|name| name.strip_prefix(prefix)?.split_once('_'))
                .and_then(|(a, b)| Some((Uuid::parse_str(a).ok()?, Uuid::parse_str(b).ok()?)))
        };
        if let Some((mod_id, version_id)) = parse_pair(PREFIX) {
            match finish(workspace, db, &item.path(), mod_id, version_id).await {
                Ok(_) => done.finished += 1,
                Err(e) => done.stuck.push((item.path(), e)),
            }
        } else if let Some((profile_id, snapshot_id)) = parse_pair(SNAPSHOT_PREFIX) {
            match finish_snapshot(workspace, db, &item.path(), profile_id, snapshot_id).await {
                Ok(_) => done.finished += 1,
                Err(e) => done.stuck.push((item.path(), e)),
            }
        }
    }
    Ok(done)
}

/// Убирает старый слот настроек `runtime-*`, если снимок уже удалён из БД, и затем сам журнал.
pub(crate) async fn finish_snapshot(
    workspace: &Workspace,
    db: &Storage,
    job: &Path,
    profile_id: Uuid,
    snapshot_id: Uuid,
) -> Result<bool> {
    let recorded = match db.snapshots(profile_id).await {
        Ok(list) => list.iter().any(|s| s.id == snapshot_id),
        Err(e) if e.code == "NOT_FOUND" => false,
        Err(e) => return Err(e),
    };
    if !exists(job)? {
        return Ok(recorded);
    }
    if job.parent() != Some(workspace.staging_dir().as_path())
        || !is_safe_dir(&job.symlink_metadata().map_err(|e| write_error(job, &e))?)
    {
        return Err(changed());
    }
    if !recorded {
        let slot_file = job.join("slot");
        if exists(&slot_file)? {
            let meta = slot_file
                .symlink_metadata()
                .map_err(|e| write_error(&slot_file, &e))?;
            if !meta.is_file() || meta.is_symlink() {
                return Err(changed());
            }
            let slot = fs::read_to_string(&slot_file).map_err(|e| write_error(&slot_file, &e))?;
            let slot = slot.trim();
            if !valid_slot_name(slot) {
                return Err(changed());
            }
            let active = db.active_config_slots(profile_id).await?;
            if !active.contains(slot) {
                let profile_dir = workspace.profile_dir(profile_id);
                check_dir_chain(&profile_dir, 1)?;
                let slot_dir = profile_dir.join(slot);
                if exists(&slot_dir)? {
                    remove_dir_bounded(&slot_dir, &profile_dir)?;
                }
            }
        }
    }
    remove_dir_bounded(job, &workspace.staging_dir())?;
    Ok(recorded)
}

/// Удаляет файлы версии, если её нет в БД, и затем журнал. Возвращает, есть ли версия в БД.
pub(crate) async fn finish(
    workspace: &Workspace,
    db: &Storage,
    job: &Path,
    mod_id: Uuid,
    version_id: Uuid,
) -> Result<bool> {
    let versions = db.mod_versions(mod_id).await?;
    let recorded = versions.iter().any(|v| v.id == version_id);
    let target = workspace.mod_version_dir(mod_id, version_id);
    check_library_parent(&target)?;
    if !exists(job)? {
        return Ok(recorded);
    }
    if job.parent() != Some(workspace.staging_dir().as_path())
        || !is_safe_dir(&job.symlink_metadata().map_err(|e| write_error(job, &e))?)
    {
        return Err(changed());
    }
    let previous = job.join("previous");
    if recorded && exists(&previous)? {
        if exists(&target)? {
            // В повреждённой папке могут быть чужие файлы. Сохраняем её вне активной библиотеки.
            let quarantine = workspace
                .staging_dir()
                .join(format!("damaged-{version_id}-{}", Uuid::new_v4()));
            move_dir(&previous, &quarantine)?;
        } else {
            db.repair_version(mod_id, version_id, || move_dir(&previous, &target))
                .await?;
        }
    }
    if !recorded {
        if exists(&target)? {
            if !is_safe_dir(
                &target
                    .symlink_metadata()
                    .map_err(|e| write_error(&target, &e))?,
            ) {
                return Err(changed());
            }
            move_dir(&target, &job.join("removed"))?;
        }
        // Удалится, только если пуста: у мода могут быть другие версии.
        let _ = fs::remove_dir(target.parent().expect("mods/<mod_id>"));
    }
    remove_dir_bounded(job, &workspace.staging_dir())?;
    Ok(recorded)
}

async fn check_existing(db: &Storage, version: &ModVersion) -> Result<()> {
    if !db.mods().await?.iter().any(|m| m.id == version.mod_id) {
        return Err(Error::new(
            "NOT_FOUND",
            "Мод не найден в библиотеке",
            version.mod_id,
            "Обновите список и повторите",
        ));
    }
    let versions = db.mod_versions(version.mod_id).await?;
    if versions
        .iter()
        .any(|v| v.version_label == version.version_label)
    {
        return Err(Error::new(
            "ALREADY_EXISTS",
            "У мода уже есть версия с таким названием",
            &version.version_label,
            "Укажите другое название версии",
        ));
    }
    Ok(())
}

/// Открывает архив в фоновом потоке и возвращает `progress` для следующего этапа.
async fn open<P>(path: PathBuf, limits: Limits, mut progress: P) -> Result<(Archive, P)>
where
    P: FnMut(Progress) -> ControlFlow<()> + Send + 'static,
{
    blocking(move || {
        let archive = Archive::open(&path, &limits, &mut progress)?;
        Ok((archive, progress))
    })
    .await
}

async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T> + Send + 'static,
) -> Result<T> {
    tokio::task::spawn_blocking(work).await.unwrap_or_else(|e| {
        Err(Error::new(
            "IMPORT_FAILED",
            "Импорт прерван внутренней ошибкой",
            e,
            "Повторите импорт и создайте отчёт о проблеме",
        ))
    })
}

pub(crate) fn lock(workspace: &Workspace) -> Result<FileLock> {
    let path = workspace.staging_dir().join("import.lock");
    let file = File::create(&path).map_err(|e| write_error(&path, &e))?;
    match file.try_lock() {
        Ok(()) => Ok(FileLock(file)),
        Err(TryLockError::WouldBlock) => Err(Error::new(
            "IMPORT_BUSY",
            "Другой импорт ещё не закончен",
            path.display(),
            "Дождитесь его окончания или отмените его",
        )),
        Err(TryLockError::Error(e)) => Err(write_error(&path, &e)),
    }
}

/// Переносит готовую папку в библиотеку одной операцией. `target` ещё не существует.
pub(crate) fn publish(content: &Path, target: &Path) -> Result<()> {
    let parent = target.parent().expect("mods/<mod_id>");
    fs::create_dir_all(parent).map_err(|e| write_error(parent, &e))?;
    fs::rename(content, target).map_err(|e| write_error(target, &e))?;
    sync_dir(parent)?;
    sync_dir(parent.parent().expect("mods"))
}

/// Сохраняет имена файлов на диск до записи в БД. Сами файлы уже сохранены при распаковке.
pub(crate) fn sync_tree(content: &Path, files: &[ModFile]) -> Result<()> {
    sync_dirs(content, files.iter().map(|f| f.managed_path.as_str()))
}

pub(crate) fn sync_dirs<'a>(content: &Path, names: impl Iterator<Item = &'a str>) -> Result<()> {
    let mut dirs = BTreeSet::from([content.to_owned()]);
    for name in names {
        let path = content.join(name);
        let inside = path.ancestors().skip(1).take_while(|dir| *dir != content);
        dirs.extend(inside.map(Path::to_owned));
    }
    dirs.iter().try_for_each(|dir| sync_dir(dir))
}

#[cfg(unix)]
pub(crate) fn sync_dir(dir: &Path) -> Result<()> {
    let synced = File::open(dir).and_then(|dir| dir.sync_all());
    synced.map_err(|e| write_error(dir, &e))
}

/// В Windows папку нельзя открыть как файл, NTFS журналирует имена сама.
#[cfg(not(unix))]
pub(crate) fn sync_dir(_: &Path) -> Result<()> {
    Ok(())
}

/// DLL из `runekeeper-proxy.json` с любым именем — proxy: ME3 их не загружает.
/// Сам рецепт проверяется при запуске, здесь нечитаемый просто ничего не меняет.
fn mark_recipe_proxies(content: &Path, files: &mut [ModFile]) -> Result<()> {
    #[derive(serde::Deserialize)]
    struct Recipe {
        files: std::collections::BTreeMap<String, serde::de::IgnoredAny>,
    }
    const RECIPE: &str = "natives/runekeeper-proxy.json";
    if !files
        .iter()
        .any(|f| f.managed_path == RECIPE && f.size <= 65536)
    {
        return Ok(());
    }
    let path = content.join(RECIPE);
    let bytes = fs::read(&path).map_err(|e| write_error(&path, &e))?;
    let Ok(recipe) = serde_json::from_slice::<Recipe>(&bytes) else {
        return Ok(());
    };
    for file in files {
        let listed = file.managed_path.strip_prefix("natives/");
        if file.role == FileRole::Native && listed.is_some_and(|n| recipe.files.contains_key(n)) {
            file.role = FileRole::Proxy;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Копия дескриптора играет роль процесса, запущенного параллельно и не дошедшего до `exec`.
    #[test]
    fn import_lock_is_released_despite_inherited_descriptor() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("data");
        let ws = Workspace::open(er_storage::Locations {
            library: data.clone(),
            data,
            config: dir.path().join("config"),
            cache: dir.path().join("cache"),
        })
        .unwrap();
        let guard = lock(&ws).unwrap();
        let _inherited = guard.0.try_clone().unwrap();
        assert_eq!(lock(&ws).err().unwrap().code, "IMPORT_BUSY");
        drop(guard);
        lock(&ws).unwrap();
    }
}
