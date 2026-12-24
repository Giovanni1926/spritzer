//! Richieste HTTP(S) sincrone su WinHTTP: [`send`] generica (API explorer: metodo, header,
//! corpo, header di risposta, qualunque codice di stato) e [`get`] per scaricare risorse (es.
//! immagini dell'anteprima Markdown) e [`download`] per i file grandi, a pezzi. Bloccanti: da
//! chiamare fuori dal thread UI. Nessuna dipendenza esterna oltre alla crate `windows`.

use std::ffi::c_void;
use std::time::Instant;

use windows::core::PCWSTR;
use windows::Win32::Networking::WinHttp::{
    WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest, WinHttpQueryDataAvailable,
    WinHttpQueryHeaders, WinHttpReadData, WinHttpReceiveResponse, WinHttpSendRequest, WinHttpSetOption,
    WinHttpSetTimeouts, WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_DECOMPRESSION_FLAG_DEFLATE,
    WINHTTP_DECOMPRESSION_FLAG_GZIP, WINHTTP_FLAG_SECURE, WINHTTP_OPEN_REQUEST_FLAGS,
    WINHTTP_OPTION_DECOMPRESSION, WINHTTP_OPTION_REDIRECT_POLICY, WINHTTP_OPTION_REDIRECT_POLICY_ALWAYS,
    WINHTTP_OPTION_REDIRECT_POLICY_NEVER, WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_RAW_HEADERS_CRLF,
    WINHTTP_QUERY_STATUS_CODE,
};

/// Risposta di una GET: corpo e `Content-Type` (vuoto se assente).
pub struct Response {
    pub body: Vec<u8>,
    pub content_type: String,
}

/// Richiesta generica.
#[derive(Clone, Debug)]
pub struct Call {
    pub method: String,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
    pub timeout_ms: u32,
    pub follow_redirects: bool,
    /// Oltre questi byte di corpo la lettura si ferma con un errore.
    pub max_bytes: usize,
}

/// Risposta generica (anche 4xx/5xx).
#[derive(Clone, Debug, Default)]
pub struct Reply {
    pub status: u32,
    /// Motivo della riga di stato (`OK`, `Not Found`…); vuoto con HTTP/2.
    pub reason: String,
    /// `HTTP/1.1`, `HTTP/2`…
    pub version: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
    pub elapsed_ms: u64,
}

impl Reply {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str())
    }
}

/// Handle WinHTTP chiuso automaticamente.
struct Handle(*mut c_void);

impl Handle {
    fn new(raw: *mut c_void, what: &'static str) -> Result<Handle, String> {
        if raw.is_null() {
            Err(err_text(what, &windows::core::Error::from_thread()))
        } else {
            Ok(Handle(raw))
        }
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: l'handle è valido e posseduto da questa struttura.
        unsafe {
            let _ = WinHttpCloseHandle(self.0);
        }
    }
}

/// Parti di un URL http(s).
#[derive(Debug, PartialEq)]
struct Parts<'a> {
    secure: bool,
    host: &'a str,
    port: u16,
    /// Percorso + query (sempre con `/` iniziale).
    path: String,
}

fn split_url(url: &str) -> Result<Parts<'_>, String> {
    let url = url.trim();
    let (secure, rest) = if let Some(r) = strip_scheme(url, "https://") {
        (true, r)
    } else if let Some(r) = strip_scheme(url, "http://") {
        (false, r)
    } else {
        return Err("URL non supportato (solo http e https)".into());
    };
    let rest = rest.split('#').next().unwrap_or("");
    let end = rest.find(['/', '?']).unwrap_or(rest.len());
    let (authority, tail) = rest.split_at(end);
    let authority = authority.rsplit('@').next().unwrap_or("");
    let default_port = if secure { 443 } else { 80 };
    let (host, port) = if let Some(v6) = authority.strip_prefix('[') {
        let (h, after) = v6.split_once(']').ok_or("URL non valido")?;
        let port = match after.strip_prefix(':') {
            Some(p) => p.parse().map_err(|_| "porta non valida")?,
            None if after.is_empty() => default_port,
            None => return Err("URL non valido".into()),
        };
        (h, port)
    } else if let Some((h, p)) = authority.rsplit_once(':') {
        (h, p.parse().map_err(|_| "porta non valida")?)
    } else {
        (authority, default_port)
    };
    if host.is_empty() {
        return Err("URL senza host".into());
    }
    let path = if tail.starts_with('/') {
        tail.to_string()
    } else {
        format!("/{tail}")
    };
    Ok(Parts { secure, host, port, path })
}

fn strip_scheme<'a>(url: &'a str, scheme: &str) -> Option<&'a str> {
    let head = url.get(..scheme.len())?;
    head.eq_ignore_ascii_case(scheme).then(|| &url[scheme.len()..])
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Messaggio leggibile (nella lingua dell'interfaccia) di un errore WinHTTP: i codici 12xxx non
/// hanno sempre un testo di sistema.
fn err_text(what: &'static str, e: &windows::core::Error) -> String {
    use crate::entity::i18n::tr;
    let code = (e.code().0 as u32) & 0xFFFF;
    let fixed = match code {
        12002 => Some("tempo scaduto"),
        12007 => Some("nome dell'host non risolto"),
        12029 => Some("connessione rifiutata o host non raggiungibile"),
        12030 => Some("connessione interrotta dal server"),
        12152 => Some("risposta del server non valida"),
        12156 => Some("redirect non riuscito"),
        12175 => Some("errore TLS/certificato"),
        12044 => Some("il server chiede un certificato client"),
        12037 | 12038 | 12045 | 12169 => Some("certificato del server non valido"),
        _ => None,
    };
    let msg = match fixed {
        Some(m) => tr(m).to_string(),
        None => {
            let m = e.message();
            if m.trim().is_empty() { format!("{code}") } else { m.trim().to_string() }
        }
    };
    format!("{}: {msg}", tr(what))
}

/// Header di risposta grezzi (`WINHTTP_QUERY_RAW_HEADERS_CRLF`): riga di stato + header.
fn raw_headers(request: *mut c_void) -> String {
    let mut len = 0u32;
    // SAFETY: prima chiamata senza buffer per sapere la lunghezza in byte (fallisce con
    // ERROR_INSUFFICIENT_BUFFER), poi con un buffer di quella lunghezza.
    unsafe {
        let _ = WinHttpQueryHeaders(request, WINHTTP_QUERY_RAW_HEADERS_CRLF, PCWSTR::null(), None, &mut len, std::ptr::null_mut());
        if len == 0 {
            return String::new();
        }
        let mut buf = vec![0u16; len as usize / 2 + 1];
        let mut blen = (buf.len() * 2) as u32;
        if WinHttpQueryHeaders(request, WINHTTP_QUERY_RAW_HEADERS_CRLF, PCWSTR::null(), Some(buf.as_mut_ptr().cast()), &mut blen, std::ptr::null_mut()).is_err() {
            return String::new();
        }
        String::from_utf16_lossy(&buf[..(blen as usize / 2).min(buf.len())])
    }
}

/// Riga di stato e header grezzi → (versione, motivo, header).
fn split_raw(raw: &str) -> (String, String, Vec<(String, String)>) {
    let mut lines = raw.split("\r\n");
    let status = lines.next().unwrap_or("");
    let mut parts = status.splitn(3, ' ');
    let version = parts.next().unwrap_or("").to_string();
    let _code = parts.next();
    let reason = parts.next().unwrap_or("").trim().to_string();
    let headers = lines
        .filter_map(|l| l.split_once(':'))
        .map(|(k, v)| (k.trim().to_string(), v.trim().to_string()))
        .filter(|(k, _)| !k.is_empty())
        .collect();
    (version, reason, headers)
}

/// Invia una richiesta e legge tutta la risposta (qualunque codice di stato). I redirect si
/// seguono solo con `follow_redirects`; i corpi gzip/deflate arrivano già decompressi.
/// Da chiamare fuori dal thread UI.
pub fn send(call: &Call) -> Result<Reply, String> {
    let mut body = Vec::new();
    let reply = exchange(call, &mut |_, chunk| {
        if body.len() + chunk.len() > call.max_bytes {
            return Err(format!("risposta troppo grande (oltre {} byte)", call.max_bytes));
        }
        body.extend_from_slice(chunk);
        Ok(())
    })?;
    Ok(Reply { body, ..reply })
}

/// Com'è finito uno scaricamento a pezzi ([`download`]) quando il server ha risposto.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Download {
    Done,
    /// Fermato da chi riceve i pezzi.
    Stopped,
    /// Codice di stato diverso da 2xx: nessun pezzo consegnato.
    Status(u32),
}

/// GET bloccante di un file grande, senza tenerlo in memoria: `chunk` riceve i byte man mano che
/// arrivano e con `false` ferma lo scaricamento. Segue i redirect; `timeout_ms` vale per ogni
/// attesa, non per tutto il file. `Err` se il server non risponde o la connessione cade. Da
/// chiamare fuori dal thread UI.
pub fn download(url: &str, timeout_ms: u32, chunk: &mut dyn FnMut(&[u8]) -> bool) -> Result<Download, String> {
    let call = Call { method: "GET".into(), url: url.into(), headers: Vec::new(), body: Vec::new(), timeout_ms, follow_redirects: true, max_bytes: 0 };
    let mut end = Download::Done;
    let sent = exchange(&call, &mut |status, bytes| {
        if !(200..300).contains(&status) {
            end = Download::Status(status);
        } else if !chunk(bytes) {
            end = Download::Stopped;
        }
        if end == Download::Done { Ok(()) } else { Err(String::new()) }
    });
    match sent {
        // Una risposta d'errore può non avere corpo.
        Ok(r) if !(200..300).contains(&r.status) => Ok(Download::Status(r.status)),
        Err(e) if end == Download::Done => Err(e),
        _ => Ok(end),
    }
}

/// Manda la richiesta e passa il corpo della risposta a `sink`, un pezzo alla volta con il codice
/// di stato; un errore di `sink` ferma la lettura. La risposta torna senza corpo.
fn exchange(call: &Call, sink: &mut dyn FnMut(u32, &[u8]) -> Result<(), String>) -> Result<Reply, String> {
    let started = Instant::now();
    let parts = split_url(&call.url)?;
    let host = wide(parts.host);
    let path = wide(&parts.path);
    // `User-Agent` scritto dall'utente diventa l'agente della sessione (niente doppioni).
    let agent_text = call.headers.iter().find(|(k, _)| k.eq_ignore_ascii_case("User-Agent")).map_or("spritzer", |(_, v)| v.as_str());
    let agent = wide(agent_text);
    let method = if call.method.trim().is_empty() { "GET".to_string() } else { call.method.trim().to_ascii_uppercase() };
    let verb = wide(&method);
    let timeout = call.timeout_ms.min(i32::MAX as u32) as i32;
    // `Content-Length` lo calcola WinHTTP; `User-Agent` è già quello della sessione.
    let mut head = String::new();
    for (k, v) in &call.headers {
        if k.eq_ignore_ascii_case("Content-Length") || k.eq_ignore_ascii_case("User-Agent") || k.trim().is_empty() {
            continue;
        }
        head.push_str(&format!("{}: {}\r\n", k.trim(), v.trim()));
    }
    let head_w: Vec<u16> = head.encode_utf16().collect();

    // SAFETY: tutte le stringhe wide sono terminate da NUL e vivono per tutta la funzione; gli
    // handle sono chiusi da `Handle::drop` in ordine inverso di creazione; header e corpo vivono
    // fino alla fine di `WinHttpSendRequest`.
    unsafe {
        let session = Handle::new(
            WinHttpOpen(PCWSTR(agent.as_ptr()), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, PCWSTR::null(), PCWSTR::null(), 0),
            "connessione non riuscita",
        )?;
        WinHttpSetTimeouts(session.0, timeout, timeout, timeout, timeout).map_err(|e| err_text("timeout non impostabile", &e))?;
        // Facoltativo (Windows 8.1+): senza, i corpi compressi resterebbero compressi.
        let decompress = (WINHTTP_DECOMPRESSION_FLAG_GZIP | WINHTTP_DECOMPRESSION_FLAG_DEFLATE).to_le_bytes();
        let _ = WinHttpSetOption(Some(session.0), WINHTTP_OPTION_DECOMPRESSION, Some(&decompress));
        let connect = Handle::new(WinHttpConnect(session.0, PCWSTR(host.as_ptr()), parts.port, 0), "connessione non riuscita")?;
        let flags = if parts.secure { WINHTTP_FLAG_SECURE } else { WINHTTP_OPEN_REQUEST_FLAGS(0) };
        let request = Handle::new(
            WinHttpOpenRequest(connect.0, PCWSTR(verb.as_ptr()), PCWSTR(path.as_ptr()), PCWSTR::null(), PCWSTR::null(), std::ptr::null(), flags),
            "richiesta non riuscita",
        )?;
        let policy = if call.follow_redirects { WINHTTP_OPTION_REDIRECT_POLICY_ALWAYS } else { WINHTTP_OPTION_REDIRECT_POLICY_NEVER }.to_le_bytes();
        let _ = WinHttpSetOption(Some(request.0), WINHTTP_OPTION_REDIRECT_POLICY, Some(&policy));
        let body_ptr = (!call.body.is_empty()).then(|| call.body.as_ptr().cast::<c_void>());
        let n = call.body.len() as u32;
        WinHttpSendRequest(request.0, (!head_w.is_empty()).then_some(&head_w[..]), body_ptr, n, n, 0).map_err(|e| err_text("invio non riuscito", &e))?;
        WinHttpReceiveResponse(request.0, std::ptr::null_mut()).map_err(|e| err_text("nessuna risposta", &e))?;

        let mut status = 0u32;
        let mut len = 4u32;
        WinHttpQueryHeaders(
            request.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            PCWSTR::null(),
            Some((&mut status as *mut u32).cast()),
            &mut len,
            std::ptr::null_mut(),
        )
        .map_err(|e| err_text("risposta non valida", &e))?;
        let (version, reason, headers) = split_raw(&raw_headers(request.0));

        let mut chunk = Vec::new();
        loop {
            let mut avail = 0u32;
            WinHttpQueryDataAvailable(request.0, &mut avail).map_err(|e| err_text("lettura non riuscita", &e))?;
            if avail == 0 {
                break;
            }
            chunk.resize(avail as usize, 0);
            let mut read = 0u32;
            WinHttpReadData(request.0, chunk.as_mut_ptr().cast(), avail, &mut read).map_err(|e| err_text("lettura non riuscita", &e))?;
            if read == 0 {
                break;
            }
            sink(status, &chunk[..read as usize])?;
        }
        Ok(Reply { status, reason, version, headers, body: Vec::new(), elapsed_ms: started.elapsed().as_millis() as u64 })
    }
}

/// GET bloccante di `url` (http o https). Segue i redirect, rifiuta risposte non 2xx con un
/// errore leggibile ("HTTP 404" ecc.), interrompe se il corpo supera `max_bytes`, timeout
/// complessivi di `timeout_ms` (resolve/connect/send/receive). Da chiamare fuori dal thread UI.
pub fn get(url: &str, max_bytes: usize, timeout_ms: u32) -> Result<Response, String> {
    let call = Call { method: "GET".into(), url: url.into(), headers: Vec::new(), body: Vec::new(), timeout_ms, follow_redirects: true, max_bytes };
    let r = send(&call)?;
    if !(200..300).contains(&r.status) {
        return Err(format!("HTTP {}", r.status));
    }
    let content_type = r.header("Content-Type").unwrap_or("").to_string();
    Ok(Response { body: r.body, content_type })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_https_default() {
        let p = split_url("https://example.com/a/b.png?x=1#frag").unwrap();
        assert_eq!(
            p,
            Parts { secure: true, host: "example.com", port: 443, path: "/a/b.png?x=1".into() }
        );
    }

    #[test]
    fn split_http_port_no_path() {
        let p = split_url("HTTP://localhost:8080").unwrap();
        assert_eq!(p, Parts { secure: false, host: "localhost", port: 8080, path: "/".into() });
    }

    #[test]
    fn split_query_without_path_and_userinfo() {
        let p = split_url("http://u:p@host?q=1").unwrap();
        assert_eq!(p.host, "host");
        assert_eq!(p.path, "/?q=1");
    }

    #[test]
    fn split_ipv6() {
        let p = split_url("http://[::1]:3000/x").unwrap();
        assert_eq!((p.host, p.port, p.path.as_str()), ("::1", 3000, "/x"));
    }

    #[test]
    fn raw_status_and_headers() {
        let (v, r, h) = split_raw("HTTP/1.1 404 Not Found\r\nContent-Type: text/plain\r\nX-A: b:c\r\n\r\n");
        assert_eq!((v.as_str(), r.as_str()), ("HTTP/1.1", "Not Found"));
        assert_eq!(h, vec![("Content-Type".to_string(), "text/plain".to_string()), ("X-A".into(), "b:c".into())]);
    }

    /// Server HTTP minimo su 127.0.0.1 che risponde 404 con l'eco della richiesta ricevuta.
    #[test]
    fn send_reads_status_headers_and_body_of_any_status() {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = std::thread::spawn(move || {
            let (mut sock, _) = listener.accept().unwrap();
            let mut req = Vec::new();
            let mut buf = [0u8; 4096];
            loop {
                let n = sock.read(&mut buf).unwrap();
                req.extend_from_slice(&buf[..n]);
                let text = String::from_utf8_lossy(&req).to_string();
                if let Some(end) = text.find("\r\n\r\n") {
                    let len = text.lines().find_map(|l| l.to_ascii_lowercase().strip_prefix("content-length:").map(|v| v.trim().parse::<usize>().unwrap())).unwrap_or(0);
                    if req.len() >= end + 4 + len || n == 0 {
                        break;
                    }
                }
            }
            let echo = String::from_utf8_lossy(&req).to_string();
            let resp = format!("HTTP/1.1 404 Not Found\r\nContent-Type: text/plain\r\nX-Echo: si\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{echo}", echo.len());
            sock.write_all(resp.as_bytes()).unwrap();
        });
        let call = Call {
            method: "post".into(),
            url: format!("http://127.0.0.1:{port}/x?y=1"),
            headers: vec![("X-Test".into(), "ok".into()), ("User-Agent".into(), "prova".into()), ("Content-Length".into(), "999".into())],
            body: b"ciao".to_vec(),
            timeout_ms: 10_000,
            follow_redirects: false,
            max_bytes: 1 << 20,
        };
        let r = send(&call).unwrap();
        server.join().unwrap();
        assert_eq!((r.status, r.reason.as_str(), r.version.as_str()), (404, "Not Found", "HTTP/1.1"));
        assert_eq!(r.header("x-echo"), Some("si"));
        let echo = String::from_utf8(r.body).unwrap();
        assert!(echo.starts_with("POST /x?y=1 HTTP/1.1\r\n"), "{echo}");
        assert!(echo.contains("X-Test: ok") && echo.contains("User-Agent: prova") && echo.contains("Content-Length: 4"), "{echo}");
        assert!(echo.ends_with("ciao"));
        assert!(get(&format!("http://127.0.0.1:{port}/"), 10, 2_000).is_err(), "server chiuso");
    }

    /// Server che risponde a ogni connessione con la risposta data, poi chiude.
    fn serve(responses: Vec<Vec<u8>>) -> u16 {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for response in responses {
                let (mut sock, _) = listener.accept().unwrap();
                let mut request = Vec::new();
                let mut buf = [0u8; 1024];
                while !request.windows(4).any(|w| w == b"\r\n\r\n") {
                    let n = sock.read(&mut buf).unwrap();
                    request.extend_from_slice(&buf[..n]);
                }
                let _ = sock.write_all(&response);
            }
        });
        port
    }

    #[test]
    fn download_delivers_chunks_and_reports_how_it_ended() {
        let body: Vec<u8> = (0..300_000u32).map(|i| i as u8).collect();
        let answer = |status: &str, len: usize, body: &[u8]| {
            let mut r = format!("HTTP/1.1 {status}\r\nContent-Length: {len}\r\nConnection: close\r\n\r\n").into_bytes();
            r.extend_from_slice(body);
            r
        };
        let port = serve(vec![
            answer("200 OK", body.len(), &body),
            answer("404 Not Found", 4, b"boh!"),
            answer("404 Not Found", 0, b""),
            answer("200 OK", body.len(), &body),
            answer("200 OK", body.len(), &body[..1000]),
        ]);
        let url = format!("http://127.0.0.1:{port}/f");
        let mut got = Vec::new();
        let mut keep = |b: &[u8]| {
            got.extend_from_slice(b);
            true
        };
        assert_eq!(download(&url, 5_000, &mut keep), Ok(Download::Done));
        assert_eq!(download(&url, 5_000, &mut keep), Ok(Download::Status(404)));
        assert_eq!(download(&url, 5_000, &mut keep), Ok(Download::Status(404)));
        assert!(got == body, "{} byte", got.len());
        let mut calls = 0;
        let stop = download(&url, 5_000, &mut |_| {
            calls += 1;
            false
        });
        assert_eq!((stop, calls), (Ok(Download::Stopped), 1));
        // Connessione caduta a metà: errore, oppure meno byte del dichiarato.
        let mut len = 0;
        let cut = download(&url, 5_000, &mut |b| {
            len += b.len();
            true
        });
        assert!(cut.is_err() || len < body.len(), "{cut:?} {len}");
        assert!(download(&url, 2_000, &mut |_| true).is_err(), "server chiuso");
    }

    #[test]
    fn split_rejects() {
        assert!(split_url("ftp://example.com/").is_err());
        assert!(split_url("file:///c:/a.png").is_err());
        assert!(split_url("https:///x").is_err());
        assert!(split_url("http://h:99999/").is_err());
    }
}
