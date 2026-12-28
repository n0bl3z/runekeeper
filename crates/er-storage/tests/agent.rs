use er_storage::{AgentRequest, Storage};
use uuid::Uuid;

#[tokio::test]
async fn consent_is_answered_once_by_another_process() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("db");
    let (agent, window) = (
        Storage::open(&path).await.unwrap(),
        Storage::open(&path).await.unwrap(),
    );
    let ask = |id| AgentRequest {
        id,
        title: "Запуск".into(),
        details: vec!["dxgi.dll".into()],
    };
    let (yes, no) = (Uuid::new_v4(), Uuid::new_v4());
    agent.ask_human(&ask(yes)).await.unwrap();
    agent.ask_human(&ask(no)).await.unwrap();
    assert_eq!(window.agent_requests().await.unwrap(), [ask(yes), ask(no)]);
    assert_eq!(agent.take_answer(yes).await.unwrap(), None);
    window.answer_agent(yes, true).await.unwrap();
    window.answer_agent(no, false).await.unwrap();
    assert!(window.answer_agent(no, true).await.is_err());
    // Повторная просьба не сбрасывает ответ.
    agent.ask_human(&ask(no)).await.unwrap();
    assert!(window.agent_requests().await.unwrap().is_empty());
    assert_eq!(agent.take_answer(yes).await.unwrap(), Some(true));
    assert_eq!(agent.take_answer(yes).await.unwrap(), None);
    assert_eq!(agent.take_answer(no).await.unwrap(), Some(false));
}

#[tokio::test]
async fn log_is_bounded_and_keeps_the_last_change() {
    let dir = tempfile::tempdir().unwrap();
    let db = Storage::open(&dir.path().join("db")).await.unwrap();
    assert_eq!(db.last_agent_change().await.unwrap(), 0);
    db.log_agent("create_profile", "П", None, true)
        .await
        .unwrap();
    for _ in 0..510 {
        db.log_agent("overview", "", Some("X"), false)
            .await
            .unwrap();
    }
    assert_eq!(db.last_agent_change().await.unwrap(), 1);
    db.log_agent("create_profile", "П", None, true)
        .await
        .unwrap();
    assert_eq!(db.last_agent_change().await.unwrap(), 512);
    let log = db.agent_log(1000).await.unwrap();
    assert_eq!((log.len(), log[0].id), (500, 512));
}
