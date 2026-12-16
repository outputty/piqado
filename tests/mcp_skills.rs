use std::fs;

use piqado::daemon::spawn_daemon_task;
use piqado::services::skills::sha256_digest;
use rmcp::model::{
    ClientConfig, GetSkillRequestParams, Implementation, ProtocolVersion,
    ReadResourceDirectoryRequestParams, ReadResourceRequestParams, ResourceContents,
    SkillResources,
};
use rmcp::service::{ClientLifecycleMode, ClientServiceExt};
use rmcp::transport::StreamableHttpClientTransport;
use rmcp::ClientHandler;
use tempfile::TempDir;

#[derive(Clone)]
struct SkillsTestClient;

impl ClientHandler for SkillsTestClient {
    fn get_info(&self) -> ClientConfig {
        ClientConfig::new(
            Default::default(),
            Implementation::new("skills-test", "0.1.0"),
        )
        .with_protocol_version(ProtocolVersion::V_2026_07_28)
    }
}

#[tokio::test]
async fn sep_2640_skills_list_get_read_directory_and_sha256_digest() {
    let tmp = TempDir::new().unwrap();
    let data_dir = tmp.path().join("data");
    fs::create_dir_all(&data_dir).unwrap();

    let (addr, _token, shutdown, handle) = spawn_daemon_task(data_dir, 0).await.unwrap();
    let transport = StreamableHttpClientTransport::from_uri(format!("http://{addr}/mcp"));
    let client = SkillsTestClient
        .serve_with_lifecycle(
            transport,
            ClientLifecycleMode::Discover {
                preferred_versions: vec![ProtocolVersion::V_2026_07_28],
            },
        )
        .await
        .unwrap();

    // 1. Server advertises SEP-2640 skills extension with directoryRead: true
    let info = client.peer_info().unwrap();
    assert_eq!(info.protocol_version, ProtocolVersion::V_2026_07_28);
    let extensions = info
        .capabilities
        .extensions
        .as_ref()
        .expect("expected capabilities.extensions");
    let skills_ext = extensions
        .get("io.modelcontextprotocol/skills")
        .expect("expected io.modelcontextprotocol/skills extension");
    assert_eq!(
        skills_ext.get("directoryRead"),
        Some(&serde_json::json!(true))
    );

    // 2. skills/list returns questions, tasks, sessions and all pass SEP-2640 validation
    let listed = client.list_skills(None).await.unwrap();
    let names: Vec<&str> = listed.skills.iter().map(|s| s.name()).collect();
    assert!(
        names.contains(&"questions"),
        "missing questions skill: {names:?}"
    );
    assert!(names.contains(&"tasks"), "missing tasks skill: {names:?}");
    assert!(
        names.contains(&"sessions"),
        "missing sessions skill: {names:?}"
    );
    for skill in &listed.skills {
        skill.validate().unwrap();
    }

    // 3. skills/get + resources/read + SHA-256 digest match
    let got = client
        .get_skill(GetSkillRequestParams::new("skill://questions/SKILL.md"))
        .await
        .unwrap();
    assert_eq!(got.skill.name(), "questions");
    let expected_digest = match &got.skill.resources {
        SkillResources::Files(files) => files
            .iter()
            .find(|f| f.uri == "skill://questions/SKILL.md")
            .unwrap()
            .digest
            .clone(),
        _ => panic!("expected SkillResources::Files"),
    };

    let res = client
        .read_resource(ReadResourceRequestParams::new("skill://questions/SKILL.md"))
        .await
        .unwrap();
    let text = match &res.contents[0] {
        ResourceContents::TextResourceContents { text, .. } => text.as_str(),
        _ => panic!("expected text contents"),
    };
    assert_eq!(sha256_digest(text.as_bytes()), expected_digest);

    // 4. resources/directory/read on skill://tasks/
    let dir = client
        .read_resource_directory(ReadResourceDirectoryRequestParams::new("skill://tasks/"))
        .await
        .unwrap();
    assert!(dir
        .resources
        .iter()
        .any(|r| r.uri == "skill://tasks/SKILL.md"));

    client.cancel().await.unwrap();
    let _ = shutdown.send(());
    let _ = handle.await;
}
