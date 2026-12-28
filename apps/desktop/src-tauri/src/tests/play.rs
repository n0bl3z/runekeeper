//! ME3, запуск и сохранения через `Core`. Игру, ME3 и Steam заменяют скрипты во временной папке,
//! сеть — сервер на 127.0.0.1.
use std::{
    fs,
    io::{Read, Write},
    net::TcpListener,
    os::unix::fs::PermissionsExt,
    path::PathBuf,
    sync::{Arc, Mutex},
    thread,
    time::Duration,
};

use er_core::{EngineStatus, EngineVersion, Relation, Sha256, search::Verdict};
use er_launch::{FolderState, LaunchRequest, Launcher, Timing};
use flate2::{Compression, write::GzEncoder};
use uuid::Uuid;

use super::*;
use crate::{
    engine::{self, Release},
    own_proxy::{OwnProxyInput, OwnProxySwitch, PickKind},
    play::Emit,
    safe_mode::DependencyInput,
    views::SessionView,
};

mod mcp;

const STEAM_ID: &str = "76561198000012345";
const TIMING: Timing = Timing {
    poll: Duration::from_millis(20),
    settle: Duration::from_millis(150),
    start_timeout: Duration::from_secs(3),
    close_grace: Duration::from_millis(400),
    hang_after: Duration::from_millis(300),
    hang_countdown: Duration::from_millis(300),
};

/// Играет роль и `me3`, и `steam.sh`. Поведение задают файлы в папке `ctl` фикстуры.
const FAKE: &str = r#"#!/bin/bash
[ "$1" = --version ] && { echo "me3 0.14.0"; exit 0; }
ctl="@CTL@"
echo "аккаунт 76561198000012345"
[ -e "$ctl/fail" ] && exit 3
exe="$(cat "$ctl/exe")"
( cd "$(dirname "$exe")" && exec -a "Z:${exe//\//\\}" /bin/bash "$ctl/game.sh" "$ctl" ) &
wait $!
"#;
const GAME: &str = r#"for ((i = 0; i < 1000; i++)); do [ -e "$1/stop" ] && break; sleep 0.02; done
[ -s "$1/save" ] && printf PROGRESS > "$(cat "$1/save")"
exit 0
"#;

struct Env {
    fx: Fixture,
    core: Arc<Core>,
    modded: Uuid,
    vanilla: Uuid,
    account: String,
    saves: PathBuf,
    ctl: PathBuf,
    seen: Arc<Mutex<Vec<SessionView>>>,
    _one: tokio::sync::MutexGuard<'static, ()>,
}

fn script(path: PathBuf, text: &str) {
    common::write(&path, text);
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
}

async fn quick(fx: &Fixture) -> Core {
    let mut core = open(fx).await.unwrap();
    core.launcher = Launcher::with_timing(core.workspace.clone(), core.db.clone(), TIMING);
    core
}

impl Env {
    async fn new() -> Self {
        let one = ONE_GAME.lock().await;
        let fx = installed();
        let steam = fx.steam();
        let ctl = fx.root.join("ctl");
        let saves = steam
            .join("steamapps/compatdata/1245620/pfx/drive_c/users/steamuser/AppData/Roaming")
            .join("EldenRing")
            .join(STEAM_ID);
        common::write(saves.join("ER0000.sl2"), "VANILLA");
        let exe = steam.join("steamapps/common/ELDEN RING/Game/eldenring.exe");
        common::write(ctl.join("exe"), exe.to_str().unwrap());
        common::write(ctl.join("game.sh"), GAME);
        let fake = FAKE.replace("@CTL@", ctl.to_str().unwrap());
        script(steam.join("steam.sh"), &fake);

        let core = quick(&fx).await;
        // Запись как после установки, но вместо программы — скрипт.
        let engine = EngineVersion {
            id: Uuid::new_v4(),
            engine: engine::ENGINE.into(),
            version: er_launch::ME3_VERSION.into(),
            target: engine::TARGET.into(),
            artifact_hash: Release::default().sha256,
            path: engine::dir(&core.workspace),
            status: EngineStatus::Installed,
        };
        for name in ["me3.exe", "me3-launcher.exe", "me3_mod_host.dll"] {
            common::write(engine.path.join("bin/win64").join(name), "");
        }
        script(engine.path.join("bin/me3"), &fake);
        core.db.save_engine_version(&engine).await.unwrap();
        let modded = profile(&core, "Сборка").await.unwrap();
        let vanilla = profile(&core, "Ваниль").await.unwrap();
        let patch = ProfilePatch {
            separate_save: Some(false),
            ..Default::default()
        };
        core.update_profile(vanilla, patch).await.unwrap();
        let account = core.accounts(modded).await.unwrap().accounts.remove(0).id;
        Self {
            fx,
            core: Arc::new(core),
            modded,
            vanilla,
            account,
            saves,
            ctl,
            seen: Default::default(),
            _one: one,
        }
    }

    fn emit(&self) -> Emit {
        let seen = self.seen.clone();
        Arc::new(move |s| seen.lock().unwrap().push(s))
    }

    fn request(&self, profile_id: Uuid) -> LaunchRequest {
        LaunchRequest {
            profile_id,
            account_ref: Some(self.account.clone()),
            confirm_first_copy: true,
            ..Default::default()
        }
    }

    fn own_save(&self) -> PathBuf {
        self.saves.join(format!("rk-{}.sl2", self.modded.simple()))
    }

    fn statuses(&self) -> Vec<&'static str> {
        let seen = self.seen.lock().unwrap();
        let mut list: Vec<_> = seen.iter().map(|s| s.status.as_str()).collect();
        list.dedup();
        list
    }

    async fn until(&self, status: &str) {
        for _ in 0..500 {
            if self.statuses().last() == Some(&status) {
                return;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        panic!("не дождались {status}: {:?}", self.statuses());
    }

    fn stop(&self) {
        common::write(self.ctl.join("stop"), "");
    }
}

impl Drop for Env {
    fn drop(&mut self) {
        // Поддельная игра не должна пережить упавший тест.
        self.stop();
        thread::sleep(Duration::from_millis(60));
    }
}

#[tokio::test]
async fn cycle_locks_the_profile_and_restores_the_save() {
    let env = Env::new().await;
    let core = &env.core;
    let checks = core.analyze_profile(env.modded, quiet).await.unwrap();
    assert_eq!(codes(&checks, "engine"), [""; 0]);
    // Аккаунт выбирают в окне запуска: до этого он не ошибка.
    let saves = checks.iter().find(|c| c.id == "saves").unwrap();
    assert_eq!(saves.severity, "info");
    assert_eq!(saves.issues[0].code, "ACCOUNT_NOT_SELECTED");
    let checks = core.analyze_profile(env.vanilla, quiet).await.unwrap();
    assert!(checks.iter().all(|c| c.severity != "blocker"));

    let mut request = env.request(env.modded);
    request.confirm_first_copy = false;
    let error = core.start_session(&request, env.emit()).await.unwrap_err();
    assert_eq!(error.code, "FIRST_COPY_CONFIRMATION");
    assert!(core.sessions().await.unwrap().is_empty());
    env.seen.lock().unwrap().clear();

    common::write(env.ctl.join("save"), env.own_save().to_str().unwrap());
    let request = env.request(env.modded);
    core.start_session(&request, env.emit()).await.unwrap();
    env.until("running").await;
    let active = core.sessions().await.unwrap();
    assert!(!active[0].needs_recovery);
    let edit = core.update_profile(
        env.modded,
        ProfilePatch {
            name: Some("Другое".into()),
            ..Default::default()
        },
    );
    assert_eq!(edit.await.unwrap_err().code, "PROFILE_IN_SESSION");
    let backup = core.create_backup(env.modded, &env.account).await;
    assert_eq!(backup.unwrap_err().code, "GAME_RUNNING");
    let engine = core.install_engine(|_, _, _| {}).await;
    assert_eq!(engine.unwrap_err().code, "SESSION_ACTIVE");
    // Повторное восстановление не мешает живой сессии.
    let again = core.recover_sessions(env.emit()).await.unwrap();
    assert!(again.finished.is_empty() && again.issues.is_empty());

    env.stop();
    env.until("completed").await;
    assert!(core.sessions().await.unwrap().is_empty());
    assert_eq!(fs::read(env.own_save()).unwrap(), b"PROGRESS");

    let log = core.session_log(env.modded).await.unwrap().unwrap();
    let states: Vec<_> = log
        .lines
        .iter()
        .filter_map(|l| l.status.as_deref())
        .collect();
    let expected = "preflight plan_ready preparing starting running cleaning completed";
    assert_eq!(states.join(" "), expected);
    let text = format!("{log:?}");
    assert!(
        text.contains("<steamid>") || text.contains("<account>"),
        "{text}"
    );
    assert!(!text.contains(STEAM_ID) && !text.contains(&env.account));
    assert!(!text.contains(env.fx.root.to_str().unwrap()));

    // Копия до игры — обычный сейв, после — отдельный. Возврат к началу и запрет переноса в Vanilla.
    let backups = core.backups().await.unwrap();
    assert_eq!(backups.len(), 2);
    let find = |vanilla| backups.iter().find(|b| b.vanilla == vanilla).unwrap().id;
    let to_vanilla = core.restore_backup(find(false), env.vanilla).await;
    assert_eq!(to_vanilla.unwrap_err().code, "MODDED_TO_VANILLA_FORBIDDEN");
    core.restore_backup(find(true), env.modded).await.unwrap();
    assert_eq!(fs::read(env.own_save()).unwrap(), b"VANILLA");
    assert_eq!(core.backups().await.unwrap().len(), 3);
    core.verify_backup(find(true)).await.unwrap();

    // Vanilla проходит те же проверки и запускается через Steam.
    fs::remove_file(env.ctl.join("stop")).unwrap();
    fs::remove_file(env.ctl.join("save")).unwrap();
    let request = env.request(env.vanilla);
    let plan = core.preflight(&request, quiet).await.unwrap().plan.unwrap();
    assert!(plan.program.ends_with("steam.sh"));
    core.start_session(&request, env.emit()).await.unwrap();
    env.until("running").await;
    env.stop();
    env.until("completed").await;
    assert_eq!(fs::read(env.saves.join("ER0000.sl2")).unwrap(), b"VANILLA");
    let accounts = core.accounts(env.vanilla).await.unwrap();
    assert_eq!(accounts.last_used.as_deref(), Some(&*env.account));
}

#[tokio::test]
async fn launcher_failure_and_restart_are_visible() {
    let env = Env::new().await;
    common::write(env.ctl.join("fail"), "");
    let request = env.request(env.modded);
    env.core.start_session(&request, env.emit()).await.unwrap();
    env.until("failed").await;
    let last = env.seen.lock().unwrap().last().cloned().unwrap();
    assert_eq!(last.error_code.as_deref(), Some("LAUNCHER_FAILED"));

    // Приложение закрыли во время игры: новое ядро подхватывает сессию.
    fs::remove_file(env.ctl.join("fail")).unwrap();
    env.core.start_session(&request, env.emit()).await.unwrap();
    env.until("running").await;
    // Сессия первого ядра ещё держит блокировку: для второй копии она чужая.
    let next = quick(&env.fx).await;
    let busy = next.recover_sessions(env.emit()).await.unwrap();
    assert_eq!(busy.issues[0].code, "SESSION_BUSY");
    assert!(!next.sessions().await.unwrap()[0].needs_recovery);
    assert_eq!(
        next.start_session(&request, env.emit())
            .await
            .unwrap_err()
            .code,
        "SESSION_ACTIVE"
    );
    env.stop();
    env.until("completed").await;
}

#[tokio::test]
async fn rotation_shows_the_plan_and_keeps_pinned() {
    let env = Env::new().await;
    let core = &env.core;
    let mut ids = Vec::new();
    for text in ["1", "2", "3", "4"] {
        common::write(env.saves.join("ER0000.sl2"), text);
        ids.push(core.create_backup(env.vanilla, &env.account).await.unwrap());
    }
    core.pin_backup(ids[0], true, Some(" Перед боссом "))
        .await
        .unwrap();
    core.set_backup_limit(2).unwrap();
    let plan = core.retention().await.unwrap();
    assert_eq!(plan.ids, [ids[1]]);
    assert_eq!(core.backups().await.unwrap().len(), 4);
    // Закреплённую нельзя удалить и по прямой просьбе.
    assert_eq!(core.remove_backups(&[ids[0], ids[1]]).await.unwrap(), 1);
    core.remove_profile(env.vanilla).await.unwrap();
    let left = core.backups().await.unwrap();
    assert_eq!(left.len(), 3);
    assert!(
        left.iter()
            .all(|b| b.orphaned && b.profile_name == "Ваниль")
    );
    let pinned = left.iter().find(|b| b.pinned).unwrap();
    assert_eq!(pinned.label.as_deref(), Some("Перед боссом"));
    // Копия удалённого профиля восстанавливается в другой профиль того же аккаунта.
    core.restore_backup(ids[3], env.modded).await.unwrap();
    assert_eq!(fs::read(env.own_save()).unwrap(), b"4");
}

fn archive(files: &[&str]) -> Vec<u8> {
    let mut tar = tar::Builder::new(GzEncoder::new(Vec::new(), Compression::fast()));
    for name in files {
        let mut header = tar::Header::new_gnu();
        header.set_size(2);
        header.set_mode(0o755);
        tar.append_data(&mut header, name, &b"ok"[..]).unwrap();
    }
    tar.into_inner().unwrap().finish().unwrap()
}

const FILES: [&str; 4] = [
    "bin/me3",
    "bin/win64/me3.exe",
    "bin/win64/me3-launcher.exe",
    "bin/win64/me3_mod_host.dll",
];

/// Отвечает на все запросы одинаково. `slow` присылает заголовок и больше ничего.
fn serve(head: &'static str, body: Vec<u8>, slow: bool) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/me3.tar.gz", listener.local_addr().unwrap());
    thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let _ = stream.read(&mut [0; 4096]);
            let size = body.len();
            let _ = write!(stream, "HTTP/1.1 {head}\r\ncontent-length: {size}\r\n\r\n");
            if slow {
                let _ = stream.write_all(&body[..1]);
                thread::sleep(Duration::from_secs(5));
            }
            let _ = stream.write_all(&body);
        }
    });
    url
}

fn leftovers(core: &Core) -> usize {
    let count = |dir| fs::read_dir(dir).map_or(0, Iterator::count);
    count(core.workspace.downloads_dir()) + count(core.workspace.tools_dir())
}

#[tokio::test]
async fn engine_is_installed_only_from_the_expected_bytes() {
    let fx = installed();
    let mut core = open(&fx).await.unwrap();
    let id = profile(&core, "П").await.unwrap();
    let good = archive(&FILES);
    let release = |url: String| Release {
        url,
        size: good.len() as u64,
        sha256: Sha256::of(&good),
    };
    let mut wrong = good.clone();
    *wrong.last_mut().unwrap() ^= 1;
    let outside = "302 Found\r\nlocation: https://example.invalid/me3.tar.gz";
    for (url, code) in [
        ("http://127.0.0.1:1/x".to_owned(), "ENGINE_OFFLINE"),
        (serve("200 OK", wrong, false), "ENGINE_HASH_MISMATCH"),
        (serve("200 OK", vec![0; 9], false), "ENGINE_HASH_MISMATCH"),
        (
            serve("503 Unavailable", vec![], false),
            "ENGINE_DOWNLOAD_REFUSED",
        ),
        (serve(outside, vec![], false), "ENGINE_SOURCE_UNTRUSTED"),
    ] {
        core.release = release(url);
        let error = core.install_engine(|_, _, _| {}).await.unwrap_err();
        assert_eq!(error.code, code, "{error:?}");
        assert_eq!(leftovers(&core), 0, "{code}");
        assert!(!core.engine().await.unwrap().installed);
    }

    // Отмена не ждёт сервер.
    core.release = release(serve("200 OK", good.clone(), true));
    let task = core.engine_task;
    let started = std::time::Instant::now();
    let (result, ()) = tokio::join!(core.install_engine(|_, _, _| {}), async {
        tokio::time::sleep(Duration::from_millis(300)).await;
        core.cancel_task(task).unwrap();
    });
    assert_eq!(result.unwrap_err().code, "CANCELLED");
    assert!(started.elapsed() < Duration::from_secs(3));
    assert_eq!(leftovers(&core), 0);

    core.release = release(serve("200 OK", good.clone(), false));
    let mut stages = Vec::new();
    core.install_engine(|stage, done, total| stages.push((stage, done, total)))
        .await
        .unwrap();
    let size = good.len() as u64;
    assert!(stages.contains(&("downloading", size, size)));
    assert_eq!(stages.last(), Some(&("extracting", size, size)));
    assert!(core.engine().await.unwrap().installed);
    let me3 = engine::dir(&core.workspace).join("bin/me3");
    assert_ne!(fs::metadata(&me3).unwrap().permissions().mode() & 0o100, 0);
    // Прежний профиль и новый закрепили установленную версию.
    let saved = core.db.profile(id).await.unwrap().engine_version_id;
    let fresh = profile(&core, "Новый").await.unwrap();
    let fresh = core.db.profile(fresh).await.unwrap().engine_version_id;
    assert!(saved.is_some() && saved == fresh);

    // Повреждённая папка чинится без сети: проверенный архив остался в кэше.
    fs::remove_file(&me3).unwrap();
    core.release.url = "http://127.0.0.1:1/x".into();
    core.install_engine(|_, _, _| {}).await.unwrap();
    assert!(me3.is_file());
    assert_eq!(core.db.engine_versions().await.unwrap().len(), 1);
}

#[tokio::test]
async fn installation_outside_steam_is_for_mods_only() {
    let _one = ONE_GAME.lock().await;
    let fx = installed();
    let core = open(&fx).await.unwrap();
    let root = fx.root.join("Вне Steam/Game");
    common::game_files(&root);
    let game = core.add_installation(root).await.unwrap();
    let id = profile(&core, "П").await.unwrap();
    let patch = ProfilePatch {
        installation_id: Some(game.id),
        ..Default::default()
    };
    core.update_profile(id, patch).await.unwrap();
    let path = zip(&fx, "a.zip", &[("parts/x", "1")]);
    let (a, v) = install(&core, &path, "А").await;
    core.set_profile_mod(id, a, v).await.unwrap();
    let checks = core.analyze_profile(id, quiet).await.unwrap();
    let runtime = codes(&checks, "runtime");
    assert!(runtime.contains(&"LAUNCH_NOT_SUPPORTED"), "{runtime:?}");
    // Причина отказа стоит первой, сведения и предупреждения — после неё.
    let section = checks.iter().find(|c| c.id == "runtime").unwrap();
    assert_eq!(section.issues[0].severity, "blocker");
    let request = LaunchRequest {
        profile_id: id,
        account_ref: None,
        confirm_first_copy: false,
        ..Default::default()
    };
    assert!(
        core.preflight(&request, quiet)
            .await
            .unwrap()
            .plan
            .is_none()
    );
    let emit: Emit = Arc::new(|_| {});
    assert!(core.start_session(&request, emit).await.is_err());
    // Безопасный режим этот запрет не обходит.
    let run = core.start_safe_mode(id).await.unwrap().run;
    let request = LaunchRequest {
        profile_id: run.copy_profile_id,
        ..request
    };
    let found = core.preflight(&request, quiet).await.unwrap();
    assert!(found.plan.is_none());
    assert!(
        found
            .checks
            .iter()
            .any(|c| c.code == "LAUNCH_NOT_SUPPORTED")
    );
    core.finish_safe_mode(run.id, false).await.unwrap();
}

fn link(relation: Relation, mod_id: Option<Uuid>, name: &str, range: &str) -> DependencyInput {
    DependencyInput {
        relation,
        mod_id,
        name: name.into(),
        version_range: Some(range.into()),
    }
}

#[tokio::test]
async fn dependencies_are_edited_by_hand_and_shown_before_a_change() {
    let _one = ONE_GAME.lock().await;
    let fx = installed();
    let core = open(&fx).await.unwrap();
    let id = profile(&core, "П").await.unwrap();
    let (a, av) = install(&core, &zip(&fx, "a.zip", &[("parts/a", "1")]), "А").await;
    let (b, bv) = install(&core, &zip(&fx, "b.zip", &[("parts/b", "1")]), "Б").await;
    core.set_profile_mod(id, a, av).await.unwrap();

    use Relation::*;
    for (item, code) in [
        (link(Required, Some(a), "", ""), "INVALID_VALUE"),
        (link(Required, None, "  ", ""), "INVALID_VALUE"),
        (link(LoadAfter, None, "В", ""), "INVALID_VALUE"),
        (link(Required, Some(b), "", "новее"), "INVALID_VALUE"),
        (link(Required, Some(id), "", ""), "NOT_FOUND"),
    ] {
        assert_eq!(core.add_dependency(av, item).await.unwrap_err().code, code);
    }
    core.add_dependency(av, link(Required, None, " В ", ""))
        .await
        .unwrap();
    core.add_dependency(av, link(Required, Some(b), "", ">=2"))
        .await
        .unwrap();
    // Та же связь с другим диапазоном заменяет прежнюю.
    core.add_dependency(av, link(Required, Some(b), "", " "))
        .await
        .unwrap();
    assert_eq!(core.db.dependencies(av).await.unwrap().len(), 2);
    let plan = json!(core.resolve_dependencies(id).await.unwrap());
    assert_eq!(
        plan["steps"][0],
        json!({"kind": "add", "modId": b, "versionId": bv})
    );
    assert_eq!(plan["steps"][1]["kind"], "install");
    assert_eq!(plan["missing"][0]["subject"], "В");
    assert_eq!(
        core.db.profile(id).await.unwrap().mods.len(),
        1,
        "план ничего не меняет"
    );

    core.remove_dependency(av, link(Required, None, "В", ""))
        .await
        .unwrap();
    let gone = core
        .remove_dependency(av, link(Required, None, "В", ""))
        .await;
    assert_eq!(gone.unwrap_err().code, "NOT_FOUND");
    core.set_profile_mod(id, b, bv).await.unwrap();
    let impact = core.disable_impact(id, b).await.unwrap();
    assert_eq!(
        (impact[0].code, &impact[0].mod_ids),
        ("DEPENDENTS_AFFECTED", &vec![a])
    );
    assert!(core.disable_impact(id, a).await.unwrap().is_empty());
    let removal = core.plan_removal(bv, quiet).await.unwrap();
    assert_eq!(removal.impact[0].mod_ids, [a]);

    core.add_dependency(av, link(LoadAfter, Some(b), "", ""))
        .await
        .unwrap();
    let checks = core.analyze_profile(id, quiet).await.unwrap();
    assert_eq!(codes(&checks, "dependencies"), ["LOAD_ORDER_VIOLATION"]);
}

#[tokio::test]
async fn safe_mode_continues_after_restart_and_leaves_the_profile_alone() {
    let env = Env::new().await;
    let core = &env.core;
    let (a, av) = install(core, &zip(&env.fx, "a.zip", &[("parts/a", "1")]), "А").await;
    let (b, bv) = install(core, &zip(&env.fx, "b.zip", &[("parts/b", "1")]), "Б").await;
    for (id, version) in [(a, av), (b, bv)] {
        core.set_profile_mod(env.modded, id, version).await.unwrap();
    }
    common::write(env.own_save(), "ОСНОВНОЙ");
    let before = core.db.profile(env.modded).await.unwrap();
    let vanilla = core.start_safe_mode(env.vanilla).await.unwrap_err();
    assert_eq!(vanilla.code, "SAFE_MODE_UNAVAILABLE");

    let run = core.start_safe_mode(env.modded).await.unwrap();
    let view = json!(run);
    assert_eq!(view["sourceProfileId"], json!(env.modded));
    assert_eq!(view["step"]["stage"], "all_mods");
    assert_eq!(
        (view["mods"].clone(), view["launched"].clone()),
        (json!([a, b]), json!(false))
    );
    assert_eq!(
        core.profiles().await.unwrap().profiles.len(),
        2,
        "копия видна в профилях"
    );
    let id = run.run.id;
    let early = core.rate_safe_mode(id, Verdict::Broken).await.unwrap_err();
    assert_eq!(early.code, "SAFE_MODE_NOT_LAUNCHED");
    let edit = core
        .add_dependency(av, link(Relation::Required, Some(b), "", ""))
        .await;
    assert_eq!(edit.unwrap_err().code, "SAFE_MODE_ACTIVE");

    let copy = run.run.copy_profile_id;
    let mut core = env.core.clone();
    // Ломает мод А: все → без модов → половина → без подозреваемого.
    for (on, verdict) in [
        (vec![a, b], Verdict::Broken),
        (vec![], Verdict::Works),
        (vec![a], Verdict::Broken),
        (vec![b], Verdict::Works),
    ] {
        let shown = core.safe_modes().await.unwrap().remove(0);
        let step = shown.run.step.unwrap();
        assert!(!shown.launched);
        assert!(
            step.enabled
                .iter()
                .eq(on.iter().collect::<std::collections::BTreeSet<_>>())
        );
        let _ = fs::remove_file(env.ctl.join("stop"));
        env.seen.lock().unwrap().clear();
        core.start_session(&env.request(copy), env.emit())
            .await
            .unwrap();
        env.until("running").await;
        assert!(
            !core.safe_modes().await.unwrap()[0].launched,
            "игра ещё идёт"
        );
        let busy = core.finish_safe_mode(id, false).await.unwrap_err();
        assert!(
            ["SESSION_ACTIVE", "GAME_RUNNING"].contains(&busy.code),
            "{busy:?}"
        );
        env.stop();
        env.until("completed").await;
        // Перезапуск между выходом из игры и оценкой.
        core = Arc::new(quick(&env.fx).await);
        core.recover_sessions(env.emit()).await.unwrap();
        assert!(core.recover_safe_mode().await.unwrap().is_empty());
        assert!(core.safe_modes().await.unwrap()[0].launched);
        core.rate_safe_mode(id, verdict).await.unwrap();
    }
    let done = json!(core.safe_modes().await.unwrap().remove(0));
    assert_eq!(done["step"], Value::Null);
    assert_eq!(
        done["outcome"],
        json!({"kind": "suspect", "modId": a, "dependencies": []})
    );

    // Уборку прервали: тестовый сейв недоступен.
    let away = env.saves.with_file_name("away");
    fs::rename(&env.saves, &away).unwrap();
    let lost = core.finish_safe_mode(id, false).await.unwrap_err();
    assert_eq!(lost.code, "SAFE_MODE_SAVE_UNAVAILABLE");
    assert!(core.safe_modes().await.unwrap()[0].run.closing);
    let again = core.recover_safe_mode().await.unwrap();
    assert_eq!(again[0].code, "SAFE_MODE_SAVE_UNAVAILABLE");
    fs::rename(&away, &env.saves).unwrap();
    assert!(core.recover_safe_mode().await.unwrap().is_empty());
    assert!(core.safe_modes().await.unwrap().is_empty());

    assert_eq!(core.db.profile(env.modded).await.unwrap(), before);
    assert_eq!(fs::read_to_string(env.own_save()).unwrap(), "ОСНОВНОЙ");
    assert_eq!(fs::read(env.saves.join("ER0000.sl2")).unwrap(), b"VANILLA");
    let left = fs::read_dir(&env.saves).unwrap().count();
    assert_eq!(left, 2, "тестовый сейв не убран");
}

/// Настоящий Steam недостижим из теста: все пути поиска ведут во временную папку.
#[test]
fn test_sources_stay_inside_the_fixture() {
    let fx = installed();
    let sources = fx.sources();
    let all = [
        sources.steam_dirs,
        sources.tool_dirs,
        sources.path_dirs,
        sources.wine_prefixes,
    ];
    for path in all.iter().flatten() {
        assert!(path.starts_with(&fx.root), "{}", path.display());
    }
}

#[tokio::test]
async fn own_proxy_is_added_switched_updated_and_removed() {
    let env = Env::new().await;
    let core = &env.core;
    let from = env.fx.root.join("graphics");
    common::write(from.join("dxgi (1).dll"), "не PE");
    common::write(from.join("effects/sub/a.fx"), "a");
    let dll = from.join("dxgi (1).dll");
    let dll = core.pick_own_proxy(PickKind::Dll, dll).await.unwrap();
    // Подсказка и предупреждение о формате, но не запрет.
    assert_eq!(dll.target.as_deref(), Some("dxgi.dll"));
    assert!(!dll.pe_x64);
    let folder = from.join("effects");
    let folder = core.pick_own_proxy(PickKind::Folder, folder).await.unwrap();
    let input = |id, dll, title: &str, target: &str| OwnProxyInput {
        id,
        title: title.into(),
        target: target.into(),
        load_order: Some("n,b".into()),
        dll,
        add: vec![],
        remove: vec![],
        trusted: true,
    };
    let mut first = input(None, Some(dll.id), "Графика", "dxgi.dll");
    first.add = vec![folder.id];
    first.trusted = false;
    let refused = core.save_own_proxy(first).await.unwrap_err();
    assert_eq!(refused.code, "PROXY_RISK");
    for bad in ["../dxgi.dll", "a/b.dll", "dxgi", ".dll", "nul.dll"] {
        let bad = input(None, Some(dll.id), "Графика", bad);
        assert!(core.save_own_proxy(bad).await.is_err());
    }
    let mut first = input(None, Some(dll.id), "Графика", "dxgi.dll");
    first.add = vec![folder.id];
    let id = core.save_own_proxy(first).await.unwrap();
    let list = core.own_proxies().await.unwrap();
    let [item] = &list[..] else {
        panic!("{list:?}")
    };
    assert_eq!(item.files, ["effects/sub/a.fx"]);
    assert!(item.profiles.is_empty() && item.changes.is_none());

    // Вторая DLL на то же имя: отказ, затем выбор человека.
    let pick = from.join("dxgi (1).dll");
    let pick = core.pick_own_proxy(PickKind::Dll, pick).await.unwrap();
    let other = input(None, Some(pick.id), "Другая", "DXGI.dll");
    let other = core.save_own_proxy(other).await.unwrap();
    let switch = |id, replace| OwnProxySwitch {
        id,
        profile_id: env.modded,
        enabled: true,
        replace,
    };
    core.set_own_proxy(switch(id, false)).await.unwrap();
    let error = core.set_own_proxy(switch(other, false)).await.unwrap_err();
    assert_eq!(error.code, "PROXY_SAME_NAME");
    core.set_own_proxy(switch(other, true)).await.unwrap();
    core.set_own_proxy(switch(id, true)).await.unwrap();
    // Копия профиля начинает без своих DLL.
    let copy = core.clone_profile(env.modded, "Копия").await.unwrap();
    let list = core.own_proxies().await.unwrap();
    assert_eq!(list[0].profiles, [env.modded]);
    assert!(list[1].profiles.is_empty() && copy != env.modded);

    // Файл в хранилище изменился: запуск закрыт, пока человек не решит.
    let stored = PathBuf::from(&list[0].folder);
    common::write(stored.join("dxgi.dll"), "новая");
    common::write(stored.join("extra.ini"), "x");
    let request = env.request(env.modded);
    let found = core.preflight(&request, quiet).await.unwrap();
    assert_eq!(found.checks[0].code, "PROXY_STORAGE_CHANGED");
    let edit = input(Some(id), None, "Графика", "dxgi.dll");
    let edit = core.save_own_proxy(edit).await.unwrap_err();
    assert_eq!(edit.code, "PROXY_STORAGE_CHANGED");
    let seen = core.own_proxies().await.unwrap().remove(0).changes.unwrap();
    assert_eq!(seen.list.changed, ["dxgi.dll"]);
    assert_eq!(seen.list.added, ["extra.ini"]);
    let stale = core.resolve_own_proxy(id, "нет".into(), true).await;
    assert_eq!(stale.unwrap_err().code, "PLAN_EXPIRED");
    core.resolve_own_proxy(id, seen.digest, false)
        .await
        .unwrap();
    let list = core.own_proxies().await.unwrap();
    assert!(list[0].changes.is_none());
    let stored = PathBuf::from(&list[0].folder);
    assert_eq!(
        fs::read_to_string(stored.join("dxgi.dll")).unwrap(),
        "не PE"
    );
    common::write(stored.join("dxgi.dll"), "новая");
    let seen = core.own_proxies().await.unwrap().remove(0).changes.unwrap();
    core.resolve_own_proxy(id, seen.digest, true).await.unwrap();
    let item = core.own_proxies().await.unwrap().remove(0);
    let hash = Sha256::of("новая".as_bytes()).to_string();
    assert_eq!(item.sha256.as_deref(), Some(hash.as_str()));

    // Правка имени и состава сохраняет DLL и включение.
    // Испорченная скрытая копия не попадает в новый состав.
    let hidden = Path::new(&item.folder).with_file_name("original");
    common::write(hidden.join("dxgi.dll"), "порча");
    let mut edit = input(Some(id), None, "Графика 2", "winmm.dll");
    edit.remove = vec!["effects/sub/a.fx".into()];
    core.save_own_proxy(edit).await.unwrap();
    let item = core.own_proxies().await.unwrap().remove(0);
    assert_eq!((item.target.as_str(), item.files.len()), ("winmm.dll", 0));
    assert_eq!((item.sha256, item.profiles), (Some(hash), vec![env.modded]));
    let place = Path::new(&item.folder).parent().unwrap().parent().unwrap();
    assert_eq!(fs::read_dir(place).unwrap().count(), 1);

    core.remove_own_proxy(id).await.unwrap();
    assert!(!place.exists());
    let found = core.preflight(&request, quiet).await.unwrap();
    assert!(found.plan.unwrap().proxy.is_none());
}

/// Одна нечитаемая запись не прячет список сессий, и закрыть её можно из окна.
#[tokio::test]
async fn damaged_journal_is_reported_and_can_be_closed() {
    let env = Env::new().await;
    let core = &env.core;
    core.start_session(&env.request(env.modded), env.emit())
        .await
        .unwrap();
    env.until("running").await;
    let id = core.sessions().await.unwrap()[0].id;
    core.db.record_proxy(id, "{}").await.unwrap();
    env.stop();
    env.until("recovery_required").await;
    let found = core.sessions().await.unwrap();
    assert!(found[0].needs_recovery && found[0].proxy_files.is_empty());
    assert_eq!(found[0].error_code.as_deref(), Some("PROXY_JOURNAL"));
    let report = found[0].proxy.as_ref().unwrap();
    assert_eq!(report.state, FolderState::JournalDamaged);
    let stale = core.leave_session_files(id, "нет", env.emit()).await;
    assert_eq!(stale.unwrap_err().code, "PLAN_EXPIRED");
    core.leave_session_files(id, &report.digest, env.emit())
        .await
        .unwrap();
    assert!(core.sessions().await.unwrap().is_empty());
}
