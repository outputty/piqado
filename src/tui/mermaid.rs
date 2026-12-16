const PAD_SENTINEL: char = '\u{2420}';

/// Renders Mermaid diagrams (`flowchart`/`graph`, `sequenceDiagram`, etc.) to Unicode box-drawing
/// text via `mermaid-text`. Returns `None` on unsupported/unparseable syntax so callers fall back
/// cleanly to raw `syntect`-highlighted source.
pub fn render_mermaid(source: &str) -> Option<Vec<String>> {
    render_mermaid_with_width(source, None)
}

/// Width-aware Mermaid renderer:
/// - Prefers natural unwrapped layout so `mermaid-text` never crushes horizontal `LR` boxes into
///   mismatched heights with crooked staircase arrows (`─┐`/`▸`, `─┘`/`▸`).
/// - When a horizontal `LR`/`RL` flowchart exceeds `max_width`, switches to vertical `TD` first.
/// - Normalizes vertical flowchart node label parity (odd display width via a temporary 1-column
///   sentinel) so stacked boxes share the exact same center column and every vertical arrow (`│`,
///   `▾`) stays dead straight.
/// - Compacts consecutive duplicate vertical connector lines and centers the diagram horizontally
///   inside `max_width`.
pub fn render_mermaid_with_width(source: &str, max_width: Option<usize>) -> Option<Vec<String>> {
    let rendered = render_raw_best(source, max_width)?.replace(PAD_SENTINEL, " ");

    let raw_lines: Vec<String> = rendered
        .lines()
        .map(|l| match max_width {
            Some(limit) if limit > 0 && l.chars().count() > limit => {
                l.chars().take(limit).collect()
            }
            _ => l.to_owned(),
        })
        .collect();
    let straightened = straighten_horizontal_jogs(straighten_vertical_jogs(raw_lines));
    let compacted = compact_vertical_connectors(straightened);
    let lines = match max_width {
        Some(limit) if limit > 0 => center_diagram(compacted, limit),
        _ => compacted,
    };
    if lines.is_empty() {
        None
    } else {
        Some(lines)
    }
}

fn max_line_chars(s: &str) -> usize {
    s.lines().map(|l| l.chars().count()).max().unwrap_or(0)
}

fn render_raw_best(source: &str, max_width: Option<usize>) -> Option<String> {
    if is_vertical_flowchart(source) {
        let normalized = normalize_vertical_label_parity(source);
        return render_prefer_unwrapped(&normalized, max_width)
            .or_else(|| render_prefer_unwrapped(source, max_width));
    }

    if is_horizontal_flowchart(source) {
        // Prefer natural unwrapped LR layout; if it exceeds max_width, flip to vertical TD
        // instead of letting mermaid-text wrap individual LR labels into uneven box heights.
        if let Ok(natural) = mermaid_text::render(source) {
            let fits = max_width.is_none_or(|limit| max_line_chars(&natural) <= limit);
            if fits {
                return Some(natural);
            }
            if let Some(vertical_src) = horizontal_to_vertical(source) {
                let normalized = normalize_vertical_label_parity(&vertical_src);
                if let Some(vert) = render_prefer_unwrapped(&normalized, max_width) {
                    if max_line_chars(&vert) < max_line_chars(&natural) {
                        return Some(vert);
                    }
                }
            }
            return mermaid_text::render_with_width(source, max_width)
                .ok()
                .or(Some(natural));
        }
    }

    mermaid_text::render_with_width(source, max_width).ok()
}

fn render_prefer_unwrapped(source: &str, max_width: Option<usize>) -> Option<String> {
    if let Ok(natural) = mermaid_text::render(source) {
        if max_width.is_none_or(|limit| max_line_chars(&natural) <= limit) {
            return Some(natural);
        }
    }
    mermaid_text::render_with_width(source, max_width).ok()
}

fn is_horizontal_flowchart(source: &str) -> bool {
    let Some(first) = source.lines().find(|l| !l.trim().is_empty()) else {
        return false;
    };
    let t = first.trim_start();
    t.starts_with("flowchart LR")
        || t.starts_with("flowchart RL")
        || t.starts_with("graph LR")
        || t.starts_with("graph RL")
}

fn is_vertical_flowchart(source: &str) -> bool {
    let Some(first) = source.lines().find(|l| !l.trim().is_empty()) else {
        return false;
    };
    let t = first.trim_start();
    t.starts_with("flowchart TD")
        || t.starts_with("flowchart TB")
        || t.starts_with("flowchart BT")
        || t.starts_with("graph TD")
        || t.starts_with("graph TB")
        || t.starts_with("graph BT")
}

/// Pads even-length single-line node labels in vertical flowcharts with a 1-column non-whitespace
/// sentinel (`␠`) so every node box has an odd width and shares the exact same integer center
/// column, preventing 1-column arrow shifts (`│`/`▾`) between stacked nodes.
fn normalize_vertical_label_parity(source: &str) -> String {
    let mut out_lines = Vec::new();
    let mut saw_header = false;
    for line in source.lines() {
        let trimmed = line.trim_start();
        if !saw_header && !trimmed.is_empty() {
            saw_header = true;
            out_lines.push(line.to_owned());
            continue;
        }
        if trimmed.starts_with("subgraph ")
            || trimmed == "end"
            || trimmed.starts_with("style ")
            || trimmed.starts_with("classDef ")
            || trimmed.starts_with("class ")
            || trimmed.starts_with("%%")
        {
            out_lines.push(line.to_owned());
            continue;
        }
        out_lines.push(pad_even_node_labels(line));
    }
    out_lines.join("\n")
}

fn pad_even_node_labels(line: &str) -> String {
    const PAIRS: [(&str, &str); 7] = [
        ("[(", ")]"),
        ("([", "])"),
        ("[[", "]]"),
        ("((", "))"),
        ("[", "]"),
        ("(", ")"),
        ("{", "}"),
    ];
    let bytes = line.as_bytes();
    let mut out = String::with_capacity(line.len() + 8);
    let mut i = 0usize;
    while i < bytes.len() {
        // Node labels immediately follow an identifier char (alphanumeric or `_`).
        let prev_is_id = i > 0 && (bytes[i - 1].is_ascii_alphanumeric() || bytes[i - 1] == b'_');
        if prev_is_id {
            let rest = &line[i..];
            let mut matched = false;
            for &(open, close) in &PAIRS {
                if let Some(after_open) = rest.strip_prefix(open) {
                    if let Some(end_rel) = after_open.find(close) {
                        let inner = &after_open[..end_rel];
                        let trimmed = inner.trim();
                        let (is_quoted, content) = if trimmed.len() >= 2
                            && trimmed.starts_with('"')
                            && trimmed.ends_with('"')
                        {
                            (true, &trimmed[1..trimmed.len() - 1])
                        } else {
                            (false, trimmed)
                        };
                        out.push_str(open);
                        if !content.is_empty()
                            && !content.contains("<br")
                            && !content.contains("\\n")
                            && content.chars().count() % 2 == 0
                        {
                            if is_quoted {
                                out.push('"');
                                out.push_str(content);
                                out.push(PAD_SENTINEL);
                                out.push('"');
                            } else {
                                out.push_str(content);
                                out.push(PAD_SENTINEL);
                            }
                        } else {
                            out.push_str(inner);
                        }
                        out.push_str(close);
                        i += open.len() + end_rel + close.len();
                        matched = true;
                        break;
                    }
                }
            }
            if matched {
                continue;
            }
        }
        let Some(ch) = line[i..].chars().next() else {
            break;
        };
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

/// Replaces 1-row horizontal arrow jogs (`─┐` with `▸` directly below, or `─┘` with `▸` directly
/// above, immediately against a box wall `│`) with a straight horizontal `─▸` arrow.
fn straighten_horizontal_jogs(lines: Vec<String>) -> Vec<String> {
    let mut grid: Vec<Vec<char>> = lines.into_iter().map(|l| l.chars().collect()).collect();
    let rows = grid.len();
    for r in 0..rows {
        let len = grid[r].len();
        for c in 1..len {
            let ch = grid[r][c];
            let prev = grid[r][c - 1];
            let next_is_wall = grid[r].get(c + 1) == Some(&'│');
            if !next_is_wall || prev != '─' {
                continue;
            }
            if ch == '┐'
                && r + 1 < rows
                && grid[r + 1].get(c) == Some(&'▸')
                && grid[r + 1].get(c + 1) == Some(&'│')
                && (c == 0 || grid[r + 1].get(c - 1).copied().unwrap_or(' ') == ' ')
            {
                grid[r][c] = '▸';
                grid[r + 1][c] = ' ';
            } else if ch == '┘'
                && r > 0
                && grid[r - 1].get(c) == Some(&'▸')
                && grid[r - 1].get(c + 1) == Some(&'│')
                && (c == 0 || grid[r - 1].get(c - 1).copied().unwrap_or(' ') == ' ')
            {
                grid[r][c] = '▸';
                grid[r - 1][c] = ' ';
            }
        }
    }
    grid.into_iter()
        .map(|row| row.into_iter().collect::<String>())
        .collect()
}

/// Replaces single-cell horizontal jogs (`└┐` / `┌┘`) on standalone connector lines with a straight
/// vertical `│` aligned to the target arrowhead column below, then aligns any adjacent pure-`│`
/// connector lines so vertical arrows stay straight instead of zig-zagging by 1 column.
fn straighten_vertical_jogs(mut lines: Vec<String>) -> Vec<String> {
    let is_pure_pipe = |s: &str| {
        s.chars().any(|c| c == '│' || c == '|')
            && s.chars().all(|c| c == ' ' || c == '│' || c == '|')
    };

    for i in 0..lines.len() {
        let trimmed = lines[i].trim();
        if trimmed == "└┐" || trimmed == "┌┘" {
            let lead = lines[i].chars().take_while(|c| *c == ' ').count();
            // `└┐` shifts right to `lead + 1`; `┌┘` shifts left to `lead`.
            let target_col = if trimmed == "└┐" { lead + 1 } else { lead };
            let straight = format!("{}│", " ".repeat(target_col));
            lines[i] = straight.clone();
            // Align any immediately preceding pure-vertical pipe line to the same column.
            let mut k = i;
            while k > 0 && is_pure_pipe(&lines[k - 1]) {
                lines[k - 1] = straight.clone();
                k -= 1;
            }
        }
    }
    lines
}

/// Centers a diagram block horizontally within `max_width` after stripping any common left margin.
fn center_diagram(lines: Vec<String>, max_width: usize) -> Vec<String> {
    let min_indent = lines
        .iter()
        .filter(|l| !l.trim().is_empty())
        .map(|l| l.chars().take_while(|c| *c == ' ').count())
        .min()
        .unwrap_or(0);
    let stripped: Vec<String> = lines
        .into_iter()
        .map(|l| l.chars().skip(min_indent).collect::<String>())
        .collect();
    let widest = stripped
        .iter()
        .map(|l| l.trim_end().chars().count())
        .max()
        .unwrap_or(0);
    let pad = max_width.saturating_sub(widest) / 2;
    if pad == 0 {
        return stripped;
    }
    let prefix = " ".repeat(pad);
    stripped
        .into_iter()
        .map(|l| {
            if l.trim().is_empty() {
                String::new()
            } else {
                format!("{prefix}{l}")
            }
        })
        .collect()
}

/// Collapses runs of identical pure-vertical connector lines (containing only spaces and `│`/`|`)
/// to a single line so vertical (`TD`/`TB`) Mermaid graphs stay compact instead of vertically stretched.
fn compact_vertical_connectors(lines: Vec<String>) -> Vec<String> {
    let mut out: Vec<String> = Vec::with_capacity(lines.len());
    for line in lines {
        let is_connector = line.chars().any(|c| c == '│' || c == '|')
            && line.chars().all(|c| c == ' ' || c == '│' || c == '|');
        if is_connector && out.last().is_some_and(|prev| prev == &line) {
            continue;
        }
        out.push(line);
    }
    out
}

fn horizontal_to_vertical(source: &str) -> Option<String> {
    let mut lines = source.lines();
    let first = lines.next()?;
    let trimmed = first.trim_start();
    let rewritten = if let Some(rest) = trimmed
        .strip_prefix("flowchart LR")
        .or_else(|| trimmed.strip_prefix("flowchart RL"))
    {
        format!("flowchart TD{rest}")
    } else {
        let rest = trimmed
            .strip_prefix("graph LR")
            .or_else(|| trimmed.strip_prefix("graph RL"))?;
        format!("graph TD{rest}")
    };
    let mut out = vec![rewritten];
    out.extend(lines.map(ToOwned::to_owned));
    Some(out.join("\n"))
}
