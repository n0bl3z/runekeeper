//! Журнал сессий: одна незавершённая на установку, профиль под ней заморожен.
mod common;

use common::*;
use er_core::now;
use er_storage::{CloseState, Closing, ProcessStamp, SessionRecord, SessionStatus};
use uuid::Uuid;

#[tokio::test]
async fn unfinished_session_is_unique_and_freezes_its_profile() {
    let (dir, db) = storage().await;
    let game = installation(dir.path());
    let env = runtime(dir.path());
    db.save_installation(&game).await.unwrap();
    db.save_runtime(&env).await.unwrap();
    let mut p = er_core::Profile::new("Сборка", game.id, env.id, er_core::ProfileMode::Modded);
    db.save_profile(&p).await.unwrap();

    let mut s = SessionRecord {
        id: Uuid::new_v4(),
        profile_id: p.id,
        installation_id: game.id,
        snapshot_id: None,
        account_ref: None,
        status: SessionStatus::Preflight,
        started_at: now(),
        launched_at: None,
        ended_at: None,
        error_code: None,
        exit_code: None,
        launcher: None,
        game: None,
        backup_before: None,
        backup_after: None,
        runtime_id: None,
        closing: None,
    };
    db.add_session(&s).await.unwrap();
    let second = SessionRecord {
        id: Uuid::new_v4(),
        ..s.clone()
    };
    assert_eq!(
        db.add_session(&second).await.unwrap_err().code,
        "ALREADY_EXISTS"
    );

    s.snapshot_id = Some(db.create_snapshot(p.id).await.unwrap().id);
    s.account_ref = Some("acct-0".into());
    s.status = SessionStatus::Running;
    s.launched_at = Some(5);
    s.launcher = Some(ProcessStamp {
        pid: 7,
        start: u64::MAX,
        boot_id: "b".into(),
    });
    s.game.clone_from(&s.launcher);
    s.backup_before = Some(Uuid::new_v4());
    db.update_session(&s).await.unwrap();
    assert_eq!(db.unfinished_sessions().await.unwrap(), [s.clone()]);

    p.name = "Другое имя".into();
    assert_eq!(
        db.save_profile(&p).await.unwrap_err().code,
        "PROFILE_IN_SESSION"
    );
    assert_eq!(
        db.delete_profile(p.id).await.unwrap_err().code,
        "PROFILE_IN_SESSION"
    );

    s.status = SessionStatus::Completed;
    s.ended_at = Some(9);
    s.exit_code = Some(0);
    db.update_session(&s).await.unwrap();
    assert_eq!(db.session(s.id).await.unwrap(), s);
    // Завершённая запись больше не меняется.
    assert_eq!(db.update_session(&s).await.unwrap_err().code, "NOT_FOUND");
    db.save_profile(&p).await.unwrap();
    db.add_session(&second).await.unwrap();
    assert_eq!(db.sessions(p.id).await.unwrap().len(), 2);
    db.update_session(&SessionRecord {
        status: SessionStatus::Failed,
        ..second
    })
    .await
    .unwrap();
    db.delete_profile(p.id).await.unwrap();
    assert!(db.sessions(p.id).await.unwrap().is_empty());
}

/// Решение человека и отсчёт не затирают друг друга, а обычная запись состояния — их обоих.
#[tokio::test]
async fn closing_is_kept_apart_from_the_state() {
    let (dir, db) = storage().await;
    let game = installation(dir.path());
    let env = runtime(dir.path());
    db.save_installation(&game).await.unwrap();
    db.save_runtime(&env).await.unwrap();
    let p = er_core::Profile::new("Сборка", game.id, env.id, er_core::ProfileMode::Modded);
    db.save_profile(&p).await.unwrap();
    let mut s = SessionRecord {
        id: Uuid::new_v4(),
        profile_id: p.id,
        installation_id: game.id,
        snapshot_id: None,
        account_ref: None,
        status: SessionStatus::Preparing,
        started_at: now(),
        launched_at: None,
        ended_at: None,
        error_code: None,
        exit_code: None,
        launcher: None,
        game: None,
        backup_before: None,
        backup_after: None,
        runtime_id: None,
        closing: None,
    };
    db.add_session(&s).await.unwrap();
    // Игра ещё не запускалась: закрывать нечего.
    assert!(!db.request_close(s.id).await.unwrap());
    s.status = SessionStatus::Running;
    db.update_session(&s).await.unwrap();

    let hung = Closing {
        state: CloseState::Hung,
        at: 50,
    };
    let kept = Closing {
        state: CloseState::Kept,
        at: 40,
    };
    assert!(db.move_close(s.id, None, Some(hung)).await.unwrap());
    assert!(!db.move_close(s.id, None, Some(hung)).await.unwrap());
    assert!(
        db.move_close(s.id, Some(CloseState::Hung), Some(kept))
            .await
            .unwrap()
    );
    // Отсчёт дошёл до конца уже после отказа.
    let late = Closing {
        state: CloseState::Requested,
        at: 50,
    };
    assert!(
        !db.move_close(s.id, Some(CloseState::Hung), Some(late))
            .await
            .unwrap()
    );
    db.update_session(&s).await.unwrap();
    assert_eq!(db.session(s.id).await.unwrap().closing, Some(kept));

    assert!(db.request_close(s.id).await.unwrap());
    let asked = db.session(s.id).await.unwrap().closing.unwrap();
    assert_eq!(asked.state, CloseState::Requested);
    s.status = SessionStatus::Completed;
    db.update_session(&s).await.unwrap();
    assert!(!db.request_close(s.id).await.unwrap());
}
