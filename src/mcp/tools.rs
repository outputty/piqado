use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::{CallToolResult, ContentBlock, ProgressNotificationParam, Resource};
use rmcp::service::RequestContext;
use rmcp::{tool, tool_router, ErrorData as McpError, RoleServer};
use schemars::JsonSchema;
use serde::Deserialize;

use crate::board::{AnswerBy, AskInput, QuestionOption, Revision, TicketSummary, WaitsFor};
use crate::mcp::PiqadoMcpServer;

fn structured_with_links(
    text: String,
    structured: serde_json::Value,
    links: Vec<Resource>,
) -> CallToolResult {
    let mut res = CallToolResult::structured(structured);
    let mut blocks = Vec::with_capacity(1 + links.len());
    blocks.push(ContentBlock::text(text));
    for link in links {
        blocks.push(ContentBlock::resource_link(link));
    }
    res.content = blocks;
    res
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct OptionParam {
    pub label: String,
    #[serde(default)]
    pub detail: Option<String>,
    #[serde(default)]
    pub context: Option<String>,
}

impl From<OptionParam> for QuestionOption {
    fn from(o: OptionParam) -> Self {
        Self {
            label: o.label,
            detail: o.detail,
            context: o.context,
        }
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum WaitsForParam {
    All(String),
    Codes(Vec<String>),
}

impl TryFrom<WaitsForParam> for WaitsFor {
    type Error = McpError;

    fn try_from(val: WaitsForParam) -> Result<Self, Self::Error> {
        match val {
            WaitsForParam::All(s) if s == "all" => Ok(WaitsFor::All),
            WaitsForParam::All(other) => Err(McpError::invalid_params(
                format!("waitsFor string must be \"all\", got {other:?}"),
                None,
            )),
            WaitsForParam::Codes(codes) => Ok(WaitsFor::Codes(codes)),
        }
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct AskParams {
    pub question: String,
    #[serde(default)]
    pub preamble: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub example: Option<String>,
    #[serde(default)]
    pub options: Option<Vec<OptionParam>>,
    #[serde(default)]
    pub parent: Option<String>,
    #[serde(default)]
    pub blocking: Option<bool>,
    #[serde(default)]
    pub section: Option<String>,
    #[serde(default, rename = "waitsFor")]
    pub waits_for: Option<WaitsForParam>,
    #[serde(default)]
    pub multiple: Option<bool>,
    #[serde(default)]
    pub exclusive: Option<Vec<Vec<String>>>,
    #[serde(default)]
    pub workspace: Option<String>,
    #[serde(default)]
    pub task_id: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ReopenQuestionParams {
    pub code: String,
    pub why: String,
    #[serde(default)]
    pub workspace: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct AnswerQuestionParams {
    pub code: String,
    pub answer: String,
    #[serde(default)]
    pub notes: Option<String>,
    #[serde(default)]
    pub workspace: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct DropQuestionParams {
    pub code: String,
    pub why: String,
    #[serde(default)]
    pub workspace: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ReviseQuestionParams {
    pub code: String,
    #[serde(default)]
    pub question: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub example: Option<String>,
    #[serde(default)]
    pub options: Option<Vec<OptionParam>>,
    #[serde(default)]
    pub multiple: Option<bool>,
    #[serde(default)]
    pub exclusive: Option<Vec<Vec<String>>>,
    #[serde(default)]
    pub workspace: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ReviseSectionParams {
    pub section: String,
    pub preamble: String,
    #[serde(default)]
    pub workspace: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct TicketSummaryParam {
    pub title: String,
    #[serde(default)]
    pub url: Option<String>,
    pub problem: String,
    pub solution: String,
    #[serde(default, rename = "endState")]
    pub end_state: Option<String>,
    #[serde(default)]
    pub architecture: Option<String>,
    #[serde(default)]
    pub before: Option<String>,
    #[serde(default)]
    pub after: Option<String>,
    #[serde(default)]
    pub language: Option<String>,
}

impl From<TicketSummaryParam> for TicketSummary {
    fn from(t: TicketSummaryParam) -> Self {
        Self {
            title: t.title,
            url: t.url,
            problem: t.problem,
            solution: t.solution,
            end_state: t.end_state,
            architecture: t.architecture,
            before: t.before,
            after: t.after,
            language: t.language,
        }
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct WriteSummaryParams {
    pub tickets: Vec<TicketSummaryParam>,
    #[serde(default)]
    pub after: Option<String>,
    #[serde(default)]
    pub workspace: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ListQuestionsParams {
    #[serde(default)]
    pub section: Option<String>,
    #[serde(default)]
    pub workspace: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct SessionAttachParams {
    pub project_id: String,
    pub session_id: String,
    #[serde(default)]
    pub project_name: Option<String>,
    #[serde(default)]
    pub repo_root: Option<String>,
    #[serde(default)]
    pub name: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct TaskActivateParams {
    pub session_id: String,
    pub task_id: String,
    #[serde(default)]
    pub project_id: Option<String>,
    #[serde(default)]
    pub title: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct TodoManageParams {
    /// Action to perform: create, get, list, update, delete, clear.
    pub action: String,
    #[serde(default)]
    pub todo_id: Option<String>,
    #[serde(default)]
    pub task_id: Option<String>,
    #[serde(default)]
    pub project_id: Option<String>,
    #[serde(default)]
    pub parent_id: Option<String>,
    #[serde(default)]
    pub kind: Option<String>,
    #[serde(default)]
    pub subject: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub active_form: Option<String>,
    #[serde(default)]
    pub owner: Option<String>,
    #[serde(default)]
    pub steered_by_user: Option<bool>,
    #[serde(default)]
    pub status: Option<String>,
    #[serde(default)]
    pub plan: Option<String>,
    #[serde(default)]
    pub summary: Option<String>,
    #[serde(default)]
    pub code_example: Option<String>,
    #[serde(default)]
    pub blocked_by: Vec<String>,
    #[serde(default)]
    pub add_blocked_by: Vec<String>,
    #[serde(default)]
    pub remove_blocked_by: Vec<String>,
    #[serde(default)]
    pub blocked_reason: Option<String>,
    #[serde(default)]
    pub pr_url: Option<String>,
    #[serde(default)]
    pub metadata: Option<serde_json::Value>,
    #[serde(default)]
    pub complete_children: bool,
    #[serde(default)]
    pub filter: Option<String>,
    /// Set false on `list` to hide runtime steps (`step`, `review`, `fix`).
    #[serde(default)]
    pub include_steps: Option<bool>,
    /// Batch of todo items (each may nest `subtasks` and `steps`) for `action: "create"`.
    #[serde(default)]
    pub tasks: Vec<serde_json::Value>,
    /// Nested subtasks under the created item for `action: "create"`.
    #[serde(default)]
    pub subtasks: Vec<serde_json::Value>,
    /// Nested runtime steps under the created item for `action: "create"`.
    #[serde(default)]
    pub steps: Vec<serde_json::Value>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct SyncRunParams {
    pub project_id: String,
    pub provider: String,
    #[serde(default)]
    pub default_task_id: Option<String>,
    /// Optional explicit MCP Task ID to track sync progress via `tasks/get`.
    #[serde(default)]
    pub mcp_task_id: Option<String>,
}

#[tool_router(vis = "pub(crate)")]
impl PiqadoMcpServer {
    #[tool(
        description = "Ask the user a question on the workspace board. Returns the question code immediately when blocking is false, or waits for the final answer when blocking is true."
    )]
    pub async fn ask(
        &self,
        Parameters(params): Parameters<AskParams>,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, McpError> {
        let workspace_dir = self
            .resolve_workspace(params.workspace.as_deref(), &context)
            .await;
        let blocking = params.blocking.unwrap_or(false);
        let waits_for = params.waits_for.map(TryInto::try_into).transpose()?;
        let input = AskInput {
            question: params.question,
            preamble: params.preamble,
            description: params.description,
            example: params.example,
            options: params
                .options
                .unwrap_or_default()
                .into_iter()
                .map(Into::into)
                .collect(),
            parent: params.parent,
            blocking,
            section: params.section,
            waits_for,
            multiple: params.multiple.unwrap_or(false),
            exclusive: params.exclusive.unwrap_or_default(),
        };

        let created = self
            .backend
            .rpc(
                "board.ask",
                serde_json::json!({
                    "workspace_dir": workspace_dir,
                    "input": input,
                }),
            )
            .await?;

        let code = created["code"].as_str().unwrap_or("Q1").to_string();
        let mcp_task_id = params
            .task_id
            .clone()
            .unwrap_or_else(|| format!("ask-{code}-{}", uuid::Uuid::new_v4().simple()));

        if !blocking {
            let text = format!(
                "{code} asked. Keep working; its answer arrives once it and its follow-ups are answered."
            );
            let structured = serde_json::json!({
                "code": code,
                "blocking": false,
                "status": "open",
            });
            let links = vec![Resource::new(
                format!("piqado://tasks/{mcp_task_id}/questions"),
                format!("Question {code}"),
            )
            .with_mime_type("application/json")];
            return Ok(structured_with_links(text, structured, links));
        }

        let cancel_notify = self.task_tracker.start(
            mcp_task_id.clone(),
            format!("Waiting for user answer to {code}"),
            Some(context.id.to_string()),
        );

        let progress_token = context.meta.get_progress_token();
        if let Some(ref token) = progress_token {
            let _ = context
                .peer
                .notify_progress(
                    ProgressNotificationParam::new(token.clone(), 0.0)
                        .with_total(1.0)
                        .with_message(format!("Waiting for user answer to {code}")),
                )
                .await;
        }

        let ready = tokio::select! {
            res = self.backend.wait_for_tree_ready(&workspace_dir, &code) => match res {
                Ok(ready) => ready,
                Err(err) => {
                    self.task_tracker.fail(&mcp_task_id, err.message.to_string());
                    return Err(err);
                }
            },
            _ = context.ct.cancelled() => {
                self.task_tracker
                    .mark_cancelled(&mcp_task_id, "cancelled by client notification");
                return Err(McpError::internal_error(
                    format!("blocking ask {code} cancelled"),
                    None,
                ));
            }
            _ = cancel_notify.notified() => {
                return Err(McpError::internal_error(
                    format!("blocking ask {code} cancelled via tasks/cancel"),
                    None,
                ));
            }
        };

        if let Some(ref token) = progress_token {
            let _ = context
                .peer
                .notify_progress(
                    ProgressNotificationParam::new(token.clone(), 1.0)
                        .with_total(1.0)
                        .with_message(format!("Received final answer for {code}")),
                )
                .await;
        }

        let primary = ready
            .iter()
            .find(|q| q.code == code)
            .and_then(|q| q.answer.as_deref())
            .unwrap_or("");
        let summary = ready
            .iter()
            .map(|q| format!("{}: {}", q.code, q.answer.as_deref().unwrap_or("")))
            .collect::<Vec<_>>()
            .join("\n");

        let structured = serde_json::json!({
            "code": code,
            "task_id": mcp_task_id,
            "blocking": true,
            "answer": primary,
            "ready": ready,
        });
        if let Some(obj) = structured.as_object() {
            self.task_tracker
                .complete(&mcp_task_id, obj.clone(), format!("Answered {code}"));
        }

        let text = format!("Final answer to {code}: {primary}\n{summary}");
        let links = vec![Resource::new(
            format!("piqado://tasks/{mcp_task_id}/questions"),
            format!("Answers for {code}"),
        )
        .with_mime_type("application/json")];

        Ok(structured_with_links(text, structured, links))
    }

    #[tool(
        description = "Reopen an answered question (and any dependents waiting on it) when an answer conflicts with a fact, principle, or code."
    )]
    pub async fn reopen_question(
        &self,
        Parameters(params): Parameters<ReopenQuestionParams>,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, McpError> {
        let workspace_dir = self
            .resolve_workspace(params.workspace.as_deref(), &context)
            .await;
        let res = self
            .backend
            .rpc(
                "board.reopen",
                serde_json::json!({
                    "workspace_dir": workspace_dir,
                    "code": params.code,
                    "why": params.why,
                }),
            )
            .await?;
        Ok(CallToolResult::success(vec![
            rmcp::model::ContentBlock::text(serde_json::to_string_pretty(&res).unwrap_or_default()),
        ]))
    }

    #[tool(
        description = "Record an answer to a question on behalf of the user (e.g., when answered in chat)."
    )]
    pub async fn answer_question(
        &self,
        Parameters(params): Parameters<AnswerQuestionParams>,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, McpError> {
        let workspace_dir = self
            .resolve_workspace(params.workspace.as_deref(), &context)
            .await;
        let res = self
            .backend
            .rpc(
                "board.answer",
                serde_json::json!({
                    "workspace_dir": workspace_dir,
                    "code": params.code,
                    "answer": params.answer,
                    "notes": params.notes,
                    "by": AnswerBy::Session,
                }),
            )
            .await?;
        Ok(CallToolResult::success(vec![
            rmcp::model::ContentBlock::text(serde_json::to_string_pretty(&res).unwrap_or_default()),
        ]))
    }

    #[tool(
        description = "Drop an open question that is no longer needed so it does not hold back its tree."
    )]
    pub async fn drop_question(
        &self,
        Parameters(params): Parameters<DropQuestionParams>,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, McpError> {
        let workspace_dir = self
            .resolve_workspace(params.workspace.as_deref(), &context)
            .await;
        let res = self
            .backend
            .rpc(
                "board.drop",
                serde_json::json!({
                    "workspace_dir": workspace_dir,
                    "code": params.code,
                    "why": params.why,
                }),
            )
            .await?;
        Ok(CallToolResult::success(vec![
            rmcp::model::ContentBlock::text(serde_json::to_string_pretty(&res).unwrap_or_default()),
        ]))
    }

    #[tool(
        description = "Revise a question's wording, description, example, options, multiple, or exclusive groups."
    )]
    pub async fn revise_question(
        &self,
        Parameters(params): Parameters<ReviseQuestionParams>,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, McpError> {
        let workspace_dir = self
            .resolve_workspace(params.workspace.as_deref(), &context)
            .await;
        let revision = Revision {
            question: params.question,
            description: params.description,
            example: params.example,
            options: params
                .options
                .map(|opts| opts.into_iter().map(Into::into).collect()),
            multiple: params.multiple,
            exclusive: params.exclusive,
        };
        let res = self
            .backend
            .rpc(
                "board.revise_question",
                serde_json::json!({
                    "workspace_dir": workspace_dir,
                    "code": params.code,
                    "revision": revision,
                }),
            )
            .await?;
        Ok(CallToolResult::success(vec![
            rmcp::model::ContentBlock::text(serde_json::to_string_pretty(&res).unwrap_or_default()),
        ]))
    }

    #[tool(description = "Revise a section's preamble.")]
    pub async fn revise_section(
        &self,
        Parameters(params): Parameters<ReviseSectionParams>,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, McpError> {
        let workspace_dir = self
            .resolve_workspace(params.workspace.as_deref(), &context)
            .await;
        let res = self
            .backend
            .rpc(
                "board.revise_section",
                serde_json::json!({
                    "workspace_dir": workspace_dir,
                    "section": params.section,
                    "preamble": params.preamble,
                }),
            )
            .await?;
        Ok(CallToolResult::success(vec![
            rmcp::model::ContentBlock::text(serde_json::to_string_pretty(&res).unwrap_or_default()),
        ]))
    }

    #[tool(
        description = "Write or update the executive summary ticket cards for the workspace board."
    )]
    pub async fn write_summary(
        &self,
        Parameters(params): Parameters<WriteSummaryParams>,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, McpError> {
        let workspace_dir = self
            .resolve_workspace(params.workspace.as_deref(), &context)
            .await;
        let tickets: Vec<TicketSummary> = params.tickets.into_iter().map(Into::into).collect();
        let res = self
            .backend
            .rpc(
                "board.write_summary",
                serde_json::json!({
                    "workspace_dir": workspace_dir,
                    "tickets": tickets,
                    "after": params.after,
                }),
            )
            .await?;
        Ok(CallToolResult::success(vec![
            rmcp::model::ContentBlock::text(serde_json::to_string_pretty(&res).unwrap_or_default()),
        ]))
    }

    #[tool(
        description = "List all questions on the workspace board, optionally filtered by section."
    )]
    pub async fn list_questions(
        &self,
        Parameters(params): Parameters<ListQuestionsParams>,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, McpError> {
        let workspace_dir = self
            .resolve_workspace(params.workspace.as_deref(), &context)
            .await;
        let record = self.backend.get_record(&workspace_dir).await?;
        let questions: Vec<_> = match params.section {
            Some(ref sec) => record
                .questions
                .into_iter()
                .filter(|q| q.section.as_deref() == Some(sec.as_str()))
                .collect(),
            None => record.questions,
        };
        Ok(CallToolResult::success(vec![
            rmcp::model::ContentBlock::text(
                serde_json::to_string_pretty(&questions).unwrap_or_default(),
            ),
        ]))
    }

    #[tool(
        description = "Attach a live agent session to a v2 project (upserting the project if needed) and return structured session metadata with resource links."
    )]
    pub async fn session_attach(
        &self,
        Parameters(params): Parameters<SessionAttachParams>,
    ) -> Result<CallToolResult, McpError> {
        let proj_name = params
            .project_name
            .unwrap_or_else(|| params.project_id.clone());
        let project = self
            .backend
            .v2_rpc(
                "project.upsert",
                serde_json::json!({
                    "id": params.project_id,
                    "name": proj_name,
                    "repo_root": params.repo_root,
                }),
            )
            .await?;
        let session = self
            .backend
            .v2_rpc(
                "session.attach",
                serde_json::json!({
                    "project_id": params.project_id,
                    "session_id": params.session_id,
                    "name": params.name,
                }),
            )
            .await?;

        let structured = serde_json::json!({
            "project": project,
            "session": session,
        });
        let text = serde_json::to_string_pretty(&structured).unwrap_or_default();
        let links = vec![
            Resource::new(
                format!("piqado://projects/{}", params.project_id),
                format!("Project {}", params.project_id),
            )
            .with_mime_type("application/json"),
            Resource::new(
                format!("piqado://sessions/{}", params.session_id),
                format!("Session {}", params.session_id),
            )
            .with_mime_type("application/json"),
        ];
        Ok(structured_with_links(text, structured, links))
    }

    #[tool(
        description = "Activate a task on a live v2 session (creating the task if project_id and title are supplied) and return structured state with resource links."
    )]
    pub async fn task_activate(
        &self,
        Parameters(params): Parameters<TaskActivateParams>,
    ) -> Result<CallToolResult, McpError> {
        if let (Some(project_id), Some(title)) =
            (params.project_id.as_deref(), params.title.as_deref())
        {
            if let Err(err) = self
                .backend
                .v2_rpc(
                    "task.create",
                    serde_json::json!({
                        "project_id": project_id,
                        "task_id": params.task_id,
                        "title": title,
                    }),
                )
                .await
            {
                if !err.message.contains("already exists") {
                    return Err(err);
                }
            }
        }

        let session = self
            .backend
            .v2_rpc(
                "session.set_active_task",
                serde_json::json!({
                    "session_id": params.session_id,
                    "task_id": params.task_id,
                }),
            )
            .await?;
        let task = self
            .backend
            .v2_rpc("task.get", serde_json::json!({ "task_id": params.task_id }))
            .await?;

        let structured = serde_json::json!({
            "session": session,
            "task": task,
        });
        let text = serde_json::to_string_pretty(&structured).unwrap_or_default();
        let links = vec![
            Resource::new(
                format!("piqado://tasks/{}/questions", params.task_id),
                format!("Task {} Questions", params.task_id),
            )
            .with_mime_type("application/json"),
            Resource::new(
                format!("piqado://tasks/{}/todos", params.task_id),
                format!("Task {} Todos", params.task_id),
            )
            .with_mime_type("application/json"),
        ];
        Ok(structured_with_links(text, structured, links))
    }

    #[tool(
        description = "Create (single or batch `tasks[]` with nested `subtasks[]`/`steps[]`), list, get, update, delete, or clear native hierarchical todos/issues on a v2 task. If `task_id` is omitted, resolves the workspace's active session task automatically."
    )]
    pub async fn todo_manage(
        &self,
        Parameters(params): Parameters<TodoManageParams>,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, McpError> {
        let needs_task_id = matches!(params.action.as_str(), "create" | "clear")
            || (params.action == "list" && params.project_id.is_none());
        let resolved_task_id = match params.task_id.clone() {
            Some(tid) if !tid.trim().is_empty() => Some(tid),
            _ if needs_task_id => Some(
                self.resolve_or_create_default_task(params.project_id.as_deref(), &context)
                    .await?,
            ),
            _ => None,
        };

        let (method, rpc_params) = match params.action.as_str() {
            "create" if !params.tasks.is_empty() => (
                "todo.create_batch",
                serde_json::json!({
                    "task_id": resolved_task_id,
                    "tasks": params.tasks,
                }),
            ),
            "create" => (
                "todo.create",
                serde_json::json!({
                    "id": params.todo_id,
                    "task_id": resolved_task_id,
                    "parent_id": params.parent_id,
                    "kind": params.kind.unwrap_or_else(|| "step".to_string()),
                    "subject": params.subject,
                    "description": params.description,
                    "active_form": params.active_form,
                    "owner": params.owner,
                    "status": params.status,
                    "plan": params.plan,
                    "summary": params.summary,
                    "code_example": params.code_example,
                    "blocked_by": params.blocked_by,
                    "blocked_reason": params.blocked_reason,
                    "pr_url": params.pr_url,
                    "metadata": params.metadata,
                    "subtasks": params.subtasks,
                    "steps": params.steps,
                }),
            ),
            "get" => ("todo.get", serde_json::json!({ "todo_id": params.todo_id })),
            "list" => (
                "todo.list",
                serde_json::json!({
                    "task_id": resolved_task_id,
                    "project_id": params.project_id,
                    "filter": params.filter.unwrap_or_else(|| "all".to_string()),
                    "include_steps": params.include_steps.unwrap_or(true),
                }),
            ),
            "update" => (
                "todo.update",
                serde_json::json!({
                    "todo_id": params.todo_id,
                    "parent_id": params.parent_id.map(Some),
                    "kind": params.kind,
                    "subject": params.subject,
                    "description": params.description.map(Some),
                    "active_form": params.active_form.map(Some),
                    "owner": params.owner.map(Some),
                    "steered_by_user": params.steered_by_user,
                    "status": params.status,
                    "plan": params.plan.map(Some),
                    "summary": params.summary.map(Some),
                    "code_example": params.code_example.map(Some),
                    "add_blocked_by": params.add_blocked_by,
                    "remove_blocked_by": params.remove_blocked_by,
                    "blocked_reason": params.blocked_reason.map(Some),
                    "pr_url": params.pr_url.map(Some),
                    "metadata": params.metadata.map(Some),
                    "complete_children": params.complete_children,
                }),
            ),
            "delete" => (
                "todo.delete",
                serde_json::json!({ "todo_id": params.todo_id }),
            ),
            "clear" => (
                "todo.clear",
                serde_json::json!({ "task_id": resolved_task_id }),
            ),
            other => {
                return Err(McpError::invalid_params(
                    format!("unknown todo_manage action '{other}'"),
                    None,
                ));
            }
        };

        let result = self.backend.v2_rpc(method, rpc_params).await?;
        let text = serde_json::to_string_pretty(&result).unwrap_or_default();
        let mut links = Vec::new();
        if let Some(tid) = resolved_task_id
            .as_deref()
            .or_else(|| result.get("task_id").and_then(|v| v.as_str()))
        {
            links.push(
                Resource::new(
                    format!("piqado://tasks/{tid}/todos"),
                    format!("Task {tid} Todos"),
                )
                .with_mime_type("application/json"),
            );
        }
        Ok(structured_with_links(text, result, links))
    }

    #[tool(
        description = "Run bidirectional sync between local todos and a registered SyncProvider, reporting MCP Task progress notifications."
    )]
    pub async fn sync_run(
        &self,
        Parameters(params): Parameters<SyncRunParams>,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, McpError> {
        let mcp_task_id = params.mcp_task_id.clone().unwrap_or_else(|| {
            format!("sync-{}-{}", params.provider, uuid::Uuid::new_v4().simple())
        });
        let request_id_str = Some(context.id.to_string());
        self.task_tracker.start(
            mcp_task_id.clone(),
            format!(
                "Syncing project '{}' with provider '{}'",
                params.project_id, params.provider
            ),
            request_id_str,
        );

        let progress_token = context.meta.get_progress_token();
        let peer = context.peer.clone();

        let report_val = if let Some(services) = self.backend.v2_services() {
            let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<(u64, Option<u64>, String)>();
            let notify_handle = tokio::spawn(async move {
                while let Some((progress, total, message)) = rx.recv().await {
                    if let Some(ref token) = progress_token {
                        let mut param =
                            ProgressNotificationParam::new(token.clone(), progress as f64)
                                .with_message(message);
                        if let Some(t) = total {
                            param = param.with_total(t as f64);
                        }
                        let _ = peer.notify_progress(param).await;
                    }
                }
            });

            let tasks_tracker = self.task_tracker.clone();
            let task_id_for_progress = mcp_task_id.clone();
            let res = services
                .sync
                .run_sync(
                    &params.project_id,
                    &params.provider,
                    params.default_task_id.as_deref(),
                    move |completed, total, message| {
                        tasks_tracker.update_message(&task_id_for_progress, message.clone());
                        let _ = tx.send((completed, total, message));
                    },
                )
                .await;
            let _ = notify_handle.await;

            match res {
                Ok(report) => {
                    let val = serde_json::to_value(&report)
                        .map_err(|e| McpError::internal_error(e.to_string(), None))?;
                    let obj = val.as_object().cloned().unwrap_or_default();
                    self.task_tracker.complete(
                        &mcp_task_id,
                        obj,
                        format!(
                            "Synced {}: pulled={}, pushed={}, conflicts={}",
                            report.provider, report.pulled, report.pushed, report.conflicts
                        ),
                    );
                    val
                }
                Err(err) => {
                    self.task_tracker
                        .fail(&mcp_task_id, format!("Sync failed: {err}"));
                    return Err(McpError::invalid_params(err.to_string(), None));
                }
            }
        } else {
            match self
                .backend
                .v2_rpc(
                    "sync.run",
                    serde_json::json!({
                        "project_id": params.project_id,
                        "provider": params.provider,
                        "default_task_id": params.default_task_id,
                    }),
                )
                .await
            {
                Ok(val) => {
                    let obj = val.as_object().cloned().unwrap_or_default();
                    self.task_tracker.complete(
                        &mcp_task_id,
                        obj,
                        format!("Synced {}", params.provider),
                    );
                    val
                }
                Err(err) => {
                    self.task_tracker
                        .fail(&mcp_task_id, format!("Sync failed: {}", err.message));
                    return Err(err);
                }
            }
        };

        let structured = serde_json::json!({
            "mcp_task_id": mcp_task_id,
            "report": report_val,
        });
        let text = serde_json::to_string_pretty(&structured).unwrap_or_default();
        let links = vec![Resource::new(
            format!("piqado://projects/{}", params.project_id),
            format!("Project {}", params.project_id),
        )
        .with_mime_type("application/json")];
        Ok(structured_with_links(text, structured, links))
    }
}
