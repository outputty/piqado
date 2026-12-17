use std::collections::VecDeque;
use std::convert::Infallible;
use std::sync::Arc;
use std::time::Duration;

use axum::extract::{Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use futures::stream::{self, Stream};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokio::sync::broadcast;

use crate::adapters::events::BroadcastEventBus;
use crate::domain::question::{AnswerBy, AskInput, TicketSummary};
use crate::domain::{
    CreateTodoInput, DomainError, EventEnvelope, EventScope, ReplayResult, SyncError, TaskStatus,
    TodoFilter, UpdateTodoInput, UpsertProjectInput,
};
use crate::ports::EventBus;
use crate::services::ServiceRegistry;

#[derive(Clone)]
struct HttpState {
    services: ServiceRegistry,
    bus: Option<Arc<BroadcastEventBus>>,
    bearer_token: Option<String>,
}

/// Build a headless v2 HTTP router (`/health`, `/rpc`) backed by `ServiceRegistry`.
pub fn router(services: ServiceRegistry) -> Router {
    let state = HttpState {
        services,
        bus: None,
        bearer_token: None,
    };
    Router::new()
        .route("/health", get(health))
        .route("/rpc", post(rpc))
        .with_state(state)
}

/// Build a headless v2 HTTP router (`/health`, `/rpc`, `/events` scoped SSE) backed by
/// `ServiceRegistry` and a `BroadcastEventBus`.
pub fn router_with_events(services: ServiceRegistry, bus: Arc<BroadcastEventBus>) -> Router {
    let state = HttpState {
        services,
        bus: Some(bus),
        bearer_token: None,
    };
    Router::new()
        .route("/health", get(health))
        .route("/rpc", post(rpc))
        .route("/events", get(events_sse))
        .with_state(state)
}

/// Build a headless v2 HTTP router requiring `Authorization: Bearer <token>` on `/rpc` and
/// `/events` (while `/health` remains public), used when mounted on the local daemon.
pub fn router_with_auth(
    services: ServiceRegistry,
    bus: Arc<BroadcastEventBus>,
    bearer_token: String,
) -> Router {
    let state = HttpState {
        services,
        bus: Some(bus),
        bearer_token: Some(bearer_token),
    };
    Router::new()
        .route("/health", get(health))
        .route("/rpc", post(rpc))
        .route("/events", get(events_sse))
        .with_state(state)
}

fn check_auth(headers: &HeaderMap, expected: Option<&str>) -> Result<(), StatusCode> {
    let Some(expected) = expected else {
        return Ok(());
    };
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

async fn health(State(state): State<HttpState>) -> Json<Value> {
    Json(json!({
        "ok": true,
        "version": "v2",
        "latest_seq": state.services.events.latest_seq(),
    }))
}

#[derive(Debug, Deserialize)]
struct EventsQuery {
    #[serde(default)]
    project: Option<String>,
    #[serde(default)]
    session: Option<String>,
    #[serde(default)]
    task: Option<String>,
    #[serde(default)]
    after_seq: Option<u64>,
}

struct SseStreamState {
    scope: EventScope,
    replay: VecDeque<EventEnvelope>,
    pending_resync: Option<Value>,
    last_sent_seq: u64,
    rx: broadcast::Receiver<EventEnvelope>,
}

fn envelope_to_sse_event(envelope: &EventEnvelope) -> Event {
    let payload = serde_json::to_string(envelope).unwrap_or_else(|_| "{}".to_string());
    Event::default()
        .id(envelope.seq.to_string())
        .event(envelope.event_name())
        .data(payload)
}

async fn events_sse(
    State(state): State<HttpState>,
    headers: HeaderMap,
    Query(query): Query<EventsQuery>,
) -> Result<Sse<impl Stream<Item = Result<Event, Infallible>>>, StatusCode> {
    check_auth(&headers, state.bearer_token.as_deref())?;
    let bus = state.bus.ok_or(StatusCode::SERVICE_UNAVAILABLE)?;

    let scope = EventScope {
        project_id: query.project.filter(|s| !s.trim().is_empty()),
        session_id: query.session.filter(|s| !s.trim().is_empty()),
        task_id: query.task.filter(|s| !s.trim().is_empty()),
    };

    let header_cursor = headers
        .get("last-event-id")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.trim().parse::<u64>().ok());
    let cursor = header_cursor.or(query.after_seq);

    // Subscribe BEFORE reading replay so no event between replay and live stream is lost.
    let rx = bus.subscribe();

    let (replay, pending_resync, last_sent_seq) = match cursor {
        Some(after_seq) => match bus.replay_since(after_seq, &scope) {
            ReplayResult::Events(events) => (VecDeque::from(events), None, after_seq),
            ReplayResult::ResyncRequired {
                oldest_available_seq,
                latest_seq,
            } => (
                VecDeque::new(),
                Some(json!({
                    "reason": "cursor_expired",
                    "oldest_available_seq": oldest_available_seq,
                    "latest_seq": latest_seq,
                })),
                latest_seq,
            ),
        },
        None => (VecDeque::new(), None, bus.latest_seq()),
    };

    let initial = SseStreamState {
        scope,
        replay,
        pending_resync,
        last_sent_seq,
        rx,
    };

    let stream = stream::unfold(initial, |mut st| async move {
        if let Some(resync_payload) = st.pending_resync.take() {
            let ev = Event::default()
                .event("resync_required")
                .data(resync_payload.to_string());
            return Some((Ok(ev), st));
        }

        if let Some(env) = st.replay.pop_front() {
            st.last_sent_seq = st.last_sent_seq.max(env.seq);
            let ev = envelope_to_sse_event(&env);
            return Some((Ok(ev), st));
        }

        loop {
            match st.rx.recv().await {
                Ok(env) => {
                    if env.seq <= st.last_sent_seq || !st.scope.matches(&env) {
                        continue;
                    }
                    st.last_sent_seq = env.seq;
                    let ev = envelope_to_sse_event(&env);
                    return Some((Ok(ev), st));
                }
                Err(broadcast::error::RecvError::Lagged(skipped)) => {
                    let ev = Event::default().event("resync_required").data(
                        json!({
                            "reason": "lagged",
                            "skipped": skipped,
                        })
                        .to_string(),
                    );
                    return Some((Ok(ev), st));
                }
                Err(broadcast::error::RecvError::Closed) => return None,
            }
        }
    });

    Ok(Sse::new(stream).keep_alive(KeepAlive::new().interval(Duration::from_secs(15))))
}

#[derive(Debug, Deserialize)]
struct RpcRequest {
    method: String,
    #[serde(default)]
    params: Value,
}

#[derive(Debug, Serialize)]
struct RpcErrorBody {
    ok: bool,
    error: &'static str,
    message: String,
}

fn domain_error_response(err: DomainError) -> Response {
    let (status, code) = match &err {
        DomainError::ReadOnlySession { .. } => (StatusCode::CONFLICT, "ReadOnlySession"),
        DomainError::Conflict(_) => (StatusCode::CONFLICT, "Conflict"),
        DomainError::NotFound { .. } => (StatusCode::NOT_FOUND, "NotFound"),
        DomainError::Validation(_) => (StatusCode::BAD_REQUEST, "ValidationError"),
        DomainError::Board(_) => (StatusCode::BAD_REQUEST, "BoardError"),
        DomainError::Storage(_) => (StatusCode::INTERNAL_SERVER_ERROR, "StorageError"),
    };
    let body = RpcErrorBody {
        ok: false,
        error: code,
        message: err.to_string(),
    };
    (status, Json(body)).into_response()
}

fn parse_params<T: for<'de> Deserialize<'de>>(params: Value) -> Result<T, DomainError> {
    serde_json::from_value(params)
        .map_err(|e| DomainError::Validation(format!("invalid params: {e}")))
}

fn to_json<T: Serialize>(value: T) -> Result<Value, DomainError> {
    serde_json::to_value(value)
        .map_err(|e| DomainError::Storage(format!("serialize response: {e}")))
}

fn ok_json<T: Serialize>(data: T) -> Response {
    (StatusCode::OK, Json(json!({ "ok": true, "data": data }))).into_response()
}

async fn rpc(
    State(state): State<HttpState>,
    headers: HeaderMap,
    Json(req): Json<RpcRequest>,
) -> Response {
    if let Err(status) = check_auth(&headers, state.bearer_token.as_deref()) {
        return status.into_response();
    }
    match dispatch(&state.services, &req.method, req.params).await {
        Ok(val) => ok_json(val),
        Err(err) => domain_error_response(err),
    }
}

pub async fn dispatch(
    services: &ServiceRegistry,
    method: &str,
    params: Value,
) -> Result<Value, DomainError> {
    match method {
        // --- Projects ---
        "project.upsert" => {
            let input: UpsertProjectInput = parse_params(params)?;
            let project = services.projects.upsert(input)?;
            to_json(project)
        }
        "project.get" => {
            #[derive(Deserialize)]
            struct P {
                project_id: String,
            }
            let p: P = parse_params(params)?;
            let project = services.projects.get(&p.project_id)?;
            to_json(project)
        }
        "project.list" => {
            let last_seq = services.events.latest_seq();
            let projects = services.projects.list()?;
            Ok(json!({
                "last_seq": last_seq,
                "projects": projects,
            }))
        }

        // --- Sessions ---
        "session.attach" => {
            #[derive(Deserialize)]
            struct P {
                project_id: String,
                session_id: String,
                #[serde(default)]
                name: Option<String>,
            }
            let p: P = parse_params(params)?;
            let session = services
                .sessions
                .attach(&p.project_id, &p.session_id, p.name)?;
            to_json(session)
        }
        "session.heartbeat" => {
            #[derive(Deserialize)]
            struct P {
                session_id: String,
            }
            let p: P = parse_params(params)?;
            let session = services.sessions.heartbeat(&p.session_id)?;
            to_json(session)
        }
        "session.detach" => {
            #[derive(Deserialize)]
            struct P {
                session_id: String,
            }
            let p: P = parse_params(params)?;
            let session = services.sessions.detach(&p.session_id)?;
            to_json(session)
        }
        "session.set_active_task" => {
            #[derive(Deserialize)]
            struct P {
                session_id: String,
                #[serde(default)]
                task_id: Option<String>,
            }
            let p: P = parse_params(params)?;
            let session = services
                .sessions
                .set_active_task(&p.session_id, p.task_id)?;
            to_json(session)
        }
        "session.get" => {
            #[derive(Deserialize)]
            struct P {
                session_id: String,
            }
            let p: P = parse_params(params)?;
            let session = services.sessions.get(&p.session_id)?;
            to_json(session)
        }
        "session.list" => {
            #[derive(Deserialize)]
            struct P {
                project_id: String,
            }
            let p: P = parse_params(params)?;
            let sessions = services.sessions.list_by_project(&p.project_id)?;
            to_json(sessions)
        }
        "session.snapshot" => {
            #[derive(Deserialize)]
            struct P {
                session_id: String,
            }
            let p: P = parse_params(params)?;
            // Capture cursor BEFORE reading state so concurrent mutations replay cleanly.
            let last_seq = services.events.latest_seq();
            let session = services.sessions.get(&p.session_id)?;
            let project = services.projects.get(&session.project_id)?;
            let tasks = services.tasks.list_by_project(&session.project_id)?;
            let active_task = session
                .active_task_id
                .as_deref()
                .and_then(|tid| tasks.iter().find(|t| t.id == tid).cloned());
            Ok(json!({
                "last_seq": last_seq,
                "project": project,
                "session": session,
                "active_task": active_task,
                "tasks": tasks,
            }))
        }

        // --- Tasks ---
        "task.create" => {
            #[derive(Deserialize)]
            struct P {
                project_id: String,
                task_id: String,
                title: String,
            }
            let p: P = parse_params(params)?;
            let task = services.tasks.create(&p.project_id, &p.task_id, &p.title)?;
            to_json(task)
        }
        "task.get" => {
            #[derive(Deserialize)]
            struct P {
                task_id: String,
            }
            let p: P = parse_params(params)?;
            let task = services.tasks.get(&p.task_id)?;
            to_json(task)
        }
        "task.snapshot" => {
            #[derive(Deserialize)]
            struct P {
                task_id: String,
            }
            let p: P = parse_params(params)?;
            let last_seq = services.events.latest_seq();
            let task = services.tasks.get(&p.task_id)?;
            let todos = services.todos.list_by_task(&p.task_id, TodoFilter::All)?;
            Ok(json!({
                "last_seq": last_seq,
                "task": task,
                "todos": todos,
            }))
        }
        "task.list" => {
            #[derive(Deserialize)]
            struct P {
                project_id: String,
            }
            let p: P = parse_params(params)?;
            let tasks = services.tasks.list_by_project(&p.project_id)?;
            to_json(tasks)
        }
        "task.update_status" => {
            #[derive(Deserialize)]
            struct P {
                session_id: String,
                task_id: String,
                status: TaskStatus,
            }
            let p: P = parse_params(params)?;
            let task = services
                .tasks
                .update_status(&p.session_id, &p.task_id, p.status)?;
            to_json(task)
        }
        "task.update_summary" => {
            #[derive(Deserialize)]
            struct P {
                session_id: String,
                task_id: String,
                tickets: Vec<TicketSummary>,
                #[serde(default)]
                after: Option<String>,
            }
            let p: P = parse_params(params)?;
            let task =
                services
                    .tasks
                    .update_summary(&p.session_id, &p.task_id, p.tickets, p.after)?;
            to_json(task)
        }
        "task.checkpoint" => {
            #[derive(Deserialize)]
            struct P {
                session_id: String,
                task_id: String,
                kind: String,
                summary: String,
            }
            let p: P = parse_params(params)?;
            let cp =
                services
                    .tasks
                    .record_checkpoint(&p.session_id, &p.task_id, &p.kind, &p.summary)?;
            to_json(cp)
        }

        // --- Questions ---
        "question.ask" => {
            #[derive(Deserialize)]
            struct P {
                session_id: String,
                task_id: String,
                input: AskInput,
            }
            let p: P = parse_params(params)?;
            let q = services.questions.ask(&p.session_id, &p.task_id, p.input)?;
            to_json(q)
        }
        "question.answer" => {
            #[derive(Deserialize)]
            struct P {
                session_id: String,
                task_id: String,
                code: String,
                answer: String,
                #[serde(default)]
                notes: Option<String>,
                #[serde(default)]
                by: AnswerBy,
            }
            let p: P = parse_params(params)?;
            let q = services.questions.answer(
                &p.session_id,
                &p.task_id,
                &p.code,
                &p.answer,
                p.notes.as_deref(),
                p.by,
            )?;
            to_json(q)
        }
        "question.drop" => {
            #[derive(Deserialize)]
            struct P {
                session_id: String,
                task_id: String,
                code: String,
                #[serde(default)]
                why: String,
            }
            let p: P = parse_params(params)?;
            services
                .questions
                .drop_question(&p.session_id, &p.task_id, &p.code, &p.why)?;
            Ok(json!({ "dropped": p.code }))
        }
        "question.list" => {
            #[derive(Deserialize)]
            struct P {
                task_id: String,
            }
            let p: P = parse_params(params)?;
            let questions = services.questions.list(&p.task_id)?;
            to_json(questions)
        }

        // --- Todos ---
        "todo.create" => {
            let input: CreateTodoInput = parse_params(params)?;
            let todo = services.todos.create(input)?;
            to_json(todo)
        }
        "todo.create_batch" => {
            #[derive(Deserialize)]
            struct P {
                task_id: String,
                tasks: Vec<CreateTodoInput>,
            }
            let p: P = parse_params(params)?;
            let created = services.todos.create_batch(&p.task_id, p.tasks)?;
            to_json(created)
        }
        "todo.clear" => {
            #[derive(Deserialize)]
            struct P {
                task_id: String,
            }
            let p: P = parse_params(params)?;
            let cleared = services.todos.clear(&p.task_id)?;
            Ok(json!({ "cleared": cleared, "task_id": p.task_id }))
        }
        "todo.get" => {
            #[derive(Deserialize)]
            struct P {
                todo_id: String,
            }
            let p: P = parse_params(params)?;
            let todo = services.todos.get(&p.todo_id)?;
            to_json(todo)
        }
        "todo.list" => {
            fn default_true() -> bool {
                true
            }
            #[derive(Deserialize)]
            struct P {
                #[serde(default)]
                task_id: Option<String>,
                #[serde(default)]
                project_id: Option<String>,
                #[serde(default)]
                filter: TodoFilter,
                #[serde(default = "default_true")]
                include_steps: bool,
            }
            let p: P = parse_params(params)?;
            let mut todos = match (p.task_id, p.project_id) {
                (Some(tid), _) => services.todos.list_by_task(&tid, p.filter)?,
                (None, Some(pid)) => services.todos.list_by_project(&pid, p.filter)?,
                (None, None) => {
                    return Err(DomainError::Validation(
                        "todo.list requires either task_id or project_id".to_string(),
                    ));
                }
            };
            if !p.include_steps {
                todos.retain(|t| !t.kind.is_runtime_step());
            }
            to_json(todos)
        }
        "todo.update" => {
            #[derive(Deserialize)]
            struct P {
                todo_id: String,
                #[serde(flatten)]
                input: UpdateTodoInput,
            }
            let p: P = parse_params(params)?;
            let todo = services.todos.update(&p.todo_id, p.input)?;
            to_json(todo)
        }
        "todo.delete" => {
            #[derive(Deserialize)]
            struct P {
                todo_id: String,
            }
            let p: P = parse_params(params)?;
            let deleted = services.todos.delete(&p.todo_id)?;
            Ok(json!({ "deleted": deleted, "todo_id": p.todo_id }))
        }

        // --- Sync ---
        "sync.providers" => {
            let providers = services.sync.list_providers()?;
            Ok(json!({ "providers": providers }))
        }
        "sync.run" => {
            #[derive(Deserialize)]
            struct P {
                project_id: String,
                provider: String,
                #[serde(default)]
                default_task_id: Option<String>,
            }
            let p: P = parse_params(params)?;
            let report = services
                .sync
                .run_sync(
                    &p.project_id,
                    &p.provider,
                    p.default_task_id.as_deref(),
                    |_, _, _| {},
                )
                .await
                .map_err(|e| match e {
                    SyncError::Domain(d) => d,
                    SyncError::ProviderNotFound(name) => DomainError::NotFound {
                        entity: "sync_provider",
                        id: name,
                    },
                    SyncError::Conflict { external_id, .. } => {
                        DomainError::Conflict(format!("sync conflict on '{external_id}'"))
                    }
                    SyncError::Provider(msg) => DomainError::Storage(msg),
                })?;
            to_json(report)
        }

        other => Err(DomainError::Validation(format!(
            "unknown rpc method '{other}'"
        ))),
    }
}
