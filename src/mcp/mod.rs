pub mod resources;
pub mod skills;
pub mod stdio;
pub mod tools;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use chrono::Utc;
use futures::StreamExt as _;
use rmcp::handler::server::router::tool::ToolRouter;
use rmcp::model::{
    CancelTaskParams, CancelledNotificationParam, DetailedTask, GetSkillRequestParams,
    GetSkillResult, GetTaskParams, GetTaskResult, Implementation, JsonObject,
    ListResourceTemplatesResult, ListResourcesResult, ListSkillsResult, PaginatedRequestParams,
    ProtocolVersion, ReadResourceDirectoryRequestParams, ReadResourceDirectoryResult,
    ReadResourceRequestParams, ReadResourceResponse, ServerCapabilities, ServerConfig,
    SubscriptionFilter, Task as McpTask, TaskPayload, TaskStatus as McpTaskStatus,
};
use rmcp::service::{NotificationContext, RequestContext, SubscriptionContext};
use rmcp::{tool_handler, ErrorData as McpError, RoleServer, ServerHandler};
use tokio::sync::Notify;

use crate::board::Question;
use crate::daemon::{DaemonClient, DaemonState};
use crate::domain::EventEnvelope;
use crate::services::SkillService;
use crate::store::BoardRecord;

pub const QUESTIONS_SKILL: &str = include_str!("../../skills/questions/SKILL.md");
pub const QUESTIONS_SKILL_URI: &str = "piqado://skills/questions";

#[derive(Clone)]
pub enum BoardBackend {
    InProcess(Box<DaemonState>),
    Remote(DaemonClient),
}

impl BoardBackend {
    pub async fn rpc(
        &self,
        method: &str,
        params: serde_json::Value,
    ) -> Result<serde_json::Value, McpError> {
        match self {
            BoardBackend::InProcess(state) => state
                .rpc(method, params)
                .await
                .map_err(|e| McpError::invalid_params(e.to_string(), None)),
            BoardBackend::Remote(client) => client
                .rpc(method, params)
                .await
                .map_err(|e| McpError::invalid_params(e.to_string(), None)),
        }
    }

    pub async fn v2_rpc(
        &self,
        method: &str,
        params: serde_json::Value,
    ) -> Result<serde_json::Value, McpError> {
        match self {
            BoardBackend::InProcess(state) => {
                let services = state.v2_services.as_ref().ok_or_else(|| {
                    McpError::internal_error("v2 services not initialized on daemon", None)
                })?;
                crate::adapters::http::dispatch(services, method, params)
                    .await
                    .map_err(|e| McpError::invalid_params(e.to_string(), None))
            }
            BoardBackend::Remote(client) => {
                let resp = client
                    .http_client()
                    .post(format!("{}/v2/rpc", client.base_url()))
                    .bearer_auth(&client.token)
                    .json(&serde_json::json!({ "method": method, "params": params }))
                    .send()
                    .await
                    .map_err(|e| McpError::internal_error(e.to_string(), None))?;
                let body: serde_json::Value = resp
                    .json()
                    .await
                    .map_err(|e| McpError::internal_error(e.to_string(), None))?;
                if body.get("ok").and_then(|v| v.as_bool()) == Some(true) {
                    Ok(body.get("data").cloned().unwrap_or(serde_json::Value::Null))
                } else {
                    let msg = body
                        .get("message")
                        .and_then(|v| v.as_str())
                        .unwrap_or("v2 rpc failed");
                    Err(McpError::invalid_params(msg.to_string(), None))
                }
            }
        }
    }

    pub fn subscribe_v2_events(&self) -> Option<tokio::sync::broadcast::Receiver<EventEnvelope>> {
        match self {
            BoardBackend::InProcess(state) => state.v2_bus.as_ref().map(|bus| bus.subscribe()),
            BoardBackend::Remote(_) => None,
        }
    }

    pub fn v2_services(&self) -> Option<&crate::services::ServiceRegistry> {
        match self {
            BoardBackend::InProcess(state) => state.v2_services.as_ref(),
            BoardBackend::Remote(_) => None,
        }
    }

    pub async fn get_record(&self, workspace_dir: &Path) -> Result<BoardRecord, McpError> {
        let val = self
            .rpc(
                "board.get",
                serde_json::json!({ "workspace_dir": workspace_dir }),
            )
            .await?;
        serde_json::from_value(val).map_err(|e| McpError::internal_error(e.to_string(), None))
    }

    /// Waits until the user consciously sends the updated plan (`plan_sent` event) and `code`'s
    /// question tree has no open questions, then returns its ready answers.
    pub async fn wait_for_tree_ready(
        &self,
        workspace_dir: &Path,
        code: &str,
    ) -> Result<Vec<Question>, McpError> {
        match self {
            BoardBackend::InProcess(state) => {
                let mut rx = state.subscribe();
                loop {
                    match rx.recv().await {
                        Ok(ev) if ev.kind == "plan_sent" => {
                            let record = self.get_record(workspace_dir).await?;
                            let board = record.to_board();
                            let ready: Vec<Question> = board
                                .ready_to_send(code)
                                .map_err(|e| McpError::internal_error(e.to_string(), None))?
                                .into_iter()
                                .cloned()
                                .collect();
                            if !ready.is_empty() {
                                return Ok(ready);
                            }
                        }
                        Ok(_) => continue,
                        Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                        Err(tokio::sync::broadcast::error::RecvError::Closed) => {
                            return Err(McpError::internal_error(
                                "daemon event channel closed",
                                None,
                            ));
                        }
                    }
                }
            }
            BoardBackend::Remote(client) => {
                let resp = client
                    .http_client()
                    .get(format!("{}/events", client.base_url()))
                    .bearer_auth(&client.token)
                    .send()
                    .await
                    .map_err(|e| McpError::internal_error(e.to_string(), None))?;
                let mut stream = resp.bytes_stream();
                loop {
                    match stream.next().await {
                        Some(Ok(bytes)) => {
                            if String::from_utf8_lossy(&bytes).contains("plan_sent") {
                                let record = self.get_record(workspace_dir).await?;
                                let board = record.to_board();
                                let ready: Vec<Question> = board
                                    .ready_to_send(code)
                                    .map_err(|e| McpError::internal_error(e.to_string(), None))?
                                    .into_iter()
                                    .cloned()
                                    .collect();
                                if !ready.is_empty() {
                                    return Ok(ready);
                                }
                            }
                        }
                        Some(Err(e)) => {
                            return Err(McpError::internal_error(e.to_string(), None));
                        }
                        None => {
                            return Err(McpError::internal_error("daemon SSE stream closed", None));
                        }
                    }
                }
            }
        }
    }
}

const MAX_TRACKED_TASKS: usize = 256;

struct TrackedMcpTask {
    detailed: DetailedTask,
    cancel: Arc<Notify>,
    request_id: Option<String>,
}

/// Thread-safe registry for MCP 2.0 SEP-2663 Tasks (`tasks/get`, `tasks/cancel`, `on_cancelled`).
#[derive(Clone, Default)]
pub struct McpTaskTracker {
    inner: Arc<Mutex<HashMap<String, TrackedMcpTask>>>,
}

impl McpTaskTracker {
    pub fn start(
        &self,
        task_id: impl Into<String>,
        status_message: impl Into<String>,
        request_id: Option<String>,
    ) -> Arc<Notify> {
        let task_id = task_id.into();
        let now = Utc::now().to_rfc3339();
        let task = McpTask::new(task_id.clone(), McpTaskStatus::Working, now.clone(), now)
            .with_status_message(status_message)
            .with_poll_interval_ms(250);
        let detailed = DetailedTask::new(task, TaskPayload::Working);
        let cancel = Arc::new(Notify::new());
        if let Ok(mut map) = self.inner.lock() {
            if map.len() >= MAX_TRACKED_TASKS {
                if let Some(evict_id) = map
                    .iter()
                    .filter(|(_, entry)| entry.detailed.status() != McpTaskStatus::Working)
                    .min_by(|a, b| {
                        a.1.detailed
                            .task
                            .last_updated_at
                            .cmp(&b.1.detailed.task.last_updated_at)
                    })
                    .map(|(k, _)| k.clone())
                {
                    map.remove(&evict_id);
                }
            }
            map.insert(
                task_id,
                TrackedMcpTask {
                    detailed,
                    cancel: cancel.clone(),
                    request_id,
                },
            );
        }
        cancel
    }

    pub fn update_message(&self, task_id: &str, message: impl Into<String>) {
        if let Ok(mut map) = self.inner.lock() {
            if let Some(entry) = map.get_mut(task_id) {
                if entry.detailed.status() != McpTaskStatus::Working {
                    return;
                }
                entry.detailed.task.last_updated_at = Utc::now().to_rfc3339();
                entry.detailed.task.status_message = Some(message.into());
            }
        }
    }

    pub fn complete(&self, task_id: &str, result: JsonObject, message: impl Into<String>) {
        if let Ok(mut map) = self.inner.lock() {
            if let Some(entry) = map.get_mut(task_id) {
                if entry.detailed.status() != McpTaskStatus::Working {
                    return;
                }
                let mut task = entry.detailed.task.clone();
                task.last_updated_at = Utc::now().to_rfc3339();
                task.status_message = Some(message.into());
                entry.detailed = DetailedTask::new(task, TaskPayload::Completed { result });
            }
        }
    }

    pub fn fail(&self, task_id: &str, message: impl Into<String>) {
        if let Ok(mut map) = self.inner.lock() {
            if let Some(entry) = map.get_mut(task_id) {
                if entry.detailed.status() != McpTaskStatus::Working {
                    return;
                }
                let msg = message.into();
                let mut task = entry.detailed.task.clone();
                task.last_updated_at = Utc::now().to_rfc3339();
                task.status_message = Some(msg.clone());
                let mut error = JsonObject::new();
                error.insert("message".to_string(), serde_json::Value::String(msg));
                entry.detailed = DetailedTask::new(task, TaskPayload::Failed { error });
            }
        }
    }

    pub fn mark_cancelled(&self, task_id: &str, reason: impl Into<String>) -> bool {
        let notify = if let Ok(mut map) = self.inner.lock() {
            if let Some(entry) = map.get_mut(task_id) {
                if entry.detailed.status() != McpTaskStatus::Working {
                    return true;
                }
                let mut task = entry.detailed.task.clone();
                task.last_updated_at = Utc::now().to_rfc3339();
                task.status_message = Some(reason.into());
                entry.detailed = DetailedTask::new(task, TaskPayload::Cancelled);
                Some(entry.cancel.clone())
            } else {
                None
            }
        } else {
            None
        };
        if let Some(n) = notify {
            n.notify_waiters();
            true
        } else {
            false
        }
    }

    pub fn cancel_by_request_id(&self, request_id: &str, reason: &str) {
        let notifies: Vec<Arc<Notify>> = if let Ok(mut map) = self.inner.lock() {
            map.values_mut()
                .filter(|entry| {
                    entry.request_id.as_deref() == Some(request_id)
                        && entry.detailed.status() == McpTaskStatus::Working
                })
                .map(|entry| {
                    let mut task = entry.detailed.task.clone();
                    task.last_updated_at = Utc::now().to_rfc3339();
                    task.status_message = Some(reason.to_string());
                    entry.detailed = DetailedTask::new(task, TaskPayload::Cancelled);
                    entry.cancel.clone()
                })
                .collect()
        } else {
            Vec::new()
        };
        for n in notifies {
            n.notify_waiters();
        }
    }

    pub fn get(&self, task_id: &str) -> Option<DetailedTask> {
        self.inner
            .lock()
            .ok()
            .and_then(|map| map.get(task_id).map(|e| e.detailed.clone()))
    }
}

#[derive(Clone)]
pub struct PiqadoMcpServer {
    pub(crate) backend: BoardBackend,
    pub(crate) default_workspace: Option<PathBuf>,
    pub(crate) skill_service: SkillService,
    pub(crate) task_tracker: McpTaskTracker,
    #[allow(dead_code)]
    tool_router: ToolRouter<Self>,
}

impl PiqadoMcpServer {
    pub fn in_process(state: DaemonState) -> Self {
        let task_tracker = state.mcp_tasks.clone();
        Self {
            backend: BoardBackend::InProcess(Box::new(state)),
            default_workspace: None,
            skill_service: SkillService::new(),
            task_tracker,
            tool_router: Self::tool_router(),
        }
    }

    pub fn remote(client: DaemonClient, default_workspace: Option<PathBuf>) -> Self {
        Self {
            backend: BoardBackend::Remote(client),
            default_workspace,
            skill_service: SkillService::new(),
            task_tracker: McpTaskTracker::default(),
            tool_router: Self::tool_router(),
        }
    }

    pub(crate) async fn resolve_workspace(
        &self,
        explicit: Option<&str>,
        context: &RequestContext<RoleServer>,
    ) -> PathBuf {
        let ws = self.resolve_workspace_path(explicit, context).await;
        if let BoardBackend::InProcess(ref state) = self.backend {
            if crate::agents::sampling::peer_supports_sampling(&context.peer) {
                state
                    .register_sampling_peer(&ws, context.peer.clone())
                    .await;
            }
        }
        ws
    }

    async fn resolve_workspace_path(
        &self,
        explicit: Option<&str>,
        context: &RequestContext<RoleServer>,
    ) -> PathBuf {
        if let Some(ws) = explicit.map(str::trim).filter(|s| !s.is_empty()) {
            return PathBuf::from(ws);
        }
        if let Some(ref ws) = self.default_workspace {
            return ws.clone();
        }
        if let Some(parts) = context.extensions.get::<axum::http::request::Parts>() {
            if let Some(val) = parts.headers.get("x-piqado-workspace") {
                if let Ok(s) = val.to_str() {
                    let trimmed = s.trim();
                    if !trimmed.is_empty() {
                        return PathBuf::from(trimmed);
                    }
                }
            }
        }
        #[allow(deprecated)]
        if let Ok(roots) = context.peer.list_roots().await {
            for root in roots.roots {
                if let Some(path) = root.uri.strip_prefix("file://") {
                    if !path.is_empty() {
                        return PathBuf::from(path);
                    }
                }
            }
        }
        std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."))
    }

    pub(crate) async fn resolve_or_create_default_task(
        &self,
        explicit_project: Option<&str>,
        context: &RequestContext<RoleServer>,
    ) -> Result<String, McpError> {
        let ws = self.resolve_workspace(None, context).await;
        let project_id = explicit_project
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToString::to_string)
            .unwrap_or_else(|| {
                ws.file_name()
                    .and_then(|n| n.to_str())
                    .filter(|s| !s.is_empty())
                    .unwrap_or("default")
                    .to_string()
            });

        if let Ok(sessions) = self
            .backend
            .v2_rpc(
                "session.list",
                serde_json::json!({ "project_id": project_id }),
            )
            .await
        {
            if let Some(arr) = sessions.as_array() {
                if let Some(tid) = arr
                    .iter()
                    .filter(|s| s.get("status").and_then(|v| v.as_str()) == Some("live"))
                    .chain(arr.iter())
                    .find_map(|s| s.get("active_task_id").and_then(|v| v.as_str()))
                {
                    return Ok(tid.to_string());
                }
            }
        }

        let _ = self
            .backend
            .v2_rpc(
                "project.upsert",
                serde_json::json!({
                    "id": project_id,
                    "name": project_id,
                    "repo_root": ws.to_string_lossy(),
                }),
            )
            .await?;

        let default_task_id = format!("default-{project_id}");
        if let Err(err) = self
            .backend
            .v2_rpc(
                "task.create",
                serde_json::json!({
                    "project_id": project_id,
                    "task_id": default_task_id,
                    "title": format!("{project_id} workspace"),
                }),
            )
            .await
        {
            if !err.message.contains("already exists") {
                return Err(err);
            }
        }
        Ok(default_task_id)
    }
}

#[tool_handler]
impl ServerHandler for PiqadoMcpServer {
    fn get_info(&self) -> ServerConfig {
        let caps = ServerCapabilities::builder()
            .enable_tools()
            .enable_resources()
            .enable_resources_subscribe()
            .enable_skills_with_directory_read()
            .enable_tasks()
            .build();

        ServerConfig::new(caps)
            .with_protocol_version(ProtocolVersion::V_2026_07_28)
            .with_server_info(Implementation::new("piqado", env!("CARGO_PKG_VERSION")))
            .with_instructions(QUESTIONS_SKILL)
    }

    async fn list_skills(
        &self,
        _request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> Result<ListSkillsResult, McpError> {
        Ok(skills::list_skills(&self.skill_service))
    }

    async fn get_skill(
        &self,
        request: GetSkillRequestParams,
        _context: RequestContext<RoleServer>,
    ) -> Result<GetSkillResult, McpError> {
        skills::get_skill(&self.skill_service, &request.uri)
    }

    async fn read_resource_directory(
        &self,
        request: ReadResourceDirectoryRequestParams,
        _context: RequestContext<RoleServer>,
    ) -> Result<ReadResourceDirectoryResult, McpError> {
        skills::read_skill_directory(&self.skill_service, &request.uri)
    }

    async fn list_resources(
        &self,
        _request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> Result<ListResourcesResult, McpError> {
        Ok(ListResourcesResult::with_all_items(
            resources::list_resources(&self.skill_service),
        ))
    }

    async fn list_resource_templates(
        &self,
        _request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> Result<ListResourceTemplatesResult, McpError> {
        Ok(resources::list_resource_templates())
    }

    async fn read_resource(
        &self,
        request: ReadResourceRequestParams,
        _context: RequestContext<RoleServer>,
    ) -> Result<ReadResourceResponse, McpError> {
        resources::read_resource(&self.backend, &self.skill_service, &request.uri).await
    }

    fn accepted_subscription_filter(
        &self,
        requested: &SubscriptionFilter,
    ) -> Option<SubscriptionFilter> {
        Some(requested.clone())
    }

    async fn listen(&self, context: SubscriptionContext) -> Result<(), McpError> {
        let Some(mut rx) = self.backend.subscribe_v2_events() else {
            context.cancelled().await;
            return Ok(());
        };

        let sink = context.sink();
        loop {
            tokio::select! {
                _ = context.cancelled() => return Ok(()),
                recv = rx.recv() => {
                    match recv {
                        Ok(env) => {
                            for uri in resources::resource_uris_for_event(&env) {
                                let _ = sink.notify_resource_updated(uri).await;
                            }
                        }
                        Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                        Err(tokio::sync::broadcast::error::RecvError::Closed) => return Ok(()),
                    }
                }
            }
        }
    }

    async fn get_task(
        &self,
        request: GetTaskParams,
        _context: RequestContext<RoleServer>,
    ) -> Result<GetTaskResult, McpError> {
        let detailed = self.task_tracker.get(&request.task_id).ok_or_else(|| {
            McpError::invalid_params(format!("unknown task_id: {}", request.task_id), None)
        })?;
        Ok(GetTaskResult::new(detailed))
    }

    async fn cancel_task(
        &self,
        request: CancelTaskParams,
        _context: RequestContext<RoleServer>,
    ) -> Result<(), McpError> {
        if self
            .task_tracker
            .mark_cancelled(&request.task_id, "cancelled via tasks/cancel")
        {
            Ok(())
        } else {
            Err(McpError::invalid_params(
                format!("unknown task_id: {}", request.task_id),
                None,
            ))
        }
    }

    async fn on_cancelled(
        &self,
        notification: CancelledNotificationParam,
        _context: NotificationContext<RoleServer>,
    ) {
        if let Some(req_id) = notification.request_id {
            let reason = notification
                .reason
                .as_deref()
                .unwrap_or("cancelled by client");
            self.task_tracker
                .cancel_by_request_id(&req_id.to_string(), reason);
        }
    }
}
