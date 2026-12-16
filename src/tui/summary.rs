use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Padding, Paragraph, Wrap};
use ratatui::Frame;

use crate::board::{MessageFrom, QuestionBoard};
use crate::tui::app::App;
use crate::tui::markdown::{highlight_code, render_markdown};
use crate::tui::{render_composer, render_scrollable_body};

pub fn render_summary_page(frame: &mut Frame, area: Rect, app: &mut App, board: &QuestionBoard) {
    app.layout.breadcrumb_links.clear();
    app.layout.option_rows.clear();
    app.layout.answer_button = None;
    app.layout.undo_button = None;
    app.layout.round_headers.clear();
    app.layout.choice_buttons.clear();
    app.layout.composer_area = None;

    let rounds = board.summary_rounds();
    let mut disc_lines: Vec<Line<'static>> = Vec::new();
    for round in &rounds {
        disc_lines.push(Line::from(Span::styled(
            format!("▾ Round {} (jump: #{})", round.number, round.number),
            Style::default().fg(Color::Yellow),
        )));
        for msg in &round.messages {
            let who = match msg.from {
                MessageFrom::User => "you",
                MessageFrom::Agent => "agent",
                MessageFrom::Session => "session",
            };
            disc_lines.push(Line::from(format!("  {who}: {}", msg.text)));
        }
    }

    let disc_h = if disc_lines.is_empty() {
        0
    } else {
        ((disc_lines.len() as u16) + 2).min(10)
    };

    let mut constraints = vec![Constraint::Min(5)];
    if disc_h > 0 {
        constraints.push(Constraint::Length(disc_h));
    }
    constraints.push(Constraint::Length(3));

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints(constraints)
        .split(area);

    let summary = board.get_summary();
    let meta = match (&summary.after, &summary.at) {
        (Some(after), Some(at)) => format!(" (updated after {after} at {at}) "),
        (None, Some(at)) => format!(" (updated at {at}) "),
        _ => " ".to_string(),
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
        ]))
        .borders(Borders::ALL)
        .padding(Padding::new(2, 2, 1, 0))
        .border_style(Style::default().fg(Color::DarkGray));
    let main_inner = main_block.inner(chunks[0]);
    frame.render_widget(main_block, chunks[0]);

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
                lines.extend(render_markdown(arch, app.show_raw_mermaid));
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
    } else if let Some(ref text) = summary.text {
        lines.extend(render_markdown(text, app.show_raw_mermaid));
    } else {
        lines.push(Line::from(Span::styled(
            "No summary written yet.",
            Style::default().fg(Color::DarkGray),
        )));
    }

    render_scrollable_body(frame, main_inner, app, lines);

    let composer_area = if disc_h > 0 {
        let disc_block = Block::default()
            .title(" Discussion ")
            .borders(Borders::ALL)
            .padding(Padding::new(2, 2, 0, 0))
            .border_style(Style::default().fg(Color::DarkGray));
        let d_inner = disc_block.inner(chunks[1]);
        frame.render_widget(disc_block, chunks[1]);
        frame.render_widget(
            Paragraph::new(disc_lines).wrap(Wrap { trim: false }),
            d_inner,
        );
        chunks[2]
    } else {
        chunks[1]
    };

    render_composer(
        frame,
        composer_area,
        app,
        " Steer solution (press i to type • Enter to send • Tab sidebar) ",
    );
}
