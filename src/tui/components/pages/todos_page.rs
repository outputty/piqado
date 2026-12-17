use std::collections::{HashMap, HashSet};

use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Padding};
use ratatui::Frame;

use crate::domain::{SyncState, TodoItem, TodoStatus};
use crate::tui::app::{App, Focus};
use crate::tui::components::ui::render_scrollable;

/// One visible row in the manually-expandable `Todos` tree.
pub struct TodoTreeRow<'a> {
    pub item: &'a TodoItem,
    pub prefix: String,
    pub has_children: bool,
    pub is_expanded: bool,
    pub done_children: usize,
    pub total_children: usize,
}

/// Renders the uncluttered `laygo`-style hierarchical Todos tree with manual unwrap (`→`/`←`),
/// single-line rows, `(done/total)` child progress, and `Enter` to inspect Subtasks & Steps.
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
        " — →/← unwrap · Enter open · e plan · Space status · s steps "
    } else {
        ""
    };
    let title = format!(" Todos ({done_count}/{total_count}){task_label}{steps_badge}{hint}");
    let block = Block::default()
        .title(title)
        .borders(Borders::ALL)
        .padding(Padding::new(1, 1, 1, 1))
        .border_style(Style::default().fg(border_color));
    let inner = block.inner(area);
    frame.render_widget(block, area);

    let mut lines: Vec<Line<'static>> = Vec::new();

    if app.v2.todos.is_empty() {
        lines.push(Line::from(Span::styled(
            "No todos yet for this task.",
            Style::default().fg(Color::DarkGray),
        )));
    } else {
        let rows = visible_todo_rows(&app.v2.todos, &app.v2.expanded_todos, app.v2.collapse_steps);
        let by_id: HashMap<&str, &TodoItem> =
            app.v2.todos.iter().map(|t| (t.id.as_str(), t)).collect();
        let selected_idx = app.v2.selected_todo.min(rows.len().saturating_sub(1));
        let max_cols = inner.width.saturating_sub(1) as usize;

        for (idx, row) in rows.into_iter().enumerate() {
            let item = row.item;
            let is_selected = app.focus == Focus::Question && idx == selected_idx;
            let is_blocked = is_todo_blocked(item, &by_id);

            let (icon, icon_color) = match item.status {
                TodoStatus::Completed => ("✓", Color::DarkGray),
                TodoStatus::InProgress => ("◐", Color::Green),
                TodoStatus::Cancelled => ("×", Color::DarkGray),
                TodoStatus::Blocked => ("⊘", Color::Red),
                TodoStatus::Pending if is_blocked => ("⊘", Color::Red),
                TodoStatus::Pending => ("○", Color::Yellow),
            };

            let chevron = if row.has_children {
                if row.is_expanded {
                    "▾ "
                } else {
                    "▸ "
                }
            } else {
                "  "
            };

            let mut spans: Vec<Span<'static>> = Vec::new();
            let mut used = 0usize;

            let push_part =
                |spans: &mut Vec<Span<'static>>, used: &mut usize, text: String, style: Style| {
                    if *used >= max_cols || text.is_empty() {
                        return;
                    }
                    let avail = max_cols - *used;
                    let char_len = text.chars().count();
                    if char_len <= avail {
                        *used += char_len;
                        spans.push(Span::styled(text, style));
                    } else if avail > 1 {
                        let mut clipped: String = text.chars().take(avail - 1).collect();
                        clipped.push('…');
                        *used = max_cols;
                        spans.push(Span::styled(clipped, style));
                    } else {
                        *used = max_cols;
                        spans.push(Span::styled("…", style));
                    }
                };

            let row_bg = if is_selected {
                Color::Rgb(35, 45, 60)
            } else {
                Color::Reset
            };

            push_part(
                &mut spans,
                &mut used,
                if is_selected {
                    "▶ ".into()
                } else {
                    "  ".into()
                },
                Style::default()
                    .fg(Color::Cyan)
                    .bg(row_bg)
                    .add_modifier(Modifier::BOLD),
            );
            push_part(
                &mut spans,
                &mut used,
                row.prefix,
                Style::default().fg(Color::DarkGray).bg(row_bg),
            );
            push_part(
                &mut spans,
                &mut used,
                chevron.into(),
                Style::default()
                    .fg(if row.has_children {
                        Color::Cyan
                    } else {
                        Color::DarkGray
                    })
                    .bg(row_bg),
            );
            push_part(
                &mut spans,
                &mut used,
                format!("{icon} "),
                Style::default()
                    .fg(icon_color)
                    .bg(row_bg)
                    .add_modifier(Modifier::BOLD),
            );
            push_part(
                &mut spans,
                &mut used,
                format!("#{} ", item.id),
                Style::default().fg(Color::DarkGray).bg(row_bg),
            );

            let subject_style = match item.status {
                TodoStatus::Completed | TodoStatus::Cancelled => {
                    Style::default().fg(Color::DarkGray).bg(row_bg)
                }
                TodoStatus::InProgress => Style::default()
                    .fg(Color::Green)
                    .bg(row_bg)
                    .add_modifier(Modifier::BOLD),
                TodoStatus::Blocked => Style::default().fg(Color::DarkGray).bg(row_bg),
                TodoStatus::Pending if is_blocked => {
                    Style::default().fg(Color::DarkGray).bg(row_bg)
                }
                TodoStatus::Pending => Style::default().fg(Color::White).bg(row_bg),
            };
            push_part(&mut spans, &mut used, item.subject.clone(), subject_style);

            push_part(
                &mut spans,
                &mut used,
                format!(" [{}]", item.kind.as_str()),
                Style::default().fg(Color::DarkGray).bg(row_bg),
            );

            if row.total_children > 0 {
                push_part(
                    &mut spans,
                    &mut used,
                    format!(" ({}/{})", row.done_children, row.total_children),
                    Style::default().fg(Color::Cyan).bg(row_bg),
                );
            }

            if item.steered_by_user {
                push_part(
                    &mut spans,
                    &mut used,
                    " [steered]".into(),
                    Style::default().fg(Color::Yellow).bg(row_bg),
                );
            }

            if item.status == TodoStatus::InProgress {
                if let Some(ref af) = item.active_form {
                    if !af.trim().is_empty() {
                        push_part(
                            &mut spans,
                            &mut used,
                            format!(" ({af})"),
                            Style::default().fg(Color::DarkGray).bg(row_bg),
                        );
                    }
                }
            }

            if is_blocked {
                let reason = if !item.blocked_by.is_empty() {
                    format!(" ⛓ {}", item.blocked_by.join(","))
                } else if let Some(ref r) = item.blocked_reason {
                    format!(" (blocked: {r})")
                } else {
                    String::new()
                };
                if !reason.is_empty() {
                    push_part(
                        &mut spans,
                        &mut used,
                        reason,
                        Style::default().fg(Color::Red).bg(row_bg),
                    );
                }
            }

            if let Some(ref ext) = item.external {
                match ext.sync_state {
                    SyncState::PendingPush => {
                        push_part(
                            &mut spans,
                            &mut used,
                            " ↑push".into(),
                            Style::default().fg(Color::Yellow).bg(row_bg),
                        );
                    }
                    SyncState::Conflict => {
                        push_part(
                            &mut spans,
                            &mut used,
                            " !conflict".into(),
                            Style::default().fg(Color::Red).bg(row_bg),
                        );
                    }
                    SyncState::LocalOnly | SyncState::Synced => {}
                }
            }

            lines.push(Line::from(spans));
        }
    }

    let mut scroll = app.v2.todos_scroll;
    // Keep selected row visible within the viewport
    let view_h = inner.height;
    if view_h > 0 && !lines.is_empty() {
        let sel = app.v2.selected_todo.min(lines.len().saturating_sub(1)) as u16;
        if sel < scroll.offset {
            scroll.offset = sel;
        } else if sel >= scroll.offset.saturating_add(view_h) {
            scroll.offset = sel.saturating_add(1).saturating_sub(view_h);
        }
    }
    render_scrollable(frame, inner, &mut scroll, lines);
    app.v2.todos_scroll = scroll;
    app.layout.url_links.clear();
}

pub fn is_todo_blocked(item: &TodoItem, by_id: &HashMap<&str, &TodoItem>) -> bool {
    item.status == TodoStatus::Blocked
        || (item.status == TodoStatus::Pending
            && (item
                .blocked_reason
                .as_deref()
                .is_some_and(|r| !r.trim().is_empty())
                || item.blocked_by.iter().any(|b| {
                    by_id
                        .get(b.as_str())
                        .is_some_and(|dep| !dep.status.is_terminal())
                })))
}

/// Returns the visible rows of the todo tree, respecting `expanded` (manual unwrap) and
/// `collapse_steps` (hiding runtime `step`/`review`/`fix` items).
pub fn visible_todo_rows<'a>(
    todos: &'a [TodoItem],
    expanded: &HashSet<String>,
    collapse_steps: bool,
) -> Vec<TodoTreeRow<'a>> {
    let mut children_map: HashMap<Option<&str>, Vec<&TodoItem>> = HashMap::new();
    let known_ids: HashSet<&str> = todos.iter().map(|t| t.id.as_str()).collect();
    for item in todos {
        if collapse_steps && item.kind.is_runtime_step() {
            continue;
        }
        let parent_key = item
            .parent_id
            .as_deref()
            .filter(|pid| known_ids.contains(pid));
        children_map.entry(parent_key).or_default().push(item);
    }

    // Count all descendants (including nested) so parent badges show total progress like laygo.
    fn count_descendants(
        id: &str,
        children_map: &HashMap<Option<&str>, Vec<&TodoItem>>,
        visited: &mut HashSet<String>,
    ) -> (usize, usize) {
        let mut done = 0usize;
        let mut total = 0usize;
        if let Some(kids) = children_map.get(&Some(id)) {
            for kid in kids {
                if !visited.insert(kid.id.clone()) {
                    continue;
                }
                total += 1;
                if kid.status == TodoStatus::Completed {
                    done += 1;
                }
                let (cd, ct) = count_descendants(&kid.id, children_map, visited);
                done += cd;
                total += ct;
            }
        }
        (done, total)
    }

    fn walk<'a>(
        parent: Option<&str>,
        ancestors_continue: &[bool],
        children_map: &HashMap<Option<&str>, Vec<&'a TodoItem>>,
        expanded: &HashSet<String>,
        visited: &mut HashSet<&'a str>,
        out: &mut Vec<TodoTreeRow<'a>>,
    ) {
        if let Some(kids) = children_map.get(&parent) {
            let count = kids.len();
            for (idx, item) in kids.iter().enumerate() {
                if !visited.insert(item.id.as_str()) {
                    continue;
                }
                let is_last = idx + 1 == count;
                let mut prefix = String::new();
                for &cont in ancestors_continue {
                    prefix.push_str(if cont { "│  " } else { "   " });
                }
                prefix.push_str(if is_last { "└─ " } else { "├─ " });

                let has_children = children_map
                    .get(&Some(item.id.as_str()))
                    .is_some_and(|c| !c.is_empty());
                let is_expanded = has_children && expanded.contains(&item.id);
                let (done_children, total_children) =
                    count_descendants(&item.id, children_map, &mut HashSet::new());

                out.push(TodoTreeRow {
                    item,
                    prefix,
                    has_children,
                    is_expanded,
                    done_children,
                    total_children,
                });

                if is_expanded {
                    let mut next_anc = ancestors_continue.to_vec();
                    next_anc.push(!is_last);
                    walk(
                        Some(item.id.as_str()),
                        &next_anc,
                        children_map,
                        expanded,
                        visited,
                        out,
                    );
                }
            }
        }
    }

    let mut out = Vec::new();
    let mut visited = HashSet::new();
    walk(None, &[], &children_map, expanded, &mut visited, &mut out);
    out
}

/// Flattens all todos into depth-first tree order (used by tests and callers needing full order).
pub fn flatten_todo_tree(todos: &[TodoItem]) -> Vec<(usize, &TodoItem)> {
    let mut children: HashMap<Option<&str>, Vec<&TodoItem>> = HashMap::new();
    let known_ids: HashSet<&str> = todos.iter().map(|t| t.id.as_str()).collect();
    for item in todos {
        let parent_key = item
            .parent_id
            .as_deref()
            .filter(|pid| known_ids.contains(pid));
        children.entry(parent_key).or_default().push(item);
    }

    fn walk<'a>(
        parent: Option<&str>,
        depth: usize,
        children: &HashMap<Option<&str>, Vec<&'a TodoItem>>,
        visited: &mut HashSet<&'a str>,
        out: &mut Vec<(usize, &'a TodoItem)>,
    ) {
        if let Some(kids) = children.get(&parent) {
            for item in kids {
                if visited.insert(item.id.as_str()) {
                    out.push((depth, item));
                    walk(Some(item.id.as_str()), depth + 1, children, visited, out);
                }
            }
        }
    }

    let mut out = Vec::new();
    let mut visited = HashSet::new();
    walk(None, 0, &children, &mut visited, &mut out);
    out
}
