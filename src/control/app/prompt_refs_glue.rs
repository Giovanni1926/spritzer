//! Finestra del prompt: riferimenti risolti (#146). Le menzioni scritte a mano (percorsi, simboli,
//! tabelle) e i deittici («questo file», «l'errore», «ieri») diventano riferimenti in coda al
//! «Dopo»; con più candidati nasce la nota «Scegli», con un refuso «Forse …».
//!
//! I file si cercano nell'elenco dell'indice; le definizioni e i commit di ieri arrivano da
//! thread e svegliano con `Wake::Search`: finché non ci sono, il «Dopo» esce senza.

use super::{App, MenuCtx};
use crate::boundary::platform::os;
use crate::boundary::system::index::{SearchHandle, SymbolQuery, SymbolRequest};
use crate::boundary::system::git;
use crate::boundary::system::sql::catalog as sql_catalog;
use crate::boundary::ui::explorer::{NoteSeverity, PromptNote};
use crate::boundary::ui::menu::{Menu, MenuItem};
use crate::control::input::Wake;
use crate::entity::i18n::{fill, tr};
use crate::entity::prompt::emit;
use crate::entity::prompt::resolve::{
    self, Candidate, Commit, DeicticContext, DeicticKind, MentionKind, Note, PaneError, Reference, Resolution,
};
use std::collections::HashMap;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// Simboli cercati al massimo per un prompt: oltre, il testo è materiale e non una richiesta.
const MAX_SYMBOLS: usize = 20;
/// Definizioni lette per simbolo: con di più la scelta non sarebbe leggibile.
const MAX_CANDIDATES: usize = 20;

enum Symbol {
    Searching(SymbolQuery, SearchHandle, Vec<Candidate>),
    /// Definizioni con quel nome e, se non ce ne sono, quelle del nome più vicino.
    Done { exact: Vec<Candidate>, near: Vec<Candidate> },
}

type Commits = Arc<Mutex<Option<Vec<Commit>>>>;

/// Ricerche e scelte della finestra per il workspace `root`.
#[derive(Default)]
pub(super) struct RefsState {
    root: String,
    /// Ultimo file mostrato nell'editor: «questo file» (la finestra stessa prende il suo posto).
    last_file: Option<PathBuf>,
    symbols: HashMap<String, Symbol>,
    /// Commit di ieri, con la data per cui sono stati letti.
    yesterday: Option<(String, Commits)>,
    /// I commit di ieri letti dal thread sono già nel «Dopo».
    yesterday_shown: bool,
    /// Bersaglio scelto dall'utente per una menzione.
    chosen: HashMap<String, Candidate>,
}

impl RefsState {
    /// Dimentica i risultati (le righe cambiano mentre l'agente lavora), non le scelte.
    pub(super) fn forget_results(&mut self) {
        self.symbols.clear();
        self.yesterday = None;
        self.yesterday_shown = false;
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
}

impl RefAction {
    /// Azione di «Usa» sul candidato `k` di una scelta.
    pub(super) fn choice(&self, k: usize) -> Option<RefAction> {
        match self {
            RefAction::Choose(mention, candidates) => Some(RefAction::Use(mention.clone(), candidates.get(k)?.clone())),
            RefAction::Use(..) => None,
        }
    }
}

/// Riferimenti trovati in un testo.
#[derive(Default)]
pub(super) struct Found {
    pub references: Vec<emit::Reference>,
    pub notes: Vec<(PromptNote, RefAction)>,
    /// Tratti del testo già risolti: lì la nota «riferimenti non risolti» non serve.
    pub resolved: Vec<Range<usize>>,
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
        }
        let written = |s: usize, e: usize| !pasted.iter().any(|p| p.start < e && s < p.end);
        let evidence: String = pasted.iter().filter_map(|r| text.get(r.clone())).collect::<Vec<_>>().join("\n");
        let x = resolve::extract(text);

        let mut out = Found::default();
        let mut cited: Vec<String> = Vec::new();
        let mut seen: Vec<&str> = Vec::new();
        for m in x.mentions.iter().filter(|m| written(m.start, m.end)) {
            if seen.contains(&m.text.as_str()) {
                continue;
            }
            seen.push(&m.text);
            let r = if let Some(c) = self.prompt.refs.chosen.get(&m.text) {
                Resolution { references: vec![c.reference()], notes: Vec::new() }
            } else {
                match m.kind {
                    MentionKind::Path => resolve::resolve_file(m, files, &evidence),
                    MentionKind::Symbol => match self.prompt_symbol(&root, &m.text) {
                        Some((exact, near)) => resolve::resolve_candidates(m, &exact, &near, &evidence),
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
                }
            }
            if !r.references.is_empty() {
                out.resolved.push(m.start..m.end);
            }
            // Un percorso già scritto per intero non ha niente da aggiungere.
            let target = labels(&r.references);
            if !target.is_empty() && target != m.text {
                out.references.push(emit::Reference::code(&m.text, target));
            }
            out.notes.extend(r.notes.into_iter().map(|n| note(n, m.start..m.end)));
        }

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
            if !done.contains(&d.kind) {
                done.push(d.kind);
                out.references.push(emit::Reference::quote(&text[d.start..d.end], labels(&r.references)));
            }
        }
        out
    }

    /// Definizioni di `name` e del nome più vicino; `None` finché la ricerca (avviata qui) non è finita.
    fn prompt_symbol(&mut self, root: &str, name: &str) -> Option<(Vec<Candidate>, Vec<Candidate>)> {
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
        any
    }

    /// Pulsante di una nota sui riferimenti: applica il nome proposto o apre il menu dei candidati.
    pub(super) fn prompt_ref_action(&mut self, action: RefAction, x: f32, y: f32) {
        match action {
            RefAction::Use(mention, c) => self.prompt_choose_reference(mention, c),
            RefAction::Choose(mention, candidates) => {
                let items = candidates.iter().enumerate().map(|(i, c)| MenuItem::new(i as u32 + 1, &c.label())).collect();
                self.open_menu(Menu { items }, MenuCtx::PromptRef(mention, candidates), x, y);
            }
        }
    }

    pub(super) fn prompt_choose_reference(&mut self, mention: String, c: Candidate) {
        self.prompt.refs.chosen.insert(mention, c);
        self.prompt_analyze_now();
    }
}

fn labels(refs: &[Reference]) -> String {
    refs.iter().map(Reference::label).collect::<Vec<_>>().join(", ")
}

fn note(n: Note, range: Range<usize>) -> (PromptNote, RefAction) {
    match n {
        Note::Choose { mention, candidates } => (
            PromptNote {
                range,
                title: tr("Scegli").to_string(),
                message: fill("«{}» si trova in {} punti", &[&mention, &candidates.len().to_string()]),
                severity: NoteSeverity::Suggestion,
                action: Some(tr("Scegli").to_string()),
                choices: candidates.iter().map(Candidate::label).collect(),
            },
            RefAction::Choose(mention, candidates),
        ),
        Note::Forse { mention, suggestion } => (
            PromptNote {
                range,
                title: fill("Forse «{}»", &[&suggestion.label()]),
                message: fill("«{}» non esiste nel workspace", &[&mention]),
                severity: NoteSeverity::Suggestion,
                action: Some(tr("Usa").to_string()),
                choices: Vec::new(),
            },
            RefAction::Use(mention, suggestion),
        ),
    }
}

/// Percorso relativo alla radice con `/`; `None` se il file è fuori dal workspace.
fn relative(root: &Path, file: &Path) -> Option<String> {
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
    fn relative_ignores_separators_and_case() {
        let root = Path::new(r"C:\Dev\Proj");
        assert_eq!(relative(root, Path::new("c:/dev/proj/src/a.rs")).as_deref(), Some("src/a.rs"));
        assert_eq!(relative(root, Path::new(r"C:\Dev\Project2\a.rs")), None);
        assert_eq!(relative(root, Path::new("C:")), None);
    }

    #[test]
    fn error_line_prefers_the_line_naming_the_error() {
        let out: Vec<String> = ["running 1 test", "thread 'x' panicked at src/a.rs:3", "fine", ""].map(String::from).into();
        assert_eq!(error_line(&out), Some("thread 'x' panicked at src/a.rs:3"));
        assert_eq!(error_line(&["uno".to_string(), " due ".to_string(), String::new()]), Some("due"));
        assert_eq!(error_line(&[]), None);
    }
}
