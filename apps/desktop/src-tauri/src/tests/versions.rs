//! C01 в приложении: версии, откат, целостность, ремонт, удаление, уборка и отчёт.
use super::*;
use crate::{overhaul::*, versions::*};

fn code<T>(result: Result<T>) -> &'static str {
    result.err().unwrap().code
}

struct Two {
    _one: tokio::sync::MutexGuard<'static, ()>,
    fixture: Fixture,
    core: Core,
    profile: Uuid,
    item: Uuid,
    old: Uuid,
    new: Uuid,
}

/// Две версии мода, в профиле первая.
async fn two() -> Two {
    let one = ONE_GAME.lock().await;
    let fixture = installed();
    let core = open(&fixture).await.unwrap();
    let id = profile(&core, "П").await.unwrap();
    let first = zip(
        &fixture,
        "a1.zip",
        &[("parts/x", "1"), ("parts/gone", "1"), ("parts/same", "1")],
    );
    let (item, old) = install(&core, &first, "А").await;
    core.set_profile_mod(id, item, old).await.unwrap();
    let second = zip(
        &fixture,
        "a2.zip",
        &[("parts/x", "2"), ("parts/new", "2"), ("parts/same", "1")],
    );
    let archive = core.add_archive(second);
    let layout = core.inspect_archive(archive, silent).await.unwrap();
    let next = InstallRequest {
        mod_id: Some(item),
        version: "2.0".into(),
        ..request("", layout.recommended.unwrap())
    };
    let done = core.install_mod(archive, next, silent).await.unwrap();
    Two {
        _one: one,
        fixture,
        core,
        profile: id,
        item,
        old,
        new: done.version_id,
    }
}

impl Two {
    fn folder(&self, version: Uuid) -> PathBuf {
        self.core.workspace.mod_version_dir(self.item, version)
    }

    async fn version(&self) -> Uuid {
        self.core.db.profile(self.profile).await.unwrap().mods[0].version_id
    }

    async fn pick(&self, name: &str) -> Uuid {
        let archive = self.core.add_archive(self.fixture.root.join(name));
        self.core.inspect_archive(archive, silent).await.unwrap();
        archive
    }
}

#[tokio::test]
async fn update_shows_the_difference_and_rollback_returns_it() {
    let two = two().await;
    let core = &two.core;
    let change = |version_id| ChangeInput::Set {
        mod_id: two.item,
        version_id,
    };
    let plan = core.plan_change(two.profile, change(two.new), quiet);
    let plan = plan.await.unwrap();
    assert!(!plan.blocked && !plan.order_changed && plan.other.is_empty());
    let [row] = &plan.mods[..] else {
        panic!("{:?}", plan.mods)
    };
    let labels = [&row.before, &row.after].map(|s| s.as_ref().unwrap().label.clone());
    assert_eq!(labels, ["1.0", "2.0"]);
    let files = row.files.as_ref().unwrap();
    assert_eq!(files.added.paths, ["package/parts/new"]);
    assert_eq!(files.removed.paths, ["package/parts/gone"]);
    assert_eq!(files.changed.paths, ["package/parts/x"]);
    // Показ ничего не меняет, а номер годится один раз.
    assert_eq!(two.version().await, two.old);
    core.apply_change(two.profile, plan.id, quiet)
        .await
        .unwrap();
    assert_eq!(two.version().await, two.new);
    let again = core.apply_change(two.profile, plan.id, quiet).await;
    assert_eq!(code(again), "PLAN_EXPIRED");

    let history = core.profiles().await.unwrap().profiles.remove(0).history;
    let back = |mod_id| ChangeInput::Rollback {
        snapshot_id: history[0].id,
        mod_id,
    };
    // Профиль изменили после показа: старый план не применяется.
    let stale = core.plan_change(two.profile, back(None), quiet);
    let stale = stale.await.unwrap();
    core.set_mod_enabled(two.profile, two.item, false)
        .await
        .unwrap();
    let applied = core.apply_change(two.profile, stale.id, quiet).await;
    assert_eq!(code(applied), "PROFILE_CHANGED");
    // Откат мода меняет версию, но не включение. Откат сборки возвращает всё.
    for (mod_id, enabled) in [(Some(two.item), false), (None, true)] {
        let plan = core.plan_change(two.profile, back(mod_id), quiet);
        let plan = plan.await.unwrap();
        core.apply_change(two.profile, plan.id, quiet)
            .await
            .unwrap();
        assert_eq!(two.version().await, two.old);
        let saved = core.db.profile(two.profile).await.unwrap();
        assert_eq!(saved.mods[0].enabled, enabled);
    }
}

#[tokio::test]
async fn damaged_version_is_found_and_repaired_only_from_its_archive() {
    let two = two().await;
    let core = &two.core;
    let intact = core.verify_version(two.old, quiet).await.unwrap();
    assert!(intact.intact);
    fs::write(two.folder(two.old).join("package/parts/x"), "9").unwrap();
    fs::write(two.folder(two.old).join("notes.txt"), "моё").unwrap();
    let found = core.verify_version(two.old, quiet).await.unwrap();
    assert_eq!(found.changed.paths, ["package/parts/x"]);
    assert_eq!(found.extra.paths, ["notes.txt"]);
    let checks = core.analyze_profile(two.profile, quiet).await.unwrap();
    assert_eq!(codes(&checks, "dependencies"), ["MOD_FILES_DAMAGED"]);
    assert_eq!(codes(&checks, "folder"), ["EXTERNAL_CHANGE"]);

    let wrong = two.pick("a2.zip").await;
    let repair = core.repair_version(two.old, wrong, silent).await;
    assert_eq!(code(repair), "REPAIR_SOURCE_MISMATCH");
    let right = two.pick("a1.zip").await;
    core.repair_version(two.old, right, silent).await.unwrap();
    assert!(core.verify_version(two.old, quiet).await.unwrap().intact);
    let checks = core.analyze_profile(two.profile, quiet).await.unwrap();
    assert!(codes(&checks, "dependencies").is_empty());

    // Чужой файл уцелел в отложенной копии и исчезает только по решению человека.
    let [copy] = &core.leftovers().await.unwrap()[..] else {
        panic!("нет копии")
    };
    assert_eq!((copy.kind, copy.name.as_deref()), ("damaged", Some("А")));
    assert_eq!(copy.size_bytes, Some(3 + "моё".len() as u64));
    assert!(Path::new(&copy.path).join("notes.txt").is_file());
    core.remove_leftover(copy.id.unwrap()).await.unwrap();
    assert!(!Path::new(&copy.path).exists());
    assert!(core.leftovers().await.unwrap().is_empty());
}

#[tokio::test]
async fn long_verification_reports_progress_and_short_one_is_silent() {
    let two = two().await;
    let seen = std::cell::RefCell::new(vec![]);
    let report = |stage, done, total| seen.borrow_mut().push((stage, done, total));
    let slow = async {
        let start = std::time::Instant::now();
        while start.elapsed().as_millis() < 700 {
            two.core.verify_version(two.old, quiet).await.unwrap();
        }
    };
    Core::verifying(1 << 40, report, slow).await;
    let steps = seen.take();
    assert!(steps.len() >= 2, "{steps:?}");
    assert!(steps.is_sorted_by_key(|(_, done, _)| *done));
    assert!(steps.iter().all(|s| s.0 == "verifying" && s.1 > 0));
    let report = |stage, done, total| seen.borrow_mut().push((stage, done, total));
    two.core.verify_version(two.old, report).await.unwrap();
    assert!(seen.take().is_empty());
}

#[tokio::test]
async fn removal_names_references_and_foreign_files_first() {
    let two = two().await;
    let core = &two.core;
    let used = core.plan_removal(two.old, quiet).await.unwrap();
    assert!(!used.removable && used.files.is_none());
    assert_eq!(used.profiles, [two.profile]);
    let refused = core.remove_version(used.id, quiet).await;
    assert_eq!(code(refused), "REFERENCE_VIOLATION");

    // После обновления старую версию держит снимок.
    switch(core, two.profile, two.item, two.new).await;
    let used = core.plan_removal(two.old, quiet).await.unwrap();
    assert!(!used.removable && used.profiles.is_empty());
    assert_eq!(used.snapshots[0].profile_id, two.profile);

    core.remove_profile(two.profile).await.unwrap();
    fs::write(two.folder(two.old).join("notes.txt"), "моё").unwrap();
    let plan = core.plan_removal(two.old, quiet).await.unwrap();
    assert_eq!(plan.files.unwrap().extra.paths, ["notes.txt"]);
    // Ещё один файл появился уже после показа.
    fs::write(two.folder(two.old).join("late.txt"), "моё").unwrap();
    let late = core.remove_version(plan.id, quiet).await;
    assert_eq!(code(late), "VERSION_FILES_CHANGED");
    assert!(two.folder(two.old).join("late.txt").is_file());
    for (version, left) in [(two.old, 1), (two.new, 0)] {
        let plan = core.plan_removal(version, quiet).await.unwrap();
        assert!(plan.removable);
        assert!(core.remove_version(plan.id, quiet).await.unwrap().is_none());
        assert!(!two.folder(version).exists());
        // Вместе с последней версией исчезает и запись мода.
        assert_eq!(core.db.mods().await.unwrap().len(), left);
    }
}

#[cfg(unix)]
#[tokio::test]
async fn stuck_folder_is_explained_and_other_mods_are_installed() {
    use std::os::unix::fs::PermissionsExt;
    let two = two().await;
    let core = &two.core;
    let rights = |path: &Path, mode| {
        fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
    };
    rights(&two.folder(two.new).join("package/parts"), 0o555);
    let plan = core.plan_removal(two.new, quiet).await.unwrap();
    let Some(issue) = core.remove_version(plan.id, quiet).await.unwrap() else {
        return; // root стирает и без права записи
    };
    assert_eq!((issue.code, issue.severity), ("CLEANUP_STUCK", "warning"));
    let [item] = &core.leftovers().await.unwrap()[..] else {
        panic!("застрявшей папки нет в списке")
    };
    assert_eq!(item.kind, "stuck");
    assert!(item.issue.as_ref().unwrap().subject.contains(&item.path));
    let other = zip(&two.fixture, "b.zip", &[("parts/y", "1")]);
    install(core, &other, "Б").await;

    let restarted = open(&two.fixture).await.unwrap();
    assert_eq!(restarted.recover_import().await.1[0].code, "CLEANUP_STUCK");
    rights(&Path::new(&item.path).join("removed/package/parts"), 0o755);
    assert!(core.leftovers().await.unwrap().is_empty());
    assert!(!Path::new(&item.path).exists());
}

#[tokio::test]
async fn report_is_saved_exactly_as_shown() {
    let two = two().await;
    let core = &two.core;
    fs::write(two.folder(two.old).join("package/parts/x"), "9").unwrap();
    let shown = core.preview_report(two.profile, quiet).await.unwrap();
    assert!(shown.text.contains("MOD_FILES_DAMAGED"));
    for private in [
        two.fixture.root.to_str().unwrap(),
        "parts/x",
        &two.profile.to_string(),
        &two.item.to_string(),
    ] {
        assert!(!shown.text.contains(private), "{private}");
    }
    let missing = two.fixture.root.join("нет папки/report.json");
    assert_eq!(
        code(core.save_report(shown.id, missing).await),
        "REPORT_NOT_SAVED"
    );
    let path = two.fixture.root.join("report.json");
    core.save_report(shown.id, path.clone()).await.unwrap();
    assert_eq!(fs::read_to_string(path).unwrap(), shown.text);
    let unknown = core.save_report(Uuid::new_v4(), two.fixture.root.join("x"));
    assert_eq!(code(unknown.await), "PLAN_EXPIRED");
}

/// Два релиза одной основы: обновление через сборку мастера, откат, копия профиля и ремонт.
#[tokio::test]
async fn base_is_updated_from_a_build_and_repaired_from_its_source() {
    let _one = ONE_GAME.lock().await;
    let fixture = installed();
    let core = open(&fixture).await.unwrap();
    let make = async |name: &str, version: &str, mod_id, profile: &str, regulation: &str| {
        let files: Vec<_> = super::overhaul::DUSKFALL
            .iter()
            .map(|(path, text)| match path.ends_with("regulation.bin") {
                true => (*path, regulation),
                false => (*path, *text),
            })
            .collect();
        let path = zip(&fixture, name, &files);
        let id = core.add_overhaul(path);
        core.inspect_overhaul(id, silent).await.unwrap();
        let choice = ReviewChoice {
            recipe: None,
            mod_id,
            version: version.into(),
            variant: None,
        };
        let review = core.review_overhaul(id, choice).await.unwrap();
        let components = review.components.iter().map(|c| Marked {
            path: c.path.clone(),
            role: c.role,
            required: c.required,
        });
        let request = PlanRequest {
            components: components.collect(),
            needs: review.needs,
            overrides: Default::default(),
            installation_id: core.discover().await.unwrap().installations[0].id,
            runtime_id: core.runtimes().await.unwrap()[0].id,
        };
        core.plan_overhaul(id, request).await.unwrap();
        let confirm = ConfirmRequest {
            mod_name: "Предел".into(),
            profile_name: profile.into(),
            save_recipe: true,
        };
        core.confirm_overhaul(id, confirm).await.unwrap()
    };
    let first = make("d1.zip", "1.0", None, "А", "one").await;
    let second = make("d2.zip", "2.0", Some(first.mod_id), "Б", "two").await;
    assert_eq!(first.mod_id, second.mod_id);
    let set = || ChangeInput::Set {
        mod_id: first.mod_id,
        version_id: second.version_id,
    };
    let plan = core.plan_change(first.profile_id, set(), quiet);
    let plan = plan.await.unwrap();
    assert!(!plan.blocked && plan.mods[0].base, "{:?}", plan.checks);
    core.apply_change(first.profile_id, plan.id, quiet)
        .await
        .unwrap();
    let base = async |id| core.db.profile(id).await.unwrap().overhaul.unwrap();
    assert_eq!(base(first.profile_id).await.version_id, second.version_id);

    // Настройки новой версии лежат в другой папке, и копия профиля получает именно их.
    let copy = core.clone_profile(first.profile_id, "Копия").await.unwrap();
    for id in [first.profile_id, copy] {
        let checks = core.analyze_profile(id, quiet).await.unwrap();
        let found = codes(&checks, "overhaul");
        assert!(!found.contains(&"OVERHAUL_CONFIG_DRIFT"), "{found:?}");
    }
    let history = core.profiles().await.unwrap().profiles;
    let own = history.iter().find(|p| p.id == first.profile_id).unwrap();
    let back = ChangeInput::Rollback {
        snapshot_id: own.history[0].id,
        mod_id: None,
    };
    let plan = core.plan_change(first.profile_id, back, quiet);
    let plan = plan.await.unwrap();
    core.apply_change(first.profile_id, plan.id, quiet)
        .await
        .unwrap();
    assert_eq!(base(first.profile_id).await.version_id, first.version_id);

    let folder = core
        .workspace
        .mod_version_dir(first.mod_id, first.version_id);
    fs::write(folder.join("Duskfall/content/regulation.bin"), "bad").unwrap();
    for (name, expected) in [("d2.zip", Some("REPAIR_SOURCE_MISMATCH")), ("d1.zip", None)] {
        let source = core.add_overhaul(fixture.root.join(name));
        core.inspect_overhaul(source, silent).await.unwrap();
        let done = core.repair_overhaul(first.version_id, source).await;
        assert_eq!(done.err().map(|e| e.code), expected);
        core.discard_overhaul(source).await.unwrap();
    }
    let found = core.verify_version(first.version_id, quiet).await.unwrap();
    assert!(found.intact);

    // Без сборки с нужной версией обновлять основу не из чего.
    core.remove_profile(second.profile_id).await.unwrap();
    core.remove_profile(copy).await.unwrap();
    let plan = core.plan_change(first.profile_id, set(), quiet).await;
    assert_eq!(code(plan), "OVERHAUL_BUILD_REQUIRED");
}

#[tokio::test]
async fn snapshot_removal_keeps_sessions_and_account_frees_versions_and_cleans_old_runtime_slots() {
    use er_core::managed::Scalar;
    use er_storage::{SessionRecord, SessionStatus};

    let two = two().await;
    let core = &two.core;
    // Обновляем мод 1.0 -> 2.0: создаётся снимок со старой версией 1.0.
    switch(core, two.profile, two.item, two.new).await;
    let old_snap = core.db.snapshots(two.profile).await.unwrap()[0].id;
    let cur_snap = core.db.create_snapshot(two.profile).await.unwrap().id;

    // Привязываем завершённую сессию с выбранным аккаунтом к старому снимку.
    let game_id = core.db.profile(two.profile).await.unwrap().installation_id;
    let mut rec = SessionRecord {
        id: Uuid::new_v4(),
        profile_id: two.profile,
        installation_id: game_id,
        snapshot_id: Some(old_snap),
        account_ref: Some("acct-deadbeefcafe1234".into()),
        status: SessionStatus::Preflight,
        started_at: 100,
        launched_at: Some(101),
        ended_at: Some(150),
        error_code: None,
        exit_code: Some(0),
        launcher: None,
        game: None,
        backup_before: None,
        backup_after: None,
        runtime_id: Some(core.db.profile(two.profile).await.unwrap().runtime_id),
        closing: None,
    };
    core.db.add_session(&rec).await.unwrap();
    rec.status = SessionStatus::Completed;
    core.db.update_session(&rec).await.unwrap();
    assert_eq!(
        core.last_account(two.profile).await.unwrap().as_deref(),
        Some("acct-deadbeefcafe1234")
    );

    // Текущий снимок помечен в истории и закрыт от удаления.
    let views = core.profiles().await.unwrap().profiles;
    let own = views.iter().find(|p| p.id == two.profile).unwrap();
    assert!(
        own.history
            .iter()
            .find(|s| s.id == cur_snap)
            .unwrap()
            .current
    );
    assert!(
        !own.history
            .iter()
            .find(|s| s.id == old_snap)
            .unwrap()
            .current
    );
    let blocked = core
        .plan_snapshot_removal(two.profile, cur_snap)
        .await
        .unwrap();
    assert!(!blocked.removable);
    assert_eq!(blocked.blocker.unwrap().code, "SNAPSHOT_IS_CURRENT");
    assert_eq!(
        code(core.remove_snapshot(blocked.id).await),
        "SNAPSHOT_IS_CURRENT"
    );

    // Старый снимок освобождает версию 1.0 (3 байта в трёх файлах), но файлы на диске не стирает.
    let plan = core
        .plan_snapshot_removal(two.profile, old_snap)
        .await
        .unwrap();
    assert!(plan.removable && plan.blocker.is_none());
    assert_eq!(plan.freed_bytes, 3);
    assert_eq!(plan.freed_versions[0].version_id, two.old);
    assert_eq!(plan.freed_versions[0].label, "1.0");

    let removed = core.remove_snapshot(plan.id).await.unwrap();
    assert!(removed.stuck.is_none());
    assert_eq!(removed.freed_bytes, 3);
    assert_eq!(removed.freed_versions[0].version_id, two.old);
    assert_eq!(code(core.remove_snapshot(plan.id).await), "PLAN_EXPIRED");
    // Файлы версии 1.0 остались на месте, но теперь она доступна для обычного удаления.
    assert!(two.folder(two.old).join("package/parts/x").is_file());
    assert!(core.plan_removal(two.old, quiet).await.unwrap().removable);
    // История сессий и выбранный аккаунт сохранились.
    assert_eq!(core.db.sessions(two.profile).await.unwrap().len(), 1);
    assert_eq!(
        core.last_account(two.profile).await.unwrap().as_deref(),
        Some("acct-deadbeefcafe1234")
    );

    // Без снимка проверка среды действует: в другой среде или установке аккаунт не подставляется.
    let original = core.db.profile(two.profile).await.unwrap();
    let mut runtime = core.db.runtimes().await.unwrap().remove(0);
    runtime.id = Uuid::new_v4();
    runtime.prefix_path = Some(two.fixture.root.join("other-prefix"));
    core.db.save_runtime(&runtime).await.unwrap();
    let mut game = core.db.installations().await.unwrap().remove(0);
    game.id = Uuid::new_v4();
    game.game_root = two.fixture.root.join("other-game");
    game.exe_path = game.game_root.join("eldenring.exe");
    core.db.save_installation(&game).await.unwrap();
    for (installation_id, runtime_id, expected) in [
        (original.installation_id, runtime.id, None),
        (game.id, original.runtime_id, None),
        (
            original.installation_id,
            original.runtime_id,
            Some("acct-deadbeefcafe1234"),
        ),
    ] {
        core.db
            .edit_profile(two.profile, |p| {
                p.installation_id = installation_id;
                p.runtime_id = runtime_id;
                Ok(())
            })
            .await
            .unwrap();
        assert_eq!(
            core.last_account(two.profile).await.unwrap().as_deref(),
            expected
        );
    }

    // Для управляемой основы вместе со старым снимком убирается и неиспользуемый слот runtime-*.
    let built = super::overhaul::duskfall(core, &two.fixture, "Сборка Заката").await;

    let first_dir = er_providers::managed::config_dir(
        &core.workspace,
        &core.db.profile(built.profile_id).await.unwrap(),
    )
    .unwrap();
    assert!(first_dir.is_dir());
    let mut overrides = std::collections::BTreeMap::new();
    overrides.insert(
        "Duskfall/content/settings.ini".into(),
        std::collections::BTreeMap::from([("game.scale".into(), Scalar::Float(2.0))]),
    );
    let changed = core
        .configure_overhaul(built.profile_id, overrides)
        .await
        .unwrap();
    assert!(changed.changed);
    let second_dir = er_providers::managed::config_dir(
        &core.workspace,
        &core.db.profile(built.profile_id).await.unwrap(),
    )
    .unwrap();
    assert_ne!(first_dir, second_dir);
    assert!(first_dir.is_dir() && second_dir.is_dir());

    let old_base_snap = core.db.snapshots(built.profile_id).await.unwrap()[0].id;
    let base_plan = core
        .plan_snapshot_removal(built.profile_id, old_base_snap)
        .await
        .unwrap();
    assert!(base_plan.removable);
    // Та же версия основы ещё активна в профиле, поэтому свободных версий нет, а старый слот убирается.
    assert!(base_plan.freed_versions.is_empty());
    core.remove_snapshot(base_plan.id).await.unwrap();
    assert!(!first_dir.exists());
    assert!(second_dir.is_dir());
    let checks = core.analyze_profile(built.profile_id, quiet).await.unwrap();
    assert!(!codes(&checks, "overhaul").contains(&"OVERHAUL_CONFIG_DRIFT"));
}
