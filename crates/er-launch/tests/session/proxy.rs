use er_storage::{OwnProxy, build_own_proxy};

use super::*;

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
async fn own(env: &Env, title: &str, target: &str, content: &str) -> OwnProxy {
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
