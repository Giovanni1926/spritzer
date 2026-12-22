//! Browser di debug integrato: finestra staccata con WebView2 (motore Edge già presente in
//! Windows 11), barra minima, annotazioni sulla pagina e cattura di errori console/rete.
//!
//! Il modulo è autosufficiente: gira su un thread dedicato con il proprio message loop, quindi
//! `app.rs` deve solo chiamare [`open`] e amiche. `webview2-com` è costruito sul crate `windows`
//! 0.62, importato qui come `webview2_windows` per non confonderlo con `windows` 0.101 usato dal
//! resto dell'app (le due copie convivono nel binario).
//!
//! Aspetto: barra e pannello errori sono disegnati a mano in GDI (doppio buffer) con gli stessi
//! ingredienti della UI principale: Segoe UI 9 pt, icone Segoe Fluent Icons (o MDL2 Assets su
//! Windows 10), colori del tema (`mantle` per le barre, `surface` per hover/attivo, `muted` per
//! il testo secondario, `accent` per focus e stato), misure in DIP scalate col DPI del monitor.

use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{LazyLock, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use serde_json::Value;
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::{
    AcceleratorKeyPressedEventHandler, AddScriptToExecuteOnDocumentCreatedCompletedHandler,
    BrowserProcessExitedEventHandler,
    CallDevToolsProtocolMethodCompletedHandler, CoTaskMemPWSTR,
    CreateCoreWebView2ControllerCompletedHandler, CreateCoreWebView2EnvironmentCompletedHandler,
    DevToolsProtocolEventReceivedEventHandler, ExecuteScriptCompletedHandler,
    HistoryChangedEventHandler, NavigationCompletedEventHandler, NavigationStartingEventHandler,
    SourceChangedEventHandler, WebMessageReceivedEventHandler, take_pwstr,
};
use webview2_windows as wv;
use wv::Win32::Foundation::{
    COLORREF, E_POINTER, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM,
};
use wv::Win32::Graphics::Gdi::{
    BeginPaint, BitBlt, CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS, CreateCompatibleBitmap, CombineRgn, CreateRectRgn, CreateRoundRectRgn, RGN_DIFF,
    CreateCompatibleDC, CreateFontW, CreateSolidBrush, DEFAULT_CHARSET, DT_CENTER, DT_END_ELLIPSIS,
    DT_NOPREFIX, DT_SINGLELINE, DT_VCENTER, DeleteDC, DeleteObject, DrawTextW, EndPaint, FillRect,
    GetTextExtentPoint32W, GetTextFaceW, HDC, HFONT, HGDIOBJ, InvalidateRect, OUT_DEFAULT_PRECIS,
    PAINTSTRUCT, SRCCOPY, ScreenToClient, SelectObject, SetBkMode, SetTextColor, SetWindowRgn,
    TRANSPARENT,
};
use wv::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};
use wv::Win32::System::LibraryLoader::GetModuleHandleW;
use wv::Win32::System::Threading::GetCurrentThreadId;
use wv::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, SetFocus, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent, VK_BACK, VK_CONTROL,
    VK_ESCAPE, VK_F12, VK_RETURN,
};
use wv::Win32::UI::Shell::ShellExecuteW;
use wv::Win32::UI::WindowsAndMessaging::*;
use wv::core::{w, BOOL, Interface, PCWSTR, PWSTR};
use windows::Win32::Graphics::Dwm::{DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute};
use windows::Win32::UI::HiDpi::GetDpiForWindow;

use crate::entity::theme::Theme;

pub mod automation;

// Misure in DIP (scalate col DPI in `Browser::px`).
const TOOLBAR_H: i32 = 40;
const BTN: i32 = 28;
const BTN_GAP: i32 = 2;
const PAD: i32 = 6;
const PANEL_HEAD_H: i32 = 30;
const ROW_H: i32 = 20;
const TEXT_PX: i32 = 12; // Segoe UI 9 pt, come `ui_text` dell'app
const ICON_PX: i32 = 16;

const WM_BROWSER_THEME: u32 = WM_APP + 2;
const WM_BROWSER_REPAINT: u32 = WM_APP + 3;
const WM_BROWSER_FOCUS_ADDR: u32 = WM_APP + 4;
const WM_BROWSER_EXPORT: u32 = WM_APP + 5;
const WM_BROWSER_BOUNDS: u32 = WM_APP + 6;
const WM_MOUSELEAVE: u32 = 675;
const WM_DPICHANGED: u32 = 0x02E0;

// Glifi di Segoe Fluent Icons / Segoe MDL2 Assets (stessi codici nei due font).
const G_BACK: &str = "\u{E72B}";
const G_FWD: &str = "\u{E72A}";
const G_RELOAD: &str = "\u{E72C}";
const G_STOP: &str = "\u{E711}";
const G_ANNOTATE: &str = "\u{E70F}";
const G_DEV: &str = "\u{E943}";
const G_ERRORS: &str = "\u{E7BA}";
const G_CLOSE: &str = "\u{E711}";

const OVERLAY_JS: &str = include_str!("overlay.js");
const CONSOLE_JS: &str = include_str!("console.js");

/// Canale dei comandi del thread del browser in vita (vuoto = nessun browser o browser in
/// chiusura: il prossimo comando ne avvia uno nuovo).
static CMD_TX: Mutex<CmdSlot<Command>> = Mutex::new(CmdSlot::new());
/// Thread del browser avviato per ultimo: quello nuovo aspetta che finisca di chiudersi
/// (finestra distrutta, processi WebView2 usciti) prima di creare la sua WebView.
static LAST_THREAD: Mutex<Option<JoinHandle<()>>> = Mutex::new(None);
static THREAD_ID: AtomicU32 = AtomicU32::new(0);
static OPEN: AtomicBool = AtomicBool::new(false);
static NOTES: LazyLock<Mutex<HashMap<String, Vec<Note>>>> = LazyLock::new(|| Mutex::new(HashMap::new()));
static CURRENT_URL: Mutex<String> = Mutex::new(String::new());
/// Ultimo indirizzo navigato con successo in questa sessione dell'app (vuoto se nessuno):
/// quando il browser viene riaperto dai comandi MCP ci torna invece di about:blank.
static LAST_ADDRESS: Mutex<String> = Mutex::new(String::new());
static CONSOLE_ERRORS: Mutex<Vec<String>> = Mutex::new(Vec::new());
static CONSOLE_DIRTY: AtomicBool = AtomicBool::new(false);
static DETAIL: AtomicU32 = AtomicU32::new(1);
static NOTIFY: Mutex<Option<Box<dyn Fn() + Send + 'static>>> = Mutex::new(None);
static THEME: Mutex<Option<Theme>> = Mutex::new(None);
/// Finestra del browser (per ridisegnare la barra dagli handler della pagina).
static BROWSER_HWND: AtomicIsize = AtomicIsize::new(0);
/// Modalità annotazione attiva nella pagina (riportata da overlay.js).
static ANNOTATING: AtomicBool = AtomicBool::new(false);
/// URL la cui navigazione è fallita (server non raggiungibile): la pagina d'errore la riprova.
static FAILED_URL: Mutex<String> = Mutex::new(String::new());
/// La prossima navigazione completata è la nostra pagina d'errore (`NavigateToString`).
static SHOWING_ERROR: AtomicBool = AtomicBool::new(false);
/// Nome del pane attivo di spritzer, dove finisce il testo inviato all'agente.
static AGENT_TARGET: Mutex<String> = Mutex::new(String::new());
/// Testo chiesto dalla pagina ("Invia all'agente"), in attesa che l'app lo incolli.
static FORWARD: Mutex<Option<String>> = Mutex::new(None);
/// Navigazione in corso (fra NavigationStarting e NavigationCompleted).
static LOADING: AtomicBool = AtomicBool::new(false);
/// Ultimo URL vero (non about:/data:) di cui è partita la navigazione.
static LAST_NAV_URL: Mutex<String> = Mutex::new(String::new());
/// Finestra di spritzer che ospita il browser come pannello (0 = finestra separata).
static HOST: AtomicIsize = AtomicIsize::new(0);
/// Posizione del pannello nella finestra ospite (pixel fisici), decisa dal layout dell'app.
static BOUNDS: Mutex<(i32, i32, i32, i32)> = Mutex::new((0, 0, 800, 600));
/// Rettangoli (x, y, w, h in pixel fisici della finestra ospite) coperti da elementi dell'app
/// disegnati sopra il pannello (menu, launcher, editor a comparsa, pannelli): lì il browser viene
/// ritagliato, così l'app li mostra e riceve i click.
static CUTOUTS: Mutex<Vec<Cutout>> = Mutex::new(Vec::new());
/// Pulsante della barra sotto il mouse (rettangolo nella finestra ospite in pixel fisici e testo
/// italiano): il tooltip lo disegna l'app, come i suoi, ritagliando il browser.
static TOOL_TIP: Mutex<Option<ToolTip>> = Mutex::new(None);

/// Pulsante della barra per il tooltip: (x, y, w, h) in pixel fisici della finestra ospite e
/// testo italiano da tradurre.
pub type ToolTip = ((i32, i32, i32, i32), &'static str);

/// Canale verso il thread del browser con la sua generazione. Ogni avvio ne apre uno nuovo; la
/// chiusura (✕ del browser) lo svuota subito, così i comandi che arrivano durante o dopo vanno a
/// un thread nuovo invece di perdersi in quello che sta uscendo. Un thread svuota solo il canale
/// della propria generazione, mai quello di un browser riaperto nel frattempo.
struct CmdSlot<T> {
    generation: u64,
    tx: Option<Sender<T>>,
}

impl<T> CmdSlot<T> {
    const fn new() -> Self {
        Self { generation: 0, tx: None }
    }

    fn is_running(&self) -> bool {
        self.tx.is_some()
    }

    /// Apre un canale nuovo se non ce n'è uno: generazione e ricevitore per il thread da avviare.
    /// `None` se un browser è già in vita.
    fn start(&mut self) -> Option<(u64, Receiver<T>)> {
        if self.tx.is_some() {
            return None;
        }
        let (tx, rx) = mpsc::channel();
        self.generation += 1;
        self.tx = Some(tx);
        Some((self.generation, rx))
    }

    /// Chiude il canale della generazione `generation` (se è ancora quello corrente).
    fn stop(&mut self, generation: u64) -> bool {
        if self.generation != generation || self.tx.is_none() {
            return false;
        }
        self.tx = None;
        true
    }

    /// Manda un comando al thread in vita; false se non c'è (comando scartato).
    fn send(&self, cmd: T) -> bool {
        self.tx.as_ref().is_some_and(|tx| tx.send(cmd).is_ok())
    }
}

enum Command {
    Navigate(String),
    ToggleAnnotation,
    /// Codice da eseguire sul thread del browser (strumenti MCP, vedi `automation.rs`).
    Run(Box<dyn FnOnce(&mut Browser) + Send>),
}

/// Una nota raccolta sulla pagina. `x/y/w/h` sono in coordinate del documento (CSS px),
/// usate sia per il Markdown che come clip dello screenshot. `shot` è il percorso del PNG.
#[derive(Clone)]
struct Note {
    id: String,
    url: String,
    selector: String,
    tag: String,
    classes: String,
    text: String,
    x: i64,
    y: i64,
    w: i64,
    h: i64,
    styles: String,
    note: String,
    note_type: String,
    severity: String,
    mode: String,
    react: String,
    source: String,
    shot: String,
    /// Descrizione leggibile dell'elemento («pulsante «Salva»») e dove si trova nella pagina.
    label: String,
    context: String,
    /// Segnata come risolta dall'agente (`browser_resolve_note`), con la spiegazione.
    resolved: bool,
    solution: String,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Tool {
    Back,
    Fwd,
    Reload,
    Annotate,
    Dev,
    Errors,
    /// Chiude il pannello (da pannello non c'è la barra del titolo di Windows).
    Close,
}

const TOOLS: [Tool; 7] = [Tool::Back, Tool::Fwd, Tool::Reload, Tool::Annotate, Tool::Dev, Tool::Errors, Tool::Close];

/// Zona interattiva sotto il puntatore.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Hit {
    Tool(Tool),
    Addr,
    Clear,
    ClosePanel,
}

/// Tema corrente (quello dell'app, o il primo della lista prima di [`set_theme`]).
fn theme() -> Theme {
    THEME.lock().unwrap().clone().unwrap_or_else(|| crate::entity::theme::THEMES[0].clone())
}

fn css(c: u32) -> String {
    format!("#{c:06x}")
}

/// Colori del tema come oggetto JS per overlay.js e la pagina d'errore.
fn theme_json(t: &Theme) -> Value {
    serde_json::json!({
        "bg": css(t.bg), "fg": css(t.fg), "base": css(t.base), "mantle": css(t.mantle),
        "surface": css(t.surface), "muted": css(t.muted), "accent": css(t.accent),
        "ok": css(t.ok), "warn": css(t.warn), "err": css(t.err),
        "info": css(t.terminal.ansi[4]), "magenta": css(t.terminal.ansi[5]),
        "dark": is_dark(t.bg),
        "lang": crate::entity::i18n::lang().id(),
    })
}

fn is_dark(bg: u32) -> bool {
    let (r, g, b) = ((bg >> 16) & 0xff, (bg >> 8) & 0xff, bg & 0xff);
    (r * 299 + g * 587 + b * 114) / 1000 < 128
}

/// Chiede alla finestra di risincronizzare la barra con la WebView; `take_addr` riporta
/// nell'indirizzo l'URL corrente (se l'utente non lo sta scrivendo).
fn post_repaint(take_addr: bool) {
    let h = BROWSER_HWND.load(Ordering::SeqCst);
    if h != 0 {
        unsafe {
            let _ = PostMessageW(Some(HWND(h as *mut _)), WM_BROWSER_REPAINT, WPARAM(take_addr as usize), LPARAM(0));
        }
    }
}

fn repaint_toolbar() {
    post_repaint(false);
}

/// Fine navigazione: se il server non risponde mostra la pagina d'errore nel tema (che riprova
/// da sola), altrimenti azzera lo stato d'errore. Gli altri errori restano alla pagina di Edge.
fn on_navigation_completed(webview: &ICoreWebView2, ok: bool, status: COREWEBVIEW2_WEB_ERROR_STATUS) {
    if ok {
        if !SHOWING_ERROR.swap(false, Ordering::SeqCst) {
            FAILED_URL.lock().unwrap().clear();
        }
        return;
    }
    SHOWING_ERROR.store(false, Ordering::SeqCst);
    if status == COREWEBVIEW2_WEB_ERROR_STATUS_OPERATION_CANCELED {
        return;
    }
    let url = LAST_NAV_URL.lock().unwrap().clone();
    let Some(reason) = status_text(status) else {
        push_console_error(format!("[navigazione] {url}: errore {}", status.0));
        return;
    };
    if url.is_empty() {
        return;
    }
    let first = {
        let mut failed = FAILED_URL.lock().unwrap();
        let first = *failed != url;
        *failed = url.clone();
        first
    };
    if first {
        push_console_error(format!("[navigazione] {url}: {reason}"));
    }
    SHOWING_ERROR.store(true, Ordering::SeqCst);
    let html = error_page(&url, reason);
    unsafe {
        let html = CoTaskMemPWSTR::from(html.as_str());
        let _ = webview.NavigateToString(*html.as_ref().as_pcwstr());
    }
}


/// true se l'URL è una pagina interna (about:/data:), non una pagina web vera.
fn is_internal_url(url: &str) -> bool {
    url.starts_with("about:") || url.starts_with("data:")
}

/// Nuovo valore dell'ultimo indirizzo dopo una navigazione: si aggiorna solo se la navigazione
/// è riuscita e porta a una pagina vera (non interna né la nostra pagina d'errore).
fn updated_last_address(url: &str, ok: bool, our_error_page: bool) -> Option<String> {
    (ok && !our_error_page && !url.is_empty() && !is_internal_url(url)).then(|| url.to_string())
}

fn remember_last_address(url: &str, ok: bool, our_error_page: bool) {
    if let Some(url) = updated_last_address(url, ok, our_error_page) {
        *LAST_ADDRESS.lock().unwrap() = url;
    }
}

fn last_address_or_blank_from(last: &str) -> String {
    if last.is_empty() { "about:blank".to_string() } else { last.to_string() }
}

/// Ultimo indirizzo navigato con successo, oppure about:blank se non ce n'è uno (browser mai
/// aperto su una pagina in questa sessione dell'app).
fn last_address_or_blank() -> String {
    let last = LAST_ADDRESS.lock().unwrap().clone();
    last_address_or_blank_from(&last)
}

#[cfg(test)]
fn set_last_address_for_test(url: &str) {
    *LAST_ADDRESS.lock().unwrap() = url.to_string();
}

/// Apre (o riapre) il browser di debug e naviga su `url`. `cwd` è riservato a usi futuri
/// (es. cartella del profilo WebView2) e per ora è ignorato.
pub fn open(url: &str, _cwd: &str) {
    start_or_send(url, Some(Command::Navigate(url.to_string())), false);
}

/// true se c'è un thread del browser in vita (anche con la finestra nascosta o ridotta a icona).
fn is_running() -> bool {
    CMD_TX.lock().unwrap().is_running()
}

/// Se il browser non c'è (mai aperto, o chiuso col ✕) avvia un thread nuovo su `start_url`;
/// altrimenti gli manda `cmd`. Con `queue_on_start` il comando va anche al thread appena
/// avviato (strumenti MCP che devono girare comunque). Decisione e invio avvengono sotto lo
/// stesso lock, quindi un comando non si perde mai fra un browser che si chiude e uno nuovo.
/// Restituisce true se ha avviato un thread.
fn start_or_send(start_url: &str, cmd: Option<Command>, queue_on_start: bool) -> bool {
    start_or_send_with(start_url, cmd, queue_on_start, || {})
}

/// Come [`start_or_send`], ma chiama `before_spawn` dopo aver deciso di avviare un thread e
/// prima di crearlo (così può registrare l'attesa della prima navigazione senza perderla).
fn start_or_send_with(
    start_url: &str,
    cmd: Option<Command>,
    queue_on_start: bool,
    before_spawn: impl FnOnce(),
) -> bool {
    let mut slot = CMD_TX.lock().unwrap();
    let Some((generation, rx)) = slot.start() else {
        if let Some(cmd) = cmd {
            send_locked(&slot, cmd);
        }
        return false;
    };
    if queue_on_start && let Some(cmd) = cmd {
        slot.send(cmd);
    }
    before_spawn();
    let url = start_url.to_string();
    let previous = LAST_THREAD.lock().unwrap().take();
    // OPEN diventa true quando la finestra si mostra davvero (`Browser::show`), che avvisa l'app.
    let spawned = std::thread::Builder::new().name("spritzer-browser".into()).spawn(move || {
        // Il browser chiuso prima finisce di uscire (finestra, controller, processi WebView2):
        // così i due thread non si contendono lo stato condiviso né la cartella del profilo.
        if let Some(previous) = previous {
            let _ = previous.join();
        }
        run_browser_thread(rx, url, generation);
        CMD_TX.lock().unwrap().stop(generation);
        OPEN.store(false, Ordering::SeqCst);
        notify();
    });
    match spawned {
        Ok(handle) => *LAST_THREAD.lock().unwrap() = Some(handle),
        Err(_) => {
            slot.stop(generation);
        }
    }
    true
}

/// true se la finestra del browser è attualmente visibile.
pub fn is_open() -> bool {
    OPEN.load(Ordering::SeqCst)
}

/// Politica di smistamento dei link (configurabile in futuro): `localhost`/loopback interni,
/// tutto il resto nel browser di sistema.
pub fn should_open_internal(url: &str) -> bool {
    let lower = url.trim().to_ascii_lowercase();
    let after_scheme = lower.split("://").nth(1).unwrap_or(&lower);
    let authority = after_scheme.split(['/', '?', '#']).next().unwrap_or_default();
    let host = if let Some(rest) = authority.strip_prefix('[') {
        rest.split(']').next().unwrap_or("")
    } else if authority.matches(':').count() == 1 {
        authority.split(':').next().unwrap_or("")
    } else {
        authority
    };
    let host = host.trim_end_matches('.');
    matches!(host, "localhost" | "127.0.0.1" | "::1" | "0.0.0.0" | "::") || host.ends_with(".localhost")
}

/// Apre l'URL nel browser di sistema.
pub fn open_external(url: &str) {
    let wide = wide_z(url);
    unsafe {
        let _ = ShellExecuteW(
            None,
            w!("open"),
            PCWSTR(wide.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        );
    }
}

/// Attiva/disattiva la modalità annotazione nella pagina corrente.
pub fn toggle_annotation() {
    send(Command::ToggleAnnotation);
}

/// Registra un callback chiamato (dal thread del browser) ogni volta che cambia l'elenco delle
/// note o degli errori console/rete. Usato per svegliare l'interfaccia dell'app.
pub fn set_notify(cb: Box<dyn Fn() + Send + 'static>) {
    *NOTIFY.lock().unwrap() = Some(cb);
}

/// Applica il tema dell'app alla finestra del browser (titolo scuro/chiaro, sfondo WebView2,
/// barra, pannello errori e overlay di annotazione nella pagina). Chiamabile anche prima di [`open`]: in quel caso memorizza solo i colori.
pub fn set_theme(t: &Theme) {
    *THEME.lock().unwrap() = Some(t.clone());
    let tid = THREAD_ID.load(Ordering::SeqCst);
    if tid != 0 {
        unsafe {
            let _ = PostThreadMessageW(tid, WM_BROWSER_THEME, WPARAM(0), LPARAM(0));
        }
    }
}

/// Nome del pane che riceverà le note ("Invia all'agente"), mostrato nella pagina. L'app lo
/// aggiorna quando cambia il pane attivo; se è cambiato, la pagina viene aggiornata.
pub fn set_agent_target(label: &str) {
    let label = short_target(label);
    let label = label.as_str();
    {
        let mut cur = AGENT_TARGET.lock().unwrap();
        if *cur == label {
            return;
        }
        *cur = label.to_string();
    }
    let tid = THREAD_ID.load(Ordering::SeqCst);
    if tid != 0 {
        unsafe { let _ = PostThreadMessageW(tid, WM_BROWSER_EXPORT, WPARAM(0), LPARAM(0)); }
    }
}

/// Nome leggibile del pane: un titolo che è il percorso di un eseguibile
/// (`C:\\...\\powershell.exe`) diventa il nome del programma (`powershell`).
fn short_target(label: &str) -> String {
    let l = label.trim();
    let looks_path = l.contains('\\') || (l.contains('/') && !l.contains(' '));
    if !looks_path {
        return l.to_string();
    }
    let last = l.rsplit(['\\', '/']).find(|s| !s.is_empty()).unwrap_or(l);
    let lower = last.to_ascii_lowercase();
    match lower.strip_suffix(".exe") {
        Some(_) => last[..last.len() - 4].to_string(),
        None => last.to_string(),
    }
}

/// Testo che la pagina ha chiesto di inviare all'agente (pulsante "Invia all'agente"), se c'è.
/// L'app lo ritira quando riceve la notifica di [`set_notify`] e lo incolla nel pane attivo.
pub fn take_forward() -> Option<String> {
    FORWARD.lock().unwrap().take()
}

/// Testo per l'agente e destinazione, come li mostra il pannello note della pagina.
fn export_info() -> Value {
    serde_json::json!({ "markdown": notes_markdown(), "target": AGENT_TARGET.lock().unwrap().clone() })
}

fn push_export(webview: &ICoreWebView2) {
    let js = format!("window.__spritzer && window.__spritzer.setExport && window.__spritzer.setExport({})", export_info());
    exec_js(webview, &js);
}

/// La finestra principale di spritzer: il browser si apre come pannello dentro di lei
/// (finestra figlia) invece che come finestra separata.
pub fn set_host(hwnd: isize) {
    HOST.store(hwnd, Ordering::SeqCst);
}

/// Posizione del pannello del browser nella finestra ospite, in pixel fisici. L'app la chiama a
/// ogni layout; il browser la applica dal suo thread (mai chiamate sincrone fra i due thread).
pub fn set_bounds(x: i32, y: i32, w: i32, h: i32) {
    {
        let mut b = BOUNDS.lock().unwrap();
        if *b == (x, y, w, h) {
            return;
        }
        *b = (x, y, w, h);
    }
    let h = BROWSER_HWND.load(Ordering::SeqCst);
    if h != 0 {
        unsafe {
            let _ = PostMessageW(Some(HWND(h as *mut _)), WM_BROWSER_BOUNDS, WPARAM(0), LPARAM(0));
        }
    }
}

/// Area della finestra ospite dove l'app disegna sopra il browser, in pixel fisici: x, y, w, h e raggio degli angoli (0 = dritti).
pub type Cutout = (i32, i32, i32, i32, i32);
/// Ritaglia dal browser (region della finestra) le aree [`Cutout`], che mostrano l'app con gli angoli dei popup; lista vuota = browser intero.
pub fn set_cutouts(rects: Vec<Cutout>) {
    {
        let mut c = CUTOUTS.lock().unwrap();
        if *c == rects {
            return;
        }
        *c = rects;
    }
    let h = BROWSER_HWND.load(Ordering::SeqCst);
    if h != 0 {
        unsafe {
            let _ = PostMessageW(Some(HWND(h as *mut _)), WM_BROWSER_BOUNDS, WPARAM(0), LPARAM(0));
        }
    }
}

/// Note della pagina corrente raccolte come testo Markdown pronto per un agente. Il livello di
/// dettaglio (compatto/standard/dettagliato/completo) è lo stato interno selezionato dalla pagina.
pub fn notes_markdown() -> String {
    let detail = DETAIL.load(Ordering::SeqCst);
    let url = CURRENT_URL.lock().unwrap().clone();
    let notes = NOTES.lock().unwrap();
    let Some(list) = notes.get(&url) else { return String::new() };
    markdown_for(&url, list, detail, crate::entity::i18n::lang())
}

/// Testo per l'agente delle note *aperte* di una pagina (le risolte non si mandano più), nella
/// lingua `lang` dell'interfaccia (i testi italiani sono le chiavi del dizionario di `entity::i18n`).
fn markdown_for(url: &str, list: &[Note], detail: u32, lang: crate::entity::i18n::Lang) -> String {
    let open: Vec<&Note> = list.iter().filter(|n| !n.resolved).collect();
    if open.is_empty() {
        return String::new();
    }
    let t = |it: &'static str| crate::entity::i18n::t(lang, it);
    // Intestazione: dice all'agente da dove arrivano le note, cosa farne e come chiuderle.
    let mut out = format!(
        "{}\n\n{} {url}\n{} {} {}\n{}\n\n",
        t("# Note dal browser di debug di spritzer"),
        t("Pagina:"),
        open.len(),
        if open.len() == 1 { t("annotazione") } else { t("annotazioni") },
        t("sulla pagina: ogni nota dice quale elemento (descrizione, posizione, selettore CSS) e cosa va cambiato."),
        t("Quando hai sistemato una nota chiama lo strumento MCP `browser_resolve_note` del server `spritzer` con il suo id e una frase che spiega la soluzione: la nota sparisce dalla pagina e l'utente legge la spiegazione. Puoi verificare il risultato con `browser_open`, `browser_snapshot` e `browser_screenshot`."),
    );
    for (i, n) in open.iter().enumerate() {
        let title = if n.label.is_empty() { String::new() } else { format!(" — {}", n.label) };
        out.push_str(&format!("## {} {}{title}\n\n", t("Nota"), i + 1));
        if !n.note.is_empty() {
            out.push_str(&format!("{}\n\n", n.note));
        }
        out.push_str(&format!("- {}: `{}`\n", t("Id"), n.id));
        if !n.label.is_empty() {
            out.push_str(&format!("- {}: {}\n", t("Elemento"), n.label));
        }
        if !n.context.is_empty() {
            out.push_str(&format!("- {}: {}\n", t("Dove"), n.context));
        }
        if !n.selector.is_empty() {
            out.push_str(&format!("- {}: `{}`\n", t("Selettore"), n.selector));
        }
        if n.mode == "text" && !n.text.is_empty() {
            out.push_str(&format!("- {}: «{}»\n", t("Testo selezionato"), n.text));
        }
        if detail >= 1 {
            if !n.tag.is_empty() && n.tag != "multi" && n.tag != "area" {
                out.push_str(&format!("- Tag: `<{}>`\n", n.tag));
            }
            if !n.classes.is_empty() {
                out.push_str(&format!("- {}: `{}`\n", t("Classi"), n.classes));
            }
            if !n.text.is_empty() && n.mode != "text" {
                out.push_str(&format!("- {}: «{}»\n", t("Testo dell'elemento"), n.text));
            }
            out.push_str(&format!("- {}: x={} y={} w={} h={}\n", t("Posizione/dimensioni (px nella pagina)"), n.x, n.y, n.w, n.h));
            if !n.styles.is_empty() {
                out.push_str(&format!("- {}: {}\n", t("Stili calcolati"), n.styles));
            }
        }
        if detail >= 2 {
            // Tipo e gravità sono salvati con le parole italiane della pagina: qui si traducono.
            let word = |v: &str| -> String {
                match v {
                    "modifica" => t("modifica"),
                    "domanda" => t("domanda"),
                    "bloccante" => t("bloccante"),
                    "importante" => t("importante"),
                    "suggerimento" => t("suggerimento"),
                    other => other,
                }
                .to_string()
            };
            if !n.note_type.is_empty() {
                out.push_str(&format!("- {}: {}\n", t("Tipo"), word(&n.note_type)));
            }
            if !n.severity.is_empty() {
                out.push_str(&format!("- {}: {}\n", t("Gravità"), word(&n.severity)));
            }
            if !n.react.is_empty() {
                out.push_str(&format!("- {}: {}\n", t("Componente React"), n.react));
            }
            if !n.source.is_empty() {
                out.push_str(&format!("- {}: {}\n", t("Sorgente"), n.source));
            }
        }
        if detail >= 3 && !n.shot.is_empty() {
            out.push_str(&format!("- Screenshot: `{}`\n", n.shot));
        }
        out.push('\n');
    }
    out
}

/// Segna una nota come risolta con la spiegazione della soluzione (strumento MCP). La pagina,
/// se è aperta su quell'URL, la toglie e mostra la spiegazione.
pub fn resolve_note(id: &str, solution: &str) -> Result<String, String> {
    let (url, label) = {
        let mut notes = NOTES.lock().unwrap();
        let found = notes.iter_mut().find_map(|(url, list)| list.iter_mut().find(|n| n.id == id).map(|n| (url.clone(), n)));
        let Some((url, n)) = found else { return Err(crate::entity::i18n::fill("nessuna nota con id `{}`: usa browser_notes per l'elenco", &[id])) };
        n.resolved = true;
        n.solution = solution.to_string();
        (url, n.label.clone())
    };
    notify();
    let id_js = serde_json::to_string(id).unwrap_or_default();
    let sol_js = serde_json::to_string(solution).unwrap_or_default();
    if is_running() {
        send(Command::Run(Box::new(move |b: &mut Browser| {
            b.exec(&format!("window.__spritzer && window.__spritzer.onResolved && window.__spritzer.onResolved({id_js}, {sol_js})"));
            push_export(&b.webview);
        })));
    }
    Ok(crate::entity::i18n::fill("Nota `{}` ({}) segnata come risolta su {}.", &[id, &label, &url]))
}

/// Tutte le note (aperte e risolte) di tutte le pagine, per lo strumento MCP `browser_notes`.
pub fn all_notes_markdown(include_resolved: bool) -> String {
    let notes = NOTES.lock().unwrap();
    let detail = DETAIL.load(Ordering::SeqCst).max(2);
    let lang = crate::entity::i18n::lang();
    let mut out = String::new();
    let mut urls: Vec<&String> = notes.keys().collect();
    urls.sort();
    for url in urls {
        let list = &notes[url];
        out.push_str(&markdown_for(url, list, detail, lang));
        if include_resolved {
            for n in list.iter().filter(|n| n.resolved) {
                out.push_str(&format!(
                    "- {} `{}` ({}): {} — {}: {}\n",
                    crate::entity::i18n::t(lang, "Risolta"),
                    n.id,
                    n.label,
                    n.note,
                    crate::entity::i18n::t(lang, "soluzione"),
                    n.solution
                ));
            }
        }
    }
    out
}

/// Errori di console e di rete catturati finora.
pub fn console_errors() -> Vec<String> {
    CONSOLE_ERRORS.lock().unwrap().clone()
}

/// Indirizzo della pagina corrente del browser (vuoto se nessuna).
pub fn current_url() -> String {
    CURRENT_URL.lock().unwrap().clone()
}

/// Pulsante della barra del browser sotto il mouse, per il tooltip. Quando cambia il browser
/// sveglia l'app (`set_notify`).
pub fn hovered_tool() -> Option<ToolTip> {
    *TOOL_TIP.lock().unwrap()
}

fn notify() {
    let guard = NOTIFY.lock().unwrap();
    if let Some(cb) = guard.as_ref() {
        cb();
    }
}

fn push_console_error(msg: String) {
    CONSOLE_ERRORS.lock().unwrap().push(msg);
    CONSOLE_DIRTY.store(true, Ordering::SeqCst);
    notify();
}

/// Manda un comando al browser in vita; false se non c'è (mai aperto o chiuso: comando scartato).
fn send(cmd: Command) -> bool {
    send_locked(&CMD_TX.lock().unwrap(), cmd)
}

fn send_locked(slot: &CmdSlot<Command>, cmd: Command) -> bool {
    if slot.send(cmd) {
        // Sveglia il ciclo dei messaggi. Se il thread nuovo sta ancora aspettando quello vecchio,
        // THREAD_ID è del vecchio (o 0): il comando resta nel canale e si esegue all'avvio.
        let tid = THREAD_ID.load(Ordering::SeqCst);
        if tid != 0 {
            unsafe {
                let _ = PostThreadMessageW(tid, WM_APP, WPARAM(0), LPARAM(0));
            }
        }
        true
    } else {
        false
    }
}

fn get_str(v: &Value, k: &str) -> String {
    v.get(k).and_then(|x| x.as_str()).unwrap_or_default().to_string()
}

fn parse_pos(v: &Value) -> (i64, i64, i64, i64) {
    let p = v.get("pos");
    (
        p.and_then(|p| p.get("x")).and_then(Value::as_i64).unwrap_or(0),
        p.and_then(|p| p.get("y")).and_then(Value::as_i64).unwrap_or(0),
        p.and_then(|p| p.get("w")).and_then(Value::as_i64).unwrap_or(0),
        p.and_then(|p| p.get("h")).and_then(Value::as_i64).unwrap_or(0),
    )
}

fn parse_styles(v: &Value) -> String {
    v.get("styles")
        .and_then(|s| s.as_object())
        .map(|obj| {
            obj.iter().map(|(k, val)| format!("{k}: {}", val.as_str().unwrap_or_default())).collect::<Vec<_>>().join("; ")
        })
        .unwrap_or_default()
}

fn handle_page_message(json: &str, webview: &ICoreWebView2) {
    let Ok(mut v) = serde_json::from_str::<Value>(json) else { return };
    // overlay.js invia `JSON.stringify(obj)`: WebMessageAsJson lo restituisce come stringa JSON,
    // da decodificare una seconda volta.
    if let Some(inner) = v.as_str() {
        let Ok(parsed) = serde_json::from_str::<Value>(inner) else { return };
        v = parsed;
    }
    let Some(kind) = v.get("kind").and_then(|k| k.as_str()) else { return };
    match kind {
        "note" => handle_note(&v, webview),
        "delete" => {
            handle_delete_note(&v);
            push_export(webview);
        }
        "notesRequest" => handle_notes_request(&v, webview),
        "detail" => {
            if let Some(level) = v.get("level").and_then(|l| l.as_i64()) {
                DETAIL.store(level.clamp(0, 3) as u32, Ordering::SeqCst);
            }
            push_export(webview);
        }
        "copy" => {
            let md = notes_markdown();
            if !md.is_empty() {
                set_clipboard(&md);
            }
        }
        "forward" => {
            let md = notes_markdown();
            if !md.is_empty() {
                *FORWARD.lock().unwrap() = Some(md);
                notify();
            }
        }
        "annotation" => {
            let on = v.get("active").and_then(Value::as_bool).unwrap_or(false);
            ANNOTATING.store(on, Ordering::SeqCst);
            repaint_toolbar();
        }
        "retry" => {
            let url = FAILED_URL.lock().unwrap().clone();
            if !url.is_empty() && OPEN.load(Ordering::SeqCst) {
                let wide = wide_z(&url);
                unsafe { let _ = webview.Navigate(PCWSTR(wide.as_ptr())); }
            }
        }
        "console" => {
            let level = v.get("level").and_then(|l| l.as_str()).unwrap_or("error");
            let msg = v.get("message").and_then(|m| m.as_str()).unwrap_or_default();
            if level == "error" || level == "warn" {
                push_console_error(format!("[{level}] {msg}"));
            }
        }
        _ => {}
    }
}

fn parse_note(v: &Value) -> Option<Note> {
    let id = get_str(v, "id");
    let url = get_str(v, "url");
    if id.is_empty() || url.is_empty() {
        return None;
    }
    let (x, y, w, h) = parse_pos(v);
    Some(Note {
        id,
        url,
        selector: get_str(v, "selector"),
        tag: get_str(v, "tag"),
        classes: get_str(v, "classes"),
        text: get_str(v, "text"),
        x,
        y,
        w,
        h,
        styles: parse_styles(v),
        note: get_str(v, "note"),
        note_type: get_str(v, "note_type"),
        severity: get_str(v, "severity"),
        mode: get_str(v, "mode"),
        react: get_str(v, "react"),
        source: get_str(v, "source"),
        shot: String::new(),
        label: get_str(v, "label"),
        context: get_str(v, "context"),
        resolved: false,
        solution: String::new(),
    })
}

fn handle_note(v: &Value, webview: &ICoreWebView2) {
    let action = v.get("action").and_then(|a| a.as_str()).unwrap_or("add");
    if action == "edit" {
        let url = get_str(v, "url");
        let id = get_str(v, "id");
        let mut notes = NOTES.lock().unwrap();
        if let Some(list) = notes.get_mut(&url)
            && let Some(n) = list.iter_mut().find(|n| n.id == id)
        {
            if let Some(t) = v.get("note").and_then(|x| x.as_str()) { n.note = t.to_string(); }
            if let Some(t) = v.get("note_type").and_then(|x| x.as_str()) { n.note_type = t.to_string(); }
            if let Some(t) = v.get("severity").and_then(|x| x.as_str()) { n.severity = t.to_string(); }
        }
        drop(notes);
        notify();
        push_export(webview);
        return;
    }
    let Some(n) = parse_note(v) else { return };
    let url = n.url.clone();
    let id = n.id.clone();
    NOTES.lock().unwrap().entry(url.clone()).or_default().push(n);
    if !url.is_empty() {
        *CURRENT_URL.lock().unwrap() = url.clone();
    }
    notify();
    push_export(webview);
    if v.get("wantScreenshot").and_then(|x| x.as_bool()).unwrap_or(false)
        && let Some(clip) = v.get("clip").and_then(|c| c.as_object())
    {
        let x = clip.get("x").and_then(Value::as_i64).unwrap_or(0);
        let y = clip.get("y").and_then(Value::as_i64).unwrap_or(0);
        let w = clip.get("w").and_then(Value::as_i64).unwrap_or(0);
        let h = clip.get("h").and_then(Value::as_i64).unwrap_or(0);
        capture_screenshot(webview, url, id, x, y, w, h);
    }
}

fn handle_delete_note(v: &Value) {
    let url = get_str(v, "url");
    let id = get_str(v, "id");
    let mut notes = NOTES.lock().unwrap();
    if let Some(list) = notes.get_mut(&url) {
        list.retain(|n| n.id != id);
    }
    drop(notes);
    notify();
}

fn note_to_json(n: &Note) -> Value {
    serde_json::json!({
        "id": n.id,
        "url": n.url,
        "selector": n.selector,
        "tag": n.tag,
        "classes": n.classes,
        "text": n.text,
        "pos": { "x": n.x, "y": n.y, "w": n.w, "h": n.h },
        "styles": n.styles,
        "note": n.note,
        "note_type": n.note_type,
        "severity": n.severity,
        "mode": n.mode,
        "react": n.react,
        "source": n.source,
        "shot": n.shot,
        "label": n.label,
        "context": n.context,
        "resolved": n.resolved,
        "solution": n.solution,
    })
}

fn handle_notes_request(v: &Value, webview: &ICoreWebView2) {
    let url = get_str(v, "url");
    if !url.is_empty() {
        *CURRENT_URL.lock().unwrap() = url.clone();
    }
    let notes = NOTES.lock().unwrap();
    let list = notes.get(&url).cloned().unwrap_or_default();
    drop(notes);
    let arr: Vec<Value> = list.iter().map(note_to_json).collect();
    let detail = DETAIL.load(Ordering::SeqCst);
    let payload = serde_json::json!({ "notes": arr, "detail": detail, "theme": theme_json(&theme()), "exportInfo": export_info() });
    let js = format!(
        "window.__spritzer && window.__spritzer.loadNotes && window.__spritzer.loadNotes({payload})"
    );
    exec_js(webview, &js);
}

/// Testo negli appunti di Windows, a capo CRLF.
fn set_clipboard(text: &str) {
    super::clipboard::set_text(&text.replace("\r\n", "\n").replace('\n', "\r\n"));
}

fn exec_js(webview: &ICoreWebView2, js: &str) {
    let webview = webview.clone();
    let js = String::from(js);
    let handler = ExecuteScriptCompletedHandler::create(Box::new(|_ec, _json| Ok(())));
    unsafe {
        let js = CoTaskMemPWSTR::from(js.as_str());
        let _ = webview.ExecuteScript(*js.as_ref().as_pcwstr(), &handler);
    }
}

fn capture_screenshot(webview: &ICoreWebView2, url: String, id: String, x: i64, y: i64, w: i64, h: i64) {
    if w <= 0 || h <= 0 {
        return;
    }
    let params = serde_json::json!({
        "format": "png",
        "clip": { "x": x, "y": y, "width": w, "height": h, "scale": 1 }
    })
    .to_string();
    let webview = webview.clone();
    let webview_inner = webview.clone();
    let handler = CallDevToolsProtocolMethodCompletedHandler::create(Box::new(move |ec, json| {
        if ec.is_ok()
            && let Ok(v) = serde_json::from_str::<Value>(&json)
            && let Some(data) = v.get("data").and_then(|d| d.as_str())
        {
            let bytes = base64_decode(data);
            if !bytes.is_empty()
                && let Some(path) = save_shot(&bytes, &id)
            {
                let mut notes = NOTES.lock().unwrap();
                if let Some(list) = notes.get_mut(&url)
                    && let Some(n) = list.iter_mut().find(|n| n.id == id)
                {
                    n.shot = path.clone();
                }
                drop(notes);
                let id_json = serde_json::to_string(&id).unwrap_or_else(|_| "null".into());
                let path_json = serde_json::to_string(&path).unwrap_or_else(|_| "null".into());
                exec_js(
                    &webview_inner,
                    &format!("window.__spritzer && window.__spritzer.onScreenshot && window.__spritzer.onScreenshot({id_json}, {path_json})"),
                );
                notify();
                push_export(&webview_inner);
            }
        }
        Ok(())
    }));
    unsafe {
        let domain = CoTaskMemPWSTR::from("Page.captureScreenshot");
        let params_cs = CoTaskMemPWSTR::from(params.as_str());
        let _ = webview.CallDevToolsProtocolMethod(*domain.as_ref().as_pcwstr(), *params_cs.as_ref().as_pcwstr(), &handler);
    }
}

fn save_shot(bytes: &[u8], id: &str) -> Option<String> {
    let base = std::env::var("LOCALAPPDATA")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|_| std::env::temp_dir().join("spritzer"));
    let dir = base.join("spritzer").join("shots");
    let _ = std::fs::create_dir_all(&dir);
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let safe: String = id.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-').collect();
    let name = format!("shot_{secs}_{safe}.png");
    let path = dir.join(&name);
    std::fs::write(&path, bytes).ok()?;
    Some(path.to_string_lossy().into_owned())
}

fn base64_decode(s: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(s.len() * 3 / 4);
    let mut buf: u32 = 0;
    let mut bits: u32 = 0;
    for c in s.bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => continue,
        };
        buf = (buf << 6) | v as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((buf >> bits) as u8);
        }
    }
    out
}

/// Colore 0xRRGGBB → `COLORREF` (0x00BBGGRR).
fn colorref(c: u32) -> COLORREF {
    COLORREF(((c & 0xff) << 16) | (c & 0xff00) | ((c >> 16) & 0xff))
}

fn pt_from_lp(lp: LPARAM) -> POINT {
    POINT { x: (lp.0 & 0xffff) as i16 as i32, y: ((lp.0 >> 16) & 0xffff) as i16 as i32 }
}

fn in_rect(r: &RECT, p: &POINT) -> bool {
    p.x >= r.left && p.x < r.right && p.y >= r.top && p.y < r.bottom
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

/// UTF-16 terminata da NUL, per le API `PCWSTR`.
fn wide_z(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

fn fill(hdc: HDC, r: &RECT, color: u32) {
    unsafe {
        let b = CreateSolidBrush(colorref(color));
        let _ = FillRect(hdc, r, b);
        let _ = DeleteObject(HGDIOBJ(b.0));
    }
}

/// Bordo di 1 px (come `Draw::outline` dell'app).
fn frame(hdc: HDC, r: &RECT, color: u32) {
    fill(hdc, &RECT { bottom: r.top + 1, ..*r }, color);
    fill(hdc, &RECT { top: r.bottom - 1, ..*r }, color);
    fill(hdc, &RECT { right: r.left + 1, ..*r }, color);
    fill(hdc, &RECT { left: r.right - 1, ..*r }, color);
}

fn text_width(hdc: HDC, s: &str) -> i32 {
    let mut size = SIZE::default();
    unsafe { let _ = GetTextExtentPoint32W(hdc, &wide(s), &mut size); }
    size.cx
}

fn select_font(hdc: HDC, f: HFONT) {
    unsafe { let _ = SelectObject(hdc, HGDIOBJ(f.0)); }
}

/// Testo su una riga, centrato in verticale, con puntini se non ci sta.
fn draw_text(hdc: HDC, r: &RECT, s: &str, color: u32, center: bool) {
    unsafe {
        let _ = SetTextColor(hdc, colorref(color));
        let mut buf = wide(s);
        let mut rc = *r;
        let mut fmt = DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_END_ELLIPSIS;
        if center {
            fmt |= DT_CENTER;
        }
        let _ = DrawTextW(hdc, &mut buf, &mut rc, fmt);
    }
}

fn make_font(face: &str, px: i32, weight: i32) -> HFONT {
    let f = wide_z(face);
    unsafe {
        CreateFontW(
            -px, 0, 0, 0, weight, 0, 0, 0, DEFAULT_CHARSET, OUT_DEFAULT_PRECIS,
            CLIP_DEFAULT_PRECIS, CLEARTYPE_QUALITY, 0, PCWSTR(f.as_ptr()),
        )
    }
}

/// true se GDI ha davvero trovato `face` (altrimenti avrebbe sostituito il font).
fn font_is(font: HFONT, face: &str) -> bool {
    unsafe {
        let dc = CreateCompatibleDC(None);
        let old = SelectObject(dc, HGDIOBJ(font.0));
        let mut buf = [0u16; 64];
        let _ = GetTextFaceW(dc, Some(&mut buf));
        let _ = SelectObject(dc, old);
        let _ = DeleteDC(dc);
        let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        String::from_utf16_lossy(&buf[..end]).eq_ignore_ascii_case(face)
    }
}

/// Font delle icone: Segoe Fluent Icons (Windows 11), altrimenti Segoe MDL2 Assets.
fn make_icon_font(px: i32) -> HFONT {
    let f = make_font("Segoe Fluent Icons", px, 400);
    if font_is(f, "Segoe Fluent Icons") {
        return f;
    }
    unsafe { let _ = DeleteObject(HGDIOBJ(f.0)); }
    make_font("Segoe MDL2 Assets", px, 400)
}

fn delete_font(f: &mut HFONT) {
    if !f.0.is_null() {
        unsafe { let _ = DeleteObject(HGDIOBJ(f.0)); }
        *f = HFONT::default();
    }
}

/// Indirizzo digitato → URL navigabile. Senza schema: `http://` per localhost e IP di rete
/// locale (i server di sviluppo non hanno TLS), `https://` per il resto. `0.0.0.0` e `[::]`
/// (indirizzi di ascolto stampati da molti dev server) non sono navigabili: diventano localhost.
pub fn normalize_url(input: &str) -> String {
    let s = input.trim();
    if s.is_empty() {
        return String::new();
    }
    let lower = s.to_ascii_lowercase();
    let has_scheme = lower.contains("://")
        || ["about:", "data:", "file:", "edge:", "javascript:"].iter().any(|p| lower.starts_with(p));
    let mut url = if has_scheme {
        s.to_string()
    } else {
        let host_port = lower.split(['/', '?', '#']).next().unwrap_or_default();
        let host = if let Some(rest) = host_port.strip_prefix('[') {
            rest.split(']').next().unwrap_or_default()
        } else {
            host_port.split(':').next().unwrap_or_default()
        };
        let local = host == "localhost"
            || host.ends_with(".localhost")
            || host == "::1"
            || host == "::"
            || host == "0.0.0.0"
            || host.starts_with("127.")
            || host.starts_with("10.")
            || host.starts_with("192.168.")
            || (!host.contains('.') && host_port.contains(':'));
        format!("{}://{s}", if local { "http" } else { "https" })
    };
    for any in ["://0.0.0.0", "://[::]"] {
        if let Some(i) = url.find(any) {
            url.replace_range(i + 3..i + any.len(), "localhost");
        }
    }
    url
}

fn status_text(s: COREWEBVIEW2_WEB_ERROR_STATUS) -> Option<&'static str> {
    let tr = crate::entity::i18n::tr;
    Some(match s {
        COREWEBVIEW2_WEB_ERROR_STATUS_CANNOT_CONNECT => tr("connessione rifiutata"),
        COREWEBVIEW2_WEB_ERROR_STATUS_CONNECTION_ABORTED => tr("connessione interrotta"),
        COREWEBVIEW2_WEB_ERROR_STATUS_CONNECTION_RESET => tr("connessione reimpostata"),
        COREWEBVIEW2_WEB_ERROR_STATUS_DISCONNECTED => tr("rete non disponibile"),
        COREWEBVIEW2_WEB_ERROR_STATUS_HOST_NAME_NOT_RESOLVED => tr("nome host non risolto"),
        COREWEBVIEW2_WEB_ERROR_STATUS_SERVER_UNREACHABLE => tr("server irraggiungibile"),
        COREWEBVIEW2_WEB_ERROR_STATUS_TIMEOUT => tr("tempo scaduto"),
        _ => return None,
    })
}

fn html_escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// Pagina mostrata quando il server non risponde: nei colori del tema, con nuovo tentativo
/// automatico ogni 2 s (il server di sviluppo spesso sta ancora partendo).
fn error_page(url: &str, status: &str) -> String {
    let t = theme();
    let host = url.split("://").nth(1).unwrap_or(url).split(['/', '?', '#']).next().unwrap_or(url);
    let host = html_escape(host);
    let status = html_escape(status);
    let i18n = crate::entity::i18n::fill;
    let title = i18n("{} non risponde", &[&host]);
    let heading = i18n("Nessuna risposta da <code>{}</code>", &[&host]);
    let body = i18n("Il server non è raggiungibile ({}). Se lo stai ancora avviando, la pagina si carica da sola appena risponde.", &[&status]);
    let retry = i18n("Nuovo tentativo tra <span id=\"s\">{}</span> s…", &["2"]);
    let retry_now = crate::entity::i18n::tr("Riprova ora");
    format!(
        r#"<!doctype html><html><head><meta charset="utf-8"><meta name="color-scheme" content="{scheme}"><title>{title}</title><style>
html,body{{margin:0;height:100%;background:{bg};color:{fg};font:13px/1.5 'Segoe UI',system-ui,sans-serif}}
.w{{display:flex;height:100%;align-items:center;justify-content:center}}
.c{{max-width:560px;padding:24px}}
h1{{font-size:18px;font-weight:600;margin:0 0 10px}}
p{{color:{muted};margin:0 0 6px}}
code{{font-family:'Cascadia Mono',Consolas,monospace;color:{accent}}}
.d{{display:inline-block;width:8px;height:8px;border-radius:50%;background:{warn};margin-right:8px;vertical-align:middle;animation:b 1.2s infinite}}
@keyframes b{{50%{{opacity:.25}}}}
button{{margin-top:16px;background:{surface};color:{fg};border:1px solid {base};padding:5px 14px;font:inherit;cursor:pointer}}
button:hover{{border-color:{accent}}}
</style></head><body><div class="w"><div class="c">
<h1>{heading}</h1>
<p>{body}</p>
<p><span class="d"></span>{retry}</p>
<button id="r">{retry_now}</button>
</div></div><script>
function go(){{try{{chrome.webview.postMessage({{kind:'retry'}})}}catch(e){{}}}}
var n=2,t=setInterval(function(){{n--;if(n<=0){{clearInterval(t);go()}}else document.getElementById('s').textContent=n}},1000);
document.getElementById('r').onclick=go;
</script></body></html>"#,
        scheme = if is_dark(t.bg) { "dark" } else { "light" },
        bg = css(t.bg),
        fg = css(t.fg),
        muted = css(t.muted),
        accent = css(t.accent),
        warn = css(t.warn),
        surface = css(t.surface),
        base = css(t.base),
    )
}

struct Browser {
    hwnd: HWND,
    /// Generazione del canale dei comandi di questo thread (vedi [`CmdSlot`]).
    generation: u64,
    environment: ICoreWebView2Environment,
    controller: ICoreWebView2Controller,
    webview: ICoreWebView2,
    theme: Theme,
    scale: f32,
    font: HFONT,
    font_bold: HFONT,
    icon_font: HFONT,
    addr: String,
    addr_focused: bool,
    /// Testo dell'indirizzo tutto selezionato (al focus): il primo tasto lo sostituisce.
    addr_select_all: bool,
    hover: Option<Hit>,
    panel_open: bool,
    panel_scroll: i32,
    loading: bool,
    can_back: bool,
    can_fwd: bool,
    cdp_receivers: Vec<ICoreWebView2DevToolsProtocolEventReceiver>,
    cdp_tokens: Vec<i64>,
    /// Chiusura chiesta (✕): i comandi rimasti nel canale non si eseguono più.
    closing: bool,
}

impl Browser {
    fn px(&self, v: i32) -> i32 {
        (v as f32 * self.scale).round() as i32
    }

    fn rebuild_fonts(&mut self) {
        delete_font(&mut self.font);
        delete_font(&mut self.font_bold);
        delete_font(&mut self.icon_font);
        self.font = make_font("Segoe UI", self.px(TEXT_PX), 400);
        self.font_bold = make_font("Segoe UI", self.px(TEXT_PX), 600);
        self.icon_font = make_icon_font(self.px(ICON_PX));
    }

    // ---------- geometria (pixel fisici) ----------

    fn toolbar_h(&self) -> i32 {
        self.px(TOOLBAR_H)
    }

    fn tool_rect(&self, t: Tool, w: i32) -> RECT {
        let (b, gap, pad) = (self.px(BTN), self.px(BTN_GAP), self.px(PAD));
        let top = (self.toolbar_h() - b) / 2;
        let x = match t {
            Tool::Back => pad,
            Tool::Fwd => pad + (b + gap),
            Tool::Reload => pad + 2 * (b + gap),
            Tool::Annotate => w - pad - 4 * b - 3 * gap,
            Tool::Dev => w - pad - 3 * b - 2 * gap,
            Tool::Errors => w - pad - 2 * b - gap,
            Tool::Close => w - pad - b,
        };
        RECT { left: x, top, right: x + b, bottom: top + b }
    }

    fn addr_rect(&self, w: i32) -> RECT {
        let pad = self.px(PAD);
        let l = self.tool_rect(Tool::Reload, w);
        let r = self.tool_rect(Tool::Annotate, w);
        RECT { left: l.right + pad, top: l.top, right: (r.left - pad).max(l.right + pad), bottom: l.bottom }
    }

    fn panel_rect(&self, w: i32, h: i32) -> Option<RECT> {
        if !self.panel_open {
            return None;
        }
        let avail = (h - self.toolbar_h()).max(0);
        let ph = (avail * 2 / 5).max(self.px(PANEL_HEAD_H) + self.px(ROW_H) * 3).min(avail);
        Some(RECT { left: 0, top: h - ph, right: w, bottom: h })
    }

    fn panel_head(&self, p: &RECT) -> RECT {
        RECT { bottom: (p.top + self.px(PANEL_HEAD_H)).min(p.bottom), ..*p }
    }

    fn close_rect(&self, p: &RECT) -> RECT {
        let hd = self.panel_head(p);
        let s = self.px(24);
        let top = hd.top + (hd.bottom - hd.top - s) / 2;
        RECT { left: hd.right - self.px(PAD) - s, top, right: hd.right - self.px(PAD), bottom: top + s }
    }

    fn clear_rect(&self, p: &RECT) -> RECT {
        let c = self.close_rect(p);
        RECT { left: c.left - self.px(4) - self.px(64), top: c.top, right: c.left - self.px(4), bottom: c.bottom }
    }

    fn list_rect(&self, p: &RECT) -> RECT {
        RECT { top: self.panel_head(p).bottom, ..*p }
    }

    fn max_scroll(&self, p: &RECT) -> i32 {
        let l = self.list_rect(p);
        let n = CONSOLE_ERRORS.lock().unwrap().len() as i32;
        (n * self.px(ROW_H) + self.px(8) - (l.bottom - l.top)).max(0)
    }

    fn hit(&self, p: &POINT) -> Option<Hit> {
        let (w, h) = self.client_size();
        if let Some(t) = TOOLS.iter().find(|t| in_rect(&self.tool_rect(**t, w), p)) {
            return Some(Hit::Tool(*t));
        }
        if in_rect(&self.addr_rect(w), p) {
            return Some(Hit::Addr);
        }
        if let Some(pr) = self.panel_rect(w, h) {
            if in_rect(&self.close_rect(&pr), p) {
                return Some(Hit::ClosePanel);
            }
            if in_rect(&self.clear_rect(&pr), p) {
                return Some(Hit::Clear);
            }
        }
        None
    }

    /// Pubblica il pulsante sotto il mouse per il tooltip dell'app (solo da pannello: la finestra
    /// separata non ha l'app sopra). `None` = nessun tooltip (mouse fuori, click).
    fn set_tool_tip(&self, hover: Option<Hit>) {
        let tip = match hover {
            Some(Hit::Tool(t)) if self.docked() => {
                let r = self.tool_rect(t, self.client_size().0);
                let (bx, by, _, _) = *BOUNDS.lock().unwrap();
                let text = match t {
                    Tool::Back => "Indietro",
                    Tool::Fwd => "Avanti",
                    Tool::Reload if self.loading => "Interrompi il caricamento",
                    Tool::Reload => "Ricarica la pagina",
                    Tool::Annotate => "Annota la pagina",
                    Tool::Dev => "Strumenti di sviluppo (F12)",
                    Tool::Errors => "Errori di console e rete",
                    Tool::Close => "Chiudi il browser",
                };
                Some(((bx + r.left, by + r.top, r.right - r.left, r.bottom - r.top), text))
            }
            Some(Hit::ClosePanel) if self.docked() => {
                let (w, h) = self.client_size();
                let r = self.panel_rect(w, h).map(|p| self.close_rect(&p)).unwrap_or_default();
                let (bx, by, _, _) = *BOUNDS.lock().unwrap();
                Some(((bx + r.left, by + r.top, r.right - r.left, r.bottom - r.top), "Chiudi il pannello degli errori"))
            }
            _ => None,
        };
        let changed = {
            let mut cur = TOOL_TIP.lock().unwrap();
            std::mem::replace(&mut *cur, tip) != tip
        };
        if changed {
            notify();
        }
    }

    // ---------- azioni ----------

    fn command(&mut self, cmd: Command) {
        match cmd {
            Command::Navigate(url) => {
                self.show();
                self.navigate(&url);
                // Da pannello la tastiera resta al terminale: aprire una pagina (link, agente via
                // MCP) non deve rubare il focus mentre si scrive. Si entra nella pagina cliccandola.
                if !self.docked() {
                    self.focus_page();
                }
            }
            Command::ToggleAnnotation => self.exec("window.__spritzer && window.__spritzer.toggleAnnotation && window.__spritzer.toggleAnnotation()"),
            Command::Run(f) => f(self),
        }
    }

    fn navigate(&mut self, url: &str) {
        let url = normalize_url(url);
        if url.is_empty() {
            return;
        }
        self.addr = url.clone();
        let wide = wide_z(&url);
        unsafe {
            let _ = self.webview.Navigate(PCWSTR(wide.as_ptr()));
        }
        self.invalidate();
    }

    fn reload(&mut self) {
        if self.loading {
            unsafe { let _ = self.webview.Stop(); }
            return;
        }
        let failed = FAILED_URL.lock().unwrap().clone();
        if failed.is_empty() {
            unsafe { let _ = self.webview.Reload(); }
        } else {
            self.navigate(&failed);
        }
    }

    fn exec(&self, js: &str) {
        exec_js(&self.webview, js);
    }

    /// La WebView nasce invisibile se la finestra non è ancora mostrata (e lo resta: era la
    /// causa della pagina nera). Va accesa/spenta insieme alla finestra.
    fn set_visible(&self, on: bool) {
        unsafe { let _ = self.controller.SetIsVisible(on); }
    }

    fn docked(&self) -> bool {
        HOST.load(Ordering::SeqCst) != 0
    }

    /// Mostra il browser; da pannello avvisa l'app, che fa posto stringendo i terminali.
    fn show(&mut self) {
        let was_open = OPEN.swap(true, Ordering::SeqCst);
        if self.docked() {
            self.apply_bounds();
            unsafe { let _ = ShowWindow(self.hwnd, SW_SHOWNA); }
        } else {
            unsafe {
                let _ = ShowWindow(self.hwnd, SW_SHOW);
                let _ = SetForegroundWindow(self.hwnd);
            }
        }
        self.set_visible(true);
        if !was_open {
            notify();
        }
    }

    /// Chiude il browser (✕ della barra o della finestra): sparisce subito, l'app riprende lo
    /// spazio e il thread esce dal ciclo dei messaggi, dove `run_browser_thread` chiude
    /// controller, finestra e processi WebView2. Il canale dei comandi si svuota adesso, così un
    /// `open` che arriva da qui in poi avvia un browser nuovo. Ridotto a icona o coperto il
    /// browser non passa di qui (WM_SIZE spegne solo la WebView).
    fn close(&mut self) {
        if self.closing {
            return;
        }
        self.closing = true;
        CMD_TX.lock().unwrap().stop(self.generation);
        self.set_tool_tip(None);
        self.set_visible(false);
        unsafe { let _ = ShowWindow(self.hwnd, SW_HIDE); }
        OPEN.store(false, Ordering::SeqCst);
        notify();
        unsafe { PostQuitMessage(0) };
    }

    /// Porta il pannello nella posizione decisa dall'app (e aggiorna la scala se il DPI è cambiato).
    fn apply_bounds(&mut self) {
        if !self.docked() {
            return;
        }
        let (x, y, w, h) = *BOUNDS.lock().unwrap();
        let dpi = unsafe { GetDpiForWindow(windows::Win32::Foundation::HWND(self.hwnd.0)) };
        let scale = if dpi == 0 { self.scale } else { dpi as f32 / 96.0 };
        if (scale - self.scale).abs() > 0.001 {
            self.scale = scale;
            self.rebuild_fonts();
        }
        unsafe {
            let _ = SetWindowPos(self.hwnd, None, x, y, w.max(1), h.max(1), SWP_NOZORDER | SWP_NOACTIVATE);
            // Aree coperte da elementi dell'app: le si toglie dalla finestra.
            let cuts = CUTOUTS.lock().unwrap().clone();
            if cuts.is_empty() {
                SetWindowRgn(self.hwnd, None, true);
            } else {
                let rgn = CreateRectRgn(0, 0, w.max(1), h.max(1));
                for (cx, cy, cw, ch, cr) in cuts {
                    let cut = if cr > 0 { CreateRoundRectRgn(cx - x, cy - y, cx - x + cw + 1, cy - y + ch + 1, 2 * cr, 2 * cr) } else { CreateRectRgn(cx - x, cy - y, cx - x + cw, cy - y + ch) }; // arrotondata: GDI esclude l'ultima riga e colonna, +1
                    CombineRgn(Some(rgn), Some(rgn), Some(cut), RGN_DIFF);
                    let _ = DeleteObject(cut.into());
                }
                SetWindowRgn(self.hwnd, Some(rgn), true);
            }
            // L'app ha già disegnato (menu, editor…) mentre il browser copriva ancora quelle aree:
            // la si fa ridisegnare ora che sono scoperte, altrimenti restano nere.
            let host = HOST.load(Ordering::SeqCst);
            if host != 0 {
                let _ = InvalidateRect(Some(HWND(host as *mut _)), None, false);
            }
        }
        self.layout();
    }

    fn focus_page(&self) {
        unsafe { let _ = self.controller.MoveFocus(COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC); }
    }

    fn focus_addr(&mut self) {
        self.addr_focused = true;
        self.addr_select_all = true;
        unsafe { let _ = SetFocus(Some(self.hwnd)); }
        self.invalidate();
    }

    fn blur_addr(&mut self, restore: bool) {
        if !self.addr_focused {
            return;
        }
        self.addr_focused = false;
        self.addr_select_all = false;
        if restore {
            let cur = CURRENT_URL.lock().unwrap().clone();
            let failed = FAILED_URL.lock().unwrap().clone();
            self.addr = if failed.is_empty() { cur } else { failed };
        }
        self.invalidate();
    }

    fn go_from_addr(&mut self) {
        let url = self.addr.trim().to_string();
        if url.is_empty() {
            return;
        }
        self.addr_focused = false;
        self.addr_select_all = false;
        self.navigate(&url);
        self.focus_page();
    }

    fn client_size(&self) -> (i32, i32) {
        let mut rc = RECT::default();
        unsafe { let _ = GetClientRect(self.hwnd, &mut rc); }
        (rc.right - rc.left, rc.bottom - rc.top)
    }

    fn invalidate(&self) {
        unsafe { let _ = InvalidateRect(Some(self.hwnd), None, false); }
    }

    fn layout(&mut self) {
        let (w, h) = self.client_size();
        let top = self.toolbar_h();
        let bottom = self.panel_rect(w, h).map(|p| p.top).unwrap_or(h).max(top);
        unsafe {
            let _ = self.controller.SetBounds(RECT { left: 0, top, right: w, bottom });
        }
        self.invalidate();
    }

    fn apply_theme(&mut self) {
        self.theme = theme();
        let dark: i32 = is_dark(self.theme.bg) as i32;
        unsafe {
            let _ = DwmSetWindowAttribute(
                windows::Win32::Foundation::HWND(self.hwnd.0),
                DWMWA_USE_IMMERSIVE_DARK_MODE,
                &dark as *const i32 as _,
                4,
            );
        }
        // La pagina del sito resta com'è: sfondo bianco predefinito come in un browser normale
        // (con il colore del tema le pagine senza sfondo diventavano scure col testo nero).
        // Il tema vale solo per barra, overlay e pagina d'errore di spritzer.
        if let Ok(ctrl2) = self.controller.cast::<ICoreWebView2Controller2>() {
            let color = COREWEBVIEW2_COLOR { A: 255, R: 255, G: 255, B: 255 };
            unsafe { let _ = ctrl2.SetDefaultBackgroundColor(color); }
        }
        let js = format!(
            "window.__spritzer && window.__spritzer.setTheme && window.__spritzer.setTheme({})",
            theme_json(&self.theme)
        );
        self.exec(&js);
        self.invalidate();
    }

    /// Sincronizza lo stato della barra con la WebView (cronologia, caricamento, indirizzo).
    fn sync(&mut self, take_addr: bool) {
        let mut b = BOOL(0);
        unsafe {
            let _ = self.webview.CanGoBack(&mut b);
            self.can_back = b.as_bool();
            let _ = self.webview.CanGoForward(&mut b);
            self.can_fwd = b.as_bool();
        }
        self.loading = LOADING.load(Ordering::SeqCst);
        if take_addr && !self.addr_focused {
            let failed = FAILED_URL.lock().unwrap().clone();
            self.addr = if failed.is_empty() { CURRENT_URL.lock().unwrap().clone() } else { failed };
        }
        if self.panel_open && CONSOLE_DIRTY.swap(false, Ordering::SeqCst) {
            // Se la lista era in fondo, resta in fondo mentre arrivano errori nuovi.
            let (w, h) = self.client_size();
            if let Some(pr) = self.panel_rect(w, h) {
                let n = CONSOLE_ERRORS.lock().unwrap().len() as i32;
                let prev_max = ((n - 1).max(0) * self.px(ROW_H) + self.px(8)
                    - (self.list_rect(&pr).bottom - self.list_rect(&pr).top))
                    .max(0);
                if self.panel_scroll >= prev_max {
                    self.panel_scroll = self.max_scroll(&pr);
                }
            }
        }
        self.invalidate();
    }

    fn clear_errors(&mut self) {
        CONSOLE_ERRORS.lock().unwrap().clear();
        self.panel_scroll = 0;
        notify();
        self.invalidate();
    }

    fn toggle_panel(&mut self) {
        self.panel_open = !self.panel_open;
        if self.panel_open {
            CONSOLE_DIRTY.store(false, Ordering::SeqCst);
            let (w, h) = self.client_size();
            self.panel_scroll = self.panel_rect(w, h).map(|p| self.max_scroll(&p)).unwrap_or(0);
        }
        self.layout();
    }

    // ---------- disegno ----------

    fn paint(&mut self) {
        let mut ps = PAINTSTRUCT::default();
        let screen = unsafe { BeginPaint(self.hwnd, &mut ps) };
        let (w, h) = self.client_size();
        if w > 0 && h > 0 {
            unsafe {
                let dc = CreateCompatibleDC(Some(screen));
                let bmp = CreateCompatibleBitmap(screen, w, h);
                let old = SelectObject(dc, HGDIOBJ(bmp.0));
                let _ = SetBkMode(dc, TRANSPARENT);
                self.paint_toolbar(dc, w);
                if let Some(pr) = self.panel_rect(w, h) {
                    self.paint_panel(dc, &pr);
                }
                // WS_CLIPCHILDREN: la copia non tocca l'area della WebView.
                let _ = BitBlt(screen, 0, 0, w, h, Some(dc), 0, 0, SRCCOPY);
                let _ = SelectObject(dc, old);
                let _ = DeleteObject(HGDIOBJ(bmp.0));
                let _ = DeleteDC(dc);
            }
        }
        unsafe { let _ = EndPaint(self.hwnd, &ps); }
    }

    fn paint_toolbar(&self, dc: HDC, w: i32) {
        let t = &self.theme;
        let tbh = self.toolbar_h();
        fill(dc, &RECT { left: 0, top: 0, right: w, bottom: tbh }, t.mantle);
        fill(dc, &RECT { left: 0, top: tbh - 1, right: w, bottom: tbh }, t.base);

        let errors = !CONSOLE_ERRORS.lock().unwrap().is_empty();
        let annotating = ANNOTATING.load(Ordering::SeqCst);
        select_font(dc, self.icon_font);
        for tool in TOOLS {
            let r = self.tool_rect(tool, w);
            let active = (tool == Tool::Errors && self.panel_open) || (tool == Tool::Annotate && annotating);
            let disabled = (tool == Tool::Back && !self.can_back) || (tool == Tool::Fwd && !self.can_fwd);
            let hovered = self.hover == Some(Hit::Tool(tool)) && !disabled;
            if active || hovered {
                fill(dc, &r, t.surface);
            }
            if active {
                let inset = self.px(7);
                fill(dc, &RECT { left: r.left + inset, top: r.bottom - self.px(2), right: r.right - inset, bottom: r.bottom }, t.accent);
            }
            let color = if disabled {
                crate::entity::theme::mix(t.mantle, t.muted, 0.45)
            } else if active {
                t.accent
            } else if tool == Tool::Errors && errors {
                t.err
            } else if hovered {
                t.fg
            } else {
                t.muted
            };
            let glyph = match tool {
                Tool::Back => G_BACK,
                Tool::Fwd => G_FWD,
                Tool::Reload if self.loading => G_STOP,
                Tool::Reload => G_RELOAD,
                Tool::Annotate => G_ANNOTATE,
                Tool::Dev => G_DEV,
                Tool::Errors => G_ERRORS,
                Tool::Close => G_CLOSE,
            };
            draw_text(dc, &r, glyph, color, true);
        }

        // Campo indirizzo: sfondo del terminale, bordo `surface` (accento col focus).
        let ar = self.addr_rect(w);
        fill(dc, &ar, t.bg);
        let border = if self.addr_focused {
            t.accent
        } else if self.hover == Some(Hit::Addr) {
            t.muted
        } else {
            t.surface
        };
        frame(dc, &ar, border);
        if self.loading {
            fill(dc, &RECT { left: ar.left + 1, top: ar.bottom - self.px(2), right: ar.right - 1, bottom: ar.bottom - 1 }, t.accent);
        }
        select_font(dc, self.font);
        let inner = RECT { left: ar.left + self.px(10), top: ar.top, right: ar.right - self.px(8), bottom: ar.bottom };
        if self.addr.is_empty() && !self.addr_focused {
            draw_text(dc, &inner, crate::entity::i18n::tr("Indirizzo  (Ctrl+L)"), t.muted, false);
        } else if self.addr_focused {
            // Mostra la coda del testo (dove si scrive), con il cursore.
            let avail = (inner.right - inner.left - self.px(4)).max(0);
            let chars: Vec<char> = self.addr.chars().collect();
            let mut start = 0;
            let mut tw = text_width(dc, &self.addr);
            while start < chars.len() && tw > avail {
                start += 1;
                tw = text_width(dc, &chars[start..].iter().collect::<String>());
            }
            let shown: String = chars[start..].iter().collect();
            let text_h = self.px(TEXT_PX + 6);
            let ty = ar.top + (ar.bottom - ar.top - text_h) / 2;
            if self.addr_select_all && !shown.is_empty() {
                fill(dc, &RECT { left: inner.left - 1, top: ty, right: inner.left + tw + 1, bottom: ty + text_h }, crate::entity::theme::mix(t.bg, t.accent, 0.35));
            }
            draw_text(dc, &RECT { right: inner.right + self.px(8), ..inner }, &shown, t.fg, false);
            if !self.addr_select_all {
                let cx = inner.left + tw + 1;
                fill(dc, &RECT { left: cx, top: ty, right: cx + self.px(1).max(1), bottom: ty + text_h }, t.accent);
            }
        } else {
            // Schema attenuato, resto nel colore del testo (come la barra degli indirizzi di Edge).
            let (scheme, rest) = match self.addr.find("://") {
                Some(i) => self.addr.split_at(i + 3),
                None => ("", self.addr.as_str()),
            };
            let sw = if scheme.is_empty() { 0 } else { text_width(dc, scheme) };
            if !scheme.is_empty() {
                draw_text(dc, &inner, scheme, t.muted, false);
            }
            draw_text(dc, &RECT { left: inner.left + sw, ..inner }, rest, t.fg, false);
        }
    }

    fn paint_panel(&self, dc: HDC, pr: &RECT) {
        let t = &self.theme;
        let errors = CONSOLE_ERRORS.lock().unwrap().clone();
        fill(dc, pr, t.bg);

        // Righe (prima della testata, che le copre se scorrono sotto).
        let list = self.list_rect(pr);
        let row_h = self.px(ROW_H);
        let x = list.left + self.px(PAD + 6);
        select_font(dc, self.font);
        if errors.is_empty() {
            let r = RECT { left: x, top: list.top + self.px(4), right: list.right - self.px(PAD), bottom: list.top + self.px(4) + row_h };
            draw_text(dc, &r, crate::entity::i18n::tr("Nessun errore di console o di rete."), t.muted, false);
        } else {
            let mut y = list.top + self.px(4) - self.panel_scroll;
            for e in &errors {
                if y + row_h >= list.top && y <= list.bottom {
                    let l = e.to_ascii_lowercase();
                    let color = if l.starts_with("[warn") || l.starts_with("[console.warning") { t.warn } else { t.err };
                    let r = RECT { left: x, top: y, right: list.right - self.px(PAD + 8), bottom: y + row_h };
                    draw_text(dc, &r, e, color, false);
                }
                y += row_h;
            }
            let visible = list.bottom - list.top;
            let content = errors.len() as i32 * row_h + self.px(8);
            if content > visible && visible > 0 {
                let th = (visible * visible / content).max(self.px(20));
                let max = (content - visible).max(1);
                let ty = list.top + (visible - th) * self.panel_scroll.clamp(0, max) / max;
                fill(dc, &RECT { left: list.right - self.px(6), top: ty, right: list.right - self.px(3), bottom: ty + th }, t.muted);
            }
        }

        // Testata: barra `mantle` con separatori `base`, come le barre dell'app.
        let hd = self.panel_head(pr);
        fill(dc, &hd, t.mantle);
        fill(dc, &RECT { bottom: hd.top + 1, ..hd }, t.base);
        fill(dc, &RECT { top: hd.bottom - 1, ..hd }, t.base);
        select_font(dc, self.font_bold);
        let title = crate::entity::i18n::tr("Errori console e rete");
        let tx = hd.left + self.px(PAD + 6);
        draw_text(dc, &RECT { left: tx, ..hd }, title, t.fg, false);
        let tw = text_width(dc, title);
        select_font(dc, self.font);
        draw_text(dc, &RECT { left: tx + tw, ..hd }, &format!("  ·  {}", errors.len()), t.muted, false);

        let cr = self.clear_rect(pr);
        let clear_hover = self.hover == Some(Hit::Clear) && !errors.is_empty();
        if clear_hover {
            fill(dc, &cr, t.surface);
        }
        let clear_color = if errors.is_empty() {
            crate::entity::theme::mix(t.mantle, t.muted, 0.45)
        } else if clear_hover {
            t.fg
        } else {
            t.muted
        };
        draw_text(dc, &cr, crate::entity::i18n::tr("Svuota"), clear_color, true);

        let xr = self.close_rect(pr);
        let close_hover = self.hover == Some(Hit::ClosePanel);
        if close_hover {
            fill(dc, &xr, t.surface);
        }
        select_font(dc, self.icon_font);
        let small = make_icon_font(self.px(10));
        select_font(dc, small);
        draw_text(dc, &xr, G_CLOSE, if close_hover { t.fg } else { t.muted }, true);
        select_font(dc, self.font);
        unsafe { let _ = DeleteObject(HGDIOBJ(small.0)); }
    }

    // ---------- messaggi ----------

    fn set_cursor(&self, id: PCWSTR) {
        if let Ok(cur) = unsafe { LoadCursorW(None, id) } {
            unsafe { let _ = SetCursor(Some(cur)); }
        }
    }

    fn handle(&mut self, msg: u32, wp: WPARAM, lp: LPARAM) -> Option<LRESULT> {
        match msg {
            WM_SIZE => {
                // Ridotta a icona: la WebView si ferma (risparmia CPU/GPU), poi riparte.
                self.set_visible(wp.0 as u32 != SIZE_MINIMIZED);
                self.layout();
                Some(LRESULT(0))
            }
            WM_PAINT => {
                self.paint();
                Some(LRESULT(0))
            }
            // Tutto è ridisegnato in WM_PAINT (doppio buffer): niente cancellazione, niente sfarfallio.
            WM_ERASEBKGND => Some(LRESULT(1)),
            WM_BROWSER_REPAINT => {
                self.sync(wp.0 == 1);
                Some(LRESULT(0))
            }
            WM_BROWSER_BOUNDS => {
                self.apply_bounds();
                Some(LRESULT(0))
            }
            WM_BROWSER_FOCUS_ADDR => {
                self.focus_addr();
                Some(LRESULT(0))
            }
            WM_DPICHANGED => {
                self.scale = (wp.0 & 0xffff) as f32 / 96.0;
                self.rebuild_fonts();
                let r = unsafe { &*(lp.0 as *const RECT) };
                unsafe {
                    let _ = SetWindowPos(self.hwnd, None, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE);
                }
                self.layout();
                Some(LRESULT(0))
            }
            WM_LBUTTONDOWN => {
                let p = pt_from_lp(lp);
                // Al click il tooltip sparisce (torna solo passando su un altro pulsante).
                self.set_tool_tip(None);
                match self.hit(&p) {
                    Some(Hit::Tool(t)) => {
                        self.blur_addr(true);
                        match t {
                            Tool::Back => unsafe { let _ = self.webview.GoBack(); },
                            Tool::Fwd => unsafe { let _ = self.webview.GoForward(); },
                            Tool::Reload => self.reload(),
                            Tool::Dev => unsafe { let _ = self.webview.OpenDevToolsWindow(); },
                            Tool::Annotate => {
                                self.exec("window.__spritzer && window.__spritzer.toggleAnnotation && window.__spritzer.toggleAnnotation()");
                                self.focus_page();
                            }
                            Tool::Errors => self.toggle_panel(),
                            Tool::Close => self.close(),
                        }
                    }
                    Some(Hit::Addr) => {
                        if !self.addr_focused {
                            self.focus_addr();
                        } else if self.addr_select_all {
                            self.addr_select_all = false;
                        }
                    }
                    Some(Hit::Clear) => self.clear_errors(),
                    Some(Hit::ClosePanel) => self.toggle_panel(),
                    None => self.blur_addr(true),
                }
                self.invalidate();
                Some(LRESULT(0))
            }
            WM_MOUSEMOVE => {
                let p = pt_from_lp(lp);
                let new_hover = self.hit(&p);
                if new_hover != self.hover {
                    self.hover = new_hover;
                    self.set_tool_tip(new_hover);
                    self.invalidate();
                }
                let mut tme = TRACKMOUSEEVENT {
                    cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: self.hwnd,
                    dwHoverTime: 0,
                };
                unsafe { let _ = TrackMouseEvent(&mut tme); }
                Some(LRESULT(0))
            }
            WM_MOUSELEAVE => {
                self.set_tool_tip(None);
                if self.hover.take().is_some() {
                    self.invalidate();
                }
                Some(LRESULT(0))
            }
            WM_MOUSEWHEEL => {
                let (w, h) = self.client_size();
                let pr = self.panel_rect(w, h)?;
                let mut p = pt_from_lp(lp);
                unsafe { let _ = ScreenToClient(self.hwnd, &mut p); }
                if !in_rect(&pr, &p) {
                    return None;
                }
                let delta = ((wp.0 >> 16) & 0xffff) as i16 as i32;
                let step = self.px(ROW_H) * 3 * -delta / 120;
                self.panel_scroll = (self.panel_scroll + step).clamp(0, self.max_scroll(&pr));
                self.invalidate();
                Some(LRESULT(0))
            }
            WM_SETCURSOR => {
                if (lp.0 & 0xffff) as u32 != HTCLIENT {
                    return None;
                }
                let mut p = POINT::default();
                unsafe {
                    let _ = GetCursorPos(&mut p);
                    let _ = ScreenToClient(self.hwnd, &mut p);
                }
                match self.hit(&p) {
                    Some(Hit::Addr) => self.set_cursor(IDC_IBEAM),
                    Some(Hit::Tool(Tool::Back)) if !self.can_back => self.set_cursor(IDC_ARROW),
                    Some(Hit::Tool(Tool::Fwd)) if !self.can_fwd => self.set_cursor(IDC_ARROW),
                    Some(_) => self.set_cursor(IDC_HAND),
                    None => self.set_cursor(IDC_ARROW),
                }
                Some(LRESULT(1))
            }
            WM_KEYDOWN if self.addr_focused => {
                let ctrl = unsafe { GetKeyState(VK_CONTROL.0 as i32) } < 0;
                let vk = wp.0 as u16;
                if vk == VK_RETURN.0 {
                    self.go_from_addr();
                } else if vk == VK_ESCAPE.0 {
                    self.blur_addr(true);
                    self.focus_page();
                } else if vk == VK_BACK.0 {
                    if self.addr_select_all {
                        self.addr.clear();
                        self.addr_select_all = false;
                    } else if ctrl {
                        // Ctrl+Backspace: cancella l'ultimo pezzo (fino a / . : ? & =).
                        let trimmed = self.addr.trim_end_matches(['/', '.', ':', '?', '&', '=']).len();
                        let cut = self.addr[..trimmed].rfind(['/', '.', ':', '?', '&', '=']).map(|i| i + 1).unwrap_or(0);
                        self.addr.truncate(cut);
                    } else {
                        self.addr.pop();
                    }
                } else if ctrl && vk == b'A' as u16 {
                    self.addr_select_all = true;
                } else if ctrl && vk == b'V' as u16 {
                    if let Some(text) = super::clipboard::get_text() {
                        let text = text.trim().replace(['\r', '\n'], "");
                        if self.addr_select_all {
                            self.addr.clear();
                            self.addr_select_all = false;
                        }
                        self.addr.push_str(&text);
                    }
                } else if ctrl && vk == b'L' as u16 {
                    self.addr_select_all = true;
                }
                self.invalidate();
                Some(LRESULT(0))
            }
            WM_CHAR if self.addr_focused => {
                let c = (wp.0 & 0xffff) as u32;
                if c >= 0x20
                    && c != 0x7f
                    && let Some(ch) = char::from_u32(c)
                {
                    if self.addr_select_all {
                        self.addr.clear();
                        self.addr_select_all = false;
                    }
                    self.addr.push(ch);
                    self.invalidate();
                }
                Some(LRESULT(0))
            }
            WM_SETFOCUS => {
                // La finestra riceve il focus all'attivazione: lo passa alla pagina, così la
                // tastiera funziona subito (a meno che si stia scrivendo l'indirizzo).
                if !self.addr_focused {
                    self.focus_page();
                }
                Some(LRESULT(0))
            }
            WM_KILLFOCUS => {
                self.blur_addr(true);
                None
            }
            WM_CLOSE => {
                self.close();
                Some(LRESULT(0))
            }
            _ => None,
        }
    }
}

fn run_browser_thread(rx: Receiver<Command>, initial_url: String, generation: u64) {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    }
    THREAD_ID.store(unsafe { GetCurrentThreadId() }, Ordering::SeqCst);

    let Some(mut browser) = Browser::create(initial_url, generation) else {
        THREAD_ID.store(0, Ordering::SeqCst);
        return;
    };

    let mut msg = MSG::default();
    loop {
        while !browser.closing
            && let Ok(cmd) = rx.try_recv()
        {
            browser.command(cmd);
        }
        if browser.panel_open && CONSOLE_DIRTY.load(Ordering::SeqCst) {
            browser.sync(false);
        }
        let res = unsafe { GetMessageW(&mut msg, None, 0, 0) };
        if res.0 <= 0 {
            break;
        }
        if msg.hwnd.0.is_null() && msg.message == WM_APP {
            continue;
        }
        if msg.hwnd.0.is_null() && msg.message == WM_BROWSER_EXPORT {
            push_export(&browser.webview);
            continue;
        }
        if msg.hwnd.0.is_null() && msg.message == WM_BROWSER_THEME {
            browser.apply_theme();
            continue;
        }
        unsafe {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }

    // Chiusura: anche se il ciclo è finito per un WM_QUIT non nostro, i comandi da qui in poi
    // vanno a un browser nuovo. Quelli rimasti nel canale si scartano (gli strumenti MCP in
    // attesa ricevono subito un errore: il loro canale di risposta si chiude).
    CMD_TX.lock().unwrap().stop(browser.generation);
    drop(rx);
    BROWSER_HWND.store(0, Ordering::SeqCst);
    THREAD_ID.store(0, Ordering::SeqCst);
    *TOOL_TIP.lock().unwrap() = None;
    let environment = browser.environment.clone();
    // L'evento si registra prima di chiudere, per non perderlo.
    let exited = watch_browser_exit(&environment);
    unsafe {
        SetWindowLongPtrW(browser.hwnd, GWLP_USERDATA, 0);
        // Chiude la WebView (e la finestra DevTools): con l'ultima WebView dell'environment
        // escono anche i processi msedgewebview2 del profilo.
        let _ = browser.controller.Close();
        let _ = DestroyWindow(browser.hwnd);
    }
    delete_font(&mut browser.font);
    delete_font(&mut browser.font_bold);
    delete_font(&mut browser.icon_font);
    drop(browser);
    if let Some(exited) = exited {
        pump_until(Duration::from_secs(3), || exited.get());
    }
    drop(environment);
}

/// Segnala quando i processi WebView2 dell'environment sono usciti (`BrowserProcessExited`).
/// `None` se il runtime è troppo vecchio per l'evento.
fn watch_browser_exit(environment: &ICoreWebView2Environment) -> Option<Rc<Cell<bool>>> {
    let env5 = environment.cast::<ICoreWebView2Environment5>().ok()?;
    let flag = Rc::new(Cell::new(false));
    let seen = flag.clone();
    let mut token = 0i64;
    unsafe {
        env5.add_BrowserProcessExited(
            &BrowserProcessExitedEventHandler::create(Box::new(move |_env, _args| {
                seen.set(true);
                Ok(())
            })),
            &mut token,
        )
        .ok()?;
    }
    Some(flag)
}

/// Smaltisce i messaggi del thread (gli eventi WebView2 arrivano da lì) finché `done` non è
/// vero o scade `max`.
fn pump_until(max: Duration, done: impl Fn() -> bool) {
    let deadline = Instant::now() + max;
    let mut msg = MSG::default();
    while !done() && Instant::now() < deadline {
        unsafe {
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        std::thread::sleep(Duration::from_millis(15));
    }
}

/// Ripete `f` finché riesce, al massimo `attempts` volte con `pause` fra un tentativo e l'altro.
fn retry<T>(attempts: u32, pause: Duration, mut f: impl FnMut() -> Option<T>) -> Option<T> {
    for i in 0..attempts {
        if let Some(v) = f() {
            return Some(v);
        }
        if i + 1 < attempts {
            std::thread::sleep(pause);
        }
    }
    None
}

/// Environment e controller della WebView. Se il browser appena chiuso sta ancora uscendo
/// (processi del profilo non ancora terminati) la creazione può fallire: si riprova per qualche
/// centinaio di ms.
fn create_webview(hwnd: HWND) -> Option<(ICoreWebView2Environment, ICoreWebView2Controller)> {
    retry(8, Duration::from_millis(150), || {
        let environment = create_environment()?;
        let controller = create_controller(&environment, hwnd)?;
        Some((environment, controller))
    })
}

impl Browser {
    fn create(initial_url: String, generation: u64) -> Option<Box<Browser>> {
        unsafe {
            let inst = GetModuleHandleW(None).ok().map(|h| HINSTANCE(h.0))?;
            register_class(inst);
            // WS_CLIPCHILDREN: senza, il disegno della barra copriva la WebView (pagina invisibile).
            // Con una finestra ospite il browser è un pannello figlio della finestra di spritzer
            // (nel posto deciso dal layout dell'app); altrimenti una finestra separata.
            let host = HOST.load(Ordering::SeqCst);
            let (bx, by, bw, bh) = *BOUNDS.lock().unwrap();
            let hwnd = if host != 0 {
                CreateWindowExW(
                    WINDOW_EX_STYLE::default(),
                    w!("SpritzerBrowserWindow"),
                    w!("Spritzer · browser"),
                    WS_CHILD | WS_CLIPCHILDREN | WS_CLIPSIBLINGS,
                    bx,
                    by,
                    bw.max(1),
                    bh.max(1),
                    Some(HWND(host as *mut _)),
                    None,
                    Some(inst),
                    None,
                )
            } else {
                CreateWindowExW(
                    WINDOW_EX_STYLE::default(),
                    w!("SpritzerBrowserWindow"),
                    w!("Spritzer · browser"),
                    WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
                    CW_USEDEFAULT,
                    CW_USEDEFAULT,
                    1200,
                    800,
                    None,
                    None,
                    Some(inst),
                    None,
                )
            }
            .ok()?;
            let dpi = GetDpiForWindow(windows::Win32::Foundation::HWND(hwnd.0));
            let scale = if dpi == 0 { 1.0 } else { dpi as f32 / 96.0 };
            if scale != 1.0 && host == 0 {
                let _ = SetWindowPos(hwnd, None, 0, 0, (1200.0 * scale) as i32, (800.0 * scale) as i32, SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE);
            }

            let Some((environment, controller)) = create_webview(hwnd) else {
                let _ = DestroyWindow(hwnd);
                return None;
            };
            let webview = controller.CoreWebView2().ok()?;

            let mut browser = Box::new(Browser {
                hwnd,
                generation,
                environment,
                controller,
                webview,
                theme: theme(),
                scale,
                font: HFONT::default(),
                font_bold: HFONT::default(),
                icon_font: HFONT::default(),
                addr: String::new(),
                addr_focused: false,
                addr_select_all: false,
                hover: None,
                panel_open: false,
                panel_scroll: 0,
                loading: false,
                can_back: false,
                can_fwd: false,
                cdp_receivers: Vec::new(),
                cdp_tokens: Vec::new(),
                closing: false,
            });
            browser.rebuild_fonts();
            let ptr: *mut Browser = &mut *browser;
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, ptr as isize);
            BROWSER_HWND.store(hwnd.0 as isize, Ordering::SeqCst);

            browser.apply_theme();
            browser.configure().ok()?;
            browser.register_events();
            browser.inject();
            browser.enable_protocol();
            browser.layout();
            OPEN.store(false, Ordering::SeqCst);
            browser.show();
            browser.navigate(&initial_url);
            if !browser.docked() {
                browser.focus_page();
            }
            Some(browser)
        }
    }

    fn configure(&self) -> wv::core::Result<()> {
        unsafe {
            let settings = self.webview.Settings()?;
            settings.SetAreDevToolsEnabled(true)?;
            settings.SetIsStatusBarEnabled(false)?;
        }
        Ok(())
    }

    fn register_events(&mut self) {
        // Gli handler non toccano `Browser` (potrebbe essere già in prestito nel wndproc):
        // aggiornano lo stato condiviso e chiedono alla finestra di risincronizzarsi.
        let webview = self.webview.clone();
        let webview_for_src = webview.clone();
        let mut src_token = 0i64;
        unsafe {
            let _ = webview.add_SourceChanged(
                &SourceChangedEventHandler::create(Box::new(move |_w, _args| {
                    let mut pw = PWSTR::null();
                    let _ = webview_for_src.Source(&mut pw);
                    let s = take_pwstr(pw);
                    // La pagina d'errore (about:blank/data:) non sostituisce l'indirizzo fallito.
                    let internal = s.starts_with("about:") || s.starts_with("data:");
                    if !s.is_empty() && !(internal && !FAILED_URL.lock().unwrap().is_empty()) {
                        *CURRENT_URL.lock().unwrap() = s;
                    }
                    post_repaint(true);
                    Ok(())
                })),
                &mut src_token,
            );
        }

        let mut start_token = 0i64;
        unsafe {
            let _ = webview.add_NavigationStarting(
                &NavigationStartingEventHandler::create(Box::new(move |_w, args| {
                    if let Some(args) = args {
                        let mut pw = PWSTR::null();
                        let _ = args.Uri(&mut pw);
                        let uri = take_pwstr(pw);
                        if !(uri.starts_with("about:") || uri.starts_with("data:")) {
                            *LAST_NAV_URL.lock().unwrap() = uri;
                        }
                    }
                    LOADING.store(true, Ordering::SeqCst);
                    post_repaint(false);
                    Ok(())
                })),
                &mut start_token,
            );
        }

        let webview_for_done = self.webview.clone();
        let mut done_token = 0i64;
        unsafe {
            let _ = webview.add_NavigationCompleted(
                &NavigationCompletedEventHandler::create(Box::new(move |_w, args| {
                    LOADING.store(false, Ordering::SeqCst);
                    if let Some(args) = args {
                        let mut ok = BOOL(0);
                        let _ = args.IsSuccess(&mut ok);
                        let mut status = COREWEBVIEW2_WEB_ERROR_STATUS::default();
                        let _ = args.WebErrorStatus(&mut status);
                        let ok_now = ok.as_bool();
                        let is_our_error_page = ok_now && SHOWING_ERROR.load(Ordering::SeqCst);
                        if !is_our_error_page {
                            automation::navigation_finished(ok_now, status.0);
                        }
                        // Ultimo indirizzo: solo navigazioni riuscite verso pagine vere; la
                        // pagina d'errore interna e about:/data: non lo sovrascrivono.
                        if ok_now && !is_our_error_page {
                            let mut pw = PWSTR::null();
                            let _ = webview_for_done.Source(&mut pw);
                            let source = take_pwstr(pw);
                            remember_last_address(&source, ok_now, is_our_error_page);
                        }
                        on_navigation_completed(&webview_for_done, ok_now, status);
                    }
                    post_repaint(true);
                    Ok(())
                })),
                &mut done_token,
            );
        }

        let mut hist_token = 0i64;
        unsafe {
            let _ = webview.add_HistoryChanged(
                &HistoryChangedEventHandler::create(Box::new(move |_w, _args| {
                    post_repaint(false);
                    Ok(())
                })),
                &mut hist_token,
            );
        }

        let webview_for_msg = self.webview.clone();
        let mut msg_token = 0i64;
        unsafe {
            let _ = self.webview.add_WebMessageReceived(
                &WebMessageReceivedEventHandler::create(Box::new(move |_w, args| {
                    if let Some(args) = args {
                        let mut message = PWSTR::null();
                        if args.WebMessageAsJson(&mut message).is_ok() {
                            let json = take_pwstr(message);
                            handle_page_message(&json, &webview_for_msg);
                        }
                    }
                    Ok(())
                })),
                &mut msg_token,
            );
        }

        let webview_for_dev = self.webview.clone();
        let mut accel_token = 0i64;
        unsafe {
            let _ = self.controller.add_AcceleratorKeyPressed(
                &AcceleratorKeyPressedEventHandler::create(Box::new(move |_sender, args| {
                    if let Some(args) = args {
                        let mut kind: COREWEBVIEW2_KEY_EVENT_KIND = std::mem::zeroed();
                        let mut vk = 0u32;
                        let _ = args.KeyEventKind(&mut kind);
                        let _ = args.VirtualKey(&mut vk);
                        if kind == COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN && vk == VK_F12.0 as u32 {
                            let _ = webview_for_dev.OpenDevToolsWindow();
                            let _ = args.SetHandled(true);
                        }
                        // Ctrl+L / Alt+D: vai alla barra degli indirizzi, come nei browser.
                        let ctrl = GetKeyState(VK_CONTROL.0 as i32) < 0;
                        let down = kind == COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN
                            || kind == COREWEBVIEW2_KEY_EVENT_KIND_SYSTEM_KEY_DOWN;
                        let alt = kind == COREWEBVIEW2_KEY_EVENT_KIND_SYSTEM_KEY_DOWN;
                        if down && ((ctrl && vk == b'L' as u32) || (alt && vk == b'D' as u32)) {
                            let h = BROWSER_HWND.load(Ordering::SeqCst);
                            if h != 0 {
                                let _ = PostMessageW(Some(HWND(h as *mut _)), WM_BROWSER_FOCUS_ADDR, WPARAM(0), LPARAM(0));
                            }
                            let _ = args.SetHandled(true);
                        }
                    }
                    Ok(())
                })),
                &mut accel_token,
            );
        }
    }

    fn inject(&self) {
        for js in [CONSOLE_JS, OVERLAY_JS] {
            let webview = self.webview.clone();
            let js = String::from(js);
            let _ = AddScriptToExecuteOnDocumentCreatedCompletedHandler::wait_for_async_operation(
                Box::new(move |handler| unsafe {
                    let js = CoTaskMemPWSTR::from(js.as_str());
                    webview.AddScriptToExecuteOnDocumentCreated(*js.as_ref().as_pcwstr(), &handler)
                        .map_err(webview2_com::Error::WindowsError)
                }),
                Box::new(|error_code, _id| {
                    error_code?;
                    Ok(())
                }),
            );
        }
    }

    fn enable_protocol(&mut self) {
        for (domain, params) in [("Network.enable", "{}"), ("Log.enable", "{}"), ("Runtime.enable", "{}"), ("Page.enable", "{}")] {
            let webview = self.webview.clone();
            let domain = String::from(domain);
            let params = String::from(params);
            let _ = CallDevToolsProtocolMethodCompletedHandler::wait_for_async_operation(
                Box::new(move |handler| unsafe {
                    let domain = CoTaskMemPWSTR::from(domain.as_str());
                    let params = CoTaskMemPWSTR::from(params.as_str());
                    webview.CallDevToolsProtocolMethod(*domain.as_ref().as_pcwstr(), *params.as_ref().as_pcwstr(), &handler)
                        .map_err(webview2_com::Error::WindowsError)
                }),
                Box::new(|error_code, _json| {
                    error_code?;
                    Ok(())
                }),
            );
        }

        self.on_cdp_event("Network.loadingFailed", Box::new(|s| {
            let parsed: Option<Value> = serde_json::from_str(&s).ok();
            let msg = parsed
                .as_ref()
                .and_then(|p| p.get("errorText"))
                .and_then(|e| e.as_str())
                .map(|e| e.to_string())
                .unwrap_or(s);
            push_console_error(format!("[rete] {msg}"));
        }));

        self.on_cdp_event("Network.responseReceived", Box::new(|s| {
            if let Ok(parsed) = serde_json::from_str::<Value>(&s) {
                let response = parsed.get("response");
                let status = response.and_then(|r| r.get("status")).and_then(Value::as_i64).unwrap_or(0);
                let url = response.and_then(|r| r.get("url")).and_then(|u| u.as_str()).unwrap_or_default();
                // La favicon mancante è rumore: quasi ogni dev server risponde 404.
                let favicon = url.split(['?', '#']).next().unwrap_or_default().ends_with("/favicon.ico");
                if status >= 400 && !favicon {
                    push_console_error(format!("[rete] HTTP {status} {url}"));
                }
            }
        }));

        self.on_cdp_event("Runtime.consoleAPICalled", Box::new(|s| {
            if let Ok(parsed) = serde_json::from_str::<Value>(&s) {
                let ty = parsed.get("type").and_then(|t| t.as_str()).unwrap_or("");
                if ty == "error" || ty == "warning" {
                    let msg = format_console_args(parsed.get("args"));
                    push_console_error(format!("[console.{ty}] {msg}"));
                }
            }
        }));

        self.on_cdp_event("Runtime.exceptionThrown", Box::new(|s| {
            if let Ok(parsed) = serde_json::from_str::<Value>(&s) {
                let d = parsed.get("exceptionDetails");
                let text = d.and_then(|d| d.get("text")).and_then(|x| x.as_str()).unwrap_or_default();
                let desc = d.and_then(|d| d.get("exception")).and_then(|e| e.get("description")).and_then(|x| x.as_str()).unwrap_or_default();
                let msg = if !desc.is_empty() { desc } else { text };
                if !msg.is_empty() {
                    push_console_error(format!("[eccezione] {msg}"));
                }
            }
        }));
    }

    fn on_cdp_event(&mut self, event: &str, cb: Box<dyn FnMut(String) + 'static>) {
        let mut cb = cb;
        let mut token = 0i64;
        unsafe {
            let event_cs = CoTaskMemPWSTR::from(event);
            if let Ok(receiver) = self.webview.GetDevToolsProtocolEventReceiver(*event_cs.as_ref().as_pcwstr()) {
                let handler = DevToolsProtocolEventReceivedEventHandler::create(Box::new(move |_w, args| {
                    if let Some(args) = args {
                        let mut json = PWSTR::null();
                        if args.ParameterObjectAsJson(&mut json).is_ok() {
                            let s = take_pwstr(json);
                            cb(s);
                        }
                    }
                    Ok(())
                }));
                let _ = receiver.add_DevToolsProtocolEventReceived(&handler, &mut token);
                self.cdp_receivers.push(receiver);
                self.cdp_tokens.push(token);
            }
        }
    }
}

fn format_console_args(args: Option<&Value>) -> String {
    let Some(arr) = args.and_then(|a| a.as_array()) else { return String::new() };
    arr.iter()
        .map(|a| {
            a.get("value")
                .and_then(|v| v.as_str())
                .or_else(|| a.get("description").and_then(|v| v.as_str()))
                .unwrap_or_default()
                .to_string()
        })
        .collect::<Vec<_>>()
        .join(" ")
}

unsafe fn register_class(inst: HINSTANCE) {
    let wc = WNDCLASSW {
        lpfnWndProc: Some(browser_wndproc),
        hInstance: inst,
        lpszClassName: w!("SpritzerBrowserWindow"),
        // Icona dell'app (risorsa 1); nessun pennello di sfondo: si disegna tutto in WM_PAINT.
        hIcon: unsafe { LoadIconW(Some(inst), PCWSTR(1 as _)) }.unwrap_or_default(),
        hCursor: unsafe { LoadCursorW(None, IDC_ARROW) }.unwrap_or_default(),
        ..Default::default()
    };
    let _ = unsafe { RegisterClassW(&wc) };
}

unsafe extern "system" fn browser_wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *mut Browser;
    if ptr.is_null() {
        return unsafe { DefWindowProcW(hwnd, msg, wp, lp) };
    }
    let browser = unsafe { &mut *ptr };
    match browser.handle(msg, wp, lp) {
        Some(r) => r,
        None => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
}

fn user_data_folder() -> Vec<u16> {
    let base = std::env::var("LOCALAPPDATA").map(std::path::PathBuf::from).unwrap_or_else(|_| std::env::temp_dir());
    let dir = base.join("spritzer").join("WebView2");
    let _ = std::fs::create_dir_all(&dir);
    wide_z(&dir.to_string_lossy())
}

fn create_environment() -> Option<ICoreWebView2Environment> {
    let (tx, rx) = mpsc::channel();
    let _ = CreateCoreWebView2EnvironmentCompletedHandler::wait_for_async_operation(
        Box::new(move |handler| unsafe {
            // Profilo in %LOCALAPPDATA%\spritzer\WebView2: di default WebView2 lo crea accanto
            // all'eseguibile, che può essere una cartella senza permessi di scrittura.
            let data = user_data_folder();
            CreateCoreWebView2EnvironmentWithOptions(
                PCWSTR::null(),
                PCWSTR(data.as_ptr()),
                None::<&ICoreWebView2EnvironmentOptions>,
                &handler,
            )
            .map_err(webview2_com::Error::WindowsError)
        }),
        Box::new(move |error_code, environment| {
            error_code?;
            let env = environment.ok_or(wv::core::Error::from(E_POINTER))?;
            tx.send(env).ok();
            Ok(())
        }),
    );
    rx.recv().ok()
}

fn create_controller(environment: &ICoreWebView2Environment, hwnd: HWND) -> Option<ICoreWebView2Controller> {
    let environment = environment.clone();
    let (tx, rx) = mpsc::channel();
    let _ = CreateCoreWebView2ControllerCompletedHandler::wait_for_async_operation(
        Box::new(move |handler| unsafe {
            environment.CreateCoreWebView2Controller(hwnd, &handler).map_err(webview2_com::Error::WindowsError)
        }),
        Box::new(move |error_code, controller| {
            error_code?;
            let c = controller.ok_or(wv::core::Error::from(E_POINTER))?;
            tx.send(c).ok();
            Ok(())
        }),
    );
    rx.recv().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slot_starts_once_and_routes_commands_to_the_running_thread() {
        let mut slot = CmdSlot::<u32>::new();
        assert!(!slot.is_running());
        assert!(!slot.send(1), "senza browser il comando si scarta");
        let (generation, rx) = slot.start().expect("primo avvio");
        assert!(slot.is_running());
        assert!(slot.start().is_none(), "con un browser in vita non se ne avvia un altro");
        assert!(slot.send(7));
        assert_eq!(rx.try_recv().ok(), Some(7));
        assert!(slot.stop(generation));
        assert!(!slot.is_running());
        assert!(!slot.stop(generation), "chiudere due volte non fa nulla");
    }

    #[test]
    fn command_during_close_goes_to_a_new_thread() {
        let mut slot = CmdSlot::<&str>::new();
        let (old_gen, old_rx) = slot.start().unwrap();
        // ✕: il canale si svuota all'inizio della chiusura, mentre il vecchio thread esce.
        assert!(slot.stop(old_gen));
        assert!(!slot.send("perso"), "dopo la chiusura il vecchio thread non riceve più nulla");
        // Un `open` che arriva adesso avvia un thread nuovo (start_or_send) e il comando ci arriva.
        let (new_gen, new_rx) = slot.start().expect("riapertura dopo la chiusura");
        assert_ne!(new_gen, old_gen);
        assert!(slot.send("naviga"));
        assert_eq!(new_rx.try_recv().ok(), Some("naviga"));
        assert!(old_rx.try_recv().is_err());
        // Il vecchio thread, finendo, prova a svuotare il canale della sua generazione: non deve
        // toccare quello del browser riaperto.
        assert!(!slot.stop(old_gen));
        assert!(slot.is_running());
        assert!(slot.send("ancora"));
        assert_eq!(new_rx.try_recv().ok(), Some("ancora"));
    }

    #[test]
    fn closed_channel_disconnects_the_old_receiver() {
        let mut slot = CmdSlot::<u8>::new();
        let (generation, rx) = slot.start().unwrap();
        slot.stop(generation);
        assert_eq!(rx.try_recv(), Err(mpsc::TryRecvError::Disconnected));
    }

    #[test]
    fn retry_stops_at_first_success_and_gives_up_after_the_attempts() {
        let mut calls = 0;
        let got = retry(5, Duration::ZERO, || {
            calls += 1;
            (calls == 3).then_some(calls)
        });
        assert_eq!((got, calls), (Some(3), 3));
        let mut calls = 0;
        let none: Option<()> = retry(4, Duration::ZERO, || {
            calls += 1;
            None
        });
        assert_eq!((none, calls), (None, 4));
    }

    #[test]
    fn last_address_changes_only_on_successful_real_navigation() {
        let url = "http://localhost:5173/page";
        assert_eq!(updated_last_address(url, true, false), Some(url.to_string()));
        assert_eq!(updated_last_address(url, false, false), None, "navigazione fallita");
        assert_eq!(updated_last_address("data:text/html,errore", true, true), None, "pagina d'errore interna");
        assert_eq!(updated_last_address("about:blank", true, false), None, "pagina interna");
        assert_eq!(updated_last_address("data:text/html,x", true, false), None, "pagina interna");
        assert_eq!(updated_last_address("", true, false), None, "URL vuoto");
    }

    #[test]
    fn missing_last_address_falls_back_to_about_blank() {
        assert_eq!(last_address_or_blank_from(""), "about:blank");
        assert_eq!(last_address_or_blank_from("http://localhost:3000/app"), "http://localhost:3000/app");
    }

    #[test]
    fn address_without_scheme_gets_http_for_local_hosts() {
        assert_eq!(normalize_url("localhost:5173"), "http://localhost:5173");
        assert_eq!(normalize_url("127.0.0.1:8080/app"), "http://127.0.0.1:8080/app");
        assert_eq!(normalize_url("192.168.1.20:3000"), "http://192.168.1.20:3000");
        assert_eq!(normalize_url("devbox:3000"), "http://devbox:3000");
        assert_eq!(normalize_url("example.com"), "https://example.com");
        assert_eq!(normalize_url("  https://example.com/x "), "https://example.com/x");
        assert_eq!(normalize_url("about:blank"), "about:blank");
        assert_eq!(normalize_url(""), "");
    }

    #[test]
    fn agent_target_is_shortened_to_program_name() {
        assert_eq!(short_target(r"C:\WINDOWS\System32\WindowsPowerShell\v1.0\powershell.exe"), "powershell");
        assert_eq!(short_target("claude · spritzer"), "claude · spritzer");
        assert_eq!(short_target(r"C:\Users\me\repo"), "repo");
    }

    #[test]
    fn agent_text_has_context_header_and_follows_detail_level() {
        let url = "http://localhost:9999/test-export";
        let note = parse_note(&serde_json::json!({
            "id": "n1", "url": url, "selector": "[data-testid=\"save\"]", "tag": "button",
            "text": "Salva", "note": "Il pulsante deve essere verde", "note_type": "fix",
            "severity": "importante", "mode": "single", "pos": { "x": 1, "y": 2, "w": 3, "h": 4 }
        }))
        .unwrap();
        NOTES.lock().unwrap().insert(url.to_string(), vec![note]);
        *CURRENT_URL.lock().unwrap() = url.to_string();
        DETAIL.store(0, Ordering::SeqCst);
        let md = notes_markdown();
        assert!(md.starts_with("# Note dal browser di debug di spritzer"), "{md}");
        assert!(md.contains(&format!("Pagina: {url}")));
        assert!(md.contains("1 annotazione sulla pagina"));
        assert!(md.contains("Il pulsante deve essere verde"));
        assert!(md.contains("[data-testid=\"save\"]"));
        assert!(!md.contains("Tag:"), "compatto: niente tag");
        DETAIL.store(2, Ordering::SeqCst);
        let md = notes_markdown();
        assert!(md.contains("- Tag: `<button>`") && md.contains("- Gravità: importante"));
        set_agent_target(r"C:\Program Files\PowerShell\7\pwsh.exe");
        assert_eq!(export_info()["target"], "pwsh");
        DETAIL.store(1, Ordering::SeqCst);
        NOTES.lock().unwrap().remove(url);
    }

    fn sample_note(url: &str) -> Note {
        parse_note(&serde_json::json!({
            "id": "n1", "url": url, "selector": "#save", "tag": "button", "label": "pulsante «Salva»",
            "text": "Salva", "note": "Verde", "note_type": "modifica",
            "severity": "bloccante", "mode": "single", "pos": { "x": 1, "y": 2, "w": 3, "h": 4 }
        }))
        .unwrap()
    }

    #[test]
    fn agent_text_follows_the_interface_language() {
        use crate::entity::i18n::Lang;
        let url = "http://localhost:9999/x";
        let list = vec![sample_note(url)];
        let it = markdown_for(url, &list, 2, Lang::It);
        assert!(it.starts_with("# Note dal browser di debug di spritzer\n\nPagina: http://localhost:9999/x\n1 annotazione sulla pagina:"), "{it}");
        assert!(it.contains("## Nota 1 — pulsante «Salva»") && it.contains("- Selettore: `#save`"), "{it}");
        assert!(it.contains("- Tipo: modifica") && it.contains("- Gravità: bloccante"), "{it}");
        let en = markdown_for(url, &list, 2, Lang::En);
        assert!(en.starts_with("# Notes from the spritzer debug browser\n\nPage: http://localhost:9999/x\n1 annotation on the page:"), "{en}");
        assert!(en.contains("## Note 1 — pulsante «Salva»") && en.contains("- Selector: `#save`"), "{en}");
        assert!(en.contains("- Type: change") && en.contains("- Severity: blocking"), "{en}");
        assert!(en.contains("When you have fixed a note"), "{en}");
        for italiano in ["annotazione", "Quando hai", "Selettore", "Gravità", "Pagina:", "Nota 1"] {
            assert!(!en.contains(italiano), "resta italiano in inglese: {italiano}");
        }
        let two = vec![sample_note(url), sample_note(url)];
        assert!(markdown_for(url, &two, 0, Lang::En).contains("2 annotations on the page"));
    }

    /// Stringhe tra apici singoli di un sorgente JS (con `\'` e simili), come (inizio, valore).
    fn js_literals(src: &str) -> Vec<(usize, String)> {
        let b: Vec<char> = src.chars().collect();
        let mut out = Vec::new();
        let mut i = 0;
        while i < b.len() {
            match b[i] {
                '/' if b.get(i + 1) == Some(&'/') => {
                    while i < b.len() && b[i] != '\n' {
                        i += 1;
                    }
                }
                '"' => {
                    i += 1;
                    while i < b.len() && b[i] != '"' && b[i] != '\n' {
                        i += if b[i] == '\\' { 2 } else { 1 };
                    }
                    i += 1;
                }
                '\'' => {
                    let start = i;
                    let mut v = String::new();
                    i += 1;
                    while i < b.len() && b[i] != '\'' {
                        if b[i] == '\\' && i + 1 < b.len() {
                            i += 1;
                        }
                        v.push(b[i]);
                        i += 1;
                    }
                    i += 1;
                    out.push((start, v));
                }
                _ => i += 1,
            }
        }
        out
    }

    #[test]
    fn every_visible_overlay_string_has_an_english_entry() {
        let src = OVERLAY_JS.replace("\r\n", "\n");
        let tr_start = src.find("var TR = {").expect("tabella TR");
        let tr_end = tr_start + src[tr_start..].find("\n  };").expect("fine di TR");
        // Chiavi di TR: i letterali seguiti da `:`.
        let tr_lits = js_literals(&src[tr_start..tr_end]);
        let keys: std::collections::HashSet<String> = {
            let body: Vec<char> = src[tr_start..tr_end].chars().collect();
            let _ = body;
            let mut k = std::collections::HashSet::new();
            let chars_before: Vec<char> = src[tr_start..tr_end].chars().collect();
            for (start, v) in &tr_lits {
                // dopo il letterale (che occupa v + escape + 2 apici) cerca `:` saltando gli spazi
                let mut j = *start + 1;
                while j < chars_before.len() && chars_before[j] != '\'' {
                    j += if chars_before[j] == '\\' { 2 } else { 1 };
                }
                j += 1;
                while j < chars_before.len() && chars_before[j] == ' ' {
                    j += 1;
                }
                if chars_before.get(j) == Some(&':') {
                    k.insert(v.clone());
                }
            }
            k
        };
        assert!(keys.len() > 100, "chiavi di TR lette: {}", keys.len());

        let rest = &src[tr_end..];
        let chars: Vec<char> = rest.chars().collect();
        let lits = js_literals(rest);
        let mut needed: Vec<String> = Vec::new();
        // 1) argomenti di `_(...)` e primo argomento di `_f(...)`.
        for call in ["_(", "_f("] {
            let mut from = 0;
            while let Some(p) = rest[from..].find(call) {
                let at = from + p;
                from = at + call.len();
                let prev = rest[..at].chars().last().unwrap_or(' ');
                if prev.is_alphanumeric() || prev == '_' || rest[..at].ends_with("function ") {
                    continue;
                }
                let char_at = rest[..from].chars().count();
                let (mut depth, mut j) = (1, char_at);
                let arg_start = j;
                let mut arg_end = j;
                let mut first_arg_end = None;
                let mut quote = false;
                while j < chars.len() && depth > 0 {
                    let c = chars[j];
                    if quote {
                        if c == '\\' {
                            j += 1;
                        } else if c == '\'' {
                            quote = false;
                        }
                    } else if c == '\'' {
                        quote = true;
                    } else if c == '(' || c == '[' || c == '{' {
                        depth += 1;
                    } else if c == ')' || c == ']' || c == '}' {
                        depth -= 1;
                        if depth == 0 {
                            arg_end = j;
                        }
                    } else if c == ',' && depth == 1 && first_arg_end.is_none() {
                        first_arg_end = Some(j);
                    }
                    j += 1;
                }
                let end = if call == "_f(" { first_arg_end.unwrap_or(arg_end) } else { arg_end };
                let byte_pos = |ci: usize| chars[..ci].iter().map(|c| c.len_utf8()).sum::<usize>();
                let (bs, be) = (byte_pos(arg_start), byte_pos(end));
                for (_, v) in js_literals(&rest[bs..be]) {
                    needed.push(v);
                }
            }
        }
        // 2) tabelle di testi che il codice passa a `_()` per variabile.
        for table in ["var DETAIL_LABELS", "var MODE_LABELS", "var MODE_HELP", "var DETAIL_HELP", "var ROLE_NAMES", "var INPUT_NAMES", "var TAG_NAMES"] {
            let p = rest.find(table).unwrap_or_else(|| panic!("tabella {table}"));
            let end = p + rest[p..].find(";\n").unwrap();
            let body = &rest[p..end];
            let bchars: Vec<char> = body.chars().collect();
            for (start, v) in js_literals(body) {
                // saltare le chiavi (`'chiave': ...`): contano solo i valori
                let mut j = start + 1;
                while j < bchars.len() && bchars[j] != '\'' {
                    j += if bchars[j] == '\\' { 2 } else { 1 };
                }
                j += 1;
                if bchars.get(j) == Some(&':') {
                    continue;
                }
                needed.push(v);
            }
        }
        let _ = lits;
        let missing: Vec<&String> = needed
            .iter()
            .filter(|v| v.chars().any(|c| c.is_alphabetic()) && !keys.contains(*v))
            .collect();
        assert!(needed.len() > 150, "stringhe trovate: {}", needed.len());
        assert!(missing.is_empty(), "stringhe di overlay.js senza voce in TR: {missing:?}");
    }

    #[test]
    fn listen_addresses_become_localhost() {
        assert_eq!(normalize_url("http://0.0.0.0:3000/"), "http://localhost:3000/");
        assert_eq!(normalize_url("0.0.0.0:4000"), "http://localhost:4000");
        assert_eq!(normalize_url("http://[::]:8000"), "http://localhost:8000");
        assert!(should_open_internal("http://0.0.0.0:3000"));
        assert!(should_open_internal("http://app.localhost:3000"));
        assert!(!should_open_internal("https://example.com"));
    }

    #[test]
    fn theme_json_has_every_color_the_overlay_reads() {
        for t in crate::entity::theme::THEMES {
            let v = theme_json(t);
            for k in ["bg", "fg", "base", "mantle", "surface", "muted", "accent", "ok", "warn", "err", "info", "magenta"] {
                let c = v[k].as_str().unwrap();
                assert!(c.len() == 7 && c.starts_with('#'), "{} {k} {c}", t.name);
            }
        }
    }
}
