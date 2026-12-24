//! Finestra del prompt: controllo di un file di istruzioni collegato (#158, I-23). Il file si apre
//! da «Controlla in Prompt Cleaner» (albero e tab dell'editor) e si collega come un `.prompt.md`
//! (`prompt_file_glue.rs`): lo si scrive solo con «Salva».
//!
//! Le regole pure stanno in `entity/prompt/instructions.rs`. Qui le note della finestra sono quelle
//! del controllo: copie che divergono, riferimenti morti, file grandi, sezioni da spostare in
//! `.claude/rules/` e peso di ogni sezione. Copie e file citati si leggono in un thread, con
//! dimensioni limitate; i simboli si cercano con «Cerca nei file» dell'indice. Nel dubbio non si
//! segnala: indice non pronto, percorsi fuori dal workspace, esempi.

use super::App;
use super::prompt_refs_glue::relative;
use crate::boundary::system::index::{self, SearchHandle, SearchRequest, Snapshot};
use crate::boundary::ui::explorer::{NoteSeverity, PromptAnalysis, PromptNote, PromptTransform, FIXED_TRANSFORM};
use crate::control::input::Wake;
use crate::entity::i18n::{Lang, fill, fill_lang, lang, t};
use crate::entity::index::{IndexState, Origin, SearchOpts};
use crate::entity::prompt::instructions::{
    self as rules, DiffOp, Facts, ReferenceKind, Section, SectionDiffKind,
};
use crate::entity::prompt::review::Family;
use crate::entity::prompt::secret::KnownSecrets;
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

/// Oltre questa dimensione un file di istruzioni (o una sua copia) non si legge: è il limite
/// della bozza di recupero.
pub(super) const MAX_BYTES: u64 = 200 * 1024;
/// Oltre questa dimensione il peso di un file citato si stima dai byte, senza leggerlo.
const MAX_WEIGHED_BYTES: u64 = 2 * 1024 * 1024;
/// Simboli cercati al massimo: gli altri non si segnalano.
const MAX_SYMBOLS: usize = 30;
/// Occorrenze lette per simbolo: se si arriva al tetto il simbolo si considera presente.
const MAX_HITS: usize = 50;
/// Caratteri al massimo di una riga citata da un diff.
const LINE_CHARS: usize = 90;

/// Testo di un file di istruzioni, con dimensione limitata; `None` se manca, è troppo grande o non
/// è UTF-8. Riusabile da chi confronta il prompt con le istruzioni.
pub(super) fn read_instruction_file(path: &Path) -> Option<String> {
    let mut bytes = Vec::new();
    std::fs::File::open(path).ok()?.take(MAX_BYTES + 1).read_to_end(&mut bytes).ok()?;
    if bytes.len() as u64 > MAX_BYTES {
        return None;
    }
    let text = String::from_utf8(bytes).ok()?;
    Some(text.strip_prefix('\u{feff}').unwrap_or(&text).replace("\r\n", "\n"))
}

#[derive(Clone, PartialEq, Eq)]
struct Key {
    path: PathBuf,
    root: PathBuf,
    text: u64,
    indexed: bool,
}

/// Nota ancora senza posizione nel testo.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Item {
    /// Riga 0-based.
    line: usize,
    /// Testo da sottolineare nella riga; senza, la riga intera.
    find: Option<String>,
    title: String,
    message: String,
    severity: Level,
    family: Family,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Level {
    Info,
    Suggestion,
    Warning,
}

/// Esito della parte che si fa nel thread.
#[derive(Default)]
struct Checked {
    /// Problemi, nell'ordine in cui si mostrano.
    problems: Vec<Item>,
    /// Peso del file e di ogni sezione, in fondo.
    weights: Vec<Item>,
    /// Simboli citati da cercare nel codice: riga, testo scritto, nome.
    symbols: Vec<(usize, String, String)>,
}

/// Peso dei file citati già letti, con data e dimensione di allora.
type Weights = Arc<Mutex<HashMap<PathBuf, ((Option<SystemTime>, u64), u64)>>>;

enum SymbolState {
    Searching { handle: SearchHandle, hits: usize, in_code: bool },
    Done(bool),
}

#[derive(Default)]
pub(super) struct PromptInstructionsState {
    running: bool,
    inbox: Arc<Mutex<Option<(Key, Checked)>>>,
    done: Option<(Key, Checked)>,
    weights: Weights,
    symbols: HashMap<String, SymbolState>,
    /// File, workspace e stato dell'indice per cui valgono le ricerche.
    searched: Option<(PathBuf, PathBuf, bool)>,
}

/// Fatti del workspace per il controllo: nel dubbio «esiste».
struct Workspace<'a> {
    root: &'a Path,
    /// Cartella del file di istruzioni.
    dir: &'a Path,
    /// File dell'indice; `None` finché non è pronto e completo.
    files: Option<&'a [String]>,
    weights: &'a Weights,
}

impl Workspace<'_> {
    fn on_disk(&self, path: &str) -> Option<PathBuf> {
        [self.root, self.dir].iter().map(|d| d.join(path)).find(|p| p.exists())
    }
}

impl Facts for Workspace<'_> {
    fn path_exists(&self, path: &str) -> bool {
        let Some(files) = self.files else { return true };
        if self.on_disk(path).is_some() {
            return true;
        }
        // Un nome senza cartelle può indicare un file dell'utente; una prima cartella che non c'è
        // indica un percorso fuori dal repository.
        let Some((first, _)) = path.split_once('/') else { return true };
        if self.on_disk(first).is_none() {
            return true;
        }
        let tail = format!("/{path}");
        files.iter().any(|f| f == path || f.ends_with(&tail))
    }

    fn file_tokens(&self, path: &str) -> Option<u64> {
        let ext = path.rsplit_once('.')?.1.to_ascii_lowercase();
        if !matches!(ext.as_str(), "md" | "txt" | "rst" | "adoc") {
            return None;
        }
        let full = self.on_disk(path)?;
        let meta = std::fs::metadata(&full).ok().filter(|m| m.is_file())?;
        let stamp = (meta.modified().ok(), meta.len());
        let mut cache = self.weights.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((s, tokens)) = cache.get(&full)
            && *s == stamp
        {
            return Some(*tokens);
        }
        let by_bytes = || meta.len().saturating_mul(100).div_ceil(rules::MARKDOWN_CHARS_PER_TOKEN_HUNDREDTHS);
        let tokens = if meta.len() > MAX_WEIGHED_BYTES {
            by_bytes()
        } else {
            std::fs::read_to_string(&full).map_or_else(|_| by_bytes(), |t| rules::estimate_tokens(&t))
        };
        cache.insert(full, (stamp, tokens));
        Some(tokens)
    }

    fn symbol_exists(&self, _name: &str) -> bool {
        // Con l'indice pronto ogni simbolo citato è un candidato, verificato poi con la ricerca.
        self.files.is_none()
    }
}

/// La riga presenta un esempio: ciò che cita non deve esistere.
fn is_example(line: &str, section: &str) -> bool {
    let line = line.to_lowercase();
    let section = section.to_lowercase();
    ["per esempio", "ad esempio", "es. ", "(es.", "e.g.", "for example"].iter().any(|m| line.contains(m))
        || section.starts_with("esempi")
        || section.starts_with("example")
}

fn item(
    line: usize,
    find: Option<String>,
    title: &str,
    message: String,
    severity: Level,
    family: Family,
) -> Item {
    Item { line, find, title: title.to_string(), message, severity, family }
}

fn section_name(title: &str, l: Lang) -> String {
    if title.is_empty() { t(l, "introduzione").to_string() } else { title.to_string() }
}

/// Riga abbreviata; se `other` (la riga corrispondente dall'altra parte) ha lo stesso inizio,
/// parte da dove le due cominciano a differire.
fn excerpt(line: &str, other: Option<&str>) -> String {
    let same = other.map_or(0, |o| line.chars().zip(o.chars()).take_while(|(a, b)| a == b).count());
    let chars: Vec<char> = line.chars().collect();
    let mut start = 0;
    if same > LINE_CHARS / 2 {
        // Qualche parola di contesto prima della differenza, senza spezzarla.
        let from = same.saturating_sub(20);
        start = chars[from..same].iter().position(|c| *c == ' ').map_or(from, |i| from + i + 1);
    }
    let mut out: String = chars[start..].iter().take(LINE_CHARS).collect();
    if start > 0 {
        out.insert(0, '…');
    }
    if chars.len() > start + LINE_CHARS {
        out.push('…');
    }
    out
}

/// Prima riga non vuota aggiunta (`added`) o tolta in un diff, abbreviata.
fn first_changed(diff: &[DiffOp], added: bool) -> Option<String> {
    fn pick(diff: &[DiffOp], added: bool) -> Option<&str> {
        diff.iter().find_map(|op| {
            let line = match op {
                DiffOp::Added(l) if added => l,
                DiffOp::Removed(l) if !added => l,
                _ => return None,
            };
            Some(line.trim()).filter(|l| !l.is_empty())
        })
    }
    pick(diff, added).map(|line| excerpt(line, pick(diff, !added)))
}

/// Note sulle differenze fra il file aperto e una sua copia.
fn copy_items(name: &str, text: &str, sections: &[Section], other: &str, other_text: &str, l: Lang) -> Vec<Item> {
    let cmp = rules::compare_copies(name, text, other, other_text);
    let title = t(l, "Copia diversa");
    let mut out = Vec::new();
    let mut used = vec![false; sections.len()];
    for diff in &cmp.sections {
        // Sezioni del file aperto nello stesso ordine del confronto.
        let line = match diff.kind {
            SectionDiffKind::OnlyRight => 0,
            _ => sections
                .iter()
                .enumerate()
                .find(|(i, s)| !used[*i] && s.title == diff.title)
                .map_or(0, |(i, s)| {
                    used[i] = true;
                    s.line
                }),
        };
        let section = section_name(&diff.title, l);
        let message = match &diff.kind {
            SectionDiffKind::Equal => continue,
            SectionDiffKind::OnlyLeft => fill_lang(l, "{} non ha la sezione «{}»", &[other, &section]),
            SectionDiffKind::OnlyRight => fill_lang(l, "{} ha la sezione «{}», che qui manca", &[other, &section]),
            SectionDiffKind::Changed { diff } => {
                let mut m = fill_lang(l, "«{}» diverge da {}", &[&section, other]);
                if let Some(line) = first_changed(diff, true) {
                    m.push_str(&fill_lang(l, "; {} ha in più: «{}»", &[other, &line]));
                }
                if let Some(line) = first_changed(diff, false) {
                    m.push_str(&fill_lang(l, "; qui in più: «{}»", &[&line]));
                }
                m
            }
        };
        let severity = match diff.kind {
            SectionDiffKind::Changed { .. } => Level::Suggestion,
            _ => Level::Warning,
        };
        out.push(item(line, None, title, message, severity, Family::CopiaIstruzioni));
    }
    out
}

/// Controllo di `text`, il file `path`. Fuori dal workspace `root` (memorie e istruzioni nella
/// cartella dell'utente) ci sono solo i pesi: nessun altro file si legge.
fn check(path: &Path, root: &Path, text: &str, files: Option<&[String]>, weights: &Weights, user: Option<&Path>, l: Lang) -> Checked {
    let sections = rules::split_sections(text);
    let mut out = Checked::default();
    let total: u64 = sections.iter().map(|s| s.tokens).sum();
    out.weights.push(item(
        0,
        None,
        t(l, "Peso"),
        fill_lang(l, "tutto il file: circa {} token", &[&total.to_string()]),
        Level::Info,
        Family::PesoIstruzioni,
    ));
    for s in &sections {
        let share = (s.tokens * 100).checked_div(total).unwrap_or(0);
        let message = fill_lang(l, "«{}»: {} token ({}%)", &[&section_name(&s.title, l), &s.tokens.to_string(), &share.to_string()]);
        out.weights.push(item(s.line, None, t(l, "Peso"), message, Level::Info, Family::PesoIstruzioni));
    }
    let in_user_dir = user.is_some_and(|u| relative(&u.join(".claude"), path).is_some());
    let Some(rel) = relative(root, path).filter(|_| !in_user_dir) else { return out };

    if files.is_none() {
        let message = t(l, "l'indice non è ancora pronto: file e simboli citati non sono controllati").to_string();
        out.problems.push(item(0, None, t(l, "Riferimenti"), message, Level::Info, Family::RiferimentiIstruzioni));
    }
    for other in rules::copy_paths(&rel) {
        if let Some(other_text) = read_instruction_file(&root.join(&other)) {
            out.problems.extend(copy_items(&rel, text, &sections, &other, &other_text, l));
        }
    }
    let dir = path.parent().unwrap_or(root);
    let facts = Workspace { root, dir, files, weights };
    let report = rules::analyze(text, &facts);
    let lines: Vec<&str> = text.lines().collect();
    for d in &report.dead_refs {
        if is_example(lines.get(d.line).copied().unwrap_or(""), &d.section) {
            continue;
        }
        match d.kind {
            ReferenceKind::File => {
                let message = fill_lang(l, "«{}» non esiste nel workspace: aggiorna o togli il riferimento", &[&d.name]);
                out.problems.push(item(
                    d.line,
                    Some(d.text.clone()),
                    t(l, "Riferimento morto"),
                    message,
                    Level::Warning,
                    Family::FileRiferimento,
                ));
            }
            ReferenceKind::Symbol => out.symbols.push((d.line, d.text.clone(), d.name.clone())),
        }
    }
    let mut seen: Vec<&str> = Vec::new();
    for big in &report.large_refs {
        if seen.contains(&big.path.as_str()) || relative(root, path).as_deref() == Some(big.path.as_str()) {
            continue;
        }
        seen.push(&big.path);
        let message = fill_lang(
            l,
            "{} pesa circa {} token: indica la sezione (`{}#titolo`) invece del file intero",
            &[&big.path, &big.tokens.to_string(), &big.path],
        );
        out.problems.push(item(
            big.line,
            Some(big.path.clone()),
            t(l, "File grande"),
            message,
            Level::Suggestion,
            Family::FileGrande,
        ));
    }
    let claude = path.file_name().and_then(|n| n.to_str()).is_some_and(|n| matches!(n, "CLAUDE.md" | "CLAUDE.local.md"));
    if claude {
        for r in &report.rule_suggestions {
            let message = fill_lang(l, "«{}» riguarda solo alcuni file: spostala in `{}` con `paths: {}`", &[&r.section, &r.target, &r.paths]);
            out.problems.push(item(
                r.line,
                None,
                t(l, "Regola a percorsi"),
                message,
                Level::Suggestion,
                Family::RegolaPercorsi,
            ));
        }
    }
    out
}

/// Intervallo in byte della riga `line` di `text`, o di `find` al suo interno.
fn range_of(text: &str, line: usize, find: Option<&str>) -> std::ops::Range<usize> {
    let mut start = 0;
    for (i, l) in text.split('\n').enumerate() {
        if i == line {
            let l = l.trim_end_matches('\r');
            return match find.and_then(|f| l.find(f).map(|at| (at, f.len()))) {
                Some((at, len)) => start + at..start + at + len,
                None => start..start + l.len(),
            };
        }
        start += l.len() + 1;
    }
    0..0
}

/// Analisi della finestra per un file di istruzioni: il «Dopo» è il testo stesso (segreti noti
/// oscurati), le note sono quelle del controllo.
fn to_analysis(text: &str, checked: Option<&Checked>, missing: &dyn Fn(&str) -> bool, secrets: &KnownSecrets, l: Lang) -> PromptAnalysis {
    let mut items: Vec<Item> = Vec::new();
    if let Some(c) = checked {
        items.extend(c.problems.iter().cloned());
        for (line, written, name) in c.symbols.iter().filter(|(_, _, n)| missing(n)) {
            let message = fill_lang(l, "`{}` non si trova nel codice: aggiorna o togli il riferimento", &[name]);
            items.push(item(
                *line,
                Some(written.clone()),
                t(l, "Riferimento morto"),
                message,
                Level::Warning,
                Family::FileRiferimento,
            ));
        }
        items.extend(c.weights.iter().cloned());
    }
    let notes = items
        .into_iter()
        .map(|i| PromptNote {
            range: range_of(text, i.line, i.find.as_deref()),
            title: i.title,
            message: secrets.obscure(&i.message).text,
            severity: match i.severity {
                Level::Info => NoteSeverity::Info,
                Level::Suggestion => NoteSeverity::Suggestion,
                Level::Warning => NoteSeverity::Warning,
            },
            family: i.family,
            action: None,
            secondary_action: None,
            choices: Vec::new(),
            files: Vec::new(),
        })
        .collect();
    let obscured = secrets.obscure(text);
    let tokens = rules::estimate_tokens(text);
    let transforms = if obscured.text == text {
        Vec::new()
    } else {
        let label = t(l, "segreti noti oscurati").to_string();
        vec![PromptTransform { id: FIXED_TRANSFORM, label, saving_pct: None, undone: false, block: None }]
    };
    PromptAnalysis {
        tokens_before: tokens,
        tokens_after: tokens,
        after: obscured.text,
        notes,
        mentions: Vec::new(),
        transforms,
        rules: Vec::new(),
        contrasts: Vec::new(),
        checks: Vec::new(),
        cost: None,
    }
}

fn hash(text: &str) -> u64 {
    let mut h = DefaultHasher::new();
    text.hash(&mut h);
    h.finish()
}

impl App {
    /// Un file di istruzioni troppo grande non si collega alla finestra.
    pub(super) fn prompt_instructions_too_big(&mut self, path: &Path) -> bool {
        let big = rules::is_instruction_path(path) && std::fs::metadata(path).is_ok_and(|m| m.len() > MAX_BYTES);
        if big {
            self.status_msg = fill("«{}» è troppo grande per Prompt Cleaner", &[&path.display().to_string()]);
        }
        big
    }

    fn prompt_instructions_target(&self) -> Option<(PathBuf, PathBuf)> {
        let path = self.prompt_file_path().filter(|p| rules::is_instruction_path(p))?.to_path_buf();
        let root = self.tabs.get(self.active).map(|t| PathBuf::from(&t.cwd)).unwrap_or_default();
        Some((path, root))
    }

    /// Indice pronto e completo, con la sua fotografia.
    fn prompt_instructions_index(&self, root: &Path) -> Option<Arc<Snapshot>> {
        self.idx.registry.snapshot(root).filter(|s| s.state == IndexState::Ready && !s.loading)
    }

    /// Analisi del file di istruzioni collegato; `None` se la finestra non ne ha uno.
    pub(super) fn prompt_instructions_analysis(&mut self, text: &str) -> Option<PromptAnalysis> {
        let (path, root) = self.prompt_instructions_target()?;
        // Variabili e branch non riguardano un file di istruzioni.
        self.prompt_vars_values("");
        self.prompt_instructions_poll();
        let snapshot = self.prompt_instructions_index(&root);
        let key = Key { path, root, text: hash(text), indexed: snapshot.is_some() };
        let state = &mut self.prompt.instructions;
        let searched = (key.path.clone(), key.root.clone(), key.indexed);
        if state.searched.as_ref() != Some(&searched) {
            state.symbols.clear();
            state.searched = Some(searched);
        }
        if !state.running && state.done.as_ref().is_none_or(|(k, _)| *k != key) {
            let (job, text, weights, inbox) = (key.clone(), text.to_string(), state.weights.clone(), state.inbox.clone());
            let (waker, l) = (self.win.waker(), lang());
            let spawned = std::thread::Builder::new().name("prompt-istruzioni".into()).spawn(move || {
                let files = snapshot.map(|s| index::workspace_files(&s));
                let user = std::env::var_os("USERPROFILE").map(PathBuf::from);
                let found = check(&job.path, &job.root, &text, files.as_deref(), &weights, user.as_deref(), l);
                *inbox.lock().unwrap_or_else(|e| e.into_inner()) = Some((job, found));
                waker.wake(Wake::Usage);
            });
            state.running = spawned.is_ok();
        }
        // Vale l'ultimo controllo dello stesso testo, anche mentre si rifà con l'indice.
        let current = state.done.as_ref().filter(|(k, _)| k.path == key.path && k.root == key.root && k.text == key.text);
        let names: Vec<String> = current.map(|(_, c)| c.symbols.iter().map(|s| s.2.clone()).collect()).unwrap_or_default();
        for name in names.into_iter().take(MAX_SYMBOLS) {
            if state.symbols.contains_key(&name) {
                continue;
            }
            let handle = self.idx.registry.search(SearchRequest {
                root: key.root.clone(),
                query: name.clone(),
                opts: SearchOpts { whole_word: true, case_sensitive: true, regex: false },
                filter: String::new(),
                unsaved: Vec::new(),
                max_hits: MAX_HITS,
            });
            state.symbols.insert(name, SymbolState::Searching { handle, hits: 0, in_code: false });
        }
        let secrets = self.prompt_known_secrets();
        let state = &self.prompt.instructions;
        let current = state.done.as_ref().filter(|(k, _)| k.path == key.path && k.root == key.root && k.text == key.text);
        let missing = |name: &str| matches!(state.symbols.get(name), Some(SymbolState::Done(false)));
        Some(to_analysis(text, current.map(|c| &c.1), &missing, &secrets, lang()))
    }

    /// Ritira il controllo del thread e le ricerche; vero se qualcosa è finito.
    fn prompt_instructions_poll(&mut self) -> bool {
        let state = &mut self.prompt.instructions;
        let mut news = false;
        if let Some(done) = state.inbox.lock().unwrap_or_else(|e| e.into_inner()).take() {
            state.done = Some(done);
            state.running = false;
            news = true;
        }
        for s in state.symbols.values_mut() {
            let SymbolState::Searching { handle, hits, in_code } = s else { continue };
            let batch = handle.take();
            *hits += batch.found.len();
            *in_code |= batch.found.iter().any(|f| match &f.hit.origin {
                Origin::Disk(rel) => !rel.to_ascii_lowercase().ends_with(".md"),
                Origin::Unsaved(_) => true,
            });
            if batch.done {
                let exists = *in_code || *hits >= MAX_HITS || batch.error.is_some();
                *s = SymbolState::Done(exists);
                news = true;
            }
        }
        news
    }

    /// Le note del file di istruzioni vanno rifatte: esito arrivato, o indice diventato pronto.
    pub(super) fn prompt_instructions_news(&mut self) -> bool {
        let Some((path, root)) = self.prompt_instructions_target() else { return false };
        let ready = self.prompt_instructions_index(&root).is_some();
        let state = &self.prompt.instructions;
        let became_ready = ready && !state.running && state.done.as_ref().is_some_and(|(k, _)| k.path == path && !k.indexed);
        self.prompt_instructions_poll() || became_ready
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("spritzer-istruzioni-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("src")).unwrap();
        std::fs::create_dir_all(d.join("docs")).unwrap();
        d
    }

    fn put(root: &Path, rel: &str, body: &str) {
        let p = root.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, body).unwrap();
    }

    fn run(root: &Path, rel: &str, text: &str, files: Option<&[&str]>) -> Checked {
        let files: Option<Vec<String>> = files.map(|f| f.iter().map(|s| s.to_string()).collect());
        check(&root.join(rel), root, text, files.as_deref(), &Weights::default(), None, Lang::It)
    }

    fn messages(c: &Checked) -> Vec<&str> {
        c.problems.iter().map(|i| i.message.as_str()).collect()
    }

    #[test]
    fn a_missing_section_and_an_extra_line_in_the_copy_are_reported() {
        let root = temp("copie");
        let claude = "## Feature\nx\n\n## Implementazione con subagenti\ny\n\n## Documentazione\n- a\n";
        put(&root, "AGENTS.md", "## Feature\r\nx\r\n\r\n## Documentazione\r\n- a\r\n- nota su sccache\r\n");
        let c = run(&root, "CLAUDE.md", claude, Some(&[]));
        assert_eq!(
            messages(&c),
            [
                "AGENTS.md non ha la sezione «Implementazione con subagenti»",
                "«Documentazione» diverge da AGENTS.md; AGENTS.md ha in più: «- nota su sccache»",
            ]
        );
        assert_eq!(c.problems[0].line, 3);
        assert_eq!(c.weights.len(), 4);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_long_changed_line_is_quoted_from_where_it_differs() {
        let common = "- Ambiente di sviluppo: `dev.ps1` (PATH, Zig, `CARGO_TARGET_DIR` fuori da OneDrive";
        let added = format!("{common} uno per worktree, sccache con cache condivisa)");
        let quoted = excerpt(&added, Some(&format!("{common}, uno per worktree)")));
        assert!(quoted.starts_with('…') && quoted.contains("sccache"), "{quoted}");
        assert_eq!(excerpt("- nota", Some("- altro")), "- nota");
        assert_eq!(excerpt(&"é".repeat(200), None).chars().count(), LINE_CHARS + 1);
    }

    #[test]
    fn dead_references_are_reported_only_without_doubt() {
        let root = temp("morti");
        put(&root, "src/nuovo.rs", "");
        let text = "Vedi `src/vecchio.rs`, `src/nuovo.rs`, `altrove/x.rs`, `config.toml` e `feature/<n>`.\nPer esempio `src/finto.rs`.\n";
        let files: &[&str] = &["src/nuovo.rs"];
        let c = run(&root, "CLAUDE.md", text, Some(files));
        assert_eq!(messages(&c), ["«src/vecchio.rs» non esiste nel workspace: aggiorna o togli il riferimento"]);
        assert_eq!(&text[range_of(text, 0, c.problems[0].find.as_deref())], "src/vecchio.rs");
        // Indice non pronto: nessun riferimento né simbolo segnalato.
        let c = run(&root, "CLAUDE.md", "`src/vecchio.rs` e `is_file_locked`", None);
        assert_eq!(c.problems.len(), 1);
        assert_eq!(c.problems[0].severity, Level::Info);
        assert!(c.symbols.is_empty());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn large_files_and_path_rules_are_proposed() {
        let root = temp("grandi");
        put(&root, "docs/ARCHITETTURA.md", &"a".repeat(30_000));
        put(&root, "src/a.rs", "");
        let text = "## Contesto\nleggi sempre docs/ARCHITETTURA.md\n## Rust\nI file `.rs` usano 4 spazi.\n";
        let c = run(&root, "CLAUDE.md", text, Some(&["src/a.rs", "docs/ARCHITETTURA.md"]));
        let all = messages(&c);
        assert_eq!(all.len(), 2, "{all:?}");
        assert!(all[0].contains("docs/ARCHITETTURA.md pesa circa 13825 token"), "{}", all[0]);
        assert!(all[1].contains(".claude/rules/rust.md") && all[1].contains("src/**/*.rs"), "{}", all[1]);
        // AGENTS.md non ha le regole di `.claude/rules/`.
        let c = run(&root, "AGENTS.md", text, Some(&["src/a.rs"]));
        assert!(!messages(&c).iter().any(|m| m.contains(".claude/rules")));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn outside_the_workspace_only_weights() {
        let root = temp("fuori");
        let other = temp("fuori-utente");
        put(&other, ".claude/CLAUDE.md", "");
        let text = "## A\n`src/vecchio.rs`\n";
        let path = other.join(".claude").join("CLAUDE.md");
        let c = check(&path, &root, text, Some(&[]), &Weights::default(), Some(&other), Lang::It);
        assert!(c.problems.is_empty() && c.symbols.is_empty());
        assert_eq!(c.weights.len(), 2);
        // Anche quando la cartella dell'utente è il workspace.
        let c = check(&path, &other, text, Some(&[]), &Weights::default(), Some(&other), Lang::It);
        assert!(c.problems.is_empty());
        let _ = std::fs::remove_dir_all(&root);
        let _ = std::fs::remove_dir_all(&other);
    }

    #[test]
    fn missing_symbols_become_notes_and_secrets_are_hidden() {
        let root = temp("simboli");
        let text = "Usa `is_file_locked` e `read_instruction_file`; la password è estate2024.\n";
        let c = run(&root, "CLAUDE.md", text, Some(&[]));
        assert_eq!(c.symbols.len(), 2);
        let mut secrets = KnownSecrets::new();
        secrets.push("DB_PASSWORD", "estate2024");
        let a = to_analysis(text, Some(&c), &|n| n == "is_file_locked", &secrets, Lang::It);
        let dead: Vec<&PromptNote> = a.notes.iter().filter(|n| n.title == "Riferimento morto").collect();
        assert_eq!(dead.len(), 1);
        assert_eq!(&text[dead[0].range.clone()], "is_file_locked");
        assert!(!a.after.contains("estate2024"));
        assert_eq!(a.transforms.len(), 1);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn repository_claude_md_flags_missing_subagents_section_in_agents_md() {
        let root = temp("repo-reale");
        let claude = include_str!("../../../CLAUDE.md");
        let agents = include_str!("../../../AGENTS.md");
        put(&root, "CLAUDE.md", claude);
        put(&root, "AGENTS.md", agents);
        let c = run(&root, "CLAUDE.md", claude, Some(&[]));
        let all = messages(&c);
        assert!(
            all.iter().any(|m| m.contains("AGENTS.md non ha la sezione «Implementazione con subagenti»")),
            "{all:?}"
        );
        assert!(
            all.iter().any(|m| m.contains("«Documentazione» diverge da AGENTS.md") && m.contains("sccache")),
            "{all:?}"
        );
        assert!(!all.iter().any(|m| m.contains(".claude/rules")), "{all:?}");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn notes_carry_instruction_families_grouped_by_severity() {
        let mut checked = Checked::default();
        checked.problems.push(item(
            0,
            None,
            t(Lang::It, "Copia diversa"),
            "manca una sezione".into(),
            Level::Warning,
            Family::CopiaIstruzioni,
        ));
        checked.problems.push(item(
            1,
            None,
            t(Lang::It, "File grande"),
            "pesa troppo".into(),
            Level::Suggestion,
            Family::FileGrande,
        ));
        checked.weights.push(item(
            0,
            None,
            t(Lang::It, "Peso"),
            "tutto il file: circa 10 token".into(),
            Level::Info,
            Family::PesoIstruzioni,
        ));
        let analysis = to_analysis("x\ny\n", Some(&checked), &|_| false, &KnownSecrets::new(), Lang::It);
        use crate::entity::prompt::review::Group;
        assert_eq!(analysis.notes[0].family, Family::CopiaIstruzioni);
        assert_eq!(analysis.notes[0].review_meta().group(), Group::Decide);
        assert_eq!(analysis.notes[1].family, Family::FileGrande);
        assert_eq!(analysis.notes[1].review_meta().group(), Group::Advice);
        assert_eq!(analysis.notes[2].family, Family::PesoIstruzioni);
        assert_eq!(analysis.notes[2].review_meta().group(), Group::Info);
    }

    #[test]
    fn reading_is_bounded() {
        let root = temp("limite");
        put(&root, "CLAUDE.md", "\u{feff}a\r\nb");
        assert_eq!(read_instruction_file(&root.join("CLAUDE.md")).as_deref(), Some("a\nb"));
        put(&root, "grande.md", &"a".repeat(MAX_BYTES as usize + 1));
        assert_eq!(read_instruction_file(&root.join("grande.md")), None);
        assert_eq!(read_instruction_file(&root.join("manca.md")), None);
        let _ = std::fs::remove_dir_all(&root);
    }
}
