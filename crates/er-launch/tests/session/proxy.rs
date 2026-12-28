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
    req.proxy = Some(String::new());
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
    assert!(env.blockers(&req).await.contains(&"PROXY_CHANGED"));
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
