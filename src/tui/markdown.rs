use std::sync::OnceLock;

use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use syntect::easy::HighlightLines;
use syntect::highlighting::{Theme, ThemeSet};
use syntect::parsing::SyntaxSet;
use syntect::util::LinesWithEndings;

use crate::tui::mermaid::render_mermaid;

fn syntax_set() -> &'static SyntaxSet {
    static SS: OnceLock<SyntaxSet> = OnceLock::new();
    SS.get_or_init(SyntaxSet::load_defaults_newlines)
}

fn theme() -> &'static Theme {
    static THEME: OnceLock<Theme> = OnceLock::new();
    THEME.get_or_init(|| {
        let ts = ThemeSet::load_defaults();
        ts.themes
            .get("base16-ocean.dark")
            .or_else(|| ts.themes.values().next())
            .expect("syntect has default themes")
            .clone()
    })
}

/// Highlights `code` using `syntect` for `lang`, returning styled `ratatui::text::Line`s.
pub fn highlight_code(code: &str, lang: Option<&str>) -> Vec<Line<'static>> {
    let ss = syntax_set();
    let syntax = lang
        .and_then(|l| ss.find_syntax_by_token(l))
        .unwrap_or_else(|| ss.find_syntax_plain_text());
    let mut h = HighlightLines::new(syntax, theme());

    let mut out = Vec::new();
    for line in LinesWithEndings::from(code) {
        let ranges = h.highlight_line(line, ss).unwrap_or_default();
        let spans: Vec<Span<'static>> = ranges
            .into_iter()
            .map(|(style, text)| {
                let fg = Color::Rgb(style.foreground.r, style.foreground.g, style.foreground.b);
                Span::styled(
                    text.trim_end_matches('\n').to_string(),
                    Style::default().fg(fg),
                )
            })
            .collect();
        out.push(Line::from(spans));
    }
    if out.is_empty() {
        out.push(Line::from(""));
    }
    out
}

/// Renders markdown (headings, bullets, fenced code blocks with `syntect`, and Mermaid diagrams)
/// into `ratatui::text::Line`s.
pub fn render_markdown(md: &str, show_raw_mermaid: bool) -> Vec<Line<'static>> {
    let mut lines = Vec::new();
    let mut in_fence = false;
    let mut fence_lang = String::new();
    let mut fence_buf = String::new();

    for raw_line in md.lines() {
        let trimmed = raw_line.trim_start();
        if !in_fence && trimmed.starts_with("```") {
            in_fence = true;
            fence_lang = trimmed.trim_start_matches('`').trim().to_string();
            fence_buf.clear();
            continue;
        }
        if in_fence && trimmed.starts_with("```") {
            in_fence = false;
            if fence_lang == "mermaid" && !show_raw_mermaid {
                if let Some(diagram) = render_mermaid(&fence_buf) {
                    for dline in diagram {
                        lines.push(Line::from(Span::styled(
                            dline,
                            Style::default().fg(Color::Cyan),
                        )));
                    }
                    fence_buf.clear();
                    fence_lang.clear();
                    continue;
                }
            }
            let lang_opt = if fence_lang.is_empty() {
                None
            } else {
                Some(fence_lang.as_str())
            };
            lines.extend(highlight_code(&fence_buf, lang_opt));
            fence_buf.clear();
            fence_lang.clear();
            continue;
        }
        if in_fence {
            fence_buf.push_str(raw_line);
            fence_buf.push('\n');
            continue;
        }

        if let Some(h) = trimmed.strip_prefix("### ") {
            lines.push(Line::from(Span::styled(
                h.to_string(),
                Style::default()
                    .fg(Color::Yellow)
                    .add_modifier(Modifier::BOLD),
            )));
        } else if let Some(h) = trimmed.strip_prefix("## ") {
            lines.push(Line::from(Span::styled(
                h.to_string(),
                Style::default()
                    .fg(Color::Cyan)
                    .add_modifier(Modifier::BOLD),
            )));
        } else if let Some(h) = trimmed.strip_prefix("# ") {
            lines.push(Line::from(Span::styled(
                h.to_string(),
                Style::default()
                    .fg(Color::White)
                    .add_modifier(Modifier::BOLD),
            )));
        } else if let Some(q) = trimmed.strip_prefix("> ") {
            lines.push(Line::from(vec![
                Span::styled("│ ", Style::default().fg(Color::DarkGray)),
                Span::styled(q.to_string(), Style::default().fg(Color::Gray)),
            ]));
        } else {
            lines.push(Line::from(raw_line.to_string()));
        }
    }

    if in_fence && !fence_buf.is_empty() {
        lines.extend(highlight_code(&fence_buf, Some(fence_lang.as_str())));
    }

    lines
}
