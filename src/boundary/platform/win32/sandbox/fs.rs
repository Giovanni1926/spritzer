//! File system della cartella montata su `/work` nella sandbox. La pagina host lo interroga con
//! richieste `/fs/<id>/<op>?p=<percorso>` (host.js, `HostFs`): `stat` e `list` rispondono in JSON
//! nel formato `FsAttr` / `FsDirEntry[]` di unkernel, `read` con i byte (`o` = posizione,
//! `n` = quanti). Con il mount modificabile ci sono anche `write` (corpo POST = byte da scrivere
//! in `o`), `create`, `mkdir`, `remove` (`d=1` per una cartella), `rename` (`to`) e `setattr`
//! (`size`, `mtime` in ms). Gli errori sono un codice errno nel corpo (`ENOENT`, `EEXIST`…).
//!
//! Il percorso non esce mai dalla cartella: niente `..`, e dopo aver risolto collegamenti e
//! junction deve stare ancora sotto la radice. `create`, `mkdir`, `remove` e `rename` agiscono
//! sul nome nella cartella padre (risolta) senza seguire l'ultimo collegamento: cancellare un
//! collegamento toglie il collegamento, non il file a cui punta.

use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

/// Al più questi byte per `read` (il guest legge a blocchi, di solito 128 KiB).
const MAX_READ: u64 = 4 << 20;

/// Risposta: stato HTTP, tipo MIME e corpo.
pub type Reply = (u16, &'static str, Vec<u8>);

const WRITE_OPS: [&str; 6] = ["write", "create", "mkdir", "remove", "rename", "setattr"];

/// Esegue `op` con i parametri della query (`p`, `o`, `n`, …) sotto `root`; `body` è il corpo
/// della richiesta (i byte di `write`). Le operazioni che modificano servono `writable`.
pub fn handle(root: &Path, writable: bool, op: &str, query: &str, body: &[u8]) -> Reply {
    let param = |k: &str| query.split('&').find_map(|kv| kv.split_once('=').filter(|(a, _)| *a == k).map(|(_, v)| percent_decode(v)));
    let guest = param("p").unwrap_or_default();
    if WRITE_OPS.contains(&op) {
        if !writable {
            return errno(405, "EROFS");
        }
        return change(root, op, &guest, &param, body).unwrap_or_else(io_reply);
    }
    let Some(path) = resolve(root, &guest) else {
        return errno(404, "ENOENT");
    };
    let json = |v: serde_json::Value| (200, "application/json", v.to_string().into_bytes());
    match op {
        "stat" => match std::fs::metadata(&path) {
            Ok(m) => json(attr(&path, &m)),
            Err(e) => io_reply(e),
        },
        "list" => {
            let rd = match std::fs::read_dir(&path) {
                Ok(rd) => rd,
                Err(e) => return io_reply(e),
            };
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
            let mut f = match std::fs::File::open(&path) {
                Ok(f) => f,
                Err(e) => return io_reply(e),
            };
            let mut buf = Vec::with_capacity(len as usize);
            if let Err(e) = f.seek(SeekFrom::Start(offset)).and_then(|_| f.take(len).read_to_end(&mut buf)) {
                return io_reply(e);
            }
            (200, "application/octet-stream", buf)
        }
        _ => errno(404, "ENOSYS"),
    }
}

/// Operazioni che modificano la cartella (solo con il mount modificabile).
fn change(root: &Path, op: &str, guest: &str, param: &dyn Fn(&str) -> Option<String>, body: &[u8]) -> std::io::Result<Reply> {
    use std::io::{Error, ErrorKind};
    let outside = || Error::from(ErrorKind::NotFound);
    let ok = || (200, "application/json", b"{}".to_vec());
    match op {
        "write" => {
            let path = resolve(root, guest).ok_or_else(outside)?;
            let offset = param("o").and_then(|v| v.parse().ok()).unwrap_or(0u64);
            let mut f = std::fs::OpenOptions::new().write(true).open(&path)?;
            f.seek(SeekFrom::Start(offset))?;
            f.write_all(body)?;
            Ok((200, "application/json", serde_json::json!({ "n": body.len() }).to_string().into_bytes()))
        }
        "create" => {
            let path = resolve_entry(root, guest).ok_or_else(outside)?;
            std::fs::File::create_new(&path)?;
            let m = std::fs::metadata(&path)?;
            Ok((200, "application/json", attr(&path, &m).to_string().into_bytes()))
        }
        "mkdir" => {
            std::fs::create_dir(resolve_entry(root, guest).ok_or_else(outside)?)?;
            Ok(ok())
        }
        "remove" => {
            let path = resolve_entry(root, guest).ok_or_else(outside)?;
            if param("d").as_deref() == Some("1") {
                std::fs::remove_dir(&path)?;
            } else {
                std::fs::remove_file(&path)?;
            }
            Ok(ok())
        }
        "rename" => {
            let from = resolve_entry(root, guest).ok_or_else(outside)?;
            let to = resolve_entry(root, &param("to").unwrap_or_default()).ok_or_else(outside)?;
            std::fs::rename(from, to)?;
            Ok(ok())
        }
        "setattr" => {
            let path = resolve(root, guest).ok_or_else(outside)?;
            let size = param("size").and_then(|v| v.parse::<u64>().ok());
            let mtime = param("mtime").and_then(|v| v.parse::<f64>().ok());
            if size.is_some() || mtime.is_some() {
                let f = std::fs::OpenOptions::new().write(true).open(&path)?;
                if let Some(n) = size {
                    f.set_len(n)?;
                }
                if let Some(ms) = mtime.filter(|ms| *ms >= 0.0) {
                    f.set_modified(UNIX_EPOCH + std::time::Duration::from_secs_f64(ms / 1000.0))?;
                }
            }
            // I permessi (chmod) non hanno un equivalente in Windows: accettati e ignorati.
            Ok(ok())
        }
        _ => Ok(errno(404, "ENOSYS")),
    }
}

fn errno(status: u16, code: &'static str) -> Reply {
    (status, "text/plain", code.as_bytes().to_vec())
}

/// Errore di Windows → stato HTTP e codice errno per la pagina.
fn io_reply(e: std::io::Error) -> Reply {
    use std::io::ErrorKind::*;
    match e.kind() {
        NotFound => errno(404, "ENOENT"),
        PermissionDenied => errno(403, "EACCES"),
        AlreadyExists => errno(409, "EEXIST"),
        DirectoryNotEmpty => errno(409, "ENOTEMPTY"),
        NotADirectory => errno(409, "ENOTDIR"),
        IsADirectory => errno(409, "EISDIR"),
        InvalidInput | InvalidFilename => errno(400, "EINVAL"),
        StorageFull => errno(507, "ENOSPC"),
        _ => errno(500, "EIO"),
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

/// Come [`resolve`] ma per un nome da creare, cancellare o rinominare: risolve solo la cartella
/// padre (che deve esistere e stare sotto `root`) e ci aggiunge l'ultimo nome così com'è.
/// `None` per la radice stessa o per nomi non validi.
fn resolve_entry(root: &Path, guest: &str) -> Option<PathBuf> {
    let parts: Vec<&str> = guest.split('/').filter(|s| !s.is_empty() && *s != ".").collect();
    let (name, parent) = parts.split_last()?;
    if *name == ".." || name.contains(['\\', ':']) {
        return None;
    }
    let dir = resolve(root, &parent.join("/"))?;
    Some(dir.join(name))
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

        let handle = |op: &str, q: &str| super::handle(&root, false, op, q, &[]);
        let (st, _, body) = handle("stat", "p=%2Fsub%2Fa%20b.txt");
        let v: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!((st, v["type"].as_str(), v["size"].as_u64()), (200, Some("file"), Some(10)));
        let (_, _, body) = handle("list", "p=%2Fsub");
        assert_eq!(serde_json::from_slice::<serde_json::Value>(&body).unwrap()[0]["name"], "a b.txt");
        assert_eq!(handle("read", "p=/sub/a%20b.txt&o=5&n=100").2, b"mondo");
        assert_eq!(handle("read", "p=/../x&o=0&n=1").0, 404);
        assert_eq!(handle("mkdir", "p=/nuova"), (405, "text/plain", b"EROFS".to_vec()));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn writes_stay_inside_the_root() {
        let base = std::env::temp_dir().join(format!("spritzer-fsw-{}", std::process::id()));
        let root = base.join("root");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(base.join("fuori.txt"), b"segreto").unwrap();
        let h = |op: &str, q: &str, body: &[u8]| handle(&root, true, op, q, body);
        assert_eq!(h("mkdir", "p=/d", b"").0, 200);
        assert_eq!(h("mkdir", "p=/d", b"").2, b"EEXIST");
        assert_eq!(h("create", "p=/d/f.txt", b"").0, 200);
        assert_eq!(h("write", "p=/d/f.txt&o=0", b"ciao mondo").0, 200);
        assert_eq!(h("write", "p=/d/f.txt&o=5", b"MONDO").0, 200);
        assert_eq!(std::fs::read(root.join("d").join("f.txt")).unwrap(), b"ciao MONDO");
        assert_eq!(h("setattr", "p=/d/f.txt&size=4", b"").0, 200);
        assert_eq!(std::fs::read(root.join("d").join("f.txt")).unwrap(), b"ciao");
        assert_eq!(h("rename", "p=/d/f.txt&to=/g.txt", b"").0, 200);
        assert!(root.join("g.txt").exists());
        assert_eq!(h("remove", "p=/d&d=1", b"").0, 200);
        assert_eq!(h("remove", "p=/g.txt", b"").0, 200);
        // Mai fuori dalla radice.
        for (op, q) in [("create", "p=/../x"), ("mkdir", "p=/../y"), ("remove", "p=/../fuori.txt"), ("write", "p=/../fuori.txt&o=0"), ("rename", "p=/../fuori.txt&to=/z"), ("rename", "p=/a&to=/../z"), ("remove", "p=/"), ("create", "p=/C:\\x")] {
            assert_ne!(h(op, q, b"x").0, 200, "{op} {q}");
        }
        assert_eq!(std::fs::read(base.join("fuori.txt")).unwrap(), b"segreto");
        let _ = std::fs::remove_dir_all(&base);
    }
}
