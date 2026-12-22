//! Finestra del prompt: indice momentaneo dei termini (#171, I-37). La mappa e le sue regole
//! stanno in `entity::prompt::glossary`; qui si tiene una mappa per sessione di destinazione, si
//! riapplicano le scelte di «Scegli», i termini confermati diventano riferimenti, un termine che
//! porta altrove lascia una nota e il «Prima» riceve i termini da completare.
//!
//! La sessione è il pane di destinazione con l'identificativo della sessione dell'agente
//! (`session_facts`, letto da un thread): `/clear`, la fine della sessione e la chiusura del pane
//! la svuotano. I termini confermati vengono scritti in un file JSON per sessione
//! (`%LOCALAPPDATA%\spritzer\glossary\<session_id>.json`) su un thread dedicato per l'hook
//! `UserPromptSubmit` (#172); i termini probabili non vengono mai scritti nel file.
//!
//! Un termine nuovo a parole entra quando lo scrivi con la sua destinazione fra parentesi
//! («il pannello del consumo (`usage.rs`)»); i simboli e le tabelle entrano con la risoluzione
//! (probabili) e con «Scegli» (confermati). Solo i confermati cambiano il «Dopo» e arrivano
//! all'hook.

use super::App;
use super::prompt_refs_glue::{Found, link, mention_note, note};
use crate::boundary::cli::hook;
use crate::boundary::system::session_facts;
use crate::boundary::ui::explorer::{NoteSeverity, PromptNote};
use crate::entity::console::{Console, ConsoleKind};
use crate::entity::i18n::{fill, tr};
use crate::entity::layout::PaneId;
use crate::entity::prompt::emit;
use crate::entity::prompt::glossary::{
    self, Confidence, Destination, DestinationKind, Glossary, Lookup, Origin, TermKind, extract_terms,
    is_clear_command, normalize,
};
use crate::entity::prompt::resolve::{Candidate, CandidateKind, Mention, MentionKind, Note, Reference};
use crate::entity::prompt::review::Family;
use crate::entity::prompt::secret::KnownSecrets;
use crate::entity::prompt_glossary;
use std::collections::{BTreeSet, HashMap};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::Duration;

/// Parole al massimo di un'occorrenza di un termine nel testo, articoli compresi.
const MAX_TERM_WORDS: usize = 8;

enum SyncTask {
    Write { dir: PathBuf, session_id: String, json: Option<String> },
    Flush(mpsc::Sender<()>),
}

struct GlossaryWriter {
    tx: mpsc::Sender<SyncTask>,
}

impl GlossaryWriter {
    fn spawn() -> Option<Self> {
        let (tx, rx) = mpsc::channel::<SyncTask>();
        std::thread::Builder::new()
            .name("prompt-glossary-sync".into())
            .spawn(move || {
                while let Ok(task) = rx.recv() {
                    match task {
                        SyncTask::Write { dir, session_id, json } => {
                            let _ = hook::sync_glossary_file(&dir, &session_id, json.as_deref());
                        }
                        SyncTask::Flush(done) => {
                            let _ = done.send(());
                        }
                    }
                }
            })
            .ok()?;
        Some(Self { tx })
    }

    fn send(&self, dir: PathBuf, session_id: String, json: Option<String>) {
        let _ = self.tx.send(SyncTask::Write { dir, session_id, json });
    }

    fn flush(&self) {
        let (done_tx, done_rx) = mpsc::channel();
        if self.tx.send(SyncTask::Flush(done_tx)).is_ok() {
            let _ = done_rx.recv_timeout(Duration::from_millis(500));
        }
    }
}

fn map_dest_kind(kind: DestinationKind) -> prompt_glossary::DestKind {
    match kind {
        DestinationKind::File => prompt_glossary::DestKind::File,
        DestinationKind::Symbol => prompt_glossary::DestKind::Symbol,
        DestinationKind::Label => prompt_glossary::DestKind::Label,
        DestinationKind::Table => prompt_glossary::DestKind::Table,
    }
}

fn map_origin(origin: Origin) -> &'static str {
    match origin {
        Origin::Resolution => "resolution",
        Origin::Choice => "choice",
        Origin::WorkingSet => "working_set",
    }
}

/// Esporta i soli termini confermati delle chiavi indicate nel formato letto dall'hook.
/// I termini probabili non vengono mai inclusi.
fn export_confirmed(glossary: &Glossary, session_keys: &[String]) -> prompt_glossary::Glossary {
    let mut terms = Vec::new();
    let mut seen = Vec::new();
    for key in session_keys {
        for entry in glossary.confirmed(key) {
            let norm = prompt_glossary::normalize(&entry.term);
            let target = entry.destination.text().trim();
            if norm.is_empty() || target.is_empty() || seen.contains(&norm) {
                continue;
            }
            seen.push(norm);
            terms.push(prompt_glossary::GlossaryEntry {
                term: entry.term.clone(),
                destinations: vec![prompt_glossary::Destination {
                    kind: map_dest_kind(entry.destination.kind()),
                    target: target.to_string(),
                }],
                count: entry.count,
                origin: Some(map_origin(entry.origin).to_string()),
                status: prompt_glossary::Status::Confirmed,
            });
        }
    }
    prompt_glossary::Glossary { version: prompt_glossary::FILE_VERSION, terms }
}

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
    /// Cartella su disco per i file JSON dell'hook (`None` nei test solo in memoria).
    glossary_dir: Option<PathBuf>,
    /// Ultimo JSON inviato per `session_id`: evita riscritture uguali.
    synced_json: HashMap<String, String>,
    /// Scrittore asincrono per non bloccare la UI.
    writer: Option<GlossaryWriter>,
}

/// Chiave della scelta: il termine normalizzato come nell'indice, così la scelta vale anche
/// riscritto con un altro articolo, al plurale o con maiuscole diverse.
fn choice_key(mention: &str) -> String {
    normalize(mention)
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

/// Articoli e preposizioni semplici che cominciano un termine.
fn is_term_article(word: &str) -> bool {
    matches!(
        word,
        "il" | "lo" | "la" | "i" | "gli" | "le" | "l" | "un" | "uno" | "una" | "the" | "a" | "an"
    )
}

/// Preposizioni che collegano le parole di un termine («pannello del consumo»).
fn is_term_connector(word: &str) -> bool {
    matches!(
        word,
        "di" | "del" | "dello" | "della" | "dei" | "degli" | "delle" | "d"
            | "da" | "dal" | "dallo" | "dalla" | "dai" | "dagli" | "dalle"
            | "a" | "al" | "allo" | "alla" | "ai" | "agli" | "alle"
            | "in" | "nel" | "nello" | "nella" | "nei" | "negli" | "nelle"
            | "con" | "col" | "coi" | "su" | "sul" | "sullo" | "sulla" | "sui" | "sugli" | "sulle"
            | "per" | "tra" | "fra" | "of" | "on" | "for" | "with" | "to"
    )
}

/// Verbi, avverbi e riempitivi che non fanno parte di un termine: prima della parentesi c'è
/// spesso una richiesta («Guarda il contatore (…)», «Rispondi solo (…)»).
fn is_term_boundary(word: &str) -> bool {
    matches!(
        word,
        "guarda" | "vedi" | "controlla" | "sistema" | "correggi" | "modifica" | "apri"
            | "leggi" | "mostra" | "scrivi" | "aggiungi" | "togli" | "rimuovi" | "rinomina"
            | "cerca" | "trova" | "spiega" | "dimmi" | "rispondi" | "verifica" | "esegui"
            | "crea" | "aggiorna" | "cambia" | "usa" | "metti" | "fai" | "aggiusta"
            | "pulisci" | "ricorda" | "considera" | "vai" | "parla" | "solo" | "solamente"
            | "soltanto" | "anche" | "poi" | "ora" | "qui" | "qua" | "adesso" | "subito"
            | "bene" | "ok" | "okay" | "grazie" | "come" | "dove" | "quando" | "cosa" | "chi"
            | "che" | "non" | "no" | "sì" | "si" | "ci" | "mi" | "ti" | "vi" | "e" | "ed"
            | "o" | "od" | "ma" | "quindi" | "allora" | "così" | "questo" | "questa" | "questi"
            | "queste" | "quello" | "quella" | "quelli" | "quelle" | "mio" | "mia" | "tuo"
            | "tua" | "suo" | "sua" | "tutto" | "tutti" | "tutta" | "tutte" | "molto" | "poco"
            | "più" | "può" | "puo" | "deve" | "devono" | "sono" | "sei" | "siamo" | "essere"
            | "avere" | "ha" | "ho" | "hai" | "fanno" | "fa" | "fare" | "viene" | "vengono"
            | "sta" | "stanno" | "look" | "at" | "read" | "check" | "fix" | "update" | "open"
            | "see" | "show" | "add" | "remove" | "rename" | "search" | "find" | "explain"
            | "reply" | "answer" | "verify" | "run" | "create" | "change" | "use" | "put"
            | "make" | "please" | "only" | "just" | "now" | "then" | "also" | "thanks"
            | "thank" | "you" | "this" | "that" | "these" | "those" | "it" | "is" | "are"
            | "be" | "not" | "yes" | "and" | "or" | "from" | "by" | "what" | "where" | "when"
            | "how" | "who" | "which" | "does" | "do" | "did" | "can" | "could" | "should"
            | "would" | "will" | "must" | "have" | "has" | "had" | "i" | "we" | "they" | "he"
            | "she" | "my" | "our" | "your" | "its" | "their" | "all" | "some" | "very" | "more"
            | "less"
    )
}

fn is_term_word(word: &str) -> bool {
    word.chars().any(char::is_alphabetic)
        && word.chars().count() >= 2
        && !is_term_article(word)
        && !is_term_connector(word)
        && !is_term_boundary(word)
}

struct TermWord {
    text: String,
    lower: String,
    start: usize,
    end: usize,
}

fn term_words(segment: &str) -> Vec<TermWord> {
    let mut words = Vec::new();
    let mut start: Option<usize> = None;
    let mut end = 0;
    for (i, c) in segment.char_indices().chain([(segment.len(), ' ')]) {
        if c.is_alphanumeric() {
            if start.is_none() {
                start = Some(i);
            }
            end = i + c.len_utf8();
        } else if let Some(s) = start.take() {
            let text = &segment[s..end];
            words.push(TermWord {
                text: text.to_string(),
                lower: text.to_lowercase(),
                start: s,
                end,
            });
        }
    }
    words
}

/// Il termine subito prima della parentesi che contiene `target`: un gruppo nominale
/// («pannello del consumo (…)») o anche una parola sola («il contatore (…)»), ignorando verbi e
/// riempitivi della richiesta («Guarda il contatore (…)» dà «contatore»). `None` se prima della
/// parentesi non c'è un termine (per esempio «Rispondi solo (…)»).
fn apposed_term(text: &str, target: &Range<usize>) -> Option<(String, Range<usize>)> {
    let quoting = |c: char| matches!(c, ' ' | '`' | '"' | '\'');
    if !text.get(target.end..)?.trim_start_matches(quoting).starts_with(')') {
        return None;
    }
    let before = text.get(..target.start)?.trim_end_matches(quoting).strip_suffix('(')?.trim_end();
    // Solo l'ultima frase/segmento prima della parentesi: più termini o percorsi nello stesso
    // prompt non si mescolano («… (a.rs) e il pannello del consumo (b.rs)»).
    let seg_start = before
        .char_indices()
        .rev()
        .find(|(_, c)| matches!(c, '\n' | '.' | '!' | '?' | ';' | ':' | ',' | ')' | '('))
        .map_or(0, |(i, c)| i + c.len_utf8());
    let segment = &before[seg_start..];
    let words = term_words(segment);
    let last = words.last()?;
    if !is_term_word(&last.lower) {
        return None;
    }
    let mut start_idx = words.len() - 1;
    let mut i = start_idx;
    while i > 0 {
        let prev = &words[i - 1];
        if is_term_article(&prev.lower) {
            break;
        }
        if is_term_connector(&prev.lower) {
            if i >= 2 && is_term_word(&words[i - 2].lower) {
                i -= 2;
                start_idx = i;
                continue;
            }
            break;
        }
        if !is_term_word(&prev.lower) || words.len() - (i - 1) > MAX_TERM_WORDS {
            break;
        }
        i -= 1;
        start_idx = i;
    }
    let start = seg_start + words[start_idx].start;
    let end = seg_start + last.end;
    let term: String = words[start_idx..].iter().map(|w| w.text.as_str()).collect::<Vec<_>>().join(" ");
    (!term.is_empty()).then_some((term, start..end))
}

fn elsewhere_note(range: Range<usize>, message: String) -> PromptNote {
    PromptNote {
        range,
        title: tr("Porta altrove").to_string(),
        message,
        severity: NoteSeverity::Warning,
        family: Family::TermineAltrove,
        action: None,
        secondary_action: None,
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
    pub(super) fn set_glossary_dir(&mut self, dir: Option<PathBuf>) {
        self.glossary_dir = dir;
    }

    fn enqueue_write(&mut self, session_id: &str, json: Option<String>) {
        let Some(dir) = self.glossary_dir.clone() else { return };
        if self.writer.is_none() {
            self.writer = GlossaryWriter::spawn();
        }
        if let Some(w) = &self.writer {
            w.send(dir, session_id.to_string(), json);
        } else {
            let _ = hook::sync_glossary_file(&dir, session_id, json.as_deref());
        }
    }

    fn dispatch_sync(&mut self, session_id: &str, json: Option<String>) {
        if self.glossary_dir.is_none() {
            return;
        }
        let sid = session_id.trim();
        if sid.is_empty() {
            return;
        }
        let changed = match &json {
            Some(body) => self.synced_json.get(sid) != Some(body),
            None => self.synced_json.contains_key(sid),
        };
        if !changed {
            return;
        }
        match &json {
            Some(body) => {
                self.synced_json.insert(sid.to_string(), body.clone());
            }
            None => {
                self.synced_json.remove(sid);
            }
        }
        self.enqueue_write(sid, json);
    }

    fn force_remove_session_file(&mut self, session_id: &str) {
        if self.glossary_dir.is_none() {
            return;
        }
        let sid = session_id.trim();
        if sid.is_empty() {
            return;
        }
        self.synced_json.remove(sid);
        self.enqueue_write(sid, None);
    }

    fn sync_session_file(&mut self, session_id: &str) {
        if self.glossary_dir.is_none() {
            return;
        }
        let sid = session_id.trim();
        if sid.is_empty() {
            return;
        }
        let mut panes: Vec<PaneId> = self
            .sessions
            .iter()
            .filter_map(|(p, s)| s.as_deref().map(str::trim).filter(|s| *s == sid).map(|_| *p))
            .collect();
        panes.sort_by_key(|p| p.0);
        let keys: Vec<String> = panes.iter().map(|p| self.key(Some(*p))).collect();
        let exported = export_confirmed(&self.glossary, &keys);
        let json = if exported.terms.is_empty() { None } else { Some(exported.to_json()) };
        self.dispatch_sync(sid, json);
    }

    fn sync_pane_file(&mut self, pane: PaneId) {
        let Some(sid) = self.sessions.get(&pane).and_then(Option::as_deref).map(str::to_string) else {
            return;
        };
        self.sync_session_file(&sid);
    }

    fn remove_session_file_if_unused(&mut self, session_id: &str) {
        let sid = session_id.trim();
        if sid.is_empty() {
            return;
        }
        let still_used = self
            .sessions
            .values()
            .any(|s| s.as_deref().map(str::trim) == Some(sid));
        if still_used {
            self.sync_session_file(sid);
        } else {
            self.force_remove_session_file(sid);
        }
    }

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
        self.sessions.insert(pane, new.clone());
        if old.is_none() {
            let to = self.key(Some(pane));
            self.glossary.rename_session(&from, &to);
            let mine: Vec<_> = self.choices.keys().filter(|k| k.0 == from).cloned().collect();
            for k in mine {
                if let Some(v) = self.choices.remove(&k) {
                    self.choices.insert((to.clone(), k.1), v);
                }
            }
            if let Some(sid) = new {
                self.sync_session_file(&sid);
            }
        } else if let Some(old_sid) = old {
            self.remove_session_file_if_unused(&old_sid);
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
        if let Some(sid) = self.sessions.remove(&pane).flatten() {
            self.remove_session_file_if_unused(&sid);
        }
    }

    /// Svuota tutte le sessioni e rimuove i rispettivi file dall'indice su disco.
    fn clear_all_and_flush(&mut self) {
        let sids: BTreeSet<String> = self
            .sessions
            .values()
            .flatten()
            .chain(self.synced_json.keys())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();
        self.glossary.clear_all();
        self.choices.clear();
        self.sessions.clear();
        self.pending.clear();
        self.targets.clear();
        self.synced_json.clear();
        for sid in sids {
            self.enqueue_write(&sid, None);
        }
        if let Some(w) = &self.writer {
            w.flush();
        }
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
            self.choices.insert((key, choice_key(mention)), (root.to_string(), c));
            if let Some(p) = pane {
                self.sync_pane_file(p);
            }
        }
    }

    fn choice(&self, key: &str, mention: &str, root: &str) -> Option<&Candidate> {
        self.choices.get(&(key.to_string(), choice_key(mention))).filter(|(r, _)| r == root).map(|(_, c)| c)
    }

    /// Dimentica la scelta fatta in «Scegli» per `mention` nella sessione del pane, così la nota
    /// riapre la scelta (usato da «Ripristina»).
    pub(super) fn forget_choice(&mut self, pane: Option<PaneId>, mention: &str, root: &str) {
        let key = self.key(pane);
        let ck = (key.clone(), choice_key(mention));
        if !self.choices.get(&ck).is_some_and(|(r, _)| r == root) {
            return;
        }
        self.choices.remove(&ck);
        self.glossary.forget_term(&key, mention);
        if let Some(p) = pane {
            self.sync_pane_file(p);
        }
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
        self.sync_pane_file(pane);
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

        // I termini confermati valgono anche a una parola sola (scelti in «Scegli»); i probabili
        // entrano solo se sono gruppi nominali o etichette fra virgolette.
        let mut terms: Vec<String> = self
            .glossary
            .entries(key)
            .filter(|e| e.state == Confidence::Confirmed || e.term.contains(' '))
            .map(|e| e.term.clone())
            .collect();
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
            self.prompt_analyze_data();
        }
    }

    /// Chiusura dell'app: svuota gli indici e rimuove i file di sessione prima di uscire.
    pub(super) fn prompt_terms_shutdown(&mut self) {
        self.prompt.terms.clear_all_and_flush();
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

    /// Dimentica la scelta fatta per `mention` nella sessione di destinazione.
    pub(super) fn prompt_terms_forget_choice(&mut self, mention: &str) {
        let root = self.prompt.refs.root().to_string();
        self.prompt.terms.forget_choice(self.prompt.destination, mention, &root);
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
            let path = dir.join(f);
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent).unwrap();
            }
            std::fs::write(path, "x").unwrap();
        }
        dir
    }

    fn analyze_files(s: &mut PromptTermsState, root: &Path, text: &str, files: &[String]) -> Found {
        let mut out = Found::default();
        let key = s.key(Some(PANE));
        s.pending.clear();
        s.targets.clear();
        for m in resolve::extract(text).mentions.iter().filter(|m| m.kind == MentionKind::Path) {
            let r = resolve::resolve_file(m, files, "");
            s.resolved(&key, m, &r.references, &mut out);
        }
        s.apply(&key, &root.to_string_lossy(), text, &[], &mut out);
        out
    }

    fn analyze(s: &mut PromptTermsState, root: &Path, text: &str) -> Found {
        let files: Vec<String> = ["src/usage.rs", "src/other.rs"].iter().filter(|f| root.join(f).exists()).map(|f| f.to_string()).collect();
        analyze_files(s, root, text, &files)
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
        assert_eq!(
            apposed_term("vedi la griglia (x.rs)", &(17..21)),
            Some(("griglia".to_string(), 8..15))
        );
    }

    #[test]
    fn apposed_term_accepts_single_words_and_groups_but_not_commands() {
        let text = "Guarda il contatore (src/boundary/system/usage.rs) e rispondi solo ok";
        let start = text.find("src/").unwrap();
        let target = start..(start + "src/boundary/system/usage.rs".len());
        let (term, range) = apposed_term(text, &target).expect("termine accanto al percorso");
        assert_eq!(term, "contatore");
        assert_eq!(&text[range], "contatore");

        // Gruppo nominale con articolo, anche su più termini/percorsi nello stesso prompt.
        let text = "Guarda il contatore (src/a.rs) e il pannello del consumo (`src/b.rs`)";
        let a = text.find("src/a.rs").unwrap();
        assert_eq!(
            apposed_term(text, &(a..a + "src/a.rs".len())).map(|(t, _)| t),
            Some("contatore".to_string())
        );
        let b = text.find("src/b.rs").unwrap();
        assert_eq!(
            apposed_term(text, &(b..b + "src/b.rs".len())).map(|(t, _)| t),
            Some("pannello del consumo".to_string())
        );

        // Inglese: articolo e aggettivo fanno parte del termine, il verbo iniziale no.
        let text = "update the usage counter (`src/usage.rs`)";
        let start = text.find("src/usage.rs").unwrap();
        assert_eq!(
            apposed_term(text, &(start..start + "src/usage.rs".len())).map(|(t, _)| t),
            Some("usage counter".to_string())
        );

        // Verbi e riempitivi da soli non sono un termine.
        let text = "Rispondi solo (x.rs)";
        let start = text.find("x.rs").unwrap();
        assert_eq!(apposed_term(text, &(start..start + 4)), None);
        assert_eq!(apposed_term("ok (x.rs)", &(4..8)), None);
    }

    #[test]
    fn apposed_term_teaches_the_named_word_and_not_the_command() {
        let path = "src/boundary/system/usage.rs";
        let root = workspace("contatore", &[path]);
        let glossary_dir = root.join("glossary");
        let mut s = PromptTermsState::default();
        s.set_glossary_dir(Some(glossary_dir.clone()));
        s.observe(PANE, Some(Some("sess-172".into())));

        let text = "Guarda il contatore (src/boundary/system/usage.rs) e rispondi solo ok";
        let files = vec![path.to_string()];
        let out = analyze_files(&mut s, &root, text, &files);
        assert!(out.references.is_empty());
        s.sent(PANE, text, &KnownSecrets::new());
        flush(&s);

        let key = s.key(Some(PANE));
        assert_eq!(s.hints(&key), [("contatore".to_string(), path.to_string())]);
        let terms: Vec<String> = s.glossary.entries(&key).map(|e| e.term.clone()).collect();
        assert_eq!(terms, ["contatore"], "niente «Guarda» né «Rispondi solo»");

        let file = hook::glossary_file(&glossary_dir, "sess-172");
        let text = std::fs::read_to_string(&file).unwrap();
        let parsed = prompt_glossary::Glossary::from_json(&text).expect("file dell'hook valido");
        assert_eq!(parsed.terms.len(), 1);
        assert_eq!(parsed.terms[0].term, "contatore");
        assert_eq!(parsed.terms[0].status, prompt_glossary::Status::Confirmed);
        assert_eq!(parsed.terms[0].destinations[0].target, path);

        let hook_in = serde_json::json!({
            "hook_event_name": "UserPromptSubmit",
            "session_id": "sess-172",
            "prompt": "guarda il contatore e dimmi se è sbagliato"
        });
        let ctx = hook::prompt_context_in(&glossary_dir, &hook_in).expect("contesto dall'hook");
        assert!(ctx.contains("contatore") && ctx.contains(path), "{ctx}");
        let _ = std::fs::remove_dir_all(root);
    }

    fn flush(s: &PromptTermsState) {
        if let Some(w) = &s.writer {
            w.flush();
        }
    }

    #[test]
    fn a_choice_in_scegli_is_reused_for_variants_and_offered_in_completion() {
        let root = workspace("scegli-varianti", &["src/usage.rs"]);
        let root_str = root.to_string_lossy().to_string();
        let mut s = PromptTermsState::default();
        s.observe(PANE, Some(Some("a".into())));
        s.choose(
            Some(PANE),
            "il pannello del consumo",
            &root_str,
            Candidate::file("src/usage.rs"),
            &KnownSecrets::new(),
        );
        let key = s.key(Some(PANE));
        // La scelta vale con articoli, maiuscole, plurale e preposizione articolata diversa.
        for variant in [
            "pannello del consumo",
            "I Pannelli del Consumo",
            "i pannelli dei consumi",
        ] {
            assert!(s.choice(&key, variant, &root_str).is_some(), "scelta persa per {variant}");
        }
        // Il termine confermato compare nel completamento del «Prima».
        assert_eq!(
            s.hints(&key),
            [("pannello del consumo".to_string(), "src/usage.rs".to_string())]
        );
        assert_eq!(s.glossary.complete(&key, "pann")[0].term, "pannello del consumo");

        // Riaperto al plurale non chiede di nuovo «Scegli»: entra nel «Dopo» da solo.
        let out = analyze(&mut s, &root, "I pannelli dei consumi non si aggiornano");
        assert!(
            out.references
                .iter()
                .any(|r| *r == emit::Reference::code("pannelli dei consumi", "src/usage.rs")),
            "riferimenti: {:?}",
            out.references
        );
        assert!(out.notes.is_empty(), "nessuna nota «Scegli» ({} note)", out.notes.len());

        // Anche un termine di una sola parola resta scelto e si completa (prima la chiave della
        // scelta era grezza e per «le griglie» / «la griglia» non combaciava).
        s.choose(
            Some(PANE),
            "la griglia",
            &root_str,
            Candidate::file("src/usage.rs"),
            &KnownSecrets::new(),
        );
        assert!(s.choice(&key, "le griglie", &root_str).is_some());
        assert_eq!(s.glossary.complete(&key, "gri")[0].term, "griglia");
        let out = analyze(&mut s, &root, "le griglie non si aggiornano");
        assert!(
            out.references
                .iter()
                .any(|r| *r == emit::Reference::code("griglie", "src/usage.rs")),
            "riferimenti: {:?}",
            out.references
        );
        assert!(out.notes.is_empty(), "nessuna nota «Scegli» ({} note)", out.notes.len());
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn clear_new_session_and_secrets_drop_choices_and_completion() {
        let root = workspace("scegli-vita", &["src/usage.rs"]);
        let root_str = root.to_string_lossy().to_string();
        let mut s = PromptTermsState::default();
        s.observe(PANE, Some(Some("sess-a".into())));
        s.choose(
            Some(PANE),
            "la griglia",
            &root_str,
            Candidate::file("src/usage.rs"),
            &KnownSecrets::new(),
        );
        let key = s.key(Some(PANE));
        assert!(!s.hints(&key).is_empty());
        assert!(!s.glossary.complete(&key, "gri").is_empty());

        // `/clear` svuota scelta e completamento della sessione.
        s.sent(PANE, "/clear", &KnownSecrets::new());
        let key = s.key(Some(PANE));
        assert!(s.hints(&key).is_empty());
        assert!(s.choice(&key, "griglia", &root_str).is_none());
        assert!(s.glossary.complete(&key, "gri").is_empty());

        // Sessione nuova: niente termini ereditati.
        s.observe(PANE, Some(Some("sess-b".into())));
        let key = s.key(Some(PANE));
        assert!(s.hints(&key).is_empty());
        assert!(s.choice(&key, "griglia", &root_str).is_none());

        // Un segreto noto non entra né nell'indice né fra le scelte da riusare.
        let mut secrets = KnownSecrets::new();
        secrets.push("TOKEN", "estate_2024_xyz");
        s.choose(
            Some(PANE),
            "estate_2024_xyz",
            &root_str,
            Candidate::file("src/usage.rs"),
            &secrets,
        );
        assert!(s.hints(&key).is_empty());
        assert!(s.choice(&key, "estate_2024_xyz", &root_str).is_none());
        assert!(s.glossary.complete(&key, "est").is_empty());
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn hook_file_syncs_only_confirmed_terms_and_clears_on_slash_clear() {
        let root = workspace("hook-sync", &["src/usage.rs", "src/other.rs"]);
        let glossary_dir = root.join("glossary");
        let mut s = PromptTermsState::default();
        s.set_glossary_dir(Some(glossary_dir.clone()));

        // Prima che la sessione abbia un id non scrive niente, ma conserva la scelta confermata.
        s.choose(
            Some(PANE),
            "pannello del consumo",
            &root.to_string_lossy(),
            Candidate::file("src/usage.rs"),
            &KnownSecrets::new(),
        );
        flush(&s);
        assert!(!glossary_dir.exists());

        // Appena arriva la session_id scrive il file nel formato esatto atteso dall'hook.
        assert!(s.observe(PANE, Some(Some("sess-1".into()))));
        flush(&s);
        let file = hook::glossary_file(&glossary_dir, "sess-1");
        assert!(file.is_file());
        let text = std::fs::read_to_string(&file).unwrap();
        let parsed = prompt_glossary::Glossary::from_json(&text).expect("formato JSON valido per l'hook");
        assert_eq!(parsed.version, prompt_glossary::FILE_VERSION);
        assert_eq!(parsed.terms.len(), 1);
        assert_eq!(parsed.terms[0].term, "pannello del consumo");
        assert_eq!(parsed.terms[0].status, prompt_glossary::Status::Confirmed);
        assert_eq!(parsed.terms[0].destinations[0].target, "src/usage.rs");

        // Verifica end-to-end con `hook::prompt_context_in` (caso I-37.5, anche con plurali/articoli).
        let hook_in = serde_json::json!({
            "hook_event_name": "UserPromptSubmit",
            "session_id": "sess-1",
            "prompt": "sistema i pannelli del consumo"
        });
        let ctx = hook::prompt_context_in(&glossary_dir, &hook_in).expect("contesto dall'hook");
        assert!(ctx.contains("pannello del consumo"));
        assert!(ctx.contains("src/usage.rs"));

        // Aggiunta di un termine solo probabile e di una nota "porta altrove" (probabile):
        // i termini probabili non entrano MAI nel file dell'hook.
        s.pending.push(("griglia".into(), Destination::File("src/other.rs".into()), Confidence::Probable));
        s.pending.push(("pannello del consumo".into(), Destination::File("src/other.rs".into()), Confidence::Probable));
        s.sent(PANE, "il pannello del consumo e la griglia", &KnownSecrets::new());
        flush(&s);
        let parsed = prompt_glossary::Glossary::from_json(&std::fs::read_to_string(&file).unwrap()).unwrap();
        assert_eq!(parsed.terms.len(), 1);
        assert_eq!(parsed.terms[0].destinations[0].target, "src/usage.rs");
        let hook_prob = serde_json::json!({
            "hook_event_name": "UserPromptSubmit",
            "session_id": "sess-1",
            "prompt": "controlla la griglia"
        });
        assert_eq!(hook::prompt_context_in(&glossary_dir, &hook_prob), None);

        // `/clear` rimuove il file della sessione.
        s.sent(PANE, "/clear", &KnownSecrets::new());
        flush(&s);
        assert!(!file.exists());
        assert_eq!(hook::prompt_context_in(&glossary_dir, &hook_in), None);

        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn hook_file_removes_on_session_switch_forget_and_shutdown() {
        let root = workspace("hook-lifecycle", &["src/usage.rs"]);
        let glossary_dir = root.join("glossary");
        let mut s = PromptTermsState::default();
        s.set_glossary_dir(Some(glossary_dir.clone()));

        // Solo probabili: nessun file viene creato.
        s.observe(PANE, Some(Some("sess-prob".into())));
        s.pending.push(("simbolo".into(), Destination::Symbol("usage::draw".into()), Confidence::Probable));
        s.sent(PANE, "usa simbolo", &KnownSecrets::new());
        flush(&s);
        assert!(!hook::glossary_file(&glossary_dir, "sess-prob").exists());

        // Termine insegnato fra parentesi e confermato all'invio -> crea il file.
        s.observe(PANE, Some(Some("sess-a".into())));
        send(&mut s, &root, TEACH);
        flush(&s);
        let file_a = hook::glossary_file(&glossary_dir, "sess-a");
        assert!(file_a.is_file());

        // Cambio sessione (es. `/clear` nel pane rilevato da session_facts) -> elimina `sess-a.json`.
        assert!(s.observe(PANE, Some(Some("sess-b".into()))));
        flush(&s);
        assert!(!file_a.exists());

        // Nuovo termine confermato in `sess-b`, poi `forget` (SessionEnd / chiusura pane) -> elimina `sess-b.json`.
        send(&mut s, &root, TEACH);
        flush(&s);
        let file_b = hook::glossary_file(&glossary_dir, "sess-b");
        assert!(file_b.is_file());
        s.forget(PANE);
        flush(&s);
        assert!(!file_b.exists());

        // `clear_all_and_flush` alla chiusura dell'app rimuove i file di tutte le sessioni attive.
        s.observe(PANE, Some(Some("sess-c".into())));
        send(&mut s, &root, TEACH);
        flush(&s);
        let file_c = hook::glossary_file(&glossary_dir, "sess-c");
        assert!(file_c.is_file());
        s.clear_all_and_flush();
        assert!(!file_c.exists());

        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn slash_clear_in_pane_clears_probable_terms_and_hook_file() {
        let root = workspace("hook-clear-pane", &["src/usage.rs", "src/other.rs"]);
        let glossary_dir = root.join("glossary");
        let root_str = root.to_string_lossy().to_string();
        let mut s = PromptTermsState::default();
        s.set_glossary_dir(Some(glossary_dir.clone()));
        s.observe(PANE, Some(Some("sess-pane".into())));

        // Un termine confermato (finisce nel file dell'hook) e uno probabile (resta in memoria).
        s.choose(
            Some(PANE),
            "pannello del consumo",
            &root_str,
            Candidate::file("src/usage.rs"),
            &KnownSecrets::new(),
        );
        s.pending.push(("griglia".into(), Destination::File("src/other.rs".into()), Confidence::Probable));
        s.sent(PANE, "il pannello del consumo e la griglia", &KnownSecrets::new());
        flush(&s);
        let file = hook::glossary_file(&glossary_dir, "sess-pane");
        assert!(file.is_file());
        let key = s.key(Some(PANE));
        assert_eq!(s.glossary.entries(&key).count(), 2);
        assert!(s.hints(&key).iter().any(|(t, _)| t == "pannello del consumo"));

        // `/clear` scritto direttamente nel pane: l'hook `UserPromptSubmit` rimuove il file
        // dell'indice e manda `Clear` alla finestra, che dimentica anche i termini probabili.
        let hook_event = serde_json::json!({
            "hook_event_name": "UserPromptSubmit",
            "session_id": "sess-pane",
            "prompt": " /clear "
        });
        assert_eq!(hook::signal("UserPromptSubmit", &hook_event), Some(crate::entity::term::prompt::Signal::Clear));
        assert_eq!(hook::prompt_context_in(&glossary_dir, &hook_event), None);
        assert!(!file.exists());
        s.forget(PANE);
        flush(&s);
        let key = s.key(Some(PANE));
        assert!(s.hints(&key).is_empty());
        assert_eq!(s.glossary.entries(&key).count(), 0);
        let after = analyze(&mut s, &root, "sistema la griglia e il pannello del consumo");
        assert!(after.references.is_empty() && after.notes.is_empty(), "{:?}", after.notes.len());

        let _ = std::fs::remove_dir_all(root);
    }
}
