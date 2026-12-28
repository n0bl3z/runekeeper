//! B05, часть 2: запуск, наблюдение и восстановление. Настоящих игры, Steam и ME3 здесь нет:
//! их заменяет скрипт во временной папке, который показывает в /proc имя `eldenring.exe`.
#![cfg(target_os = "linux")]

#[path = "session/c04_review.rs"]
mod c04_review;
#[path = "session/close.rs"]
mod close;
#[path = "../../er-platform/tests/common/mod.rs"]
mod platform;
#[path = "session/proxy.rs"]
mod proxy;
#[path = "session/safe_mode.rs"]
mod safe_mode;

use std::{
    fs,
    os::unix::{
        fs::{PermissionsExt, symlink},
        process::CommandExt,
    },
    path::{Path, PathBuf},
    process::{Child, Command},
    sync::{Arc, OnceLock},
    time::{Duration, Instant},
};

use er_core::*;
use er_launch::{
    Action, LaunchRequest, Launcher, Preflight, ProcessSource, Recovered, SessionPlan, Timing,
    saves::{GameProcessChecker, GameProcessState, SaveLocation, SaveManager},
};
use er_platform::{Discovery, refresh};
use er_storage::{
    Locations, SaveOrigin, SessionRecord, SessionStatus as Status, Storage, Workspace,
};
use serde_json::json;
use uuid::Uuid;

const STEAM_ID: &str = "76561198000012345";
const ARCHIVE: &str = "0284fe3e7b223f3f8d7cfbd6011915f3916375e94f417dc266613a10adcfba17";
const TIMING: Timing = Timing {
    poll: Duration::from_millis(20),
    settle: Duration::from_millis(150),
    start_timeout: Duration::from_secs(2),
    close_grace: Duration::from_millis(400),
    hang_after: Duration::from_millis(300),
    hang_countdown: Duration::from_millis(300),
};

/// Изолированный список PID одного теста: видит только процессы, записанные в его `ctl/pids`.
#[derive(Debug)]
struct PidDir(PathBuf);

impl ProcessSource for PidDir {
    fn pids(&self) -> std::io::Result<Vec<u32>> {
        let entries = match fs::read_dir(&self.0) {
            Ok(entries) => entries,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(e),
        };
        Ok(entries
            .flatten()
            .filter_map(|entry| entry.file_name().to_str()?.parse().ok())
            .collect())
    }
}

/// Играет роль `me3` и `steam.sh`. Поведение задают файлы в папке `ctl`.
const FAKE: &str = r#"#!/bin/bash
dir="$(dirname "$0")"
ctl="$dir/../ctl"; [ -d "$ctl" ] || ctl="$dir/ctl"
if [ "$1" = --version ]; then cat "$ctl/version"; exit 0; fi
mkdir -p "$ctl/pids"
: > "$ctl/pids/$$"
printf '%s\n' "$@" > "$ctl/argv"
echo "папка $PWD, аккаунт 76561198000012345"
mode="$(cat "$ctl/mode")"
case "$mode" in
  fail) echo "ошибка" >&2; exit 3 ;;
  script) echo "Fatal Python error: Failed to import encodings module" >&2; exit 1 ;;
  exception) printf '\033]0;title\007\033[31m01ac:err:seh:NtRaiseException Unhandled exception code c0000409 flags 1\033[0m\n' >&2 ;;
  silent) exit 0 ;;
  hang) for ((i = 0; i < 1500; i++)); do [ -e "$ctl/stop" ] && exit 0; sleep 0.02; done; exit 0 ;;
esac
exe="$(cat "$ctl/exe")"
( cd "$(dirname "$exe")" && exec -a "Z:${exe//\//\\}" /bin/bash "$ctl/game.sh" "$ctl" ) &
: > "$ctl/pids/$!"
[ "$mode" = detach ] && exit 0
wait $!
"#;
const GAME: &str = r#"
: > "$1/pids/$$"
for ((i = 0; i < 1500; i++)); do [ -e "$1/stop" ] && break; sleep 0.02; done
[ -s "$1/save" ] && printf 'PROGRESS' > "$(cat "$1/save")"
exit "$(cat "$1/code")"
"#;

/// Скрипт пишется один раз до первого запуска: иначе параллельный fork дал бы ETXTBSY.
fn fake() -> &'static Path {
    static FILE: OnceLock<PathBuf> = OnceLock::new();
    FILE.get_or_init(|| {
        let path = Path::new(env!("CARGO_TARGET_TMPDIR")).join("fake-me3");
        // Часть тестов запускает этот же файл ещё раз: готовый скрипт могут исполнять соседи.
        if !fs::read(&path).is_ok_and(|old| old == FAKE.as_bytes()) {
            fs::write(&path, FAKE).unwrap();
            fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        }
        path
    })
}

struct Env {
    fx: platform::Fixture,
    workspace: Workspace,
    db: Storage,
    found: Discovery,
    launcher: Launcher,
    game: GameInstallation,
    runtime: Runtime,
    profile: Profile,
    vanilla: Profile,
    account: String,
    saves: PathBuf,
    ctl: PathBuf,
}

fn workspace(root: &Path) -> Workspace {
    Workspace::open(Locations {
        data: root.join("Данные"),
        config: root.join("config"),
        cache: root.join("cache"),
        library: root.join("Данные"),
    })
    .unwrap()
}

impl Env {
    async fn new() -> Self {
        let fx = platform::Fixture::new();
        let steam = fx.steam();
        platform::steam(&steam, &[&steam]);
        let root = platform::game(&steam);
        platform::proton(&steam.join("steamapps/common/Proton 11.0"), "proton-11.0-3");
        let prefix = platform::prefix(&steam, "1245620", true);
        let saves = prefix
            .join("drive_c/users/steamuser/AppData/Roaming/EldenRing")
            .join(STEAM_ID);
        platform::write(saves.join("ER0000.sl2"), "VANILLA");

        let workspace = workspace(&fx.root);
        let db = Storage::open(&workspace.db_path()).await.unwrap();
        let engine = EngineVersion {
            id: Uuid::new_v4(),
            engine: "me3".into(),
            version: "0.14.0".into(),
            target: "linux-amd64".into(),
            artifact_hash: ARCHIVE.parse().unwrap(),
            path: workspace.tools_dir().join("me3"),
            status: EngineStatus::Installed,
        };
        for name in ["me3.exe", "me3-launcher.exe", "me3_mod_host.dll"] {
            platform::write(engine.path.join("bin/win64").join(name), "");
        }
        symlink(fake(), engine.path.join("bin/me3")).unwrap();
        symlink(fake(), steam.join("steam.sh")).unwrap();
        let ctl = engine.path.join("ctl");
        for (name, text) in [
            ("version", "me3 0.14.0"),
            ("mode", "normal"),
            ("code", "0"),
            ("exe", root.join("eldenring.exe").to_str().unwrap()),
            ("game.sh", GAME),
        ] {
            platform::write(ctl.join(name), text);
        }
        symlink(&ctl, steam.join("ctl")).unwrap();
        fs::create_dir_all(ctl.join("pids")).unwrap();

        let found = refresh(&db, fx.sources()).await.unwrap();
        let game = found.installations[0].installation.clone();
        let runtime = found.runners[0].runtime(Some(&found.prefixes[0])).unwrap();
        db.save_runtime(&runtime).await.unwrap();
        db.save_engine_version(&engine).await.unwrap();
        let mut profile = Profile::new("Сборка", game.id, runtime.id, ProfileMode::Modded);
        profile.engine_version_id = Some(engine.id);
        db.save_profile(&profile).await.unwrap();
        let vanilla = Profile::new("Ваниль", game.id, runtime.id, ProfileMode::Vanilla);
        db.save_profile(&vanilla).await.unwrap();
        let launcher = Launcher::with_timing(workspace.clone(), db.clone(), TIMING)
            .with_process_source(Arc::new(PidDir(ctl.join("pids"))));
        let account = SaveManager::new(&workspace, &db, launcher.game_guard())
            .discover(&SaveLocation::Prefix(prefix))
            .unwrap()
            .candidates[0]
            .account_ref
            .to_string();
        Self {
            fx,
            workspace,
            db,
            found,
            launcher,
            game,
            runtime,
            profile,
            vanilla,
            account,
            saves,
            ctl,
        }
    }

    fn request(&self, profile: &Profile) -> LaunchRequest {
        LaunchRequest {
            profile_id: profile.id,
            account_ref: Some(self.account.clone()),
            confirm_first_copy: true,
            ..Default::default()
        }
    }

    fn set(&self, name: &str, text: &str) {
        fs::write(self.ctl.join(name), text).unwrap();
    }

    fn own_save(&self) -> PathBuf {
        self.saves
            .join(format!("rk-{}.sl2", self.profile.id.simple()))
    }

    async fn check(&self, profile: &Profile) -> Preflight {
        self.launcher
            .preflight(&self.found, &self.request(profile))
            .await
            .unwrap()
    }

    async fn plan(&self, profile: &Profile) -> SessionPlan {
        let result = self.check(profile).await;
        result.plan.unwrap_or_else(|| panic!("{:?}", result.checks))
    }

    async fn blockers(&self, request: &LaunchRequest) -> Vec<&'static str> {
        let result = self.launcher.preflight(&self.found, request).await.unwrap();
        assert!(result.plan.is_none());
        result
            .checks
            .iter()
            .filter(|c| c.issue.error.severity == Severity::Blocker)
            .inspect(|c| assert!(!c.actions.is_empty(), "{:?}", c.issue.error.code))
            .map(|c| c.issue.error.code)
            .collect()
    }

    async fn start(&self, profile: &Profile) -> Result<er_launch::Session> {
        self.launcher
            .start(&self.found, &self.request(profile), &mut |_| {})
            .await
    }

    /// Ждёт, пока сессия увидит игру, закрывает её и возвращает итог и пройденные состояния.
    async fn play(&self, session: er_launch::Session) -> (SessionRecord, Vec<Status>) {
        let _ = fs::remove_file(self.ctl.join("stop"));
        let task = tokio::spawn(async move {
            let mut states = Vec::new();
            let end = session.wait(&mut |s| states.push(s.status)).await.unwrap();
            (end, states)
        });
        let deadline = Instant::now() + Duration::from_secs(10);
        while self.db.unfinished_sessions().await.unwrap()[0].status != Status::Running {
            assert!(Instant::now() < deadline, "сессия не увидела игру");
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        self.stop();
        let ended = task.await.unwrap();
        // Иначе следующая поддельная игра закроется раньше, чем её заметят.
        let _ = fs::remove_file(self.ctl.join("stop"));
        ended
    }

    /// Закрывает поддельную игру.
    fn stop(&self) {
        self.set("stop", "");
    }

    fn restart(&self) {
        let _ = fs::remove_file(self.ctl.join("stop"));
    }

    fn game_state(&self) -> GameProcessState {
        // Пока жив `Session`, ответ `Running` относится к сессии, а не к процессу.
        self.launcher
            .game_guard()
            .check_game_process(&self.game)
            .unwrap()
    }

    fn wait_for(&self, state: GameProcessState) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while self.game_state() != state {
            assert!(Instant::now() < deadline, "не дождались {state:?}");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    async fn recover(&self) -> Recovered {
        let mut all = self.launcher.recover(&mut |_| {}).await.unwrap();
        assert_eq!(all.len(), 1);
        all.pop().unwrap()
    }

    /// Восстановление ничего не нашло, обе кнопки запуска снова доступны.
    async fn assert_clean(&self) {
        assert!(self.launcher.recover(&mut |_| {}).await.unwrap().is_empty());
        self.plan(&self.profile).await;
        self.plan(&self.vanilla).await;
        assert_eq!(fs::read(self.saves.join("ER0000.sl2")).unwrap(), b"VANILLA");
        let journal = self.workspace.locations().data.join("transactions");
        assert_eq!(fs::read_dir(journal).unwrap().count(), 0);
    }
}

impl Drop for Env {
    fn drop(&mut self) {
        // Не оставляем поддельную игру, даже если тест упал.
        let _ = fs::write(self.ctl.join("stop"), "");
        let deadline = Instant::now() + Duration::from_secs(3);
        while self.launcher.game_guard().check_game_process(&self.game)
            == Ok(GameProcessState::Running)
            && Instant::now() < deadline
        {
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

fn finished(result: Recovered) -> SessionRecord {
    match result {
        Recovered::Finished(record) => record,
        other => panic!("{other:?}"),
    }
}

fn unresolved(result: Recovered) -> &'static str {
    match result {
        Recovered::Unresolved(record, e) => {
            assert_eq!(record.status, Status::RecoveryRequired);
            e.code
        }
        other => panic!("{other:?}"),
    }
}

#[tokio::test]
async fn normal_cycle_keeps_the_vanilla_save() {
    let env = Env::new().await;
    let plan = env.plan(&env.profile).await;
    assert!(plan.copies_vanilla_save && plan.backs_up_save);
    // Проверка ничего не пишет.
    assert!(!env.own_save().exists());
    assert!(!plan.cwd.exists());

    env.set("save", env.own_save().to_str().unwrap());
    let mut states = Vec::new();
    let session = env
        .launcher
        .start(&env.found, &env.request(&env.profile), &mut |s| {
            states.push(s.status)
        })
        .await
        .unwrap();
    let (first, rest) = env.play(session).await;
    states.extend(rest);
    states.dedup();
    assert_eq!(
        states,
        [
            Status::Preflight,
            Status::PlanReady,
            Status::Preparing,
            Status::Starting,
            Status::Running,
            Status::Cleaning,
            Status::Completed
        ]
    );
    assert_eq!(
        (first.error_code.as_deref(), first.exit_code),
        (None, Some(0))
    );
    assert_eq!(env.db.session(first.id).await.unwrap(), first);

    // ME3 получил ровно показанный план.
    let argv = fs::read_to_string(env.ctl.join("argv")).unwrap();
    assert_eq!(argv.lines().collect::<Vec<_>>(), plan.argv);
    let (path, text) = plan.generated_profile.unwrap();
    assert_eq!(fs::read_to_string(path).unwrap(), text);

    // До игры — копия обычного сейва, после — отдельного с новым прогрессом.
    let before = env
        .db
        .save_backup_by_id(first.backup_before.unwrap())
        .await
        .unwrap();
    assert_eq!(before.source_kind, SaveOrigin::Vanilla);
    assert_eq!(fs::read(before.path).unwrap(), b"VANILLA");
    let after = env
        .db
        .save_backup_by_id(first.backup_after.unwrap())
        .await
        .unwrap();
    assert_eq!(fs::read(after.path).unwrap(), b"PROGRESS");
    assert_eq!(fs::read(env.own_save()).unwrap(), b"PROGRESS");
    env.assert_clean().await;

    // Журнал есть, личных данных в нём нет.
    let log = env.workspace.locations().data.join("logs");
    let log = fs::read_to_string(log.join(format!("session-{}.jsonl", first.id))).unwrap();
    assert!(
        log.contains("<data>") && log.contains(&env.account),
        "{log}"
    );
    assert!(!log.contains(STEAM_ID) && !log.contains(env.fx.root.to_str().unwrap()));

    // Второй запуск без изменений не плодит копии и снапшоты.
    env.set("save", "");
    env.restart();
    let (second, _) = env.play(env.start(&env.profile).await.unwrap()).await;
    assert_eq!(second.status, Status::Completed);
    assert_eq!(second.backup_before, first.backup_after);
    assert_eq!(second.backup_after, first.backup_after);
    assert_eq!(second.snapshot_id, first.snapshot_id);
}

/// Выход лаунчера ME3 — это ещё не выход игры.
#[tokio::test]
async fn launcher_exit_is_not_game_exit() {
    let env = Env::new().await;
    env.set("mode", "detach");
    let session = env.start(&env.profile).await.unwrap();
    let task = tokio::spawn(async move {
        let mut last = None;
        let result = session.wait(&mut |s| last = Some(s.status)).await;
        (result, last)
    });
    env.wait_for(GameProcessState::Running);
    tokio::time::sleep(TIMING.settle * 6).await;
    assert!(!task.is_finished());
    assert_eq!(
        env.db.unfinished_sessions().await.unwrap()[0].status,
        Status::Running
    );
    env.stop();
    let (result, last) = task.await.unwrap();
    assert_eq!(result.unwrap().status, Status::Completed);
    assert_eq!(last, Some(Status::Completed));
    env.assert_clean().await;
}

#[tokio::test]
async fn wine_checks_windows_hash_and_never_uses_steam_save_or_runs_runner_during_preflight() {
    let env = Env::new().await;
    let root = &env.fx.root;
    let runner = root.join("wine");
    let prefix = root.join("custom prefix");
    platform::write(&runner, "#!/bin/sh\ntouch \"$WINEPREFIX/started\"\n");
    fs::set_permissions(&runner, fs::Permissions::from_mode(0o700)).unwrap();
    platform::write(prefix.join("system.reg"), "#arch=win64\n");
    platform::write(prefix.join("user.reg"), "");
    // Даже одноимённый пользователь с таким же аккаунтом не должен унаследовать выбор Steam.
    platform::write(
        prefix
            .join("drive_c/users/steamuser/AppData/Roaming/EldenRing")
            .join(STEAM_ID)
            .join("ER0000.sl2"),
        "OTHER",
    );
    fs::create_dir_all(prefix.join("dosdevices")).unwrap();
    symlink("../drive_c", prefix.join("dosdevices/c:")).unwrap();
    symlink("/", prefix.join("dosdevices/z:")).unwrap();
    let rt = er_platform::wine_runner(&runner)
        .unwrap()
        .runtime(Some(&er_platform::wine_prefix(&prefix).unwrap()))
        .unwrap();
    env.db.save_runtime(&rt).await.unwrap();
    env.db
        .edit_profile(env.profile.id, |p| {
            p.runtime_id = rt.id;
            Ok(())
        })
        .await
        .unwrap();
    let check = env.check(&env.profile).await;
    let codes = check
        .checks
        .iter()
        .map(|c| c.issue.error.code)
        .collect::<Vec<_>>();
    assert!(codes.contains(&"ENGINE_DAMAGED"), "{codes:?}");
    assert!(codes.contains(&"ACCOUNT_NOT_FOUND"), "{codes:?}");
    assert!(!codes.contains(&"STEAM_NOT_RUNNING"));
    assert!(!codes.contains(&"LAUNCH_NOT_SUPPORTED"));
    assert!(check.plan.is_none());
    assert!(!prefix.join("started").exists());
    assert!(!env.own_save().exists());
}

#[tokio::test]
async fn wine_exception_wins_over_launcher_zero_without_skipping_backup() {
    let env = Env::new().await;
    env.set("mode", "exception");
    env.set("save", env.own_save().to_str().unwrap());
    let session = env.start(&env.profile).await.unwrap();
    let (end, _) = env.play(session).await;
    assert_eq!(end.status, Status::Failed);
    assert_eq!(end.error_code.as_deref(), Some("WINE_UNHANDLED_EXCEPTION"));
    assert_eq!(end.exit_code, Some(0));
    assert!(end.backup_after.is_some());
    let log = fs::read_to_string(
        env.workspace
            .locations()
            .data
            .join(format!("logs/session-{}.jsonl", end.id)),
    )
    .unwrap();
    assert!(log.contains("c0000409") && !log.contains("title"));
    assert!(log.contains("game_exit"));
}

#[tokio::test]
async fn start_failures_are_explained() {
    let env = Env::new().await;
    for (mode, code, exit) in [
        ("fail", "LAUNCHER_FAILED", 3),
        ("script", "RUNNER_SCRIPT_FAILED", 1),
        ("silent", "GAME_NOT_STARTED", 0),
    ] {
        env.set("mode", mode);
        let session = env.start(&env.profile).await.unwrap();
        let end = session.wait(&mut |_| {}).await.unwrap();
        assert_eq!(end.status, Status::Failed);
        assert_eq!(end.error_code.as_deref(), Some(code));
        assert_eq!(end.exit_code, Some(exit));
        env.assert_clean().await;
    }

    // ME3 завис: неизвестно, появится ли игра. До выяснения не запускается ничего.
    env.set("mode", "hang");
    let session = env.start(&env.profile).await.unwrap();
    let end = session.wait(&mut |_| {}).await.unwrap();
    assert_eq!(end.status, Status::RecoveryRequired);
    assert_eq!(end.error_code.as_deref(), Some("GAME_START_TIMEOUT"));
    for profile in [&env.profile, &env.vanilla] {
        assert_eq!(
            env.start(profile).await.unwrap_err().code,
            "SESSION_UNFINISHED"
        );
        assert_eq!(
            env.blockers(&env.request(profile)).await,
            ["SESSION_UNFINISHED"]
        );
    }
    // Возраст запуска хранится в целых секундах.
    tokio::time::sleep(Duration::from_millis(1100)).await;
    assert_eq!(unresolved(env.recover().await), "GAME_START_TIMEOUT");
    env.stop();
    tokio::time::sleep(Duration::from_millis(200)).await;
    let end = finished(env.recover().await);
    assert_eq!(end.status, Status::Failed);
    env.assert_clean().await;
}

#[tokio::test]
async fn crashed_game_still_gets_a_backup() {
    let env = Env::new().await;
    env.set("code", "139");
    env.set("save", env.own_save().to_str().unwrap());
    let (end, _) = env.play(env.start(&env.profile).await.unwrap()).await;
    assert_eq!(end.status, Status::Failed);
    assert_eq!(end.error_code.as_deref(), Some("GAME_CRASHED"));
    assert_eq!(end.exit_code, Some(139));
    let copy = env
        .db
        .save_backup_by_id(end.backup_after.unwrap())
        .await
        .unwrap();
    assert_eq!(fs::read(copy.path).unwrap(), b"PROGRESS");
    env.assert_clean().await;
}

#[tokio::test]
async fn second_launch_and_save_changes_are_refused() {
    let env = Env::new().await;
    let session = env.start(&env.profile).await.unwrap();
    // Процесса игры может ещё не быть, но подменять сейв уже нельзя.
    assert_eq!(env.game_state(), GameProcessState::Running);
    for profile in [&env.profile, &env.vanilla] {
        assert_eq!(env.start(profile).await.unwrap_err().code, "SESSION_ACTIVE");
        assert_eq!(
            env.blockers(&env.request(profile)).await[0],
            "SESSION_ACTIVE"
        );
    }
    assert!(matches!(env.recover().await, Recovered::Busy(_)));
    let saves = SaveManager::new(&env.workspace, &env.db, env.launcher.game_guard());
    let account = saves
        .discover(&SaveLocation::from_runtime(&env.runtime, None).unwrap())
        .unwrap()
        .candidates
        .remove(0);
    let refused = saves
        .backup(&env.game, &env.profile, &account, false, None)
        .await;
    assert_eq!(refused.unwrap_err().code, "GAME_RUNNING");
    assert_eq!(
        env.db
            .edit_profile(env.profile.id, |p| {
                p.name = "Новое".into();
                Ok(())
            })
            .await
            .unwrap_err()
            .code,
        "PROFILE_IN_SESSION"
    );

    // Лаунчер бросил сессию, игра работает: обычная проверка видит процесс.
    drop(session);
    env.wait_for(GameProcessState::Running);
    let blockers = env.blockers(&env.request(&env.vanilla)).await;
    assert_eq!(blockers[0], "SESSION_UNFINISHED");
    let Recovered::Active(session) = env.recover().await else {
        panic!("игра работает");
    };
    assert_eq!(env.play(*session).await.0.status, Status::Completed);
    env.assert_clean().await;
}

/// Игру запустили не через лаунчер.
#[tokio::test]
async fn game_started_elsewhere_blocks_launch() {
    let env = Env::new().await;
    let mut outside = outside_game(&env);
    env.wait_for(GameProcessState::Running);
    assert_eq!(
        env.blockers(&env.request(&env.profile)).await,
        ["GAME_RUNNING"]
    );
    assert_eq!(
        env.start(&env.profile).await.unwrap_err().code,
        "GAME_RUNNING"
    );
    env.stop();
    outside.wait().unwrap();
    // Неудачная проверка не оставила незавершённой сессии.
    env.assert_clean().await;
}

fn outside_game(env: &Env) -> Child {
    Command::new(env.ctl.join("../bin/me3"))
        .args(["launch"])
        .stdout(std::process::Stdio::null())
        .spawn()
        .unwrap()
}

/// Настоящее падение: отдельный процесс вызывает `abort` сразу после записи состояния.
#[tokio::test]
#[ignore = "вспомогательный процесс для crash_at_every_state"]
async fn crash_helper() {
    let Ok(root) = std::env::var("RK_ROOT").map(PathBuf::from) else {
        return;
    };
    let (point, count) = (
        std::env::var("RK_POINT").unwrap(),
        std::env::var("RK_COUNT").unwrap().parse::<u32>().unwrap(),
    );
    let request: LaunchRequest =
        serde_json::from_str(&std::env::var("RK_REQUEST").unwrap()).unwrap();
    let workspace = workspace(&root);
    let db = Storage::open(&workspace.db_path()).await.unwrap();
    let home = root.join("Дом игрока");
    let sources = er_platform::Sources::linux(&home, &home.join(".local/share"));
    let found = refresh(&db, sources).await.unwrap();
    let pids = workspace.tools_dir().join("me3/ctl/pids");
    let launcher =
        Launcher::with_timing(workspace, db, TIMING).with_process_source(Arc::new(PidDir(pids)));
    let mut seen = 0;
    let mut observe = |s: &SessionRecord| {
        if s.status.as_str() == point {
            seen += 1;
            if seen == count {
                std::process::abort();
            }
        }
    };
    let session = launcher
        .start(&found, &request, &mut observe)
        .await
        .unwrap();
    let _ = session.wait(&mut observe).await;
    unreachable!("лаунчер должен был упасть");
}

fn crash(env: &Env, point: &str, count: u32) {
    crash_with(env, env.profile.id, point, count);
}

fn crash_with(env: &Env, profile_id: Uuid, point: &str, count: u32) {
    let request = json!({
        "profileId": profile_id, "accountRef": env.account, "confirmFirstCopy": true,
    });
    let status = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "crash_helper", "--ignored"])
        .env("RK_ROOT", &env.fx.root)
        .env("RK_POINT", point)
        .env("RK_COUNT", count.to_string())
        .env("RK_REQUEST", request.to_string())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .unwrap();
    assert_eq!(
        std::os::unix::process::ExitStatusExt::signal(&status),
        Some(6),
        "{point}: лаунчер не упал"
    );
}

#[tokio::test]
async fn crash_before_the_process_starts() {
    for (point, count) in [
        ("preflight", 1),
        ("plan_ready", 1),
        ("preparing", 1),
        // Копия сейва уже сделана, отдельного сейва ещё нет.
        ("preparing", 2),
    ] {
        let env = Env::new().await;
        crash(&env, point, count);
        assert_eq!(
            env.start(&env.vanilla).await.unwrap_err().code,
            "SESSION_UNFINISHED",
            "{point}"
        );
        let end = finished(env.recover().await);
        assert_eq!(end.status, Status::Failed);
        assert_eq!(end.error_code.as_deref(), Some("INTERRUPTED"));
        assert!(!env.ctl.join("argv").exists(), "{point}: запуска не было");
        env.assert_clean().await;
    }
}

#[tokio::test]
async fn crash_around_the_process_start() {
    // Состояние записано, процесс ещё не создан: снаружи это не отличить от запуска через Steam.
    let env = Env::new().await;
    crash(&env, "starting", 1);
    assert_eq!(unresolved(env.recover().await), "LAUNCH_UNCONFIRMED");
    assert_eq!(
        env.blockers(&env.request(&env.vanilla)).await,
        ["SESSION_UNFINISHED"]
    );
    tokio::time::sleep(TIMING.start_timeout + Duration::from_millis(1100)).await;
    let end = finished(env.recover().await);
    assert_eq!(end.status, Status::Failed);
    env.assert_clean().await;
    drop(env);

    // Процесс создан, игра появляется уже без лаунчера.
    let env = Env::new().await;
    crash(&env, "starting", 2);
    env.wait_for(GameProcessState::Running);
    resume_and_close(&env).await;
}

async fn resume_and_close(env: &Env) {
    env.set("save", env.own_save().to_str().unwrap());
    let Recovered::Active(session) = env.recover().await else {
        panic!("игра работает");
    };
    assert_eq!(session.record().status, Status::Running);
    // Пока игра работает, повторное восстановление ничего не трогает.
    assert!(matches!(env.recover().await, Recovered::Busy(_)));
    env.stop();
    let end = session.wait(&mut |_| {}).await.unwrap();
    assert_eq!(end.status, Status::Completed);
    let copy = env
        .db
        .save_backup_by_id(end.backup_after.unwrap())
        .await
        .unwrap();
    assert_eq!(fs::read(copy.path).unwrap(), b"PROGRESS");
    env.assert_clean().await;
}

#[tokio::test]
async fn crash_while_the_game_runs() {
    let env = Env::new().await;
    crash(&env, "running", 1);
    env.wait_for(GameProcessState::Running);
    resume_and_close(&env).await;
    drop(env);

    // Игру закрыли до перезапуска лаунчера.
    let env = Env::new().await;
    crash(&env, "running", 1);
    env.stop();
    env.wait_for(GameProcessState::NotRunning);
    let end = finished(env.recover().await);
    assert_eq!(end.status, Status::Completed);
    assert!(end.backup_after.is_some());
    env.assert_clean().await;
}

#[tokio::test]
async fn crash_while_cleaning_and_repeated_recovery() {
    let env = Env::new().await;
    env.set("save", env.own_save().to_str().unwrap());
    // Игра закроется сама, как только лаунчер её увидит.
    let ctl = env.ctl.clone();
    let closer = std::thread::spawn(move || {
        while !ctl.join("argv").exists() {
            std::thread::sleep(Duration::from_millis(10));
        }
        std::thread::sleep(Duration::from_millis(500));
        fs::write(ctl.join("stop"), "").unwrap();
    });
    crash(&env, "cleaning", 1);
    closer.join().unwrap();

    // Завершить нельзя: рядом с сейвом файл незаконченной синхронизации.
    let marker = env.saves.join("upload.tmp");
    fs::write(&marker, "").unwrap();
    for _ in 0..2 {
        assert_eq!(unresolved(env.recover().await), "RECOVERY_REQUIRED");
        let left = &env.db.unfinished_sessions().await.unwrap()[0];
        assert_eq!(left.error_code.as_deref(), Some("EXTERNAL_SYNC_CONFLICT"));
    }
    assert_eq!(
        env.start(&env.vanilla).await.unwrap_err().code,
        "SESSION_UNFINISHED"
    );
    fs::remove_file(marker).unwrap();
    let end = finished(env.recover().await);
    assert_eq!(end.status, Status::Completed);
    let copy = env
        .db
        .save_backup_by_id(end.backup_after.unwrap())
        .await
        .unwrap();
    assert_eq!(fs::read(copy.path).unwrap(), b"PROGRESS");
    env.assert_clean().await;
}

/// Prefix удалён, поэтому обычное восстановление невозможно. Выйти можно только явно.
#[tokio::test]
async fn hopeless_session_can_be_dismissed() {
    let env = Env::new().await;
    crash(&env, "running", 1);
    let id = env.db.unfinished_sessions().await.unwrap()[0].id;
    let running = env.launcher.dismiss(id, &mut |_| {}).await;
    assert_eq!(running.unwrap_err().code, "GAME_RUNNING");
    env.stop();
    env.wait_for(GameProcessState::NotRunning);
    let hidden = env.saves.with_file_name("унесён");
    fs::rename(&env.saves, &hidden).unwrap();
    assert_eq!(unresolved(env.recover().await), "RECOVERY_REQUIRED");
    // Поддельный ME3 завершается сразу вслед за игрой, но не мгновенно.
    tokio::time::sleep(Duration::from_millis(200)).await;
    for _ in 0..2 {
        let end = env.launcher.dismiss(id, &mut |_| {}).await.unwrap();
        assert_eq!(end.error_code.as_deref(), Some("DISMISSED"));
    }
    fs::rename(hidden, &env.saves).unwrap();
    env.assert_clean().await;
}

/// PID из журнала мёртв, но игра работает: это другая игра, её сейв трогать нельзя.
#[tokio::test]
async fn another_game_after_a_crash_is_ambiguous() {
    let env = Env::new().await;
    crash(&env, "running", 1);
    env.stop();
    env.wait_for(GameProcessState::NotRunning);
    let other = close::stranger(&env, env.runtime.prefix_path.clone());
    assert_eq!(unresolved(env.recover().await), "GAME_RUNNING_UNCONFIRMED");
    drop(other);
    env.wait_for(GameProcessState::NotRunning);
    assert_eq!(finished(env.recover().await).status, Status::Completed);
    env.assert_clean().await;
}

/// Сценарий, который ME3 не поддерживает, отклоняется до любых записей и запусков.
#[tokio::test]
async fn unsupported_installation_is_refused() {
    let env = Env::new().await;
    let root = env.fx.root.join("Копия");
    platform::game_files(&root);
    let manual = er_platform::add_manual(&env.db, &root).await.unwrap();
    let mut profile = env.profile.clone();
    profile.id = Uuid::new_v4();
    profile.name = "Ручная".into();
    profile.installation_id = manual.installation.id;
    env.db.save_profile(&profile).await.unwrap();
    let mut vanilla = Profile::new(
        "Ручная ваниль",
        manual.installation.id,
        env.runtime.id,
        ProfileMode::Vanilla,
    );
    vanilla.engine_version_id = None;
    env.db.save_profile(&vanilla).await.unwrap();

    // Игра в Steam зарегистрирована, но запускать предлагают другую копию.
    let found = refresh(&env.db, env.fx.sources()).await.unwrap();
    let refused = |found: Discovery, profile: Profile| {
        let (launcher, request) = (env.launcher.clone(), env.request(&profile));
        async move {
            let error = launcher
                .start(&found, &request, &mut |_| {})
                .await
                .unwrap_err();
            error.code
        }
    };
    assert_eq!(
        refused(found.clone(), profile.clone()).await,
        "LAUNCH_NOT_SUPPORTED"
    );
    assert_eq!(
        refused(found, vanilla.clone()).await,
        "LAUNCH_NOT_SUPPORTED"
    );

    // Steam не знает игру вовсе.
    fs::remove_file(env.fx.steam().join("steamapps/appmanifest_1245620.acf")).unwrap();
    fs::remove_dir_all(env.game.game_root.parent().unwrap()).unwrap();
    let found = refresh(&env.db, env.fx.sources()).await.unwrap();
    assert_eq!(
        refused(found.clone(), profile.clone()).await,
        "STEAM_GAME_REQUIRED"
    );
    assert_eq!(refused(found, vanilla).await, "STEAM_GAME_REQUIRED");
    assert!(!env.ctl.join("argv").exists());
    assert!(!env.workspace.profile_dir(profile.id).exists());
    assert!(env.db.save_backups(profile.id).await.unwrap().is_empty());
    assert!(env.db.unfinished_sessions().await.unwrap().is_empty());
}

#[tokio::test]
async fn preflight_reports_every_problem_with_actions() {
    let env = Env::new().await;
    let ok = env.request(&env.profile);
    assert_eq!(
        env.blockers(&LaunchRequest {
            account_ref: None,
            ..ok.clone()
        })
        .await,
        ["ACCOUNT_NOT_SELECTED"]
    );
    assert_eq!(
        env.blockers(&LaunchRequest {
            account_ref: Some("acct-0".into()),
            ..ok.clone()
        })
        .await,
        ["ACCOUNT_NOT_FOUND"]
    );
    let unconfirmed = LaunchRequest {
        confirm_first_copy: false,
        ..ok.clone()
    };
    assert_eq!(
        env.blockers(&unconfirmed).await,
        ["FIRST_COPY_CONFIRMATION"]
    );
    let checks = env
        .launcher
        .preflight(&env.found, &unconfirmed)
        .await
        .unwrap();
    let text = serde_json::to_value(&checks).unwrap();
    assert!(text["checks"].as_array().unwrap().iter().any(|c| {
        c["code"] == "FIRST_COPY_CONFIRMATION" && c["actions"] == json!(["confirm_first_copy"])
    }));

    // Сразу несколько причин: другая версия ME3 и одинокий .bak.
    env.set("version", "me3 0.15.0");
    let lone = env.own_save().with_extension("sl2.bak");
    fs::write(&lone, "ONLY").unwrap();
    assert_eq!(
        env.blockers(&ok).await,
        ["ENGINE_VERSION_MISMATCH", "SAVE_ONLY_BAK"]
    );
    fs::remove_file(lone).unwrap();
    env.set("version", "me3 0.14.0");

    // Мод испорчен после установки.
    let item = Mod {
        classification: Default::default(),
        id: Uuid::new_v4(),
        name: "Мод".into(),
        author: None,
        provider: Provider::Local,
        provider_game: None,
        provider_mod_id: None,
        source_url: None,
        created_at: now(),
    };
    let version = ModVersion {
        id: Uuid::new_v4(),
        mod_id: item.id,
        version_label: "1".into(),
        provider_file_id: None,
        archive_hash: None,
        manifest: json!({}),
        installed_at: now(),
        compatibility: Compatibility::Unknown,
    };
    let file = ModFile {
        original_path: "a".into(),
        managed_path: "package/a".into(),
        content_hash: Sha256::of(b"full"),
        size: 4,
        role: FileRole::Package,
    };
    env.db
        .add_mod_version(Some(&item), &version, &[file])
        .await
        .unwrap();
    let on_disk = env
        .workspace
        .mod_version_dir(item.id, version.id)
        .join("package/a");
    platform::write(&on_disk, "ful");
    env.db
        .edit_profile(env.profile.id, |p| p.add_mod(item.id, version.id, true))
        .await
        .unwrap();
    assert_eq!(env.blockers(&ok).await, ["MOD_FILES_DAMAGED"]);
    platform::write(&on_disk, "full");
    env.plan(&env.profile).await;

    let unknown = env.game.game_root.join("Unknown.Dll");
    fs::write(&unknown, "foreign").unwrap();
    let result = env.check(&env.profile).await;
    assert!(result.plan.is_some());
    assert!(
        result
            .checks
            .iter()
            .any(|c| c.issue.error.code == "GAME_UNKNOWN_DLL"
                && c.issue.error.detail == "Unknown.Dll")
    );
    assert_eq!(
        env.blockers(&env.request(&env.vanilla)).await,
        ["GAME_UNKNOWN_DLL"]
    );
    assert_eq!(fs::read(&unknown).unwrap(), b"foreign");
    fs::remove_file(unknown).unwrap();

    // Посторонняя DLL опасна и для Vanilla.
    let dll = env.game.game_root.join("DInput8.dll");
    fs::write(&dll, "").unwrap();
    for (profile, closed) in [(&env.profile, false), (&env.vanilla, true)] {
        let result = env.check(profile).await;
        let check = result
            .checks
            .iter()
            .find(|c| c.issue.error.code == "GAME_DIR_MODIFIED")
            .unwrap();
        assert_eq!(check.actions, [Action::CleanGameFolder, Action::Retry]);
        assert_eq!(result.plan.is_none(), closed);
    }
    // Чужой файл не удаляется.
    assert!(dll.exists());

    let mut coop = Profile::new(
        "Кооп",
        env.game.id,
        env.runtime.id,
        ProfileMode::SeamlessCoop,
    );
    coop.engine_version_id = env.profile.engine_version_id;
    fs::remove_file(dll).unwrap();
    env.db.save_profile(&coop).await.unwrap();
    assert_eq!(
        env.blockers(&env.request(&coop)).await[0],
        "COOP_LAUNCH_UNSUPPORTED"
    );
}

#[tokio::test]
async fn overhaul_blocked_before_save_copy_or_process_start() {
    let env = Env::new().await;
    let item = Mod {
        classification: Classification {
            content_kind: ContentKind::Overhaul,
            provenance: Some(Provenance {
                source: Evidence::User,
                basis: "Подтверждено".into(),
            }),
        },
        id: Uuid::new_v4(),
        name: "Основа".into(),
        author: None,
        provider: Provider::Local,
        provider_game: None,
        provider_mod_id: None,
        source_url: None,
        created_at: now(),
    };
    let version = ModVersion {
        id: Uuid::new_v4(),
        mod_id: item.id,
        version_label: "1".into(),
        provider_file_id: None,
        archive_hash: None,
        manifest: json!({}),
        installed_at: now(),
        compatibility: Compatibility::Unknown,
    };
    env.db
        .add_mod_version(Some(&item), &version, &[])
        .await
        .unwrap();
    for strategy in [
        LaunchStrategy::Me3Managed,
        LaunchStrategy::Me2ManagedLegacy,
        LaunchStrategy::ImportOnly,
    ] {
        let mut p = Profile::new_overhaul(
            strategy.as_str(),
            env.game.id,
            env.runtime.id,
            &version,
            strategy,
        );
        p.engine_version_id = env.profile.engine_version_id;
        env.db.save_profile(&p).await.unwrap();
        let mut expected = vec!["OVERHAUL_SAVE_ISOLATION_UNVERIFIED"];
        if strategy != LaunchStrategy::Me3Managed {
            expected.push("OVERHAUL_MANAGED_LAUNCH_UNSUPPORTED");
        }
        assert_eq!(env.blockers(&env.request(&p)).await, expected);
        assert_eq!(env.start(&p).await.unwrap_err().code, expected[0]);
        assert!(env.db.snapshots(p.id).await.unwrap().is_empty());
        assert_eq!(fs::read_dir(&env.saves).unwrap().count(), 1);
        assert_eq!(fs::read(env.saves.join("ER0000.sl2")).unwrap(), b"VANILLA");
    }
}

#[tokio::test]
async fn vanilla_goes_through_steam_with_a_backup() {
    let env = Env::new().await;
    env.set("mode", "detach");
    let plan = env.plan(&env.vanilla).await;
    assert_eq!(plan.program, env.fx.steam().join("steam.sh"));
    assert!(plan.generated_profile.is_none() && !plan.copies_vanilla_save);
    let (end, _) = env.play(env.start(&env.vanilla).await.unwrap()).await;
    assert_eq!(end.status, Status::Completed);
    assert_eq!(
        fs::read_to_string(env.ctl.join("argv")).unwrap(),
        "-applaunch\n1245620\n"
    );
    let copy = env
        .db
        .save_backup_by_id(end.backup_before.unwrap())
        .await
        .unwrap();
    assert_eq!(copy.save_name, "ER0000.sl2");
    // Сейв не изменился, вторая копия не нужна.
    assert_eq!(end.backup_after, end.backup_before);
    env.assert_clean().await;
}

#[path = "../../er-storage/tests/common/mod.rs"]
mod records;

#[tokio::test]
async fn versions_preview_update_rollback_and_preflight() {
    use er_launch::VersionChange::*;
    let env = Env::new().await;
    let db = &env.db;
    let launcher = &env.launcher;
    let id = env.profile.id;
    let m = records::new_mod();
    let a = records::version(m.id, "1");
    let b = records::version(m.id, "2");
    let other = records::new_mod();
    let c = records::version(other.id, "1");
    for (item, version, data, path) in [
        (Some(&m), &a, "old", "package/parts/a"),
        (None, &b, "new", "package/parts/a"),
        (Some(&other), &c, "txt", "package/parts/b"),
    ] {
        let mut file = records::file(path);
        file.size = 3;
        file.content_hash = Sha256::of(data.as_bytes());
        platform::write(
            env.workspace
                .mod_version_dir(version.mod_id, version.id)
                .join(path),
            data,
        );
        db.add_mod_version(item, version, &[file]).await.unwrap();
    }
    let original = db
        .edit_profile(id, |p| {
            p.settings = json!({"quality":1});
            p.add_mod(m.id, a.id, true)?;
            p.mods[0].options = json!({"option":1});
            p.add_mod(other.id, c.id, true)
        })
        .await
        .unwrap();
    let copy = db.clone_profile(id, "copy").await.unwrap();
    let save = env.own_save();
    platform::write(&save, "save-1");
    let change = SetVersion {
        mod_id: m.id,
        version_id: b.id,
    };
    db.set_dependencies(
        b.id,
        &[Dependency {
            name: "missing".into(),
            mod_id: None,
            version_label: None,
            version_range: None,
            conditions: vec![],
            relation: Relation::Required,
            evidence: Evidence::Author,
        }],
    )
    .await
    .unwrap();
    let bad = launcher.plan_version_change(id, change).await.unwrap();
    assert_eq!(bad.proposed[0].dependencies.len(), 1);
    assert_eq!(
        launcher.apply_version_change(&bad).await.unwrap_err().code,
        "MISSING_DEPENDENCY"
    );
    db.set_dependencies(b.id, &[]).await.unwrap();
    let plan = launcher.plan_version_change(id, change).await.unwrap();
    assert_eq!(plan.files[0].changed, ["package/parts/a"]);
    assert_eq!(plan.previous[0].label, "1");
    assert_eq!(plan.proposed[0].label, "2");
    // Чужая DLL смене версии не мешает, пропавшая игра — мешает.
    let exe = &env.game.exe_path;
    let away = env.fx.root.join("away.exe");
    fs::rename(exe, &away).unwrap();
    assert_eq!(
        launcher.apply_version_change(&plan).await.unwrap_err().code,
        "GAME_NOT_FOUND"
    );
    fs::rename(away, exe).unwrap();
    fs::write(env.game.game_root.join("dxgi.dll"), "foreign").unwrap();
    let plan = launcher.plan_version_change(id, change).await.unwrap();
    assert!(db.snapshots(id).await.unwrap().is_empty());
    let result = launcher
        .apply_and_preflight(&plan, &env.found, &env.request(&original))
        .await
        .unwrap();
    assert!(result.preflight.unwrap().plan.is_some());
    let snapshot = result.snapshot;
    assert_eq!(snapshot.manifest().unwrap().profile, original);
    assert_eq!(db.profile(id).await.unwrap().mods[0].version_id, b.id);
    assert_eq!(db.profile(copy.id).await.unwrap(), copy);
    assert_eq!(
        launcher.apply_version_change(&plan).await.unwrap_err().code,
        "PROFILE_CHANGED"
    );
    db.edit_profile(id, |p| {
        p.engine_version_id = None;
        p.settings = json!({"quality":3});
        p.mods[0].options = json!({"option":3});
        p.set_enabled(other.id, false)?;
        p.set_load_order(&[other.id, m.id])
    })
    .await
    .unwrap();
    platform::write(&save, "save-2");
    fs::remove_file(
        env.workspace
            .mod_version_dir(m.id, a.id)
            .join("package/parts/a"),
    )
    .unwrap();
    let one = Rollback {
        snapshot_id: snapshot.id,
        mod_id: Some(m.id),
    };
    let plan = launcher.plan_version_change(id, one).await.unwrap();
    assert_eq!(
        launcher.apply_version_change(&plan).await.unwrap_err().code,
        "MOD_FILES_DAMAGED"
    );
    platform::write(
        env.workspace
            .mod_version_dir(m.id, a.id)
            .join("package/parts/a"),
        "old",
    );
    let plan = launcher.plan_version_change(id, one).await.unwrap();
    launcher.apply_version_change(&plan).await.unwrap();
    let partial = db.profile(id).await.unwrap();
    assert_eq!(partial.mods[1], original.mods[0]);
    assert!(!partial.mods[0].enabled);
    assert_eq!(partial.settings["quality"], 3);
    assert!(partial.engine_version_id.is_none());
    let all = Rollback {
        snapshot_id: snapshot.id,
        mod_id: None,
    };
    let plan = launcher.plan_version_change(id, all).await.unwrap();
    launcher.apply_version_change(&plan).await.unwrap();
    assert_eq!(db.profile(id).await.unwrap(), original);
    assert_eq!(fs::read(save).unwrap(), b"save-2");
    assert_eq!(db.snapshots(id).await.unwrap().len(), 3);
    assert!(launcher.plan_version_change(copy.id, all).await.is_err());
}

#[tokio::test]
async fn diagnostic_export_excludes_all_dynamic_data_and_reports_recovery() {
    let env = Env::new().await;
    let db = &env.db;
    let profile = &env.profile;
    let mut request = env.request(profile);
    let secret = "private-token-123";
    request.account_ref = Some(format!("{secret}/{STEAM_ID}"));
    let mut record = SessionRecord {
        id: Uuid::new_v4(),
        profile_id: profile.id,
        installation_id: profile.installation_id,
        status: Status::RecoveryRequired,
        snapshot_id: None,
        started_at: now(),
        launched_at: None,
        ended_at: None,
        error_code: Some("GAME_START_TIMEOUT".into()),
        exit_code: None,
        launcher: None,
        game: None,
        account_ref: Some(secret.into()),
        backup_before: None,
        backup_after: None,
        runtime_id: None,
        closing: None,
    };
    let snapshot = db.create_snapshot(profile.id).await.unwrap();
    let change = er_launch::VersionChange::Rollback {
        snapshot_id: snapshot.id,
        mod_id: None,
    };
    let plan = env
        .launcher
        .plan_version_change(profile.id, change)
        .await
        .unwrap();
    db.add_session(&record).await.unwrap();
    db.update_session(&record).await.unwrap();
    assert_eq!(
        env.launcher
            .apply_version_change(&plan)
            .await
            .unwrap_err()
            .code,
        "SESSION_UNFINISHED"
    );
    let mut found = env.found.clone();
    found.installations[0].issues.push(Error::new(
        "GAME_UNREADABLE",
        "Ошибка доступа",
        format!(
            "{} {secret} {STEAM_ID} C:\\Users\\name",
            env.fx.root.display()
        ),
        "Проверьте диск",
    ));
    let report = er_launch::DiagnosticService::new(&env.launcher)
        .diagnose(&found, &request)
        .await
        .unwrap();
    assert!(
        report
            .checks()
            .iter()
            .any(|c| c.issue.error.detail.contains(secret))
    );
    let text = report.export().unwrap();
    for code in [
        "RECOVERY_REQUIRED",
        "GAME_START_TIMEOUT",
        "SAVE_ISOLATION_UNVERIFIED",
        "GAME_UNREADABLE",
        "actions",
        "severity",
        "fix",
        "message",
    ] {
        assert!(text.contains(code), "{text}");
    }
    for private in [
        secret,
        STEAM_ID,
        &env.account,
        env.fx.root.to_str().unwrap(),
        "Users",
        "accountRef",
        "detail",
        "files",
        &record.id.to_string(),
    ] {
        assert!(!text.contains(private), "{text}");
    }
    record.status = Status::Failed;
    db.update_session(&record).await.unwrap();
}

#[tokio::test]
async fn active_session_blocks_version_update_and_rollback_checks_missing_runtime() {
    use er_launch::VersionChange::*;

    let env = Env::new().await;
    let db = &env.db;
    let launcher = &env.launcher;
    let id = env.profile.id;
    let m = records::new_mod();
    let a = records::version(m.id, "1");
    let b = records::version(m.id, "2");
    for (item, version, data) in [(Some(&m), &a, "old"), (None, &b, "new")] {
        let mut file = records::file("package/parts/a");
        file.size = 3;
        file.content_hash = Sha256::of(data.as_bytes());
        platform::write(
            env.workspace
                .mod_version_dir(version.mod_id, version.id)
                .join("package/parts/a"),
            data,
        );
        db.add_mod_version(item, version, &[file]).await.unwrap();
    }
    db.edit_profile(id, |p| p.add_mod(m.id, a.id, true))
        .await
        .unwrap();
    let snap = db.create_snapshot(id).await.unwrap();
    let change = SetVersion {
        mod_id: m.id,
        version_id: b.id,
    };
    let plan = launcher.plan_version_change(id, change).await.unwrap();

    // Во время активной игровой сессии ни предпросмотр, ни применение обновления не проходят.
    let session = env.start(&env.profile).await.unwrap();
    let during = launcher.plan_version_change(id, change).await.unwrap();
    assert!(
        during
            .checks
            .iter()
            .any(|c| c.issue.error.code == "SESSION_ACTIVE")
    );
    assert_eq!(
        launcher.apply_version_change(&plan).await.unwrap_err().code,
        "SESSION_ACTIVE"
    );
    let (end, _) = env.play(session).await;
    assert_eq!(end.status, Status::Completed);

    // Откат на снапшот с удалённой средой честно сообщает о невоспроизводимости на этапе плана.
    let other_rt = Runtime {
        id: Uuid::new_v4(),
        kind: RuntimeKind::WineCustom,
        runner_path: Some(env.fx.root.join("wine")),
        runner_version: None,
        prefix_path: Some(env.fx.root.join("pfx")),
        work_dir: None,
        steam_dir: None,
        steam_runtime: None,
        capabilities: Default::default(),
    };
    db.save_runtime(&other_rt).await.unwrap();
    db.edit_profile(id, |p| {
        p.runtime_id = other_rt.id;
        Ok(())
    })
    .await
    .unwrap();
    db.delete_profile(env.vanilla.id).await.unwrap();
    db.delete_runtime(env.runtime.id).await.unwrap();
    assert_eq!(
        launcher
            .plan_version_change(
                id,
                Rollback {
                    snapshot_id: snap.id,
                    mod_id: None,
                },
            )
            .await
            .unwrap_err()
            .code,
        "VERSION_UNAVAILABLE"
    );
}

#[tokio::test]
async fn diagnostic_service_covers_section_10_checks_and_external_change() {
    use er_launch::DiagnosticService;

    let env = Env::new().await;
    let db = &env.db;
    let diag = DiagnosticService::new(&env.launcher);

    // 1. MISSING_DEPENDENCY + PROXY_COLLISION + EXTERNAL_CHANGE (изменённый regulation_hash + испорченный мод)
    let m1 = records::new_mod();
    let v1 = records::version(m1.id, "1");
    let m2 = records::new_mod();
    let v2 = records::version(m2.id, "1");
    let mut proxy1 = records::file("natives/dxgi.dll");
    proxy1.role = FileRole::Proxy;
    proxy1.content_hash = Sha256::of(b"p1");
    proxy1.size = 2;
    let mut proxy2 = records::file("natives/dxgi.dll");
    proxy2.role = FileRole::Proxy;
    proxy2.content_hash = Sha256::of(b"p2");
    proxy2.size = 2;
    platform::write(
        env.workspace
            .mod_version_dir(m1.id, v1.id)
            .join("natives/dxgi.dll"),
        "p1",
    );
    platform::write(
        env.workspace
            .mod_version_dir(m2.id, v2.id)
            .join("natives/dxgi.dll"),
        "p2",
    );
    db.add_mod_version(Some(&m1), &v1, &[proxy1]).await.unwrap();
    db.add_mod_version(Some(&m2), &v2, &[proxy2]).await.unwrap();
    db.set_dependencies(
        v1.id,
        &[Dependency {
            name: "Нужный мод".into(),
            mod_id: None,
            version_label: None,
            version_range: None,
            conditions: vec![],
            relation: Relation::Required,
            evidence: Evidence::Author,
        }],
    )
    .await
    .unwrap();
    db.edit_profile(env.profile.id, |p| {
        p.add_mod(m1.id, v1.id, true)?;
        p.add_mod(m2.id, v2.id, true)
    })
    .await
    .unwrap();
    let _snap = db.create_snapshot(env.profile.id).await.unwrap();

    // Испортим файл мода и изменим regulation_hash в свежем discovery.
    platform::write(
        env.workspace
            .mod_version_dir(m1.id, v1.id)
            .join("natives/dxgi.dll"),
        "XX",
    );
    let mut found = env.found.clone();
    found.installations[0].installation.regulation_hash = Some(Sha256::of(b"patched-game"));
    let report = diag
        .diagnose(&found, &env.request(&env.profile))
        .await
        .unwrap();
    let codes: Vec<_> = report.checks().iter().map(|c| c.issue.error.code).collect();
    for expected in [
        "MISSING_DEPENDENCY",
        "PROXY_COLLISION",
        "MOD_FILES_DAMAGED",
        "EXTERNAL_CHANGE",
    ] {
        assert!(codes.contains(&expected), "нет {expected} в {codes:?}");
    }
    let missing_dep = report
        .checks()
        .iter()
        .find(|c| c.issue.error.code == "MISSING_DEPENDENCY")
        .unwrap();
    assert_eq!(
        missing_dep.actions,
        [Action::InstallDependency, Action::EditProfile]
    );

    // 2. GAME_NOT_FOUND + ENGINE_MISSING + RUNTIME_UNSUPPORTED + PREFIX_NOT_FOUND
    let mut empty_discovery = env.found.clone();
    empty_discovery.installations.clear();
    let report_missing = diag
        .diagnose(&empty_discovery, &env.request(&env.profile))
        .await
        .unwrap();
    let codes_missing: Vec<_> = report_missing
        .checks()
        .iter()
        .map(|c| c.issue.error.code)
        .collect();
    assert!(codes_missing.contains(&"GAME_NOT_FOUND"));
    assert!(codes_missing.contains(&"MISSING_DEPENDENCY"));

    let mut bad_rt = env.runtime.clone();
    bad_rt.id = Uuid::new_v4();
    bad_rt.kind = RuntimeKind::WineCustom;
    bad_rt.prefix_path = Some(env.fx.root.join("missing-prefix"));
    db.save_runtime(&bad_rt).await.unwrap();
    let mut bad_engine = db.engine_versions().await.unwrap().pop().unwrap();
    bad_engine.status = EngineStatus::Missing;
    db.save_engine_version(&bad_engine).await.unwrap();
    let mut broken = Profile::new("Сломанный", env.game.id, bad_rt.id, ProfileMode::Modded);
    broken.engine_version_id = Some(bad_engine.id);
    db.save_profile(&broken).await.unwrap();
    let report_broken = diag
        .diagnose(&env.found, &env.request(&broken))
        .await
        .unwrap();
    let codes_broken: Vec<_> = report_broken
        .checks()
        .iter()
        .map(|c| c.issue.error.code)
        .collect();
    for expected in [
        "RUNTIME_UNSUPPORTED",
        "ENGINE_MISSING",
        "PREFIX_NOT_FOUND",
        "SAVE_ISOLATION_UNVERIFIED",
    ] {
        assert!(
            codes_broken.contains(&expected),
            "нет {expected} в {codes_broken:?}"
        );
    }
    let exported: serde_json::Value =
        serde_json::from_str(&report_broken.export().unwrap()).unwrap();
    assert_eq!(exported["schemaVersion"], 1);
    assert!(exported["checks"].as_array().unwrap().len() >= 4);
}

#[tokio::test]
async fn full_rollback_keeps_the_current_name_even_if_the_old_one_is_taken() {
    let env = Env::new().await;
    let id = env.profile.id;
    let snapshot = env.db.create_snapshot(id).await.unwrap();
    env.db
        .edit_profile(id, |p| {
            p.name = "Новое имя".into();
            p.settings = json!({"quality":2});
            Ok(())
        })
        .await
        .unwrap();
    env.db.clone_profile(id, "Сборка").await.unwrap();
    let change = er_launch::VersionChange::Rollback {
        snapshot_id: snapshot.id,
        mod_id: None,
    };
    let plan = env.launcher.plan_version_change(id, change).await.unwrap();
    env.launcher.apply_version_change(&plan).await.unwrap();
    let after = env.db.profile(id).await.unwrap();
    assert_eq!(after.name, "Новое имя");
    assert_eq!(after.settings, env.profile.settings);
}

#[tokio::test]
async fn launch_after_a_game_update_records_the_new_game_revision() {
    let env = Env::new().await;
    let id = env.profile.id;
    let old = env.db.create_snapshot(id).await.unwrap();
    let mut game = env.game.clone();
    game.version = Some("9.9.9".into());
    env.db.save_installation(&game).await.unwrap();
    let session = env.start(&env.profile).await.unwrap();
    let (end, _) = env.play(session).await;
    let used = end.snapshot_id.unwrap();
    assert_ne!(used, old.id);
    let revision = env.db.snapshot_game(used).await.unwrap();
    assert_eq!(revision.version.as_deref(), Some("9.9.9"));
    // Без нового изменения игры и профиля записи не копятся.
    env.restart();
    let session = env.start(&env.profile).await.unwrap();
    assert_eq!(env.play(session).await.0.snapshot_id, Some(used));
}

struct ChildGuard(Child);

impl Drop for ChildGuard {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Сторонний процесс с именем игры не ломает изолированные тесты, но штатный `Launcher` его видит.
#[tokio::test]
async fn isolated_session_ignores_unrelated_game_while_default_detects_it() {
    let env = Env::new().await;
    let foreign = ChildGuard(
        Command::new("/bin/sleep")
            .arg0("eldenring.exe")
            .arg("30")
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .unwrap(),
    );
    let foreign_pid = foreign.0.id();

    // Штатный Launcher по умолчанию читает /proc и не ослабляет проверку: видит чужую eldenring.exe.
    let system = Launcher::with_timing(env.workspace.clone(), env.db.clone(), TIMING);
    assert_eq!(
        system.game_guard().check_game_process(&env.game).unwrap(),
        GameProcessState::Unknown
    );
    let system_preflight = system
        .preflight(&env.found, &env.request(&env.profile))
        .await
        .unwrap();
    assert!(
        system_preflight
            .checks
            .iter()
            .any(|c| c.issue.error.code == "GAME_STATE_UNKNOWN")
    );

    // Изолированный Launcher в тесте не видит посторонний процесс и проходит полный цикл.
    assert_eq!(env.game_state(), GameProcessState::NotRunning);
    env.plan(&env.profile).await;
    let (end, _) = env.play(env.start(&env.profile).await.unwrap()).await;
    assert_eq!(end.status, Status::Completed);
    env.assert_clean().await;

    // Если чужой процесс попадает в собственный список PID теста, проверка срабатывает как обычно.
    fs::write(env.ctl.join("pids").join(foreign_pid.to_string()), "").unwrap();
    assert_eq!(env.game_state(), GameProcessState::Unknown);
    assert_eq!(
        env.blockers(&env.request(&env.profile)).await,
        ["GAME_STATE_UNKNOWN"]
    );
    drop(foreign);
}

// ---- Независимая проверка перед A03: воспроизведение найденных ошибок и крайних сценариев ----

/// Симлинк на папку аккаунта или EldenRing, а также недоступная на чтение папка сохранений
/// не должны приниматься за «сохранений ещё нет» и разрешать запуск без копии и согласия.
#[tokio::test]
async fn symlinked_or_unreadable_save_dir_blocks_launch_without_account() {
    // 1. Симлинк вместо папки аккаунта.
    let env = Env::new().await;
    let moved = env.fx.root.join("real-account");
    fs::rename(&env.saves, &moved).unwrap();
    symlink(&moved, &env.saves).unwrap();
    let req = LaunchRequest {
        profile_id: env.profile.id,
        account_ref: None,
        confirm_first_copy: false,
        ..Default::default()
    };
    assert_eq!(env.blockers(&req).await, ["SAVE_SYMLINK_UNSUPPORTED"]);
    assert_eq!(
        env.launcher
            .start(&env.found, &req, &mut |_| {})
            .await
            .unwrap_err()
            .code,
        "SAVE_SYMLINK_UNSUPPORTED"
    );
    assert!(!env.ctl.join("argv").exists());

    // 2. Симлинк вместо всей папки EldenRing/.
    let env = Env::new().await;
    let er_dir = env.saves.parent().unwrap().to_path_buf();
    let moved_er = env.fx.root.join("real-eldenring");
    fs::rename(&er_dir, &moved_er).unwrap();
    symlink(&moved_er, &er_dir).unwrap();
    let req = LaunchRequest {
        profile_id: env.profile.id,
        account_ref: None,
        confirm_first_copy: false,
        ..Default::default()
    };
    assert_eq!(env.blockers(&req).await, ["SAVE_SYMLINK_UNSUPPORTED"]);

    // 3. Папка EldenRing/ без прав на чтение (chmod 000).
    let env = Env::new().await;
    let er_dir = env.saves.parent().unwrap().to_path_buf();
    fs::set_permissions(&er_dir, fs::Permissions::from_mode(0o000)).unwrap();
    let req = LaunchRequest {
        profile_id: env.profile.id,
        account_ref: None,
        confirm_first_copy: false,
        ..Default::default()
    };
    let blockers = env.blockers(&req).await;
    fs::set_permissions(&er_dir, fs::Permissions::from_mode(0o700)).unwrap();
    assert_eq!(blockers, ["SAVE_DIR_UNREADABLE"]);
}

/// После падения лаунчера на этапе Starting или таймаута ME3 (замок сессии снят, а
/// eldenring.exe ещё не появилась в /proc) SaveManager не должен подменять сохранения.
#[tokio::test]
async fn unfinished_session_after_timeout_or_crash_blocks_save_restore() {
    let env = Env::new().await;
    let saves = SaveManager::new(&env.workspace, &env.db, env.launcher.game_guard());
    let account = saves
        .discover(&SaveLocation::from_runtime(&env.runtime, None).unwrap())
        .unwrap()
        .candidates
        .remove(0);
    let backup = saves
        .backup(&env.game, &env.vanilla, &account, false, Some("Чистый"))
        .await
        .unwrap();

    // Сценарий 1: ME3 завис (GAME_START_TIMEOUT), Session::wait завершился и снял flock,
    // но сессия осталась в RecoveryRequired и ME3 всё ещё жив.
    env.set("mode", "hang");
    let session = env.start(&env.vanilla).await.unwrap();
    let end = session.wait(&mut |_| {}).await.unwrap();
    assert_eq!(end.status, Status::RecoveryRequired);
    assert_eq!(end.error_code.as_deref(), Some("GAME_START_TIMEOUT"));

    fs::write(env.saves.join("ER0000.sl2"), b"CURRENT").unwrap();
    let restore = saves
        .restore_to_profile(&env.game, &env.vanilla, &account, backup.id)
        .await;
    assert_eq!(restore.unwrap_err().code, "SESSION_UNFINISHED");
    assert_eq!(fs::read(env.saves.join("ER0000.sl2")).unwrap(), b"CURRENT");
    let manual_backup = saves
        .backup(&env.game, &env.vanilla, &account, false, None)
        .await;
    assert_eq!(manual_backup.unwrap_err().code, "SESSION_UNFINISHED");

    env.stop();
    // Возраст запуска хранится в целых секундах (как в start_failures_are_explained).
    tokio::time::sleep(Duration::from_millis(1100)).await;
    let _ = finished(env.recover().await);
    // После восстановления операции с сейвами снова работают.
    saves
        .restore_to_profile(&env.game, &env.vanilla, &account, backup.id)
        .await
        .unwrap();
    assert_eq!(fs::read(env.saves.join("ER0000.sl2")).unwrap(), b"VANILLA");

    // Сценарий 2: реальное падение лаунчера (abort) в состоянии Starting — замок снят,
    // но незавершённая сессия в БД всё равно блокирует подмену и копирование сейва.
    let env2 = Env::new().await;
    let saves2 = SaveManager::new(&env2.workspace, &env2.db, env2.launcher.game_guard());
    let acc2 = saves2
        .discover(&SaveLocation::from_runtime(&env2.runtime, None).unwrap())
        .unwrap()
        .candidates
        .remove(0);
    let bak2 = saves2
        .backup(&env2.game, &env2.vanilla, &acc2, false, None)
        .await
        .unwrap();
    crash(&env2, "starting", 1);
    assert_eq!(
        saves2
            .restore_to_profile(&env2.game, &env2.vanilla, &acc2, bak2.id)
            .await
            .unwrap_err()
            .code,
        "SESSION_UNFINISHED"
    );
    assert_eq!(
        saves2
            .copy_save_to_profile(
                &env2.game,
                &env2.profile,
                &acc2,
                SaveOrigin::Vanilla,
                "ER0000.sl2",
            )
            .await
            .unwrap_err()
            .code,
        "SESSION_UNFINISHED"
    );
}

/// Конфликт или незавершённая синхронизация Steam Cloud в
/// `<steam_dir>/userdata/<steam3>/1245620/remotecache.vdf` должны блокировать запуск,
/// восстановление копии и завершение сессии даже при неизменившемся локальном файле.
#[tokio::test]
async fn steam_userdata_remotecache_blocks_launch_restore_and_clean() {
    let env = Env::new().await;
    // STEAM_ID = 76561198000012345 -> Steam3 AccountID = 76561198000012345 - 76561197960265728 = 39746617.
    let vdf = env
        .fx
        .steam()
        .join("userdata/39746617/1245620/remotecache.vdf");
    platform::write(
        &vdf,
        "\"1245620\"\n{\n\t\"ER0000.sl2\"\n\t{\n\t\t\"syncstate\"\t\t\"4\"\n\t}\n}\n",
    );

    // 1. Preflight и start блокируются при конфликте Steam Cloud.
    assert_eq!(
        env.blockers(&env.request(&env.profile)).await,
        ["EXTERNAL_SYNC_CONFLICT"]
    );
    assert_eq!(
        env.start(&env.profile).await.unwrap_err().code,
        "EXTERNAL_SYNC_CONFLICT"
    );

    // 2. SaveManager::new (как в play.rs) тоже видит remotecache.vdf этого аккаунта.
    let saves = SaveManager::new(&env.workspace, &env.db, env.launcher.game_guard());
    let account = saves
        .discover(&SaveLocation::from_runtime(&env.runtime, None).unwrap())
        .unwrap()
        .candidates
        .remove(0);
    assert_eq!(
        saves
            .backup(&env.game, &env.vanilla, &account, false, None)
            .await
            .unwrap_err()
            .code,
        "EXTERNAL_SYNC_CONFLICT"
    );

    // 3. При syncstate=1 запуск и бэкап проходят.
    platform::write(
        &vdf,
        "\"1245620\"\n{\n\t\"ER0000.sl2\"\n\t{\n\t\t\"syncstate\"\t\t\"1\"\n\t}\n}\n",
    );
    let session = env.start(&env.vanilla).await.unwrap();
    let wait_task = tokio::spawn(async move { session.wait(&mut |_| {}).await.unwrap() });
    // Пока игра работает, Steam Cloud переходит в syncstate=3 (ожидает скачивание),
    // при этом сам ER0000.sl2 локально не изменился: backup_after всё равно должен поймать конфликт.
    let deadline = Instant::now() + Duration::from_secs(10);
    while env.db.unfinished_sessions().await.unwrap()[0].status != Status::Running {
        assert!(Instant::now() < deadline);
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    platform::write(
        &vdf,
        "\"1245620\"\n{\n\t\"ER0000.sl2\"\n\t{\n\t\t\"syncstate\"\t\t\"3\"\n\t}\n}\n",
    );
    env.stop();
    let end = wait_task.await.unwrap();
    assert_eq!(end.status, Status::RecoveryRequired);
    assert_eq!(end.error_code.as_deref(), Some("EXTERNAL_SYNC_CONFLICT"));

    // После синхронизации (syncstate=1) восстановление завершается чисто.
    platform::write(
        &vdf,
        "\"1245620\"\n{\n\t\"ER0000.sl2\"\n\t{\n\t\t\"syncstate\"\t\t\"1\"\n\t}\n}\n",
    );
    let done = finished(env.recover().await);
    assert_eq!(done.status, Status::Completed);
    env.assert_clean().await;
}

/// Два разных prefix 1245620 в одном Steam блокируют запуск (MULTIPLE_PREFIXES),
/// а два аккаунта в одном prefix полностью изолированы друг от друга.
#[tokio::test]
async fn multiple_prefixes_block_launch_and_multiple_accounts_stay_isolated() {
    let env = Env::new().await;

    // Второй аккаунт в том же prefix не мешает и не затрагивается при запуске первого.
    let second_dir = env.saves.with_file_name("76561198000099999");
    platform::write(second_dir.join("ER0000.sl2"), "OTHER-ACCOUNT");
    let session = env.start(&env.profile).await.unwrap();
    let (end, _) = env.play(session).await;
    assert_eq!(end.status, Status::Completed);
    assert_eq!(
        fs::read(second_dir.join("ER0000.sl2")).unwrap(),
        b"OTHER-ACCOUNT"
    );
    assert_eq!(fs::read_dir(&second_dir).unwrap().count(), 1);

    // Добавляем вторую библиотеку Steam с ещё одним compatdata/1245620/pfx.
    let lib2 = env.fx.root.join("lib2");
    platform::steam(&env.fx.steam(), &[&env.fx.steam(), &lib2]);
    platform::prefix(&lib2, "1245620", true);
    let found = refresh(&env.db, env.fx.sources()).await.unwrap();
    let preflight = env
        .launcher
        .preflight(&found, &env.request(&env.profile))
        .await
        .unwrap();
    assert!(preflight.plan.is_none());
    assert!(
        preflight
            .checks
            .iter()
            .any(|c| c.issue.error.code == "MULTIPLE_PREFIXES"
                && c.issue.error.severity == Severity::Blocker)
    );
}

/// Два независимых экземпляра приложения (два Launcher + два Storage на одной базе и папке):
/// второе окно не может запустить сессию, вмешаться в восстановление или подменить сейв.
#[tokio::test]
async fn two_app_instances_are_serialized_on_launch_and_saves() {
    let env = Env::new().await;
    let db2 = Storage::open(&env.workspace.db_path()).await.unwrap();
    let launcher2 = Launcher::with_timing(env.workspace.clone(), db2.clone(), TIMING)
        .with_process_source(Arc::new(PidDir(env.ctl.join("pids"))));

    // Создаём копию до запуска, чтобы второе окно могло попытаться её восстановить.
    let saves2 = SaveManager::new(&env.workspace, &db2, launcher2.game_guard());
    let account = saves2
        .discover(&SaveLocation::from_runtime(&env.runtime, None).unwrap())
        .unwrap()
        .candidates
        .remove(0);
    let backup = saves2
        .backup(&env.game, &env.vanilla, &account, false, None)
        .await
        .unwrap();

    // Первое окно запускает игру.
    let session = env.start(&env.profile).await.unwrap();
    // Второе окно получает SESSION_ACTIVE на старте, Busy при recover и GAME_RUNNING на сейвах.
    assert_eq!(
        launcher2
            .start(&env.found, &env.request(&env.vanilla), &mut |_| {})
            .await
            .unwrap_err()
            .code,
        "SESSION_ACTIVE"
    );
    let rec = launcher2.recover(&mut |_| {}).await.unwrap();
    assert_eq!(rec.len(), 1);
    assert!(matches!(rec[0], Recovered::Busy(_)));
    assert_eq!(
        saves2
            .restore_to_profile(&env.game, &env.vanilla, &account, backup.id)
            .await
            .unwrap_err()
            .code,
        "GAME_RUNNING"
    );

    let (end, _) = env.play(session).await;
    assert_eq!(end.status, Status::Completed);
    db2.close().await;
    env.assert_clean().await;
}
