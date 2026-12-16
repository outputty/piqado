//! Pure Q&A domain types and invariants (Q1/Q1a/Q1aa tree, waitsFor, exclusive/multiple).
//!
//! Re-exports the pure board domain model from `crate::board` so all v2 services and adapters
//! depend on `crate::domain::question` without duplicating the question-tree state machine.

pub use crate::board::{
    AnswerBy, AskInput, BoardError, DeliveryStatus, ImageAttachment, MessageFrom, Question,
    QuestionBoard, QuestionOption, QuestionStatus, Revision, Round, Section, Summary,
    ThreadMessage, TicketSummary, WaitsFor, DEFAULT_SECTION, MAX_DEPTH,
};
