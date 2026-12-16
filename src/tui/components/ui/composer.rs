use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::widgets::{Block, Borders};
use ratatui::Frame;

use crate::tui::app::App;

pub fn render_composer(
    frame: &mut Frame,
    area: Rect,
    app: &mut App,
    draft_key: &str,
    base_title: &str,
    active: bool,
) {
    app.layout.composer_area = Some(area);
    let img_pills: String = app
        .images_for(draft_key)
        .iter()
        .map(|i| format!("[img: {}]", i.filename()))
        .collect::<Vec<_>>()
        .join(" ");
    let title = if img_pills.is_empty() {
        format!(" {base_title} ")
    } else {
        format!(" {base_title} {img_pills} ")
    };
    let block = Block::default()
        .title(title)
        .borders(Borders::ALL)
        .border_style(if active {
            Style::default().fg(Color::Yellow)
        } else {
            Style::default().fg(Color::DarkGray)
        });
    let cursor_style = if active {
        Style::default().add_modifier(Modifier::REVERSED)
    } else {
        Style::default()
    };
    let ta = app.textarea_mut_for(draft_key);
    ta.set_block(block);
    ta.set_cursor_style(cursor_style);
    frame.render_widget(&*ta, area);
}
