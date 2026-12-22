//! Finestra del prompt: suggerimento di una sessione nuova (#144, I-09). La regola pura è in
//! `entity::prompt::session::new_session`; qui si raccolgono i file a cui porta il prompt e i fatti
//! della sessione di destinazione (letti dal thread di `boundary::system::session_facts`).
//! Spritzer non scrive niente nel pane: la nota dice quale comando dare.

use super::App;
use super::prompt_refs_glue::Found;
use crate::boundary::system::{session_facts, usage};
use crate::boundary::ui::explorer::{NoteSeverity, PromptNote};
use crate::entity::agent_env::Target;
use crate::entity::i18n::{Lang, fill, lang};
use crate::entity::prompt::resolve::{self, MentionKind, Note, Reference};
use crate::entity::prompt::session::{NewSessionNote, SessionFacts, note_for_lang};
use std::ops::Range;

#[derive(Default)]
pub(super) struct SessionNoteState {
    /// File a cui porta il prompt dell'ultima analisi, relativi alla radice del workspace.
    files: Vec<String>,
    /// Suggerimento mostrato: quando i fatti della sessione lo cambiano si rifà l'analisi.
    shown: Option<NewSessionNote>,
}

impl App {
    /// Nota dell'analisi in corso, con i file trovati dai riferimenti e quelli citati
    /// nell'incollato.
    pub(super) fn prompt_session_analyzed(
        &mut self,
        text: &str,
        pasted: &[Range<usize>],
        workspace: &[String],
        found: &Found,
    ) -> Option<PromptNote> {
        let mut files = found.files.clone();
        files.extend(pasted_files(text, pasted, workspace));
        self.prompt.session.files = files;
        let shown = self.prompt_session_suggestion();
        self.prompt.session.shown = shown.clone();
        shown.map(|n| PromptNote {
            files: Vec::new(),
            range: 0..0,
            title: fill("Sessione nuova: {}", &[n.command]),
            message: n.text,
            severity: NoteSeverity::Suggestion,
            action: None,
            choices: Vec::new(),
        })
    }

    /// Fatti della sessione cambiati (risposta nuova, `/clear` nel pane).
    pub(super) fn prompt_session_changed(&mut self) {
        if self.explorer.prompt_snapshot().is_some() && self.prompt_session_suggestion() != self.prompt.session.shown {
            self.prompt_analyze_now();
        }
    }

    fn prompt_session_suggestion(&self) -> Option<NewSessionNote> {
        // Con una ricerca di simboli in corso non si sa ancora dove porta il prompt.
        if self.prompt.refs.searching() {
            return None;
        }
        let dest = self.prompt.destination?;
        let pane = self.panes.get(&dest)?;
        let agent = match usage::detect(pane.app(), &pane.vt.title)? {
            usage::Agent::Claude => Target::Claude,
            usage::Agent::Codex => Target::Codex,
            usage::Agent::OpenCode => Target::OpenCode,
            usage::Agent::Copilot => Target::Copilot,
        };
        let facts = session_facts::snapshot(u64::from(dest.0))?;
        suggestion(
            lang(),
            &self.prompt.session.files,
            &self.tabs.get(self.active)?.cwd,
            &facts,
            &pane.cwd,
            self.config.effective_prompt_new_session_tokens(),
            agent,
        )
    }
}

/// Regola applicata ai fatti della sessione. I percorsi del prompt sono relativi a `root`, quelli
/// della sessione a `cwd` quando ci stanno dentro: si confrontano sia così sia per intero, per
/// l'agente avviato in una sottocartella. Senza la dimensione del contesto non si suggerisce niente.
fn suggestion(
    lang: Lang,
    prompt_files: &[String],
    root: &str,
    facts: &SessionFacts,
    cwd: &str,
    threshold: u64,
    agent: Target,
) -> Option<NewSessionNote> {
    let context = facts.context_tokens?;
    let prompt = with_absolute(root, prompt_files.iter().map(String::as_str));
    let session = with_absolute(cwd, facts.files_touched().into_iter());
    note_for_lang(lang, &prompt, &session, context, threshold, agent)
}

/// Ogni percorso com'è scritto e, se relativo, anche unito a `base`.
fn with_absolute<'a>(base: &str, paths: impl Iterator<Item = &'a str>) -> Vec<String> {
    let base = base.trim_end_matches(['/', '\\']);
    let mut out = Vec::new();
    for p in paths.filter(|p| !p.is_empty()) {
        out.push(p.to_string());
        let absolute = p.starts_with(['/', '\\']) || p.get(1..2) == Some(":");
        if !absolute && !base.is_empty() {
            out.push(format!("{base}/{p}"));
        }
    }
    out
}

/// File del workspace citati per percorso nei tratti incollati (stack trace, log).
fn pasted_files(text: &str, pasted: &[Range<usize>], workspace: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    if pasted.is_empty() {
        return out;
    }
    for m in resolve::extract(text).mentions {
        if m.kind != MentionKind::Path || !pasted.iter().any(|p| p.start < m.end && m.start < p.end) {
            continue;
        }
        let r = resolve::resolve_file(&m, workspace, "");
        out.extend(r.references.into_iter().filter_map(|r| match r {
            Reference::File { path, .. } => Some(path),
            _ => None,
        }));
        for n in r.notes {
            if let Note::Choose { candidates, .. } = n {
                out.extend(candidates.into_iter().filter_map(|c| c.file));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::prompt::session::LineRange;

    const ROOT: &str = r"C:\work\app";

    fn facts(context: Option<u64>) -> SessionFacts {
        let mut f = SessionFacts::default();
        f.record_read("src/entity/sql.rs", LineRange::whole());
        f.record_modified("src/boundary/system/sql.rs");
        f.context_tokens = context;
        f
    }

    fn run(prompt: &[&str], facts: &SessionFacts, cwd: &str) -> Option<NewSessionNote> {
        let prompt: Vec<String> = prompt.iter().map(|p| p.to_string()).collect();
        suggestion(Lang::It, &prompt, ROOT, facts, cwd, 100_000, Target::Claude)
    }

    #[test]
    fn suggests_only_for_unrelated_files_in_a_large_session() {
        let f = facts(Some(150_000));
        let note = run(&["src/boundary/system/usage.rs"], &f, ROOT).expect("nota attesa");
        assert_eq!(note.command, "/clear");
        assert!(run(&["src/entity/sql.rs"], &f, ROOT).is_none());
        assert!(run(&[], &f, ROOT).is_none());
        assert!(run(&["src/boundary/system/usage.rs"], &facts(Some(90_000)), ROOT).is_none());
    }

    #[test]
    fn no_note_without_context_as_after_clear() {
        assert!(run(&["src/a.rs"], &facts(None), ROOT).is_none());
        assert!(run(&["src/a.rs"], &SessionFacts::default(), ROOT).is_none());
    }

    #[test]
    fn agent_in_a_subfolder_shares_files_with_the_workspace() {
        let mut f = SessionFacts::default();
        f.record_read("sql.rs", LineRange::whole());
        f.context_tokens = Some(150_000);
        assert!(run(&["src/entity/sql.rs"], &f, r"C:\work\app\src\entity").is_none());
        assert!(run(&["src/other.rs"], &f, r"C:\work\app\src\entity").is_some());
    }

    #[test]
    fn paths_in_pasted_text_count_as_prompt_files() {
        let workspace = vec!["src/entity/sql.rs".to_string(), "src/a.rs".to_string()];
        let text = "guarda\npanicked at src/entity/sql.rs:12";
        let pasted = vec![7..text.len()];
        assert_eq!(pasted_files(text, &pasted, &workspace), ["src/entity/sql.rs"]);
        assert!(pasted_files(text, &[], &workspace).is_empty());
    }
}
