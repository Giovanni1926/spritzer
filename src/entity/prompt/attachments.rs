//! Allegati della finestra del prompt: riferimenti dal workspace (#182) e screenshot di una
//! regione dello schermo (#183).
//!
//! Nella finestra «Prima/Dopo» si trascinano file, cartelle o la selezione dell'albero dei file:
//! un file o una cartella aggiungono un riferimento (`file:inizio-fine` per un intervallo di
//! righe, `cartella/` per una cartella) e, tenendo `Ctrl`, il contenuto di un file come blocco
//! incluso. Uno screenshot di una regione dello schermo aggiunge un allegato immagine: il PNG
//! sta in `%LOCALAPPDATA%\spritzer\captures\` (la cattura interattiva e la scrittura su disco
//! stanno in `boundary::platform::capture`) e nel «Dopo» va il riferimento
//! `Screenshot: `<percorso>``. L'elenco si toglie con «×», tiene al massimo
//! [`MAX_ATTACHMENTS`] voci (riferimenti, blocchi e screenshot) e rifiuta con una nota un file
//! inesistente, un file binario o un allegato oltre il limite. All'invio i riferimenti e i
//! blocchi si aggiungono al testo del «Dopo» ([`Attachments::append_to`]).
//!
//! Qui il dominio è puro: non legge il disco. Il chiamante prepara un [`Candidate`] con
//! esistenza, tipo, contenuto ed eventuale intervallo; [`is_binary`] lo aiuta a riconoscere un
//! file binario dai byte e [`Candidate::from_bytes`] costruisce il candidato da quei byte.
//! Per gli screenshot: ritaglio della cattura, normalizzazione del trascinamento, miniatura,
//! nome/percorso del PNG, limiti di dimensione e codifica PNG (Rust puro con `flate2`, già nel
//! grafo).

use crate::entity::geom::Raster;
use crate::entity::i18n::{self, Lang};
use std::ffi::OsStr;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Numero massimo di allegati ammessi nella finestra (riferimenti, blocchi e screenshot).
pub const MAX_ATTACHMENTS: usize = 10;

/// Dimensione massima del PNG di uno screenshot (byte).
pub const MAX_SCREENSHOT_BYTES: usize = 10 * 1024 * 1024;

/// Pixel massimi di uno screenshot: stesso tetto della decodifica immagini, per non esaurire la
/// memoria con schermi enormi.
pub const MAX_SCREENSHOT_PIXELS: u64 = 40_000_000;

/// Dimensione massima della miniatura mostrata nel «Prima» (pixel).
pub const THUMB_MAX_W: u32 = 160;
pub const THUMB_MAX_H: u32 = 100;

/// Byte iniziali in cui si cerca lo zero che tradisce un file binario.
const BINARY_PROBE: usize = 8192;

/// Testo della nota per un file inesistente (`{}` è il percorso).
pub const NOTE_MISSING: &str = "{} non esiste: non aggiunto agli allegati";
/// Testo della nota per un file binario (`{}` è il percorso).
pub const NOTE_BINARY: &str = "{} è binario: non aggiunto agli allegati";
/// Testo della nota oltre il limite (`{}` sono il massimo e il percorso).
pub const NOTE_LIMIT: &str = "massimo {} allegati: {} non aggiunto";

/// Intervallo di righe 1-based, estremi inclusi (`file:inizio-fine`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Lines {
    pub start: u32,
    pub end: u32,
}

impl Lines {
    /// Intervallo normalizzato: `start` almeno 1 e `end` non prima di `start`.
    pub fn new(start: u32, end: u32) -> Self {
        let start = start.max(1);
        Self { start, end: end.max(start) }
    }

    /// Una sola riga.
    pub fn line(line: u32) -> Self {
        Self::new(line, line)
    }

    /// Riferimento nel formato `path:inizio-fine`.
    pub fn pointer(self, path: &str) -> String {
        format!("{}:{}-{}", path, self.start, self.end)
    }
}

/// Vero se i byte sembrano di un file binario: uno zero nei primi [`BINARY_PROBE`] byte o un
/// contenuto che non è testo UTF-8 valido.
pub fn is_binary(bytes: &[u8]) -> bool {
    if bytes.is_empty() {
        return false;
    }
    let probe = &bytes[..bytes.len().min(BINARY_PROBE)];
    probe.contains(&0) || std::str::from_utf8(bytes).is_err()
}

/// Voce pronta per il modello degli allegati, preparata dal chiamante dopo aver guardato il
/// file (esistenza, cartella, contenuto, eventuale selezione di righe).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Candidate {
    pub path: String,
    pub exists: bool,
    pub is_dir: bool,
    pub binary: bool,
    pub text: Option<String>,
    pub lines: Option<Lines>,
}

impl Candidate {
    /// File di testo esistente con il suo contenuto.
    pub fn file(path: impl Into<String>, text: impl Into<String>) -> Self {
        Self {
            path: path.into(),
            exists: true,
            is_dir: false,
            binary: false,
            text: Some(text.into()),
            lines: None,
        }
    }

    /// Cartella esistente.
    pub fn folder(path: impl Into<String>) -> Self {
        Self {
            path: path.into(),
            exists: true,
            is_dir: true,
            binary: false,
            text: None,
            lines: None,
        }
    }

    /// Percorso che non esiste nel workspace.
    pub fn missing(path: impl Into<String>) -> Self {
        Self {
            path: path.into(),
            exists: false,
            is_dir: false,
            binary: false,
            text: None,
            lines: None,
        }
    }

    /// File esistente letto dai suoi byte: riconosce un binario e, se è testo, ne conserva il
    /// contenuto.
    pub fn from_bytes(path: impl Into<String>, bytes: &[u8]) -> Self {
        let binary = is_binary(bytes);
        Self {
            path: path.into(),
            exists: true,
            is_dir: false,
            binary,
            text: if binary { None } else { Some(String::from_utf8_lossy(bytes).into_owned()) },
            lines: None,
        }
    }

    /// Associa l'intervallo di righe selezionato.
    pub fn with_lines(mut self, lines: Lines) -> Self {
        self.lines = Some(lines);
        self
    }

    /// Segna il candidato come file binario (per costruire una fixture senza byte).
    pub fn with_binary(mut self) -> Self {
        self.binary = true;
        self.text = None;
        self
    }
}

/// Rettangolo di ritaglio in pixel dell'immagine (origine in alto a sinistra).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Crop {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
}

/// Perché uno screenshot non si può allegare; il messaggio è tradotto con `i18n`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ScreenshotError {
    /// Immagine senza pixel.
    Empty,
    /// Dimensioni oltre [`MAX_SCREENSHOT_PIXELS`].
    TooLarge { w: u32, h: u32 },
    /// Pixel mancanti o incoerenti con le dimensioni.
    InvalidRaster,
    /// PNG più grande di [`MAX_SCREENSHOT_BYTES`].
    PngTooLarge { bytes: usize },
    /// Già [`MAX_ATTACHMENTS`] allegati nel prompt.
    TooManyAttachments,
}

impl ScreenshotError {
    /// Testo localizzato nella lingua dell'interfaccia.
    pub fn message(&self) -> String {
        self.message_lang(i18n::lang())
    }

    /// Testo localizzato in una lingua esplicita.
    pub fn message_lang(&self, lang: Lang) -> String {
        match self {
            Self::Empty => i18n::fill_lang(lang, "Lo screenshot è vuoto.", &[]),
            Self::TooLarge { w, h } => {
                let size = format!("{w}×{h}");
                i18n::fill_lang(lang, "Lo screenshot è troppo grande ({}): riduci la regione.", &[&size])
            }
            Self::InvalidRaster => i18n::fill_lang(lang, "Lo screenshot non è valido.", &[]),
            Self::PngTooLarge { bytes } => {
                let (bytes, max) = (bytes.to_string(), MAX_SCREENSHOT_BYTES.to_string());
                i18n::fill_lang(
                    lang,
                    "Lo screenshot è troppo grande ({} byte): il massimo è {} byte.",
                    &[&bytes, &max],
                )
            }
            Self::TooManyAttachments => {
                let max = MAX_ATTACHMENTS.to_string();
                i18n::fill_lang(
                    lang,
                    "Hai già {} allegati: togli qualcosa prima di aggiungere lo screenshot.",
                    &[&max],
                )
            }
        }
    }
}

impl std::fmt::Display for ScreenshotError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message())
    }
}

impl std::error::Error for ScreenshotError {}

/// Controlla che `img` sia un raster non vuoto, con i pixel giusti e nei limiti di uno screenshot.
pub fn check_raster(img: &Raster) -> Result<(), ScreenshotError> {
    if img.w == 0 || img.h == 0 {
        return Err(ScreenshotError::Empty);
    }
    let pixels = img.w as u64 * img.h as u64;
    if pixels > MAX_SCREENSHOT_PIXELS {
        return Err(ScreenshotError::TooLarge { w: img.w, h: img.h });
    }
    if img.pixels.len() as u64 != pixels * 4 {
        return Err(ScreenshotError::InvalidRaster);
    }
    Ok(())
}

/// Ritaglia `src` al rettangolo (`x`, `y`, `w`, `h`) in pixel. `None` se il rettangolo è vuoto,
/// esce dall'immagine o il raster non è valido.
pub fn crop(src: &Raster, x: u32, y: u32, w: u32, h: u32) -> Option<Raster> {
    check_raster(src).ok()?;
    if w == 0 || h == 0 {
        return None;
    }
    let x1 = x.checked_add(w)?;
    let y1 = y.checked_add(h)?;
    if x1 > src.w || y1 > src.h {
        return None;
    }
    let row = src.w as usize * 4;
    let crop_row = w as usize * 4;
    let mut pixels = Vec::with_capacity(crop_row * h as usize);
    for yy in y..y1 {
        let start = yy as usize * row + x as usize * 4;
        pixels.extend_from_slice(&src.pixels[start..start + crop_row]);
    }
    Some(Raster { w, h, pixels, scale: src.scale })
}

/// Trasforma un trascinamento da `start` a `end` (pixel della cattura, anche fuori dai bordi o
/// negativi) nel rettangolo normalizzato dentro `w`×`h`: `None` se l'intersezione è vuota.
pub fn drag_crop(start: (i32, i32), end: (i32, i32), w: u32, h: u32) -> Option<Crop> {
    if w == 0 || h == 0 {
        return None;
    }
    let (max_x, max_y) = (w as i64, h as i64);
    let x0 = (start.0 as i64).min(end.0 as i64).clamp(0, max_x);
    let x1 = (start.0 as i64).max(end.0 as i64).clamp(0, max_x);
    let y0 = (start.1 as i64).min(end.1 as i64).clamp(0, max_y);
    let y1 = (start.1 as i64).max(end.1 as i64).clamp(0, max_y);
    if x1 <= x0 || y1 <= y0 {
        return None;
    }
    Some(Crop { x: x0 as u32, y: y0 as u32, w: (x1 - x0) as u32, h: (y1 - y0) as u32 })
}

/// Dimensione della miniatura di `w`×`h` dentro `max_w`×`max_h`: proporzioni conservate, mai
/// ingrandita. `None` se immagine o massimo sono vuoti.
pub fn thumbnail_size(w: u32, h: u32, max_w: u32, max_h: u32) -> Option<(u32, u32)> {
    if w == 0 || h == 0 || max_w == 0 || max_h == 0 {
        return None;
    }
    if w <= max_w && h <= max_h {
        return Some((w, h));
    }
    // La scala limitante si confronta con gli interi (niente float): max_w/w contro max_h/h.
    if max_w as u64 * h as u64 <= max_h as u64 * w as u64 {
        let tw = max_w.max(1);
        let th = ((h as u64 * max_w as u64 + w as u64 / 2) / w as u64).max(1).min(max_h as u64) as u32;
        Some((tw, th))
    } else {
        let th = max_h.max(1);
        let tw = ((w as u64 * max_h as u64 + h as u64 / 2) / h as u64).max(1).min(max_w as u64) as u32;
        Some((tw, th))
    }
}

/// Miniatura di `src` dentro `max_w`×`max_h` pixel: riduce con la media dei pixel coperti (BGRA
/// premoltiplicato), mai ingrandisce. Raster non valido → raster vuoto.
pub fn thumbnail(src: &Raster, max_w: u32, max_h: u32) -> Raster {
    if check_raster(src).is_err() {
        return Raster { w: 0, h: 0, pixels: Vec::new(), scale: 1.0 };
    }
    let Some((tw, th)) = thumbnail_size(src.w, src.h, max_w, max_h) else {
        return Raster { w: 0, h: 0, pixels: Vec::new(), scale: 1.0 };
    };
    if (tw, th) == (src.w, src.h) {
        return src.clone();
    }
    let (sw, sh) = (src.w as u64, src.h as u64);
    let mut pixels = vec![0u8; tw as usize * th as usize * 4];
    for ty in 0..th as u64 {
        let y0 = ty * sh / th as u64;
        let y1 = (((ty + 1) * sh / th as u64).max(y0 + 1)).min(sh);
        for tx in 0..tw as u64 {
            let x0 = tx * sw / tw as u64;
            let x1 = (((tx + 1) * sw / tw as u64).max(x0 + 1)).min(sw);
            let mut sum = [0u64; 4];
            let mut n = 0u64;
            for sy in y0..y1 {
                for sx in x0..x1 {
                    let i = ((sy * sw + sx) * 4) as usize;
                    for c in 0..4 {
                        sum[c] += src.pixels[i + c] as u64;
                    }
                    n += 1;
                }
            }
            let o = ((ty * tw as u64 + tx) * 4) as usize;
            for c in 0..4 {
                pixels[o + c] = ((sum[c] + n / 2) / n.max(1)) as u8;
            }
        }
    }
    Raster { w: tw, h: th, pixels, scale: 1.0 }
}

/// Miniatura di uno screenshot per l'anteprima nel «Prima» (`THUMB_MAX_W`×`THUMB_MAX_H`).
pub fn screenshot_thumbnail(src: &Raster) -> Raster {
    thumbnail(src, THUMB_MAX_W, THUMB_MAX_H)
}

/// Cartella degli screenshot catturati: `%LOCALAPPDATA%\spritzer\captures`.
pub fn captures_dir() -> PathBuf {
    captures_dir_in(std::env::var_os("LOCALAPPDATA").as_deref())
}

/// Cartella degli screenshot dalla variabile `LOCALAPPDATA` (per i test): senza la variabile (o
/// vuota) ripiega in `spritzer\captures` sotto la cartella temporanea.
pub fn captures_dir_in(local_appdata: Option<&OsStr>) -> PathBuf {
    let base = local_appdata
        .map(PathBuf::from)
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(std::env::temp_dir);
    base.join("spritzer").join("captures")
}

/// Percorso di un nuovo screenshot al tempo `now_ms` (millisecondi Unix): `screenshot-<ms>.png`,
/// con `-2`, `-3`… se il nome è già occupato in `dir`.
pub fn capture_path(dir: &Path, now_ms: u128) -> PathBuf {
    let first = dir.join(format!("screenshot-{now_ms}.png"));
    if !first.exists() {
        return first;
    }
    for n in 2u32.. {
        let p = dir.join(format!("screenshot-{now_ms}-{n}.png"));
        if !p.exists() {
            return p;
        }
    }
    unreachable!()
}

/// Istante corrente in millisecondi Unix (per il nome del PNG).
pub fn now_ms() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0)
}

/// Riga di riferimento a uno screenshot per il «Dopo», messa in coda all'invio: il percorso del
/// PNG fra backtick, con il marcatore `Screenshot:`.
pub fn screenshot_reference(path: &Path) -> String {
    format!("Screenshot: `{}`", path.display())
}

/// Codifica `img` in PNG (RGBA 8 bit, senza perdita): errore se il raster non è valido o se il
/// PNG supera [`MAX_SCREENSHOT_BYTES`].
pub fn encode_png(img: &Raster) -> Result<Vec<u8>, ScreenshotError> {
    encode_png_limit(img, MAX_SCREENSHOT_BYTES)
}

/// Come [`encode_png`], con un tetto sui byte del PNG (per i test).
pub fn encode_png_limit(img: &Raster, max_bytes: usize) -> Result<Vec<u8>, ScreenshotError> {
    check_raster(img)?;
    let mut out = Vec::new();
    out.extend_from_slice(&[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a]);
    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&img.w.to_be_bytes());
    ihdr.extend_from_slice(&img.h.to_be_bytes());
    // 8 bit per canale, RGBA, deflate, filtro standard, non interlacciato.
    ihdr.extend_from_slice(&[8, 6, 0, 0, 0]);
    png_chunk(&mut out, b"IHDR", &ihdr);
    // Righe con filtro 0 (None): da BGRA premoltiplicato a RGBA non premoltiplicato.
    let row_len = img.w as usize * 4;
    let mut raw = Vec::with_capacity((row_len + 1) * img.h as usize);
    for row in img.pixels.chunks_exact(row_len) {
        raw.push(0);
        for px in row.chunks_exact(4) {
            let (b, g, r, a) = (px[0], px[1], px[2], px[3]);
            let (r, g, b) = if a == 255 {
                (r, g, b)
            } else if a == 0 {
                (0, 0, 0)
            } else {
                let un = |c: u8| ((c as u32 * 255 + a as u32 / 2) / a as u32).min(255) as u8;
                (un(r), un(g), un(b))
            };
            raw.extend_from_slice(&[r, g, b, a]);
        }
    }
    let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
    z.write_all(&raw).map_err(|_| ScreenshotError::InvalidRaster)?;
    let idat = z.finish().map_err(|_| ScreenshotError::InvalidRaster)?;
    png_chunk(&mut out, b"IDAT", &idat);
    png_chunk(&mut out, b"IEND", &[]);
    if out.len() > max_bytes {
        return Err(ScreenshotError::PngTooLarge { bytes: out.len() });
    }
    Ok(out)
}

fn png_chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    let mut crc = flate2::Crc::new();
    crc.update(kind);
    crc.update(data);
    out.extend_from_slice(&crc.sum().to_be_bytes());
}

/// Screenshot allegato al prompt: il PNG su disco e la miniatura per il «Prima». L'immagine
/// intera non resta in memoria dopo il salvataggio.
#[derive(Clone, Debug, PartialEq)]
pub struct Screenshot {
    /// Percorso del PNG salvato (in `%LOCALAPPDATA%\spritzer\captures\`).
    pub path: PathBuf,
    pub width: u32,
    pub height: u32,
    /// Dimensione del PNG in byte.
    pub bytes: usize,
    /// Miniatura per l'anteprima nel «Prima» (al più `THUMB_MAX_W`×`THUMB_MAX_H`).
    pub thumb: Arc<Raster>,
}

impl Screenshot {
    /// Costruisce l'allegato da una cattura già salvata in `path` come PNG di `bytes` byte.
    pub fn new(path: PathBuf, image: &Raster, bytes: usize) -> Result<Self, ScreenshotError> {
        check_raster(image)?;
        if bytes > MAX_SCREENSHOT_BYTES {
            return Err(ScreenshotError::PngTooLarge { bytes });
        }
        Ok(Self {
            path,
            width: image.w,
            height: image.h,
            bytes,
            thumb: Arc::new(screenshot_thumbnail(image)),
        })
    }

    /// Riga di riferimento per il «Dopo»: [`screenshot_reference`] sul percorso del PNG.
    pub fn reference(&self) -> String {
        screenshot_reference(&self.path)
    }
}

/// Controlla il limite di allegati: `existing` è quanti ce ne sono già nel prompt.
pub fn ensure_can_add(existing: usize) -> Result<(), ScreenshotError> {
    if existing >= MAX_ATTACHMENTS {
        Err(ScreenshotError::TooManyAttachments)
    } else {
        Ok(())
    }
}

/// Tipo di allegato nell'elenco.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    /// Riferimento a un file intero.
    File,
    /// Riferimento a una cartella.
    Folder,
    /// Riferimento a un intervallo di righe (`file:inizio-fine`).
    Range,
    /// Contenuto incluso come blocco nel «Dopo» (`Ctrl`).
    Content,
    /// Screenshot di una regione dello schermo (PNG in `captures\`).
    Screenshot,
}

/// Voce dell'elenco degli allegati.
#[derive(Clone, Debug, PartialEq)]
pub struct Attachment {
    pub path: String,
    pub kind: Kind,
    pub lines: Option<Lines>,
    pub content: Option<String>,
    /// Screenshot completo (dimensioni, byte e miniatura) per `Kind::Screenshot`.
    pub screenshot: Option<Screenshot>,
}

impl Attachment {
    /// Riferimento breve: `path`, `path:inizio-fine`, `cartella/` o `Screenshot: `<percorso>``.
    pub fn reference(&self) -> String {
        match self.kind {
            Kind::File | Kind::Content => self.path.clone(),
            Kind::Folder => folder_reference(&self.path),
            Kind::Range => match self.lines {
                Some(lines) => lines.pointer(&self.path),
                None => self.path.clone(),
            },
            Kind::Screenshot => screenshot_reference(Path::new(&self.path)),
        }
    }

    /// Testo da mostrare nella riga dell'elenco (con «×» per rimuoverla).
    pub fn label(&self) -> String {
        match self.kind {
            Kind::Content => i18n::fill("contenuto di {}", &[&self.reference()]),
            _ => self.reference(),
        }
    }

    /// Testo che l'allegato aggiunge al «Dopo»: il riferimento o il blocco con il contenuto.
    pub fn prompt_text(&self) -> String {
        match self.kind {
            Kind::Content => {
                let content = self.content.as_deref().unwrap_or("").trim_end_matches(['\r', '\n']);
                format!("--- {} ---\n{}\n--- fine {} ---", self.path, content, self.path)
            }
            Kind::Screenshot => screenshot_reference(Path::new(&self.path)),
            _ => self.reference(),
        }
    }

    /// Lo screenshot della voce, se è uno screenshot.
    pub fn screenshot(&self) -> Option<&Screenshot> {
        self.screenshot.as_ref()
    }
}

fn folder_reference(path: &str) -> String {
    let p = path.replace('\\', "/");
    let p = p.trim_end_matches('/');
    format!("{p}/")
}

/// Motivo di una nota sugli allegati.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum NoteKind {
    Missing,
    Binary,
    Limit,
}

/// Nota prodotta da un allegato rifiutato.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Note {
    pub kind: NoteKind,
    pub path: String,
    /// Limite in vigore quando l'allegato è stato rifiutato.
    pub limit: usize,
}

impl Note {
    /// Testo localizzato nella lingua dell'interfaccia.
    pub fn message(&self) -> String {
        self.message_lang(i18n::lang())
    }

    /// Testo localizzato in una lingua esplicita.
    pub fn message_lang(&self, lang: Lang) -> String {
        match self.kind {
            NoteKind::Missing => i18n::fill_lang(lang, NOTE_MISSING, &[&self.path]),
            NoteKind::Binary => i18n::fill_lang(lang, NOTE_BINARY, &[&self.path]),
            NoteKind::Limit => {
                let max = self.limit.to_string();
                i18n::fill_lang(lang, NOTE_LIMIT, &[&max, &self.path])
            }
        }
    }
}

/// Elenco degli allegati della finestra, con le note degli ultimi rifiuti.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Attachments {
    items: Vec<Attachment>,
    notes: Vec<Note>,
    /// Limite scelto nelle impostazioni; `None` = [`MAX_ATTACHMENTS`].
    max: Option<usize>,
}

impl Attachments {
    pub fn new() -> Self {
        Self::default()
    }

    /// Voci nell'ordine in cui sono state aggiunte.
    pub fn items(&self) -> &[Attachment] {
        &self.items
    }

    /// Note dei rifiuti (file inesistente, binario, limite).
    pub fn notes(&self) -> &[Note] {
        &self.notes
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// Vero quando non si possono aggiungere altri allegati.
    pub fn is_full(&self) -> bool {
        self.items.len() >= self.limit()
    }

    /// Numero massimo di voci in vigore.
    pub fn limit(&self) -> usize {
        self.max.unwrap_or(MAX_ATTACHMENTS)
    }

    /// Limite dall'impostazione `prompt_max_attachments`; le voci già presenti restano.
    pub fn set_limit(&mut self, max: usize) {
        self.max = Some(max);
    }

    /// Copia in cui ogni contenuto incluso passa da `f` (oscuramento e riduzioni).
    pub fn map_content(&self, mut f: impl FnMut(&str) -> String) -> Self {
        self.map_content_indexed(|_, content| f(content))
    }

    /// Come [`Self::map_content`], passando anche l'indice della voce (per la posizione delle
    /// riduzioni nel «Dopo», #207).
    pub fn map_content_indexed(&self, mut f: impl FnMut(usize, &str) -> String) -> Self {
        let mut out = self.clone();
        for (i, item) in out.items.iter_mut().enumerate() {
            item.content = item.content.as_deref().map(|content| f(i, content));
        }
        out
    }

    /// Contenuto riletto di un file cambiato dopo l'allegato: aggiorna i blocchi di `path`.
    pub fn update_content(&mut self, path: &str, text: &str) {
        for item in self.items.iter_mut().filter(|i| i.kind == Kind::Content && i.path == path) {
            item.content = Some(match item.lines {
                Some(lines) => slice_lines(text, lines),
                None => text.to_string(),
            });
        }
    }

    /// Toglie la voce all'indice (il pulsante «×» dell'elenco). `None` se l'indice non esiste.
    pub fn remove(&mut self, index: usize) -> Option<Attachment> {
        (index < self.items.len()).then(|| self.items.remove(index))
    }

    pub fn clear(&mut self) {
        self.items.clear();
    }

    pub fn clear_notes(&mut self) {
        self.notes.clear();
    }

    /// Aggiunge un candidato; `include_content` è vero tenendo `Ctrl` (blocco incluso).
    ///
    /// Restituisce l'indice della nuova voce, oppure `None` dopo aver messo in [`Self::notes`]
    /// la nota del rifiuto (inesistente, binario o limite raggiunto).
    pub fn add(&mut self, candidate: Candidate, include_content: bool) -> Option<usize> {
        if !candidate.exists {
            self.notes.push(Note { kind: NoteKind::Missing, path: candidate.path, limit: self.limit() });
            return None;
        }
        if candidate.binary {
            self.notes.push(Note { kind: NoteKind::Binary, path: candidate.path, limit: self.limit() });
            return None;
        }
        if self.is_full() {
            self.notes.push(Note { kind: NoteKind::Limit, path: candidate.path, limit: self.limit() });
            return None;
        }
        let (kind, content, lines) = if candidate.is_dir {
            // Una cartella resta un riferimento anche tenendo Ctrl: non ha un unico contenuto.
            (Kind::Folder, None, None)
        } else if include_content {
            let text = candidate.text.unwrap_or_default();
            let content = match candidate.lines {
                Some(lines) => slice_lines(&text, lines),
                None => text,
            };
            (Kind::Content, Some(content), candidate.lines)
        } else if let Some(lines) = candidate.lines {
            (Kind::Range, None, Some(lines))
        } else {
            (Kind::File, None, None)
        };
        self.items.push(Attachment { path: candidate.path, kind, lines, content, screenshot: None });
        Some(self.items.len() - 1)
    }

    /// Controlla se c'è posto per uno screenshot (stesso limite degli altri allegati, anche
    /// quello scelto nelle impostazioni).
    pub fn can_add_screenshot(&self) -> Result<(), ScreenshotError> {
        if self.is_full() {
            Err(ScreenshotError::TooManyAttachments)
        } else {
            Ok(())
        }
    }

    /// Aggiunge uno screenshot all'elenco: rispetta lo stesso limite di [`MAX_ATTACHMENTS`],
    /// annotando il rifiuto in [`Self::notes`] come per gli altri allegati.
    pub fn add_screenshot(&mut self, shot: Screenshot) -> Result<usize, ScreenshotError> {
        let path = shot.path.display().to_string();
        if self.is_full() {
            self.notes.push(Note { kind: NoteKind::Limit, path, limit: self.limit() });
            return Err(ScreenshotError::TooManyAttachments);
        }
        if shot.width == 0 || shot.height == 0 {
            return Err(ScreenshotError::Empty);
        }
        let pixels = shot.width as u64 * shot.height as u64;
        if pixels > MAX_SCREENSHOT_PIXELS {
            return Err(ScreenshotError::TooLarge { w: shot.width, h: shot.height });
        }
        if shot.bytes > MAX_SCREENSHOT_BYTES {
            return Err(ScreenshotError::PngTooLarge { bytes: shot.bytes });
        }
        self.items.push(Attachment {
            path,
            kind: Kind::Screenshot,
            lines: None,
            content: None,
            screenshot: Some(shot),
        });
        Ok(self.items.len() - 1)
    }

    /// Testo di tutti gli allegati come appare nel «Dopo», uno per riga (i blocchi su più righe).
    pub fn prompt_text(&self) -> String {
        self.items.iter().map(Attachment::prompt_text).collect::<Vec<_>>().join("\n")
    }

    /// Il «Dopo»: il prompt con i riferimenti e i blocchi degli allegati in coda. Senza allegati
    /// il prompt resta identico.
    pub fn append_to(&self, prompt: &str) -> String {
        let extra = self.prompt_text();
        if extra.is_empty() {
            return prompt.to_string();
        }
        if prompt.is_empty() {
            return extra;
        }
        if prompt.ends_with('\n') {
            format!("{prompt}{extra}")
        } else {
            format!("{prompt}\n\n{extra}")
        }
    }
}

/// Righe `lines` (1-based, estremi inclusi) di `text`, unite con `\n`.
pub fn slice_lines(text: &str, lines: Lines) -> String {
    text.lines()
        .enumerate()
        .filter(|(i, _)| {
            let n = *i as u32 + 1;
            n >= lines.start && n <= lines.end
        })
        .map(|(_, line)| line)
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_e_cartella_diventano_riferimenti() {
        let mut a = Attachments::new();
        assert_eq!(a.add(Candidate::file("src/lib.rs", "pub fn main() {}"), false), Some(0));
        assert_eq!(a.add(Candidate::folder(r"docs\kb"), false), Some(1));
        assert_eq!(a.len(), 2);
        assert_eq!(a.items()[0].kind, Kind::File);
        assert_eq!(a.items()[0].reference(), "src/lib.rs");
        assert_eq!(a.items()[1].kind, Kind::Folder);
        assert_eq!(a.items()[1].reference(), "docs/kb/");
        assert_eq!(a.prompt_text(), "src/lib.rs\ndocs/kb/");
        assert_eq!(a.append_to("Sistema il bug."), "Sistema il bug.\n\nsrc/lib.rs\ndocs/kb/");
    }

    #[test]
    fn selezione_di_righe_diventa_riferimento_con_intervallo() {
        let mut a = Attachments::new();
        let c = Candidate::file("src/main.rs", "uno\ndue\ntre\nquattro\ncinque\n").with_lines(Lines::new(2, 4));
        assert_eq!(a.add(c, false), Some(0));
        let item = &a.items()[0];
        assert_eq!(item.kind, Kind::Range);
        assert_eq!(item.label(), "src/main.rs:2-4");
        assert_eq!(a.prompt_text(), "src/main.rs:2-4");
        // Con Ctrl si include solo l'intervallo scelto.
        let mut b = Attachments::new();
        let c = Candidate::file("src/main.rs", "uno\ndue\ntre\nquattro\ncinque\n").with_lines(Lines::line(3));
        assert_eq!(b.add(c, true), Some(0));
        assert_eq!(b.items()[0].kind, Kind::Content);
        assert_eq!(b.items()[0].content.as_deref(), Some("tre"));
        assert!(b.prompt_text().contains("--- src/main.rs ---\ntre\n--- fine src/main.rs ---"));
    }

    #[test]
    fn ctrl_include_il_contenuto_come_blocco() {
        let mut a = Attachments::new();
        let c = Candidate::file("src/formatta.rs", "fn f() {\n    1\n}\n");
        assert_eq!(a.add(c, true), Some(0));
        let item = &a.items()[0];
        assert_eq!(item.kind, Kind::Content);
        assert_eq!(item.label(), "contenuto di src/formatta.rs");
        let dopo = a.append_to("Spiega questa funzione.");
        assert!(dopo.starts_with("Spiega questa funzione.\n\n--- src/formatta.rs ---\nfn f() {"));
        assert!(dopo.ends_with("--- fine src/formatta.rs ---"));
    }

    #[test]
    fn rimozione_con_x_per_indice() {
        let mut a = Attachments::new();
        a.add(Candidate::file("a.rs", "a"), false);
        a.add(Candidate::file("b.rs", "b"), false);
        a.add(Candidate::folder("cartella"), false);
        let removed = a.remove(1).expect("voce rimossa");
        assert_eq!(removed.path, "b.rs");
        assert_eq!(a.items().iter().map(|i| i.path.as_str()).collect::<Vec<_>>(), vec!["a.rs", "cartella"]);
        assert_eq!(a.remove(9), None);
        assert_eq!(a.len(), 2);
    }

    #[test]
    fn fixture_binaria_produce_nota_senza_allegato() {
        let png = [0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x01];
        assert!(is_binary(&png));
        assert!(!is_binary("testo normale\ncon accenti è".as_bytes()));
        assert!(!is_binary(b""));
        let mut a = Attachments::new();
        let c = Candidate::from_bytes("assets/logo.png", &png);
        assert_eq!(a.add(c, true), None);
        assert!(a.is_empty());
        assert_eq!(a.notes().len(), 1);
        assert_eq!(a.notes()[0].kind, NoteKind::Binary);
        assert_eq!(a.notes()[0].path, "assets/logo.png");
        assert!(a.notes()[0].message().contains("binario"));
        assert!(a.notes()[0].message_lang(Lang::En).contains("binary"));
    }

    #[test]
    fn file_inesistente_produce_nota_senza_allegato() {
        let mut a = Attachments::new();
        assert_eq!(a.add(Candidate::missing("src/manca.rs"), false), None);
        assert_eq!(a.add(Candidate::missing("src/anche_ctrl.rs"), true), None);
        assert!(a.is_empty());
        assert_eq!(a.notes().len(), 2);
        assert!(a.notes().iter().all(|n| n.kind == NoteKind::Missing));
        assert!(a.notes()[0].message().contains("non esiste"));
        assert!(a.notes()[0].message().contains("src/manca.rs"));
        assert!(a.notes()[0].message_lang(Lang::En).contains("does not exist"));
    }

    #[test]
    fn limite_di_dieci_allegati() {
        let mut a = Attachments::new();
        for i in 0..MAX_ATTACHMENTS {
            assert_eq!(a.add(Candidate::file(format!("f{i}.rs"), "x"), false), Some(i));
        }
        assert!(a.is_full());
        assert_eq!(a.add(Candidate::file("undici.rs", "x"), false), None);
        assert_eq!(a.len(), MAX_ATTACHMENTS);
        let last = a.notes().last().expect("nota limite");
        assert_eq!(last.kind, NoteKind::Limit);
        assert_eq!(last.path, "undici.rs");
        assert!(last.message().contains("10"));
        assert!(last.message_lang(Lang::En).contains("at most 10"));
        // Togliendo una voce ce ne sta una nuova.
        assert!(a.remove(0).is_some());
        assert!(!a.is_full());
        assert_eq!(a.add(Candidate::file("nuovo.rs", "x"), false), Some(MAX_ATTACHMENTS - 1));
        assert_eq!(a.len(), MAX_ATTACHMENTS);
    }

    #[test]
    fn cartella_con_ctrl_resta_riferimento() {
        let mut a = Attachments::new();
        assert_eq!(a.add(Candidate::folder("src"), true), Some(0));
        assert_eq!(a.items()[0].kind, Kind::Folder);
        assert_eq!(a.prompt_text(), "src/");
    }

    #[test]
    fn dopo_invariato_senza_allegati() {
        let a = Attachments::new();
        assert_eq!(a.prompt_text(), "");
        assert_eq!(a.append_to("Solo testo"), "Solo testo");
        assert_eq!(a.append_to(""), "");
    }

    #[test]
    fn piu_allegati_e_blocchi_nel_dopo() {
        let mut a = Attachments::new();
        a.add(Candidate::file("src/a.rs", "x"), false);
        a.add(Candidate::folder("src/dir"), false);
        a.add(Candidate::file("src/b.rs", "let b = 1;"), true);
        let dopo = a.append_to("Controlla.\n");
        assert!(dopo.starts_with("Controlla.\nsrc/a.rs\nsrc/dir/\n--- src/b.rs ---"));
        assert!(dopo.contains("--- src/b.rs ---\nlet b = 1;\n--- fine src/b.rs ---"));
    }

    #[test]
    fn limite_configurabile_nella_nota() {
        let mut a = Attachments::new();
        a.set_limit(2);
        for f in ["a", "b", "c"] {
            a.add(Candidate::file(f, "x"), false);
        }
        assert_eq!(a.len(), 2);
        assert!(a.notes()[0].message_lang(Lang::En).contains("at most 2"));
    }

    #[test]
    fn contenuto_mappato_e_riletto() {
        let mut a = Attachments::new();
        a.add(Candidate::file("a.rs", "uno\ndue\ntre").with_lines(Lines::line(2)), true);
        a.add(Candidate::file("b.rs", "x"), false);
        let mapped = a.map_content(str::to_uppercase);
        assert_eq!(mapped.items()[0].content.as_deref(), Some("DUE"));
        assert_eq!(a.items()[0].content.as_deref(), Some("due"));
        a.update_content("a.rs", "uno\nnuovo\ntre");
        a.update_content("b.rs", "ignorato");
        assert_eq!(a.items()[0].content.as_deref(), Some("nuovo"));
        assert_eq!(a.items()[1].content, None);
    }

    #[test]
    fn slice_lines_estremi_inclusi() {
        let text = "a\nb\nc\nd\n";
        assert_eq!(slice_lines(text, Lines::new(2, 3)), "b\nc");
        assert_eq!(slice_lines(text, Lines::new(10, 20)), "");
        assert_eq!(Lines::new(0, 0).pointer("f"), "f:1-1");
        assert_eq!(Lines::new(5, 2).pointer("f"), "f:5-5");
    }

    fn raster(w: u32, h: u32, px: &[[u8; 4]]) -> Raster {
        assert_eq!(px.len(), (w * h) as usize);
        let pixels = px.iter().flatten().copied().collect();
        Raster { w, h, pixels, scale: 1.0 }
    }

    #[test]
    fn ritaglio_di_una_regione() {
        // 3×2: ogni pixel ha un valore distinto.
        let src = raster(
            3,
            2,
            &[[1, 0, 0, 255], [2, 0, 0, 255], [3, 0, 0, 255], [4, 0, 0, 255], [5, 0, 0, 255], [6, 0, 0, 255]],
        );
        let c = crop(&src, 1, 0, 2, 1).unwrap();
        assert_eq!((c.w, c.h), (2, 1));
        assert_eq!(c.pixels, [2, 0, 0, 255, 3, 0, 0, 255]);
        let c = crop(&src, 0, 1, 3, 1).unwrap();
        assert_eq!(c.pixels, [4, 0, 0, 255, 5, 0, 0, 255, 6, 0, 0, 255]);
        // Un solo pixel e l'immagine intera.
        let c = crop(&src, 2, 1, 1, 1).unwrap();
        assert_eq!(c.pixels, [6, 0, 0, 255]);
        assert_eq!(crop(&src, 0, 0, 3, 2).unwrap(), src);
    }

    #[test]
    fn ritaglio_fuori_dai_bordi_o_vuoto() {
        let src = raster(2, 2, &[[1, 2, 3, 255]; 4]);
        assert!(crop(&src, 0, 0, 0, 1).is_none());
        assert!(crop(&src, 0, 0, 1, 0).is_none());
        assert!(crop(&src, 2, 0, 1, 1).is_none());
        assert!(crop(&src, 1, 1, 2, 1).is_none());
        assert!(crop(&src, u32::MAX, 0, 2, 1).is_none());
        // Raster incoerente.
        let bad = Raster { w: 2, h: 2, pixels: vec![0; 4], scale: 1.0 };
        assert!(crop(&bad, 0, 0, 1, 1).is_none());
    }

    #[test]
    fn trascinamento_normalizzato_e_limitato() {
        // Da in basso a destra verso l'alto a sinistra.
        assert_eq!(drag_crop((30, 40), (10, 15), 100, 50), Some(Crop { x: 10, y: 15, w: 20, h: 25 }));
        // Trascinato oltre i bordi: tagliato all'immagine.
        assert_eq!(drag_crop((-20, -5), (150, 80), 100, 50), Some(Crop { x: 0, y: 0, w: 100, h: 50 }));
        assert_eq!(drag_crop((90, 45), (200, 90), 100, 50), Some(Crop { x: 90, y: 45, w: 10, h: 5 }));
        // Click senza trascinamento o interamente fuori: nessuna regione.
        assert_eq!(drag_crop((10, 10), (10, 10), 100, 50), None);
        assert_eq!(drag_crop((-10, -10), (-2, -2), 100, 50), None);
        assert_eq!(drag_crop((0, 0), (1, 1), 0, 50), None);
    }

    #[test]
    fn dimensioni_della_miniatura() {
        assert_eq!(thumbnail_size(800, 600, 160, 100), Some((133, 100)));
        assert_eq!(thumbnail_size(1000, 500, 160, 100), Some((160, 80)));
        assert_eq!(thumbnail_size(500, 1000, 160, 100), Some((50, 100)));
        // Mai ingrandita.
        assert_eq!(thumbnail_size(100, 50, 160, 100), Some((100, 50)));
        assert_eq!(thumbnail_size(1, 1, 1, 1), Some((1, 1)));
        assert_eq!(thumbnail_size(0, 10, 160, 100), None);
        assert_eq!(thumbnail_size(10, 10, 0, 100), None);
    }

    #[test]
    fn miniatura_media_a_riquadri() {
        // 4×2: ogni pixel un colore distinto; miniatura 2×1 media i blocchi 2×2.
        let mut px = Vec::new();
        for y in 0..2u8 {
            for x in 0..4u8 {
                let v = y * 40 + x * 10;
                px.push([v, v + 1, v + 2, 255]);
            }
        }
        let src = raster(4, 2, &px);
        let t = thumbnail(&src, 2, 1);
        assert_eq!((t.w, t.h), (2, 1));
        // Primo blocco: (0,1,2), (10,11,12), (40,41,42), (50,51,52) → medie 25,26,27.
        assert_eq!(t.pixels[..4], [25, 26, 27, 255]);
        // Secondo blocco: (20,21,22), (30,31,32), (60,61,62), (70,71,72) → medie 45,46,47.
        assert_eq!(t.pixels[4..8], [45, 46, 47, 255]);
        // Già dentro il massimo: è la stessa immagine.
        assert_eq!(thumbnail(&src, 160, 100), src);
        // Raster non valido: miniatura vuota.
        let bad = Raster { w: 2, h: 2, pixels: Vec::new(), scale: 1.0 };
        let empty = thumbnail(&bad, 160, 100);
        assert_eq!((empty.w, empty.h, empty.pixels.len()), (0, 0, 0));
    }

    #[test]
    fn miniatura_di_screenshot() {
        let src = raster(800, 600, &vec![[10, 20, 30, 255]; 800 * 600]);
        let t = screenshot_thumbnail(&src);
        assert_eq!((t.w, t.h), (133, 100));
        assert_eq!(t.pixels.len(), 133 * 100 * 4);
    }

    #[test]
    fn limite_dimensioni_dell_immagine() {
        let ok = raster(1, 1, &[[1, 2, 3, 255]]);
        assert_eq!(check_raster(&ok), Ok(()));
        assert_eq!(check_raster(&Raster { w: 0, h: 1, pixels: Vec::new(), scale: 1.0 }), Err(ScreenshotError::Empty));
        assert_eq!(
            check_raster(&Raster { w: 10_000, h: 10_000, pixels: Vec::new(), scale: 1.0 }),
            Err(ScreenshotError::TooLarge { w: 10_000, h: 10_000 })
        );
        let bad = Raster { w: 2, h: 2, pixels: vec![0; 4], scale: 1.0 };
        assert_eq!(check_raster(&bad), Err(ScreenshotError::InvalidRaster));
        assert!(ScreenshotError::TooLarge { w: 10_000, h: 10_000 }.message().contains("10000×10000"));
    }

    #[test]
    fn cartella_e_nome_del_png() {
        let dir = captures_dir_in(Some(OsStr::new(r"C:\Users\prova\AppData\Local")));
        assert_eq!(dir, PathBuf::from(r"C:\Users\prova\AppData\Local\spritzer\captures"));
        assert_eq!(captures_dir_in(Some(OsStr::new(""))), std::env::temp_dir().join("spritzer").join("captures"));
        // Nome nuovo e univoco: se esiste già, aggiunge -2, -3…
        let tmp = std::env::temp_dir().join(format!("spritzer-captures-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();
        let first = capture_path(&tmp, 1234);
        assert_eq!(first, tmp.join("screenshot-1234.png"));
        std::fs::write(&first, b"x").unwrap();
        let second = capture_path(&tmp, 1234);
        assert_eq!(second, tmp.join("screenshot-1234-2.png"));
        std::fs::write(&second, b"x").unwrap();
        let third = capture_path(&tmp, 1234);
        assert_eq!(third, tmp.join("screenshot-1234-3.png"));
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn riferimento_del_png() {
        let path = Path::new(r"C:\Users\giova\AppData\Local\spritzer\captures\screenshot-1234.png");
        assert_eq!(screenshot_reference(path), r"Screenshot: `C:\Users\giova\AppData\Local\spritzer\captures\screenshot-1234.png`");
        let shot = Screenshot::new(path.to_path_buf(), &raster(2, 2, &[[1, 2, 3, 255]; 4]), 100).unwrap();
        assert_eq!(shot.reference(), screenshot_reference(path));
        assert_eq!((shot.width, shot.height, shot.bytes), (2, 2, 100));
        assert_eq!((shot.thumb.w, shot.thumb.h), (2, 2));
    }

    #[test]
    fn limiti_dei_allegati_e_dello_screenshot() {
        assert_eq!(ensure_can_add(0), Ok(()));
        assert_eq!(ensure_can_add(MAX_ATTACHMENTS - 1), Ok(()));
        assert_eq!(ensure_can_add(MAX_ATTACHMENTS), Err(ScreenshotError::TooManyAttachments));
        let img = raster(2, 1, &[[1, 2, 3, 255], [4, 5, 6, 255]]);
        assert_eq!(
            Screenshot::new(PathBuf::from("x.png"), &img, MAX_SCREENSHOT_BYTES + 1),
            Err(ScreenshotError::PngTooLarge { bytes: MAX_SCREENSHOT_BYTES + 1 })
        );
        assert_eq!(Screenshot::new(PathBuf::from("x.png"), &Raster { w: 0, h: 0, pixels: vec![], scale: 1.0 }, 10), Err(ScreenshotError::Empty));
        // Messaggi in italiano e in inglese.
        assert!(ScreenshotError::Empty.message_lang(Lang::En).contains("empty"));
        assert!(ScreenshotError::TooLarge { w: 10_000, h: 10_000 }.message_lang(Lang::En).contains("too large"));
        assert!(ScreenshotError::InvalidRaster.message_lang(Lang::En).contains("not valid"));
        assert!(ScreenshotError::PngTooLarge { bytes: 1 }.message_lang(Lang::En).contains("maximum"));
        assert!(ScreenshotError::TooManyAttachments.message_lang(Lang::En).contains("attachments"));
        // Il limite configurabile vale anche per gli screenshot.
        let mut a = Attachments::new();
        a.set_limit(1);
        a.add(Candidate::file("a.rs", "x"), false);
        assert_eq!(a.can_add_screenshot(), Err(ScreenshotError::TooManyAttachments));
        assert!(a.add_screenshot(Screenshot::new(PathBuf::from("y.png"), &img, 10).unwrap()).is_err());
    }

    #[test]
    fn screenshot_entra_negli_allegati_e_nel_dopo() {
        let path = PathBuf::from(r"C:\Users\prova\AppData\Local\spritzer\captures\screenshot-42.png");
        let shot = Screenshot::new(path.clone(), &raster(2, 2, &[[1, 2, 3, 255]; 4]), 120).unwrap();
        let mut a = Attachments::new();
        assert_eq!(a.can_add_screenshot(), Ok(()));
        assert_eq!(a.add_screenshot(shot.clone()), Ok(0));
        assert_eq!(a.len(), 1);
        let item = &a.items()[0];
        assert_eq!(item.kind, Kind::Screenshot);
        assert_eq!(item.path, path.display().to_string());
        assert_eq!(item.reference(), shot.reference());
        assert_eq!(item.label(), shot.reference());
        assert_eq!(item.screenshot(), Some(&shot));
        assert_eq!(a.prompt_text(), shot.reference());
        assert_eq!(a.append_to("Guarda qui."), format!("Guarda qui.\n\n{}", shot.reference()));
        assert_eq!(a.remove(0).expect("screenshot rimosso").kind, Kind::Screenshot);
        assert!(a.is_empty());
    }

    #[test]
    fn screenshot_rispetta_il_limite_dieci() {
        let mut a = Attachments::new();
        for i in 0..MAX_ATTACHMENTS {
            assert_eq!(a.add(Candidate::file(format!("f{i}.rs"), "x"), false), Some(i));
        }
        assert_eq!(a.can_add_screenshot(), Err(ScreenshotError::TooManyAttachments));
        let shot = Screenshot::new(PathBuf::from("x.png"), &raster(1, 1, &[[1, 2, 3, 255]]), 10).unwrap();
        assert_eq!(a.add_screenshot(shot), Err(ScreenshotError::TooManyAttachments));
        assert_eq!(a.len(), MAX_ATTACHMENTS);
        let last = a.notes().last().expect("nota limite");
        assert_eq!(last.kind, NoteKind::Limit);
        assert_eq!(last.path, "x.png");
        assert!(last.message().contains("10"));
        // Uno screenshot entrato si toglie come gli altri allegati.
        let mut b = Attachments::new();
        let shot = Screenshot::new(PathBuf::from("y.png"), &raster(1, 1, &[[1, 2, 3, 255]]), 10).unwrap();
        assert_eq!(b.add_screenshot(shot), Ok(0));
        assert_eq!(b.remove(0).expect("rimosso").kind, Kind::Screenshot);
        assert!(!b.is_full());
    }

    #[test]
    fn png_roundtrip_rgba() {
        // Pixel opaco: BGRA (b=10, g=20, r=30) → RGBA (30, 20, 10, 255).
        // Pixel semitrasparente premoltiplicato: BGRA (64, 32, 16, 128) → RGBA (32, 64, 128, 128).
        let img = raster(2, 1, &[[10, 20, 30, 255], [64, 32, 16, 128]]);
        let png = encode_png(&img).unwrap();
        assert_eq!(&png[..8], &[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a]);
        // Primo blocco: IHDR di 13 byte subito dopo la firma.
        assert_eq!(&png[8..12], &13u32.to_be_bytes());
        assert_eq!(&png[12..16], b"IHDR");
        let ihdr = &png[16..29];
        assert_eq!(&ihdr[0..4], &2u32.to_be_bytes());
        assert_eq!(&ihdr[4..8], &1u32.to_be_bytes());
        assert_eq!(&ihdr[8..13], &[8, 6, 0, 0, 0]);
        // CRC dell'IHDR valido.
        let mut crc = flate2::Crc::new();
        crc.update(b"IHDR");
        crc.update(ihdr);
        assert_eq!(&png[29..33], &crc.sum().to_be_bytes());
        // Blocco IDAT: si decomprime nelle due righe (filtro 0 + RGBA).
        let idat_len = u32::from_be_bytes([png[33], png[34], png[35], png[36]]) as usize;
        assert_eq!(&png[37..41], b"IDAT");
        let idat = &png[41..41 + idat_len];
        let mut raw = Vec::new();
        std::io::Read::read_to_end(&mut flate2::read::ZlibDecoder::new(idat), &mut raw).unwrap();
        assert_eq!(raw, [0, 30, 20, 10, 255, 32, 64, 128, 128]);
        // Chiude con IEND (CRC 0xAE426082).
        assert_eq!(&png[png.len() - 8..png.len() - 4], b"IEND");
        assert_eq!(&png[png.len() - 4..], &0xae426082u32.to_be_bytes());
    }

    #[test]
    fn png_oltre_il_limite_e_raster_invalido() {
        let img = raster(2, 2, &[[1, 2, 3, 255]; 4]);
        let full = encode_png(&img).unwrap();
        assert_eq!(encode_png_limit(&img, full.len()), Ok(full.clone()));
        assert_eq!(
            encode_png_limit(&img, 16),
            Err(ScreenshotError::PngTooLarge { bytes: full.len() })
        );
        let bad = Raster { w: 2, h: 2, pixels: vec![0; 4], scale: 1.0 };
        assert_eq!(encode_png(&bad), Err(ScreenshotError::InvalidRaster));
    }
}
