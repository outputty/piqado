use std::fs;
use std::time::Duration;

use piqado::daemon::{spawn_daemon_task, DaemonClient};
use rmcp::model::{CallToolRequestParams, ClientConfig, Implementation, ProtocolVersion};
use rmcp::service::{ClientLifecycleMode, ClientServiceExt};
use rmcp::transport::StreamableHttpClientTransport;
use rmcp::ClientHandler;
use tempfile::TempDir;
use tokio_stream::StreamExt;

#[derive(Clone)]
struct SimpleClient;

impl ClientHandler for SimpleClient {
    fn get_info(&self) -> ClientConfig {
        ClientConfig::new(
            Default::default(),
            Implementation::new("tools-test", "0.1.0"),
        )
        .with_protocol_version(ProtocolVersion::V_2026_07_28)
    }
}

fn args(val: serde_json::Value) -> serde_json::Map<String, serde_json::Value> {
    val.as_object().unwrap().clone()
}

#[tokio::test]
async fn all_8_tools_and_blocking_nonblocking_semantics() {
    let tmp = TempDir::new().unwrap();
    let data_dir = tmp.path().join("data");
    let workspace = tmp.path().join("ws");
    fs::create_dir_all(&workspace).unwrap();

    let (addr, token, shutdown, handle) = spawn_daemon_task(data_dir.clone(), 0).await.unwrap();
    let daemon = DaemonClient::new(addr.to_string(), addr.port(), token.clone(), data_dir);

    let transport = StreamableHttpClientTransport::from_uri(format!("http://{addr}/mcp"));
    let client = SimpleClient
        .serve_with_lifecycle(
            transport,
            ClientLifecycleMode::Discover {
                preferred_versions: vec![ProtocolVersion::V_2026_07_28],
            },
        )
        .await
        .unwrap();

    // Connect an SSE listener (simulating TUI client)
    let sse_resp = reqwest::Client::new()
        .get(format!("http://{addr}/events"))
        .bearer_auth(&token)
        .send()
        .await
        .unwrap();
    let mut sse_stream = sse_resp.bytes_stream();
    let _ = sse_stream.next().await; // connected

    // 1. ask(blocking: false) returns immediately
    let ask1 = client
        .call_tool(
            CallToolRequestParams::new("ask").with_arguments(args(serde_json::json!({
                "workspace": workspace,
                "section": "Export",
                "preamble": "Exporting data.",
                "question": "Format?",
                "options": [{ "label": "CSV" }, { "label": "JSON" }],
                "blocking": false
            }))),
        )
        .await
        .unwrap();
    assert!(serde_json::to_string(&ask1).unwrap().contains("Q1 asked"));

    // 2. revise_question
    client
        .call_tool(
            CallToolRequestParams::new("revise_question").with_arguments(args(serde_json::json!({
                "workspace": workspace,
                "code": "Q1",
                "question": "Which export format?"
            }))),
        )
        .await
        .unwrap();

    // 3. revise_section
    client
        .call_tool(
            CallToolRequestParams::new("revise_section").with_arguments(args(serde_json::json!({
                "workspace": workspace,
                "section": "Export",
                "preamble": "Updated export preamble."
            }))),
        )
        .await
        .unwrap();

    // 4. answer_question saves locally without auto-emitting question_final;
    // explicit board.send_plan emits plan_sent + question_final.
    client
        .call_tool(
            CallToolRequestParams::new("answer_question").with_arguments(args(serde_json::json!({
                "workspace": workspace,
                "code": "Q1",
                "answer": "a",
                "notes": "with headers"
            }))),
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

    // Drain SSE until we see plan_sent / question_final
    let mut saw_plan_sent = false;
    let mut saw_question_final = false;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(3);
    while tokio::time::Instant::now() < deadline && !(saw_plan_sent && saw_question_final) {
        if let Ok(Some(Ok(bytes))) =
            tokio::time::timeout(Duration::from_millis(500), sse_stream.next()).await
        {
            let chunk = String::from_utf8_lossy(&bytes);
            if chunk.contains("plan_sent") {
                saw_plan_sent = true;
            }
            if chunk.contains("question_final") {
                saw_question_final = true;
            }
        }
    }
    assert!(saw_plan_sent, "expected plan_sent SSE event");
    assert!(saw_question_final, "expected question_final SSE event");

    // 5. reopen_question
    client
        .call_tool(
            CallToolRequestParams::new("reopen_question").with_arguments(args(serde_json::json!({
                "workspace": workspace,
                "code": "Q1",
                "why": "need Parquet check"
            }))),
        )
        .await
        .unwrap();

    // 6. drop_question
    client
        .call_tool(
            CallToolRequestParams::new("drop_question").with_arguments(args(serde_json::json!({
                "workspace": workspace,
                "code": "Q1",
                "why": "superseded"
            }))),
        )
        .await
        .unwrap();

    // 7. write_summary
    client
        .call_tool(
            CallToolRequestParams::new("write_summary").with_arguments(args(serde_json::json!({
                "workspace": workspace,
                "tickets": [{
                    "title": "Export CSV",
                    "problem": "No export",
                    "solution": "Add CSV export"
                }],
                "after": "Export"
            }))),
        )
        .await
        .unwrap();

    // 8. ask(blocking: true) stays pending until answered via daemon RPC,
    // even if the TUI SSE client disconnects & reconnects.
    drop(sse_stream);
    let ws_clone = workspace.clone();
    let client_task = tokio::spawn(async move {
        client
            .call_tool(
                CallToolRequestParams::new("ask").with_arguments(args(serde_json::json!({
                    "workspace": ws_clone,
                    "question": "Blocking question?",
                    "options": [{ "label": "Yes" }, { "label": "No" }],
                    "blocking": true
                }))),
            )
            .await
    });

    // Wait briefly for Q2 to be created on daemon
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(
        !client_task.is_finished(),
        "blocking ask must remain pending"
    );

    // Reconnect a new SSE client, then answer Q2 via daemon RPC
    let reconnected = reqwest::Client::new()
        .get(format!("http://{addr}/events"))
        .bearer_auth(&token)
        .send()
        .await
        .unwrap();
    assert_eq!(reconnected.status(), reqwest::StatusCode::OK);

    daemon
        .rpc(
            "board.finalize",
            serde_json::json!({
                "workspace_dir": workspace,
                "code": "Q2",
                "answer": "a"
            }),
        )
        .await
        .unwrap();

    // Answering alone does NOT unblock blocking ask until user consciously sends the plan
    tokio::time::sleep(Duration::from_millis(120)).await;
    assert!(
        !client_task.is_finished(),
        "blocking ask must remain pending until board.send_plan"
    );

    daemon
        .rpc(
            "board.send_plan",
            serde_json::json!({ "workspace_dir": workspace }),
        )
        .await
        .unwrap();

    let blocking_res = tokio::time::timeout(Duration::from_secs(3), client_task)
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    let blocking_txt = serde_json::to_string(&blocking_res).unwrap();
    assert!(blocking_txt.contains("Final answer to Q2: A. Yes"));

    // Verify list_questions sees Q1 (dropped) and Q2 (final)
    let transport2 = StreamableHttpClientTransport::from_uri(format!("http://{addr}/mcp"));
    let client2 = SimpleClient
        .serve_with_lifecycle(
            transport2,
            ClientLifecycleMode::Discover {
                preferred_versions: vec![ProtocolVersion::V_2026_07_28],
            },
        )
        .await
        .unwrap();
    let list_res = client2
        .call_tool(
            CallToolRequestParams::new("list_questions").with_arguments(args(serde_json::json!({
                "workspace": workspace
            }))),
        )
        .await
        .unwrap();
    let list_txt = serde_json::to_string(&list_res).unwrap();
    assert!(list_txt.contains("Q1"));
    assert!(list_txt.contains("Q2"));
    client2.cancel().await.unwrap();

    drop(reconnected);
    let _ = shutdown.send(());
    handle.abort();
}
