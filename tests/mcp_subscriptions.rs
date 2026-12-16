use std::fs;
use std::time::Duration;

use piqado::daemon::spawn_daemon_task;
use rmcp::model::{
    CallToolRequestParams, ClientConfig, Implementation, ProtocolVersion,
    ReadResourceRequestParams, ResourceContents, ServerNotification, SubscriptionFilter,
};
use rmcp::service::{ClientLifecycleMode, ClientServiceExt};
use rmcp::transport::StreamableHttpClientTransport;
use rmcp::ClientHandler;
use tempfile::TempDir;

#[derive(Clone)]
struct SubClient;

impl ClientHandler for SubClient {
    fn get_info(&self) -> ClientConfig {
        ClientConfig::new(Default::default(), Implementation::new("sub-test", "0.1.0"))
            .with_protocol_version(ProtocolVersion::V_2026_07_28)
    }
}

#[tokio::test]
async fn resource_templates_subscriptions_and_live_updates() {
    let tmp = TempDir::new().unwrap();
    let data_dir = tmp.path().join("data");
    fs::create_dir_all(&data_dir).unwrap();

    let (addr, _token, shutdown, handle) = spawn_daemon_task(data_dir, 0).await.unwrap();

    let transport = StreamableHttpClientTransport::from_uri(format!("http://{addr}/mcp"));
    let client = SubClient
        .serve_with_lifecycle(
            transport,
            ClientLifecycleMode::Discover {
                preferred_versions: vec![ProtocolVersion::V_2026_07_28],
            },
        )
        .await
        .unwrap();

    // 1. Verify resource templates
    let templates = client.list_resource_templates(None).await.unwrap();
    let uris: Vec<&str> = templates
        .resource_templates
        .iter()
        .map(|t| t.uri_template.as_str())
        .collect();
    assert!(uris.contains(&"piqado://projects/{id}"));
    assert!(uris.contains(&"piqado://sessions/{id}"));
    assert!(uris.contains(&"piqado://tasks/{id}/questions"));
    assert!(uris.contains(&"piqado://tasks/{id}/todos"));

    // 2. Establish MCP 2.0 subscription via subscriptions/listen
    let mut sub = client
        .listen(
            SubscriptionFilter::builder()
                .resource_subscriptions([
                    "piqado://projects/piqado",
                    "piqado://sessions/sess-sub",
                    "piqado://tasks/T-43/questions",
                ])
                .build(),
        )
        .await
        .unwrap();

    // 3. Mutate v2 state via MCP tools
    let attach_args = serde_json::json!({
        "project_id": "piqado",
        "project_name": "Piqado",
        "session_id": "sess-sub",
    })
    .as_object()
    .unwrap()
    .clone();
    client
        .call_tool(CallToolRequestParams::new("session_attach").with_arguments(attach_args))
        .await
        .unwrap();

    let activate_args = serde_json::json!({
        "session_id": "sess-sub",
        "project_id": "piqado",
        "task_id": "T-43",
        "title": "MCP 2.0",
    })
    .as_object()
    .unwrap()
    .clone();
    client
        .call_tool(CallToolRequestParams::new("task_activate").with_arguments(activate_args))
        .await
        .unwrap();

    // 4. Verify live notifications/resources/updated arrived on the subscription stream
    let mut received = Vec::new();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(3);
    while tokio::time::Instant::now() < deadline {
        if received.iter().any(|u| u == "piqado://projects/piqado")
            && received.iter().any(|u| u == "piqado://sessions/sess-sub")
            && received
                .iter()
                .any(|u| u == "piqado://tasks/T-43/questions")
        {
            break;
        }
        if let Ok(Ok(Some(ServerNotification::ResourceUpdatedNotification(n)))) =
            tokio::time::timeout(Duration::from_millis(300), sub.next()).await
        {
            received.push(n.params.uri);
        }
    }
    assert!(
        received.iter().any(|u| u == "piqado://projects/piqado"),
        "expected project update notification, got: {received:?}"
    );
    assert!(
        received.iter().any(|u| u == "piqado://sessions/sess-sub"),
        "expected session update notification, got: {received:?}"
    );
    assert!(
        received
            .iter()
            .any(|u| u == "piqado://tasks/T-43/questions"),
        "expected task questions update notification, got: {received:?}"
    );

    // 5. Read the live resources back via resources/read
    for uri in [
        "piqado://projects/piqado",
        "piqado://sessions/sess-sub",
        "piqado://tasks/T-43/questions",
        "piqado://tasks/T-43/todos",
    ] {
        let res = client
            .read_resource(ReadResourceRequestParams::new(uri))
            .await
            .unwrap();
        assert!(matches!(
            &res.contents[0],
            ResourceContents::TextResourceContents { .. }
        ));
    }

    sub.cancel().await.unwrap();
    client.cancel().await.unwrap();
    let _ = shutdown.send(());
    let _ = handle.await;
}
