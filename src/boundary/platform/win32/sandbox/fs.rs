//! File system in sola lettura della cartella del pane, montato su `/work` nella sandbox. La
//! pagina host lo interroga con richieste `/fs/<id>/<op>?p=<percorso>` (host.js, `HostFs`):
//! `stat` e `list` rispondono in JSON nel formato `FsAttr` / `FsDirEntry[]` di unkernel, `read`
//! con i byte (`o` = posizione, `n` = quanti).
//!
//! Il percorso non esce mai dalla cartella: niente `..`, e dopo aver risolto collegamenti e
//! junction deve stare ancora sotto la radice.

use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

/// Al più questi byte per `read` (il guest legge a blocchi, di solito 128 KiB).
const MAX_READ: u64 = 4 << 20;

/// Risposta: stato HTTP, tipo MIME e corpo.
pub type Reply = (u16, &'static str, Vec<u8>);

/// Esegue `op` con i parametri della query (`p`, `o`, `n`) sotto `root`.
pub fn handle(root: &Path, op: &str, query: &str) -> Reply {
    let param = |k: &str| query.split('&').find_map(|kv| kv.split_once('=').filter(|(a, _)| *a == k).map(|(_, v)| percent_decode(v)));
    let Some(path) = resolve(root, &param("p").unwrap_or_default()) else {
        return (404, "text/plain", Vec::new());
    };
    let json = |v: serde_json::Value| (200, "application/json", v.to_string().into_bytes());
    match op {
        "stat" => match std::fs::metadata(&path) {
            Ok(m) => json(attr(&path, &m)),
            Err(_) => (404, "text/plain", Vec::new()),
        },
        "list" => {
            let Ok(rd) = std::fs::read_dir(&path) else { return (404, "text/plain", Vec::new()) };
            let entries: Vec<serde_json::Value> = rd
                .flatten()
                .filter_map(|e| {
                    let name = e.file_name().to_string_lossy().into_owned();
                    let m = std::fs::metadata(e.path()).ok()?;
                    Some(serde_json::json!({ "name": name, "type": if m.is_dir() { "dir" } else { "file" } }))
                })
                .collect();
            json(serde_json::Value::Array(entries))
        }
        "read" => {
            let offset = param("o").and_then(|v| v.parse().ok()).unwrap_or(0u64);
            let len = param("n").and_then(|v| v.parse().ok()).unwrap_or(0u64).min(MAX_READ);
            let Ok(mut f) = std::fs::File::open(&path) else { return (404, "text/plain", Vec::new()) };
            let mut buf = Vec::with_capacity(len as usize);
            if f.seek(SeekFrom::Start(offset)).is_err() || f.take(len).read_to_end(&mut buf).is_err() {
                return (500, "text/plain", Vec::new());
            }
            (200, "application/octet-stream", buf)
        }
        _ => (404, "text/plain", Vec::new()),
    }
}

/// Attributi nel formato `FsAttr`: tipo, dimensione, permessi, date in ms.
fn attr(path: &Path, m: &std::fs::Metadata) -> serde_json::Value {
    let ms = |t: std::io::Result<std::time::SystemTime>| {
        t.ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0.0, |d| d.as_secs_f64() * 1000.0)
    };
    let mode = if m.is_dir() {
        0o755
    } else if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("sh")) {
        0o755
    } else {
        0o644
    };
    serde_json::json!({
        "type": if m.is_dir() { "dir" } else { "file" },
        "size": if m.is_dir() { 0 } else { m.len() },
        "mode": mode,
        "mtimeMs": ms(m.modified()),
        "atimeMs": ms(m.accessed()),
        "ctimeMs": ms(m.created()),
    })
}

/// Percorso del guest (`/a/b`, relativo alla radice del mount) → percorso Windows sotto `root`.
/// `None` se contiene `..` o se, risolti collegamenti e junction, esce da `root`.
pub fn resolve(root: &Path, guest: &str) -> Option<PathBuf> {
    let mut p = root.to_path_buf();
    for part in guest.split('/').filter(|s| !s.is_empty() && *s != ".") {
        if part == ".." || part.contains(['\\', ':']) {
            return None;
        }
        p.push(part);
    }
    let real = std::fs::canonicalize(&p).ok()?;
    let base = std::fs::canonicalize(root).ok()?;
    real.starts_with(&base).then_some(real)
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'%' if i + 2 < b.len() => {
                match u8::from_str_radix(std::str::from_utf8(&b[i + 1..i + 3]).unwrap_or("zz"), 16) {
                    Ok(v) => {
                        out.push(v);
                        i += 3;
                        continue;
                    }
                    Err(_) => out.push(b'%'),
                }
            }
            b'+' => out.push(b' '),
            c => out.push(c),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stays_inside_the_root() {
        let root = std::env::temp_dir().join(format!("spritzer-fs-{}", std::process::id()));
        std::fs::create_dir_all(root.join("sub")).unwrap();
        std::fs::write(root.join("sub").join("a b.txt"), b"ciao mondo").unwrap();
        assert!(resolve(&root, "/sub/a b.txt").is_some());
        assert!(resolve(&root, "/").is_some());
        assert!(resolve(&root, "/../x").is_none());
        assert!(resolve(&root, "/sub/../../x").is_none());
        assert!(resolve(&root, "/C:\\Windows").is_none());
        assert!(resolve(&root, "/manca").is_none());

        let (st, _, body) = handle(&root, "stat", "p=%2Fsub%2Fa%20b.txt");
        let v: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!((st, v["type"].as_str(), v["size"].as_u64()), (200, Some("file"), Some(10)));
        let (_, _, body) = handle(&root, "list", "p=%2Fsub");
        assert_eq!(serde_json::from_slice::<serde_json::Value>(&body).unwrap()[0]["name"], "a b.txt");
        assert_eq!(handle(&root, "read", "p=/sub/a%20b.txt&o=5&n=100").2, b"mondo");
        assert_eq!(handle(&root, "read", "p=/../x&o=0&n=1").0, 404);
        let _ = std::fs::remove_dir_all(&root);
    }
}
