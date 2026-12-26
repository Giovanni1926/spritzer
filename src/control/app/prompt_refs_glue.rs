//! Finestra del prompt: riferimenti risolti (#146). Le menzioni scritte a mano (percorsi, simboli,
//! tabelle) e i deittici («questo file», «l'errore», «ieri») diventano riferimenti in coda al
//! «Dopo»; con più candidati nasce la nota «Scegli», con un refuso «Forse …».
//!
//! I file si cercano nell'elenco dell'indice; le definizioni, i commit di ieri e la cronologia delle
//! rinomine (#166) arrivano da thread: finché non ci sono, il «Dopo» esce senza.
//!
//! Un simbolo e una sezione Markdown citata diventano `file:inizio-fine` (#151): il file si legge
//! in un thread e finché non c'è il riferimento resta `file:riga` (o il solo file).

use super::prompt_preview_glue::read_text;
use super::{App, MenuCtx};
use crate::boundary::platform::os;
use crate::boundary::system::index::{SearchHandle, SymbolQuery, SymbolRequest};
use crate::boundary::system::git;
use crate::boundary::system::sql::catalog as sql_catalog;
use crate::boundary::ui::explorer::{FileLink, NoteSeverity, PromptNote};
use crate::boundary::ui::menu::{Menu, MenuItem};
use crate::control::input::Wake;
use crate::entity::i18n::{fill, tr};
use crate::entity::prompt::line_range::{self, LineRange, Section};
use crate::entity::prompt::{Fate, HistoryEntry, emit, fate_of};
use crate::entity::prompt::preview::CodeSpot;
use crate::entity::prompt::review::Family;
use crate::entity::prompt::resolve::{
    self, Candidate, CandidateKind, Commit, DeicticContext, DeicticKind, Mention, MentionKind, Note, PaneError, Reference,
    Resolution,
};
use std::collections::HashMap;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

/// Simboli cercati al massimo per un prompt: oltre, il testo è materiale e non una richiesta.
const MAX_SYMBOLS: usize = 20;
/// Definizioni lette per simbolo: con di più la scelta non sarebbe leggibile.
const MAX_CANDIDATES: usize = 20;
/// Commit con rinomine o cancellazioni letti per un percorso che non esiste più.
const HISTORY_COMMITS: usize = 500;
/// Rinomine successive seguite al massimo.
const MAX_RENAME_STEPS: usize = 5;

enum Symbol {
    Searching(SymbolQuery, SearchHandle, Vec<Candidate>),
    /// Definizioni con quel nome e, se non ce ne sono, quelle del nome più vicino.
    Done { exact: Vec<Candidate>, near: Vec<Candidate> },
}

type Commits = Arc<Mutex<Option<Vec<Commit>>>>;

/// Cronologia delle rinomine e cancellazioni, dalla più recente.
struct History {
    /// Cartella del workspace rispetto alla radice del repository (`src/`), o vuota.
    prefix: String,
    entries: Vec<HistoryEntry>,
}

type SharedHistory = Arc<Mutex<Option<Arc<History>>>>;

/// File letti al massimo per gli intervalli di righe di un prompt.
const MAX_TEXTS: usize = 20;

/// Testo di un file citato; `text` è `None` se non si può leggere (binario, troppo grande).
#[derive(Default)]
struct FileText {
    text: Option<String>,
    /// Sezioni di un file Markdown.
    sections: Vec<Section>,
}

/// Lettura di un file citato, avviata in un thread.
struct TextSlot {
    /// Data e dimensione del file quando è partita: se cambiano si rilegge.
    stamp: (Option<SystemTime>, u64),
    data: Arc<Mutex<Option<Arc<FileText>>>>,
    /// Il risultato è già stato segnalato alla finestra.
    shown: bool,
}

/// Ricerche e scelte della finestra per il workspace `root`.
#[derive(Default)]
pub(super) struct RefsState {
    root: String,
    /// Ultimo file mostrato nell'editor: «questo file» (la finestra stessa prende il suo posto).
    pub(super) last_file: Option<PathBuf>,
    symbols: HashMap<String, Symbol>,
    /// Commit di ieri, con la data per cui sono stati letti.
    yesterday: Option<(String, Commits)>,
    /// I commit di ieri letti dal thread sono già nel «Dopo».
    yesterday_shown: bool,
    /// Cronologia git, letta una volta sola al primo percorso citato che non esiste.
    history: Option<SharedHistory>,
    /// La cronologia letta dal thread è già nel «Dopo».
    history_shown: bool,
    /// File letti per gli intervalli di righe, per percorso relativo.
    texts: HashMap<String, TextSlot>,
}

impl RefsState {
    /// Dimentica i risultati (le righe cambiano mentre l'agente lavora), non le scelte.
    /// Radice del workspace dell'ultima analisi.
    pub(super) fn root(&self) -> &str {
        &self.root
    }

    pub(super) fn forget_results(&mut self) {
        self.symbols.clear();
        self.yesterday = None;
        self.yesterday_shown = false;
        self.history = None;
        self.history_shown = false;
        self.texts.clear();
    }

    /// `true` una volta sola per ogni file letto da un thread.
    pub(super) fn take_texts_news(&mut self) -> bool {
        let mut news = false;
        for slot in self.texts.values_mut().filter(|s| !s.shown) {
            if slot.data.lock().unwrap_or_else(|e| e.into_inner()).is_some() {
                slot.shown = true;
                news = true;
            }
        }
        news
    }

    /// `true` una volta sola quando la cronologia delle rinomine è arrivata.
    pub(super) fn take_history_news(&mut self) -> bool {
        let ready = self.history.as_ref().is_some_and(|h| h.lock().unwrap_or_else(|e| e.into_inner()).is_some());
        let news = ready && !self.history_shown;
        self.history_shown |= ready;
        news
    }

    /// Qualche definizione è ancora in ricerca.
    pub(super) fn searching(&self) -> bool {
        self.symbols.values().any(|s| matches!(s, Symbol::Searching(..)))
    }

    /// `true` una volta sola quando i commit di ieri sono arrivati.
    pub(super) fn take_yesterday_news(&mut self) -> bool {
        let ready = self.yesterday.as_ref().is_some_and(|(_, c)| c.lock().unwrap_or_else(|e| e.into_inner()).is_some());
        let news = ready && !self.yesterday_shown;
        self.yesterday_shown |= ready;
        news
    }
}

/// Cosa fa il pulsante di una nota sui riferimenti.
#[derive(Clone)]
pub(super) enum RefAction {
    Choose(String, Vec<Candidate>),
    Use(String, Candidate),
    /// Nota senza pulsante (file cancellato o non trovato).
    Nothing,
}

impl RefAction {
    /// Azione di «Usa» sul candidato `k` di una scelta.
    pub(super) fn choice(&self, k: usize) -> Option<RefAction> {
        match self {
            RefAction::Choose(mention, candidates) => Some(RefAction::Use(mention.clone(), candidates.get(k)?.clone())),
            RefAction::Use(..) | RefAction::Nothing => None,
        }
    }
}

/// Riferimenti trovati in un testo.
#[derive(Default)]
pub(super) struct Found {
    pub references: Vec<emit::Reference>,
    pub notes: Vec<(PromptNote, RefAction)>,
    /// Menzioni già risolte verso un file: nel «Prima» hanno la sottolineatura tenue e la scheda
    /// con l'anteprima, ma non stanno nell'elenco delle note (#197).
    pub mentions: Vec<PromptNote>,
    /// Tratti del testo già risolti: lì la nota «riferimenti non risolti» non serve.
    pub resolved: Vec<Range<usize>>,
    /// File a cui porta il testo scritto a mano, candidati compresi (sessione nuova, #144).
    pub files: Vec<String>,
    /// Permessi veri per la nota «operazione rischiosa» (#155).
    pub risk: super::prompt_risk_glue::RiskFacts,
    /// Proposta di verifica dal terminale o dal progetto (#150).
    pub verify: Option<crate::entity::prompt::verify::Proposal>,
}

impl App {
    /// Ricorda il file mostrato nell'editor, per «questo file».
    pub(super) fn prompt_note_file(&mut self) {
        if let Some(p) = self.explorer.shown_file()
            && self.prompt.refs.last_file.as_deref() != Some(p)
        {
            self.prompt.refs.last_file = Some(p.to_path_buf());
        }
    }

    /// Riferimenti del testo scritto a mano: `pasted` si esclude, ma aiuta a scegliere.
    pub(super) fn prompt_references(&mut self, text: &str, pasted: &[Range<usize>], files: &[String]) -> Found {
        let Some(root) = self.tabs.get(self.active).map(|t| t.cwd.clone()) else { return Found::default() };
        if self.prompt.refs.root != root {
            let last_file = self.prompt.refs.last_file.take();
            self.prompt.refs = RefsState { root: root.clone(), last_file, ..RefsState::default() };
            self.prompt.describe.forget();
        }
        let written = |s: usize, e: usize| !pasted.iter().any(|p| p.start < e && s < p.end);
        let evidence: String = pasted.iter().filter_map(|r| text.get(r.clone())).collect::<Vec<_>>().join("\n");
        let x = resolve::extract(text);

        let mut out = Found::default();
        let mut cited: Vec<String> = Vec::new();
        let mut seen: Vec<&str> = Vec::new();
        let mut linked: HashMap<&str, FileLink> = HashMap::new();
        for m in x.mentions.iter().filter(|m| written(m.start, m.end)) {
            if seen.contains(&m.text.as_str()) {
                continue;
            }
            seen.push(&m.text);
            // Definizioni fra cui è stato preso il riferimento, per l'intervallo di righe.
            let mut defs: Vec<Candidate> = Vec::new();
            // La scelta fatta in «Scegli» vale per la sessione di destinazione (#171).
            let chosen = self.prompt_terms_choice(&root, m, &mut out);
            let r = if let Some(c) = &chosen {
                defs.push(c.clone());
                Resolution { references: vec![c.reference()], notes: Vec::new() }
            } else {
                match m.kind {
                    MentionKind::Path => {
                        let r = resolve::resolve_file(m, files, &evidence);
                        if !may_be_gone(Path::new(&root), &m.text, files, &r) {
                            r
                        } else {
                            // Finché git non ha risposto non si propone niente.
                            let Some(history) = self.prompt_history(&root) else { continue };
                            let range = m.start..m.end;
                            if let Some(n) = gone_note(&history, Path::new(&root), &m.text, range.clone(), files) {
                                out.notes.push(n);
                                continue;
                            }
                            if r.notes.is_empty() && reportable(&m.text) {
                                out.notes.push(not_found_note(&m.text, range));
                            }
                            r
                        }
                    }
                    MentionKind::Symbol => match self.prompt_symbol(&root, &m.text) {
                        Some((exact, near)) => {
                            let r = resolve::resolve_candidates(m, &exact, &near, &evidence);
                            defs = exact;
                            r
                        }
                        None => continue,
                    },
                    MentionKind::Table => self
                        .config
                        .sql
                        .connections
                        .iter()
                        .filter_map(|c| sql_catalog::ready(&c.name))
                        .map(|cat| resolve::resolve_table(m, &cat, &evidence))
                        .find(|r| !r.references.is_empty() || !r.notes.is_empty())
                        .unwrap_or_default(),
                    MentionKind::Quoted => continue,
                }
            };
            for r in &r.references {
                if let Reference::File { path, .. } = r {
                    cited.push(path.clone());
                    out.files.push(path.clone());
                }
            }
            for n in &r.notes {
                if let Note::Choose { candidates, .. } = n {
                    out.files.extend(candidates.iter().filter_map(|c| c.file.clone()));
                }
            }
            if !r.references.is_empty() {
                out.resolved.push(m.start..m.end);
            }
            let ranges: Vec<Option<LineRange>> =
                r.references.iter().map(|x| self.prompt_line_range(&root, text, m, x, &defs)).collect();
            self.prompt_terms_resolved(m, &r.references, &mut out);
            if let Some(mut l) = chosen.as_ref().and_then(link).or_else(|| r.references.iter().find_map(|r| reference_link(r, leaf(m.kind, &m.text)))) {
                if let Some(Some(range)) = ranges.first() {
                    ranged_link(&mut l, m.kind, *range);
                }
                linked.insert(m.text.as_str(), l);
            }
            // Un percorso già scritto per intero non ha niente da aggiungere.
            let target = ranged_labels(&r.references, &ranges);
            if !target.is_empty() && target != m.text {
                out.references.push(emit::Reference::code(&m.text, target));
            }
            out.notes.extend(r.notes.into_iter().map(|n| note(n, m.start..m.end)));
        }

        // Ogni occorrenza scritta a mano di una menzione risolta ha il suo collegamento.
        for m in x.mentions.iter().filter(|m| written(m.start, m.end)) {
            if let Some(l) = linked.get(m.text.as_str()) {
                out.mentions.push(mention_note(m.start..m.end, at_cited_line(l, text, m.start, m.end)));
            }
        }

        self.prompt_terms_apply(&root, text, pasted, &mut out);
        self.prompt_describe_apply(&root, text, pasted, files, &mut cited, &mut out);

        let deictics: Vec<_> = x.deictics.iter().filter(|d| written(d.start, d.end)).collect();
        if deictics.is_empty() {
            return out;
        }
        let has = |k| deictics.iter().any(|d| d.kind == k);
        let active = self.prompt.refs.last_file.as_deref().and_then(|p| relative(Path::new(&root), p));
        let (target_error, folder_errors) =
            if has(DeicticKind::TheError) { self.prompt_errors() } else { Default::default() };
        let commits = if has(DeicticKind::Yesterday) { self.prompt_yesterday(&root) } else { Vec::new() };
        let ctx = DeicticContext {
            active_file: active.as_deref(),
            target_error: target_error.as_ref(),
            folder_errors: &folder_errors,
            yesterday_commits: &commits,
        };
        let mut done: Vec<DeicticKind> = Vec::new();
        for d in deictics {
            let r = resolve::resolve_deictic(d.kind, &ctx, &cited);
            if r.references.is_empty() {
                continue;
            }
            out.resolved.push(d.start..d.end);
            if let Some(l) = r.references.iter().find_map(|r| reference_link(r, "")) {
                out.mentions.push(mention_note(d.start..d.end, l));
            }
            out.files.extend(r.references.iter().filter_map(|r| match r {
                Reference::File { path, .. } => Some(path.clone()),
                _ => None,
            }));
            if !done.contains(&d.kind) {
                done.push(d.kind);
                out.references.push(emit::Reference::quote(&text[d.start..d.end], labels(&r.references)));
            }
        }
        out
    }

    /// Intervallo di righe del riferimento `r` della menzione `m`; `None` se non ne ha, se il file
    /// non è ancora letto (la lettura parte qui) o se è cambiato rispetto all'indice.
    fn prompt_line_range(
        &mut self,
        root: &str,
        text: &str,
        m: &Mention,
        r: &Reference,
        defs: &[Candidate],
    ) -> Option<LineRange> {
        let Reference::File { path, line, .. } = r else { return None };
        match m.kind {
            MentionKind::Symbol => {
                let line = (*line)? as usize;
                let (col, name, kind) = defs.iter().find_map(|c| match c.kind {
                    CandidateKind::Symbol(kind) if c.reference() == *r => Some((c.col as usize, c.name.as_str(), kind)),
                    _ => None,
                })?;
                let file = self.prompt_file_text(root, path)?;
                line_range::definition_range(path, file.text.as_deref()?, line, col, name, kind)
            }
            MentionKind::Path if line.is_none() && is_markdown(path) && may_cite_section(text, m) => {
                let file = self.prompt_file_text(root, path)?;
                line_range::cited_section(text, m.start, m.end, &file.sections).map(|s| s.range)
            }
            _ => None,
        }
    }

    /// Testo di un file citato; `None` finché il thread che lo legge non ha finito.
    fn prompt_file_text(&mut self, root: &str, path: &str) -> Option<Arc<FileText>> {
        let full = Path::new(root).join(path);
        // Solo i metadati sul thread UI: il contenuto si legge a parte.
        let meta = std::fs::metadata(&full).ok().filter(|m| m.is_file())?;
        let stamp = (meta.modified().ok(), meta.len());
        if let Some(slot) = self.prompt.refs.texts.get(path)
            && slot.stamp == stamp
        {
            return slot.data.lock().unwrap_or_else(|e| e.into_inner()).clone();
        }
        if self.prompt.refs.texts.len() >= MAX_TEXTS && !self.prompt.refs.texts.contains_key(path) {
            return None;
        }
        let data: Arc<Mutex<Option<Arc<FileText>>>> = Arc::default();
        self.prompt.refs.texts.insert(path.to_string(), TextSlot { stamp, data: data.clone(), shown: false });
        let (waker, markdown) = (self.win.waker(), is_markdown(path));
        let _ = std::thread::Builder::new().name("prompt-righe".into()).spawn(move || {
            let found = read_file_text(&full, markdown);
            *data.lock().unwrap_or_else(|e| e.into_inner()) = Some(Arc::new(found));
            waker.wake(Wake::Usage);
        });
        None
    }

    /// Definizioni di `name` e del nome più vicino; `None` finché la ricerca (avviata qui) non è finita.
    pub(super) fn prompt_symbol(&mut self, root: &str, name: &str) -> Option<(Vec<Candidate>, Vec<Candidate>)> {
        if let Some(s) = self.prompt.refs.symbols.get(name) {
            return match s {
                Symbol::Done { exact, near } => Some((exact.clone(), near.clone())),
                Symbol::Searching(..) => None,
            };
        }
        if self.prompt.refs.symbols.len() < MAX_SYMBOLS {
            self.prompt_search_symbol(root, name, SymbolQuery::Definitions);
        }
        None
    }

    fn prompt_search_symbol(&mut self, root: &str, name: &str, what: SymbolQuery) {
        let handle = self.idx.registry.symbols(SymbolRequest {
            root: PathBuf::from(root),
            name: name.to_string(),
            what,
            unsaved: Vec::new(),
            max_hits: MAX_CANDIDATES,
        });
        self.prompt.refs.symbols.insert(name.to_string(), Symbol::Searching(what, handle, Vec::new()));
    }

    /// Commit di ieri; vuoti finché git non ha risposto (la lettura parte qui).
    fn prompt_yesterday(&mut self, root: &str) -> Vec<Commit> {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64);
        let date = resolve::yesterday_date(now, os::local_offset());
        if let Some((d, commits)) = &self.prompt.refs.yesterday
            && *d == date
        {
            return commits.lock().unwrap_or_else(|e| e.into_inner()).clone().unwrap_or_default();
        }
        let commits = Commits::default();
        self.prompt.refs.yesterday = Some((date.clone(), commits.clone()));
        self.prompt.refs.yesterday_shown = false;
        let (dir, waker) = (PathBuf::from(root), self.win.waker());
        // Fuori da un repository git non c'è niente da dire: resta l'elenco vuoto.
        let _ = std::thread::Builder::new().name("prompt-ieri".into()).spawn(move || {
            let found = git::commits_on_day(&dir, &date).unwrap_or_default();
            if !found.is_empty() {
                *commits.lock().unwrap_or_else(|e| e.into_inner()) = Some(found);
                waker.wake(Wake::Usage);
            }
        });
        Vec::new()
    }

    /// Cronologia delle rinomine; `None` finché git non ha risposto (la lettura parte qui).
    fn prompt_history(&mut self, root: &str) -> Option<Arc<History>> {
        if let Some(slot) = &self.prompt.refs.history {
            return slot.lock().unwrap_or_else(|e| e.into_inner()).clone();
        }
        let slot = SharedHistory::default();
        self.prompt.refs.history = Some(slot.clone());
        self.prompt.refs.history_shown = false;
        let (dir, waker) = (PathBuf::from(root), self.win.waker());
        let _ = std::thread::Builder::new().name("prompt-rinomine".into()).spawn(move || {
            let found = read_history(&dir);
            *slot.lock().unwrap_or_else(|e| e.into_inner()) = Some(Arc::new(found));
            waker.wake(Wake::Usage);
        });
        None
    }

    /// Ultimo comando fallito nel pane di destinazione e negli altri pane della stessa cartella.
    fn prompt_errors(&self) -> (Option<PaneError>, Vec<PaneError>) {
        let Some(dest) = self.prompt.destination else { return Default::default() };
        let Some(cwd) = self.panes.get(&dest).map(|p| p.cwd.clone()) else { return Default::default() };
        let error = |id: &crate::entity::layout::PaneId| {
            let c = self.panes.get(id)?.vt.commands().pop()?;
            let code = c.exit_code.filter(|c| *c != 0)?;
            let line = error_line(&c.output).unwrap_or_default();
            let command = c.command.lines().next().unwrap_or_default().trim().to_string();
            Some(PaneError { pane: id.0, line: None, text: fill("`{}` uscito con {}: {}", &[&command, &code.to_string(), line]) })
        };
        let mut others: Vec<_> = self.panes.iter().filter(|(id, p)| **id != dest && p.cwd == cwd).map(|(id, _)| *id).collect();
        others.sort_by_key(|id| id.0);
        (error(&dest), others.iter().filter_map(error).collect())
    }

    /// Risultati arrivati dai thread; `true` se qualche ricerca è finita e il «Dopo» va rifatto.
    pub(super) fn prompt_refs_arrived(&mut self) -> bool {
        let mut any = false;
        let mut missing = Vec::new();
        for (name, s) in &mut self.prompt.refs.symbols {
            if let Symbol::Searching(what, handle, found) = s {
                let batch = handle.take();
                found.extend(batch.candidates());
                if !batch.done {
                    continue;
                }
                let found = std::mem::take(found);
                if *what == SymbolQuery::Nearest {
                    *s = Symbol::Done { exact: Vec::new(), near: found };
                } else if found.is_empty() {
                    missing.push(name.clone());
                    continue;
                } else {
                    *s = Symbol::Done { exact: found, near: Vec::new() };
                }
                any = true;
            }
        }
        // Nome inesistente: forse un refuso.
        let root = self.prompt.refs.root.clone();
        for name in missing {
            self.prompt_search_symbol(&root, &name, SymbolQuery::Nearest);
        }
        any | self.prompt_describe_arrived()
    }

    /// Pulsante di una nota sui riferimenti: applica il nome proposto o apre il menu dei candidati.
    /// `note` è l'indice della nota nella vista, per aprire la successiva dopo la scelta.
    pub(super) fn prompt_ref_action(&mut self, action: RefAction, x: f32, y: f32, note: Option<usize>) {
        match action {
            RefAction::Use(mention, c) => self.prompt_choose_reference(mention, c),
            RefAction::Nothing => {}
            RefAction::Choose(mention, candidates) => {
                let items = candidates.iter().enumerate().map(|(i, c)| MenuItem::new(i as u32 + 1, &c.label())).collect();
                self.open_prompt_menu(Menu { items }, MenuCtx::PromptRef(mention, candidates, note), x, y);
            }
        }
    }

    pub(super) fn prompt_choose_reference(&mut self, mention: String, c: Candidate) {
        self.prompt_terms_choose(&mention, c);
        self.prompt_analyze_now();
    }

    /// Dimentica la scelta fra candidati per `mention` (per «Ripristina»): la nota «Quale file
    /// intendi?» torna a comparire e la scelta si riapre.
    pub(super) fn prompt_ref_forget_choice(&mut self, mention: &str) {
        self.prompt_terms_forget_choice(mention);
    }
}

fn labels(refs: &[Reference]) -> String {
    refs.iter().map(Reference::label).collect::<Vec<_>>().join(", ")
}

fn read_file_text(path: &Path, markdown: bool) -> FileText {
    let text = read_text(path);
    let sections = text.as_deref().filter(|_| markdown).map(line_range::markdown_sections).unwrap_or_default();
    FileText { text, sections }
}

fn is_markdown(path: &str) -> bool {
    Path::new(path).extension().is_some_and(|e| e.eq_ignore_ascii_case("md") || e.eq_ignore_ascii_case("markdown"))
}

/// La menzione può citare una sezione: c'è `#` subito dopo o la riga nomina una sezione. Evita di
/// leggere i file citati per intero.
fn may_cite_section(text: &str, m: &Mention) -> bool {
    let line = text[..m.start].rsplit('\n').next().unwrap_or_default().to_lowercase()
        + &text[m.start..].split('\n').next().unwrap_or_default().to_lowercase();
    text[m.end..].starts_with('#') || ["sezione", "section", "paragrafo", "capitolo"].iter().any(|w| line.contains(w))
}

/// Testo per il «Dopo»: con un intervallo `file:inizio-fine`, altrimenti l'etichetta solita.
fn ranged_labels(refs: &[Reference], ranges: &[Option<LineRange>]) -> String {
    let label = |(r, range): (&Reference, &Option<LineRange>)| match (r, range) {
        (Reference::File { path, .. }, Some(range)) => line_range::pointer(path, *range),
        _ => r.label(),
    };
    refs.iter().zip(ranges).map(label).collect::<Vec<_>>().join(", ")
}

/// Il collegamento mostra l'intervallo; una sezione porta anche al suo titolo (un simbolo resta
/// sulla riga della definizione, con il nome da selezionare).
fn ranged_link(link: &mut FileLink, kind: MentionKind, range: LineRange) {
    link.label = line_range::pointer(&link.spot.path, range);
    if kind == MentionKind::Path {
        link.spot.line = Some(range.start - 1);
        link.spot.name = String::new();
    }
}

fn file_link(path: &str, line: Option<u32>, col: u32, name: &str) -> FileLink {
    let spot = CodeSpot { path: path.to_string(), line, col, name: name.to_string() };
    let label = match line {
        Some(l) => format!("{path}:{}", l.saturating_add(1)),
        None => path.to_string(),
    };
    FileLink { label, spot }
}

/// Collegamento di un candidato; le tabelle non hanno file.
pub(super) fn link(c: &Candidate) -> Option<FileLink> {
    Some(file_link(c.file.as_deref()?, c.line, c.col, &c.name))
}

fn reference_link(r: &Reference, name: &str) -> Option<FileLink> {
    match r {
        Reference::File { path, line, col } => Some(file_link(path, *line, col.unwrap_or(0), name)),
        _ => None,
    }
}

/// Il nome da selezionare per una menzione: l'ultima parte di un simbolo; un percorso non ne ha.
fn leaf(kind: MentionKind, text: &str) -> &str {
    match kind {
        MentionKind::Symbol => text.rsplit(['.', ':']).next().unwrap_or(text),
        _ => "",
    }
}

/// Un percorso scritto con `:riga` porta a quella riga (la risoluzione la toglie).
fn at_cited_line(link: &FileLink, text: &str, start: usize, end: usize) -> FileLink {
    if link.spot.line.is_some() {
        return link.clone();
    }
    let digits = |s: &str| s.chars().take_while(char::is_ascii_digit).collect::<String>().parse::<u32>().ok();
    let inside = text.get(start..end).and_then(|s| s.rsplit_once(':')).and_then(|(_, n)| digits(n));
    let after = text.get(end..).and_then(|s| s.strip_prefix(':')).and_then(digits);
    match inside.or(after) {
        Some(n) if n > 0 => file_link(&link.spot.path, Some(n - 1), 0, ""),
        _ => link.clone(),
    }
}

pub(super) fn mention_note(range: Range<usize>, link: FileLink) -> PromptNote {
    PromptNote {
        range,
        title: String::new(),
        message: String::new(),
        severity: NoteSeverity::Info,
        family: Family::Menzione,
        action: None,
        secondary_action: None,
        choices: Vec::new(),
        files: vec![Some(link)],
    }
}

pub(super) fn note(n: Note, range: Range<usize>) -> (PromptNote, RefAction) {
    match n {
        Note::Choose { mention, candidates } => (
            PromptNote {
                range,
                title: tr("Quale file intendi?").to_string(),
                message: fill("«{}» si trova in {} punti", &[&mention, &candidates.len().to_string()]),
                severity: NoteSeverity::Suggestion,
                family: Family::FileRiferimento,
                action: Some(tr("Scegli").to_string()),
                secondary_action: None,
                choices: candidates.iter().map(Candidate::label).collect(),
                files: candidates.iter().map(link).collect(),
            },
            RefAction::Choose(mention, candidates),
        ),
        Note::Forse { mention, suggestion } => (
            PromptNote {
                range,
                title: tr("Nome non trovato").to_string(),
                message: fill("«{}» non esiste nel workspace", &[&mention]),
                severity: NoteSeverity::Suggestion,
                family: Family::FileRiferimento,
                action: Some(tr("Usa").to_string()),
                secondary_action: None,
                choices: Vec::new(),
                files: vec![link(&suggestion)],
            },
            RefAction::Use(mention, suggestion),
        ),
    }
}

/// Legge la cronologia (nel thread di git). Senza git o fuori da un repository è vuota.
fn read_history(dir: &Path) -> History {
    History {
        entries: git::renames(dir, HISTORY_COMMITS).unwrap_or_default(),
        prefix: git::prefix(dir).unwrap_or_default(),
    }
}

/// Percorso relativo citato che non è né nell'indice né su disco. Con l'indice non ancora pronto
/// (elenco vuoto) non si può dire.
fn may_be_gone(root: &Path, path: &str, files: &[String], found: &Resolution) -> bool {
    !files.is_empty()
        && found.references.is_empty()
        && !matches!(found.notes.first(), Some(Note::Choose { .. }))
        && !path.starts_with('/')
        && !path.starts_with("..")
        && !path.contains(':')
        && !root.join(path).exists()
}

/// La nota «File non trovato» vale per un percorso con cartella ed estensione: un nome solo
/// (`Node.js`) o una rotta (`api/utenti`) spesso non sono file.
fn reportable(path: &str) -> bool {
    path.contains('/') && Path::new(path).extension().is_some()
}

/// Nota con il nome nuovo e il commit, o con il commit che ha cancellato il file; `None` se la
/// cronologia non conosce il percorso. «Usa» c'è solo se il nome nuovo esiste.
fn gone_note(
    history: &History,
    root: &Path,
    path: &str,
    range: Range<usize>,
    files: &[String],
) -> Option<(PromptNote, RefAction)> {
    let relative_to_workspace = |p: &str| p.strip_prefix(history.prefix.as_str()).map(str::to_string);
    let exists = |p: &str| files.iter().any(|f| f == p) || root.join(p).exists();
    let entries = &history.entries;
    // Si cita rispetto al workspace, o dalla radice del repository.
    let (mut at, mut fate) = [format!("{}{path}", history.prefix), path.to_string()].iter().find_map(|want| {
        entries.iter().enumerate().find_map(|(i, e)| fate_of(want, std::slice::from_ref(e)).map(|f| (i, f)))
    })?;
    // Il nome nuovo può essere stato rinominato o cancellato dopo: solo voci più recenti.
    for _ in 0..MAX_RENAME_STEPS {
        let Fate::Renamed { to, .. } = &fate else { break };
        if relative_to_workspace(to).is_some_and(|p| exists(&p)) {
            break;
        }
        let next = entries[..at]
            .iter()
            .enumerate()
            .find_map(|(i, e)| fate_of(to, std::slice::from_ref(e)).map(|f| (i, f)));
        let Some(next) = next else { break };
        (at, fate) = next;
    }
    let (title, target) = match &mut fate {
        Fate::Renamed { to, .. } => {
            let target = relative_to_workspace(to);
            if let Some(t) = &target {
                *to = t.clone();
            }
            (tr("File rinominato"), target.filter(|p| exists(p)))
        }
        Fate::Deleted { .. } => (tr("File cancellato"), None),
    };
    let action = target.is_some().then(|| tr("Usa").to_string());
    let files = target.iter().map(|p| link(&Candidate::file(p.clone()))).collect();
    let note = PromptNote {
        range,
        files,
        title: title.to_string(),
        message: fate.note(path),
        severity: NoteSeverity::Suggestion,
        family: Family::FileRiferimento,
        action,
        secondary_action: None,
        choices: Vec::new(),
    };
    let action = target.map_or(RefAction::Nothing, |p| RefAction::Use(path.to_string(), Candidate::file(p)));
    Some((note, action))
}

fn not_found_note(path: &str, range: Range<usize>) -> (PromptNote, RefAction) {
    let note = PromptNote {
        range,
        files: Vec::new(),
        title: tr("File non trovato").to_string(),
        message: fill("«{}» non esiste nel workspace", &[path]),
        severity: NoteSeverity::Suggestion,
        family: Family::FileRiferimento,
        action: None,
        secondary_action: None,
        choices: Vec::new(),
    };
    (note, RefAction::Nothing)
}

/// La nota dice solo che il file manca, senza un nome da proporre né un commit.
pub(super) fn says_only_missing(note: &PromptNote) -> bool {
    note.family == Family::FileRiferimento && note.title == tr("File non trovato")
}

/// Percorso relativo alla radice con `/`; `None` se il file è fuori dal workspace.
pub(super) fn relative(root: &Path, file: &Path) -> Option<String> {
    let norm = |p: &Path| p.to_string_lossy().replace('\\', "/");
    let (root, file) = (norm(root), norm(file));
    let root = root.trim_end_matches('/');
    let head = file.get(..root.len())?;
    let rest = file[root.len()..].strip_prefix('/')?;
    (head.eq_ignore_ascii_case(root) && !rest.is_empty()).then(|| rest.to_string())
}

/// Riga dell'output che dice l'errore: la prima che lo nomina, altrimenti l'ultima non vuota.
fn error_line(output: &[String]) -> Option<&str> {
    let lines = || output.iter().map(|l| l.trim()).filter(|l| !l.is_empty());
    let is_error = |l: &&str| {
        let l = l.to_lowercase();
        ["error", "errore", "panicked", "exception", "traceback"].iter().any(|w| l.contains(w))
    };
    lines().find(is_error).or_else(|| lines().last())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_range_reaches_the_target_and_the_link() {
        let symbol = Candidate::symbol("split", "src/a.rs", 4, 7, crate::entity::index::SymbolKind::Fn).reference();
        let file = Candidate::file("docs/x.md").reference();
        let range = LineRange { start: 3, end: 12 };
        let refs = [symbol.clone(), file.clone()];
        assert_eq!(ranged_labels(&refs, &[Some(range), None]), "src/a.rs:3-12, docs/x.md");
        assert_eq!(ranged_labels(&[symbol.clone()], &[None]), "src/a.rs:5");

        let mut link = reference_link(&symbol, "split").unwrap();
        ranged_link(&mut link, MentionKind::Symbol, range);
        assert_eq!((link.label.as_str(), link.spot.path.as_str(), link.spot.line), ("src/a.rs:3-12", "src/a.rs", Some(4)));
        let mut link = reference_link(&file, "").unwrap();
        ranged_link(&mut link, MentionKind::Path, range);
        assert_eq!((link.label.as_str(), link.spot.line), ("docs/x.md:3-12", Some(2)));
    }

    #[test]
    fn only_a_line_naming_a_section_reads_the_document() {
        let cites = |text: &str| may_cite_section(text, &resolve::extract(text).mentions[0]);
        assert!(cites("la sezione Misure di x.md"));
        assert!(cites("x.md#misure"));
        assert!(!cites("sistema x.md\nnella sezione giusta"));
        assert!(is_markdown("docs/a.MD") && !is_markdown("a.rs"));
    }

    #[test]
    fn file_text_brings_the_sections_of_markdown_only() {
        let path = std::env::temp_dir().join(format!("spritzer-prompt-righe-{}.md", std::process::id()));
        std::fs::write(&path, "# A\n\n## B\n").unwrap();
        assert_eq!(read_file_text(&path, true).sections.len(), 2);
        assert!(read_file_text(&path, false).sections.is_empty());
        let _ = std::fs::remove_file(&path);
        assert!(read_file_text(&path, true).text.is_none());
    }

    #[test]
    fn choose_note_lists_its_candidates_in_order() {
        let file = |f: &str| Candidate::symbol("draw", f, 4, 0, crate::entity::index::SymbolKind::Fn);
        let candidates = vec![file("b.rs"), file("a.rs")];
        let (n, action) = note(Note::Choose { mention: "draw".into(), candidates: candidates.clone() }, 0..4);
        assert_eq!(n.choices, ["b.rs:5", "a.rs:5"]);
        assert!(matches!(action.choice(1), Some(RefAction::Use(_, c)) if c == candidates[1]));
        let (n, action) = note(Note::Forse { mention: "drw".into(), suggestion: file("a.rs") }, 0..3);
        assert!(n.choices.is_empty() && action.choice(0).is_none());
    }

    #[test]
    fn notes_carry_the_position_of_each_candidate() {
        let c = Candidate::symbol("draw", "b.rs", 4, 7, crate::entity::index::SymbolKind::Fn);
        let table = Candidate::table(None, "ordini", crate::entity::sql_catalog::ObjKind::Table);
        let (n, _) = note(Note::Choose { mention: "draw".into(), candidates: vec![c.clone(), table.clone()] }, 0..4);
        let first = n.files[0].as_ref().unwrap();
        assert_eq!((first.label.as_str(), first.spot.line, first.spot.col, first.spot.name.as_str()), ("b.rs:5", Some(4), 7, "draw"));
        assert!(n.files[1].is_none());
        let (n, _) = note(Note::Forse { mention: "ordni".into(), suggestion: table }, 0..5);
        assert_eq!(n.files, [None]);
    }

    #[test]
    fn a_cited_line_moves_the_link_there() {
        let l = link(&Candidate::file("src/a.rs")).unwrap();
        let line = |text: &str, end: usize| at_cited_line(&l, text, 0, end).spot.line;
        assert_eq!(line("a.rs:12 rotto", 4), Some(11));
        assert_eq!(line("a.rs:12", 7), Some(11));
        assert_eq!(line("a.rs: rotto", 4), None);
        assert_eq!(line("a.rs:0", 4), None);
        assert_eq!(leaf(MentionKind::Symbol, "sql::parse_status"), "parse_status");
        assert_eq!(leaf(MentionKind::Path, "a.rs"), "");
    }

    #[test]
    fn relative_ignores_separators_and_case() {
        let root = Path::new(r"C:\Dev\Proj");
        assert_eq!(relative(root, Path::new("c:/dev/proj/src/a.rs")).as_deref(), Some("src/a.rs"));
        assert_eq!(relative(root, Path::new(r"C:\Dev\Project2\a.rs")), None);
        assert_eq!(relative(root, Path::new("C:")), None);
    }

    fn entry(from: &str, to: Option<&str>, commit: &str) -> HistoryEntry {
        HistoryEntry { from: from.into(), to: to.map(str::to_string), commit: commit.into() }
    }

    fn noted(history: &History, path: &str, files: &[&str]) -> Option<(PromptNote, RefAction)> {
        let files: Vec<String> = files.iter().map(|f| f.to_string()).collect();
        gone_note(history, Path::new("cartella-che-non-esiste"), path, 0..path.len(), &files)
    }

    #[test]
    fn renamed_path_offers_the_new_name() {
        let history = History { prefix: String::new(), entries: vec![entry("src/vecchio.rs", Some("src/nuovo.rs"), "abc1234")] };
        let (note, action) = noted(&history, "src/vecchio.rs", &["src/nuovo.rs"]).unwrap();
        assert!(note.message.contains("src/nuovo.rs") && note.message.contains("abc1234"), "{}", note.message);
        assert!(note.action.is_some());
        assert!(matches!(action, RefAction::Use(m, c) if m == "src/vecchio.rs" && c.label().contains("src/nuovo.rs")));
        assert!(noted(&history, "src/mai.rs", &["src/nuovo.rs"]).is_none());
    }

    #[test]
    fn deleted_path_names_the_commit_without_button() {
        let history = History { prefix: String::new(), entries: vec![entry("src/tolto.rs", None, "def5678")] };
        let (note, action) = noted(&history, "src/tolto.rs", &["a.rs"]).unwrap();
        assert!(note.message.contains("def5678"), "{}", note.message);
        assert!(note.action.is_none() && matches!(action, RefAction::Nothing));
    }

    #[test]
    fn later_renames_and_workspace_subfolder_are_followed() {
        // Dalla più recente: b -> c viene dopo a -> b.
        let history = History {
            prefix: "app/".into(),
            entries: vec![
                entry("app/b.rs", Some("app/c.rs"), "2222222"),
                entry("app/a.rs", Some("app/b.rs"), "1111111"),
                entry("app/fuori.rs", Some("lib/fuori.rs"), "3333333"),
            ],
        };
        let (note, action) = noted(&history, "a.rs", &["c.rs"]).unwrap();
        assert!(note.message.contains("«c.rs»") || note.message.contains("“c.rs”"), "{}", note.message);
        assert!(note.message.contains("2222222"), "{}", note.message);
        assert!(matches!(action, RefAction::Use(..)));
        // Spostato fuori dalla cartella del workspace: la nota c'è, il pulsante no.
        let (note, action) = noted(&history, "fuori.rs", &["c.rs"]).unwrap();
        assert!(note.message.contains("lib/fuori.rs"), "{}", note.message);
        assert!(note.action.is_none() && matches!(action, RefAction::Nothing));
    }

    #[test]
    fn only_missing_relative_paths_are_searched() {
        let root = Path::new("cartella-che-non-esiste");
        let files = vec!["a.rs".to_string()];
        let none = Resolution::default();
        assert!(may_be_gone(root, "src/vecchio.rs", &files, &none));
        assert!(!may_be_gone(root, "src/vecchio.rs", &[], &none));
        for path in ["/api/users.json", "../x.rs", "C:/x.rs", "https://a.it/x.js"] {
            assert!(!may_be_gone(root, path, &files, &none), "{path}");
        }
        let found = Resolution { references: vec![Candidate::file("a.rs").reference()], notes: Vec::new() };
        assert!(!may_be_gone(root, "a.rs", &files, &found));
        assert!(reportable("src/vecchio.rs"));
        assert!(!reportable("Node.js") && !reportable("api/utenti"));
        assert!(matches!(not_found_note("src/x.rs", 0..8).1, RefAction::Nothing));
    }

    #[test]
    fn history_of_a_real_repository_reaches_the_note() {
        let base = std::env::temp_dir().join(format!("spritzer-prompt-rinomine-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(base.join("src")).unwrap();
        let run = |args: &[&str]| {
            std::process::Command::new("git")
                .args(["-c", "user.email=test@example.invalid", "-c", "user.name=test", "-c", "commit.gpgsign=false"])
                .args(args)
                .current_dir(&base)
                .output()
                .is_ok_and(|o| o.status.success())
        };
        if !run(&["init", "-q"]) {
            eprintln!("git non disponibile: test saltato");
            return;
        }
        std::fs::write(base.join("src/vecchio.rs"), "contenuto di prova\n".repeat(20)).unwrap();
        assert!(run(&["add", "."]) && run(&["commit", "-q", "-m", "primo"]));
        assert!(run(&["mv", "src/vecchio.rs", "src/nuovo.rs"]) && run(&["commit", "-q", "-m", "rinomina"]));
        // Workspace aperto nella sottocartella `src`.
        let history = read_history(&base.join("src"));
        assert_eq!(history.prefix, "src/");
        let files = vec!["nuovo.rs".to_string()];
        let (note, action) = gone_note(&history, &base.join("src"), "vecchio.rs", 0..10, &files).unwrap();
        assert!(note.message.contains("nuovo.rs"), "{}", note.message);
        assert!(matches!(action, RefAction::Use(..)));
        // Fuori da un repository la cronologia è vuota.
        let plain = std::env::temp_dir().join(format!("spritzer-prompt-senza-git-{}", std::process::id()));
        std::fs::create_dir_all(&plain).unwrap();
        if git::repo(&plain).is_none() {
            assert!(read_history(&plain).entries.is_empty());
        }
        let _ = std::fs::remove_dir_all(&base);
        let _ = std::fs::remove_dir_all(&plain);
    }

    #[test]
    fn error_line_prefers_the_line_naming_the_error() {
        let out: Vec<String> = ["running 1 test", "thread 'x' panicked at src/a.rs:3", "fine", ""].map(String::from).into();
        assert_eq!(error_line(&out), Some("thread 'x' panicked at src/a.rs:3"));
        assert_eq!(error_line(&["uno".to_string(), " due ".to_string(), String::new()]), Some("due"));
        assert_eq!(error_line(&[]), None);
    }
}
