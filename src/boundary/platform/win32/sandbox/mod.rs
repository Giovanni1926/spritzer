//! Sandbox Linux senza programmi esterni: [unkernel](https://github.com/pithings/unkernel) (un
//! kernel Linux compilato in WebAssembly che esegue Alpine aarch64) gira in un WebView2
//! nascosto, e l'output del suo terminale arriva al pane come quello di una ConPTY.
//!
//! - Un thread `spritzer-sandbox` con il suo message loop possiede una finestra invisibile e un
//!   WebView2 (profilo in `%LOCALAPPDATA%\spritzer\WebView2-sandbox`), creati alla prima sandbox e
//!   chiusi quando si chiude l'ultimo pane sandbox.
//! - La pagina host (host.js) e i file di unkernel (assets.rs, dentro l'eseguibile) arrivano
//!   dall'origine interna `https://unkernel.spritzer/` tramite `WebResourceRequested`: nessun
//!   server, nessuna porta. Le risposte hanno COOP/COEP (pagina isolata, SharedArrayBuffer per il
//!   worker) e `Range` per l'immagine di Alpine. `/fs/<id>/…` serve la cartella montata (fs.rs).
//! - Ogni pane ha un kernel in un Web Worker. App → pagina con `PostWebMessageAsJson`
//!   (start/in/resize/kill), pagina → app con `chrome.webview.postMessage` (ready/out/exit/err):
//!   l'output finisce nell'[`Inbox`] con la chiave del pane, come per la ConPTY.

mod assets;
mod fs;

use std::cell::RefCell;
use std::collections::HashMap;
use std::io;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as B64;
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::{
    CoTaskMemPWSTR, CoreWebView2EnvironmentOptions, CreateCoreWebView2ControllerCompletedHandler,
    CreateCoreWebView2EnvironmentCompletedHandler, WebMessageReceivedEventHandler, WebResourceRequestedEventHandler,
    take_pwstr,
};
use webview2_windows as wv;
use wv::Win32::Foundation::{E_POINTER, HINSTANCE, HWND, LPARAM, LRESULT, WPARAM};
use wv::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};
use wv::Win32::System::LibraryLoader::GetModuleHandleW;
use wv::Win32::System::Threading::GetCurrentThreadId;
use wv::Win32::UI::Shell::SHCreateMemStream;
use wv::Win32::UI::WindowsAndMessaging::*;
use wv::core::{Interface, PCWSTR, PWSTR, w};

use crate::control::pty::{Event, Inbox};

/// Origine interna della pagina host.
const ORIGIN: &str = "https://unkernel.spritzer";
/// La pagina è nascosta: senza questi, Chromium rallenta timer e rendering delle pagine non
/// visibili, e il terminale della sandbox risponderebbe a scatti.
const BROWSER_ARGS: &str = "--disable-background-timer-throttling --disable-renderer-backgrounding \
     --disable-backgrounding-occluded-windows --disable-features=CalculateNativeWinOcclusion";

/// Cosa avviare.
pub struct Spec<'a> {
    /// Cartella montata su `/work` (vuota = nessun mount).
    pub mount: &'a str,
    /// `/work` modificabile dalla sandbox.
    pub writable: bool,
    /// Memoria del guest in MB (riservata, occupata solo quando il guest la usa).
    pub memory_mib: u32,
    /// CPU del guest.
    pub cpus: u32,
    pub cols: u16,
    pub rows: u16,
    /// Server Wisp per la rete del guest (`ws://…`); `None` = sandbox senza rete.
    pub wisp: Option<String>,
    /// Riga da mostrare nel pane prima del boot (es. perché `/work` non è montata).
    pub notice: Option<String>,
}

/// Una sandbox in esecuzione. Il drop ferma il kernel.
pub struct Sandbox {
    id: u32,
    stop: Arc<AtomicBool>,
}

struct Entry {
    inbox: Arc<Inbox>,
    stop: Arc<AtomicBool>,
    root: PathBuf,
    writable: bool,
    /// Partenza fallita (errore mostrato nel pane): il primo tasto chiude il pane.
    dead: bool,
}

/// Comandi per il thread che possiede il WebView2.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Cmd {
    /// Messaggio JSON per la pagina host (start, in, resize, kill).
    Page(String),
    /// Chiudi il WebView2 se dopo lo stop non arriva altro lavoro.
    Stop,
}

/// Esito della lettura dei comandi del thread: uno stop seguito da una pagina (un pane riaperto
/// mentre il thread sta chiudendo) annulla lo stop, così il suo `spawn` non si perde.
#[derive(Debug, Default)]
struct HostLoop {
    stop: bool,
}

impl HostLoop {
    /// Registra un comando; restituisce la pagina da mandare al WebView2, se c'è.
    fn accept(&mut self, cmd: Cmd) -> Option<String> {
        match cmd {
            Cmd::Page(msg) => {
                self.stop = false;
                Some(msg)
            }
            Cmd::Stop => {
                self.stop = true;
                None
            }
        }
    }

    /// Il thread esce solo se dopo lo stop non è arrivato altro comando.
    fn should_exit(&self) -> bool {
        self.stop
    }
}

/// Quanto attendere e quanti tentativi fare per creare un nuovo WebView2 se il processo Edge
/// della sandbox precedente sta ancora uscendo.
const CREATE_RETRY_DELAY: Duration = Duration::from_millis(150);
const CREATE_RETRIES: u32 = 24;

/// Canale verso il thread del WebView2, con un'identità per non farlo staccare da un thread
/// più nuovo dopo un riavvio.
struct Channel {
    id: u64,
    tx: Sender<Cmd>,
}

static PANES: LazyLock<Mutex<HashMap<u32, Entry>>> = LazyLock::new(Mutex::default);
static CMD_TX: Mutex<Option<Channel>> = Mutex::new(None);
static NEXT_CHANNEL: AtomicU64 = AtomicU64::new(1);
static THREAD_ID: AtomicU32 = AtomicU32::new(0);
/// WebView2 non disponibile: le sandbox successive falliscono subito.
static FAILED: AtomicBool = AtomicBool::new(false);
/// Almeno un WebView2 è già stato creato: se il successivo fallisce si riprova qualche secondo
/// (il processo precedente può essere ancora in chiusura).
static EVER_CREATED: AtomicBool = AtomicBool::new(false);

impl Sandbox {
    /// Avvia una sandbox; output e uscita arrivano in `inbox` con chiave `key`.
    pub fn spawn(spec: &Spec, inbox: Arc<Inbox>, key: u32) -> io::Result<Self> {
        if FAILED.load(Ordering::SeqCst) {
            return Err(io::Error::other("WebView2 non disponibile"));
        }
        let stop = Arc::new(AtomicBool::new(false));
        let root = PathBuf::from(spec.mount);
        if let Some(n) = &spec.notice {
            inbox.push(key, Event::Output(format!("\x1b[2m{n}\x1b[0m\r\n").into_bytes()), &stop);
        }
        PANES.lock().unwrap().insert(key, Entry { inbox, stop: stop.clone(), root, writable: spec.writable, dead: false });
        let sent = send(Cmd::Page(serde_json::json!({
            "t": "start", "id": key, "cols": spec.cols, "rows": spec.rows, "mem": spec.memory_mib,
            "cpus": spec.cpus, "mount": !spec.mount.is_empty(), "writable": spec.writable, "wisp": spec.wisp,
        }).to_string()));
        if !sent {
            PANES.lock().unwrap().remove(&key);
            return Err(io::Error::other("thread Linux sandbox non avviato"));
        }
        Ok(Self { id: key, stop })
    }

    /// Scrive input (tasti, incolla, risposte del terminale) al guest.
    pub fn write(&self, bytes: &[u8]) -> io::Result<()> {
        if bytes.is_empty() {
            return Ok(());
        }
        let dead = PANES.lock().unwrap().get(&self.id).map(|e| (e.dead, e.inbox.clone()));
        match dead {
            Some((true, inbox)) => inbox.push(self.id, Event::Exited(1), &self.stop),
            _ => {
                let _ = send(Cmd::Page(serde_json::json!({ "t": "in", "id": self.id, "d": B64.encode(bytes) }).to_string()));
            }
        }
        Ok(())
    }

    pub fn resize(&self, cols: u16, rows: u16) {
        let _ = send(Cmd::Page(serde_json::json!({ "t": "resize", "id": self.id, "cols": cols, "rows": rows }).to_string()));
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        let mut panes = PANES.lock().unwrap();
        panes.remove(&self.id);
        let _ = send(Cmd::Page(serde_json::json!({ "t": "kill", "id": self.id }).to_string()));
        // Lo stop si decide sotto il lock di PANES: un pane nuovo non può inserirsi fra il
        // controllo «vuoto» e lo stop senza che il suo `start` arrivi dopo (e lo annulli) o
        // senza trovare il canale già staccato e avviare un thread nuovo.
        if panes.is_empty() {
            let _ = send(Cmd::Stop);
        }
    }
}

/// Avvia il thread del WebView2 con il suo canale di comandi.
fn start_thread() -> Option<Channel> {
    let (tx, rx) = mpsc::channel();
    let id = NEXT_CHANNEL.fetch_add(1, Ordering::Relaxed);
    std::thread::Builder::new()
        .name("spritzer-sandbox".into())
        .spawn(move || run(rx, id))
        .ok()
        .map(|_| Channel { id, tx })
}

/// Manda un comando al thread del WebView2, avviandolo se non c'è (o se il canale precedente è
/// già chiuso), così un pane aperto durante la chiusura non perde il suo `spawn`.
fn send(cmd: Cmd) -> bool {
    let mut guard = CMD_TX.lock().unwrap();
    let mut pending = Some(cmd);
    while let Some(cmd) = pending.take() {
        if guard.is_none() {
            let Some(channel) = start_thread() else { return false };
            *guard = Some(channel);
        }
        let Some(channel) = guard.as_ref() else { return false };
        match channel.tx.send(cmd) {
            Ok(()) => break,
            Err(mpsc::SendError(cmd)) => {
                // Il thread precedente è già morto: il comando va sul thread nuovo.
                pending = Some(cmd);
                *guard = None;
            }
        }
    }
    drop(guard);
    let tid = THREAD_ID.load(Ordering::SeqCst);
    if tid != 0 {
        // SAFETY: messaggio di thread senza puntatori; se il thread non c'è più fallisce e basta.
        unsafe {
            let _ = PostThreadMessageW(tid, WM_APP, WPARAM(0), LPARAM(0));
        }
    }
    true
}

/// Accoda un evento al pane `id`.
fn push(id: u32, ev: Event) {
    let target = PANES.lock().unwrap().get(&id).map(|e| (e.inbox.clone(), e.stop.clone()));
    if let Some((inbox, stop)) = target {
        inbox.push(id, ev, &stop);
    }
}

/// Errore in rosso nel pane; il pane resta aperto finché non si preme un tasto.
fn fail(id: u32, msg: &str) {
    if let Some(e) = PANES.lock().unwrap().get_mut(&id) {
        e.dead = true;
    }
    let hint = crate::entity::i18n::tr("premi un tasto per chiudere");
    let text = format!("\r\n\x1b[31mLinux sandbox: {msg}\x1b[0m\r\n\x1b[2m({hint})\x1b[0m\r\n");
    push(id, Event::Output(text.into_bytes()));
}

fn fail_all(msg: &str) {
    let ids: Vec<u32> = PANES.lock().unwrap().keys().copied().collect();
    for id in ids {
        fail(id, msg);
    }
}

// ---------- thread del WebView2 ----------

struct Host {
    ready: bool,
    queue: Vec<String>,
}

/// Stacca il canale di questo thread (se è ancora quello attivo) e azzera `THREAD_ID`, così il
/// prossimo pane avvia un thread nuovo; un canale già sostituito da un altro thread resta suo.
fn detach(mine: u64) {
    let mut guard = CMD_TX.lock().unwrap();
    if guard.as_ref().is_some_and(|cur| cur.id == mine) {
        *guard = None;
        THREAD_ID.store(0, Ordering::SeqCst);
    }
}

/// Manda una pagina al WebView2, o la tiene in coda finché la pagina host non è pronta.
fn deliver(host: &Rc<RefCell<Host>>, webview: &ICoreWebView2, msg: &str) {
    let mut h = host.borrow_mut();
    if h.ready {
        post(webview, msg);
    } else {
        h.queue.push(msg.to_string());
    }
}

fn run(rx: Receiver<Cmd>, mine: u64) {
    // SAFETY: inizializzazione COM del thread, una volta sola.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    }
    // Crea subito la coda dei messaggi del thread, così `PostThreadMessageW` (sveglia di `send`)
    // non fallisce mentre il WebView2 si sta ancora creando.
    let mut msg = MSG::default();
    // SAFETY: PeekMessage su questa coda appena creata, nessun messaggio rimosso.
    unsafe {
        let _ = PeekMessageW(&mut msg, None, 0, 0, PM_NOREMOVE);
    }
    THREAD_ID.store(unsafe { GetCurrentThreadId() }, Ordering::SeqCst);
    let Some(view) = create_with_retry() else {
        FAILED.store(true, Ordering::SeqCst);
        fail_all("WebView2 non disponibile (serve il runtime WebView2 di Microsoft Edge)");
        detach(mine);
        // SAFETY: chiude l'inizializzazione COM del thread.
        unsafe {
            CoUninitialize();
        }
        return;
    };
    let host = Rc::new(RefCell::new(Host { ready: false, queue: Vec::new() }));
    let msg_token = {
        let host = host.clone();
        let mut token = 0i64;
        // SAFETY: gestore registrato sul thread proprietario del WebView2; il mittente arriva
        // come parametro del gestore, niente clone del WebView2 nel suo stesso evento.
        unsafe {
            let _ = view.webview.add_WebMessageReceived(
                &WebMessageReceivedEventHandler::create(Box::new(move |w, args| {
                    if let (Some(w), Some(args)) = (w, args) {
                        let mut s = PWSTR::null();
                        if args.TryGetWebMessageAsString(&mut s).is_ok() {
                            on_page_message(&take_pwstr(s), &host, &w);
                        }
                    }
                    Ok(())
                })),
                &mut token,
            );
        }
        token
    };
    let url = CoTaskMemPWSTR::from(format!("{ORIGIN}/index.html").as_str());
    // SAFETY: stringa valida per la durata della chiamata.
    unsafe {
        let _ = view.webview.Navigate(*url.as_ref().as_pcwstr());
    }

    loop {
        let mut flow = HostLoop::default();
        while let Ok(cmd) = rx.try_recv() {
            if let Some(m) = flow.accept(cmd) {
                deliver(&host, &view.webview, &m);
            }
        }
        if flow.should_exit() {
            let mut pending = Vec::new();
            let mut guard = CMD_TX.lock().unwrap();
            // Sotto il lock di CMD_TX nessun `send` può accodare comandi: se ne è arrivato uno
            // dopo lo stop (pane riaperto mentre il thread chiudeva) lo stop si annulla.
            while let Ok(cmd) = rx.try_recv() {
                if let Some(m) = flow.accept(cmd) {
                    pending.push(m);
                }
            }
            if flow.should_exit() {
                if guard.as_ref().is_some_and(|cur| cur.id == mine) {
                    *guard = None;
                    THREAD_ID.store(0, Ordering::SeqCst);
                }
                drop(guard);
                break;
            }
            drop(guard);
            for m in pending {
                deliver(&host, &view.webview, &m);
            }
            continue;
        }
        // SAFETY: message loop standard del thread.
        let res = unsafe { GetMessageW(&mut msg, None, 0, 0) };
        if res.0 <= 0 {
            break;
        }
        if msg.hwnd.0.is_null() && msg.message == WM_APP {
            continue;
        }
        unsafe {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    detach(mine);
    close_view(view, msg_token);
    // SAFETY: tutti gli oggetti COM del thread sono stati rilasciati.
    unsafe {
        CoUninitialize();
    }
}

/// Chiude controller e finestra e rilascia webview ed environment, così i processi
/// `msedgewebview2` della sandbox escono. Toglie anche i gestori registrati (il gestore delle
/// richieste teneva un riferimento all'environment).
fn close_view(view: View, msg_token: i64) {
    let View { hwnd, env, controller, webview, resource_token } = view;
    // SAFETY: oggetti COM e finestra appartengono a questo thread.
    unsafe {
        let _ = webview.remove_WebMessageReceived(msg_token);
        let _ = webview.remove_WebResourceRequested(resource_token);
        let _ = controller.Close();
    }
    drop(webview);
    drop(controller);
    drop(env);
    // SAFETY: finestra nascosta creata da `create` su questo thread.
    unsafe {
        let _ = DestroyWindow(hwnd);
    }
}

fn post(webview: &ICoreWebView2, json: &str) {
    let s = CoTaskMemPWSTR::from(json);
    // SAFETY: stringa valida per la durata della chiamata, sul thread del WebView2.
    unsafe {
        let _ = webview.PostWebMessageAsJson(*s.as_ref().as_pcwstr());
    }
}

fn on_page_message(json: &str, host: &Rc<RefCell<Host>>, webview: &ICoreWebView2) {
    let Ok(m) = serde_json::from_str::<serde_json::Value>(json) else { return };
    let id = m["id"].as_u64().unwrap_or(0) as u32;
    match m["t"].as_str().unwrap_or("") {
        "ready" => {
            if m["jspi"] == false {
                fail_all(&format!("questo WebView2 non ha JSPI ({})", m["why"].as_str().unwrap_or("")));
                return;
            }
            let queued = {
                let mut h = host.borrow_mut();
                h.ready = true;
                std::mem::take(&mut h.queue)
            };
            for q in queued {
                post(webview, &q);
            }
        }
        "out" => {
            if let Ok(bytes) = B64.decode(m["d"].as_str().unwrap_or("")) {
                push(id, Event::Output(bytes));
            }
        }
        "exit" => push(id, Event::Exited(m["code"].as_u64().unwrap_or(0) as u32)),
        "err" => fail(id, m["msg"].as_str().unwrap_or("errore sconosciuto")),
        _ => {}
    }
}

/// Tutto ciò che appartiene al WebView2 di questa sandbox, da rilasciare alla chiusura.
struct View {
    hwnd: HWND,
    env: ICoreWebView2Environment,
    controller: ICoreWebView2Controller,
    webview: ICoreWebView2,
    resource_token: i64,
}

/// Crea il WebView2; se un WebView2 precedente era già stato creato e il processo sta ancora
/// uscendo, ripete lo stesso tentativo per alcuni secondi.
fn create_with_retry() -> Option<View> {
    let attempts = if EVER_CREATED.load(Ordering::SeqCst) { CREATE_RETRIES } else { 1 };
    for attempt in 0..attempts {
        if let Some(view) = create() {
            EVER_CREATED.store(true, Ordering::SeqCst);
            return Some(view);
        }
        if attempt + 1 < attempts {
            std::thread::sleep(CREATE_RETRY_DELAY);
        }
    }
    None
}

/// Finestra invisibile, ambiente e controller WebView2, intercettazione dell'origine interna.
fn create() -> Option<View> {
    // SAFETY: chiamate Win32/COM sul thread che possiede finestra e WebView2.
    unsafe {
        let inst = GetModuleHandleW(None).ok().map(|h| HINSTANCE(h.0))?;
        let wc = WNDCLASSW { lpfnWndProc: Some(host_wndproc), hInstance: inst, lpszClassName: w!("SpritzerSandboxHost"), ..Default::default() };
        let _ = RegisterClassW(&wc);
        // Mai mostrata: serve solo come genitore del controller.
        let hwnd = CreateWindowExW(
            WS_EX_TOOLWINDOW,
            w!("SpritzerSandboxHost"),
            w!("spritzer sandbox"),
            WS_POPUP,
            0,
            0,
            800,
            600,
            None,
            None,
            Some(inst),
            None,
        )
        .ok()?;
        let Some(env) = create_environment() else {
            let _ = DestroyWindow(hwnd);
            return None;
        };
        let Some(controller) = create_controller(&env, hwnd) else {
            drop(env);
            let _ = DestroyWindow(hwnd);
            return None;
        };
        let _ = controller.SetIsVisible(true);
        let webview = match controller.CoreWebView2() {
            Ok(webview) => webview,
            Err(_) => {
                let _ = controller.Close();
                drop(controller);
                drop(env);
                let _ = DestroyWindow(hwnd);
                return None;
            }
        };
        if let Ok(settings) = webview.Settings() {
            let _ = settings.SetAreDefaultContextMenusEnabled(false);
            let _ = settings.SetIsStatusBarEnabled(false);
        }
        let filter = CoTaskMemPWSTR::from(format!("{ORIGIN}/*").as_str());
        // Anche le richieste dei worker (il kernel legge l'immagine di Alpine dal suo worker).
        let filtered = webview.cast::<ICoreWebView2_22>().is_ok_and(|w22| {
            w22.AddWebResourceRequestedFilterWithRequestSourceKinds(
                *filter.as_ref().as_pcwstr(),
                COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL,
                COREWEBVIEW2_WEB_RESOURCE_REQUEST_SOURCE_KINDS_ALL,
            )
            .is_ok()
        });
        if !filtered {
            let _ = webview.AddWebResourceRequestedFilter(*filter.as_ref().as_pcwstr(), COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL);
        }
        let env2 = env.clone();
        let mut resource_token = 0i64;
        let _ = webview.add_WebResourceRequested(
            &WebResourceRequestedEventHandler::create(Box::new(move |_w, args| {
                if let Some(args) = args {
                    let _ = serve(&env2, &args);
                }
                Ok(())
            })),
            &mut resource_token,
        );
        Some(View { hwnd, env, controller, webview, resource_token })
    }
}

/// Risponde a una richiesta verso l'origine interna.
fn serve(env: &ICoreWebView2Environment, args: &ICoreWebView2WebResourceRequestedEventArgs) -> wv::core::Result<()> {
    // SAFETY: oggetti COM validi per la durata del gestore.
    unsafe {
        let request = args.Request()?;
        let mut uri = PWSTR::null();
        request.Uri(&mut uri)?;
        let uri = take_pwstr(uri);
        let mut range = PWSTR::null();
        let range = match request.Headers().and_then(|h| h.GetHeader(w!("Range"), &mut range)) {
            Ok(()) => take_pwstr(range),
            Err(_) => String::new(),
        };
        let mut method = PWSTR::null();
        let post = request.Method(&mut method).is_ok() && take_pwstr(method).eq_ignore_ascii_case("POST");
        let content = if post { request.Content().ok().map(|s| read_stream(&s)).unwrap_or_default() } else { Vec::new() };
        let (status, headers, body) = respond(&uri, &range, &content);
        let Some(stream) = SHCreateMemStream(Some(&body)) else { return Ok(()) };
        let reason = CoTaskMemPWSTR::from(reason(status));
        let headers = CoTaskMemPWSTR::from(headers.as_str());
        let response = env.CreateWebResourceResponse(&stream, status as i32, *reason.as_ref().as_pcwstr(), *headers.as_ref().as_pcwstr())?;
        args.SetResponse(&response)
    }
}

/// Tutti i byte di un `IStream` (il corpo di una richiesta POST).
fn read_stream(stream: &wv::Win32::System::Com::IStream) -> Vec<u8> {
    let mut out = Vec::new();
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        let mut n = 0u32;
        // SAFETY: buffer valido di buf.len() byte; n riceve quanti ne sono stati scritti.
        let hr = unsafe { stream.Read(buf.as_mut_ptr().cast(), buf.len() as u32, Some(&mut n)) };
        if hr.is_err() || n == 0 {
            break;
        }
        out.extend_from_slice(&buf[..n as usize]);
    }
    out
}

fn reason(status: u16) -> &'static str {
    match status {
        200 => "OK",
        206 => "Partial Content",
        400 => "Bad Request",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        409 => "Conflict",
        416 => "Range Not Satisfiable",
        _ => "Error",
    }
}

/// Stato, intestazioni e corpo per `uri` (con l'eventuale intestazione `Range` e il corpo
/// della richiesta).
fn respond(uri: &str, range: &str, content: &[u8]) -> (u16, String, Vec<u8>) {
    let rest = uri.strip_prefix(ORIGIN).unwrap_or("/");
    let (path, query) = rest.split_once('?').unwrap_or((rest, ""));
    let (status, mime, body): (u16, &str, std::borrow::Cow<[u8]>) = if let Some(fs_path) = path.strip_prefix("/fs/") {
        let (id, op) = fs_path.split_once('/').unwrap_or((fs_path, ""));
        let root = id.parse::<u32>().ok().and_then(|id| PANES.lock().unwrap().get(&id).map(|e| (e.root.clone(), e.writable)));
        match root.filter(|(r, _)| !r.as_os_str().is_empty()) {
            Some((root, writable)) => {
                let (s, m, b) = fs::handle(&root, writable, op, query, content);
                (s, m, b.into())
            }
            None => (403, "text/plain", Vec::new().into()),
        }
    } else {
        match assets::get(path) {
            Some((data, mime)) => (200, mime, data.into()),
            None => (404, "text/plain", Vec::new().into()),
        }
    };
    let mut headers = format!(
        "Content-Type: {mime}\r\nCross-Origin-Opener-Policy: same-origin\r\nCross-Origin-Embedder-Policy: require-corp\r\n\
         Cross-Origin-Resource-Policy: same-origin\r\nCache-Control: no-store\r\nAccept-Ranges: bytes\r\nX-Unkernel-Version: {}",
        assets::VERSION
    );
    if status == 200
        && let Some((a, b)) = parse_range(range, body.len())
    {
        headers.push_str(&format!("\r\nContent-Range: bytes {a}-{b}/{}\r\nContent-Length: {}", body.len(), b - a + 1));
        return (206, headers, body[a..=b].to_vec());
    }
    headers.push_str(&format!("\r\nContent-Length: {}", body.len()));
    (status, headers, body.into_owned())
}

/// `bytes=a-b` / `bytes=a-` / `bytes=-n` → intervallo incluso dentro `len` byte.
fn parse_range(range: &str, len: usize) -> Option<(usize, usize)> {
    let spec = range.trim().strip_prefix("bytes=")?.split(',').next()?.trim();
    let (a, b) = spec.split_once('-')?;
    if len == 0 {
        return None;
    }
    let (a, b) = if a.is_empty() {
        let n: usize = b.parse().ok()?;
        (len.saturating_sub(n), len - 1)
    } else {
        let a: usize = a.parse().ok()?;
        let b = if b.is_empty() { len - 1 } else { b.parse::<usize>().ok()?.min(len - 1) };
        (a, b)
    };
    (a <= b && a < len).then_some((a, b))
}

unsafe extern "system" fn host_wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
}

fn user_data_folder() -> Vec<u16> {
    let base = std::env::var("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(|_| std::env::temp_dir());
    let dir = base.join("spritzer").join("WebView2-sandbox");
    let _ = std::fs::create_dir_all(&dir);
    dir.to_string_lossy().encode_utf16().chain(std::iter::once(0)).collect()
}

fn create_environment() -> Option<ICoreWebView2Environment> {
    let (tx, rx) = mpsc::channel();
    let _ = CreateCoreWebView2EnvironmentCompletedHandler::wait_for_async_operation(
        Box::new(move |handler| unsafe {
            let data = user_data_folder();
            let options = CoreWebView2EnvironmentOptions::default();
            options.set_additional_browser_arguments(BROWSER_ARGS.to_string());
            let options: ICoreWebView2EnvironmentOptions = options.into();
            CreateCoreWebView2EnvironmentWithOptions(PCWSTR::null(), PCWSTR(data.as_ptr()), &options, &handler)
                .map_err(webview2_com::Error::WindowsError)
        }),
        Box::new(move |error_code, environment| {
            error_code?;
            tx.send(environment.ok_or(wv::core::Error::from(E_POINTER))?).ok();
            Ok(())
        }),
    );
    rx.recv().ok()
}

fn create_controller(env: &ICoreWebView2Environment, hwnd: HWND) -> Option<ICoreWebView2Controller> {
    let env = env.clone();
    let (tx, rx) = mpsc::channel();
    let _ = CreateCoreWebView2ControllerCompletedHandler::wait_for_async_operation(
        Box::new(move |handler| unsafe { env.CreateCoreWebView2Controller(hwnd, &handler).map_err(webview2_com::Error::WindowsError) }),
        Box::new(move |error_code, controller| {
            error_code?;
            tx.send(controller.ok_or(wv::core::Error::from(E_POINTER))?).ok();
            Ok(())
        }),
    );
    rx.recv().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(s: &str) -> Cmd {
        Cmd::Page(s.to_string())
    }

    #[test]
    fn host_loop_exits_after_kill_and_stop() {
        let mut flow = HostLoop::default();
        assert!(!flow.should_exit());
        assert_eq!(flow.accept(page("kill")), Some("kill".into()));
        assert!(!flow.should_exit());
        assert_eq!(flow.accept(Cmd::Stop), None);
        assert!(flow.should_exit());
    }

    #[test]
    fn host_loop_cancels_stop_when_a_pane_opens_while_closing() {
        let mut flow = HostLoop::default();
        flow.accept(page("kill"));
        flow.accept(Cmd::Stop);
        assert!(flow.should_exit());
        // `start` di un pane riaperto mentre il thread stava chiudendo: lo stop si annulla.
        assert_eq!(flow.accept(page("start")), Some("start".into()));
        assert!(!flow.should_exit());
        // Uno stop successivo, senza altri comandi, fa uscire di nuovo.
        flow.accept(Cmd::Stop);
        assert!(flow.should_exit());
    }

    #[test]
    fn host_loop_only_exits_when_stop_is_last() {
        let mut flow = HostLoop::default();
        assert_eq!(flow.accept(page("start")), Some("start".into()));
        assert!(!flow.should_exit());
        assert_eq!(flow.accept(page("start")), Some("start".into()));
        flow.accept(Cmd::Stop);
        assert!(flow.should_exit());
    }

    #[test]
    fn ranges() {
        assert_eq!(parse_range("bytes=0-99", 1000), Some((0, 99)));
        assert_eq!(parse_range("bytes=900-", 1000), Some((900, 999)));
        assert_eq!(parse_range("bytes=-100", 1000), Some((900, 999)));
        assert_eq!(parse_range("bytes=990-2000", 1000), Some((990, 999)));
        assert_eq!(parse_range("bytes=1000-", 1000), None);
        assert_eq!(parse_range("", 1000), None);
    }

    #[test]
    fn serves_assets_with_isolation_headers_and_ranges() {
        let (st, h, body) = respond("https://unkernel.spritzer/dist/unkernel.wasm", "bytes=0-3", &[]);
        assert_eq!((st, body.as_slice()), (206, &b"\0asm"[..]));
        assert!(h.contains("Cross-Origin-Embedder-Policy: require-corp") && h.contains("Content-Range: bytes 0-3/"));
        let (st, h, _) = respond("https://unkernel.spritzer/index.html", "", &[]);
        assert!(st == 200 && h.starts_with("Content-Type: text/html"));
        assert_eq!(respond("https://unkernel.spritzer/fs/999/stat?p=/", "", &[]).0, 403);
        assert_eq!(respond("https://unkernel.spritzer/manca", "", &[]).0, 404);
    }
}
