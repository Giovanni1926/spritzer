//! Immagini e diagrammi dell'anteprima Markdown, preparati fuori dal thread UI.
//!
//! L'anteprima chiede un asset con [`get`]: la prima volta parte un thread che lo prepara e
//! intanto si risponde [`State::Loading`]; quando è pronto il thread sveglia la UI
//! (`Wake::Assets`) e la richiesta successiva trova il risultato in cache (in memoria, entro
//! [`CACHE_BYTES`] di pixel: oltre escono gli asset usati meno di recente che nessuno mostra).
//!
//! - Immagini locali (percorso relativo al file Markdown, assoluto o `file://`) e remote
//!   (`http(s)://`, scaricate con `platform::http`).
//! - SVG (badge dei README, figure) disegnati con resvg, testo compreso, con i font di sistema.
//! - Altri formati (PNG, JPEG, GIF, BMP…) decodificati con `platform::gfx::decode_image`.
//! - Diagrammi Mermaid disegnati da merman (Rust, niente browser né JavaScript) in PNG.

use crate::control::input::{Wake, Waker};
use crate::entity::geom::Raster;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex, OnceLock};
use std::time::SystemTime;

/// Byte al massimo scaricati o letti per un'immagine.
const MAX_BYTES: usize = 16 << 20;
/// Timeout complessivo di uno scaricamento.
const TIMEOUT_MS: u32 = 15_000;
/// Fattore di sovracampionamento di SVG e diagrammi (nitidi anche a 150-200% di scala).
const SUPERSAMPLE: f32 = 2.0;
/// Lato massimo in pixel di un SVG o diagramma disegnato.
const MAX_SIDE: f32 = 8192.0;

/// Cosa disegnare.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Request {
    /// Immagine `src` come scritta nel Markdown; `base` = cartella del file (percorsi relativi).
    Image { src: String, base: PathBuf },
    /// Immagine da un file preciso: il percorso è già quello vero, senza `%20` né ancore.
    File(PathBuf),
    /// Diagramma Mermaid; `dark` = tema scuro (se il sorgente non sceglie già un tema).
    Mermaid { code: String, dark: bool },
}

/// Stato di un asset.
#[derive(Clone, Debug)]
pub enum State {
    Loading,
    Ready(Arc<Raster>),
    Failed(String),
}

/// Data e dimensione del file di un'immagine locale: se cambiano, si rilegge.
type Stamp = Option<(SystemTime, u64)>;

/// Pixel tenuti in cache, in byte: oltre si tolgono gli asset usati meno di recente che nessuno
/// sta mostrando.
const CACHE_BYTES: usize = 64 << 20;
/// Voci tenute in cache, contando anche quelle senza pixel (errori).
const CACHE_ENTRIES: usize = 512;

struct Entry {
    stamp: Stamp,
    state: State,
    /// Valore di [`Cache::tick`] all'ultima richiesta.
    used: u64,
}

/// Asset già chiesti. Senza un tetto ogni versione di un diagramma che si sta scrivendo
/// resterebbe in memoria, pixel compresi, fino alla chiusura dell'app.
#[derive(Default)]
struct Cache {
    map: HashMap<Request, Entry>,
    tick: u64,
}

impl Cache {
    fn touch(&mut self) -> u64 {
        self.tick += 1;
        self.tick
    }

    fn put(&mut self, req: Request, stamp: Stamp, state: State) {
        let used = self.touch();
        self.map.insert(req, Entry { stamp, state, used });
    }

    /// Toglie le voci usate meno di recente finché pixel e voci stanno nei tetti. Restano `keep`
    /// (appena arrivata), gli asset in preparazione e quelli che qualcuno tiene ancora: toglierli
    /// non libererebbe niente e li farebbe solo preparare di nuovo.
    fn trim(&mut self, keep: &Request, max_bytes: usize, max_entries: usize) {
        let bytes = |s: &State| if let State::Ready(r) = s { r.pixels.len() } else { 0 };
        loop {
            let heavy = self.map.values().map(|e| bytes(&e.state)).sum::<usize>() > max_bytes;
            if !heavy && self.map.len() <= max_entries {
                return;
            }
            let oldest = self
                .map
                .iter()
                .filter(|(req, e)| match &e.state {
                    State::Loading => false,
                    State::Ready(r) => *req != keep && Arc::strong_count(r) == 1,
                    // Un errore non ha pixel: toglierlo non alleggerisce.
                    State::Failed(_) => *req != keep && !heavy,
                })
                .min_by_key(|(_, e)| e.used)
                .map(|(req, _)| req.clone());
            let Some(req) = oldest else { return };
            self.map.remove(&req);
        }
    }
}

static CACHE: LazyLock<Mutex<Cache>> = LazyLock::new(Mutex::default);
static WAKER: OnceLock<Waker> = OnceLock::new();

/// Da chiamare una volta all'avvio: chi svegliare quando un asset è pronto.
pub fn init(waker: Waker) {
    let _ = WAKER.set(waker);
}

/// Solo per i dischi di questo computer: una condivisione può rispondere dopo secondi.
fn stamp(req: &Request) -> Stamp {
    let path = match req {
        Request::Image { src, base } => file_of(src, base)?,
        Request::File(path) => path.clone(),
        Request::Mermaid { .. } => return None,
    };
    let meta = on_this_disk(&path).then(|| std::fs::metadata(&path).ok())??;
    Some((meta.modified().ok()?, meta.len()))
}

/// Stato dell'asset; se non è mai stato chiesto, o se il suo file è cambiato, lo prepara su un
/// thread a parte.
pub fn get(req: &Request) -> State {
    let mut cache = CACHE.lock().unwrap();
    let used = cache.touch();
    let now = match cache.map.get_mut(req) {
        Some(Entry { state: State::Loading, .. }) => return State::Loading,
        Some(e) => {
            let now = stamp(req);
            if e.stamp == now {
                e.used = used;
                return e.state.clone();
            }
            now
        }
        None => stamp(req),
    };
    cache.put(req.clone(), now, State::Loading);
    drop(cache);
    let req = req.clone();
    let spawned = std::thread::Builder::new().name("md-asset".into()).spawn(move || {
        let state = match prepare(&req) {
            Ok(r) => State::Ready(Arc::new(r)),
            Err(e) => State::Failed(e),
        };
        let mut cache = CACHE.lock().unwrap();
        cache.put(req.clone(), now, state);
        cache.trim(&req, CACHE_BYTES, CACHE_ENTRIES);
        drop(cache);
        if let Some(w) = WAKER.get() {
            w.wake(Wake::Assets);
        }
    });
    if spawned.is_err() {
        return State::Failed("impossibile avviare il caricamento".into());
    }
    State::Loading
}

/// Stato dell'asset senza prepararlo: `None` se nessuno l'ha ancora chiesto.
pub fn peek(req: &Request) -> Option<State> {
    let mut cache = CACHE.lock().unwrap();
    let used = cache.touch();
    cache.map.get_mut(req).map(|e| {
        e.used = used;
        e.state.clone()
    })
}

fn prepare(req: &Request) -> Result<Raster, String> {
    match req {
        Request::Image { src, base } => image(src, resolve(src, base)?),
        Request::File(path) => image(&path.to_string_lossy(), Source::Local(path.clone())),
        Request::Mermaid { code, dark } => mermaid(code, *dark),
    }
}

// ---------- immagini ----------

/// Dove si trova un'immagine.
#[derive(Debug, PartialEq)]
enum Source {
    Remote(String),
    Local(PathBuf),
}

/// Risolve `src` rispetto alla cartella del file Markdown.
fn resolve(src: &str, base: &Path) -> Result<Source, String> {
    let s = src.trim();
    if s.is_empty() {
        return Err("immagine senza sorgente".into());
    }
    let lower = s.to_ascii_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") {
        return Ok(Source::Remote(s.to_string()));
    }
    if lower.starts_with("data:") {
        return Err("immagini incorporate (data:) non supportate".into());
    }
    if lower.starts_with("//") {
        return Ok(Source::Remote(format!("https:{s}")));
    }
    let path = if let Some(rest) = s.strip_prefix("file:///").or_else(|| s.strip_prefix("file://")) {
        percent_decode(rest)
    } else {
        // Un percorso relativo può avere query o ancora (es. `img.png?raw=true`).
        let cut = s.find(['?', '#']).map_or(s, |i| &s[..i]);
        percent_decode(cut)
    };
    let p = PathBuf::from(path.trim_start_matches("./"));
    Ok(Source::Local(if p.is_absolute() { p } else { base.join(p) }))
}

/// File di un'immagine locale.
pub fn file_of(src: &str, base: &Path) -> Option<PathBuf> {
    match resolve(src, base) {
        Ok(Source::Local(p)) => Some(p),
        _ => None,
    }
}

/// Richiesta di un'immagine che sta su un disco di questo computer; `None` se è remota, incorporata
/// o su una condivisione di rete (aprirla manderebbe le credenziali di Windows a chi la ospita).
pub fn on_disk(src: &str, base: &Path) -> Option<Request> {
    let Ok(Source::Local(path)) = resolve(src, base) else { return None };
    on_this_disk(&path).then(|| Request::Image { src: src.to_string(), base: base.to_path_buf() })
}

/// Percorso assoluto su un disco di questo computer, e non su una condivisione di rete, nemmeno
/// collegata a una lettera.
fn on_this_disk(path: &Path) -> bool {
    use std::path::{Component, Prefix};
    let Some(Component::Prefix(p)) = path.components().next() else { return false };
    matches!(p.kind(), Prefix::Disk(letter) if path.is_absolute() && !crate::boundary::platform::os::network_drive(letter))
}

fn percent_decode(s: &str) -> String {
    // Sui byte: dopo `%` può esserci un carattere che ne occupa più d'uno.
    let hex = |b: u8| (b as char).to_digit(16);
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%'
            && i + 2 < b.len()
            && let (Some(high), Some(low)) = (hex(b[i + 1]), hex(b[i + 2]))
        {
            out.push((high << 4 | low) as u8);
            i += 3;
            continue;
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// L'immagine è un SVG? Dall'estensione, dal tipo dichiarato dal server o dal contenuto.
fn is_svg(name: &str, content_type: &str, bytes: &[u8]) -> bool {
    let name = name.to_ascii_lowercase();
    let name = name.split(['?', '#']).next().unwrap_or("");
    if name.ends_with(".svg") || name.ends_with(".svgz") || content_type.to_ascii_lowercase().contains("svg") {
        return true;
    }
    let head = String::from_utf8_lossy(&bytes[..bytes.len().min(512)]).to_ascii_lowercase();
    let head = head.trim_start_matches('\u{feff}').trim_start();
    head.starts_with("<svg") || (head.starts_with("<?xml") && head.contains("<svg"))
}

fn image(name: &str, source: Source) -> Result<Raster, String> {
    let (bytes, content_type, dir) = match source {
        Source::Remote(url) => {
            let r = crate::boundary::platform::http::get(&url, MAX_BYTES, TIMEOUT_MS)?;
            (r.body, r.content_type, None)
        }
        Source::Local(path) => {
            let meta = std::fs::metadata(&path).map_err(|_| format!("file non trovato: {}", path.display()))?;
            if meta.len() > MAX_BYTES as u64 {
                return Err("immagine troppo grande".into());
            }
            let bytes = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
            (bytes, String::new(), path.parent().map(Path::to_path_buf))
        }
    };
    if is_svg(name, &content_type, &bytes) {
        svg(&bytes, dir)
    } else {
        crate::boundary::platform::gfx::decode_image(&bytes)
    }
}

/// Font di sistema per il testo degli SVG: caricati una volta sola (operazione lenta).
fn fonts() -> Arc<resvg::usvg::fontdb::Database> {
    static DB: OnceLock<Arc<resvg::usvg::fontdb::Database>> = OnceLock::new();
    DB.get_or_init(|| {
        let mut db = resvg::usvg::fontdb::Database::new();
        db.load_system_fonts();
        db.set_sans_serif_family("Segoe UI");
        db.set_serif_family("Times New Roman");
        db.set_monospace_family("Consolas");
        Arc::new(db)
    })
    .clone()
}

/// Disegna un SVG con resvg, sovracampionato.
fn svg(bytes: &[u8], dir: Option<PathBuf>) -> Result<Raster, String> {
    use resvg::usvg::ImageHrefResolver;
    // Le figure dentro l'SVG si leggono dal disco, mai da una condivisione di rete.
    let files = ImageHrefResolver::default_string_resolver();
    let local = |href: &str| match href.trim_start().as_bytes() {
        [b'\\' | b'/', ..] => false,
        [letter, b':', ..] => !crate::boundary::platform::os::network_drive(*letter),
        _ => true,
    };
    let resolve_string = Box::new(move |href: &str, opt: &resvg::usvg::Options| local(href).then(|| files(href, opt)).flatten());
    let image_href_resolver = ImageHrefResolver { resolve_string, ..Default::default() };
    let opt = resvg::usvg::Options { resources_dir: dir, fontdb: fonts(), image_href_resolver, ..Default::default() };
    let tree = resvg::usvg::Tree::from_data(bytes, &opt).map_err(|e| format!("SVG non valido: {e}"))?;
    let size = tree.size();
    let (w, h) = (size.width(), size.height());
    if w <= 0.0 || h <= 0.0 {
        return Err("SVG senza dimensioni".into());
    }
    let scale = SUPERSAMPLE.min(MAX_SIDE / w).min(MAX_SIDE / h);
    let (pw, ph) = ((w * scale).ceil().max(1.0) as u32, (h * scale).ceil().max(1.0) as u32);
    let mut pixmap = resvg::tiny_skia::Pixmap::new(pw, ph).ok_or("SVG troppo grande")?;
    resvg::render(&tree, resvg::tiny_skia::Transform::from_scale(scale, scale), &mut pixmap.as_mut());
    Ok(Raster { w: pw, h: ph, pixels: rgba_to_bgra(pixmap.take()), scale })
}

/// tiny-skia lavora in RGBA premoltiplicato, Direct2D vuole BGRA premoltiplicato.
fn rgba_to_bgra(mut px: Vec<u8>) -> Vec<u8> {
    for p in px.as_chunks_mut::<4>().0 {
        p.swap(0, 2);
    }
    px
}

// ---------- Mermaid ----------

/// Sorgente con il tema scelto: se il diagramma non dichiara già una configurazione
/// (`---` iniziale o direttiva `%%{init}`), si aggiunge il tema scuro o chiaro dell'app.
#[cfg_attr(not(feature = "mermaid"), allow(dead_code))]
fn themed(code: &str, dark: bool) -> String {
    let t = code.trim_start();
    if t.starts_with("---") || t.contains("%%{") {
        return code.to_string();
    }
    let theme = if dark { "dark" } else { "default" };
    format!("---\nconfig:\n  theme: {theme}\n---\n{code}")
}

/// I diagrammi Mermaid sono inclusi in questa build (feature `mermaid` di Cargo)?
pub const MERMAID: bool = cfg!(feature = "mermaid");

#[cfg(not(feature = "mermaid"))]
fn mermaid(_code: &str, _dark: bool) -> Result<Raster, String> {
    Err("diagrammi Mermaid non inclusi in questa build".into())
}

#[cfg(feature = "mermaid")]
fn mermaid(code: &str, dark: bool) -> Result<Raster, String> {
    use merman::svg::export::{RasterFitBox, RasterOptions};
    use merman::{OperationControl, PngRequest, RenderOutput, RenderRequest, Renderer, SvgRequest};
    let src = themed(code, dark);
    let options = RasterOptions::default().with_fit_to(RasterFitBox::contain(MAX_SIDE as u32, MAX_SIDE as u32)).with_scale(SUPERSAMPLE);
    let out = Renderer::new()
        .render(RenderRequest::png(&src, OperationControl::new(), PngRequest { svg: SvgRequest::default(), options }))
        .map_err(|e| format!("Mermaid: {e}"))?;
    let RenderOutput::Png(Some(png)) = out else {
        return Err("Mermaid: nessun diagramma riconosciuto".into());
    };
    let mut r = crate::boundary::platform::gfx::decode_image(png.bytes())?;
    r.scale = SUPERSAMPLE;
    Ok(r)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nomi_con_percentuali_a_caso() {
        assert_eq!(percent_decode("a%20b%C3%A8.png"), "a bè.png");
        for s in ["50%€.png", "50%_è.png", "100%", "%2", "%+1.png", "%è"] {
            assert_eq!(percent_decode(s), s);
        }
    }

    fn diagram(code: &str) -> Request {
        Request::Mermaid { code: code.into(), dark: true }
    }

    fn ready(bytes: usize) -> (Arc<Raster>, State) {
        let r = Arc::new(Raster { w: 1, h: 1, pixels: vec![0; bytes], scale: 1.0 });
        (r.clone(), State::Ready(r))
    }

    /// Oltre il tetto escono i più vecchi; resta chi è appena arrivato, chi è stato richiesto da
    /// poco e chi qualcuno sta ancora mostrando.
    #[test]
    fn la_cache_toglie_i_meno_usati_che_nessuno_mostra() {
        let mut cache = Cache::default();
        let shown = ready(40).0;
        cache.put(diagram("mostrato"), None, State::Ready(shown.clone()));
        for name in ["vecchio", "richiesto", "recente"] {
            cache.put(diagram(name), None, ready(40).1);
        }
        cache.put(diagram("in arrivo"), None, State::Loading);
        let used = cache.touch();
        cache.map.get_mut(&diagram("richiesto")).unwrap().used = used;
        cache.put(diagram("nuovo"), None, ready(40).1);
        cache.trim(&diagram("nuovo"), 130, 100);
        let mut left: Vec<&str> = cache.map.keys().map(|r| if let Request::Mermaid { code, .. } = r { code.as_str() } else { "" }).collect();
        left.sort_unstable();
        assert_eq!(left, ["in arrivo", "mostrato", "nuovo", "richiesto"]);
        // Sopra il tetto ma con il resto ancora in uso: esce solo quello che nessuno tiene.
        cache.trim(&diagram("richiesto"), 50, 100);
        assert!(!cache.map.contains_key(&diagram("nuovo")));
        assert_eq!(cache.map.len(), 3);
        drop(shown);
        cache.trim(&diagram("richiesto"), 50, 100);
        assert!(!cache.map.contains_key(&diagram("mostrato")));
    }

    /// Gli errori non hanno pixel: escono solo per il numero di voci.
    #[test]
    fn la_cache_ha_un_tetto_di_voci() {
        let mut cache = Cache::default();
        for i in 0..5 {
            cache.put(diagram(&i.to_string()), None, State::Failed("no".into()));
        }
        cache.trim(&diagram("4"), 1 << 20, 3);
        let mut left: Vec<&str> = cache.map.keys().map(|r| if let Request::Mermaid { code, .. } = r { code.as_str() } else { "" }).collect();
        left.sort_unstable();
        assert_eq!(left, ["2", "3", "4"]);
    }

    /// Un'immagine rigenerata dall'agente si rivede com'è adesso, e una citata prima di esistere
    /// compare quando nasce.
    #[test]
    fn un_file_cambiato_si_rilegge() {
        let file = std::env::temp_dir().join(format!("spritzer-asset-{}.svg", std::process::id()));
        let _ = std::fs::remove_file(&file);
        let req = Request::File(file.clone());
        let settled = || loop {
            match get(&req) {
                State::Loading => std::thread::sleep(std::time::Duration::from_millis(5)),
                s => break s,
            }
        };
        let svg = |w: u32| format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="10"/>"#);
        assert!(matches!(settled(), State::Failed(_)));
        for w in [9, 100] {
            std::fs::write(&file, svg(w)).unwrap();
            let State::Ready(r) = settled() else { panic!() };
            assert_eq!(r.w, w * 2);
        }
        std::fs::remove_file(&file).unwrap();
    }

    #[test]
    fn resolves_sources() {
        let base = Path::new("C:\\repo\\docs");
        assert_eq!(resolve("https://img.shields.io/x.svg", base), Ok(Source::Remote("https://img.shields.io/x.svg".into())));
        assert_eq!(resolve("//cdn.example.com/a.png", base), Ok(Source::Remote("https://cdn.example.com/a.png".into())));
        assert_eq!(resolve("./assets/a%20b.png?raw=true", base), Ok(Source::Local(PathBuf::from("C:\\repo\\docs\\assets/a b.png"))));
        assert_eq!(resolve("C:\\img\\x.png", base), Ok(Source::Local(PathBuf::from("C:\\img\\x.png"))));
        assert!(resolve("data:image/png;base64,AAAA", base).is_err());
        assert!(resolve("  ", base).is_err());
    }

    #[test]
    fn detects_svg() {
        assert!(is_svg("badge.svg?branch=main", "", b""));
        assert!(is_svg("https://img.shields.io/crates/v/x", "image/svg+xml;charset=utf-8", b""));
        assert!(is_svg("x", "", b"<?xml version=\"1.0\"?>\n<svg xmlns=\"\"></svg>"));
        assert!(!is_svg("logo.png", "image/png", b"\x89PNG"));
    }

    #[test]
    fn theme_only_when_not_configured() {
        assert!(themed("flowchart LR\nA-->B", true).starts_with("---\nconfig:\n  theme: dark"));
        assert_eq!(themed("---\nconfig:\n  theme: forest\n---\nflowchart LR", true), "---\nconfig:\n  theme: forest\n---\nflowchart LR");
        assert_eq!(themed("%%{init: {'theme':'neutral'}}%%\ngraph TD", false), "%%{init: {'theme':'neutral'}}%%\ngraph TD");
    }

    #[test]
    fn svg_is_rasterized_supersampled() {
        let r = svg(br##"<svg xmlns="http://www.w3.org/2000/svg" width="20" height="10"><rect width="20" height="10" fill="#ff0000"/></svg>"##, None).unwrap();
        assert_eq!((r.w, r.h, r.scale), (40, 20, 2.0));
        assert_eq!(r.size_dip(), (20.0, 10.0));
        // BGRA: rosso pieno = (0, 0, 255, 255).
        assert_eq!(&r.pixels[..4], &[0, 0, 255, 255]);
    }

    /// Usa la rete: `cargo test --bin spritzer remote_badge -- --ignored`.
    #[test]
    #[ignore]
    fn remote_badge() {
        let t = std::time::Instant::now();
        let r = prepare(&Request::Image { src: "https://img.shields.io/badge/build-passing-brightgreen.svg".into(), base: PathBuf::new() }).unwrap();
        eprintln!("badge {}x{} in {:?}", r.w, r.h, t.elapsed());
        assert!(r.h >= 20 && r.w > r.h);
    }

    /// Salva un diagramma in BMP per controllarlo a occhio:
    /// `$env:MD_DUMP='C:\percorso\out.bmp'; cargo test --bin spritzer dump_mermaid -- --ignored`.
    #[test]
    #[ignore]
    #[cfg(feature = "mermaid")]
    fn dump_mermaid() {
        let Ok(path) = std::env::var("MD_DUMP") else { return };
        let t = std::time::Instant::now();
        let r = mermaid("flowchart LR\n  A[Inizio] --> B{Scelta}\n  B -->|sì| C[Fine]\n  B -->|no| A", true).unwrap();
        eprintln!("mermaid {}x{} in {:?}", r.w, r.h, t.elapsed());
        // BMP a 32 bit dal basso verso l'alto: basta un'intestazione, senza dipendenze.
        let (w, h) = (r.w as usize, r.h as usize);
        let mut out = Vec::new();
        let size = 54 + w * h * 4;
        out.extend_from_slice(b"BM");
        out.extend_from_slice(&(size as u32).to_le_bytes());
        out.extend_from_slice(&[0; 4]);
        out.extend_from_slice(&54u32.to_le_bytes());
        out.extend_from_slice(&40u32.to_le_bytes());
        out.extend_from_slice(&(w as i32).to_le_bytes());
        out.extend_from_slice(&(-(h as i32)).to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&32u16.to_le_bytes());
        out.extend_from_slice(&[0; 24]);
        out.extend_from_slice(&r.pixels);
        std::fs::write(path, out).unwrap();
    }

    #[test]
    #[cfg(feature = "mermaid")]
    fn mermaid_renders_a_flowchart() {
        let r = mermaid("flowchart LR\n  A[Inizio] --> B[Fine]", true).unwrap();
        assert!(r.w > 50 && r.h > 10, "{}x{}", r.w, r.h);
        assert_eq!(r.scale, SUPERSAMPLE);
    }
}
