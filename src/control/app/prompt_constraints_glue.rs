//! Finestra del prompt: vincoli del progetto in `.spritzer/constraints.json` (#167, I-32).
//!
//! Le regole pure stanno in `entity::prompt::constraints` e la lettura su disco in
//! `boundary::system::constraints`. Qui si tengono in cache per workspace sia il file dei
//! vincoli sia il conteggio righe dei file citati, rileggendoli su un thread dedicato
//! (`Wake::Usage`) così il thread UI non legge il disco mentre si scrive nel prompt.

use super::App;
use crate::boundary::system::constraints;
use crate::boundary::ui::explorer::{NoteSeverity, PromptNote};
use crate::control::input::{Wake, Waker};
use crate::entity::i18n::{Lang, fill_lang, lang, t, t_str};
use crate::entity::prompt::constraints::{
    self as rules, Budget, ConstraintKind, ConstraintNote, FileFacts, ProjectConstraints,
};
use crate::entity::prompt::review::Family;
use regex_lite::Regex;
use std::collections::HashMap;
use std::ops::Range;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Intervallo minimo prima di rileggere `.spritzer/constraints.json` o le righe di un file
/// se non è già arrivato un evento dal watcher del filesystem.
const CONSTRAINTS_TTL: Duration = Duration::from_secs(5);
/// Numero massimo di file tenuti in cache per workspace.
const MAX_CACHED_FILES: usize = 256;

#[derive(Default)]
struct ConfigSlot {
    /// `None` finché non è stato letto; `Some(Ok(None))` se `.spritzer/constraints.json` manca.
    value: Option<Result<Option<ProjectConstraints>, String>>,
    loading: bool,
    read_at: Option<Instant>,
    arrived: bool,
}

#[derive(Default)]
struct LinesSlot {
    /// `None` finché non è stato letto; `Some(None)` se il file non esiste o non si legge.
    value: Option<Option<usize>>,
    loading: bool,
    read_at: Option<Instant>,
    arrived: bool,
}

#[derive(Default)]
struct WorkspaceCache {
    config: Arc<Mutex<ConfigSlot>>,
    lines: HashMap<(String, bool), Arc<Mutex<LinesSlot>>>,
}

/// Cache per workspace dei vincoli del progetto e del conteggio righe dei file citati.
#[derive(Default)]
pub(super) struct ConstraintsState {
    workspaces: HashMap<String, WorkspaceCache>,
}

impl ConstraintsState {
    /// Note dei vincoli per `text` nel workspace `root`, leggendo file e conteggi righe in
    /// background e restituendo subito ciò che è già in cache.
    pub(super) fn notes(
        &mut self,
        root: &str,
        text: &str,
        material: &[Range<usize>],
        workspace_files: &[String],
        waker: &Waker,
        lang: Lang,
    ) -> Vec<PromptNote> {
        if root.is_empty() || text.trim().is_empty() {
            return Vec::new();
        }
        let ws = self.workspaces.entry(root.to_string()).or_default();
        let Some(loaded) = ensure_config(&ws.config, root, waker) else {
            return Vec::new();
        };
        let facts = match &loaded {
            Ok(Some(c)) => collect_facts(ws, root, c, text, material, workspace_files, waker),
            Ok(None) | Err(_) => Vec::new(),
        };
        evaluate_notes(&loaded, text, material, &facts, lang)
    }

    /// Vero se una lettura in background di `.spritzer/constraints.json` o delle righe è
    /// arrivata e ha cambiato qualcosa: il «Dopo» e le note vanno ricalcolati.
    pub(super) fn arrived(&mut self) -> bool {
        let mut any = false;
        for ws in self.workspaces.values() {
            if let Ok(mut s) = ws.config.lock()
                && s.arrived
            {
                s.arrived = false;
                any = true;
            }
            for slot in ws.lines.values() {
                if let Ok(mut s) = slot.lock()
                    && s.arrived
                {
                    s.arrived = false;
                    any = true;
                }
            }
        }
        any
    }

    /// Limite di righe per file dai vincoli del progetto per `root`, quando il file c'è e la
    /// lettura è già arrivata; avvia la lettura in sottofondo se manca.
    pub(super) fn max_file_lines(&mut self, root: &str, waker: &Waker) -> Option<u32> {
        if root.is_empty() {
            return None;
        }
        let ws = self.workspaces.entry(root.to_string()).or_default();
        let loaded = ensure_config(&ws.config, root, waker)?;
        match loaded {
            Ok(Some(c)) => c.max_lines.map(|m| u32::try_from(m.limit).unwrap_or(u32::MAX)),
            _ => None,
        }
    }

    /// Segna la cache del workspace `root` come da rileggere (chiamato su `Wake::Fs`).
    pub(super) fn invalidate(&mut self, root: &str) {
        let Some(ws) = self.workspaces.get_mut(root) else { return };
        if let Ok(mut s) = ws.config.lock() {
            s.read_at = None;
        }
        for slot in ws.lines.values() {
            if let Ok(mut s) = slot.lock() {
                s.read_at = None;
            }
        }
    }

    /// Avvia la rilettura in background di vincoli e file già in cache per `root`.
    pub(super) fn refresh_cached(&mut self, root: &str, waker: &Waker) {
        let Some(ws) = self.workspaces.get_mut(root) else { return };
        let _ = ensure_config(&ws.config, root, waker);
        let mut to_load: Vec<(String, bool, Arc<Mutex<LinesSlot>>)> = Vec::new();
        for ((rel, until_tests), slot) in &ws.lines {
            let mut s = slot.lock().unwrap_or_else(|e| e.into_inner());
            if !s.loading && s.read_at.is_none() {
                s.loading = true;
                to_load.push((rel.clone(), *until_tests, slot.clone()));
            }
        }
        spawn_lines(root, to_load, waker);
    }
}

fn ensure_config(
    slot: &Arc<Mutex<ConfigSlot>>,
    root: &str,
    waker: &Waker,
) -> Option<Result<Option<ProjectConstraints>, String>> {
    let mut s = slot.lock().unwrap_or_else(|e| e.into_inner());
    if !s.loading && s.read_at.is_none_or(|at| at.elapsed() >= CONSTRAINTS_TTL) {
        s.loading = true;
        let (dir, shared, waker) = (root.to_string(), slot.clone(), waker.clone());
        let spawned = std::thread::Builder::new().name("prompt-constraints".into()).spawn(move || {
            let res = constraints::load(Path::new(&dir));
            let mut s = shared.lock().unwrap_or_else(|e| e.into_inner());
            let changed = match (&s.value, &res) {
                // Prima lettura di un workspace senza file dei vincoli: nessuna nota nuova.
                (None, Ok(None)) => false,
                (Some(prev), next) => prev != next,
                (None, _) => true,
            };
            s.value = Some(res);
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

fn collect_facts(
    ws: &mut WorkspaceCache,
    root: &str,
    c: &ProjectConstraints,
    text: &str,
    material: &[Range<usize>],
    workspace_files: &[String],
    waker: &Waker,
) -> Vec<FileFacts> {
    let masked = mask_material(text, material);
    let mentioned = constraints::mentioned_paths(&masked, workspace_files);
    if mentioned.is_empty() {
        return Vec::new();
    }
    let Some(max) = &c.max_lines else {
        // Senza soglia di righe i percorsi servono solo a risolvere i nomi nudi nelle regole.
        return mentioned.into_iter().map(|path| FileFacts { path, lines: 0 }).collect();
    };
    let until_tests = max.until_test_module;
    let mut facts = Vec::with_capacity(mentioned.len());
    let mut to_load: Vec<(String, bool, Arc<Mutex<LinesSlot>>)> = Vec::new();
    for rel in mentioned {
        let key = (rel.clone(), until_tests);
        if !ws.lines.contains_key(&key) && ws.lines.len() >= MAX_CACHED_FILES {
            continue;
        }
        let slot = ws.lines.entry(key).or_default().clone();
        let mut s = slot.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(Some(lines)) = s.value {
            facts.push(FileFacts { path: rel.clone(), lines });
        }
        if !s.loading && s.read_at.is_none_or(|at| at.elapsed() >= CONSTRAINTS_TTL) {
            s.loading = true;
            to_load.push((rel, until_tests, slot.clone()));
        }
    }
    spawn_lines(root, to_load, waker);
    facts
}

fn spawn_lines(
    root: &str,
    to_load: Vec<(String, bool, Arc<Mutex<LinesSlot>>)>,
    waker: &Waker,
) {
    if to_load.is_empty() {
        return;
    }
    let slots: Vec<Arc<Mutex<LinesSlot>>> = to_load.iter().map(|(_, _, slot)| slot.clone()).collect();
    let (dir, waker) = (root.to_string(), waker.clone());
    let spawned = std::thread::Builder::new().name("prompt-constraint-lines".into()).spawn(move || {
        let mut any_changed = false;
        for (rel, until_tests, slot) in &to_load {
            let full = Path::new(&dir).join(rel.replace('/', std::path::MAIN_SEPARATOR_STR));
            let res = constraints::file_lines(&full, *until_tests).ok();
            let mut s = slot.lock().unwrap_or_else(|e| e.into_inner());
            let changed = match (s.value, res) {
                (None, None) => false,
                (None, Some(_)) => true,
                (Some(prev), next) => prev != next,
            };
            s.value = Some(res);
            s.loading = false;
            s.read_at = Some(Instant::now());
            if changed {
                s.arrived = true;
                any_changed = true;
            }
        }
        if any_changed {
            waker.wake(Wake::Usage);
        }
    });
    if spawned.is_err() {
        for slot in slots {
            if let Ok(mut s) = slot.lock() {
                s.loading = false;
            }
        }
    }
}

/// Trasforma i vincoli caricati e i fatti dei file nelle note da mostrare nella finestra.
pub(super) fn evaluate_notes(
    loaded: &Result<Option<ProjectConstraints>, String>,
    prompt: &str,
    material: &[Range<usize>],
    facts: &[FileFacts],
    lang: Lang,
) -> Vec<PromptNote> {
    if prompt.trim().is_empty() {
        return Vec::new();
    }
    let c = match loaded {
        Ok(Some(c)) => c,
        Ok(None) => return Vec::new(),
        Err(err) => {
            return vec![PromptNote {
                range: 0..0,
                title: t(lang, "Vincoli del progetto").to_string(),
                message: err.clone(),
                severity: NoteSeverity::Warning,
                family: Family::VincoliNonValidi,
                action: None,
                secondary_action: None,
                choices: Vec::new(),
                files: Vec::new(),
            }];
        }
    };
    if c.is_empty() {
        return Vec::new();
    }
    let masked = mask_material(prompt, material);
    let until_tests = c.max_lines.as_ref().is_some_and(|m| m.until_test_module);
    rules::check_prompt(c, &masked, facts)
        .into_iter()
        .map(|note| to_prompt_note(note, c, &masked, until_tests, lang))
        .collect()
}

fn to_prompt_note(
    note: ConstraintNote,
    c: &ProjectConstraints,
    masked: &str,
    until_tests: bool,
    lang: Lang,
) -> PromptNote {
    let (range, title, message, severity, family) = match &note.kind {
        ConstraintKind::ForbiddenImport { folder, pattern } => {
            let range = forbidden_range(masked, pattern);
            let title = t(lang, "Vincolo del progetto").to_string();
            let message = format_forbidden_message(folder, pattern, &note.message, masked, lang);
            (range, title, message, NoteSeverity::Warning, Family::VincoloProgetto)
        }
        ConstraintKind::MaxLines { file, lines, limit } => {
            let range = mention_range(masked, file);
            let title = t(lang, "File oltre il limite").to_string();
            let message = format_max_lines_message(file, *lines, *limit, until_tests, &note.message, lang);
            (range, title, message, NoteSeverity::Suggestion, Family::VincoloProgetto)
        }
        ConstraintKind::Budget => {
            let title = t(lang, "Budget del progetto").to_string();
            let message = format_budget_message(&c.budget, &note.message, lang);
            (0..0, title, message, NoteSeverity::Suggestion, Family::BudgetProgetto)
        }
    };
    PromptNote {
        range,
        title,
        message,
        severity,
        family,
        action: None,
        secondary_action: None,
        choices: Vec::new(),
        files: Vec::new(),
    }
}

fn format_forbidden_message(
    folder: &str,
    pattern: &str,
    original: &str,
    masked: &str,
    lang: Lang,
) -> String {
    if lang == Lang::It {
        return original.to_string();
    }
    let translated = t_str(lang, original);
    if translated != original {
        return translated.to_string();
    }
    if let Ok(re) = Regex::new(pattern)
        && let Some(m) = re.find(masked)
        && original == format!("{folder} non può usare «{}»", m.as_str())
    {
        return fill_lang(lang, "{} non può usare «{}»", &[folder, m.as_str()]);
    }
    original.to_string()
}

fn format_max_lines_message(
    file: &str,
    lines: usize,
    limit: usize,
    until_tests: bool,
    original: &str,
    lang: Lang,
) -> String {
    if lang == Lang::It {
        return original.to_string();
    }
    let lines_s = en_number(lines);
    let limit_s = en_number(limit);
    let key = if until_tests {
        "{} ha {} righe prima dei test contro il limite di {} del file dei vincoli"
    } else {
        "{} ha {} righe contro il limite di {} del file dei vincoli"
    };
    fill_lang(lang, key, &[file, &lines_s, &limit_s])
}

fn format_budget_message(budget: &Budget, original: &str, lang: Lang) -> String {
    if lang == Lang::It {
        return original.to_string();
    }
    let mut parts = Vec::new();
    if let Some(kb) = budget.binary_kb {
        parts.push(fill_lang(lang, "±{} KB di binario", &[&kb.to_string()]));
    }
    if let Some(mb) = budget.memory_mb {
        parts.push(fill_lang(lang, "±{} MB di RAM", &[&mb.to_string()]));
    }
    if let Some(note) = budget.note.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        parts.push(note.to_string());
    }
    if parts.is_empty() {
        return original.to_string();
    }
    fill_lang(
        lang,
        "il progetto ha un budget di {}: valuta il peso della dipendenza richiesta",
        &[&parts.join(", ")],
    )
}

fn en_number(n: usize) -> String {
    let s = n.to_string();
    let mut out = String::with_capacity(s.len() + s.len() / 3);
    for (i, ch) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

/// Sostituisce il materiale incollato con spazi mantenendo invariati gli offset in byte e i
/// fine riga, così gli intervalli delle note valgono direttamente sul testo «Prima».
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

fn forbidden_range(masked: &str, pattern: &str) -> Range<usize> {
    let Ok(re) = Regex::new(pattern) else { return 0..0 };
    let Some(m) = re.find(masked) else { return 0..0 };
    if m.as_str().is_empty() {
        return 0..0;
    }
    let mut end = m.end();
    for (i, ch) in masked[end..].char_indices() {
        if ch.is_ascii_alphanumeric() || ch == '_' || ch == ':' {
            end = m.end() + i + ch.len_utf8();
        } else {
            break;
        }
    }
    m.start()..end
}

fn mention_range(masked: &str, target_file: &str) -> Range<usize> {
    let Ok(re) = Regex::new(r"[A-Za-z0-9_.\-/\\]+") else { return 0..0 };
    let target = target_file.replace('\\', "/").trim_end_matches('/').to_lowercase();
    let suffix = format!("/{target}");
    for m in re.find_iter(masked) {
        let raw = m.as_str().replace('\\', "/");
        let norm = raw.strip_prefix("./").unwrap_or(&raw).trim_end_matches('/').to_lowercase();
        if norm.is_empty() {
            continue;
        }
        if norm == target
            || (!norm.contains('/') && (target == norm || target.ends_with(&format!("/{norm}"))))
            || (norm.contains('/') && suffix.ends_with(&format!("/{norm}")))
        {
            return m.start()..m.end();
        }
    }
    0..0
}

impl App {
    /// Note dei vincoli del progetto per `text` nel workspace attivo.
    pub(super) fn prompt_constraints_notes(
        &mut self,
        text: &str,
        material: &[Range<usize>],
        workspace_files: &[String],
    ) -> Vec<PromptNote> {
        let Some(cwd) = self.tabs.get(self.active).map(|t| t.cwd.clone()).filter(|c| !c.is_empty()) else {
            return Vec::new();
        };
        let waker = self.win.waker();
        self.prompt.constraints.notes(&cwd, text, material, workspace_files, &waker, lang())
    }

    /// Vero se i thread dei vincoli hanno consegnato dati nuovi.
    pub(super) fn prompt_constraints_arrived(&mut self) -> bool {
        self.prompt.constraints.arrived()
    }

    /// Invalida la cache dei vincoli al cambio di file sul disco (`Wake::Fs`) e avvia il
    /// ricalcolo in background se la finestra del prompt è aperta.
    pub(super) fn prompt_constraints_invalidate(&mut self) {
        let Some(cwd) = self.tabs.get(self.active).map(|t| t.cwd.clone()).filter(|c| !c.is_empty()) else {
            return;
        };
        self.prompt.constraints.invalidate(&cwd);
        if self.explorer.prompt_snapshot().is_some() {
            let waker = self.win.waker();
            self.prompt.constraints.refresh_cached(&cwd, &waker);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    // Composti a pezzi perché `scripts/check-layers.ps1` scansiona anche i test in `src/control`.
    const SYS: &str = "windows";
    const BOUNDARY: &str = "boundary";

    fn repo_constraints() -> Result<Option<ProjectConstraints>, String> {
        Ok(Some(serde_json::from_str(include_str!("../../../.spritzer/constraints.json")).unwrap()))
    }

    fn sample_files() -> Vec<FileFacts> {
        vec![
            FileFacts { path: "src/entity/sql.rs".into(), lines: 900 },
            FileFacts { path: "src/boundary/system/usage.rs".into(), lines: 1817 },
        ]
    }

    fn temp_root(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("spritzer-test-constraints-glue-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn wait_for_notes(
        state: &mut ConstraintsState,
        root: &str,
        prompt: &str,
        workspace_files: &[String],
    ) -> Vec<PromptNote> {
        let waker = Waker::default();
        for _ in 0..100 {
            let notes = state.notes(root, prompt, &[], workspace_files, &waker, Lang::It);
            let _ = state.arrived();
            if !notes.is_empty() {
                return notes;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        state.notes(root, prompt, &[], workspace_files, &waker, Lang::It)
    }

    #[test]
    fn i32_system_api_in_entity() {
        let c = repo_constraints();
        let prompt = format!("in `src/entity/sql.rs` leggi il registro con `{SYS}::Win32::System::Registry`");
        let notes = evaluate_notes(&c, &prompt, &[], &sample_files(), Lang::It);
        assert_eq!(notes.len(), 1);
        assert_eq!(notes[0].severity, NoteSeverity::Warning);
        assert_eq!(notes[0].title, "Vincolo del progetto");
        assert_eq!(notes[0].message, "src/entity non può usare le API di sistema");
        assert_eq!(&prompt[notes[0].range.clone()], format!("{SYS}::Win32::System::Registry"));
    }

    #[test]
    fn i32_entity_cannot_use_control_or_boundary() {
        let c = repo_constraints();
        let prompt = format!("in `src/entity/foo.rs` chiama crate::{BOUNDARY}::system::usage");
        let notes = evaluate_notes(&c, &prompt, &[], &sample_files(), Lang::It);
        assert_eq!(notes.len(), 1);
        assert_eq!(notes[0].severity, NoteSeverity::Warning);
        assert_eq!(notes[0].message, "src/entity non può usare control o boundary");
    }

    #[test]
    fn i32_add_to_file_over_limit() {
        let c = repo_constraints();
        let prompt = "aggiungi a `usage.rs` una funzione per leggere il transcript";
        let notes = evaluate_notes(&c, prompt, &[], &sample_files(), Lang::It);
        assert_eq!(notes.len(), 1);
        assert_eq!(notes[0].severity, NoteSeverity::Suggestion);
        assert_eq!(notes[0].title, "File oltre il limite");
        assert!(notes[0].message.contains("src/boundary/system/usage.rs ha 1.817 righe prima dei test"));
        assert!(notes[0].message.contains("limite di 1.500 del file dei vincoli"));
        assert_eq!(&prompt[notes[0].range.clone()], "usage.rs");
    }

    #[test]
    fn i32_workspace_without_constraints_file_gives_no_notes() {
        let root = temp_root("no-constraints");
        let loaded = constraints::load(&root);
        assert_eq!(loaded, Ok(None));
        let prompt = format!("in `src/entity/sql.rs` usa `{SYS}::Win32::System::Registry`");
        assert!(evaluate_notes(&loaded, &prompt, &[], &sample_files(), Lang::It).is_empty());

        let mut state = ConstraintsState::default();
        let waker = Waker::default();
        let root_str = root.to_string_lossy().to_string();
        let _ = state.notes(&root_str, &prompt, &[], &[], &waker, Lang::It);
        std::thread::sleep(Duration::from_millis(30));
        assert!(state.notes(&root_str, &prompt, &[], &[], &waker, Lang::It).is_empty());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn pasted_material_is_ignored_while_written_text_is_checked() {
        let c = repo_constraints();
        let log = format!("log: in `src/entity/sql.rs` usa `{SYS}::Win32::System::Registry`");
        let prompt = format!("aggiungi a `usage.rs` un test\n{log}");
        let start = "aggiungi a `usage.rs` un test\n".len();
        let notes = evaluate_notes(&c, &prompt, &[start..prompt.len()], &sample_files(), Lang::It);
        assert_eq!(notes.len(), 1);
        assert_eq!(notes[0].title, "File oltre il limite");
    }

    #[test]
    fn budget_and_broken_file_produce_expected_notes() {
        let c = repo_constraints();
        let notes = evaluate_notes(&c, "aggiungi un nuovo crate per leggere i PDF", &[], &[], Lang::It);
        assert_eq!(notes.len(), 1);
        assert_eq!(notes[0].severity, NoteSeverity::Suggestion);
        assert_eq!(notes[0].title, "Budget del progetto");
        assert!(notes[0].message.contains("±50 KB di binario"));

        let broken = Err("constraints.json non è un file dei vincoli valido".to_string());
        let err_notes = evaluate_notes(&broken, "scrivi qualcosa", &[], &[], Lang::It);
        assert_eq!(err_notes.len(), 1);
        assert_eq!(err_notes[0].severity, NoteSeverity::Warning);
        assert_eq!(err_notes[0].title, "Vincoli del progetto");
        assert!(evaluate_notes(&broken, "   ", &[], &[], Lang::It).is_empty());
    }

    #[test]
    fn english_translations_apply() {
        let c = repo_constraints();
        let p1 = format!("in `src/entity/sql.rs` use `{SYS}::Win32::System::Registry`");
        let n1 = evaluate_notes(&c, &p1, &[], &sample_files(), Lang::En);
        assert_eq!(n1[0].title, "Project constraint");
        assert_eq!(n1[0].message, "src/entity cannot use system APIs");

        let n2 = evaluate_notes(&c, "add to `usage.rs` a helper", &[], &sample_files(), Lang::En);
        assert_eq!(n2[0].title, "File over line limit");
        assert!(n2[0].message.contains("1,817 lines before tests"));
        assert!(n2[0].message.contains("limit of 1,500"));

        let n3 = evaluate_notes(&c, "add a new library for PDFs", &[], &[], Lang::En);
        assert_eq!(n3[0].title, "Project budget");
        assert!(n3[0].message.contains("±50 KB binary"));
    }

    #[test]
    fn state_caches_constraints_and_file_lines_from_disk() {
        let root = temp_root("cached-disk");
        let cfg_path = constraints::path(&root);
        std::fs::create_dir_all(cfg_path.parent().unwrap()).unwrap();
        std::fs::write(
            &cfg_path,
            r#"{
                "max_lines": { "limit": 4, "until_test_module": true },
                "forbidden_imports": [
                    { "name": "entity -> fs", "folder": "src/entity", "pattern": "std::fs",
                      "message": "src/entity non può usare std::fs" }
                ]
            }"#,
        )
        .unwrap();
        let usage = root.join("src/boundary/system/usage.rs");
        std::fs::create_dir_all(usage.parent().unwrap()).unwrap();
        std::fs::write(&usage, "fn a() {}\nfn b() {}\nfn c() {}\nfn d() {}\nfn e() {}\n#[cfg(test)]\nmod tests {}\n").unwrap();

        let ws_files = vec!["src/boundary/system/usage.rs".to_string()];
        let root_str = root.to_string_lossy().to_string();
        let mut state = ConstraintsState::default();

        let line_notes = wait_for_notes(&mut state, &root_str, "aggiungi a `usage.rs` un campo", &ws_files);
        assert_eq!(line_notes.len(), 1);
        assert!(line_notes[0].message.contains("ha 5 righe prima dei test"));
        assert!(line_notes[0].message.contains("limite di 4"));

        // Seconda chiamata subito dalla cache (anche senza attendere).
        let import_notes = state.notes(&root_str, "in `src/entity/a.rs` usa `std::fs::read`", &[], &ws_files, &Waker::default(), Lang::It);
        assert_eq!(import_notes.len(), 1);
        assert_eq!(import_notes[0].message, "src/entity non può usare std::fs");

        let _ = std::fs::remove_dir_all(&root);
    }
}
