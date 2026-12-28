//! File `.prompt.md` del workspace: un prompt salvato come Markdown, che si apre nell'editor.

use std::path::Path;

/// Suffisso che riconosce un prompt come file del workspace.
const SUFFIX: &str = ".prompt.md";

/// Il file è un prompt `.prompt.md`? Suffisso in fondo al nome, maiuscole indifferenti; non basta
/// il solo `.prompt.md` né un file che finisce diversamente (`a.prompt.md.bak`).
pub fn is_prompt_path(path: &Path) -> bool {
    let Some(name) = path.file_name() else { return false };
    let lower = name.to_string_lossy().to_lowercase();
    lower.ends_with(SUFFIX) && lower.len() > SUFFIX.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn riconosce_il_suffisso_prompt_md() {
        assert!(is_prompt_path(Path::new("prompt.prompt.md")));
        assert!(is_prompt_path(Path::new(r"C:\Work\mio prompt.PROMPT.MD")));
        assert!(is_prompt_path(Path::new("spazi è unicode/prompt.prompt.md")));
        assert!(!is_prompt_path(Path::new("README.md")));
        assert!(!is_prompt_path(Path::new("prompt.md")));
        assert!(!is_prompt_path(Path::new(".prompt.md")));
        assert!(!is_prompt_path(Path::new("prompt.prompt.md.bak")));
        assert!(!is_prompt_path(Path::new("prompt.prompt.markdown")));
        assert!(!is_prompt_path(Path::new("")));
        assert!(is_prompt_path(Path::new("cartella.prompt.md")));
    }
}
