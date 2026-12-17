use std::sync::Arc;

use piqado::adapters::events::BroadcastEventBus;
use piqado::adapters::http::router_with_events;
use piqado::adapters::storage::{MemoryStore, SqliteStore};
use piqado::domain::{
    CreateTodoInput, DomainError, DomainEvent, TodoFilter, TodoKind, TodoStatus, UpdateTodoInput,
    UpsertProjectInput,
};
use piqado::ports::Storage;
use piqado::services::ServiceRegistry;
use reqwest::StatusCode;
use serde_json::{json, Value};
use tempfile::TempDir;
use tokio::net::TcpListener;

fn run_todo_lifecycle_suite(storage: Arc<dyn Storage>) {
    let bus = Arc::new(BroadcastEventBus::default());
    let mut rx = bus.subscribe();
    let services = ServiceRegistry::new(storage, bus);

    services
        .projects
        .upsert(UpsertProjectInput {
            id: "proj-1".into(),
            name: "Piqado".into(),
            repo_root: None,
        })
        .unwrap();
    services
        .tasks
        .create("proj-1", "task-1", "Implement todos")
        .unwrap();

    // Hierarchical create: ticket -> layer -> step
    let ticket = services
        .todos
        .create(CreateTodoInput {
            id: Some("t-root".into()),
            task_id: "task-1".into(),
            parent_id: None,
            kind: TodoKind::Ticket,
            subject: "Build #44".into(),
            status: Some(TodoStatus::InProgress),
            plan: Some("Onion todo model".into()),
            summary: None,
            code_example: None,
            blocked_by: vec![],
            blocked_reason: None,
            pr_url: None,
            external: None,
            ..Default::default()
        })
        .unwrap();

    let layer = services
        .todos
        .create(CreateTodoInput {
            id: Some("t-layer".into()),
            task_id: "task-1".into(),
            parent_id: Some(ticket.id.clone()),
            kind: TodoKind::Layer,
            subject: "Storage layer".into(),
            status: None,
            plan: None,
            summary: None,
            code_example: None,
            blocked_by: vec![],
            blocked_reason: None,
            pr_url: None,
            external: None,
            ..Default::default()
        })
        .unwrap();

    let step_a = services
        .todos
        .create(CreateTodoInput {
            id: Some("t-step-a".into()),
            task_id: "task-1".into(),
            parent_id: Some(layer.id.clone()),
            kind: TodoKind::Step,
            subject: "Write migration".into(),
            status: None,
            plan: None,
            summary: None,
            code_example: None,
            blocked_by: vec![],
            blocked_reason: None,
            pr_url: None,
            external: None,
            ..Default::default()
        })
        .unwrap();

    let step_b = services
        .todos
        .create(CreateTodoInput {
            id: Some("t-step-b".into()),
            task_id: "task-1".into(),
            parent_id: Some(layer.id.clone()),
            kind: TodoKind::Step,
            subject: "Implement SqliteStore".into(),
            status: None,
            plan: None,
            summary: None,
            code_example: None,
            blocked_by: vec![step_a.id.clone()],
            blocked_reason: None,
            pr_url: None,
            external: None,
            ..Default::default()
        })
        .unwrap();

    let step_c = services
        .todos
        .create(CreateTodoInput {
            id: Some("t-step-c".into()),
            task_id: "task-1".into(),
            parent_id: Some(layer.id.clone()),
            kind: TodoKind::Step,
            subject: "External blocked step".into(),
            status: None,
            plan: None,
            summary: None,
            code_example: None,
            blocked_by: vec![],
            blocked_reason: Some("waiting on upstream PR".into()),
            pr_url: None,
            external: None,
            ..Default::default()
        })
        .unwrap();

    // Verify Active / Unblocked / Blocked filters
    let active = services
        .todos
        .list_by_task("task-1", TodoFilter::Active)
        .unwrap();
    assert_eq!(active.len(), 1);
    assert_eq!(active[0].id, "t-root");

    let unblocked = services
        .todos
        .list_by_task("task-1", TodoFilter::Unblocked)
        .unwrap();
    let unblocked_ids: Vec<&str> = unblocked.iter().map(|t| t.id.as_str()).collect();
    assert!(unblocked_ids.contains(&"t-layer"));
    assert!(unblocked_ids.contains(&"t-step-a"));
    assert!(!unblocked_ids.contains(&"t-step-b"));
    assert!(!unblocked_ids.contains(&"t-step-c"));

    let blocked = services
        .todos
        .list_by_task("task-1", TodoFilter::Blocked)
        .unwrap();
    let blocked_ids: Vec<&str> = blocked.iter().map(|t| t.id.as_str()).collect();
    assert!(blocked_ids.contains(&"t-step-b"));
    assert!(blocked_ids.contains(&"t-step-c"));

    // Dependency cycle rejection: step_b already blocked_by step_a.
    // Trying to block step_a by step_b (2-node cycle) must fail.
    let err = services
        .todos
        .update(
            &step_a.id,
            UpdateTodoInput {
                add_blocked_by: vec![step_b.id.clone()],
                ..Default::default()
            },
        )
        .unwrap_err();
    assert!(matches!(err, DomainError::Validation(_)));

    // 3-node cycle: step_c blocked_by step_b, then step_a blocked_by step_c must fail.
    services
        .todos
        .update(
            &step_c.id,
            UpdateTodoInput {
                add_blocked_by: vec![step_b.id.clone()],
                ..Default::default()
            },
        )
        .unwrap();
    let err = services
        .todos
        .update(
            &step_a.id,
            UpdateTodoInput {
                add_blocked_by: vec![step_c.id.clone()],
                ..Default::default()
            },
        )
        .unwrap_err();
    assert!(matches!(err, DomainError::Validation(_)));

    // Self-block must fail
    let err = services
        .todos
        .update(
            &step_a.id,
            UpdateTodoInput {
                add_blocked_by: vec![step_a.id.clone()],
                ..Default::default()
            },
        )
        .unwrap_err();
    assert!(matches!(err, DomainError::Validation(_)));

    // Parent cycle rejection: setting t-root's parent to t-step-a must fail.
    let err = services
        .todos
        .update(
            &ticket.id,
            UpdateTodoInput {
                parent_id: Some(Some(step_a.id.clone())),
                ..Default::default()
            },
        )
        .unwrap_err();
    assert!(matches!(err, DomainError::Validation(_)));

    // Completing step_a unblocks step_b!
    services
        .todos
        .update(
            &step_a.id,
            UpdateTodoInput {
                status: Some(TodoStatus::Completed),
                summary: Some(Some("Migration added".into())),
                ..Default::default()
            },
        )
        .unwrap();
    let unblocked_after = services
        .todos
        .list_by_task("task-1", TodoFilter::Unblocked)
        .unwrap();
    assert!(unblocked_after.iter().any(|t| t.id == "t-step-b"));

    // Completing root with complete_children = true completes layer, step_b, and step_c!
    services
        .todos
        .update(
            &ticket.id,
            UpdateTodoInput {
                status: Some(TodoStatus::Completed),
                complete_children: true,
                pr_url: Some(Some("https://github.com/outputty/piqado/pull/50".into())),
                ..Default::default()
            },
        )
        .unwrap();
    let completed = services
        .todos
        .list_by_task("task-1", TodoFilter::Completed)
        .unwrap();
    assert_eq!(completed.len(), 5);

    // Delete step_c and verify TodoDeleted delta + cleanup of blocked_by references
    assert!(services.todos.delete(&step_c.id).unwrap());
    assert!(!services.todos.delete(&step_c.id).unwrap());
    assert_eq!(
        services
            .todos
            .list_by_task("task-1", TodoFilter::All)
            .unwrap()
            .len(),
        4
    );

    // Verify delta events emitted on bus
    let mut saw_upserted = 0;
    let mut saw_deleted = 0;
    while let Ok(env) = rx.try_recv() {
        match env.event {
            DomainEvent::TodoUpserted { .. } => saw_upserted += 1,
            DomainEvent::TodoDeleted { todo_id, .. } if todo_id == "t-step-c" => saw_deleted += 1,
            _ => {}
        }
    }
    assert!(saw_upserted >= 8, "expected todo.upserted deltas");
    assert_eq!(saw_deleted, 1, "expected todo.deleted delta for t-step-c");
}

#[test]
fn todos_lifecycle_conformance_memory_and_sqlite() {
    run_todo_lifecycle_suite(Arc::new(MemoryStore::new()));

    let tmp = TempDir::new().unwrap();
    let sqlite = SqliteStore::open(tmp.path().join("todos.db")).unwrap();
    run_todo_lifecycle_suite(Arc::new(sqlite));
}

async fn post_rpc(base_url: &str, method: &str, params: Value) -> (StatusCode, Value) {
    let client = reqwest::Client::new();
    let resp = client
        .post(format!("{base_url}/rpc"))
        .json(&json!({ "method": method, "params": params }))
        .send()
        .await
        .unwrap();
    let status = resp.status();
    let json: Value = resp.json().await.unwrap();
    (status, json)
}

#[tokio::test]
async fn todos_over_http_rpc_and_task_snapshot() {
    let bus = Arc::new(BroadcastEventBus::default());
    let services = ServiceRegistry::new(Arc::new(MemoryStore::new()), bus.clone());
    let app = router_with_events(services, bus);
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server_handle = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    let base_url = format!("http://{addr}");

    let (st, _) = post_rpc(
        &base_url,
        "project.upsert",
        json!({ "id": "p1", "name": "Demo" }),
    )
    .await;
    assert_eq!(st, StatusCode::OK);

    let (st, _) = post_rpc(
        &base_url,
        "task.create",
        json!({ "project_id": "p1", "task_id": "t1", "title": "Task 1" }),
    )
    .await;
    assert_eq!(st, StatusCode::OK);

    let (st, created) = post_rpc(
        &base_url,
        "todo.create",
        json!({
            "id": "td-1",
            "task_id": "t1",
            "kind": "ticket",
            "subject": "Ship native todos",
            "status": "in_progress",
            "plan": "Persist in SQLite"
        }),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(created["data"]["id"], "td-1");

    let (st, snap) = post_rpc(&base_url, "task.snapshot", json!({ "task_id": "t1" })).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(snap["data"]["todos"].as_array().unwrap().len(), 1);
    assert_eq!(snap["data"]["todos"][0]["subject"], "Ship native todos");

    let (st, updated) = post_rpc(
        &base_url,
        "todo.update",
        json!({
            "todo_id": "td-1",
            "status": "completed",
            "summary": "Done"
        }),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(updated["data"]["status"], "completed");

    let (st, deleted) = post_rpc(&base_url, "todo.delete", json!({ "todo_id": "td-1" })).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(deleted["data"]["deleted"], true);

    // Batch create with nested subtasks + steps and parity fields, then clear
    let (st, batch) = post_rpc(
        &base_url,
        "todo.create_batch",
        json!({
            "task_id": "t1",
            "tasks": [{
                "id": "td-root",
                "kind": "ticket",
                "subject": "Migrate todos",
                "description": "Move todo tracking into piqado",
                "active_form": "Migrating todos",
                "owner": "agent",
                "subtasks": [{
                    "id": "td-sub",
                    "kind": "layer",
                    "subject": "Domain parity",
                    "steps": [{
                        "id": "td-step",
                        "subject": "Add columns"
                    }]
                }]
            }]
        }),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(batch["data"].as_array().unwrap().len(), 1);

    let (st, listed) = post_rpc(&base_url, "todo.list", json!({ "task_id": "t1" })).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(listed["data"].as_array().unwrap().len(), 3);

    let (st, steered) = post_rpc(
        &base_url,
        "todo.update",
        json!({
            "todo_id": "td-root",
            "steered_by_user": true,
            "plan": "User updated plan"
        }),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(steered["data"]["steered_by_user"], true);
    assert_eq!(
        steered["data"]["description"],
        "Move todo tracking into piqado"
    );
    assert_eq!(steered["data"]["active_form"], "Migrating todos");
    assert_eq!(steered["data"]["owner"], "agent");

    let (st, cleared) = post_rpc(&base_url, "todo.clear", json!({ "task_id": "t1" })).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(cleared["data"]["cleared"], 3);

    server_handle.abort();
}
