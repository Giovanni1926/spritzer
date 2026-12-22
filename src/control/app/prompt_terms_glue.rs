//! Finestra del prompt: indice momentaneo dei termini (#171, I-37). La mappa e le sue regole
//! stanno in `entity::prompt::glossary`; qui si tiene una mappa per sessione di destinazione, si
//! riapplicano le scelte di «Scegli», i termini confermati diventano riferimenti, un termine che
//! porta altrove lascia una nota e il «Prima» riceve i termini da completare.
//!
//! La sessione è il pane di destinazione con l'identificativo della sessione dell'agente
//! (`session_facts`, letto da un thread): `/clear`, la fine della sessione e la chiusura del pane
//! la svuotano. L'indice sta solo in memoria.
//!
//! Un termine nuovo a parole entra quando lo scrivi con la sua destinazione fra parentesi
//! («il pannello del consumo (`usage.rs`)»); i simboli e le tabelle entrano con la risoluzione
//! (probabili) e con «Scegli» (confermati). Solo i confermati cambiano il «Dopo».

use super::App;
use super::prompt_refs_glue::{Found, link, mention_note, note};
use crate::boundary::system::session_facts;
use crate::boundary::ui::explorer::{NoteSeverity, PromptNote};
use crate::entity::console::{Console, ConsoleKind};
use crate::entity::i18n::{fill, tr};
use crate::entity::layout::PaneId;
use crate::entity::prompt::emit;
use crate::entity::prompt::glossary::{
    self, Confidence, Destination, Glossary, Lookup, Origin, TermKind, extract_terms, is_clear_command, normalize,
};
use crate::entity::prompt::resolve::{Candidate, CandidateKind, Mention, MentionKind, Note, Reference};
use crate::entity::prompt::secret::KnownSecrets;
use std::collections::HashMap;
use std::ops::Range;
use std::path::Path;

/// Parole al massimo di un'occorrenza di un termine nel testo, articoli compresi.
const MAX_TERM_WORDS: usize = 8;

#[derive(Default)]
pub(super) struct PromptTermsState {
    /// Mappa dei termini, una per chiave di sessione ([`PromptTermsState::key`]).
    pub(super) glossary: Glossary,
    /// Candidato scelto in «Scegli» per (sessione, menzione), con la radice del workspace.
    choices: HashMap<(String, String), (String, Candidate)>,
    /// Sessione dell'agente nota per ogni pane usato.
    sessions: HashMap<PaneId, Option<String>>,
    /// Collegamenti dell'ultima analisi, che entrano nell'indice solo con l'invio.
    pending: Vec<(String, Destination, Confidence)>,
    /// Destinazioni uniche delle menzioni dell'ultima analisi, con il tratto nel testo.
    targets: Vec<(Range<usize>, Destination)>,
}

/// Chiave della scelta: i nomi di codice come sono scritti, i termini a parole normalizzati.
fn choice_key(mention: &str) -> String {
    if mention.contains(' ') { normalize(mention) } else { mention.to_string() }
}

/// Un termine o una destinazione con un segreto noto non entrano nell'indice.
fn has_secret(secrets: &KnownSecrets, texts: [&str; 2]) -> bool {
    texts.iter().any(|t| secrets.obscure(t).text != *t)
}

/// La destinazione esiste ancora: un file cancellato o rinominato non si riusa.
fn still_there(root: &str, destination: &Destination) -> bool {
    match destination {
        Destination::File(path) => Path::new(root).join(path).exists(),
        _ => true,
    }
}

fn destination_of(reference: &Reference) -> Option<Destination> {
    match reference {
        Reference::File { path, .. } => Some(Destination::File(path.clone())),
        Reference::Table { name, .. } => Some(Destination::Table(name.clone())),
        _ => None,
    }
}

/// Prima occorrenza scritta a mano di `term` in `text`, con articoli e plurali.
fn find_term(text: &str, term: &str, pasted: &[Range<usize>]) -> Option<Range<usize>> {
    let key = normalize(term);
    let mut words: Vec<Range<usize>> = Vec::new();
    let mut start = None;
    for (i, c) in text.char_indices().chain([(text.len(), ' ')]) {
        match (c.is_alphanumeric(), start) {
            (true, None) => start = Some(i),
            (false, Some(s)) => {
                words.push(s..i);
                start = None;
            }
            _ => {}
        }
    }
    for (i, first) in words.iter().enumerate() {
        if normalize(&text[first.clone()]).is_empty() {
            continue;
        }
        for last in words.iter().skip(i).take(MAX_TERM_WORDS) {
            let range = first.start..last.end;
            let free = !pasted.iter().any(|p| p.start < range.end && range.start < p.end);
            if free && !key.is_empty() && normalize(&text[range.clone()]) == key {
                return Some(range);
            }
        }
    }
    None
}

/// Il gruppo nominale subito prima della parentesi che contiene `target` («termine (`x.rs`)»).
fn apposed_term(text: &str, target: &Range<usize>) -> Option<(String, Range<usize>)> {
    let quoting = |c: char| c == ' ' || c == '`';
    if !text.get(target.end..)?.trim_start_matches(quoting).starts_with(')') {
        return None;
    }
    let before = text.get(..target.start)?.trim_end_matches(quoting).strip_suffix('(')?.trim_end();
    let line = before.rsplit('\n').next()?;
    let term = extract_terms(line).into_iter().rfind(|t| t.kind == glossary::TermKind::NounGroup)?;
    let start = before.len().checked_sub(term.text.len())?;
    (before.get(start..) == Some(term.text.as_str())).then(|| (term.text, start..before.len()))
}

fn elsewhere_note(range: Range<usize>, message: String) -> PromptNote {
    PromptNote {
        range,
        title: tr("Porta altrove").to_string(),
        message,
        severity: NoteSeverity::Warning,
        action: None,
        choices: Vec::new(),
        files: Vec::new(),
    }
}

fn gone(term: &str, previous: &str) -> String {
    fill("«{}» in questa sessione portava a {}, che non c'è più", &[term, previous])
}

fn moved(term: &str, previous: &str, now: &str) -> String {
    fill("«{}» in questa sessione portava a {}, ora a {}", &[term, previous, now])
}

fn push_note(out: &mut Found, range: Range<usize>, message: String) {
    if !out.notes.iter().any(|(n, _)| n.message == message) {
        out.notes.push((elsewhere_note(range, message), super::prompt_refs_glue::RefAction::Nothing));
    }
}

impl PromptTermsState {
    /// Chiave della sessione del pane: senza destinazione o senza transcript resta a sé.
    pub(super) fn key(&self, pane: Option<PaneId>) -> String {
        let session = pane.and_then(|p| self.sessions.get(&p)).and_then(Option::as_deref).unwrap_or_default();
        format!("{}:{session}", pane.map_or(0, |p| p.0))
    }

    /// Sessione letta per il pane (`None` = non ancora letta). Una sessione diversa svuota i
    /// termini; il primo identificativo eredita quelli raccolti prima. True se la chiave cambia.
    fn observe(&mut self, pane: PaneId, seen: Option<Option<String>>) -> bool {
        let Some(new) = seen else { return false };
        let old = self.sessions.get(&pane).cloned().flatten();
        if old == new {
            return false;
        }
        let from = self.key(Some(pane));
        if old.is_some() {
            self.drop_key(&from);
        }
        self.sessions.insert(pane, new);
        if old.is_none() {
            let to = self.key(Some(pane));
            self.glossary.rename_session(&from, &to);
            let mine: Vec<_> = self.choices.keys().filter(|k| k.0 == from).cloned().collect();
            for k in mine {
                if let Some(v) = self.choices.remove(&k) {
                    self.choices.insert((to.clone(), k.1), v);
                }
            }
        }
        true
    }

    fn drop_key(&mut self, key: &str) {
        self.glossary.clear_session(key);
        self.choices.retain(|k, _| k.0 != key);
    }

    /// Sessione finita, `/clear`, pane chiuso o tornato alla shell.
    fn forget(&mut self, pane: PaneId) {
        let key = self.key(Some(pane));
        self.drop_key(&key);
        self.sessions.remove(&pane);
    }

    fn choose(&mut self, pane: Option<PaneId>, mention: &str, root: &str, c: Candidate, secrets: &KnownSecrets) {
        if let Some(p) = pane {
            self.sessions.entry(p).or_default();
        }
        let key = self.key(pane);
        let destination = match (&c.kind, &c.file) {
            (CandidateKind::Table { .. }, _) => Destination::Table(c.label()),
            (_, Some(file)) => Destination::File(file.clone()),
            _ => Destination::Symbol(c.name.clone()),
        };
        if !has_secret(secrets, [mention, destination.text()]) {
            self.glossary.choose(&key, mention, destination);
        }
        self.choices.insert((key, choice_key(mention)), (root.to_string(), c));
    }

    fn choice(&self, key: &str, mention: &str, root: &str) -> Option<&Candidate> {
        self.choices.get(&(key.to_string(), choice_key(mention))).filter(|(r, _)| r == root).map(|(_, c)| c)
    }

    /// Prompt inviato: `/clear` svuota, altrimenti entrano i collegamenti dell'analisi.
    fn sent(&mut self, pane: PaneId, text: &str, secrets: &KnownSecrets) {
        if is_clear_command(text) {
            self.forget(pane);
            return;
        }
        self.sessions.entry(pane).or_default();
        let key = self.key(Some(pane));
        self.glossary.observe_prompt(&key, text);
        for (term, destination, state) in std::mem::take(&mut self.pending) {
            let same = self.glossary.lookup(&key, &term).destination() == Some(&destination);
            let upgrade = state == Confidence::Confirmed;
            if (same && !upgrade) || has_secret(secrets, [&term, destination.text()]) {
                continue;
            }
            self.glossary.record(&key, &term, destination, Origin::Resolution, state);
        }
    }

    /// Termini della sessione da completare: prima i confermati, poi i più ricorrenti.
    fn hints(&self, key: &str) -> Vec<(String, String)> {
        let mut entries: Vec<_> = self.glossary.entries(key).collect();
        entries.sort_by_key(|e| (e.state != Confidence::Confirmed, std::cmp::Reverse(e.count)));
        let mut out: Vec<(String, String)> = Vec::new();
        for e in entries {
            if !out.iter().any(|(t, _)| *t == e.term) {
                out.push((e.term.clone(), e.destination.text().to_string()));
            }
        }
        out
    }

    /// Menzione risolta verso un solo bersaglio: simboli e tabelle entrano come probabili; se il
    /// bersaglio non è più quello dell'indice resta una nota.
    fn resolved(&mut self, key: &str, m: &Mention, references: &[Reference], out: &mut Found) {
        let [reference] = references else { return };
        let Some(destination) = destination_of(reference) else { return };
        let range = m.start..m.end;
        self.targets.push((range.clone(), destination.clone()));
        if !matches!(m.kind, MentionKind::Symbol | MentionKind::Table) {
            return;
        }
        if let Some(previous) = self.glossary.lookup(key, &m.text).destination()
            && *previous != destination
        {
            push_note(out, range, moved(&m.text, previous.text(), destination.text()));
        }
        self.pending.push((m.text.clone(), destination, Confidence::Probable));
    }

    /// Termini a parole del testo: nuovi fra parentesi, confermati nel «Dopo», più bersagli
    /// probabili in «Scegli», nota per ciò che porta altrove.
    fn apply(&mut self, key: &str, root: &str, text: &str, pasted: &[Range<usize>], out: &mut Found) {
        let mut taught: Vec<String> = Vec::new();
        for (target, destination) in std::mem::take(&mut self.targets) {
            let Some((term, range)) = apposed_term(text, &target) else { continue };
            if pasted.iter().any(|p| p.start < range.end && range.start < p.end) {
                continue;
            }
            let previous = self.glossary.lookup(key, &term).destination().cloned();
            let state = match previous {
                Some(p) if p != destination => {
                    push_note(out, range, moved(&term, p.text(), destination.text()));
                    Confidence::Probable
                }
                _ => Confidence::Confirmed,
            };
            taught.push(normalize(&term));
            self.pending.push((term, destination, state));
        }

        let mut terms: Vec<String> = self.glossary.entries(key).map(|e| e.term.clone()).filter(|t| t.contains(' ')).collect();
        terms.dedup();
        // Le etichette fra virgolette di una sola parola valgono solo se citate fra virgolette.
        terms.extend(extract_terms(text).into_iter().filter(|t| t.kind == TermKind::Quoted).map(|t| t.text));
        let mut seen: Vec<String> = taught;
        for term in terms {
            let norm = normalize(&term);
            if seen.contains(&norm) {
                continue;
            }
            seen.push(norm);
            let Some(range) = find_term(text, &term, pasted) else { continue };
            if out.resolved.iter().any(|r| r.start < range.end && range.start < r.end) {
                continue;
            }
            let written = text[range.clone()].to_string();
            match self.glossary.lookup(key, &term) {
                Lookup::One { destination, state: Confidence::Confirmed, .. } => {
                    if !still_there(root, &destination) {
                        push_note(out, range, gone(&term, destination.text()));
                        continue;
                    }
                    let chosen = self.choice(key, &term, root).cloned();
                    out.resolved.push(range.clone());
                    let target = chosen.as_ref().map_or_else(|| destination.text().to_string(), Candidate::label);
                    if let Destination::File(path) = &destination {
                        out.files.push(path.clone());
                        let l = chosen.as_ref().and_then(link).or_else(|| link(&Candidate::file(path.as_str())));
                        if let Some(l) = l {
                            out.mentions.push(mention_note(range, l));
                        }
                    }
                    out.references.push(emit::Reference::code(written, target));
                }
                Lookup::Many(list) => {
                    let candidates: Vec<Candidate> = list
                        .iter()
                        .filter(|d| matches!(d, Destination::File(_)) && still_there(root, d))
                        .map(|d| Candidate::file(d.text()))
                        .collect();
                    if candidates.len() > 1 {
                        out.files.extend(candidates.iter().filter_map(|c| c.file.clone()));
                        out.notes.push(note(Note::Choose { mention: term.clone(), candidates }, range));
                    }
                }
                _ => {}
            }
        }
        // Incoerenze registrate con l'ultimo invio.
        for n in self.glossary.notes(key) {
            let glossary::Note::Elsewhere { term, previous, other } = n;
            if let Some(range) = find_term(text, term, pasted) {
                push_note(out, range, moved(term, previous.text(), other.text()));
            }
        }
    }
}

impl App {
    /// Allinea le sessioni note a quelle dei pane; true se i termini di qualcuna sono cambiati.
    pub(super) fn prompt_terms_sync(&mut self) -> bool {
        let mut panes: Vec<PaneId> = self.prompt.terms.sessions.keys().copied().collect();
        if let Some(dest) = self.prompt.destination
            && !panes.contains(&dest)
        {
            panes.push(dest);
        }
        let mut changed = false;
        for id in panes {
            if self.panes.get(&id).is_none_or(|p| p.back_to_shell()) {
                if self.prompt.terms.sessions.contains_key(&id) {
                    self.prompt.terms.forget(id);
                    changed = true;
                }
            } else {
                changed |= self.prompt.terms.observe(id, session_facts::session_id(u64::from(id.0)));
            }
        }
        changed
    }

    /// Fine della sessione dall'hook (`SessionEnd`, anche con `/clear`).
    pub(super) fn prompt_terms_forget(&mut self, pane: PaneId) {
        self.prompt.terms.forget(pane);
        if self.explorer.prompt_snapshot().is_some() && self.prompt.destination == Some(pane) {
            self.prompt_analyze_now();
        }
    }

    /// Inizio di un'analisi.
    pub(super) fn prompt_terms_begin(&mut self) {
        self.prompt_terms_sync();
        self.prompt.terms.pending.clear();
        self.prompt.terms.targets.clear();
    }

    /// Scelta di questa sessione per la menzione `m`, se il suo bersaglio esiste ancora; un simbolo
    /// riprende la riga attuale della definizione.
    pub(super) fn prompt_terms_choice(&mut self, root: &str, m: &Mention, out: &mut Found) -> Option<Candidate> {
        let key = self.prompt.terms.key(self.prompt.destination);
        let c = self.prompt.terms.choice(&key, &m.text, root)?.clone();
        let current = match (&c.kind, &c.file) {
            (CandidateKind::Table { .. }, _) | (_, None) => Some(c.clone()),
            (CandidateKind::Symbol(_), Some(file)) => match self.prompt_symbol(root, &c.name) {
                Some((exact, _)) => exact.into_iter().filter(|d| d.file.as_ref() == Some(file)).min_by_key(|d| d.line != c.line),
                // Ricerca in corso: intanto vale la scelta.
                None => Some(c.clone()),
            },
            (_, Some(file)) => Path::new(root).join(file).exists().then(|| c.clone()),
        };
        if current.is_none() {
            push_note(out, m.start..m.end, gone(&m.text, &c.label()));
        }
        current
    }

    pub(super) fn prompt_terms_resolved(&mut self, m: &Mention, references: &[Reference], out: &mut Found) {
        let key = self.prompt.terms.key(self.prompt.destination);
        self.prompt.terms.resolved(&key, m, references, out);
    }

    pub(super) fn prompt_terms_apply(&mut self, root: &str, text: &str, pasted: &[Range<usize>], out: &mut Found) {
        let key = self.prompt.terms.key(self.prompt.destination);
        self.prompt.terms.apply(&key, root, text, pasted, out);
    }

    /// Scelta già fatta in questa sessione per un termine a parole (per esempio da `describe`),
    /// se il file esiste ancora.
    pub(super) fn prompt_terms_choice_by_name(&self, root: &str, name: &str) -> Option<Candidate> {
        let key = self.prompt.terms.key(self.prompt.destination);
        let c = self.prompt.terms.choice(&key, name, root)?.clone();
        match &c.file {
            Some(file) if !Path::new(root).join(file).exists() => None,
            _ => Some(c),
        }
    }

    pub(super) fn prompt_terms_choose(&mut self, mention: &str, c: Candidate) {
        let secrets = self.prompt_known_secrets();
        let root = self.prompt.refs.root().to_string();
        self.prompt.terms.choose(self.prompt.destination, mention, &root, c, &secrets);
    }

    /// Il prompt `text` è partito verso la destinazione.
    pub(super) fn prompt_terms_sent(&mut self, text: &str) {
        let Some(dest) = self.prompt.destination else { return };
        let secrets = self.prompt_known_secrets();
        self.prompt.terms.sent(dest, text, &secrets);
        if let Some(c) = self.explorer.find_console_kind(ConsoleKind::Prompt) {
            self.prompt_terms_show(c);
        }
    }

    /// Passa al «Prima» i termini della sessione da completare.
    pub(super) fn prompt_terms_show(&mut self, console: Console) {
        let key = self.prompt.terms.key(self.prompt.destination);
        let hints = self.prompt.terms.hints(&key);
        self.explorer.set_prompt_terms(console, hints);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::prompt::resolve;
    use std::path::PathBuf;

    const PANE: PaneId = PaneId(3);
    const TEACH: &str = "nel pannello del consumo (`src/usage.rs`) la percentuale è sbagliata";
    const ASK: &str = "il pannello del consumo non si aggiorna";

    /// Workspace finto in una cartella temporanea.
    fn workspace(name: &str, files: &[&str]) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("spritzer-terms-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("src")).unwrap();
        for f in files {
            std::fs::write(dir.join(f), "x").unwrap();
        }
        dir
    }

    fn analyze(s: &mut PromptTermsState, root: &Path, text: &str) -> Found {
        let mut out = Found::default();
        let key = s.key(Some(PANE));
        s.pending.clear();
        s.targets.clear();
        let files: Vec<String> = ["src/usage.rs", "src/other.rs"].iter().filter(|f| root.join(f).exists()).map(|f| f.to_string()).collect();
        for m in resolve::extract(text).mentions.iter().filter(|m| m.kind == MentionKind::Path) {
            let r = resolve::resolve_file(m, &files, "");
            s.resolved(&key, m, &r.references, &mut out);
        }
        s.apply(&key, &root.to_string_lossy(), text, &[], &mut out);
        out
    }

    fn send(s: &mut PromptTermsState, root: &Path, text: &str) {
        analyze(s, root, text);
        s.sent(PANE, text, &KnownSecrets::new());
    }

    #[test]
    fn a_taught_term_reaches_after_until_clear() {
        let root = workspace("teach", &["src/usage.rs"]);
        let mut s = PromptTermsState::default();
        s.observe(PANE, Some(Some("a".into())));
        assert!(analyze(&mut s, &root, TEACH).references.is_empty());
        // Finché non si invia non entra niente.
        assert!(s.hints(&s.key(Some(PANE))).is_empty());
        send(&mut s, &root, TEACH);
        assert_eq!(s.hints(&s.key(Some(PANE))), [("pannello del consumo".to_string(), "src/usage.rs".to_string())]);
        let out = analyze(&mut s, &root, ASK);
        assert_eq!(out.references, [emit::Reference::code("pannello del consumo", "src/usage.rs")]);
        assert!(out.notes.is_empty());
        s.sent(PANE, "/clear", &KnownSecrets::new());
        assert!(analyze(&mut s, &root, ASK).references.is_empty());
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn sessions_and_panes_do_not_share_terms() {
        let root = workspace("sessions", &["src/usage.rs"]);
        let mut s = PromptTermsState::default();
        // Scelta fatta prima che l'identificativo della sessione sia noto: la eredita.
        s.choose(Some(PANE), "split", &root.to_string_lossy(), Candidate::file("src/usage.rs"), &KnownSecrets::new());
        assert!(!s.observe(PANE, None));
        assert!(s.observe(PANE, Some(Some("a".into()))));
        let key = s.key(Some(PANE));
        assert!(s.choice(&key, "split", &root.to_string_lossy()).is_some());
        assert!(s.choice(&key, "split", "altra radice").is_none());
        assert!(s.choice(&s.key(Some(PaneId(4))), "split", &root.to_string_lossy()).is_none());
        // `/clear` nel pane: prima nessun transcript, poi la sessione nuova.
        s.observe(PANE, Some(None));
        s.observe(PANE, Some(Some("b".into())));
        let key = s.key(Some(PANE));
        assert!(s.choice(&key, "split", &root.to_string_lossy()).is_none());
        assert!(s.hints(&key).is_empty());
        send(&mut s, &root, TEACH);
        s.forget(PANE);
        assert!(s.glossary.is_empty());
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn probable_terms_do_not_change_after_and_two_ask() {
        let root = workspace("probable", &["src/usage.rs", "src/other.rs"]);
        let mut s = PromptTermsState::default();
        let record = |s: &mut PromptTermsState, path: &str| {
            let key = s.key(Some(PANE));
            s.glossary.record(&key, "pannello del consumo", Destination::File(path.into()), Origin::Resolution, Confidence::Probable);
        };
        record(&mut s, "src/usage.rs");
        let out = analyze(&mut s, &root, ASK);
        assert!(out.references.is_empty() && out.notes.is_empty());
        record(&mut s, "src/other.rs");
        let out = analyze(&mut s, &root, ASK);
        assert!(out.references.is_empty());
        assert_eq!(out.notes[0].0.choices, ["src/usage.rs", "src/other.rs"]);
        s.choose(Some(PANE), "pannello del consumo", &root.to_string_lossy(), Candidate::file("src/other.rs"), &KnownSecrets::new());
        let out = analyze(&mut s, &root, ASK);
        assert!(out.notes.is_empty());
        assert_eq!(out.references[0], emit::Reference::code("pannello del consumo", "src/other.rs"));
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn a_missing_file_is_not_reused_and_a_new_target_is_noted() {
        let root = workspace("gone", &["src/usage.rs", "src/other.rs"]);
        let mut s = PromptTermsState::default();
        send(&mut s, &root, TEACH);
        let out = analyze(&mut s, &root, "il pannello del consumo (src/other.rs) è lento");
        assert_eq!(out.notes.len(), 1);
        assert!(out.notes[0].0.message.contains("src/usage.rs") && out.notes[0].0.message.contains("src/other.rs"));
        std::fs::remove_file(root.join("src/usage.rs")).unwrap();
        let out = analyze(&mut s, &root, ASK);
        assert!(out.references.is_empty());
        assert_eq!(out.notes[0].0.message, gone("pannello del consumo", "src/usage.rs"));
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn secrets_never_become_terms() {
        let mut secrets = KnownSecrets::new();
        secrets.push("TOKEN", "estate_2024_xyz");
        let mut s = PromptTermsState::default();
        s.choose(Some(PANE), "estate_2024_xyz", "r", Candidate::file("src/usage.rs"), &secrets);
        s.pending.push(("estate_2024_xyz".into(), Destination::File("a.rs".into()), Confidence::Probable));
        s.sent(PANE, "estate_2024_xyz", &secrets);
        assert!(s.hints(&s.key(Some(PANE))).is_empty());
    }

    #[test]
    fn terms_are_found_with_articles_outside_pasted_text() {
        let text = "Sistema I Pannelli del consumo";
        let r = find_term(text, "pannello del consumo", &[]).unwrap();
        assert_eq!(&text[r], "Pannelli del consumo");
        assert_eq!(find_term(text, "pannello del consumo", &[0..text.len()]), None);
        assert_eq!(apposed_term("vedi la griglia (x.rs)", &(17..21)), None);
    }
}
