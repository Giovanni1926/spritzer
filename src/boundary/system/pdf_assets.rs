//! Documenti PDF e pagine renderizzate fuori dal thread UI.
//!
//! Un [`PdfAssets`] possiede un documento e un thread worker (`pdf-assets`): all'apertura legge i
//! metadati (numero e dimensioni DIP delle pagine) e poi renderizza su richiesta le pagine in vista
//! o vicine, tenendone una cache in memoria. Il thread UI non blocca mai: chiede una pagina con
//! [`PdfAssets::request_page`] (o [`PdfAssets::request_page_at`] quando in vista c'è più di una
//! pagina), ottiene subito [`PageState::Loading`] e viene risvegliato con `Wake::Pdf` quando il
//! documento o una pagina sono pronti.
//!
//! - Cache limitata alle pagine vicine a quella in vista (±1) e a un numero massimo di voci, con
//!   scarto delle più lontane e, a parità di distanza, delle meno usate di recente.
//! - Chiave `(documento, pagina, larghezza, altezza)`: le dimensioni richieste sono stabilizzate a
//!   multipli di 16 pixel e chiuse nei limiti di sicurezza, così piccoli cambi di zoom non
//!   riempiono la cache di varianti quasi uguali.
//! - Deduplica delle richieste in corso e in coda, coda con numero massimo di richieste; quando
//!   cambia la pagina in vista si scartano cache, coda e risultati non più vicini.
//! - Chiusura (anche al `Drop`) e nuovo documento invalidano il vecchio: il worker esce senza
//!   toccare più lo stato condiviso.
//! - Errori leggibili per file non PDF, PDF corrotto, PDF protetto da password (non supportata) e
//!   API PDF di Windows non disponibile.
//!
//! La logica pura ([`PageKey`], [`PageCache`], [`PdfState`], conversione degli errori e dei
//! metadati) è separata dal thread e dal rendering vero, così i test non dipendono da PDF reali.

use crate::boundary::platform::pdf;
use crate::control::input::{Wake, Waker};
use crate::entity::geom::Raster;
use crate::entity::pdf_view::{Document as PdfDocument, PageSize as ViewPageSize};
use std::collections::{HashMap, HashSet, VecDeque};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};

/// Passo di stabilizzazione (pixel) delle dimensioni richieste di una pagina.
pub const SIZE_STEP: u32 = 16;
/// Lato massimo (pixel) di una pagina renderizzata richiesta dalla cache.
pub const MAX_RENDER_SIDE: u32 = 8192;
/// Pixel massimi di una pagina renderizzata richiesta dalla cache (entro il limite della
/// piattaforma).
pub const MAX_RENDER_PIXELS: u64 = 24_000_000;
/// Voci massime in cache (pagine vicine, anche a dimensioni diverse).
pub const MAX_CACHED_PAGES: usize = 6;
/// Pagine vicine a quella in vista mantenute in cache e in coda (±N).
pub const NEAR_WINDOW: usize = 1;
/// Richieste in attesa massime nella coda del worker.
pub const MAX_PENDING_REQUESTS: usize = 16;
/// Pagine massime di un documento: oltre è un file sospetto.
pub const MAX_DOCUMENT_PAGES: usize = 10_000;
/// Dimensioni minime e massime delle pagine del documento in DIP.
pub const MIN_PAGE_DIP: f32 = 1.0;
pub const MAX_PAGE_DIP: f32 = 100_000.0;
/// Byte iniziali letti per riconoscere l'intestazione PDF (la specifica ammette un preambolo).
const HEADER_BYTES: usize = 1024;
/// Stack del worker (WinRT e WIC usano poco stack).
const WORKER_STACK: usize = 512 * 1024;

static NEXT_DOCUMENT: AtomicU64 = AtomicU64::new(1);

/// Stato del documento PDF.
#[derive(Clone, Debug)]
pub enum Status {
    /// Apertura e lettura dei metadati in corso.
    Loading,
    /// Documento aperto, con numero e dimensioni DIP delle pagine.
    Ready(Arc<PdfDocument>),
    /// Apertura non riuscita, con messaggio leggibile.
    Failed(String),
}

/// Stato di una pagina renderizzata (o richiesta).
#[derive(Clone, Debug)]
pub enum PageState {
    Loading,
    Ready(Arc<Raster>),
    Failed(String),
}

/// Chiave di una pagina in cache: documento, pagina e dimensione stabilizzata richiesta.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PageKey {
    pub document: u64,
    pub page: usize,
    pub width: u32,
    pub height: u32,
}

impl PageKey {
    /// Costruisce la chiave stabilizzando `width`×`height` (vedi [`normalize_size`]).
    pub fn new(document: u64, page: usize, width: f32, height: f32) -> Result<Self, String> {
        let (width, height) = normalize_size(width, height)?;
        Ok(Self { document, page, width, height })
    }

    /// Distanza in pagine da `focus`.
    pub fn distance(&self, focus: usize) -> usize {
        self.page.abs_diff(focus)
    }
}

/// Stabilizza `width`×`height` (DIP/pixel) a multipli di [`SIZE_STEP`] e la chiude nei limiti di
/// sicurezza ([`MAX_RENDER_SIDE`], [`MAX_RENDER_PIXELS`]), conservando approssimativamente le
/// proporzioni. Valori non finiti o non positivi → errore leggibile.
pub fn normalize_size(width: f32, height: f32) -> Result<(u32, u32), String> {
    if !(width.is_finite() && height.is_finite() && width > 0.0 && height > 0.0) {
        return Err("dimensione della pagina non valida".into());
    }
    let max_steps = (MAX_RENDER_SIDE / SIZE_STEP).max(1);
    let quantize = |v: f32| -> u32 {
        let steps = (v / SIZE_STEP as f32).round();
        let steps = if steps.is_finite() && steps >= 1.0 {
            (steps.min(max_steps as f32)) as u32
        } else {
            1
        };
        steps * SIZE_STEP
    };
    let mut w = quantize(width);
    let mut h = quantize(height);
    while (w as u64) * (h as u64) > MAX_RENDER_PIXELS {
        if w >= h && w > SIZE_STEP {
            w -= SIZE_STEP;
        } else if h > SIZE_STEP {
            h -= SIZE_STEP;
        } else {
            break;
        }
    }
    if (w as u64) * (h as u64) > MAX_RENDER_PIXELS {
        return Err("pagina troppo grande da renderizzare".into());
    }
    Ok((w, h))
}

/// Valore in cache: raster pronto oppure errore di rendering leggibile.
#[derive(Clone, Debug)]
pub enum CachedPage {
    Ready(Arc<Raster>),
    Failed(String),
}

impl CachedPage {
    fn to_state(&self) -> PageState {
        match self {
            CachedPage::Ready(r) => PageState::Ready(r.clone()),
            CachedPage::Failed(e) => PageState::Failed(e.clone()),
        }
    }
}

struct CacheEntry {
    value: CachedPage,
    used: u64,
}

/// Cache in memoria delle pagine, chiave [`PageKey`]. Limita il numero di voci e, quando cambia
/// la pagina in vista, tiene solo quelle entro ±`near_window`. Quando supera `max_entries`
/// scarta prima le pagine più lontane da quella in vista e, a parità, le meno usate di recente.
pub struct PageCache {
    entries: HashMap<PageKey, CacheEntry>,
    max_entries: usize,
    near_window: usize,
    clock: u64,
}

impl PageCache {
    pub fn new(max_entries: usize, near_window: usize) -> Self {
        Self {
            entries: HashMap::new(),
            max_entries: max_entries.max(1),
            near_window,
            clock: 0,
        }
    }

    pub fn max_entries(&self) -> usize {
        self.max_entries
    }

    pub fn near_window(&self) -> usize {
        self.near_window
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn contains(&self, key: &PageKey) -> bool {
        self.entries.contains_key(key)
    }

    /// Legge una voce (aggiornandone l'uso recente).
    pub fn get(&mut self, key: &PageKey) -> Option<CachedPage> {
        let entry = self.entries.get_mut(key)?;
        self.clock = self.clock.wrapping_add(1);
        entry.used = self.clock;
        Some(entry.value.clone())
    }

    /// Inserisce o sostituisce una voce e applica lo scarto rispetto a `focus`.
    pub fn insert(&mut self, key: PageKey, value: CachedPage, focus: usize) {
        self.clock = self.clock.wrapping_add(1);
        self.entries.insert(key, CacheEntry { value, used: self.clock });
        self.evict(focus);
    }

    /// Cambia la pagina in vista: scarta le voci fuori da ±`near_window` e poi limita il numero.
    pub fn set_focus(&mut self, focus: usize) {
        let near = self.near_window;
        self.entries.retain(|k, _| k.distance(focus) <= near);
        self.evict(focus);
    }

    /// Tiene solo le voci entro ±`near_window` dalla pagina in vista (senza toccare quelle vicine).
    pub fn retain_near(&mut self, focus: usize) {
        let near = self.near_window;
        self.entries.retain(|k, _| k.distance(focus) <= near);
    }

    fn evict(&mut self, focus: usize) {
        while self.entries.len() > self.max_entries {
            let victim = self
                .entries
                .iter()
                .max_by(|(ka, ea), (kb, eb)| {
                    ka.distance(focus)
                        .cmp(&kb.distance(focus))
                        .then_with(|| eb.used.cmp(&ea.used))
                        .then_with(|| kb.page.cmp(&ka.page))
                })
                .map(|(k, _)| *k);
            match victim {
                Some(k) => {
                    self.entries.remove(&k);
                }
                None => break,
            }
        }
    }

    pub fn clear(&mut self) {
        self.entries.clear();
    }
}

/// Stato condiviso e logica pura del worker: documento, cache, coda, richieste in corso e
/// focus. Il worker la usa sotto un `Mutex` solo per passaggi brevi, mai durante il rendering.
pub struct PdfState {
    document_id: u64,
    status: Status,
    cache: PageCache,
    pending: VecDeque<PageKey>,
    pending_set: HashSet<PageKey>,
    inflight: HashSet<PageKey>,
    focus: usize,
    closed: bool,
    max_pending: usize,
}

impl PdfState {
    pub fn new(document_id: u64, max_cached_pages: usize, near_window: usize, max_pending: usize) -> Self {
        Self {
            document_id,
            status: Status::Loading,
            cache: PageCache::new(max_cached_pages, near_window),
            pending: VecDeque::new(),
            pending_set: HashSet::new(),
            inflight: HashSet::new(),
            focus: 0,
            closed: false,
            max_pending: max_pending.max(1),
        }
    }

    pub fn document_id(&self) -> u64 {
        self.document_id
    }

    pub fn status(&self) -> Status {
        self.status.clone()
    }

    pub fn is_closed(&self) -> bool {
        self.closed
    }

    pub fn focus(&self) -> usize {
        self.focus
    }

    pub fn pending_len(&self) -> usize {
        self.pending.len()
    }

    pub fn inflight_len(&self) -> usize {
        self.inflight.len()
    }

    pub fn cache_len(&self) -> usize {
        self.cache.len()
    }

    pub fn set_ready(&mut self, document: Arc<PdfDocument>) {
        if !self.closed {
            self.status = Status::Ready(document);
        }
    }

    pub fn set_failed(&mut self, message: String) {
        if self.closed {
            return;
        }
        self.status = Status::Failed(message);
        self.pending.clear();
        self.pending_set.clear();
    }

    /// Cambia la pagina in vista: scarta cache, coda e richieste non più vicine.
    pub fn set_focus(&mut self, page: usize) {
        if self.closed {
            return;
        }
        self.focus = page;
        self.cache.set_focus(page);
        let near = self.cache.near_window();
        let mut kept = VecDeque::with_capacity(self.pending.len());
        self.pending_set.clear();
        while let Some(key) = self.pending.pop_front() {
            if key.distance(page) <= near {
                self.pending_set.insert(key);
                kept.push_back(key);
            }
        }
        self.pending = kept;
    }

    /// Chiede una pagina senza cambiare la pagina in vista. Restituisce `(stato, true)` se la
    /// richiesta è stata messa in coda (va svegliato il worker).
    pub fn request(&mut self, page: usize, width: f32, height: f32) -> (PageState, bool) {
        if self.closed {
            return (PageState::Failed("documento PDF chiuso".into()), false);
        }
        let key = match PageKey::new(self.document_id, page, width, height) {
            Ok(k) => k,
            Err(e) => return (PageState::Failed(e), false),
        };
        match &self.status {
            Status::Loading => return (PageState::Loading, false),
            Status::Failed(e) => return (PageState::Failed(e.clone()), false),
            Status::Ready(document) => {
                if page >= document.len() {
                    let msg = format!("pagina {page} non presente nel PDF ({} pagine)", document.len());
                    return (PageState::Failed(msg), false);
                }
            }
        }
        if let Some(value) = self.cache.get(&key) {
            return (value.to_state(), false);
        }
        if self.inflight.contains(&key) || self.pending_set.contains(&key) {
            return (PageState::Loading, false);
        }
        if self.pending.len() >= self.max_pending {
            return (PageState::Failed("troppe richieste PDF in coda: riprova".into()), false);
        }
        self.pending.push_back(key);
        self.pending_set.insert(key);
        (PageState::Loading, true)
    }

    /// Legge lo stato di una pagina senza metterla in coda.
    pub fn peek(&mut self, page: usize, width: f32, height: f32) -> PageState {
        if self.closed {
            return PageState::Failed("documento PDF chiuso".into());
        }
        let key = match PageKey::new(self.document_id, page, width, height) {
            Ok(k) => k,
            Err(e) => return PageState::Failed(e),
        };
        match &self.status {
            Status::Loading => return PageState::Loading,
            Status::Failed(e) => return PageState::Failed(e.clone()),
            Status::Ready(document) => {
                if page >= document.len() {
                    return PageState::Failed(format!("pagina {page} non presente nel PDF ({} pagine)", document.len()));
                }
            }
        }
        match self.cache.get(&key) {
            Some(value) => value.to_state(),
            None => PageState::Loading,
        }
    }

    /// Prende la prossima richiesta in coda: la pagina più vicina a quella in vista (a parità la
    /// prima in coda) e la segna come in corso.
    pub fn next_pending(&mut self) -> Option<PageKey> {
        if self.closed || !matches!(self.status, Status::Ready(_)) {
            return None;
        }
        let mut best: Option<(usize, usize)> = None;
        for (i, key) in self.pending.iter().enumerate() {
            let d = key.distance(self.focus);
            if best.map_or(true, |(_, bd)| d < bd) {
                best = Some((i, d));
            }
        }
        let index = best?.0;
        let key = self.pending.remove(index)?;
        self.pending_set.remove(&key);
        self.inflight.insert(key);
        Some(key)
    }

    /// Registra l'esito di una richiesta in corso; un esito ormai lontano dalla pagina in vista
    /// (o arrivato dopo la chiusura) viene scartato.
    pub fn complete(&mut self, key: PageKey, value: CachedPage) {
        self.inflight.remove(&key);
        if self.closed {
            return;
        }
        if key.distance(self.focus) > self.cache.near_window() {
            return;
        }
        self.cache.insert(key, value, self.focus);
    }

    /// Chiude lo stato: svuota cache e coda e ignora le richieste successive. True se era aperto.
    pub fn close(&mut self) -> bool {
        if self.closed {
            return false;
        }
        self.closed = true;
        self.pending.clear();
        self.pending_set.clear();
        self.inflight.clear();
        self.cache.clear();
        true
    }
}

/// Handle a un documento PDF caricato in background. Non blocca mai il thread UI; va tenuto
/// nella tab (o nel documento aperto) e lasciato cadere alla chiusura.
pub struct PdfAssets {
    shared: Arc<Shared>,
    tx: Sender<Command>,
    document_id: u64,
}

struct Shared {
    state: Mutex<PdfState>,
    waker: Waker,
}

enum Command {
    Request,
    Close,
}

impl Shared {
    fn lock(&self) -> std::sync::MutexGuard<'_, PdfState> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn wake(&self) {
        self.waker.wake(Wake::Pdf);
    }
}

impl PdfAssets {
    /// Apre il documento in background e torna subito (stato iniziale [`Status::Loading`]); quando
    /// i metadati sono pronti (o l'apertura fallisce) sveglia la UI con `Wake::Pdf`.
    pub fn open(path: impl Into<PathBuf>, waker: Waker) -> Self {
        let document_id = NEXT_DOCUMENT.fetch_add(1, Ordering::Relaxed);
        let shared = Arc::new(Shared {
            state: Mutex::new(PdfState::new(document_id, MAX_CACHED_PAGES, NEAR_WINDOW, MAX_PENDING_REQUESTS)),
            waker,
        });
        let (tx, rx) = mpsc::channel();
        let path = path.into();
        let worker_shared = shared.clone();
        let spawned = std::thread::Builder::new()
            .name("pdf-assets".into())
            .stack_size(WORKER_STACK)
            .spawn(move || worker(path, worker_shared, rx));
        if let Err(_e) = spawned {
            shared.lock().set_failed("impossibile avviare il worker PDF".into());
        }
        Self { shared, tx, document_id }
    }

    /// Identificativo del documento (univoco per tutta la sessione).
    pub fn document_id(&self) -> u64 {
        self.document_id
    }

    pub fn status(&self) -> Status {
        self.shared.lock().status()
    }

    /// Documento pronto con i metadati, se già caricato.
    pub fn document(&self) -> Option<Arc<PdfDocument>> {
        match self.status() {
            Status::Ready(doc) => Some(doc),
            _ => None,
        }
    }

    /// Messaggio d'errore dell'apertura, se fallita.
    pub fn error(&self) -> Option<String> {
        match self.status() {
            Status::Failed(e) => Some(e),
            _ => None,
        }
    }

    /// Segna la pagina in vista: cache e coda si limitano alle pagine vicine (±1).
    pub fn set_focus(&self, page: usize) {
        self.shared.lock().set_focus(page);
    }

    /// Chiede la pagina `page` alle dimensioni `width`×`height` (stabilizzate nella chiave) e
    /// segna `page` come pagina in vista.
    pub fn request_page(&self, page: usize, width: f32, height: f32) -> PageState {
        self.request_page_at(page, page, width, height)
    }

    /// Chiede la pagina `page` mantenendo `focus` come pagina in vista (per più pagine visibili
    /// contemporaneamente).
    pub fn request_page_at(&self, focus: usize, page: usize, width: f32, height: f32) -> PageState {
        let (state, queued) = {
            let mut st = self.shared.lock();
            st.set_focus(focus);
            st.request(page, width, height)
        };
        if queued && self.tx.send(Command::Request).is_err() {
            return PageState::Failed("worker PDF non disponibile".into());
        }
        state
    }

    /// Stato di una pagina senza chiederla al worker.
    pub fn page_state(&self, page: usize, width: f32, height: f32) -> PageState {
        self.shared.lock().peek(page, width, height)
    }

    /// Chiude il documento: invalida richieste e cache e ferma il worker appena possibile.
    /// Non blocca il thread UI e si può chiamare più volte.
    pub fn close(&self) {
        let changed = self.shared.lock().close();
        if changed {
            let _ = self.tx.send(Command::Close);
        }
    }
}

impl Drop for PdfAssets {
    fn drop(&mut self) {
        self.close();
    }
}

fn worker(path: PathBuf, shared: Arc<Shared>, rx: Receiver<Command>) {
    let opened = open_document(&path);
    let platform_doc = {
        let mut st = shared.lock();
        if st.is_closed() {
            return;
        }
        match opened {
            Ok((document, pages)) => {
                st.set_ready(Arc::new(pages));
                document
            }
            Err(e) => {
                st.set_failed(e);
                drop(st);
                shared.wake();
                return;
            }
        }
    };
    shared.wake();
    loop {
        let next = {
            let mut st = shared.lock();
            if st.is_closed() {
                return;
            }
            st.next_pending()
        };
        let key = match next {
            Some(k) => k,
            None => match rx.recv() {
                Ok(Command::Request) => continue,
                Ok(Command::Close) | Err(_) => return,
            },
        };
        // Rendering bloccante fuori dal lock e fuori dal thread UI.
        let rendered = platform_doc.render_page(key.page, key.width, key.height);
        let mut st = shared.lock();
        if st.is_closed() {
            return;
        }
        let value = match rendered {
            Ok(mut raster) => {
                raster.scale = 1.0;
                CachedPage::Ready(Arc::new(raster))
            }
            Err(e) => CachedPage::Failed(readable_render_error(&e)),
        };
        st.complete(key, value);
        drop(st);
        shared.wake();
    }
}

/// Apre un documento PDF senza password e converte i metadati in un [`PdfDocument`] della vista.
/// Controlla prima l'intestazione per distinguere un file non PDF da un PDF corrotto.
fn open_document(path: &Path) -> Result<(pdf::Document, PdfDocument), String> {
    check_pdf_header(path)?;
    let document = pdf::Document::open(path, None).map_err(|e| readable_open_error(&e))?;
    let pages = convert_pages(document.pages()).map_err(|e| readable_open_error(&e))?;
    Ok((document, pages))
}

fn check_pdf_header(path: &Path) -> Result<(), String> {
    let mut file = std::fs::File::open(path).map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => format!("file non trovato: {}", path.display()),
        std::io::ErrorKind::PermissionDenied => "accesso negato al file".to_string(),
        _ => format!("apertura del PDF non riuscita: {e}"),
    })?;
    let mut head = [0u8; HEADER_BYTES];
    let n = file.read(&mut head).map_err(|e| format!("lettura del PDF non riuscita: {e}"))?;
    if n == 0 {
        return Err("file PDF vuoto".into());
    }
    if !has_pdf_header(&head[..n]) {
        return Err("file non PDF".into());
    }
    Ok(())
}

/// True se i byte iniziali contengono l'intestazione `%PDF-` (ammesso un preambolo fino a 1024
/// byte come da specifica).
fn has_pdf_header(bytes: &[u8]) -> bool {
    bytes.windows(5).any(|w| w == b"%PDF-")
}

/// Converte e valida le dimensioni delle pagine della piattaforma in quelle della vista.
fn convert_pages(pages: &[pdf::PageSize]) -> Result<PdfDocument, String> {
    if pages.is_empty() {
        return Err("PDF senza pagine".into());
    }
    if pages.len() > MAX_DOCUMENT_PAGES {
        return Err(format!("PDF con troppe pagine ({})", pages.len()));
    }
    let mut out = Vec::with_capacity(pages.len());
    for (i, p) in pages.iter().enumerate() {
        let valid = |v: f32| v.is_finite() && (MIN_PAGE_DIP..=MAX_PAGE_DIP).contains(&v);
        if !valid(p.width) || !valid(p.height) {
            let (w, h) = (p.width.to_string(), p.height.to_string());
            return Err(format!(
                "PDF non valido: dimensioni della pagina {} fuori intervallo ({w}x{h})",
                i + 1
            ));
        }
        out.push(ViewPageSize::new(p.width, p.height));
    }
    Ok(PdfDocument::new(out))
}

/// Messaggio leggibile per un errore di apertura/lettura del PDF.
fn readable_open_error(raw: &str) -> String {
    let lower = raw.to_lowercase();
    if lower.contains("password") {
        return "PDF protetto da password: non supportato in questa versione".into();
    }
    if lower.contains("api pdf") || lower.contains("api non disponibile") {
        return "API PDF di Windows non disponibile".into();
    }
    if lower.contains("danneggiato") || lower.contains("corrotto") || lower.contains("non valido") {
        if lower.contains("pagina") && (lower.contains("dimensione") || lower.contains("fuori intervallo")) {
            return raw.to_string();
        }
        return "PDF non valido o danneggiato".into();
    }
    if lower.contains("troppe pagine") || lower.contains("senza pagine") || lower.contains("vuoto") {
        return raw.to_string();
    }
    if raw.trim().is_empty() {
        return "PDF non leggibile".into();
    }
    raw.to_string()
}

/// Messaggio leggibile per un errore di rendering di una pagina (quelli della piattaforma sono
/// già leggibili; si garantisce solo un messaggio non vuoto).
fn readable_render_error(raw: &str) -> String {
    if raw.trim().is_empty() {
        "rendering della pagina non riuscito".into()
    } else {
        raw.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::pdf_view::Document as ViewDocument;

    fn raster(w: u32, h: u32) -> Arc<Raster> {
        Arc::new(Raster { w, h, pixels: vec![255; (w * h * 4) as usize], scale: 1.0 })
    }

    fn ready_state(pages: usize) -> PdfState {
        let mut st = PdfState::new(7, MAX_CACHED_PAGES, NEAR_WINDOW, MAX_PENDING_REQUESTS);
        st.set_ready(Arc::new(ViewDocument::uniform(pages, 595.0, 842.0)));
        st
    }

    #[test]
    fn chiave_stabilizza_e_limita_le_dimensioni() {
        let a = PageKey::new(42, 3, 100.0, 50.0).unwrap();
        let b = PageKey::new(42, 3, 98.0, 51.0).unwrap();
        assert_eq!(a, b, "piccole differenze di dimensione danno la stessa chiave");
        assert_eq!((a.width, a.height), (96, 48));
        assert_eq!(a.document, 42);
        assert_eq!(a.page, 3);
        // Documento, pagina o dimensione diversa → chiave diversa.
        assert_ne!(a, PageKey::new(43, 3, 100.0, 50.0).unwrap());
        assert_ne!(a, PageKey::new(42, 4, 100.0, 50.0).unwrap());
        assert_ne!(a, PageKey::new(42, 3, 200.0, 50.0).unwrap());
        // Minimo e massimi.
        let tiny = PageKey::new(1, 0, 0.1, 0.2).unwrap();
        assert_eq!((tiny.width, tiny.height), (SIZE_STEP, SIZE_STEP));
        let huge = PageKey::new(1, 0, 100_000.0, 100_000.0).unwrap();
        assert!(huge.width <= MAX_RENDER_SIDE && huge.height <= MAX_RENDER_SIDE);
        assert!(huge.width as u64 * huge.height as u64 <= MAX_RENDER_PIXELS);
        assert!(huge.width >= SIZE_STEP && huge.height >= SIZE_STEP);
        // Dimensioni non valide.
        let err = PageKey::new(1, 0, f32::NAN, 100.0).unwrap_err();
        assert!(err.contains("non valida"), "{err}");
        assert!(PageKey::new(1, 0, 0.0, 100.0).is_err());
        assert!(PageKey::new(1, 0, -5.0, 100.0).is_err());
        assert!(PageKey::new(1, 0, 100.0, f32::INFINITY).is_err());
        // Stabilizzazione: il lato rispettato non supera mai i limiti anche per rapporti estremi.
        let wide = normalize_size(1_000_000.0, 1.0).unwrap();
        assert!(wide.0 <= MAX_RENDER_SIDE && wide.1 >= SIZE_STEP);
        assert!(wide.0 as u64 * wide.1 as u64 <= MAX_RENDER_PIXELS);
    }

    #[test]
    fn cache_scarta_le_pagine_lontane_e_limita_le_voci() {
        let key = |doc, page, w| PageKey::new(doc, page, w, 100.0).unwrap();
        let mut cache = PageCache::new(3, 1);
        let r = || CachedPage::Ready(raster(16, 16));
        cache.insert(key(1, 0, 100.0), r(), 1);
        cache.insert(key(1, 1, 100.0), r(), 1);
        cache.insert(key(1, 2, 100.0), r(), 1);
        assert_eq!(cache.len(), 3);
        // Quarta voce con focus 1: la pagina 3 è la più lontana e viene scartata lei.
        cache.insert(key(1, 3, 100.0), r(), 1);
        assert_eq!(cache.len(), 3);
        assert!(!cache.contains(&key(1, 3, 100.0)));
        assert!(cache.contains(&key(1, 0, 100.0)));
        assert!(cache.contains(&key(1, 1, 100.0)));
        assert!(cache.contains(&key(1, 2, 100.0)));

        // Cambio della pagina in vista: si tengono solo ±1, poi le più lontane.
        cache.insert(key(1, 5, 100.0), r(), 2);
        cache.set_focus(2);
        assert!(cache.contains(&key(1, 1, 100.0)));
        assert!(cache.contains(&key(1, 2, 100.0)));
        assert!(cache.contains(&key(1, 5, 100.0)) || cache.len() <= 3);
        assert!(!cache.contains(&key(1, 0, 100.0)));
        // Altro documento con stesse pagina e dimensione: chiave distinta.
        let doc2 = key(2, 2, 100.0);
        cache.insert(doc2, r(), 2);
        assert!(cache.contains(&doc2));
        cache.set_focus(10);
        assert!(cache.is_empty());
        cache.insert(key(1, 9, 100.0), r(), 10);
        cache.set_focus(10);
        assert!(cache.contains(&key(1, 9, 100.0)));
        cache.set_focus(20);
        assert!(cache.is_empty());
    }

    #[test]
    fn cache_a_parita_di_distanza_scarta_le_meno_usate() {
        let key = |w: f32| PageKey::new(1, 0, w, 100.0).unwrap();
        let mut cache = PageCache::new(2, 1);
        let (ka, kb, kc) = (key(100.0), key(200.0), key(300.0));
        cache.insert(ka, CachedPage::Ready(raster(16, 16)), 0);
        cache.insert(kb, CachedPage::Ready(raster(16, 16)), 0);
        // Leggere A lo rende più recente di B.
        assert!(cache.get(&ka).is_some());
        cache.insert(kc, CachedPage::Failed("errore".into()), 0);
        assert_eq!(cache.len(), 2);
        assert!(cache.contains(&ka));
        assert!(!cache.contains(&kb), "B era il meno usato di recente");
        assert!(cache.contains(&kc));
        assert!(matches!(cache.get(&kc), Some(CachedPage::Failed(_))));
    }

    #[test]
    fn stati_loading_ready_failed_e_pagina_fuori_intervallo() {
        let mut st = PdfState::new(1, MAX_CACHED_PAGES, NEAR_WINDOW, MAX_PENDING_REQUESTS);
        // Loading: nessuna richiesta messa in coda finché il documento non c'è.
        let (state, queued) = st.request(0, 100.0, 100.0);
        assert!(matches!(state, PageState::Loading));
        assert!(!queued);
        assert_eq!(st.pending_len(), 0);

        // Failed: il messaggio arriva tale e quale.
        st.set_failed("file non PDF".into());
        let (state, queued) = st.request(0, 100.0, 100.0);
        assert!(matches!(state, PageState::Failed(e) if e == "file non PDF"));
        assert!(!queued);
        match st.status() {
            Status::Failed(e) => assert_eq!(e, "file non PDF"),
            other => panic!("stato inatteso: {other:?}"),
        }

        // Ready: richiesta → Loading in coda → in corso → Ready.
        let mut st = ready_state(3);
        let (state, queued) = st.request(1, 120.0, 160.0);
        assert!(matches!(state, PageState::Loading));
        assert!(queued);
        assert_eq!(st.pending_len(), 1);
        let (state, queued) = st.request(1, 120.0, 160.0);
        assert!(matches!(state, PageState::Loading));
        assert!(!queued, "richiesta duplicata in coda non aggiunge nulla");
        assert_eq!(st.pending_len(), 1);
        assert!(matches!(st.peek(1, 120.0, 160.0), PageState::Loading));
        let key = st.next_pending().unwrap();
        assert_eq!(st.pending_len(), 0);
        assert_eq!(st.inflight_len(), 1);
        let (state, queued) = st.request(1, 120.0, 160.0);
        assert!(matches!(state, PageState::Loading));
        assert!(!queued, "richiesta duplicata in corso non aggiunge nulla");
        let r = raster(112, 160);
        st.complete(key, CachedPage::Ready(r.clone()));
        assert_eq!(st.inflight_len(), 0);
        assert_eq!(st.cache_len(), 1);
        assert!(matches!(st.peek(1, 120.0, 160.0), PageState::Ready(x) if Arc::ptr_eq(&x, &r)));
        let (state, queued) = st.request(1, 120.0, 160.0);
        assert!(matches!(state, PageState::Ready(x) if Arc::ptr_eq(&x, &r)));
        assert!(!queued);

        // Errore di rendering in cache: la pagina 2 va portata in vista, altrimenti il risultato
        // (a distanza 2 dal focus 0, fuori dalla finestra ±1) viene scartato come superato.
        st.set_focus(2);
        let (_, queued) = st.request(2, 120.0, 160.0);
        assert!(queued);
        let key = st.next_pending().unwrap();
        assert_eq!(key.page, 2);
        st.complete(key, CachedPage::Failed("rendering fallito".into()));
        assert!(matches!(st.request(2, 120.0, 160.0).0, PageState::Failed(e) if e == "rendering fallito"));

        // Pagina fuori intervallo.
        let (state, queued) = st.request(9, 100.0, 100.0);
        assert!(matches!(state, PageState::Failed(e) if e.contains("pagina 9") && e.contains("3 pagine")));
        assert!(!queued);
        assert!(matches!(st.peek(9, 100.0, 100.0), PageState::Failed(_)));
        // Dimensione non valida.
        let (state, queued) = st.request(0, f32::NAN, 100.0);
        assert!(matches!(state, PageState::Failed(e) if e.contains("non valida")));
        assert!(!queued);
    }

    #[test]
    fn coda_ordinata_per_vicinanza_e_deduplicata() {
        let mut st = ready_state(10);
        st.set_focus(5);
        for page in [1, 4, 6, 5] {
            let (state, queued) = st.request(page, 100.0, 100.0);
            assert!(matches!(state, PageState::Loading));
            assert!(queued);
        }
        assert_eq!(st.pending_len(), 4);
        // Deduplica: richiedere di nuovo una pagina in coda non la aggiunge.
        assert!(!st.request(4, 100.0, 100.0).1);
        assert_eq!(st.pending_len(), 4);
        // Ordine: prima la pagina in vista, poi le più vicine (a parità la prima in coda).
        let order: Vec<usize> = (0..4).map(|_| st.next_pending().unwrap().page).collect();
        assert_eq!(order, vec![5, 4, 6, 1]);
        assert_eq!(st.pending_len(), 0);
        assert_eq!(st.inflight_len(), 4);
        assert!(st.next_pending().is_none());
    }

    #[test]
    fn limite_richieste_in_coda() {
        let mut st = PdfState::new(1, MAX_CACHED_PAGES, NEAR_WINDOW, 2);
        st.set_ready(Arc::new(ViewDocument::uniform(10, 100.0, 100.0)));
        st.set_focus(1);
        assert!(st.request(0, 100.0, 100.0).1);
        assert!(st.request(1, 100.0, 100.0).1);
        assert_eq!(st.pending_len(), 2);
        // Una richiesta già in coda resta Loading, non è un nuovo errore di limite.
        let (state, queued) = st.request(1, 100.0, 100.0);
        assert!(matches!(state, PageState::Loading));
        assert!(!queued);
        // La terza richiesta distinta supera il limite.
        let (state, queued) = st.request(2, 100.0, 100.0);
        assert!(matches!(state, PageState::Failed(e) if e.contains("troppe richieste")));
        assert!(!queued);
        assert_eq!(st.pending_len(), 2);
        // Svuotando la coda si torna ad accodare.
        st.next_pending();
        let (state, queued) = st.request(2, 100.0, 100.0);
        assert!(matches!(state, PageState::Loading));
        assert!(queued);
        assert_eq!(st.pending_len(), 2);
        assert_eq!(st.inflight_len(), 1);
    }

    #[test]
    fn cambio_pagina_in_vista_scarta_cache_coda_e_esiti_vecchi() {
        let mut st = ready_state(20);
        st.set_focus(5);
        assert!(st.request(5, 100.0, 100.0).1);
        let key5 = st.next_pending().unwrap();
        assert_eq!(key5.page, 5);
        // In coda c'è una pagina vicina (6) e una lontana (0).
        assert!(st.request(0, 100.0, 100.0).1);
        assert!(st.request(6, 100.0, 100.0).1);
        // Il render della pagina 5 finisce in cache.
        st.complete(key5, CachedPage::Ready(raster(16, 16)));
        assert!(st.cache.contains(&key5));
        // Si salta alla pagina 10: cache, coda e risultati della pagina 5 vengono superati.
        st.set_focus(10);
        assert_eq!(st.cache_len(), 0);
        assert_eq!(st.pending_len(), 0);
        // Esito in corso ormai lontano: viene scartato.
        assert!(st.request(10, 100.0, 100.0).1);
        let key10 = st.next_pending().unwrap();
        st.set_focus(15);
        st.complete(key10, CachedPage::Ready(raster(16, 16)));
        assert_eq!(st.cache_len(), 0);
        assert_eq!(st.inflight_len(), 0);
        // Le richieste vicine alla nuova pagina in vista funzionano.
        assert!(st.request(15, 100.0, 100.0).1);
        let key15 = st.next_pending().unwrap();
        st.complete(key15, CachedPage::Ready(raster(16, 16)));
        assert_eq!(st.cache_len(), 1);
        // Richieste vicino ma fuori dalla finestra ±1 sono scartate.
        st.set_focus(15);
        assert!(st.request(17, 100.0, 100.0).1);
        let key17 = st.next_pending().unwrap();
        st.complete(key17, CachedPage::Ready(raster(16, 16)));
        assert_eq!(st.cache_len(), 1, "la pagina 17 è fuori dalla finestra ±1 dalla 15");
    }

    #[test]
    fn chiusura_invalida_tutto() {
        let mut st = ready_state(5);
        st.set_focus(0);
        assert!(st.request(0, 100.0, 100.0).1);
        let key = st.next_pending().unwrap();
        st.complete(key, CachedPage::Ready(raster(16, 16)));
        assert!(st.request(1, 100.0, 100.0).1);
        assert!(st.close());
        assert!(!st.close(), "chiusura ripetuta non cambia nulla");
        assert!(st.is_closed());
        assert_eq!(st.cache_len(), 0);
        assert_eq!(st.pending_len(), 0);
        let (state, queued) = st.request(0, 100.0, 100.0);
        assert!(matches!(state, PageState::Failed(e) if e.contains("chiuso")));
        assert!(!queued);
        assert!(matches!(st.peek(0, 100.0, 100.0), PageState::Failed(_)));
        assert!(st.next_pending().is_none());
        // Un esito in ritardo dopo la chiusura non entra in cache.
        st.complete(key, CachedPage::Ready(raster(16, 16)));
        assert_eq!(st.cache_len(), 0);
        assert_eq!(st.inflight_len(), 0);
    }

    #[test]
    fn messaggi_leggibili_per_errori_noti() {
        let pwd = readable_open_error("apertura del PDF non riuscita: PDF protetto da password: password mancante o errata");
        assert!(pwd.contains("protetto da password"), "{pwd}");
        assert!(pwd.contains("non supportato"), "{pwd}");
        assert_eq!(readable_open_error("PDF non valido o danneggiato"), "PDF non valido o danneggiato");
        assert_eq!(readable_open_error("apertura del PDF non riuscita: PDF corrotto"), "PDF non valido o danneggiato");
        assert_eq!(
            readable_open_error("apertura del PDF non riuscita: API PDF di Windows non disponibile"),
            "API PDF di Windows non disponibile"
        );
        assert_eq!(readable_open_error("file PDF vuoto"), "file PDF vuoto");
        assert!(readable_open_error("PDF non valido: dimensioni della pagina 1 fuori intervallo").contains("fuori intervallo"));
        assert_eq!(readable_open_error("   "), "PDF non leggibile");
        assert_eq!(readable_render_error("  "), "rendering della pagina non riuscito");
        assert_eq!(readable_render_error("pagina troppo grande"), "pagina troppo grande");
    }

    #[test]
    fn intestazione_e_conversione_metadati() {
        assert!(has_pdf_header(b"%PDF-1.7\n..."));
        assert!(has_pdf_header(b"preambolo\n%PDF-1.4"));
        assert!(!has_pdf_header(b"ciao"));
        assert!(!has_pdf_header(b""));

        let pages = convert_pages(&[
            pdf::PageSize { width: 595.0, height: 842.0 },
            pdf::PageSize { width: 842.0, height: 595.0 },
        ])
        .unwrap();
        assert_eq!(pages.len(), 2);
        assert_eq!(pages.max_width(), 842.0);
        assert_eq!(pages.page_size(0), Some(ViewPageSize::new(595.0, 842.0)));
        assert_eq!(pages.page_size(1), Some(ViewPageSize::new(842.0, 595.0)));

        assert!(convert_pages(&[]).is_err());
        let too_many = vec![pdf::PageSize { width: 100.0, height: 100.0 }; MAX_DOCUMENT_PAGES + 1];
        assert!(convert_pages(&too_many).unwrap_err().contains("troppe pagine"));
        for bad in [
            pdf::PageSize { width: 0.0, height: 100.0 },
            pdf::PageSize { width: f32::NAN, height: 100.0 },
            pdf::PageSize { width: 100.0, height: MAX_PAGE_DIP + 1.0 },
            pdf::PageSize { width: 100.0, height: -1.0 },
        ] {
            assert!(convert_pages(&[bad]).is_err(), "pagina non valida accettata: {bad:?}");
        }
    }

    #[test]
    fn worker_apre_file_non_pdf_e_sveglia_la_ui() {
        let dir = std::env::temp_dir().join(format!("spritzer-pdf-assets-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("nonpdf.txt");
        std::fs::write(&path, b"questo non e' un PDF").unwrap();
        let (tx, rx) = mpsc::channel();
        let waker = Waker::new(move |w| {
            let _ = tx.send(w);
        });
        let assets = PdfAssets::open(&path, waker);
        assert!(assets.document_id() > 0);
        let wake = rx.recv_timeout(std::time::Duration::from_secs(5)).expect("risveglio Wake::Pdf");
        assert_eq!(wake, Wake::Pdf);
        let err = assets.error().expect("errore leggibile");
        assert!(err.contains("file non PDF"), "{err}");
        assert!(assets.document().is_none());
        assert!(matches!(assets.request_page(0, 100.0, 100.0), PageState::Failed(e) if e == err));
        assets.close();
        drop(assets);
        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_dir(&dir);
    }
}
