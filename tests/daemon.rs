use std::fs;
use std::net::TcpListener;
use std::path::Path;
use std::process::Command;
use std::time::Duration;

use piqado::daemon::{ensure_daemon, state_path, token_path, DaemonStateFile};
use tempfile::TempDir;
use tokio_stream::StreamExt;

fn free_port() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.local_addr().unwrap().port()
}

fn kill_daemon_from_state(data_dir: &Path) {
    let sf = state_path(data_dir);
    if let Ok(raw) = fs::read_to_string(&sf) {
        if let Ok(state) = serde_json::from_str::<DaemonStateFile>(&raw) {
            #[cfg(unix)]
            {
                let _ = Command::new("kill")
                    .arg("-TERM")
                    .arg(state.pid.to_string())
                    .status();
            }
        }
    }
}

#[tokio::test]
async fn auto_starts_daemon_secures_token_serves_health_events_rpc_and_status() {
    let tmp = TempDir::new().unwrap();
    let data_dir = tmp.path().join("data");
    let workspace = tmp.path().join("ws");
    fs::create_dir_all(&workspace).unwrap();

    let port = free_port();
    let bin = Path::new(env!("CARGO_BIN_EXE_piqado"));

    // Auto-start daemon on demand
    let client = ensure_daemon(Some(data_dir.clone()), Some(port), Some(bin))
        .await
        .expect("daemon should auto-start");

    // Verify token file exists with 0600 permissions on Unix
    let tpath = token_path(&data_dir);
    assert!(tpath.exists());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(&tpath).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600, "daemon.token must be 0600");
    }

    // Verify loopback-only address
    assert_eq!(client.addr, format!("127.0.0.1:{port}"));

    // /health returns ok, 0 workspaces, 0 open
    let health = client.health().await.unwrap();
    assert_eq!(health.status, "ok");
    assert_eq!(health.workspaces, 0);
    assert_eq!(health.open, 0);

    // Unauthenticated /rpc and /events are rejected with 401
    let raw_http = reqwest::Client::new();
    let unauth_rpc = raw_http
        .post(format!("{}/rpc", client.base_url()))
        .json(&serde_json::json!({ "method": "board.list", "params": {} }))
        .send()
        .await
        .unwrap();
    assert_eq!(unauth_rpc.status(), reqwest::StatusCode::UNAUTHORIZED);

    let unauth_events = raw_http
        .get(format!("{}/events", client.base_url()))
        .send()
        .await
        .unwrap();
    assert_eq!(unauth_events.status(), reqwest::StatusCode::UNAUTHORIZED);

    // Subscribe to /events (SSE) with bearer token
    let sse_resp = raw_http
        .get(format!("{}/events", client.base_url()))
        .bearer_auth(&client.token)
        .send()
        .await
        .unwrap();
    assert_eq!(sse_resp.status(), reqwest::StatusCode::OK);
    let mut stream = sse_resp.bytes_stream();

    // First chunk should contain the initial `connected` event
    let first = tokio::time::timeout(Duration::from_secs(2), stream.next())
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    let first_text = String::from_utf8_lossy(&first);
    assert!(
        first_text.contains("connected"),
        "expected connected SSE event, got: {first_text}"
    );

    // Ask a question via /rpc -> should persist and emit board_updated SSE event
    let asked = client
        .rpc(
            "board.ask",
            serde_json::json!({
                "workspace_dir": workspace,
                "input": { "question": "Daemon SSE test?" }
            }),
        )
        .await
        .unwrap();
    assert_eq!(asked["code"], "Q1");

    let second = tokio::time::timeout(Duration::from_secs(2), stream.next())
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    let second_text = String::from_utf8_lossy(&second);
    assert!(
        second_text.contains("board_updated"),
        "expected board_updated SSE event, got: {second_text}"
    );

    // board.status returns counts and question metadata
    let bstatus = client
        .rpc(
            "board.status",
            serde_json::json!({ "workspace": workspace }),
        )
        .await
        .unwrap();
    assert_eq!(bstatus["total"], 1);
    assert_eq!(bstatus["open"], 1);
    assert_eq!(bstatus["questions"]["Q1"]["code"], "Q1");

    // Workspace-filtered /events receives `summary_steer` on `board.steer`
    let ws_sse = raw_http
        .get(format!("{}/events", client.base_url()))
        .header("x-piqado-workspace", workspace.to_string_lossy().as_ref())
        .bearer_auth(&client.token)
        .send()
        .await
        .unwrap();
    assert_eq!(ws_sse.status(), reqwest::StatusCode::OK);
    let mut ws_stream = ws_sse.bytes_stream();
    let _ = tokio::time::timeout(Duration::from_secs(2), ws_stream.next())
        .await
        .unwrap();

    client
        .rpc(
            "board.steer",
            serde_json::json!({
                "workspace_dir": workspace,
                "text": "can you see this message",
            }),
        )
        .await
        .unwrap();

    let steer_chunk = tokio::time::timeout(Duration::from_secs(2), ws_stream.next())
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    let steer_text = String::from_utf8_lossy(&steer_chunk);
    assert!(
        steer_text.contains("event: summary_steer")
            && steer_text.contains("can you see this message"),
        "expected summary_steer SSE event, got: {steer_text}"
    );

    // summary.update records the session's reply in the Discussion thread
    let reply_res = client
        .rpc(
            "summary.update",
            serde_json::json!({
                "workspace": workspace,
                "reply": "Yes, I can see it!",
            }),
        )
        .await
        .unwrap();
    assert_eq!(reply_res["appended"], true);
    let board_rec = client
        .rpc("board.get", serde_json::json!({ "workspace": workspace }))
        .await
        .unwrap();
    let thread = board_rec["summary"]["thread"].as_array().unwrap();
    assert_eq!(thread.len(), 2);
    assert_eq!(thread[0]["from"], "user");
    assert_eq!(thread[1]["from"], "session");
    assert_eq!(thread[1]["text"], "Yes, I can see it!");

    // `piqado status` prints running state and workspace counts
    let status_out = Command::new(bin)
        .arg("status")
        .arg("--port")
        .arg(port.to_string())
        .arg("--data-dir")
        .arg(&data_dir)
        .output()
        .unwrap();
    assert!(status_out.status.success());
    let stdout = String::from_utf8_lossy(&status_out.stdout);
    assert_eq!(
        stdout.trim(),
        format!("piqado daemon running on 127.0.0.1:{port} (1 workspaces, 1 open)")
    );

    // Clean up spawned daemon process
    kill_daemon_from_state(&data_dir);
}
