use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Clear, Padding, Paragraph};
use ratatui::Frame;

use crate::domain::TodoStatus;
use crate::tui::app::App;
use crate::tui::components::modals::ActiveModal;
use crate::tui::components::ui::{centered_rect, render_scrollable, ScrollState};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TodoDetailModalState {
    pub todo_id: String,
    pub editing_plan: bool,
    pub scroll: ScrollState,
}

impl TodoDetailModalState {
    pub fn new(todo_id: String, editing_plan: bool) -> Self {
        Self {
            todo_id,
            editing_plan,
            scroll: ScrollState::default(),
        }
    }
}

/// Renders the Todo Detail & Plan-Steer modal showing description, plan (editable with `e`),
/// summary, syntax-highlighted `code_example` diff, dependencies, PR URL, and metadata.
pub fn render_todo_detail_modal(frame: &mut Frame, full: Rect, app: &mut App) {
    let (todo_id, editing_plan, mut scroll) = match &app.modal {
        ActiveModal::TodoDetail(st) => (st.todo_id.clone(), st.editing_plan, st.scroll),
        _ => return,
    };

    let Some(item) = app.v2.todos.iter().find(|t| t.id == todo_id).cloned() else {
        return;
    };

    let win = centered_rect(80, 78, full);
    frame.render_widget(Clear, win);

    let (status_label, status_color) = match item.status {
        TodoStatus::Completed => ("completed", Color::Green),
        TodoStatus::InProgress => ("in_progress", Color::Yellow),
        TodoStatus::Pending => ("pending", Color::Cyan),
        TodoStatus::Blocked => ("blocked", Color::Red),
        TodoStatus::Cancelled => ("cancelled", Color::DarkGray),
    };

    let title = if editing_plan {
        format!(" Edit Plan & Steer — #{} {} ", item.id, item.subject)
    } else {
        format!(
            " Todo #{} [{}] — {} ",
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
        let hint = if app.is_readonly() {
            "↑↓ scroll · Esc close (read-only session)"
        } else {
            "↑↓ scroll · e edit plan & steer · Space toggle status · Esc close"
        };
        let footer = Paragraph::new(Span::styled(hint, Style::default().fg(Color::DarkGray)));
        frame.render_widget(footer, chunks[1]);
    }
}
