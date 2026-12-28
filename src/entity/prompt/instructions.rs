//! File di istruzioni degli agenti (`CLAUDE.md`, `AGENTS.md`, `.claude/rules/*.md`, …): quali sono
//! attivi e il loro testo.

/// Testo di un file di istruzioni del workspace.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InstructionFile {
    /// Nome mostrato (`CLAUDE.md`, `AGENTS.md`, ...).
    pub name: String,
    pub text: String,
}

impl InstructionFile {
    pub fn new(name: impl Into<String>, text: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            text: text.into(),
        }
    }
}

/// File di istruzioni attivi alla radice del workspace (oltre alle regole in `.claude/rules/`).
pub const ACTIVE_WORKSPACE_INSTRUCTION_FILES: &[&str] = &[
    "CLAUDE.md",
    "CLAUDE.local.md",
    ".claude/CLAUDE.md",
    "AGENTS.md",
    "AGENTS.local.md",
    "AGENTS.override.md",
    "GEMINI.md",
    ".github/copilot-instructions.md",
];

/// Il nome di un file dentro `.claude/rules/` è una regola attiva (Markdown, non `.prompt.md`).
pub fn is_active_rule_file(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.ends_with(".md") && !lower.ends_with(".prompt.md")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn active_rule_file_accepts_markdown_and_rejects_prompt_files() {
        assert!(is_active_rule_file("rust.md"));
        assert!(is_active_rule_file("STYLE.MD"));
        assert!(!is_active_rule_file("x.prompt.md"));
        assert!(!is_active_rule_file("notes.txt"));
        assert!(ACTIVE_WORKSPACE_INSTRUCTION_FILES.contains(&"CLAUDE.md"));
        assert!(ACTIVE_WORKSPACE_INSTRUCTION_FILES.contains(&"AGENTS.md"));
    }
}
