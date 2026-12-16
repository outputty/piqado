use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use piqado::tui::app::App;
use piqado::tui::markdown::render_markdown;
use piqado::tui::mermaid::{render_mermaid, render_mermaid_with_width};

#[test]
fn renders_flowchart_and_sequence_diagram_and_toggles_raw_on_m_and_fallbacks_cleanly() {
    let flow = "flowchart LR\n  A[Client] --> B[Daemon]";
    let rendered_flow = render_mermaid(flow).expect("flowchart should render");
    let joined_flow = rendered_flow.join("\n");
    assert!(joined_flow.contains("┌"));
    assert!(joined_flow.contains("Client"));
    assert!(joined_flow.contains("Daemon"));
    assert!(
        joined_flow.contains('▸')
            || joined_flow.contains('►')
            || joined_flow.contains('▶')
            || joined_flow.contains('>'),
        "expected arrow glyph in rendered flowchart:\n{joined_flow}"
    );

    let seq = "sequenceDiagram\n  participant TUI\n  participant Daemon\n  TUI->>Daemon: POST /rpc";
    let rendered_seq = render_mermaid(seq).expect("sequenceDiagram should render");
    let joined_seq = rendered_seq.join("\n");
    assert!(joined_seq.contains("TUI"));
    assert!(joined_seq.contains("Daemon"));
    assert!(joined_seq.contains("POST /rpc"));

    // Unsupported diagram syntax falls back to None (raw highlighted source)
    let unsupported = "unsupportedDiagramType\n  foo -> bar";
    assert!(render_mermaid(unsupported).is_none());

    let md = format!("```mermaid\n{flow}\n```");
    let lines_diagram = render_markdown(&md, false);
    let text_diagram: String = lines_diagram
        .iter()
        .map(|l| l.to_string())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(text_diagram.contains("┌"));

    // Pressing `m` in App toggles show_raw_mermaid
    let mut app = App::new(Vec::new());
    assert!(!app.show_raw_mermaid);
    app.handle_key(KeyEvent::new(KeyCode::Char('m'), KeyModifiers::NONE));
    assert!(app.show_raw_mermaid);

    let lines_raw = render_markdown(&md, app.show_raw_mermaid);
    let text_raw: String = lines_raw
        .iter()
        .map(|l| l.to_string())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(text_raw.contains("flowchart LR"));
    assert!(!text_raw.contains("┌"));

    // Wide horizontal flowchart automatically adapts to fit within max_width without wrapping
    let wide = "flowchart LR\n  A[Axum Daemon] --> B[BoardStore] --> C[Diesel 2.4 ORM] --> D[(piqado.db WAL)]";
    let fitted = render_mermaid_with_width(wide, Some(50)).expect("wide flowchart should render");
    for line in &fitted {
        assert!(
            line.chars().count() <= 50,
            "mermaid line exceeded 50 chars ({}): {line}",
            line.chars().count()
        );
    }
    let joined_fitted = fitted.join("\n");
    assert!(joined_fitted.contains("Axum Daemon"));
    assert!(joined_fitted.contains("piqado.db WAL"));
    // Straight vertical arrows: no 1-cell horizontal jogs (`└┐` / `┌┘`) between boxes
    assert!(
        !joined_fitted.contains("└┐") && !joined_fitted.contains("┌┘"),
        "expected straight vertical arrows without jogs:\n{joined_fitted}"
    );
    // Centered within max_width (50): non-empty lines have leading left margin > 0
    let min_left_pad = fitted
        .iter()
        .filter(|l| !l.trim().is_empty())
        .map(|l| l.chars().take_while(|c| *c == ' ').count())
        .min()
        .unwrap_or(0);
    assert!(
        min_left_pad >= 10,
        "expected centered diagram inside 50 cols, got left pad {min_left_pad}:\n{joined_fitted}"
    );

    // Vertical TD flowchart collapses stretched vertical connector runs to 1 line per gap
    let vertical = "flowchart TD\n  A[Crossterm Key] --> B[InputMode] --> C[TuiAction] --> D[Async RPC Task] --> E[mpsc AppEvent]";
    let rendered_vert = render_mermaid_with_width(vertical, Some(70)).unwrap();
    let joined_vert = rendered_vert.join("\n");
    for pair in rendered_vert.windows(2) {
        let is_pipe = |s: &str| {
            s.chars().any(|c| c == '│' || c == '|')
                && s.chars().all(|c| c == ' ' || c == '│' || c == '|')
        };
        assert!(
            !(is_pipe(&pair[0]) && pair[0] == pair[1]),
            "consecutive duplicate vertical connector lines should be collapsed:\n{joined_vert}"
        );
    }
    // Every standalone vertical pipe (`│`) and downward arrowhead (`▾`) must be on the exact same column
    let mut arrow_cols = Vec::new();
    for line in &rendered_vert {
        if line.trim() == "│" {
            arrow_cols.push(line.chars().position(|c| c == '│').unwrap());
        } else if let Some(col) = line.chars().position(|c| c == '▾') {
            arrow_cols.push(col);
        }
    }
    assert!(
        arrow_cols.len() >= 8 && arrow_cols.iter().all(|&c| c == arrow_cols[0]),
        "all vertical arrows/arrowheads should align on one column, got {arrow_cols:?}:\n{joined_vert}"
    );

    // Wide horizontal flowchart at medium width (65) flips cleanly to straight vertical TD instead of
    // wrapping labels into mismatched box heights with crooked `│─┐`/`│─┘` arrows.
    let med = render_mermaid_with_width(wide, Some(65)).unwrap();
    let joined_med = med.join("\n");
    assert!(
        !joined_med.contains("│─┐") && !joined_med.contains("│─┘"),
        "expected straight arrows at width 65:\n{joined_med}"
    );
    let mut med_arrow_cols = Vec::new();
    for line in &med {
        if line.trim() == "│" {
            med_arrow_cols.push(line.chars().position(|c| c == '│').unwrap());
        } else if let Some(col) = line.chars().position(|c| c == '▾') {
            med_arrow_cols.push(col);
        }
    }
    assert!(
        med_arrow_cols.len() >= 6 && med_arrow_cols.iter().all(|&c| c == med_arrow_cols[0]),
        "all vertical arrows at width 65 should align on one column, got {med_arrow_cols:?}:\n{joined_med}"
    );

    // Wide horizontal flowchart at generous width (100) stays horizontal with straight arrows
    let roomy = render_mermaid_with_width(wide, Some(100)).unwrap();
    let joined_roomy = roomy.join("\n");
    assert!(
        !joined_roomy.contains("─┐│") && !joined_roomy.contains("─┘│"),
        "expected straight horizontal arrows at width 100:\n{joined_roomy}"
    );
    assert!(
        joined_roomy.contains("│ Diesel 2.4 ORM │────▸│"),
        "expected straight horizontal arrow into cylinder at width 100:\n{joined_roomy}"
    );
}
