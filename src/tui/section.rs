use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Paragraph, Wrap};
use ratatui::Frame;

use crate::board::{MessageFrom, QuestionBoard, QuestionStatus};
use crate::tui::app::App;
use crate::tui::markdown::render_markdown;

pub fn render_section_page(
    frame: &mut Frame,
    area: Rect,
    app: &mut App,
    board: &QuestionBoard,
    section_name: &str,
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
            Constraint::Length(2), // Header
            Constraint::Min(4),    // Preamble + questions + discussion
            Constraint::Length(3), // Composer
        ])
        .split(area);

    frame.render_widget(
        Paragraph::new(Line::from(Span::styled(
            format!("§ {section_name}"),
            Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
        ))),
        chunks[0],
    );

    let mut lines: Vec<Line<'static>> = Vec::new();
    if let Ok(sec) = board.section_of(section_name) {
        if let Some(ref preamble) = sec.preamble {
            lines.extend(render_markdown(preamble, app.show_raw_mermaid));
            lines.push(Line::from(""));
        }
    }

    lines.push(Line::from(Span::styled(
        "Questions in section:",
        Style::default()
            .fg(Color::White)
            .add_modifier(Modifier::BOLD),
    )));
    for row in board.questions_in(section_name) {
        let indent = "  ".repeat(row.depth + 1);
        let badge = match row.question.status {
            QuestionStatus::Open => "●",
            QuestionStatus::Final => "✓",
            QuestionStatus::Dropped => "×",
        };
        let ans = row
            .question
            .answer
            .as_deref()
            .map(|a| format!(" -> {a}"))
            .unwrap_or_default();
        lines.push(Line::from(format!(
            "{indent}{badge} {}: {}{ans}",
            row.question.code, row.question.question
        )));
    }

    if let Ok(rounds) = board.section_rounds(section_name) {
        if !rounds.is_empty() {
            lines.push(Line::from(""));
            lines.push(Line::from(Span::styled(
                "Discussion:",
                Style::default()
                    .fg(Color::Cyan)
                    .add_modifier(Modifier::BOLD),
            )));
            for round in rounds {
                lines.push(Line::from(Span::styled(
                    format!("▾ Round {}", round.number),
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
    }

    frame.render_widget(
        Paragraph::new(lines)
            .wrap(Wrap { trim: false })
            .scroll((app.scroll_offset, 0)),
        chunks[1],
    );

    app.layout.composer_area = Some(chunks[2]);
    let composer_block = Block::default()
        .title(" Section discussion (press i to type, Enter to send) ")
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
