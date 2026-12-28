//! Сервер для ИИ по настоящему протоколу на поддельной игре. Окно заменяет второе ядро в той же папке.
use rmcp::{
    RoleClient, ServiceExt,
    model::{CallToolRequestParams, CallToolResult},
    service::RunningService,
};
use serde_json::{Value, json};

use super::*;
use crate::{
    commands::App,
    mcp::Server,
    settings::{AgentAccess, AgentLevel},
};

struct Agent {
    client: RunningService<RoleClient, ()>,
    window: Core,
}

const fn level(level: AgentLevel) -> AgentAccess {
    AgentAccess {
        enabled: true,
        level,
        consent: false,
    }
}

impl Agent {
    async fn new(env: &Env, access: AgentAccess) -> Self {
        let places = (locations(&env.fx), env.fx.sources());
        let app = App::new(move || Ok(places.clone())).with_core(env.core.clone());
        let (ours, theirs) = tokio::io::duplex(1 << 16);
        tokio::spawn(async move {
            let service = Server::new(app).serve(theirs).await.unwrap();
            service.waiting().await.unwrap();
        });
        let window = quick(&env.fx).await;
        window.ensure_scanned().await.unwrap();
        window.set_agent_access(access).unwrap();
        Self {
            client: ().serve(ours).await.unwrap(),
            window,
        }
    }

    async fn raw(&self, tool: &'static str, args: Value) -> CallToolResult {
        let args = args.as_object().unwrap().clone();
        let request = CallToolRequestParams::new(tool).with_arguments(args);
        self.client.call_tool(request).await.unwrap()
    }

    async fn ok(&self, tool: &'static str, args: Value) -> Value {
        let result = self.raw(tool, args).await;
        let value = result.structured_content.unwrap();
        assert_eq!(result.is_error, Some(false), "{tool}: {value}");
        value
    }

    /// Код ошибки. У каждой есть текст и действие.
    async fn code(&self, tool: &'static str, args: Value) -> String {
        let result = self.raw(tool, args).await;
        let value = result.structured_content.unwrap();
        assert_eq!(result.is_error, Some(true), "{tool}: {value}");
        assert!(!value["message"].as_str().unwrap().is_empty());
        assert!(!value["action"].as_str().unwrap().is_empty(), "{value}");
        value["code"].as_str().unwrap().into()
    }

    async fn plan(&self, action: Value) -> Value {
        self.ok("plan_action", json!({ "action": action })).await
    }

    async fn execute(&self, plan: &Value) -> Value {
        let args = json!({ "plan_id": plan["plan_id"] });
        self.ok("execute_plan", args).await
    }

    async fn refused(&self, plan: &Value) -> String {
        let args = json!({ "plan_id": plan["plan_id"] });
        self.code("execute_plan", args).await
    }
}

/// Мод из папки фикстуры в профиле.
async fn imported(agent: &Agent, env: &Env, name: &str, text: &str) -> Value {
    let path = zip(&env.fx, &format!("{name}.zip"), &[("parts/x", text)]);
    let args = json!({ "path": path, "profile_id": env.modded });
    let found = agent.ok("preview_import", args).await;
    assert_eq!(found["plan"]["file_count"], 1);
    let args = json!({ "import_id": found["import_id"], "name": name, "version": "1.0",
        "profile_id": env.modded });
    let done = agent.ok("import_mod", args).await;
    assert_eq!(done["profile_error"], Value::Null);
    done["mods"][0].clone()
}

#[tokio::test]
async fn protocol_from_start_to_launch() {
    let env = Env::new().await;
    let agent = Agent::new(&env, AgentAccess::default()).await;
    let info = agent.client.peer_info().unwrap().clone();
    let instructions = info.instructions.clone().unwrap();
    assert!(instructions.contains("данные"), "{instructions}");
    let tools = agent.client.list_all_tools().await.unwrap();
    assert!(tools.len() > 20);
    for tool in &tools {
        assert!(tool.description.is_some(), "{}", tool.name);
        assert_eq!(tool.input_schema["type"], "object", "{}", tool.name);
    }

    // По умолчанию закрыто всё, и чтение тоже.
    assert_eq!(agent.code("overview", json!({})).await, "AGENT_ACCESS_OFF");
    agent
        .window
        .set_agent_access(level(AgentLevel::Read))
        .unwrap();
    let seen = agent.ok("overview", json!({})).await;
    assert_eq!(seen["profiles"].as_array().unwrap().len(), 2);
    assert_eq!(seen["access"]["level"], "read");
    let new = json!({ "name": "Новый", "installation_id": seen["installations"][0]["id"],
        "runtime_id": seen["installations"][0]["runtimes"][0]["id"] });
    assert_eq!(
        agent.code("create_profile", new.clone()).await,
        "AGENT_LEVEL_LOW"
    );
    let launch = json!({ "kind": "launch", "profile_id": env.modded, "account_id": env.account });
    let plan = json!({ "action": launch });
    assert_eq!(
        agent.code("plan_action", plan.clone()).await,
        "AGENT_LEVEL_LOW"
    );

    agent
        .window
        .set_agent_access(level(AgentLevel::Change))
        .unwrap();
    let before = agent.window.agent_state().await.unwrap().token;
    let made = agent.ok("create_profile", new).await;
    // Окно видит изменение без перезапуска.
    assert_ne!(agent.window.agent_state().await.unwrap().token, before);
    let list = agent.window.profiles().await.unwrap().profiles;
    assert!(list.iter().any(|p| made["profile_id"] == json!(p.id)));
    let a = imported(&agent, &env, "Первый", "1").await["modId"].clone();
    let b = imported(&agent, &env, "Второй", "2").await["modId"].clone();
    let args = json!({ "profile_id": env.modded, "mod_ids": [b, a] });
    agent.ok("set_load_order", args).await;
    let args = json!({ "profile_id": env.modded, "mod_id": a, "enabled": false });
    agent.ok("set_mod_enabled", args).await;
    let profile = agent
        .ok("get_profile", json!({ "profile_id": env.modded }))
        .await;
    let order: Vec<_> = profile["load_order"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| (m["name"].as_str().unwrap(), m["enabled"].as_bool().unwrap()))
        .collect();
    assert_eq!(order, [("Второй", true), ("Первый", false)]);
    let checks = agent
        .ok(
            "check_profile",
            json!({ "profile_id": env.modded, "sections": ["folder"] }),
        )
        .await;
    assert_eq!(checks["checks"].as_array().unwrap().len(), 1);
    let bad = json!({ "path": "mod.zip" });
    assert_eq!(agent.code("preview_import", bad).await, "INVALID_PATH");
    assert_eq!(
        agent.code("plan_action", plan.clone()).await,
        "AGENT_LEVEL_LOW"
    );

    // Запуск: первая копия сейва требует согласия человека.
    agent
        .window
        .set_agent_access(level(AgentLevel::Launch))
        .unwrap();
    let plan = agent.plan(launch.clone()).await;
    assert_eq!(plan["consent"], "ask_in_window", "{plan}");
    assert!(!plan.to_string().contains(STEAM_ID));
    assert_eq!(agent.refused(&plan).await, "CONSENT_REQUIRED");
    assert_eq!(agent.refused(&plan).await, "CONSENT_REQUIRED");
    assert!(!env.own_save().exists());
    let asked = agent.window.agent_state().await.unwrap().requests;
    assert_eq!(asked.len(), 1);
    let text = asked[0].details.join(" ");
    assert!(text.contains("Обычное сохранение"), "{text}");
    agent
        .window
        .db
        .answer_agent(asked[0].id, true)
        .await
        .unwrap();
    let done = agent.execute(&plan).await;
    assert!(done["session"]["id"].is_string());
    assert_eq!(agent.refused(&plan).await, "PLAN_EXPIRED");

    // Игру ведёт сервер агента: для окна она идёт, а не ждёт восстановления.
    let running = async |core: &Core| {
        for _ in 0..500 {
            let found = core.sessions().await.unwrap();
            if found.iter().any(|s| s.status.as_str() == "running") {
                return found;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        panic!("игра не запустилась");
    };
    assert!(!running(&agent.window).await[0].needs_recovery);
    let token = agent.window.agent_state().await.unwrap().token;
    let rename = json!({ "profile_id": env.modded, "name": "Нельзя" });
    assert_eq!(
        agent.code("update_profile", rename).await,
        "PROFILE_IN_SESSION"
    );
    env.stop();
    for _ in 0..500 {
        if agent.window.sessions().await.unwrap().is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(agent.window.sessions().await.unwrap().is_empty());
    assert_ne!(agent.window.agent_state().await.unwrap().token, token);
    let log = agent
        .ok("get_session_log", json!({ "profile_id": env.modded }))
        .await;
    assert_eq!(log["session"]["status"], "completed");
    let saves = agent
        .ok("list_saves", json!({ "profile_id": env.modded }))
        .await;
    assert!(saves["backup_count"].as_u64().unwrap() >= 1);

    // Журнал для Настроек: действия, отказы и названия вместо путей.
    let log = agent.window.agent_access().await.unwrap().log;
    let find = |tool: &str, code: Option<&str>| {
        log.iter()
            .any(|e| e.tool == tool && e.code.as_deref() == code)
    };
    assert!(find("import_mod", None) && find("execute_plan", None));
    assert!(find("execute_plan", Some("CONSENT_REQUIRED")));
    assert!(find("create_profile", Some("AGENT_LEVEL_LOW")));
    let root = env.fx.root.to_str().unwrap();
    assert!(log.iter().all(|e| !e.subject.contains(root)));
}

#[tokio::test]
async fn plan_dies_after_any_change() {
    let env = Env::new().await;
    let agent = Agent::new(&env, level(AgentLevel::Change)).await;
    let delete = json!({ "kind": "delete_profile", "profile_id": env.vanilla });
    let exists = async || {
        let list = agent.window.profiles().await.unwrap().profiles;
        list.iter().any(|p| p.id == env.vanilla)
    };

    // Человек изменил в окне другой профиль.
    let plan = agent.plan(delete.clone()).await;
    assert_eq!(plan["consent"], "not_needed");
    let patch = ProfilePatch {
        name: Some("Переименован".into()),
        ..Default::default()
    };
    agent
        .window
        .update_profile(env.modded, patch)
        .await
        .unwrap();
    assert_eq!(agent.refused(&plan).await, "PLAN_EXPIRED");
    assert_eq!(agent.refused(&plan).await, "PLAN_EXPIRED");
    assert!(exists().await);

    // Новый план отменяет прежний, доступ проверяется и на втором шаге.
    let first = agent.plan(delete.clone()).await;
    let second = agent.plan(delete.clone()).await;
    assert_eq!(agent.refused(&first).await, "PLAN_EXPIRED");
    agent
        .window
        .set_agent_access(level(AgentLevel::Read))
        .unwrap();
    assert_eq!(agent.refused(&second).await, "AGENT_LEVEL_LOW");
    assert!(exists().await);
    agent
        .window
        .set_agent_access(level(AgentLevel::Change))
        .unwrap();
    agent.execute(&second).await;
    assert!(!exists().await);
    assert_eq!(agent.refused(&second).await, "PLAN_EXPIRED");
}

#[tokio::test]
async fn versions_saves_and_removal_go_through_plans() {
    let env = Env::new().await;
    let agent = Agent::new(&env, level(AgentLevel::Change)).await;
    let first = imported(&agent, &env, "Мод", "1").await;
    let path = zip(&env.fx, "next.zip", &[("parts/x", "2")]);
    let found = agent.ok("preview_import", json!({ "path": path })).await;
    let args = json!({ "import_id": found["import_id"], "version": "2.0",
        "update_mod_id": first["modId"], "profile_id": env.modded });
    let next = agent.ok("import_mod", args).await;
    // Другую версию молча не поставить.
    assert_eq!(next["profile_error"]["code"], "VERSION_PLAN_REQUIRED");
    let next = &next["mods"][0]["versionId"];
    let current = async || {
        let list = agent.window.profiles().await.unwrap().profiles;
        let profile = list.into_iter().find(|p| p.id == env.modded).unwrap();
        (json!(profile.mods[0].version_id), profile.history)
    };

    let update = json!({ "kind": "set_version", "profile_id": env.modded,
        "mod_id": first["modId"], "version_id": next });
    let plan = agent.plan(update).await;
    assert_eq!(plan["details"]["mods"][0]["files"]["changed"], 1, "{plan}");
    agent.execute(&plan).await;
    let (version, history) = current().await;
    assert_eq!(&version, next);
    let rollback = json!({ "kind": "rollback", "profile_id": env.modded,
        "snapshot_id": history.last().unwrap().id });
    let plan = agent.plan(rollback).await;
    agent.execute(&plan).await;
    assert_eq!(current().await.0, first["versionId"]);

    // Версию держит профиль: номера у заблокированного плана нет.
    let used = json!({ "kind": "delete_version", "version_id": first["versionId"] });
    let plan = agent.plan(used).await;
    assert_eq!(
        (&plan["blocked"], &plan["plan_id"]),
        (&json!(true), &Value::Null)
    );

    let args = json!({ "profile_id": env.vanilla, "account_id": env.account });
    let backup = agent.ok("create_backup", args).await["backup_id"].clone();
    common::write(env.saves.join("ER0000.sl2"), "ПОСЛЕ");
    let restore =
        json!({ "kind": "restore_backup", "backup_id": backup, "profile_id": env.vanilla });
    let plan = agent.plan(restore).await;
    assert_eq!(
        fs::read(env.saves.join("ER0000.sl2")).unwrap(),
        "ПОСЛЕ".as_bytes()
    );
    agent.execute(&plan).await;
    assert_eq!(fs::read(env.saves.join("ER0000.sl2")).unwrap(), b"VANILLA");

    // Копии сейвов без человека не удаляются.
    let count = agent.window.backups().await.unwrap().len();
    let erase = json!({ "kind": "delete_backups", "backup_ids": [backup] });
    let plan = agent.plan(erase).await;
    assert_eq!(agent.refused(&plan).await, "CONSENT_REQUIRED");
    assert_eq!(agent.window.backups().await.unwrap().len(), count);
    let asked = agent.window.agent_state().await.unwrap().requests;
    let answer = agent.window.db.answer_agent(asked[0].id, true);
    answer.await.unwrap();
    assert_eq!(agent.execute(&plan).await["removed"], 1);
    assert_eq!(agent.window.backups().await.unwrap().len(), count - 1);

    let remove =
        json!({ "kind": "remove_mod", "profile_id": env.modded, "mod_id": first["modId"] });
    let plan = agent.plan(remove).await;
    agent.execute(&plan).await;
    let list = agent.window.profiles().await.unwrap().profiles;
    assert!(
        list.iter()
            .find(|p| p.id == env.modded)
            .unwrap()
            .mods
            .is_empty()
    );
}

#[tokio::test]
async fn foreign_and_own_dlls_need_a_human() {
    let env = Env::new().await;
    let game = env.fx.steam().join("steamapps/common/ELDEN RING/Game");
    common::write(game.join("winmm.dll"), "чужая");
    let dll = env.fx.root.join("dxgi.dll");
    common::write(&dll, "своя");
    let dll = env.core.pick_own_proxy(PickKind::Dll, dll).await.unwrap();
    let input = OwnProxyInput {
        id: None,
        title: "Графика".into(),
        target: "dxgi.dll".into(),
        load_order: None,
        dll: Some(dll.id),
        add: vec![],
        remove: vec![],
        trusted: true,
    };
    let id = env.core.save_own_proxy(input).await.unwrap();
    let switch = OwnProxySwitch {
        id,
        profile_id: env.modded,
        enabled: true,
        replace: false,
    };
    env.core.set_own_proxy(switch).await.unwrap();
    let agent = Agent::new(&env, level(AgentLevel::Launch)).await;
    let launch = json!({ "kind": "launch", "profile_id": env.modded, "account_id": env.account });

    let plan = agent.plan(launch.clone()).await;
    assert_eq!(
        plan["details"]["placed_files"][0]["name"], "dxgi.dll",
        "{plan}"
    );
    assert_eq!(plan["details"]["foreign_dlls"][0]["name"], "winmm.dll");
    assert_eq!(agent.refused(&plan).await, "CONSENT_REQUIRED");
    let asked = agent.window.agent_state().await.unwrap().requests.remove(0);
    let text = asked.details.join(" ");
    assert!(
        text.contains("dxgi.dll") && text.contains("winmm.dll"),
        "{text}"
    );
    agent.window.db.answer_agent(asked.id, false).await.unwrap();
    assert_eq!(agent.refused(&plan).await, "CONSENT_DENIED");
    assert_eq!(agent.refused(&plan).await, "PLAN_EXPIRED");

    // Согласие относится к показанным файлам: подмена DLL после ответа его отменяет.
    let plan = agent.plan(launch.clone()).await;
    assert_eq!(agent.refused(&plan).await, "CONSENT_REQUIRED");
    let asked = agent.window.agent_state().await.unwrap().requests.remove(0);
    agent.window.db.answer_agent(asked.id, true).await.unwrap();
    common::write(game.join("winmm.dll"), "другая");
    assert_eq!(agent.refused(&plan).await, "PLAN_EXPIRED");
    assert!(agent.window.sessions().await.unwrap().is_empty());
    assert!(!game.join("dxgi.dll").exists());

    // Явное разрешение в Настройках: согласие даёт сам агент.
    let allowed = AgentAccess {
        consent: true,
        ..level(AgentLevel::Launch)
    };
    agent.window.set_agent_access(allowed).unwrap();
    let plan = agent.plan(launch).await;
    assert_eq!(plan["consent"], "agent_allowed");
    agent.execute(&plan).await;
    env.stop();
    for _ in 0..500 {
        if agent.window.sessions().await.unwrap().is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(agent.window.sessions().await.unwrap().is_empty());
    assert!(!game.join("dxgi.dll").exists());
    assert_eq!(
        fs::read(game.join("winmm.dll")).unwrap(),
        "другая".as_bytes()
    );
}

#[tokio::test]
async fn window_and_agent_work_at_the_same_time() {
    let env = Env::new().await;
    let agent = Agent::new(&env, level(AgentLevel::Change)).await;
    let seen = agent.ok("overview", json!({})).await;
    let from_agent = async {
        for i in 0..15 {
            let args = json!({ "name": format!("Агент {i}"),
                "installation_id": seen["installations"][0]["id"],
                "runtime_id": seen["installations"][0]["runtimes"][0]["id"] });
            let made = agent.ok("create_profile", args).await;
            let args = json!({ "profile_id": made["profile_id"], "make_active": true });
            agent.ok("update_profile", args).await;
        }
    };
    let from_window = async {
        for i in 0..15 {
            profile(&agent.window, &format!("Окно {i}")).await.unwrap();
            agent.window.set_backup_limit(i + 1).unwrap();
        }
    };
    tokio::join!(from_agent, from_window);
    let list = agent.window.profiles().await.unwrap();
    assert_eq!(list.profiles.len(), 32);
    // Оба писали в settings.json, и ничего не потерялось.
    let active = list.profiles.iter().find(|p| Some(p.id) == list.active_id);
    assert_eq!(active.unwrap().name, "Агент 14");
    let settings = env.core.settings().await.unwrap();
    assert_eq!(settings.backup_limit, 15);
    assert!(agent.window.agent_access().await.unwrap().access.enabled);
}

#[tokio::test]
async fn safe_mode_step_is_rated_by_a_human() {
    let env = Env::new().await;
    let agent = Agent::new(&env, level(AgentLevel::Launch)).await;
    imported(&agent, &env, "Мод", "1").await;
    let args = json!({ "profile_id": env.modded });
    // Тестовый сейв начинается с сейва профиля.
    common::write(env.own_save(), "PROFILE");
    let run = agent.ok("start_safe_mode", args).await["safe_mode"].clone();
    let rate = json!({ "kind": "rate_safe_mode", "safe_mode_id": run["id"], "verdict": "broken" });
    let plan = agent.plan(rate).await;
    assert_eq!(plan["blocked"], true, "{plan}");
    let launch =
        json!({ "kind": "launch", "profile_id": run["copyProfileId"], "account_id": env.account });
    let plan = agent.plan(launch).await;
    let consents = plan["needs_human_consent"].to_string();
    assert!(consents.contains("Диагностический запуск"), "{plan}");
    let finish = json!({ "kind": "finish_safe_mode", "safe_mode_id": run["id"] });
    let plan = agent.plan(finish).await;
    agent.execute(&plan).await;
    assert!(agent.window.safe_modes().await.unwrap().is_empty());
}

/// Список сред агента повторяет окно: для игры вне Steam пары Proton ждут подготовки в окне.
#[tokio::test]
async fn runtimes_match_the_window() {
    let env = Env::new().await;
    let folder = env.fx.root.join("manual/Game");
    common::game_files(&folder);
    let agent = Agent::new(&env, level(AgentLevel::Change)).await;
    let manual = agent.window.add_installation(folder).await.unwrap().id;
    let fix = json!({ "fix": { "kind": "refresh_installations" } });
    agent.ok("apply_fix", fix).await;
    let list = async |source: &str| {
        let seen = agent.ok("overview", json!({})).await;
        let games = seen["installations"].as_array().unwrap().clone();
        let game = games.into_iter().find(|g| g["source"] == source).unwrap();
        (
            game["id"].clone(),
            game["runtimes"].as_array().unwrap().clone(),
        )
    };
    let (steam, native) = list("steam").await;
    assert_eq!(native.len(), 1);
    assert_eq!(native[0]["needs_preparation"], false);
    let (id, offered) = list("manual").await;
    assert_eq!(id, json!(manual));
    // Неисполняемый Proton и префикс без реестра не предлагает и окно.
    assert!(offered.is_empty(), "{offered:?}");
    let apps = env.fx.steam().join("steamapps");
    script(apps.join("common/Proton 9.0/proton"), "#!/bin/sh\nexit 1");
    let pfx = apps.join("compatdata/1245620/pfx");
    common::write(
        pfx.join("system.reg"),
        "WINE REGISTRY Version 2\n#arch=win64\n",
    );
    common::write(pfx.join("user.reg"), "WINE REGISTRY Version 2\n");
    fs::create_dir(pfx.join("dosdevices")).unwrap();
    std::os::unix::fs::symlink(pfx.join("drive_c"), pfx.join("dosdevices/c:")).unwrap();
    std::os::unix::fs::symlink("/", pfx.join("dosdevices/z:")).unwrap();
    let (_, offered) = list("manual").await;
    let raw = offered
        .iter()
        .find(|r| r["needs_preparation"] == true)
        .unwrap();
    assert_eq!(raw["has_saves"], true, "{raw}");

    let new = |game: &Value, runtime: &Value| json!({ "name": "Вне Steam", "installation_id": game, "runtime_id": runtime });
    let refused = agent.code("create_profile", new(&id, &raw["id"])).await;
    assert_eq!(refused, "RUNTIME_NOT_PREPARED");
    let switch = json!({ "profile_id": env.modded, "installation_id": id });
    assert_eq!(
        agent.code("update_profile", switch).await,
        "RUNTIME_NOT_PREPARED"
    );

    // Человек подготовил пару в окне: агент видит её без перезапуска.
    let pair = agent.window.runtimes().await.unwrap();
    let pair = pair.iter().find(|r| r.kind == "steam_proton").unwrap().id;
    let ready = json!(agent.window.configure_proton(pair, true).await.unwrap());
    let (_, offered) = list("manual").await;
    assert_eq!(
        (&offered[0]["id"], &offered[0]["needs_preparation"]),
        (&ready, &json!(false))
    );
    let refused = agent.code("create_profile", new(&steam, &ready)).await;
    assert_eq!(refused, "RUNTIME_NOT_SUITABLE");
    agent.ok("create_profile", new(&id, &ready)).await;
}

/// Закрыть игру агент может только с ответом человека, даже если остальное ему доверено.
#[tokio::test]
async fn closing_the_game_always_asks_the_human() {
    let env = Env::new().await;
    let trusted = AgentAccess {
        consent: true,
        ..level(AgentLevel::Launch)
    };
    let agent = Agent::new(&env, trusted).await;
    let launch = json!({ "kind": "launch", "profile_id": env.modded, "account_id": env.account });
    let plan = agent.plan(launch).await;
    assert_eq!(plan["consent"], "agent_allowed");
    let id = agent.execute(&plan).await["session"]["id"].clone();
    let session = async || {
        let list = agent.window.sessions().await.unwrap();
        list.into_iter().next()
    };
    for _ in 0..500 {
        if session().await.unwrap().status.as_str() == "running" {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }

    let close = json!({ "kind": "close_game", "session_id": id });
    let plan = agent.plan(close.clone()).await;
    assert_eq!(plan["consent"], "ask_in_window", "{plan}");
    assert_eq!(agent.refused(&plan).await, "CONSENT_REQUIRED");
    let asked = agent.window.agent_state().await.unwrap().requests;
    assert!(asked[0].details[0].contains("прогресс"), "{asked:?}");
    let answer = async |yes| {
        let asked = agent.window.agent_state().await.unwrap().requests;
        let db = &agent.window.db;
        db.answer_agent(asked[0].id, yes).await.unwrap();
    };
    answer(false).await;
    assert_eq!(agent.refused(&plan).await, "CONSENT_DENIED");
    assert_eq!(session().await.unwrap().closing, None);

    let plan = agent.plan(close.clone()).await;
    assert_eq!(agent.refused(&plan).await, "CONSENT_REQUIRED");
    answer(true).await;
    agent.execute(&plan).await;
    for _ in 0..500 {
        if session().await.is_none() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let args = json!({ "profile_id": env.modded });
    let log = agent.ok("get_session_log", args).await;
    assert_eq!(log["session"]["status"], "completed");
    assert_eq!(log["session"]["errorCode"], er_launch::CLOSED);
    assert_eq!(log["exit"], Value::Null);
    assert_eq!(
        agent.code("plan_action", json!({ "action": close })).await,
        "NOT_FOUND"
    );
}

/// Сессию ведёт сервер агента, а закрывает её человек кнопкой в окне.
#[tokio::test]
async fn window_closes_the_game_started_by_the_agent() {
    let env = Env::new().await;
    let window = quick(&env.fx).await;
    let id = env
        .core
        .start_session(&env.request(env.modded), env.emit())
        .await
        .unwrap()
        .id;
    for _ in 0..500 {
        if window.sessions().await.unwrap()[0].status.as_str() == "running" {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    window.close_session(id).await.unwrap();
    for _ in 0..500 {
        if window.sessions().await.unwrap().is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let end = window.db.session(id).await.unwrap();
    assert_eq!(end.error_code.as_deref(), Some(er_launch::CLOSED));
}

/// Обычную игру запускает Steam: чья она, не доказать, поэтому плана закрытия нет.
#[tokio::test]
async fn vanilla_game_is_not_offered_for_closing() {
    let env = Env::new().await;
    let agent = Agent::new(&env, level(AgentLevel::Launch)).await;
    let mut request = env.request(env.vanilla);
    request.confirm_first_copy = false;
    let id = env
        .core
        .start_session(&request, env.emit())
        .await
        .unwrap()
        .id;
    let plan = agent
        .plan(json!({ "kind": "close_game", "session_id": id }))
        .await;
    assert_eq!(
        (&plan["blocked"], &plan["plan_id"]),
        (&json!(true), &Value::Null)
    );
    assert!(
        plan["consequences"][0].as_str().unwrap().contains("Steam"),
        "{plan}"
    );
    assert_eq!(
        agent.window.close_session(id).await.unwrap_err().code,
        "CLOSE_UNPROVEN"
    );
    for _ in 0..500 {
        if agent.window.sessions().await.unwrap()[0].status.as_str() == "running" {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    env.stop();
    for _ in 0..500 {
        if agent.window.sessions().await.unwrap().is_empty() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("обычная сессия не завершилась");
}
