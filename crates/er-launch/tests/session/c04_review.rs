//! Независимая проверка C04 (docs/testing/C04-REVIEW.md).
//! Тесты r1–r8 падали на ffd2ae9. Все ошибки, кроме R7, исправлены.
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
    req.proxy = Some(String::new());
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
async fn abandoned(env: &Env, req: &LaunchRequest) -> SessionRecord {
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
#[ignore = "нужен unshare -Urm"]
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
    req.proxy = Some(String::new());
    let plan = env.launcher.preflight(&env.found, &req).await.unwrap();
    let plan = plan.plan.unwrap_or_else(|| panic!("{:?}", plan.checks));
    req.proxy = Some(plan.proxy.unwrap().confirmation.to_string());
    let id = abandoned(&env, &req).await.id;
    sh(&["umount", root.to_str().unwrap()]);
    // Диск отключён: ничего не меняется, Vanilla закрыта.
    assert!(matches!(env.recover().await, Recovered::Unresolved(..)));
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

fn replace_engine(env: &Env, text: &str) {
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
    let (_, left) = env.launcher.pending_proxy(id).await.unwrap().unwrap();
    assert_eq!(left, [DLL], "в журнале остался только спорный файл");
    fs::remove_file(env.game.game_root.join(DLL)).unwrap();
    finished(env.recover().await);
}

// R7. Плагин сам переписал свой конфиг, как делает это с настройками при выходе.
#[tokio::test]
#[ignore = "C04-REVIEW R7: ждёт решения владельца"]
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
    assert_eq!(fs::read(&ini).unwrap(), b"changed");
    assert_eq!((end.status, end.error_code), (Status::Completed, None));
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

/// Папку игры заменили другой. Закрыть сессию может только человек, и чужое в ней не тронуто.
#[tokio::test]
async fn replaced_folder_needs_explicit_dismiss() {
    let (env, req) = pair().await;
    let id = abandoned(&env, &req).await.id;
    let root = &env.game.game_root;
    fs::rename(root, env.fx.root.join("away")).unwrap();
    platform::game_files(root);
    assert!(matches!(env.recover().await, Recovered::Unresolved(..)));
    let open = env.db.session(id).await.unwrap();
    assert_eq!(open.error_code.as_deref(), Some("PROXY_FOLDER_MISSING"));
    assert!(env.check(&env.vanilla).await.plan.is_none());
    // Изменённый файл в новой папке важнее пропажи: сессия остаётся.
    fs::write(root.join(DLL), "mine").unwrap();
    assert!(env.launcher.dismiss(id, &mut |_| {}).await.is_err());
    assert_eq!(fs::read(root.join(DLL)).unwrap(), b"mine");
    fs::remove_file(root.join(DLL)).unwrap();
    env.launcher.dismiss(id, &mut |_| {}).await.unwrap();
    assert!(env.db.unfinished_sessions().await.unwrap().is_empty());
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
        req.proxy = Some(String::new());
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
    req.proxy = Some(String::new());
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

#[test]
fn user_wine_rules_reach_the_child() {
    let done = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "c04_review::ok_child_environment"])
        .env("WINEDLLOVERRIDES", "foo=b;bar=n")
        .status();
    assert!(done.unwrap().success());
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
    req.proxy = Some(String::new());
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
