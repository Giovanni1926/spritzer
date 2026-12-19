//! Strumenti MCP del browser di debug: aprire pagine, leggerle, cliccare, scrivere, fare
//! screenshot, eseguire JavaScript, leggere errori e note e segnare le note come risolte.
//!
//! Ogni strumento gira su un thread del server MCP (src/boundary/cli/mcp.rs) e aspetta il risultato; il lavoro
//! vero avviene sul thread del browser tramite `Command::Run`, perché gli oggetti WebView2 vivono
//! lì. Click e tasti passano dal DevTools Protocol (`Input.dispatchMouseEvent` / `KeyEvent`):
//! sono input reali per la pagina (eventi `isTrusted`), non eventi JavaScript sintetici. Per
//! trovare gli elementi si usa `window.__spritzer` di overlay.js (istantanea con riferimenti
//! `[eN]`, ricerca per selettore o testo, descrizioni leggibili).

use std::sync::Mutex;
use std::sync::mpsc::{self, Sender};
use std::time::Duration;

use serde_json::{Value, json};
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::{CallDevToolsProtocolMethodCompletedHandler, CoTaskMemPWSTR};

use super::{
    Browser, CONSOLE_ERRORS, Command, LOADING, notify, save_shot, start_or_send, status_text,
};

/// Contenuti MCP (`{"type":"text"}` / `{"type":"image"}`) o messaggio d'errore.
pub type ToolResult = Result<Vec<Value>, String>;

/// In attesa della fine di una navigazione: (riuscita, codice d'errore WebView2).
static NAV_WAITERS: Mutex<Vec<Sender<(bool, i32)>>> = Mutex::new(Vec::new());

/// Chiamato dal gestore di NavigationCompleted (non per la nostra pagina d'errore).
pub(super) fn navigation_finished(ok: bool, status: i32) {
    for w in NAV_WAITERS.lock().unwrap().drain(..) {
        let _ = w.send((ok, status));
    }
}

pub fn text(s: impl Into<String>) -> Value {
    json!({ "type": "text", "text": s.into() })
}

fn arg_str(args: &Value, k: &str) -> String {
    args.get(k).and_then(Value::as_str).unwrap_or_default().trim().to_string()
}

fn arg_bool(args: &Value, k: &str, default: bool) -> bool {
    args.get(k).and_then(Value::as_bool).unwrap_or(default)
}

/// URL su cui riaprire il browser quando uno strumento MCP lavora sulla pagina: l'ultimo
/// indirizzo visitato in questa sessione dell'app, oppure about:blank se non ce n'è uno.
fn reopen_url() -> String {
    super::last_address_or_blank()
}

/// true se la riapertura su `url` deve aspettare la fine del caricamento (about:blank è già
/// pronta e resta il comportamento di prima).
fn waits_for_load(url: &str) -> bool {
    url != "about:blank"
}

/// Se il browser non c'è (mai aperto o chiuso) lo avvia sull'ultimo indirizzo visitato e
/// aspetta che la pagina si carichi; se è già in vita non fa nulla.
fn ensure_browser() -> Result<(), String> {
    let url = reopen_url();
    let wait = waits_for_load(&url);
    let (nav_tx, nav_rx) = mpsc::channel();
    let started = super::start_or_send_with(&url, None, false, move || {
        if wait {
            NAV_WAITERS.lock().unwrap().push(nav_tx);
        }
    });
    if !started || !wait {
        return Ok(());
    }
    match nav_rx.recv_timeout(Duration::from_secs(30)) {
        Ok((true, _)) => Ok(()),
        Ok((false, status)) => {
            let reason = status_text(COREWEBVIEW2_WEB_ERROR_STATUS(status)).unwrap_or("errore di navigazione");
            Err(format!(
                "riapertura di {url}: la pagina non si è caricata ({reason}, codice {status}). Se è un server di sviluppo, controlla che sia avviato e su quale porta ascolta."
            ))
        }
        Err(_) => Err(format!("riapertura di {url}: la navigazione non è terminata entro 30 s.")),
    }
}

/// Esegue `cmd` sul thread del browser, avviandolo sull'ultimo indirizzo visitato (o
/// about:blank) se non c'è o è stato chiuso e aspettando il caricamento: il comando va al
/// browser in vita o a quello appena avviato, mai perso fra i due.
fn run_ensuring_browser(cmd: Command) -> Result<(), String> {
    ensure_browser()?;
    if super::send(cmd) {
        Ok(())
    } else {
        Err("il browser è stato chiuso".into())
    }
}

/// Esegue `f` sul thread del browser e aspetta che chiami `done` (al massimo `timeout`).
fn on_browser<F>(timeout: Duration, f: F) -> Result<Value, String>
where
    F: FnOnce(&mut Browser, Sender<Result<Value, String>>) + Send + 'static,
{
    let (tx, rx) = mpsc::channel();
    run_ensuring_browser(Command::Run(Box::new(move |b: &mut Browser| f(b, tx))))?;
    rx.recv_timeout(timeout).map_err(|_| "il browser non ha risposto in tempo".to_string())?
}

/// Chiamata al DevTools Protocol; `cb` riceve il risultato JSON.
fn cdp(webview: &ICoreWebView2, method: &str, params: Value, cb: impl FnOnce(Result<Value, String>) + 'static) {
    let m = method.to_string();
    let handler = CallDevToolsProtocolMethodCompletedHandler::create(Box::new(move |ec, json| {
        let r = match ec {
            Ok(()) => serde_json::from_str::<Value>(&json).map_err(|e| e.to_string()),
            Err(e) => Err(format!("{m}: {} {json}", e.message())),
        };
        cb(r);
        Ok(())
    }));
    let params = params.to_string();
    unsafe {
        let method = CoTaskMemPWSTR::from(method);
        let params = CoTaskMemPWSTR::from(params.as_str());
        let _ = webview.CallDevToolsProtocolMethod(*method.as_ref().as_pcwstr(), *params.as_ref().as_pcwstr(), &handler);
    }
}

/// Valuta un'espressione JavaScript nella pagina (aspettando le Promise) e ne restituisce il valore.
fn eval_on(webview: &ICoreWebView2, expr: &str, cb: impl FnOnce(Result<Value, String>) + 'static) {
    let params = json!({ "expression": expr, "awaitPromise": true, "returnByValue": true, "userGesture": true });
    cdp(webview, "Runtime.evaluate", params, move |r| {
        cb(r.and_then(|v| {
            if let Some(ex) = v.get("exceptionDetails") {
                let msg = ex
                    .pointer("/exception/description")
                    .and_then(Value::as_str)
                    .or_else(|| ex.get("text").and_then(Value::as_str))
                    .unwrap_or("eccezione JavaScript");
                return Err(msg.to_string());
            }
            Ok(v.pointer("/result/value").cloned().unwrap_or(Value::Null))
        }))
    });
}

/// `eval_on` dal thread dello strumento.
fn eval(expr: &str, timeout: Duration) -> Result<Value, String> {
    let expr = expr.to_string();
    on_browser(timeout, move |b, done| {
        eval_on(&b.webview, &expr, move |r| {
            let _ = done.send(r);
        })
    })
}

fn js_str(s: &str) -> String {
    serde_json::to_string(s).unwrap_or_else(|_| "\"\"".into())
}

const NEED_OVERLAY: &str = "la pagina non ha ancora caricato l'aiuto di spritzer (pagina vuota o in caricamento): apri una pagina con browser_open";

fn overlay_call(expr: &str, timeout: Duration) -> Result<Value, String> {
    let guarded = format!("(window.__spritzer ? ({expr}) : '__no_overlay__')");
    let v = eval(&guarded, timeout)?;
    if v.as_str() == Some("__no_overlay__") {
        return Err(NEED_OVERLAY.into());
    }
    Ok(v)
}

/// Aspetta la fine della navigazione in corso, se ce n'è una.
fn settle(max: Duration) {
    std::thread::sleep(Duration::from_millis(350));
    let step = Duration::from_millis(100);
    let mut waited = Duration::ZERO;
    while LOADING.load(std::sync::atomic::Ordering::SeqCst) && waited < max {
        std::thread::sleep(step);
        waited += step;
    }
}

fn snapshot_text(with_text: bool) -> Result<String, String> {
    let v = overlay_call(&format!("window.__spritzer.snapshot({with_text})"), Duration::from_secs(10))?;
    Ok(v.as_str().unwrap_or_default().to_string())
}

/// Naviga (o torna indietro / ricarica) e aspetta la fine, poi restituisce l'istantanea.
/// Se il browser non è ancora partito e `first_url` è dato, lo avvia direttamente su quell'URL
/// (avviarlo su about:blank e poi navigare farebbe scattare l'attesa sulla pagina vuota).
fn navigate_and_wait(what: &str, first_url: Option<String>, f: impl FnOnce(&mut Browser) + Send + 'static) -> ToolResult {
    let cmd = Command::Run(Box::new(f));
    let rx = match first_url {
        // Avviato apposta su `url`: la navigazione iniziale è già quella attesa, `f` non serve.
        Some(url) => {
            let (tx, rx) = mpsc::channel();
            NAV_WAITERS.lock().unwrap().push(tx);
            start_or_send(&url, Some(cmd), false);
            rx
        }
        None => {
            // Se chiuso lo riapre sull'ultimo indirizzo e aspetta il caricamento; poi manda `f`
            // (indietro/ricarica) e aspetta la navigazione che provoca.
            ensure_browser()?;
            let (tx, rx) = mpsc::channel();
            NAV_WAITERS.lock().unwrap().push(tx);
            if !super::send(cmd) {
                return Err("il browser è stato chiuso".into());
            }
            rx
        }
    };
    match rx.recv_timeout(Duration::from_secs(30)) {
        Ok((true, _)) => {}
        Ok((false, status)) => {
            let reason = status_text(COREWEBVIEW2_WEB_ERROR_STATUS(status)).unwrap_or("errore di navigazione");
            return Err(format!(
                "{what}: la pagina non si è caricata ({reason}, codice {status}). Se è un server di sviluppo, controlla che sia avviato e su quale porta ascolta."
            ));
        }
        Err(_) => return Ok(vec![text(format!("{what}: la navigazione non è terminata entro 30 s."))]),
    }
    std::thread::sleep(Duration::from_millis(150));
    let snap = snapshot_text(false).unwrap_or_else(|e| e);
    Ok(vec![text(snap)])
}

// ---------- strumenti ----------

pub fn open_url(args: &Value) -> ToolResult {
    let url = arg_str(args, "url");
    if url.is_empty() {
        return Err("manca `url`".into());
    }
    let target = super::normalize_url(&url);
    navigate_and_wait(&format!("Apertura di {target}"), Some(target.clone()), move |b| b.command(Command::Navigate(target)))
}

pub fn back() -> ToolResult {
    // Senza cronologia GoBack non naviga e l'attesa scadrebbe: lo si dice subito.
    let can = on_browser(Duration::from_secs(5), |b, done| {
        let mut v = webview2_windows::core::BOOL(0);
        unsafe {
            let _ = b.webview.CanGoBack(&mut v);
        }
        let _ = done.send(Ok(Value::Bool(v.as_bool())));
    })?;
    if can != Value::Bool(true) {
        return Err("nessuna pagina precedente nella cronologia".into());
    }
    navigate_and_wait("Indietro", None, |b| unsafe {
        let _ = b.webview.GoBack();
    })
}

pub fn reload() -> ToolResult {
    navigate_and_wait("Ricarica", None, |b| {
        // `Browser::reload` ferma il caricamento se ce n'è uno in corso: qui si vuole ricaricare.
        b.loading = false;
        b.reload();
    })
}

pub fn snapshot(args: &Value) -> ToolResult {
    Ok(vec![text(snapshot_text(arg_bool(args, "text", false))?)])
}

fn locate(target: &str, focus_clear: Option<bool>) -> Result<Value, String> {
    let expr = match focus_clear {
        Some(clear) => format!("window.__spritzer.focusFor({}, {clear})", js_str(target)),
        None => format!("window.__spritzer.locate({})", js_str(target)),
    };
    let info = overlay_call(&expr, Duration::from_secs(10))?;
    if !info.get("found").and_then(Value::as_bool).unwrap_or(false) {
        return Err(format!(
            "elemento non trovato: «{target}». Usa un riferimento [eN] dell'ultima istantanea (browser_snapshot), un selettore CSS o il testo visibile dell'elemento."
        ));
    }
    Ok(info)
}

fn describe(info: &Value) -> String {
    let label = info.get("label").and_then(Value::as_str).unwrap_or("elemento");
    match info.get("context").and_then(Value::as_str) {
        Some(c) if !c.is_empty() => format!("{label} ({c})"),
        _ => label.to_string(),
    }
}

pub fn click(args: &Value) -> ToolResult {
    let target = arg_str(args, "target");
    if target.is_empty() {
        return Err("manca `target`".into());
    }
    let info = locate(&target, None)?;
    let (x, y) = (info["x"].as_f64().unwrap_or(0.0), info["y"].as_f64().unwrap_or(0.0));
    let double = arg_bool(args, "double", false);
    let button = match arg_str(args, "button").as_str() {
        "right" | "destro" => "right",
        "middle" | "centrale" => "middle",
        _ => "left",
    };
    on_browser(Duration::from_secs(10), move |b, done| {
        let wv = b.webview.clone();
        let mut events = vec![json!({ "type": "mouseMoved", "x": x, "y": y })];
        for n in 1..=(if double { 2 } else { 1 }) {
            events.push(json!({ "type": "mousePressed", "x": x, "y": y, "button": button, "buttons": 1, "clickCount": n }));
            events.push(json!({ "type": "mouseReleased", "x": x, "y": y, "button": button, "buttons": 0, "clickCount": n }));
        }
        dispatch_chain(wv, "Input.dispatchMouseEvent", events, done);
    })?;
    settle(Duration::from_secs(10));
    let after = snapshot_text(false).unwrap_or_default();
    Ok(vec![text(format!("Cliccato: {}\n\n{after}", describe(&info)))])
}

/// Invia una sequenza di eventi DevTools uno dopo l'altro, poi chiama `done`.
fn dispatch_chain(wv: ICoreWebView2, method: &'static str, mut events: Vec<Value>, done: Sender<Result<Value, String>>) {
    if events.is_empty() {
        let _ = done.send(Ok(Value::Null));
        return;
    }
    let first = events.remove(0);
    let wv2 = wv.clone();
    cdp(&wv, method, first, move |r| match r {
        Ok(_) => dispatch_chain(wv2, method, events, done),
        Err(e) => {
            let _ = done.send(Err(e));
        }
    });
}

pub fn type_text(args: &Value) -> ToolResult {
    let target = arg_str(args, "target");
    let value = args.get("text").and_then(Value::as_str).unwrap_or_default().to_string();
    let clear = arg_bool(args, "clear", true);
    let submit = arg_bool(args, "submit", false);
    let mut what = String::from("elemento con il focus");
    if !target.is_empty() {
        what = describe(&locate(&target, Some(false))?);
    }
    let mut events: Vec<(&'static str, Value)> = Vec::new();
    if clear {
        // Seleziona tutto con il comando dell'editor: il testo inserito sostituisce la selezione
        // (input reale, quindi anche i campi controllati da React restano coerenti).
        events.push(("Input.dispatchKeyEvent", json!({ "type": "rawKeyDown", "key": "a", "code": "KeyA", "windowsVirtualKeyCode": 65, "modifiers": 2, "commands": ["selectAll"] })));
        events.push(("Input.dispatchKeyEvent", json!({ "type": "keyUp", "key": "a", "code": "KeyA", "windowsVirtualKeyCode": 65, "modifiers": 2 })));
        if value.is_empty() {
            for e in key_events("Backspace")? {
                events.push(("Input.dispatchKeyEvent", e));
            }
        }
    }
    if !value.is_empty() {
        events.push(("Input.insertText", json!({ "text": value })));
    }
    if submit {
        for e in key_events("Enter")? {
            events.push(("Input.dispatchKeyEvent", e));
        }
    }
    on_browser(Duration::from_secs(10), move |b, done| run_mixed(b.webview.clone(), events, done))?;
    if submit {
        settle(Duration::from_secs(10));
    }
    let mut msg = format!("Scritto «{value}» in {what}");
    if submit {
        msg.push_str(" e premuto Invio");
    }
    Ok(vec![text(msg)])
}

fn run_mixed(wv: ICoreWebView2, mut events: Vec<(&'static str, Value)>, done: Sender<Result<Value, String>>) {
    if events.is_empty() {
        let _ = done.send(Ok(Value::Null));
        return;
    }
    let (method, params) = events.remove(0);
    let wv2 = wv.clone();
    cdp(&wv, method, params, move |r| match r {
        Ok(_) => run_mixed(wv2, events, done),
        Err(e) => {
            let _ = done.send(Err(e));
        }
    });
}

/// Tasto (con modificatori: `Control+A`, `Shift+Tab`) → eventi keyDown/keyUp del DevTools Protocol.
pub fn key_events(spec: &str) -> Result<Vec<Value>, String> {
    let parts: Vec<&str> = spec.split('+').map(str::trim).filter(|p| !p.is_empty()).collect();
    let Some((key, mods)) = parts.split_last() else { return Err("manca il tasto".into()) };
    let mut modifiers = 0;
    for m in mods {
        modifiers |= match m.to_ascii_lowercase().as_str() {
            "alt" => 1,
            "ctrl" | "control" => 2,
            "meta" | "win" | "cmd" => 4,
            "shift" => 8,
            other => return Err(format!("modificatore sconosciuto: {other}")),
        };
    }
    let named: &[(&str, &str, i64, &str)] = &[
        ("enter", "Enter", 13, "\r"),
        ("tab", "Tab", 9, ""),
        ("escape", "Escape", 27, ""),
        ("esc", "Escape", 27, ""),
        ("backspace", "Backspace", 8, ""),
        ("delete", "Delete", 46, ""),
        ("arrowleft", "ArrowLeft", 37, ""),
        ("arrowup", "ArrowUp", 38, ""),
        ("arrowright", "ArrowRight", 39, ""),
        ("arrowdown", "ArrowDown", 40, ""),
        ("home", "Home", 36, ""),
        ("end", "End", 35, ""),
        ("pageup", "PageUp", 33, ""),
        ("pagedown", "PageDown", 34, ""),
        ("space", " ", 32, " "),
    ];
    let lower = key.to_ascii_lowercase();
    let (key_name, code, vk, txt) = if let Some((_, k, vk, t)) = named.iter().find(|(n, ..)| *n == lower) {
        let code = if *k == " " { "Space".to_string() } else { k.to_string() };
        (k.to_string(), code, *vk, t.to_string())
    } else if let Some(n) = lower.strip_prefix('f').and_then(|n| n.parse::<i64>().ok()).filter(|n| (1..=12).contains(n)) {
        (format!("F{n}"), format!("F{n}"), 111 + n, String::new())
    } else if key.chars().count() == 1 {
        let c = key.chars().next().unwrap();
        let up = c.to_ascii_uppercase();
        let (code, vk) = if c.is_ascii_alphabetic() {
            (format!("Key{up}"), up as i64)
        } else if c.is_ascii_digit() {
            (format!("Digit{c}"), c as i64)
        } else {
            (String::new(), 0)
        };
        (c.to_string(), code, vk, c.to_string())
    } else {
        return Err(format!("tasto sconosciuto: {key} (esempi: Enter, Tab, Escape, ArrowDown, F5, a, Control+A)"));
    };
    // Con Ctrl/Alt/Meta il tasto è una scorciatoia: niente testo inserito.
    let text = if modifiers & 0b111 != 0 { String::new() } else { txt };
    let mut down = json!({ "type": if text.is_empty() { "rawKeyDown" } else { "keyDown" }, "key": key_name, "code": code, "windowsVirtualKeyCode": vk, "modifiers": modifiers });
    if !text.is_empty() {
        down["text"] = json!(text);
        down["unmodifiedText"] = json!(text);
    }
    let up = json!({ "type": "keyUp", "key": key_name, "code": code, "windowsVirtualKeyCode": vk, "modifiers": modifiers });
    Ok(vec![down, up])
}

pub fn press_key(args: &Value) -> ToolResult {
    let key = arg_str(args, "key");
    let events = key_events(&key)?;
    on_browser(Duration::from_secs(10), move |b, done| dispatch_chain(b.webview.clone(), "Input.dispatchKeyEvent", events, done))?;
    settle(Duration::from_secs(5));
    Ok(vec![text(format!("Premuto {key}"))])
}

pub fn screenshot(args: &Value) -> ToolResult {
    let target = arg_str(args, "target");
    let full = arg_bool(args, "full_page", false);
    let mut params = json!({ "format": "png", "captureBeyondViewport": full });
    let mut what = String::from(if full { "pagina intera" } else { "parte visibile della pagina" });
    if !target.is_empty() {
        // Stesso ordine di risoluzione di `locate`: riferimento [eN], selettore CSS, poi il punto
        // trovato (per la ricerca per testo).
        let t = js_str(&target);
        let expr = format!(
            "(function(){{var i=window.__spritzer.locate({t});if(!i.found)return i;var el=null;var m=/^\\[?(e\\d+)\\]?$/.exec({t}.trim());if(m)el=document.querySelector('[data-spritzer-ref=\"'+m[1]+'\"]');if(!el){{try{{el=document.querySelector({t});}}catch(x){{}}}}if(!el)el=document.elementFromPoint(i.x,i.y);var r=el.getBoundingClientRect();i.clip={{x:r.left+scrollX,y:r.top+scrollY,width:Math.max(1,r.width),height:Math.max(1,r.height),scale:1}};return i;}})()"
        );
        let info = overlay_call(&expr, Duration::from_secs(10))?;
        if !info.get("found").and_then(Value::as_bool).unwrap_or(false) {
            return Err(format!("elemento non trovato: «{target}»"));
        }
        params["clip"] = info["clip"].clone();
        params["captureBeyondViewport"] = json!(true);
        what = describe(&info);
    }
    let v = on_browser(Duration::from_secs(20), move |b, done| {
        cdp(&b.webview, "Page.captureScreenshot", params, move |r| {
            let _ = done.send(r);
        })
    })?;
    let data = v.get("data").and_then(Value::as_str).unwrap_or_default().to_string();
    if data.is_empty() {
        return Err("screenshot vuoto".into());
    }
    let path = save_shot(&super::base64_decode(&data), "mcp").unwrap_or_default();
    Ok(vec![
        json!({ "type": "image", "data": data, "mimeType": "image/png" }),
        text(format!("Screenshot di: {what}. Salvato in {path}")),
    ])
}

pub fn evaluate(args: &Value) -> ToolResult {
    let expr = args.get("expression").and_then(Value::as_str).unwrap_or_default();
    if expr.trim().is_empty() {
        return Err("manca `expression`".into());
    }
    let v = eval(expr, Duration::from_secs(30))?;
    let out = match &v {
        Value::String(s) => s.clone(),
        other => serde_json::to_string_pretty(other).unwrap_or_default(),
    };
    Ok(vec![text(if out.is_empty() { "(nessun valore)".to_string() } else { out })])
}

pub fn wait_for(args: &Value) -> ToolResult {
    let txt = arg_str(args, "text");
    let sel = arg_str(args, "selector");
    let ms = args.get("timeout_ms").and_then(Value::as_u64).unwrap_or(10_000).clamp(100, 60_000);
    if txt.is_empty() && sel.is_empty() {
        std::thread::sleep(Duration::from_millis(ms));
        return Ok(vec![text(format!("Atteso {ms} ms"))]);
    }
    let expr = format!(
        "window.__spritzer.waitFor({}, {}, {ms})",
        if txt.is_empty() { "null".into() } else { js_str(&txt) },
        if sel.is_empty() { "null".into() } else { js_str(&sel) }
    );
    let v = overlay_call(&expr, Duration::from_millis(ms + 5_000))?;
    if v.get("ok").and_then(Value::as_bool).unwrap_or(false) {
        Ok(vec![text("Trovato.")])
    } else {
        Err(format!("non comparso entro {ms} ms"))
    }
}

pub fn console(args: &Value) -> ToolResult {
    ensure_browser()?;
    let list = CONSOLE_ERRORS.lock().unwrap().clone();
    if arg_bool(args, "clear", false) {
        CONSOLE_ERRORS.lock().unwrap().clear();
        notify();
    }
    if list.is_empty() {
        return Ok(vec![text("Nessun errore di console o di rete.")]);
    }
    Ok(vec![text(format!("{} errori:\n{}", list.len(), list.join("\n")))])
}

pub fn notes(args: &Value) -> ToolResult {
    let md = super::all_notes_markdown(arg_bool(args, "include_resolved", false));
    Ok(vec![text(if md.trim().is_empty() { "Nessuna nota aperta.".to_string() } else { md })])
}

pub fn resolve(args: &Value) -> ToolResult {
    let id = arg_str(args, "id");
    let solution = arg_str(args, "solution");
    if id.is_empty() || solution.is_empty() {
        return Err("servono `id` e `solution` (una frase che spiega cosa hai cambiato)".into());
    }
    Ok(vec![text(super::resolve_note(&id, &solution)?)])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_map_to_devtools_events() {
        let e = key_events("Enter").unwrap();
        assert_eq!(e[0]["windowsVirtualKeyCode"], 13);
        assert_eq!(e[0]["text"], "\r");
        assert_eq!(e[1]["type"], "keyUp");
        let e = key_events("Control+a").unwrap();
        assert_eq!(e[0]["modifiers"], 2);
        assert_eq!(e[0]["type"], "rawKeyDown");
        assert!(e[0].get("text").is_none());
        assert_eq!(key_events("F5").unwrap()[0]["windowsVirtualKeyCode"], 116);
        assert!(key_events("Ctrl+Nope").is_err());
    }

    #[test]
    fn page_tools_reopen_on_last_address_with_blank_fallback() {
        super::super::set_last_address_for_test("http://localhost:5173/app");
        assert_eq!(reopen_url(), "http://localhost:5173/app");
        assert!(waits_for_load(&reopen_url()));
        super::super::set_last_address_for_test("");
        assert_eq!(reopen_url(), "about:blank");
        assert!(!waits_for_load(&reopen_url()));
    }
}
