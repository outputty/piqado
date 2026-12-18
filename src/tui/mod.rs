pub mod app;
pub mod components;
pub mod markdown;
pub mod mermaid;

use std::io::{self, Write as _};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::Duration;

use base64::Engine as _;
use crossterm::event::{
    DisableBracketedPaste, DisableMouseCapture, EnableBracketedPaste, EnableMouseCapture, Event,
    EventStream, KeyboardEnhancementFlags, MouseEventKind, PopKeyboardEnhancementFlags,
    PushKeyboardEnhancementFlags,
};
use crossterm::execute;
use futures::StreamExt as _;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::widgets::Paragraph;
use ratatui::Frame;
use tokio::sync::mpsc;

use crate::board::AnswerBy;
use crate::daemon::{ensure_daemon, DaemonClient};
use crate::domain::{EventEnvelope, Project, Session, Task, TodoItem};
use crate::store::BoardRecord;
use crate::tui::app::{normalize_points, ActivePage, App, Focus, ResizeHandle, TuiAction};
use crate::tui::components::layout::{
    render_sidebar, render_toolbar, render_welcome_screen, render_workspace_header,
};
use crate::tui::components::modals::{
    render_answers_modal, render_discussion_window, render_project_picker, render_revert_modal,
    render_todo_detail_modal, ActiveModal,
};
use crate::tui::components::pages::{
    render_action_log, render_question_page, render_section_page, render_summary_page,
    render_todos_page,
};
use crate::tui::components::ui::dim_backdrop;

struct V2SnapshotPayload {
    projects: Vec<Project>,
    sessions: Vec<Session>,
    project: Option<Project>,
    session: Option<Session>,
    task: Option<Task>,
    todos: Vec<TodoItem>,
    last_seq: u64,
}

struct V2TaskSnapshotPayload {
    task: Task,
    todos: Vec<TodoItem>,
    last_seq: u64,
}

enum AppEvent {
    BoardsUpdated(Vec<BoardRecord>),
    WorkspaceFocused {
        boards: Vec<BoardRecord>,
        workspace_key: String,
        code: Option<String>,
    },
    V2Snapshot(Box<V2SnapshotPayload>),
    V2TaskSnapshot(Box<V2TaskSnapshotPayload>),
    V2Delta(Box<EventEnvelope>),
    ActionError(String),
}

/// Renders the entire TUI frame onto `frame` (used both by the live terminal loop and `TestBackend`).
pub fn render(frame: &mut Frame, app: &mut App) {
    let full = frame.area();
    let root = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(1),
            Constraint::Min(5),
            Constraint::Length(1),
        ])
        .split(full);
    let header_area = root[0];
    let area = root[1];
    let toolbar_area = root[2];

    render_workspace_header(frame, header_area, app);

    app.layout.body_area = area;
    app.layout.question_page_area = Rect::default();
    app.layout.question_area = None;
    app.layout.answers_area = None;
    app.layout.action_log_area = None;
    app.layout.discussion_window_area = None;
    app.layout.answers_modal_area = None;
    app.layout.project_picker_area = None;
    app.layout.revert_modal_area = None;
    app.layout.revert_confirm_button = None;
    app.layout.revert_cancel_button = None;
    app.layout.answers_modal_option_rows.clear();
    app.layout.answers_modal_composer_area = None;
    app.layout.project_picker_rows.clear();
    app.layout.welcome_area = None;
    app.layout.welcome_rows.clear();
    app.layout.composer_area = None;
    app.layout.answer_composer_area = None;
    app.layout.resize_handles.clear();
    app.layout.url_links.clear();

    if app.is_welcome_screen() {
        app.layout.sidebar_area = Rect::default();
        app.layout.sidebar_items.clear();
        app.layout.main_area = area;
        render_welcome_screen(frame, area, app);
        if app.modal.is_project_picker() {
            dim_backdrop(frame);
            render_project_picker(frame, full, app);
        }
        render_toolbar(frame, toolbar_area, app);
        capture_and_highlight(frame, app);
        return;
    }

    let current_record = app.current_board().cloned();
    let current_board = current_record.as_ref().map(|r| r.to_board());

    if app.zoomed && app.focus == Focus::Sidebar {
        app.layout.main_area = Rect::default();
        render_sidebar(frame, area, app, current_board.as_ref());
        render_toolbar(frame, toolbar_area, app);
        capture_and_highlight(frame, app);
        return;
    }

    let collapsed = app.zoomed || app.is_sidebar_collapsed(area.width);
    let workspace_area = if collapsed {
        app.layout.sidebar_area = Rect::default();
        app.layout.sidebar_items.clear();
        area
    } else {
        let max_sw = area.width.saturating_sub(30).max(16);
        let sw = app.sidebar_width.clamp(16, max_sw);
        let chunks = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([Constraint::Length(sw), Constraint::Min(20)])
            .split(area);
        render_sidebar(frame, chunks[0], app, current_board.as_ref());
        app.layout.resize_handles.push((
            Rect::new(
                chunks[0].x + chunks[0].width.saturating_sub(1),
                area.y,
                2,
                area.height,
            ),
            ResizeHandle::Sidebar,
        ));
        chunks[1]
    };

    app.layout.main_area = workspace_area;

    let (Some(record), Some(board)) = (current_record, current_board) else {
        if app.active_page == ActivePage::Todos {
            render_todos_page(frame, workspace_area, app);
        } else {
            frame.render_widget(
                Paragraph::new("No active boards yet. Ask a question via MCP to start."),
                workspace_area,
            );
        }
        render_toolbar(frame, toolbar_area, app);
        capture_and_highlight(frame, app);
        return;
    };

    if app.zoomed && app.focus == Focus::ActionLog {
        render_action_log(frame, workspace_area, app, &record);
    } else if app.zoomed {
        match app.active_page.clone() {
            ActivePage::Summary => render_summary_page(frame, workspace_area, app, &board),
            ActivePage::Todos => render_todos_page(frame, workspace_area, app),
            ActivePage::Section(sec) => {
                render_section_page(frame, workspace_area, app, &board, &sec)
            }
            ActivePage::Question(code) => {
                render_question_page(frame, workspace_area, app, &board, &code)
            }
        }
    } else {
        let (page_area, log_area) = if workspace_area.width >= 85 {
            let main_pct = app.main_col_pct.clamp(25, 85);
            let cols = Layout::default()
                .direction(Direction::Horizontal)
                .constraints([
                    Constraint::Percentage(main_pct),
                    Constraint::Percentage(100 - main_pct),
                ])
                .split(workspace_area);
            app.layout.resize_handles.push((
                Rect::new(
                    cols[0].x + cols[0].width.saturating_sub(1),
                    workspace_area.y,
                    2,
                    workspace_area.height,
                ),
                ResizeHandle::MainVsLogHorizontal,
            ));
            (cols[0], cols[1])
        } else {
            let max_lh = workspace_area.height.saturating_sub(8).max(4);
            let default_lh = ((record.checkpoints.len() as u16) + 4).clamp(6, 10);
            let log_h = app.action_log_height.unwrap_or(default_lh).clamp(4, max_lh);
            let rows = Layout::default()
                .direction(Direction::Vertical)
                .constraints([Constraint::Min(8), Constraint::Length(log_h)])
                .split(workspace_area);
            app.layout.resize_handles.push((
                Rect::new(
                    workspace_area.x,
                    rows[0].y + rows[0].height.saturating_sub(1),
                    workspace_area.width,
                    2,
                ),
                ResizeHandle::MainVsLogVertical,
            ));
            (rows[0], rows[1])
        };

        match app.active_page.clone() {
            ActivePage::Summary => render_summary_page(frame, page_area, app, &board),
            ActivePage::Todos => render_todos_page(frame, page_area, app),
            ActivePage::Section(sec) => render_section_page(frame, page_area, app, &board, &sec),
            ActivePage::Question(code) => {
                render_question_page(frame, page_area, app, &board, &code)
            }
        }
        render_action_log(frame, log_area, app, &record);
    }

    if let Some(handle) = app.active_resize {
        highlight_resize_handle(frame, app, handle);
    }

    match app.modal.clone() {
        ActiveModal::Revert(st) => {
            dim_backdrop(frame);
            render_revert_modal(frame, full, app, &record, st.seq);
        }
        ActiveModal::ProjectPicker(_) => {
            dim_backdrop(frame);
            render_project_picker(frame, full, app);
        }
        ActiveModal::Discussion(_) => {
            dim_backdrop(frame);
            render_discussion_window(frame, full, app, &board);
        }
        ActiveModal::Answers(_) => {
            if let ActivePage::Question(code) = app.active_page.clone() {
                dim_backdrop(frame);
                render_answers_modal(frame, full, app, &board, &code);
            }
        }
        ActiveModal::TodoDetail(_) => {
            render_todo_detail_modal(frame, full, app);
        }
        ActiveModal::None => {}
    }

    render_toolbar(frame, toolbar_area, app);
    capture_and_highlight(frame, app);
}

/// Highlights the border strip currently being dragged to resize panels.
fn highlight_resize_handle(frame: &mut Frame, app: &App, active: ResizeHandle) {
    let Some(&(rect, _)) = app
        .layout
        .resize_handles
        .iter()
        .find(|&&(_, h)| h == active)
    else {
        return;
    };
    let buf = frame.buffer_mut();
    let max_x = buf.area.x + buf.area.width;
    let max_y = buf.area.y + buf.area.height;
    for y in rect.y..(rect.y + rect.height).min(max_y) {
        for x in rect.x..(rect.x + rect.width).min(max_x) {
            buf[(x, y)].set_style(
                Style::default()
                    .fg(Color::Yellow)
                    .add_modifier(Modifier::BOLD),
            );
        }
    }
}

fn capture_and_highlight(frame: &mut Frame, app: &mut App) {
    let buf = frame.buffer_mut();
    let w = buf.area.width;
    let h = buf.area.height;
    app.last_screen.resize_with(h as usize, Vec::new);
    for y in 0..h {
        let row = &mut app.last_screen[y as usize];
        row.clear();
        if row.capacity() < w as usize {
            row.reserve(w as usize - row.capacity());
        }
        for x in 0..w {
            let ch = buf[(x, y)].symbol().chars().next().unwrap_or(' ');
            row.push(ch);
        }
    }

    if let Some(sel) = app.selection {
        let ((sx, sy), (ex, ey)) = normalize_points(sel.start, sel.end);
        let b = sel.bounds;
        let min_y = sy.max(b.y).min(h.saturating_sub(1));
        let max_y = ey
            .min(b.y + b.height.saturating_sub(1))
            .min(h.saturating_sub(1));
        for y in min_y..=max_y {
            let c_start = if y == min_y { sx.max(b.x) } else { b.x };
            let c_end = if y == max_y {
                ex.min(b.x + b.width.saturating_sub(1))
            } else {
                b.x + b.width.saturating_sub(1)
            };
            for x in c_start..=c_end.min(w.saturating_sub(1)) {
                buf[(x, y)].set_style(Style::default().add_modifier(Modifier::REVERSED));
            }
        }
    }
}

pub async fn execute_action(
    client: &DaemonClient,
    action: TuiAction,
) -> Result<bool, crate::daemon::DaemonError> {
    match action {
        TuiAction::Quit => return Ok(true),
        TuiAction::Answer {
            workspace_dir,
            code,
            answer,
            notes,
        } => {
            client
                .rpc(
                    "board.finalize",
                    serde_json::json!({
                        "workspace_dir": workspace_dir,
                        "code": code,
                        "answer": answer,
                        "notes": notes,
                        "by": AnswerBy::User,
                    }),
                )
                .await?;
        }
        TuiAction::Withdraw {
            workspace_dir,
            code,
        } => {
            client
                .rpc(
                    "board.withdraw",
                    serde_json::json!({
                        "workspace_dir": workspace_dir,
                        "code": code,
                    }),
                )
                .await?;
        }
        TuiAction::Steer {
            workspace_dir,
            text,
            images,
        } => {
            client
                .rpc(
                    "board.steer",
                    serde_json::json!({
                        "workspace_dir": workspace_dir,
                        "text": text,
                        "images": images,
                    }),
                )
                .await?;
        }
        TuiAction::AskAgent {
            workspace_dir,
            code,
            text,
            images,
        } => {
            client
                .rpc(
                    "board.add_message",
                    serde_json::json!({
                        "workspace_dir": workspace_dir,
                        "code": code,
                        "from": "user",
                        "text": text,
                        "images": images,
                    }),
                )
                .await?;
        }
        TuiAction::AskSection {
            workspace_dir,
            section,
            text,
            images,
        } => {
            client
                .rpc(
                    "board.add_section_message",
                    serde_json::json!({
                        "workspace_dir": workspace_dir,
                        "section": section,
                        "from": "user",
                        "text": text,
                        "images": images,
                    }),
                )
                .await?;
        }
        TuiAction::PickChoice {
            workspace_dir,
            code,
            index,
            picks,
        } => {
            client
                .rpc(
                    "board.pick_choice",
                    serde_json::json!({
                        "workspace_dir": workspace_dir,
                        "code": code,
                        "index": index,
                        "picks": picks,
                    }),
                )
                .await?;
        }
        TuiAction::PickDiscussionChoice {
            workspace_dir,
            index,
            choice,
        } => {
            client
                .rpc(
                    "board.pick_discussion_choice",
                    serde_json::json!({
                        "workspace_dir": workspace_dir,
                        "index": index,
                        "choice": choice,
                    }),
                )
                .await?;
        }
        TuiAction::ArchiveBoard { workspace_dir } => {
            client
                .rpc(
                    "board.archive",
                    serde_json::json!({ "workspace_dir": workspace_dir }),
                )
                .await?;
        }
        TuiAction::ToggleHideAnswered {
            workspace_dir,
            hide,
        } => {
            client
                .rpc(
                    "board.toggle_hide_answered",
                    serde_json::json!({
                        "workspace_dir": workspace_dir,
                        "hide_answered": hide,
                    }),
                )
                .await?;
        }
        TuiAction::RevertCheckpoint { workspace_dir, seq } => {
            client
                .rpc(
                    "board.revert_checkpoint",
                    serde_json::json!({
                        "workspace_dir": workspace_dir,
                        "seq": seq,
                    }),
                )
                .await?;
        }
        TuiAction::SendPlan { workspace_dir } => {
            client
                .rpc(
                    "board.send_plan",
                    serde_json::json!({
                        "workspace_dir": workspace_dir,
                    }),
                )
                .await?;
        }
        TuiAction::UpdateTodo {
            todo_id,
            status,
            plan,
            steered_by_user,
        } => {
            let mut params = serde_json::json!({ "todo_id": todo_id });
            if let Some(map) = params.as_object_mut() {
                if let Some(st) = status {
                    map.insert("status".to_string(), serde_json::json!(st.as_str()));
                }
                if let Some(p) = plan {
                    map.insert("plan".to_string(), serde_json::json!(Some(p)));
                }
                if let Some(steered) = steered_by_user {
                    map.insert("steered_by_user".to_string(), serde_json::json!(steered));
                }
            }
            let _ = v2_rpc_call(client, "todo.update", params)
                .await
                .map_err(std::io::Error::other)?;
        }
        TuiAction::SwitchV2Session { .. } => {}
        TuiAction::CopyText(text) => {
            copy_to_clipboard(&text);
        }
        TuiAction::OpenUrl(url) => {
            open_url(&url);
        }
    }
    Ok(false)
}

/// Opens an `http://` or `https://` URL in the user's default browser without blocking the TUI.
fn open_url(url: &str) {
    if !url.starts_with("http://") && !url.starts_with("https://") {
        return;
    }
    #[cfg(target_os = "macos")]
    let candidates: &[(&str, &[&str])] = &[("open", &[url])];
    #[cfg(target_os = "windows")]
    let candidates: &[(&str, &[&str])] = &[("cmd", &["/C", "start", "", url])];
    #[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
    let candidates: &[(&str, &[&str])] = &[("xdg-open", &[url]), ("gio", &["open", url])];

    for (cmd, args) in candidates {
        if Command::new(cmd)
            .args(*args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .is_ok()
        {
            break;
        }
    }
}

/// Copies `text` to the terminal clipboard via OSC 52 and opportunistically mirrors to a system
/// clipboard helper (`wl-copy`, `xclip`, or `pbcopy`) when available.
fn copy_to_clipboard(text: &str) {
    let encoded = base64::engine::general_purpose::STANDARD.encode(text.as_bytes());
    let mut stdout = io::stdout();
    let _ = write!(stdout, "\x1b]52;c;{encoded}\x07");
    let _ = stdout.flush();

    for (cmd, args) in [
        ("wl-copy", &[][..]),
        ("xclip", &["-selection", "clipboard"][..]),
        ("pbcopy", &[][..]),
    ] {
        if let Ok(mut child) = Command::new(cmd)
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
        {
            if let Some(mut stdin) = child.stdin.take() {
                let _ = stdin.write_all(text.as_bytes());
            }
            let _ = child.wait();
            break;
        }
    }
}

async fn fetch_boards(client: &DaemonClient) -> Result<Vec<BoardRecord>, String> {
    let val = client
        .rpc("board.list", serde_json::json!({}))
        .await
        .map_err(|e| e.to_string())?;
    serde_json::from_value(val).map_err(|e| e.to_string())
}

async fn v2_rpc_call(
    client: &DaemonClient,
    method: &str,
    params: serde_json::Value,
) -> Result<serde_json::Value, String> {
    let resp = client
        .http_client()
        .post(format!("{}/v2/rpc", client.base_url()))
        .bearer_auth(&client.token)
        .json(&serde_json::json!({ "method": method, "params": params }))
        .send()
        .await
        .map_err(|e| e.to_string())?;
    let body: serde_json::Value = resp.json().await.map_err(|e| e.to_string())?;
    if body.get("ok").and_then(|v| v.as_bool()) == Some(true) {
        Ok(body.get("data").cloned().unwrap_or(serde_json::Value::Null))
    } else {
        Err(body
            .get("message")
            .and_then(|v| v.as_str())
            .unwrap_or("v2 rpc failed")
            .to_string())
    }
}

async fn fetch_v2_task_snapshot(
    client: &DaemonClient,
    task_id: &str,
) -> Result<(Task, Vec<TodoItem>, u64), String> {
    let data = v2_rpc_call(
        client,
        "task.snapshot",
        serde_json::json!({ "task_id": task_id }),
    )
    .await?;
    let last_seq = data.get("last_seq").and_then(|v| v.as_u64()).unwrap_or(0);
    let task: Task = serde_json::from_value(data["task"].clone()).map_err(|e| e.to_string())?;
    let todos: Vec<TodoItem> = data
        .get("todos")
        .cloned()
        .and_then(|v| serde_json::from_value(v).ok())
        .unwrap_or_default();
    Ok((task, todos, last_seq))
}

async fn fetch_v2_session_snapshot(
    client: &DaemonClient,
    preferred_project_id: Option<&str>,
    preferred_session_id: Option<&str>,
) -> Option<AppEvent> {
    let list = v2_rpc_call(client, "project.list", serde_json::json!({}))
        .await
        .ok()?;
    let last_seq = list.get("last_seq").and_then(|v| v.as_u64()).unwrap_or(0);
    let projects: Vec<Project> = serde_json::from_value(list.get("projects")?.clone()).ok()?;
    if projects.is_empty() {
        return None;
    }

    let mut all_sessions: Vec<Session> = Vec::new();
    for proj in &projects {
        if let Ok(sessions_val) = v2_rpc_call(
            client,
            "session.list",
            serde_json::json!({ "project_id": proj.id }),
        )
        .await
        {
            if let Ok(mut list) = serde_json::from_value::<Vec<Session>>(sessions_val) {
                all_sessions.append(&mut list);
            }
        }
    }
    // Sort LIVE (Connected) sessions first, then newest updated_at first.
    all_sessions.sort_by(|a, b| {
        let a_live = a.status == crate::domain::SessionStatus::Live;
        let b_live = b.status == crate::domain::SessionStatus::Live;
        b_live
            .cmp(&a_live)
            .then_with(|| b.updated_at.cmp(&a.updated_at))
    });

    let session = preferred_session_id
        .and_then(|sid| all_sessions.iter().find(|s| s.id == sid).cloned())
        .or_else(|| all_sessions.first().cloned());

    let project = session
        .as_ref()
        .and_then(|s| projects.iter().find(|p| p.id == s.project_id).cloned())
        .or_else(|| {
            preferred_project_id.and_then(|pid| projects.iter().find(|p| p.id == pid).cloned())
        })
        .or_else(|| projects.first().cloned());

    let mut target_task_id = session.as_ref().and_then(|s| s.active_task_id.clone());
    if target_task_id.is_none() {
        if let Some(ref proj) = project {
            if let Ok(tasks_val) = v2_rpc_call(
                client,
                "task.list",
                serde_json::json!({ "project_id": proj.id }),
            )
            .await
            {
                if let Ok(tasks) = serde_json::from_value::<Vec<Task>>(tasks_val) {
                    target_task_id = tasks.first().map(|t| t.id.clone());
                }
            }
        }
    }

    let (task, todos, seq) = if let Some(tid) = target_task_id.as_deref() {
        match fetch_v2_task_snapshot(client, tid).await {
            Ok((t, td, s)) => (Some(t), td, last_seq.max(s)),
            Err(_) => (None, Vec::new(), last_seq),
        }
    } else {
        (None, Vec::new(), last_seq)
    };

    Some(AppEvent::V2Snapshot(Box::new(V2SnapshotPayload {
        projects,
        sessions: all_sessions,
        project,
        session,
        task,
        todos,
        last_seq: seq,
    })))
}

async fn bootstrap_v2_snapshot(client: &DaemonClient) -> Option<AppEvent> {
    fetch_v2_session_snapshot(client, None, None).await
}

fn spawn_v2_sse_listener(client: DaemonClient, tx: mpsc::Sender<AppEvent>) {
    tokio::spawn(async move {
        let mut last_event_id: Option<u64> = None;
        if let Some(snap) = bootstrap_v2_snapshot(&client).await {
            if let AppEvent::V2Snapshot(ref p) = snap {
                last_event_id = Some(p.last_seq);
            }
            if tx.send(snap).await.is_err() {
                return;
            }
        }

        let mut backoff = Duration::from_millis(250);
        loop {
            let mut req = client
                .http_client()
                .get(format!("{}/v2/events", client.base_url()))
                .bearer_auth(&client.token);
            if let Some(id) = last_event_id {
                req = req.header("Last-Event-ID", id.to_string());
            }
            if let Ok(resp) = req.send().await {
                backoff = Duration::from_millis(250);
                let mut stream = resp.bytes_stream();
                let mut sse_buf = String::new();
                while let Some(Ok(chunk)) = stream.next().await {
                    sse_buf.push_str(&String::from_utf8_lossy(&chunk));
                    while let Some(sep) = sse_buf.find("\n\n") {
                        let frame_str = sse_buf[..sep].to_string();
                        sse_buf.drain(..sep + 2);
                        let mut event_name = String::new();
                        let mut data_lines = Vec::new();
                        for line in frame_str.lines() {
                            if let Some(ev) = line.strip_prefix("event:") {
                                event_name = ev.trim().to_string();
                            } else if let Some(d) = line.strip_prefix("data:") {
                                data_lines.push(d.trim());
                            }
                        }
                        if event_name == "resync_required" {
                            if let Some(snap) = bootstrap_v2_snapshot(&client).await {
                                if let AppEvent::V2Snapshot(ref p) = snap {
                                    last_event_id = Some(p.last_seq);
                                }
                                if tx.send(snap).await.is_err() {
                                    return;
                                }
                            }
                            continue;
                        }
                        if data_lines.is_empty() {
                            continue;
                        }
                        let payload = data_lines.join("\n");
                        if let Ok(envelope) = serde_json::from_str::<EventEnvelope>(&payload) {
                            last_event_id = Some(envelope.seq);
                            if tx
                                .send(AppEvent::V2Delta(Box::new(envelope)))
                                .await
                                .is_err()
                            {
                                return;
                            }
                        }
                    }
                }
            }
            if tx.is_closed() {
                return;
            }
            tokio::time::sleep(backoff).await;
            backoff = (backoff * 2).min(Duration::from_secs(2));
        }
    });
}

pub async fn run_tui(
    data_dir: Option<PathBuf>,
    port: Option<u16>,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let client = ensure_daemon(data_dir, port, None).await?;
    let boards = fetch_boards(&client).await.unwrap_or_default();
    let mut app = App::new(boards);

    let (tx, mut rx) = mpsc::channel::<AppEvent>(64);

    // Background v2 reactive delta SSE listener (snapshot bootstrap + Last-Event-ID replay).
    spawn_v2_sse_listener(client.clone(), tx.clone());

    // Background SSE listener with reconnect backoff so disconnects self-heal.
    let sse_client = client.clone();
    let sse_tx = tx.clone();
    tokio::spawn(async move {
        let mut backoff = Duration::from_millis(250);
        loop {
            if let Ok(resp) = sse_client
                .http_client()
                .get(format!("{}/events", sse_client.base_url()))
                .bearer_auth(&sse_client.token)
                .send()
                .await
            {
                backoff = Duration::from_millis(250);
                let mut stream = resp.bytes_stream();
                let mut sse_buf = String::new();
                while let Some(Ok(chunk)) = stream.next().await {
                    sse_buf.push_str(&String::from_utf8_lossy(&chunk));
                    let mut focus_target: Option<(String, Option<String>)> = None;
                    let mut saw_event = false;
                    while let Some(sep) = sse_buf.find("\n\n") {
                        let frame_str = sse_buf[..sep].to_string();
                        sse_buf.drain(..sep + 2);
                        let mut event_name = String::new();
                        let mut data_lines = Vec::new();
                        for line in frame_str.lines() {
                            if let Some(ev) = line.strip_prefix("event:") {
                                event_name = ev.trim().to_string();
                            } else if let Some(d) = line.strip_prefix("data:") {
                                data_lines.push(d.trim());
                            }
                        }
                        if data_lines.is_empty() && event_name.is_empty() {
                            continue;
                        }
                        saw_event = true;
                        let payload = data_lines.join("\n");
                        if let Ok(val) = serde_json::from_str::<serde_json::Value>(&payload) {
                            let kind = val
                                .get("kind")
                                .and_then(|v| v.as_str())
                                .unwrap_or(event_name.as_str());
                            if kind == "workspace_focused" {
                                let ws_key = val
                                    .get("workspace_key")
                                    .and_then(|v| v.as_str())
                                    .or_else(|| {
                                        val.get("data")
                                            .and_then(|d| d.get("workspace_key"))
                                            .and_then(|v| v.as_str())
                                    });
                                let code = val
                                    .get("data")
                                    .and_then(|d| d.get("code"))
                                    .and_then(|v| v.as_str())
                                    .map(ToString::to_string);
                                if let Some(key) = ws_key {
                                    focus_target = Some((key.to_string(), code));
                                }
                            }
                        }
                    }
                    if saw_event {
                        if let Ok(boards) = fetch_boards(&sse_client).await {
                            let evt = if let Some((workspace_key, code)) = focus_target {
                                AppEvent::WorkspaceFocused {
                                    boards,
                                    workspace_key,
                                    code,
                                }
                            } else {
                                AppEvent::BoardsUpdated(boards)
                            };
                            if sse_tx.send(evt).await.is_err() {
                                return;
                            }
                        }
                    }
                }
            }
            if sse_tx.is_closed() {
                return;
            }
            tokio::time::sleep(backoff).await;
            backoff = (backoff * 2).min(Duration::from_secs(2));
        }
    });

    // Panic-safe terminal setup via ratatui::init() / ratatui::restore().
    let mut terminal = ratatui::init();
    execute!(io::stdout(), EnableMouseCapture, EnableBracketedPaste)?;
    let _ = execute!(
        io::stdout(),
        PushKeyboardEnhancementFlags(KeyboardEnhancementFlags::DISAMBIGUATE_ESCAPE_CODES)
    );

    let mut events = EventStream::new();
    let mut anim_interval = tokio::time::interval(Duration::from_millis(350));
    anim_interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut dirty = true;
    let res: Result<(), Box<dyn std::error::Error + Send + Sync>> = loop {
        if dirty {
            terminal.draw(|f| render(f, &mut app))?;
            dirty = false;
        }

        tokio::select! {
            _ = anim_interval.tick(), if app.is_discussion_replying() => {
                app.anim_tick = app.anim_tick.wrapping_add(1);
                dirty = true;
            }
            Some(Ok(evt)) = events.next() => {
                // Skip no-op mouse hover events so cursor movement doesn't trigger full redraws.
                if let Event::Mouse(m) = &evt {
                    if matches!(m.kind, MouseEventKind::Moved)
                        && app.drag_anchor.is_none()
                        && app.active_resize.is_none()
                    {
                        continue;
                    }
                }
                let action = match evt {
                    Event::Key(k) => {
                        dirty = true;
                        app.handle_key(k)
                    }
                    Event::Mouse(m) => {
                        dirty = true;
                        app.handle_mouse(m)
                    }
                    Event::Paste(text) => {
                        app.handle_paste(text);
                        dirty = true;
                        None
                    }
                    Event::Resize(_, _) => {
                        dirty = true;
                        None
                    }
                    _ => None,
                };
                if let Some(act) = action {
                    match act {
                        TuiAction::Quit => break Ok(()),
                        TuiAction::CopyText(text) => copy_to_clipboard(&text),
                        TuiAction::OpenUrl(url) => open_url(&url),
                        TuiAction::SwitchV2Session {
                            project_id,
                            session_id,
                        } => {
                            let act_client = client.clone();
                            let act_tx = tx.clone();
                            tokio::spawn(async move {
                                if let Some(snap) = fetch_v2_session_snapshot(
                                    &act_client,
                                    Some(&project_id),
                                    Some(&session_id),
                                )
                                .await
                                {
                                    let _ = act_tx.send(snap).await;
                                }
                            });
                        }
                        remote_act => {
                            let act_client = client.clone();
                            let act_tx = tx.clone();
                            tokio::spawn(async move {
                                match execute_action(&act_client, remote_act).await {
                                    Ok(_) => {
                                        if let Ok(boards) = fetch_boards(&act_client).await {
                                            let _ = act_tx.send(AppEvent::BoardsUpdated(boards)).await;
                                        }
                                    }
                                    Err(e) => {
                                        let _ = act_tx.send(AppEvent::ActionError(e.to_string())).await;
                                    }
                                }
                            });
                        }
                    }
                }
            }
            Some(app_evt) = rx.recv() => {
                match app_evt {
                    AppEvent::BoardsUpdated(boards) => app.apply_boards(boards),
                    AppEvent::WorkspaceFocused {
                        boards,
                        workspace_key,
                        code,
                    } => app.focus_workspace(boards, &workspace_key, code.as_deref()),
                    AppEvent::V2Snapshot(p) => {
                        app.set_v2_catalog(p.projects, p.sessions);
                        app.apply_v2_snapshot(p.project, p.session, p.task, p.todos, p.last_seq);
                    }
                    AppEvent::V2TaskSnapshot(p) => {
                        app.apply_v2_task_snapshot(p.task, p.todos, p.last_seq)
                    }
                    AppEvent::V2Delta(envelope) => {
                        if let Some(new_task_id) = app.apply_v2_delta(&envelope) {
                            let c = client.clone();
                            let tx_clone = tx.clone();
                            tokio::spawn(async move {
                                if let Ok((task, todos, last_seq)) =
                                    fetch_v2_task_snapshot(&c, &new_task_id).await
                                {
                                    let _ = tx_clone
                                        .send(AppEvent::V2TaskSnapshot(Box::new(
                                            V2TaskSnapshotPayload {
                                                task,
                                                todos,
                                                last_seq,
                                            },
                                        )))
                                        .await;
                                }
                            });
                        }
                    }
                    AppEvent::ActionError(msg) => app.status_message = Some(msg),
                }
                dirty = true;
            }
        }
    };

    let _ = execute!(
        io::stdout(),
        PopKeyboardEnhancementFlags,
        DisableMouseCapture,
        DisableBracketedPaste
    );
    ratatui::restore();
    res
}
