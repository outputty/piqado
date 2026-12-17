use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Clear, Padding, Paragraph};
use ratatui::Frame;

use crate::domain::{TodoItem, TodoStatus};
use crate::tui::app::App;
use crate::tui::components::modals::ActiveModal;
use crate::tui::components::ui::{centered_rect, render_scrollable, ScrollState};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TodoDetailModalState {
    pub todo_id: String,
    pub history: Vec<String>,
    pub selected_child: usize,
    pub editing_plan: bool,
    pub scroll: ScrollState,
}

impl TodoDetailModalState {
    pub fn new(todo_id: String, editing_plan: bool) -> Self {
        Self {
            todo_id,
            history: Vec::new(),
            selected_child: 0,
            editing_plan,
            scroll: ScrollState::default(),
        }
    }
}

/// Returns the direct children of `todo_id`, split into `(subtasks, steps)` where `steps` are
/// runtime steps (`step`, `review`, `fix`) and `subtasks` are planned structural children.
pub fn split_todo_children<'a>(
    todos: &'a [TodoItem],
    parent_id: &str,
) -> (Vec<&'a TodoItem>, Vec<&'a TodoItem>) {
    let mut subtasks = Vec::new();
    let mut steps = Vec::new();
    for item in todos {
        if item.parent_id.as_deref() == Some(parent_id) {
            if item.kind.is_runtime_step() {
                steps.push(item);
            } else {
                subtasks.push(item);
            }
        }
    }
    (subtasks, steps)
}

/// Returns ordered direct child IDs (`subtasks` first, then `steps`) matching modal rendering.
pub fn ordered_child_ids(todos: &[TodoItem], parent_id: &str) -> Vec<String> {
    let (subtasks, steps) = split_todo_children(todos, parent_id);
    subtasks
        .into_iter()
        .chain(steps)
        .map(|t| t.id.clone())
        .collect()
}

/// Renders the Todo Detail & Plan-Steer modal showing description, plan (editable with `e`),
/// summary, syntax-highlighted `code_example` diff, Subtasks, Steps, dependencies, and PR URL.
pub fn render_todo_detail_modal(frame: &mut Frame, full: Rect, app: &mut App) {
    let (todo_id, history_len, selected_child, editing_plan, mut scroll) = match &app.modal {
        ActiveModal::TodoDetail(st) => (
            st.todo_id.clone(),
            st.history.len(),
            st.selected_child,
            st.editing_plan,
            st.scroll,
        ),
        _ => return,
    };

    let Some(item) = app.v2.todos.iter().find(|t| t.id == todo_id).cloned() else {
        return;
    };

    let win = centered_rect(82, 82, full);
    frame.render_widget(Clear, win);

    let (status_label, status_color) = match item.status {
        TodoStatus::Completed => ("completed", Color::Green),
        TodoStatus::InProgress => ("in_progress", Color::Yellow),
        TodoStatus::Pending => ("pending", Color::Cyan),
        TodoStatus::Blocked => ("blocked", Color::Red),
        TodoStatus::Cancelled => ("cancelled", Color::DarkGray),
    };

    let back_badge = if history_len > 0 { "← " } else { "" };
    let title = if editing_plan {
        format!(" Edit Plan & Steer — #{} {} ", item.id, item.subject)
    } else {
        format!(
            " {back_badge}Todo #{} [{}] — {} ",
            item.id,
            item.kind.as_str(),
            item.subject
        )
    };

    let block = Block::default()
        .title(title)
        .borders(Borders::ALL)
        .padding(Padding::new(2, 2, 1, 1))
        .border_style(Style::default().fg(if editing_plan {
            Color::Yellow
        } else {
            Color::Cyan
        }));
    let inner = block.inner(win);
    frame.render_widget(block, win);

    let chunks = if editing_plan {
        Layout::default()
            .direction(Direction::Vertical)
            .constraints([
                Constraint::Min(6),
                Constraint::Length(7),
                Constraint::Length(1),
            ])
            .split(inner)
    } else {
        Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Min(4), Constraint::Length(1)])
            .split(inner)
    };

    let mut lines: Vec<Line<'static>> = Vec::new();
    let mut header_spans = vec![
        Span::styled(
            format!("[{status_label}]"),
            Style::default()
                .fg(status_color)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            format!("  kind: {}", item.kind.as_str()),
            Style::default().fg(Color::Magenta),
        ),
    ];
    if let Some(ref owner) = item.owner {
        header_spans.push(Span::styled(
            format!("  owner: {owner}"),
            Style::default().fg(Color::Gray),
        ));
    }
    if item.steered_by_user {
        header_spans.push(Span::styled(
            "  [steered by user]",
            Style::default()
                .fg(Color::Yellow)
                .add_modifier(Modifier::BOLD),
        ));
    }
    lines.push(Line::from(header_spans));

    if let Some(ref af) = item.active_form {
        if !af.trim().is_empty() {
            lines.push(Line::from(vec![
                Span::styled("Active: ", Style::default().fg(Color::DarkGray)),
                Span::styled(af.clone(), Style::default().fg(Color::Cyan)),
            ]));
        }
    }
    if let Some(ref desc) = item.description {
        if !desc.trim().is_empty() {
            lines.push(Line::from(""));
            lines.push(Line::from(Span::styled(
                "Description",
                Style::default()
                    .fg(Color::White)
                    .add_modifier(Modifier::BOLD),
            )));
            for line in desc.lines() {
                lines.push(Line::from(Span::styled(
                    format!("  {line}"),
                    Style::default().fg(Color::Gray),
                )));
            }
        }
    }

    lines.push(Line::from(""));
    lines.push(Line::from(Span::styled(
        "Plan",
        Style::default()
            .fg(Color::White)
            .add_modifier(Modifier::BOLD),
    )));
    if let Some(ref plan) = item.plan {
        if !plan.trim().is_empty() {
            for line in plan.lines() {
                lines.push(Line::from(Span::styled(
                    format!("  {line}"),
                    Style::default().fg(Color::White),
                )));
            }
        } else {
            lines.push(Line::from(Span::styled(
                "  (no plan yet — press e to write one & steer)",
                Style::default().fg(Color::DarkGray),
            )));
        }
    } else {
        lines.push(Line::from(Span::styled(
            "  (no plan yet — press e to write one & steer)",
            Style::default().fg(Color::DarkGray),
        )));
    }

    if let Some(ref summary) = item.summary {
        if !summary.trim().is_empty() {
            lines.push(Line::from(""));
            lines.push(Line::from(Span::styled(
                "Summary",
                Style::default()
                    .fg(Color::Green)
                    .add_modifier(Modifier::BOLD),
            )));
            for line in summary.lines() {
                lines.push(Line::from(Span::styled(
                    format!("  {line}"),
                    Style::default().fg(Color::Gray),
                )));
            }
        }
    }

    if let Some(ref code) = item.code_example {
        if !code.trim().is_empty() {
            lines.push(Line::from(""));
            lines.push(Line::from(Span::styled(
                "Code Example",
                Style::default()
                    .fg(Color::Cyan)
                    .add_modifier(Modifier::BOLD),
            )));
            for line in code.lines() {
                let style = if line.starts_with('+') {
                    Style::default().fg(Color::Green)
                } else if line.starts_with('-') {
                    Style::default().fg(Color::Red)
                } else if line.starts_with("//") {
                    Style::default().fg(Color::Cyan)
                } else {
                    Style::default().fg(Color::Gray)
                };
                lines.push(Line::from(Span::styled(format!("  {line}"), style)));
            }
        }
    }

    // Distinct Subtasks & Steps sections with interactive drill-down
    let (subtasks, steps) = split_todo_children(&app.v2.todos, &todo_id);
    let total_children = subtasks.len() + steps.len();
    let clamped_sel = selected_child.min(total_children.saturating_sub(1));
    let mut child_idx = 0usize;

    let push_child_row =
        |lines: &mut Vec<Line<'static>>, child: &TodoItem, is_sel: bool, all_todos: &[TodoItem]| {
            let (icon, icon_color) = match child.status {
                TodoStatus::Completed => ("✓", Color::DarkGray),
                TodoStatus::InProgress => ("◐", Color::Green),
                TodoStatus::Pending => ("○", Color::Yellow),
                TodoStatus::Blocked => ("⊘", Color::Red),
                TodoStatus::Cancelled => ("×", Color::DarkGray),
            };
            let grand_total = all_todos
                .iter()
                .filter(|t| t.parent_id.as_deref() == Some(child.id.as_str()))
                .count();
            let grand_done = all_todos
                .iter()
                .filter(|t| {
                    t.parent_id.as_deref() == Some(child.id.as_str())
                        && t.status == TodoStatus::Completed
                })
                .count();
            let bg = if is_sel && !editing_plan {
                Color::Rgb(35, 45, 60)
            } else {
                Color::Reset
            };
            let mut spans = vec![
                Span::styled(
                    if is_sel && !editing_plan {
                        "  ▶ "
                    } else {
                        "    "
                    },
                    Style::default()
                        .fg(Color::Cyan)
                        .bg(bg)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled(
                    format!("{icon} "),
                    Style::default()
                        .fg(icon_color)
                        .bg(bg)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled(
                    format!("#{} ", child.id),
                    Style::default().fg(Color::DarkGray).bg(bg),
                ),
                Span::styled(
                    child.subject.clone(),
                    if child.status == TodoStatus::Completed {
                        Style::default().fg(Color::DarkGray).bg(bg)
                    } else if child.status == TodoStatus::InProgress {
                        Style::default()
                            .fg(Color::Green)
                            .bg(bg)
                            .add_modifier(Modifier::BOLD)
                    } else {
                        Style::default().fg(Color::White).bg(bg)
                    },
                ),
                Span::styled(
                    format!(" [{}]", child.kind.as_str()),
                    Style::default().fg(Color::DarkGray).bg(bg),
                ),
            ];
            if grand_total > 0 {
                spans.push(Span::styled(
                    format!(" ({grand_done}/{grand_total})"),
                    Style::default().fg(Color::Cyan).bg(bg),
                ));
            }
            if child.steered_by_user {
                spans.push(Span::styled(
                    " [steered]",
                    Style::default().fg(Color::Yellow).bg(bg),
                ));
            }
            lines.push(Line::from(spans));
        };

    if !subtasks.is_empty() {
        let done = subtasks
            .iter()
            .filter(|t| t.status == TodoStatus::Completed)
            .count();
        lines.push(Line::from(""));
        lines.push(Line::from(Span::styled(
            format!("Subtasks ({done}/{})", subtasks.len()),
            Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
        )));
        for sub in &subtasks {
            push_child_row(&mut lines, sub, child_idx == clamped_sel, &app.v2.todos);
            child_idx += 1;
        }
    }

    if !steps.is_empty() {
        let done = steps
            .iter()
            .filter(|t| t.status == TodoStatus::Completed)
            .count();
        lines.push(Line::from(""));
        lines.push(Line::from(Span::styled(
            format!("Steps ({done}/{})", steps.len()),
            Style::default()
                .fg(Color::Magenta)
                .add_modifier(Modifier::BOLD),
        )));
        for step in &steps {
            push_child_row(&mut lines, step, child_idx == clamped_sel, &app.v2.todos);
            child_idx += 1;
        }
    }

    if !item.blocked_by.is_empty() || item.blocked_reason.is_some() {
        lines.push(Line::from(""));
        lines.push(Line::from(Span::styled(
            "Blockers",
            Style::default().fg(Color::Red).add_modifier(Modifier::BOLD),
        )));
        if !item.blocked_by.is_empty() {
            lines.push(Line::from(Span::styled(
                format!("  Blocked by: {}", item.blocked_by.join(", ")),
                Style::default().fg(Color::Red),
            )));
        }
        if let Some(ref reason) = item.blocked_reason {
            lines.push(Line::from(Span::styled(
                format!("  Reason: {reason}"),
                Style::default().fg(Color::Red),
            )));
        }
    }

    if let Some(ref pr_url) = item.pr_url {
        lines.push(Line::from(""));
        lines.push(Line::from(vec![
            Span::styled("PR: ", Style::default().fg(Color::DarkGray)),
            Span::styled(
                pr_url.clone(),
                Style::default()
                    .fg(Color::Cyan)
                    .add_modifier(Modifier::UNDERLINED),
            ),
        ]));
    }

    if let Some(ref meta) = item.metadata {
        if let Ok(pretty) = serde_json::to_string_pretty(meta) {
            lines.push(Line::from(""));
            lines.push(Line::from(Span::styled(
                "Metadata",
                Style::default().fg(Color::DarkGray),
            )));
            for line in pretty.lines() {
                lines.push(Line::from(Span::styled(
                    format!("  {line}"),
                    Style::default().fg(Color::DarkGray),
                )));
            }
        }
    }

    render_scrollable(frame, chunks[0], &mut scroll, lines);
    if let ActiveModal::TodoDetail(st) = &mut app.modal {
        st.scroll = scroll;
    }

    if editing_plan {
        let draft_key = format!("todo_plan:{todo_id}");
        let editor_block = Block::default()
            .title(" Plan (Enter save & steer · Shift+Enter newline · Esc cancel) ")
            .borders(Borders::ALL)
            .border_style(Style::default().fg(Color::Yellow));
        let editor_inner = editor_block.inner(chunks[1]);
        frame.render_widget(editor_block, chunks[1]);
        let ta = app.drafts.entry(draft_key).or_default();
        frame.render_widget(&*ta, editor_inner);

        let footer = Paragraph::new(Span::styled(
            "Enter save & steer agent · Esc cancel edit",
            Style::default().fg(Color::DarkGray),
        ));
        frame.render_widget(footer, chunks[2]);
    } else {
        let nav_hint = if total_children > 0 && history_len > 0 {
            "↑↓ select child · Enter open · Backspace back · PgUp/Dn scroll"
        } else if total_children > 0 {
            "↑↓ select child · Enter open · PgUp/Dn scroll"
        } else if history_len > 0 {
            "↑↓ scroll · Backspace back"
        } else {
            "↑↓ scroll"
        };
        let action_hint = if app.is_readonly() {
            "Esc close (read-only)"
        } else {
            "e edit plan & steer · Space toggle status · Esc close"
        };
        let footer = Paragraph::new(Span::styled(
            format!("{nav_hint} · {action_hint}"),
            Style::default().fg(Color::DarkGray),
        ));
        frame.render_widget(footer, chunks[1]);
    }
}
