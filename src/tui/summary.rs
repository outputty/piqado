use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Padding};
use ratatui::Frame;

use crate::board::QuestionBoard;
use crate::tui::app::{App, Focus};
use crate::tui::markdown::{highlight_code, render_markdown_with_width};
use crate::tui::render_scrollable_body;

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
    if let Some(ref tickets) = summary.tickets {
        for ticket in tickets {
            let title_line = match &ticket.url {
                Some(url) => format!("■ {} ({url})", ticket.title),
                None => format!("■ {} [draft]", ticket.title),
            };
            lines.push(Line::from(Span::styled(
                title_line,
                Style::default()
                    .fg(Color::Cyan)
                    .add_modifier(Modifier::BOLD),
            )));
            lines.push(Line::from(format!("  Problem: {}", ticket.problem)));
            lines.push(Line::from(format!("  Solution: {}", ticket.solution)));
            if let Some(ref es) = ticket.end_state {
                lines.push(Line::from(format!("  End state: {es}")));
            }
            if let Some(ref arch) = ticket.architecture {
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
                lines.push(Line::from(Span::styled(
                    "  Before:",
                    Style::default().fg(Color::Red),
                )));
                lines.extend(highlight_code(before, lang));
            }
            if let Some(ref after) = ticket.after {
                lines.push(Line::from(Span::styled(
                    "  After:",
                    Style::default().fg(Color::Green),
                )));
                lines.extend(highlight_code(after, lang));
            }
            lines.push(Line::from(""));
        }
    } else {
        lines.push(Line::from(Span::styled(
            "No executive summary yet. Press i to open Discussion and steer the worktree.",
            Style::default().fg(Color::DarkGray),
        )));
    }

    render_scrollable_body(frame, main_inner, app, lines);
}
