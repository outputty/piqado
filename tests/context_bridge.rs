use std::fs;
use std::time::Duration;

use piqado::agents::{agent_model, summary_model, SessionContext};
use piqado::daemon::{spawn_daemon_task_with_state, DaemonClient};
#[allow(deprecated)]
use rmcp::model::{
    CallToolRequestParams, ClientCapabilities, ClientConfig, CreateMessageRequestParams,
    CreateMessageResult, Implementation, ProtocolVersion, Role, SamplingMessageContentBlock,
};
use rmcp::service::RequestContext;
use rmcp::transport::StreamableHttpClientTransport;
use rmcp::{ClientHandler, ErrorData as McpError, RoleClient, ServiceExt};
use tempfile::TempDir;
use tokio_stream::StreamExt;

#[derive(Clone)]
struct SamplingClient;

impl ClientHandler for SamplingClient {
    #[allow(deprecated)]
    fn get_info(&self) -> ClientConfig {
        let caps = ClientCapabilities::builder().enable_sampling().build();
        ClientConfig::new(caps, Implementation::new("sampling-client", "0.1.0"))
            .with_protocol_version(ProtocolVersion::V_2025_11_25)
    }

    #[allow(deprecated)]
    async fn create_message(
        &self,
        request: CreateMessageRequestParams,
        _context: RequestContext<RoleClient>,
    ) -> Result<CreateMessageResult, McpError> {
        let prompt = serde_json::to_string(&request.messages).unwrap_or_default();
        Ok(CreateMessageResult::new(
            rmcp::model::SamplingMessage::new(
                Role::Assistant,
                SamplingMessageContentBlock::text(format!(
                    "Sampling reply based on live session: {prompt}"
                )),
            ),
            "gemini-4-neon".to_string(),
        ))
    }
}

#[tokio::test]
async fn mcp_sampling_and_bridge_context_request_with_pi_rpc_callbacks() {
    let tmp = TempDir::new().unwrap();
    let data_dir = tmp.path().join("data");
    let ws_sampling = tmp.path().join("ws-sampling");
    let ws_bridge = tmp.path().join("ws-bridge");
    fs::create_dir_all(&ws_sampling).unwrap();
    fs::create_dir_all(&ws_bridge).unwrap();

    let (addr, token, state, shutdown, handle) = spawn_daemon_task_with_state(data_dir.clone(), 0)
        .await
        .unwrap();
    let daemon = DaemonClient::new(addr.to_string(), addr.port(), token.clone(), data_dir);

    // 1. MCP client advertising `sampling` -> peer.create_message
    let transport = StreamableHttpClientTransport::from_uri(format!("http://{addr}/mcp"));
    let client = SamplingClient.serve(transport).await.unwrap();

    client
        .call_tool(
            CallToolRequestParams::new("ask").with_arguments(
                serde_json::json!({
                    "workspace": ws_sampling,
                    "question": "Sampling test?"
                })
                .as_object()
                .unwrap()
                .clone(),
            ),
        )
        .await
        .unwrap();

    let sampling_reply = state
        .ask_agent(
            &ws_sampling,
            "Does this break existing sessions?",
            Duration::from_secs(2),
            None,
        )
        .await
        .unwrap();
    assert!(sampling_reply.contains("Sampling reply based on live session"));
    client.cancel().await.unwrap();

    // 2. pi-piqado bridge context_request over /events + pi --mode rpc --no-session (Neon)
    daemon
        .rpc(
            "board.ask",
            serde_json::json!({
                "workspace_dir": ws_bridge,
                "input": {
                    "section": "Export",
                    "preamble": "Initial preamble",
                    "question": "Format?",
                    "options": [{ "label": "CSV" }, { "label": "JSON" }]
                }
            }),
        )
        .await
        .unwrap();

    // Verify Neon & Hydrogen model selection mirrors piqa
    let available = vec![
        "anthropic/claude-opus-5-5".to_string(),
        "antigravity/gemini-4-neon".to_string(),
        "antigravity/gemini-4-hydrogen".to_string(),
    ];
    assert_eq!(
        agent_model(&available, Some("anthropic/claude-opus-5-5")).as_deref(),
        Some("antigravity/gemini-4-neon")
    );
    assert_eq!(
        summary_model(&available, Some("anthropic/claude-opus-5-5")).as_deref(),
        Some("antigravity/gemini-4-hydrogen")
    );

    // Create a mock `pi` RPC script that verifies --mode rpc --no-session --model antigravity/gemini-4-neon
    // and exercises all 5 tool callbacks: read_questions, revise_question, offer_choices, revise_section, answer_question
    let mock_pi = tmp.path().join("mock-pi");
    fs::write(
        &mock_pi,
        r#"#!/usr/bin/env python3
import json, sys

assert "--mode" in sys.argv and "rpc" in sys.argv
assert "--no-session" in sys.argv
assert "--model" in sys.argv and "antigravity/gemini-4-neon" in sys.argv

init = json.loads(sys.stdin.readline())
assert init["sessionContext"]["first_user_message"] == "Build CSV export"

calls = [
    {"type": "tool_call", "id": "1", "name": "read_questions", "arguments": {}},
    {"type": "tool_call", "id": "2", "name": "revise_question", "arguments": {"code": "Q1", "question": "Which export format?"}},
    {"type": "tool_call", "id": "3", "name": "offer_choices", "arguments": {"code": "Q1", "text": "Pick one:", "choices": ["CSV", "JSON"], "multiple": False}},
    {"type": "tool_call", "id": "4", "name": "revise_section", "arguments": {"section": "Export", "preamble": "Updated via RPC"}},
    {"type": "tool_call", "id": "5", "name": "answer_question", "arguments": {"code": "Q1", "answer": "a", "notes": "confirmed by agent"}}
]
for c in calls:
    sys.stdout.write(json.dumps(c) + "\n")
    sys.stdout.flush()
    res = json.loads(sys.stdin.readline())
    assert res["ok"] is True

sys.stdout.write(json.dumps({"type": "final", "text": "Answered Q1 with CSV after checking session context."}) + "\n")
sys.stdout.flush()
"#,
    )
    .unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&mock_pi, fs::Permissions::from_mode(0o755)).unwrap();
    }

    // Listen to /events for `context_request` and respond via bridge.context_response
    let sse_resp = reqwest::Client::new()
        .get(format!("http://{addr}/events"))
        .bearer_auth(&token)
        .send()
        .await
        .unwrap();
    let mut sse_stream = sse_resp.bytes_stream();
    let _ = sse_stream.next().await; // connected

    let bridge_daemon = daemon.clone();
    let bridge_task = tokio::spawn(async move {
        while let Some(Ok(chunk)) = sse_stream.next().await {
            let text = String::from_utf8_lossy(&chunk);
            if text.contains("context_request") {
                for line in text.lines() {
                    if let Some(json_str) = line.strip_prefix("data:") {
                        if let Ok(evt) = serde_json::from_str::<serde_json::Value>(json_str.trim())
                        {
                            if evt["kind"] == "context_request" {
                                let req_id = evt["data"]["request_id"].as_str().unwrap();
                                let ctx = SessionContext {
                                    first_user_message: Some("Build CSV export".into()),
                                    recent_replies: vec!["Using UTF-8".into()],
                                    available_models: vec![
                                        "antigravity/gemini-4-neon".into(),
                                        "antigravity/gemini-4-hydrogen".into(),
                                    ],
                                    session_model: Some("anthropic/claude-opus-5-5".into()),
                                };
                                bridge_daemon
                                    .rpc(
                                        "bridge.context_response",
                                        serde_json::json!({
                                            "request_id": req_id,
                                            "session_context": ctx,
                                        }),
                                    )
                                    .await
                                    .unwrap();
                                return;
                            }
                        }
                    }
                }
            }
        }
    });

    let reply = state
        .ask_agent(
            &ws_bridge,
            "Should we use CSV?",
            Duration::from_secs(3),
            Some(&mock_pi),
        )
        .await
        .unwrap();
    assert!(reply.contains("Answered Q1 with CSV"));
    bridge_task.await.unwrap();

    // Verify tool callbacks mutated the board
    let board_val = daemon
        .rpc(
            "board.get",
            serde_json::json!({ "workspace_dir": ws_bridge }),
        )
        .await
        .unwrap();
    assert_eq!(board_val["questions"][0]["answer"], "A. CSV");
    assert_eq!(board_val["sections"][0]["preamble"], "Updated via RPC");

    let _ = shutdown.send(());
    handle.abort();
}

#[tokio::test]
async fn discussion_steer_spawns_child_agent_with_real_pi_rpc_events_and_no_session_steer() {
    let tmp = TempDir::new().unwrap();
    let data_dir = tmp.path().join("data");
    let ws = tmp.path().join("ws-discussion");
    fs::create_dir_all(&ws).unwrap();

    // Mock real `pi --mode rpc --no-session --tools read,grep,find,ls` protocol
    let mock_pi = tmp.path().join("mock-real-pi");
    fs::write(
        &mock_pi,
        r#"#!/usr/bin/env python3
import json, os, sys

assert "--mode" in sys.argv and "rpc" in sys.argv
assert "--no-session" in sys.argv
assert "--exclude-tools" in sys.argv
assert os.environ.get("PIQADO_CHILD_AGENT") == "1"
assert os.environ.get("PIQADO_URL", "").startswith("http://")
assert os.environ.get("PIQADO_DATA_DIR")

pid = os.getpid()
for idx, raw in enumerate(sys.stdin):
    raw = raw.strip()
    if not raw:
        continue
    init = json.loads(raw)
    assert init["type"] == "prompt"
    if idx == 0:
        assert "Build CSV export" in init["message"]
        assert "can you see this message" in init["message"]
        reply = f"Yes, replying directly in Discussion! (pid={pid})\n[[choices: Add question | Explain more]]"
    else:
        reply = f"Warm follow-up! (pid={pid})"
    sys.stdout.write(json.dumps({"type": "response", "command": "prompt", "success": True}) + "\n")
    sys.stdout.write(json.dumps({
        "type": "message_end",
        "message": {"role": "assistant", "content": [{"type": "text", "text": reply}]}
    }) + "\n")
    sys.stdout.write(json.dumps({"type": "agent_end", "messages": []}) + "\n")
    sys.stdout.flush()
"#,
    )
    .unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&mock_pi, fs::Permissions::from_mode(0o755)).unwrap();
    }
    std::env::set_var("PIQADO_PI_BIN", &mock_pi);

    let (addr, token, _state, shutdown, handle) = spawn_daemon_task_with_state(data_dir.clone(), 0)
        .await
        .unwrap();
    let daemon = DaemonClient::new(addr.to_string(), addr.port(), token.clone(), data_dir);

    let sse_resp = reqwest::Client::new()
        .get(format!("http://{addr}/events"))
        .header("x-piqado-workspace", ws.to_string_lossy().as_ref())
        .bearer_auth(&token)
        .send()
        .await
        .unwrap();
    let mut sse_stream = sse_resp.bytes_stream();
    let _ = sse_stream.next().await; // connected

    let bridge_daemon = daemon.clone();
    let sse_task = tokio::spawn(async move {
        let mut saw_summary_steer = false;
        let mut saw_discussion_replied = false;
        while let Some(Ok(chunk)) = sse_stream.next().await {
            let text = String::from_utf8_lossy(&chunk);
            if text.contains("event: summary_steer") {
                saw_summary_steer = true;
            }
            for line in text.lines() {
                if let Some(json_str) = line.strip_prefix("data:") {
                    if let Ok(evt) = serde_json::from_str::<serde_json::Value>(json_str.trim()) {
                        if evt["kind"] == "context_request" {
                            let req_id = evt["data"]["request_id"].as_str().unwrap();
                            // Exercise camelCase `context.respond` payload sent by pi-piqado
                            bridge_daemon
                                .rpc(
                                    "context.respond",
                                    serde_json::json!({
                                        "requestId": req_id,
                                        "firstUserMessage": "Build CSV export",
                                        "recentReplies": ["Using UTF-8"],
                                        "availableModels": ["antigravity/gemini-4-neon"],
                                        "activeModel": "antigravity/gemini-4-neon",
                                    }),
                                )
                                .await
                                .unwrap();
                        } else if evt["kind"] == "board_updated"
                            && evt["data"]["reason"] == "discussion_replied"
                        {
                            saw_discussion_replied = true;
                            return (saw_summary_steer, saw_discussion_replied);
                        }
                    }
                }
            }
        }
        (saw_summary_steer, saw_discussion_replied)
    });

    daemon
        .rpc(
            "board.steer",
            serde_json::json!({
                "workspace_dir": ws,
                "text": "can you see this message",
            }),
        )
        .await
        .unwrap();

    let (saw_summary_steer, saw_discussion_replied) =
        tokio::time::timeout(Duration::from_secs(5), sse_task)
            .await
            .unwrap()
            .unwrap();
    assert!(
        !saw_summary_steer,
        "board.steer must not emit summary_steer"
    );
    assert!(saw_discussion_replied, "expected discussion_replied event");

    let board_val = daemon
        .rpc("board.get", serde_json::json!({ "workspace_dir": ws }))
        .await
        .unwrap();
    let thread = board_val["summary"]["thread"].as_array().unwrap();
    assert_eq!(thread.len(), 2);
    assert_eq!(thread[0]["from"], "user");
    assert_eq!(thread[0]["text"], "can you see this message");
    assert_eq!(thread[1]["from"], "agent");
    let first_reply = thread[1]["text"].as_str().unwrap().to_string();
    assert!(first_reply.starts_with("Yes, replying directly in Discussion! (pid="));
    assert_eq!(
        thread[1]["choices"],
        serde_json::json!(["Add question", "Explain more"])
    );

    // Clicking a Discussion choice button picks it, appends user turn, and reuses the warm child PID
    daemon
        .rpc(
            "board.pick_discussion_choice",
            serde_json::json!({
                "workspace_dir": ws,
                "index": 1,
                "choice": "Add question",
            }),
        )
        .await
        .unwrap();
    let mut second_reply = String::new();
    for _ in 0..40 {
        let b = daemon
            .rpc("board.get", serde_json::json!({ "workspace_dir": ws }))
            .await
            .unwrap();
        let t = b["summary"]["thread"].as_array().unwrap();
        if t.len() >= 4 {
            assert_eq!(t[1]["picked"], serde_json::json!(["Add question"]));
            assert_eq!(t[2]["from"], "user");
            assert_eq!(t[2]["text"], "Add question");
            second_reply = t[3]["text"].as_str().unwrap().to_string();
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let pid_suffix = first_reply.split("(pid=").nth(1).unwrap();
    assert_eq!(second_reply, format!("Warm follow-up! (pid={pid_suffix}"));

    std::env::remove_var("PIQADO_PI_BIN");
    let _ = shutdown.send(());
    handle.abort();
}
