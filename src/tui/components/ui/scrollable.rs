use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::Line;
use ratatui::widgets::{Paragraph, Scrollbar, ScrollbarOrientation, ScrollbarState, Wrap};
use ratatui::Frame;

use crate::tui::app::App;

/// Reusable vertical scroll state (analogous to Ratatui's `ListState` / `ScrollbarState`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ScrollState {
    pub offset: u16,
    pub max: u16,
}

impl ScrollState {
    pub fn scroll_by(&mut self, delta: isize) {
        let next = (self.offset as isize + delta).clamp(0, self.max as isize);
        self.offset = next as u16;
    }

    pub fn set_max(&mut self, max: u16) {
        self.max = max;
        self.offset = self.offset.min(self.max);
    }

    pub fn reset(&mut self) {
        self.offset = 0;
        self.max = 0;
    }
}

/// Shared scrollable body renderer with clamped offset and automatic scrollbar.
pub fn render_scrollable_body(
    frame: &mut Frame,
    area: Rect,
    app: &mut App,
    lines: Vec<Line<'static>>,
) {
    let mut scroll = app.page_scroll();
    render_scrollable(frame, area, &mut scroll, lines);
    app.set_page_scroll(scroll);
}

pub fn wrapped_line_rows(line: &Line<'_>, width: usize) -> usize {
    line.width().max(1).div_ceil(width.max(1))
}

pub fn render_scrollable(
    frame: &mut Frame,
    area: Rect,
    state: &mut ScrollState,
    lines: Vec<Line<'static>>,
) {
    render_scrollable_lines(frame, area, &mut state.offset, &mut state.max, lines);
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
