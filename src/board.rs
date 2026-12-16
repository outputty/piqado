use std::collections::{HashMap, HashSet, VecDeque};

use chrono::Utc;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use thiserror::Error;

use crate::examples::{assert_examples_run_alone, strip_other_options, ExampleError};

/// Marks a section's key among question codes, in the agents at work: `§Export` is the Export section's agent.
pub const SECTION_KEY: &str = "§";

/// Marks a summary written as one line of actions, so one in an older shape is written again.
pub const SUMMARY_SHAPE: &str = "actions";

/// The section of a question asked without one.
pub const DEFAULT_SECTION: &str = "General";

/// How far a follow-up may hang below a top question: `Q1` -> `Q1a` -> `Q1aa`.
pub const MAX_DEPTH: usize = 2;

const REWORDING: &[&str] = &["question", "description", "example"];

#[derive(Debug, Error)]
pub enum BoardError {
    #[error(transparent)]
    Example(#[from] ExampleError),

    #[error("no question {code}; the board holds {existing}")]
    QuestionNotFound { code: String, existing: String },

    #[error("{code} is already {max_depth} levels below the top; ask a follow-up of its parent, or a new top question")]
    MaxDepthReached { code: String, max_depth: usize },

    #[error("exclusive names option {unknown}, but the options are {available}")]
    InvalidExclusiveOption { unknown: String, available: String },

    #[error("{code} would wait for itself: {chain}")]
    WaitCycle { code: String, chain: String },

    #[error("no section {name}; the board holds {existing}")]
    SectionNotFound { name: String, existing: String },

    #[error("{code} is not in section {section}")]
    WrongSection { code: String, section: String },

    #[error("{code} is already answered: {answer}")]
    AlreadyAnswered { code: String, answer: String },

    #[error("{code} has no answer to replace")]
    NoAnswerToReplace { code: String },

    #[error("{code} is still open")]
    StillOpen { code: String },

    #[error("{code} has no answer to undo")]
    NoAnswerToUndo { code: String },

    #[error("{code} is not open; only an open question can be dropped")]
    NotOpenToDrop { code: String },

    #[error("{code} waits for {waiting}: answer those first")]
    WaitingOnUnanswered { code: String, waiting: String },

    #[error("pick an option of {code} first")]
    EmptyPicks { code: String },

    #[error("{code} takes one option")]
    MultipleNotAllowed { code: String },

    #[error("{code} has no option {letter}")]
    OptionOutOfRange { code: String, letter: String },

    #[error("{letters} exclude each other")]
    ExclusiveClash { letters: String },

    #[error("{code} is answered with {dropped}; undo the answer before dropping it")]
    CannotDropPickedOption { code: String, dropped: String },

    #[error("that message offers no choices")]
    NoChoicesOffered,

    #[error("already picked: {picked}")]
    AlreadyPicked { picked: String },

    #[error("pick one of: {choices}")]
    InvalidChoicePick { choices: String },

    #[error("this offer takes one choice")]
    OfferTakesOneChoice,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum QuestionStatus {
    Open,
    Final,
    Dropped,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DeliveryStatus {
    Held,
    Sent,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MessageFrom {
    User,
    Agent,
    Session,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum AnswerBy {
    #[default]
    User,
    Agent,
    Session,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImageAttachment {
    pub path: String,
    pub mime_type: String,
    pub data_base64: String,
}

impl ImageAttachment {
    /// Reads a local image file (up to 10 MiB) and base64-encodes it for multimodal models.
    pub fn from_path(path: &std::path::Path) -> Option<Self> {
        let ext = path.extension()?.to_str()?.to_ascii_lowercase();
        let mime_type = match ext.as_str() {
            "png" => "image/png",
            "jpg" | "jpeg" => "image/jpeg",
            "webp" => "image/webp",
            "gif" => "image/gif",
            "bmp" => "image/bmp",
            _ => return None,
        };
        let bytes = std::fs::read(path).ok()?;
        if bytes.is_empty() || bytes.len() > 10 * 1024 * 1024 {
            return None;
        }
        use base64::Engine as _;
        let data_base64 = base64::engine::general_purpose::STANDARD.encode(bytes);
        Some(Self {
            path: path.to_string_lossy().into_owned(),
            mime_type: mime_type.to_string(),
            data_base64,
        })
    }

    pub fn filename(&self) -> &str {
        std::path::Path::new(&self.path)
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(&self.path)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ThreadMessage {
    pub from: MessageFrom,
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        rename = "summaryShape"
    )]
    pub summary_shape: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub choices: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub multiple: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub picked: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub images: Vec<ImageAttachment>,
}

impl ThreadMessage {
    pub fn new(from: MessageFrom, text: impl Into<String>) -> Self {
        Self {
            from,
            text: text.into(),
            at: None,
            summary: None,
            summary_shape: None,
            choices: None,
            multiple: None,
            picked: None,
            images: Vec::new(),
        }
    }

    pub fn with_images(mut self, images: Vec<ImageAttachment>) -> Self {
        self.images = images;
        self
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuestionOption {
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WaitsFor {
    All,
    Codes(Vec<String>),
}

impl Serialize for WaitsFor {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            WaitsFor::All => serializer.serialize_str("all"),
            WaitsFor::Codes(codes) => codes.serialize(serializer),
        }
    }
}

impl<'de> Deserialize<'de> for WaitsFor {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = serde_json::Value::deserialize(deserializer)?;
        match value {
            serde_json::Value::String(s) if s == "all" => Ok(WaitsFor::All),
            serde_json::Value::Array(arr) => {
                let codes = arr
                    .into_iter()
                    .map(|v| {
                        v.as_str().map(ToOwned::to_owned).ok_or_else(|| {
                            serde::de::Error::custom("expected string in waitsFor array")
                        })
                    })
                    .collect::<Result<Vec<_>, _>>()?;
                Ok(WaitsFor::Codes(codes))
            }
            _ => Err(serde::de::Error::custom(
                "waitsFor must be \"all\" or an array of codes",
            )),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Question {
    pub code: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    pub question: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub example: Option<String>,
    #[serde(default)]
    pub options: Vec<QuestionOption>,
    #[serde(default)]
    pub blocking: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub section: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none", rename = "waitsFor")]
    pub waits_for: Option<WaitsFor>,
    #[serde(default)]
    pub multiple: bool,
    #[serde(default)]
    pub exclusive: Vec<Vec<String>>,
    pub status: QuestionStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delivery: Option<DeliveryStatus>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub answer: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
    #[serde(default)]
    pub thread: Vec<ThreadMessage>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Section {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preamble: Option<String>,
    #[serde(default)]
    pub thread: Vec<ThreadMessage>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TicketSummary {
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    pub problem: String,
    pub solution: String,
    #[serde(default, skip_serializing_if = "Option::is_none", rename = "endState")]
    pub end_state: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub architecture: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct Summary {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tickets: Option<Vec<TicketSummary>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<String>,
    #[serde(default)]
    pub thread: Vec<ThreadMessage>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AskInput {
    pub question: String,
    #[serde(default)]
    pub preamble: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub example: Option<String>,
    #[serde(default)]
    pub options: Vec<QuestionOption>,
    #[serde(default)]
    pub parent: Option<String>,
    #[serde(default)]
    pub blocking: bool,
    #[serde(default)]
    pub section: Option<String>,
    #[serde(default, rename = "waitsFor")]
    pub waits_for: Option<WaitsFor>,
    #[serde(default)]
    pub multiple: bool,
    #[serde(default)]
    pub exclusive: Vec<Vec<String>>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Revision {
    #[serde(default)]
    pub question: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub example: Option<String>,
    #[serde(default)]
    pub options: Option<Vec<QuestionOption>>,
    #[serde(default)]
    pub multiple: Option<bool>,
    #[serde(default)]
    pub exclusive: Option<Vec<Vec<String>>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TreeRow<'a> {
    pub question: &'a Question,
    pub depth: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Round {
    pub number: usize,
    pub messages: Vec<ThreadMessage>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct OpenCounts {
    pub open: usize,
    pub blocking: usize,
}

#[derive(Debug, Clone, Default)]
pub struct QuestionBoard {
    questions: Vec<Question>,
    q_index: HashMap<String, usize>,
    sections: Vec<Section>,
    s_index: HashMap<String, usize>,
    summary: Summary,
}

impl QuestionBoard {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn from_snapshot(
        questions: Vec<Question>,
        sections: Vec<Section>,
        summary: Summary,
    ) -> Self {
        let mut q_index = HashMap::with_capacity(questions.len());
        for (i, q) in questions.iter().enumerate() {
            q_index.insert(q.code.clone(), i);
        }
        let mut s_index = HashMap::with_capacity(sections.len());
        for (i, s) in sections.iter().enumerate() {
            s_index.insert(s.name.clone(), i);
        }
        Self {
            questions,
            q_index,
            sections,
            s_index,
            summary,
        }
    }

    pub fn get_summary(&self) -> &Summary {
        &self.summary
    }

    pub fn write_summary(&mut self, tickets: Vec<TicketSummary>, after: Option<String>) {
        let now = Utc::now().to_rfc3339();
        self.summary.tickets = Some(tickets);
        self.summary.text = None;
        self.summary.at = Some(now.clone());
        self.summary.after = after.clone();
        self.summary.thread.push(ThreadMessage {
            from: MessageFrom::Session,
            text: format!(
                "rewrote the summary{}",
                after
                    .as_deref()
                    .map(|a| format!(" after {a}"))
                    .unwrap_or_default()
            ),
            at: Some(now),
            summary: None,
            summary_shape: None,
            choices: None,
            multiple: None,
            picked: None,
            images: Vec::new(),
        });
    }

    pub fn add_steer(&mut self, text: impl Into<String>) {
        self.add_steer_with_images(text, Vec::new());
    }

    pub fn add_steer_with_images(&mut self, text: impl Into<String>, images: Vec<ImageAttachment>) {
        self.summary.thread.push(ThreadMessage {
            from: MessageFrom::User,
            text: text.into(),
            at: Some(Utc::now().to_rfc3339()),
            summary: None,
            summary_shape: None,
            choices: None,
            multiple: None,
            picked: None,
            images,
        });
    }

    /// Appends a reply from the Discussion child agent or linked session to the Discussion thread.
    pub fn add_discussion_reply(&mut self, from: MessageFrom, text: impl Into<String>) -> bool {
        self.add_discussion_reply_with_choices(from, text, None)
    }

    /// Appends a Discussion reply with optional clickable choice buttons.
    pub fn add_discussion_reply_with_choices(
        &mut self,
        from: MessageFrom,
        text: impl Into<String>,
        choices: Option<Vec<String>>,
    ) -> bool {
        let reply = text.into();
        let has_choices = choices.as_ref().is_some_and(|c| !c.is_empty());
        if reply.trim().is_empty() && !has_choices {
            return false;
        }
        self.summary.thread.push(ThreadMessage {
            from,
            text: reply,
            at: Some(Utc::now().to_rfc3339()),
            summary: None,
            summary_shape: None,
            choices: choices.filter(|c| !c.is_empty()),
            multiple: has_choices.then_some(false),
            picked: None,
            images: Vec::new(),
        });
        true
    }

    /// Records the user's pick on a Discussion message's choice buttons.
    pub fn pick_discussion_choice(
        &mut self,
        index: usize,
        picks: Vec<String>,
    ) -> Result<(), BoardError> {
        let msg = self
            .summary
            .thread
            .get_mut(index)
            .ok_or(BoardError::NoChoicesOffered)?;
        msg.picked = Some(picks);
        Ok(())
    }

    /// Records the linked session's reply to an unanswered user steering message in Discussion.
    pub fn add_steer_reply(&mut self, text: impl Into<String>) -> bool {
        let waiting_for_reply = self
            .summary
            .thread
            .last()
            .is_some_and(|m| m.from == MessageFrom::User);
        if !waiting_for_reply {
            return false;
        }
        self.add_discussion_reply(MessageFrom::Session, text)
    }

    pub fn summarize_steer(&mut self, round: usize, summary: impl Into<String>) {
        let summary_str = summary.into();
        let rounds = split_rounds(&self.summary.thread);
        if let Some(target_round) = round.checked_sub(1).and_then(|i| rounds.get(i)) {
            if let Some(first_idx) = target_round.first_index {
                if let Some(msg) = self.summary.thread.get_mut(first_idx) {
                    msg.summary = Some(summary_str);
                    msg.summary_shape = Some(SUMMARY_SHAPE.to_string());
                }
            }
        }
    }

    pub fn summary_rounds(&self) -> Vec<Round> {
        split_rounds(&self.summary.thread)
            .into_iter()
            .map(|r| Round {
                number: r.number,
                messages: r.messages,
            })
            .collect()
    }

    pub fn summary_snapshot(&self) -> Summary {
        self.summary.clone()
    }

    /// Adds a question, coded `Q<n>` at top level and `<parent><letter>` under a parent.
    pub fn ask(&mut self, input: AskInput) -> Result<&Question, BoardError> {
        assert_examples_run_alone(input.example.as_deref(), &input.options)?;
        let options = strip_other_options(input.options);

        if let Some(ref parent) = input.parent {
            self.get(parent)?;
            if self.depth_of(parent)? >= MAX_DEPTH {
                return Err(BoardError::MaxDepthReached {
                    code: parent.clone(),
                    max_depth: MAX_DEPTH,
                });
            }
        }

        if let Some(WaitsFor::Codes(ref codes)) = input.waits_for {
            for code in codes {
                self.get(code)?;
            }
        }

        require_letters(&options, &input.exclusive)?;

        let section = match input.parent {
            Some(ref parent) => self.get(parent)?.section.clone(),
            None => {
                let trimmed = input
                    .section
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .unwrap_or(DEFAULT_SECTION);
                Some(trimmed.to_string())
            }
        };

        let code = self.next_code(input.parent.as_deref());
        let question = Question {
            code: code.clone(),
            parent: input.parent.clone(),
            question: input.question,
            description: input.description,
            example: input.example,
            options,
            blocking: input.blocking,
            section: section.clone(),
            waits_for: input.waits_for,
            multiple: input.multiple,
            exclusive: input.exclusive,
            status: QuestionStatus::Open,
            delivery: None,
            answer: None,
            notes: None,
            thread: Vec::new(),
        };

        let idx = self.questions.len();
        self.questions.push(question);
        self.q_index.insert(code.clone(), idx);

        if let Err(err) = self.require_no_loop(&code) {
            self.questions.pop();
            self.q_index.remove(&code);
            return Err(err);
        }

        if let (Some(preamble), None, Some(sec_name)) = (input.preamble, input.parent, section) {
            self.section_of_mut(&sec_name)?.preamble = Some(preamble);
        }

        Ok(&self.questions[idx])
    }

    pub fn section_of(&self, name: &str) -> Result<Section, BoardError> {
        if !self
            .questions
            .iter()
            .any(|q| q.section.as_deref() == Some(name))
        {
            return Err(BoardError::SectionNotFound {
                name: name.to_string(),
                existing: self.section_names_joined(),
            });
        }
        if let Some(&idx) = self.s_index.get(name) {
            Ok(self.sections[idx].clone())
        } else {
            Ok(Section {
                name: name.to_string(),
                preamble: None,
                thread: Vec::new(),
            })
        }
    }

    fn section_of_mut(&mut self, name: &str) -> Result<&mut Section, BoardError> {
        if !self
            .questions
            .iter()
            .any(|q| q.section.as_deref() == Some(name))
        {
            return Err(BoardError::SectionNotFound {
                name: name.to_string(),
                existing: self.section_names_joined(),
            });
        }
        if !self.s_index.contains_key(name) {
            let idx = self.sections.len();
            self.sections.push(Section {
                name: name.to_string(),
                preamble: None,
                thread: Vec::new(),
            });
            self.s_index.insert(name.to_string(), idx);
        }
        let idx = self.s_index[name];
        Ok(&mut self.sections[idx])
    }

    pub fn questions_in(&self, name: &str) -> Vec<TreeRow<'_>> {
        self.tree()
            .into_iter()
            .filter(|row| row.question.section.as_deref() == Some(name))
            .collect()
    }

    pub fn add_section_message(
        &mut self,
        name: &str,
        mut message: ThreadMessage,
    ) -> Result<(), BoardError> {
        if message.at.is_none() {
            message.at = Some(Utc::now().to_rfc3339());
        }
        self.section_of_mut(name)?.thread.push(message);
        Ok(())
    }

    pub fn revise_preamble(
        &mut self,
        name: &str,
        preamble: impl Into<String>,
    ) -> Result<(), BoardError> {
        self.section_of_mut(name)?.preamble = Some(preamble.into());
        self.add_section_message(
            name,
            ThreadMessage::new(MessageFrom::Agent, "revised: the preamble"),
        )
    }

    pub fn section_rounds(&self, name: &str) -> Result<Vec<Round>, BoardError> {
        let sec = self.section_of(name)?;
        Ok(split_rounds(&sec.thread)
            .into_iter()
            .map(|r| Round {
                number: r.number,
                messages: r.messages,
            })
            .collect())
    }

    pub fn summarize_section(
        &mut self,
        name: &str,
        round: usize,
        summary: impl Into<String>,
    ) -> Result<(), BoardError> {
        let sec = self.section_of_mut(name)?;
        let rounds = split_rounds(&sec.thread);
        if let Some(target_round) = round.checked_sub(1).and_then(|i| rounds.get(i)) {
            if let Some(first_idx) = target_round.first_index {
                if let Some(msg) = sec.thread.get_mut(first_idx) {
                    msg.summary = Some(summary.into());
                    msg.summary_shape = Some(SUMMARY_SHAPE.to_string());
                }
            }
        }
        Ok(())
    }

    pub fn require_in_section(&self, name: &str, code: &str) -> Result<(), BoardError> {
        let q = self.get(code)?;
        if q.section.as_deref() != Some(name) {
            return Err(BoardError::WrongSection {
                code: code.to_string(),
                section: name.to_string(),
            });
        }
        Ok(())
    }

    pub fn section_snapshot(&self) -> Vec<Section> {
        self.sections.clone()
    }

    pub fn section_names(&self) -> Vec<String> {
        let mut seen = HashSet::new();
        let mut out = Vec::new();
        for q in &self.questions {
            let name = q.section.as_deref().unwrap_or(DEFAULT_SECTION).to_string();
            if seen.insert(name.clone()) {
                out.push(name);
            }
        }
        out
    }

    fn section_names_joined(&self) -> String {
        let names = self.section_names();
        if names.is_empty() {
            "none".to_string()
        } else {
            names.join(", ")
        }
    }

    pub fn get(&self, code: &str) -> Result<&Question, BoardError> {
        self.q_index
            .get(code)
            .map(|&idx| &self.questions[idx])
            .ok_or_else(|| BoardError::QuestionNotFound {
                code: code.to_string(),
                existing: if self.questions.is_empty() {
                    "none".to_string()
                } else {
                    self.questions
                        .iter()
                        .map(|q| q.code.as_str())
                        .collect::<Vec<_>>()
                        .join(", ")
                },
            })
    }

    fn get_mut(&mut self, code: &str) -> Result<&mut Question, BoardError> {
        if let Some(&idx) = self.q_index.get(code) {
            Ok(&mut self.questions[idx])
        } else {
            Err(BoardError::QuestionNotFound {
                code: code.to_string(),
                existing: if self.questions.is_empty() {
                    "none".to_string()
                } else {
                    self.questions
                        .iter()
                        .map(|q| q.code.as_str())
                        .collect::<Vec<_>>()
                        .join(", ")
                },
            })
        }
    }

    pub fn tree(&self) -> Vec<TreeRow<'_>> {
        self.children_of(None)
            .into_iter()
            .flat_map(|q| self.branch(q, 0))
            .collect()
    }

    pub fn depth_of(&self, code: &str) -> Result<usize, BoardError> {
        let q = self.get(code)?;
        match q.parent {
            None => Ok(0),
            Some(ref parent) => Ok(self.depth_of(parent)? + 1),
        }
    }

    pub fn root_of(&self, code: &str) -> Result<String, BoardError> {
        let q = self.get(code)?;
        match q.parent {
            None => Ok(code.to_string()),
            Some(ref parent) => self.root_of(parent),
        }
    }

    pub fn rounds_of(&self, code: &str) -> Result<Vec<Round>, BoardError> {
        let q = self.get(code)?;
        Ok(split_rounds(&q.thread)
            .into_iter()
            .map(|r| Round {
                number: r.number,
                messages: r.messages,
            })
            .collect())
    }

    pub fn add_message(
        &mut self,
        code: &str,
        mut message: ThreadMessage,
    ) -> Result<(), BoardError> {
        if message.at.is_none() {
            message.at = Some(Utc::now().to_rfc3339());
        }
        self.get_mut(code)?.thread.push(message);
        Ok(())
    }

    pub fn pick_choice(
        &mut self,
        code: &str,
        index: usize,
        picks: Vec<String>,
    ) -> Result<(), BoardError> {
        let q = self.get_mut(code)?;
        let offer = q
            .thread
            .get_mut(index)
            .ok_or(BoardError::NoChoicesOffered)?;
        let choices = offer.choices.as_ref().ok_or(BoardError::NoChoicesOffered)?;
        if let Some(ref already) = offer.picked {
            return Err(BoardError::AlreadyPicked {
                picked: already.join(", "),
            });
        }
        if picks.is_empty() || picks.iter().any(|p| !choices.contains(p)) {
            return Err(BoardError::InvalidChoicePick {
                choices: choices.join(", "),
            });
        }
        if picks.len() > 1 && !offer.multiple.unwrap_or(false) {
            return Err(BoardError::OfferTakesOneChoice);
        }
        offer.picked = Some(picks);
        Ok(())
    }

    pub fn summarize(
        &mut self,
        code: &str,
        round: usize,
        summary: impl Into<String>,
    ) -> Result<(), BoardError> {
        let q = self.get_mut(code)?;
        let rounds = split_rounds(&q.thread);
        if let Some(target_round) = round.checked_sub(1).and_then(|i| rounds.get(i)) {
            if let Some(first_idx) = target_round.first_index {
                if let Some(msg) = q.thread.get_mut(first_idx) {
                    msg.summary = Some(summary.into());
                    msg.summary_shape = Some(SUMMARY_SHAPE.to_string());
                }
            }
        }
        Ok(())
    }

    pub fn option_index(&self, code: &str, text: &str) -> Result<Option<usize>, BoardError> {
        let options = &self.get(code)?.options;
        let trimmed = text.trim();
        if trimmed.len() == 1 {
            let b = trimmed.as_bytes()[0].to_ascii_uppercase();
            if b.is_ascii_uppercase() {
                let idx = (b - b'A') as usize;
                if idx < options.len() {
                    return Ok(Some(idx));
                }
            }
        }
        Ok(None)
    }

    pub fn resolve_answer(&self, code: &str, answer: &str) -> Result<String, BoardError> {
        if let Some(idx) = self.option_index(code, answer)? {
            let letter = char::from(b'A' + (idx as u8));
            let label = &self.get(code)?.options[idx].label;
            Ok(format!("{letter}. {label}"))
        } else {
            Ok(answer.to_string())
        }
    }

    pub fn finalize(
        &mut self,
        code: &str,
        answer: &str,
        notes: Option<&str>,
        _by: AnswerBy,
    ) -> Result<(), BoardError> {
        {
            let q = self.get(code)?;
            if q.status == QuestionStatus::Final {
                return Err(BoardError::AlreadyAnswered {
                    code: code.to_string(),
                    answer: q.answer.clone().unwrap_or_default(),
                });
            }
        }
        self.require_answerable(code)?;
        let resolved = self.resolve_answer(code, answer)?;
        let clean_notes = notes.filter(|n| !n.is_empty()).map(ToOwned::to_owned);
        {
            let q = self.get_mut(code)?;
            q.status = QuestionStatus::Final;
            q.delivery = Some(DeliveryStatus::Held);
            q.answer = Some(resolved);
            q.notes = clean_notes;
        }
        Ok(())
    }

    pub fn replace(
        &mut self,
        code: &str,
        answer: &str,
        notes: Option<&str>,
        _by: AnswerBy,
    ) -> Result<(), BoardError> {
        {
            let q = self.get(code)?;
            if q.status == QuestionStatus::Open {
                return Err(BoardError::NoAnswerToReplace {
                    code: code.to_string(),
                });
            }
        }
        let resolved = self.resolve_answer(code, answer)?;
        let clean_notes = notes.filter(|n| !n.is_empty()).map(ToOwned::to_owned);
        {
            let q = self.get_mut(code)?;
            q.answer = Some(resolved);
            q.notes = clean_notes;
        }
        Ok(())
    }

    pub fn reopen(&mut self, code: &str, why: &str) -> Result<(), BoardError> {
        {
            let q = self.get(code)?;
            if q.status == QuestionStatus::Open {
                return Err(BoardError::StillOpen {
                    code: code.to_string(),
                });
            }
        }
        {
            let q = self.get_mut(code)?;
            q.status = QuestionStatus::Open;
            q.delivery = None;
            q.answer = None;
            q.notes = None;
        }
        self.add_message(
            code,
            ThreadMessage::new(MessageFrom::Session, format!("reopened: {why}")),
        )?;
        Ok(())
    }

    /// Reopens `code` and transitively reopens any `final` questions that wait on it.
    pub fn reopen_with_dependents(
        &mut self,
        code: &str,
        why: &str,
        what: &str,
    ) -> Result<Vec<String>, BoardError> {
        let mut reopened = Vec::new();
        self.reopen(code, why)?;
        reopened.push(code.to_string());

        let mut queue = VecDeque::new();
        queue.push_back(code.to_string());
        let mut seen = HashSet::new();
        seen.insert(code.to_string());

        while let Some(current) = queue.pop_front() {
            let deps = self.dependents_of(&current)?;
            for dep in deps {
                if seen.insert(dep.clone()) {
                    self.reopen(&dep, &format!("waits for {current}, which was {what}"))?;
                    reopened.push(dep.clone());
                    queue.push_back(dep);
                }
            }
        }

        Ok(reopened)
    }

    pub fn waiting_on(&self, code: &str) -> Result<Vec<String>, BoardError> {
        let waiter = self.get(code)?;
        Ok(self
            .questions
            .iter()
            .filter(|other| other.status == QuestionStatus::Open && self.awaits(waiter, other))
            .map(|other| other.code.clone())
            .collect())
    }

    fn awaits(&self, waiter: &Question, other: &Question) -> bool {
        let Some(ref waits_for) = waiter.waits_for else {
            return false;
        };
        if other.code == waiter.code {
            return false;
        }
        match waits_for {
            WaitsFor::All => other.waits_for != Some(WaitsFor::All),
            WaitsFor::Codes(codes) => codes.iter().any(|named| {
                self.roots_at(&other.code, named)
                    && (other.code == *named || !self.roots_at(&waiter.code, named))
            }),
        }
    }

    fn require_no_loop(&self, start_code: &str) -> Result<(), BoardError> {
        let mut path: Vec<String> = Vec::new();
        let mut loop_chain: Option<Vec<String>> = None;

        fn visit(
            board: &QuestionBoard,
            code: &str,
            path: &mut Vec<String>,
            loop_chain: &mut Option<Vec<String>>,
        ) {
            if loop_chain.is_some() {
                return;
            }
            if let Some(pos) = path.iter().position(|c| c == code) {
                let mut chain = path[pos..].to_vec();
                chain.push(code.to_string());
                *loop_chain = Some(chain);
                return;
            }
            path.push(code.to_string());
            if let Ok(q) = board.get(code) {
                for other in &board.questions {
                    if board.awaits(q, other) {
                        visit(board, &other.code, path, loop_chain);
                        if loop_chain.is_some() {
                            return;
                        }
                    }
                }
            }
            path.pop();
        }

        visit(self, start_code, &mut path, &mut loop_chain);
        if let Some(chain) = loop_chain {
            return Err(BoardError::WaitCycle {
                code: start_code.to_string(),
                chain: chain.join(" waits for "),
            });
        }
        Ok(())
    }

    pub fn require_answerable(&self, code: &str) -> Result<(), BoardError> {
        let waiting = self.waiting_on(code)?;
        if !waiting.is_empty() {
            return Err(BoardError::WaitingOnUnanswered {
                code: code.to_string(),
                waiting: waiting.join(", "),
            });
        }
        Ok(())
    }

    pub fn dependents_of(&self, code: &str) -> Result<Vec<String>, BoardError> {
        let awaited = self.get(code)?;
        Ok(self
            .questions
            .iter()
            .filter(|q| q.status == QuestionStatus::Final && self.awaits(q, awaited))
            .map(|q| q.code.clone())
            .collect())
    }

    pub fn revise(&mut self, code: &str, revision: Revision) -> Result<(), BoardError> {
        let (status, existing_options, existing_exclusive, existing_answer) = {
            let q = self.get(code)?;
            (
                q.status,
                q.options.clone(),
                q.exclusive.clone(),
                q.answer.clone(),
            )
        };

        let next_options = revision
            .options
            .clone()
            .unwrap_or_else(|| existing_options.clone());
        let next_exclusive = revision.exclusive.clone().unwrap_or(existing_exclusive);
        require_letters(&next_options, &next_exclusive)?;

        let mut asked: Vec<&str> = Vec::new();
        if revision.question.is_some() {
            asked.push("question");
        }
        if revision.description.is_some() {
            asked.push("description");
        }
        if revision.example.is_some() {
            asked.push("example");
        }
        if revision.options.is_some() {
            asked.push("options");
        }
        if revision.multiple.is_some() {
            asked.push("multiple");
        }
        if revision.exclusive.is_some() {
            asked.push("exclusive");
        }

        let kept: Vec<&str> = if status == QuestionStatus::Final {
            asked
                .iter()
                .copied()
                .filter(|k| REWORDING.contains(k))
                .collect()
        } else {
            Vec::new()
        };
        let changed: Vec<&str> = asked
            .iter()
            .copied()
            .filter(|k| !kept.contains(k))
            .collect();

        if status == QuestionStatus::Final {
            self.require_answer_kept(code, &existing_options, &next_options)?;
        }

        let picked_labels: Vec<String> = self
            .picked_options(code)?
            .into_iter()
            .map(|idx| existing_options[idx].label.clone())
            .collect();

        {
            let q = self.get_mut(code)?;
            if changed.contains(&"question") {
                if let Some(v) = revision.question {
                    q.question = v;
                }
            }
            if changed.contains(&"description") {
                q.description = revision.description;
            }
            if changed.contains(&"example") {
                q.example = revision.example;
            }
            if changed.contains(&"options") {
                if let Some(v) = revision.options {
                    q.options = v;
                }
            }
            if changed.contains(&"multiple") {
                if let Some(v) = revision.multiple {
                    q.multiple = v;
                }
            }
            if changed.contains(&"exclusive") {
                if let Some(v) = revision.exclusive {
                    q.exclusive = v;
                }
            }
            if !picked_labels.is_empty() && existing_answer.is_some() {
                let updated = picked_labels
                    .iter()
                    .map(|label| format!("{}. {label}", letter_of(&next_options, label)))
                    .collect::<Vec<_>>()
                    .join("; ");
                q.answer = Some(updated);
            }
        }

        let changed_str = if changed.is_empty() {
            "nothing".to_string()
        } else {
            changed.join(", ")
        };
        let kept_note = if kept.is_empty() {
            String::new()
        } else {
            format!(" (kept its {}: it is answered)", kept.join(", "))
        };
        self.add_message(
            code,
            ThreadMessage::new(
                MessageFrom::Agent,
                format!("revised: the {changed_str}{kept_note}"),
            ),
        )?;
        Ok(())
    }

    pub fn picked_options(&self, code: &str) -> Result<Vec<usize>, BoardError> {
        let q = self.get(code)?;
        if q.status != QuestionStatus::Final {
            return Ok(Vec::new());
        }
        let Some(ref answer) = q.answer else {
            return Ok(Vec::new());
        };
        Ok(read_picks(answer, &q.options).unwrap_or_default())
    }

    fn require_answer_kept(
        &self,
        code: &str,
        old_options: &[QuestionOption],
        new_options: &[QuestionOption],
    ) -> Result<(), BoardError> {
        let dropped: Vec<String> = self
            .picked_options(code)?
            .into_iter()
            .map(|idx| old_options[idx].label.clone())
            .filter(|label| !new_options.iter().any(|opt| opt.label == *label))
            .collect();
        if !dropped.is_empty() {
            return Err(BoardError::CannotDropPickedOption {
                code: code.to_string(),
                dropped: dropped.join(", "),
            });
        }
        Ok(())
    }

    pub fn choice_answer(&self, code: &str, picks: &[usize]) -> Result<String, BoardError> {
        let q = self.get(code)?;
        if picks.is_empty() {
            return Err(BoardError::EmptyPicks {
                code: code.to_string(),
            });
        }
        if picks.len() > 1 && !q.multiple {
            return Err(BoardError::MultipleNotAllowed {
                code: code.to_string(),
            });
        }
        let mut letters = Vec::with_capacity(picks.len());
        for &pick in picks {
            let letter = char::from(b'A' + (pick as u8)).to_string();
            if pick >= q.options.len() {
                return Err(BoardError::OptionOutOfRange {
                    code: code.to_string(),
                    letter,
                });
            }
            letters.push(letter);
        }
        if let Some(clash) = q
            .exclusive
            .iter()
            .find(|group| group.iter().filter(|l| letters.contains(l)).count() > 1)
        {
            let clashing: Vec<&str> = clash
                .iter()
                .filter(|l| letters.contains(l))
                .map(String::as_str)
                .collect();
            return Err(BoardError::ExclusiveClash {
                letters: clashing.join(" and "),
            });
        }
        Ok(picks
            .iter()
            .map(|&pick| {
                format!(
                    "{}. {}",
                    char::from(b'A' + (pick as u8)),
                    q.options[pick].label
                )
            })
            .collect::<Vec<_>>()
            .join("; "))
    }

    pub fn withdraw(&mut self, code: &str) -> Result<(), BoardError> {
        {
            let q = self.get(code)?;
            if q.status == QuestionStatus::Open {
                return Err(BoardError::NoAnswerToUndo {
                    code: code.to_string(),
                });
            }
        }
        let q = self.get_mut(code)?;
        q.status = QuestionStatus::Open;
        q.delivery = None;
        q.answer = None;
        q.notes = None;
        Ok(())
    }

    pub fn drop_question(&mut self, code: &str, why: &str) -> Result<(), BoardError> {
        {
            let q = self.get(code)?;
            if q.status != QuestionStatus::Open {
                return Err(BoardError::NotOpenToDrop {
                    code: code.to_string(),
                });
            }
        }
        self.get_mut(code)?.status = QuestionStatus::Dropped;
        self.add_message(
            code,
            ThreadMessage::new(MessageFrom::Session, format!("dropped: {why}")),
        )?;
        Ok(())
    }

    pub fn held_until(&self, code: &str) -> Result<Vec<String>, BoardError> {
        let root = self.root_of(code)?;
        let root_q = self.get(&root)?;
        Ok(self
            .branch(root_q, 0)
            .into_iter()
            .filter(|row| row.question.status == QuestionStatus::Open)
            .map(|row| row.question.code.clone())
            .collect())
    }

    pub fn ready_to_send(&self, code: &str) -> Result<Vec<&Question>, BoardError> {
        if !self.held_until(code)?.is_empty() {
            return Ok(Vec::new());
        }
        let root = self.root_of(code)?;
        let root_q = self.get(&root)?;
        Ok(self
            .branch(root_q, 0)
            .into_iter()
            .map(|row| row.question)
            .filter(|q| q.delivery == Some(DeliveryStatus::Held))
            .collect())
    }

    pub fn mark_sent(&mut self, codes: &[String]) -> Result<(), BoardError> {
        for code in codes {
            self.get_mut(code)?.delivery = Some(DeliveryStatus::Sent);
        }
        Ok(())
    }

    pub fn open_in_section(&self, section: &str) -> Vec<String> {
        self.questions
            .iter()
            .filter(|q| q.section.as_deref() == Some(section) && q.status == QuestionStatus::Open)
            .map(|q| q.code.clone())
            .collect()
    }

    pub fn count_open(&self) -> OpenCounts {
        let mut open = 0;
        let mut blocking = 0;
        for q in &self.questions {
            if q.status == QuestionStatus::Open {
                open += 1;
                if q.blocking {
                    blocking += 1;
                }
            }
        }
        OpenCounts { open, blocking }
    }

    pub fn snapshot(&self) -> Vec<Question> {
        self.questions.clone()
    }

    fn roots_at(&self, code: &str, ancestor: &str) -> bool {
        if code == ancestor {
            return true;
        }
        if let Ok(q) = self.get(code) {
            if let Some(ref parent) = q.parent {
                return self.roots_at(parent, ancestor);
            }
        }
        false
    }

    fn children_of(&self, parent: Option<&str>) -> Vec<&Question> {
        self.questions
            .iter()
            .filter(|q| q.parent.as_deref() == parent)
            .collect()
    }

    fn branch<'a>(&'a self, question: &'a Question, depth: usize) -> Vec<TreeRow<'a>> {
        let mut rows = vec![TreeRow { question, depth }];
        for child in self.children_of(Some(&question.code)) {
            rows.extend(self.branch(child, depth + 1));
        }
        rows
    }

    fn next_code(&self, parent: Option<&str>) -> String {
        let siblings = self.children_of(parent).len();
        match parent {
            None => format!("Q{}", siblings + 1),
            Some(p) => {
                let letter = char::from(b'a' + (siblings as u8));
                format!("{p}{letter}")
            }
        }
    }
}

struct IndexedRound {
    number: usize,
    first_index: Option<usize>,
    messages: Vec<ThreadMessage>,
}

fn split_rounds(thread: &[ThreadMessage]) -> Vec<IndexedRound> {
    let mut rounds: Vec<IndexedRound> = Vec::new();
    for (idx, msg) in thread.iter().enumerate() {
        let starts_round = msg.from != MessageFrom::Agent || rounds.is_empty();
        if starts_round {
            let number = rounds.len() + 1;
            rounds.push(IndexedRound {
                number,
                first_index: Some(idx),
                messages: vec![msg.clone()],
            });
        } else if let Some(last) = rounds.last_mut() {
            last.messages.push(msg.clone());
        }
    }
    rounds
}

fn read_picks(answer: &str, options: &[QuestionOption]) -> Option<Vec<usize>> {
    let mut picks = Vec::new();
    let mut at = 0;
    let bytes = answer.as_bytes();
    while at < answer.len() {
        let b = bytes[at];
        if b < b'A' {
            return None;
        }
        let idx = (b - b'A') as usize;
        let opt = options.get(idx)?;
        let written = format!("{}. {}", char::from(b), opt.label);
        if !answer[at..].starts_with(&written) {
            return None;
        }
        picks.push(idx);
        at += written.len();
        if at == answer.len() {
            return Some(picks);
        }
        if !answer[at..].starts_with("; ") {
            return None;
        }
        at += 2;
    }
    None
}

fn letter_of(options: &[QuestionOption], label: &str) -> char {
    let idx = options
        .iter()
        .position(|opt| opt.label == label)
        .unwrap_or(0);
    char::from(b'A' + (idx as u8))
}

fn require_letters(
    options: &[QuestionOption],
    exclusive: &[Vec<String>],
) -> Result<(), BoardError> {
    let letters: Vec<String> = (0..options.len())
        .map(|i| char::from(b'A' + (i as u8)).to_string())
        .collect();
    for group in exclusive {
        for letter in group {
            if !letters.contains(letter) {
                return Err(BoardError::InvalidExclusiveOption {
                    unknown: letter.clone(),
                    available: if letters.is_empty() {
                        "none".to_string()
                    } else {
                        letters.join(", ")
                    },
                });
            }
        }
    }
    Ok(())
}
