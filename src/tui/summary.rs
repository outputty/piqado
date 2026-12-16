use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Padding};
use ratatui::Frame;

use crate::board::{MessageFrom, QuestionBoard};
use crate::tui::app::{App, Focus};
use crate::tui::markdown::{highlight_code, render_markdown};
use crate::tui::{render_composer, render_scrollable_body, render_scrollable_lines};

pub fn render_summary_page(frame: &mut Frame, area: Rect, app: &mut App, board: &QuestionBoard) {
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
            let img_tag = if msg.images.is_empty() {
                String::new()
            } else {
                let names: Vec<String> = msg
                    .images
                    .iter()
                    .map(|i| format!("[img: {}]", i.filename()))
                    .collect();
                format!(" {}", names.join(" "))
            };
            disc_lines.push(Line::from(format!("  {who}: {}{img_tag}", msg.text)));
        }
    }
    if disc_lines.is_empty() {
        disc_lines.push(Line::from(Span::styled(
            "No messages yet. Press i or drop an image to steer.",
            Style::default().fg(Color::DarkGray),
        )));
    }

    let (main_area, disc_area) = if app.zoomed {
        if app.focus == Focus::Discussion {
            (None, Some(area))
        } else {
            (Some(area), None)
        }
    } else if area.width >= 85 {
        let cols = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([Constraint::Percentage(62), Constraint::Percentage(38)])
            .split(area);
        (Some(cols[0]), Some(cols[1]))
    } else {
        let disc_h = ((disc_lines.len() as u16) + 6).clamp(7, 12);
        let rows = Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Min(5), Constraint::Length(disc_h)])
            .split(area);
        (Some(rows[0]), Some(rows[1]))
    };

    app.layout.question_area = main_area;
    app.layout.discussion_area = disc_area;

    if let Some(m_area) = main_area {
        let summary = board.get_summary();
        let meta = match (&summary.after, &summary.at) {
            (Some(after), Some(at)) => format!(" (updated after {after} at {at})"),
            (None, Some(at)) => format!(" (updated at {at})"),
            _ => String::new(),
        };
        let zoom_suffix = if app.zoomed && app.focus != Focus::Discussion {
            " [zoomed - z/Esc] "
        } else {
            " "
        };
        let border = if app.focus == Focus::Question && !app.is_composing() {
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
        let main_inner = main_block.inner(m_area);
        frame.render_widget(main_block, m_area);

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
    }

    if let Some(d_area) = disc_area {
        let disc_title = if app.zoomed && app.focus == Focus::Discussion {
            " Discussion [zoomed - z/Esc] "
        } else {
            " Discussion "
        };
        let disc_border = if app.focus == Focus::Discussion {
            Color::Cyan
        } else {
            Color::DarkGray
        };
        let disc_block = Block::default()
            .title(disc_title)
            .borders(Borders::ALL)
            .padding(Padding::new(1, 1, 1, 0))
            .border_style(Style::default().fg(disc_border));
        let d_inner = disc_block.inner(d_area);
        frame.render_widget(disc_block, d_area);

        let input_h = app.composer_height();
        let d_chunks = Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Min(2), Constraint::Length(input_h)])
            .split(d_inner);
        render_scrollable_lines(
            frame,
            d_chunks[0],
            &mut app.discussion_scroll,
            &mut app.discussion_scroll_max,
            disc_lines,
        );
        render_composer(frame, d_chunks[1], app, "Steer or drop image");
    }
}
