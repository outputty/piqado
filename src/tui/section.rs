use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Padding, Paragraph, Wrap};
use ratatui::Frame;

use crate::board::{MessageFrom, QuestionBoard, QuestionStatus};
use crate::tui::app::App;
use crate::tui::markdown::render_markdown;
use crate::tui::{render_composer, render_scrollable_body};

pub fn render_section_page(
    frame: &mut Frame,
    area: Rect,
    app: &mut App,
    board: &QuestionBoard,
    section_name: &str,
) {
    app.layout.breadcrumb_links.clear();
    app.layout.option_rows.clear();
    app.layout.answer_button = None;
    app.layout.undo_button = None;
    app.layout.round_headers.clear();
    app.layout.choice_buttons.clear();
    app.layout.composer_area = None;

    let rounds = board.section_rounds(section_name).unwrap_or_default();
    let mut disc_lines: Vec<Line<'static>> = Vec::new();
    for round in &rounds {
        disc_lines.push(Line::from(Span::styled(
            format!("▾ Round {}", round.number),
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

    let main_block = Block::default()
        .title(Line::from(Span::styled(
            format!(" § {section_name} "),
            Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
        )))
        .borders(Borders::ALL)
        .padding(Padding::new(2, 2, 1, 0))
        .border_style(Style::default().fg(Color::DarkGray));
    let main_inner = main_block.inner(chunks[0]);
    frame.render_widget(main_block, chunks[0]);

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
        " Section discussion (press i to type • Enter to send • Tab sidebar) ",
    );
}
