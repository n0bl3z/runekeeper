//! Независимая проверка C04 (docs/testing/C04-REVIEW.md).
//! На ffd2ae9 тесты r1–r8 падали: это найденные ошибки. Двум с #[ignore] нужен `unshare -Urm`.
use super::*;

const DLL: &str = "dxgi.dll";

/// Мод с proxy, рецепт из переданных файлов и подтверждённый запрос.
async fn fixture(files: &[(&str, &str)], keep: &[&str]) -> (Env, LaunchRequest) {
    let env = Env::new().await;
    for name in keep {
        let text = files.iter().find(|f| f.0 == *name).unwrap().1;
        fs::write(env.game.game_root.join(name), text).unwrap();
    }
    let hashes: std::collections::BTreeMap<_, _> = files
        .iter()
        .map(|(name, text)| (*name, Sha256::of(text.as_bytes())))
        .collect();
    let recipe = json!({"requiresGameRoot": true, "files": hashes, "keepExisting": keep});
    add(&env, files, &recipe.to_string()).await;
    let mut req = env.request(&env.profile);
    req.mod_proxies = true;
    let preview = env.launcher.preflight(&env.found, &req).await.unwrap();
    let plan = preview
        .plan
        .unwrap_or_else(|| panic!("{:?}", preview.checks));
    req.proxy = Some(plan.proxy.unwrap().confirmation.to_string());
    (env, req)
}

async fn add(env: &Env, files: &[(&str, &str)], recipe: &str) {
    let item = records::new_mod();
    let version = records::version(item.id, "1");
    let dir = env.workspace.mod_version_dir(item.id, version.id);
    let list: Vec<_> = files
        .iter()
        .copied()
        .chain([("runekeeper-proxy.json", recipe)])
        .map(|(name, text)| {
            let mut file = records::file(&format!("natives/{name}"));
            file.role = if name.ends_with(".dll") {
                FileRole::Proxy
            } else {
                FileRole::Config
            };
            file.size = text.len() as u64;
            file.content_hash = Sha256::of(text.as_bytes());
            platform::write(dir.join(&file.managed_path), text);
            file
        })
        .collect();
    env.db
        .add_mod_version(Some(&item), &version, &list)
        .await
        .unwrap();
    env.db
        .edit_profile(env.profile.id, |p| p.add_mod(item.id, version.id, true))
        .await
        .unwrap();
}

async fn pair() -> (Env, LaunchRequest) {
    fixture(&[(DLL, "fixture"), ("screen.ini", "setting")], &[]).await
}

/// Игра запущена и замечена, затем лаунчер «упал», а игра закрылась. Файлы ещё в Game.
pub(super) async fn abandoned(env: &Env, req: &LaunchRequest) -> SessionRecord {
    let session = env
        .launcher
        .start(&env.found, req, &mut |_| {})
        .await
        .unwrap();
    let id = session.record().id;
    let task = tokio::spawn(async move { session.wait(&mut |_| {}).await });
    let deadline = Instant::now() + Duration::from_secs(10);
    while env.db.session(id).await.unwrap().status != Status::Running {
        assert!(Instant::now() < deadline);
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    task.abort();
    let _ = task.await;
    env.stop();
    env.wait_for(GameProcessState::NotRunning);
    let record = env.db.session(id).await.unwrap();
    assert!(env.game.game_root.join(DLL).exists());
    record
}

/// Всё, что человек может нажать: восстановление и закрытие сессии.
async fn stuck(env: &Env, id: Uuid) -> String {
    // Уже закрыта прошлым вызовом: повторять нечего.
    if env.db.session(id).await.unwrap().status.is_finished() {
        return String::new();
    }
    let retry = match env.recover().await {
        Recovered::Finished(_) => return String::new(),
        other => format!("{other:?}"),
    };
    match env.launcher.dismiss(id, &mut |_| {}).await {
        Ok(_) => String::new(),
        Err(e) => format!("dismiss: {e:?}; recover: {retry}"),
    }
}

fn wipe(root: &Path) {
    for name in [DLL, "screen.ini"] {
        fs::remove_file(root.join(name)).unwrap();
    }
}

// R1. st_dev не постоянен: на btrfs, overlayfs, LVM и внешних дисках меняется между загрузками.
#[tokio::test]
async fn r1_device_number_after_reboot() {
    let (env, req) = pair().await;
    let id = abandoned(&env, &req).await.id;
    let text = env.db.proxy_journal(id).await.unwrap().unwrap();
    let mut journal: serde_json::Value = serde_json::from_str(&text).unwrap();
    journal["identity"][0] = json!(journal["identity"][0].as_u64().unwrap() + 1);
    env.db.record_proxy(id, &journal.to_string()).await.unwrap();
    let first = stuck(&env, id).await;
    let left = env.game.game_root.join(DLL).exists();
    if left {
        wipe(&env.game.game_root);
    }
    let second = stuck(&env, id).await;
    assert!(
        first.is_empty(),
        "файлы остались: {left}\n{first}\nпосле ручной уборки: {second}"
    );
}

// R1 без правки журнала: настоящее отключение и подключение раздела.
// unshare -Urm <тестовый бинарник> c04_review::r1_remount --ignored --exact …
#[tokio::test]
#[ignore = "C04-REVIEW R1, нужен unshare -Urm"]
async fn r1_remount() {
    let (env, _) = pair().await;
    let root = env.game.game_root.clone();
    let (upper, work) = (env.fx.root.join("upper"), env.fx.root.join("work"));
    for dir in [&upper, &work, &env.fx.root.join("hold")] {
        fs::create_dir_all(dir).unwrap();
    }
    let sh = |args: &[&str]| {
        assert!(
            Command::new(args[0])
                .args(&args[1..])
                .status()
                .unwrap()
                .success()
        )
    };
    let lower = env.fx.root.join("lower");
    sh(&["cp", "-a", root.to_str().unwrap(), lower.to_str().unwrap()]);
    let options = format!(
        "userxattr,lowerdir={},upperdir={},workdir={}",
        lower.display(),
        upper.display(),
        work.display()
    );
    let mount = || {
        sh(&[
            "mount",
            "-t",
            "overlay",
            "overlay",
            "-o",
            &options,
            root.to_str().unwrap(),
        ]);
        std::os::unix::fs::MetadataExt::dev(&fs::metadata(&root).unwrap())
    };
    let before = mount();
    let mut req = env.request(&env.profile);
    req.mod_proxies = true;
    let plan = env.launcher.preflight(&env.found, &req).await.unwrap();
    let plan = plan.plan.unwrap_or_else(|| panic!("{:?}", plan.checks));
    req.proxy = Some(plan.proxy.unwrap().confirmation.to_string());
    let id = abandoned(&env, &req).await.id;
    sh(&["umount", root.to_str().unwrap()]);
    // Диск отключён: ничего не меняется, Vanilla закрыта.
    assert!(!stuck(&env, id).await.is_empty());
    assert!(env.check(&env.vanilla).await.plan.is_none());
    let hold = env.fx.root.join("hold");
    sh(&["mount", "-t", "tmpfs", "tmpfs", hold.to_str().unwrap()]);
    let after = mount();
    assert!(root.join(DLL).exists());
    let result = stuck(&env, id).await;
    assert!(result.is_empty(), "st_dev {before} -> {after}\n{result}");
}

// R2. Игру удалили: возвращать нечего, но сессия не закрывается никогда.
#[tokio::test]
async fn r2_game_removed() {
    let (env, req) = pair().await;
    let id = abandoned(&env, &req).await.id;
    fs::remove_dir_all(&env.game.game_root).unwrap();
    let result = stuck(&env, id).await;
    assert!(result.is_empty(), "{result}");
}

// R2. Steam удалил свои файлы, а чужие ему DLL оставил.
#[tokio::test]
async fn r2_exe_removed_but_our_files_left() {
    let (env, req) = pair().await;
    let id = abandoned(&env, &req).await.id;
    fs::remove_file(&env.game.exe_path).unwrap();
    let first = stuck(&env, id).await;
    if env.game.game_root.join(DLL).exists() {
        wipe(&env.game.game_root);
    }
    let second = stuck(&env, id).await;
    assert!(first.is_empty(), "{first}\nпосле ручной уборки: {second}");
}

// R3. Библиотеку перенесли в соседнюю папку и оставили ссылку. Поиск это поддерживает.
#[tokio::test]
async fn r3_library_moved_with_link() {
    let (env, req) = pair().await;
    let id = abandoned(&env, &req).await.id;
    let old = env.game.game_root.parent().unwrap().to_path_buf();
    let new = env.fx.root.join("ELDEN RING");
    fs::rename(&old, &new).unwrap();
    symlink(&new, &old).unwrap();
    refresh(&env.db, env.fx.sources()).await.unwrap();
    let game = env.db.installations().await.unwrap().remove(0);
    assert_eq!((game.id, &game.game_root), (env.game.id, &new.join("Game")));
    let first = stuck(&env, id).await;
    if new.join("Game").join(DLL).exists() {
        wipe(&new.join("Game"));
    }
    let second = stuck(&env, id).await;
    assert!(first.is_empty(), "{first}\nпосле ручной уборки: {second}");
}

pub(super) fn replace_engine(env: &Env, text: &str) {
    let engine = env.workspace.tools_dir().join("me3/bin/me3");
    let script = env.fx.root.join("script");
    fs::write(&script, text).unwrap();
    fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
    fs::remove_file(&engine).unwrap();
    // cp в отдельном процессе: иначе параллельный fork дал бы ETXTBSY.
    let done = Command::new("cp").args([&script, &engine]).status();
    assert!(done.unwrap().success());
}

// R4. Игра закрыта, а me3 или Proton ещё дорабатывает дольше settle.
async fn lingering(proxy: bool) -> SessionRecord {
    let (env, req) = pair().await;
    replace_engine(&env, &FAKE.replace("wait $!", "wait $!; sleep 1"));
    let req = if proxy {
        req
    } else {
        env.request(&env.profile)
    };
    let session = env
        .launcher
        .start(&env.found, &req, &mut |_| {})
        .await
        .unwrap();
    let end = env.play(session).await.0;
    tokio::time::sleep(Duration::from_millis(1500)).await;
    assert_eq!(
        env.game.game_root.join(DLL).exists(),
        !end.status.is_finished()
    );
    end
}

#[tokio::test]
async fn r4_launcher_lingers_without_proxy() {
    assert_eq!(lingering(false).await.status, Status::Completed);
}

#[tokio::test]
async fn r4_launcher_lingers_with_proxy() {
    let end = lingering(true).await;
    assert_eq!((end.status, end.error_code), (Status::Completed, None));
}

// R5. Чужой файл появился между проверкой и публикацией. Он цел, но считается нашей изменённой
// DLL: сессия требует убрать его, а уже размещённый screen.ini остаётся в Game.
#[tokio::test]
async fn r5_foreign_file_wins_the_race() {
    for attempt in 0..30 {
        let (env, req) = pair().await;
        let root = env.game.game_root.clone();
        let mut task = None;
        let result = env
            .launcher
            .start(&env.found, &req, &mut |r| {
                if r.status == Status::Preparing && task.is_none() {
                    let root = root.clone();
                    task = Some(std::thread::spawn(move || {
                        let until = Instant::now() + Duration::from_secs(5);
                        while !root.join("screen.ini").exists() && Instant::now() < until {}
                        fs::File::create_new(root.join(DLL))
                            .and_then(|mut f| std::io::Write::write_all(&mut f, b"mine"))
                            .is_ok()
                    }));
                }
            })
            .await;
        let won = task.unwrap().join().unwrap();
        if !won {
            drop(result);
            continue;
        }
        assert_eq!(fs::read(root.join(DLL)).unwrap(), b"mine", "чужой файл цел");
        let open = env.db.unfinished_sessions().await.unwrap();
        assert!(
            open.is_empty(),
            "попытка {attempt}: {:?}, screen.ini остался: {}",
            open[0].error_code,
            root.join("screen.ini").exists()
        );
        return;
    }
    panic!("гонку воспроизвести не удалось");
}

// R6. Конфликт одной DLL не должен оставлять в Game остальные.
#[tokio::test]
async fn r6_one_conflict_keeps_other_dlls() {
    let (env, req) = fixture(&[("d3d11.dll", "one"), (DLL, "two")], &[]).await;
    let id = abandoned(&env, &req).await.id;
    fs::write(env.game.game_root.join(DLL), "changed").unwrap();
    assert!(!stuck(&env, id).await.is_empty());
    assert!(!env.game.game_root.join("d3d11.dll").exists());
}

// R7. Плагин сам переписал свой конфиг, как делает это с настройками при выходе.
#[tokio::test]
async fn r7_plugin_saves_its_settings() {
    let (env, req) = pair().await;
    let ini = env.game.game_root.join("screen.ini");
    let line = format!("printf changed > '{}'\nexit \"$(cat", ini.display());
    env.set("game.sh", &GAME.replace("exit \"$(cat", &line));
    let session = env
        .launcher
        .start(&env.found, &req, &mut |_| {})
        .await
        .unwrap();
    let end = env.play(session).await.0;
    assert_eq!((end.status, end.error_code), (Status::Completed, None));
    // Решение владельца: настройки уходят в хранилище профиля, папка игры чистая, а следующий
    // запуск ставит их снова.
    assert!(!ini.exists() && !env.game.game_root.join(DLL).exists());
    env.set("game.sh", GAME);
    let _ = fs::remove_file(env.ctl.join("stop"));
    let mut req = env.request(&env.profile);
    req.mod_proxies = true;
    let found = env.launcher.preflight(&env.found, &req).await.unwrap();
    let plan = found.plan.unwrap().proxy.unwrap();
    req.proxy = Some(plan.confirmation.to_string());
    let session = env
        .launcher
        .start(&env.found, &req, &mut |_| {})
        .await
        .unwrap();
    assert_eq!(fs::read(&ini).unwrap(), b"changed");
    assert_eq!(env.play(session).await.0.status, Status::Completed);
    assert!(!ini.exists());
}

// R8. Жёсткая ссылка от программы копирования: содержимое и владелец те же.
#[tokio::test]
async fn r8_hard_link() {
    let (env, req) = pair().await;
    let id = abandoned(&env, &req).await.id;
    let dll = env.game.game_root.join(DLL);
    fs::hard_link(&dll, env.fx.root.join("backup.dll")).unwrap();
    let result = stuck(&env, id).await;
    assert!(result.is_empty(), "{result}");
}

// Дальше — проверки, которые код выдержал.

#[tokio::test]
async fn ok_two_launchers_same_data() {
    let (env, req) = pair().await;
    let other = Launcher::with_timing(env.workspace.clone(), env.db.clone(), TIMING)
        .with_process_source(Arc::new(PidDir(env.ctl.join("pids"))));
    let (mut a, mut b) = (|_: &SessionRecord| {}, |_: &SessionRecord| {});
    let (one, two) = tokio::join!(
        env.launcher.start(&env.found, &req, &mut a),
        other.start(&env.found, &req, &mut b)
    );
    let (ok, err) = match (one, two) {
        (Ok(s), Err(e)) | (Err(e), Ok(s)) => (s, e),
        other => panic!("{other:?}"),
    };
    assert_eq!(err.code, "SESSION_ACTIVE");
    assert!(matches!(
        other.recover(&mut |_| {}).await.unwrap()[0],
        Recovered::Busy(_)
    ));
    assert_eq!(
        other
            .dismiss(ok.record().id, &mut |_| {})
            .await
            .unwrap_err()
            .code,
        "SESSION_ACTIVE"
    );
    assert!(env.game.game_root.join(DLL).exists());
    assert_eq!(env.play(ok).await.0.status, Status::Completed);
    assert!(!env.game.game_root.join(DLL).exists());
}

/// Второй лаунчер со своими данными не знает о чужой сессии, но видит DLL в папке игры.
#[tokio::test]
async fn ok_launcher_with_separate_data_blocks_vanilla() {
    let (env, req) = pair().await;
    abandoned(&env, &req).await;
    let ws = workspace(&env.fx.root.join("second"));
    let db = Storage::open(&ws.db_path()).await.unwrap();
    let found = refresh(&db, env.fx.sources()).await.unwrap();
    let runtime = found.runners[0].runtime(Some(&found.prefixes[0])).unwrap();
    db.save_runtime(&runtime).await.unwrap();
    let game = found.installations[0].installation.id;
    let vanilla = Profile::new("Ваниль", game, runtime.id, ProfileMode::Vanilla);
    db.save_profile(&vanilla).await.unwrap();
    let launcher = Launcher::with_timing(ws, db, TIMING)
        .with_process_source(Arc::new(PidDir(env.ctl.join("pids"))));
    let result = launcher
        .preflight(&found, &env.request(&vanilla))
        .await
        .unwrap();
    assert_eq!(result.blocker().unwrap().code, "GAME_DIR_MODIFIED");
}

#[tokio::test]
async fn ok_recovery_waits_for_running_game() {
    let (env, req) = pair().await;
    let session = env
        .launcher
        .start(&env.found, &req, &mut |_| {})
        .await
        .unwrap();
    env.wait_for(GameProcessState::Running);
    drop(session);
    let id = env.db.unfinished_sessions().await.unwrap()[0].id;
    assert_eq!(
        env.launcher
            .dismiss(id, &mut |_| {})
            .await
            .unwrap_err()
            .code,
        "GAME_START_TIMEOUT"
    );
    let Recovered::Active(session) = env.recover().await else {
        panic!()
    };
    assert!(env.game.game_root.join(DLL).exists());
    assert_eq!(env.play(*session).await.0.status, Status::Completed);
    assert!(!env.game.game_root.join(DLL).exists());
}

/// Игру открыли через Steam, когда файлы уже размещены, но me3 ещё не запущен.
#[tokio::test]
async fn ok_game_started_before_spawn() {
    let (env, req) = pair().await;
    let mut game: Option<Child> = None;
    let err = env
        .launcher
        .start(&env.found, &req, &mut |r| {
            if r.status == Status::Starting && game.is_none() {
                let child = Command::new("/bin/bash")
                    .arg0(format!("Z:{}", env.game.exe_path.display()))
                    .arg(env.ctl.join("game.sh"))
                    .arg(&env.ctl)
                    .current_dir(&env.game.game_root)
                    .spawn()
                    .unwrap();
                fs::write(env.ctl.join("pids").join(child.id().to_string()), "").unwrap();
                std::thread::sleep(Duration::from_millis(100));
                game = Some(child);
            }
        })
        .await
        .unwrap_err();
    assert_eq!(err.code, "GAME_STATE_UNKNOWN");
    assert!(!env.ctl.join("argv").exists(), "me3 не запускался");
    assert!(
        env.game.game_root.join(DLL).exists(),
        "игра могла её открыть"
    );
    assert!(env.check(&env.vanilla).await.plan.is_none());
    env.stop();
    game.unwrap().wait().unwrap();
    tokio::time::sleep(TIMING.start_timeout + Duration::from_secs(1)).await;
    finished(env.recover().await);
    assert!(!env.game.game_root.join(DLL).exists());
}

/// me3 завис, игра не появилась: файлы ждут закрытия me3, потом убираются.
#[tokio::test]
async fn ok_hung_launcher() {
    let (env, req) = pair().await;
    env.set("mode", "hang");
    let session = env
        .launcher
        .start(&env.found, &req, &mut |_| {})
        .await
        .unwrap();
    let id = session.record().id;
    let end = session.wait(&mut |_| {}).await.unwrap();
    assert_eq!(end.error_code.as_deref(), Some("GAME_START_TIMEOUT"));
    assert!(!stuck(&env, id).await.is_empty());
    assert!(env.game.game_root.join(DLL).exists());
    env.stop();
    let deadline = Instant::now() + Duration::from_secs(5);
    while !matches!(env.recover().await, Recovered::Finished(_)) {
        assert!(Instant::now() < deadline);
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(!env.game.game_root.join(DLL).exists());
}

#[tokio::test]
async fn ok_read_only_game_folder() {
    let (env, req) = pair().await;
    let root = env.game.game_root.clone();
    let rights = |mode| fs::set_permissions(&root, fs::Permissions::from_mode(mode)).unwrap();
    rights(0o555);
    let err = env
        .launcher
        .start(&env.found, &req, &mut |_| {})
        .await
        .unwrap_err();
    assert_eq!(err.code, "PROXY_IO");
    assert!(env.db.unfinished_sessions().await.unwrap().is_empty());
    rights(0o755);
    let id = abandoned(&env, &req).await.id;
    rights(0o555);
    assert!(!stuck(&env, id).await.is_empty());
    assert!(env.check(&env.vanilla).await.plan.is_none());
    rights(0o755);
    finished(env.recover().await);
    assert!(!root.join(DLL).exists());
}

/// Каталог или его родителя подменили ссылкой после проверки, перед записью и перед стартом.
#[tokio::test]
async fn ok_folder_swapped_for_symlink() {
    for (parent, when) in [
        (false, Status::Preparing),
        (true, Status::Preparing),
        (false, Status::Starting),
        (true, Status::Starting),
    ] {
        let (env, req) = pair().await;
        let mut old = env.game.game_root.clone();
        let trap = env.fx.root.join("trap");
        platform::write(trap.join("Game/eldenring.exe"), "trap");
        let mut target = trap.join("Game");
        if parent {
            old.pop();
            target.pop();
        }
        let away = env.fx.root.join("away");
        let mut done = false;
        let err = env
            .launcher
            .start(&env.found, &req, &mut |r| {
                if r.status == when && !done {
                    done = true;
                    fs::rename(&old, &away).unwrap();
                    symlink(&target, &old).unwrap();
                }
            })
            .await
            .unwrap_err();
        assert_eq!(err.code, "PROXY_IO", "{parent} {when:?}");
        assert_eq!(fs::read_dir(trap.join("Game")).unwrap().count(), 1);
        assert!(!env.ctl.join("argv").exists());
        fs::remove_file(&old).unwrap();
        fs::rename(&away, &old).unwrap();
        if when == Status::Starting {
            tokio::time::sleep(TIMING.start_timeout + Duration::from_secs(1)).await;
            finished(env.recover().await);
        }
        assert!(!env.game.game_root.join(DLL).exists());
        assert!(env.db.unfinished_sessions().await.unwrap().is_empty());
    }
}

#[tokio::test]
async fn ok_hostile_recipe_names() {
    for name in [
        "../evil.ini",
        "/tmp/evil.ini",
        "sub/evil.ini",
        r"..\evil.ini",
        r"C:\evil.ini",
        "C:evil.ini",
        "evil.ini:stream",
        ".hidden.ini",
        "evil.dll",
        "eldenring.exe",
        "steam_api64.dll",
        "regulation.bin",
        "",
    ] {
        let env = Env::new().await;
        let hash = Sha256::of(b"x");
        let recipe = json!({"requiresGameRoot": true, "files": {DLL: hash, name: hash}});
        add(&env, &[(DLL, "x")], &recipe.to_string()).await;
        let mut req = env.request(&env.profile);
        req.mod_proxies = true;
        assert!(
            env.blockers(&req).await.contains(&"PROXY_RECIPE"),
            "{name:?}"
        );
    }
}

/// Среда дочернего процесса. Запускать и с готовой переменной:
/// `WINEDLLOVERRIDES='foo=b;bar=n' cargo test … ok_child_environment`.
#[tokio::test]
async fn ok_child_environment() {
    let env = Env::new().await;
    let recipe = json!({
        "requiresGameRoot": true,
        "files": {DLL: Sha256::of(b"x")},
        "environment": {"WINEDLLOVERRIDES": "dxgi=n,b"}
    });
    add(&env, &[(DLL, "x")], &recipe.to_string()).await;
    let line = r#"printf '%s' "$WINEDLLOVERRIDES" > "$ctl/env"; mode="$(cat"#;
    replace_engine(&env, &FAKE.replace(r#"mode="$(cat"#, line));
    let before = std::env::var("WINEDLLOVERRIDES").ok();
    let mut req = env.request(&env.profile);
    req.mod_proxies = true;
    let plan = env.launcher.preflight(&env.found, &req).await.unwrap();
    let plan = plan.plan.unwrap_or_else(|| panic!("{:?}", plan.checks));
    req.proxy = Some(plan.proxy.unwrap().confirmation.to_string());
    let session = env
        .launcher
        .start(&env.found, &req, &mut |_| {})
        .await
        .unwrap();
    assert_eq!(env.play(session).await.0.status, Status::Completed);
    let expected = before
        .iter()
        .map(String::as_str)
        .chain(["dxgi=n,b"])
        .collect::<Vec<_>>()
        .join(";");
    assert_eq!(fs::read_to_string(env.ctl.join("env")).unwrap(), expected);
    assert_eq!(std::env::var("WINEDLLOVERRIDES").ok(), before);
}

/// Изменённый keepExisting остаётся, а после переноса возвращается оригинал.
#[tokio::test]
async fn ok_kept_config_changed_in_game() {
    let (env, req) = fixture(&[(DLL, "fixture"), ("keep.ini", "mine")], &["keep.ini"]).await;
    let ini = env.game.game_root.join("keep.ini");
    let id = abandoned(&env, &req).await.id;
    fs::write(&ini, "new settings").unwrap();
    assert!(!stuck(&env, id).await.is_empty());
    assert_eq!(fs::read(&ini).unwrap(), b"new settings");
    assert!(!env.game.game_root.join(DLL).exists());
    fs::rename(&ini, env.fx.root.join("saved")).unwrap();
    finished(env.recover().await);
    assert_eq!(fs::read(&ini).unwrap(), b"mine");
}

// Место кончилось после проверки плана. Запуск: unshare -Urm <бинарник> … --ignored
#[tokio::test]
#[ignore = "нужен unshare -Urm"]
async fn ok_disk_full_while_copying() {
    let big = "x".repeat(3 << 20);
    let (env, _) = fixture(&[(DLL, &big), ("screen.ini", "setting")], &[]).await;
    let root = env.game.game_root.clone();
    let copy = env.fx.root.join("copy");
    let sh = |args: &[&str]| {
        assert!(
            Command::new(args[0])
                .args(&args[1..])
                .status()
                .unwrap()
                .success()
        )
    };
    sh(&["cp", "-a", root.to_str().unwrap(), copy.to_str().unwrap()]);
    sh(&[
        "mount",
        "-t",
        "tmpfs",
        "-o",
        "size=8m",
        "tmpfs",
        root.to_str().unwrap(),
    ]);
    sh(&[
        "cp",
        "-a",
        &format!("{}/.", copy.display()),
        root.to_str().unwrap(),
    ]);
    let mut req = env.request(&env.profile);
    req.mod_proxies = true;
    let plan = env.launcher.preflight(&env.found, &req).await.unwrap();
    let plan = plan.plan.unwrap_or_else(|| panic!("{:?}", plan.checks));
    req.proxy = Some(plan.proxy.unwrap().confirmation.to_string());
    let filler = root.join("filler.bin");
    let err = env
        .launcher
        .start(&env.found, &req, &mut |r| {
            if r.status == Status::Preparing && !filler.exists() {
                let _ = fs::write(&filler, vec![0; 6 << 20]);
            }
        })
        .await
        .unwrap_err();
    assert_eq!(err.code, "PROXY_IO");
    assert!(filler.exists() && !root.join(DLL).exists() && !root.join("screen.ini").exists());
    assert!(env.db.unfinished_sessions().await.unwrap().is_empty());
}

// ---- Перепроверка 8bfeb88. Тесты с #[ignore = "C04-REVIEW N…"] описывают нужное поведение и падают. ----

/// После перезагрузки номер раздела другой.
async fn reboot(env: &Env, id: Uuid, edit: impl FnOnce(&mut serde_json::Value)) {
    let text = env.db.proxy_journal(id).await.unwrap().unwrap();
    let mut journal: serde_json::Value = serde_json::from_str(&text).unwrap();
    journal["identity"][0] = json!(journal["identity"][0].as_u64().unwrap() + 1);
    edit(&mut journal);
    env.db.record_proxy(id, &journal.to_string()).await.unwrap();
}

async fn again(env: &Env) -> LaunchRequest {
    let mut req = env.request(&env.profile);
    req.mod_proxies = true;
    let found = env.launcher.preflight(&env.found, &req).await.unwrap();
    let plan = found.plan.unwrap_or_else(|| panic!("{:?}", found.checks));
    req.proxy = Some(plan.proxy.unwrap().confirmation.to_string());
    req
}

/// R1–R3: тесты r1–r3 проверяют, что сессия закрылась. Здесь — что папка действительно пуста,
/// а сессия закрыта самим восстановлением, без «закрыть без копии».
#[tokio::test]
async fn ok_r1_r2_r3_really_clean_the_folder() {
    for case in ["reboot", "exe", "moved"] {
        let (env, req) = pair().await;
        let id = abandoned(&env, &req).await.id;
        let mut root = env.game.game_root.clone();
        match case {
            "reboot" => reboot(&env, id, |_| {}).await,
            "exe" => fs::remove_file(&env.game.exe_path).unwrap(),
            _ => {
                let old = root.parent().unwrap().to_path_buf();
                let new = env.fx.root.join("ELDEN RING");
                fs::rename(&old, &new).unwrap();
                symlink(&new, &old).unwrap();
                refresh(&env.db, env.fx.sources()).await.unwrap();
                root = new.join("Game");
            }
        }
        let end = env.recover().await;
        assert!(matches!(end, Recovered::Finished(_)), "{case}: {end:?}");
        assert!(!root.join(DLL).exists(), "{case}");
        assert!(!root.join("screen.ini").exists(), "{case}");
    }
}

/// Питание пропало между переименованием и удалением последнего файла. После загрузки номер
/// раздела другой, а под прежними именами в папке ничего нет.
#[tokio::test]
#[ignore = "C04-REVIEW N1"]
async fn n1_power_loss_during_cleanup() {
    let (env, req) = pair().await;
    let id = abandoned(&env, &req).await.id;
    let root = &env.game.game_root;
    fs::remove_file(root.join(DLL)).unwrap();
    let temp = root.join(format!(".runekeeper-{id}-1"));
    fs::rename(root.join("screen.ini"), &temp).unwrap();
    reboot(&env, id, |j| {
        j["removed"] = json!([1]);
        j["operation"] = json!("Quarantine");
    })
    .await;
    let end = env.recover().await;
    let report = env.launcher.proxy_report(id).await.unwrap();
    assert!(
        matches!(end, Recovered::Finished(_)) && !temp.exists(),
        "{end:?}\n{report:?}"
    );
}

/// Питание пропало во время игры, после загрузки человек сам убрал все файлы.
#[tokio::test]
#[ignore = "C04-REVIEW N1"]
async fn n1_files_removed_by_hand_after_reboot() {
    let (env, req) = pair().await;
    let id = abandoned(&env, &req).await.id;
    wipe(&env.game.game_root);
    reboot(&env, id, |_| {}).await;
    let end = env.recover().await;
    let report = env.launcher.proxy_report(id).await.unwrap();
    assert!(matches!(end, Recovered::Finished(_)), "{end:?}\n{report:?}");
}

/// Библиотеку перенесли без ссылки. Поиск завёл новую установку, папка та же (inode прежний).
#[tokio::test]
#[ignore = "C04-REVIEW N2"]
async fn n2_library_moved_without_link() {
    let (env, req) = pair().await;
    let id = abandoned(&env, &req).await.id;
    let old = env.game.game_root.parent().unwrap().to_path_buf();
    let new = env.fx.root.join("ELDEN RING");
    fs::rename(&old, &new).unwrap();
    let root = new.join("Game");
    let moved = er_platform::add_manual(&env.db, &root).await.unwrap();
    assert_ne!(moved.installation.id, env.game.id);
    let end = env.recover().await;
    let report = env.launcher.proxy_report(id).await.unwrap().unwrap();
    let closed = env.launcher.dismiss(id, &mut |_| {}).await;
    // Смягчает ошибку: на новом месте Vanilla закрывает обычная проверка папки.
    let found = refresh(&env.db, env.fx.sources()).await.unwrap();
    let (game, runtime) = (moved.installation.id, env.runtime.id);
    let vanilla = Profile::new("Новое место", game, runtime, ProfileMode::Vanilla);
    env.db.save_profile(&vanilla).await.unwrap();
    let check = env.launcher.preflight(&found, &env.request(&vanilla)).await;
    let codes: Vec<_> = check
        .unwrap()
        .checks
        .iter()
        .map(|c| c.issue.error.code)
        .collect();
    assert!(codes.contains(&"GAME_DIR_MODIFIED"), "{codes:?}");
    assert!(
        !root.join(DLL).exists() || closed.is_err(),
        "сессия закрыта как «убирать нечего», DLL лежит в {}\n{end:?}\n{report:?}",
        root.display()
    );
}

/// Чужую DLL подменили, пока лаунчер делал копию сейва: согласия на неё не было.
#[tokio::test]
#[ignore = "C04-REVIEW N3"]
async fn n3_foreign_dll_swapped_while_preparing() {
    for (name, when) in [
        (DLL, Status::Preparing),
        ("winmm.dll", Status::Preparing),
        (DLL, Status::Starting),
    ] {
        let env = Env::new().await;
        let root = env.game.game_root.clone();
        fs::write(root.join(DLL), "agreed").unwrap();
        let mut req = env.request(&env.profile);
        let plan = env.plan(&env.profile).await;
        req.foreign_dlls = Some(plan.foreign_dlls.unwrap().confirmation.to_string());
        let session = env
            .launcher
            .start(&env.found, &req, &mut |r| {
                if r.status == when {
                    fs::write(root.join(name), "swapped").unwrap();
                }
            })
            .await;
        let code = session.as_ref().map(|_| ()).map_err(|e| e.code);
        if let Ok(session) = session {
            env.play(session).await;
        }
        assert_eq!(code, Err("FOREIGN_DLL_CONFIRMATION"), "{name} {when:?}");
    }
}

/// Плагин обнулил файл настроек.
#[tokio::test]
async fn ok_emptied_settings_do_not_block_recovery() {
    let (env, req) = pair().await;
    let id = abandoned(&env, &req).await.id;
    let ini = env.game.game_root.join("screen.ini");
    fs::write(&ini, "").unwrap();
    let end = env.recover().await;
    assert!(matches!(end, Recovered::Finished(_)), "{end:?}");
    assert!(!ini.exists() && env.db.proxy_journal(id).await.unwrap().is_none());
    again(&env).await;
}

/// Плагин удалил настройки и записал их под именем в другом регистре.
#[tokio::test]
#[ignore = "C04-REVIEW N4"]
async fn n4_settings_saved_in_another_case() {
    let (env, req) = pair().await;
    abandoned(&env, &req).await;
    let root = &env.game.game_root;
    fs::remove_file(root.join("screen.ini")).unwrap();
    fs::write(root.join("Screen.ini"), "tuned").unwrap();
    let end = env.recover().await;
    let mut next = env.request(&env.profile);
    next.mod_proxies = true;
    let found = env.launcher.preflight(&env.found, &next).await.unwrap();
    let saved = env.db.proxy_settings(env.profile.id).await.unwrap();
    assert!(
        !matches!(end, Recovered::Finished(_)) || saved.len() == 1 && found.plan.is_some(),
        "сессия закрыта как чистая, сохранено настроек: {}, следующий запуск: {:?}",
        saved.len(),
        found.blocker().map(|e| (e.code, &e.detail))
    );
}

/// Настройки к прежнему файлу мода не должны пропасть после обновления и возврата к нему.
#[tokio::test]
#[ignore = "C04-REVIEW N5"]
async fn n5_settings_survive_update_and_rollback() {
    let env = Env::new().await;
    let mut item = proxy::own(&env, "fx", "winmm.dll", "v1").await;
    let on = env
        .db
        .set_profile_proxy(env.profile.id, item.id, true, false);
    on.await.unwrap();
    let effect = env.game.game_root.join("fx/sub/a.fx");
    let mut seen = Vec::new();
    for (version, tuned) in [("v1", "tuned v1"), ("v2", "tuned v2"), ("v1", "")] {
        let old = item.revision;
        let source = env.fx.root.join("next.fx");
        fs::write(&source, version).unwrap();
        let dll = item.files_dir(&env.workspace).join("winmm.dll");
        let files = [
            (dll, "winmm.dll".to_owned()),
            (source, "fx/sub/a.fx".to_owned()),
        ];
        er_storage::build_own_proxy(&env.workspace, &mut item, &files).unwrap();
        env.db.save_own_proxy(&item, Some(old)).await.unwrap();
        let mut req = env.request(&env.profile);
        let plan = env.plan(&env.profile).await.proxy.unwrap();
        req.proxy = Some(plan.confirmation.to_string());
        let _ = fs::remove_file(env.ctl.join("stop"));
        let session = env.launcher.start(&env.found, &req, &mut |_| {}).await;
        seen.push(fs::read_to_string(&effect).unwrap());
        if !tuned.is_empty() {
            fs::write(&effect, tuned).unwrap();
        }
        let end = env.play(session.unwrap()).await.0;
        assert_eq!(end.status, Status::Completed, "{end:?}");
    }
    assert_eq!(seen, ["v1", "v2", "tuned v1"]);
}

/// Раздел 6.2, п. 6: во время игры активный профиль не меняется.
#[tokio::test]
#[ignore = "C04-REVIEW N6"]
async fn n6_own_dll_is_switched_during_the_game() {
    let (env, req) = pair().await;
    let item = proxy::own(&env, "fx", "winmm.dll", "x").await;
    let record = abandoned(&env, &req).await;
    assert!(
        !env.db
            .session(record.id)
            .await
            .unwrap()
            .status
            .is_finished()
    );
    let mods = env.db.edit_profile(env.profile.id, |p| {
        p.name = "Другое".into();
        Ok(())
    });
    assert_eq!(mods.await.unwrap_err().code, "PROFILE_IN_SESSION");
    let done = env
        .db
        .set_profile_proxy(env.profile.id, item.id, true, false);
    assert!(done.await.is_err(), "своя DLL включена в занятом профиле");
}

/// Мод и своя DLL на одно имя, в том числе в другом регистре.
#[tokio::test]
async fn ok_mod_and_own_dll_on_one_name() {
    for target in [DLL, "DXGI.dll"] {
        let (env, _) = pair().await;
        let item = proxy::own(&env, "fx", target, "x").await;
        env.db
            .set_profile_proxy(env.profile.id, item.id, true, false)
            .await
            .unwrap();
        let mut req = env.request(&env.profile);
        req.mod_proxies = true;
        assert!(env.blockers(&req).await.contains(&"PROXY_SAME_NAME"));
        assert!(!env.game.game_root.join(target).exists());
    }
}

/// Файл своей DLL подменили в хранилище после согласия, в последний момент перед копированием.
#[tokio::test]
async fn ok_own_dll_swapped_in_storage_after_consent() {
    for name in ["winmm.dll", "fx/sub/a.fx"] {
        let env = Env::new().await;
        let item = proxy::own(&env, "fx", "winmm.dll", "x").await;
        let on = env
            .db
            .set_profile_proxy(env.profile.id, item.id, true, false);
        on.await.unwrap();
        let mut req = env.request(&env.profile);
        let plan = env.plan(&env.profile).await.proxy.unwrap();
        req.proxy = Some(plan.confirmation.to_string());
        let source = item.files_dir(&env.workspace).join(name);
        let result = env
            .launcher
            .start(&env.found, &req, &mut |r| {
                if r.status == Status::Preparing {
                    fs::write(&source, "y").unwrap();
                }
            })
            .await;
        assert_eq!(result.unwrap_err().code, "PROXY_RECIPE", "{name}");
        assert!(!env.ctl.join("argv").exists());
        let root = &env.game.game_root;
        assert!(!root.join("winmm.dll").exists() && !root.join("fx").exists());
        assert!(env.db.unfinished_sessions().await.unwrap().is_empty());
    }
}

/// «Оставить файлы и закрыть» в каждом состоянии: ничего не удалено, сессия закрыта, Vanilla
/// закрыта, пока лежит DLL, и открыта, когда её убрали.
#[tokio::test]
async fn ok_leave_files_never_touches_the_folder() {
    let (env, req) = pair().await;
    let id = abandoned(&env, &req).await.id;
    let root = &env.game.game_root;
    fs::write(root.join(DLL), "patched").unwrap();
    let report = env.launcher.proxy_report(id).await.unwrap().unwrap();
    // Чужой отпечаток не принимается, папка не меняется.
    assert!(env.launcher.leave_files(id, "", &mut |_| {}).await.is_err());
    let done = env
        .launcher
        .leave_files(id, &report.digest, &mut |_| {})
        .await
        .unwrap();
    assert_eq!(done.error_code.as_deref(), Some("FILES_LEFT"));
    assert_eq!(fs::read(root.join(DLL)).unwrap(), b"patched");
    assert_eq!(fs::read(root.join("screen.ini")).unwrap(), b"setting");
    assert!(env.check(&env.vanilla).await.plan.is_none());
    let mut next = env.request(&env.profile);
    next.mod_proxies = true;
    assert!(env.blockers(&next).await.contains(&"PROXY_OCCUPIED"));
    wipe(root);
    assert!(env.check(&env.vanilla).await.plan.is_some());
}

async fn edit_journal(env: &Env, id: Uuid, edit: impl FnOnce(&mut serde_json::Value)) {
    let text = env.db.proxy_journal(id).await.unwrap().unwrap();
    let mut journal: serde_json::Value = serde_json::from_str(&text).unwrap();
    edit(&mut journal);
    env.db.record_proxy(id, &journal.to_string()).await.unwrap();
}

/// Обрыв после записи намерения, до публикации. На это место человек положил свой .ini:
/// он не настройки плагина, забирать его из папки нельзя.
#[tokio::test]
async fn ok_foreign_settings_in_unpublished_place() {
    let (env, req) = pair().await;
    let id = abandoned(&env, &req).await.id;
    let root = &env.game.game_root;
    wipe(root);
    fs::write(root.join("screen.ini"), "mine").unwrap();
    edit_journal(&env, id, |j| {
        j["operation"] = json!({"Publish": 0});
        j["inodes"][1] = json!(null);
    })
    .await;
    let end = env.recover().await;
    assert!(matches!(end, Recovered::Finished(_)), "{end:?}");
    assert_eq!(fs::read(root.join("screen.ini")).unwrap(), b"mine");
    let saved = env.db.proxy_settings(env.profile.id).await.unwrap();
    assert!(saved.is_empty(), "{saved:?}");
}

/// Журнал прежней сборки не знает владельца, а файл больше предела не помещается в базу.
/// В обоих случаях изменённый файл остаётся человеку целым.
#[tokio::test]
async fn ok_settings_that_cannot_be_kept_stay_in_the_folder() {
    for old_journal in [true, false] {
        let (env, req) = pair().await;
        let id = abandoned(&env, &req).await.id;
        let ini = env.game.game_root.join("screen.ini");
        let size = if old_journal { 5 } else { 16 * 1024 * 1024 + 1 };
        fs::write(&ini, vec![b'a'; size]).unwrap();
        if old_journal {
            edit_journal(&env, id, |j| {
                for file in j["files"].as_array_mut().unwrap() {
                    file.as_object_mut().unwrap().remove("owner");
                }
            })
            .await;
        }
        let end = env.recover().await;
        assert!(matches!(end, Recovered::Unresolved(..)), "{end:?}");
        assert_eq!(ini.metadata().unwrap().len(), size as u64);
        assert!(!env.game.game_root.join(DLL).exists());
        let saved = env.db.proxy_settings(env.profile.id).await.unwrap();
        assert!(saved.is_empty(), "{saved:?}");
    }
}
