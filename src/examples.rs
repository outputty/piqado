use std::sync::OnceLock;

use regex::Regex;
use thiserror::Error;

use crate::board::QuestionOption;

/// Error returned when a question example or option context imports a relative path.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum ExampleError {
    #[error(
        "{where_label} imports {path}, which an empty folder does not have: keep the example, and paste in the definitions it uses so it runs as is."
    )]
    RelativeImport { where_label: String, path: String },
}

fn relative_import_regex() -> Option<&'static Regex> {
    static RE: OnceLock<Option<Regex>> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r#"(?m)(?:\bfrom\s+|\bimport\s*\(\s*|\brequire\s*\(\s*|^\s*import\s+)["'](\.{1,2}/[^"']*)["']"#).ok()
    })
    .as_ref()
}

fn other_label_regex() -> Option<&'static Regex> {
    static RE: OnceLock<Option<Regex>> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?i)^other\b").ok()).as_ref()
}

/// Refuses an example that imports a relative path (`./...` or `../...`), since
/// examples must run standalone in an empty folder.
pub fn assert_runs_alone(example: Option<&str>, where_label: &str) -> Result<(), ExampleError> {
    let Some(text) = example else {
        return Ok(());
    };
    if let Some(caps) = relative_import_regex().and_then(|re| re.captures(text)) {
        if let Some(m) = caps.get(1) {
            return Err(ExampleError::RelativeImport {
                where_label: where_label.to_string(),
                path: m.as_str().to_string(),
            });
        }
    }
    Ok(())
}

/// Validates that both the question's `example` and every option's `context` run alone.
pub fn assert_examples_run_alone(
    example: Option<&str>,
    options: &[QuestionOption],
) -> Result<(), ExampleError> {
    assert_runs_alone(example, "The example")?;
    for (idx, option) in options.iter().enumerate() {
        let letter = char::from(b'A' + (idx as u8));
        assert_runs_alone(
            option.context.as_deref(),
            &format!("Option {letter}'s context"),
        )?;
    }
    Ok(())
}

/// Strips any model-generated `"Other"` option (`/^other\b/i` on trimmed label),
/// because the UI always provides a freeform Ask/Notes box for the user's own words.
pub fn strip_other_options(options: Vec<QuestionOption>) -> Vec<QuestionOption> {
    let Some(re) = other_label_regex() else {
        return options;
    };
    options
        .into_iter()
        .filter(|opt| !re.is_match(opt.label.trim()))
        .collect()
}
