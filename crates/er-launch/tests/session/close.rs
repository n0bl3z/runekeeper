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

/// Посторонний процесс, который выглядит как игра из той же папки, но работает в другом prefix.
fn stranger(env: &Env) -> ChildGuard {
    let child = Command::new("/bin/bash")
        .arg0(format!("Z:{}", env.game.exe_path.display()))
        .args(["-c", "while :; do sleep 0.05; done"])
        .current_dir(&env.game.game_root)
        .env("WINEPREFIX", env.fx.root.join("other"))
        .spawn()
        .unwrap();
    env.set(&format!("pids/{}", child.id()), "");
    ChildGuard(child)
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
async fn game_in_another_prefix_is_not_touched() {
    let env = Env::new().await;
    let (id, task) = running(&env, &env.request(&env.profile)).await;
    let other = stranger(&env);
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
    assert_eq!(unresolved(env.recover().await), "GAME_RUNNING_UNCONFIRMED");
    assert!(other.0.try_wait().unwrap().is_none());
    assert_eq!(env.game_state(), GameProcessState::Running);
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
    let (id, task) = running(&env, &env.request(&env.vanilla)).await;
    let steam = env.db.session(id).await.unwrap().launcher.unwrap().pid;
    env.launcher.close_game(id).await.unwrap();
    let end = task.await.unwrap().unwrap();
    assert_eq!(end.error_code.as_deref(), CLOSED);
    assert!(alive(steam));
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
    let Recovered::Active(session) = env.recover().await else {
        panic!()
    };
    let (end, _) = env.play(*session).await;
    assert_eq!((end.status, end.error_code), (Status::Completed, None));
    assert_eq!(end.closing, None);
}
