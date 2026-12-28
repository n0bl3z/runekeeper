//! Закрытие игры из лаунчера: только процессы этой сессии, затем обычная очистка.
use super::*;
use c04_review::{DLL, pair, replace_engine};
use er_storage::CloseState;

const CLOSED: Option<&str> = Some("CLOSED_BY_LAUNCHER");
/// Игра, которая не реагирует на мягкое закрытие.
const DEAF: &str = "trap '' TERM\n";

type Waiting = tokio::task::JoinHandle<Result<SessionRecord>>;

/// Сессия под наблюдением, игра замечена.
async fn running(env: &Env, req: &LaunchRequest) -> (Uuid, Waiting) {
    let session = env
        .launcher
        .start(&env.found, req, &mut |_| {})
        .await
        .unwrap();
    let id = session.record().id;
    let task = tokio::spawn(async move { session.wait(&mut |_| {}).await });
    until(env, id, Status::Running).await;
    (id, task)
}

async fn until(env: &Env, id: Uuid, status: Status) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while env.db.session(id).await.unwrap().status != status {
        assert!(Instant::now() < deadline, "не дождались {status:?}");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

fn alive(pid: u32) -> bool {
    let stat = fs::read_to_string(format!("/proc/{pid}/stat")).unwrap_or_default();
    stat.rsplit_once(')')
        .is_some_and(|(_, rest)| !rest.trim_start().starts_with(['Z', 'X']))
}

/// Игра из той же папки, которую лаунчер не запускал.
pub(super) fn stranger(env: &Env, prefix: Option<PathBuf>) -> ChildGuard {
    let mut command = Command::new("/bin/bash");
    command
        .arg0(format!("Z:{}", env.game.exe_path.display()))
        .args(["-c", "while :; do sleep 0.05; done"])
        .current_dir(&env.game.game_root);
    if let Some(prefix) = prefix {
        command.env("WINEPREFIX", &prefix);
        command.env("STEAM_COMPAT_DATA_PATH", prefix.parent().unwrap());
    }
    seen(env, command)
}

/// Запускает процесс и показывает его поддельному списку PID.
fn seen(env: &Env, mut command: Command) -> ChildGuard {
    let child = command.spawn().unwrap();
    env.set(&format!("pids/{}", child.id()), "");
    ChildGuard(child)
}

/// Внешний me3 выходит, а его программа в Wine остаётся и мягкого закрытия не слушается.
fn with_wine_part(env: &Env) {
    let part = r#"( exec -a 'Z:\x\me3-launcher.exe' /bin/bash -c "trap '' TERM; while [ -e '$ctl' ]; do sleep 0.05; done" ) &
: > "$ctl/pids/$!"; echo $! > "$ctl/part-pid"
wait "$game""#;
    let text = FAKE.replace(
        ": > \"$ctl/pids/$!\"\n[",
        ": > \"$ctl/pids/$!\"; game=$!\n[",
    );
    assert!(text.contains("game=$!"));
    replace_engine(env, &text.replace("wait $!", part));
}

fn part_pid(env: &Env) -> u32 {
    let text = fs::read_to_string(env.ctl.join("part-pid")).unwrap();
    text.trim().parse().unwrap()
}

#[tokio::test]
async fn soft_close_runs_the_usual_cleanup() {
    let (env, req) = pair().await;
    let (id, task) = running(&env, &req).await;
    assert!(env.game.game_root.join(DLL).exists());
    env.launcher.close_game(id).await.unwrap();
    let end = task.await.unwrap().unwrap();
    // Код выхода говорит о сигнале, но это не сбой.
    assert_eq!(end.exit_code, Some(143));
    assert_eq!(
        (end.status, end.error_code.as_deref()),
        (Status::Completed, CLOSED)
    );
    assert!(end.backup_after.is_some());
    assert!(!env.game.game_root.join(DLL).exists());
    assert_eq!(env.game_state(), GameProcessState::NotRunning);
    assert_eq!(
        env.launcher.close_game(id).await.unwrap_err().code,
        "SESSION_NOT_RUNNING"
    );
    env.assert_clean().await;
}

#[tokio::test]
async fn hung_game_is_killed_after_the_grace_period() {
    let env = Env::new().await;
    env.set("game.sh", &format!("{DEAF}{GAME}"));
    let (id, task) = running(&env, &env.request(&env.profile)).await;
    let asked = Instant::now();
    env.launcher.close_game(id).await.unwrap();
    let end = task.await.unwrap().unwrap();
    assert!(asked.elapsed() >= TIMING.close_grace);
    assert_eq!(end.exit_code, Some(137));
    assert_eq!(
        (end.status, end.error_code.as_deref()),
        (Status::Completed, CLOSED)
    );
}

/// Просьба переживает падение лаунчера, а без ведущего новую не принимаем.
#[tokio::test]
async fn close_works_after_the_launcher_restarts() {
    let env = Env::new().await;
    env.set("game.sh", &format!("{DEAF}{GAME}"));
    let (id, task) = running(&env, &env.request(&env.profile)).await;
    task.abort();
    assert!(task.await.unwrap_err().is_cancelled());
    assert_eq!(
        env.launcher.close_game(id).await.unwrap_err().code,
        "SESSION_NOT_RUNNING"
    );

    let Recovered::Active(session) = env.recover().await else {
        panic!()
    };
    let task = tokio::spawn(async move { session.wait(&mut |_| {}).await });
    env.launcher.close_game(id).await.unwrap();
    tokio::time::sleep(TIMING.poll * 4).await;
    task.abort();
    let _ = task.await;
    assert_eq!(env.game_state(), GameProcessState::Running);

    let Recovered::Active(session) = env.recover().await else {
        panic!()
    };
    let end = session.wait(&mut |_| {}).await.unwrap();
    assert_eq!(
        (end.status, end.error_code.as_deref()),
        (Status::Completed, CLOSED)
    );
    env.assert_clean().await;
}

#[tokio::test]
async fn same_game_opened_from_steam_is_not_touched() {
    for same_prefix in [true, false] {
        steam_copy_survives(same_prefix).await;
    }
}

async fn steam_copy_survives(same_prefix: bool) {
    let env = Env::new().await;
    let (id, task) = running(&env, &env.request(&env.profile)).await;
    let own = env.runtime.prefix_path.clone().unwrap();
    let other = stranger(&env, same_prefix.then_some(own));
    env.launcher.close_game(id).await.unwrap();
    let end = task.await.unwrap().unwrap();
    assert!(!alive(end.game.unwrap().pid) && alive(other.0.id()));
    assert_eq!(
        (end.status, end.error_code.as_deref()),
        (Status::RecoveryRequired, Some("GAME_RUNNING_UNCONFIRMED"))
    );
    drop(other);
    let end = finished(env.recover().await);
    assert_eq!(end.error_code.as_deref(), CLOSED);
}

/// Записанный процесс закрылся, а его номер в журнале принадлежит другому.
#[tokio::test]
async fn reused_pid_from_the_journal_is_not_touched() {
    let env = Env::new().await;
    let (id, task) = running(&env, &env.request(&env.profile)).await;
    task.abort();
    let _ = task.await;
    let mut other = ChildGuard(Command::new("sleep").arg("30").spawn().unwrap());
    let mut record = env.db.session(id).await.unwrap();
    let game = record.game.as_mut().unwrap();
    game.pid = other.0.id();
    env.db.update_session(&record).await.unwrap();
    assert!(env.db.request_close(id).await.unwrap());
    let Recovered::Active(session) = env.recover().await else {
        panic!()
    };
    // Настоящая игра сессии нашлась по метке.
    let end = session.wait(&mut |_| {}).await.unwrap();
    assert_eq!(end.error_code.as_deref(), CLOSED);
    assert!(other.0.try_wait().unwrap().is_none());
    assert_eq!(env.game_state(), GameProcessState::NotRunning);
}

#[tokio::test]
async fn leftover_me3_is_closed_but_steam_is_not() {
    let (env, req) = pair().await;
    let lingering = FAKE.replace("wait $!", "trap '' TERM; wait $!; sleep 5");
    replace_engine(&env, &lingering);
    let (id, task) = running(&env, &req).await;
    let me3 = env.db.session(id).await.unwrap().launcher.unwrap().pid;
    env.launcher.close_game(id).await.unwrap();
    let end = task.await.unwrap().unwrap();
    assert_eq!(
        (end.status, end.error_code.as_deref()),
        (Status::Completed, CLOSED)
    );
    assert!(!alive(me3) && !env.game.game_root.join(DLL).exists());

    let steam = env.fx.steam().join("steam.sh");
    fs::remove_file(&steam).unwrap();
    symlink(env.fx.root.join("script"), &steam).unwrap();
    env.set("mode", "normal");
    let (id, task) = running(&env, &env.request(&env.vanilla)).await;
    let record = env.db.session(id).await.unwrap();
    // Чья это игра, не доказать: Steam запускает её сам.
    assert_eq!(
        env.launcher.close_game(id).await.unwrap_err().code,
        "CLOSE_UNPROVEN"
    );
    assert!(env.db.request_close(id).await.unwrap());
    let end = task.await.unwrap().unwrap();
    assert_eq!(
        (end.status, end.error_code.as_deref()),
        (Status::RecoveryRequired, Some("GAME_RUNNING_UNCONFIRMED"))
    );
    assert!(alive(record.launcher.unwrap().pid) && alive(record.game.unwrap().pid));
}

/// Игра ещё не появилась: останавливается ME3 этой сессии.
#[tokio::test]
async fn close_before_the_game_appears() {
    let env = Env::new().await;
    env.set("mode", "hang");
    let session = env.start(&env.profile).await.unwrap();
    let id = session.record().id;
    let task = tokio::spawn(async move { session.wait(&mut |_| {}).await });
    until(&env, id, Status::Starting).await;
    env.launcher.close_game(id).await.unwrap();
    let end = task.await.unwrap().unwrap();
    assert_eq!(
        (end.status, end.error_code.as_deref()),
        (Status::Completed, CLOSED)
    );
    assert!(end.game.is_none());
    env.assert_clean().await;
}

/// Отсчёт прошлого лаунчера не продолжается, а без окна X11 новый не начинается.
#[tokio::test]
async fn old_countdown_does_not_close_the_game() {
    let env = Env::new().await;
    env.launcher.allow_auto_close();
    let (id, task) = running(&env, &env.request(&env.profile)).await;
    task.abort();
    let _ = task.await;
    let old = er_storage::Closing {
        state: CloseState::Hung,
        at: 1,
    };
    assert!(env.db.move_close(id, None, Some(old)).await.unwrap());
    // Окно не показывает просроченный отсчёт даже на миг, а «Не закрывать» не теряется.
    let mut shown = Vec::new();
    let mut found = env
        .launcher
        .recover(&mut |r| shown.push(r.closing))
        .await
        .unwrap();
    assert_eq!(shown, [None]);
    let Recovered::Active(session) = found.remove(0) else {
        panic!()
    };
    env.launcher.keep_game(id).await.unwrap();
    let (end, _) = env.play(*session).await;
    assert_eq!((end.status, end.error_code), (Status::Completed, None));
    assert_eq!(end.closing.unwrap().state, CloseState::Kept);
}

/// Пока ME3 запускается, человек открыл ту же игру из Steam. Она не становится игрой сессии ни
/// сразу, ни после перезапуска лаунчера.
#[tokio::test]
async fn steam_copy_is_not_adopted_while_starting() {
    let env = Env::new().await;
    env.set("mode", "hang");
    let session = env.start(&env.profile).await.unwrap();
    let id = session.record().id;
    let task = tokio::spawn(async move { session.wait(&mut |_| {}).await });
    until(&env, id, Status::Starting).await;
    let other = stranger(&env, None);
    tokio::time::sleep(TIMING.poll * 5).await;
    let record = env.db.session(id).await.unwrap();
    assert_eq!((record.status, record.game), (Status::Starting, None));
    task.abort();
    let _ = task.await;

    // Восстановление видит только чужую игру.
    assert_eq!(unresolved(env.recover().await), "GAME_RUNNING_UNCONFIRMED");
    assert_eq!(env.db.session(id).await.unwrap().game, None);
    // Просьба закрывает ME3 этой сессии, чужая игра остаётся.
    env.launcher.close_game(id).await.unwrap();
    let me3 = record.launcher.unwrap().pid;
    let Recovered::Active(session) = env.recover().await else {
        panic!()
    };
    let end = session.wait(&mut |_| {}).await.unwrap();
    assert_eq!(end.error_code.as_deref(), Some("GAME_RUNNING_UNCONFIRMED"));
    assert!(!alive(me3) && alive(other.0.id()));
}

#[tokio::test]
async fn me3_of_another_session_is_not_touched() {
    let env = Env::new().await;
    let (id, task) = running(&env, &env.request(&env.profile)).await;
    let profile = env.workspace.profile_dir(env.profile.id);
    let me3 = env.ctl.join("../bin/win64/me3-launcher.exe");
    let same = |session: Option<Uuid>| {
        let mut command = Command::new("/bin/bash");
        command
            .args(["-c", "while :; do sleep 0.05; done"])
            .args([&me3, Path::new("launch")])
            .arg(profile.join("generated/profile.me3"))
            .env("WINEPREFIX", env.runtime.prefix_path.as_ref().unwrap());
        if let Some(session) = session {
            command.env("RUNEKEEPER_SESSION", session.to_string());
        }
        seen(&env, command)
    };
    let others = [same(None), same(Some(Uuid::new_v4()))];
    env.launcher.close_game(id).await.unwrap();
    let end = task.await.unwrap().unwrap();
    assert_eq!(end.error_code.as_deref(), CLOSED);
    assert!(others.iter().all(|other| alive(other.0.id())));
}

/// Proton и контейнер отрывают игру от запустившего её процесса, лаунчер тоже перезапустился.
#[tokio::test]
async fn detached_game_is_still_ours_after_a_restart() {
    let env = Env::new().await;
    let detach = r#"&& exec setsid -f /bin/bash -c 'exec -a "$0" "$@"'"#;
    replace_engine(&env, &FAKE.replace("&& exec -a", detach));
    env.set("mode", "detach");
    let (id, task) = running(&env, &env.request(&env.profile)).await;
    task.abort();
    let _ = task.await;
    let Recovered::Active(session) = env.recover().await else {
        panic!()
    };
    let task = tokio::spawn(async move { session.wait(&mut |_| {}).await });
    env.launcher.close_game(id).await.unwrap();
    let end = task.await.unwrap().unwrap();
    assert_eq!(
        (end.status, end.error_code.as_deref()),
        (Status::Completed, CLOSED)
    );
    assert!(!alive(end.game.unwrap().pid));
}

/// Игра закрылась, внешний me3 вышел, но программа ME3 работает: итога, копии сейва и уборки нет,
/// пока она не закроется. Выход для человека — кнопка в восстановлении.
#[tokio::test]
async fn session_does_not_finish_while_me3_is_alive() {
    let (env, req) = pair().await;
    with_wine_part(&env);
    let (id, task) = running(&env, &req).await;
    env.stop();
    let end = task.await.unwrap().unwrap();
    assert_eq!(
        (end.status, end.error_code.as_deref(), end.backup_after),
        (
            Status::RecoveryRequired,
            Some("LAUNCHER_STILL_RUNNING"),
            None
        )
    );
    assert!(env.game.game_root.join(DLL).exists() && alive(part_pid(&env)));
    env.launcher.close_game(id).await.unwrap();
    let Recovered::Active(session) = env.recover().await else {
        panic!()
    };
    let end = session.wait(&mut |_| {}).await.unwrap();
    assert_eq!(
        (end.status, end.error_code.as_deref()),
        (Status::Completed, CLOSED)
    );
    assert!(end.backup_after.is_some());
    assert!(!env.game.game_root.join(DLL).exists() && !alive(part_pid(&env)));
}

/// Лаунчер перезапустился, когда игра уже закрылась по просьбе, а ME3 ещё нет.
#[tokio::test]
async fn restart_between_the_game_and_me3_keeps_closing() {
    let env = Env::new().await;
    with_wine_part(&env);
    let (id, task) = running(&env, &env.request(&env.profile)).await;
    let part = part_pid(&env);
    task.abort();
    let _ = task.await;
    env.stop();
    env.wait_for(GameProcessState::NotRunning);
    assert!(env.db.request_close(id).await.unwrap() && alive(part));
    let Recovered::Active(session) = env.recover().await else {
        panic!()
    };
    let end = session.wait(&mut |_| {}).await.unwrap();
    assert_eq!(
        (end.status, end.error_code.as_deref()),
        (Status::Completed, CLOSED)
    );
    assert!(!alive(part));
}
