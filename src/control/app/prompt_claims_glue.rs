//! Finestra del prompt: affermazioni sul progetto verificate (#165, I-30).
//!
//! Le affermazioni si estraggono e si verificano in `entity::prompt::claims`; qui si raccolgono i
//! fatti: file e righe dall'index o dai documenti non salvati, definizioni e usi dall'indice in
//! modo asincrono, ultimo comando dalle marcature OSC 133 del terminale, stato e log di git,
//! colonne delle tabelle dal catalogo SQL già in memoria, limite di righe dai vincoli del
//! progetto. Le smentite hanno «Aggiungi la correzione»: il dato vero entra fra i riferimenti.

use super::App;
use super::prompt_refs_glue::{Found, RefAction, says_only_missing};
use crate::boundary::system::index::{self, FilesMark, IndexRegistry, SearchHandle, Snapshot, SymbolQuery, SymbolRequest};
use crate::boundary::system::sql as runner;
use crate::boundary::system::sql::catalog as sql_catalog;
use crate::boundary::system::git;
use crate::boundary::ui::explorer::{NoteSeverity, PromptNote};
use crate::control::input::{Wake, Waker};
use crate::entity::i18n::{Lang, fill_lang, t};
use crate::entity::index::UnsavedDoc;
use crate::entity::layout::PaneId;
use crate::entity::prompt::claims::{
    self, Claim, ClaimCheck, ClaimKind, CommandResult, Facts, FileLines, GitFacts, Location,
    TableFacts, Verdict,
};
use crate::entity::prompt::emit;
use crate::entity::prompt::review::Family;
use crate::entity::prompt::secret::KnownSecrets;
use crate::entity::sql_catalog::{Branch, Catalog};
use crate::entity::sql_table_info::TableCatalog;
use crate::entity::term::pane::PaneCommand;
use std::collections::HashMap;
use std::ops::Range;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Ricerche di simboli avviate al massimo per le affermazioni di un prompt.
const MAX_SYMBOL_CLAIMS: usize = 20;
/// Risultati presi al massimo per ricerca di simbolo.
const MAX_SYMBOL_HITS: usize = 200;
/// Durata dei fatti letti da disco (file, git).
const FACTS_TTL: Duration = Duration::from_secs(2);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Query {
    Definitions,
    Usages,
}

struct SymbolSlot {
    handle: SearchHandle,
    locations: Vec<Location>,
    done: bool,
    failed: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct FileValue {
    lines: Option<FileLines>,
    definitions: Option<Vec<Location>>,
}

#[derive(Default)]
struct FileSlotData {
    value: Option<FileValue>,
    loading: bool,
    read_at: Option<Instant>,
    arrived: bool,
}

type FileSlot = Arc<Mutex<FileSlotData>>;

#[derive(Default)]
struct GitSlotData {
    /// `None` non letto; `Some(None)` fuori da un repository.
    value: Option<Option<GitFacts>>,
    loading: bool,
    read_at: Option<Instant>,
    arrived: bool,
}

struct GitSlot {
    dir: String,
    data: Arc<Mutex<GitSlotData>>,
}

/// Correzione aggiunta dall'utente con «Aggiungi la correzione»: resta fra i riferimenti finché
/// l'affermazione corrisponde ancora al testo ed è smentita.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct CorrectionRef {
    pub range: Range<usize>,
    pub term: String,
    pub text: String,
}

/// Esito di un'affermazione pronto per la finestra.
pub(super) struct ClaimNote {
    pub note: PromptNote,
    pub correction: Option<CorrectionRef>,
    /// Nota di una conferma (dimensione oltre il limite), da non duplicare con i vincoli.
    pub confirmed: bool,
    /// File citato che non c'è, da non duplicare con le note dei riferimenti.
    pub missing: Option<String>,
}

/// Stato delle verifiche delle affermazioni della finestra.
#[derive(Default)]
pub(super) struct ClaimsState {
    root: String,
    symbols: HashMap<(String, Query), SymbolSlot>,
    files: HashMap<String, FileSlot>,
    git: Option<GitSlot>,
    corrections: Vec<CorrectionRef>,
    /// Una richiesta di struttura di tabella è in corso (`Wake::Sql` rifà l'analisi).
    sql_waiting: bool,
    /// Elenco dei file usato dall'ultima analisi; `None` se l'indice non era pronto.
    files_mark: Option<FilesMark>,
    /// L'ultima analisi cita file (affermazioni o riferimenti): si rifà se l'elenco cambia.
    cites_files: bool,
    /// L'ultima analisi aveva affermazioni da verificare.
    active: bool,
    /// Ultimo comando visto dall'analisi, per accorgersi quando ne finisce un altro.
    last_command_seen: Option<CommandResult>,
}

impl ClaimsState {
    /// Dimentica i risultati (indice e disco cambiano), non le correzioni già aggiunte.
    pub(super) fn forget_results(&mut self) {
        self.symbols.clear();
        self.files.clear();
        self.git = None;
        self.sql_waiting = false;
    }

    /// Ricorda l'elenco dei file su cui si basa l'analisi che comincia.
    pub(super) fn note_files(&mut self, snap: Option<&Snapshot>) {
        self.files_mark = files_mark(snap);
    }

    pub(super) fn add_correction(&mut self, c: CorrectionRef) {
        if !self.corrections.iter().any(|x| x.range == c.range && x.text == c.text) {
            self.corrections.push(c);
        }
    }

    /// Toglie la correzione aggiunta con «Aggiungi la correzione» (per «Ripristina»).
    pub(super) fn remove_correction(&mut self, c: &CorrectionRef) {
        self.corrections.retain(|x| !(x.range == c.range && x.text == c.text));
    }

    pub(super) fn take_sql_waiting(&mut self) -> bool {
        std::mem::take(&mut self.sql_waiting)
    }

    /// Ferma le verifiche quando la finestra mostra un file di istruzioni.
    pub(super) fn disarm(&mut self) {
        self.active = false;
        self.cites_files = false;
        self.last_command_seen = None;
    }
}

impl App {
    /// Verifica le affermazioni sul progetto contenute nel testo `text` e restituisce le note per
    /// la finestra; aggiunge a `found` i riferimenti delle correzioni richieste dall'utente.
    pub(super) fn prompt_claims_analyzed(
        &mut self,
        root: &str,
        text: &str,
        material: &[Range<usize>],
        found: &mut Found,
        secrets: &KnownSecrets,
    ) -> Vec<ClaimNote> {
        if root.is_empty() {
            return Vec::new();
        }
        if self.prompt.claims.root != root {
            let files_mark = self.prompt.claims.files_mark.take();
            self.prompt.claims = ClaimsState { root: root.to_string(), files_mark, ..ClaimsState::default() };
        }
        let written = mask_material(text, material);
        let claims = claims::extract(&written);
        self.prompt.claims.active = !claims.is_empty() || !self.prompt.claims.corrections.is_empty();

        let root_path = Path::new(root);
        let snap = self.idx.registry.snapshot(root_path);
        let ready = snap.as_ref().is_some_and(|s| !s.state.is_dumb() && !s.loading);
        self.prompt.claims.cites_files = self.prompt.claims.active
            || !(found.notes.is_empty() && found.mentions.is_empty() && found.files.is_empty());

        let need_unsaved = claims.iter().any(|c| {
            matches!(
                c.kind,
                ClaimKind::FileExists | ClaimKind::SymbolLocation | ClaimKind::CallRelation | ClaimKind::LineCount
            )
        });
        let unsaved: Vec<UnsavedDoc> = if need_unsaved && !self.explorer.modified_files().is_empty() {
            self.explorer.unsaved_docs(root_path).into_iter().filter(|d| d.title.is_empty()).collect()
        } else {
            Vec::new()
        };

        let file_list = if ready {
            let mut files = snap.as_ref().map(|s| index::workspace_files(s)).unwrap_or_default();
            for doc in &unsaved {
                if let Some(rel) = super::prompt_refs_glue::relative(root_path, &doc.path)
                    && !files.iter().any(|p| path_key(p) == path_key(&rel))
                {
                    files.push(rel);
                }
            }
            Some(files)
        } else {
            None
        };

        let last_command = self.prompt_last_command();
        let max_file_lines = self.prompt_constraints_max_lines(root);
        let (tables, sql_waiting) = self.prompt_claim_table_facts(&claims);
        let git_dir = self.prompt_claim_git_dir(root);
        let waker = self.win.waker();
        let unsaved_texts: HashMap<String, &str> = unsaved
            .iter()
            .filter_map(|d| {
                let rel = super::prompt_refs_glue::relative(root_path, &d.path)?;
                Some((path_key(&rel), d.text.as_ref()))
            })
            .collect();

        let registry = &self.idx.registry;
        let state = &mut self.prompt.claims;
        state.sql_waiting = sql_waiting;
        state.last_command_seen = last_command.clone();
        let mut facts = Facts { file_list, last_command, max_file_lines, ..Facts::default() };

        for claim in &claims {
            match claim.kind {
                ClaimKind::SymbolLocation if !claim.subject.is_empty() => {
                    if let Some(locs) =
                        ensure_symbol(state, registry, root, &claim.subject, Query::Definitions, &unsaved)
                    {
                        facts.definitions.insert(claim.subject.clone(), locs);
                    }
                }
                ClaimKind::CallRelation => {
                    if !claim.subject.is_empty()
                        && let Some(locs) =
                            ensure_symbol(state, registry, root, &claim.subject, Query::Definitions, &unsaved)
                    {
                        facts.definitions.insert(claim.subject.clone(), locs);
                    }
                    if !claim.object.is_empty()
                        && let Some(locs) =
                            ensure_symbol(state, registry, root, &claim.object, Query::Usages, &unsaved)
                    {
                        facts.usages.insert(claim.object.clone(), locs);
                    }
                }
                _ => {}
            }
        }

        for claim in &claims {
            match claim.kind {
                ClaimKind::FileExists | ClaimKind::LineCount => {
                    let actual = match &facts.file_list {
                        Some(list) => list.iter().find(|p| path_matches(&claim.subject, p)).cloned(),
                        None if claim.kind == ClaimKind::LineCount => {
                            let p = clean_path(&claim.subject);
                            (!p.is_empty()).then_some(p)
                        }
                        None => None,
                    };
                    if let Some(path) = actual
                        && let Some(value) = file_value(state, root, &path, &unsaved_texts, &waker)
                        && let Some(lines) = value.lines
                    {
                        facts.file_lines.insert(path, lines);
                    }
                }
                ClaimKind::CallRelation => {
                    let defs = facts.definitions.get(&claim.subject).cloned().unwrap_or_default();
                    for def in defs {
                        if facts.file_definitions.contains_key(&def.file) {
                            continue;
                        }
                        if let Some(value) = file_value(state, root, &def.file, &unsaved_texts, &waker)
                            && let Some(definitions) = value.definitions
                        {
                            facts.file_definitions.insert(def.file.clone(), definitions);
                        }
                    }
                }
                _ => {}
            }
        }

        if claims.iter().any(|c| c.kind == ClaimKind::Committed)
            && let Some(dir) = git_dir
        {
            facts.git = git_value(state, &dir, &waker);
        }
        facts.tables = tables;

        let checks: Vec<ClaimCheck> = claims.iter().map(|c| claims::verify(c, &facts)).collect();
        update_corrections(state, text, &checks);
        for c in &state.corrections {
            let term = secrets.obscure(&c.term).text;
            let target = secrets.obscure(&c.text).text;
            if !found.references.iter().any(|r| r.term == term && r.target == target) {
                found.references.push(emit::Reference::quote(term, target));
            }
        }

        let mut notes = claim_notes(text, &checks, crate::entity::i18n::lang());
        drop_twin_notes(text, &mut found.notes, &mut notes);
        for cn in &mut notes {
            cn.note.message = secrets.obscure(&cn.note.message).text;
        }
        notes
    }

    /// Poll dei risultati asincroni delle affermazioni: `true` se qualcosa è arrivato e l'analisi
    /// va rifatta.
    pub(super) fn prompt_claims_arrived(&mut self) -> bool {
        let active = self.prompt.claims.active;
        let window_open = self.explorer.prompt_snapshot().is_some();
        let command_changed =
            active && window_open && self.prompt.claims.last_command_seen != self.prompt_last_command();
        let state = &mut self.prompt.claims;
        let mut news = command_changed;
        for slot in state.symbols.values_mut() {
            if slot.done {
                continue;
            }
            let batch = slot.handle.take();
            if !batch.found.is_empty() {
                slot.locations.extend(index::locations(&batch.found));
            }
            if batch.done {
                slot.locations.sort();
                slot.locations.dedup();
                slot.done = true;
                slot.failed = batch.error.is_some();
                news = true;
            }
        }
        for slot in state.files.values() {
            if let Ok(mut s) = slot.lock()
                && std::mem::take(&mut s.arrived)
            {
                news = true;
            }
        }
        if let Some(git) = &state.git
            && let Ok(mut s) = git.data.lock()
            && std::mem::take(&mut s.arrived)
        {
            news = true;
        }
        news
    }

    /// L'indice del workspace attivo è diventato pronto, o un file è stato creato, cancellato o
    /// rinominato: l'analisi di un testo che cita file va rifatta. Se ne sta già per partire una (pausa
    /// nella scrittura) ci pensa quella.
    pub(super) fn prompt_claims_index_news(&mut self) -> bool {
        if !self.prompt.claims.cites_files || self.prompt.pending_version.is_some() || self.explorer.prompt_snapshot().is_none() {
            return false;
        }
        let Some(cwd) = self.tabs.get(self.active).map(|t| t.cwd.clone()) else { return false };
        if cwd.is_empty() || self.prompt.claims.root != cwd {
            return false;
        }
        self.prompt.claims.files_mark != files_mark(self.idx.registry.snapshot(Path::new(&cwd)).as_deref())
    }

    fn prompt_constraints_max_lines(&mut self, root: &str) -> Option<u32> {
        let waker = self.win.waker();
        self.prompt.constraints.max_file_lines(root, &waker)
    }

    /// Ultimo comando terminato con un codice di uscita (OSC 133) del pane di destinazione, o di
    /// un altro pane della stessa cartella.
    fn prompt_last_command(&self) -> Option<CommandResult> {
        let (first, cwd) = match self.prompt.destination.and_then(|id| self.panes.get(&id).map(|p| (id, p.cwd.clone()))) {
            Some((id, cwd)) => (Some(id), Some(cwd)),
            None => {
                let focus = self.tabs.get(self.active).map(|t| t.layout.focus);
                let cwd = focus.and_then(|id| self.panes.get(&id)).map(|p| p.cwd.clone());
                (focus, cwd)
            }
        };
        let mut order: Vec<PaneId> = Vec::new();
        if let Some(id) = first {
            order.push(id);
        }
        if let Some(cwd) = cwd.filter(|c| !c.is_empty()) {
            let mut others: Vec<PaneId> =
                self.panes.iter().filter(|(id, p)| Some(**id) != first && p.cwd == cwd).map(|(id, _)| *id).collect();
            others.sort_by_key(|id| id.0);
            order.extend(others);
        }
        for id in order {
            let Some(p) = self.panes.get(&id) else { continue };
            let commands = p.term().map(|t| t.vt.commands()).unwrap_or_default();
            if let Some(c) = commands.last().and_then(command_result) {
                return Some(c);
            }
        }
        None
    }

    /// Cartella per lo stato git: quella del pane di destinazione, altrimenti la radice.
    fn prompt_claim_git_dir(&self, root: &str) -> Option<String> {
        self.prompt
            .destination
            .and_then(|id| self.panes.get(&id))
            .map(|p| p.cwd.clone())
            .filter(|c| !c.is_empty())
            .or_else(|| (!root.is_empty()).then(|| root.to_string()))
    }

    /// Fatti sulle tabelle citate dalle affermazioni: cataloghi SQL già in memoria e strutture
    /// lette o richieste al thread della connessione. Nessuna connessione parte da qui.
    fn prompt_claim_table_facts(&self, claims: &[Claim]) -> (HashMap<String, TableFacts>, bool) {
        let subjects: Vec<&str> =
            claims.iter().filter(|c| c.kind == ClaimKind::TableColumn).map(|c| c.subject.as_str()).collect();
        if subjects.is_empty() {
            return (HashMap::new(), false);
        }
        let mut sources: Vec<ClaimSqlSource> = Vec::new();
        for conn in &self.config.sql.connections {
            if let Some(catalog) = sql_catalog::ready(&conn.name) {
                let open = runner::is_open(&conn.name);
                sources.push(ClaimSqlSource { name: conn.name.clone(), catalog, open });
            }
        }
        sources.sort_by_key(|s| !s.open);
        let mut out: HashMap<String, TableFacts> = HashMap::new();
        let mut waiting = false;
        for subject in subjects {
            if out.contains_key(subject) {
                continue;
            }
            let mut chosen: Option<(usize, crate::entity::sql_table_info::TableId)> = None;
            let mut handled = false;
            for (i, src) in sources.iter().enumerate() {
                let catalog = TableCatalog::from_catalog(&src.catalog, &[]);
                if let Some(table) = catalog.find(None, subject) {
                    if !table.columns.is_empty() {
                        out.insert(
                            subject.to_string(),
                            TableFacts {
                                exists: true,
                                columns: table.columns.iter().map(|c| c.name.clone()).collect(),
                            },
                        );
                        handled = true;
                        break;
                    }
                    if chosen.is_none() {
                        chosen = Some((i, table.id.clone()));
                    }
                }
            }
            if handled {
                continue;
            }
            let Some((i, id)) = chosen else {
                let all_complete = !sources.is_empty()
                    && sources.iter().all(|src| {
                        super::prompt_sql_glue::main_schema(&src.catalog)
                            .is_some_and(super::prompt_sql_glue::list_complete)
                    });
                if all_complete {
                    out.insert(subject.to_string(), TableFacts { exists: false, columns: Vec::new() });
                }
                continue;
            };
            let src = &sources[i];
            match sql_catalog::table_info(&src.name, &id.schema, &id.table) {
                Some(Ok(info)) => {
                    if let Some(facts) = sql_catalog::table_facts_of(&info) {
                        out.insert(subject.to_string(), facts);
                    }
                }
                Some(Err(_)) => {}
                None if src.open => {
                    let branch = Branch::TableInfo { schema: id.schema, table: id.table };
                    sql_catalog::request_branch(&src.name, None, branch);
                    waiting = true;
                }
                None => {}
            }
        }
        (out, waiting)
    }
}

/// Segno dell'elenco dei file, con l'indice pronto.
fn files_mark(snap: Option<&Snapshot>) -> Option<FilesMark> {
    snap.filter(|s| !s.state.is_dumb() && !s.loading).map(Snapshot::files_mark)
}

struct ClaimSqlSource {
    name: String,
    catalog: Arc<Catalog>,
    open: bool,
}

fn ensure_symbol(
    state: &mut ClaimsState,
    registry: &IndexRegistry,
    root: &str,
    name: &str,
    what: Query,
    unsaved: &[UnsavedDoc],
) -> Option<Vec<Location>> {
    let key = (name.to_string(), what);
    if let Some(slot) = state.symbols.get(&key) {
        return (slot.done && !slot.failed).then(|| slot.locations.clone());
    }
    if state.symbols.len() >= MAX_SYMBOL_CLAIMS {
        return None;
    }
    let what = match what {
        Query::Definitions => SymbolQuery::Definitions,
        Query::Usages => SymbolQuery::Usages,
    };
    let handle = registry.symbols(SymbolRequest {
        root: std::path::PathBuf::from(root),
        name: name.to_string(),
        what,
        unsaved: unsaved.to_vec(),
        max_hits: MAX_SYMBOL_HITS,
    });
    state
        .symbols
        .insert(key, SymbolSlot { handle, locations: Vec::new(), done: false, failed: false });
    None
}

fn file_value(
    state: &mut ClaimsState,
    root: &str,
    rel: &str,
    unsaved: &HashMap<String, &str>,
    waker: &Waker,
) -> Option<FileValue> {
    let key = path_key(rel);
    if let Some(text) = unsaved.get(&key) {
        // Quando il file viene salvato si rilegge il disco, non il valore vecchio in cache.
        if let Some(slot) = state.files.get(&key)
            && let Ok(mut s) = slot.lock()
        {
            s.read_at = None;
        }
        return Some(FileValue {
            lines: Some(FileLines::of_text(text)),
            definitions: Some(index::definitions_of_text(rel, text)),
        });
    }
    let slot = state.files.entry(key).or_default().clone();
    let mut s = slot.lock().unwrap_or_else(|e| e.into_inner());
    if !s.loading && s.read_at.is_none_or(|at| at.elapsed() >= FACTS_TTL) {
        s.loading = true;
        let (dir, rel, waker, shared) = (root.to_string(), rel.to_string(), waker.clone(), slot.clone());
        let spawned = std::thread::Builder::new().name("prompt-claims-file".into()).spawn(move || {
            let value = FileValue {
                lines: index::file_lines(Path::new(&dir), &rel),
                definitions: index::file_definitions(Path::new(&dir), &rel),
            };
            let mut s = shared.lock().unwrap_or_else(|e| e.into_inner());
            let had = s.value.as_ref().is_some_and(|v| v.lines.is_some() || v.definitions.is_some());
            let has = value.lines.is_some() || value.definitions.is_some();
            let changed = s.value.as_ref() != Some(&value) && (had || has);
            s.value = Some(value);
            s.loading = false;
            s.read_at = Some(Instant::now());
            if changed {
                s.arrived = true;
            }
            drop(s);
            if changed {
                waker.wake(Wake::Usage);
            }
        });
        if spawned.is_err() {
            s.loading = false;
        }
    }
    s.value.clone()
}

fn git_value(state: &mut ClaimsState, dir: &str, waker: &Waker) -> Option<GitFacts> {
    if state.git.as_ref().is_none_or(|g| g.dir != dir) {
        state.git = Some(GitSlot { dir: dir.to_string(), data: Arc::default() });
    }
    let slot = state.git.as_ref().expect("slot git appena creato").data.clone();
    let mut s = slot.lock().unwrap_or_else(|e| e.into_inner());
    if !s.loading && s.read_at.is_none_or(|at| at.elapsed() >= FACTS_TTL) {
        s.loading = true;
        let (dir, waker, shared) = (dir.to_string(), waker.clone(), slot.clone());
        let spawned = std::thread::Builder::new().name("prompt-claims-git".into()).spawn(move || {
            let found = git::claim_facts(Path::new(&dir)).ok();
            let mut s = shared.lock().unwrap_or_else(|e| e.into_inner());
            let prev = s.value.as_ref().and_then(|o| o.clone());
            let changed = prev != found && (prev.is_some() || found.is_some());
            s.value = Some(found);
            s.loading = false;
            s.read_at = Some(Instant::now());
            if changed {
                s.arrived = true;
            }
            drop(s);
            if changed {
                waker.wake(Wake::Usage);
            }
        });
        if spawned.is_err() {
            s.loading = false;
        }
    }
    s.value.as_ref().and_then(|o| o.clone())
}

fn update_corrections(state: &mut ClaimsState, text: &str, checks: &[ClaimCheck]) {
    state.corrections.retain_mut(|c| {
        if text.get(c.range.clone()) != Some(c.term.as_str()) {
            return false;
        }
        match checks.iter().find(|ch| ch.claim.span == c.range) {
            Some(ch) if ch.verdict == Verdict::Confirmed => false,
            Some(ch) if ch.verdict == Verdict::Denied => {
                if let Some(correction) = ch.correction_text()
                    && correction != c.text
                {
                    c.text = correction.to_string();
                }
                true
            }
            _ => true,
        }
    });
}

/// Trasforma gli esiti in note per la finestra: le non verificabili non danno note, le confermate
/// solo se hanno qualcosa da dire (limite di righe), le smentite con «Aggiungi la correzione».
pub(super) fn claim_notes(text: &str, checks: &[ClaimCheck], lang: Lang) -> Vec<ClaimNote> {
    let mut out = Vec::new();
    for check in checks {
        match check.verdict {
            Verdict::Unverifiable => {}
            Verdict::Confirmed => {
                if check.notes.is_empty() {
                    continue;
                }
                let note = PromptNote {
                    range: check.claim.span.clone(),
                    title: t(lang, "Affermazione confermata").to_string(),
                    message: check.notes.join(" "),
                    severity: NoteSeverity::Suggestion,
                    family: Family::AffermazioneConfermata,
                    action: None,
                    secondary_action: None,
                    choices: Vec::new(),
                    files: Vec::new(),
                };
                out.push(ClaimNote { note, correction: None, confirmed: true, missing: None });
            }
            Verdict::Denied => {
                let base = check.notes.join(" ");
                let correction = check.correction.as_ref();
                let message = match correction {
                    Some(c) if base.is_empty() => c.text.clone(),
                    Some(c) if !base.contains(c.text.as_str()) => {
                        let text = c.text.trim_end().trim_end_matches('.');
                        format!("{} {}", sentence(&base), fill_lang(lang, "Correzione: {}.", &[text]))
                    }
                    _ => base,
                };
                let missing = check.missing_file().map(str::to_string);
                let ref_action = correction.map(|c| CorrectionRef {
                    range: check.claim.span.clone(),
                    term: text.get(check.claim.span.clone()).unwrap_or_default().to_string(),
                    text: c.text.clone(),
                });
                let note = PromptNote {
                    range: check.claim.span.clone(),
                    title: t(lang, "Affermazione smentita").to_string(),
                    message,
                    severity: NoteSeverity::Warning,
                    family: Family::AffermazioneSmentita,
                    action: ref_action.as_ref().map(|_| t(lang, claims::ADD_CORRECTION).to_string()),
                    secondary_action: None,
                    choices: Vec::new(),
                    files: Vec::new(),
                };
                out.push(ClaimNote { note, correction: ref_action, confirmed: false, missing });
            }
        }
    }
    out
}

/// La frase chiusa da un punto, se non finisce già con un segno.
fn sentence(text: &str) -> String {
    let text = text.trim_end();
    if text.is_empty() || text.ends_with(['.', '!', '?', '…', ':']) { text.to_string() } else { format!("{text}.") }
}

/// Lo stesso file mancante, nello stesso punto del testo, ha una nota sola: resta quella dei
/// riferimenti se dice qualcosa in più (nome vicino, rinomina, commit), altrimenti la smentita, che
/// ha la correzione.
fn drop_twin_notes(text: &str, refs: &mut Vec<(PromptNote, RefAction)>, claims: &mut Vec<ClaimNote>) {
    claims.retain(|c| {
        let Some(missing) = &c.missing else { return true };
        let twin = refs.iter().position(|(n, _)| {
            n.family == Family::FileRiferimento
                && n.range.start < c.note.range.end
                && c.note.range.start < n.range.end
                && text.get(n.range.clone()).is_some_and(|m| path_key(without_line(m)) == path_key(missing))
        });
        let Some(i) = twin else { return true };
        let plain = says_only_missing(&refs[i].0);
        if plain {
            refs.remove(i);
        }
        plain
    });
}

/// Il percorso senza `:riga` o `:riga:colonna`.
fn without_line(path: &str) -> &str {
    let mut p = path.trim().trim_matches('`');
    while let Some((head, n)) = p.rsplit_once(':')
        && !n.is_empty()
        && n.bytes().all(|b| b.is_ascii_digit())
    {
        p = head;
    }
    p
}

/// Ultimo comando con codice di uscita, con l'ultima riga non vuota dell'output.
fn command_result(c: &PaneCommand) -> Option<CommandResult> {
    let exit = c.exit_code?;
    let command = c.command.trim().to_string();
    if command.is_empty() {
        return None;
    }
    let tail = c.output.iter().rev().map(|l| l.trim()).find(|l| !l.is_empty()).map(str::to_string);
    Some(CommandResult { command, exit, tail })
}

/// Sostituisce il materiale incollato con spazi mantenendo gli offset in byte.
fn mask_material(text: &str, material: &[Range<usize>]) -> String {
    if material.is_empty() {
        return text.to_string();
    }
    text.char_indices()
        .flat_map(|(i, c)| {
            let gone = c != '\n' && material.iter().any(|r| r.contains(&i));
            std::iter::repeat_n(if gone { ' ' } else { c }, if gone { c.len_utf8() } else { 1 })
        })
        .collect()
}

fn path_key(p: &str) -> String {
    let p = p.trim().replace('\\', "/");
    let p = p.strip_prefix("./").unwrap_or(&p);
    p.trim_end_matches('/').to_lowercase()
}

fn path_matches(claimed: &str, actual: &str) -> bool {
    let c = path_key(claimed);
    let a = path_key(actual);
    if c.is_empty() {
        return false;
    }
    a == c || a.ends_with(&format!("/{c}"))
}

fn clean_path(p: &str) -> String {
    let p = p.trim().replace('\\', "/");
    let p = p.strip_prefix("./").unwrap_or(&p).trim_end_matches('/');
    p.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::prompt::claims::extract;

    fn loc(file: &str, line: u32) -> Location {
        Location { file: file.into(), line, col: 0 }
    }

    #[test]
    fn i30_notes_only_for_confirmed_with_content_and_denied() {
        let text = "aggiungi a `usage.rs` una funzione; `paste_text` sta in `app.rs`; in produzione funziona";
        let claims = extract(text);
        assert_eq!(claims.len(), 3);
        let mut facts = Facts::default();
        facts.file_list = Some(vec!["src/boundary/system/usage.rs".into()]);
        facts.file_lines.insert("src/boundary/system/usage.rs".into(), FileLines { before_tests: 1817, total: 1900 });
        facts.max_file_lines = Some(1500);
        facts.definitions.insert("paste_text".into(), vec![loc("src/control/app/keys.rs", 774)]);
        let checks: Vec<ClaimCheck> = claims.iter().map(|c| claims::verify(c, &facts)).collect();
        assert_eq!(checks.iter().map(|c| c.verdict).collect::<Vec<_>>(), [Verdict::Confirmed, Verdict::Denied, Verdict::Unverifiable]);
        let notes = claim_notes(text, &checks, Lang::It);
        assert_eq!(notes.len(), 2);
        assert!(notes[0].confirmed && notes[0].note.message.contains("1.817") && notes[0].note.action.is_none());
        assert!(!notes[1].confirmed);
        assert_eq!(notes[1].note.title, "Affermazione smentita");
        assert_eq!(notes[1].note.action.as_deref(), Some(claims::ADD_CORRECTION));
        assert!(notes[1].note.message.contains("src/control/app/keys.rs:775"));
        assert_eq!(notes[1].correction.as_ref().unwrap().term, "`paste_text` sta in `app.rs`");
    }

    #[test]
    fn confirmed_without_notes_and_denied_without_correction_text() {
        let text = "aggiungi a `usage.rs` una funzione";
        let claims = extract(text);
        let mut facts = Facts::default();
        facts.file_list = Some(vec!["src/usage.rs".into()]);
        let check = claims::verify(&claims[0], &facts);
        assert_eq!(check.verdict, Verdict::Confirmed);
        assert!(claim_notes(text, &[check], Lang::It).is_empty());

        let missing = extract("aggiungi a `manca.rs` una funzione");
        let check = claims::verify(&missing[0], &facts);
        let notes = claim_notes("aggiungi a `manca.rs` una funzione", &[check], Lang::It);
        assert_eq!(notes.len(), 1);
        assert!(notes[0].note.message.contains("manca.rs"));
        assert!(notes[0].correction.is_some());
    }

    fn denied(text: &str, lang: Lang) -> Vec<ClaimNote> {
        let mut facts = Facts::default();
        facts.file_list = Some(vec!["src/usage.rs".into()]);
        let checks: Vec<ClaimCheck> = extract(text).iter().map(|c| claims::verify(c, &facts)).collect();
        claim_notes(text, &checks, lang)
    }

    #[test]
    fn message_and_correction_are_two_sentences() {
        let text = "aggiungi a `utils.ts` una funzione";
        assert_eq!(
            denied(text, Lang::It)[0].note.message,
            "il file `utils.ts` non è nel progetto. Correzione: nessun file `utils.ts` nel progetto."
        );
        assert_eq!(
            denied(text, Lang::En)[0].note.message,
            "il file `utils.ts` non è nel progetto. Correction: nessun file `utils.ts` nel progetto."
        );
        assert_eq!(sentence("già chiusa."), "già chiusa.");
        assert_eq!(sentence("aperta "), "aperta.");
        assert_eq!(sentence(""), "");
    }

    fn ref_note(title: &str, range: Range<usize>) -> (PromptNote, RefAction) {
        let note = PromptNote {
            range,
            title: title.into(),
            message: String::new(),
            severity: NoteSeverity::Suggestion,
            family: Family::FileRiferimento,
            action: None,
            secondary_action: None,
            choices: Vec::new(),
            files: Vec::new(),
        };
        (note, RefAction::Nothing)
    }

    #[test]
    fn one_note_for_the_same_missing_file() {
        use crate::entity::i18n::tr;
        let text = "aggiungi a `src/utils.ts` una funzione e guarda `src/altro.ts`";
        let at = |m: &str| text.find(m).unwrap()..text.find(m).unwrap() + m.len();
        // Solo «File non trovato»: resta la smentita, con il suo pulsante.
        let mut refs = vec![ref_note(tr("File non trovato"), at("src/utils.ts"))];
        let mut notes = denied(text, Lang::It);
        assert_eq!(notes.len(), 2);
        drop_twin_notes(text, &mut refs, &mut notes);
        assert!(refs.is_empty());
        assert_eq!(notes.len(), 2);
        assert!(notes[0].correction.is_some());
        // Un nome da proporre, una rinomina o un commit dicono di più: resta il riferimento.
        for title in ["Nome non trovato", "File rinominato", "File cancellato"] {
            let mut refs = vec![ref_note(tr(title), at("src/utils.ts"))];
            let mut notes = denied(text, Lang::It);
            drop_twin_notes(text, &mut refs, &mut notes);
            assert_eq!(refs.len(), 1, "{title}");
            assert_eq!(notes.len(), 1, "{title}");
            assert_eq!(notes[0].missing.as_deref(), Some("src/altro.ts"), "l'altro file resta segnalato");
        }
        // Un altro bersaglio che si sovrappone, per esempio una descrizione a parole: restano entrambe.
        let mut refs = vec![ref_note(tr("Nome non trovato"), 0..text.len())];
        let mut notes = denied(text, Lang::It);
        drop_twin_notes(text, &mut refs, &mut notes);
        assert_eq!((refs.len(), notes.len()), (1, 2));
        assert_eq!(without_line("`src/a.ts:12:3`"), "src/a.ts");
        assert_eq!(without_line("src/a.ts"), "src/a.ts");
    }

    #[test]
    fn files_mark_needs_a_ready_index() {
        use crate::entity::index::IndexState;
        let ready = Snapshot { state: IndexState::Ready, ..Snapshot::default() };
        assert!(files_mark(Some(&ready)).is_some() && files_mark(Some(&ready)) == files_mark(Some(&ready)));
        assert!(files_mark(Some(&Snapshot { loading: true, ..ready.clone() })).is_none());
        assert!(files_mark(Some(&Snapshot::default())).is_none() && files_mark(None).is_none());
        // Un cambiamento dell'elenco che non ne cambia il numero di file si vede lo stesso.
        let renamed = Snapshot { change: Default::default(), ..ready.clone() };
        assert!(files_mark(Some(&ready)) != files_mark(Some(&renamed)));
    }

    #[test]
    fn corrections_survive_while_denied_and_drop_when_confirmed_or_text_changes() {
        let text = "`paste_text` sta in `app.rs`";
        let claims = extract(text);
        let span = claims[0].span.clone();
        let check = |verdict: Verdict, correction: &str| ClaimCheck {
            claim: claims[0].clone(),
            verdict,
            notes: vec!["nota".into()],
            correction: (verdict == Verdict::Denied).then(|| claims::Correction {
                label: claims::ADD_CORRECTION,
                text: correction.into(),
            }),
        };
        let mut state = ClaimsState::default();
        state.add_correction(CorrectionRef {
            range: span.clone(),
            term: text[span.clone()].to_string(),
            text: "`paste_text` è in src/keys.rs:775".into(),
        });
        // Ancora smentita con correzione aggiornata: resta e si aggiorna.
        update_corrections(&mut state, text, &[check(Verdict::Denied, "`paste_text` è in src/keys.rs:700")]);
        assert_eq!(state.corrections.len(), 1);
        assert!(state.corrections[0].text.contains(":700"));
        // Non verificabile: resta.
        update_corrections(&mut state, text, &[check(Verdict::Unverifiable, "")]);
        assert_eq!(state.corrections.len(), 1);
        // Confermata: sparisce.
        update_corrections(&mut state, text, &[check(Verdict::Confirmed, "")]);
        assert!(state.corrections.is_empty());
        // Testo cambiato nell'intervallo: sparisce.
        state.add_correction(CorrectionRef {
            range: span,
            term: "`paste_text` sta in `app.rs`".into(),
            text: "altra".into(),
        });
        update_corrections(&mut state, "`paste_text` sta in `lib.rs`", &[check(Verdict::Denied, "altra")]);
        assert!(state.corrections.is_empty());
    }

    #[test]
    fn last_command_uses_exit_code_and_tail() {
        let no_exit = PaneCommand { command: "cargo test".into(), output: vec!["ok".into()], exit_code: None };
        assert_eq!(command_result(&no_exit), None);
        let failed = PaneCommand {
            command: " cargo test sql:: \n".into(),
            output: vec!["running 1 test".into(), "test result: FAILED".into(), "".into()],
            exit_code: Some(101),
        };
        let r = command_result(&failed).unwrap();
        assert_eq!(r.command, "cargo test sql::");
        assert_eq!(r.exit, 101);
        assert_eq!(r.tail.as_deref(), Some("test result: FAILED"));
        let empty = PaneCommand { command: "   ".into(), output: Vec::new(), exit_code: Some(0) };
        assert_eq!(command_result(&empty), None);
    }

    #[test]
    fn paths_match_short_names_and_pasted_material_keeps_offsets() {
        assert!(path_matches("usage.rs", "src/boundary/system/usage.rs"));
        assert!(path_matches("src/usage.rs", "SRC\\usage.rs"));
        assert!(!path_matches("", "src/usage.rs"));
        assert!(!path_matches("other.rs", "src/usage.rs"));
        let text = "aggiungi a `usage.rs`\nil test ora passa";
        let masked = mask_material(text, &[text.find('\n').unwrap() + 1..text.len()]);
        assert_eq!(masked.len(), text.len());
        assert!(masked.contains("`usage.rs`"));
        assert!(!masked.contains("passa"));
        assert!(extract(&masked).iter().all(|c| c.kind == ClaimKind::FileExists));
    }

    #[test]
    fn sql_table_facts_prefer_catalog_columns_and_know_missing_tables() {
        use crate::entity::sql_catalog::{Answer, Catalog, Obj, ObjKind, Page, Schemas};
        use crate::entity::sql::{Engine};
        let mut cat = Catalog::new(Schemas { names: vec!["main".into()], default: "main".into(), engine: Engine::Sqlite });
        let branch = Branch::Objects { schema: "main".into(), kind: ObjKind::Table, filter: String::new(), offset: 0 };
        cat.apply(
            &branch,
            Answer::Page(Page {
                rows: vec![Obj { name: "ordini".into(), kind: ObjKind::Table, parent: String::new() }],
                more: false,
            }),
        );
        let sources = vec![ClaimSqlSource { name: "prova".into(), catalog: Arc::new(cat), open: false }];
        let catalog = TableCatalog::from_catalog(&sources[0].catalog, &[]);
        let table = catalog.find(None, "ordini").unwrap();
        assert!(table.columns.is_empty());
        assert!(super::super::prompt_sql_glue::main_schema(&sources[0].catalog).is_some());
    }
}
