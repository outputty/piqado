use std::collections::{HashMap, HashSet};

use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Padding};
use ratatui::Frame;

use crate::domain::{SyncState, TodoItem, TodoStatus};
use crate::tui::app::{App, Focus};
use crate::tui::components::ui::render_scrollable;

/// Renders the hierarchical Todos / Tasks view (`ticket` / `layer` / `step`, `blockedBy`,
/// status badges, sync state, and clickable PR URLs).
pub fn render_todos_page(frame: &mut Frame, area: Rect, app: &mut App) {
    app.layout.question_area = Some(area);
    let border_color = if app.focus == Focus::Question {
        Color::Cyan
    } else {
        Color::DarkGray
    };
    let done_count = app
        .v2
        .todos
        .iter()
        .filter(|t| t.status == TodoStatus::Completed)
        .count();
    let total_count = app.v2.todos.len();
    let task_label = app
        .v2
        .active_task
        .as_ref()
        .map(|t| format!(" — {} ", t.title))
        .unwrap_or_default();
    let hidden_steps = if app.v2.collapse_steps {
        app.v2
            .todos
            .iter()
            .filter(|t| t.kind.is_runtime_step())
            .count()
    } else {
        0
    };
    let steps_badge = if app.v2.collapse_steps {
        format!(" [▸ {hidden_steps} steps] ")
    } else {
        " [▾ steps] ".to_string()
    };
    let hint = if app.is_readonly() {
        " [read-only] "
    } else if !app.v2.todos.is_empty() {
        " — ↑↓ · Enter detail · e plan · Space toggle · s steps "
    } else {
        ""
    };
    let title = format!(" Todos ({done_count}/{total_count}){task_label}{steps_badge}{hint}");
    let block = Block::default()
        .title(title)
        .borders(Borders::ALL)
        .padding(Padding::new(2, 2, 1, 1))
        .border_style(Style::default().fg(border_color));
    let inner = block.inner(area);
    frame.render_widget(block, area);

    let mut lines: Vec<Line<'static>> = Vec::new();
    let mut url_rows: Vec<(usize, u16, u16, String)> = Vec::new();

    if app.v2.todos.is_empty() {
        lines.push(Line::from(Span::styled(
            "No todos yet for this task.",
            Style::default().fg(Color::DarkGray),
        )));
    } else {
        let ordered: Vec<(usize, &TodoItem)> = flatten_todo_tree(&app.v2.todos)
            .into_iter()
            .filter(|(_, item)| !app.v2.collapse_steps || !item.kind.is_runtime_step())
            .collect();
        let by_id: HashMap<&str, &TodoItem> =
            app.v2.todos.iter().map(|t| (t.id.as_str(), t)).collect();
        let selected_idx = app.v2.selected_todo.min(ordered.len().saturating_sub(1));

        for (idx, (depth, item)) in ordered.into_iter().enumerate() {
            let is_selected = app.focus == Focus::Question && idx == selected_idx;
            let indent = "  ".repeat(depth);
            let is_blocked = item.status == TodoStatus::Blocked
                || (item.status == TodoStatus::Pending
                    && (item
                        .blocked_reason
                        .as_deref()
                        .is_some_and(|r| !r.trim().is_empty())
                        || item.blocked_by.iter().any(|b| {
                            by_id
                                .get(b.as_str())
                                .is_some_and(|dep| !dep.status.is_terminal())
                        })));

            let (icon, icon_color) = match item.status {
                TodoStatus::Completed => ("✓", Color::Green),
                TodoStatus::InProgress => ("▸", Color::Yellow),
                TodoStatus::Cancelled => ("×", Color::DarkGray),
                TodoStatus::Blocked => ("⊘", Color::Red),
                TodoStatus::Pending if is_blocked => ("⊘", Color::Red),
                TodoStatus::Pending => ("○", Color::Cyan),
            };

            let mut spans = vec![
                Span::styled(
                    if is_selected { "▶ " } else { "  " },
                    Style::default()
                        .fg(Color::Cyan)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::raw(indent.clone()),
                Span::styled(
                    format!("{icon} "),
                    Style::default().fg(icon_color).add_modifier(Modifier::BOLD),
                ),
                Span::styled(
                    format!("[{}] ", item.kind.as_str()),
                    Style::default().fg(Color::Magenta),
                ),
                Span::styled(
                    item.subject.clone(),
                    if item.status == TodoStatus::Completed {
                        Style::default().fg(Color::DarkGray)
                    } else if item.status == TodoStatus::InProgress {
                        Style::default()
                            .fg(Color::White)
                            .add_modifier(Modifier::BOLD)
                    } else {
                        Style::default().fg(Color::White)
                    },
                ),
            ];

            if item.steered_by_user {
                spans.push(Span::styled(
                    " [steered]",
                    Style::default().fg(Color::Yellow),
                ));
            }
            if item.status == TodoStatus::InProgress {
                if let Some(ref af) = item.active_form {
                    if !af.trim().is_empty() {
                        spans.push(Span::styled(
                            format!(" — {af}"),
                            Style::default().fg(Color::Cyan),
                        ));
                    }
                }
            }
            if !item.blocked_by.is_empty() {
                spans.push(Span::styled(
                    format!("  ⛓ {}", item.blocked_by.join(", ")),
                    Style::default().fg(Color::Red),
                ));
            }
            if let Some(ref reason) = item.blocked_reason {
                if !reason.trim().is_empty() {
                    spans.push(Span::styled(
                        format!("  (blocked: {reason})"),
                        Style::default().fg(Color::Red),
                    ));
                }
            }
            if let Some(ref ext) = item.external {
                let (badge, color) = match ext.sync_state {
                    SyncState::Conflict => {
                        (format!(" [conflict: {}]", ext.external_id), Color::Red)
                    }
                    SyncState::PendingPush => {
                        (format!(" [pending: {}]", ext.external_id), Color::Yellow)
                    }
                    SyncState::Synced => (format!(" [{}]", ext.external_id), Color::DarkGray),
                    SyncState::LocalOnly => (String::new(), Color::DarkGray),
                };
                if !badge.is_empty() {
                    spans.push(Span::styled(badge, Style::default().fg(color)));
                }
            }

            lines.push(Line::from(spans));

            if let Some(ref pr_url) = item.pr_url {
                let row_idx = lines.len();
                let prefix = format!("{indent}    PR: ");
                let start_col = prefix.chars().count() as u16;
                let url_w = pr_url.chars().count() as u16;
                lines.push(Line::from(vec![
                    Span::styled(prefix, Style::default().fg(Color::DarkGray)),
                    Span::styled(
                        pr_url.clone(),
                        Style::default()
                            .fg(Color::Cyan)
                            .add_modifier(Modifier::UNDERLINED),
                    ),
                ]));
                url_rows.push((row_idx, start_col, url_w, pr_url.clone()));
            }
            if let Some(ref summary) = item.summary {
                if !summary.trim().is_empty() {
                    lines.push(Line::from(vec![
                        Span::raw(format!("{indent}    ")),
                        Span::styled(summary.clone(), Style::default().fg(Color::Gray)),
                    ]));
                }
            } else if let Some(ref plan) = item.plan {
                if !plan.trim().is_empty() {
                    lines.push(Line::from(vec![
                        Span::raw(format!("{indent}    Plan: ")),
                        Span::styled(plan.clone(), Style::default().fg(Color::DarkGray)),
                    ]));
                }
            }
        }
    }

    let mut scroll = app.page_scroll();
    render_scrollable(frame, inner, &mut scroll, lines);
    app.set_page_scroll(scroll);

    for (row_idx, col, w, url) in url_rows {
        let visible_row = (row_idx as isize) - (scroll.offset as isize);
        if visible_row >= 0 && (visible_row as u16) < inner.height {
            app.layout.url_links.push((
                Rect::new(
                    inner.x.saturating_add(col),
                    inner.y + visible_row as u16,
                    w.min(inner.width.saturating_sub(col)),
                    1,
                ),
                url,
            ));
        }
    }
}

pub fn flatten_todo_tree(todos: &[TodoItem]) -> Vec<(usize, &TodoItem)> {
    let ids: HashSet<&str> = todos.iter().map(|t| t.id.as_str()).collect();
    let mut children_map: HashMap<Option<&str>, Vec<&TodoItem>> = HashMap::new();
    for item in todos {
        let parent_key = item.parent_id.as_deref().filter(|pid| ids.contains(pid));
        children_map.entry(parent_key).or_default().push(item);
    }

    let mut out = Vec::with_capacity(todos.len());
    let mut visited = HashSet::new();
    fn visit<'a>(
        parent: Option<&str>,
        depth: usize,
        children_map: &HashMap<Option<&str>, Vec<&'a TodoItem>>,
        visited: &mut HashSet<&'a str>,
        out: &mut Vec<(usize, &'a TodoItem)>,
    ) {
        if let Some(list) = children_map.get(&parent) {
            for item in list {
                if visited.insert(item.id.as_str()) {
                    out.push((depth, *item));
                    visit(
                        Some(item.id.as_str()),
                        depth + 1,
                        children_map,
                        visited,
                        out,
                    );
                }
            }
        }
    }

    visit(None, 0, &children_map, &mut visited, &mut out);
    // Append any remaining items not reached from roots
    for item in todos {
        if visited.insert(item.id.as_str()) {
            out.push((0, item));
        }
    }
    out
}
