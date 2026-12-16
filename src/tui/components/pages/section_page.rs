use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Padding};
use ratatui::Frame;

use crate::board::{QuestionBoard, QuestionStatus};
use crate::tui::app::{App, Focus};
use crate::tui::components::ui::{push_blank_if_needed, render_scrollable_body};
use crate::tui::markdown::render_markdown_with_width;

pub fn render_section_page(
    frame: &mut Frame,
    area: Rect,
    app: &mut App,
    board: &QuestionBoard,
    section_name: &str,
) {
    app.layout.question_area = Some(area);
    app.layout.answers_area = None;
    app.layout.breadcrumb_links.clear();
    app.layout.option_rows.clear();
    app.layout.answer_button = None;
    app.layout.undo_button = None;
    app.layout.answer_composer_area = None;

    let title = if app.zoomed && app.focus == Focus::Question {
        format!(" § {section_name} [zoomed - z/Esc] ")
    } else {
        format!(" § {section_name} ")
    };
    let border =
        if app.focus == Focus::Question && !app.is_composing() && !app.modal.is_discussion() {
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
    let main_inner = main_block.inner(area);
    frame.render_widget(main_block, area);

    let md_width = Some(main_inner.width.saturating_sub(1) as usize);
    let mut lines: Vec<Line<'static>> = Vec::new();
    if let Ok(sec) = board.section_of(section_name) {
        if let Some(ref preamble) = sec.preamble {
            lines.extend(render_markdown_with_width(
                preamble,
                app.show_raw_mermaid,
                md_width,
            ));
            push_blank_if_needed(&mut lines);
        }
    }

    lines.push(Line::from(Span::styled(
        "Questions",
        Style::default()
            .fg(Color::White)
            .add_modifier(Modifier::BOLD),
    )));
    for row in board.questions_in(section_name) {
        let indent = "  ".repeat(row.depth);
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
