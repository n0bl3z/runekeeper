use er_launch::{FolderState, LeftState};
use er_storage::{OwnProxy, build_own_proxy};

use super::{
    c04_review::{abandoned, replace_engine},
    *,
};

async fn fixture() -> (Env, LaunchRequest) {
    let env = Env::new().await;
    let item = records::new_mod();
    let version = records::version(item.id, "1");
    let dir = env.workspace.mod_version_dir(item.id, version.id);
    let recipe = json!({
        "requiresGameRoot":true,
        "files":{"dxgi.dll":Sha256::of(b"fixture"),"screen.ini":Sha256::of(b"setting")},
        "environment":{"WINEDLLOVERRIDES":"dxgi=n,b","DXVK_LOG_LEVEL":"warn"}
    })
    .to_string();
    let files = [
        ("dxgi.dll", "fixture", FileRole::Proxy),
        ("screen.ini", "setting", FileRole::Config),
        ("runekeeper-proxy.json", &recipe, FileRole::Config),
    ]
    .map(|(name, contents, role)| {
        let mut file = records::file(&format!("natives/{name}"));
        file.role = role;
        file.size = contents.len() as u64;
        file.content_hash = Sha256::of(contents.as_bytes());
        platform::write(dir.join(&file.managed_path), contents);
        file
    });
    env.db
        .add_mod_version(Some(&item), &version, &files)
        .await
        .unwrap();
    env.db
        .edit_profile(env.profile.id, |p| p.add_mod(item.id, version.id, true))
        .await
        .unwrap();
    let mut req = env.request(&env.profile);
    req.mod_proxies = true;
    let preview = env.launcher.preflight(&env.found, &req).await.unwrap();
    let plan = preview
        .plan
        .unwrap_or_else(|| panic!("{:?}", preview.checks));
    assert!(plan.env_overrides["WINEDLLOVERRIDES"].contains("dxgi=n,b"));
    assert_eq!(plan.env_overrides["DXVK_LOG_LEVEL"], "warn");
    let proxy = plan.proxy.unwrap();
    assert_eq!(proxy.files.len(), 2);
    req.proxy = Some(proxy.confirmation.to_string());
    (env, req)
}

#[tokio::test]
async fn proxy_requires_consent_and_cleans_after_exit() {
    let (env, req) = fixture().await;
    assert!(env.plan(&env.profile).await.proxy.is_none());
    let root = &env.game.game_root;
    let exe = fs::read(&env.game.exe_path).unwrap();
    let stale = LaunchRequest {
        proxy: Some("stale".into()),
        ..req.clone()
    };
    assert_eq!(
        env.launcher
            .start(&env.found, &stale, &mut |_| {})
            .await
            .unwrap_err()
            .code,
        "PROXY_CONFIRMATION"
    );
    assert!(!root.join("dxgi.dll").exists());
    let session = env
        .launcher
        .start(&env.found, &req, &mut |_| {})
        .await
        .unwrap();
    assert_eq!(fs::read(root.join("dxgi.dll")).unwrap(), b"fixture");
    assert_eq!(fs::read(root.join("screen.ini")).unwrap(), b"setting");
    assert!(env.check(&env.vanilla).await.plan.is_none());
    let (end, _) = env.play(session).await;
    assert_eq!(end.status, Status::Completed, "{end:?}");
    assert!(!root.join("dxgi.dll").exists() && !root.join("screen.ini").exists());
    assert_eq!(fs::read(&env.game.exe_path).unwrap(), exe);
    env.assert_clean().await;
}

#[tokio::test]
async fn proxy_leaves_modified_or_replaced_file_and_locks_vanilla() {
    for replace in [false, true] {
        let (env, req) = fixture().await;
        let dll = env.game.game_root.join("dxgi.dll");
        let session = env
            .launcher
            .start(&env.found, &req, &mut |_| {})
            .await
            .unwrap();
        if replace {
            fs::remove_file(&dll).unwrap();
        }
        let data = if replace { "fixture" } else { "external" };
        fs::write(&dll, data).unwrap();
        let (end, _) = env.play(session).await;
        assert_eq!(end.status, Status::RecoveryRequired);
        assert_eq!(end.error_code.as_deref(), Some("PROXY_CHANGED"));
        assert!(env.launcher.dismiss(end.id, &mut |_| {}).await.is_err());
        assert!(env.check(&env.vanilla).await.plan.is_none());
        assert!(matches!(env.recover().await, Recovered::Unresolved(..)));
        assert_eq!(fs::read_to_string(&dll).unwrap(), data);
        fs::rename(&dll, env.fx.root.join("kept")).unwrap();
        finished(env.recover().await);
        env.assert_clean().await;
    }
}

#[tokio::test]
async fn proxy_refuses_collisions_links_and_unknown_files() {
    let (env, req) = fixture().await;
    let root = &env.game.game_root;
    for name in ["screen.ini", "SCREEN.ini", "dxgi.dll", "DXGI.DLL"] {
        let file = root.join(name);
        fs::write(&file, b"occupied").unwrap();
        assert!(
            env.launcher
                .start(&env.found, &req, &mut |_| {})
                .await
                .is_err()
        );
        assert_eq!(fs::read(&file).unwrap(), b"occupied");
        fs::remove_file(file).unwrap();
    }
    let out = env.fx.root.join("outside");
    fs::write(&out, "foreign").unwrap();
    symlink(&out, root.join("screen.ini")).unwrap();
    assert!(env.blockers(&req).await.contains(&"PROXY_OCCUPIED"));
    assert_eq!(fs::read(out).unwrap(), b"foreign");
    assert!(!root.join("dxgi.dll").exists());
}

#[tokio::test]
async fn proxy_rechecks_after_preparing_and_refuses_symlink_during_recovery() {
    let (env, req) = fixture().await;
    let dll = env.game.game_root.join("dxgi.dll");
    let out = env.fx.root.join("outside");
    fs::write(&out, "external").unwrap();
    let err = env
        .launcher
        .start(&env.found, &req, &mut |r| {
            if r.status == Status::Starting {
                fs::remove_file(&dll).unwrap();
                symlink(&out, &dll).unwrap();
            }
        })
        .await
        .unwrap_err();
    assert_eq!(err.code, "PROXY_CHANGED");
    assert!(!env.ctl.join("argv").exists());
    assert_eq!(fs::read(&out).unwrap(), b"external");
    assert!(dll.is_symlink());
    assert!(env.check(&env.vanilla).await.plan.is_none());
    fs::remove_file(dll).unwrap();
    tokio::time::sleep(TIMING.start_timeout + Duration::from_secs(1)).await;
    finished(env.recover().await);
    env.assert_clean().await;
}

#[tokio::test]
async fn proxy_rollback_after_failure_before_spawn() {
    let (env, req) = fixture().await;
    let engine = env.workspace.tools_dir().join("me3/bin/me3");
    let err = env
        .launcher
        .start(&env.found, &req, &mut |r| {
            if r.status == Status::Starting {
                fs::remove_file(&engine).unwrap();
            }
        })
        .await
        .unwrap_err();
    assert_eq!(err.code, "LAUNCHER_SPAWN_FAILED");
    assert!(!env.game.game_root.join("dxgi.dll").exists());
    assert!(env.db.unfinished_sessions().await.unwrap().is_empty());
}

/// Своя DLL с папкой, как её собирает лаунчер.
pub(super) async fn own(env: &Env, title: &str, target: &str, content: &str) -> OwnProxy {
    let from = env.fx.root.join(title);
    platform::write(from.join("a.dll"), content);
    platform::write(from.join("fx/sub/a.fx"), content);
    let mut item = OwnProxy {
        id: Uuid::new_v4(),
        title: title.into(),
        target: target.into(),
        load_order: Some("n".into()),
        revision: Uuid::nil(),
        files: vec![],
        created_at: 0,
    };
    let sources = [
        (from.join("a.dll"), target.to_owned()),
        (from.join("fx/sub/a.fx"), format!("{title}/sub/a.fx")),
    ];
    build_own_proxy(&env.workspace, &mut item, &sources).unwrap();
    env.db.save_own_proxy(&item, None).await.unwrap();
    item
}

async fn confirmed(env: &Env) -> LaunchRequest {
    let mut req = env.request(&env.profile);
    let plan = env.plan(&env.profile).await;
    req.proxy = Some(plan.proxy.unwrap().confirmation.to_string());
    req
}

#[tokio::test]
async fn own_proxy_is_off_by_default_and_uses_the_same_journal() {
    let env = Env::new().await;
    let item = own(&env, "fx", "Любая.dll", "x").await;
    assert!(env.plan(&env.profile).await.proxy.is_none());
    let on = |profile: Uuid| env.db.set_profile_proxy(profile, item.id, true, false);
    assert_eq!(on(env.vanilla.id).await.unwrap_err().code, "PROXY_PROFILE");
    on(env.profile.id).await.unwrap();

    let plan = env.plan(&env.profile).await;
    assert_eq!(plan.env_overrides["WINEDLLOVERRIDES"], "любая=n");
    assert_eq!(plan.proxy.unwrap().files.len(), 2);
    let bare = env.request(&env.profile);
    let refused = env.launcher.start(&env.found, &bare, &mut |_| {}).await;
    assert_eq!(refused.unwrap_err().code, "PROXY_CONFIRMATION");

    let root = env.game.game_root.clone();
    for leaves_file in [false, true] {
        let req = confirmed(&env).await;
        let _ = fs::remove_file(env.ctl.join("stop"));
        let session = env.launcher.start(&env.found, &req, &mut |_| {}).await;
        let session = session.unwrap();
        assert_eq!(fs::read(root.join("Любая.dll")).unwrap(), b"x");
        assert_eq!(fs::read(root.join("fx/sub/a.fx")).unwrap(), b"x");
        let shown = env.launcher.pending_proxy(session.record().id).await;
        assert_eq!(shown.unwrap(), ["fx/", "Любая.dll"]);
        if leaves_file {
            fs::write(root.join("fx/cache"), "made by the game").unwrap();
        }
        let (end, _) = env.play(session).await;
        assert_eq!(end.status, Status::Completed, "{end:?}");
        assert!(!root.join("Любая.dll").exists() && !root.join("fx/sub").exists());
        // Файл, который появился во время игры, не наш: он и его папка остаются.
        assert_eq!(root.join("fx/cache").exists(), leaves_file);
        assert_eq!(root.join("fx").exists(), leaves_file);
    }
}

#[tokio::test]
async fn own_proxy_stops_on_foreign_file_changed_storage_and_same_name() {
    let env = Env::new().await;
    let one = own(&env, "fx", "dxgi.dll", "1").await;
    let two = own(&env, "gx", "DXGI.dll", "2").await;
    let set = |item: &OwnProxy, replace| {
        let id = item.id;
        env.db.set_profile_proxy(env.profile.id, id, true, replace)
    };
    set(&one, false).await.unwrap();
    assert_eq!(set(&two, false).await.unwrap_err().code, "PROXY_SAME_NAME");
    set(&two, true).await.unwrap();
    let active = env.db.profile_proxies(env.profile.id).await.unwrap();
    assert_eq!(active.iter().map(|p| p.id).collect::<Vec<_>>(), [two.id]);

    let req = env.request(&env.profile);
    let stored = two.files_dir(&env.workspace).join("DXGI.dll");
    fs::write(&stored, "other").unwrap();
    assert_eq!(env.blockers(&req).await, ["PROXY_STORAGE_CHANGED"]);
    fs::write(&stored, "2").unwrap();

    // Согласие на чужую DLL не разрешает её заменить. Папка с другим регистром — то же место.
    let root = &env.game.game_root;
    for (path, dir) in [
        ("dxgi.dll", false),
        ("GX", true),
        ("gx/SUB", true),
        ("gx", false),
    ] {
        let path = root.join(path);
        if dir {
            fs::create_dir_all(&path).unwrap();
        } else {
            fs::write(&path, "foreign").unwrap();
        }
        assert_eq!(env.blockers(&req).await, ["PROXY_OCCUPIED"], "{path:?}");
        if dir {
            let top = path.strip_prefix(root).unwrap().iter().next().unwrap();
            fs::remove_dir_all(root.join(top)).unwrap();
        } else {
            assert_eq!(fs::read(&path).unwrap(), b"foreign");
            fs::remove_file(path).unwrap();
        }
    }
    let outside = env.fx.root.join("outside");
    fs::create_dir(&outside).unwrap();
    symlink(&outside, root.join("gx")).unwrap();
    assert_eq!(env.blockers(&req).await, ["PROXY_OCCUPIED"]);
    assert_eq!(fs::read_dir(outside).unwrap().count(), 0);
}

#[tokio::test]
async fn foreign_dll_needs_consent_again_after_change_and_closes_vanilla() {
    let env = Env::new().await;
    let dll = env.game.game_root.join("dxgi.dll");
    fs::write(&dll, "foreign").unwrap();
    assert_eq!(
        env.blockers(&env.request(&env.vanilla)).await,
        ["GAME_DIR_MODIFIED"]
    );

    let code = async |req: &LaunchRequest| {
        let started = env.launcher.start(&env.found, req, &mut |_| {}).await;
        started.map(|_| ()).unwrap_err().code
    };
    let mut req = env.request(&env.profile);
    assert_eq!(code(&req).await, "FOREIGN_DLL_CONFIRMATION");
    let plan = env.plan(&env.profile).await;
    // Лаунчер ничего для чужих файлов не настраивает.
    assert!(plan.proxy.is_none() && !plan.env_overrides.contains_key("WINEDLLOVERRIDES"));
    let foreign = plan.foreign_dlls.unwrap();
    assert!(!foreign.remembered);
    assert_eq!(foreign.files[0].0, "dxgi.dll");

    // Файл подменили между показом и запуском.
    req.foreign_dlls = Some(foreign.confirmation.to_string());
    req.remember_foreign_dlls = true;
    fs::write(&dll, "other").unwrap();
    assert_eq!(code(&req).await, "FOREIGN_DLL_CONFIRMATION");
    fs::write(&dll, "foreign").unwrap();

    let play = async |req: &LaunchRequest| {
        let _ = fs::remove_file(env.ctl.join("stop"));
        let session = env.launcher.start(&env.found, req, &mut |_| {}).await;
        let (end, _) = env.play(session.unwrap()).await;
        assert_eq!(end.status, Status::Completed, "{end:?}");
        assert_eq!(fs::read(&dll).unwrap(), b"foreign");
    };
    play(&req).await;
    // Ответ запомнен, второй раз не спрашиваем.
    let plain = env.request(&env.profile);
    assert!(
        env.plan(&env.profile)
            .await
            .foreign_dlls
            .unwrap()
            .remembered
    );
    play(&plain).await;

    // Новое содержимое и новый файл требуют нового ответа.
    fs::write(&dll, "updated").unwrap();
    assert_eq!(code(&plain).await, "FOREIGN_DLL_CONFIRMATION");
    fs::write(&dll, "foreign").unwrap();
    let more = env.game.game_root.join("winmm.dll");
    fs::write(&more, "more").unwrap();
    assert_eq!(code(&plain).await, "FOREIGN_DLL_CONFIRMATION");
    fs::remove_file(more).unwrap();

    // Без «Запомнить» прежний ответ забывается.
    req.remember_foreign_dlls = false;
    play(&req).await;
    assert_eq!(code(&plain).await, "FOREIGN_DLL_CONFIRMATION");
    assert!(env.check(&env.vanilla).await.plan.is_none());
}

/// Подтверждённый запрос с proxy из рецепта мода.
async fn agreed(env: &Env) -> LaunchRequest {
    let mut req = env.request(&env.profile);
    req.mod_proxies = true;
    let found = env.launcher.preflight(&env.found, &req).await.unwrap();
    let plan = found.plan.unwrap_or_else(|| panic!("{:?}", found.checks));
    req.proxy = Some(plan.proxy.unwrap().confirmation.to_string());
    req
}

/// Запуск, действие во время игры и выход.
async fn during(env: &Env, req: &LaunchRequest, act: impl FnOnce()) -> SessionRecord {
    let _ = fs::remove_file(env.ctl.join("stop"));
    let session = env.launcher.start(&env.found, req, &mut |_| {}).await;
    act();
    env.play(session.unwrap()).await.0
}

#[tokio::test]
async fn settings_changed_by_plugin_are_kept_for_the_profile() {
    let (env, req) = fixture().await;
    let root = env.game.game_root.clone();
    let ini = root.join("screen.ini");
    // Плагин сохраняет через новый файл и rename: метки сессии на нём нет.
    let act = || {
        let fresh = root.join("screen.tmp");
        fs::write(&fresh, "tuned").unwrap();
        fs::rename(fresh, &ini).unwrap();
    };
    let end = during(&env, &req, act).await;
    assert_eq!(end.status, Status::Completed, "{end:?}");
    assert!(!ini.exists() && !root.join("dxgi.dll").exists());

    // Второе изменение поверх первого, затем возврат к файлу мода.
    for (now, next) in [("tuned", "tuned twice"), ("tuned twice", "tuned twice")] {
        let req = agreed(&env).await;
        let act = || {
            assert_eq!(fs::read_to_string(&ini).unwrap(), now);
            fs::write(&ini, next).unwrap();
        };
        assert_eq!(during(&env, &req, act).await.status, Status::Completed);
        assert!(!ini.exists());
    }
    let copy = env.db.clone_profile(env.profile.id, "Копия").await.unwrap();
    assert!(env.db.proxy_settings(copy.id).await.unwrap().is_empty());
    env.db.reset_proxy_settings(env.profile.id).await.unwrap();
    let req = agreed(&env).await;
    let act = || assert_eq!(fs::read(&ini).unwrap(), b"setting");
    assert_eq!(during(&env, &req, act).await.status, Status::Completed);
}

#[tokio::test]
async fn own_proxy_settings_yield_to_a_new_file_from_the_person() {
    let env = Env::new().await;
    let mut item = own(&env, "fx", "dxgi.dll", "x").await;
    let on = env
        .db
        .set_profile_proxy(env.profile.id, item.id, true, false);
    on.await.unwrap();
    let effect = env.game.game_root.join("fx/sub/a.fx");
    let req = confirmed(&env).await;
    let end = during(&env, &req, || fs::write(&effect, "tuned").unwrap()).await;
    assert_eq!(end.status, Status::Completed, "{end:?}");
    assert!(!env.game.game_root.join("fx").exists());
    let hash = async |name: &str| {
        let plan = env.plan(&env.profile).await.proxy.unwrap();
        plan.files.iter().find(|f| f.name == name).unwrap().sha256
    };
    assert_eq!(hash("fx/sub/a.fx").await, Sha256::of(b"tuned"));
    assert_eq!(hash("dxgi.dll").await, Sha256::of(b"x"));

    // Человек принял новый файл: он важнее настроек к прежнему.
    let old = item.revision;
    let source = env.fx.root.join("new.fx");
    fs::write(&source, "new").unwrap();
    let dll = item.files_dir(&env.workspace).join("dxgi.dll");
    let sources = [
        (dll, "dxgi.dll".to_owned()),
        (source, "fx/sub/a.fx".to_owned()),
    ];
    build_own_proxy(&env.workspace, &mut item, &sources).unwrap();
    env.db.save_own_proxy(&item, Some(old)).await.unwrap();
    assert_eq!(hash("fx/sub/a.fx").await, Sha256::of(b"new"));
    env.db.delete_own_proxy(item.id).await.unwrap();
    let left = env.db.proxy_settings(env.profile.id).await.unwrap();
    assert!(left.is_empty());
}

/// Программа под именем настроек и ссылка наружу — не настройки: решает человек.
#[tokio::test]
async fn program_or_link_in_place_of_settings_is_left_to_the_person() {
    for link in [None, Some("outside"), Some("inside")] {
        let (env, req) = fixture().await;
        let ini = env.game.game_root.join("screen.ini");
        let outside = env.fx.root.join("outside");
        fs::write(&outside, "private").unwrap();
        let act = || {
            fs::remove_file(&ini).unwrap();
            if let Some(place) = link {
                // Ссылка внутри папки игры вела бы к чужому файлу игры.
                let inside = &env.game.game_root.join("game.dat");
                fs::write(inside, "game").unwrap();
                let to = if place == "inside" { inside } else { &outside };
                symlink(to.strip_prefix(&env.game.game_root).unwrap_or(to), &ini).unwrap();
            } else {
                fs::write(&ini, "MZ program").unwrap();
            }
        };
        let end = during(&env, &req, act).await;
        assert_eq!(end.error_code.as_deref(), Some("PROXY_CHANGED"));
        assert!(ini.symlink_metadata().is_ok());
        assert_eq!(fs::read(&outside).unwrap(), b"private");
        let saved = env.db.proxy_settings(env.profile.id).await.unwrap();
        assert!(saved.is_empty());
        // Остальное убрано.
        assert!(!env.game.game_root.join("dxgi.dll").exists());
    }
}

#[tokio::test]
async fn person_can_leave_files_only_as_shown() {
    let (env, req) = fixture().await;
    let dll = env.game.game_root.join("dxgi.dll");
    let end = during(&env, &req, || fs::write(&dll, "external").unwrap()).await;
    assert_eq!(end.status, Status::RecoveryRequired);
    let report = async || env.launcher.proxy_report(end.id).await.unwrap().unwrap();
    let shown = report().await;
    assert_eq!(shown.state, FolderState::Found);
    assert_eq!(shown.folder, env.game.game_root);
    let files: Vec<_> = shown.files.iter().map(|f| (&*f.path, f.state)).collect();
    assert_eq!(files, [("dxgi.dll", LeftState::Changed)]);

    // С тех пор файл убрали: прежний список уже неверен.
    let away = env.fx.root.join("away");
    fs::rename(&dll, &away).unwrap();
    let leave = async |digest: String| {
        let done = env.launcher.leave_files(end.id, &digest, &mut |_| {}).await;
        done.map(|r| (r.status, r.error_code)).map_err(|e| e.code)
    };
    assert_eq!(leave(shown.digest).await.unwrap_err(), "PLAN_EXPIRED");
    fs::rename(&away, &dll).unwrap();
    let done = leave(report().await.digest).await.unwrap();
    assert_eq!(done, (Status::Failed, Some("FILES_LEFT".into())));
    assert_eq!(fs::read(&dll).unwrap(), b"external");
    let after = env.launcher.proxy_report(end.id).await.unwrap();
    assert!(after.is_none());
    // Файл остался, поэтому Vanilla закрыта обычной проверкой папки.
    assert_eq!(
        env.blockers(&env.request(&env.vanilla)).await,
        ["GAME_DIR_MODIFIED"]
    );
}

/// На месте игры другая папка: наши файлы где-то ещё, молча закрывать сессию нельзя.
#[tokio::test]
async fn replaced_folder_and_damaged_journal_have_a_way_out() {
    for damaged in [false, true] {
        let (env, req) = fixture().await;
        let root = env.game.game_root.clone();
        let away = env.fx.root.join("away");
        let id = abandoned(&env, &req).await.id;
        fs::rename(&root, &away).unwrap();
        fs::create_dir(&root).unwrap();
        fs::copy(away.join("eldenring.exe"), &env.game.exe_path).unwrap();
        if damaged {
            env.db.record_proxy(id, "{}").await.unwrap();
        }
        let (code, state, files) = if damaged {
            ("PROXY_JOURNAL", FolderState::JournalDamaged, 0)
        } else {
            ("PROXY_FOLDER_CHANGED", FolderState::Other, 2)
        };
        assert!(matches!(env.recover().await, Recovered::Unresolved(..)));
        let record = env.db.session(id).await.unwrap();
        assert_eq!(record.error_code.as_deref(), Some(code));
        let refused = env.launcher.dismiss(id, &mut |_| {}).await;
        assert_eq!(refused.unwrap_err().code, code);
        let report = env.launcher.proxy_report(id).await.unwrap().unwrap();
        assert_eq!((report.state, report.files.len()), (state, files));
        let done = env
            .launcher
            .leave_files(id, &report.digest, &mut |_| {})
            .await;
        assert_eq!(done.unwrap().status, Status::Failed);
        assert!(away.join("dxgi.dll").exists());
        assert!(env.db.unfinished_sessions().await.unwrap().is_empty());
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Change {
    OtherCase,
    Source,
    Folder,
}

/// Всё, что может измениться между показанным планом и стартом ME3.
#[tokio::test]
async fn changes_after_the_plan_stop_the_launch() {
    for (change, code) in [
        (Change::OtherCase, "PROXY_OCCUPIED"),
        (Change::Source, "PROXY_RECIPE"),
        (Change::Folder, "PROXY_FOLDER_CHANGED"),
    ] {
        let (env, req) = fixture().await;
        let root = env.game.game_root.clone();
        let away = env.fx.root.join("away");
        let found = env.launcher.preflight(&env.found, &req).await.unwrap();
        let files = found.plan.unwrap().proxy.unwrap().files;
        let source = files.iter().find(|f| f.name == "dxgi.dll").unwrap();
        let source = source.source.clone();
        let when = if change == Change::Folder {
            Status::Starting
        } else {
            Status::Preparing
        };
        let mut done = false;
        let err = env
            .launcher
            .start(&env.found, &req, &mut |r| {
                if done || r.status != when {
                    return;
                }
                done = true;
                match change {
                    Change::OtherCase => fs::write(root.join("DXGI.DLL"), "foreign").unwrap(),
                    // Размер прежний: подмену видно только по хешу.
                    Change::Source => fs::write(&source, "fixturE").unwrap(),
                    Change::Folder => {
                        fs::rename(&root, &away).unwrap();
                        let copy = Command::new("cp").arg("-a").args([&away, &root]).status();
                        assert!(copy.unwrap().success());
                    }
                }
            })
            .await
            .unwrap_err();
        assert_eq!(err.code, code, "{change:?}");
        assert!(!env.ctl.join("argv").exists(), "{change:?}");
        if change != Change::Folder {
            assert!(!root.join("dxgi.dll").exists() && !root.join("screen.ini").exists());
            assert!(env.db.unfinished_sessions().await.unwrap().is_empty());
        }
    }
}

#[tokio::test]
async fn recipe_is_checked_against_the_installed_version() {
    let (env, mut req) = fixture().await;
    let preview = env.launcher.preflight(&env.found, &req).await.unwrap();
    let files = preview.plan.unwrap().proxy.unwrap().files;
    let names: Vec<_> = files.iter().map(|f| f.name.as_str()).collect();
    assert_eq!(names, ["screen.ini", "dxgi.dll"], "настройки раньше DLL");

    // Рецепт на диске подменили.
    let recipe = files[0].source.with_file_name("runekeeper-proxy.json");
    let text = fs::read_to_string(&recipe).unwrap();
    fs::write(&recipe, text.replace("warn", "info")).unwrap();
    assert!(env.blockers(&req).await.contains(&"PROXY_RECIPE"));
    fs::write(&recipe, text).unwrap();
    let again = env.launcher.preflight(&env.found, &req).await.unwrap();
    assert!(again.plan.is_some());

    // Диагностическая копия профиля согласие не наследует.
    let run = env.db.start_safe_mode(env.profile.id).await.unwrap();
    req.profile_id = run.copy_profile_id;
    assert!(env.blockers(&req).await.contains(&"PROXY_RECIPE"));
}

/// DLL, которой нет в рецепте, и файл больше свободного места.
#[tokio::test]
async fn unnamed_dll_and_missing_space_stop_the_plan() {
    for (size, unnamed, code) in [(7, true, "PROXY_RECIPE"), (1 << 60, false, "DISK_FULL")] {
        let env = Env::new().await;
        let item = records::new_mod();
        let version = records::version(item.id, "1");
        let dir = env.workspace.mod_version_dir(item.id, version.id);
        let hash = Sha256::of(b"fixture");
        let recipe = json!({"requiresGameRoot": true, "files": {"dxgi.dll": hash}}).to_string();
        let mut list = vec![("dxgi.dll", "fixture"), ("runekeeper-proxy.json", &*recipe)];
        if unnamed {
            list.push(("d3d11.dll", "fixture"));
        }
        let mut files = Vec::new();
        for (name, text) in list {
            let mut file = records::file(&format!("natives/{name}"));
            file.content_hash = Sha256::of(text.as_bytes());
            (file.role, file.size) = if name.ends_with(".dll") {
                (FileRole::Proxy, size)
            } else {
                (FileRole::Config, text.len() as u64)
            };
            platform::write(dir.join(&file.managed_path), text);
            files.push(file);
        }
        let added = env.db.add_mod_version(Some(&item), &version, &files);
        added.await.unwrap();
        let edit = |p: &mut Profile| p.add_mod(item.id, version.id, true);
        env.db.edit_profile(env.profile.id, edit).await.unwrap();
        let mut req = env.request(&env.profile);
        let before = env.launcher.preflight(&env.found, &req).await.unwrap();
        assert!(before.checks.iter().all(|c| c.issue.error.code != code));
        req.mod_proxies = true;
        assert!(env.blockers(&req).await.contains(&code), "{code}");
    }
}

/// Сбой до старта ME3 разбирается сразу, без ожидания игры, которой не было.
#[tokio::test]
async fn failure_before_start_is_recovered_at_once() {
    let (env, req) = fixture().await;
    let mut record = abandoned(&env, &req).await;
    (record.launched_at, record.launcher, record.game) = (None, None, None);
    record.started_at = now();
    record.status = Status::RecoveryRequired;
    env.db.update_session(&record).await.unwrap();
    let Recovered::Finished(end) = env.recover().await else {
        panic!()
    };
    assert_eq!(end.error_code.as_deref(), Some("INTERRUPTED"));
    assert!(!env.game.game_root.join("dxgi.dll").exists());
}

/// Переменная человека доходит до ME3 вместе с правилом рецепта: проверка в отдельном процессе.
#[test]
fn user_environment_reaches_the_child() {
    let done = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "c04_review::ok_child_environment"])
        .env("WINEDLLOVERRIDES", "foo=b;bar=n")
        .output()
        .unwrap();
    assert!(
        done.status.success(),
        "{}",
        String::from_utf8_lossy(&done.stdout)
    );
}

/// ME3 завис после игры: файлы не убираются из-под него, причина названа верно.
#[tokio::test]
async fn hung_launcher_after_the_game_keeps_the_files() {
    let (env, req) = fixture().await;
    let hang = r#"wait $!; while [ ! -e "$ctl/quit" ]; do sleep 0.02; done"#;
    replace_engine(&env, &FAKE.replace("wait $!", hang));
    let dll = env.game.game_root.join("dxgi.dll");
    let end = during(&env, &req, || {}).await;
    assert_eq!(end.status, Status::RecoveryRequired);
    assert_eq!(end.error_code.as_deref(), Some("LAUNCHER_STILL_RUNNING"));
    assert!(dll.exists());
    let report = env.launcher.proxy_report(end.id).await.unwrap().unwrap();
    let leave = env
        .launcher
        .leave_files(end.id, &report.digest, &mut |_| {})
        .await;
    let refused = leave.unwrap_err();
    env.set("quit", "");
    assert_eq!(refused.code, "GAME_RUNNING");
    let deadline = Instant::now() + Duration::from_secs(5);
    while !matches!(env.recover().await, Recovered::Finished(_)) {
        assert!(Instant::now() < deadline);
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(!dll.exists());
}

/// Мод с рецептом: все файлы перечислены в `runekeeper-proxy.json`.
async fn recipe_mod(env: &Env, contents: &str, names: &[String]) {
    let item = records::new_mod();
    let version = records::version(item.id, "1");
    let dir = env.workspace.mod_version_dir(item.id, version.id);
    let hash = Sha256::of(contents.as_bytes());
    let listed: std::collections::BTreeMap<_, _> = names.iter().map(|n| (n, hash)).collect();
    let recipe = json!({"requiresGameRoot":true, "files":listed}).to_string();
    let entries = names.iter().map(|n| {
        let role = if n.ends_with(".dll") {
            FileRole::Proxy
        } else {
            FileRole::Unknown
        };
        (n.as_str(), contents, role)
    });
    let files: Vec<_> = entries
        .chain([("runekeeper-proxy.json", recipe.as_str(), FileRole::Config)])
        .map(|(name, contents, role)| {
            let mut file = records::file(&format!("natives/{name}"));
            file.role = role;
            file.size = contents.len() as u64;
            file.content_hash = Sha256::of(contents.as_bytes());
            platform::write(dir.join(&file.managed_path), contents);
            file
        })
        .collect();
    env.db
        .add_mod_version(Some(&item), &version, &files)
        .await
        .unwrap();
    env.db
        .edit_profile(env.profile.id, |p| p.add_mod(item.id, version.id, true))
        .await
        .unwrap();
}

#[tokio::test]
async fn recipe_takes_any_names_and_more_than_32_files() {
    let env = Env::new().await;
    let mut names: Vec<_> = (0..33).map(|n| format!("effect{n}.fx")).collect();
    names.push("MyOverlay.dll".into());
    recipe_mod(&env, "x", &names).await;
    let mut req = env.request(&env.profile);
    req.mod_proxies = true;
    let preview = env.launcher.preflight(&env.found, &req).await.unwrap();
    let proxy = preview.plan.expect("план").proxy.unwrap();
    assert_eq!(proxy.files.len(), 34);
    req.proxy = Some(proxy.confirmation.to_string());
    let session = env.launcher.start(&env.found, &req, &mut |_| {}).await;
    let session = session.unwrap();
    let root = &env.game.game_root;
    assert!(root.join("MyOverlay.dll").exists() && root.join("effect32.fx").exists());
    let (end, _) = env.play(session).await;
    assert_eq!(end.status, Status::Completed, "{end:?}");
    assert!(!root.join("MyOverlay.dll").exists() && !root.join("effect32.fx").exists());
    env.assert_clean().await;
}

#[tokio::test]
async fn recipe_cannot_replace_the_game_exe() {
    let env = Env::new().await;
    recipe_mod(&env, "x", &["a.dll".into(), "EldenRing.exe".into()]).await;
    let exe = fs::read(&env.game.exe_path).unwrap();
    let mut req = env.request(&env.profile);
    req.mod_proxies = true;
    assert!(env.blockers(&req).await.contains(&"PROXY_OCCUPIED"));
    assert_eq!(fs::read(&env.game.exe_path).unwrap(), exe);
}

#[tokio::test]
async fn proxy_collision_blocks_only_deployment() {
    let env = Env::new().await;
    recipe_mod(&env, "one", &["dxgi.dll".into()]).await;
    recipe_mod(&env, "two", &["dxgi.dll".into()]).await;
    let mut req = env.request(&env.profile);
    let off = env.launcher.preflight(&env.found, &req).await.unwrap();
    assert!(off.plan.is_some(), "{:?}", off.checks);
    let codes: Vec<_> = off.checks.iter().map(|c| c.issue.error.code).collect();
    assert!(codes.contains(&"PROXY_COLLISION"), "{codes:?}");
    req.mod_proxies = true;
    assert!(env.blockers(&req).await.contains(&"PROXY_SAME_NAME"));
}

/// Перенос без ссылки: первое восстановление называет новое место, второе убирает файлы.
#[tokio::test]
async fn moved_library_is_cleaned_on_the_second_recovery() {
    let (env, req) = fixture().await;
    let id = super::c04_review::abandoned(&env, &req).await.id;
    let old = env.game.game_root.parent().unwrap().to_path_buf();
    let new = env.fx.root.join("ELDEN RING");
    fs::rename(&old, &new).unwrap();
    let root = new.join("Game");
    er_platform::add_manual(&env.db, &root).await.unwrap();
    assert!(matches!(env.recover().await, Recovered::Unresolved(..)));
    assert!(root.join("dxgi.dll").exists());
    finished(env.recover().await);
    assert!(!root.join("dxgi.dll").exists() && !root.join("screen.ini").exists());
    assert!(env.db.session(id).await.unwrap().status.is_finished());
}
