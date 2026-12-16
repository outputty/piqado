use piqado::board::{
    AnswerBy, AskInput, BoardError, DeliveryStatus, MessageFrom, QuestionBoard, QuestionOption,
    QuestionStatus, Revision, ThreadMessage, WaitsFor, DEFAULT_SECTION, MAX_DEPTH,
};

fn opt(label: &str) -> QuestionOption {
    QuestionOption {
        label: label.to_string(),
        detail: None,
        context: None,
    }
}

#[test]
fn sections_and_preambles() {
    let mut board = QuestionBoard::new();
    let q1 = board
        .ask(AskInput {
            question: "Default section question?".into(),
            ..Default::default()
        })
        .unwrap()
        .clone();
    assert_eq!(q1.code, "Q1");
    assert_eq!(q1.section.as_deref(), Some(DEFAULT_SECTION));

    let q2 = board
        .ask(AskInput {
            question: "Which format?".into(),
            section: Some("Export".into()),
            preamble: Some("Exporting user data.".into()),
            ..Default::default()
        })
        .unwrap()
        .clone();
    assert_eq!(q2.code, "Q2");
    assert_eq!(q2.section.as_deref(), Some("Export"));
    assert_eq!(
        board.section_of("Export").unwrap().preamble.as_deref(),
        Some("Exporting user data.")
    );

    // Follow-up inherits parent's section even if a different section is passed.
    let q2a = board
        .ask(AskInput {
            question: "Include headers?".into(),
            parent: Some("Q2".into()),
            section: Some("OtherSection".into()),
            ..Default::default()
        })
        .unwrap()
        .clone();
    assert_eq!(q2a.code, "Q2a");
    assert_eq!(q2a.section.as_deref(), Some("Export"));

    assert_eq!(board.section_names(), vec!["General", "Export"]);
    assert_eq!(board.questions_in("Export").len(), 2);
    assert!(board.require_in_section("Export", "Q2a").is_ok());
    assert!(matches!(
        board.require_in_section("General", "Q2a"),
        Err(BoardError::WrongSection { .. })
    ));

    board
        .revise_preamble("Export", "Updated export preamble.")
        .unwrap();
    assert_eq!(
        board.section_of("Export").unwrap().preamble.as_deref(),
        Some("Updated export preamble.")
    );
}

#[test]
fn max_depth_2_question_trees() {
    let mut board = QuestionBoard::new();
    let q1 = board
        .ask(AskInput {
            question: "Top?".into(),
            ..Default::default()
        })
        .unwrap()
        .code
        .clone();
    assert_eq!(q1, "Q1");
    assert_eq!(board.depth_of("Q1").unwrap(), 0);

    let q1a = board
        .ask(AskInput {
            question: "Level 1?".into(),
            parent: Some("Q1".into()),
            ..Default::default()
        })
        .unwrap()
        .code
        .clone();
    assert_eq!(q1a, "Q1a");
    assert_eq!(board.depth_of("Q1a").unwrap(), 1);

    let q1aa = board
        .ask(AskInput {
            question: "Level 2?".into(),
            parent: Some("Q1a".into()),
            ..Default::default()
        })
        .unwrap()
        .code
        .clone();
    assert_eq!(q1aa, "Q1aa");
    assert_eq!(board.depth_of("Q1aa").unwrap(), MAX_DEPTH);
    assert_eq!(board.root_of("Q1aa").unwrap(), "Q1");

    let err = board
        .ask(AskInput {
            question: "Level 3?".into(),
            parent: Some("Q1aa".into()),
            ..Default::default()
        })
        .unwrap_err();
    assert!(matches!(err, BoardError::MaxDepthReached { .. }));
}

#[test]
fn waits_for_cycle_rejection_and_rollback() {
    let mut board = QuestionBoard::new();
    board
        .ask(AskInput {
            question: "Q1?".into(),
            ..Default::default()
        })
        .unwrap();
    board
        .ask(AskInput {
            question: "Q2?".into(),
            waits_for: Some(WaitsFor::Codes(vec!["Q1".into()])),
            ..Default::default()
        })
        .unwrap();

    // Introduce a cycle by revising? No, waits_for is set at ask time; test Q1 -> Q2 -> Q3 -> Q1
    // Actually if Q1 has no waits_for, Q2 waits for Q1, can we create a cycle via waits_for?
    // Wait: a cycle happens when an existing question waits on a follow-up of a question that waits on it!
    // e.g. Q3 waits for Q1. Q1a (child of Q1) waits for Q3!
    // Because awaits(Q3, Q1a) is true (Q3 waits for Q1 and its follow-ups), and Q1a waits for Q3 -> cycle!
    board
        .ask(AskInput {
            question: "Q3?".into(),
            waits_for: Some(WaitsFor::Codes(vec!["Q1".into()])),
            ..Default::default()
        })
        .unwrap();

    let err = board
        .ask(AskInput {
            question: "Q1a?".into(),
            parent: Some("Q1".into()),
            waits_for: Some(WaitsFor::Codes(vec!["Q3".into()])),
            ..Default::default()
        })
        .unwrap_err();
    assert!(matches!(err, BoardError::WaitCycle { .. }));

    // Rolled back cleanly so Q1a is still free.
    assert!(board.get("Q1a").is_err());
    let q1a = board
        .ask(AskInput {
            question: "Q1a valid?".into(),
            parent: Some("Q1".into()),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(q1a.code, "Q1a");

    // Two questions with waitsFor: "all" do not cycle with each other.
    board
        .ask(AskInput {
            question: "Ready 1?".into(),
            waits_for: Some(WaitsFor::All),
            ..Default::default()
        })
        .unwrap();
    board
        .ask(AskInput {
            question: "Ready 2?".into(),
            waits_for: Some(WaitsFor::All),
            ..Default::default()
        })
        .unwrap();
}

#[test]
fn multiple_and_exclusive_validation() {
    let mut board = QuestionBoard::new();

    // Invalid exclusive letter at ask time
    let err = board
        .ask(AskInput {
            question: "Pick?".into(),
            options: vec![opt("CSV"), opt("JSON")],
            multiple: true,
            exclusive: vec![vec!["A".into(), "C".into()]],
            ..Default::default()
        })
        .unwrap_err();
    assert!(matches!(err, BoardError::InvalidExclusiveOption { .. }));

    board
        .ask(AskInput {
            question: "Pick formats?".into(),
            options: vec![opt("CSV"), opt("Parquet"), opt("JSON")],
            multiple: true,
            exclusive: vec![vec!["A".into(), "B".into()]],
            ..Default::default()
        })
        .unwrap();

    assert!(matches!(
        board.choice_answer("Q1", &[]),
        Err(BoardError::EmptyPicks { .. })
    ));
    assert!(matches!(
        board.choice_answer("Q1", &[0, 1]),
        Err(BoardError::ExclusiveClash { .. })
    ));
    assert!(matches!(
        board.choice_answer("Q1", &[5]),
        Err(BoardError::OptionOutOfRange { .. })
    ));
    assert_eq!(
        board.choice_answer("Q1", &[0, 2]).unwrap(),
        "A. CSV; C. JSON"
    );

    // Single-choice question rejects multiple picks
    board
        .ask(AskInput {
            question: "Single?".into(),
            options: vec![opt("Yes"), opt("No")],
            multiple: false,
            ..Default::default()
        })
        .unwrap();
    assert!(matches!(
        board.choice_answer("Q2", &[0, 1]),
        Err(BoardError::MultipleNotAllowed { .. })
    ));
}

#[test]
fn standalone_example_check_and_other_stripping() {
    let mut board = QuestionBoard::new();

    // Rejects relative import in example
    let err = board
        .ask(AskInput {
            question: "Use crm?".into(),
            example: Some("import { crm } from \"./crm.ts\";\ncrm();".into()),
            ..Default::default()
        })
        .unwrap_err();
    assert!(matches!(err, BoardError::Example(_)));
    assert!(err.to_string().contains("./crm.ts"));

    // Rejects relative import in option context
    let err = board
        .ask(AskInput {
            question: "Use helper?".into(),
            options: vec![QuestionOption {
                label: "Helper".into(),
                detail: None,
                context: Some("const h = require(\"../helper\");".into()),
            }],
            ..Default::default()
        })
        .unwrap_err();
    assert!(matches!(err, BoardError::Example(_)));

    // Allows installed package import and strips "Other" options
    let q = board
        .ask(AskInput {
            question: "Format?".into(),
            example: Some("import chalk from \"chalk\";\nconsole.log(chalk.green(\"ok\"));".into()),
            options: vec![
                opt("CSV"),
                opt("Otherwise keep raw"),
                opt("Other"),
                opt("  other: custom "),
            ],
            ..Default::default()
        })
        .unwrap();
    assert_eq!(q.options.len(), 2);
    assert_eq!(q.options[0].label, "CSV");
    assert_eq!(q.options[1].label, "Otherwise keep raw");
}

#[test]
fn delivery_state_machine_held_sent_reopened_dropped_and_dependents() {
    let mut board = QuestionBoard::new();
    board
        .ask(AskInput {
            question: "Q1?".into(),
            options: vec![opt("Alpha"), opt("Beta")],
            blocking: true,
            ..Default::default()
        })
        .unwrap();
    board
        .ask(AskInput {
            question: "Q1a?".into(),
            parent: Some("Q1".into()),
            ..Default::default()
        })
        .unwrap();
    board
        .ask(AskInput {
            question: "Q1b?".into(),
            parent: Some("Q1".into()),
            ..Default::default()
        })
        .unwrap();
    board
        .ask(AskInput {
            question: "Q2 waits on Q1?".into(),
            waits_for: Some(WaitsFor::Codes(vec!["Q1".into()])),
            ..Default::default()
        })
        .unwrap();

    // Q2 cannot be finalized while Q1 (and its follow-ups) are open
    assert!(matches!(
        board.finalize("Q2", "yes", None, AnswerBy::User),
        Err(BoardError::WaitingOnUnanswered { .. })
    ));

    // Finalize Q1 -> held because Q1a and Q1b are still open
    board
        .finalize("Q1", "a", Some("prefer alpha"), AnswerBy::User)
        .unwrap();
    assert_eq!(board.get("Q1").unwrap().status, QuestionStatus::Final);
    assert_eq!(
        board.get("Q1").unwrap().delivery,
        Some(DeliveryStatus::Held)
    );
    assert_eq!(board.get("Q1").unwrap().answer.as_deref(), Some("A. Alpha"));
    assert_eq!(board.held_until("Q1").unwrap(), vec!["Q1a", "Q1b"]);
    assert!(board.ready_to_send("Q1").unwrap().is_empty());

    // Finalize Q1a, drop Q1b -> now whole tree is settled, ready_to_send returns Q1 and Q1a
    board.finalize("Q1a", "yes", None, AnswerBy::User).unwrap();
    board.drop_question("Q1b", "replaced by Q1a").unwrap();
    assert_eq!(board.get("Q1b").unwrap().status, QuestionStatus::Dropped);

    let ready: Vec<String> = board
        .ready_to_send("Q1a")
        .unwrap()
        .into_iter()
        .map(|q| q.code.clone())
        .collect();
    assert_eq!(ready, vec!["Q1", "Q1a"]);

    board.mark_sent(&ready).unwrap();
    assert_eq!(
        board.get("Q1").unwrap().delivery,
        Some(DeliveryStatus::Sent)
    );
    assert_eq!(
        board.get("Q1a").unwrap().delivery,
        Some(DeliveryStatus::Sent)
    );
    assert!(board.ready_to_send("Q1").unwrap().is_empty());

    // Now Q2 is answerable
    board.finalize("Q2", "ok", None, AnswerBy::User).unwrap();
    board.mark_sent(&["Q2".to_string()]).unwrap();

    // Reopening Q1 must also reopen Q2 (which waited on Q1)
    let reopened = board
        .reopen_with_dependents("Q1", "conflicts with fact", "reopened")
        .unwrap();
    assert_eq!(reopened, vec!["Q1", "Q2"]);
    assert_eq!(board.get("Q1").unwrap().status, QuestionStatus::Open);
    assert_eq!(board.get("Q1").unwrap().delivery, None);
    assert_eq!(board.get("Q1").unwrap().answer, None);
    assert_eq!(board.get("Q2").unwrap().status, QuestionStatus::Open);
    assert_eq!(board.get("Q2").unwrap().delivery, None);

    // Check revise keeps wording on final questions
    board.finalize("Q1", "b", None, AnswerBy::User).unwrap();
    board
        .revise(
            "Q1",
            Revision {
                question: Some("New wording?".into()),
                options: Some(vec![opt("Beta"), opt("Alpha")]),
                ..Default::default()
            },
        )
        .unwrap();
    // Question wording kept, Beta moved from B to A
    assert_eq!(board.get("Q1").unwrap().question, "Q1?");
    assert_eq!(board.get("Q1").unwrap().answer.as_deref(), Some("A. Beta"));

    // Thread & rounds sanity
    board
        .add_message("Q1", ThreadMessage::new(MessageFrom::User, "why?"))
        .unwrap();
    assert!(!board.rounds_of("Q1").unwrap().is_empty());
}
