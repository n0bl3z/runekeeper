//! Версии мода, откат, удаление, целостность, уборка и отчёт. Правила — в crates ядра.
//! Планы и готовый отчёт остаются здесь: окно знает только одноразовый номер.
use std::{fs, path::PathBuf, sync::Mutex, time::Duration};

use er_core::{Error, Issue, Profile, ProfileMode, Result, Severity, managed::Signals};
use er_launch::{LaunchRequest, VersionChange, VersionEntry, VersionPlan};
use er_providers::{
    ImportRequest, LayoutChoice, Limits, Outcome, Progress, Target, clean_staging, import,
    managed::{Environment, Lookup},
};
use er_storage::{
    FreedVersion, Integrity, KeptOwner, RemovalPlan, SnapshotRemovalPlan, kept_copies, remove_kept,
    verified_bytes,
};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{
    core::{Core, blocking, cancellable, lock, not_found},
    views::{IssueView, MAX_FILES, errors, issues},
};

/// Последнее, что показали человеку. Новый показ заменяет прежний, и старый номер не сработает.
pub(crate) struct Shown<T>(Mutex<Option<(Uuid, T)>>);

impl<T> Default for Shown<T> {
    fn default() -> Self {
        Self(Mutex::new(None))
    }
}

impl<T> Shown<T> {
    pub(crate) fn put(&self, value: T) -> Uuid {
        let id = Uuid::new_v4();
        *lock(&self.0) = Some((id, value));
        id
    }

    pub(crate) fn take(&self, id: Uuid) -> Result<T> {
        let found = lock(&self.0).take_if(|(known, _)| *known == id);
        found.map(|(_, value)| value).ok_or_else(|| expired(id))
    }
}

fn expired(id: Uuid) -> Error {
    Error::new(
        "PLAN_EXPIRED",
        "План устарел",
        id,
        "Откройте предпросмотр ещё раз",
    )
}

#[derive(Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub enum ChangeInput {
    Set {
        mod_id: Uuid,
        version_id: Uuid,
    },
    /// Без `mod_id` возвращается вся сборка.
    Rollback {
        snapshot_id: Uuid,
        mod_id: Option<Uuid>,
    },
}

/// Первые имена и их общее число.
#[derive(Debug, Serialize)]
pub struct Names {
    pub total: usize,
    pub paths: Vec<String>,
}

impl From<Vec<String>> for Names {
    fn from(mut paths: Vec<String>) -> Self {
        let total = paths.len();
        paths.truncate(MAX_FILES);
        Self { total, paths }
    }
}

#[derive(Debug, Serialize)]
pub struct FilesDiffView {
    pub added: Names,
    pub removed: Names,
    pub changed: Names,
}

#[derive(Debug, Serialize)]
pub struct SideView {
    pub label: String,
    pub enabled: bool,
    pub dependencies: Vec<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChangedModView {
    pub mod_id: Uuid,
    pub base: bool,
    /// `None` — мода не было или его не станет.
    pub before: Option<SideView>,
    pub after: Option<SideView>,
    pub files: Option<FilesDiffView>,
}

/// Изменение вне списка модов: движок, установка, среда, режим, версия игры.
#[derive(Debug, Serialize)]
pub struct OtherView {
    pub what: &'static str,
    pub before: Option<String>,
    pub after: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChangePlanView {
    pub id: Uuid,
    pub mods: Vec<ChangedModView>,
    pub other: Vec<OtherView>,
    pub order_changed: bool,
    pub settings_changed: bool,
    /// Игра с момента снимка изменилась. Откат её не возвращает.
    pub game_changed: bool,
    pub checks: Vec<IssueView>,
    pub blocked: bool,
}

#[derive(Debug, Serialize)]
pub struct IntegrityView {
    pub intact: bool,
    pub missing: Names,
    pub changed: Names,
    pub extra: Names,
}

impl From<Integrity> for IntegrityView {
    fn from(found: Integrity) -> Self {
        Self {
            intact: found.intact(),
            missing: found.missing.into(),
            changed: found.changed.into(),
            extra: found.extra.into(),
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SnapshotRefView {
    pub id: Uuid,
    pub profile_id: Uuid,
    pub created_at: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemovalView {
    pub id: Uuid,
    pub removable: bool,
    pub profiles: Vec<Uuid>,
    pub snapshots: Vec<SnapshotRefView>,
    /// Профили незавершённых сессий.
    pub sessions: Vec<Uuid>,
    pub size_bytes: u64,
    pub file_count: usize,
    /// Кто в библиотеке останется без подходящей версии.
    pub impact: Vec<IssueView>,
    /// Что лежит в папке сверх индекса. `None` — версию держат ссылки, папку не проверяли.
    pub files: Option<IntegrityView>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SnapshotRemovalView {
    pub id: Uuid,
    pub removable: bool,
    pub blocker: Option<IssueView>,
    pub freed_versions: Vec<FreedVersion>,
    pub freed_bytes: u64,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SnapshotRemovedView {
    pub freed_versions: Vec<FreedVersion>,
    pub freed_bytes: u64,
    pub stuck: Option<IssueView>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LeftoverView {
    /// `None` у застрявшей уборки: её повторяет каждый показ списка.
    pub id: Option<Uuid>,
    pub kind: &'static str,
    /// Мод или профиль, если он ещё есть.
    pub name: Option<String>,
    pub version: Option<String>,
    pub path: String,
    pub size_bytes: Option<u64>,
    pub modified: Option<i64>,
    pub issue: Option<IssueView>,
}

#[derive(Debug, Serialize)]
pub struct ReportView {
    pub id: Uuid,
    /// Ровно то, что попадёт в файл.
    pub text: String,
}

/// Замечание о папке, которую не удалось стереть.
pub(crate) fn stuck(error: Error) -> Error {
    Error {
        severity: Severity::Warning,
        ..Error::new(
            "CLEANUP_STUCK",
            "Не удалось стереть папку удалённого мода",
            error.detail,
            "Верните себе право записи на папку и повторите уборку в разделе «Мои моды»",
        )
    }
}

fn side(entry: &VersionEntry) -> SideView {
    SideView {
        label: entry.label.clone(),
        enabled: entry.enabled,
        dependencies: entry.dependencies.iter().map(|d| d.name.clone()).collect(),
    }
}

impl Core {
    /// Размер файлов из индекса: столько прочитает полная сверка.
    async fn weight(&self, versions: Vec<Uuid>) -> Result<u64> {
        let mut total = 0;
        for id in versions {
            let files = self.db.mod_files(id).await?;
            total += files.iter().map(|f| f.size).sum::<u64>();
        }
        Ok(total)
    }

    pub(crate) async fn profile_weight(&self, id: Uuid) -> Result<u64> {
        let profile = self.db.profile(id).await?;
        let versions = profile.active_versions().map(|(_, v)| v).collect();
        self.weight(versions).await
    }

    /// Сообщает, сколько прочитано, пока идёт `work`. Короткая сверка проходит молча.
    pub(crate) async fn verifying<T>(
        total: u64,
        mut report: impl FnMut(&'static str, u64, u64),
        work: impl Future<Output = T>,
    ) -> T {
        let before = verified_bytes();
        let mut work = std::pin::pin!(work);
        loop {
            tokio::select! {
                done = &mut work => return done,
                () = tokio::time::sleep(Duration::from_millis(250)) => {
                    let done = verified_bytes() - before;
                    // Полная полоса означала бы конец, а он наступает вместе с ответом.
                    if done > 0 && done < total {
                        report("verifying", done, total);
                    }
                }
            }
        }
    }

    // Смена версии и откат

    async fn change(&self, profile: &Profile, input: ChangeInput) -> Result<VersionChange> {
        let (mod_id, version_id) = match input {
            ChangeInput::Rollback {
                snapshot_id,
                mod_id,
            } => {
                return Ok(VersionChange::Rollback {
                    snapshot_id,
                    mod_id,
                });
            }
            ChangeInput::Set { mod_id, version_id } => (mod_id, version_id),
        };
        let managed = |p: &Profile| p.settings["managed"].is_object();
        if profile.overhaul.is_none_or(|b| b.mod_id != mod_id) || !managed(profile) {
            return Ok(VersionChange::SetVersion { mod_id, version_id });
        }
        // Состав и настройки основы собирает мастер, их источник — сборка с нужной версией.
        let fits = |p: &Profile| {
            p.overhaul.is_some_and(|b| b.version_id == version_id)
                && managed(p)
                && p.installation_id == profile.installation_id
                && p.runtime_id == profile.runtime_id
                && p.engine_version_id == profile.engine_version_id
        };
        let donor = self.db.profiles().await?.into_iter().find(fits);
        let donor = donor.ok_or_else(|| {
            Error::new(
                "OVERHAUL_BUILD_REQUIRED",
                "Нет сборки с этой версией для той же игры, среды и ME3",
                version_id,
                "Создайте профиль из этой версии с той же установкой и средой, затем повторите. Настройки основы возьмём из него",
            )
        })?;
        Ok(VersionChange::ManagedBase {
            source_profile: donor.id,
        })
    }

    pub async fn plan_change(
        &self,
        profile_id: Uuid,
        input: ChangeInput,
        report: impl FnMut(&'static str, u64, u64),
    ) -> Result<ChangePlanView> {
        self.scan(true).await?;
        let profile = self.db.profile(profile_id).await?;
        let change = self.change(&profile, input).await?;
        // Новый состав ещё неизвестен, поэтому ход считается по нынешнему.
        let total = self.profile_weight(profile_id).await?;
        let work = self.launcher.plan_version_change(profile_id, change);
        let plan = Self::verifying(total, report, work).await?;
        let mut view = self.change_view(&profile, change, &plan).await?;
        view.id = self.change_plan.put(plan);
        Ok(view)
    }

    async fn change_view(
        &self,
        profile: &Profile,
        change: VersionChange,
        plan: &VersionPlan,
    ) -> Result<ChangePlanView> {
        let find = |list: &[VersionEntry], id| list.iter().find(|e| e.mod_id == id).cloned();
        let mut ids: Vec<Uuid> = vec![];
        for entry in plan.proposed.iter().chain(&plan.previous) {
            if !ids.contains(&entry.mod_id) {
                ids.push(entry.mod_id);
            }
        }
        let mut mods = vec![];
        for id in ids.iter().copied() {
            let (before, after) = (find(&plan.previous, id), find(&plan.proposed, id));
            if before == after {
                continue;
            }
            let files = plan.files.iter().find(|d| d.mod_id == id);
            mods.push(ChangedModView {
                mod_id: id,
                base: before.iter().chain(&after).any(|e| e.base),
                before: before.as_ref().map(side),
                after: after.as_ref().map(side),
                files: files.map(|d| FilesDiffView {
                    added: d.added.clone().into(),
                    removed: d.removed.clone().into(),
                    changed: d.changed.clone().into(),
                }),
            });
        }
        let order = |list: &[VersionEntry], other: &[VersionEntry]| -> Vec<Uuid> {
            let ids = list.iter().map(|e| e.mod_id);
            ids.filter(|id| other.iter().any(|e| e.mod_id == *id))
                .collect()
        };

        let mut other = vec![];
        let mut push = |what, before: Option<String>, after: Option<String>| {
            other.push(OtherView {
                what,
                before,
                after,
            });
        };
        if plan.previous_engine != plan.engine {
            let engines = self.db.engine_versions().await?;
            let name = |id: Option<Uuid>| {
                let found = engines.iter().find(|e| Some(e.id) == id);
                found.map(|e| e.version.clone())
            };
            push("engine", name(plan.previous_engine), name(plan.engine));
        }
        if let VersionChange::Rollback {
            snapshot_id,
            mod_id: None,
        } = change
        {
            let saved = self.db.snapshots(profile.id).await?;
            let saved = saved.into_iter().find(|s| s.id == snapshot_id);
            let saved = saved.ok_or_else(|| not_found("Снимок не найден", snapshot_id))?;
            let saved = saved.manifest()?.profile;
            if saved.installation_id != profile.installation_id {
                let path = async |id| -> Result<_> {
                    Ok(Some(
                        self.find_game(id).await?.game_root.display().to_string(),
                    ))
                };
                push(
                    "installation",
                    path(profile.installation_id).await?,
                    path(saved.installation_id).await?,
                );
            }
            if saved.runtime_id != profile.runtime_id {
                let views = self.runtimes().await?;
                let name = |id| {
                    let found = views.iter().find(|r| r.id == id);
                    found.map(|r| r.name.clone())
                };
                push("runtime", name(profile.runtime_id), name(saved.runtime_id));
            }
            if saved.mode != profile.mode {
                let name = |mode: ProfileMode| Some(mode.as_str().into());
                push("mode", name(profile.mode), name(saved.mode));
            }
        }
        let past = plan.previous_game.as_ref();
        let game_changed = past.is_some_and(|old| {
            let hashes = old.regulation_hash.zip(plan.game.regulation_hash);
            let versions = old.version.as_ref().zip(plan.game.version.as_ref());
            hashes.is_some_and(|(a, b)| a != b) || versions.is_some_and(|(a, b)| a != b)
        });
        if game_changed {
            push(
                "game",
                past.and_then(|g| g.version.clone()),
                plan.game.version.clone(),
            );
        }
        let blocker = |c: &er_launch::Check| c.issue.error.severity == Severity::Blocker;
        Ok(ChangePlanView {
            id: Uuid::nil(),
            mods,
            other,
            order_changed: order(&plan.previous, &plan.proposed)
                != order(&plan.proposed, &plan.previous),
            settings_changed: plan.settings_changed,
            game_changed,
            blocked: plan.checks.iter().any(blocker),
            checks: issues(plan.checks.iter().map(|c| c.issue.clone())),
        })
    }

    /// Применяет показанный план и сразу проверяет новую сборку. Сохранения не меняются.
    pub async fn apply_change(
        &self,
        profile_id: Uuid,
        plan_id: Uuid,
        report: impl FnMut(&'static str, u64, u64),
    ) -> Result<Vec<IssueView>> {
        let plan = self.change_plan.take(plan_id)?;
        let scan = self.scan(true).await?;
        let request = LaunchRequest {
            profile_id,
            account_ref: self.last_account(profile_id).await?,
            confirm_first_copy: false,
            ..Default::default()
        };
        // Состав сверяется перед записью и ещё раз проверкой запуска.
        let versions = plan.proposed.iter().map(|e| e.version_id).collect();
        let total = self.weight(versions).await? * 2;
        let work = self
            .launcher
            .apply_and_preflight(&plan, &scan.discovery, &request);
        let done = Self::verifying(total, report, work).await?;
        Ok(match done.preflight {
            Ok(found) => issues(found.checks.into_iter().map(|c| Self::soften(c.issue))),
            // Сборка уже изменена, ошибка относится только к проверке.
            Err(e) => errors(&[e]),
        })
    }

    // Целостность и ремонт

    async fn integrity(
        &self,
        id: Uuid,
        report: impl FnMut(&'static str, u64, u64),
    ) -> Result<Integrity> {
        let total = self.weight(vec![id]).await?;
        let work = er_providers::verify_version(&self.workspace, &self.db, id);
        Self::verifying(total, report, work).await
    }

    pub async fn verify_version(
        &self,
        id: Uuid,
        report: impl FnMut(&'static str, u64, u64),
    ) -> Result<IntegrityView> {
        Ok(self.integrity(id, report).await?.into())
    }

    /// Возвращает файлы версии из того же архива. Прежняя папка остаётся среди отложенных копий.
    pub async fn repair_version(
        &self,
        id: Uuid,
        archive_id: Uuid,
        report: impl FnMut(Progress) + Send + 'static,
    ) -> Result<()> {
        let (pending, preview) = self.inspected(archive_id)?;
        let version = self.known_version(id).await?;
        if version.archive_hash != Some(preview.archive_hash) {
            return Err(other_source(&version.manifest["source_file"]));
        }
        let layout: LayoutChoice = serde_json::from_value(version.manifest["layout"].clone())
            .map_err(|_| other_source(&version.manifest["source_file"]))?;
        let request = ImportRequest {
            archive: pending.path.clone(),
            archive_hash: preview.archive_hash,
            layout,
            target: Target::ExistingMod(version.mod_id),
            version_label: version.version_label,
        };
        let progress = cancellable(&pending.cancel, report);
        let limits = Limits::default();
        match import(&self.workspace, &self.db, request, limits, progress).await? {
            Outcome::AlreadyInstalled(done) if done.id == id => {}
            _ => return Err(not_found("Версия мода не найдена", id)),
        }
        self.discard_archive(archive_id);
        Ok(())
    }

    /// То же для большого мода: источник уже осмотрен мастером.
    pub async fn repair_overhaul(&self, id: Uuid, source_id: Uuid) -> Result<()> {
        let source = self.source(source_id)?;
        let state = source.state.lock().await;
        let found = state.inspection.clone();
        let found = found.ok_or_else(|| crate::overhaul::not_inspected(source_id))?;
        let version = self.known_version(id).await?;
        let release = serde_json::from_value(version.manifest["managed_release"].clone());
        let release: er_core::managed::Release =
            release.map_err(|_| not_found("Версия большого мода не найдена", id))?;
        if release.hash != found.inventory().hash {
            return Err(other_source(&serde_json::Value::Null));
        }
        let donor = self.donor(id).await?.ok_or_else(|| {
            Error::new(
                "OVERHAUL_SOURCE_REQUIRED",
                "Эту версию не использует ни одна сборка",
                &version.version_label,
                "Удалите версию и импортируйте мод заново",
            )
        })?;
        let recipe = serde_json::from_value(donor.settings["managed"]["recipe"].clone())
            .map_err(er_core::managed::invalid)?;
        let environment = Environment::load(
            &self.db,
            donor.installation_id,
            donor.runtime_id,
            donor.engine_version_id,
        )
        .await?;
        let registry = self.recipes().await?;
        // Вариант автора тот же, что при установке: иначе источник нельзя прочитать однозначно.
        let variant = version.manifest["discovery"]["evidence"].as_str();
        let mut offered = found.inventory().candidates.iter();
        let variant = variant.filter(|v| offered.any(|c| c.evidence == *v));
        let exact = matches!(registry.lookup(&release), Lookup::Exact { .. });
        let signals = Signals::default();
        let review = found
            .clone()
            .review(release, &registry, &signals, variant)?;
        let recipe = if exact { review.draft() } else { recipe };
        let plan = review.plan(recipe, Default::default(), environment)?;
        plan.repair(&self.db, id).await
    }

    async fn known_version(&self, id: Uuid) -> Result<er_core::ModVersion> {
        let mod_id = self.db.plan_removal(id).await?.mod_id;
        self.version(mod_id, id).await
    }

    // Удаление версии

    pub async fn plan_removal(
        &self,
        id: Uuid,
        report: impl FnMut(&'static str, u64, u64),
    ) -> Result<RemovalView> {
        let refs = self.db.plan_removal(id).await?;
        let mut sessions = vec![];
        for id in &refs.sessions {
            sessions.push(self.db.session(*id).await?.profile_id);
        }
        let mut snapshots = vec![];
        for profile in self.db.profile_views().await? {
            let own = profile.history.into_iter();
            let own = own.filter(|s| refs.snapshots.contains(&s.id));
            snapshots.extend(own.map(|s| SnapshotRefView {
                id: s.id,
                profile_id: profile.id,
                created_at: s.created_at,
            }));
        }
        let found = if refs.removable() {
            Some(self.integrity(id, report).await?)
        } else {
            None
        };
        let files = self.db.mod_files(id).await?;
        Ok(RemovalView {
            removable: found.is_some(),
            profiles: refs.profiles.clone(),
            snapshots,
            sessions,
            size_bytes: files.iter().map(|f| f.size).sum(),
            file_count: files.len(),
            impact: issues(self.db.removal_impact(id).await?),
            files: found.clone().map(Into::into),
            id: self.removal_plan.put((refs, found.unwrap_or_default())),
        })
    }

    /// Стирает показанное. `Some` — версии в библиотеке уже нет, но папка осталась.
    pub async fn remove_version(
        &self,
        plan_id: Uuid,
        report: impl FnMut(&'static str, u64, u64),
    ) -> Result<Option<IssueView>> {
        let (plan, seen): (RemovalPlan, Integrity) = self.removal_plan.take(plan_id)?;
        let id = plan.version_id;
        // Ссылки ядро сверит само, а посторонние файлы могли появиться уже после показа.
        if plan.removable() && self.integrity(id, report).await? != seen {
            return Err(Error::new(
                "VERSION_FILES_CHANGED",
                "Файлы версии изменились после показа плана",
                id,
                "Ничего не удалено. Откройте план ещё раз",
            ));
        }
        let removed = er_providers::remove_version(&self.workspace, &self.db, &plan).await;
        let versions = self.db.mod_versions(plan.mod_id).await?;
        let removed = match removed {
            Err(e) if versions.iter().any(|v| v.id == id) => return Err(e),
            done => done.err(),
        };
        if versions.is_empty() && !self.is_addon_target(plan.mod_id).await? {
            // Пустую запись список модов не показывает, поэтому неудача ничего не меняет.
            let _ = self.db.delete_mod(plan.mod_id).await;
        }
        Ok(removed.and_then(|e| errors(&[stuck(e)]).pop()))
    }

    // Удаление снимка истории

    pub async fn plan_snapshot_removal(
        &self,
        profile_id: Uuid,
        snapshot_id: Uuid,
    ) -> Result<SnapshotRemovalView> {
        let plan: SnapshotRemovalPlan =
            er_providers::plan_snapshot_removal(&self.workspace, &self.db, profile_id, snapshot_id)
                .await?;
        let removable = plan.removable();
        let blocker = plan
            .blocker
            .as_ref()
            .and_then(|e| errors(std::slice::from_ref(e)).pop());
        let freed_versions = plan.freed_versions.clone();
        let freed_bytes = freed_versions.iter().map(|v| v.size_bytes).sum();
        let id = self.snapshot_removal_plan.put(plan);
        Ok(SnapshotRemovalView {
            id,
            removable,
            blocker,
            freed_versions,
            freed_bytes,
        })
    }

    /// Удаляет показанный снимок истории. Файлы освободившихся версий модов остаются на диске.
    pub async fn remove_snapshot(&self, plan_id: Uuid) -> Result<SnapshotRemovedView> {
        let plan = self.snapshot_removal_plan.take(plan_id)?;
        if let Some(blocker) = plan.blocker {
            return Err(blocker);
        }
        let (freed_versions, cleanup_error) =
            er_providers::remove_snapshot(&self.workspace, &self.db, &plan).await?;
        let stuck_err = cleanup_error.and_then(|e| errors(&[stuck(e)]).pop());
        let freed_bytes = freed_versions.iter().map(|v| v.size_bytes).sum();
        Ok(SnapshotRemovedView {
            freed_versions,
            freed_bytes,
            stuck: stuck_err,
        })
    }

    /// На основу ссылаются дополнения: без записи они потеряли бы свою цель.
    async fn is_addon_target(&self, mod_id: Uuid) -> Result<bool> {
        for item in self.db.mods().await? {
            for version in self.db.mod_versions(item.id).await? {
                let target = self.db.addon_target(version.id).await?;
                if target.is_some_and(|t| t.mod_id == mod_id) {
                    return Ok(true);
                }
            }
        }
        Ok(false)
    }

    // Уборка

    /// Застрявшие папки (уборка каждой повторяется) и отложенные копии.
    pub async fn leftovers(&self) -> Result<Vec<LeftoverView>> {
        let cleanup = match clean_staging(&self.workspace, &self.db).await {
            // Папка идущего импорта — не застрявшая.
            Err(e) if e.code == "IMPORT_BUSY" => Default::default(),
            done => done?,
        };
        let mut views: Vec<_> = cleanup
            .stuck
            .into_iter()
            .map(|(path, error)| LeftoverView {
                id: None,
                kind: "stuck",
                name: None,
                version: None,
                path: path.display().to_string(),
                size_bytes: None,
                modified: None,
                issue: errors(&[stuck(error)]).pop(),
            })
            .collect();
        let workspace = self.workspace.clone();
        let copies = blocking(move || kept_copies(&workspace)).await??;
        if copies.is_empty() {
            return Ok(views);
        }
        let mut versions = vec![];
        for item in self.db.mods().await? {
            for version in self.db.mod_versions(item.id).await? {
                versions.push((version.id, item.name.clone(), version.version_label));
            }
        }
        let profiles = self.db.profiles().await?;
        views.extend(copies.into_iter().map(|copy| {
            let (kind, name, version) = match copy.owner {
                KeptOwner::Version(id) => {
                    let found = versions.iter().find(|(known, ..)| *known == id);
                    let found = found.map(|(_, name, label)| (name.clone(), label.clone()));
                    let (name, label) = found.unzip();
                    ("damaged", name, label)
                }
                KeptOwner::Profile(id) => {
                    let found = profiles.iter().find(|p| p.id == id);
                    ("config", found.map(|p| p.name.clone()), None)
                }
            };
            LeftoverView {
                id: Some(copy.id),
                kind,
                name,
                version,
                path: copy.path.display().to_string(),
                size_bytes: Some(copy.size),
                modified: Some(copy.modified),
                issue: None,
            }
        }));
        Ok(views)
    }

    pub async fn remove_leftover(&self, id: Uuid) -> Result<()> {
        let workspace = self.workspace.clone();
        let remove = move || {
            let copies = kept_copies(&workspace)?;
            let found = copies.iter().find(|copy| copy.id == id);
            remove_kept(found.ok_or_else(|| not_found("Копия не найдена", id))?)
        };
        blocking(remove).await?
    }

    // Отчёт

    /// Отчёт о последней проверке профиля. Если её не было, проверка идёт сейчас.
    pub async fn preview_report(
        &self,
        profile_id: Uuid,
        report: impl FnMut(&'static str, u64, u64),
    ) -> Result<ReportView> {
        let known = |core: &Self| {
            let last = lock(&core.last_report);
            let own = last.as_ref().filter(|(id, _)| *id == profile_id);
            own.map(|(_, text)| text.clone())
        };
        let text = match known(self) {
            Some(text) => text,
            None => {
                self.analyze_profile(profile_id, report).await?;
                known(self).ok_or_else(|| not_found("Отчёт не найден", profile_id))?
            }
        };
        let id = self.report.put(text.clone());
        Ok(ReportView { id, text })
    }

    pub async fn save_report(&self, id: Uuid, path: PathBuf) -> Result<()> {
        // После неудачной записи тот же отчёт можно сохранить в другое место.
        let shown = lock(&self.report.0).clone();
        let shown = shown.filter(|(known, _)| *known == id);
        let (_, text) = shown.ok_or_else(|| expired(id))?;
        let written = blocking(move || fs::write(&path, text).map_err(|e| (path, e))).await?;
        written.map_err(|(path, e)| {
            Error::new(
                "REPORT_NOT_SAVED",
                "Не удалось записать отчёт",
                format!("{}: {e}", path.display()),
                "Выберите другую папку или освободите место",
            )
        })
    }

    /// Аккаунт и согласие на копию спрашивает окно запуска, поэтому вне его это сведения.
    pub(crate) fn soften(mut issue: Issue) -> Issue {
        if matches!(
            issue.error.code,
            "ACCOUNT_NOT_SELECTED" | "FIRST_COPY_CONFIRMATION"
        ) {
            issue.error.severity = Severity::Info;
        }
        issue
    }
}

fn other_source(file: &serde_json::Value) -> Error {
    Error::new(
        "REPAIR_SOURCE_MISMATCH",
        "Это не тот источник, из которого установлена версия",
        file.as_str().unwrap_or_default(),
        "Выберите исходный файл или папку этой версии. Другой релиз установите как новую версию",
    )
}
