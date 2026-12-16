use sha2::{Digest, Sha256};

const QUESTIONS_SKILL_MD: &str = include_str!("../../skills/questions/SKILL.md");
const TASKS_SKILL_MD: &str = include_str!("../../skills/tasks/SKILL.md");
const SESSIONS_SKILL_MD: &str = include_str!("../../skills/sessions/SKILL.md");

/// A single file belonging to a bundled skill, with its URI and SHA-256 digest.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkillFileEntry {
    pub uri: String,
    pub name: String,
    pub mime_type: &'static str,
    pub content: &'static str,
    pub digest: String,
    pub size: u64,
}

/// Pure domain/service representation of a bundled piqado skill.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BundledSkill {
    pub name: String,
    pub description: String,
    /// Canonical skill entry-point URI: `skill://<name>/SKILL.md`.
    pub uri: String,
    /// Directory URI: `skill://<name>/`.
    pub dir_uri: String,
    pub files: Vec<SkillFileEntry>,
}

/// Application service serving piqado's bundled skills with deterministic SHA-256 digests.
///
/// Pure Rust with zero MCP/HTTP/DB dependencies; `src/mcp/skills.rs` adapts this service
/// to MCP 2.0 SEP-2640 (`io.modelcontextprotocol/skills`).
#[derive(Debug, Clone)]
pub struct SkillService {
    skills: Vec<BundledSkill>,
}

impl Default for SkillService {
    fn default() -> Self {
        Self::new()
    }
}

impl SkillService {
    pub fn new() -> Self {
        let skills = vec![
            build_skill("questions", QUESTIONS_SKILL_MD),
            build_skill("tasks", TASKS_SKILL_MD),
            build_skill("sessions", SESSIONS_SKILL_MD),
        ];
        Self { skills }
    }

    pub fn list(&self) -> &[BundledSkill] {
        &self.skills
    }

    pub fn get_by_uri(&self, uri: &str) -> Option<&BundledSkill> {
        self.skills.iter().find(|s| s.uri == uri)
    }

    pub fn get_by_name(&self, name: &str) -> Option<&BundledSkill> {
        self.skills.iter().find(|s| s.name == name)
    }

    pub fn read_file(&self, uri: &str) -> Option<&SkillFileEntry> {
        self.skills
            .iter()
            .flat_map(|s| s.files.iter())
            .find(|f| f.uri == uri)
    }

    /// Return direct file entries for a skill directory URI (`skill://<name>` or `skill://<name>/`).
    pub fn read_directory(&self, uri: &str) -> Option<&[SkillFileEntry]> {
        let normalized = uri.trim_end_matches('/');
        self.skills
            .iter()
            .find(|s| s.dir_uri.trim_end_matches('/') == normalized)
            .map(|s| s.files.as_slice())
    }
}

pub fn sha256_digest(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    format!("sha256:{}", hex::encode(hasher.finalize()))
}

fn build_skill(default_name: &str, markdown: &'static str) -> BundledSkill {
    let (fm_name, fm_desc) = parse_frontmatter(markdown);
    let name = fm_name.unwrap_or_else(|| default_name.to_string());
    let description = fm_desc.unwrap_or_else(|| format!("Piqado {name} skill"));
    let dir_uri = format!("skill://{name}/");
    let uri = format!("skill://{name}/SKILL.md");
    let bytes = markdown.as_bytes();
    let entry = SkillFileEntry {
        uri: uri.clone(),
        name: "SKILL.md".to_string(),
        mime_type: "text/markdown",
        content: markdown,
        digest: sha256_digest(bytes),
        size: bytes.len() as u64,
    };
    BundledSkill {
        name,
        description,
        uri,
        dir_uri,
        files: vec![entry],
    }
}

fn parse_frontmatter(markdown: &str) -> (Option<String>, Option<String>) {
    let Some(rest) = markdown.strip_prefix("---\n") else {
        return (None, None);
    };
    let Some((header, _)) = rest.split_once("\n---") else {
        return (None, None);
    };

    let mut name = None;
    let mut description = None;
    for line in header.lines() {
        let trimmed = line.trim();
        if let Some(val) = trimmed.strip_prefix("name:") {
            name = Some(unquote(val.trim()));
        } else if let Some(val) = trimmed.strip_prefix("description:") {
            description = Some(unquote(val.trim()));
        }
    }
    (name, description)
}

fn unquote(val: &str) -> String {
    let s = val.trim();
    if s.len() >= 2
        && ((s.starts_with('"') && s.ends_with('"')) || (s.starts_with('\'') && s.ends_with('\'')))
    {
        s[1..s.len() - 1].to_string()
    } else {
        s.to_string()
    }
}
