use std::sync::Arc;
use std::time::Duration;

use piqado::adapters::events::BroadcastEventBus;
use piqado::adapters::http;
use piqado::adapters::storage::SqliteStore;
use piqado::domain::question::{AskInput, QuestionOption, QuestionStatus, TicketSummary};
use piqado::domain::{DomainEvent, SessionStatus};
use piqado::services::ServiceRegistry;
use reqwest::StatusCode;
use serde_json::{json, Value};
use tempfile::tempdir;
use tokio::net::TcpListener;

async fn spawn_v2_server(
    grace_period: Duration,
) -> (
    String,
    ServiceRegistry,
    Arc<BroadcastEventBus>,
    tempfile::TempDir,
) {
    let dir = tempdir().unwrap();
    let store = Arc::new(SqliteStore::open(dir.path().join("v2.db")).unwrap());
    let bus = Arc::new(BroadcastEventBus::new(128));
    let services = ServiceRegistry::with_grace_period(store, bus.clone(), grace_period);

    let app = http::router(services.clone());
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });

    (format!("http://{addr}"), services, bus, dir)
}

async fn rpc_call(
    client: &reqwest::Client,
    base_url: &str,
    method: &str,
    params: Value,
) -> (StatusCode, Value) {
    let resp = client
        .post(format!("{base_url}/rpc"))
        .json(&json!({ "method": method, "params": params }))
        .send()
        .await
        .unwrap();
    let status = resp.status();
    let body: Value = resp.json().await.unwrap();
    (status, body)
}

#[tokio::test]
async fn session_lifecycle_grace_window_and_readonly_enforcement() {
    let (base_url, _services, bus, _dir) = spawn_v2_server(Duration::from_millis(120)).await;
    let mut rx = bus.subscribe();
    let client = reqwest::Client::new();

    // 1. Upsert project, create task, attach session, activate task
    let (st, _) = rpc_call(
        &client,
        &base_url,
        "project.upsert",
        json!({ "id": "piqado", "name": "Piqado", "repo_root": "/tmp/piqado" }),
    )
    .await;
    assert_eq!(st, StatusCode::OK);

    let (st, _) = rpc_call(
        &client,
        &base_url,
        "task.create",
        json!({ "project_id": "piqado", "task_id": "T-42", "title": "v2 core" }),
    )
    .await;
    assert_eq!(st, StatusCode::OK);

    let (st, body) = rpc_call(
        &client,
        &base_url,
        "session.attach",
        json!({ "project_id": "piqado", "session_id": "sess-1", "name": "dev" }),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(body["data"]["status"], "live");

    let (st, body) = rpc_call(
        &client,
        &base_url,
        "session.set_active_task",
        json!({ "session_id": "sess-1", "task_id": "T-42" }),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(body["data"]["active_task_id"], "T-42");

    // 2. Detach and reconnect within grace window -> stays live without readonly flicker
    let (st, _) = rpc_call(
        &client,
        &base_url,
        "session.detach",
        json!({ "session_id": "sess-1" }),
    )
    .await;
    assert_eq!(st, StatusCode::OK);

    tokio::time::sleep(Duration::from_millis(40)).await;

    let (st, body) = rpc_call(
        &client,
        &base_url,
        "session.attach",
        json!({ "project_id": "piqado", "session_id": "sess-1" }),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(body["data"]["status"], "live");

    // Wait past the original grace deadline; session must STILL be live
    tokio::time::sleep(Duration::from_millis(150)).await;
    let (st, body) = rpc_call(
        &client,
        &base_url,
        "session.get",
        json!({ "session_id": "sess-1" }),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(body["data"]["status"], "live");

    // 3. Detach and let grace window expire -> transitions to readonly
    let (st, _) = rpc_call(
        &client,
        &base_url,
        "session.detach",
        json!({ "session_id": "sess-1" }),
    )
    .await;
    assert_eq!(st, StatusCode::OK);

    tokio::time::sleep(Duration::from_millis(200)).await;

    let (st, body) = rpc_call(
        &client,
        &base_url,
        "session.get",
        json!({ "session_id": "sess-1" }),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(body["data"]["status"], "readonly");

    // Verify DomainEvent::SessionStatusChanged { status: ReadOnly } was emitted
    let mut saw_readonly_event = false;
    while let Ok(env) = rx.try_recv() {
        if matches!(
            env.event,
            DomainEvent::SessionStatusChanged {
                status: SessionStatus::ReadOnly,
                ..
            }
        ) {
            saw_readonly_event = true;
        }
    }
    assert!(
        saw_readonly_event,
        "expected SessionStatusChanged(ReadOnly)"
    );

    // 4. Mutating RPCs on read-only session return 409 ReadOnlySession
    let (st, body) = rpc_call(
        &client,
        &base_url,
        "session.set_active_task",
        json!({ "session_id": "sess-1", "task_id": null }),
    )
    .await;
    assert_eq!(st, StatusCode::CONFLICT);
    assert_eq!(body["error"], "ReadOnlySession");

    let (st, body) = rpc_call(
        &client,
        &base_url,
        "question.ask",
        json!({
            "session_id": "sess-1",
            "task_id": "T-42",
            "input": {
                "question": "Should this fail?",
                "options": [{ "label": "Yes" }]
            }
        }),
    )
    .await;
    assert_eq!(st, StatusCode::CONFLICT);
    assert_eq!(body["error"], "ReadOnlySession");

    // 5. Read-only inspection still succeeds
    let (st, body) = rpc_call(&client, &base_url, "task.get", json!({ "task_id": "T-42" })).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(body["data"]["id"], "T-42");

    let (st, _) = rpc_call(
        &client,
        &base_url,
        "question.list",
        json!({ "task_id": "T-42" }),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
}

#[tokio::test]
async fn task_owned_context_travels_across_sessions() {
    let (_base_url, services, _bus, _dir) = spawn_v2_server(Duration::from_millis(0)).await;

    services
        .projects
        .upsert(piqado::domain::UpsertProjectInput {
            id: "piqado".to_string(),
            name: "Piqado".to_string(),
            repo_root: None,
        })
        .unwrap();
    services.tasks.create("piqado", "T-99", "Handoff").unwrap();

    // Session A attaches, asks + answers a question, writes summary, records checkpoint, detaches
    services
        .sessions
        .attach("piqado", "sess-a", Some("planner".to_string()))
        .unwrap();
    services
        .sessions
        .set_active_task("sess-a", Some("T-99".to_string()))
        .unwrap();

    let q = services
        .questions
        .ask(
            "sess-a",
            "T-99",
            AskInput {
                question: "Pick deployment target".to_string(),
                description: None,
                example: None,
                section: Some("Infra".to_string()),
                preamble: None,
                parent: None,
                multiple: false,
                blocking: false,
                exclusive: vec![],
                waits_for: None,
                options: vec![
                    QuestionOption {
                        label: "Local daemon".to_string(),
                        detail: None,
                        context: None,
                    },
                    QuestionOption {
                        label: "Cloud".to_string(),
                        detail: None,
                        context: None,
                    },
                ],
            },
        )
        .unwrap();
    assert_eq!(q.code, "Q1");

    services
        .questions
        .answer(
            "sess-a",
            "T-99",
            "Q1",
            "A",
            None,
            piqado::domain::question::AnswerBy::User,
        )
        .unwrap();
    services
        .tasks
        .update_summary(
            "sess-a",
            "T-99",
            vec![TicketSummary {
                title: "Handoff".to_string(),
                problem: "Context lost".to_string(),
                solution: "Task owns Q&A".to_string(),
                end_state: Some("Full handoff".to_string()),
                architecture: None,
                before: None,
                after: None,
                language: None,
                url: None,
            }],
            Some("Q1".to_string()),
        )
        .unwrap();
    services
        .tasks
        .record_checkpoint("sess-a", "T-99", "send_plan", "Initial plan sent")
        .unwrap();

    // Session A disconnects immediately (0ms grace) -> readonly
    let detached = services.sessions.detach("sess-a").unwrap();
    assert_eq!(detached.status, SessionStatus::ReadOnly);

    // Session B attaches and activates the exact same task T-99
    services
        .sessions
        .attach("piqado", "sess-b", Some("builder".to_string()))
        .unwrap();
    let sess_b = services
        .sessions
        .set_active_task("sess-b", Some("T-99".to_string()))
        .unwrap();
    assert_eq!(sess_b.active_task_id.as_deref(), Some("T-99"));

    // Session B inherits full Q&A, summary, and checkpoints from T-99
    let task = services.tasks.get("T-99").unwrap();
    assert_eq!(task.questions.len(), 1);
    assert_eq!(task.questions[0].status, QuestionStatus::Final);
    assert_eq!(task.questions[0].answer.as_deref(), Some("A. Local daemon"));
    assert_eq!(task.summary.after.as_deref(), Some("Q1"));
    assert_eq!(task.checkpoints.len(), 1);
    assert_eq!(task.checkpoints[0].summary, "Initial plan sent");

    // Session B can continue asking follow-up questions on T-99
    let q2 = services
        .questions
        .ask(
            "sess-b",
            "T-99",
            AskInput {
                question: "Follow-up on daemon port?".to_string(),
                description: None,
                example: None,
                section: None,
                preamble: None,
                parent: Some("Q1".to_string()),
                multiple: false,
                blocking: false,
                exclusive: vec![],
                waits_for: None,
                options: vec![QuestionOption {
                    label: "4191".to_string(),
                    detail: None,
                    context: None,
                }],
            },
        )
        .unwrap();
    assert_eq!(q2.code, "Q1a");
}
