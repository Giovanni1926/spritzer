//! Integrazione git: radice del repository, branch, file toccati e worktree.
//!
//! Si usa il comando `git` del PATH (processo senza console), niente
//! libgit2. Le letture periodiche girano nel thread `git` ([`Monitor`]): ogni 3 s legge il file
//! `HEAD` delle cartelle dei workspace (branch nella sidebar, nessun processo) e, solo se
//! l'explorer è visibile, esegue `git status` nella cartella del pane attivo. Quando un
//! risultato cambia sveglia la UI (`Wake::Git`). Se `git` non c'è o la cartella
//! non è un repository non succede nulla (nessuna sezione git, nessun errore).
//!
//! I comandi usano `--no-optional-locks`: `git status` non riscrive l'indice, così non si
//! contende il lock con gli agenti che lavorano nello stesso repository.

use std::collections::HashMap;
use crate::boundary::platform::os::no_console;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};
use crate::control::input::{Wake, Waker};
use crate::entity::text::encoding::{Encoding, decode_with};

/// Intervallo fra due controlli.
const POLL: Duration = Duration::from_secs(3);
/// Ogni quanto si riprova a riconoscere come repository una cartella che non lo era.
const RECHECK: Duration = Duration::from_secs(30);

// ---------- esecuzione di git ----------

/// Esegue `git <args>` nella cartella `dir`. Errore: stderr di git (o "git non trovato").
fn git(dir: &Path, args: &[&str]) -> Result<Vec<u8>, String> {
    let out = no_console(&mut Command::new("git"))
        .arg("--no-optional-locks")
        .args(args)
        .current_dir(dir)
        .env("GIT_TERMINAL_PROMPT", "0")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .map_err(|e| crate::entity::i18n::fill("git non disponibile: {}", &[&e.to_string()]))?;
    if out.status.success() {
        Ok(out.stdout)
    } else {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        Err(if err.is_empty() {
            crate::entity::i18n::fill("git {} non riuscito", &[args.first().copied().unwrap_or("")])
        } else {
            err
        })
    }
}

/// Percorso restituito da git (`C:/x/y`) in forma Windows (`C:\x\y`).
fn win_path(s: &str) -> PathBuf {
    PathBuf::from(s.trim().replace('/', "\\"))
}

/// Chiave di confronto di un percorso: minuscolo, `\`, senza separatore finale.
pub fn path_key(p: &Path) -> String {
    p.to_string_lossy().replace('/', "\\").trim_end_matches('\\').to_lowercase()
}

// ---------- repository ----------

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Repo {
    /// Radice della copia di lavoro (del worktree, se è un worktree secondario).
    pub root: PathBuf,
    /// Cartella git di questa copia (`.git` o `.git\worktrees\<nome>`).
    pub git_dir: PathBuf,
    /// Cartella git condivisa (il `.git` del repository principale).
    pub common_dir: PathBuf,
}

impl Repo {
    /// La cartella è un worktree secondario (creato con `git worktree add`)?
    pub fn is_linked(&self) -> bool {
        path_key(&self.git_dir) != path_key(&self.common_dir)
    }

    /// Radice del worktree principale (dove si trova il `.git` condiviso).
    pub fn main_root(&self) -> PathBuf {
        match (self.common_dir.file_name(), self.common_dir.parent()) {
            (Some(n), Some(parent)) if n.eq_ignore_ascii_case(".git") => parent.to_path_buf(),
            _ => self.root.clone(),
        }
    }
}

/// Repository che contiene `dir`; `None` se non lo è o se git manca.
pub fn repo(dir: &Path) -> Option<Repo> {
    if !dir.is_dir() {
        return None;
    }
    let out = git(dir, &["rev-parse", "--path-format=absolute", "--show-toplevel", "--git-dir", "--git-common-dir"]).ok()?;
    let text = String::from_utf8_lossy(&out);
    let mut lines = text.lines().filter(|l| !l.trim().is_empty());
    let root = win_path(lines.next()?);
    let git_dir = win_path(lines.next()?);
    let common_dir = win_path(lines.next()?);
    (root.is_absolute() && git_dir.is_absolute()).then_some(Repo { root, git_dir, common_dir })
}

/// Branch corrente letto dal file `HEAD` (nessun processo). Testa staccata: `(abc1234)`.
pub fn head_label(git_dir: &Path) -> Option<String> {
    let head = std::fs::read_to_string(git_dir.join("HEAD")).ok()?;
    Some(parse_head(&head))
}

fn parse_head(head: &str) -> String {
    let head = head.trim();
    match head.strip_prefix("ref:") {
        Some(r) => {
            let r = r.trim();
            r.strip_prefix("refs/heads/").unwrap_or(r).to_string()
        }
        None => format!("({})", &head[..head.len().min(7)]),
    }
}

// ---------- git status --porcelain=v2 ----------

/// Tipo di modifica di un file.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Kind {
    Modified,
    Added,
    Deleted,
    Renamed,
    Untracked,
    Conflict,
}

impl Kind {
    /// Lettera mostrata accanto al file.
    pub fn letter(self) -> &'static str {
        match self {
            Kind::Modified => "M",
            Kind::Added => "A",
            Kind::Deleted => "D",
            Kind::Renamed => "R",
            Kind::Untracked => "U",
            Kind::Conflict => "C",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    /// Percorso relativo alla radice del repository, con `/` (le cartelle non tracciate finiscono con `/`).
    pub path: String,
    /// Percorso precedente di un file rinominato.
    pub orig: Option<String>,
    pub kind: Kind,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Status {
    /// Branch; `None` con la testa staccata (vedi `oid`).
    pub branch: Option<String>,
    /// Commit corrente (`(initial)` in un repository senza commit).
    pub oid: String,
    pub upstream: Option<String>,
    pub ahead: u32,
    pub behind: u32,
    pub changes: Vec<Change>,
    /// Cartelle interamente non tracciate: servono ai marcatori
    /// dell'albero, perche' `changes` elenca i file uno per uno.
    pub untracked_dirs: Vec<String>,
}

impl Status {
    /// Branch, oppure il commit abbreviato tra parentesi con la testa staccata.
    pub fn branch_label(&self) -> String {
        match &self.branch {
            Some(b) => b.clone(),
            None => format!("({})", &self.oid[..self.oid.len().min(7)]),
        }
    }
}

/// Interpreta l'output di `git status --porcelain=v2 -z --branch`.
pub fn parse_status(raw: &[u8]) -> Status {
    let text = String::from_utf8_lossy(raw);
    let mut st = Status::default();
    let mut records = text.split('\0');
    while let Some(rec) = records.next() {
        let Some((tag, rest)) = rec.split_once(' ') else { continue };
        match tag {
            "#" => {
                let (key, val) = rest.split_once(' ').unwrap_or((rest, ""));
                match key {
                    "branch.oid" => st.oid = val.to_string(),
                    "branch.head" if val != "(detached)" => st.branch = Some(val.to_string()),
                    "branch.upstream" => st.upstream = Some(val.to_string()),
                    "branch.ab" => {
                        for n in val.split(' ') {
                            if let Some(a) = n.strip_prefix('+') {
                                st.ahead = a.parse().unwrap_or(0);
                            } else if let Some(b) = n.strip_prefix('-') {
                                st.behind = b.parse().unwrap_or(0);
                            }
                        }
                    }
                    _ => {}
                }
            }
            // 1 XY sub mH mI mW hH hI path
            "1" => {
                let f: Vec<&str> = rest.splitn(8, ' ').collect();
                if let [xy, .., path] = f.as_slice()
                    && f.len() == 8
                {
                    st.changes.push(Change { path: path.to_string(), orig: None, kind: ordinary_kind(xy) });
                }
            }
            // 2 XY sub mH mI mW hH hI Xscore path \0 origPath
            "2" => {
                let f: Vec<&str> = rest.splitn(9, ' ').collect();
                let orig = records.next().map(str::to_string);
                if f.len() == 9 {
                    st.changes.push(Change { path: f[8].to_string(), orig, kind: Kind::Renamed });
                }
            }
            // u XY sub m1 m2 m3 mW h1 h2 h3 path
            "u" => {
                let f: Vec<&str> = rest.splitn(10, ' ').collect();
                if f.len() == 10 {
                    st.changes.push(Change { path: f[9].to_string(), orig: None, kind: Kind::Conflict });
                }
            }
            "?" => st.changes.push(Change { path: rest.to_string(), orig: None, kind: Kind::Untracked }),
            _ => {}
        }
    }
    st
}

/// Tipo di una voce ordinaria dalle lettere XY (indice, copia di lavoro).
fn ordinary_kind(xy: &str) -> Kind {
    let mut c = xy.chars();
    let (x, y) = (c.next().unwrap_or('.'), c.next().unwrap_or('.'));
    if x == 'D' || y == 'D' {
        Kind::Deleted
    } else if x == 'A' {
        Kind::Added
    } else {
        Kind::Modified
    }
}

/// `git status` della cartella (stato del repository che la contiene).
pub fn status(dir: &Path) -> Result<Status, String> {
    let mut st = git(dir, &["status", "--porcelain=v2", "-z", "--branch", "-uall"]).map(|o| parse_status(&o))?;
    if st.changes.iter().any(|c| c.kind == Kind::Untracked) {
        // Senza `-uall` git comprime le cartelle non tracciate in una voce `cartella/`.
        if let Ok(o) = git(dir, &["status", "--porcelain=v2", "-z"]) {
            st.untracked_dirs = parse_status(&o).changes.into_iter().filter(|c| c.kind == Kind::Untracked && c.path.ends_with('/')).map(|c| c.path).collect();
        }
    }
    Ok(st)
}

/// Nessun file modificato, aggiunto, eliminato o non tracciato.
pub fn is_clean(dir: &Path) -> Result<bool, String> {
    git(dir, &["status", "--porcelain=v2", "-z"]).map(|o| parse_status(&o).changes.is_empty())
}

/// Diff unificato di un file rispetto a HEAD (modifiche in stage e fuori), per la vista diff.
/// Per i file non tracciati restituisce l'intero contenuto come righe aggiunte.
///
/// Le due versioni (HEAD e lavoro) si decodificano ognuna con [`decode_with`] e lo stesso
/// `default` (BOM, poi UTF-8 se valido, poi `default`): se almeno una non è UTF-8 semplice il
/// diff si fa sul testo decodificato (fine riga normalizzati), così un file Windows-1252 o
/// UTF-16 mostra «café» e un cambio di sola codifica non produce differenze finte. Altrimenti
/// (e per i binari) si usa `git diff HEAD` come prima. `forced` (codifica ricordata per il
/// file) vince sul rilevamento per entrambe le versioni.
pub fn file_diff(path: &Path, default: Encoding, forced: Option<Encoding>) -> Result<String, String> {
    let dir = path.parent().unwrap_or(Path::new("."));
    let Some(repo) = repo(dir) else {
        return Err(crate::entity::i18n::fill("«{}» non è in un repository git", &[&path.display().to_string()]));
    };
    let rel = path
        .strip_prefix(&repo.root)
        .map(|p| p.to_string_lossy().replace('\\', "/"))
        .unwrap_or_else(|_| path.to_string_lossy().replace('\\', "/"));
    let work = std::fs::read(path).ok();
    // `HEAD:./nome` dalla cartella del file: non dipende da come è scritta la radice
    // (nomi brevi 8.3, maiuscole), che può far fallire `strip_prefix` qui sopra.
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    if let Ok(head) = git(dir, &["show", &format!("HEAD:./{name}")]) {
        let old = decode_with(&head, default, forced);
        let new = decode_with(work.as_deref().unwrap_or(b""), default, forced);
        if let (Ok((old, eo)), Ok((new, en))) = (old, new)
            && (eo != Encoding::Utf8 || en != Encoding::Utf8)
        {
            return text_diff(&repo.root, &old.replace("\r\n", "\n"), &new.replace("\r\n", "\n"));
        }
    }
    // Anche HEAD può mancare (repository appena creato): in quel caso la vista mostra il file.
    if let Ok(out) = git(&repo.root, &["diff", "--no-color", "HEAD", "--", &rel])
        && !out.is_empty()
    {
        return Ok(String::from_utf8_lossy(&out).into_owned());
    }
    let Some(bytes) = work else {
        // Eliminato senza HEAD di riferimento: niente da mostrare.
        return Ok(String::new());
    };
    let text = match decode_with(&bytes, default, forced) {
        Ok((s, _)) => s,
        Err(_) => String::from_utf8_lossy(&bytes).into_owned(),
    };
    let n = text.lines().count();
    let mut s = format!("@@ -0,0 +1,{n} @@\n");
    for l in text.lines() {
        s.push('+');
        s.push_str(l);
        s.push('\n');
    }
    Ok(s)
}

/// Diff unificato fra due testi (già decodificati), con l'algoritmo di `git diff --no-index`
/// su due file temporanei UTF-8. Restituisce solo i blocchi (`@@ …`), senza le intestazioni
/// che nominerebbero i file temporanei; testi uguali danno una stringa vuota.
fn text_diff(dir: &Path, old: &str, new: &str) -> Result<String, String> {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static N: AtomicUsize = AtomicUsize::new(0);
    if old == new {
        return Ok(String::new());
    }
    let n = N.fetch_add(1, Ordering::Relaxed);
    let base = std::env::temp_dir().join(format!("spritzer-diff-{}-{n}", std::process::id()));
    let (a, b) = (base.with_extension("a"), base.with_extension("b"));
    let res = (|| {
        std::fs::write(&a, old).map_err(|e| e.to_string())?;
        std::fs::write(&b, new).map_err(|e| e.to_string())?;
        let out = no_console(&mut Command::new("git"))
            .args(["--no-optional-locks", "diff", "--no-index", "--no-color", "--"])
            .arg(&a)
            .arg(&b)
            .current_dir(dir)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .output()
            .map_err(|e| crate::entity::i18n::fill("git non disponibile: {}", &[&e.to_string()]))?;
        // `--no-index` esce con 1 quando i file sono diversi.
        if !matches!(out.status.code(), Some(0 | 1)) {
            return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
        }
        let text = String::from_utf8_lossy(&out.stdout);
        Ok(match text.find("\n@@") {
            Some(i) => text[i + 1..].to_string(),
            None => String::new(),
        })
    })();
    let _ = std::fs::remove_file(&a);
    let _ = std::fs::remove_file(&b);
    res
}

// ---------- worktree ----------

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Worktree {
    pub path: PathBuf,
    pub head: String,
    /// Branch (senza `refs/heads/`); `None` se staccato o bare.
    pub branch: Option<String>,
    pub bare: bool,
    pub detached: bool,
    pub locked: bool,
    pub prunable: bool,
    /// La cartella non c'è più: lo controlla il thread git, così il menu non tocca il disco.
    pub missing: bool,
}

impl Worktree {
    /// Etichetta per i menu: `branch — cartella`.
    pub fn label(&self) -> String {
        let b = match (&self.branch, self.bare) {
            (Some(b), _) => b.clone(),
            (None, true) => "(bare)".into(),
            (None, false) => format!("({})", &self.head[..self.head.len().min(7)]),
        };
        format!("{b} — {}", self.path.display())
    }
}

/// Interpreta l'output di `git worktree list --porcelain` (blocchi separati da righe vuote).
pub fn parse_worktrees(text: &str) -> Vec<Worktree> {
    let mut out = Vec::new();
    let mut cur: Option<Worktree> = None;
    for line in text.lines().chain(std::iter::once("")) {
        let line = line.trim_end_matches('\r');
        if line.is_empty() {
            out.extend(cur.take());
            continue;
        }
        let (key, val) = line.split_once(' ').unwrap_or((line, ""));
        if key == "worktree" {
            out.extend(cur.take());
            cur = Some(Worktree { path: win_path(val), ..Default::default() });
            continue;
        }
        let Some(w) = cur.as_mut() else { continue };
        match key {
            "HEAD" => w.head = val.to_string(),
            "branch" => w.branch = Some(val.strip_prefix("refs/heads/").unwrap_or(val).to_string()),
            "bare" => w.bare = true,
            "detached" => w.detached = true,
            "locked" => w.locked = true,
            "prunable" => w.prunable = true,
            _ => {}
        }
    }
    out
}

/// Worktree del repository che contiene `dir` (il primo è quello principale).
pub fn worktrees(dir: &Path) -> Result<Vec<Worktree>, String> {
    git(dir, &["worktree", "list", "--porcelain"]).map(|o| parse_worktrees(&String::from_utf8_lossy(&o)))
}

/// Controlla che `name` sia un nome di branch valido.
pub fn check_branch_name(dir: &Path, name: &str) -> Result<(), String> {
    if name.trim().is_empty() || name.starts_with('-') {
        return Err("nome del branch non valido".into());
    }
    git(dir, &["check-ref-format", "--branch", name]).map(|_| ()).map_err(|_| crate::entity::i18n::fill("«{}» non è un nome di branch valido", &[name]))
}

/// Cartella proposta per un nuovo worktree: `<padre>\<repo>.worktrees\<branch>` accanto al
/// repository principale (`/` nel nome del branch diventa `-`).
pub fn default_worktree_path(main_root: &Path, branch: &str) -> PathBuf {
    let repo = main_root.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "repo".into());
    let leaf: String = branch.chars().map(|c| if matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') { '-' } else { c }).collect();
    main_root.parent().unwrap_or(main_root).join(format!("{repo}.worktrees")).join(leaf)
}

/// `git worktree add`: nuova cartella `path` sul branch `branch` (creato dal commit corrente
/// se non esiste ancora).
pub fn worktree_add(repo_dir: &Path, path: &Path, branch: &str) -> Result<(), String> {
    check_branch_name(repo_dir, branch)?;
    if path.exists() {
        return Err(crate::entity::i18n::fill("la cartella {} esiste già", &[&path.display().to_string()]));
    }
    let p = path.to_string_lossy();
    let exists = git(repo_dir, &["rev-parse", "--verify", "--quiet", &format!("refs/heads/{branch}")]).is_ok();
    if exists {
        git(repo_dir, &["worktree", "add", &p, branch])?;
    } else {
        git(repo_dir, &["worktree", "add", "-b", branch, &p])?;
    }
    Ok(())
}

/// `git worktree remove` (git rifiuta se ci sono modifiche o file non tracciati). Il branch resta.
pub fn worktree_remove(repo_dir: &Path, path: &Path) -> Result<(), String> {
    git(repo_dir, &["worktree", "remove", &path.to_string_lossy()]).map(|_| ())
}

/// Metadati salvati in `layout.json` per un workspace aperto in un worktree.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct WorktreeTag {
    /// Radice del repository principale.
    pub repo: String,
    pub branch: String,
    /// Creato da spritzer: alla chiusura del workspace si propone di rimuoverlo.
    pub created: bool,
}

// ---------- thread di aggiornamento ----------

/// Branch di una cartella per la sidebar.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BranchInfo {
    pub label: String,
    /// La cartella è un worktree secondario.
    pub linked: bool,
}

/// Stato git della cartella del pane attivo (per l'explorer).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RepoStatus {
    /// Cartella per cui è stato calcolato.
    pub cwd: String,
    pub root: PathBuf,
    pub linked: bool,
    pub status: Status,
}

#[derive(Default)]
struct State {
    /// Cartella del pane attivo e se serve il suo `git status` (explorer visibile).
    focus: String,
    want_status: bool,
    /// Cartelle dei workspace (branch nella sidebar).
    dirs: Vec<String>,
    /// Cartella del workspace attivo (worktree del menu `▾`).
    workspace: String,
    /// Risultati. I worktree sono legati alla cartella per cui sono stati letti.
    worktrees: (String, Vec<Worktree>),
    branches: HashMap<String, BranchInfo>,
    status: Option<Arc<RepoStatus>>,
    /// Controllo immediato richiesto (cartella cambiata, azione sul repository).
    kick: bool,
    quit: bool,
}

type Shared = Arc<(Mutex<State>, Condvar)>;

pub struct Monitor {
    shared: Shared,
    waker: Waker,
    started: bool,
}

impl Monitor {
    pub fn new(waker: Waker) -> Self {
        Self { shared: Arc::default(), waker, started: false }
    }

    /// Da chiamare a ogni disegno: cartella del pane attivo, se serve lo stato completo, cartella
    /// del workspace attivo (worktree) e cartelle dei workspace di cui mostrare il branch.
    /// Economico se nulla cambia.
    pub fn sync(&mut self, focus: &str, want_status: bool, workspace: &str, dirs: Vec<String>) {
        let (lock, cv) = &*self.shared;
        let mut s = lock.lock().unwrap();
        if s.focus != focus || s.want_status != want_status || s.workspace != workspace || s.dirs != dirs {
            if s.focus != focus || s.workspace != workspace || (want_status && !s.want_status) {
                s.kick = true;
            }
            s.focus = focus.to_string();
            s.want_status = want_status;
            s.workspace = workspace.to_string();
            s.dirs = dirs;
            cv.notify_all();
        }
        let idle = s.idle();
        drop(s);
        if !idle && !self.started {
            self.started = true;
            let shared = self.shared.clone();
            let waker = self.waker.clone();
            let _ = std::thread::Builder::new().name("git".into()).spawn(move || worker(shared, waker));
        }
    }

    /// Richiede un controllo immediato (es. dopo aver creato o rimosso un worktree).
    pub fn kick(&self) {
        let (lock, cv) = &*self.shared;
        lock.lock().unwrap().kick = true;
        cv.notify_all();
    }

    /// Branch della cartella per la scelta workspace (`main`, `feat/x · worktree`).
    pub fn branch(&self, dir: &str) -> Option<BranchInfo> {
        self.shared.0.lock().unwrap().branches.get(dir).cloned()
    }

    /// Worktree del repository di `dir` dall'ultima lettura del thread (nessun processo): vuoto
    /// se `dir` non è la cartella del workspace attivo, non è un repository o non è ancora letta.
    pub fn worktrees(&self, dir: &str) -> Vec<Worktree> {
        let s = self.shared.0.lock().unwrap();
        if s.worktrees.0 == dir { s.worktrees.1.clone() } else { Vec::new() }
    }

    /// Stato della cartella del pane attivo, se è in un repository.
    pub fn status(&self) -> Option<Arc<RepoStatus>> {
        self.shared.0.lock().unwrap().status.clone()
    }
}

impl Drop for Monitor {
    fn drop(&mut self) {
        let (lock, cv) = &*self.shared;
        lock.lock().unwrap().quit = true;
        cv.notify_all();
    }
}

impl State {
    /// Niente da osservare: il thread attende senza timeout.
    fn idle(&self) -> bool {
        self.dirs.is_empty() && self.workspace.is_empty() && (!self.want_status || self.focus.is_empty())
    }
}

/// Impronta dei worktree di un repository: cambia quando uno nasce, sparisce, si sposta o cambia
/// branch. Solo letture di file, così `git worktree list` parte solo quando serve.
fn worktree_stamp(common_dir: &Path) -> String {
    let read = |p: PathBuf| std::fs::read_to_string(p).unwrap_or_default();
    let mut stamp = read(common_dir.join("HEAD"));
    let mut dirs: Vec<PathBuf> = std::fs::read_dir(common_dir.join("worktrees")).into_iter().flatten().flatten().map(|e| e.path()).collect();
    dirs.sort();
    for d in dirs {
        let gitdir = read(d.join("gitdir"));
        let there = Path::new(gitdir.trim()).exists();
        let locked = d.join("locked").exists();
        stamp.push_str(&format!("\0{}|{}|{gitdir}|{there}|{locked}", d.display(), read(d.join("HEAD"))));
    }
    stamp
}

fn worker(shared: Shared, waker: Waker) {
    let (lock, cv) = &*shared;
    // Repository di ogni cartella vista (None = non è un repository: si riprova dopo RECHECK).
    let mut repos: HashMap<String, (Option<Repo>, Instant)> = HashMap::new();
    // Ultimo elenco dei worktree per cartella comune, con la sua impronta.
    let mut lists: HashMap<PathBuf, (String, Vec<Worktree>)> = HashMap::new();
    let mut repo_of = |dir: &str| -> Option<Repo> {
        let fresh = repos.get(dir).is_some_and(|(r, at)| r.is_some() || at.elapsed() < RECHECK);
        if !fresh {
            repos.insert(dir.to_string(), (repo(Path::new(dir)), Instant::now()));
        }
        repos[dir].0.clone()
    };
    loop {
        let (focus, want_status, workspace, dirs) = {
            let mut s = lock.lock().unwrap();
            let mut timed_out = false;
            loop {
                if s.quit {
                    return;
                }
                // Niente da osservare (nessuna cartella): si attende senza timeout.
                let idle = s.idle();
                if !idle && (s.kick || timed_out) {
                    break;
                }
                if idle {
                    s = cv.wait(s).unwrap();
                } else {
                    let (g, r) = cv.wait_timeout(s, POLL).unwrap();
                    s = g;
                    timed_out = r.timed_out();
                }
            }
            s.kick = false;
            (s.focus.clone(), s.want_status, s.workspace.clone(), s.dirs.clone())
        };

        // Prima i worktree: il menu `▾` non deve aspettare un `git status` lungo.
        let mut found = Vec::new();
        if let Some(r) = (!workspace.is_empty()).then(|| repo_of(&workspace)).flatten() {
            let stamp = worktree_stamp(&r.common_dir);
            if lists.get(&r.common_dir).is_none_or(|(s, _)| *s != stamp)
                && let Ok(list) = worktrees(&r.root)
            {
                lists.insert(r.common_dir.clone(), (stamp, list));
            }
            found = lists.get(&r.common_dir).map(|(_, l)| l.clone()).unwrap_or_default();
            for w in &mut found {
                w.missing = !w.path.is_dir();
            }
        }
        lock.lock().unwrap().worktrees = (workspace, found);

        let mut branches = HashMap::new();
        for d in &dirs {
            if let Some(r) = repo_of(d)
                && let Some(label) = head_label(&r.git_dir)
            {
                branches.insert(d.clone(), BranchInfo { label, linked: r.is_linked() });
            }
        }
        let status = if want_status && !focus.is_empty() {
            repo_of(&focus).and_then(|r| {
                let st = status(Path::new(&focus)).ok()?;
                Some(RepoStatus { cwd: focus.clone(), linked: r.is_linked(), root: r.root, status: st })
            })
        } else {
            None
        };

        let mut s = lock.lock().unwrap();
        if s.quit {
            return;
        }
        let mut changed = s.branches != branches;
        s.branches = branches;
        // Senza richiesta di stato si tiene l'ultimo (l'explorer nascosto non lo usa).
        if want_status && s.status.as_deref() != status.as_ref() {
            s.status = status.map(Arc::new);
            changed = true;
        }
        drop(s);
        if changed {
            waker.wake(Wake::Git);
        }
    }
}

// ---------- lavori lunghi sui worktree ----------

/// Esito di un lavoro di [`Jobs`].
#[derive(Debug)]
pub enum Done {
    /// Nuovo worktree: radice principale e cartella creata; `None` = `cwd` non è un repository.
    Added { branch: String, result: Option<Result<(PathBuf, PathBuf), String>> },
    /// Il worktree di un workspace chiuso è senza modifiche?
    Checked { dir: String, tag: WorktreeTag, clean: Result<bool, String> },
    Removed { dir: String, result: Result<(), String> },
}

/// Comandi git lenti, ognuno su un thread suo: l'esito si prende con [`Jobs::take`] al risveglio.
pub struct Jobs {
    done: Arc<Mutex<std::collections::VecDeque<Done>>>,
    waker: Waker,
}

impl Jobs {
    pub fn new(waker: Waker) -> Self {
        Self { done: Arc::default(), waker }
    }

    /// Prossimo esito arrivato.
    pub fn take(&self) -> Option<Done> {
        self.done.lock().unwrap_or_else(|e| e.into_inner()).pop_front()
    }

    /// Esegue `work` su un thread; se non parte, l'esito è `failed`.
    fn run(&self, wake: Wake, work: impl FnOnce() -> Done + Send + 'static, failed: impl FnOnce(String) -> Done) {
        let (done, waker) = (self.done.clone(), self.waker.clone());
        let spawned = std::thread::Builder::new().name("git-job".into()).spawn(move || {
            let res = work();
            done.lock().unwrap_or_else(|e| e.into_inner()).push_back(res);
            waker.wake(wake);
        });
        if let Err(e) = spawned {
            self.done.lock().unwrap_or_else(|e| e.into_inner()).push_back(failed(e.to_string()));
            self.waker.wake(wake);
        }
    }

    /// `git worktree add` del branch nella cartella proposta accanto al repository di `cwd`.
    pub fn add(&self, cwd: PathBuf, branch: String) {
        let b = branch.clone();
        self.run(
            Wake::Git,
            move || {
                let result = repo(&cwd).map(|r| {
                    let main = r.main_root();
                    let path = default_worktree_path(&main, &b);
                    worktree_add(&main, &path, &b).map(|()| (main, path))
                });
                Done::Added { branch: b, result }
            },
            |e| Done::Added { branch, result: Some(Err(e)) },
        );
    }

    pub fn check(&self, dir: String, tag: WorktreeTag) {
        let (d, t) = (dir.clone(), tag.clone());
        self.run(
            Wake::GitRemovals,
            move || {
                let clean = is_clean(Path::new(&d));
                Done::Checked { dir: d, tag: t, clean }
            },
            |e| Done::Checked { dir, tag, clean: Err(e) },
        );
    }

    pub fn remove(&self, repo_dir: PathBuf, dir: String) {
        let d = dir.clone();
        self.run(
            Wake::GitRemovals,
            move || {
                // I processi del workspace possono impiegare un attimo a liberare la cartella.
                let mut result = worktree_remove(&repo_dir, Path::new(&d));
                for _ in 0..3 {
                    if result.is_ok() {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(300));
                    result = worktree_remove(&repo_dir, Path::new(&d));
                }
                Done::Removed { dir: d, result }
            },
            |e| Done::Removed { dir, result: Err(e) },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_porcelain_v2() {
        let raw = b"# branch.oid 1234567890abcdef\0# branch.head feature/x\0# branch.upstream origin/feature/x\0# branch.ab +2 -1\0\
1 .M N... 100644 100644 100644 aaa bbb src/app.rs\0\
1 A. N... 000000 100644 100644 000 ccc src/new file.rs\0\
1 .D N... 100644 100644 000000 ddd ddd old.txt\0\
1 MM N... 100644 100644 100644 eee fff both.rs\0\
2 R. N... 100644 100644 100644 ggg ggg R100 docs/nuovo.md\0docs/vecchio.md\0\
u UU N... 100644 100644 100644 100644 h1 h2 h3 conflitto.rs\0\
? scratch/\0? note.txt\0! ignorato.log\0";
        let s = parse_status(raw);
        assert_eq!(s.branch.as_deref(), Some("feature/x"));
        assert_eq!(s.upstream.as_deref(), Some("origin/feature/x"));
        assert_eq!((s.ahead, s.behind), (2, 1));
        let got: Vec<(&str, Kind)> = s.changes.iter().map(|c| (c.path.as_str(), c.kind)).collect();
        assert_eq!(
            got,
            [
                ("src/app.rs", Kind::Modified),
                ("src/new file.rs", Kind::Added),
                ("old.txt", Kind::Deleted),
                ("both.rs", Kind::Modified),
                ("docs/nuovo.md", Kind::Renamed),
                ("conflitto.rs", Kind::Conflict),
                ("scratch/", Kind::Untracked),
                ("note.txt", Kind::Untracked),
            ]
        );
        assert_eq!(s.changes[4].orig.as_deref(), Some("docs/vecchio.md"));
        assert_eq!(s.branch_label(), "feature/x");
    }

    #[test]
    fn status_detached_and_initial() {
        let s = parse_status(b"# branch.oid abcdef0123456\0# branch.head (detached)\0");
        assert_eq!(s.branch, None);
        assert_eq!(s.branch_label(), "(abcdef0)");
        assert!(s.changes.is_empty());
        let s = parse_status(b"# branch.oid (initial)\0# branch.head main\0");
        assert_eq!(s.branch_label(), "main");
        assert_eq!((s.ahead, s.behind, s.upstream.is_none()), (0, 0, true));
        assert_eq!(parse_status(b""), Status::default());
    }

    #[test]
    fn head_file() {
        assert_eq!(parse_head("ref: refs/heads/main\n"), "main");
        assert_eq!(parse_head("ref: refs/heads/feat/a\r\n"), "feat/a");
        assert_eq!(parse_head("0123456789abcdef\n"), "(0123456)");
    }

    #[test]
    fn worktree_list_porcelain() {
        let text = "worktree C:/src/proj\nHEAD 1111111111\nbranch refs/heads/main\n\n\
worktree C:/src/proj.worktrees/feat-a\nHEAD 2222222222\nbranch refs/heads/feat/a\nlocked in uso\n\n\
worktree C:/tmp/staccato\nHEAD 3333333333\ndetached\nprunable gitdir file points to non-existent location\n";
        let w = parse_worktrees(text);
        assert_eq!(w.len(), 3);
        assert_eq!(w[0].path, PathBuf::from("C:\\src\\proj"));
        assert_eq!(w[0].branch.as_deref(), Some("main"));
        assert_eq!(w[1].branch.as_deref(), Some("feat/a"));
        assert!(w[1].locked && !w[1].detached);
        assert!(w[2].detached && w[2].prunable && w[2].branch.is_none());
        assert_eq!(w[2].label(), "(3333333) — C:\\tmp\\staccato");
        let bare = parse_worktrees("worktree D:/r.git\nbare\n");
        assert!(bare[0].bare);
        assert!(parse_worktrees("").is_empty());
    }

    #[test]
    fn worktree_path_and_repo_helpers() {
        assert_eq!(default_worktree_path(Path::new("C:\\src\\proj"), "feat/a"), PathBuf::from("C:\\src\\proj.worktrees\\feat-a"));
        let r = Repo { root: "C:\\w".into(), git_dir: "C:\\p\\.git\\worktrees\\w".into(), common_dir: "C:\\p\\.git".into() };
        assert!(r.is_linked());
        assert_eq!(r.main_root(), PathBuf::from("C:\\p"));
        let r = Repo { root: "C:\\p".into(), git_dir: "C:\\P\\.git".into(), common_dir: "c:\\p\\.git\\".into() };
        assert!(!r.is_linked());
    }

    #[test]
    fn worktree_tag_is_saved_with_the_workspace() {
        use crate::entity::layout::{Layout, PaneId};
        use crate::control::workspace::Tab;
        let mut tab = Tab::new("feat".into(), Layout::new(PaneId(1)), "C:\\p.worktrees\\feat".into());
        let plain = serde_json::to_string(&tab).unwrap();
        assert!(!plain.contains("\"worktree\""),"senza tag il formato non cambia");
        tab.worktree = Some(WorktreeTag { repo: "C:\\p".into(), branch: "feat".into(), created: true });
        let back: Tab = serde_json::from_str(&serde_json::to_string(&tab).unwrap()).unwrap();
        assert_eq!(back.worktree, tab.worktree);
        let old: Tab = serde_json::from_str(&plain).unwrap();
        assert_eq!(old.worktree, None);
    }

    fn git_available() -> bool {
        no_console(&mut Command::new("git")).arg("--version").output().is_ok_and(|o| o.status.success())
    }

    /// Repository temporaneo con un commit: worktree creato, riconosciuto, sporcato, ripulito e rimosso.
    #[test]
    fn worktree_roundtrip_with_real_git() {
        if !git_available() {
            eprintln!("git non disponibile: test saltato");
            return;
        }
        let base = std::env::temp_dir().join(format!("spritzer-git-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let main = base.join("proj");
        std::fs::create_dir_all(&main).unwrap();
        let run = |dir: &Path, args: &[&str]| git(dir, args).unwrap_or_else(|e| panic!("git {args:?}: {e}"));
        run(&main, &["init", "-q", "-b", "main"]);
        run(&main, &["config", "user.email", "test@example.invalid"]);
        run(&main, &["config", "user.name", "test"]);
        run(&main, &["config", "commit.gpgsign", "false"]);
        std::fs::write(main.join("a.txt"), "uno\n").unwrap();
        run(&main, &["add", "a.txt"]);
        run(&main, &["commit", "-q", "-m", "primo"]);

        let r = repo(&main).expect("repository");
        assert!(!r.is_linked());
        assert_eq!(head_label(&r.git_dir).as_deref(), Some("main"));
        assert!(is_clean(&main).unwrap());

        // File toccati.
        std::fs::write(main.join("a.txt"), "due\n").unwrap();
        std::fs::write(main.join("b.txt"), "x").unwrap();
        let st = status(&main).unwrap();
        assert_eq!(st.branch.as_deref(), Some("main"));
        let kinds: Vec<(&str, Kind)> = st.changes.iter().map(|c| (c.path.as_str(), c.kind)).collect();
        assert_eq!(kinds, [("a.txt", Kind::Modified), ("b.txt", Kind::Untracked)]);

        // Cartella non tracciata: i file annidati compaiono uno per uno, l'ignorato no.
        std::fs::write(main.join(".gitignore"), "*.log\nbuild/\n").unwrap();
        std::fs::create_dir_all(main.join("nuova/sotto")).unwrap();
        std::fs::write(main.join("nuova/uno.txt"), "x").unwrap();
        std::fs::write(main.join("nuova/sotto/due.txt"), "x").unwrap();
        std::fs::write(main.join("nuova/ignorato.log"), "x").unwrap();
        std::fs::create_dir_all(main.join("build")).unwrap();
        std::fs::write(main.join("build/out.txt"), "x").unwrap();
        let st = status(&main).unwrap();
        let paths: Vec<&str> = st.changes.iter().map(|c| c.path.as_str()).collect();
        assert_eq!(paths, ["a.txt", ".gitignore", "b.txt", "nuova/sotto/due.txt", "nuova/uno.txt"]);
        assert!(st.changes.iter().filter(|c| c.path != "a.txt").all(|c| c.kind == Kind::Untracked));
        assert_eq!(st.untracked_dirs, ["nuova/"]);
        std::fs::remove_dir_all(main.join("nuova")).unwrap();
        std::fs::remove_dir_all(main.join("build")).unwrap();
        std::fs::remove_file(main.join(".gitignore")).unwrap();

        // Worktree su un branch nuovo.
        let wt = default_worktree_path(&r.main_root(), "feat/prova");
        assert!(check_branch_name(&main, "non valido..").is_err());
        worktree_add(&main, &wt, "feat/prova").unwrap();
        let wr = repo(&wt).expect("repository del worktree");
        assert!(wr.is_linked());
        assert_eq!(path_key(&wr.main_root()), path_key(&r.root));
        assert_eq!(head_label(&wr.git_dir).as_deref(), Some("feat/prova"));
        let list = worktrees(&main).unwrap();
        assert_eq!(list.len(), 2);
        assert_eq!(path_key(&list[1].path), path_key(&wt));
        assert_eq!(list[1].branch.as_deref(), Some("feat/prova"));

        // Con modifiche non si rimuove.
        std::fs::write(wt.join("nuovo.txt"), "x").unwrap();
        assert!(!is_clean(&wt).unwrap());
        assert!(worktree_remove(&main, &wt).is_err());
        std::fs::remove_file(wt.join("nuovo.txt")).unwrap();
        assert!(is_clean(&wt).unwrap());
        worktree_remove(&main, &wt).unwrap();
        assert!(!wt.exists());
        assert_eq!(worktrees(&main).unwrap().len(), 1);

        // Fuori da un repository: nessun risultato, nessun errore.
        let plain = base.join("non-repo");
        std::fs::create_dir_all(&plain).unwrap();
        // (la cartella temporanea potrebbe stare dentro un repository: si controlla solo che non sia `proj`)
        assert!(repo(&plain).is_none_or(|r| path_key(&r.root) != path_key(&main)));
        let _ = std::fs::remove_dir_all(&base);
    }
    /// I lavori su thread e l'elenco dei worktree del thread di aggiornamento.
    #[test]
    fn worktree_jobs_and_monitor_cache() {
        if !git_available() {
            eprintln!("git non disponibile: test saltato");
            return;
        }
        let base = std::env::temp_dir().join(format!("spritzer-git-jobs-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let main = base.join("proj");
        std::fs::create_dir_all(&main).unwrap();
        for args in [
            &["init", "-q", "-b", "main"][..],
            &["config", "user.email", "test@example.invalid"],
            &["config", "user.name", "test"],
            &["config", "commit.gpgsign", "false"],
            &["commit", "-q", "--allow-empty", "-m", "primo"],
        ] {
            git(&main, args).unwrap_or_else(|e| panic!("git {args:?}: {e}"));
        }
        let (tx, rx) = std::sync::mpsc::channel();
        let waker = Waker::new(move |w| {
            let _ = tx.send(w);
        });
        let jobs = Jobs::new(waker.clone());
        let wait = |wake: Wake| {
            while rx.recv_timeout(Duration::from_secs(60)).expect("risveglio") != wake {}
            jobs.take().expect("esito")
        };

        jobs.add(main.clone(), "prova".into());
        let Done::Added { result: Some(Ok((root, path))), .. } = wait(Wake::Git) else { panic!("worktree non creato") };
        assert_eq!(path_key(&path), path_key(&default_worktree_path(&root, "prova")));
        jobs.add(main.clone(), "prova".into());
        assert!(matches!(wait(Wake::Git), Done::Added { result: Some(Err(_)), .. }), "cartella già presente");

        let ws = main.to_string_lossy().into_owned();
        let mut monitor = Monitor::new(waker.clone());
        assert!(monitor.worktrees(&ws).is_empty(), "prima della lettura");
        monitor.sync("", false, &ws, Vec::new());
        let until = |monitor: &Monitor, ok: &dyn Fn(&[Worktree]) -> bool| {
            let start = Instant::now();
            while !ok(&monitor.worktrees(&ws)) {
                assert!(start.elapsed() < Duration::from_secs(60), "elenco non aggiornato");
                std::thread::sleep(Duration::from_millis(20));
                monitor.kick();
            }
        };
        until(&monitor, &|l| l.len() == 2 && l.iter().all(|w| !w.missing));
        assert!(monitor.worktrees("altra").is_empty(), "elenco di un'altra cartella");

        let dir = path.to_string_lossy().into_owned();
        jobs.check(dir.clone(), WorktreeTag::default());
        assert!(matches!(wait(Wake::GitRemovals), Done::Checked { clean: Ok(true), .. }));
        jobs.remove(main.clone(), dir);
        assert!(matches!(wait(Wake::GitRemovals), Done::Removed { result: Ok(()), .. }));
        assert!(!path.exists());
        until(&monitor, &|l| l.len() == 1);
        drop(monitor);
        let _ = std::fs::remove_dir_all(&base);
    }

    /// Diff di file non UTF-8: Windows-1252 e UTF-16 LE con BOM mostrano «café», e un cambio
    /// di sola codifica (UTF-8 → UTF-16) non produce differenze.
    #[test]
    fn file_diff_decodes_with_file_encoding() {
        if !git_available() {
            eprintln!("git non disponibile: test saltato");
            return;
        }
        let base = std::env::temp_dir().join(format!("spritzer-git-enc-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();
        let run = |args: &[&str]| git(&base, args).unwrap_or_else(|e| panic!("git {args:?}: {e}"));
        run(&["init", "-q", "-b", "main"]);
        run(&["config", "user.email", "test@example.invalid"]);
        run(&["config", "user.name", "test"]);
        run(&["config", "commit.gpgsign", "false"]);
        run(&["config", "core.autocrlf", "false"]);
        let utf16 = |s: &str| {
            let mut v = vec![0xFF, 0xFE];
            v.extend(s.encode_utf16().flat_map(|u| u.to_le_bytes()));
            v
        };
        std::fs::write(base.join("w.txt"), b"caf\xe8\n").unwrap();
        std::fs::write(base.join("u.txt"), utf16("caf\u{e8}\n")).unwrap();
        std::fs::write(base.join("s.txt"), "caf\u{e8}\n").unwrap();
        run(&["add", "."]);
        run(&["commit", "-q", "-m", "primo"]);
        std::fs::write(base.join("w.txt"), b"caf\xe8\nnuovo\n").unwrap();
        std::fs::write(base.join("u.txt"), utf16("caf\u{e8}\nnuovo\n")).unwrap();
        std::fs::write(base.join("s.txt"), utf16("caf\u{e8}\n")).unwrap();
        let w1252 = Encoding::Single(encoding_rs::WINDOWS_1252);
        for f in ["w.txt", "u.txt"] {
            let d = file_diff(&base.join(f), w1252, None).unwrap();
            assert!(d.starts_with("@@"), "{f}: {d}");
            assert!(d.contains(" caf\u{e8}\n"), "{f}: {d}");
            assert!(d.contains("+nuovo\n"), "{f}: {d}");
            assert!(!d.contains("-caf"), "{f}: {d}");
            assert!(!d.contains('\u{fffd}'), "{f}: {d}");
        }
        assert_eq!(file_diff(&base.join("s.txt"), w1252, None).unwrap(), "");
        // Codifica ricordata per il file: vince sulla predefinita (qui UTF-8, che darebbe U+FFFD).
        let d = file_diff(&base.join("w.txt"), Encoding::Utf8, Some(w1252)).unwrap();
        assert!(d.contains(" caf\u{e8}\n") && !d.contains('\u{fffd}'), "{d}");
        let _ = std::fs::remove_dir_all(&base);
    }

}
