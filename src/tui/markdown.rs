use std::collections::hash_map::DefaultHasher;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::sync::{Mutex, OnceLock};

use ratatui::style::{Color, Style};
use ratatui::text::{Line, Span};
use syntect::easy::HighlightLines;
use syntect::highlighting::{Theme, ThemeSet};
use syntect::parsing::SyntaxSet;
use syntect::util::LinesWithEndings;

use crate::tui::mermaid::render_mermaid_with_width;

type MarkdownCacheKey = (u64, Option<usize>, bool);

const MARKDOWN_CACHE_CAPACITY: usize = 256;

fn markdown_cache() -> &'static Mutex<HashMap<MarkdownCacheKey, Vec<Line<'static>>>> {
    static CACHE: OnceLock<Mutex<HashMap<MarkdownCacheKey, Vec<Line<'static>>>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn cache_key(md: &str, show_raw_mermaid: bool, max_width: Option<usize>) -> MarkdownCacheKey {
    let mut h = DefaultHasher::new();
    md.hash(&mut h);
    (h.finish(), max_width, show_raw_mermaid)
}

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
        let mut spans: Vec<Span<'static>> = vec![Span::raw("  ")];
        spans.extend(ranges.into_iter().map(|(style, text)| {
            let fg = Color::Rgb(style.foreground.r, style.foreground.g, style.foreground.b);
            Span::styled(
                text.trim_end_matches('\n').to_string(),
                Style::default().fg(fg),
            )
        }));
        out.push(Line::from(spans));
    }
    if out.is_empty() {
        out.push(Line::from(""));
    }
    out
}

/// Renders markdown via `tui-markdown`, with `mermaid-text` for Mermaid fences and `syntect`
/// for syntax-highlighted code blocks.
pub fn render_markdown(md: &str, show_raw_mermaid: bool) -> Vec<Line<'static>> {
    render_markdown_with_width(md, show_raw_mermaid, None)
}

/// Width-aware markdown renderer so Mermaid diagrams fit inside the target container without wrapping.
/// Results are memoized by `(content_hash, max_width, show_raw_mermaid)` so unchanged frames skip
/// re-parsing Markdown, `syntect` syntax highlighting, and `mermaid-text` layout.
pub fn render_markdown_with_width(
    md: &str,
    show_raw_mermaid: bool,
    max_width: Option<usize>,
) -> Vec<Line<'static>> {
    let key = cache_key(md, show_raw_mermaid, max_width);
    if let Ok(cache) = markdown_cache().lock() {
        if let Some(hit) = cache.get(&key) {
            return hit.clone();
        }
    }
    let lines = render_markdown_uncached(md, show_raw_mermaid, max_width);
    if let Ok(mut cache) = markdown_cache().lock() {
        if cache.len() >= MARKDOWN_CACHE_CAPACITY {
            cache.clear();
        }
        cache.insert(key, lines.clone());
    }
    lines
}

fn render_markdown_uncached(
    md: &str,
    show_raw_mermaid: bool,
    max_width: Option<usize>,
) -> Vec<Line<'static>> {
    let mut lines = Vec::new();
    let mut prose = String::new();
    let mut in_fence = false;
    let mut fence_lang = String::new();
    let mut fence_buf = String::new();

    let flush_prose = |prose: &mut String, lines: &mut Vec<Line<'static>>| {
        if !prose.is_empty() {
            let text = tui_markdown::from_str(prose);
            for line in text.lines {
                let spans: Vec<Span<'static>> = line
                    .spans
                    .into_iter()
                    .map(|s| Span::styled(s.content.into_owned(), s.style))
                    .collect();
                lines.push(Line::from(spans).style(line.style));
            }
            prose.clear();
        }
    };

    for raw_line in md.lines() {
        let trimmed = raw_line.trim_start();
        if !in_fence && trimmed.starts_with("```") {
            flush_prose(&mut prose, &mut lines);
            in_fence = true;
            fence_lang = trimmed.trim_start_matches('`').trim().to_string();
            fence_buf.clear();
            continue;
        }
        if in_fence && trimmed.starts_with("```") {
            in_fence = false;
            let needs_top_pad = lines
                .last()
                .is_some_and(|l| !l.spans.is_empty() && !l.to_string().trim().is_empty());
            if fence_lang == "mermaid" && !show_raw_mermaid {
                let diagram_w = max_width.map(|w| w.saturating_sub(2).max(1));
                if let Some(diagram) = render_mermaid_with_width(&fence_buf, diagram_w) {
                    if needs_top_pad {
                        lines.push(Line::from(""));
                    }
                    lines.extend(diagram.into_iter().map(|l| {
                        Line::from(Span::styled(
                            format!(" {l}"),
                            Style::default().fg(Color::Cyan),
                        ))
                    }));
                    lines.push(Line::from(""));
                    fence_buf.clear();
                    fence_lang.clear();
                    continue;
                }
            }
            if needs_top_pad {
                lines.push(Line::from(""));
            }
            let lang_opt = (!fence_lang.is_empty()).then_some(fence_lang.as_str());
            lines.extend(highlight_code(&fence_buf, lang_opt));
            lines.push(Line::from(""));
            fence_buf.clear();
            fence_lang.clear();
            continue;
        }
        if in_fence {
            fence_buf.push_str(raw_line);
            fence_buf.push('\n');
        } else {
            prose.push_str(raw_line);
            prose.push('\n');
        }
    }

    flush_prose(&mut prose, &mut lines);
    if in_fence && !fence_buf.is_empty() {
        lines.extend(highlight_code(&fence_buf, Some(fence_lang.as_str())));
    }
    lines
}
