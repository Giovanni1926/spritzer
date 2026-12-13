//! GET HTTP(S) sincrona su WinHTTP, per scaricare risorse (es. immagini dell'anteprima Markdown).
//! Bloccante: da chiamare fuori dal thread UI. Nessuna dipendenza esterna oltre alla crate `windows`.

use std::ffi::c_void;

use windows::core::PCWSTR;
use windows::Win32::Networking::WinHttp::{
    WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest, WinHttpQueryDataAvailable,
    WinHttpQueryHeaders, WinHttpReadData, WinHttpReceiveResponse, WinHttpSendRequest,
    WinHttpSetTimeouts, WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_FLAG_SECURE,
    WINHTTP_OPEN_REQUEST_FLAGS, WINHTTP_QUERY_CONTENT_TYPE, WINHTTP_QUERY_FLAG_NUMBER,
    WINHTTP_QUERY_STATUS_CODE,
};

/// Risposta di una GET: corpo e `Content-Type` (vuoto se assente).
pub struct Response {
    pub body: Vec<u8>,
    pub content_type: String,
}

/// Handle WinHTTP chiuso automaticamente.
struct Handle(*mut c_void);

impl Handle {
    fn new(raw: *mut c_void, what: &str) -> Result<Handle, String> {
        if raw.is_null() {
            Err(format!("{what}: {}", windows::core::Error::from_thread().message()))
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

/// Valore testuale di un'intestazione (vuoto se assente).
fn header_text(request: *mut c_void, info: u32) -> String {
    let mut buf = [0u16; 512];
    let mut len = (buf.len() * 2) as u32;
    // SAFETY: buffer e lunghezza (in byte) coerenti.
    let ok = unsafe {
        WinHttpQueryHeaders(
            request,
            info,
            PCWSTR::null(),
            Some(buf.as_mut_ptr().cast()),
            &mut len,
            std::ptr::null_mut(),
        )
    };
    if ok.is_err() {
        return String::new();
    }
    String::from_utf16_lossy(&buf[..(len as usize / 2).min(buf.len())])
}

/// GET bloccante di `url` (http o https). Segue i redirect (comportamento predefinito di WinHTTP),
/// rifiuta risposte non 2xx con un errore leggibile ("HTTP 404" ecc.), interrompe se il corpo
/// supera `max_bytes`, timeout complessivi di `timeout_ms` (resolve/connect/send/receive).
/// Da chiamare fuori dal thread UI.
pub fn get(url: &str, max_bytes: usize, timeout_ms: u32) -> Result<Response, String> {
    let parts = split_url(url)?;
    let host = wide(parts.host);
    let path = wide(&parts.path);
    let agent = wide("spritzer");
    let verb = wide("GET");
    let timeout = timeout_ms.min(i32::MAX as u32) as i32;

    // SAFETY: tutte le stringhe wide sono terminate da NUL e vivono per tutta la funzione; gli
    // handle sono chiusi da `Handle::drop` in ordine inverso di creazione.
    unsafe {
        let session = Handle::new(
            WinHttpOpen(
                PCWSTR(agent.as_ptr()),
                WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
                PCWSTR::null(),
                PCWSTR::null(),
                0,
            ),
            "connessione non riuscita",
        )?;
        WinHttpSetTimeouts(session.0, timeout, timeout, timeout, timeout)
            .map_err(|e| format!("timeout non impostabile: {}", e.message()))?;
        let connect = Handle::new(
            WinHttpConnect(session.0, PCWSTR(host.as_ptr()), parts.port, 0),
            "connessione non riuscita",
        )?;
        let flags = if parts.secure {
            WINHTTP_FLAG_SECURE
        } else {
            WINHTTP_OPEN_REQUEST_FLAGS(0)
        };
        let request = Handle::new(
            WinHttpOpenRequest(
                connect.0,
                PCWSTR(verb.as_ptr()),
                PCWSTR(path.as_ptr()),
                PCWSTR::null(),
                PCWSTR::null(),
                std::ptr::null(),
                flags,
            ),
            "richiesta non riuscita",
        )?;
        WinHttpSendRequest(request.0, None, None, 0, 0, 0)
            .map_err(|e| format!("invio non riuscito: {}", e.message()))?;
        WinHttpReceiveResponse(request.0, std::ptr::null_mut())
            .map_err(|e| format!("nessuna risposta: {}", e.message()))?;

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
        .map_err(|e| format!("risposta non valida: {}", e.message()))?;
        if !(200..300).contains(&status) {
            return Err(format!("HTTP {status}"));
        }
        let content_type = header_text(request.0, WINHTTP_QUERY_CONTENT_TYPE);

        let mut body = Vec::new();
        loop {
            let mut avail = 0u32;
            WinHttpQueryDataAvailable(request.0, &mut avail)
                .map_err(|e| format!("lettura non riuscita: {}", e.message()))?;
            if avail == 0 {
                break;
            }
            if body.len() + avail as usize > max_bytes {
                return Err(format!("risposta troppo grande (oltre {max_bytes} byte)"));
            }
            let start = body.len();
            body.resize(start + avail as usize, 0);
            let mut read = 0u32;
            WinHttpReadData(request.0, body[start..].as_mut_ptr().cast(), avail, &mut read)
                .map_err(|e| format!("lettura non riuscita: {}", e.message()))?;
            body.truncate(start + read as usize);
            if read == 0 {
                break;
            }
        }
        Ok(Response { body, content_type })
    }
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
    fn split_rejects() {
        assert!(split_url("ftp://example.com/").is_err());
        assert!(split_url("file:///c:/a.png").is_err());
        assert!(split_url("https:///x").is_err());
        assert!(split_url("http://h:99999/").is_err());
    }
}
