use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Paragraph, Wrap};
use ratatui::Frame;

use crate::board::{MessageFrom, QuestionBoard};
use crate::tui::app::App;
use crate::tui::markdown::{highlight_code, render_markdown};

pub fn render_summary_page(
    frame: &mut Frame,
    area: Rect,
    app: &mut App,
    board: &QuestionBoard,
) {
    app.layout.option_rows.clear();
    app.layout.answer_button = None;
    app.layout.undo_button = None;
    app.layout.round_headers.clear();
    app.layout.choice_buttons.clear();
    app.layout.composer_area = None;

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(2), // Header + latest reply
            Constraint::Min(4),    // TicketCards + unified Discussion feed
            Constraint::Length(3), // Steer composer
        ])
        .split(area);

    let summary = board.get_summary();
    let meta = match (&summary.after, &summary.at) {
        (Some(after), Some(at)) => format!(" (updated after {after} at {at})"),
        (None, Some(at)) => format!(" (updated at {at})"),
        _ => String::new(),
    };
    frame.render_widget(
        Paragraph::new(Line::from(vec![
            Span::styled(
                "★ Summary",
                Style::default()
                    .fg(Color::Yellow)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(meta, Style::default().fg(Color::DarkGray)),
        ])),
        chunks[0],
    );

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
        lines.push(Line::from(""));
    } else {
        lines.push(Line::from(Span::styled(
            "No summary written yet.",
            Style::default().fg(Color::DarkGray),
        )));
        lines.push(Line::from(""));
    }

    // Unified Discussion feed
    let rounds = board.summary_rounds();
    if !rounds.is_empty() {
        lines.push(Line::from(Span::styled(
            "Discussion:",
            Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
        )));
        for round in rounds {
            lines.push(Line::from(Span::styled(
                format!("▾ Round {} (jump: #{})", round.number, round.number),
                Style::default().fg(Color::Yellow),
            )));
            for msg in round.messages {
                let who = match msg.from {
                    MessageFrom::User => "you",
                    MessageFrom::Agent => "agent",
                    MessageFrom::Session => "session",
                };
                lines.push(Line::from(format!("  {who}: {}", msg.text)));
            }
        }
    }

    frame.render_widget(
        Paragraph::new(lines)
            .wrap(Wrap { trim: false })
            .scroll((app.scroll_offset, 0)),
        chunks[1],
    );

    app.layout.composer_area = Some(chunks[2]);
    let composer_block = Block::default()
        .title(" Steer solution (press i to type, Enter to send) ")
        .borders(Borders::ALL)
        .border_style(if app.composer_focused {
            Style::default().fg(Color::Yellow)
        } else {
            Style::default().fg(Color::DarkGray)
        });
    frame.render_widget(
        Paragraph::new(app.current_draft()).block(composer_block),
        chunks[2],
    );
}
