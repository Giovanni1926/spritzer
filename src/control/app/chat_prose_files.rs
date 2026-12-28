//! File di istruzioni attivi (`CLAUDE.md`, `AGENTS.md`, `.claude/rules/*.md`, …) del workspace e
//! dell'utente per «Analizza la prosa» (#275). Si leggono in un thread e si tengono in cache: la
//! finestra non aspetta mai il disco. Le loro regole si ricavano in `chat_prose_rules.rs`.

use crate::entity::prompt::instructions::{ACTIVE_WORKSPACE_INSTRUCTION_FILES, InstructionFile, is_active_rule_file};
use std::collections::HashSet;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Intervallo minimo fra due letture dal disco nello stesso workspace.
const REFRESH_AFTER: Duration = Duration::from_secs(10);
/// Numero massimo di file letti da `.claude/rules/` per evitare scansioni sproporzionate.
const MAX_RULE_FILES: usize = 64;
const MAX_BYTES: u64 = 200 * 1024;

/// File di istruzioni già letti e lettura in corso.
#[derive(Default)]
pub(super) struct FilesState {
    root: Option<PathBuf>,
    files: Vec<InstructionFile>,
    loaded_at: Option<Instant>,
    loading: bool,
    inbox: Arc<Mutex<Option<(Option<PathBuf>, Vec<InstructionFile>)>>>,
}

impl FilesState {
    /// File letti dall'ultima analisi.
    pub(super) fn files(&self) -> &[InstructionFile] {
        &self.files
    }

    /// Il thread sta ancora leggendo.
    pub(super) fn is_loading(&self) -> bool {
        self.loading
    }

    /// I file vanno riletti alla prossima [`Self::refresh`].
    pub(super) fn invalidate(&mut self) {
        self.loaded_at = None;
    }

    /// Ritira i file di istruzioni letti dal thread; `true` se la cache è cambiata.
    pub(super) fn poll(&mut self) -> bool {
        let Some((done_root, new_files)) = self.inbox.lock().unwrap_or_else(|e| e.into_inner()).take() else {
            return false;
        };
        self.loading = false;
        if done_root != self.root {
            self.loaded_at = None;
            return true;
        }
        if self.files != new_files {
            self.files = new_files;
            return true;
        }
        false
    }

    /// Rilegge in un thread i file di istruzioni di `root` e dell'utente, se è passato abbastanza
    /// dall'ultima volta; alla fine chiama `wake`.
    pub(super) fn refresh(&mut self, root: Option<PathBuf>, wake: impl FnOnce() + Send + 'static) {
        if self.root != root {
            self.root = root.clone();
            self.files.clear();
            self.loaded_at = None;
        }
        let stale = self.loaded_at.is_none_or(|at| at.elapsed() >= REFRESH_AFTER);
        if self.loading || !stale {
            return;
        }
        let inbox = self.inbox.clone();
        let spawned = std::thread::Builder::new()
            .name("prose-files".into())
            .spawn(move || {
                let user = std::env::var_os("USERPROFILE")
                    .or_else(|| std::env::var_os("HOME"))
                    .map(PathBuf::from);
                let files = load_instruction_files(root.as_deref(), user.as_deref());
                *inbox.lock().unwrap_or_else(|e| e.into_inner()) = Some((root, files));
                wake();
            });
        if spawned.is_ok() {
            self.loading = true;
            self.loaded_at = Some(Instant::now());
        }
    }
}

/// Testo di un file di istruzioni, con dimensione limitata; `None` se manca, è troppo grande o non
/// è UTF-8.
fn read_instruction_file(path: &Path) -> Option<String> {
    let mut bytes = Vec::new();
    std::fs::File::open(path).ok()?.take(MAX_BYTES + 1).read_to_end(&mut bytes).ok()?;
    if bytes.len() as u64 > MAX_BYTES {
        return None;
    }
    let text = String::from_utf8(bytes).ok()?;
    Some(text.strip_prefix('\u{feff}').unwrap_or(&text).replace("\r\n", "\n"))
}

fn push_file(
    path: &Path,
    label: String,
    seen: &mut HashSet<PathBuf>,
    out: &mut Vec<InstructionFile>,
) {
    let Ok(canon) = std::fs::canonicalize(path) else {
        return;
    };
    if !seen.insert(canon) {
        return;
    }
    if let Some(text) = read_instruction_file(path) {
        out.push(InstructionFile::new(label, text));
    }
}

/// Raccoglie ricorsivamente i file `.md` di regole dentro `dir`, ordinati per percorso relativo.
fn collect_rules_sorted(dir: &Path, prefix: &str) -> Vec<(String, PathBuf)> {
    let mut found = Vec::new();
    let mut stack = vec![(dir.to_path_buf(), String::new())];
    while let Some((cur, rel_dir)) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&cur) else {
            continue;
        };
        for entry in rd.flatten() {
            let Ok(ft) = entry.file_type() else {
                continue;
            };
            if ft.is_symlink() {
                continue;
            }
            let name = entry.file_name().to_string_lossy().into_owned();
            let rel = if rel_dir.is_empty() {
                name.clone()
            } else {
                format!("{rel_dir}/{name}")
            };
            if ft.is_dir() {
                stack.push((entry.path(), rel));
            } else if ft.is_file() && is_active_rule_file(&name) {
                found.push((format!("{prefix}/{rel}"), entry.path()));
                if found.len() >= MAX_RULE_FILES {
                    found.sort_by(|a, b| a.0.cmp(&b.0));
                    return found;
                }
            }
        }
    }
    found.sort_by(|a, b| a.0.cmp(&b.0));
    found
}

/// Legge i file di istruzioni attivi del workspace `root` e dell'utente `user`, evitando
/// duplicati e rispettando il limite di dimensione di `read_instruction_file`.
pub(super) fn load_instruction_files(
    root: Option<&Path>,
    user: Option<&Path>,
) -> Vec<InstructionFile> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    if let Some(root) = root {
        for rel in ACTIVE_WORKSPACE_INSTRUCTION_FILES {
            push_file(&root.join(rel), (*rel).to_string(), &mut seen, &mut out);
        }
        for (label, path) in collect_rules_sorted(&root.join(".claude").join("rules"), ".claude/rules") {
            push_file(&path, label, &mut seen, &mut out);
        }
    }
    if let Some(user) = user {
        push_file(
            &user.join(".claude").join("CLAUDE.md"),
            "~/.claude/CLAUDE.md".to_string(),
            &mut seen,
            &mut out,
        );
        for (label, path) in collect_rules_sorted(&user.join(".claude").join("rules"), "~/.claude/rules") {
            push_file(&path, label, &mut seen, &mut out);
        }
        push_file(
            &user.join(".codex").join("AGENTS.md"),
            "~/.codex/AGENTS.md".to_string(),
            &mut seen,
            &mut out,
        );
        push_file(
            &user.join(".gemini").join("GEMINI.md"),
            "~/.gemini/GEMINI.md".to_string(),
            &mut seen,
            &mut out,
        );
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loads_workspace_and_user_instruction_files_without_duplicates() {
        let base = std::env::temp_dir().join(format!("spritzer-conflitti-{}", std::process::id()));
        let ws = base.join("ws");
        let user = base.join("user");
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(ws.join(".claude").join("rules")).unwrap();
        std::fs::create_dir_all(user.join(".claude").join("rules")).unwrap();
        std::fs::create_dir_all(user.join(".codex")).unwrap();

        std::fs::write(ws.join("CLAUDE.md"), "\u{feff}Regola A\r\n").unwrap();
        std::fs::write(ws.join("AGENTS.md"), "Regola B\n").unwrap();
        std::fs::write(ws.join(".claude/rules/rust.md"), "Regola Rust\n").unwrap();
        std::fs::write(ws.join(".claude/rules/skip.prompt.md"), "Non è una regola\n").unwrap();
        std::fs::write(user.join(".claude/CLAUDE.md"), "Regola utente\n").unwrap();
        std::fs::write(user.join(".claude/rules/global.md"), "Regola globale\n").unwrap();
        std::fs::write(user.join(".codex/AGENTS.md"), "Regola Codex\n").unwrap();

        let loaded = load_instruction_files(Some(&ws), Some(&user));
        let names: Vec<&str> = loaded.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(
            names,
            [
                "CLAUDE.md",
                "AGENTS.md",
                ".claude/rules/rust.md",
                "~/.claude/CLAUDE.md",
                "~/.claude/rules/global.md",
                "~/.codex/AGENTS.md",
            ]
        );
        assert_eq!(loaded[0].text, "Regola A\n");

        // Se workspace e utente coincidono, nessuna lettura duplicata.
        let same = load_instruction_files(Some(&user), Some(&user));
        let same_names: Vec<&str> = same.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(
            same_names,
            [
                ".claude/CLAUDE.md",
                ".claude/rules/global.md",
                "~/.codex/AGENTS.md",
            ]
        );

        let _ = std::fs::remove_dir_all(&base);
    }
}
