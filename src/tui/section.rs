use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Padding};
use ratatui::Frame;

use crate::board::{MessageFrom, QuestionBoard, QuestionStatus};
use crate::tui::app::{App, Focus};
use crate::tui::markdown::render_markdown;
use crate::tui::{render_composer, render_scrollable_body, render_scrollable_lines};

pub fn render_section_page(
    frame: &mut Frame,
    area: Rect,
    app: &mut App,
    board: &QuestionBoard,
    section_name: &str,
) {
    app.layout.question_area = None;
    app.layout.answers_area = None;
    app.layout.discussion_area = None;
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

    let (main_area, disc_area, composer_area) = if app.zoomed {
        if app.focus == Focus::Discussion && !disc_lines.is_empty() {
            (None, Some(area), None)
        } else {
            (Some(area), None, None)
        }
    } else if !disc_lines.is_empty() && area.width >= 85 {
        let cols = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([Constraint::Percentage(62), Constraint::Percentage(38)])
            .split(area);
        let left = Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Min(5), Constraint::Length(3)])
            .split(cols[0]);
        (Some(left[0]), Some(cols[1]), Some(left[1]))
    } else if !disc_lines.is_empty() {
        let disc_h = ((disc_lines.len() as u16) + 2).min(10);
        let rows = Layout::default()
            .direction(Direction::Vertical)
            .constraints([
                Constraint::Min(5),
                Constraint::Length(disc_h),
                Constraint::Length(3),
            ])
            .split(area);
        (Some(rows[0]), Some(rows[1]), Some(rows[2]))
    } else {
        let rows = Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Min(5), Constraint::Length(3)])
            .split(area);
        (Some(rows[0]), None, Some(rows[1]))
    };

    app.layout.question_area = main_area;
    app.layout.discussion_area = disc_area;

    if let Some(m_area) = main_area {
        let title = if app.zoomed && app.focus != Focus::Discussion {
            format!(" § {section_name} [zoomed - z/Esc] ")
        } else {
            format!(" § {section_name} ")
        };
        let border = if app.focus == Focus::Question && !app.is_composing() {
            Color::Cyan
        } else {
            Color::DarkGray
        };
        let main_block = Block::default()
            .title(Line::from(Span::styled(
                title,
                Style::default()
                    .fg(Color::Cyan)
                    .add_modifier(Modifier::BOLD),
            )))
            .borders(Borders::ALL)
            .padding(Padding::new(2, 2, 1, 0))
            .border_style(Style::default().fg(border));
        let main_inner = main_block.inner(m_area);
        frame.render_widget(main_block, m_area);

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
    }

    if let Some(d_area) = disc_area {
        let disc_title = if app.zoomed && app.focus == Focus::Discussion {
            " Discussion [zoomed - z/Esc] "
        } else {
            " Discussion "
        };
        let disc_border = if app.focus == Focus::Discussion && !app.is_composing() {
            Color::Cyan
        } else {
            Color::DarkGray
        };
        let disc_block = Block::default()
            .title(disc_title)
            .borders(Borders::ALL)
            .padding(Padding::new(2, 2, 1, 0))
            .border_style(Style::default().fg(disc_border));
        let d_inner = disc_block.inner(d_area);
        frame.render_widget(disc_block, d_area);
        render_scrollable_lines(
            frame,
            d_inner,
            &mut app.discussion_scroll,
            &mut app.discussion_scroll_max,
            disc_lines,
        );
    }

    if let Some(c_area) = composer_area {
        render_composer(
            frame,
            c_area,
            app,
            " Section discussion (i type • Enter send • Tab panel • z zoom) ",
        );
    }
}
