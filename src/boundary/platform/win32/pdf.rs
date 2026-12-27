//! Rendering di documenti PDF con `Windows.Data.Pdf` (WinRT), dietro la facciata neutra
//! `platform::pdf`.
//!
//! Ogni documento ha un thread di lavoro proprio (`pdf-doc`, appartamento MTA) che apre il file
//! con `PdfDocument`, ne legge numero e dimensioni DIP delle pagine e renderizza le pagine richieste
//! in PNG su uno stream in memoria, decodificato con `platform::gfx::decode_image` (WIC) in un
//! `Raster` BGRA applicando lo sfondo bianco. All'uscita il thread chiude pagina e stream, rilascia
//! il `PdfDocument` e chiama `RoUninitialize`; il tipo [`Document`] non espone handle WinRT e si può
//! usare da thread diversi (`Send + Sync`). Nessuna UI e nessuna estrazione del testo.

use crate::boundary::platform::win32::render::decode_image;
use crate::entity::geom::Raster;
use crate::entity::i18n::{fill, tr};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::mpsc;
use std::thread::JoinHandle;
use windows::Data::Pdf::{PdfDocument, PdfPage, PdfPageRenderOptions};
use windows::Storage::StorageFile;
use windows::Storage::Streams::{DataReader, InMemoryRandomAccessStream};
use windows::UI::Color;
use windows::Win32::Graphics::Imaging::CLSID_WICPngEncoder;
use windows::Win32::System::WinRT::{RO_INIT_MULTITHREADED, RoInitialize, RoUninitialize};
use windows::core::HSTRING;

/// Lato massimo in pixel dell'immagine di una pagina.
const MAX_PAGE_SIDE: u32 = 16_384;
/// Pixel massimi di una pagina renderizzata, allineato al limite di `decode_image`.
const MAX_PAGE_PIXELS: u64 = 40_000_000;
/// Byte massimi dello stream dell'immagine codificata (PNG): pixel BGRA più un margine per
/// intestazione e filtri.
const MAX_ENCODED_BYTES: u64 = MAX_PAGE_PIXELS * 4 + 1_048_576;
/// Pagine massime di un documento: oltre è un file sospetto o corrotto.
const MAX_PAGES: u32 = 10_000;
/// Dimensione massima di una pagina in DIP (oltre 35 metri di lato): file sospetto.
const MAX_PAGE_DIP: f32 = 100_000.0;
/// Dimensione minima di una pagina in DIP.
const MIN_PAGE_DIP: f32 = 1.0;
/// Stack del thread di lavoro del documento (WinRT e WIC usano poco stack).
const THREAD_STACK: usize = 512 * 1024;

/// Dimensioni di una pagina del PDF in DIP (1/96 di pollice), già comprensive di rotazione e
/// ritaglio (CropBox).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PageSize {
    pub width: f32,
    pub height: f32,
}

/// Documento PDF aperto. Il documento vive in un thread di lavoro WinRT dedicato: i metodi
/// bloccano il chiamante (da usare fuori dal thread UI) e si possono chiamare da thread diversi.
pub struct Document {
    pages: Vec<PageSize>,
    password_protected: bool,
    commands: Mutex<Option<mpsc::Sender<Command>>>,
    thread: Mutex<Option<JoinHandle<()>>>,
}

impl Document {
    /// Apre un PDF da file. `password` serve per i documenti protetti; `None` se il documento
    /// non ne richiede una. Bloccante: da chiamare fuori dal thread UI.
    pub fn open(path: &Path, password: Option<&str>) -> Result<Document, String> {
        let path = std::path::absolute(path)
            .map_err(|e| fill("percorso del PDF non valido: {}", &[&e.to_string()]))?;
        let password = password.map(str::to_string);
        let (commands_tx, commands_rx) = mpsc::channel::<Command>();
        let (ready_tx, ready_rx) = mpsc::sync_channel::<Result<(Vec<PageSize>, bool), String>>(1);
        let handle = std::thread::Builder::new()
            .name("pdf-doc".into())
            .stack_size(THREAD_STACK)
            .spawn(move || pdf_thread(path, password, ready_tx, commands_rx))
            .map_err(|e| fill("thread PDF non avviato: {}", &[&e.to_string()]))?;
        let (pages, password_protected) = match ready_rx.recv() {
            Ok(Ok(info)) => info,
            Ok(Err(e)) => {
                let _ = handle.join();
                return Err(e);
            }
            Err(_) => {
                let _ = handle.join();
                return Err(tr("thread PDF non disponibile").to_string());
            }
        };
        Ok(Document {
            pages,
            password_protected,
            commands: Mutex::new(Some(commands_tx)),
            thread: Mutex::new(Some(handle)),
        })
    }

    /// Numero di pagine del documento (sempre almeno 1).
    pub fn page_count(&self) -> usize {
        self.pages.len()
    }

    /// Dimensioni in DIP della pagina `index` (0 = prima pagina).
    pub fn page_size(&self, index: usize) -> Result<PageSize, String> {
        self.pages.get(index).copied().ok_or_else(|| self.page_out_of_range(index))
    }

    /// Dimensioni in DIP di tutte le pagine, nell'ordine del documento.
    pub fn pages(&self) -> &[PageSize] {
        &self.pages
    }

    /// Vero se il documento era protetto da password (anche se aperto con quella giusta).
    pub fn is_password_protected(&self) -> bool {
        self.password_protected
    }

    /// Renderizza la pagina `index` a `width`×`height` pixel (BGRA premoltiplicato, opaco,
    /// sfondo bianco). Bloccante: da chiamare fuori dal thread UI. La pagina viene scalata
    /// esattamente alla dimensione richiesta; per mantenere le proporzioni, calcolarla dalle
    /// dimensioni DIP della pagina.
    pub fn render_page(&self, index: usize, width: u32, height: u32) -> Result<Raster, String> {
        self.page_size(index)?;
        // `pages.len()` è al massimo `MAX_PAGES`, quindi la conversione non può troncare.
        let page = index as u32;
        check_render_size(width, height)?;
        let sender = self.command_sender()?;
        let (reply_tx, reply_rx) = mpsc::channel();
        sender
            .send(Command::Render { page, width, height, reply: reply_tx })
            .map_err(|_| tr("thread PDF non disponibile").to_string())?;
        reply_rx.recv().map_err(|_| tr("thread PDF non disponibile").to_string())?
    }

    fn page_out_of_range(&self, index: usize) -> String {
        let (page, count) = (index.to_string(), self.pages.len().to_string());
        fill("pagina {} non presente nel PDF ({} pagine)", &[&page, &count])
    }

    fn command_sender(&self) -> Result<mpsc::Sender<Command>, String> {
        let guard = self.commands.lock().map_err(|_| tr("documento PDF non disponibile").to_string())?;
        guard.clone().ok_or_else(|| tr("documento PDF chiuso").to_string())
    }
}

impl std::fmt::Debug for Document {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Document")
            .field("pages", &self.pages)
            .field("password_protected", &self.password_protected)
            .finish()
    }
}

impl Drop for Document {
    fn drop(&mut self) {
        // Chiude il canale: il thread esce da `recv`, rilascia il documento WinRT e termina.
        let commands = match self.commands.get_mut() {
            Ok(c) => c,
            Err(e) => e.into_inner(),
        };
        drop(commands.take());
        let thread = match self.thread.get_mut() {
            Ok(t) => t,
            Err(e) => e.into_inner(),
        };
        if let Some(handle) = thread.take() {
            let _ = handle.join();
        }
    }
}

/// Apre un documento PDF da file (scorciatoia per [`Document::open`]).
pub fn open(path: &Path, password: Option<&str>) -> Result<Document, String> {
    Document::open(path, password)
}

enum Command {
    Render { page: u32, width: u32, height: u32, reply: mpsc::Sender<Result<Raster, String>> },
}

struct Opened {
    document: PdfDocument,
    pages: Vec<PageSize>,
    password_protected: bool,
}

/// Thread di lavoro del documento: inizializza WinRT MTA una volta sola, apre il file, poi
/// serve le richieste di rendering finché il canale resta aperto.
fn pdf_thread(
    path: PathBuf,
    password: Option<String>,
    ready: mpsc::SyncSender<Result<(Vec<PageSize>, bool), String>>,
    commands: mpsc::Receiver<Command>,
) {
    let apartment = match Apartment::init() {
        Ok(a) => a,
        Err(e) => {
            let _ = ready.send(Err(e));
            return;
        }
    };
    let Opened { document, pages, password_protected } = match open_document(&path, password.as_deref()) {
        Ok(o) => o,
        Err(e) => {
            let _ = ready.send(Err(e));
            return;
        }
    };
    if ready.send(Ok((pages, password_protected))).is_err() {
        drop(document);
        drop(apartment);
        return;
    }
    while let Ok(Command::Render { page, width, height, reply }) = commands.recv() {
        let _ = reply.send(render_on(&document, page, width, height));
    }
    drop(document);
    drop(apartment);
}

/// Appartamento WinRT del thread di lavoro, chiuso con `RoUninitialize` quando esce di scope.
struct Apartment;

impl Apartment {
    fn init() -> Result<Self, String> {
        // SAFETY: il thread è appena stato creato e non ha ancora usato API WinRT/COM.
        unsafe { RoInitialize(RO_INIT_MULTITHREADED) }
            .map(|()| Apartment)
            .map_err(|e| pdf_error("WinRT non inizializzato", &e))
    }
}

impl Drop for Apartment {
    fn drop(&mut self) {
        // SAFETY: ogni `RoInitialize` riuscita è accoppiata a questa `RoUninitialize`; prima di
        // arrivare qui tutti gli oggetti WinRT creati sul thread sono già stati rilasciati.
        unsafe { RoUninitialize() };
    }
}

fn open_document(path: &Path, password: Option<&str>) -> Result<Opened, String> {
    // `StorageFile` vuole un percorso assoluto (un relativo fallisce con E_INVALIDARG).
    let path = HSTRING::from(path);
    let file = StorageFile::GetFileFromPathAsync(&path)
        .and_then(|op| op.join())
        .map_err(|e| pdf_error("apertura del PDF non riuscita", &e))?;
    let loaded = match password {
        Some(pw) => {
            let pw = HSTRING::from(pw);
            PdfDocument::LoadFromFileWithPasswordAsync(&file, &pw)
        }
        None => PdfDocument::LoadFromFileAsync(&file),
    };
    let document = loaded
        .and_then(|op| op.join())
        .map_err(|e| pdf_error("apertura del PDF non riuscita", &e))?;
    let password_protected = document.IsPasswordProtected().unwrap_or(false);
    let count = document
        .PageCount()
        .map_err(|e| pdf_error("lettura delle pagine del PDF non riuscita", &e))?;
    if count == 0 {
        return Err(tr("PDF senza pagine").to_string());
    }
    if count > MAX_PAGES {
        return Err(fill("PDF con troppe pagine ({})", &[&count.to_string()]));
    }
    let mut pages = Vec::with_capacity(count as usize);
    for index in 0..count {
        let page = document
            .GetPage(index)
            .map_err(|e| pdf_error("lettura delle pagine del PDF non riuscita", &e))?;
        let size = page.Size();
        let _ = page.Close();
        let size = size.map_err(|e| pdf_error("lettura delle pagine del PDF non riuscita", &e))?;
        check_page_dip(size.Width, size.Height)?;
        pages.push(PageSize { width: size.Width, height: size.Height });
    }
    Ok(Opened { document, pages, password_protected })
}

fn render_on(document: &PdfDocument, index: u32, width: u32, height: u32) -> Result<Raster, String> {
    let page = document.GetPage(index).map_err(|e| pdf_error("pagina del PDF non leggibile", &e))?;
    let stream = match InMemoryRandomAccessStream::new() {
        Ok(s) => s,
        Err(e) => {
            let _ = page.Close();
            return Err(pdf_error("rendering della pagina non riuscito", &e));
        }
    };
    let result = render_into(&page, &stream, width, height);
    let _ = stream.Close();
    let _ = page.Close();
    result
}

fn render_into(page: &PdfPage, stream: &InMemoryRandomAccessStream, width: u32, height: u32) -> Result<Raster, String> {
    let options = PdfPageRenderOptions::new().map_err(|e| pdf_error("opzioni di rendering della pagina non disponibili", &e))?;
    options
        .SetDestinationWidth(width)
        .map_err(|e| pdf_error("opzioni di rendering della pagina non disponibili", &e))?;
    options
        .SetDestinationHeight(height)
        .map_err(|e| pdf_error("opzioni di rendering della pagina non disponibili", &e))?;
    options
        .SetBitmapEncoderId(CLSID_WICPngEncoder)
        .map_err(|e| pdf_error("opzioni di rendering della pagina non disponibili", &e))?;
    options
        .SetBackgroundColor(Color { A: 255, R: 255, G: 255, B: 255 })
        .map_err(|e| pdf_error("opzioni di rendering della pagina non disponibili", &e))?;
    page.RenderWithOptionsToStreamAsync(stream, &options)
        .and_then(|op| op.join())
        .map_err(|e| pdf_error("rendering della pagina non riuscito", &e))?;
    let size = stream.Size().map_err(|e| pdf_error("lettura dell'immagine della pagina non riuscita", &e))?;
    if size == 0 {
        return Err(tr("pagina renderizzata vuota").to_string());
    }
    if size > MAX_ENCODED_BYTES {
        return Err(fill("pagina renderizzata troppo grande ({} byte)", &[&size.to_string()]));
    }
    let bytes = read_stream(stream, size as u32)?;
    decode_image(&bytes).map_err(|e| fill("decodifica della pagina non riuscita: {}", &[&e]))
}

fn read_stream(stream: &InMemoryRandomAccessStream, size: u32) -> Result<Vec<u8>, String> {
    let input = stream
        .GetInputStreamAt(0)
        .map_err(|e| pdf_error("lettura dell'immagine della pagina non riuscita", &e))?;
    let reader = match DataReader::CreateDataReader(&input) {
        Ok(r) => r,
        Err(e) => {
            let _ = input.Close();
            return Err(pdf_error("lettura dell'immagine della pagina non riuscita", &e));
        }
    };
    let result = (|| {
        let loaded = reader
            .LoadAsync(size)
            .and_then(|op| op.join())
            .map_err(|e| pdf_error("lettura dell'immagine della pagina non riuscita", &e))?;
        if loaded == 0 {
            return Err(tr("pagina renderizzata vuota").to_string());
        }
        let mut bytes = vec![0u8; loaded as usize];
        reader
            .ReadBytes(&mut bytes)
            .map_err(|e| pdf_error("lettura dell'immagine della pagina non riuscita", &e))?;
        Ok(bytes)
    })();
    let _ = reader.Close();
    let _ = input.Close();
    result
}

/// Messaggio leggibile per i codici HRESULT noti di `StorageFile` e `Windows.Data.Pdf`.
fn known_error(code: u32) -> Option<&'static str> {
    match code {
        0x8007_052B => Some("PDF protetto da password: password mancante o errata"),
        0x8004_8014 | 0x8004_8018 | 0x8000_4005 => Some("PDF non valido o danneggiato"),
        0x8004_808E => Some("file PDF vuoto"),
        0x8007_0002 => Some("file non trovato"),
        0x8007_0003 => Some("percorso non trovato"),
        0x8007_0005 => Some("accesso negato al file"),
        0x8004_0154 => Some("API PDF di Windows non disponibile"),
        _ => None,
    }
}

fn pdf_error(what: &'static str, e: &windows::core::Error) -> String {
    let code = e.code().0 as u32;
    if let Some(message) = known_error(code) {
        return format!("{}: {}", tr(what), tr(message));
    }
    let message = e.message();
    let message = message.trim();
    if message.is_empty() {
        format!("{} (0x{code:08X})", tr(what))
    } else {
        format!("{}: {message} (0x{code:08X})", tr(what))
    }
}

fn check_page_dip(width: f32, height: f32) -> Result<(), String> {
    let valid = |v: f32| v.is_finite() && (MIN_PAGE_DIP..=MAX_PAGE_DIP).contains(&v);
    if valid(width) && valid(height) {
        return Ok(());
    }
    let (w, h) = (width.to_string(), height.to_string());
    Err(fill("pagina del PDF non valida: dimensioni fuori intervallo ({}x{})", &[&w, &h]))
}

fn check_render_size(width: u32, height: u32) -> Result<(), String> {
    if width == 0 || height == 0 {
        return Err(tr("dimensione della pagina non valida: larghezza e altezza devono essere maggiori di zero").to_string());
    }
    if width > MAX_PAGE_SIDE || height > MAX_PAGE_SIDE || width as u64 * height as u64 > MAX_PAGE_PIXELS {
        let (w, h) = (width.to_string(), height.to_string());
        return Err(fill("pagina troppo grande da renderizzare ({}x{})", &[&w, &h]));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use base64::Engine as _;

    struct TempFile(PathBuf);

    impl TempFile {
        fn new(name: &str, bytes: &[u8]) -> Self {
            let dir = std::env::temp_dir().join(format!("spritzer-pdf-test-{}", std::process::id()));
            std::fs::create_dir_all(&dir).unwrap();
            let path = dir.join(name);
            std::fs::write(&path, bytes).unwrap();
            Self(path)
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TempFile {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }

    /// PDF minimo valido con una pagina per ogni formato in punti (`w`, `h`), testo «Pagina N».
    fn sample_pdf(pages: &[(f32, f32)]) -> Vec<u8> {
        let mut objs: Vec<(u32, Vec<u8>)> = Vec::new();
        let mut page_ids = Vec::new();
        let mut num = 4u32;
        for (i, (w, h)) in pages.iter().enumerate() {
            let content = format!("BT /F1 24 Tf 72 {:.2} Td (Pagina {}) Tj ET", h - 100.0, i + 1);
            page_ids.push(num);
            objs.push((
                num,
                format!(
                    "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {w:.2} {h:.2}] /Resources << /Font << /F1 3 0 R >> >> /Contents {} 0 R >>",
                    num + 1
                )
                .into_bytes(),
            ));
            let mut stream = format!("<< /Length {} >>\nstream\n", content.len()).into_bytes();
            stream.extend_from_slice(content.as_bytes());
            stream.extend_from_slice(b"\nendstream");
            objs.push((num + 1, stream));
            num += 2;
        }
        let kids = page_ids.iter().map(|id| format!("{id} 0 R")).collect::<Vec<_>>().join(" ");
        objs.push((1, b"<< /Type /Catalog /Pages 2 0 R >>".to_vec()));
        objs.push((2, format!("<< /Type /Pages /Kids [{kids}] /Count {} >>", pages.len()).into_bytes()));
        objs.push((3, b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec()));
        objs.sort_by_key(|(n, _)| *n);
        let mut out = b"%PDF-1.4\n%\xe2\xe3\xcf\xd3\n".to_vec();
        let max_num = objs.last().unwrap().0;
        let mut offsets = vec![0usize; (max_num + 1) as usize];
        for (n, body) in &objs {
            offsets[*n as usize] = out.len();
            out.extend_from_slice(format!("{n} 0 obj\n").as_bytes());
            out.extend_from_slice(body);
            out.extend_from_slice(b"\nendobj\n");
        }
        let xref = out.len();
        out.extend_from_slice(format!("xref\n0 {}\n", max_num + 1).as_bytes());
        out.extend_from_slice(b"0000000000 65535 f \n");
        for i in 1..=max_num {
            out.extend_from_slice(format!("{:010} 00000 n \n", offsets[i as usize]).as_bytes());
        }
        out.extend_from_slice(
            format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n", max_num + 1).as_bytes(),
        );
        out
    }

    #[test]
    fn render_size_limits_are_enforced() {
        assert!(check_render_size(1, 1).is_ok());
        assert!(check_render_size(8_000, 5_000).is_ok());
        assert!(check_render_size(0, 100).is_err());
        assert!(check_render_size(100, 0).is_err());
        assert!(check_render_size(MAX_PAGE_SIDE + 1, 1).is_err());
        assert!(check_render_size(8_001, 5_000).is_err());
        assert!(check_render_size(u32::MAX, 1).is_err());
        let err = check_render_size(0, 10).unwrap_err();
        assert!(err.contains("maggiore di zero"), "{err}");
        let err = check_render_size(8_001, 5_000).unwrap_err();
        assert!(err.contains("troppo grande"), "{err}");
    }

    #[test]
    fn page_dip_limits_are_enforced() {
        assert!(check_page_dip(793.7, 1122.5).is_ok());
        assert!(check_page_dip(0.0, 100.0).is_err());
        assert!(check_page_dip(100.0, -1.0).is_err());
        assert!(check_page_dip(f32::NAN, 100.0).is_err());
        assert!(check_page_dip(100.0, f32::INFINITY).is_err());
        assert!(check_page_dip(MAX_PAGE_DIP + 1.0, 100.0).is_err());
        let err = check_page_dip(f32::NAN, 100.0).unwrap_err();
        assert!(err.contains("fuori intervallo"), "{err}");
    }

    #[test]
    fn error_codes_map_to_readable_messages() {
        assert_eq!(known_error(0x8007_052B), Some("PDF protetto da password: password mancante o errata"));
        assert_eq!(known_error(0x8004_8014), Some("PDF non valido o danneggiato"));
        assert_eq!(known_error(0x8004_8018), Some("PDF non valido o danneggiato"));
        assert_eq!(known_error(0x8000_4005), Some("PDF non valido o danneggiato"));
        assert_eq!(known_error(0x8004_808E), Some("file PDF vuoto"));
        assert_eq!(known_error(0x8007_0002), Some("file non trovato"));
        assert_eq!(known_error(0x8007_0003), Some("percorso non trovato"));
        assert_eq!(known_error(0x8007_0005), Some("accesso negato al file"));
        assert_eq!(known_error(0x8004_0154), Some("API PDF di Windows non disponibile"));
        assert_eq!(known_error(0xDEAD_BEEF), None);
        let err = windows::core::Error::from_hresult(windows::core::HRESULT(0x8007_052B_u32 as i32));
        let message = pdf_error("apertura del PDF non riuscita", &err);
        assert!(message.contains("apertura del PDF non riuscita"), "{message}");
        assert!(message.contains("password"), "{message}");
    }

    /// Spike e prova dell'adattatore: PDF multipagina, formato A4 e Letter, dimensioni DIP in
    /// 96/72, render a dimensione richiesta e decodifica WIC in BGRA, uso su thread diversi.
    #[test]
    fn opens_multipage_pdf_reads_dip_sizes_and_renders_bgra() {
        // A4 in punti (595.28 × 841.89) → DIP a 96 DPI (793.7 × 1122.5); Letter 612 × 792 → 816 × 1056.
        let pdf = sample_pdf(&[(595.28, 841.89), (612.0, 792.0), (595.28, 841.89)]);
        let file = TempFile::new("multipagina.pdf", &pdf);
        let doc = std::thread::scope(|s| {
            s.spawn(|| Document::open(file.path(), None).unwrap()).join().unwrap()
        });
        assert_eq!(doc.page_count(), 3);
        assert_eq!(doc.pages().len(), 3);
        assert!(!doc.is_password_protected());
        let p0 = doc.page_size(0).unwrap();
        assert!((p0.width - 595.28 * 96.0 / 72.0).abs() < 0.2, "{p0:?}");
        assert!((p0.height - 841.89 * 96.0 / 72.0).abs() < 0.2, "{p0:?}");
        let p1 = doc.page_size(1).unwrap();
        assert!((p1.width - 816.0).abs() < 0.2 && (p1.height - 1056.0).abs() < 0.2, "{p1:?}");
        assert!(doc.page_size(3).unwrap_err().contains("non presente"));

        let raster = doc.render_page(0, 300, 424).unwrap();
        assert_eq!((raster.w, raster.h), (300, 424));
        assert_eq!(raster.pixels.len(), 300 * 424 * 4);
        assert_eq!(raster.scale, 1.0);
        let dark = raster.pixels.chunks_exact(4).filter(|p| p[0] < 100 && p[1] < 100 && p[2] < 100).count();
        assert!(dark > 5, "testo della pagina non visibile: {dark} pixel scuri");
        let white = raster
            .pixels
            .chunks_exact(4)
            .filter(|p| p[0] > 200 && p[1] > 200 && p[2] > 200 && p[3] == 255)
            .count();
        assert!(white > (300 * 424 / 2) as usize, "sfondo non bianco: {white}");

        // Pagina diversa da un altro thread, sullo stesso documento.
        let second = std::thread::scope(|s| {
            s.spawn(|| doc.render_page(1, 200, 259).unwrap()).join().unwrap()
        });
        assert_eq!((second.w, second.h), (200, 259));

        assert!(doc.render_page(0, 0, 100).unwrap_err().contains("maggiore di zero"));
        assert!(doc.render_page(0, 10_000, 10_000).unwrap_err().contains("troppo grande"));
        assert!(doc.render_page(9, 100, 100).unwrap_err().contains("non presente"));
    }

    #[test]
    fn document_is_send_sync_and_drops_cleanly() {
        fn assert_send_sync<T: Send + Sync>() {}
        assert_send_sync::<Document>();
        let file = TempFile::new("unapagina.pdf", &sample_pdf(&[(595.28, 841.89)]));
        let doc = Document::open(file.path(), None).unwrap();
        assert_eq!(doc.page_count(), 1);
        let r = std::thread::scope(|s| s.spawn(|| doc.render_page(0, 64, 90).unwrap()).join().unwrap());
        assert_eq!((r.w, r.h), (64, 90));
        drop(doc);
        // Riapertura dopo la chiusura pulita del primo documento.
        let again = Document::open(file.path(), None).unwrap();
        assert_eq!(again.page_count(), 1);
    }

    #[test]
    fn corrupt_empty_and_missing_files_report_readable_errors() {
        let bad = TempFile::new("corrotto.pdf", b"questo non e' un PDF");
        let err = Document::open(bad.path(), None).unwrap_err();
        assert!(err.contains("PDF non valido o danneggiato"), "{err}");

        let empty = TempFile::new("vuoto.pdf", b"");
        let err = Document::open(empty.path(), None).unwrap_err();
        assert!(err.contains("file PDF vuoto"), "{err}");

        let missing = std::env::temp_dir().join(format!("spritzer-pdf-assente-{}.pdf", std::process::id()));
        let _ = std::fs::remove_file(&missing);
        let err = Document::open(&missing, None).unwrap_err();
        assert!(err.contains("file non trovato"), "{err}");
    }

    /// PDF cifrato con password utente «prova» (cifratura standard V1/R2, valido per
    /// `Windows.Data.Pdf`): verifica i messaggi senza e con password sbagliata e l'apertura
    /// con quella giusta.
    #[test]
    fn password_protected_pdf_needs_the_right_password() {
        const PROTECTED_PDF_B64: &str = concat!(
            "JVBERi0xLjQKJeLjz9MKMSAwIG9iago8PCAvVHlwZSAvQ2F0YWxvZyAvUGFnZXMgMiAwIFIgPj4KZW5kb2JqCjIgMCBvYmoKPDwg",
            "L1R5cGUgL1BhZ2VzIC9LaWRzIFs0IDAgUiA2IDAgUl0gL0NvdW50IDIgPj4KZW5kb2JqCjMgMCBvYmoKPDwgL1R5cGUgL0ZvbnQg",
            "L1N1YnR5cGUgL1R5cGUxIC9CYXNlRm9udCAvSGVsdmV0aWNhID4+CmVuZG9iago0IDAgb2JqCjw8IC9UeXBlIC9QYWdlIC9QYXJl",
            "bnQgMiAwIFIgL01lZGlhQm94IFswIDAgNTk1LjI4IDg0MS44OV0gL1Jlc291cmNlcyA8PCAvRm9udCA8PCAvRjEgMyAwIFIgPj4g",
            "Pj4gL0NvbnRlbnRzIDUgMCBSID4+CmVuZG9iago1IDAgb2JqCjw8IC9MZW5ndGggNDIgPj4Kc3RyZWFtCnKisGaMiCoMMVK0CIY5",
            "RDrCRcG116QgTdsi33Dwk4eodf0ViAMEg3Jb6wplbmRzdHJlYW0KZW5kb2JqCjYgMCBvYmoKPDwgL1R5cGUgL1BhZ2UgL1BhcmVu",
            "dCAyIDAgUiAvTWVkaWFCb3ggWzAgMCA1OTUuMjggODQxLjg5XSAvUmVzb3VyY2VzIDw8IC9Gb250IDw8IC9GMSAzIDAgUiA+PiA+",
            "PiAvQ29udGVudHMgNyAwIFIgPj4KZW5kb2JqCjcgMCBvYmoKPDwgL0xlbmd0aCA0MiA+PgpzdHJlYW0K0SMO/RRSZmJFthm2TXlx",
            "3WHorc4suhMl/cCJcxD3PgihHuMm1gOdcDyeCmVuZHN0cmVhbQplbmRvYmoKOCAwIG9iago8PCAvRmlsdGVyIC9TdGFuZGFyZCAv",
            "ViAxIC9SIDIgL08gPGQzMzMyMWIwMzUyNTU5MjZmZTZkNjk2OTZmYmRjZjE0NWU0ZGUyZDAyMmE5YmJhOWYxNGE1OGYwZjM5Mjdh",
            "NmQ+IC9VIDw3MzhkMWI3OTEyMDNmYTViOWViZDcyNzA1N2Q0MjY1NmJhNjA3YjhiZTFhZGJmMjg1YTA1Y2RhNmY5YmFjN2ZmPiAv",
            "UCAtNCA+PgplbmRvYmoKeHJlZgowIDkKMDAwMDAwMDAwMCA2NTUzNSBmIAowMDAwMDAwMDE1IDAwMDAwIG4gCjAwMDAwMDAwNjQg",
            "MDAwMDAgbiAKMDAwMDAwMDEyNyAwMDAwMCBuIAowMDAwMDAwMTk3IDAwMDAwIG4gCjAwMDAwMDAzMjkgMDAwMDAgbiAKMDAwMDAw",
            "MDQyMSAwMDAwMCBuIAowMDAwMDAwNTUzIDAwMDAwIG4gCjAwMDAwMDA2NDUgMDAwMDAgbiAKdHJhaWxlcgo8PCAvU2l6ZSA5IC9S",
            "b290IDEgMCBSIC9FbmNyeXB0IDggMCBSIC9JRCBbPDAwMDEwMjAzMDQwNTA2MDcwODA5MGEwYjBjMGQwZTBmPiA8MDAwMTAyMDMw",
            "NDA1MDYwNzA4MDkwYTBiMGMwZDBlMGY+XSA+PgpzdGFydHhyZWYKODQwCiUlRU9GCg==",
        );
        let bytes = base64::engine::general_purpose::STANDARD.decode(PROTECTED_PDF_B64).expect("fixture base64");
        let file = TempFile::new("protetto.pdf", &bytes);

        let err = Document::open(file.path(), None).unwrap_err();
        assert!(err.contains("password"), "{err}");
        let err = Document::open(file.path(), Some("sbagliata")).unwrap_err();
        assert!(err.contains("password"), "{err}");

        let doc = Document::open(file.path(), Some("prova")).unwrap();
        assert_eq!(doc.page_count(), 2);
        assert!(doc.is_password_protected());
        let p = doc.page_size(0).unwrap();
        assert!((p.width - 793.7).abs() < 1.0 && (p.height - 1122.5).abs() < 1.0, "{p:?}");
        let raster = doc.render_page(0, 200, 283).unwrap();
        assert_eq!((raster.w, raster.h), (200, 283));
    }

    /// Prova manuale con PDF reali (multipagina, A4, scannerizzato, protetto da password,
    /// corrotto): apre e renderizza la prima pagina di ogni `.pdf` in `SPRITZER_PDF_DIR`, con
    /// `SPRITZER_PDF_PASSWORD` se impostata.
    /// `cargo test --lib real_pdf_files_probe -- --ignored --nocapture`
    #[test]
    #[ignore = "prova manuale con PDF reali: impostare SPRITZER_PDF_DIR"]
    fn real_pdf_files_probe() {
        let Some(dir) = std::env::var_os("SPRITZER_PDF_DIR") else {
            println!("SPRITZER_PDF_DIR non impostata");
            return;
        };
        let dir = PathBuf::from(dir);
        let password = std::env::var("SPRITZER_PDF_PASSWORD").ok();
        let mut files: Vec<PathBuf> = std::fs::read_dir(&dir)
            .unwrap()
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("pdf")))
            .collect();
        files.sort();
        assert!(!files.is_empty(), "nessun PDF in {}", dir.display());
        for file in files {
            let name = file.file_name().unwrap_or_default().to_string_lossy().to_string();
            let started = std::time::Instant::now();
            match Document::open(&file, password.as_deref()) {
                Ok(doc) => {
                    let open_ms = started.elapsed().as_millis();
                    let p = doc.page_size(0).unwrap();
                    let width = 800u32;
                    let height = ((width as f32 * p.height / p.width).round() as u32).max(1);
                    match doc.render_page(0, width, height) {
                        Ok(raster) => println!(
                            "{name}: {} pagine, apertura {open_ms} ms, pagina 0 {:.1}x{:.1} DIP, raster {}x{} ({} byte), totale {} ms",
                            doc.page_count(),
                            p.width,
                            p.height,
                            raster.w,
                            raster.h,
                            raster.pixels.len(),
                            started.elapsed().as_millis()
                        ),
                        Err(e) => println!("{name}: {} pagine, apertura {open_ms} ms, render errato: {e}", doc.page_count()),
                    }
                }
                Err(e) => println!("{name}: errore di apertura: {e}"),
            }
        }
    }
}
