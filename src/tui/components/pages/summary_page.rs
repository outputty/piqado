use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Padding};
use ratatui::Frame;

use crate::board::QuestionBoard;
use crate::tui::app::{App, Focus};
use crate::tui::components::ui::{
    push_blank_if_needed, push_code_section, push_markdown_section, render_scrollable_body,
    wrapped_line_rows,
};

pub fn render_summary_page(frame: &mut Frame, area: Rect, app: &mut App, board: &QuestionBoard) {
    app.layout.question_area = Some(area);
    app.layout.answers_area = None;
    app.layout.breadcrumb_links.clear();
    app.layout.option_rows.clear();
    app.layout.answer_button = None;
    app.layout.undo_button = None;
    app.layout.answer_composer_area = None;

    let summary = board.get_summary();
    let fmt_at = |at: &str| {
        chrono::DateTime::parse_from_rfc3339(at)
            .map(|dt| {
                dt.with_timezone(&chrono::Local)
                    .format("%Y-%m-%d %H:%M")
                    .to_string()
            })
            .unwrap_or_else(|_| at.to_string())
    };
    let meta = match (&summary.after, &summary.at) {
        (Some(after), Some(at)) => format!(" (updated after {after} at {})", fmt_at(at)),
        (None, Some(at)) => format!(" (updated at {})", fmt_at(at)),
        _ => String::new(),
    };
    let zoom_suffix = if app.zoomed && app.focus == Focus::Question {
        " [zoomed - z/Esc] "
    } else {
        " "
    };
    let border =
        if app.focus == Focus::Question && !app.is_composing() && !app.modal.is_discussion() {
            Color::Cyan
        } else {
            Color::DarkGray
        };
    let main_block = Block::default()
        .title(Line::from(vec![
            Span::styled(
                " ★ Summary",
                Style::default()
                    .fg(Color::Yellow)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(meta, Style::default().fg(Color::DarkGray)),
            Span::styled(zoom_suffix, Style::default().fg(Color::Cyan)),
        ]))
        .borders(Borders::ALL)
        .padding(Padding::new(2, 2, 1, 0))
        .border_style(Style::default().fg(border));
    let main_inner = main_block.inner(area);
    frame.render_widget(main_block, area);

    let md_width = Some(main_inner.width.saturating_sub(1) as usize);
    let mut lines: Vec<Line<'static>> = Vec::new();
    let mut url_line_indices: Vec<(usize, String)> = Vec::new();

    // Distinct Summary overview header: Active Task, Todo progress, and Q&A counts.
    if let Some(ref task) = app.v2.active_task {
        lines.push(Line::from(vec![
            Span::styled("Task: ", Style::default().fg(Color::DarkGray)),
            Span::styled(
                task.title.clone(),
                Style::default()
                    .fg(Color::White)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                format!("  [{}]", task.status.as_str()),
                Style::default().fg(Color::Cyan),
            ),
        ]));
    }
    let total_todos = app.v2.todos.len();
    let done_todos = app
        .v2
        .todos
        .iter()
        .filter(|t| t.status == crate::domain::TodoStatus::Completed)
        .count();
    let active_todos = app
        .v2
        .todos
        .iter()
        .filter(|t| t.status == crate::domain::TodoStatus::InProgress)
        .count();
    let open_q = board
        .tree()
        .iter()
        .filter(|r| r.question.status == crate::board::QuestionStatus::Open)
        .count();
    let final_q = board
        .tree()
        .iter()
        .filter(|r| r.question.status == crate::board::QuestionStatus::Final)
        .count();
    lines.push(Line::from(vec![
        Span::styled("Todos: ", Style::default().fg(Color::DarkGray)),
        Span::styled(
            format!("{done_todos}/{total_todos} done"),
            Style::default().fg(Color::Green),
        ),
        Span::styled(
            format!(" ({active_todos} active)"),
            Style::default().fg(Color::Yellow),
        ),
        Span::styled("   Q&A: ", Style::default().fg(Color::DarkGray)),
        Span::styled(
            format!("{open_q} open"),
            Style::default().fg(if open_q > 0 {
                Color::Yellow
            } else {
                Color::DarkGray
            }),
        ),
        Span::styled(
            format!(" · {final_q} answered"),
            Style::default().fg(Color::DarkGray),
        ),
    ]));
    let rule_w = main_inner.width.saturating_sub(2).max(1) as usize;
    lines.push(Line::from(Span::styled(
        "─".repeat(rule_w),
        Style::default().fg(Color::DarkGray),
    )));
    lines.push(Line::from(""));

    if let Some(ref tickets) = summary.tickets {
        for (idx, ticket) in tickets.iter().enumerate() {
            if idx > 0 {
                push_blank_if_needed(&mut lines);
                let rule_w = main_inner.width.saturating_sub(2).max(1) as usize;
                lines.push(Line::from(Span::styled(
                    "─".repeat(rule_w),
                    Style::default().fg(Color::DarkGray),
                )));
                lines.push(Line::from(""));
            }
            if let Some(ref url) = ticket.url {
                lines.push(Line::from(Span::styled(
                    format!("■ {}", ticket.title),
                    Style::default()
                        .fg(Color::Cyan)
                        .add_modifier(Modifier::BOLD),
                )));
                let url_idx = lines.len();
                lines.push(Line::from(Span::styled(
                    url.clone(),
                    Style::default()
                        .fg(Color::LightBlue)
                        .add_modifier(Modifier::UNDERLINED),
                )));
                url_line_indices.push((url_idx, url.clone()));
            } else {
                lines.push(Line::from(Span::styled(
                    format!("■ {} [draft]", ticket.title),
                    Style::default()
                        .fg(Color::Cyan)
                        .add_modifier(Modifier::BOLD),
                )));
            }

            push_markdown_section(
                &mut lines,
                "Problem",
                Color::White,
                &ticket.problem,
                app.show_raw_mermaid,
                md_width,
            );
            push_markdown_section(
                &mut lines,
                "Solution",
                Color::White,
                &ticket.solution,
                app.show_raw_mermaid,
                md_width,
            );
            if let Some(ref es) = ticket.end_state {
                push_markdown_section(
                    &mut lines,
                    "End state",
                    Color::White,
                    es,
                    app.show_raw_mermaid,
                    md_width,
                );
            }
            if let Some(ref arch) = ticket.architecture {
                push_markdown_section(
                    &mut lines,
                    "Architecture",
                    Color::White,
                    arch,
                    app.show_raw_mermaid,
                    md_width,
                );
            }
            let lang = ticket.language.as_deref();
            if let Some(ref before) = ticket.before {
                push_code_section(&mut lines, "Before", Color::Red, before, lang);
            }
            if let Some(ref after) = ticket.after {
                push_code_section(&mut lines, "After", Color::Green, after, lang);
            }
        }
    } else {
        lines.push(Line::from(Span::styled(
            "No executive summary yet. Press i to open Discussion and steer the worktree.",
            Style::default().fg(Color::DarkGray),
        )));
    }

    let body_w = main_inner.width.max(1) as usize;
    let mut line_rows: Vec<(usize, usize, usize)> = Vec::with_capacity(lines.len());
    let mut cursor_row = 0usize;
    for line in &lines {
        let h = wrapped_line_rows(line, body_w);
        line_rows.push((cursor_row, h, line.width()));
        cursor_row += h;
    }

    render_scrollable_body(frame, main_inner, app, lines);

    let scroll = app.page_scroll().offset as usize;
    let vis_end = scroll + main_inner.height as usize;
    for (idx, url) in url_line_indices {
        if let Some(&(row_start, row_h, line_w)) = line_rows.get(idx) {
            let row_end = row_start + row_h;
            let vis_start = row_start.max(scroll);
            let vis_stop = row_end.min(vis_end);
            if vis_start < vis_stop {
                let y = main_inner.y + (vis_start - scroll) as u16;
                let height = (vis_stop - vis_start) as u16;
                let width = if row_h == 1 {
                    (line_w as u16).min(main_inner.width)
                } else {
                    main_inner.width
                };
                if width > 0 {
                    app.layout
                        .url_links
                        .push((Rect::new(main_inner.x, y, width, height), url));
                }
            }
        }
    }
}
