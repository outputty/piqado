use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Padding};
use ratatui::Frame;

use crate::board::QuestionBoard;
use crate::tui::app::{App, Focus};
use crate::tui::markdown::{highlight_code, render_markdown_with_width};
use crate::tui::{render_scrollable_body, wrapped_line_rows};

fn push_blank_if_needed(lines: &mut Vec<Line<'static>>) {
    if lines
        .last()
        .is_some_and(|l| !l.spans.is_empty() && !l.to_string().trim().is_empty())
    {
        lines.push(Line::from(""));
    }
}

fn indent_lines(lines: Vec<Line<'static>>, prefix: &'static str) -> Vec<Line<'static>> {
    lines
        .into_iter()
        .map(|mut line| {
            line.spans.insert(0, Span::raw(prefix));
            line
        })
        .collect()
}

pub fn render_summary_page(frame: &mut Frame, area: Rect, app: &mut App, board: &QuestionBoard) {
    app.layout.question_area = Some(area);
    app.layout.answers_area = None;
    app.layout.breadcrumb_links.clear();
    app.layout.option_rows.clear();
    app.layout.answer_button = None;
    app.layout.undo_button = None;
    app.layout.answer_composer_area = None;

    let summary = board.get_summary();
    let meta = match (&summary.after, &summary.at) {
        (Some(after), Some(at)) => format!(" (updated after {after} at {at})"),
        (None, Some(at)) => format!(" (updated at {at})"),
        _ => String::new(),
    };
    let zoom_suffix = if app.zoomed && app.focus == Focus::Question {
        " [zoomed - z/Esc] "
    } else {
        " "
    };
    let border = if app.focus == Focus::Question && !app.is_composing() && !app.discussion_open {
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
    if let Some(ref tickets) = summary.tickets {
        for ticket in tickets {
            if let Some(ref url) = ticket.url {
                lines.push(Line::from(Span::styled(
                    format!("■ {}", ticket.title),
                    Style::default()
                        .fg(Color::Cyan)
                        .add_modifier(Modifier::BOLD),
                )));
                let url_idx = lines.len();
                lines.push(Line::from(vec![
                    Span::raw("  "),
                    Span::styled(
                        url.clone(),
                        Style::default()
                            .fg(Color::LightBlue)
                            .add_modifier(Modifier::UNDERLINED),
                    ),
                ]));
                url_line_indices.push((url_idx, url.clone()));
            } else {
                lines.push(Line::from(Span::styled(
                    format!("■ {} [draft]", ticket.title),
                    Style::default()
                        .fg(Color::Cyan)
                        .add_modifier(Modifier::BOLD),
                )));
            }
            lines.push(Line::from(format!("  Problem: {}", ticket.problem)));
            lines.push(Line::from(format!("  Solution: {}", ticket.solution)));
            if let Some(ref es) = ticket.end_state {
                lines.push(Line::from(format!("  End state: {es}")));
            }
            if let Some(ref arch) = ticket.architecture {
                push_blank_if_needed(&mut lines);
                lines.push(Line::from(Span::styled(
                    "  Architecture:",
                    Style::default().fg(Color::Gray),
                )));
                lines.extend(render_markdown_with_width(
                    arch,
                    app.show_raw_mermaid,
                    md_width,
                ));
            }
            let lang = ticket.language.as_deref();
            if let Some(ref before) = ticket.before {
                push_blank_if_needed(&mut lines);
                lines.push(Line::from(Span::styled(
                    "  Before:",
                    Style::default().fg(Color::Red).add_modifier(Modifier::BOLD),
                )));
                lines.extend(indent_lines(highlight_code(before, lang), "  "));
                lines.push(Line::from(""));
            }
            if let Some(ref after) = ticket.after {
                push_blank_if_needed(&mut lines);
                lines.push(Line::from(Span::styled(
                    "  After:",
                    Style::default()
                        .fg(Color::Green)
                        .add_modifier(Modifier::BOLD),
                )));
                lines.extend(indent_lines(highlight_code(after, lang), "  "));
                lines.push(Line::from(""));
            }
            push_blank_if_needed(&mut lines);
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

    let scroll = app.scroll_offset as usize;
    let vis_end = scroll + main_inner.height as usize;
    for (idx, url) in url_line_indices {
        if let Some(&(row_start, row_h, line_w)) = line_rows.get(idx) {
            let row_end = row_start + row_h;
            let vis_start = row_start.max(scroll);
            let vis_stop = row_end.min(vis_end);
            if vis_start < vis_stop {
                let y = main_inner.y + (vis_start - scroll) as u16;
                let height = (vis_stop - vis_start) as u16;
                let (x, width) = if row_h == 1 {
                    let x = main_inner.x.saturating_add(2);
                    let w =
                        (line_w.saturating_sub(2) as u16).min(main_inner.width.saturating_sub(2));
                    (x, w)
                } else {
                    (main_inner.x, main_inner.width)
                };
                if width > 0 {
                    app.layout
                        .url_links
                        .push((Rect::new(x, y, width, height), url));
                }
            }
        }
    }
}
