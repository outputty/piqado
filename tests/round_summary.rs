use std::path::Path;
use std::sync::{Arc, Mutex};

use piqado::agents::summary::{
    clamp_summary_words, collect_closed_rounds, process_closed_rounds_serially, SUMMARY_WORDS,
};
use piqado::agents::AgentError;
use piqado::board::{AnswerBy, AskInput, MessageFrom, QuestionBoard, ThreadMessage, SUMMARY_SHAPE};

#[tokio::test]
async fn closed_rounds_queue_serially_under_15_words_and_degrade_gracefully() {
    let mut board = QuestionBoard::new();
    board
        .ask(AskInput {
            section: Some("Export".into()),
            question: "Format?".into(),
            ..Default::default()
        })
        .unwrap();

    // Question Q1: Round 1 (closed) + Round 2 (latest, open)
    board
        .add_message(
            "Q1",
            ThreadMessage::new(MessageFrom::User, "which is faster?"),
        )
        .unwrap();
    board
        .add_message(
            "Q1",
            ThreadMessage::new(MessageFrom::Agent, "Parquet is 4x faster."),
        )
        .unwrap();
    board
        .add_message("Q1", ThreadMessage::new(MessageFrom::User, "and CSV?"))
        .unwrap();

    // Section Export: Round 1 (closed) + Round 2 (latest)
    board
        .add_section_message("Export", ThreadMessage::new(MessageFrom::User, "use utf8?"))
        .unwrap();
    board
        .add_section_message(
            "Export",
            ThreadMessage::new(MessageFrom::Agent, "Yes, UTF-8."),
        )
        .unwrap();
    board
        .add_section_message(
            "Export",
            ThreadMessage::new(MessageFrom::User, "delimiter?"),
        )
        .unwrap();

    // Summary steering: Round 1 (closed) + Round 2 (latest)
    board.add_steer("Keep it simple");
    board.add_steer("Split into 2 tickets");

    let pending = collect_closed_rounds(&board);
    assert_eq!(
        pending.len(),
        3,
        "expected 1 closed round per target (Q1, Export, Summary)"
    );

    // Process serially and verify order + <=15-word clamping
    let order = Arc::new(Mutex::new(Vec::new()));
    let order_ref = order.clone();
    let count = process_closed_rounds_serially(&mut board, move |job| {
        let o = order_ref.clone();
        async move {
            o.lock().unwrap().push(job.subject.clone());
            Ok("Questioned format speed and confirmed Parquet four times faster with UTF eight encoding and extra trailing words beyond fifteen limit".to_string())
        }
    })
    .await
    .unwrap();

    assert_eq!(count, 3);
    assert_eq!(order.lock().unwrap().len(), 3);

    // Every closed round now has SUMMARY_SHAPE and <= 15 words; latest rounds remain unsummarized
    let q_rounds = board.rounds_of("Q1").unwrap();
    let s1 = q_rounds[0].messages[0].summary.as_deref().unwrap();
    assert!(s1.split_whitespace().count() <= SUMMARY_WORDS);
    assert_eq!(
        q_rounds[0].messages[0].summary_shape.as_deref(),
        Some(SUMMARY_SHAPE)
    );
    assert!(q_rounds[1].messages[0].summary.is_none());

    let sec_rounds = board.section_rounds("Export").unwrap();
    assert!(sec_rounds[0].messages[0].summary.is_some());
    assert!(sec_rounds[1].messages[0].summary.is_none());

    let steer_rounds = board.summary_rounds();
    assert!(steer_rounds[0].messages[0].summary.is_some());
    assert!(steer_rounds[1].messages[0].summary.is_none());

    // Graceful degradation when neither MCP sampling nor `pi` CLI is available
    board
        .add_message("Q1", ThreadMessage::new(MessageFrom::User, "round 3"))
        .unwrap();
    let degraded =
        process_closed_rounds_serially(&mut board, |_| async { Err(AgentError::Unavailable) })
            .await
            .unwrap();
    assert_eq!(degraded, 0);

    // Q&A and Summary steering continue working normally
    board
        .finalize("Q1", "Parquet", None, AnswerBy::User)
        .unwrap();
    board.add_steer("Final steer");
    assert_eq!(board.get("Q1").unwrap().answer.as_deref(), Some("Parquet"));
    assert_eq!(clamp_summary_words("one\ntwo   three", 2), "one two");
    let _ = Path::new(".");
}
