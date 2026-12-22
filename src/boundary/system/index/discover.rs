//! Scoperta dei file del workspace: `git ls-files --cached --others --exclude-standard -z` se la
//! cartella è in un repository git, altrimenti visita ricorsiva che salta le cartelle di
//! `entity::file_tree::HIDDEN`. I file vengono consegnati a lotti, così il doppio `Shift` funziona
//! prima che la scoperta finisca (*dumb mode*, piano §4-quater.5).
//!
//! `mtime` e `size` vengono dall'elenco della cartella (`FindNextFileW`, `DirEntry::metadata`
//! senza chiamate in più), mai da `fs::metadata` per file: su Windows quella apre il file, e
//! con antivirus ed EDR ogni apertura passa dai loro filtri (85 s per 105 000 file contro 4 s).
//! Con git si legge una volta ogni cartella che contiene file elencati.
//!
//! I file più grandi di `MAX_FILE_BYTES` restano nell'elenco (servono a "Cerca file", con la loro
//! `size`): sarà il costruttore a non leggerne il contenuto.
//!
//! Ondata 2, agente 2a.

use crate::boundary::platform::os::no_console;
use crate::entity::file_tree::HIDDEN;
use crate::entity::index::FileEntry;
use crate::entity::text::syntax::Lang;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::Path;
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

/// Ogni quanti file nuovi si chiama `on_batch`.
const BATCH: usize = 2000;

/// Elenco completo, ordinato per percorso relativo (`/`), con `mtime`, `size` e linguaggio.
/// Chiama `on_batch` ogni ~2000 file trovati. Si ferma (restituendo quello che ha) se `cancel`.
pub fn discover(root: &Path, cancel: &AtomicBool, on_batch: &mut dyn FnMut(&[FileEntry])) -> Vec<FileEntry> {
    let mut out: Vec<FileEntry> = Vec::new();
    let mut sent = 0usize;
    let mut push = |e: FileEntry, out: &mut Vec<FileEntry>, on_batch: &mut dyn FnMut(&[FileEntry])| {
        out.push(e);
        if out.len() - sent >= BATCH {
            on_batch(&out[sent..]);
            sent = out.len();
        }
    };
    let git_done = git_files(root, cancel, &mut |e| push(e, &mut out, on_batch));
    if !git_done {
        walk(root, "", cancel, &mut |e| push(e, &mut out, on_batch));
    }
    if sent < out.len() {
        on_batch(&out[sent..]);
    }
    out.sort_by(|a, b| a.path.as_bytes().cmp(b.path.as_bytes()));
    out
}

/// Percorsi per ogni chiamata a git in [`known`]: la riga di comando di Windows ha un limite.
const KNOWN_CHUNK: usize = 100;

/// Quali dei file `rels` (relativi, con `/`) troverebbe una scoperta fatta adesso: esistono con
/// quel nome esatto, non stanno in una cartella nascosta e git non li ignora. Costa la lettura
/// delle loro cartelle e un `git ls-files` limitato a quei percorsi, non la visita del progetto.
pub fn known(root: &Path, rels: &[String]) -> Vec<String> {
    let mut dirs: HashMap<&str, HashMap<String, fs::Metadata>> = HashMap::new();
    let mut found: Vec<&String> = Vec::new();
    for rel in rels.iter().filter(|r| !in_hidden(r)) {
        let (dir, name) = rel.rsplit_once('/').unwrap_or(("", rel.as_str()));
        if dirs.entry(dir).or_insert_with(|| dir_files(&root.join(dir))).contains_key(name) {
            found.push(rel);
        }
    }
    let mut out: Vec<String> = Vec::new();
    for chunk in found.chunks(KNOWN_CHUNK) {
        let mut args = vec!["--literal-pathspecs"];
        args.extend(LS_FILES);
        args.push("--");
        args.extend(chunk.iter().map(|r| r.as_str()));
        match git(root, &args) {
            Some(o) => {
                let listed: HashSet<String> =
                    o.stdout.split(|&b| b == 0).map(|raw| String::from_utf8_lossy(raw).replace('\\', "/")).collect();
                out.extend(chunk.iter().filter(|r| listed.contains(r.as_str())).map(|r| r.to_string()));
            }
            // Senza repository (o senza git) la scoperta li prenderebbe tutti.
            None => out.extend(chunk.iter().map(|r| r.to_string())),
        }
    }
    out
}

/// Secondi Unix di un istante (negativi prima del 1970; 0 se ignoto).
fn unix_secs(t: std::io::Result<SystemTime>) -> i64 {
    t.ok()
        .and_then(|t| match t.duration_since(UNIX_EPOCH) {
            Ok(d) => i64::try_from(d.as_secs()).ok(),
            Err(e) => i64::try_from(e.duration().as_secs()).ok().map(|s| -s),
        })
        .unwrap_or(0)
}

fn file_entry(rel: String, md: &fs::Metadata) -> FileEntry {
    let lang = Lang::from_path(Path::new(&rel));
    FileEntry { mtime: unix_secs(md.modified()), size: md.len(), lang, path: rel }
}

/// Il percorso contiene una cartella nascosta (`.git`, `target`, `node_modules`)?
fn in_hidden(rel: &str) -> bool {
    let mut parts = rel.split('/');
    parts.next_back();
    parts.any(|c| HIDDEN.contains(&c))
}

/// File di una cartella con i loro metadati, letti dall'elenco della cartella. I link simbolici
/// si seguono (un link a cartella o rotto non è un file).
fn dir_files(dir: &Path) -> HashMap<String, fs::Metadata> {
    let mut out = HashMap::new();
    let Ok(rd) = fs::read_dir(dir) else { return out };
    for e in rd.flatten() {
        let Ok(ft) = e.file_type() else { continue };
        let md = if ft.is_symlink() { fs::metadata(e.path()) } else { e.metadata() };
        if let Some(md) = md.ok().filter(|m| m.is_file()) {
            out.insert(e.file_name().to_string_lossy().into_owned(), md);
        }
    }
    out
}

/// Argomenti con cui git elenca i file del progetto, tracciati e nuovi, senza gli ignorati.
const LS_FILES: [&str; 6] = ["--no-optional-locks", "ls-files", "--cached", "--others", "--exclude-standard", "-z"];

/// Esegue git in `root`; `None` se fallisce o manca.
fn git(root: &Path, args: &[&str]) -> Option<Output> {
    no_console(&mut Command::new("git"))
        .arg("-C")
        .arg(root)
        .args(args)
        .env("GIT_TERMINAL_PROMPT", "0")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .output()
        .ok()
        .filter(|o| o.status.success())
}

/// Elenca con git. `false` se `root` non è in un repository (o git non c'è): si passa alla
/// visita. `true` se git ha risposto (anche se annullato a metà).
///
/// Con `-C root` i percorsi sono relativi a `root` e limitati a quella cartella, anche se è una
/// sottocartella del repository. I file elencati ma assenti (cancellati e ancora nell'indice di
/// git), le cartelle e i submodule non diventano voci.
fn git_files(root: &Path, cancel: &AtomicBool, f: &mut dyn FnMut(FileEntry)) -> bool {
    match git(root, &["rev-parse", "--is-inside-work-tree"]) {
        Some(o) if String::from_utf8_lossy(&o.stdout).trim() == "true" => {}
        _ => return false,
    }
    let Some(o) = git(root, &LS_FILES) else {
        return false;
    };
    // Una lettura per cartella, ricordata: i file di una cartella non sono sempre contigui
    // nell'ordine di git (`a/b.txt`, `a/b/c.txt`, `a/c.txt`).
    let mut dirs: HashMap<String, HashMap<String, fs::Metadata>> = HashMap::new();
    let mut last: Option<&[u8]> = None;
    for raw in o.stdout.split(|&b| b == 0) {
        if cancel.load(Ordering::Relaxed) {
            return true;
        }
        if raw.is_empty() {
            continue;
        }
        // `--cached` e `--others` possono ripetere un percorso (file in conflitto): ls-files
        // li dà ordinati, quindi basta confrontare col precedente.
        if last == Some(raw) {
            continue;
        }
        last = Some(raw);
        let rel = String::from_utf8_lossy(raw).replace('\\', "/");
        if in_hidden(&rel) {
            continue;
        }
        let (dir, name) = rel.rsplit_once('/').unwrap_or(("", rel.as_str()));
        let files = dirs.entry(dir.to_string()).or_insert_with(|| dir_files(&root.join(dir)));
        if let Some(md) = files.get(name) {
            f(file_entry(rel.clone(), md));
        }
    }
    true
}

/// Visita ricorsiva senza git: salta le cartelle nascoste e i link simbolici a cartelle.
fn walk(dir: &Path, prefix: &str, cancel: &AtomicBool, f: &mut dyn FnMut(FileEntry)) {
    let Ok(rd) = fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        if cancel.load(Ordering::Relaxed) {
            return;
        }
        let Ok(ft) = e.file_type() else { continue };
        let name = e.file_name().to_string_lossy().into_owned();
        let rel = if prefix.is_empty() { name.clone() } else { format!("{prefix}/{name}") };
        if ft.is_dir() {
            if !HIDDEN.contains(&name.as_str()) {
                walk(&e.path(), &rel, cancel, f);
            }
        } else if ft.is_symlink() {
            // Link a file: si tiene; a cartella (o rotto): si salta.
            if let Some(md) = fs::metadata(e.path()).ok().filter(|m| m.is_file()) {
                f(file_entry(rel, &md));
            }
        } else if ft.is_file()
            && let Ok(md) = e.metadata()
        {
            f(file_entry(rel, &md));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn temp_dir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("spritzer-disc-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    fn put(root: &Path, rel: &str, body: &str) {
        let p = root.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, body).unwrap();
    }

    fn paths(v: &[FileEntry]) -> Vec<&str> {
        v.iter().map(|e| e.path.as_str()).collect()
    }

    #[test]
    fn walk_skips_hidden_dirs_and_sorts() {
        let d = temp_dir("walk");
        put(&d, "b.rs", "fn main() {}");
        put(&d, "a/z.txt", "z");
        put(&d, "a/A.md", "x");
        put(&d, "node_modules/p/i.js", "1");
        put(&d, ".git/config", "1");
        put(&d, "target/debug/x", "1");
        put(&d, "src/target/ok.rs", "no"); // anche annidata: nascosta
        let cancel = AtomicBool::new(false);
        let mut batches = 0;
        let v = discover(&d, &cancel, &mut |b| batches += !b.is_empty() as u32);
        assert_eq!(paths(&v), ["a/A.md", "a/z.txt", "b.rs"]);
        assert_eq!(batches, 1);
        assert_eq!(v[2].lang, Lang::from_path(Path::new("b.rs")));
        assert_eq!(v[2].size, 12);
        assert!(v[2].mtime > 0);
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn known_without_git_takes_files_outside_hidden_dirs() {
        let d = temp_dir("known");
        put(&d, "a/[x].md", "x");
        put(&d, "node_modules/p/i.js", "1");
        let ask: Vec<String> = ["a/[x].md", "a", "node_modules/p/i.js", "manca.md"].map(String::from).to_vec();
        assert_eq!(known(&d, &ask), ["a/[x].md"]);
        assert!(known(&d, &[]).is_empty());
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn cancel_stops_early() {
        let d = temp_dir("cancel");
        put(&d, "a.txt", "1");
        let cancel = AtomicBool::new(true);
        assert!(discover(&d, &cancel, &mut |_| {}).is_empty());
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn batches_every_2000() {
        let d = temp_dir("batch");
        for i in 0..2050 {
            put(&d, &format!("f{i:04}.txt"), "x");
        }
        let cancel = AtomicBool::new(false);
        let mut sizes = Vec::new();
        let v = discover(&d, &cancel, &mut |b| sizes.push(b.len()));
        assert_eq!(v.len(), 2050);
        assert_eq!(sizes, [2000, 50]);
        let _ = fs::remove_dir_all(&d);
    }

    fn git_ok(dir: &Path, args: &[&str]) -> bool {
        no_console(&mut Command::new("git"))
            .arg("-C")
            .arg(dir)
            .args(args)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
    }

    #[test]
    fn git_repo_respects_gitignore_deleted_and_subdir() {
        let d = temp_dir("git");
        if !git_ok(&d, &["init", "-q"]) {
            return; // git non disponibile
        }
        put(&d, ".gitignore", "ignorato.txt\nbuild/\n");
        put(&d, "src/main.rs", "fn main() {}");
        put(&d, "src/gone.rs", "x");
        put(&d, "README.md", "r");
        assert!(git_ok(&d, &["add", "-A"]));
        // Nuovo non tracciato, ignorato, ignorato in cartella, e uno tracciato poi cancellato.
        put(&d, "nuovo.txt", "n");
        put(&d, "ignorato.txt", "i");
        put(&d, "build/out.o", "o");
        fs::remove_file(d.join("src/gone.rs")).unwrap();
        let cancel = AtomicBool::new(false);
        let v = discover(&d, &cancel, &mut |_| {});
        assert_eq!(paths(&v), [".gitignore", "README.md", "nuovo.txt", "src/main.rs"]);
        // Gli stessi criteri per singoli file, senza rifare la scoperta.
        let ask: Vec<String> = ["nuovo.txt", "ignorato.txt", "build/out.o", "src/gone.rs", "src/main.rs", "Nuovo.txt", "mai.rs"]
            .map(String::from)
            .to_vec();
        assert_eq!(known(&d, &ask), ["nuovo.txt", "src/main.rs"]);
        // Sottocartella del repo: percorsi relativi alla sottocartella.
        let v = discover(&d.join("src"), &cancel, &mut |_| {});
        assert_eq!(paths(&v), ["main.rs"]);
        assert_eq!(known(&d.join("src"), &["main.rs".to_string()]), ["main.rs"]);
        let _ = fs::remove_dir_all(&d);
    }
}