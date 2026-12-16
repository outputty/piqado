use std::sync::Arc;
use std::time::Duration;

use futures::StreamExt;
use piqado::adapters::events::BroadcastEventBus;
use piqado::adapters::http;
use piqado::adapters::storage::MemoryStore;
use piqado::domain::question::{AnswerBy, AskInput, QuestionOption, TicketSummary};
use piqado::services::ServiceRegistry;
use reqwest::StatusCode;
use serde_json::{json, Value};
use tokio::net::TcpListener;

#[derive(Debug, Clone)]
struct ParsedSse {
    id: Option<String>,
    event: Option<String>,
    data: Value,
}

struct SseReader {
    stream:
        std::pin::Pin<Box<dyn futures::Stream<Item = reqwest::Result<axum::body::Bytes>> + Send>>,
    buf: String,
}

impl SseReader {
    async fn connect(url: &str, last_event_id: Option<&str>) -> Self {
        let client = reqwest::Client::new();
        let mut req = client.get(url);
        if let Some(id) = last_event_id {
            req = req.header("Last-Event-ID", id);
        }
        let resp = req.send().await.unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        Self {
            stream: Box::pin(resp.bytes_stream()),
            buf: String::new(),
        }
    }

    async fn next_event(&mut self) -> ParsedSse {
        tokio::time::timeout(Duration::from_secs(3), async {
            loop {
                if let Some(pos) = self.buf.find("\n\n") {
                    let block = self.buf[..pos].to_string();
                    self.buf.drain(..pos + 2);
                    if let Some(parsed) = parse_sse_block(&block) {
                        return parsed;
                    }
                    continue;
                }
                let chunk = self.stream.next().await.expect("SSE stream ended").unwrap();
                self.buf.push_str(&String::from_utf8_lossy(&chunk));
            }
        })
        .await
        .expect("timed out waiting for SSE event")
    }
}

fn parse_sse_block(block: &str) -> Option<ParsedSse> {
    let mut id = None;
    let mut event = None;
    let mut data_lines = Vec::new();
    for line in block.lines() {
        if line.starts_with(':') || line.is_empty() {
            continue;
        }
        if let Some(rest) = line.strip_prefix("id:") {
            id = Some(rest.trim().to_string());
        } else if let Some(rest) = line.strip_prefix("event:") {
            event = Some(rest.trim().to_string());
        } else if let Some(rest) = line.strip_prefix("data:") {
            data_lines.push(rest.trim());
        }
    }
    if data_lines.is_empty() {
        return None;
    }
    let raw = data_lines.join("\n");
    let data: Value = serde_json::from_str(&raw).unwrap();
    Some(ParsedSse { id, event, data })
}

async fn spawn_server(max_retained: usize) -> (String, ServiceRegistry, Arc<BroadcastEventBus>) {
    let store = Arc::new(MemoryStore::new());
    let bus = Arc::new(BroadcastEventBus::with_retention(64, max_retained));
    let services = ServiceRegistry::with_grace_period(store, bus.clone(), Duration::from_millis(0));

    let app = http::router_with_events(services.clone(), bus.clone());
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });

    (format!("http://{addr}"), services, bus)
}

async fn rpc_call(client: &reqwest::Client, base_url: &str, method: &str, params: Value) -> Value {
    let resp = client
        .post(format!("{base_url}/rpc"))
        .json(&json!({ "method": method, "params": params }))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    resp.json::<Value>().await.unwrap()
}

#[tokio::test]
async fn snapshot_bootstrap_and_scoped_sse_deltas() {
    let (base_url, services, _bus) = spawn_server(128).await;
    let client = reqwest::Client::new();

    // Seed two projects, two tasks in alpha, one task in beta
    rpc_call(
        &client,
        &base_url,
        "project.upsert",
        json!({ "id": "alpha", "name": "Alpha" }),
    )
    .await;
    rpc_call(
        &client,
        &base_url,
        "project.upsert",
        json!({ "id": "beta", "name": "Beta" }),
    )
    .await;
    rpc_call(
        &client,
        &base_url,
        "task.create",
        json!({ "project_id": "alpha", "task_id": "T-1", "title": "Task 1" }),
    )
    .await;
    rpc_call(
        &client,
        &base_url,
        "task.create",
        json!({ "project_id": "alpha", "task_id": "T-2", "title": "Task 2" }),
    )
    .await;
    rpc_call(
        &client,
        &base_url,
        "task.create",
        json!({ "project_id": "beta", "task_id": "T-9", "title": "Beta task" }),
    )
    .await;
    rpc_call(
        &client,
        &base_url,
        "session.attach",
        json!({ "project_id": "alpha", "session_id": "sess-a" }),
    )
    .await;
    rpc_call(
        &client,
        &base_url,
        "session.attach",
        json!({ "project_id": "beta", "session_id": "sess-b" }),
    )
    .await;

    // 1. Bootstrap snapshots include last_seq
    let proj_list = rpc_call(&client, &base_url, "project.list", json!({})).await;
    let list_seq = proj_list["data"]["last_seq"].as_u64().unwrap();
    assert!(list_seq >= 7);
    assert_eq!(proj_list["data"]["projects"].as_array().unwrap().len(), 2);

    let sess_snap = rpc_call(
        &client,
        &base_url,
        "session.snapshot",
        json!({ "session_id": "sess-a" }),
    )
    .await;
    let snap_seq = sess_snap["data"]["last_seq"].as_u64().unwrap();
    assert_eq!(sess_snap["data"]["project"]["id"], "alpha");
    assert_eq!(sess_snap["data"]["tasks"].as_array().unwrap().len(), 2);

    let task_snap = rpc_call(
        &client,
        &base_url,
        "task.snapshot",
        json!({ "task_id": "T-1" }),
    )
    .await;
    assert_eq!(task_snap["data"]["task"]["id"], "T-1");
    assert!(task_snap["data"]["last_seq"].as_u64().unwrap() >= snap_seq);

    // 2. Open two scoped SSE streams
    let mut alpha_t1_sse = SseReader::connect(
        &format!("{base_url}/events?project=alpha&task=T-1"),
        Some(&snap_seq.to_string()),
    )
    .await;
    let mut beta_sse = SseReader::connect(
        &format!("{base_url}/events?project=beta"),
        Some(&snap_seq.to_string()),
    )
    .await;

    // 3. Emit mixed events across alpha/T-2, beta/T-9, and alpha/T-1
    services
        .sessions
        .set_active_task("sess-a", Some("T-2".to_string()))
        .unwrap();
    services
        .sessions
        .set_active_task("sess-b", Some("T-9".to_string()))
        .unwrap();
    services
        .sessions
        .set_active_task("sess-a", Some("T-1".to_string()))
        .unwrap();

    services
        .questions
        .ask(
            "sess-a",
            "T-1",
            AskInput {
                question: "Use typed deltas?".to_string(),
                description: None,
                example: None,
                section: None,
                preamble: None,
                parent: None,
                multiple: false,
                blocking: false,
                exclusive: vec![],
                waits_for: None,
                options: vec![QuestionOption {
                    label: "Yes".to_string(),
                    detail: None,
                    context: None,
                }],
            },
        )
        .unwrap();

    services
        .questions
        .answer("sess-a", "T-1", "Q1", "A", None, AnswerBy::User)
        .unwrap();

    services
        .tasks
        .update_summary(
            "sess-a",
            "T-1",
            vec![TicketSummary {
                title: "Events".to_string(),
                problem: "Refetches".to_string(),
                solution: "Deltas".to_string(),
                end_state: None,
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
        .record_checkpoint("sess-a", "T-1", "send_plan", "Sent Q1")
        .unwrap();

    // 4. Verify beta_sse received ONLY beta's session.active_task
    let beta_ev = beta_sse.next_event().await;
    assert_eq!(beta_ev.event.as_deref(), Some("session.active_task"));
    assert_eq!(beta_ev.data["project_id"], "beta");
    assert_eq!(beta_ev.data["task_id"], "T-9");

    // 5. Verify alpha_t1_sse received ONLY alpha/T-1 deltas in strict monotonic order
    let expected_events = [
        "session.active_task",
        "question.upserted",
        "question.answered",
        "summary.updated",
        "checkpoint.added",
    ];
    let mut prev_seq = snap_seq;
    for expected in expected_events {
        let ev = alpha_t1_sse.next_event().await;
        assert_eq!(ev.event.as_deref(), Some(expected));
        assert_eq!(ev.data["project_id"], "alpha");
        assert_eq!(ev.data["task_id"], "T-1");
        let seq = ev.data["seq"].as_u64().unwrap();
        assert_eq!(ev.id.as_deref(), Some(seq.to_string().as_str()));
        assert!(seq > prev_seq, "expected monotonic seq");
        prev_seq = seq;

        if expected == "question.answered" {
            assert_eq!(ev.data["event"]["code"], "Q1");
            assert_eq!(ev.data["event"]["answer"], "A. Yes");
            assert_eq!(ev.data["event"]["status"], "final");
        }
    }
}

#[tokio::test]
async fn last_event_id_replay_and_resync_required() {
    // Retention buffer holds only 3 events
    let (base_url, services, _bus) = spawn_server(3).await;

    services
        .projects
        .upsert(piqado::domain::UpsertProjectInput {
            id: "p1".to_string(),
            name: "Project 1".to_string(),
            repo_root: None,
        })
        .unwrap(); // seq 1
    services.tasks.create("p1", "T-1", "One").unwrap(); // seq 2

    // Reconnect with Last-Event-ID: 1 -> replays seq 2 cleanly
    let mut replay_sse =
        SseReader::connect(&format!("{base_url}/events?project=p1"), Some("1")).await;
    let ev2 = replay_sse.next_event().await;
    assert_eq!(ev2.event.as_deref(), Some("task.upserted"));
    assert_eq!(ev2.data["seq"], 2);
    assert_eq!(ev2.data["task_id"], "T-1");

    // Push 4 more events (seq 3, 4, 5, 6); retention=3 keeps only [4, 5, 6]
    services.tasks.create("p1", "T-2", "Two").unwrap(); // seq 3
    services.tasks.create("p1", "T-3", "Three").unwrap(); // seq 4
    services.tasks.create("p1", "T-4", "Four").unwrap(); // seq 5
    services.tasks.create("p1", "T-5", "Five").unwrap(); // seq 6

    // Stale Last-Event-ID: 1 -> resync_required
    let mut stale_sse =
        SseReader::connect(&format!("{base_url}/events?project=p1"), Some("1")).await;
    let resync = stale_sse.next_event().await;
    assert_eq!(resync.event.as_deref(), Some("resync_required"));
    assert_eq!(resync.data["reason"], "cursor_expired");
    assert_eq!(resync.data["oldest_available_seq"], 4);
    assert_eq!(resync.data["latest_seq"], 6);

    // Future / post-restart Last-Event-ID (ahead of latest_seq=6) -> resync_required
    let mut future_sse =
        SseReader::connect(&format!("{base_url}/events?project=p1"), Some("999")).await;
    let future_resync = future_sse.next_event().await;
    assert_eq!(future_resync.event.as_deref(), Some("resync_required"));
    assert_eq!(future_resync.data["reason"], "cursor_expired");
    assert_eq!(future_resync.data["oldest_available_seq"], 4);
    assert_eq!(future_resync.data["latest_seq"], 6);

    // Boundary Last-Event-ID: 3 -> replays 4, 5, 6 in exact order
    let mut exact_sse =
        SseReader::connect(&format!("{base_url}/events?project=p1"), Some("3")).await;
    for expected_seq in [4u64, 5, 6] {
        let ev = exact_sse.next_event().await;
        assert_eq!(ev.event.as_deref(), Some("task.upserted"));
        assert_eq!(ev.data["seq"], expected_seq);
    }
}
