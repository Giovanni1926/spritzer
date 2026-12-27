//! Finestra del prompt: suggerimento di una sessione nuova (#144, I-09). La regola pura è in
//! `entity::prompt::session::new_session`; qui si raccolgono i file a cui porta il prompt e i fatti
//! della sessione di destinazione (letti dal thread di `boundary::system::session_facts`).
//! Spritzer non scrive niente nel pane: la nota dice quale comando dare.
//!
//! Qui stanno anche il tempo che manca alla scadenza della cache e la nota di passaggio vicino
//! alla compattazione (#145; regole in `entity::prompt_cache`). Il tempo che scorre aggiorna
//! solo l'etichetta, con un timer alla prossima variazione e solo a finestra aperta.

use super::App;
use super::prompt_refs_glue::Found;
use crate::boundary::system::{session_facts, usage};
use crate::boundary::ui::explorer::{NoteSeverity, PromptNote};
use crate::entity::console::ConsoleKind;
use crate::entity::layout::PaneId;
use crate::entity::prompt::secret::KnownSecrets;
use crate::entity::prompt_cache::{self, CacheStatus, PassageFacts};
use crate::entity::agent_env::Target;
use crate::entity::i18n::{Lang, fill, lang, tr};
use crate::entity::prompt::resolve::{self, MentionKind, Note, Reference};
use crate::entity::prompt::review::Family;
use crate::entity::prompt::session::{NewSessionNote, SessionFacts, expired_note_for_lang, note_for_lang};
use std::ops::Range;

/// Timer alla prossima variazione dell'etichetta della cache.
pub(super) const CACHE_TIMER: usize = 0x5056;
/// Lunghezza massima di un comando nella nota di passaggio, dopo l'oscuramento.
const COMMAND_CHARS: usize = 200;

#[derive(Default)]
pub(super) struct SessionNoteState {
    /// Fatti della nota di passaggio mostrata (non oscurati, solo in memoria).
    passage: Option<PassageFacts>,
    /// Istante (secondi Unix) per cui è armato [`CACHE_TIMER`].
    cache_timer: Option<i64>,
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
            family: Family::SessioneNuova,
            action: None,
            secondary_action: None,
            choices: Vec::new(),
        })
    }

    /// Fatti della sessione cambiati (risposta nuova, `/clear` nel pane).
    pub(super) fn prompt_session_changed(&mut self) {
        // Risposta nuova dell'agente: un piano a passi in attesa può mandare il passo successivo.
        self.prompt_microplan_session_changed();
        // `/clear` nel pane: la sessione nuova non eredita i termini (#171).
        if self.prompt_terms_sync() && self.explorer.prompt_snapshot().is_some() {
            self.prompt_analyze_data();
        }
        if self.explorer.prompt_snapshot().is_some()
            && (self.prompt_session_suggestion() != self.prompt.session.shown
                || self.prompt_passage_facts() != self.prompt.session.passage
                || self.prompt_lint_outdated())
        {
            self.prompt_analyze_data();
        }
        self.prompt_cache_refresh(true);
        // Modello, sessione e contesto della barra vengono dagli stessi dati.
        if self.prompt_destination_bar_sync() {
            self.invalidate();
            self.dock_invalidate();
        }
    }

    fn prompt_dest_agent(&self) -> Option<(PaneId, Target)> {
        let dest = self.prompt.destination?;
        let pane = self.panes.get(&dest)?;
        let agent = match usage::detect(pane.app(), &pane.vt.title)? {
            usage::Agent::Claude => Target::Claude,
            usage::Agent::Codex => Target::Codex,
            usage::Agent::OpenCode => Target::OpenCode,
            usage::Agent::Copilot => Target::Copilot,
            usage::Agent::Antigravity => Target::Antigravity,
        };
        Some((dest, agent))
    }

    /// Etichetta della scadenza della cache della destinazione e timer alla prossima variazione.
    /// A finestra chiusa il timer si ferma.
    pub(super) fn prompt_cache_refresh(&mut self, invalidate: bool) {
        let open = self.explorer.find_console_kind(ConsoleKind::Prompt).is_some();
        let now = usage::unix_now();
        let status = self
            .prompt_dest_agent()
            .filter(|_| open)
            .and_then(|(dest, agent)| prompt_cache::cache_status(agent, session_facts::last_response_at(u64::from(dest.0)), now));
        let shown = self.config.prompt_cache_timer;
        let label = status.filter(|_| shown).map(|s| (cache_label(lang(), s), s.is_expired()));
        if self.explorer.set_prompt_cache(label) && invalidate {
            self.invalidate();
            self.dock_invalidate();
        }
        // Senza etichetta interessa solo la scadenza, per il suggerimento della sessione nuova.
        let wait = status.and_then(|s| if shown { Some(secs_to_change(s)) } else { s.remaining().map(|d| d.as_secs()) });
        let deadline = wait.map(|w| now + w as i64);
        if deadline == self.prompt.session.cache_timer {
            return;
        }
        match wait {
            // Mezzo secondo di margine: l'orologio si legge in secondi interi.
            Some(w) => self.win.set_timer(CACHE_TIMER, (w * 1000 + 500) as u32),
            None => self.win.kill_timer(CACHE_TIMER),
        }
        self.prompt.session.cache_timer = deadline;
    }

    pub(super) fn prompt_cache_tick(&mut self) {
        self.win.kill_timer(CACHE_TIMER);
        self.prompt.session.cache_timer = None;
        // Alla scadenza cambia il suggerimento: si rifà l'analisi solo in quel caso.
        if self.explorer.prompt_snapshot().is_some() && self.prompt_session_suggestion() != self.prompt.session.shown {
            self.prompt_analyze_data();
        }
        self.prompt_cache_refresh(true);
    }

    /// Fatti della nota di passaggio, solo con il contesto vicino alla compattazione automatica.
    fn prompt_passage_facts(&self) -> Option<PassageFacts> {
        let dest = self.prompt.destination?;
        passage_facts(&session_facts::snapshot(u64::from(dest.0))?)
    }

    /// Nota di passaggio dell'analisi in corso, con il testo (oscurato) che «Copia» porta negli
    /// appunti.
    pub(super) fn prompt_passage_analyzed(&mut self) -> Option<(PromptNote, String)> {
        let facts = self.prompt_passage_facts();
        self.prompt.session.passage = facts.clone();
        let facts = facts?;
        let counts = [facts.modified_files.len(), facts.commands.len(), facts.commits.len()].map(|n| n.to_string());
        let text = passage_text(facts, &self.prompt_known_secrets(), lang());
        let note = PromptNote {
            files: Vec::new(),
            range: 0..0,
            title: tr("Nota di passaggio").to_string(),
            message: fill(
                "Il contesto è vicino alla compattazione automatica: copia la nota (file: {}, comandi: {}, commit: {}) e incollala in una sessione nuova.",
                &[&counts[0], &counts[1], &counts[2]],
            ),
            severity: NoteSeverity::Suggestion,
            family: Family::NotaPassaggio,
            action: Some(tr("Copia").to_string()),
            secondary_action: None,
            choices: Vec::new(),
        };
        Some((note, text))
    }

    fn prompt_session_suggestion(&self) -> Option<NewSessionNote> {
        // Con una ricerca di simboli in corso non si sa ancora dove porta il prompt.
        if self.prompt.refs.searching() {
            return None;
        }
        let (dest, agent) = self.prompt_dest_agent()?;
        let pane = self.panes.get(&dest)?;
        let facts = session_facts::snapshot(u64::from(dest.0))?;
        suggestion(
            lang(),
            &self.prompt.session.files,
            &self.tabs.get(self.active)?.cwd,
            &facts,
            &pane.cwd,
            self.config.effective_prompt_new_session_tokens(),
            agent,
            usage::unix_now(),
        )
    }
}

fn passage_facts(facts: &SessionFacts) -> Option<PassageFacts> {
    if !prompt_cache::near_compaction(facts.context_tokens?, facts.autocompact_window.unwrap_or(0)) {
        return None;
    }
    let out = PassageFacts {
        modified_files: facts.modified.clone(),
        commands: facts.commands.clone(),
        commits: facts.commits.clone(),
    };
    (!out.is_empty()).then_some(out)
}

/// Testo della nota: i segreti noti si oscurano prima di accorciare i comandi, così un valore
/// non resta a metà.
fn passage_text(mut facts: PassageFacts, known: &KnownSecrets, lang: Lang) -> String {
    for f in &mut facts.modified_files {
        *f = known.obscure(f).text;
    }
    for c in &mut facts.commands {
        let masked = known.obscure(&c.command).text;
        c.command = match masked.char_indices().nth(COMMAND_CHARS) {
            Some((i, _)) => format!("{}…", &masked[..i]),
            None => masked,
        };
    }
    for c in &mut facts.commits {
        c.summary = known.obscure(&c.summary).text;
    }
    prompt_cache::passage_note(&facts, lang)
}

/// Minuti mostrati: per eccesso finché manca tempo, per difetto dopo la scadenza.
fn cache_label(lang: Lang, status: CacheStatus) -> String {
    match status {
        CacheStatus::Remaining(d) => crate::entity::i18n::fill_lang(lang, "cache: scade fra {} min", &[&d.as_secs().div_ceil(60).to_string()]),
        CacheStatus::Expired(d) if d.as_secs() < 60 => crate::entity::i18n::fill_lang(lang, "cache appena scaduta", &[]),
        CacheStatus::Expired(d) => crate::entity::i18n::fill_lang(lang, "cache scaduta da {} min", &[&(d.as_secs() / 60).to_string()]),
    }
}

/// Secondi fino alla prossima variazione di [`cache_label`].
fn secs_to_change(status: CacheStatus) -> u64 {
    match status {
        CacheStatus::Remaining(d) => d.as_secs().saturating_sub(1) % 60 + 1,
        CacheStatus::Expired(d) => 60 - d.as_secs() % 60,
    }
}

/// Regola applicata ai fatti della sessione. I percorsi del prompt sono relativi a `root`, quelli
/// della sessione a `cwd` quando ci stanno dentro: si confrontano sia così sia per intero, per
/// l'agente avviato in una sottocartella. Senza la dimensione del contesto non si suggerisce niente.
/// Con la cache scaduta a `now` la soglia non conta (#145).
fn suggestion(
    lang: Lang,
    prompt_files: &[String],
    root: &str,
    facts: &SessionFacts,
    cwd: &str,
    threshold: u64,
    agent: Target,
    now: i64,
) -> Option<NewSessionNote> {
    let context = facts.context_tokens?;
    let prompt = with_absolute(root, prompt_files.iter().map(String::as_str));
    let session = with_absolute(cwd, facts.files_touched().into_iter());
    if prompt_cache::cache_expired(agent, facts.last_response_at, now) {
        return expired_note_for_lang(lang, &prompt, &session, context, agent);
    }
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
        suggestion(Lang::It, &prompt, ROOT, facts, cwd, 100_000, Target::Claude, 0)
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
    fn expired_cache_suggests_below_the_threshold() {
        let mut f = facts(Some(20_000));
        f.last_response_at = Some(14 * 3_600);
        let prompt = vec!["src/other.rs".to_string()];
        let at = |agent, now| suggestion(Lang::It, &prompt, ROOT, &f, ROOT, 100_000, agent, now);
        assert!(at(Target::Claude, 14 * 3_600 + 40 * 60).is_none());
        assert!(at(Target::Claude, 15 * 3_600 + 600).is_some());
        assert!(at(Target::Codex, 15 * 3_600 + 600).is_none());
    }

    #[test]
    fn cache_label_and_next_change() {
        use std::time::Duration;
        let left = |s| CacheStatus::Remaining(Duration::from_secs(s));
        let gone = |s| CacheStatus::Expired(Duration::from_secs(s));
        assert_eq!(cache_label(Lang::It, left(1200)), "cache: scade fra 20 min");
        assert_eq!(cache_label(Lang::It, left(1199)), "cache: scade fra 20 min");
        assert_eq!(cache_label(Lang::It, gone(600)), "cache scaduta da 10 min");
        assert_eq!(cache_label(Lang::It, gone(30)), "cache appena scaduta");
        assert_eq!(secs_to_change(left(1200)), 60);
        assert_eq!(secs_to_change(left(1141)), 1);
        assert_eq!(secs_to_change(left(1)), 1);
        assert_eq!(secs_to_change(gone(0)), 60);
        assert_eq!(secs_to_change(gone(119)), 1);
    }

    #[test]
    fn passage_note_only_near_compaction_and_masked() {
        let mut f = facts(Some(100_000));
        f.autocompact_window = Some(200_000);
        f.record_command(&format!("deploy --password estate2024 {}", "x".repeat(300)), Some(0));
        assert!(passage_facts(&f).is_none());
        f.context_tokens = Some(170_000);
        let mut known = KnownSecrets::new();
        known.push("DB_PASSWORD", "estate2024");
        let text = passage_text(passage_facts(&f).expect("vicino"), &known, Lang::It);
        assert!(text.contains("‹DB_PASSWORD›") && !text.contains("estate2024"));
        assert!(text.contains('…') && text.contains("src/boundary/system/sql.rs"));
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
