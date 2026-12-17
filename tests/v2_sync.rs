use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use piqado::adapters::events::BroadcastEventBus;
use piqado::adapters::storage::SqliteStore;
use piqado::daemon::DaemonState;
use piqado::domain::{
    CreateTodoInput, ExternalLink, RemoteTodoRecord, SyncError, SyncPullResult, SyncState,
    TodoFilter, TodoItem, TodoKind, TodoStatus, UpdateTodoInput, UpsertProjectInput,
};
use piqado::mcp::PiqadoMcpServer;
use piqado::ports::SyncProvider;
use piqado::services::ServiceRegistry;
use rmcp::model::{
    CallToolRequestParams, ClientCapabilities, ClientConfig, GetTaskParams, Implementation,
    NumberOrString, ProgressNotificationParam, ProgressToken, ProtocolVersion,
    ReadResourceRequestParams, RequestMetaObject, TaskStatus as McpTaskStatus,
};
use rmcp::service::{ClientLifecycleMode, ClientServiceExt, NotificationContext, ServiceExt};
use rmcp::{ClientHandler, RoleClient};
use tempfile::TempDir;

#[derive(Default)]
struct MockProviderState {
    remote_items: Vec<RemoteTodoRecord>,
    next_cursor: Option<String>,
    pushed: HashMap<String, (String, String)>, // external_id -> (subject, etag)
    force_push_conflict: bool,
    push_counter: usize,
}

#[derive(Clone, Default)]
struct MockSyncProvider {
    state: Arc<Mutex<MockProviderState>>,
}

impl MockSyncProvider {
    fn set_remote(&self, items: Vec<RemoteTodoRecord>, next_cursor: Option<String>) {
        let mut guard = self.state.lock().unwrap();
        guard.remote_items = items;
        guard.next_cursor = next_cursor;
    }

    fn set_force_push_conflict(&self, conflict: bool) {
        self.state.lock().unwrap().force_push_conflict = conflict;
    }
}

#[async_trait]
impl SyncProvider for MockSyncProvider {
    fn name(&self) -> &'static str {
        "mock-github"
    }

    async fn pull(
        &self,
        _project_id: &str,
        _cursor: Option<&str>,
    ) -> Result<SyncPullResult, SyncError> {
        let guard = self.state.lock().unwrap();
        Ok(SyncPullResult {
            items: guard.remote_items.clone(),
            next_cursor: guard.next_cursor.clone(),
        })
    }

    async fn push(&self, item: &TodoItem) -> Result<ExternalLink, SyncError> {
        let mut guard = self.state.lock().unwrap();
        if guard.force_push_conflict {
            return Err(SyncError::Conflict {
                external_id: item
                    .external
                    .as_ref()
                    .map(|e| e.external_id.clone())
                    .unwrap_or_else(|| item.id.clone()),
                local_etag: item.external.as_ref().and_then(|e| e.etag.clone()),
                remote_etag: Some("etag-remote-newer".into()),
            });
        }

        guard.push_counter += 1;
        let ext_id = item
            .external
            .as_ref()
            .map(|e| e.external_id.clone())
            .unwrap_or_else(|| format!("GH-{}", 100 + guard.push_counter));
        let etag = format!("etag-v{}", guard.push_counter);
        guard
            .pushed
            .insert(ext_id.clone(), (item.subject.clone(), etag.clone()));

        Ok(ExternalLink {
            provider: self.name().to_string(),
            external_id: ext_id.clone(),
            external_url: Some(format!(
                "https://github.com/outputty/piqado/issues/{ext_id}"
            )),
            etag: Some(etag),
            sync_state: SyncState::Synced,
            last_synced_at: None,
        })
    }
}

#[tokio::test]
async fn sync_provider_pull_push_idempotent_mapping_and_etag_conflicts() {
    let tmp = TempDir::new().unwrap();
    let store = Arc::new(SqliteStore::open(tmp.path().join("sync.db")).unwrap());
    let bus = Arc::new(BroadcastEventBus::default());
    let services = ServiceRegistry::new(store, bus);

    services
        .projects
        .upsert(UpsertProjectInput {
            id: "proj-sync".into(),
            name: "Sync Demo".into(),
            repo_root: None,
        })
        .unwrap();
    services
        .tasks
        .create("proj-sync", "task-sync", "Main task")
        .unwrap();

    let provider = Arc::new(MockSyncProvider::default());
    services.sync.register_provider(provider.clone()).unwrap();
    assert_eq!(
        services.sync.list_providers().unwrap(),
        vec!["mock-github".to_string()]
    );

    // Seed 2 remote items (parent + child)
    provider.set_remote(
        vec![
            RemoteTodoRecord {
                external_id: "GH-1".into(),
                external_url: Some("https://github.com/outputty/piqado/issues/1".into()),
                etag: Some("etag-1".into()),
                task_id: None,
                parent_external_id: None,
                kind: TodoKind::Ticket,
                subject: "Remote Epic".into(),
                status: TodoStatus::InProgress,
                plan: Some("Plan from GitHub".into()),
                summary: None,
                pr_url: None,
            },
            RemoteTodoRecord {
                external_id: "GH-2".into(),
                external_url: Some("https://github.com/outputty/piqado/issues/2".into()),
                etag: Some("etag-2".into()),
                task_id: None,
                parent_external_id: Some("GH-1".into()),
                kind: TodoKind::Step,
                subject: "Remote Child".into(),
                status: TodoStatus::Pending,
                plan: None,
                summary: None,
                pr_url: None,
            },
        ],
        Some("cursor-1".into()),
    );

    // Create 1 local-only todo to be pushed
    let local_todo = services
        .todos
        .create(CreateTodoInput {
            id: Some("local-1".into()),
            task_id: "task-sync".into(),
            parent_id: None,
            kind: TodoKind::Step,
            subject: "Local task to push".into(),
            status: None,
            plan: None,
            summary: None,
            code_example: None,
            blocked_by: vec![],
            blocked_reason: None,
            pr_url: None,
            external: None,
            ..Default::default()
        })
        .unwrap();

    let mut progress_messages = Vec::new();
    let report = services
        .sync
        .run_sync("proj-sync", "mock-github", None, |_, _, msg| {
            progress_messages.push(msg);
        })
        .await
        .unwrap();
    assert_eq!(report.pulled, 2);
    assert_eq!(report.pushed, 1);
    assert_eq!(report.conflicts, 0);
    assert_eq!(report.cursor.as_deref(), Some("cursor-1"));
    assert!(!progress_messages.is_empty());

    // Verify parent_external_id resolved to local parent_id
    let todos = services
        .todos
        .list_by_task("task-sync", TodoFilter::All)
        .unwrap();
    assert_eq!(todos.len(), 3);
    let epic = todos
        .iter()
        .find(|t| t.external.as_ref().map(|e| e.external_id.as_str()) == Some("GH-1"))
        .unwrap();
    let child = todos
        .iter()
        .find(|t| t.external.as_ref().map(|e| e.external_id.as_str()) == Some("GH-2"))
        .unwrap();
    assert_eq!(child.parent_id.as_deref(), Some(epic.id.as_str()));

    let pushed_local = services.todos.get(&local_todo.id).unwrap();
    assert_eq!(
        pushed_local.external.as_ref().unwrap().sync_state,
        SyncState::Synced
    );

    // Re-running sync with the same remote items must be idempotent (still 3 todos, 0 pushed)
    let report2 = services
        .sync
        .run_sync("proj-sync", "mock-github", None, |_, _, _| {})
        .await
        .unwrap();
    assert_eq!(report2.pulled, 2);
    assert_eq!(report2.pushed, 0);
    assert_eq!(
        services
            .todos
            .list_by_task("task-sync", TodoFilter::All)
            .unwrap()
            .len(),
        3
    );

    // ETag conflict detection on pull: edit epic locally (PendingPush) AND change remote ETag
    services
        .todos
        .update(
            &epic.id,
            UpdateTodoInput {
                subject: Some("Local edited epic".into()),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(
        services
            .todos
            .get(&epic.id)
            .unwrap()
            .external
            .unwrap()
            .sync_state,
        SyncState::PendingPush
    );

    provider.set_remote(
        vec![RemoteTodoRecord {
            external_id: "GH-1".into(),
            external_url: Some("https://github.com/outputty/piqado/issues/1".into()),
            etag: Some("etag-1-remote-changed".into()),
            task_id: None,
            parent_external_id: None,
            kind: TodoKind::Ticket,
            subject: "Remote edited epic".into(),
            status: TodoStatus::InProgress,
            plan: None,
            summary: None,
            pr_url: None,
        }],
        Some("cursor-2".into()),
    );

    let report3 = services
        .sync
        .run_sync("proj-sync", "mock-github", None, |_, _, _| {})
        .await
        .unwrap();
    assert_eq!(report3.conflicts, 1);
    let conflicted = services.todos.get(&epic.id).unwrap();
    assert_eq!(
        conflicted.external.as_ref().unwrap().sync_state,
        SyncState::Conflict
    );

    // Re-running sync must preserve SyncState::Conflict without overwriting local state
    let report3b = services
        .sync
        .run_sync("proj-sync", "mock-github", None, |_, _, _| {})
        .await
        .unwrap();
    assert_eq!(report3b.conflicts, 1);
    assert_eq!(
        services
            .todos
            .get(&epic.id)
            .unwrap()
            .external
            .unwrap()
            .sync_state,
        SyncState::Conflict
    );

    // ETag conflict detection on push
    services
        .todos
        .update(
            &child.id,
            UpdateTodoInput {
                subject: Some("Child edited locally".into()),
                ..Default::default()
            },
        )
        .unwrap();
    provider.set_remote(vec![], Some("cursor-3".into()));
    provider.set_force_push_conflict(true);
    let report4 = services
        .sync
        .run_sync("proj-sync", "mock-github", None, |_, _, _| {})
        .await
        .unwrap();
    assert_eq!(report4.conflicts, 1);
    assert_eq!(
        services
            .todos
            .get(&child.id)
            .unwrap()
            .external
            .unwrap()
            .sync_state,
        SyncState::Conflict
    );
}

#[derive(Clone, Default)]
struct ProgressCapturingClient {
    progress_events: Arc<Mutex<Vec<ProgressNotificationParam>>>,
}

impl ClientHandler for ProgressCapturingClient {
    fn get_info(&self) -> ClientConfig {
        ClientConfig::new(
            ClientCapabilities::builder().enable_tasks().build(),
            Implementation::new("sync-test-client", "0.1.0"),
        )
        .with_protocol_version(ProtocolVersion::V_2026_07_28)
    }

    async fn on_progress(
        &self,
        params: ProgressNotificationParam,
        _context: NotificationContext<RoleClient>,
    ) {
        self.progress_events.lock().unwrap().push(params);
    }
}

#[tokio::test]
async fn mcp_sync_run_reports_progress_and_completes_mcp_task() {
    let tmp = TempDir::new().unwrap();
    let state = DaemonState::in_process(tmp.path().join("data")).unwrap();

    // Register mock provider on the daemon's v2 services
    let services = state.v2_services.as_ref().unwrap();
    services
        .projects
        .upsert(UpsertProjectInput {
            id: "p-mcp".into(),
            name: "MCP Sync".into(),
            repo_root: None,
        })
        .unwrap();
    services
        .tasks
        .create("p-mcp", "t-mcp", "Sync via MCP")
        .unwrap();

    let provider = Arc::new(MockSyncProvider::default());
    provider.set_remote(
        vec![RemoteTodoRecord {
            external_id: "LIN-42".into(),
            external_url: Some("https://linear.app/outputty/issue/LIN-42".into()),
            etag: Some("etag-42".into()),
            task_id: None,
            parent_external_id: None,
            kind: TodoKind::Ticket,
            subject: "Synced from Linear".into(),
            status: TodoStatus::Pending,
            plan: None,
            summary: None,
            pr_url: None,
        }],
        Some("cur-42".into()),
    );
    services.sync.register_provider(provider).unwrap();

    let server = PiqadoMcpServer::in_process(state);
    let (client_io, server_io) = tokio::io::duplex(64 * 1024);
    let server_handle = tokio::spawn(async move {
        let running = server.serve(server_io).await.unwrap();
        let _ = running.waiting().await;
    });

    let progress_events = Arc::new(Mutex::new(Vec::new()));
    let client_handler = ProgressCapturingClient {
        progress_events: progress_events.clone(),
    };
    let client = client_handler
        .serve_with_lifecycle(
            client_io,
            ClientLifecycleMode::Discover {
                preferred_versions: vec![ProtocolVersion::V_2026_07_28],
            },
        )
        .await
        .unwrap();

    let mut meta = RequestMetaObject::default();
    meta.set_progress_token(ProgressToken(NumberOrString::String("sync-prog-1".into())));

    let mut call_params = CallToolRequestParams::new("sync_run").with_arguments(
        serde_json::json!({
            "project_id": "p-mcp",
            "provider": "mock-github",
            "mcp_task_id": "sync-task-42"
        })
        .as_object()
        .unwrap()
        .clone(),
    );
    call_params.meta = Some(meta);

    let res = client.call_tool(call_params).await.unwrap();

    let structured = res.structured_content.expect("expected structured_content");
    assert_eq!(structured["mcp_task_id"], "sync-task-42");
    assert_eq!(structured["report"]["pulled"], 1);

    // Verify MCP Task state via tasks/get
    let task_res = client
        .get_task(GetTaskParams::new("sync-task-42"))
        .await
        .unwrap();
    assert_eq!(task_res.task.status(), McpTaskStatus::Completed);

    // Verify notifications/progress were delivered
    assert!(
        !progress_events.lock().unwrap().is_empty(),
        "expected notifications/progress during sync_run"
    );

    // Verify piqado://tasks/t-mcp/todos resource now contains the synced todo
    let todos_res = client
        .read_resource(ReadResourceRequestParams::new("piqado://tasks/t-mcp/todos"))
        .await
        .unwrap();
    let text = match &todos_res.contents[0] {
        rmcp::model::ResourceContents::TextResourceContents { text, .. } => text.clone(),
        _ => panic!("expected text"),
    };
    assert!(text.contains("Synced from Linear"));

    let _ = client.cancel().await;
    server_handle.abort();
}
