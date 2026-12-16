use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::Line;
use ratatui::widgets::{Paragraph, Scrollbar, ScrollbarOrientation, ScrollbarState, Wrap};
use ratatui::Frame;

use crate::tui::app::App;

/// Shared scrollable body renderer with clamped offset and automatic scrollbar.
pub fn render_scrollable_body(
    frame: &mut Frame,
    area: Rect,
    app: &mut App,
    lines: Vec<Line<'static>>,
) {
    render_scrollable_lines(
        frame,
        area,
        &mut app.scroll_offset,
        &mut app.scroll_max,
        lines,
    );
}

pub fn wrapped_line_rows(line: &Line<'_>, width: usize) -> usize {
    line.width().max(1).div_ceil(width.max(1))
}

pub fn render_scrollable_lines(
    frame: &mut Frame,
    area: Rect,
    offset: &mut u16,
    max: &mut u16,
    lines: Vec<Line<'static>>,
) {
    let w = area.width.max(1) as usize;
    let total_lines: u16 = lines.iter().map(|l| wrapped_line_rows(l, w)).sum::<usize>() as u16;
    *max = total_lines.saturating_sub(area.height);
    *offset = (*offset).min(*max);

    frame.render_widget(
        Paragraph::new(lines)
            .wrap(Wrap { trim: false })
            .scroll((*offset, 0)),
        area,
    );

    if *max > 0 {
        let mut sb_state = ScrollbarState::new(*max as usize).position(*offset as usize);
        frame.render_stateful_widget(
            Scrollbar::new(ScrollbarOrientation::VerticalRight)
                .begin_symbol(None)
                .end_symbol(None)
                .track_symbol(Some("│"))
                .thumb_symbol("┃")
                .track_style(
                    Style::default()
                        .fg(Color::DarkGray)
                        .add_modifier(Modifier::DIM),
                )
                .thumb_style(Style::default().fg(Color::DarkGray)),
            area,
            &mut sb_state,
        );
    }
}
