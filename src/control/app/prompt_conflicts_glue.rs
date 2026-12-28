//! Finestra del prompt: conflitti fra il prompt scritto e i file di istruzioni (#173, I-38).
//!
//! Le regole pure di estrazione delle terne e confronto stanno in
//! `entity::prompt::instruction_conflicts`; qui si caricano in un thread e si tengono in cache i
//! file di istruzioni attivi del workspace (`CLAUDE.md`, `AGENTS.md`, `.claude/rules/*.md`, …) e
//! dell'utente, così la scrittura nel «Prima» non tocca mai il disco sul thread UI.
//!
//! I blocchi incollati (`material`) sono esclusi; le note sono sempre informative
//! (`NoteSeverity::Info`), rispettano le regole spente e `i18n.rs`, non bloccano mai «Invia», e
//! non girano quando nella finestra è aperto un file di istruzioni (#158).

use super::App;
use super::prompt_instructions_glue::read_instruction_file;
use super::prompt_secrets_glue::mask_notes;
use crate::boundary::ui::explorer::{NoteSeverity, PromptNote};
use crate::control::input::Wake;
use crate::entity::i18n::{Lang, fill_lang, t};
use crate::entity::prompt::instruction_conflicts::{Conflict, InstructionFile, find_conflicts};
use crate::entity::prompt::instructions::{
    ACTIVE_WORKSPACE_INSTRUCTION_FILES, is_active_rule_file,
};
use crate::entity::prompt::lint::{self, RuleId};
use crate::entity::prompt::review::Family;
use crate::entity::prompt::secret::KnownSecrets;
use std::collections::HashSet;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Intervallo minimo fra due letture dal disco nello stesso workspace.
const REFRESH_AFTER: Duration = Duration::from_secs(10);
/// Numero massimo di file letti da `.claude/rules/` per evitare scansioni sproporzionate.
const MAX_RULE_FILES: usize = 64;

const RULE_ID: &str = "conflitti_istruzioni";
const RULE_ID_EN: &str = "instruction-conflicts";

/// Stato e cache in memoria dei file di istruzioni per il controllo dei conflitti.
#[derive(Default)]
pub(super) struct PromptConflictsState {
    root: Option<PathBuf>,
    files: Vec<InstructionFile>,
    loaded_at: Option<Instant>,
    loading: bool,
    inbox: Arc<Mutex<Option<(Option<PathBuf>, Vec<InstructionFile>)>>>,
}

impl PromptConflictsState {
    /// File letti per il workspace dell'ultima analisi.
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
            .name("prompt-conflitti".into())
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

/// Le note sui conflitti con i file di istruzioni sono spente nel workspace.
pub(super) fn is_disabled(disabled: &[String]) -> bool {
    disabled.iter().any(|d| {
        d == RULE_ID
            || d == RULE_ID_EN
            || d == "instruction_conflicts"
            || d == RuleId::ContraddizioniRipetizioni.id()
    })
}

/// Maschera i tratti incollati con spazi, mantenendo identici gli offset in byte del testo
/// scritto e lasciando intatti i fine riga.
fn mask_pasted_bytes(text: &str, ranges: &[Range<usize>]) -> String {
    if ranges.is_empty() {
        return text.to_string();
    }
    text.char_indices()
        .flat_map(|(i, c)| {
            let masked = c != '\n' && ranges.iter().any(|r| r.contains(&i));
            std::iter::repeat_n(if masked { ' ' } else { c }, if masked { c.len_utf8() } else { 1 })
        })
        .collect()
}

/// Intervallo in byte della frase `sentence` dentro `written` (con gli stessi offset di `text`).
fn sentence_range(text: &str, written: &str, sentence: &str) -> Range<usize> {
    if sentence.is_empty() {
        return 0..0;
    }
    let Some(start) = written.find(sentence) else {
        return 0..0;
    };
    let end = start + sentence.len();
    if text.is_char_boundary(start) && text.is_char_boundary(end) {
        start..end
    } else {
        0..0
    }
}

fn format_conflict(c: &Conflict, lang: Lang) -> String {
    fill_lang(
        lang,
        "Possibile conflitto con {}: «{}»; il prompt chiede «{}».",
        &[&c.file, &c.rule, &c.prompt],
    )
}

/// Confronta la parte scritta di `text` (escludendo `material`) con `files` e produce note
/// informative nella lingua di `ctx`, rispettando le regole spente e oscurando i segreti noti.
pub(super) fn analyze(
    text: &str,
    material: &[Range<usize>],
    files: &[InstructionFile],
    ctx: &lint::Context,
    secrets: &KnownSecrets,
) -> Vec<PromptNote> {
    if files.is_empty()
        || text.trim().is_empty()
        || is_disabled(&ctx.disabled)
        || (ctx.answering_question && lint::is_short_answer(text))
    {
        return Vec::new();
    }
    let written = mask_pasted_bytes(text, material);
    if written.trim().is_empty() {
        return Vec::new();
    }
    let title = t(ctx.lang, "Conflitto con le istruzioni").to_string();
    let mut notes: Vec<PromptNote> = find_conflicts(&written, files)
        .into_iter()
        .map(|c| PromptNote {
            range: sentence_range(text, &written, &c.prompt),
            title: title.clone(),
            message: format_conflict(&c, ctx.lang),
            severity: NoteSeverity::Info,
            family: Family::ConflittoIstruzioni,
            action: None,
            secondary_action: None,
            choices: Vec::new(),
            files: Vec::new(),
        })
        .collect();
    mask_notes(&mut notes, secrets);
    notes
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

impl App {
    /// Sono arrivati nuovi file di istruzioni dal thread di caricamento: rifà l'analisi.
    pub(super) fn prompt_conflicts_arrived(&mut self) -> bool {
        self.prompt.conflicts.poll()
    }

    /// Segnala che un file di istruzioni è stato salvato e va riletto alla prossima analisi.
    pub(super) fn prompt_conflicts_invalidate(&mut self) {
        self.prompt.conflicts.invalidate();
    }

    /// Note informative sui possibili conflitti fra `text` (fuori da `material`) e i file di
    /// istruzioni attivi del workspace e dell'utente.
    pub(super) fn prompt_conflicts_notes(
        &mut self,
        text: &str,
        material: &[Range<usize>],
        ctx: &lint::Context,
        secrets: &KnownSecrets,
    ) -> Vec<PromptNote> {
        if text.trim().is_empty()
            || is_disabled(&ctx.disabled)
            || (ctx.answering_question && lint::is_short_answer(text))
        {
            return Vec::new();
        }
        let _ = self.prompt.conflicts.poll();
        let root = self
            .tabs
            .get(self.active)
            .map(|t| PathBuf::from(&t.cwd))
            .filter(|p| !p.as_os_str().is_empty());
        let waker = self.win.waker();
        self.prompt.conflicts.refresh(root, move || waker.wake(Wake::Usage));
        analyze(text, material, &self.prompt.conflicts.files, ctx, secrets)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::prompt::send::{SendCheck, Target, check_send};

    fn ctx(lang: Lang) -> lint::Context<'static> {
        lint::Context { lang, ..lint::Context::new() }
    }

    fn repo_files() -> Vec<InstructionFile> {
        vec![
            InstructionFile::new("CLAUDE.md", include_str!("../../../CLAUDE.md")),
            InstructionFile::new("AGENTS.md", include_str!("../../../AGENTS.md")),
        ]
    }

    #[test]
    fn i38_real_claude_and_agents_conflict_is_informative() {
        let files = repo_files();
        let prompt = "scrivi lo studio in `docs/kb/`";
        let notes = analyze(prompt, &[], &files, &ctx(Lang::It), &KnownSecrets::new());
        assert_eq!(notes.len(), 2, "{notes:#?}");
        assert_eq!(notes[0].title, "Conflitto con le istruzioni");
        assert!(notes[0].message.contains("CLAUDE.md"), "{}", notes[0].message);
        assert!(notes[0].message.contains("docs/studi/"), "{}", notes[0].message);
        assert!(notes[0].message.contains("docs/kb/"), "{}", notes[0].message);
        assert!(notes[1].message.contains("AGENTS.md"), "{}", notes[1].message);
        for n in &notes {
            assert_eq!(n.severity, NoteSeverity::Info);
            assert!(n.action.is_none());
            assert_eq!(&prompt[n.range.clone()], prompt);
        }
    }

    #[test]
    fn i38_no_false_positives_when_polarity_agrees_or_unrelated() {
        let files = repo_files();
        assert!(analyze("scrivi lo studio in `docs/studi/`", &[], &files, &ctx(Lang::It), &KnownSecrets::new()).is_empty());
        assert!(analyze("scrivi lo studio in `docs/studi/schede/`", &[], &files, &ctx(Lang::It), &KnownSecrets::new()).is_empty());
        assert!(analyze("aggiungi un pulsante nella barra", &[], &files, &ctx(Lang::It), &KnownSecrets::new()).is_empty());
        assert!(analyze("Non impostare CARGO_INCREMENTAL", &[], &files, &ctx(Lang::It), &KnownSecrets::new()).is_empty());
    }

    #[test]
    fn rules_files_and_pasted_blocks_work_correctly() {
        let files = [InstructionFile::new(".claude/rules/tests.md", "I test vanno in `tests/`.")];
        let pasted = "I test vanno in `src/log.txt`.\n";
        let written = "metti i test in `src/test/`";
        let full = format!("{pasted}{written}");
        let notes = analyze(&full, &[0..pasted.len()], &files, &ctx(Lang::It), &KnownSecrets::new());
        assert_eq!(notes.len(), 1, "{notes:#?}");
        assert_eq!(notes[0].severity, NoteSeverity::Info);
        assert!(notes[0].message.contains(".claude/rules/tests.md"));
        assert_eq!(&full[notes[0].range.clone()], written);

        // Se tutto è incollato non segnala nulla.
        assert!(analyze(&full, &[0..full.len()], &files, &ctx(Lang::It), &KnownSecrets::new()).is_empty());
    }

    #[test]
    fn respects_disabled_rules_short_answers_secrets_and_language() {
        let files = [InstructionFile::new("CLAUDE.md", "Gli studi vanno in `docs/studi/`.")];
        for id in ["conflitti_istruzioni", "instruction-conflicts", RuleId::ContraddizioniRipetizioni.id()] {
            let muted = lint::Context { disabled: vec![id.into()], ..ctx(Lang::It) };
            assert!(analyze("scrivi lo studio in `docs/kb/`", &[], &files, &muted, &KnownSecrets::new()).is_empty());
        }

        let short = lint::Context { answering_question: true, ..ctx(Lang::It) };
        assert!(analyze("metti lo studio in `docs/kb/`", &[], &files, &short, &KnownSecrets::new()).is_empty());

        let en = analyze("Write the study in `docs/kb/`", &[], &files, &ctx(Lang::En), &KnownSecrets::new());
        assert_eq!(en.len(), 1);
        assert_eq!(en[0].title, "Conflict with instructions");
        assert!(en[0].message.starts_with("Possible conflict with CLAUDE.md:"), "{}", en[0].message);
        assert_eq!(en[0].severity, NoteSeverity::Info);

        let mut secrets = KnownSecrets::new();
        secrets.push("TOKEN_SEGRETO", "segreto123");
        let with_secret = [InstructionFile::new("CLAUDE.md", "Gli studi vanno in `docs/segreto123/`.")];
        let masked = analyze("scrivi lo studio in `docs/kb/`", &[], &with_secret, &ctx(Lang::It), &secrets);
        assert_eq!(masked.len(), 1);
        assert!(!masked[0].message.contains("segreto123"), "{}", masked[0].message);
        assert!(masked[0].message.contains("‹TOKEN_SEGRETO›"), "{}", masked[0].message);
    }

    #[test]
    fn conflicts_never_block_send() {
        let files = repo_files();
        let notes = analyze("scrivi lo studio in `docs/kb/`", &[], &files, &ctx(Lang::It), &KnownSecrets::new());
        assert!(!notes.is_empty());
        assert!(notes.iter().all(|n| n.severity == NoteSeverity::Info && n.action.is_none()));
        let check = check_send(Target { agent: true, bracketed_paste: true, dialog: false, working: false });
        assert_eq!(check, SendCheck::Ready);
    }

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
