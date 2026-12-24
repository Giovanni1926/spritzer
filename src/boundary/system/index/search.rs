//! Ricerca parallela interrompibile (piano §5.B.2 e §5.C): candidati da `entity::index::plan`,
//! verifica esatta con `entity::text::search::Searcher` su thread a priorità di CPU bassa (il
//! thread della UI passa sempre avanti: in *dumb mode* una ricerca legge e verifica tutti i file),
//! buffer riusato da 64 KB per thread, binari e file oltre `MAX_FILE_BYTES` saltati, prefiltro sul
//! file intero; query su più righe (snippet) cercate come blocco nel testo intero, con `\r\n`
//! uguale a `\n` (`Searcher::find_blocks`, un `Found` per blocco con `Hit::block_end`);
//! documenti non salvati cercati in memoria al posto del disco, risultati a lotti
//! ogni ~100 ms con `Wake::Search` (ognuno ridisegna la finestra). In *dumb mode* i candidati
//! sono tutti i file della scoperta.
//!
//! Ogni ricerca ha un thread `index-search` che sceglie i candidati (apre il `.spx` lì, mai sul
//! thread della UI), verifica i documenti non salvati e poi distribuisce i file su worker con un
//! contatore atomico. L'annullamento (`SearchHandle::cancel` o distruzione della maniglia) si
//! controlla a ogni file.
//!
//! Regola dei candidati con l'indice: `(risposta del .spx \ stale) ∪ overlay ∪ non salvati`, e i
//! file aperti non salvati non si leggono mai dal disco. Se il `.spx` non risponde (illeggibile,
//! riscritto nel frattempo) si ripiega sulla scansione diretta: il risultato resta esatto.
//!
//! Ondata 2, agente 2d.

use super::{discover, file_io_priority, store, Found, Progress, Published, SearchHandle, Slot, SearchRequest, SymbolQuery, SymbolRequest};
use crate::boundary::platform::os::{set_file_io_priority, set_low_priority};
use crate::control::input::{Wake, Waker};
use crate::entity::config::IndexSpeed;
use crate::entity::index::plan::{self, Candidates, Lookup};
use crate::entity::prompt::resolve::typo_distance;
use crate::entity::index::spx::{SpxError, SpxReader};
use crate::entity::index::{facts, symbols, FileId, Hit, Origin, SearchOpts, UnsavedDoc, CTX_CODE, CTX_DEF, MAX_FILE_BYTES};
use crate::entity::text::search::Searcher;
use crate::entity::text::syntax::Lang;
use std::borrow::Cow;
use std::collections::HashSet;
use std::io::{Read, Seek};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Intervallo minimo fra due `Wake::Search`.
const WAKE_GAP: Duration = Duration::from_millis(100);
/// Lunghezza massima di `Hit::line_text` (byte).
const PREVIEW: usize = 400;
/// Buffer di lettura iniziale per worker.
const READ_BUF: usize = 64 * 1024;

// ---------------------------------------------------------------------------------------------
// Avanzamento condiviso fra i worker
// ---------------------------------------------------------------------------------------------

struct Ctx {
    cancel: Arc<AtomicBool>,
    progress: Arc<Mutex<Progress>>,
    waker: Waker,
    /// Tetto raggiunto.
    full: AtomicBool,
    max_hits: usize,
    hits: AtomicUsize,
    /// Risultati o contatori nuovi non ancora segnalati.
    pending: AtomicBool,
    last_wake: Mutex<Instant>,
}

impl Ctx {
    fn stopped(&self) -> bool {
        self.cancel.load(Ordering::Relaxed) || self.full.load(Ordering::Relaxed)
    }

    fn remaining(&self) -> usize {
        self.max_hits.saturating_sub(self.hits.load(Ordering::Relaxed))
    }

    fn begin(&self, total: u32, dumb: bool) {
        let mut p = self.progress.lock().unwrap();
        p.batch.total = total;
        p.batch.dumb = dumb;
        drop(p);
        self.pending.store(true, Ordering::Relaxed);
        self.maybe_wake();
    }

    /// Un file verificato con i suoi risultati.
    fn add(&self, mut found: Vec<Found>) {
        let mut p = self.progress.lock().unwrap();
        let room = self.max_hits.saturating_sub(self.hits.load(Ordering::Relaxed));
        if found.len() >= room {
            found.truncate(room);
            self.full.store(true, Ordering::Relaxed);
        }
        self.hits.fetch_add(found.len(), Ordering::Relaxed);
        p.batch.found.extend(found);
        p.batch.scanned += 1;
        drop(p);
        self.pending.store(true, Ordering::Relaxed);
        self.maybe_wake();
    }

    fn maybe_wake(&self) {
        if !self.pending.load(Ordering::Relaxed) {
            return;
        }
        let Ok(mut last) = self.last_wake.try_lock() else { return };
        if last.elapsed() < WAKE_GAP {
            return;
        }
        *last = Instant::now();
        self.pending.store(false, Ordering::Relaxed);
        drop(last);
        self.waker.wake(Wake::Search);
    }

    fn finish(&self, error: Option<String>) {
        let mut p = self.progress.lock().unwrap();
        p.batch.done = true;
        if error.is_some() {
            p.batch.error = error;
        }
        drop(p);
        self.waker.wake(Wake::Search);
    }
}

impl Drop for Ctx {
    /// Ricerca finita senza `finish` (panico nel lavoro, thread mai partito): la UI non resta
    /// ad aspettare.
    fn drop(&mut self) {
        let mut p = self.progress.lock().unwrap_or_else(|e| e.into_inner());
        if !p.batch.done {
            p.batch.done = true;
            p.batch.error = Some("ricerca interrotta".into());
            drop(p);
            self.waker.wake(Wake::Search);
        }
    }
}

/// Lavoro di ricerca da avviare su un thread suo.
pub(super) type Job = Box<dyn FnOnce() + Send>;

/// Thread che avvia i thread delle ricerche: `search`/`symbols` sul thread della UI mandano solo
/// un messaggio (creare un thread può costare millisecondi sotto carico).
pub(super) fn dispatcher() -> Option<Sender<Job>> {
    let (tx, rx) = mpsc::channel::<Job>();
    std::thread::Builder::new()
        .name("index-search-pool".into())
        .spawn(move || {
            for job in rx {
                // Se il thread non parte il lavoro si distrugge e `Ctx::drop` chiude la ricerca.
                let _ = std::thread::Builder::new().name("index-search".into()).spawn(move || {
                    set_low_priority(true);
                    job();
                });
            }
        })
        .ok()?;
    Some(tx)
}

/// Maniglia e contesto di una ricerca nuova; `job` gira su un thread a parte avviato da `pool`
/// (o direttamente, se il pool non c'è).
fn launch(waker: Waker, max_hits: usize, pool: Option<&Sender<Job>>, job: impl FnOnce(&Ctx) + Send + 'static) -> SearchHandle {
    let cancel = Arc::new(AtomicBool::new(false));
    let progress = Arc::new(Mutex::new(Progress::default()));
    let ctx = Ctx {
        cancel: cancel.clone(),
        progress: progress.clone(),
        waker,
        full: AtomicBool::new(max_hits == 0),
        max_hits,
        hits: AtomicUsize::new(0),
        pending: AtomicBool::new(false),
        last_wake: Mutex::new(Instant::now() - WAKE_GAP),
    };
    let run: Job = Box::new(move || job(&ctx));
    let run = match pool {
        Some(tx) => tx.send(run).err().map(|e| e.0),
        None => Some(run),
    };
    if let Some(run) = run {
        let _ = std::thread::Builder::new().name("index-search".into()).spawn(move || {
            set_low_priority(true);
            run();
        });
    }
    SearchHandle { cancel, progress }
}

// ---------------------------------------------------------------------------------------------
// Candidati
// ---------------------------------------------------------------------------------------------

/// File su disco da verificare.
#[derive(Clone, Debug)]
pub(super) struct Cand {
    pub(super) rel: String,
    pub(super) lang: Lang,
}

/// Risposta dell'indice per una richiesta.
pub(super) enum Pick {
    /// Nessun filtro utile: tutti i file.
    All,
    /// Questi file della base.
    Ids(Vec<FileId>),
}

type Reader = SpxReader<std::io::BufReader<std::fs::File>>;

/// `plan::Lookup` sopra il lettore del `.spx`: il primo errore si ricorda e la ricerca ripiega
/// sulla scansione diretta.
pub(super) struct SpxLookup<'a, R: Read + Seek> {
    pub(super) r: &'a mut SpxReader<R>,
    pub(super) err: Option<SpxError>,
}

impl<R: Read + Seek> Lookup for SpxLookup<'_, R> {
    fn file_count(&self) -> u32 {
        self.r.files().len() as u32
    }

    fn trigram(&mut self, tri: u32) -> Option<Vec<u32>> {
        self.r.trigram(tri).unwrap_or_else(|e| {
            self.err = Some(e);
            None
        })
    }
}

/// File da verificare e se la scelta è in *dumb mode*. Con un indice usabile chiede a `pick`;
/// altrimenti (o se l'indice non risponde) tutti i file noti, o una scoperta propria se
/// l'elenco pubblicato non è completo (o la cartella non è un workspace aperto).
pub(super) fn gather(
    root: &Path,
    pubd: Option<&Published>,
    cancel: &AtomicBool,
    pick: &mut dyn FnMut(&mut Reader) -> Result<Pick, SpxError>,
) -> (Vec<Cand>, bool) {
    let cand = |e: crate::entity::index::FileRef| Cand { rel: e.path.to_string(), lang: e.lang };
    let mut out: Vec<Cand> = Vec::new();
    let mut dumb = true;
    if let Some(p) = pubd
        && !p.snap.state.is_dumb()
        && let (Some(base), Some(spx)) = (&p.base, &p.spx)
        && let Ok(mut r) = store::open(spx, root)
        && r.files() == &**base
    {
        match pick(&mut r) {
            Ok(Pick::Ids(ids)) => {
                out.extend(ids.into_iter().filter(|id| !p.dirty.stale.contains(id)).filter_map(|id| base.get(id as usize)).map(cand));
                dumb = false;
            }
            Ok(Pick::All) => {
                out.extend(p.snap.files.iter().map(cand));
                dumb = false;
            }
            Err(_) => {}
        }
    }
    if dumb && !cancel.load(Ordering::Relaxed) {
        match pubd {
            Some(p) if p.complete => out.extend(p.snap.files.iter().map(cand)),
            _ => out.extend(discover::discover(root, cancel, &mut |_| {}).iter().map(|e| cand(e.view()))),
        }
    }
    if let Some(p) = pubd {
        out.extend(p.dirty.always.iter().map(|rel| Cand { rel: rel.clone(), lang: Lang::from_path(Path::new(rel)) }));
        if !p.dirty.deleted.is_empty() {
            out.retain(|c| !p.dirty.deleted.contains(&c.rel));
        }
    }
    // I binari per estensione non hanno testo da cercare: non si aprono (costo dell'antivirus).
    out.retain(|c| !facts::binary_ext(&c.rel));
    out.sort_by(|a, b| a.rel.as_bytes().cmp(b.rel.as_bytes()));
    out.dedup_by(|a, b| a.rel == b.rel);
    (out, dumb)
}

/// Stato pubblicato della cartella per la ricerca. Se la scoperta del registro è in corso la si
/// aspetta (annullabile) invece di ripeterla: tante ricerche durante la scoperta non devono
/// lanciare tanti `git ls-files`. Senza cartella aperta, o se il registro non sta scoprendo
/// (chiusa), `gather` fa una scoperta propria. Durante la ricarica di un indice scaricato
/// (`Snapshot::loading`, decimi di secondo) si aspetta allo stesso modo.
pub(super) fn settle(slot: Option<&Slot>, cancel: &AtomicBool) -> Option<Arc<Published>> {
    let s = slot?;
    loop {
        let p = s.get();
        let waiting = !p.complete && (p.snap.state.busy() || p.snap.loading);
        if !waiting || cancel.load(Ordering::Relaxed) || s.cancelled() {
            return Some(p);
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Percorso confrontabile senza distinguere maiuscole né separatori.
fn norm(p: &Path) -> String {
    p.to_string_lossy().replace('/', "\\").to_lowercase()
}

/// Percorso del documento relativo alla cartella (per il filtro), o il nome del file.
fn rel_of(root: &Path, doc: &UnsavedDoc) -> String {
    let (r, d) = (norm(root), norm(&doc.path));
    match d.strip_prefix(&r).and_then(|s| s.strip_prefix('\\')) {
        Some(rest) => rest.replace('\\', "/"),
        None => doc.path.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default(),
    }
}

/// Toglie i file aperti e non salvati (si cercano in memoria).
fn drop_unsaved(root: &Path, cands: &mut Vec<Cand>, unsaved: &[UnsavedDoc]) {
    if unsaved.is_empty() {
        return;
    }
    let keys: HashSet<String> = unsaved.iter().map(|d| norm(&d.path)).collect();
    cands.retain(|c| !keys.contains(&norm(&root.join(&c.rel))));
}

// ---------------------------------------------------------------------------------------------
// Filtro sui file
// ---------------------------------------------------------------------------------------------

/// Maschere del campo filtro: `*.rs`, `src/`, `test?.txt`, `!*.md` (esclude). Senza `/` una
/// maschera con jolly vale per il nome del file; con `/` per il percorso relativo. Senza jolly
/// è una cartella (prefisso) o un nome di file esatto. Maiuscole = minuscole.
#[derive(Debug, Default)]
struct Filter {
    include: Vec<String>,
    exclude: Vec<String>,
}

impl Filter {
    fn parse(s: &str) -> Filter {
        let mut f = Filter::default();
        for part in s.split([',', ';']).map(str::trim).filter(|p| !p.is_empty()) {
            let (neg, pat) = match part.strip_prefix('!') {
                Some(rest) => (true, rest.trim()),
                None => (false, part),
            };
            let pat = pat.replace('\\', "/").trim_start_matches("./").to_lowercase();
            if pat.is_empty() {
                continue;
            }
            if neg { f.exclude.push(pat) } else { f.include.push(pat) }
        }
        f
    }

    fn matches(&self, rel: &str) -> bool {
        let rel = rel.to_lowercase();
        (self.include.is_empty() || self.include.iter().any(|p| mask_matches(p, &rel)))
            && !self.exclude.iter().any(|p| mask_matches(p, &rel))
    }
}

fn mask_matches(pat: &str, rel: &str) -> bool {
    let name = rel.rsplit('/').next().unwrap_or(rel);
    if pat.contains(['*', '?']) {
        if pat.contains('/') {
            // `src/*.rs`: anche sotto le sottocartelle, purché inizi così.
            glob(pat, rel) || glob(&format!("{pat}/*"), rel)
        } else {
            glob(pat, name)
        }
    } else {
        let dir = pat.trim_end_matches('/');
        rel == dir || rel.starts_with(&format!("{dir}/")) || (!pat.ends_with('/') && name == dir)
    }
}

/// Jolly `*` (qualunque sequenza, anche `/`) e `?` (un carattere).
fn glob(pat: &str, s: &str) -> bool {
    let p: Vec<char> = pat.chars().collect();
    let t: Vec<char> = s.chars().collect();
    let (mut i, mut j) = (0, 0);
    let (mut star, mut mark) = (None, 0);
    while j < t.len() {
        if i < p.len() && (p[i] == '?' || p[i] == t[j]) {
            i += 1;
            j += 1;
        } else if i < p.len() && p[i] == '*' {
            star = Some(i);
            mark = j;
            i += 1;
        } else if let Some(si) = star {
            i = si + 1;
            mark += 1;
            j = mark;
        } else {
            return false;
        }
    }
    p[i..].iter().all(|c| *c == '*')
}

// ---------------------------------------------------------------------------------------------
// Verifica
// ---------------------------------------------------------------------------------------------

/// Sottostringa obbligatoria per scartare un file senza dividerlo in righe.
pub(super) enum Pre {
    Exact(String),
    /// ASCII già in minuscolo.
    Ascii(Vec<u8>),
}

impl Pre {
    pub(super) fn of(lit: &str, case_sensitive: bool) -> Option<Pre> {
        if lit.is_empty() {
            None
        } else if case_sensitive {
            Some(Pre::Exact(lit.to_string()))
        } else if lit.is_ascii() {
            Some(Pre::Ascii(lit.to_ascii_lowercase().into_bytes()))
        } else {
            None
        }
    }

    pub(super) fn found_in(&self, text: &str) -> bool {
        match self {
            Pre::Exact(s) => text.contains(s.as_str()),
            Pre::Ascii(n) => contains_ascii_ci(text.as_bytes(), n),
        }
    }
}

fn contains_ascii_ci(hay: &[u8], needle: &[u8]) -> bool {
    let n = needle.len();
    if n == 0 {
        return true;
    }
    if hay.len() < n {
        return false;
    }
    let (lo, up) = (needle[0], needle[0].to_ascii_uppercase());
    (0..=hay.len() - n).any(|i| (hay[i] == lo || hay[i] == up) && hay[i..i + n].eq_ignore_ascii_case(needle))
}

/// Cosa si cerca in un testo.
enum Matcher {
    Text { searcher: Searcher, pre: Option<Pre> },
    Symbol { name: String, defs: bool, pre: Option<Pre> },
}

impl Matcher {
    fn text(query: &str, opts: SearchOpts, searcher: Searcher) -> Matcher {
        let meta = |c: char| "\\.^$|?*+()[]{}".contains(c);
        let lit = if opts.regex && query.chars().any(meta) { "" } else { query };
        // Su più righe il fine riga del file può essere `\r\n`: basta la riga più lunga.
        let lit = lit.split(['\n', '\r']).max_by_key(|l| l.len()).unwrap_or("");
        Matcher::Text { searcher, pre: Pre::of(lit, opts.case_sensitive) }
    }

    fn scan(&self, text: &str, lang: Lang, origin: &Origin, limit: usize) -> Vec<Found> {
        let mut out = Vec::new();
        if limit == 0 {
            return out;
        }
        let cfg_test = if lang == Lang::Rust { facts::cfg_test_line(text) } else { None };
        match self {
            Matcher::Text { searcher, pre } => {
                if pre.as_ref().is_some_and(|p| !p.found_in(text)) {
                    return out;
                }
                if searcher.multiline() {
                    return blocks(searcher, text, origin, limit, cfg_test);
                }
                for (i, line) in text.split('\n').enumerate() {
                    let line = line.strip_suffix('\r').unwrap_or(line);
                    for (s, e) in searcher.find_in(line, limit - out.len()) {
                        out.push(found(origin, i, line, s, e, None, cfg_test));
                    }
                    if out.len() >= limit {
                        break;
                    }
                }
            }
            Matcher::Symbol { name, defs, pre } => {
                if !symbols::has_symbols(lang) || pre.as_ref().is_some_and(|p| !p.found_in(text)) {
                    return out;
                }
                let want = if *defs { CTX_DEF } else { CTX_CODE };
                let same = |n: &str| if lang == Lang::Sql { n.to_lowercase() == name.to_lowercase() } else { n == name };
                let mut lines: Option<Vec<&str>> = None;
                for t in symbols::extract(lang, text) {
                    if t.ctx & want == 0 || !same(&t.name) || (*defs && t.kind.is_none()) {
                        continue;
                    }
                    let lines = lines.get_or_insert_with(|| text.lines().collect());
                    let line = lines.get(t.line as usize).copied().unwrap_or("");
                    let s = (t.col as usize).min(line.len());
                    let e = (s + t.name.len()).min(line.len());
                    out.push(found(origin, t.line as usize, line, s, e, if *defs { t.kind } else { None }, cfg_test));
                    if out.len() >= limit {
                        break;
                    }
                }
            }
        }
        out
    }
}

fn found(
    origin: &Origin,
    line_no: usize,
    line: &str,
    s: usize,
    e: usize,
    def: Option<crate::entity::index::SymbolKind>,
    cfg_test_line: Option<u32>,
) -> Found {
    let (line_text, line_offset) = clip(line, s, e);
    Found {
        hit: Hit { origin: origin.clone(), line: line_no as u32, start: s as u32, end: e as u32, line_text, line_offset, block_end: None },
        def,
        cfg_test_line,
    }
}

/// Blocchi su più righe in `text`: un `Found` per blocco con la prima riga (evidenziata fino
/// alla fine) e la fine del blocco in `Hit::block_end`.
fn blocks(searcher: &Searcher, text: &str, origin: &Origin, limit: usize, cfg_test_line: Option<u32>) -> Vec<Found> {
    let mut out = Vec::new();
    let mut lines = text.split('\n').enumerate().peekable();
    for b in searcher.find_blocks(text, limit) {
        let first = b.line as usize;
        while lines.next_if(|(i, _)| *i < first).is_some() {}
        let line = lines.peek().map_or("", |(_, l)| l);
        let line = line.strip_suffix('\r').unwrap_or(line);
        let s = (b.start as usize).min(line.len());
        let e = if b.end_line == b.line { (b.end as usize).min(line.len()) } else { line.len() };
        let mut f = found(origin, first, line, s, e.max(s), None, cfg_test_line);
        if b.end_line != b.line {
            f.hit.block_end = Some((b.end_line, b.end));
        }
        out.push(f);
    }
    out
}

/// Riga accorciata a ~[`PREVIEW`] byte attorno all'occorrenza `s..e`, con l'inizio in byte.
fn clip(line: &str, s: usize, e: usize) -> (String, u32) {
    if line.len() <= PREVIEW {
        return (line.to_string(), 0);
    }
    let floor = |mut i: usize| {
        while i > 0 && !line.is_char_boundary(i) {
            i -= 1;
        }
        i
    };
    let ceil = |mut i: usize| {
        while i < line.len() && !line.is_char_boundary(i) {
            i += 1;
        }
        i
    };
    let mut a = floor(s.saturating_sub(PREVIEW / 3));
    let b = ceil((a + PREVIEW).max(e).min(line.len()));
    if b == line.len() && b - a < PREVIEW {
        a = floor(b.saturating_sub(PREVIEW).min(s));
    }
    (line[a..b].to_string(), a as u32)
}

/// Legge un file di testo nel buffer; `None` se troppo grande, binario o illeggibile. La
/// priorità di I/O del file aperto dipende dal profilo di velocità.
pub(super) fn read_text<'a>(path: &Path, buf: &'a mut Vec<u8>, speed: IndexSpeed) -> Option<Cow<'a, str>> {
    buf.clear();
    let f = std::fs::File::open(path).ok()?;
    if let Some(prio) = file_io_priority(speed) {
        let _ = set_file_io_priority(&f, prio);
    }
    if f.metadata().ok()?.len() > MAX_FILE_BYTES {
        return None;
    }
    f.take(MAX_FILE_BYTES + 1).read_to_end(buf).ok()?;
    if buf.len() as u64 > MAX_FILE_BYTES || facts::is_binary(buf) {
        return None;
    }
    Some(String::from_utf8_lossy(buf))
}

pub(super) fn workers(speed: IndexSpeed) -> usize {
    let cores = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4);
    speed.search_workers(cores)
}

/// Verifica: prima i documenti non salvati (in memoria), poi i file su disco in parallelo.
fn run(ctx: &Ctx, root: &Path, cands: Vec<Cand>, unsaved: Vec<UnsavedDoc>, m: &Matcher, dumb: bool, speed: IndexSpeed) {
    ctx.begin((cands.len() + unsaved.len()) as u32, dumb);
    for d in &unsaved {
        if ctx.stopped() {
            return;
        }
        ctx.add(m.scan(&d.text, d.lang, &Origin::Unsaved(d.path.clone()), ctx.remaining()));
    }
    let next = AtomicUsize::new(0);
    let n = workers(speed).min(cands.len());
    std::thread::scope(|s| {
        for _ in 0..n {
            s.spawn(|| {
                set_low_priority(true);
                let mut buf: Vec<u8> = Vec::with_capacity(READ_BUF);
                loop {
                    if ctx.stopped() {
                        return;
                    }
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    let Some(c) = cands.get(i) else { return };
                    let found = match read_text(&root.join(&c.rel), &mut buf, speed) {
                        Some(text) => m.scan(&text, c.lang, &Origin::Disk(c.rel.clone()), ctx.remaining()),
                        None => Vec::new(),
                    };
                    ctx.add(found);
                }
            });
        }
    });
}

// ---------------------------------------------------------------------------------------------
// Ingressi
// ---------------------------------------------------------------------------------------------

/// Cerca nei file.
pub(super) fn start_text(
    req: SearchRequest,
    slot: Option<Arc<Slot>>,
    waker: Waker,
    pool: Option<&Sender<Job>>,
    speed: IndexSpeed,
) -> SearchHandle {
    launch(waker, req.max_hits, pool, move |ctx| {
        let pubd = settle(slot.as_deref(), &ctx.cancel);
        if ctx.cancel.load(Ordering::Relaxed) {
            return ctx.finish(None);
        }
        let searcher = match Searcher::new(&req.query, req.opts) {
            Err(e) => return ctx.finish(Some(e)),
            Ok(None) => return ctx.finish(None),
            Ok(Some(s)) => s,
        };
        if !req.root.is_dir() && req.unsaved.is_empty() {
            return ctx.finish(Some("cartella non trovata".into()));
        }
        let plan_opts = req.opts;
        let query = req.query.clone();
        let (mut cands, dumb) = gather(&req.root, pubd.as_deref(), &ctx.cancel, &mut |r| {
            let none = HashSet::new();
            let pr = plan::Request { query: &query, opts: plan_opts, dumb: false, dirty: &none, unsaved: &none };
            let mut lk = SpxLookup { r, err: None };
            let c = plan::candidates(&pr, &mut lk);
            match (lk.err, c) {
                (Some(e), _) => Err(e),
                (None, Candidates::All { .. }) => Ok(Pick::All),
                (None, Candidates::Some(v)) => Ok(Pick::Ids(v)),
            }
        });
        let filter = Filter::parse(&req.filter);
        cands.retain(|c| filter.matches(&c.rel));
        drop_unsaved(&req.root, &mut cands, &req.unsaved);
        let unsaved: Vec<UnsavedDoc> = req.unsaved.iter().filter(|d| filter.matches(&rel_of(&req.root, d))).cloned().collect();
        let m = Matcher::text(&req.query, req.opts, searcher);
        if !ctx.cancel.load(Ordering::Relaxed) {
            run(ctx, &req.root, cands, unsaved, &m, dumb, speed);
        }
        ctx.finish(None);
    })
}

/// Definizioni o usage di un identificatore.
pub(super) fn start_symbols(
    req: SymbolRequest,
    slot: Option<Arc<Slot>>,
    waker: Waker,
    pool: Option<&Sender<Job>>,
    speed: IndexSpeed,
) -> SearchHandle {
    launch(waker, req.max_hits, pool, move |ctx| {
        let pubd = settle(slot.as_deref(), &ctx.cancel);
        if ctx.cancel.load(Ordering::Relaxed) {
            return ctx.finish(None);
        }
        let mut name = req.name.trim().to_string();
        if !plan::is_identifier(&name) {
            return ctx.finish(None);
        }
        let defs = req.what != SymbolQuery::Usages;
        let (mut cands, dumb) = gather(&req.root, pubd.as_deref(), &ctx.cancel, &mut |r| {
            if req.what == SymbolQuery::Nearest
                && let Some(near) = r.nearest_def(&|n| typo_distance(&name, n))?
            {
                name = near;
            }
            let folded = name.to_lowercase();
            let mut ids: Vec<FileId> = Vec::new();
            if defs {
                ids.extend(r.defs(&name)?.iter().map(|d| d.file));
                // SQL non distingue le maiuscole: `defs` è per nome esatto, si passa dall'IdIndex.
                let posts = r.ids(&folded)?;
                let files = r.files();
                ids.extend(
                    posts
                        .into_iter()
                        .filter(|(f, c)| c & CTX_DEF != 0 && files.get(*f as usize).is_some_and(|e| e.lang == Lang::Sql))
                        .map(|(f, _)| f),
                );
            } else {
                ids.extend(r.ids(&folded)?.into_iter().filter(|(_, c)| c & CTX_CODE != 0).map(|(f, _)| f));
            }
            ids.sort_unstable();
            ids.dedup();
            Ok(Pick::Ids(ids))
        });
        cands.retain(|c| symbols::has_symbols(c.lang));
        drop_unsaved(&req.root, &mut cands, &req.unsaved);
        let unsaved: Vec<UnsavedDoc> = req.unsaved.iter().filter(|d| symbols::has_symbols(d.lang)).cloned().collect();
        let m = Matcher::Symbol { pre: Pre::of(&name, false), name, defs };
        if !ctx.cancel.load(Ordering::Relaxed) {
            run(ctx, &req.root, cands, unsaved, &m, dumb, speed);
        }
        ctx.finish(None);
    })
}

#[cfg(test)]
mod tests {
    use super::super::{Batch, IndexRegistry, SearchHandle, SearchRequest, SymbolQuery, SymbolRequest};
    use super::*;
    use crate::entity::index::{IndexState, SymbolKind};
    use std::path::PathBuf;

    fn temp_dir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("spritzer-search-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn put(root: &Path, rel: &str, body: &[u8]) {
        let p = root.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, body).unwrap();
    }

    /// Corpus piccolo con tutti i casi: commenti, stringhe, maiuscole, non ASCII, binario.
    fn corpus(tag: &str) -> PathBuf {
        let d = temp_dir(tag);
        put(&d, "src/main.rs", b"fn foo() -> u32 { 1 }\n// foo nel commento, Foo\nfn main() { let foobar = foo(); println!(\"foo\"); }\n");
        put(&d, "src/util.rs", b"pub struct Foo;\nimpl Foo { fn bar(&self) {} }\n");
        put(&d, "docs/note.md", "FOO in maiuscolo\ncittà e CITTÀ\n".as_bytes());
        put(&d, "query.sql", b"CREATE TABLE Clienti (id int);\nselect * from clienti;\n");
        put(&d, "data.bin", b"foo\0\0\0binario");
        put(&d, "lungo.txt", format!("{}foo{}\n", "x".repeat(1000), "y".repeat(1000)).as_bytes());
        d
    }

    fn wait(h: &SearchHandle) -> Batch {
        let t = Instant::now();
        let mut all: Vec<Found> = Vec::new();
        loop {
            let mut b = h.take();
            all.append(&mut b.found);
            if b.done {
                b.found = all;
                return b;
            }
            assert!(t.elapsed() < Duration::from_secs(60), "ricerca senza fine");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn req(root: &Path, q: &str, opts: SearchOpts) -> SearchRequest {
        SearchRequest { root: root.to_path_buf(), query: q.into(), opts, filter: String::new(), unsaved: Vec::new(), max_hits: 10_000 }
    }

    /// Risultati ordinati come `(origine, riga, inizio)`.
    fn keys(b: &Batch) -> Vec<(String, u32, u32)> {
        let mut v: Vec<(String, u32, u32)> = b
            .found
            .iter()
            .map(|f| {
                let o = match &f.hit.origin {
                    Origin::Disk(p) => p.clone(),
                    Origin::Unsaved(p) => format!("unsaved:{}", p.display()),
                };
                (o, f.hit.line, f.hit.start)
            })
            .collect();
        v.sort();
        v
    }

    fn k(p: &str, l: u32, s: u32) -> (String, u32, u32) {
        (p.to_string(), l, s)
    }

    fn opts(whole_word: bool, case_sensitive: bool, regex: bool) -> SearchOpts {
        SearchOpts { whole_word, case_sensitive, regex }
    }

    #[test]
    fn dumb_mode_quattro_modalita() {
        let d = corpus("dumb");
        let reg = IndexRegistry::with_dir(Waker::default(), None);
        // Sottostringa: maiuscole = minuscole, binari saltati.
        let b = wait(&reg.search(req(&d, "foo", SearchOpts::default())));
        assert!(b.done && b.dumb && b.error.is_none());
        let ks = keys(&b);
        assert!(ks.contains(&k("docs/note.md", 0, 0)));
        assert!(ks.contains(&k("src/util.rs", 0, 11)));
        assert!(!ks.iter().any(|x| x.0 == "data.bin"));
        assert_eq!(ks.iter().filter(|x| x.0 == "src/main.rs").count(), 6);
        // Maiuscole/minuscole.
        let b = wait(&reg.search(req(&d, "Foo", opts(false, true, false))));
        assert_eq!(keys(&b), vec![k("src/main.rs", 1, 21), k("src/util.rs", 0, 11), k("src/util.rs", 1, 5)]);
        // Parola intera: niente `foobar`, sì commenti e stringhe.
        let b = wait(&reg.search(req(&d, "foo", opts(true, false, false))));
        let ks = keys(&b);
        assert!(!ks.contains(&k("src/main.rs", 2, 16)), "foobar non è la parola foo");
        assert!(ks.contains(&k("src/main.rs", 1, 3)), "anche nei commenti");
        // Regex.
        let b = wait(&reg.search(req(&d, r"fo+bar|cit+à", opts(false, false, true))));
        assert_eq!(keys(&b), vec![k("docs/note.md", 1, 0), k("src/main.rs", 2, 16)]);
        // Regex non valida: errore, nessun risultato.
        let b = wait(&reg.search(req(&d, "(", opts(false, false, true))));
        assert!(b.error.is_some() && b.found.is_empty());
        // Non ASCII senza maiuscole.
        let b = wait(&reg.search(req(&d, "CITTÀ", SearchOpts::default())));
        assert_eq!(b.found.len(), 2);
        // Riga lunga accorciata attorno all'occorrenza.
        let b = wait(&reg.search(req(&d, "foo", opts(false, false, false))));
        let h = &b.found.iter().find(|f| f.hit.origin == Origin::Disk("lungo.txt".into())).unwrap().hit;
        assert_eq!((h.start, h.end), (1000, 1003));
        assert!(h.line_text.len() <= PREVIEW + 4 && h.line_offset > 0);
        let rel = (h.start - h.line_offset) as usize;
        assert_eq!(&h.line_text[rel..rel + 3], "foo");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn non_salvati_al_posto_del_disco() {
        let d = corpus("unsaved");
        let reg = IndexRegistry::with_dir(Waker::default(), None);
        let mut r = req(&d, "foo", opts(true, false, false));
        r.unsaved = vec![
            UnsavedDoc { path: d.join("SRC").join("Main.rs"), title: String::new(), lang: Lang::Rust, text: "niente\nfoo qui".into() },
            UnsavedDoc { path: d.join("console-1.sql"), title: "Console SQL 1".into(), lang: Lang::Sql, text: "select foo".into() },
        ];
        let b = wait(&reg.search(r));
        let ks = keys(&b);
        assert!(!ks.iter().any(|x| x.0 == "src/main.rs"), "il file su disco non si legge");
        let main = format!("unsaved:{}", d.join("SRC").join("Main.rs").display());
        assert!(ks.contains(&(main, 1, 0)));
        assert!(ks.iter().any(|x| x.0.ends_with("console-1.sql")));
        assert_eq!(b.total as usize, b.scanned as usize);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn filtro_dei_file() {
        let d = corpus("filter");
        let reg = IndexRegistry::with_dir(Waker::default(), None);
        let files = |f: &str| {
            let mut r = req(&d, "foo", SearchOpts::default());
            r.filter = f.into();
            let mut v: Vec<String> = keys(&wait(&reg.search(r))).into_iter().map(|x| x.0).collect();
            v.dedup();
            v
        };
        assert_eq!(files("*.rs"), ["src/main.rs", "src/util.rs"]);
        assert_eq!(files("src/"), ["src/main.rs", "src/util.rs"]);
        assert_eq!(files("*.md, lungo.*"), ["docs/note.md", "lungo.txt"]);
        assert_eq!(files("!*.rs, !docs/"), ["lungo.txt"]);
        assert!(glob("src/*.rs", "src/a/b.rs") && !glob("*.rs", "a.rsx") && glob("t?st.*", "test.txt"));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn tetto_e_annullamento() {
        let d = temp_dir("cancel");
        for i in 0..400 {
            put(&d, &format!("f{i:03}.txt"), "foo\n".repeat(50).as_bytes());
        }
        let reg = IndexRegistry::with_dir(Waker::default(), None);
        let mut r = req(&d, "foo", SearchOpts::default());
        r.max_hits = 30;
        let b = wait(&reg.search(r));
        assert_eq!(b.found.len(), 30);
        let h = reg.search(req(&d, "foo", SearchOpts::default()));
        h.cancel();
        let b = wait(&h);
        assert!(b.done && b.found.len() < 400 * 50);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn simboli_in_dumb_mode() {
        let d = corpus("sym");
        let reg = IndexRegistry::with_dir(Waker::default(), None);
        let sym = |name: &str, what: SymbolQuery, unsaved: Vec<UnsavedDoc>| {
            wait(&reg.symbols(SymbolRequest { root: d.clone(), name: name.into(), what, unsaved, max_hits: 1000 }))
        };
        let b = sym("foo", SymbolQuery::Definitions, Vec::new());
        assert_eq!(keys(&b), vec![k("src/main.rs", 0, 3)]);
        assert_eq!(b.found[0].def, Some(SymbolKind::Fn));
        let b = sym("foo", SymbolQuery::Usages, Vec::new());
        assert_eq!(keys(&b), vec![k("src/main.rs", 2, 25)], "né commenti né stringhe né foobar");
        let b = sym("Foo", SymbolQuery::Usages, Vec::new());
        assert_eq!(keys(&b), vec![k("src/util.rs", 1, 5)]);
        // SQL: maiuscole = minuscole.
        let b = sym("clienti", SymbolQuery::Definitions, Vec::new());
        assert_eq!(keys(&b), vec![k("query.sql", 0, 13)]);
        // Definizione in un documento non salvato che sostituisce il disco.
        let un = vec![UnsavedDoc { path: d.join("src/main.rs"), title: String::new(), lang: Lang::Rust, text: "\nfn foo() {}".into() }];
        let b = sym("foo", SymbolQuery::Definitions, un);
        assert_eq!(b.found.len(), 1);
        assert_eq!((b.found[0].hit.line, &b.found[0].hit.origin), (1, &Origin::Unsaved(d.join("src/main.rs"))));
        let _ = std::fs::remove_dir_all(&d);
    }

    /// Blocco trovato: (origine, riga, inizio, fine del blocco).
    type BlockKey = (String, u32, u32, Option<(u32, u32)>);

    fn block_keys(b: &Batch) -> Vec<BlockKey> {
        let mut v: Vec<_> = b
            .found
            .iter()
            .map(|f| {
                let o = match &f.hit.origin {
                    Origin::Disk(p) => p.clone(),
                    Origin::Unsaved(p) => format!("unsaved:{}", p.file_name().unwrap().to_string_lossy()),
                };
                (o, f.hit.line, f.hit.start, f.hit.block_end)
            })
            .collect();
        v.sort();
        v
    }

    fn snippet_corpus(tag: &str) -> PathBuf {
        let d = temp_dir(tag);
        put(&d, "lf.rs", b"fn a() {\n    let x = 1;\n    foo(x);\n}\n");
        put(&d, "crlf.rs", b"// copia\r\nfn a() {\r\n    let x = 1;\r\n    foo(x);\r\n}\r\n");
        put(&d, "altro.rs", b"fn a() {\n    let y = 1;\n}\n");
        put(&d, "una_riga.txt", b"let x = 1; foo(x);\n");
        d
    }

    #[test]
    fn snippet_su_piu_righe() {
        let d = snippet_corpus("snippet");
        let reg = IndexRegistry::with_dir(Waker::default(), None);
        let q = "let x = 1;\n    foo(x);";
        let b = wait(&reg.search(req(&d, q, SearchOpts::default())));
        assert!(b.error.is_none());
        let want = vec![("crlf.rs".to_string(), 2, 4, Some((3, 11))), ("lf.rs".to_string(), 1, 4, Some((2, 11)))];
        assert_eq!(block_keys(&b), want, "LF e CRLF, mai su una riga sola");
        // Prima riga mostrata ed evidenziata fino alla fine.
        let h = &b.found.iter().find(|f| f.hit.origin == Origin::Disk("crlf.rs".into())).unwrap().hit;
        assert_eq!((h.line_text.as_str(), h.start, h.end), ("    let x = 1;", 4, 14));
        // Query incollata con \r\n, maiuscole, parola intera, regex con \n.
        assert_eq!(block_keys(&wait(&reg.search(req(&d, "let x = 1;\r\n    foo(x);", SearchOpts::default())))), want);
        assert_eq!(block_keys(&wait(&reg.search(req(&d, "LET X = 1;\n    FOO(x);", opts(false, true, false))))), vec![]);
        assert_eq!(block_keys(&wait(&reg.search(req(&d, "LET X = 1;\n    FOO(x);", SearchOpts::default())))), want);
        assert_eq!(block_keys(&wait(&reg.search(req(&d, "1;\n    fo", opts(true, false, false))))), vec![], "«fo» non è una parola intera");
        let rx = wait(&reg.search(req(&d, r"let \w = 1;\n\s*foo", opts(false, false, true))));
        assert_eq!(block_keys(&rx), vec![("crlf.rs".to_string(), 2, 4, Some((3, 7))), ("lf.rs".to_string(), 1, 4, Some((2, 7)))]);
        // Un documento non salvato si cerca in memoria al posto del disco.
        let mut r = req(&d, q, SearchOpts::default());
        r.unsaved = vec![UnsavedDoc { path: d.join("lf.rs"), title: String::new(), lang: Lang::Rust, text: "\n\nlet x = 1;\r\n    foo(x);".into() }];
        let ks = block_keys(&wait(&reg.search(r)));
        assert_eq!(ks, vec![("crlf.rs".to_string(), 2, 4, Some((3, 11))), ("unsaved:lf.rs".to_string(), 2, 0, Some((3, 11)))]);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn snippet_con_indice_uguale_alla_scansione() {
        let d = snippet_corpus("snippet-idx");
        let idx = temp_dir("snippet-idx-spx");
        let mut reg = IndexRegistry::with_dir(Waker::default(), Some(idx.clone()));
        reg.sync(&[d.as_path()], Some(d.as_path()));
        wait_ready(&reg, &d);
        let dumb = IndexRegistry::with_dir(Waker::default(), None);
        let queries = ["let x = 1;\n    foo(x);", "fn a() {\n    let", "{\n    let x", "1;\n    foo(x);\n}", r"\{\n\s+let x", r"x\);$\n^\}"];
        for q in queries {
            for o in 0..8 {
                let o = opts(o & 1 != 0, o & 2 != 0, o & 4 != 0);
                let a = wait(&reg.search(req(&d, q, o)));
                let b = wait(&dumb.search(req(&d, q, o)));
                assert!(!a.dumb || a.error.is_some(), "con l'indice pronto non è dumb");
                assert_eq!(block_keys(&a), block_keys(&b), "{q:?} {o:?}");
            }
        }
        // Il file CRLF c'è anche con l'indice (nessun falso negativo dai trigrammi).
        let a = wait(&reg.search(req(&d, "fn a() {\n    let x", SearchOpts::default())));
        assert!(block_keys(&a).iter().any(|k| k.0 == "crlf.rs"));
        reg.shutdown();
        let _ = std::fs::remove_dir_all(&d);
        let _ = std::fs::remove_dir_all(&idx);
    }

    fn wait_ready(reg: &IndexRegistry, root: &Path) {
        let t = Instant::now();
        while reg.state(root) != IndexState::Ready {
            assert!(t.elapsed() < Duration::from_secs(120), "indice mai pronto: {:?}", reg.state(root));
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    #[test]
    fn found_porta_la_riga_di_cfg_test_del_file() {
        let d = temp_dir("cfgtest");
        put(
            &d,
            "src/lib.rs",
            b"fn target() {}\nfn main() { target(); }\n#[cfg(test)]\nmod tests {\n    fn t() { target(); }\n}\n",
        );
        put(&d, "other.rs", b"fn other() { target(); }\n");
        let reg = IndexRegistry::with_dir(Waker::default(), None);
        let req = SymbolRequest {
            root: d.clone(),
            name: "target".into(),
            what: SymbolQuery::Usages,
            unsaved: Vec::new(),
            max_hits: 100,
        };
        let b = wait(&reg.symbols(req));
        assert!(b.error.is_none() && b.done);
        let at = |file: &str, line: u32| {
            b.found.iter().find(|f| f.hit.origin == Origin::Disk(file.into()) && f.hit.line == line).unwrap()
        };
        assert_eq!(at("src/lib.rs", 1).cfg_test_line, Some(2));
        assert_eq!(at("src/lib.rs", 4).cfg_test_line, Some(2));
        assert_eq!(at("other.rs", 0).cfg_test_line, None);
        assert_eq!(b.found.len(), 3);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn panoramica_di_tutti_gli_indici() {
        let a = corpus("ov-a");
        let b = corpus("ov-b");
        let idx = temp_dir("ov-spx");
        let mut reg = IndexRegistry::with_dir(Waker::default(), Some(idx.clone()));
        reg.sync(&[a.as_path(), b.as_path()], Some(b.as_path()));
        wait_ready(&reg, &a);
        wait_ready(&reg, &b);
        // Finiti i lavori la coda pubblicata si svuota.
        let t = Instant::now();
        while reg.overview().iter().any(|r| r.turn.is_some()) {
            assert!(t.elapsed() < Duration::from_secs(60), "coda mai vuota: {:?}", reg.overview());
            std::thread::sleep(Duration::from_millis(10));
        }
        let ov = reg.overview();
        assert_eq!(ov.iter().map(|r| r.root.clone()).collect::<Vec<_>>(), vec![a.clone(), b.clone()]);
        assert!(ov.iter().all(|r| r.state == IndexState::Ready && r.files == 6 && !r.resumed), "{ov:?}");
        drop(reg);
        for d in [a, b, idx] {
            let _ = std::fs::remove_dir_all(&d);
        }
    }

    #[test]
    fn indice_costruito_uguale_alla_scansione() {
        let d = corpus("indexed");
        let idx = temp_dir("indexed-spx");
        let mut reg = IndexRegistry::with_dir(Waker::default(), Some(idx.clone()));
        reg.sync(&[d.as_path()], Some(d.as_path()));
        wait_ready(&reg, &d);
        assert_eq!(reg.snapshot(&d).unwrap().files.len(), 6);
        assert!(std::fs::read_dir(&idx).unwrap().flatten().any(|e| e.path().extension().is_some_and(|x| x == "spx")));
        // Riferimento: stessa cartella aperta senza cartella degli indici (scansione diretta
        // sull'elenco già scoperto).
        let mut dumb = IndexRegistry::with_dir(Waker::default(), None);
        dumb.sync(&[d.as_path()], None);
        let t = Instant::now();
        while dumb.state(&d) != IndexState::Absent || dumb.snapshot(&d).is_none_or(|s| s.files.len() != 6) {
            assert!(t.elapsed() < Duration::from_secs(60), "scoperta mai finita");
            std::thread::sleep(Duration::from_millis(10));
        }
        let queries = ["foo", "Foo", "FOO", "fo", "foobar", "CITTÀ", "città", "clienti", r"fo+b", r"\bfoo\(", "nessuno", "x{3}foo"];
        for q in queries {
            for o in 0..8 {
                let o = opts(o & 1 != 0, o & 2 != 0, o & 4 != 0);
                let a = wait(&reg.search(req(&d, q, o)));
                let b = wait(&dumb.search(req(&d, q, o)));
                assert_eq!(a.error.is_some(), b.error.is_some(), "{q} {o:?}");
                assert!(!a.dumb || a.error.is_some(), "con l'indice pronto non è dumb");
                assert_eq!(keys(&a), keys(&b), "{q} {o:?}");
            }
        }
        // Refuso: le definizioni del nome più vicino; nessuna se è troppo lontano.
        let near = |name: &str| wait(&reg.symbols(SymbolRequest { root: d.clone(), name: name.into(), what: SymbolQuery::Nearest, unsaved: Vec::new(), max_hits: 100 }));
        assert_eq!(keys(&near("mian")), vec![k("src/main.rs", 2, 3)]);
        assert!(near("inesistente").found.is_empty());
        for (name, what) in [("foo", SymbolQuery::Definitions), ("foo", SymbolQuery::Usages), ("Foo", SymbolQuery::Usages), ("clienti", SymbolQuery::Definitions), ("bar", SymbolQuery::Definitions)] {
            let r = SymbolRequest { root: d.clone(), name: name.into(), what, unsaved: Vec::new(), max_hits: 100 };
            let a = wait(&reg.symbols(r.clone()));
            let b = wait(&dumb.symbols(r));
            assert!(!a.dumb && b.dumb);
            assert_eq!(keys(&a), keys(&b), "{name} {what:?}");
        }
        // Un file nuovo e uno cambiato dopo l'indice: visti dall'overlay.
        put(&d, "nuovo.rs", b"fn zzqq() {}\n");
        put(&d, "src/util.rs", b"pub struct Bar; // zzqq\n");
        let ch = crate::boundary::system::fswatch::Changes { paths: vec![d.join("nuovo.rs"), d.join("src/util.rs")], overflow: false };
        reg.on_fs_changes(&d, &ch);
        let t = Instant::now();
        loop {
            let ks = keys(&wait(&reg.search(req(&d, "zzqq", SearchOpts::default()))));
            if ks == vec![k("nuovo.rs", 0, 3), k("src/util.rs", 0, 19)] {
                break;
            }
            assert!(t.elapsed() < Duration::from_secs(10), "overlay non visto: {ks:?}");
            std::thread::sleep(Duration::from_millis(20));
        }
        reg.shutdown();
        let _ = std::fs::remove_dir_all(&d);
        let _ = std::fs::remove_dir_all(&idx);
    }

    #[test]
    fn la_ui_non_aspetta_mai() {
        let d = temp_dir("noblock");
        for i in 0..4000 {
            put(&d, &format!("m{:02}/f{i:04}.rs", i % 40), format!("fn f{i}() {{ let v = {i}; }}\n// riga\n").repeat(20).as_bytes());
        }
        let idx = temp_dir("noblock-spx");
        let mut reg = IndexRegistry::with_dir(Waker::default(), Some(idx.clone()));
        let roots = [d.as_path()];
        // Tempi sul thread chiamante: sync, state, snapshot, search (la chiamata, non il risultato).
        let mut times: [Vec<Duration>; 4] = Default::default();
        let mut busy_seen = false;
        let t = Instant::now();
        loop {
            let t0 = Instant::now();
            reg.sync(&roots, Some(d.as_path()));
            let t1 = Instant::now();
            let st = reg.state(&d);
            let t2 = Instant::now();
            let _snap = reg.snapshot(&d);
            let t3 = Instant::now();
            let h = reg.search(req(&d, "f12", SearchOpts::default()));
            let t4 = Instant::now();
            drop(h);
            for (v, dt) in times.iter_mut().zip([t1 - t0, t2 - t1, t3 - t2, t4 - t3]) {
                v.push(dt);
            }
            busy_seen |= st.busy() || matches!(st, IndexState::Absent);
            if st == IndexState::Ready {
                break;
            }
            assert!(t.elapsed() < Duration::from_secs(180), "indice mai pronto");
            // Più spesso di quanto si scriva sulla tastiera.
            std::thread::sleep(Duration::from_millis(20));
        }
        // Il primo `sync` apre la cartella (manda i comandi): si misura a parte.
        let first_sync = times[0].remove(0);
        let stats: Vec<(Duration, Duration)> = times
            .iter_mut()
            .map(|v| {
                v.sort();
                (v[v.len() * 95 / 100], *v.last().unwrap())
            })
            .collect();
        eprintln!("non-blocco: {} giri, primo sync {first_sync:?}, (p95, max) sync/state/snapshot/search = {stats:?}", times[1].len());
        assert!(busy_seen && times[1].len() > 3);
        // Sotto 1 ms nel 95% delle chiamate. I massimi includono la prelazione del thread di
        // test da parte degli altri test in parallelo (anche `sync`, che non fa niente, li ha):
        // si controlla solo che non ci siano attese lunghe.
        for (p95, max) in &stats {
            assert!(*p95 < Duration::from_millis(1), "{stats:?}");
            assert!(*max < Duration::from_millis(50), "{stats:?}");
        }
        assert!(first_sync < Duration::from_millis(1), "{first_sync:?}");
        reg.shutdown();
        let _ = std::fs::remove_dir_all(&d);
        let _ = std::fs::remove_dir_all(&idx);
    }

    /// Misure su una cartella vera (`SPRITZER_BENCH_ROOT`, altrimenti questo repository):
    /// `cargo test misure_su_cartella_vera -- --ignored --nocapture`. Con
    /// `SPRITZER_BENCH_SPX_DIR` usa (e lascia) quella cartella degli indici: un indice già
    /// costruito si riusa e si misurano solo le ricerche. Con `SPRITZER_BENCH_SCAN=0` niente
    /// confronto con la scansione diretta (su una cartella grande con l'antivirus dura ore).
    #[test]
    #[ignore]
    fn misure_su_cartella_vera() {
        let root = std::env::var_os("SPRITZER_BENCH_ROOT").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")));
        let keep = std::env::var_os("SPRITZER_BENCH_SPX_DIR").map(PathBuf::from);
        let scan = !matches!(std::env::var("SPRITZER_BENCH_SCAN").as_deref(), Ok("0"));
        let idx = keep.clone().unwrap_or_else(|| temp_dir("bench-spx"));
        let queries: [(&str, SearchOpts); 5] = [
            ("IndexRegistry", SearchOpts::default()),
            ("fn", opts(true, true, false)),
            ("xyzzy_inesistente", SearchOpts::default()),
            (r"Wake::(Index|Search)", opts(false, true, true)),
            ("città", SearchOpts::default()),
        ];
        // Ricerca con l'avanzamento stampato ogni 5 s: candidati (`total`) e verificati.
        let time = |reg: &IndexRegistry, q: &str, o: SearchOpts| {
            let t = Instant::now();
            let h = reg.search(req(&root, q, o));
            let (mut n, mut last) = (0usize, Instant::now());
            loop {
                let b = h.take();
                n += b.found.len();
                if b.done {
                    return (t.elapsed(), n, b.dumb, b.total);
                }
                assert!(t.elapsed() < Duration::from_secs(1800), "ricerca senza fine");
                if last.elapsed() >= Duration::from_secs(5) {
                    let p = h.progress.lock().unwrap();
                    println!("    {q}: {:>5.1}s {}/{} verificati", t.elapsed().as_secs_f32(), p.batch.scanned, p.batch.total);
                    last = Instant::now();
                }
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        let mut dumb = IndexRegistry::with_dir(Waker::default(), None);
        dumb.sync(&[root.as_path()], None);
        let t = Instant::now();
        let mut reg = IndexRegistry::with_dir(Waker::default(), Some(idx.clone()));
        reg.sync(&[root.as_path()], Some(root.as_path()));
        let mut last = Instant::now();
        let mut phase = std::mem::discriminant(&reg.state(&root));
        loop {
            let st = reg.state(&root);
            if st == IndexState::Ready {
                break;
            }
            assert!(t.elapsed() < Duration::from_secs(3600), "indice mai pronto: {st:?}");
            let ph = std::mem::discriminant(&st);
            if ph != phase || last.elapsed() >= Duration::from_secs(15) {
                println!("{:>6.1}s {st:?}", t.elapsed().as_secs_f32());
                phase = ph;
                last = Instant::now();
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        let build = t.elapsed();
        let files = reg.snapshot(&root).unwrap().files.len();
        let size: u64 = std::fs::read_dir(&idx).unwrap().flatten().filter_map(|e| e.metadata().ok()).map(|m| m.len()).sum();
        println!("file indicizzati: {files}; pronto dopo: {build:?}; .spx: {} KB", size / 1024);
        for (q, o) in queries {
            let (ti, ni, di, ci) = time(&reg, q, o);
            println!("{q:>24}: indice {ti:?} ({ni} risultati, {ci} candidati, dumb={di})");
            if scan {
                let (td, nd, dd, cd) = time(&dumb, q, o);
                println!("{q:>24}: scansione {td:?} ({nd} risultati, {cd} file, dumb={dd})");
                assert_eq!(ni, nd, "indice e scansione diversi per {q}");
            }
        }
        reg.shutdown();
        dumb.shutdown();
        if keep.is_none() {
            let _ = std::fs::remove_dir_all(&idx);
        }
    }
}
