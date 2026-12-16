use std::fs;
use std::sync::Arc;
use std::time::Duration;

use piqado::daemon::{spawn_daemon_task, DaemonClient};
use rmcp::model::{
    CallToolRequestParams, CancelTaskParams, ClientCapabilities, ClientConfig, ContentBlock,
    GetTaskParams, Implementation, ProgressNotificationParam, ProtocolVersion, TaskStatus,
};
use rmcp::service::{ClientLifecycleMode, ClientServiceExt, NotificationContext};
use rmcp::transport::StreamableHttpClientTransport;
use rmcp::{ClientHandler, RoleClient};
use tempfile::TempDir;
use tokio::sync::Mutex;

#[derive(Clone, Default)]
struct TasksTestClient {
    progress: Arc<Mutex<Vec<ProgressNotificationParam>>>,
}

impl ClientHandler for TasksTestClient {
    fn get_info(&self) -> ClientConfig {
        ClientConfig::new(
            ClientCapabilities::builder().enable_tasks().build(),
            Implementation::new("tasks-test", "0.1.0"),
        )
        .with_protocol_version(ProtocolVersion::V_2026_07_28)
    }

    async fn on_progress(
        &self,
        params: ProgressNotificationParam,
        _context: NotificationContext<RoleClient>,
    ) {
        self.progress.lock().await.push(params);
    }
}

#[tokio::test]
async fn structured_outputs_resource_links_and_task_cancellation() {
    let tmp = TempDir::new().unwrap();
    let data_dir = tmp.path().join("data");
    let workspace = tmp.path().join("ws");
    fs::create_dir_all(&workspace).unwrap();

    let (addr, token, shutdown, handle) = spawn_daemon_task(data_dir.clone(), 0).await.unwrap();
    let daemon = DaemonClient::new(addr.to_string(), addr.port(), token, data_dir);

    let handler = TasksTestClient::default();
    let transport = StreamableHttpClientTransport::from_uri(format!("http://{addr}/mcp"));
    let client = handler
        .serve_with_lifecycle(
            transport,
            ClientLifecycleMode::Discover {
                preferred_versions: vec![ProtocolVersion::V_2026_07_28],
            },
        )
        .await
        .unwrap();

    // 1. session_attach returns structuredContent + resource_links
    let attach_res = client
        .call_tool(
            CallToolRequestParams::new("session_attach").with_arguments(
                serde_json::json!({
                    "project_id": "piqado",
                    "session_id": "sess-tasks",
                })
                .as_object()
                .unwrap()
                .clone(),
            ),
        )
        .await
        .unwrap();
    let sc = attach_res
        .structured_content
        .as_ref()
        .expect("expected structuredContent");
    assert_eq!(sc["project"]["id"], "piqado");
    assert_eq!(sc["session"]["id"], "sess-tasks");
    let has_session_link = attach_res.content.iter().any(|c| {
        matches!(
            c,
            ContentBlock::ResourceLink(r) if r.uri == "piqado://sessions/sess-tasks"
        )
    });
    assert!(has_session_link, "expected session resource_link");

    // 2. Non-blocking ask returns structuredContent + resource_link
    let ask_res = client
        .call_tool(
            CallToolRequestParams::new("ask").with_arguments(
                serde_json::json!({
                    "workspace": workspace.to_string_lossy(),
                    "question": "Structured output check?",
                    "options": [{ "label": "Yes" }],
                    "blocking": false,
                    "task_id": "T-struct",
                })
                .as_object()
                .unwrap()
                .clone(),
            ),
        )
        .await
        .unwrap();
    let ask_sc = ask_res
        .structured_content
        .as_ref()
        .expect("expected structuredContent on ask");
    assert_eq!(ask_sc["code"], "Q1");
    assert_eq!(ask_sc["blocking"], false);
    assert!(ask_res.content.iter().any(|c| {
        matches!(
            c,
            ContentBlock::ResourceLink(r) if r.uri == "piqado://tasks/T-struct/questions"
        )
    }));

    // 3. Blocking ask registers an MCP Task that can be inspected via tasks/get and aborted via tasks/cancel
    let client_peer = client.peer().clone();
    let ws_str = workspace.to_string_lossy().to_string();
    let blocking_fut = tokio::spawn(async move {
        client_peer
            .call_tool(
                CallToolRequestParams::new("ask").with_arguments(
                    serde_json::json!({
                        "workspace": ws_str,
                        "question": "Cancel me while waiting",
                        "options": [{ "label": "A" }],
                        "blocking": true,
                        "task_id": "ask-cancel-test",
                    })
                    .as_object()
                    .unwrap()
                    .clone(),
                ),
            )
            .await
    });

    // Wait briefly for the blocking ask to register its MCP Task
    let mut got_working = false;
    let mut last_err = None;
    for _ in 0..20 {
        match client.get_task(GetTaskParams::new("ask-cancel-test")).await {
            Ok(task_res) => {
                if task_res.task.status() == TaskStatus::Working {
                    got_working = true;
                    break;
                }
            }
            Err(e) => last_err = Some(format!("{e:?}")),
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(
        got_working,
        "expected ask-cancel-test task in Working state; last_err={last_err:?}, finished={}",
        blocking_fut.is_finished()
    );

    // Cancel via tasks/cancel -> blocking ask aborts cleanly
    client
        .cancel_task(CancelTaskParams::new("ask-cancel-test"))
        .await
        .unwrap();

    let blocking_outcome = tokio::time::timeout(Duration::from_secs(3), blocking_fut)
        .await
        .expect("blocking ask did not abort promptly on tasks/cancel")
        .unwrap();
    assert!(
        blocking_outcome.is_err(),
        "expected cancelled error from blocking ask"
    );

    let after_cancel = client
        .get_task(GetTaskParams::new("ask-cancel-test"))
        .await
        .unwrap();
    assert_eq!(after_cancel.task.status(), TaskStatus::Cancelled);

    // 4. Blocking ask completes cleanly and updates MCP Task to Completed when answered + plan_sent
    let client_peer2 = client.peer().clone();
    let ws_str2 = workspace.to_string_lossy().to_string();
    let blocking_ok = tokio::spawn(async move {
        client_peer2
            .call_tool(
                CallToolRequestParams::new("ask").with_arguments(
                    serde_json::json!({
                        "workspace": ws_str2,
                        "question": "Complete this blocking task",
                        "options": [{ "label": "Done" }],
                        "blocking": true,
                        "task_id": "ask-complete-test",
                    })
                    .as_object()
                    .unwrap()
                    .clone(),
                ),
            )
            .await
    });

    // Wait until task registers as Working
    for _ in 0..20 {
        if let Ok(t) = client
            .get_task(GetTaskParams::new("ask-complete-test"))
            .await
        {
            if t.task.status() == TaskStatus::Working {
                break;
            }
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }

    // Answer Q3 and send plan on daemon
    daemon
        .rpc(
            "board.answer",
            serde_json::json!({
                "workspace_dir": workspace,
                "code": "Q3",
                "answer": "A",
            }),
        )
        .await
        .unwrap();
    daemon
        .rpc(
            "board.send_plan",
            serde_json::json!({ "workspace_dir": workspace }),
        )
        .await
        .unwrap();

    let completed_res = tokio::time::timeout(Duration::from_secs(3), blocking_ok)
        .await
        .expect("blocking ask did not complete")
        .unwrap()
        .unwrap();
    assert_eq!(
        completed_res.structured_content.as_ref().unwrap()["answer"],
        "A. Done"
    );

    let after_complete = client
        .get_task(GetTaskParams::new("ask-complete-test"))
        .await
        .unwrap();
    assert_eq!(after_complete.task.status(), TaskStatus::Completed);

    client.cancel().await.unwrap();
    let _ = shutdown.send(());
    let _ = handle.await;
}
