use std::path::Path;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use piqado::board::{
    AnswerBy, AskInput, MessageFrom, QuestionBoard, QuestionOption, ThreadMessage, TicketSummary,
};
use piqado::store::BoardRecord;
use piqado::tui::app::{ActivePage, App, Focus};
use piqado::tui::render;
use ratatui::backend::TestBackend;
use ratatui::Terminal;

fn buffer_text(terminal: &Terminal<TestBackend>) -> String {
    let buf = terminal.backend().buffer();
    let mut out = String::new();
    for y in 0..buf.area.height {
        for x in 0..buf.area.width {
            out.push_str(buf[(x, y)].symbol());
        }
        out.push('\n');
    }
    out
}

fn sample_records() -> Vec<BoardRecord> {
    let mut b1 = QuestionBoard::new();
    b1.ask(AskInput {
        section: Some("Export".into()),
        preamble: Some("Exporting workspace data.".into()),
        question: "Which formats?".into(),
        description: Some("Pick output formats.\n```rust\nlet x = 42;\n```".into()),
        example: Some("const out = format(\"csv\");".into()),
        options: vec![
            QuestionOption {
                label: "CSV".into(),
                detail: Some("Plain text".into()),
                context: None,
            },
            QuestionOption {
                label: "Parquet".into(),
                detail: Some("Columnar".into()),
                context: None,
            },
            QuestionOption {
                label: "JSON".into(),
                detail: None,
                context: None,
            },
        ],
        multiple: true,
        exclusive: vec![vec!["A".into(), "B".into()]],
        ..Default::default()
    })
    .unwrap();
    b1.ask(AskInput {
        parent: Some("Q1".into()),
        question: "Include headers?".into(),
        ..Default::default()
    })
    .unwrap();
    b1.finalize("Q1a", "yes", None, AnswerBy::User).unwrap();
    b1.add_message(
        "Q1",
        ThreadMessage {
            from: MessageFrom::Agent,
            text: "Pick a delimiter?".into(),
            at: None,
            summary: Some("clarified delimiter".into()),
            summary_shape: None,
            choices: Some(vec!["Comma".into(), "Tab".into()]),
            multiple: Some(false),
            picked: None,
            images: Vec::new(),
        },
    )
    .unwrap();
    b1.write_summary(
        vec![TicketSummary {
            title: "Export engine".into(),
            url: Some("https://github.com/org/repo/issues/10".into()),
            problem: "No export".into(),
            solution: "Add CSV/JSON export".into(),
            end_state: Some("Users can export".into()),
            architecture: Some("```mermaid\nflowchart LR\n  A[CLI] --> B[Exporter]\n```".into()),
            before: Some("fn old() {}".into()),
            after: Some("fn new() {}".into()),
            language: Some("rust".into()),
        }],
        Some("Export".into()),
    );
    b1.add_steer("Keep CSV fast");

    let mut r1 = BoardRecord::fresh(Path::new("/tmp/alpha"), "alpha-1".into()).unwrap();
    r1.apply_board(&b1);

    let r2 = BoardRecord::fresh(Path::new("/tmp/beta"), "beta-2".into()).unwrap();
    vec![r1, r2]
}

#[test]
fn renders_sidebar_question_section_summary_and_narrow_autocollapse() {
    let mut app = App::new(sample_records());
    app.active_page = ActivePage::Question("Q1".into());
    // Select option A so B shows (excluded by A)
    let q1 = app
        .current_board()
        .unwrap()
        .to_board()
        .get("Q1")
        .unwrap()
        .clone();
    app.toggle_option(&q1, 0);

    // Wide render (120x35): sidebar visible with workspaces, ★ Summary, § Export, Q1, Q1a, Hide answered
    let mut term = Terminal::new(TestBackend::new(120, 35)).unwrap();
    term.draw(|f| render(f, &mut app)).unwrap();
    let txt = buffer_text(&term);
    assert!(txt.contains("alpha"));
    assert!(txt.contains("beta"));
    assert!(txt.contains("★ Summary"));
    assert!(txt.contains("§ Export"));
    assert!(txt.contains("Q1"));
    assert!(txt.contains("Q1a"));
    assert!(txt.contains("Hide answered"));
    assert!(txt.contains("Export > Q1"));
    assert!(txt.contains("(excluded by A)"));
    assert!(!txt.contains("[Answer]"));
    assert!(!txt.contains("[Undo]"));
    assert!(txt.contains("Freeform answer"));
    assert!(txt.contains("Action Log"));
    assert!(txt.contains("Send Plan (S)"));

    // Wide layout puts Action Log on the right of Answers; Discussion is hidden by default
    let wide_ans = app.layout.answers_area.unwrap();
    let wide_log = app.layout.action_log_area.unwrap();
    assert!(wide_log.x >= wide_ans.x + wide_ans.width);
    assert!(app.layout.discussion_window_area.is_none());

    // Pressing `i` opens the distinct Discussion window with dimmed backdrop; `Esc` closes it
    app.handle_key(KeyEvent::new(KeyCode::Char('i'), KeyModifiers::NONE));
    assert!(app.discussion_open);
    term.draw(|f| render(f, &mut app)).unwrap();
    let txt_disc = buffer_text(&term);
    assert!(app.layout.discussion_window_area.is_some());
    assert!(txt_disc.contains("Discussion"));
    assert!(txt_disc.contains("[Comma]"));
    assert!(txt_disc.contains("[Tab]"));
    // Background cell outside modal is dimmed
    assert!(term.backend().buffer()[(0, 0)]
        .modifier
        .contains(ratatui::style::Modifier::DIM));
    app.handle_key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
    assert!(!app.discussion_open);

    // Freeform answer field expands up to 5 content lines (height 7) on Shift+Enter, then caps
    app.handle_key(KeyEvent::new(KeyCode::Char('n'), KeyModifiers::NONE));
    for _ in 0..7 {
        app.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::SHIFT));
    }
    assert_eq!(app.composer_height_for(&app.answer_draft_key()), 7);
    app.handle_key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));

    // Tab rotates through active panels and `z` zooms ActionLog full screen
    assert_eq!(app.focus, Focus::Answers);
    app.handle_key(KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE));
    assert_eq!(app.focus, Focus::ActionLog);
    app.handle_key(KeyEvent::new(KeyCode::Char('z'), KeyModifiers::NONE));
    assert!(app.zoomed);
    term.draw(|f| render(f, &mut app)).unwrap();
    assert_eq!(app.layout.action_log_area.unwrap().width, 120);
    assert!(app.layout.question_area.is_none());
    app.handle_key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
    assert!(!app.zoomed);

    // Pressing `y` copies active container contents cleanly without box-drawing borders
    app.focus = Focus::Question;
    term.draw(|f| render(f, &mut app)).unwrap();
    let copy_act = app.handle_key(KeyEvent::new(KeyCode::Char('y'), KeyModifiers::NONE));
    match copy_act {
        Some(piqado::tui::app::TuiAction::CopyText(copied)) => {
            assert!(copied.contains("Q1: Which formats?"));
            assert!(!copied.contains('│'));
            assert!(!copied.contains('┌'));
        }
        other => panic!("expected CopyText, got {other:?}"),
    }

    // Hide answered hides Q1a (which is final)
    app.hide_answered = true;
    term.draw(|f| render(f, &mut app)).unwrap();
    let txt_hidden = buffer_text(&term);
    assert!(!txt_hidden.contains("Q1a"));

    // Narrow render (< 80 cols) auto-collapses sidebar and moves Action Log below Answers
    let mut narrow = Terminal::new(TestBackend::new(60, 25)).unwrap();
    narrow.draw(|f| render(f, &mut app)).unwrap();
    let txt_narrow = buffer_text(&narrow);
    assert!(!txt_narrow.contains("Hide answered"));
    assert!(txt_narrow.contains("Export > Q1"));
    let narrow_ans = app.layout.answers_area.unwrap();
    let narrow_log = app.layout.action_log_area.unwrap();
    assert!(narrow_log.y >= narrow_ans.y + narrow_ans.height);

    // Section page
    app.active_page = ActivePage::Section("Export".into());
    term.draw(|f| render(f, &mut app)).unwrap();
    let txt_sec = buffer_text(&term);
    assert!(txt_sec.contains("§ Export"));
    assert!(txt_sec.contains("Exporting workspace data."));

    // Summary page
    app.active_page = ActivePage::Summary;
    term.draw(|f| render(f, &mut app)).unwrap();
    let txt_sum = buffer_text(&term);
    assert!(txt_sum.contains("★ Summary"));
    assert!(txt_sum.contains("Export engine"));
    assert!(txt_sum.contains("Before:"));
    assert!(txt_sum.contains("After:"));
    // Steering messages appear when opening the Discussion window on Summary
    app.handle_key(KeyEvent::new(KeyCode::Char('i'), KeyModifiers::NONE));
    term.draw(|f| render(f, &mut app)).unwrap();
    let txt_sum_disc = buffer_text(&term);
    assert!(txt_sum_disc.contains("Keep CSV fast"));
}
