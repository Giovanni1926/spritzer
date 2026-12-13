//! Sandbox Linux senza programmi esterni: [unkernel](https://github.com/pithings/unkernel) (un
//! kernel Linux compilato in WebAssembly che esegue Alpine aarch64) gira in un WebView2
//! nascosto, e l'output del suo terminale arriva al pane come quello di una ConPTY.
//!
//! - Un thread `spritzer-sandbox` con il suo message loop possiede una finestra invisibile e un
//!   WebView2 (profilo in `%LOCALAPPDATA%\spritzer\WebView2-sandbox`), creati alla prima sandbox.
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
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, LazyLock, Mutex};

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
use wv::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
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

static PANES: LazyLock<Mutex<HashMap<u32, Entry>>> = LazyLock::new(Mutex::default);
static CMD_TX: Mutex<Option<Sender<String>>> = Mutex::new(None);
static THREAD_ID: AtomicU32 = AtomicU32::new(0);
/// WebView2 non disponibile: le sandbox successive falliscono subito.
static FAILED: AtomicBool = AtomicBool::new(false);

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
        send(serde_json::json!({
            "t": "start", "id": key, "cols": spec.cols, "rows": spec.rows, "mem": spec.memory_mib,
            "cpus": spec.cpus, "mount": !spec.mount.is_empty(), "writable": spec.writable, "wisp": spec.wisp,
        }));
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
            _ => send(serde_json::json!({ "t": "in", "id": self.id, "d": B64.encode(bytes) })),
        }
        Ok(())
    }

    pub fn resize(&self, cols: u16, rows: u16) {
        send(serde_json::json!({ "t": "resize", "id": self.id, "cols": cols, "rows": rows }));
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        PANES.lock().unwrap().remove(&self.id);
        send(serde_json::json!({ "t": "kill", "id": self.id }));
    }
}

/// Manda un messaggio alla pagina host, avviando il thread alla prima chiamata.
fn send(msg: serde_json::Value) {
    let mut guard = CMD_TX.lock().unwrap();
    if guard.is_none() {
        let (tx, rx) = mpsc::channel();
        *guard = Some(tx);
        let _ = std::thread::Builder::new().name("spritzer-sandbox".into()).spawn(move || {
            run(rx);
            THREAD_ID.store(0, Ordering::SeqCst);
            *CMD_TX.lock().unwrap() = None;
        });
    }
    if let Some(tx) = guard.as_ref() {
        let _ = tx.send(msg.to_string());
    }
    drop(guard);
    let tid = THREAD_ID.load(Ordering::SeqCst);
    if tid != 0 {
        // SAFETY: messaggio di thread senza puntatori; se il thread non c'è più fallisce e basta.
        unsafe {
            let _ = PostThreadMessageW(tid, WM_APP, WPARAM(0), LPARAM(0));
        }
    }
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

fn run(rx: Receiver<String>) {
    // SAFETY: inizializzazione COM del thread, una volta sola.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    }
    THREAD_ID.store(unsafe { GetCurrentThreadId() }, Ordering::SeqCst);
    let Some((controller, webview)) = create() else {
        FAILED.store(true, Ordering::SeqCst);
        fail_all("WebView2 non disponibile (serve il runtime WebView2 di Microsoft Edge)");
        return;
    };
    let host = Rc::new(RefCell::new(Host { ready: false, queue: Vec::new() }));
    {
        let host = host.clone();
        let wv2 = webview.clone();
        let mut token = 0i64;
        // SAFETY: gestore registrato sul thread proprietario del WebView2.
        unsafe {
            let _ = webview.add_WebMessageReceived(
                &WebMessageReceivedEventHandler::create(Box::new(move |_w, args| {
                    if let Some(args) = args {
                        let mut s = PWSTR::null();
                        if args.TryGetWebMessageAsString(&mut s).is_ok() {
                            on_page_message(&take_pwstr(s), &host, &wv2);
                        }
                    }
                    Ok(())
                })),
                &mut token,
            );
        }
    }
    let url = CoTaskMemPWSTR::from(format!("{ORIGIN}/index.html").as_str());
    // SAFETY: stringa valida per la durata della chiamata.
    unsafe {
        let _ = webview.Navigate(*url.as_ref().as_pcwstr());
    }

    let mut msg = MSG::default();
    loop {
        while let Ok(m) = rx.try_recv() {
            let mut h = host.borrow_mut();
            if h.ready {
                post(&webview, &m);
            } else {
                h.queue.push(m);
            }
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
    unsafe {
        let _ = controller.Close();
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

/// Finestra invisibile, ambiente e controller WebView2, intercettazione dell'origine interna.
fn create() -> Option<(ICoreWebView2Controller, ICoreWebView2)> {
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
        let env = create_environment()?;
        let controller = create_controller(&env, hwnd)?;
        let _ = controller.SetIsVisible(true);
        let webview = controller.CoreWebView2().ok()?;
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
        let mut token = 0i64;
        let _ = webview.add_WebResourceRequested(
            &WebResourceRequestedEventHandler::create(Box::new(move |_w, args| {
                if let Some(args) = args {
                    let _ = serve(&env2, &args);
                }
                Ok(())
            })),
            &mut token,
        );
        Some((controller, webview))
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
