//! Finestra del prompt: chi usa ciò che cambi e divisione del lavoro (#168, I-34).
//!
//! Le regole pure stanno in `entity::prompt::impact`. Qui si cercano gli usi dei simboli citati
//! con `SymbolQuery::Usages` (in background), si legge in un thread il file di ogni uso per
//! ricavare il nome del chiamante con `impact::caller_at`, si raccolgono i file a cui porta ogni
//! richiesta scrivendo i riferimenti già risolti e le proposte della descrizione a parole e si
//! compongono le note con la stima dallo storico dei prompt (`prompt_history_glue`).

use super::App;
use super::prompt_refs_glue::Found;
use crate::boundary::system::index::{SearchHandle, SymbolQuery, SymbolRequest};
use crate::boundary::ui::explorer::{NoteSeverity, PromptNote};
use crate::control::input::Wake;
use crate::entity::i18n::{Lang, lang, t};
use crate::entity::index::Origin;
use crate::entity::prompt::impact::{self, CitedSymbol, ImpactAnalysis, Request, Usage};
use crate::entity::prompt::review::Family;
use crate::entity::prompt::resolve::{self, MentionKind};
use std::collections::{BTreeMap, HashMap};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// Simboli citati per i quali si cercano gli usi al massimo.
const MAX_CITED_SYMBOLS: usize = 20;
/// Tetto ai risultati della ricerca degli usi.
const MAX_USAGES: usize = 500;
/// Dimensione massima di un file letto per ricavare il chiamante di un uso.
const MAX_SOURCE_BYTES: u64 = 4 * 1024 * 1024;

/// Stato del raggio d'azione e della divisione del lavoro nella finestra.
#[derive(Default)]
pub(super) struct ImpactState {
    root: String,
    symbols: HashMap<String, ImpactSymbol>,
    /// Riga 0-based di `#[cfg(test)]` per file (chiave normalizzata).
    cfg_test_lines: HashMap<String, Option<u32>>,
}

enum ImpactSymbol {
    Searching(SearchHandle, Vec<crate::boundary::system::index::Found>),
    Reading(Arc<Mutex<Option<CitedSymbol>>>),
    Done(CitedSymbol),
}

impl ImpactState {
    fn reset(&mut self) {
        self.root.clear();
        self.symbols.clear();
        self.cfg_test_lines.clear();
    }
}

/// Un riferimento del testo a uno o più file: intervallo nel «Prima» e percorsi normalizzati.
type FileAnchor = (Range<usize>, Vec<String>);

impl App {
    /// Dimentica usi e chiamanti (apertura finestra, invio, cambio workspace): al prossimo
    /// giro si ricercano.
    pub(super) fn prompt_impact_forget(&mut self) {
        self.prompt.impact.reset();
    }

    /// Ritira i risultati degli usi e dei file letti in background; `true` se qualche nota può
    /// cambiare.
    pub(super) fn prompt_impact_poll(&mut self) -> bool {
        let waker = self.win.waker();
        let mut changed = false;
        let mut cfg_updates: Vec<(String, Option<u32>)> = Vec::new();
        let mut jobs: Vec<(String, String, Vec<(String, u32)>, Arc<Mutex<Option<CitedSymbol>>>)> = Vec::new();
        {
            let state = &mut self.prompt.impact;
            let (root, symbols) = (state.root.clone(), &mut state.symbols);
            for (name, slot) in symbols.iter_mut() {
                let mut next: Option<ImpactSymbol> = None;
                match slot {
                    ImpactSymbol::Searching(handle, pending) => {
                        let batch = handle.take();
                        pending.extend(batch.found);
                        if batch.done {
                            let found = std::mem::take(pending);
                            let mut locations: Vec<(String, u32)> = Vec::new();
                            for f in &found {
                                let file = origin_rel(&f.hit.origin);
                                cfg_updates.push((impact::norm_path(&file), f.cfg_test_line));
                                locations.push((file, f.hit.line));
                            }
                            if locations.is_empty() {
                                next = Some(ImpactSymbol::Done(CitedSymbol { name: name.clone(), usages: Vec::new() }));
                            } else {
                                let shared: Arc<Mutex<Option<CitedSymbol>>> = Arc::new(Mutex::new(None));
                                jobs.push((name.clone(), root.clone(), locations, shared.clone()));
                                next = Some(ImpactSymbol::Reading(shared));
                            }
                        }
                    }
                    ImpactSymbol::Reading(shared) => {
                        if let Ok(mut guard) = shared.try_lock()
                            && let Some(cited) = guard.take()
                        {
                            next = Some(ImpactSymbol::Done(cited));
                        }
                    }
                    ImpactSymbol::Done(_) => {}
                }
                if let Some(next) = next {
                    *slot = next;
                    changed = true;
                }
            }
        }
        for (file, line) in cfg_updates {
            let slot = self.prompt.impact.cfg_test_lines.entry(file).or_insert(None);
            if line.is_some() {
                *slot = line;
            }
        }
        for (name, root, locations, shared) in jobs {
            let waker = waker.clone();
            let cited_name = name.clone();
            let spawned = std::thread::Builder::new().name("prompt-impact".into()).spawn(move || {
                let cited = cited_from_usages(&root, &cited_name, &locations);
                *shared.lock().unwrap_or_else(|e| e.into_inner()) = Some(cited);
                waker.wake(Wake::Usage);
            });
            if spawned.is_err()
                && let Some(ImpactSymbol::Reading(_)) = self.prompt.impact.symbols.get(&name)
            {
                self.prompt.impact.symbols.insert(
                    name.clone(),
                    ImpactSymbol::Done(CitedSymbol { name, usages: Vec::new() }),
                );
            }
        }
        changed
    }

    /// Note del raggio d'azione, della stima dallo storico e della divisione del lavoro per il
    /// testo `text` del «Prima`.
    pub(super) fn prompt_impact_notes(
        &mut self,
        root: &str,
        text: &str,
        pasted: &[Range<usize>],
        found: &Found,
    ) -> Vec<PromptNote> {
        if root.is_empty() || text.trim().is_empty() {
            return Vec::new();
        }
        let anchors = file_anchors(found);
        let cited_files = cited_files(found, &anchors);
        let requests = request_list(text, pasted, &anchors);
        let cited_names = cited_symbol_names(text, pasted);
        let history = self
            .prompt
            .past
            .current
            .as_ref()
            .filter(|(cwd, _)| cwd == root)
            .and_then(|(_, data)| impact::size_history(&data.records, &cited_files));
        if self.prompt.impact.root != root {
            self.prompt.impact.root = root.to_string();
            self.prompt.impact.symbols.clear();
            self.prompt.impact.cfg_test_lines.clear();
        }
        self.prompt.impact.symbols.retain(|name, _| cited_names.iter().any(|n| n == name));
        let missing: Vec<String> = cited_names
            .iter()
            .filter(|name| !self.prompt.impact.symbols.contains_key(*name))
            .cloned()
            .collect();
        let mut handles: Vec<(String, SearchHandle)> = Vec::new();
        for name in missing {
            let handle = self.idx.registry.symbols(SymbolRequest {
                root: PathBuf::from(root),
                name: name.clone(),
                what: SymbolQuery::Usages,
                unsaved: Vec::new(),
                max_hits: MAX_USAGES,
            });
            handles.push((name, handle));
        }
        for (name, handle) in handles {
            self.prompt.impact.symbols.insert(name, ImpactSymbol::Searching(handle, Vec::new()));
        }
        let done: Vec<CitedSymbol> = cited_names
            .iter()
            .filter_map(|name| match self.prompt.impact.symbols.get(name) {
                Some(ImpactSymbol::Done(cited)) => Some(cited.clone()),
                _ => None,
            })
            .collect();
        let cfg = self.prompt.impact.cfg_test_lines.clone();
        let analysis = impact::analyze(
            &done,
            &cfg,
            history.as_ref(),
            &requests,
            self.config.parallel_agent_limit(),
        );
        note_items(&analysis, lang())
    }
}

/// Percorso relativo di un risultato dell'indice, con `/` (senza minuscole, per leggere il file).
fn origin_rel(origin: &Origin) -> String {
    match origin {
        Origin::Disk(rel) => rel.replace('\\', "/"),
        Origin::Unsaved(path) => path.to_string_lossy().replace('\\', "/"),
    }
}

/// Legge i file toccati dagli usi e associa a ogni uso il nome del chiamante che lo contiene.
fn cited_from_usages(root: &str, name: &str, locations: &[(String, u32)]) -> CitedSymbol {
    let mut by_file: BTreeMap<String, Vec<u32>> = BTreeMap::new();
    for (file, line) in locations {
        by_file.entry(file.clone()).or_default().push(*line);
    }
    let mut usages = Vec::new();
    for (file, mut lines) in by_file {
        lines.sort_unstable();
        lines.dedup();
        let full = Path::new(root).join(file.replace('/', std::path::MAIN_SEPARATOR_STR));
        let source = std::fs::metadata(&full)
            .ok()
            .filter(|m| m.is_file() && m.len() <= MAX_SOURCE_BYTES)
            .and_then(|_| std::fs::read(&full).ok())
            .map(|bytes| String::from_utf8_lossy(&bytes).into_owned());
        for line in lines {
            let caller = source.as_deref().and_then(|text| impact::caller_at(&file, text, line));
            usages.push(Usage::new(&file, line, caller.as_deref()));
        }
    }
    CitedSymbol { name: name.to_string(), usages }
}

/// File a cui portano le menzioni risolte e le note (riferimenti ambigui e descrizione a parole).
fn file_anchors(found: &Found) -> Vec<FileAnchor> {
    let mut out = Vec::new();
    for note in &found.mentions {
        push_anchor(&mut out, note);
    }
    for (note, _) in &found.notes {
        push_anchor(&mut out, note);
    }
    out
}

fn push_anchor(out: &mut Vec<FileAnchor>, note: &PromptNote) {
    if note.range.is_empty() {
        return;
    }
    let mut files: Vec<String> = Vec::new();
    for link in note.files.iter().flatten() {
        let file = impact::norm_path(&link.spot.path);
        if !file.is_empty() && !files.contains(&file) {
            files.push(file);
        }
    }
    if !files.is_empty() {
        out.push((note.range.clone(), files));
    }
}

fn cited_files(found: &Found, anchors: &[FileAnchor]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for (_, files) in anchors {
        for file in files {
            if !out.contains(file) {
                out.push(file.clone());
            }
        }
    }
    if out.is_empty() {
        for file in &found.files {
            let file = impact::norm_path(file);
            if !file.is_empty() && !out.contains(&file) {
                out.push(file);
            }
        }
    }
    out
}

/// Una richiesta per ogni parte del testo che porta ad almeno un file; le parti senza file non
/// sono richieste su file disgiunti.
fn request_list(text: &str, pasted: &[Range<usize>], anchors: &[FileAnchor]) -> Vec<Request> {
    let mut out = Vec::new();
    for span in impact::request_spans(text, pasted) {
        let mut files: Vec<String> = Vec::new();
        for (range, anchored) in anchors {
            if range.start < span.range.end && span.range.start < range.end {
                for file in anchored {
                    if !files.contains(file) {
                        files.push(file.clone());
                    }
                }
            }
        }
        if files.is_empty() {
            continue;
        }
        out.push(Request { label: span.label, files });
    }
    out
}

fn cited_symbol_names(text: &str, pasted: &[Range<usize>]) -> Vec<String> {
    let ex = resolve::extract(text);
    let mut out: Vec<String> = Vec::new();
    for m in ex.mentions.iter().filter(|m| m.kind == MentionKind::Symbol) {
        if pasted.iter().any(|p| p.start < m.end && m.start < p.end) {
            continue;
        }
        if out.iter().any(|x| x == &m.text) {
            continue;
        }
        out.push(m.text.clone());
        if out.len() >= MAX_CITED_SYMBOLS {
            break;
        }
    }
    out
}

/// Trasforma l'analisi pura nelle note della finestra, con titoli tradotti e gravità informativa.
fn note_items(analysis: &ImpactAnalysis, lang: Lang) -> Vec<PromptNote> {
    let mut out = Vec::new();
    for sym in &analysis.symbols {
        out.push(PromptNote {
            range: 0..0,
            title: t(lang, "Raggio d'azione").to_string(),
            message: sym.note(lang),
            severity: NoteSeverity::Info,
            family: Family::RaggioAzione,
            action: None,
            secondary_action: None,
            choices: Vec::new(),
            files: Vec::new(),
        });
    }
    if let Some(estimate) = &analysis.estimate {
        out.push(PromptNote {
            range: 0..0,
            title: t(lang, "Dimensione del compito").to_string(),
            message: impact::size_note(estimate, lang),
            severity: NoteSeverity::Info,
            family: Family::StimaCompito,
            action: None,
            secondary_action: None,
            choices: Vec::new(),
            files: Vec::new(),
        });
    }
    if let Some(split) = &analysis.split {
        out.push(PromptNote {
            range: 0..0,
            title: t(lang, "Divisione del lavoro").to_string(),
            message: split.note(lang),
            severity: NoteSeverity::Info,
            family: Family::DivisioneLavoro,
            action: None,
            secondary_action: None,
            choices: Vec::new(),
            files: Vec::new(),
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::boundary::ui::explorer::FileLink;
    use crate::entity::prompt::impact::CitedSymbol;
    use crate::entity::prompt::preview::CodeSpot;

    fn note(range: Range<usize>, files: &[&str]) -> PromptNote {
        PromptNote {
            range,
            title: String::new(),
            message: String::new(),
            severity: NoteSeverity::Info,
            family: Family::RaggioAzione,
            action: None,
            secondary_action: None,
            choices: Vec::new(),
            files: files
                .iter()
                .map(|f| {
                    Some(FileLink {
                        label: (*f).to_string(),
                        spot: CodeSpot { path: (*f).to_string(), line: Some(0), col: 0, name: String::new() },
                    })
                })
                .collect(),
        }
    }

    #[test]
    fn richieste_su_file_disgiunti_e_sullo_stesso_file() {
        let text = "correggi split in sql.rs e cambia il colore della barra del consumo";
        let anchors = vec![
            (
                text.find("sql.rs").unwrap()..text.find("sql.rs").unwrap() + "sql.rs".len(),
                vec!["src/entity/sql.rs".to_string()],
            ),
            (
                text.find("barra del consumo").unwrap()..text.find("barra del consumo").unwrap() + "barra del consumo".len(),
                vec!["src/boundary/ui/usage_panel.rs".to_string()],
            ),
        ];
        let reqs = request_list(text, &[], &anchors);
        assert_eq!(reqs.len(), 2, "{reqs:?}");
        assert_eq!(reqs[0].files, vec!["src/entity/sql.rs"]);
        assert_eq!(reqs[1].files, vec!["src/boundary/ui/usage_panel.rs"]);
        let plan = impact::split_requests(&reqs, 4).unwrap();
        assert_eq!(plan.workspaces.len(), 2);

        let same = vec![
            (0..text.find("e cambia").unwrap(), vec!["src/entity/sql.rs".to_string()]),
            (text.find("e cambia").unwrap()..text.len(), vec!["src/entity/sql.rs".to_string()]),
        ];
        let reqs = request_list(text, &[], &same);
        assert!(impact::split_requests(&reqs, 4).is_none());
    }

    #[test]
    fn ancore_dalle_menzioni_e_dalle_note() {
        let found = Found {
            mentions: vec![note(0..5, &["src\\a.rs"])],
            notes: vec![(note(10..20, &["src/b.rs", "src/a.rs"]), super::super::prompt_refs_glue::RefAction::Nothing)],
            ..Default::default()
        };
        let anchors = file_anchors(&found);
        assert_eq!(anchors.len(), 2);
        assert_eq!(anchors[0].1, vec!["src/a.rs"]);
        assert_eq!(anchors[1].1, vec!["src/b.rs", "src/a.rs"]);
        assert_eq!(cited_files(&found, &anchors), vec!["src/a.rs", "src/b.rs"]);
    }

    #[test]
    fn note_hanno_i_titoli_e_la_lingua() {
        let symbols = [CitedSymbol {
            name: "paste_text".into(),
            usages: vec![Usage::new("src/control/app/keys.rs", 0, Some("paste"))],
        }];
        let analysis = impact::analyze(&symbols, &HashMap::new(), None, &[], 4);
        let it = note_items(&analysis, Lang::It);
        assert_eq!(it.len(), 1);
        assert_eq!(it[0].title, "Raggio d'azione");
        assert!(it[0].message.contains("paste_text") && it[0].message.contains("nessun test"));
        let en = note_items(&analysis, Lang::En);
        assert_eq!(en[0].title, "Blast radius");
        assert!(en[0].message.contains("callers"));
    }

    #[test]
    fn richieste_senza_file_non_entrano_nella_divisione() {
        let text = "correggi a.rs e aggiungi una nota";
        let anchors = vec![(
            text.find("a.rs").unwrap()..text.find("a.rs").unwrap() + 4,
            vec!["src/a.rs".to_string()],
        )];
        let reqs = request_list(text, &[], &anchors);
        assert_eq!(reqs.len(), 1);
        assert!(impact::split_requests(&reqs, 4).is_none());
    }
}
