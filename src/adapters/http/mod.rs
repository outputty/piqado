use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::domain::question::{AnswerBy, AskInput, TicketSummary};
use crate::domain::{DomainError, TaskStatus, UpsertProjectInput};
use crate::services::ServiceRegistry;

/// Build a headless v2 HTTP router (`/health`, `/rpc`) backed by `ServiceRegistry`.
pub fn router(services: ServiceRegistry) -> Router {
    Router::new()
        .route("/health", get(health))
        .route("/rpc", post(rpc))
        .with_state(services)
}

async fn health() -> Json<Value> {
    Json(json!({ "ok": true, "version": "v2" }))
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

async fn rpc(State(services): State<ServiceRegistry>, Json(req): Json<RpcRequest>) -> Response {
    match dispatch(&services, &req.method, req.params) {
        Ok(val) => ok_json(val),
        Err(err) => domain_error_response(err),
    }
}

fn dispatch(services: &ServiceRegistry, method: &str, params: Value) -> Result<Value, DomainError> {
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
            let projects = services.projects.list()?;
            to_json(projects)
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

        other => Err(DomainError::Validation(format!(
            "unknown rpc method '{other}'"
        ))),
    }
}
