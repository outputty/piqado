use std::collections::HashMap;
use std::convert::Infallible;
use std::fs;
use std::net::{Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::Duration;

use axum::extract::{Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::routing::{get, post};
use axum::{Json, Router};
use futures::stream::{self, Stream};
use rmcp::service::{Peer, RoleServer};
use rmcp::transport::streamable_http_server::session::local::LocalSessionManager;
use rmcp::transport::streamable_http_server::StreamableHttpService;
use serde::{Deserialize, Serialize};
use thiserror::Error;
use tokio::net::TcpListener;
use tokio::sync::{broadcast, oneshot, Mutex};
use tokio_stream::wrappers::BroadcastStream;
use tokio_stream::StreamExt as _;
use uuid::Uuid;

use crate::agents::pi_rpc::{request_context_via_bridge, run_pi_rpc, DiscussionWorker};
use crate::agents::sampling::{peer_supports_sampling, request_sampling_reply};
use crate::agents::{AgentError, SessionContext};
use crate::board::{
    AnswerBy, AskInput, BoardError, ImageAttachment, MessageFrom, Question, QuestionStatus,
    Revision, ThreadMessage, TicketSummary,
};
use crate::mcp::PiqadoMcpServer;
use crate::store::{
    default_data_dir, workspace_key, write_json_atomic, BoardRecord, BoardStore, StoreError,
};

pub const DEFAULT_PORT: u16 = 4191;

#[derive(Debug, Error)]
pub enum DaemonError {
    #[error(transparent)]
    Store(#[from] StoreError),

    #[error(transparent)]
    Board(#[from] BoardError),

    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    #[error("JSON error: {0}")]
    Json(#[from] serde_json::Error),

    #[error("HTTP client error: {0}")]
    Http(#[from] reqwest::Error),

    #[error("daemon failed to start within timeout on {addr}")]
    StartTimeout { addr: String },

    #[error("RPC error: {0}")]
    Rpc(String),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DaemonStateFile {
    pub pid: u32,
    pub port: u16,
    pub addr: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HealthResponse {
    pub status: String,
    pub pid: u32,
    pub port: u16,
    pub addr: String,
    pub workspaces: usize,
    pub open: usize,
    pub blocking: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DaemonEvent {
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workspace_key: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub board_id: Option<String>,
    #[serde(default)]
    pub data: serde_json::Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RpcRequest {
    pub method: String,
    #[serde(default)]
    pub params: serde_json::Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RpcResponse {
    pub ok: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result: Option<serde_json::Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

type WorkerSlot = Arc<Mutex<Option<DiscussionWorker>>>;

#[derive(Clone)]
pub struct DaemonState {
    pub store: BoardStore,
    pub token: String,
    pub addr: String,
    pub port: u16,
    pub v2_services: Option<crate::services::ServiceRegistry>,
    pub v2_bus: Option<Arc<crate::adapters::events::BroadcastEventBus>>,
    pub mcp_tasks: crate::mcp::McpTaskTracker,
    lock: Arc<Mutex<()>>,
    events: broadcast::Sender<DaemonEvent>,
    pending_context: Arc<Mutex<HashMap<String, oneshot::Sender<SessionContext>>>>,
    sampling_peers: Arc<Mutex<HashMap<String, Peer<RoleServer>>>>,
    discussion_workers: Arc<Mutex<HashMap<String, WorkerSlot>>>,
}

impl DaemonState {
    pub fn in_process(data_dir: PathBuf) -> Result<Self, DaemonError> {
        let store = BoardStore::new(Some(data_dir))?;
        let (events, _) = broadcast::channel(128);
        let (v2_services, v2_bus) = init_v2_services(&store);
        Ok(Self {
            store,
            token: "in-process".to_string(),
            addr: "127.0.0.1:0".to_string(),
            port: 0,
            v2_services,
            v2_bus,
            mcp_tasks: crate::mcp::McpTaskTracker::default(),
            lock: Arc::new(Mutex::new(())),
            events,
            pending_context: Arc::new(Mutex::new(HashMap::new())),
            sampling_peers: Arc::new(Mutex::new(HashMap::new())),
            discussion_workers: Arc::new(Mutex::new(HashMap::new())),
        })
    }

    pub async fn rpc(
        &self,
        method: &str,
        params: serde_json::Value,
    ) -> Result<serde_json::Value, DaemonError> {
        if method == "bridge.context_response" || method == "context.respond" {
            #[derive(Deserialize)]
            struct P {
                #[serde(alias = "requestId")]
                request_id: String,
                #[serde(default)]
                session_context: Option<SessionContext>,
                #[serde(flatten)]
                flat_context: SessionContext,
            }
            let p: P = serde_json::from_value(params)?;
            let ctx = p.session_context.unwrap_or(p.flat_context);
            let mut map = self.pending_context.lock().await;
            if let Some(tx) = map.remove(&p.request_id) {
                let _ = tx.send(ctx);
                return Ok(serde_json::json!({ "ok": true }));
            }
            return Err(DaemonError::Rpc(format!(
                "unknown context request_id: {}",
                p.request_id
            )));
        }
        let _guard = self.lock.lock().await;
        dispatch_rpc(self, method, params)
    }

    pub fn subscribe(&self) -> broadcast::Receiver<DaemonEvent> {
        self.events.subscribe()
    }

    pub async fn register_sampling_peer(&self, workspace_dir: &Path, peer: Peer<RoleServer>) {
        if let Ok((_, key)) = workspace_key(workspace_dir) {
            self.sampling_peers.lock().await.insert(key, peer);
        }
    }

    pub async fn sampling_peer(&self, workspace_dir: &Path) -> Option<Peer<RoleServer>> {
        let (_, key) = workspace_key(workspace_dir).ok()?;
        self.sampling_peers.lock().await.get(&key).cloned()
    }

    pub async fn register_context_request(
        &self,
        workspace_dir: &Path,
    ) -> Result<oneshot::Receiver<SessionContext>, StoreError> {
        let (_, key) = workspace_key(workspace_dir)?;
        let request_id = Uuid::new_v4().simple().to_string();
        let (tx, rx) = oneshot::channel();
        self.pending_context
            .lock()
            .await
            .insert(request_id.clone(), tx);
        let _ = self.events.send(DaemonEvent {
            kind: "context_request".to_string(),
            workspace_key: Some(key),
            board_id: None,
            data: serde_json::json!({
                "request_id": request_id,
                "workspace_dir": workspace_dir,
            }),
        });
        Ok(rx)
    }

    /// Gathers live context via MCP sampling (if a sampling-capable client is connected) or via
    /// `pi-piqado` bridge `context_request` + `pi --mode rpc --no-session`.
    pub async fn ask_agent(
        &self,
        workspace_dir: &Path,
        prompt: &str,
        context_timeout: Duration,
        pi_bin: Option<&Path>,
    ) -> Result<String, AgentError> {
        if let Some(peer) = self.sampling_peer(workspace_dir).await {
            if peer_supports_sampling(&peer) {
                return request_sampling_reply(
                    &peer,
                    "You are a concise piqado question agent.",
                    prompt,
                    1024,
                )
                .await;
            }
        }
        let ctx = request_context_via_bridge(self, workspace_dir, context_timeout).await?;
        run_pi_rpc(self, workspace_dir, prompt, &ctx, pi_bin).await
    }

    /// Spawns a read-only Discussion child agent seeded with live session context and current
    /// board state, appending its reply directly to the Discussion thread without interrupting
    /// the linked Pi session.
    pub fn spawn_discussion_agent(&self, workspace_dir: PathBuf, user_message: String) {
        let state = self.clone();
        tokio::spawn(async move {
            let pi_bin = std::env::var_os("PIQADO_PI_BIN").map(PathBuf::from);
            let reply_result: Result<String, AgentError> = if let Some(peer) =
                state.sampling_peer(&workspace_dir).await
            {
                if peer_supports_sampling(&peer) {
                    let prompt = {
                        let _guard = state.lock.lock().await;
                        state
                            .store
                            .load_or_create(&workspace_dir)
                            .map(|rec| {
                                build_discussion_prompt(
                                    &rec,
                                    &SessionContext::default(),
                                    &user_message,
                                )
                            })
                            .unwrap_or_else(|_| user_message.clone())
                    };
                    request_sampling_reply(
                        &peer,
                        "You are the concise piqado Discussion assistant.",
                        &prompt,
                        1024,
                    )
                    .await
                } else {
                    run_discussion_child(&state, &workspace_dir, &user_message, pi_bin.as_deref())
                        .await
                }
            } else {
                run_discussion_child(&state, &workspace_dir, &user_message, pi_bin.as_deref()).await
            };

            let (reply_text, reason) = match reply_result {
                Ok(text) => (text, "discussion_replied"),
                Err(err) => (
                    format!("(Discussion agent unavailable: {err})"),
                    "discussion_error",
                ),
            };

            let _guard = state.lock.lock().await;
            if let Ok(mut record) = state.store.load_or_create(&workspace_dir) {
                let mut board = record.to_board();
                let (clean_text, choices) = extract_discussion_choices(&reply_text);
                if board.add_discussion_reply_with_choices(MessageFrom::Agent, clean_text, choices)
                {
                    record.apply_board(&board);
                    if state.store.save(&record).is_ok() {
                        emit_board_updated(&state, &record, reason);
                    }
                }
            }
        });
    }
}

async fn run_discussion_child(
    state: &DaemonState,
    workspace_dir: &Path,
    user_message: &str,
    pi_bin: Option<&Path>,
) -> Result<String, AgentError> {
    let (_, key) = workspace_key(workspace_dir)?;
    let slot = {
        let mut map = state.discussion_workers.lock().await;
        map.entry(key)
            .or_insert_with(|| Arc::new(Mutex::new(None)))
            .clone()
    };
    let mut guard = slot.lock().await;

    // Warm path: reuse the already-booted `pi --mode rpc` process (0ms startup + prompt cache hit)
    if let Some(worker) = guard.as_mut() {
        if worker.is_alive() && worker.is_seeded() {
            let followup = build_discussion_followup(state, workspace_dir, user_message).await;
            match worker
                .send_turn(state, &followup, &SessionContext::default())
                .await
            {
                Ok(reply) => return Ok(reply),
                Err(_) => {
                    *guard = None;
                }
            }
        } else {
            *guard = None;
        }
    }

    // Cold path: fetch live session context (short loopback timeout) and spawn a fresh warm worker
    let ctx = request_context_via_bridge(state, workspace_dir, Duration::from_millis(500))
        .await
        .unwrap_or_default();
    let prompt = {
        let _lock = state.lock.lock().await;
        state
            .store
            .load_or_create(workspace_dir)
            .map(|rec| build_discussion_prompt(&rec, &ctx, user_message))
            .unwrap_or_else(|_| user_message.to_string())
    };
    let mut worker = DiscussionWorker::spawn(state, workspace_dir, &ctx, pi_bin)?;
    match worker.send_turn(state, &prompt, &ctx).await {
        Ok(reply) => {
            *guard = Some(worker);
            Ok(reply)
        }
        Err(err) => Err(err),
    }
}

async fn build_discussion_followup(
    state: &DaemonState,
    workspace_dir: &Path,
    user_message: &str,
) -> String {
    let board_summary = {
        let _lock = state.lock.lock().await;
        state
            .store
            .load_or_create(workspace_dir)
            .ok()
            .map(|rec| format_board_questions(&rec))
            .unwrap_or_default()
    };
    if board_summary.is_empty() {
        user_message.to_string()
    } else {
        format!("{board_summary}\n\nNew Discussion message from user:\n{user_message}")
    }
}

fn format_board_questions(record: &BoardRecord) -> String {
    if record.questions.is_empty() {
        return String::new();
    }
    let mut qs = String::from("Current board questions:");
    for q in &record.questions {
        qs.push_str(&format!("\n- {} [{:?}]: {}", q.code, q.status, q.question));
        if let Some(ans) = &q.answer {
            qs.push_str(&format!(" -> {ans}"));
        }
    }
    qs
}

fn build_discussion_prompt(
    record: &BoardRecord,
    ctx: &SessionContext,
    user_message: &str,
) -> String {
    let mut parts = vec![format!(
        "You are the piqado Discussion assistant for workspace `{}`.\n\
         Answer the user's message concisely and directly for the Discussion panel.\n\
         You have direct access to the `mcp__piqado__*` board tools (`mcp__piqado__ask`, \
         `mcp__piqado__revise_question`, `mcp__piqado__revise_section`, `mcp__piqado__answer_question`, \
         `mcp__piqado__drop_question`, `mcp__piqado__reopen_question`, `mcp__piqado__write_summary`) \
         as well as read-only repo tools (`read`, `grep`, `find`, `ls`). \
         Use `mcp__piqado__*` tools directly whenever the user asks to add, edit, answer, or drop board items. \
         When asking a clarifying question or offering next-step options, you may append a final line \
         `[[choices: Option 1 | Option 2 | Option 3]]` which renders as clickable buttons that steer the conversation. \
         Do not modify files on disk.",
        record.workspace_dir
    )];

    if let Some(first) = ctx.first_user_message.as_deref().filter(|s| !s.is_empty()) {
        parts.push(format!("Session goal (first user message):\n{first}"));
    }
    if !ctx.recent_replies.is_empty() {
        parts.push(format!(
            "Recent session replies:\n{}",
            ctx.recent_replies.join("\n---\n")
        ));
    }

    let qs = format_board_questions(record);
    if !qs.is_empty() {
        parts.push(qs);
    }

    if !record.summary.thread.is_empty() {
        let mut thread = String::from("Discussion thread so far:");
        for m in record.summary.thread.iter().rev().take(12).rev() {
            let who = match m.from {
                MessageFrom::User => "user",
                MessageFrom::Agent => "agent",
                MessageFrom::Session => "session",
            };
            thread.push_str(&format!("\n{who}: {}", m.text));
        }
        parts.push(thread);
    }

    parts.push(format!("Latest user message to reply to:\n{user_message}"));
    parts.join("\n\n")
}

pub fn token_path(data_dir: &Path) -> PathBuf {
    data_dir.join("daemon.token")
}

pub fn state_path(data_dir: &Path) -> PathBuf {
    data_dir.join("daemon.json")
}

/// Loads the per-user bearer token from `<data_dir>/daemon.token`, or generates a new 32-byte
/// hex token with `0600` permissions on Unix.
pub fn ensure_token(data_dir: &Path) -> Result<String, DaemonError> {
    fs::create_dir_all(data_dir)?;
    let path = token_path(data_dir);
    if path.exists() {
        let existing = fs::read_to_string(&path)?.trim().to_string();
        if !existing.is_empty() {
            set_owner_only_perms(&path)?;
            return Ok(existing);
        }
    }
    let token = format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple());
    let tmp = path.with_extension("token.tmp");
    fs::write(&tmp, format!("{token}\n"))?;
    set_owner_only_perms(&tmp)?;
    fs::rename(&tmp, &path)?;
    set_owner_only_perms(&path)?;
    Ok(token)
}

#[cfg(unix)]
fn set_owner_only_perms(path: &Path) -> Result<(), std::io::Error> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(0o600))
}

#[cfg(not(unix))]
fn set_owner_only_perms(_path: &Path) -> Result<(), std::io::Error> {
    Ok(())
}

fn init_v2_services(
    store: &BoardStore,
) -> (
    Option<crate::services::ServiceRegistry>,
    Option<Arc<crate::adapters::events::BroadcastEventBus>>,
) {
    match crate::adapters::storage::SqliteStore::open(store.db_path()) {
        Ok(v2_store) => {
            let v2_bus = Arc::new(crate::adapters::events::BroadcastEventBus::default());
            let v2_services =
                crate::services::ServiceRegistry::new(Arc::new(v2_store), v2_bus.clone());
            (Some(v2_services), Some(v2_bus))
        }
        Err(err) => {
            eprintln!("piqado: failed to open v2 SqliteStore: {err}");
            (None, None)
        }
    }
}

fn build_router(state: DaemonState) -> Router {
    let mcp_state = state.clone();
    let mcp_service = StreamableHttpService::new(
        move || Ok(PiqadoMcpServer::in_process(mcp_state.clone())),
        Arc::new(LocalSessionManager::default()),
        Default::default(),
    );

    let mut router = Router::new()
        .route("/health", get(handle_health))
        .route("/events", get(handle_events))
        .route("/rpc", post(handle_rpc))
        .nest_service("/mcp", mcp_service)
        .with_state(state.clone());

    if let (Some(v2_services), Some(v2_bus)) = (state.v2_services.clone(), state.v2_bus.clone()) {
        let v2_router =
            crate::adapters::http::router_with_auth(v2_services, v2_bus, state.token.clone());
        router = router.nest("/v2", v2_router);
    }

    router
}

fn check_bearer(headers: &HeaderMap, expected: &str) -> Result<(), StatusCode> {
    let auth = headers
        .get(axum::http::header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .ok_or(StatusCode::UNAUTHORIZED)?;
    let token = auth
        .strip_prefix("Bearer ")
        .ok_or(StatusCode::UNAUTHORIZED)?;
    if token != expected {
        return Err(StatusCode::UNAUTHORIZED);
    }
    Ok(())
}

async fn handle_health(
    State(state): State<DaemonState>,
) -> Result<Json<HealthResponse>, StatusCode> {
    let _guard = state.lock.lock().await;
    let boards = state
        .store
        .list_boards()
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let mut open = 0;
    let mut blocking = 0;
    for b in &boards {
        let counts = b.to_board().count_open();
        open += counts.open;
        blocking += counts.blocking;
    }
    Ok(Json(HealthResponse {
        status: "ok".to_string(),
        pid: std::process::id(),
        port: state.port,
        addr: state.addr.clone(),
        workspaces: boards.len(),
        open,
        blocking,
    }))
}

#[derive(Debug, Default, Deserialize)]
struct EventsQuery {
    workspace: Option<String>,
}

async fn handle_events(
    State(state): State<DaemonState>,
    Query(query): Query<EventsQuery>,
    headers: HeaderMap,
) -> Result<Sse<impl Stream<Item = Result<Event, Infallible>>>, StatusCode> {
    check_bearer(&headers, &state.token)?;
    let filter_workspace = query
        .workspace
        .or_else(|| {
            headers
                .get("x-piqado-workspace")
                .and_then(|v| v.to_str().ok())
                .map(|s| s.to_string())
        })
        .and_then(|ws| workspace_key(Path::new(&ws)).ok().map(|(_, key)| key));

    let rx = state.events.subscribe();
    let initial = stream::once(async {
        let evt = DaemonEvent {
            kind: "connected".to_string(),
            workspace_key: None,
            board_id: None,
            data: serde_json::json!({}),
        };
        Ok(Event::default()
            .event("connected")
            .data(serde_json::to_string(&evt).unwrap_or_default()))
    });
    let live = BroadcastStream::new(rx).filter_map(move |msg| match msg {
        Ok(evt) => {
            if let Some(ref want_key) = filter_workspace {
                if evt.workspace_key.as_deref() != Some(want_key.as_str()) {
                    return None;
                }
            }
            let data = serde_json::to_string(&evt).unwrap_or_default();
            Some(Ok(Event::default().event(evt.kind).data(data)))
        }
        Err(_) => None,
    });
    Ok(Sse::new(initial.chain(live)).keep_alive(KeepAlive::default()))
}

async fn handle_rpc(
    State(state): State<DaemonState>,
    headers: HeaderMap,
    Json(req): Json<RpcRequest>,
) -> Result<Json<RpcResponse>, StatusCode> {
    check_bearer(&headers, &state.token)?;
    match state.rpc(&req.method, req.params).await {
        Ok(result) => Ok(Json(RpcResponse {
            ok: true,
            result: Some(result),
            error: None,
        })),
        Err(err) => Ok(Json(RpcResponse {
            ok: false,
            result: None,
            error: Some(err.to_string()),
        })),
    }
}

fn dispatch_rpc(
    state: &DaemonState,
    method: &str,
    params: serde_json::Value,
) -> Result<serde_json::Value, DaemonError> {
    match method {
        "board.list" => {
            let boards = state.store.list_boards()?;
            Ok(serde_json::to_value(boards)?)
        }
        "board.status" => {
            #[derive(Deserialize)]
            struct P {
                #[serde(alias = "workspace")]
                workspace_dir: PathBuf,
            }
            let p: P = serde_json::from_value(params)?;
            let record = state.store.load_or_create(&p.workspace_dir)?;
            let board = record.to_board();
            let counts = board.count_open();
            let mut questions = serde_json::Map::new();
            for q in &record.questions {
                questions.insert(
                    q.code.clone(),
                    serde_json::json!({
                        "code": q.code,
                        "optionCount": q.options.len(),
                    }),
                );
            }
            Ok(serde_json::json!({
                "total": record.questions.len(),
                "open": counts.open,
                "blocking": counts.blocking,
                "questions": questions,
            }))
        }
        "board.get" => {
            #[derive(Deserialize)]
            struct P {
                #[serde(alias = "workspace")]
                workspace_dir: PathBuf,
            }
            let p: P = serde_json::from_value(params)?;
            let record = state.store.load_or_create(&p.workspace_dir)?;
            Ok(serde_json::to_value(record)?)
        }
        "board.focus" | "question.focus" => {
            #[derive(Deserialize)]
            struct P {
                #[serde(alias = "workspace")]
                workspace_dir: PathBuf,
                #[serde(default)]
                code: Option<String>,
            }
            let p: P = serde_json::from_value(params)?;
            let record = state.store.load_or_create(&p.workspace_dir)?;
            let payload = serde_json::json!({
                "workspace_key": record.workspace_key,
                "workspace_dir": record.workspace_dir,
                "code": p.code,
            });
            let _ = state.events.send(DaemonEvent {
                kind: "workspace_focused".to_string(),
                workspace_key: Some(record.workspace_key.clone()),
                board_id: Some(record.board_id.clone()),
                data: payload.clone(),
            });
            Ok(serde_json::json!({
                "ok": true,
                "workspace_key": record.workspace_key,
                "workspace_dir": record.workspace_dir,
                "code": p.code,
            }))
        }
        "board.archive" => {
            #[derive(Deserialize)]
            struct P {
                workspace_dir: PathBuf,
            }
            let p: P = serde_json::from_value(params)?;
            let fresh = state.store.archive_board(&p.workspace_dir)?;
            let _ = state.events.send(DaemonEvent {
                kind: "board_archived".to_string(),
                workspace_key: Some(fresh.workspace_key.clone()),
                board_id: Some(fresh.board_id.clone()),
                data: serde_json::to_value(&fresh)?,
            });
            Ok(serde_json::to_value(fresh)?)
        }
        "board.ask" => {
            #[derive(Deserialize)]
            struct P {
                workspace_dir: PathBuf,
                input: AskInput,
            }
            let p: P = serde_json::from_value(params)?;
            let mut record = state.store.load_or_create(&p.workspace_dir)?;
            let mut board = record.to_board();
            let q = board.ask(p.input)?.clone();
            record.apply_board(&board);
            state.store.save(&record)?;
            emit_board_updated(state, &record, "question_asked");
            Ok(serde_json::to_value(q)?)
        }
        "board.finalize" | "board.answer" => {
            #[derive(Deserialize)]
            struct P {
                workspace_dir: PathBuf,
                code: String,
                answer: String,
                #[serde(default)]
                notes: Option<String>,
                #[serde(default)]
                by: AnswerBy,
            }
            let p: P = serde_json::from_value(params)?;
            let mut record = state.store.load_or_create(&p.workspace_dir)?;
            let mut board = record.to_board();
            let was_final = board.get(&p.code)?.status == QuestionStatus::Final;
            if was_final {
                board.replace(&p.code, &p.answer, p.notes.as_deref(), p.by)?;
            } else {
                board.finalize(&p.code, &p.answer, p.notes.as_deref(), p.by)?;
            }
            let q = board.get(&p.code)?.clone();
            record.apply_board(&board);
            state.store.save(&record)?;
            emit_board_updated(state, &record, "question_finalized");
            Ok(serde_json::to_value(q)?)
        }
        "board.reopen" => {
            #[derive(Deserialize)]
            struct P {
                workspace_dir: PathBuf,
                code: String,
                why: String,
                #[serde(default = "default_reopened")]
                what: String,
            }
            fn default_reopened() -> String {
                "reopened".to_string()
            }
            let p: P = serde_json::from_value(params)?;
            let mut record = state.store.load_or_create(&p.workspace_dir)?;
            let mut board = record.to_board();
            let reopened = board.reopen_with_dependents(&p.code, &p.why, &p.what)?;
            record.apply_board(&board);
            state.store.save(&record)?;
            emit_board_updated(state, &record, "question_reopened");
            Ok(serde_json::json!({ "reopened": reopened }))
        }
        "board.drop" => {
            #[derive(Deserialize)]
            struct P {
                workspace_dir: PathBuf,
                code: String,
                why: String,
            }
            let p: P = serde_json::from_value(params)?;
            let mut record = state.store.load_or_create(&p.workspace_dir)?;
            let mut board = record.to_board();
            board.drop_question(&p.code, &p.why)?;
            let q = board.get(&p.code)?.clone();
            record.apply_board(&board);
            state.store.save(&record)?;
            emit_board_updated(state, &record, "question_dropped");
            Ok(serde_json::to_value(q)?)
        }
        "board.revise_question" => {
            #[derive(Deserialize)]
            struct P {
                workspace_dir: PathBuf,
                code: String,
                revision: Revision,
            }
            let p: P = serde_json::from_value(params)?;
            let mut record = state.store.load_or_create(&p.workspace_dir)?;
            let mut board = record.to_board();
            board.revise(&p.code, p.revision)?;
            let q = board.get(&p.code)?.clone();
            record.apply_board(&board);
            state.store.save(&record)?;
            emit_board_updated(state, &record, "question_revised");
            Ok(serde_json::to_value(q)?)
        }
        "board.revise_section" => {
            #[derive(Deserialize)]
            struct P {
                workspace_dir: PathBuf,
                section: String,
                preamble: String,
            }
            let p: P = serde_json::from_value(params)?;
            let mut record = state.store.load_or_create(&p.workspace_dir)?;
            let mut board = record.to_board();
            board.revise_preamble(&p.section, p.preamble)?;
            let sec = board.section_of(&p.section)?;
            record.apply_board(&board);
            state.store.save(&record)?;
            emit_board_updated(state, &record, "section_revised");
            Ok(serde_json::to_value(sec)?)
        }
        "board.write_summary" => {
            #[derive(Deserialize)]
            struct P {
                workspace_dir: PathBuf,
                tickets: Vec<TicketSummary>,
                #[serde(default)]
                after: Option<String>,
            }
            let p: P = serde_json::from_value(params)?;
            let mut record = state.store.load_or_create(&p.workspace_dir)?;
            let mut board = record.to_board();
            board.write_summary(p.tickets, p.after);
            let summary = board.summary_snapshot();
            record.apply_board(&board);
            state.store.save(&record)?;
            emit_board_updated(state, &record, "summary_written");
            Ok(serde_json::to_value(summary)?)
        }
        "board.withdraw" => {
            #[derive(Deserialize)]
            struct P {
                workspace_dir: PathBuf,
                code: String,
            }
            let p: P = serde_json::from_value(params)?;
            let mut record = state.store.load_or_create(&p.workspace_dir)?;
            let mut board = record.to_board();
            board.withdraw(&p.code)?;
            let q = board.get(&p.code)?.clone();
            record.apply_board(&board);
            state.store.save(&record)?;
            emit_board_updated(state, &record, "question_withdrawn");
            Ok(serde_json::to_value(q)?)
        }
        "board.steer" => {
            #[derive(Deserialize)]
            struct P {
                #[serde(alias = "workspace")]
                workspace_dir: PathBuf,
                text: String,
                #[serde(default)]
                images: Vec<ImageAttachment>,
            }
            let p: P = serde_json::from_value(params)?;
            let mut record = state.store.load_or_create(&p.workspace_dir)?;
            state.store.ensure_initial_checkpoint(&record)?;
            let mut board = record.to_board();
            let preview = if p.text.is_empty() && !p.images.is_empty() {
                format!("[{} image(s)]", p.images.len())
            } else {
                truncate_summary(&p.text, 40)
            };
            let steer_text = p.text.clone();
            board.add_steer_with_images(p.text, p.images);
            let summary = board.summary_snapshot();
            record.apply_board(&board);
            state.store.save(&record)?;
            state
                .store
                .append_checkpoint(&record, "steer", &format!("Steered: {preview}"))?;
            emit_board_updated(state, &record, "summary_steered");
            state.spawn_discussion_agent(p.workspace_dir, steer_text);
            Ok(serde_json::to_value(summary)?)
        }
        "summary.update" => {
            #[derive(Deserialize)]
            #[serde(untagged)]
            #[allow(dead_code)]
            enum ReplyInput {
                Text(String),
                Object { text: String },
            }
            #[derive(Deserialize)]
            #[allow(dead_code)]
            struct P {
                #[serde(alias = "workspace")]
                workspace_dir: PathBuf,
                reply: ReplyInput,
            }
            let _p: P = serde_json::from_value(params)?;
            Ok(serde_json::json!({ "ok": true }))
        }
        "board.add_message" => {
            #[derive(Deserialize)]
            struct P {
                workspace_dir: PathBuf,
                code: String,
                from: MessageFrom,
                text: String,
                #[serde(default)]
                images: Vec<ImageAttachment>,
            }
            let p: P = serde_json::from_value(params)?;
            let mut record = state.store.load_or_create(&p.workspace_dir)?;
            state.store.ensure_initial_checkpoint(&record)?;
            let mut board = record.to_board();
            let preview = if p.text.is_empty() && !p.images.is_empty() {
                format!("[{} image(s)]", p.images.len())
            } else {
                truncate_summary(&p.text, 36)
            };
            board.add_message(
                &p.code,
                ThreadMessage::new(p.from, p.text).with_images(p.images),
            )?;
            let q = board.get(&p.code)?.clone();
            record.apply_board(&board);
            state.store.save(&record)?;
            state.store.append_checkpoint(
                &record,
                "message",
                &format!("Discussed {}: {preview}", p.code),
            )?;
            emit_board_updated(state, &record, "message_added");
            Ok(serde_json::to_value(q)?)
        }
        "board.add_section_message" => {
            #[derive(Deserialize)]
            struct P {
                workspace_dir: PathBuf,
                section: String,
                from: MessageFrom,
                text: String,
                #[serde(default)]
                images: Vec<ImageAttachment>,
            }
            let p: P = serde_json::from_value(params)?;
            let mut record = state.store.load_or_create(&p.workspace_dir)?;
            state.store.ensure_initial_checkpoint(&record)?;
            let mut board = record.to_board();
            let preview = if p.text.is_empty() && !p.images.is_empty() {
                format!("[{} image(s)]", p.images.len())
            } else {
                truncate_summary(&p.text, 32)
            };
            board.add_section_message(
                &p.section,
                ThreadMessage::new(p.from, p.text).with_images(p.images),
            )?;
            let sec = board.section_of(&p.section)?;
            record.apply_board(&board);
            state.store.save(&record)?;
            state.store.append_checkpoint(
                &record,
                "section_message",
                &format!("Discussed §{}: {preview}", p.section),
            )?;
            emit_board_updated(state, &record, "section_message_added");
            Ok(serde_json::to_value(sec)?)
        }
        "board.pick_discussion_choice" => {
            #[derive(Deserialize)]
            struct P {
                #[serde(alias = "workspace")]
                workspace_dir: PathBuf,
                index: usize,
                choice: String,
            }
            let p: P = serde_json::from_value(params)?;
            let mut record = state.store.load_or_create(&p.workspace_dir)?;
            let mut board = record.to_board();
            board.pick_discussion_choice(p.index, vec![p.choice.clone()])?;
            board.add_steer(p.choice.clone());
            let summary = board.summary_snapshot();
            record.apply_board(&board);
            state.store.save(&record)?;
            emit_board_updated(state, &record, "discussion_choice_picked");
            state.spawn_discussion_agent(p.workspace_dir, p.choice);
            Ok(serde_json::to_value(summary)?)
        }
        "board.pick_choice" => {
            #[derive(Deserialize)]
            struct P {
                workspace_dir: PathBuf,
                code: String,
                index: usize,
                picks: Vec<String>,
            }
            let p: P = serde_json::from_value(params)?;
            let mut record = state.store.load_or_create(&p.workspace_dir)?;
            let mut board = record.to_board();
            board.pick_choice(&p.code, p.index, p.picks)?;
            let q = board.get(&p.code)?.clone();
            record.apply_board(&board);
            state.store.save(&record)?;
            emit_board_updated(state, &record, "choice_picked");
            Ok(serde_json::to_value(q)?)
        }
        "board.offer_choices" => {
            #[derive(Deserialize)]
            struct P {
                workspace_dir: PathBuf,
                code: String,
                text: String,
                choices: Vec<String>,
                #[serde(default)]
                multiple: bool,
            }
            let p: P = serde_json::from_value(params)?;
            let mut record = state.store.load_or_create(&p.workspace_dir)?;
            let mut board = record.to_board();
            let mut msg = ThreadMessage::new(MessageFrom::Agent, p.text);
            msg.choices = Some(p.choices);
            msg.multiple = Some(p.multiple);
            board.add_message(&p.code, msg)?;
            let q = board.get(&p.code)?.clone();
            record.apply_board(&board);
            state.store.save(&record)?;
            emit_board_updated(state, &record, "choices_offered");
            Ok(serde_json::to_value(q)?)
        }
        "board.toggle_hide_answered" => {
            #[derive(Deserialize)]
            struct P {
                workspace_dir: PathBuf,
                hide_answered: bool,
            }
            let p: P = serde_json::from_value(params)?;
            let mut record = state.store.load_or_create(&p.workspace_dir)?;
            record.hide_answered = p.hide_answered;
            state.store.save(&record)?;
            emit_board_updated(state, &record, "hide_answered_toggled");
            Ok(serde_json::to_value(record)?)
        }
        "board.revert_checkpoint" => {
            #[derive(Deserialize)]
            struct P {
                workspace_dir: PathBuf,
                seq: i32,
            }
            let p: P = serde_json::from_value(params)?;
            let record = state.store.revert_to_checkpoint(&p.workspace_dir, p.seq)?;
            emit_board_updated(state, &record, "checkpoint_reverted");
            Ok(serde_json::to_value(record)?)
        }
        "board.send_plan" => {
            #[derive(Deserialize)]
            struct P {
                workspace_dir: PathBuf,
            }
            let p: P = serde_json::from_value(params)?;
            let record = state.store.load_or_create(&p.workspace_dir)?;
            state.store.ensure_initial_checkpoint(&record)?;
            let board = record.to_board();
            let answered_count = record
                .questions
                .iter()
                .filter(|q| q.status == QuestionStatus::Final)
                .count();
            let open_count = record
                .questions
                .iter()
                .filter(|q| q.status == QuestionStatus::Open)
                .count();
            let cp = state.store.append_checkpoint(
                &record,
                "send_plan",
                &format!("Sent plan to session ({answered_count} answered, {open_count} open)"),
            )?;

            // Emit explicit plan_sent event for the active session
            let _ = state.events.send(DaemonEvent {
                kind: "plan_sent".to_string(),
                workspace_key: Some(record.workspace_key.clone()),
                board_id: Some(record.board_id.clone()),
                data: serde_json::json!({
                    "checkpoint_seq": cp.seq,
                    "sent_at": cp.created_at,
                    "answered_count": answered_count,
                    "open_count": open_count,
                    "questions": record.questions,
                    "summary": record.summary,
                }),
            });

            // Also emit question_final for every ready root tree so waiting sessions unblock
            let mut emitted_roots = std::collections::HashSet::new();
            for q in &record.questions {
                if let Ok(root) = board.root_of(&q.code) {
                    if emitted_roots.insert(root.clone()) {
                        if let Ok(ready) = board.ready_to_send(&root) {
                            if !ready.is_empty() {
                                let ready_owned: Vec<Question> =
                                    ready.into_iter().cloned().collect();
                                emit_question_final(state, &record, &root, &ready_owned);
                            }
                        }
                    }
                }
            }

            emit_board_updated(state, &record, "plan_sent");
            Ok(serde_json::json!({
                "ok": true,
                "checkpoint": cp,
                "answered_count": answered_count,
                "open_count": open_count,
            }))
        }
        other => Err(DaemonError::Rpc(format!("unknown method: {other}"))),
    }
}

/// Extracts an optional `[[choices: A | B | C]]` directive from a Discussion agent reply
/// so the TUI renders clickable option buttons without an extra tool round-trip.
fn extract_discussion_choices(raw: &str) -> (String, Option<Vec<String>>) {
    let mut kept = Vec::new();
    let mut choices: Vec<String> = Vec::new();
    for line in raw.lines() {
        let trimmed = line.trim();
        if let Some(inner) = trimmed
            .strip_prefix("[[choices:")
            .and_then(|s| s.strip_suffix("]]"))
        {
            for opt in inner.split('|') {
                let o = opt.trim();
                if !o.is_empty() {
                    choices.push(o.to_string());
                }
            }
        } else {
            kept.push(line);
        }
    }
    let clean = kept.join("\n").trim().to_string();
    let choices_opt = (!choices.is_empty()).then_some(choices);
    (clean, choices_opt)
}

fn truncate_summary(s: &str, max_chars: usize) -> String {
    let single_line = s.replace('\n', " ");
    let trimmed = single_line.trim();
    if trimmed.chars().count() <= max_chars {
        trimmed.to_string()
    } else {
        let mut out: String = trimmed.chars().take(max_chars.saturating_sub(1)).collect();
        out.push('…');
        out
    }
}

fn emit_board_updated(state: &DaemonState, record: &BoardRecord, reason: &str) {
    let _ = state.events.send(DaemonEvent {
        kind: "board_updated".to_string(),
        workspace_key: Some(record.workspace_key.clone()),
        board_id: Some(record.board_id.clone()),
        data: serde_json::json!({ "reason": reason }),
    });
}

fn emit_question_final(
    state: &DaemonState,
    record: &BoardRecord,
    root: &str,
    questions: &[Question],
) {
    let _ = state.events.send(DaemonEvent {
        kind: "question_final".to_string(),
        workspace_key: Some(record.workspace_key.clone()),
        board_id: Some(record.board_id.clone()),
        data: serde_json::json!({
            "root": root,
            "questions": questions,
        }),
    });
}

/// Runs the daemon bound strictly to `127.0.0.1:<port>` until Ctrl+C.
pub async fn run_daemon(data_dir: Option<PathBuf>, port: u16) -> Result<(), DaemonError> {
    let store = BoardStore::new(data_dir)?;
    let token = ensure_token(store.data_dir())?;
    let listener = TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, port))).await?;
    let local_addr = listener.local_addr()?;
    let actual_port = local_addr.port();
    let addr_str = local_addr.to_string();

    let state_file = state_path(store.data_dir());
    write_json_atomic(
        &state_file,
        &DaemonStateFile {
            pid: std::process::id(),
            port: actual_port,
            addr: addr_str.clone(),
        },
    )?;
    set_owner_only_perms(&state_file)?;

    let (events, _) = broadcast::channel(128);
    let (v2_services, v2_bus) = init_v2_services(&store);
    let app = build_router(DaemonState {
        store: store.clone(),
        token,
        addr: addr_str,
        port: actual_port,
        v2_services,
        v2_bus,
        mcp_tasks: crate::mcp::McpTaskTracker::default(),
        lock: Arc::new(Mutex::new(())),
        events,
        pending_context: Arc::new(Mutex::new(HashMap::new())),
        sampling_peers: Arc::new(Mutex::new(HashMap::new())),
        discussion_workers: Arc::new(Mutex::new(HashMap::new())),
    });

    let serve_res = axum::serve(listener, app)
        .with_graceful_shutdown(async {
            let _ = tokio::signal::ctrl_c().await;
        })
        .await;

    let _ = fs::remove_file(&state_file);
    serve_res?;
    Ok(())
}

/// Spawns the daemon in a background Tokio task and returns its `DaemonState` too.
pub async fn spawn_daemon_task_with_state(
    data_dir: PathBuf,
    port: u16,
) -> Result<
    (
        SocketAddr,
        String,
        DaemonState,
        oneshot::Sender<()>,
        tokio::task::JoinHandle<()>,
    ),
    DaemonError,
> {
    let store = BoardStore::new(Some(data_dir))?;
    let token = ensure_token(store.data_dir())?;
    let listener = TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, port))).await?;
    let local_addr = listener.local_addr()?;
    let actual_port = local_addr.port();
    let addr_str = local_addr.to_string();

    let state_file = state_path(store.data_dir());
    write_json_atomic(
        &state_file,
        &DaemonStateFile {
            pid: std::process::id(),
            port: actual_port,
            addr: addr_str.clone(),
        },
    )?;
    set_owner_only_perms(&state_file)?;

    let (events, _) = broadcast::channel(128);
    let (v2_services, v2_bus) = init_v2_services(&store);
    let state = DaemonState {
        store,
        token: token.clone(),
        addr: addr_str,
        port: actual_port,
        v2_services,
        v2_bus,
        mcp_tasks: crate::mcp::McpTaskTracker::default(),
        lock: Arc::new(Mutex::new(())),
        events,
        pending_context: Arc::new(Mutex::new(HashMap::new())),
        sampling_peers: Arc::new(Mutex::new(HashMap::new())),
        discussion_workers: Arc::new(Mutex::new(HashMap::new())),
    };
    let app = build_router(state.clone());

    let (tx, rx) = oneshot::channel::<()>();
    let handle = tokio::spawn(async move {
        let _ = axum::serve(listener, app)
            .with_graceful_shutdown(async {
                let _ = rx.await;
            })
            .await;
        let _ = fs::remove_file(&state_file);
    });

    Ok((local_addr, token, state, tx, handle))
}

/// Spawns the daemon in a background Tokio task (useful for fast, isolated integration tests).
pub async fn spawn_daemon_task(
    data_dir: PathBuf,
    port: u16,
) -> Result<
    (
        SocketAddr,
        String,
        oneshot::Sender<()>,
        tokio::task::JoinHandle<()>,
    ),
    DaemonError,
> {
    let (addr, token, _state, tx, handle) = spawn_daemon_task_with_state(data_dir, port).await?;
    Ok((addr, token, tx, handle))
}

#[derive(Debug, Clone)]
pub struct DaemonClient {
    pub addr: String,
    pub port: u16,
    pub token: String,
    pub data_dir: PathBuf,
    http: reqwest::Client,
}

impl DaemonClient {
    pub fn new(addr: String, port: u16, token: String, data_dir: PathBuf) -> Self {
        Self {
            addr,
            port,
            token,
            data_dir,
            http: reqwest::Client::new(),
        }
    }

    pub fn base_url(&self) -> String {
        format!("http://{}", self.addr)
    }

    pub fn http_client(&self) -> &reqwest::Client {
        &self.http
    }

    pub async fn health(&self) -> Result<HealthResponse, DaemonError> {
        let resp = self
            .http
            .get(format!("{}/health", self.base_url()))
            .send()
            .await?
            .error_for_status()?;
        Ok(resp.json::<HealthResponse>().await?)
    }

    pub async fn rpc(
        &self,
        method: &str,
        params: serde_json::Value,
    ) -> Result<serde_json::Value, DaemonError> {
        let resp = self
            .http
            .post(format!("{}/rpc", self.base_url()))
            .bearer_auth(&self.token)
            .json(&RpcRequest {
                method: method.to_string(),
                params,
            })
            .send()
            .await?
            .error_for_status()?;
        let rpc_resp: RpcResponse = resp.json().await?;
        if rpc_resp.ok {
            Ok(rpc_resp.result.unwrap_or(serde_json::Value::Null))
        } else {
            Err(DaemonError::Rpc(
                rpc_resp.error.unwrap_or_else(|| "unknown error".into()),
            ))
        }
    }
}

/// Checks if a daemon is already running for `data_dir` (or on `port`).
pub async fn connect_running(
    data_dir: Option<PathBuf>,
    port: Option<u16>,
) -> Result<Option<DaemonClient>, DaemonError> {
    let dir = match data_dir {
        Some(d) => d,
        None => default_data_dir()?,
    };
    let state_file = state_path(&dir);
    let target_port = if let Some(p) = port {
        p
    } else if state_file.exists() {
        let raw = fs::read_to_string(&state_file)?;
        if let Ok(state) = serde_json::from_str::<DaemonStateFile>(&raw) {
            state.port
        } else {
            DEFAULT_PORT
        }
    } else {
        DEFAULT_PORT
    };

    let addr = format!("127.0.0.1:{target_port}");
    let token = if token_path(&dir).exists() {
        fs::read_to_string(token_path(&dir))?.trim().to_string()
    } else {
        String::new()
    };
    let client = DaemonClient::new(addr, target_port, token, dir);
    if client.health().await.is_ok() {
        Ok(Some(client))
    } else {
        Ok(None)
    }
}

/// Connects to an already-running daemon or auto-starts `piqado daemon` detached in the background.
pub async fn ensure_daemon(
    data_dir: Option<PathBuf>,
    port: Option<u16>,
    bin_override: Option<&Path>,
) -> Result<DaemonClient, DaemonError> {
    let dir = match data_dir {
        Some(d) => d,
        None => default_data_dir()?,
    };
    if let Some(client) = connect_running(Some(dir.clone()), port).await? {
        return Ok(client);
    }

    let target_port = port.unwrap_or(DEFAULT_PORT);
    let _ = ensure_token(&dir)?;
    let exe = match bin_override {
        Some(p) => p.to_path_buf(),
        None => std::env::current_exe()?,
    };

    Command::new(exe)
        .arg("daemon")
        .arg("--port")
        .arg(target_port.to_string())
        .arg("--data-dir")
        .arg(&dir)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;

    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        if let Some(client) = connect_running(Some(dir.clone()), Some(target_port)).await? {
            return Ok(client);
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(DaemonError::StartTimeout {
                addr: format!("127.0.0.1:{target_port}"),
            });
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

pub fn format_status(health: &HealthResponse) -> String {
    format!(
        "piqado daemon running on {} ({} workspaces, {} open)",
        health.addr, health.workspaces, health.open
    )
}
