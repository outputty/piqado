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
