//! Safe mode: полный поиск на поддельной игре, перезапуски, сбои уборки и неизменность основного профиля.
use std::{collections::BTreeMap, os::unix::fs::PermissionsExt};

use er_core::search::{Outcome, Stage, Uncertainty, Verdict};
use er_storage::SafeModeRun;

use super::*;

/// Всё, что принадлежит основному профилю, с хешами файлов.
#[derive(Debug, PartialEq)]
struct Main {
    profile: Sha256,
    snapshots: usize,
    sessions: usize,
    files: BTreeMap<PathBuf, Sha256>,
}

fn hashes(dir: &Path, into: &mut BTreeMap<PathBuf, Sha256>) {
    for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
        if entry.path().is_dir() {
            hashes(&entry.path(), into);
        } else {
            into.insert(entry.path(), Sha256::of(&fs::read(entry.path()).unwrap()));
        }
    }
}

struct Lab {
    env: Env,
    mods: Vec<Uuid>,
    before: Main,
}

impl Lab {
    /// Основной профиль со своим сейвом, `count` модами и связями «первый требует второй».
    async fn new(count: usize, links: &[(usize, usize)]) -> Self {
        let mut env = Env::new().await;
        let mut added = Vec::new();
        for n in 0..count {
            let item = Mod {
                name: format!("Мод {n}"),
                ..records::new_mod()
            };
            let version = records::version(item.id, "1");
            let path = format!("package/parts/{n}");
            let file = ModFile {
                size: 1,
                content_hash: Sha256::of(b"x"),
                ..records::file(&path)
            };
            let dir = env.workspace.mod_version_dir(item.id, version.id);
            platform::write(dir.join(path), "x");
            env.db
                .add_mod_version(Some(&item), &version, &[file])
                .await
                .unwrap();
            added.push(version);
        }
        for (from, to) in links {
            let rule = Dependency {
                name: "нужен".into(),
                mod_id: Some(added[*to].mod_id),
                version_label: None,
                version_range: None,
                conditions: vec![],
                relation: Relation::Required,
                evidence: Evidence::Author,
            };
            env.db
                .set_dependencies(added[*from].id, &[rule])
                .await
                .unwrap();
        }
        env.profile = env
            .db
            .edit_profile(env.profile.id, |p| {
                added
                    .iter()
                    .try_for_each(|v| p.add_mod(v.mod_id, v.id, true))
            })
            .await
            .unwrap();
        platform::write(env.own_save(), "MAIN");
        platform::write(
            env.saves.join(format!(
                "{}.bak",
                env.own_save().file_name().unwrap().to_str().unwrap()
            )),
            "MAIN-BAK",
        );
        let mods = added.iter().map(|v| v.mod_id).collect();
        let before = main_state(&env).await;
        Self { env, mods, before }
    }

    fn save_of(&self, run: &SafeModeRun) -> PathBuf {
        let name = format!("rk-{}.sl2", run.copy_profile_id.simple());
        self.env.saves.join(name)
    }

    async fn copy(&self, run: &SafeModeRun) -> Profile {
        self.env.db.profile(run.copy_profile_id).await.unwrap()
    }

    /// Закрывает приложение и открывает его заново.
    async fn reopen(&mut self) {
        self.env.db.close().await;
        self.env.db = Storage::open(&self.env.workspace.db_path()).await.unwrap();
        self.env.launcher =
            Launcher::with_timing(self.env.workspace.clone(), self.env.db.clone(), TIMING)
                .with_process_source(Arc::new(PidDir(self.env.ctl.join("pids"))));
    }

    /// Запускает копию и возвращает номера модов, которые на самом деле получила ME3.
    async fn launch(&self, run: &SafeModeRun) -> Vec<usize> {
        let env = &self.env;
        env.set("save", self.save_of(run).to_str().unwrap());
        let session = env.start(&self.copy(run).await).await.unwrap();
        let (end, _) = env.play(session).await;
        assert_eq!(end.status, Status::Completed);
        self.loaded(run)
    }

    fn loaded(&self, run: &SafeModeRun) -> Vec<usize> {
        let dir = self.env.workspace.profile_dir(run.copy_profile_id);
        let text = fs::read_to_string(dir.join("generated/profile.me3")).unwrap();
        (0..self.mods.len())
            .filter(|n| text.contains(&self.mods[*n].to_string()))
            .collect()
    }

    /// Проходит поиск до конца с перезапуском приложения между запуском и ответом.
    async fn search(&mut self, breaks: impl Fn(&[usize]) -> bool) -> SafeModeRun {
        let id = self.env.profile.id;
        let mut run = self.env.launcher.start_safe_mode(id).await.unwrap();
        while run.step.is_some() {
            let loaded = self.launch(&run).await;
            self.reopen().await;
            assert_eq!(self.env.db.safe_mode_runs().await.unwrap(), [run.clone()]);
            let verdict = if breaks(&loaded) {
                Verdict::Broken
            } else {
                Verdict::Works
            };
            run = self.env.db.rate_safe_mode(run.id, verdict).await.unwrap();
            assert_eq!(main_state(&self.env).await, self.before);
            assert!(run.trials.len() < 20);
        }
        run
    }

    /// Проверка убрана целиком, основной профиль прежний.
    async fn assert_gone(&self, run: &SafeModeRun) {
        let db = &self.env.db;
        assert_eq!(main_state(&self.env).await, self.before);
        assert!(db.safe_mode_runs().await.unwrap().is_empty());
        assert_eq!(db.profiles().await.unwrap().len(), 2);
        assert!(
            db.save_backups(run.copy_profile_id)
                .await
                .unwrap()
                .is_empty()
        );
        assert!(db.unfinished_sessions().await.unwrap().is_empty());
        assert!(!self.env.workspace.profile_dir(run.copy_profile_id).exists());
        // ER0000.sl2, сейв основного профиля и его .bak.
        assert_eq!(fs::read_dir(&self.env.saves).unwrap().count(), 3);
        // Можно начать заново.
        let again = self.env.launcher.start_safe_mode(self.env.profile.id);
        let again = again.await.unwrap();
        self.env
            .launcher
            .finish_safe_mode(again.id, false)
            .await
            .unwrap();
    }
}

async fn main_state(env: &Env) -> Main {
    let id = env.profile.id;
    let profile = env.db.profile(id).await.unwrap();
    let mut files = BTreeMap::new();
    hashes(&env.workspace.profile_dir(id), &mut files);
    let bak = env.own_save().with_extension("sl2.bak");
    for path in [env.saves.join("ER0000.sl2"), env.own_save(), bak] {
        let hash = Sha256::of(&fs::read(&path).unwrap());
        files.insert(path, hash);
    }
    Main {
        profile: Snapshot::new(&profile).unwrap().manifest_hash,
        snapshots: env.db.snapshots(id).await.unwrap().len(),
        sessions: env.db.sessions(id).await.unwrap().len(),
        files,
    }
}

fn chmod(path: &Path, mode: u32) {
    fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
}

#[tokio::test]
async fn single_culprit_with_a_dependency_survives_restarts() {
    // Мод 3 требует мод 1. Виноват 3.
    let mut lab = Lab::new(5, &[(3, 1)]).await;
    let run = lab.search(|on| on.contains(&3)).await;
    assert_eq!(
        run.outcome,
        Some(Outcome::Suspect {
            mod_id: lab.mods[3],
            dependencies: [lab.mods[1]].into()
        })
    );
    // Тестовый сейв начался с сейва основного профиля и живёт отдельно.
    assert_eq!(fs::read(lab.save_of(&run)).unwrap(), b"PROGRESS");
    let views = lab.env.db.profile_views().await.unwrap();
    assert!(views.iter().all(|v| v.id != run.copy_profile_id));
    // Удалить копию в обход уборки нельзя.
    let refused = lab.env.db.delete_profile(run.copy_profile_id).await;
    assert_eq!(refused.unwrap_err().code, "REFERENCE_VIOLATION");
    let refused = lab.env.db.rate_safe_mode(run.id, Verdict::Works).await;
    assert_eq!(refused.unwrap_err().code, "SAFE_MODE_FINISHED");

    lab.env
        .launcher
        .finish_safe_mode(run.id, false)
        .await
        .unwrap();
    lab.assert_gone(&run).await;
}

#[tokio::test]
async fn interacting_pair_and_missing_culprit_stay_uncertain() {
    let mut lab = Lab::new(4, &[]).await;
    let run = lab.search(|on| on.contains(&0) && on.contains(&2)).await;
    assert_eq!(
        run.outcome,
        Some(Outcome::Undetermined {
            reason: Uncertainty::Combination,
            suspects: [lab.mods[0], lab.mods[2]].into()
        })
    );
    lab.env
        .launcher
        .finish_safe_mode(run.id, false)
        .await
        .unwrap();
    lab.assert_gone(&run).await;

    for (always, outcome) in [(false, Outcome::NotReproduced), (true, Outcome::NotInMods)] {
        let run = lab.search(|_| always).await;
        assert_eq!(run.outcome, Some(outcome));
        lab.env
            .launcher
            .finish_safe_mode(run.id, false)
            .await
            .unwrap();
        lab.assert_gone(&run).await;
    }
}

#[tokio::test]
async fn every_step_needs_a_confirmed_and_finished_launch() {
    let lab = Lab::new(3, &[(2, 0)]).await;
    let (env, db) = (&lab.env, &lab.env.db);
    let run = env.launcher.start_safe_mode(env.profile.id).await.unwrap();
    let taken = env.launcher.start_safe_mode(env.profile.id).await;
    assert_eq!(taken.unwrap_err().code, "SAFE_MODE_ACTIVE");
    let taken = env.launcher.start_safe_mode(run.copy_profile_id).await;
    assert_eq!(taken.unwrap_err().code, "SAFE_MODE_ACTIVE");
    let early = db.rate_safe_mode(run.id, Verdict::Works).await;
    assert_eq!(early.unwrap_err().code, "SAFE_MODE_NOT_LAUNCHED");

    // Обычная проверка перед запуском показывает, откуда возьмётся тестовый сейв.
    let copy = lab.copy(&run).await;
    let mut request = env.request(&copy);
    request.confirm_first_copy = false;
    assert_eq!(env.blockers(&request).await, ["FIRST_COPY_CONFIRMATION"]);
    let plan = env.plan(&copy).await;
    let own = env.own_save();
    assert_eq!(
        plan.copies_profile_save.as_deref(),
        own.file_name().unwrap().to_str()
    );
    assert!(!plan.copies_vanilla_save);

    // Пока игра работает, нельзя ни оценить, ни сменить шаг, ни закончить.
    let session = env.start(&copy).await.unwrap();
    assert_eq!(fs::read(lab.save_of(&run)).unwrap(), b"MAIN");
    let refused = [
        db.rate_safe_mode(run.id, Verdict::Works).await.err(),
        db.set_safe_mode_group(run.id, &[lab.mods[0]]).await.err(),
        env.launcher.finish_safe_mode(run.id, false).await.err(),
        db.close_safe_mode(run.id).await.err(),
    ];
    assert_eq!(
        refused.map(|e| e.unwrap().code),
        [
            "SESSION_UNFINISHED",
            "PROFILE_IN_SESSION",
            "SESSION_ACTIVE",
            "SESSION_UNFINISHED"
        ]
    );
    env.play(session).await;

    // Группу выбрал пользователь: зависящий мод отключается вместе с нужным ему.
    let run = db
        .set_safe_mode_group(run.id, &[lab.mods[0]])
        .await
        .unwrap();
    // Прошлый запуск был с другим набором.
    let stale = db.rate_safe_mode(run.id, Verdict::Works).await;
    assert_eq!(stale.unwrap_err().code, "SAFE_MODE_NOT_LAUNCHED");
    env.restart();
    assert_eq!(lab.launch(&run).await, [1]);
    let run = db.rate_safe_mode(run.id, Verdict::Works).await.unwrap();
    assert_eq!(run.step.as_ref().unwrap().stage, Stage::AllMods);

    // «Непонятно» требует нового запуска того же набора, а не второго ответа о старом.
    env.restart();
    assert_eq!(lab.launch(&run).await, [0, 1, 2]);
    let run = db.rate_safe_mode(run.id, Verdict::Unclear).await.unwrap();
    assert_eq!(run.step.as_ref().unwrap().stage, Stage::AllMods);
    let again = db.rate_safe_mode(run.id, Verdict::Broken).await;
    assert_eq!(again.unwrap_err().code, "SAFE_MODE_NOT_LAUNCHED");

    env.launcher.finish_safe_mode(run.id, false).await.unwrap();
    lab.assert_gone(&run).await;
}

/// Лаунчер падает на каждом состоянии проверочного запуска.
#[tokio::test]
async fn crash_during_a_diagnostic_launch_is_recovered() {
    for (point, count) in [
        ("preflight", 1),
        ("plan_ready", 1),
        ("preparing", 1),
        ("preparing", 2),
        ("starting", 2),
        ("running", 1),
    ] {
        let mut lab = Lab::new(2, &[]).await;
        let id = lab.env.profile.id;
        let run = lab.env.launcher.start_safe_mode(id).await.unwrap();
        crash_with(&lab.env, run.copy_profile_id, point, count);
        lab.reopen().await;
        let env = &lab.env;
        let refused = env.launcher.finish_safe_mode(run.id, false).await;
        let code = refused.unwrap_err().code;
        assert!(
            matches!(code, "SESSION_UNFINISHED" | "GAME_RUNNING"),
            "{point}: {code}"
        );
        env.stop();
        if matches!(point, "starting" | "running") {
            // Игра могла ещё загружаться: ждём её появления и закрытия.
            let deadline = Instant::now() + Duration::from_secs(10);
            loop {
                match env.recover().await {
                    Recovered::Finished(_) => break,
                    Recovered::Active(session) => {
                        session.wait(&mut |_| {}).await.unwrap();
                        break;
                    }
                    other => assert!(Instant::now() < deadline, "{other:?}"),
                }
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        } else {
            finished(env.recover().await);
        }
        assert_eq!(main_state(env).await, lab.before, "{point}");
        // Проверка продолжается с того же шага.
        assert_eq!(env.db.safe_mode_run(run.id).await.unwrap(), run);
        let _ = fs::remove_file(env.ctl.join("stop"));
        assert_eq!(lab.launch(&run).await, [0, 1]);
        env.launcher.finish_safe_mode(run.id, false).await.unwrap();
        lab.assert_gone(&run).await;
    }
}

/// Уборка прерывается перед каждым своим шагом и доводится до конца после перезапуска.
#[tokio::test]
async fn cleanup_failure_at_every_step_is_recovered() {
    let mut lab = Lab::new(2, &[]).await;
    for fault in 0..4 {
        let id = lab.env.profile.id;
        let run = lab.env.launcher.start_safe_mode(id).await.unwrap();
        let _ = fs::remove_file(lab.env.ctl.join("stop"));
        lab.launch(&run).await;
        let copy_dir = lab.env.workspace.profile_dir(run.copy_profile_id);
        let locked = match fault {
            0 => Some(lab.env.saves.clone()), // сейв не удаляется
            1 => {
                // копия сейва в папке приложения не удаляется
                let backups = lab.env.db.save_backups(run.copy_profile_id).await.unwrap();
                Some(backups[0].path.parent().unwrap().to_owned())
            }
            2 => Some(copy_dir.join("generated")), // папка копии не удаляется
            _ => None,                             // файлы уже удалены, запись ещё нет
        };
        if let Some(dir) = &locked {
            chmod(dir, 0o500);
            let failed = lab.env.launcher.finish_safe_mode(run.id, false).await;
            let code = failed.unwrap_err().code;
            let expected = [
                "SAFE_MODE_SAVE_NOT_REMOVED",
                "BACKUP_IO_ERROR",
                "LIBRARY_UNREADABLE",
            ];
            assert_eq!(code, expected[fault]);
            assert_eq!(lab.save_of(&run).exists(), fault == 0);
        } else {
            lab.env.db.close_safe_mode(run.id).await.unwrap();
            fs::remove_file(lab.save_of(&run)).unwrap();
            fs::remove_dir_all(&copy_dir).unwrap();
        }
        assert_eq!(main_state(&lab.env).await, lab.before);

        lab.reopen().await;
        let env = &lab.env;
        assert!(env.db.safe_mode_run(run.id).await.unwrap().closing);
        // Прерванная уборка закрывает и запуск, и ответы.
        let copy = lab.copy(&run).await;
        assert_eq!(
            env.start(&copy).await.unwrap_err().code,
            "SAFE_MODE_CLOSING"
        );
        let refused = env.db.rate_safe_mode(run.id, Verdict::Works).await;
        assert_eq!(refused.unwrap_err().code, "SAFE_MODE_CLOSING");
        if let Some(dir) = &locked {
            assert_eq!(env.launcher.recover_safe_mode().await.unwrap().len(), 1);
            chmod(dir, 0o700);
        }
        assert!(env.launcher.recover_safe_mode().await.unwrap().is_empty());
        lab.assert_gone(&run).await;
    }
}

#[tokio::test]
async fn lost_prefix_needs_an_explicit_decision() {
    let lab = Lab::new(1, &[]).await;
    let env = &lab.env;
    let run = env.launcher.start_safe_mode(env.profile.id).await.unwrap();
    lab.launch(&run).await;
    let away = env.saves.with_extension("away");
    fs::rename(&env.saves, &away).unwrap();
    let failed = env.launcher.finish_safe_mode(run.id, false).await;
    assert_eq!(failed.unwrap_err().code, "SAFE_MODE_SAVE_UNAVAILABLE");
    env.launcher.finish_safe_mode(run.id, true).await.unwrap();
    fs::rename(&away, &env.saves).unwrap();
    assert_eq!(main_state(env).await, lab.before);
    // Остался только файл копии, о котором предупредили.
    assert!(lab.save_of(&run).exists());
    assert!(env.db.safe_mode_runs().await.unwrap().is_empty());

    // Если папка EldenRing/ недоступна на чтение даже без account_ref, уборка не должна
    // молча удалить запись проверки, оставив возможный тестовый сейв на диске.
    let lab2 = Lab::new(1, &[]).await;
    let env2 = &lab2.env;
    let er_dir = env2.saves.parent().unwrap().to_path_buf();
    fs::remove_dir_all(&env2.saves).unwrap();
    let run2 = env2
        .launcher
        .start_safe_mode(env2.profile.id)
        .await
        .unwrap();
    let copy2 = lab2.copy(&run2).await;
    let req_no_acc = LaunchRequest {
        profile_id: copy2.id,
        account_ref: None,
        confirm_first_copy: false,
        ..Default::default()
    };
    let session = env2
        .launcher
        .start(&env2.found, &req_no_acc, &mut |_| {})
        .await
        .unwrap();
    let (end, _) = env2.play(session).await;
    assert_eq!(end.status, Status::Completed);
    chmod(&er_dir, 0o000);
    let err = env2
        .launcher
        .finish_safe_mode(run2.id, false)
        .await
        .unwrap_err();
    chmod(&er_dir, 0o700);
    assert_eq!(err.code, "SAFE_MODE_SAVE_UNAVAILABLE");
    env2.launcher
        .finish_safe_mode(run2.id, false)
        .await
        .unwrap();
    assert!(env2.db.safe_mode_runs().await.unwrap().is_empty());
}

#[tokio::test]
async fn deleted_main_profile_does_not_strand_the_copy() {
    let lab = Lab::new(2, &[]).await;
    let env = &lab.env;
    let run = env.launcher.start_safe_mode(env.profile.id).await.unwrap();
    lab.launch(&run).await;
    env.db.delete_profile(env.profile.id).await.unwrap();
    let run = env
        .db
        .rate_safe_mode(run.id, Verdict::Broken)
        .await
        .unwrap();
    assert_eq!(run.source_profile_id, None);
    env.launcher.finish_safe_mode(run.id, false).await.unwrap();
    assert!(!lab.save_of(&run).exists());
    assert_eq!(fs::read(env.own_save()).unwrap(), b"MAIN");
}

#[tokio::test]
async fn closed_builds_stay_closed_and_vanilla_is_refused() {
    let lab = Lab::new(2, &[]).await;
    let (env, db) = (&lab.env, &lab.env.db);
    let refused = env.launcher.start_safe_mode(env.vanilla.id).await;
    assert_eq!(refused.unwrap_err().code, "SAFE_MODE_UNAVAILABLE");

    let base = Mod {
        name: "Основа".into(),
        classification: Classification {
            content_kind: ContentKind::Overhaul,
            provenance: Some(Provenance {
                source: Evidence::User,
                basis: "Подтверждено".into(),
            }),
        },
        ..records::new_mod()
    };
    let version = records::version(base.id, "1");
    db.add_mod_version(Some(&base), &version, &[])
        .await
        .unwrap();
    let mut p = Profile::new_overhaul(
        "Большая сборка",
        env.game.id,
        env.runtime.id,
        &version,
        LaunchStrategy::Me3Managed,
    );
    p.engine_version_id = env.profile.engine_version_id;
    db.save_profile(&p).await.unwrap();
    let empty = env.launcher.start_safe_mode(p.id).await;
    assert_eq!(empty.unwrap_err().code, "SAFE_MODE_NO_MODS");
    p.mods = env.profile.mods.clone();
    db.save_profile(&p).await.unwrap();

    let run = env.launcher.start_safe_mode(p.id).await.unwrap();
    let step = run.step.as_ref().unwrap();
    assert!(!step.enabled.contains(&base.id) && !step.disabled.contains(&base.id));
    let run = db.set_safe_mode_group(run.id, &lab.mods).await.unwrap();
    let off = db.set_safe_mode_group(run.id, &[base.id]).await;
    assert_eq!(off.unwrap_err().code, "MOD_NOT_IN_PROFILE");
    let copy = lab.copy(&run).await;
    assert_eq!(copy.overhaul, p.overhaul);
    assert!(copy.mods.iter().all(|m| !m.enabled));
    assert_eq!(
        env.start(&copy).await.unwrap_err().code,
        "OVERHAUL_SAVE_ISOLATION_UNVERIFIED"
    );
    // Незапущенный шаг оценить нельзя.
    let refused = db.rate_safe_mode(run.id, Verdict::Broken).await;
    assert_eq!(refused.unwrap_err().code, "SAFE_MODE_NOT_LAUNCHED");
    env.launcher.finish_safe_mode(run.id, false).await.unwrap();
    assert_eq!(db.profile(p.id).await.unwrap(), p);
    assert_eq!(main_state(env).await, lab.before);
}

/// Приватные настройки основы нужны копии свои: иначе она отличалась бы от проверяемой сборки.
#[tokio::test]
async fn private_configs_are_copied_or_nothing_is_left() {
    let lab = Lab::new(1, &[]).await;
    let (env, db) = (&lab.env, &lab.env.db);
    let base = Mod {
        classification: Classification {
            content_kind: ContentKind::Overhaul,
            provenance: Some(Provenance {
                source: Evidence::User,
                basis: "Подтверждено".into(),
            }),
        },
        ..records::new_mod()
    };
    let version = records::version(base.id, "1");
    db.add_mod_version(Some(&base), &version, &[])
        .await
        .unwrap();
    let mut p = Profile::new_overhaul(
        "Сборка с настройками",
        env.game.id,
        env.runtime.id,
        &version,
        LaunchStrategy::Me3Managed,
    );
    p.mods = env.profile.mods.clone();
    p.settings = json!({ "managed": { "config_hashes": { "mod/a.ini": Sha256::of(b"a=1") } } });
    db.save_profile(&p).await.unwrap();
    let config = |id| {
        let dir = env.workspace.profile_dir(id);
        dir.join("runtime-workspace/mod/a.ini")
    };
    platform::write(config(p.id), "a=1");

    let run = env.launcher.start_safe_mode(p.id).await.unwrap();
    assert_eq!(fs::read(config(run.copy_profile_id)).unwrap(), b"a=1");
    env.launcher.finish_safe_mode(run.id, false).await.unwrap();
    assert!(!env.workspace.profile_dir(run.copy_profile_id).exists());
    assert_eq!(fs::read(config(p.id)).unwrap(), b"a=1");

    fs::write(config(p.id), "a=2").unwrap();
    env.launcher.start_safe_mode(p.id).await.unwrap_err();
    assert!(db.safe_mode_runs().await.unwrap().is_empty());
    assert_eq!(db.profiles().await.unwrap().len(), 3);
    assert_eq!(fs::read(config(p.id)).unwrap(), b"a=2");
}
