use std::path::Path;
use std::process::Stdio;

use tokio::process::Command;

use crate::agents::{summary_model, AgentError};
use crate::board::{QuestionBoard, ThreadMessage, SUMMARY_SHAPE};

pub const SUMMARY_WORDS: usize = 15;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SummaryTarget {
    Question(String),
    Section(String),
    SummarySteer,
}

#[derive(Debug, Clone)]
pub struct PendingSummaryJob {
    pub target: SummaryTarget,
    pub round: usize,
    pub subject: String,
    pub messages: Vec<ThreadMessage>,
}

/// Joins lines and enforces `<= max_words` words.
pub fn clamp_summary_words(raw: &str, max_words: usize) -> String {
    let joined = raw
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    joined
        .split_whitespace()
        .take(max_words)
        .collect::<Vec<_>>()
        .join(" ")
}

/// Collects every closed round (every round except the latest) across questions, sections,
/// and summary steering that does not yet have a `SUMMARY_SHAPE` summary.
pub fn collect_closed_rounds(board: &QuestionBoard) -> Vec<PendingSummaryJob> {
    let mut jobs = Vec::new();

    for q in board.snapshot() {
        if let Ok(rounds) = board.rounds_of(&q.code) {
            if rounds.len() > 1 {
                for r in &rounds[..rounds.len() - 1] {
                    if needs_summary(&r.messages) {
                        jobs.push(PendingSummaryJob {
                            target: SummaryTarget::Question(q.code.clone()),
                            round: r.number,
                            subject: format!("question {}, {}", q.code, q.question),
                            messages: r.messages.clone(),
                        });
                    }
                }
            }
        }
    }

    for sec in board.section_names() {
        if let Ok(rounds) = board.section_rounds(&sec) {
            if rounds.len() > 1 {
                for r in &rounds[..rounds.len() - 1] {
                    if needs_summary(&r.messages) {
                        jobs.push(PendingSummaryJob {
                            target: SummaryTarget::Section(sec.clone()),
                            round: r.number,
                            subject: format!("section {sec}"),
                            messages: r.messages.clone(),
                        });
                    }
                }
            }
        }
    }

    let steer_rounds = board.summary_rounds();
    if steer_rounds.len() > 1 {
        for r in &steer_rounds[..steer_rounds.len() - 1] {
            if needs_summary(&r.messages) {
                jobs.push(PendingSummaryJob {
                    target: SummaryTarget::SummarySteer,
                    round: r.number,
                    subject: "summary steering".to_string(),
                    messages: r.messages.clone(),
                });
            }
        }
    }

    jobs
}

fn needs_summary(messages: &[ThreadMessage]) -> bool {
    let Some(first) = messages.first() else {
        return false;
    };
    first.summary.is_none() || first.summary_shape.as_deref() != Some(SUMMARY_SHAPE)
}

/// Summarizes one round using `pi -p --no-session --thinking off` (Hydrogen model).
pub async fn summarize_with_pi(
    messages: &[ThreadMessage],
    subject: &str,
    cwd: &Path,
    available_models: &[String],
    session_model: Option<&str>,
    pi_bin: Option<&Path>,
) -> Result<String, AgentError> {
    let mut prompt_parts = vec![format!(
        "Write one line on what this exchange did, as actions in the past tense, at most {SUMMARY_WORDS} words. Name no speaker. Subject: {subject}. Reply with the line only."
    )];
    for m in messages {
        prompt_parts.push(format!("{:?}: {}", m.from, m.text));
    }
    let prompt = prompt_parts.join("\n\n");

    let bin = pi_bin.unwrap_or_else(|| Path::new("pi"));
    let mut cmd = Command::new(bin);
    cmd.arg("-p")
        .arg("--no-session")
        .arg("--thinking")
        .arg("off")
        .current_dir(cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());

    if let Some(m) = summary_model(available_models, session_model) {
        cmd.arg("--model").arg(m);
    }
    cmd.arg(prompt);

    let output = cmd.output().await.map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            AgentError::Unavailable
        } else {
            AgentError::Io(e)
        }
    })?;

    if !output.status.success() {
        return Err(AgentError::PiRpc(format!(
            "summary exited with status {}",
            output.status
        )));
    }

    let raw = String::from_utf8_lossy(&output.stdout);
    let clamped = clamp_summary_words(&raw, SUMMARY_WORDS);
    if clamped.is_empty() {
        return Err(AgentError::PiRpc("summary produced empty output".into()));
    }
    Ok(clamped)
}

/// Processes all closed rounds on `board` serially using `summarizer`.
/// If `AgentError::Unavailable` is returned, degrades gracefully and stops queuing without error.
pub async fn process_closed_rounds_serially<F, Fut>(
    board: &mut QuestionBoard,
    mut summarizer: F,
) -> Result<usize, AgentError>
where
    F: FnMut(PendingSummaryJob) -> Fut,
    Fut: std::future::Future<Output = Result<String, AgentError>>,
{
    let jobs = collect_closed_rounds(board);
    let mut completed = 0;

    for job in jobs {
        match summarizer(job.clone()).await {
            Ok(raw) => {
                let summary = clamp_summary_words(&raw, SUMMARY_WORDS);
                match job.target {
                    SummaryTarget::Question(ref code) => {
                        let _ = board.summarize(code, job.round, summary);
                    }
                    SummaryTarget::Section(ref sec) => {
                        let _ = board.summarize_section(sec, job.round, summary);
                    }
                    SummaryTarget::SummarySteer => {
                        board.summarize_steer(job.round, summary);
                    }
                }
                completed += 1;
            }
            Err(AgentError::Unavailable) => {
                // Graceful degradation when neither MCP sampling nor pi CLI is available.
                break;
            }
            Err(e) => return Err(e),
        }
    }

    Ok(completed)
}
