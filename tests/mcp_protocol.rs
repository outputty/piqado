use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use piqado::daemon::{spawn_daemon_task, state_path, DaemonStateFile};
#[allow(deprecated)]
use rmcp::model::{
    CallToolRequestParams, ClientCapabilities, ClientConfig, Implementation, ListRootsResult,
    ProtocolVersion, ReadResourceRequestParams, RequestMetaObject, Root, SubscriptionFilter,
};
use rmcp::service::{ClientLifecycleMode, ClientServiceExt, RequestContext};
use rmcp::transport::child_process::TokioChildProcess;
use rmcp::transport::streamable_http_client::StreamableHttpClientTransportConfig;
use rmcp::transport::StreamableHttpClientTransport;
use rmcp::{ClientHandler, ErrorData as McpError, RoleClient};
use tempfile::TempDir;

#[derive(Clone)]
struct RootsClient {
    root_dir: Option<PathBuf>,
}

impl ClientHandler for RootsClient {
    #[allow(deprecated)]
    fn get_info(&self) -> ClientConfig {
        let caps = if self.root_dir.is_some() {
            ClientCapabilities::builder().enable_roots().build()
        } else {
            ClientCapabilities::default()
        };
        ClientConfig::new(caps, Implementation::new("test-client", "0.1.0"))
            .with_protocol_version(ProtocolVersion::V_2026_07_28)
    }

    #[allow(deprecated)]
    async fn list_roots(
        &self,
        _context: RequestContext<RoleClient>,
    ) -> Result<ListRootsResult, McpError> {
        let roots = match &self.root_dir {
            Some(dir) => vec![Root::new(format!("file://{}", dir.display()))],
            None => Vec::new(),
        };
        Ok(ListRootsResult::new(roots))
    }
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
async fn streamable_http_negotiates_2026_07_28_discover_listen_roots_header_and_skill() {
    let tmp = TempDir::new().unwrap();
    let data_dir = tmp.path().join("data");
    let ws_roots = tmp.path().join("ws-roots");
    let ws_header = tmp.path().join("ws-header");
    fs::create_dir_all(&ws_roots).unwrap();
    fs::create_dir_all(&ws_header).unwrap();

    let (addr, _token, shutdown, handle) = spawn_daemon_task(data_dir, 0).await.unwrap();
    let mcp_url = format!("http://{addr}/mcp");

    // 1. Connect with MCP roots
    let transport = StreamableHttpClientTransport::from_uri(mcp_url.clone());
    let client = RootsClient {
        root_dir: Some(ws_roots.clone()),
    }
    .serve_with_lifecycle(
        transport,
        ClientLifecycleMode::Discover {
            preferred_versions: vec![ProtocolVersion::V_2026_07_28],
        },
    )
    .await
    .unwrap();

    let info = client.peer_info().unwrap();
    assert_eq!(info.protocol_version, ProtocolVersion::V_2026_07_28);
    assert!(info
        .instructions
        .as_deref()
        .unwrap_or("")
        .contains("Put every question to the user with `ask`"));

    // server/discover
    let discovered = client.discover(RequestMetaObject::default()).await.unwrap();
    assert!(discovered.capabilities.tools.is_some());
    assert_eq!(client.list_all_tools().await.unwrap().len(), 10);

    // subscriptions/listen
    let mut sub = client.listen(SubscriptionFilter::default()).await.unwrap();
    sub.cancel().await.unwrap();

    // Bundled resource piqado://skills/questions
    let resources = client.list_resources(None).await.unwrap();
    assert!(resources
        .resources
        .iter()
        .any(|r| r.uri == "piqado://skills/questions"));
    let read_res = client
        .read_resource(ReadResourceRequestParams::new("piqado://skills/questions"))
        .await
        .unwrap();
    let content_json = serde_json::to_string(&read_res).unwrap();
    assert!(content_json.contains("piqado"));

    // Workspace derived from MCP roots
    let res = client
        .call_tool(
            CallToolRequestParams::new("ask").with_arguments(
                serde_json::json!({ "question": "Roots workspace?" })
                    .as_object()
                    .unwrap()
                    .clone(),
            ),
        )
        .await
        .unwrap();
    let txt = serde_json::to_string(&res).unwrap();
    assert!(txt.contains("Q1 asked"));
    client.cancel().await.unwrap();

    // 2. Connect with X-Piqado-Workspace HTTP header
    let mut headers = reqwest::header::HeaderMap::new();
    headers.insert(
        "x-piqado-workspace",
        ws_header.to_str().unwrap().parse().unwrap(),
    );
    let http_client = reqwest::Client::builder()
        .default_headers(headers)
        .build()
        .unwrap();
    let transport2 = StreamableHttpClientTransport::with_client(
        http_client,
        StreamableHttpClientTransportConfig::with_uri(mcp_url),
    );
    let client2 = RootsClient { root_dir: None }
        .serve_with_lifecycle(
            transport2,
            ClientLifecycleMode::Discover {
                preferred_versions: vec![ProtocolVersion::V_2026_07_28],
            },
        )
        .await
        .unwrap();
    let res2 = client2
        .call_tool(
            CallToolRequestParams::new("ask").with_arguments(
                serde_json::json!({ "question": "Header workspace?" })
                    .as_object()
                    .unwrap()
                    .clone(),
            ),
        )
        .await
        .unwrap();
    let txt2 = serde_json::to_string(&res2).unwrap();
    // Separate workspace so it gets Q1 again!
    assert!(txt2.contains("Q1 asked"));
    client2.cancel().await.unwrap();

    let _ = shutdown.send(());
    let _ = handle.await;
}

#[tokio::test]
async fn stdio_shim_negotiates_2026_07_28_and_derives_workspace() {
    let tmp = TempDir::new().unwrap();
    let data_dir = tmp.path().join("data");
    let workspace = tmp.path().join("ws-stdio");
    fs::create_dir_all(&workspace).unwrap();

    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    drop(listener);

    let bin = env!("CARGO_BIN_EXE_piqado");
    let mut cmd = tokio::process::Command::new(bin);
    cmd.arg("mcp")
        .arg("--workspace")
        .arg(&workspace)
        .arg("--port")
        .arg(port.to_string())
        .arg("--data-dir")
        .arg(&data_dir);

    let transport = TokioChildProcess::new(cmd).unwrap();
    let client = RootsClient { root_dir: None }
        .serve_with_lifecycle(
            transport,
            ClientLifecycleMode::Discover {
                preferred_versions: vec![ProtocolVersion::V_2026_07_28],
            },
        )
        .await
        .unwrap();

    let info = client.peer_info().unwrap();
    assert_eq!(info.protocol_version, ProtocolVersion::V_2026_07_28);

    let discovered = client.discover(RequestMetaObject::default()).await.unwrap();
    assert!(discovered.capabilities.tools.is_some());
    assert_eq!(client.list_all_tools().await.unwrap().len(), 10);

    let mut sub = client.listen(SubscriptionFilter::default()).await.unwrap();
    sub.cancel().await.unwrap();

    let res = client
        .call_tool(
            CallToolRequestParams::new("ask").with_arguments(
                serde_json::json!({ "question": "Stdio workspace?" })
                    .as_object()
                    .unwrap()
                    .clone(),
            ),
        )
        .await
        .unwrap();
    assert!(serde_json::to_string(&res).unwrap().contains("Q1 asked"));

    client.cancel().await.unwrap();
    kill_daemon_from_state(&data_dir);
}
