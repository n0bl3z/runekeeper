//! Опасные действия в два шага. План хранит само действие и отпечаток того, что показали.
//! Перед выполнением всё собирается заново: другой отпечаток означает, что номер устарел.
use std::sync::Arc;

use er_core::{Error, ProfileMode, Result, Sha256, now, search::Verdict};
use er_launch::LaunchRequest;
use er_storage::{AGENT_PLAN_TTL, AgentRequest, SessionStatus};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};
use uuid::Uuid;

use super::{check_level, denied, issues, name_of};
use crate::{
    core::{Core, not_found},
    settings::{AgentAccess, AgentLevel},
    versions::{ChangeInput, FilesDiffView, SideView},
    views::{ArchiveView, IssueView},
};

#[derive(Clone, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Action {
    /// Запустить игру с профилем. Нужен уровень «Запуск».
    Launch {
        profile_id: Uuid,
        /// Аккаунт из list_saves. Без него берётся аккаунт прошлого запуска профиля.
        account_id: Option<String>,
        /// Временно разместить в папке игры и proxy DLL модов по их рецептам.
        #[serde(default)]
        mod_proxies: bool,
    },
    /// Закрыть запущенную игру. Несохранённый прогресс пропадёт, поэтому человек всегда
    /// подтверждает это в окне. Номер сессии — в unfinished_sessions из overview.
    CloseGame {
        session_id: Uuid,
    },
    /// Поставить в профиль другую версию мода.
    SetVersion {
        profile_id: Uuid,
        mod_id: Uuid,
        version_id: Uuid,
    },
    /// Вернуть профиль к снимку из get_profile: целиком или только один мод.
    Rollback {
        profile_id: Uuid,
        snapshot_id: Uuid,
        mod_id: Option<Uuid>,
    },
    /// Восстановить сохранение профиля из резервной копии.
    RestoreBackup {
        backup_id: Uuid,
        profile_id: Uuid,
    },
    /// Записать оценку запуска в безопасном режиме. Оценку даёт человек, который видел игру.
    RateSafeMode {
        safe_mode_id: Uuid,
        /// works, broken или unclear.
        #[schemars(with = "String")]
        verdict: Verdict,
    },
    /// Завершить безопасный режим: удалить копию профиля и тестовый сейв.
    FinishSafeMode {
        safe_mode_id: Uuid,
    },
    /// Убрать мод из профиля. В библиотеке он останется.
    RemoveMod {
        profile_id: Uuid,
        mod_id: Uuid,
    },
    DeleteProfile {
        profile_id: Uuid,
    },
    /// Удалить файлы версии мода из библиотеки.
    DeleteVersion {
        version_id: Uuid,
    },
    DeleteSnapshot {
        profile_id: Uuid,
        snapshot_id: Uuid,
    },
    DeleteBackups {
        backup_ids: Vec<Uuid>,
    },
    DeleteOwnProxy {
        own_proxy_id: Uuid,
    },
}

impl Action {
    pub fn name(&self) -> &'static str {
        match self {
            Self::Launch { .. } => "launch",
            Self::CloseGame { .. } => "close_game",
            Self::SetVersion { .. } => "set_version",
            Self::Rollback { .. } => "rollback",
            Self::RestoreBackup { .. } => "restore_backup",
            Self::RateSafeMode { .. } => "rate_safe_mode",
            Self::FinishSafeMode { .. } => "finish_safe_mode",
            Self::RemoveMod { .. } => "remove_mod",
            Self::DeleteProfile { .. } => "delete_profile",
            Self::DeleteVersion { .. } => "delete_version",
            Self::DeleteSnapshot { .. } => "delete_snapshot",
            Self::DeleteBackups { .. } => "delete_backups",
            Self::DeleteOwnProxy { .. } => "delete_own_proxy",
        }
    }

    fn level(&self) -> AgentLevel {
        match self {
            Self::Launch { .. } | Self::CloseGame { .. } => AgentLevel::Launch,
            _ => AgentLevel::Change,
        }
    }
}

/// Один план за раз: новый заменяет прежний, как в окне.
#[derive(Default)]
pub struct Plans {
    current: Option<Planned>,
    /// Последний предпросмотр импорта.
    pub import: Option<ArchiveView>,
}

struct Planned {
    id: Uuid,
    title: String,
    action: Action,
    digest: Sha256,
    made: i64,
}

/// Что будет сделано и на что нужно согласие человека.
struct Prepared {
    title: String,
    consequences: Vec<String>,
    consents: Vec<String>,
    /// Согласие даёт только человек, даже если агенту разрешено соглашаться самому.
    human_only: bool,
    details: Value,
    /// Замечания, из-за которых выполнить план нельзя.
    blocked: bool,
    /// Входит в отпечаток, но агенту не показывается.
    hidden: String,
    /// Внутренний номер плана ядра или готовый запрос запуска.
    inner: Inner,
}

enum Inner {
    None,
    Plan(Uuid),
    Launch(Box<LaunchRequest>),
}

impl Prepared {
    fn new(title: String, consequences: Vec<String>) -> Self {
        Self {
            title,
            consequences,
            consents: vec![],
            human_only: false,
            details: Value::Null,
            blocked: false,
            hidden: String::new(),
            inner: Inner::None,
        }
    }
}

fn expired(id: Uuid) -> Error {
    Error::new(
        "PLAN_EXPIRED",
        "План устарел: после показа что-то изменилось, прошло 15 минут или номер уже использован",
        id,
        "Вызовите plan_action ещё раз и покажите человеку новый план",
    )
}

fn side(side: Option<&SideView>) -> Value {
    side.map_or(
        Value::Null,
        |s| json!({ "version": s.label, "enabled": s.enabled }),
    )
}

fn files(diff: &FilesDiffView) -> Value {
    json!({ "added": diff.added.total, "removed": diff.removed.total, "changed": diff.changed.total })
}

impl Plans {
    pub fn title(&self, id: Uuid) -> String {
        let found = self.current.as_ref().filter(|p| p.id == id);
        found.map_or_else(String::new, |p| p.title.clone())
    }

    async fn drop_current(&mut self, core: &Core) -> Result<()> {
        match self.current.take() {
            Some(old) => core.db.forget_request(old.id).await,
            None => Ok(()),
        }
    }

    pub async fn propose(
        &mut self,
        core: &Core,
        access: AgentAccess,
        action: Action,
    ) -> Result<Value> {
        check_level(access, action.level())?;
        self.drop_current(core).await?;
        let found = prepare(core, &action).await?;
        let digest = digest(core, &found).await?;
        let id = Uuid::new_v4();
        let view = json!({
            // Заблокированный план номера не получает.
            "plan_id": (!found.blocked).then_some(id),
            "blocked": found.blocked,
            "title": found.title,
            "consequences": found.consequences,
            "needs_human_consent": found.consents,
            "consent": match (found.consents.is_empty(), access.consent && !found.human_only) {
                (true, _) => "not_needed",
                (false, true) => "agent_allowed",
                (false, false) => "ask_in_window",
            },
            "expires_in_seconds": AGENT_PLAN_TTL,
            "details": found.details,
        });
        if !found.blocked {
            self.current = Some(Planned {
                id,
                title: found.title,
                action,
                digest,
                made: now(),
            });
        }
        Ok(view)
    }

    pub async fn execute(&mut self, core: &Core, access: AgentAccess, id: Uuid) -> Result<Value> {
        let plan = self.current.take_if(|p| p.id == id);
        let plan = plan.ok_or_else(|| expired(id))?;
        match self.run(core, access, &plan).await {
            // Человек ещё не ответил: номер остаётся в силе.
            Err(e) if e.code == "CONSENT_REQUIRED" => {
                self.current = Some(plan);
                Err(e)
            }
            done => {
                // Просроченный запрос всё равно исчезнет, а результат действия терять нельзя.
                let _ = core.db.forget_request(id).await;
                done
            }
        }
    }

    async fn run(&self, core: &Core, access: AgentAccess, plan: &Planned) -> Result<Value> {
        check_level(access, plan.action.level())?;
        if now() - plan.made > AGENT_PLAN_TTL {
            return Err(expired(plan.id));
        }
        let found = prepare(core, &plan.action).await?;
        if found.blocked || digest(core, &found).await? != plan.digest {
            return Err(expired(plan.id));
        }
        if !found.consents.is_empty() && (found.human_only || !access.consent) {
            match core.db.take_answer(plan.id).await? {
                Some(true) => {}
                Some(false) => {
                    return Err(denied(
                        "CONSENT_DENIED",
                        "Человек отказал в окне Runekeeper",
                        "Не повторяйте это действие без новой просьбы человека",
                    ));
                }
                None => {
                    let details = found.consents.iter().chain(&found.consequences);
                    let request = AgentRequest {
                        id: plan.id,
                        title: found.title.clone(),
                        details: details.cloned().collect(),
                    };
                    core.db.ask_human(&request).await?;
                    return Err(denied(
                        "CONSENT_REQUIRED",
                        "Нужно согласие человека, запрос показан в окне Runekeeper",
                        "Попросите человека открыть Runekeeper и ответить, затем повторите execute_plan с тем же plan_id",
                    ));
                }
            }
        }
        apply(core, plan.action.clone(), found.inner).await
    }
}

/// Отпечаток плана и всего, что видит окно: любое изменение делает номер недействительным.
async fn digest(core: &Core, found: &Prepared) -> Result<Sha256> {
    let list = core.profiles().await?;
    let sessions = core.db.unfinished_sessions().await?;
    let sessions = sessions.iter().map(|s| (s.id, s.status.as_str()));
    let state = json!([
        list.active_id,
        list.profiles,
        core.mods().await?,
        core.backups().await?,
        core.own_proxies().await?,
        core.installations().await?,
        core.safe_modes().await?,
        sessions.collect::<Vec<_>>(),
        found.title,
        found.consequences,
        found.consents,
        found.details,
        found.hidden,
    ]);
    Ok(Sha256::of(state.to_string().as_bytes()))
}

async fn prepare(core: &Core, action: &Action) -> Result<Prepared> {
    match action {
        Action::Launch {
            profile_id,
            account_id,
            mod_proxies,
        } => launch(core, *profile_id, account_id.clone(), *mod_proxies).await,
        Action::CloseGame { session_id } => {
            let sessions = core.sessions().await?;
            let session = sessions
                .into_iter()
                .find(|s| s.id == *session_id)
                .ok_or_else(|| not_found("Сессия не найдена", *session_id))?;
            let profile = core.db.profile(session.profile_id).await?;
            let vanilla = profile.mode == ProfileMode::Vanilla;
            let name = profile.name;
            let mut found = Prepared::new(
                format!("Закрыть игру с профилем «{name}»"),
                vec!["Затем будет сделана копия сохранения, а временные файлы убраны".into()],
            );
            found.consents = vec!["Игра закроется, несохранённый прогресс пропадёт".into()];
            found.human_only = true;
            if vanilla {
                let text = "Игру запускает Steam: Runekeeper не может доказать, что она относится к этой сессии, и не закроет её";
                found.consequences = vec![text.into()];
            }
            found.blocked = vanilla
                || session.needs_recovery
                || !matches!(
                    session.status,
                    SessionStatus::Starting | SessionStatus::Running
                );
            found.details = json!({ "status": session.status });
            Ok(found)
        }
        Action::SetVersion {
            profile_id,
            mod_id,
            version_id,
        } => {
            let title = format!(
                "Сменить версию мода «{}» в профиле «{}»",
                name_of(core, *mod_id).await,
                core.db.profile(*profile_id).await?.name
            );
            let input = ChangeInput::Set {
                mod_id: *mod_id,
                version_id: *version_id,
            };
            change(core, title, *profile_id, input).await
        }
        Action::Rollback {
            profile_id,
            snapshot_id,
            mod_id,
        } => {
            let profile = core.db.profile(*profile_id).await?.name;
            let title = match mod_id {
                Some(id) => format!(
                    "Откатить мод «{}» в профиле «{profile}»",
                    name_of(core, *id).await
                ),
                None => format!("Откатить профиль «{profile}» к снимку"),
            };
            let input = ChangeInput::Rollback {
                snapshot_id: *snapshot_id,
                mod_id: *mod_id,
            };
            change(core, title, *profile_id, input).await
        }
        Action::RestoreBackup {
            backup_id,
            profile_id,
        } => {
            let profile = core.db.profile(*profile_id).await?;
            let backup = core
                .backups()
                .await?
                .into_iter()
                .find(|b| b.id == *backup_id);
            let backup =
                backup.ok_or_else(|| not_found("Копия сохранения не найдена", *backup_id))?;
            core.verify_backup(*backup_id).await?;
            let mut found = Prepared::new(
                format!("Восстановить сохранение профиля «{}»", profile.name),
                vec![
                    "Нынешнее сохранение профиля будет заменено файлами копии".into(),
                    "Перед заменой Runekeeper сделает копию нынешнего сохранения".into(),
                ],
            );
            found.details = json!({ "backup": backup });
            Ok(found)
        }
        Action::RateSafeMode {
            safe_mode_id,
            verdict,
        } => {
            let run = core
                .safe_modes()
                .await?
                .into_iter()
                .find(|s| s.run.id == *safe_mode_id);
            let run = run.ok_or_else(|| not_found("Проверка не найдена", *safe_mode_id))?;
            let answer = match verdict {
                Verdict::Works => "работает",
                Verdict::Broken => "сломано",
                Verdict::Unclear => "непонятно",
            };
            let mut found = Prepared::new(
                format!("Безопасный режим «{}»: оценка «{answer}»", run.name),
                vec!["По оценке выбирается следующий шаг поиска".into()],
            );
            found.consents = vec![format!("Вы видели этот запуск, и ваш ответ: «{answer}»")];
            found.blocked = !run.launched;
            found.details = json!({ "step_launched": run.launched, "step": run.run.step });
            Ok(found)
        }
        Action::FinishSafeMode { safe_mode_id } => {
            let run = core
                .safe_modes()
                .await?
                .into_iter()
                .find(|s| s.run.id == *safe_mode_id);
            let run = run.ok_or_else(|| not_found("Проверка не найдена", *safe_mode_id))?;
            Ok(Prepared::new(
                format!("Завершить безопасный режим «{}»", run.name),
                vec![
                    "Копия профиля и тестовое сохранение будут удалены".into(),
                    "Основной профиль и его сохранение не изменятся".into(),
                ],
            ))
        }
        Action::RemoveMod { profile_id, mod_id } => {
            let profile = core.db.profile(*profile_id).await?;
            if !profile.mods.iter().any(|m| m.mod_id == *mod_id) {
                return Err(not_found("Этого мода нет в профиле", *mod_id));
            }
            let mut found = Prepared::new(
                format!(
                    "Убрать мод «{}» из профиля «{}»",
                    name_of(core, *mod_id).await,
                    profile.name
                ),
                vec!["Файлы мода останутся в библиотеке".into()],
            );
            let affected = core.disable_impact(*profile_id, *mod_id).await?;
            found.details = json!({ "affected": issues(&affected) });
            Ok(found)
        }
        Action::DeleteProfile { profile_id } => {
            let list = core.profiles().await?.profiles;
            let profile = list.into_iter().find(|p| p.id == *profile_id);
            let profile = profile.ok_or_else(|| not_found("Профиль не найден", *profile_id))?;
            Ok(Prepared::new(
                format!("Удалить профиль «{}»", profile.name),
                vec![
                    format!(
                        "Список модов ({}) и история ({}) профиля пропадут, вернуть их нельзя",
                        profile.mods.len(),
                        profile.history.len()
                    ),
                    "Моды в библиотеке, сохранения и их копии останутся".into(),
                ],
            ))
        }
        Action::DeleteVersion { version_id } => {
            let view = core.plan_removal(*version_id, |_, _, _| {}).await?;
            let mods = core.mods().await?;
            let label = mods.iter().find_map(|m| {
                let version = m.versions.iter().find(|v| v.id == *version_id)?;
                Some(format!("{} {}", m.name, version.label))
            });
            let mut found = Prepared::new(
                format!("Удалить версию мода «{}»", label.unwrap_or_default()),
                vec![format!(
                    "Файлы версии ({}, {} байт) будут стёрты из библиотеки",
                    view.file_count, view.size_bytes
                )],
            );
            found.blocked = !view.removable;
            found.details = json!({
                "used_by_profiles": view.profiles, "used_by_snapshots": view.snapshots,
                "used_by_sessions": view.sessions, "affected": issues(&view.impact),
                "extra_files": view.files.as_ref().map(|f| f.extra.total),
            });
            found.inner = Inner::Plan(view.id);
            Ok(found)
        }
        Action::DeleteSnapshot {
            profile_id,
            snapshot_id,
        } => {
            let profile = core.db.profile(*profile_id).await?;
            let view = core
                .plan_snapshot_removal(*profile_id, *snapshot_id)
                .await?;
            let mut found = Prepared::new(
                format!("Удалить снимок истории профиля «{}»", profile.name),
                vec!["Откатиться к этому снимку будет нельзя. Файлы модов останутся".into()],
            );
            found.blocked = !view.removable;
            let blocker = view.blocker.map(|b| vec![b]).unwrap_or_default();
            found.details = json!({
                "blocker": issues(&blocker),
                "freed_versions": view.freed_versions,
            });
            found.inner = Inner::Plan(view.id);
            Ok(found)
        }
        Action::DeleteBackups { backup_ids } => {
            let mut backups = core.backups().await?;
            backups.retain(|b| backup_ids.contains(&b.id));
            if let Some(id) = backup_ids
                .iter()
                .find(|id| backups.iter().all(|b| b.id != **id))
            {
                return Err(not_found("Копия сохранения не найдена", *id));
            }
            let size: u64 = backups.iter().map(|b| b.size_bytes).sum();
            let mut found = Prepared::new(
                format!("Удалить копии сохранений: {}", backups.len()),
                vec![format!("{size} байт будет стёрто, вернуть копии нельзя")],
            );
            found
                .consents
                .push("Копии сохранений будут стёрты навсегда".into());
            // Закреплённую копию удаляют только в окне, сначала открепив.
            found.blocked = backups.is_empty() || backups.iter().any(|b| b.pinned);
            found.details = json!({ "backups": backups });
            Ok(found)
        }
        Action::DeleteOwnProxy { own_proxy_id } => {
            let list = core.own_proxies().await?;
            let item = list.into_iter().find(|p| p.id == *own_proxy_id);
            let item = item.ok_or_else(|| not_found("Своя DLL не найдена", *own_proxy_id))?;
            Ok(Prepared::new(
                format!("Удалить свою proxy DLL «{}»", item.title),
                vec![format!(
                    "Копия {} пропадёт из хранилища, профилей с ней: {}",
                    item.target,
                    item.profiles.len()
                )],
            ))
        }
    }
}

async fn change(
    core: &Core,
    title: String,
    profile_id: Uuid,
    input: ChangeInput,
) -> Result<Prepared> {
    let view = core.plan_change(profile_id, input, |_, _, _| {}).await?;
    let mut found = Prepared::new(
        title,
        vec![
            "Перед изменением Runekeeper сохранит снимок профиля, к нему можно вернуться".into(),
            "Сохранения игры не изменятся".into(),
        ],
    );
    let mut mods = vec![];
    for m in &view.mods {
        mods.push(json!({
            "mod_id": m.mod_id, "name": name_of(core, m.mod_id).await, "base": m.base,
            "before": side(m.before.as_ref()), "after": side(m.after.as_ref()),
            "files": m.files.as_ref().map(files),
        }));
    }
    found.details = json!({
        "mods": mods, "other": view.other, "order_changed": view.order_changed,
        "settings_changed": view.settings_changed, "game_changed": view.game_changed,
        "checks": issues(&view.checks),
    });
    found.blocked = view.blocked;
    found.inner = Inner::Plan(view.id);
    Ok(found)
}

async fn launch(
    core: &Core,
    profile_id: Uuid,
    account: Option<String>,
    mod_proxies: bool,
) -> Result<Prepared> {
    let profile = core.db.profile(profile_id).await?;
    let account_ref = match account {
        Some(account) => Some(account),
        None => core.last_account(profile_id).await?,
    };
    let mut request = LaunchRequest {
        profile_id,
        account_ref,
        // Само согласие спрашивается ниже: здесь нужен полный план.
        confirm_first_copy: true,
        mod_proxies,
        ..Default::default()
    };
    let view = core.preflight(&request, |_, _, _| {}).await?;
    let mut found = Prepared::new(
        format!("Запустить игру с профилем «{}»", profile.name),
        vec!["Пока игра работает, менять профиль нельзя".into()],
    );
    found.details = json!({ "checks": issues(&view.checks), "account_id": request.account_ref });
    let warning = |i: &&IssueView| i.severity == "warning";
    let warnings = view.checks.iter().filter(warning);
    found.consents = warnings
        .map(|i| format!("Запуск с предупреждением: {}", i.message))
        .collect();
    let Some(plan) = view.plan else {
        found.blocked = true;
        return Ok(found);
    };
    if core.db.safe_mode_by_copy(profile_id).await?.is_some() {
        found
            .consents
            .push("Диагностический запуск безопасного режима".into());
    }
    if plan.backs_up_save {
        found
            .consequences
            .push("Перед запуском будет сделана копия сохранения".into());
    }
    if plan.copies_vanilla_save {
        let text = "Обычное сохранение будет скопировано в отдельное сохранение профиля";
        found.consents.push(text.into());
    }
    if plan.copies_profile_save.is_some() {
        let text = "Сохранение основного профиля будет скопировано в тестовое";
        found.consents.push(text.into());
    }
    let mut placed = vec![];
    if let Some(proxy) = &plan.proxy {
        for file in &proxy.files {
            placed.push(json!({ "name": file.name, "sha256": file.sha256.to_string(), "size_bytes": file.size }));
            let text = "На время игры в папку игры будет помещён файл";
            found.consents.push(format!("{text} {}", file.name));
        }
        request.proxy = Some(proxy.confirmation.to_string());
    }
    let mut foreign = vec![];
    if let Some(dlls) = &plan.foreign_dlls {
        for (name, hash) in &dlls.files {
            foreign.push(json!({ "name": name, "sha256": hash.to_string() }));
            if !dlls.remembered {
                found
                    .consents
                    .push(format!("Игра загрузит чужую DLL из своей папки: {name}"));
            }
        }
        if !dlls.remembered {
            request.foreign_dlls = Some(dlls.confirmation.to_string());
        }
    }
    found.details["placed_files"] = placed.into();
    found.details["foreign_dlls"] = foreign.into();
    found.details["save_name"] = plan.save_name.clone().into();
    // Программа, аргументы и текст профиля ME3: пути агенту не нужны, но их смена отменяет план.
    found.hidden = format!("{plan:?}");
    found.inner = Inner::Launch(Box::new(request));
    Ok(found)
}

async fn apply(core: &Core, action: Action, inner: Inner) -> Result<Value> {
    let quiet = |_: &'static str, _: u64, _: u64| {};
    let done = json!({ "done": true });
    match (action, inner) {
        (Action::Launch { .. }, Inner::Launch(request)) => {
            // За игрой следит этот процесс, окно видит сессию через общую БД.
            let session = core.start_session(&request, Arc::new(|_| {})).await?;
            Ok(json!({ "done": true, "session": session }))
        }
        (Action::CloseGame { session_id }, _) => {
            core.close_session(session_id).await?;
            Ok(json!({ "done": true, "closing": true }))
        }
        (
            Action::SetVersion { profile_id, .. } | Action::Rollback { profile_id, .. },
            Inner::Plan(id),
        ) => {
            let left = core.apply_change(profile_id, id, quiet).await?;
            Ok(json!({ "done": true, "checks": issues(&left) }))
        }
        (Action::DeleteVersion { .. }, Inner::Plan(id)) => {
            let stuck = core.remove_version(id, quiet).await?;
            Ok(json!({ "done": true, "issues": issues(&Vec::from_iter(stuck)) }))
        }
        (Action::DeleteSnapshot { .. }, Inner::Plan(id)) => {
            let view = core.remove_snapshot(id).await?;
            Ok(json!({ "done": true, "issues": issues(&Vec::from_iter(view.stuck)) }))
        }
        (
            Action::RestoreBackup {
                backup_id,
                profile_id,
            },
            _,
        ) => {
            let warnings = core.restore_backup(backup_id, profile_id).await?;
            Ok(json!({ "done": true, "issues": issues(&warnings) }))
        }
        (
            Action::RateSafeMode {
                safe_mode_id,
                verdict,
            },
            _,
        ) => {
            let view = core.rate_safe_mode(safe_mode_id, verdict).await?;
            Ok(json!({ "done": true, "safe_mode": view }))
        }
        (Action::FinishSafeMode { safe_mode_id }, _) => {
            core.finish_safe_mode(safe_mode_id, false).await?;
            Ok(done)
        }
        (Action::RemoveMod { profile_id, mod_id }, _) => {
            core.remove_profile_mod(profile_id, mod_id).await?;
            Ok(done)
        }
        (Action::DeleteProfile { profile_id }, _) => {
            core.remove_profile(profile_id).await?;
            Ok(done)
        }
        (Action::DeleteBackups { backup_ids }, _) => {
            let removed = core.remove_backups(&backup_ids).await?;
            Ok(json!({ "done": true, "removed": removed }))
        }
        (Action::DeleteOwnProxy { own_proxy_id }, _) => {
            core.remove_own_proxy(own_proxy_id).await?;
            Ok(done)
        }
        (
            Action::Launch { .. }
            | Action::SetVersion { .. }
            | Action::Rollback { .. }
            | Action::DeleteVersion { .. }
            | Action::DeleteSnapshot { .. },
            _,
        ) => unreachable!("prepare отдаёт внутренний номер для каждого такого действия"),
    }
}
