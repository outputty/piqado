use std::collections::HashMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FlowDir {
    Lr,
    Td,
}

#[derive(Debug, Clone)]
struct FlowEdge {
    from: String,
    to: String,
    label: Option<String>,
}

#[derive(Debug, Clone)]
struct SeqMsg {
    from: String,
    to: String,
    label: String,
    dashed: bool,
}

/// Renders simple `flowchart` (`graph`) and `sequenceDiagram` Mermaid blocks into Unicode box art.
/// Returns `None` for unsupported diagram types or empty/unparseable blocks so the caller can
/// fall back to raw `syntect`-highlighted Mermaid source.
pub fn render_mermaid(source: &str) -> Option<Vec<String>> {
    let lines: Vec<&str> = source
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with("%%"))
        .collect();
    let first = *lines.first()?;

    if first.starts_with("flowchart") || first.starts_with("graph") {
        let dir = if first.contains("LR") || first.contains("RL") {
            FlowDir::Lr
        } else {
            FlowDir::Td
        };
        render_flowchart(&lines[1..], dir)
    } else if first.starts_with("sequenceDiagram") {
        render_sequence(&lines[1..])
    } else {
        None
    }
}

fn render_flowchart(lines: &[&str], dir: FlowDir) -> Option<Vec<String>> {
    let mut labels: HashMap<String, String> = HashMap::new();
    let mut order: Vec<String> = Vec::new();
    let mut edges: Vec<FlowEdge> = Vec::new();

    for &line in lines {
        if line.starts_with("subgraph") || line == "end" || line.starts_with("classDef") {
            continue;
        }
        if let Some((lhs, arrow_label, rhs)) = split_flow_edge(line) {
            let (from_id, from_lbl) = parse_node(lhs);
            let (to_id, to_lbl) = parse_node(rhs);
            if from_id.is_empty() || to_id.is_empty() {
                continue;
            }
            register_node(&mut labels, &mut order, &from_id, from_lbl);
            register_node(&mut labels, &mut order, &to_id, to_lbl);
            edges.push(FlowEdge {
                from: from_id,
                to: to_id,
                label: arrow_label,
            });
        } else {
            let (id, lbl) = parse_node(line);
            if !id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
                register_node(&mut labels, &mut order, &id, lbl);
            }
        }
    }

    if order.is_empty() {
        return None;
    }

    let mut out = Vec::new();
    if edges.is_empty() {
        for id in &order {
            let text = labels.get(id).map(String::as_str).unwrap_or(id);
            out.extend(draw_box(text));
        }
        return Some(out);
    }

    match dir {
        FlowDir::Lr => {
            for edge in &edges {
                let from_txt = labels
                    .get(&edge.from)
                    .map(String::as_str)
                    .unwrap_or(&edge.from);
                let to_txt = labels.get(&edge.to).map(String::as_str).unwrap_or(&edge.to);
                let b1 = draw_box(from_txt);
                let b2 = draw_box(to_txt);
                let arrow_mid = match &edge.label {
                    Some(lbl) => format!(" ─[{lbl}]─▶ "),
                    None => " ───▶ ".to_string(),
                };
                let pad = " ".repeat(arrow_mid.chars().count());
                out.push(format!("{}{pad}{}", b1[0], b2[0]));
                out.push(format!("{}{arrow_mid}{}", b1[1], b2[1]));
                out.push(format!("{}{pad}{}", b1[2], b2[2]));
            }
        }
        FlowDir::Td => {
            // Render linear chain or edge-by-edge top-down boxes
            for (i, edge) in edges.iter().enumerate() {
                let from_txt = labels
                    .get(&edge.from)
                    .map(String::as_str)
                    .unwrap_or(&edge.from);
                let to_txt = labels.get(&edge.to).map(String::as_str).unwrap_or(&edge.to);
                if i == 0 || edges[i - 1].to != edge.from {
                    out.extend(draw_box(from_txt));
                }
                let mid = (from_txt.chars().count() + 4) / 2;
                let indent = " ".repeat(mid);
                match &edge.label {
                    Some(lbl) => out.push(format!("{indent}│ ({lbl})")),
                    None => out.push(format!("{indent}│")),
                }
                out.push(format!("{indent}▼"));
                out.extend(draw_box(to_txt));
            }
        }
    }

    Some(out)
}

fn draw_box(text: &str) -> [String; 3] {
    let w = text.chars().count() + 2;
    let bar = "─".repeat(w);
    [
        format!("┌{bar}┐"),
        format!("│ {text} │"),
        format!("└{bar}┘"),
    ]
}

fn register_node(
    labels: &mut HashMap<String, String>,
    order: &mut Vec<String>,
    id: &str,
    lbl: Option<String>,
) {
    if !order.iter().any(|x| x == id) {
        order.push(id.to_string());
    }
    if let Some(l) = lbl {
        labels.insert(id.to_string(), l);
    } else {
        labels
            .entry(id.to_string())
            .or_insert_with(|| id.to_string());
    }
}

fn parse_node(raw: &str) -> (String, Option<String>) {
    let s = raw.trim().trim_end_matches(';');
    for (open, close) in [('[', ']'), ('(', ')'), ('{', '}')] {
        if let Some(idx) = s.find(open) {
            if let Some(end) = s.rfind(close) {
                if end > idx {
                    let id = s[..idx].trim().to_string();
                    let inner = s[idx + 1..end].trim().trim_matches('"').to_string();
                    return (id, Some(inner));
                }
            }
        }
    }
    (s.to_string(), None)
}

fn split_flow_edge(line: &str) -> Option<(&str, Option<String>, &str)> {
    for arrow in ["-->", "-.->", "==>", "---"] {
        if let Some(pos) = line.find(arrow) {
            let lhs = line[..pos].trim();
            let rest = line[pos + arrow.len()..].trim();
            if let Some(stripped) = rest.strip_prefix('|') {
                if let Some(end_pipe) = stripped.find('|') {
                    let lbl = stripped[..end_pipe].trim().to_string();
                    let rhs = stripped[end_pipe + 1..].trim();
                    return Some((lhs, Some(lbl), rhs));
                }
            }
            return Some((lhs, None, rest));
        }
    }
    None
}

fn render_sequence(lines: &[&str]) -> Option<Vec<String>> {
    let mut participants: Vec<String> = Vec::new();
    let mut messages: Vec<SeqMsg> = Vec::new();

    for &line in lines {
        if let Some(rest) = line
            .strip_prefix("participant ")
            .or_else(|| line.strip_prefix("actor "))
        {
            let name = rest.split(" as ").next().unwrap_or(rest).trim().to_string();
            if !name.is_empty() && !participants.contains(&name) {
                participants.push(name);
            }
            continue;
        }
        if let Some((from, to, label, dashed)) = parse_seq_msg(line) {
            if !participants.contains(&from) {
                participants.push(from.clone());
            }
            if !participants.contains(&to) {
                participants.push(to.clone());
            }
            messages.push(SeqMsg {
                from,
                to,
                label,
                dashed,
            });
        }
    }

    if participants.is_empty() || messages.is_empty() {
        return None;
    }

    let col_w = participants
        .iter()
        .map(|p| p.chars().count() + 4)
        .max()
        .unwrap_or(10)
        .max(14);

    let mut out = Vec::new();
    let mut top = String::new();
    let mut mid = String::new();
    let mut bot = String::new();
    for p in &participants {
        let b = draw_box(p);
        let pad = col_w.saturating_sub(b[0].chars().count()) + 2;
        let sp = " ".repeat(pad);
        top.push_str(&b[0]);
        top.push_str(&sp);
        mid.push_str(&b[1]);
        mid.push_str(&sp);
        bot.push_str(&b[2]);
        bot.push_str(&sp);
    }
    out.push(top.trim_end().to_string());
    out.push(mid.trim_end().to_string());
    out.push(bot.trim_end().to_string());

    for msg in &messages {
        let arrow = if msg.dashed { "--▶" } else { "──▶" };
        out.push(format!("  {} {arrow} {}: {}", msg.from, msg.to, msg.label));
    }

    Some(out)
}

fn parse_seq_msg(line: &str) -> Option<(String, String, String, bool)> {
    for (arrow, dashed) in [("-->>", true), ("->>", false), ("-->", true), ("->", false)] {
        if let Some(pos) = line.find(arrow) {
            let from = line[..pos].trim().to_string();
            let rest = &line[pos + arrow.len()..];
            let (to, label) = match rest.find(':') {
                Some(colon) => (
                    rest[..colon].trim().to_string(),
                    rest[colon + 1..].trim().to_string(),
                ),
                None => (rest.trim().to_string(), String::new()),
            };
            if !from.is_empty() && !to.is_empty() {
                return Some((from, to, label, dashed));
            }
        }
    }
    None
}
