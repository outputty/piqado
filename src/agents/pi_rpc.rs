use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::Command;

use crate::agents::{agent_model, AgentError, SessionContext};
use crate::daemon::DaemonState;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum PiRpcOutput {
    ToolCall {
        id: String,
        name: String,
        #[serde(default)]
        arguments: serde_json::Value,
    },
    Final {
        text: String,
    },
}

/// Requests live `SessionContext` from an attached `pi-piqado` bridge over `/events` (`context_request`)
/// and waits for `bridge.context_response` up to `timeout`.
pub async fn request_context_via_bridge(
    state: &DaemonState,
    workspace_dir: &Path,
    timeout: Duration,
) -> Result<SessionContext, AgentError> {
    let rx = state.register_context_request(workspace_dir).await?;
    match tokio::time::timeout(timeout, rx).await {
        Ok(Ok(ctx)) => Ok(ctx),
        Ok(Err(_)) => Err(AgentError::ContextTimeout {
            timeout_ms: timeout.as_millis() as u64,
        }),
        Err(_) => Err(AgentError::ContextTimeout {
            timeout_ms: timeout.as_millis() as u64,
        }),
    }
}

/// Spawns `pi --mode rpc --no-session` (selecting Neon via `agent_model`) and processes
/// tool callbacks (`revise_question`, `answer_question`, `offer_choices`, `revise_section`, `read_questions`)
/// against `state` until the child emits a `final` message.
pub async fn run_pi_rpc(
    state: &DaemonState,
    workspace_dir: &Path,
    prompt: &str,
    ctx: &SessionContext,
    pi_bin: Option<&Path>,
) -> Result<String, AgentError> {
    let bin = pi_bin
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("pi"));

    let model = agent_model(&ctx.available_models, ctx.session_model.as_deref());
    let mut cmd = Command::new(&bin);
    cmd.arg("--mode")
        .arg("rpc")
        .arg("--no-session")
        .current_dir(workspace_dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    if let Some(ref m) = model {
        cmd.arg("--model").arg(m);
    }

    let mut child = cmd.spawn().map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            AgentError::Unavailable
        } else {
            AgentError::Io(e)
        }
    })?;

    let mut stdin = child
        .stdin
        .take()
        .ok_or_else(|| AgentError::PiRpc("missing child stdin".into()))?;
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| AgentError::PiRpc("missing child stdout".into()))?;

    let init_msg = serde_json::json!({
        "type": "prompt",
        "prompt": prompt,
        "sessionContext": ctx,
        "tools": [
            "revise_question",
            "answer_question",
            "offer_choices",
            "revise_section",
            "read_questions"
        ],
    });
    stdin
        .write_all(format!("{init_msg}\n").as_bytes())
        .await?;
    stdin.flush().await?;

    let mut lines = BufReader::new(stdout).lines();
    let mut final_text = None;

    while let Some(line) = lines.next_line().await? {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Ok(msg) = serde_json::from_str::<PiRpcOutput>(trimmed) {
            match msg {
                PiRpcOutput::ToolCall {
                    id,
                    name,
                    arguments,
                } => {
                    let result = dispatch_agent_tool(state, workspace_dir, &name, arguments).await;
                    let resp = match result {
                        Ok(val) => serde_json::json!({
                            "type": "tool_result",
                            "id": id,
                            "ok": true,
                            "result": val,
                        }),
                        Err(err) => serde_json::json!({
                            "type": "tool_result",
                            "id": id,
                            "ok": false,
                            "error": err,
                        }),
                    };
                    stdin
                        .write_all(format!("{resp}\n").as_bytes())
                        .await?;
                    stdin.flush().await?;
                }
                PiRpcOutput::Final { text } => {
                    final_text = Some(text);
                    break;
                }
            }
        }
    }

    drop(stdin);
    let _ = child.wait().await;

    final_text.ok_or_else(|| AgentError::PiRpc("pi rpc exited without final reply".into()))
}

async fn dispatch_agent_tool(
    state: &DaemonState,
    workspace_dir: &Path,
    name: &str,
    mut args: serde_json::Value,
) -> Result<serde_json::Value, String> {
    if let Some(obj) = args.as_object_mut() {
        obj.entry("workspace_dir")
            .or_insert_with(|| serde_json::json!(workspace_dir));
    }

    match name {
        "revise_question" => {
            let code = args["code"].as_str().unwrap_or_default().to_string();
            let revision = serde_json::json!({
                "question": args.get("question"),
                "description": args.get("description"),
                "example": args.get("example"),
                "options": args.get("options"),
                "multiple": args.get("multiple"),
                "exclusive": args.get("exclusive"),
            });
            state
                .rpc(
                    "board.revise_question",
                    serde_json::json!({
                        "workspace_dir": workspace_dir,
                        "code": code,
                        "revision": revision,
                    }),
                )
                .await
                .map_err(|e| e.to_string())
        }
        "answer_question" => {
            if let Some(obj) = args.as_object_mut() {
                obj.entry("by").or_insert_with(|| serde_json::json!("agent"));
            }
            state
                .rpc("board.answer", args)
                .await
                .map_err(|e| e.to_string())
        }
        "offer_choices" => state
            .rpc("board.offer_choices", args)
            .await
            .map_err(|e| e.to_string()),
        "revise_section" => state
            .rpc("board.revise_section", args)
            .await
            .map_err(|e| e.to_string()),
        "read_questions" => state
            .rpc(
                "board.get",
                serde_json::json!({ "workspace_dir": workspace_dir }),
            )
            .await
            .map_err(|e| e.to_string()),
        other => Err(format!("unknown agent tool: {other}")),
    }
}
