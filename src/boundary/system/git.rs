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
use crate::entity::prompt::claims::{CommitInfo, GitFacts};
use crate::entity::prompt::resolve::Commit as ResolveCommit;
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

/// Nome del branch corrente della cartella, letto dal file `HEAD` (nessun processo `git status`):
/// `None` fuori da un repository, con la testa staccata, se `git` manca o se `HEAD` non cita un
/// branch.
pub fn branch(dir: &Path) -> Option<String> {
    let r = repo(dir)?;
    let head = std::fs::read_to_string(r.git_dir.join("HEAD")).ok()?;
    parse_branch(&head)
}

fn parse_branch(head: &str) -> Option<String> {
    let r = head.trim().strip_prefix("ref:")?.trim();
    Some(r.strip_prefix("refs/heads/").unwrap_or(r).to_string())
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

/// Branch corrente della cartella; `None` se non e' un repository o la testa e' staccata.
/// Serve alla finestra del prompt per capire se il branch e' condiviso.
pub fn current_branch(dir: &Path) -> Option<String> {
    let r = repo(dir)?;
    let label = head_label(&r.git_dir)?;
    if label.starts_with('(') { None } else { Some(label) }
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

/// Commit del giorno `date` (`YYYY-MM-DD`, data locale di git) con i file toccati uno per uno
/// (`/` come separatore). `--name-only` mostra i percorsi relativi alla radice del repository.
pub fn commits_on_day(dir: &Path, date: &str) -> Result<Vec<ResolveCommit>, String> {
    if !valid_day(date) {
        return Err(crate::entity::i18n::fill("data non valida: {}", &[date]));
    }
    let out = git(
        dir,
        &[
            "-c",
            "core.quotepath=false",
            "log",
            &format!("--since={date} 00:00:00"),
            &format!("--until={date} 23:59:59"),
            "--date=short",
            "--format=%x1e%H%x1f%ad%x1f%s",
            "--name-only",
            "--no-renames",
        ],
    )?;
    Ok(parse_commits(&String::from_utf8_lossy(&out)))
}

/// `YYYY-MM-DD` con mesi e giorni nell'intervallo.
fn valid_day(s: &str) -> bool {
    let b = s.as_bytes();
    if b.len() != 10 || b[4] != b'-' || b[7] != b'-' {
        return false;
    }
    if !b.iter().enumerate().all(|(i, c)| i == 4 || i == 7 || c.is_ascii_digit()) {
        return false;
    }
    let num = |a: usize, z: usize| s[a..z].parse::<u32>().ok();
    matches!((num(0, 4), num(5, 7), num(8, 10)), (Some(_), Some(m), Some(d)) if (1..=12).contains(&m) && (1..=31).contains(&d))
}

/// Interpreta l'output di `git log --format=%x1e%H%x1f%ad%x1f%s --name-only`.
fn parse_commits(raw: &str) -> Vec<ResolveCommit> {
    let mut out = Vec::new();
    for rec in raw.split('\x1e') {
        let rec = rec.trim_matches('\n');
        if rec.is_empty() {
            continue;
        }
        let mut lines = rec.lines();
        let Some(head) = lines.next() else { continue };
        let mut parts = head.splitn(3, '\x1f');
        let (Some(hash), Some(date), Some(subject)) = (parts.next(), parts.next(), parts.next()) else { continue };
        let files = lines
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .map(|l| l.replace('\\', "/"))
            .collect();
        out.push(ResolveCommit {
            hash: hash.trim().to_string(),
            date: date.trim().to_string(),
            subject: subject.trim().to_string(),
            files,
        });
    }
    out
}

// ---------- git log e fatti per le affermazioni (I-30) ----------

/// Una voce di `git log`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Commit {
    /// Hash abbreviato.
    pub hash: String,
    /// Titolo del commit (`%s`).
    pub title: String,
    /// Secondi Unix del commit (`%ct`).
    pub time: i64,
}

/// Interpreta l'output di `git log --format=%h%x1f%s%x1f%ct`.
pub fn parse_log(raw: &[u8]) -> Vec<Commit> {
    String::from_utf8_lossy(raw)
        .lines()
        .filter_map(|line| {
            let mut it = line.splitn(3, '\x1f');
            let hash = it.next()?.trim();
            let title = it.next()?.trim();
            let time = it.next()?.trim().parse::<i64>().ok()?;
            (!hash.is_empty()).then(|| Commit { hash: hash.to_string(), title: title.to_string(), time })
        })
        .collect()
}

/// Ultimi `n` commit del repository che contiene `dir`, dal più recente.
pub fn log(dir: &Path, n: usize) -> Result<Vec<Commit>, String> {
    let n = n.max(1).to_string();
    let out = git(dir, &["log", "-n", &n, "--format=%h%x1f%s%x1f%ct"])?;
    Ok(parse_log(&out))
}

/// Fatti git per le affermazioni sul lavoro già fatto: modifiche non committate, commit corrente
/// e ultimo commit da `git log`.
pub fn claim_facts(dir: &Path) -> Result<GitFacts, String> {
    let st = status(dir)?;
    let head = (st.oid != "(initial)" && !st.oid.is_empty()).then(|| st.oid[..st.oid.len().min(7)].to_string());
    let last_commit = if head.is_some() {
        log(dir, 1)?.into_iter().next().map(|c| CommitInfo { hash: c.hash, title: c.title })
    } else {
        None
    };
    Ok(GitFacts { changes: st.changes.into_iter().map(|c| c.path).collect(), head, last_commit })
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

// ---------- percorsi rinominati o cancellati ----------

use crate::entity::prompt::HistoryEntry;

/// Interpreta l'output di `git log -M --diff-filter=RD --name-status --format=%h`.
///
/// Ogni riga senza tab apre un commit (`%h`); le righe con tab sono voci `--name-status`:
/// `R100<TAB>vecchio<TAB>nuovo` diventa una rinomina, `D<TAB>percorso` una cancellazione.
/// Le altre voci (se compaiono) si ignorano.
pub fn parse_history(raw: &str) -> Vec<HistoryEntry> {
    let mut out = Vec::new();
    let mut commit = String::new();
    for line in raw.lines() {
        let line = line.trim_end_matches('\r');
        if line.is_empty() {
            continue;
        }
        if !line.contains('\t') {
            commit = line.trim().to_string();
            continue;
        }
        let mut f = line.split('\t');
        let Some(status) = f.next().map(str::trim) else { continue };
        let Some(from) = f.next() else { continue };
        if status.starts_with('R') {
            if let Some(to) = f.next() {
                out.push(HistoryEntry { from: from.to_string(), to: Some(to.to_string()), commit: commit.clone() });
            }
        } else if status == "D" {
            out.push(HistoryEntry { from: from.to_string(), to: None, commit: commit.clone() });
        }
    }
    out
}

/// Ultimi `n` commit che rinominano (con rilevamento `-M`) o cancellano file, con il commit.
/// Senza git, fuori da un repository o senza commit restituisce errore: chi chiama tratta
/// l'errore come «nessun risultato» e lascia la sola nota di file non trovato.
pub fn renames(dir: &Path, n: usize) -> Result<Vec<HistoryEntry>, String> {
    if n == 0 {
        return Ok(Vec::new());
    }
    let count = format!("-{n}");
    let out = git(
        dir,
        &["-c", "core.quotepath=false", "log", "-M", "--diff-filter=RD", "--name-status", "--format=%h", &count, "--"],
    )?;
    Ok(parse_history(&String::from_utf8_lossy(&out)))
}

/// Cartella `dir` rispetto alla radice del repository (`src/`, vuota sulla radice): i percorsi di
/// [`renames`] partono da lì.
pub fn prefix(dir: &Path) -> Result<String, String> {
    let out = git(dir, &["-c", "core.quotepath=false", "rev-parse", "--show-prefix"])?;
    Ok(String::from_utf8_lossy(&out).trim().to_string())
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
    /// Risultati.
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

    /// Da chiamare a ogni disegno: cartella del pane attivo, se serve lo stato completo e
    /// cartelle dei workspace di cui mostrare il branch. Economico se nulla cambia.
    pub fn sync(&mut self, focus: &str, want_status: bool, dirs: Vec<String>) {
        let (lock, cv) = &*self.shared;
        let mut s = lock.lock().unwrap();
        if s.focus != focus || s.want_status != want_status || s.dirs != dirs {
            if s.focus != focus || (want_status && !s.want_status) {
                s.kick = true;
            }
            s.focus = focus.to_string();
            s.want_status = want_status;
            s.dirs = dirs;
            cv.notify_all();
        }
        let idle = s.dirs.is_empty() && (!s.want_status || s.focus.is_empty());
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

fn worker(shared: Shared, waker: Waker) {
    let (lock, cv) = &*shared;
    // Repository di ogni cartella vista (None = non è un repository: si riprova dopo RECHECK).
    let mut repos: HashMap<String, (Option<Repo>, Instant)> = HashMap::new();
    let mut repo_of = |dir: &str| -> Option<Repo> {
        let fresh = repos.get(dir).is_some_and(|(r, at)| r.is_some() || at.elapsed() < RECHECK);
        if !fresh {
            repos.insert(dir.to_string(), (repo(Path::new(dir)), Instant::now()));
        }
        repos[dir].0.clone()
    };
    loop {
        let (focus, want_status, dirs) = {
            let mut s = lock.lock().unwrap();
            let mut timed_out = false;
            loop {
                if s.quit {
                    return;
                }
                // Niente da osservare (sidebar ed explorer nascosti): si attende senza timeout.
                let idle = s.dirs.is_empty() && (!s.want_status || s.focus.is_empty());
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
            (s.focus.clone(), s.want_status, s.dirs.clone())
        };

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
    fn log_porcelain() {
        let raw = b"abc1234\x1fprimo commit\x1f1700000000\n\
\x1f\x1f0\n\
def5678\x1fsecondo\x1fnon-numero\n\
cafebabe\x1ftitolo con spazi\x1f42\n";
        let c = parse_log(raw);
        assert_eq!(
            c,
            [
                Commit { hash: "abc1234".into(), title: "primo commit".into(), time: 1_700_000_000 },
                Commit { hash: "cafebabe".into(), title: "titolo con spazi".into(), time: 42 },
            ]
        );
        assert!(parse_log(b"").is_empty());
    }

    #[test]
    fn head_file() {
        assert_eq!(parse_head("ref: refs/heads/main\n"), "main");
        assert_eq!(parse_head("ref: refs/heads/feat/a\r\n"), "feat/a");
        assert_eq!(parse_head("0123456789abcdef\n"), "(0123456)");
        assert_eq!(parse_branch("ref: refs/heads/main\n").as_deref(), Some("main"));
        assert_eq!(parse_branch("ref: refs/heads/feat/a\r\n").as_deref(), Some("feat/a"));
        assert_eq!(parse_branch("0123456789abcdef\n"), None);
        assert_eq!(parse_branch("ref: refs/tags/v1\n").as_deref(), Some("refs/tags/v1"));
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
        assert_eq!(branch(&main).as_deref(), Some("main"));
        assert!(is_clean(&main).unwrap());

        // git log e fatti per le affermazioni sul lavoro già fatto.
        let commits = log(&main, 5).unwrap();
        assert_eq!(commits.len(), 1);
        assert_eq!(commits[0].title, "primo");
        assert!(commits[0].hash.len() >= 7 && commits[0].time > 0);
        let facts = claim_facts(&main).unwrap();
        assert!(facts.changes.is_empty() && facts.head.is_some());
        assert_eq!(facts.last_commit.as_ref().map(|c| c.title.as_str()), Some("primo"));

        // File toccati.
        std::fs::write(main.join("a.txt"), "due\n").unwrap();
        std::fs::write(main.join("b.txt"), "x").unwrap();
        let st = status(&main).unwrap();
        assert_eq!(st.branch.as_deref(), Some("main"));
        let kinds: Vec<(&str, Kind)> = st.changes.iter().map(|c| (c.path.as_str(), c.kind)).collect();
        assert_eq!(kinds, [("a.txt", Kind::Modified), ("b.txt", Kind::Untracked)]);
        assert_eq!(claim_facts(&main).unwrap().changes, ["a.txt", "b.txt"]);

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
        assert_eq!(branch(&wt).as_deref(), Some("feat/prova"));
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

    #[test]
    fn parse_history_renames_and_deletes() {
        let raw = "abc1234\nR100\tsrc/vecchio.rs\tsrc/nuovo.rs\nD\tsrc/tolto.rs\n\n\
def5678\nM\tsrc/altro.rs\nR087\tvecchio nome.md\tnuovo nome.md\n";
        let h = parse_history(raw);
        assert_eq!(
            h,
            [
                HistoryEntry { from: "src/vecchio.rs".into(), to: Some("src/nuovo.rs".into()), commit: "abc1234".into() },
                HistoryEntry { from: "src/tolto.rs".into(), to: None, commit: "abc1234".into() },
                HistoryEntry { from: "vecchio nome.md".into(), to: Some("nuovo nome.md".into()), commit: "def5678".into() },
            ]
        );
        assert!(parse_history("").is_empty());
        assert!(parse_history("abc1234\nM\tx.rs\nA\ty.rs\n").is_empty());
    }

    #[test]
    fn renames_with_real_git() {
        if !git_available() {
            eprintln!("git non disponibile: test saltato");
            return;
        }
        let base = std::env::temp_dir().join(format!("spritzer-git-renames-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();
        let run = |args: &[&str]| git(&base, args).unwrap_or_else(|e| panic!("git {args:?}: {e}"));
        run(&["init", "-q", "-b", "main"]);
        run(&["config", "user.email", "test@example.invalid"]);
        run(&["config", "user.name", "test"]);
        run(&["config", "commit.gpgsign", "false"]);
        run(&["config", "core.autocrlf", "false"]);
        // Repository senza commit: nessuna cronologia, quindi errore dopo il fallimento di git log.
        assert!(renames(&base, 5).is_err());
        let line = "contenuto di prova\n".repeat(20);
        std::fs::create_dir_all(base.join("src")).unwrap();
        std::fs::write(base.join("src/vecchio.rs"), &line).unwrap();
        std::fs::write(base.join("src/tolto.rs"), &line).unwrap();
        run(&["add", "."]);
        run(&["commit", "-q", "-m", "primo"]);
        run(&["mv", "src/vecchio.rs", "src/nuovo.rs"]);
        run(&["commit", "-q", "-m", "rinomina"]);
        let rename_commit = String::from_utf8_lossy(&git(&base, &["rev-parse", "--short", "HEAD"]).unwrap()).trim().to_string();
        std::fs::remove_file(base.join("src/tolto.rs")).unwrap();
        run(&["commit", "-q", "-am", "cancella"]);
        let delete_commit = String::from_utf8_lossy(&git(&base, &["rev-parse", "--short", "HEAD"]).unwrap()).trim().to_string();

        let all = renames(&base, 10).unwrap();
        assert!(
            all.contains(&HistoryEntry { from: "src/vecchio.rs".into(), to: Some("src/nuovo.rs".into()), commit: rename_commit.clone() }),
            "{all:?}"
        );
        assert!(
            all.contains(&HistoryEntry { from: "src/tolto.rs".into(), to: None, commit: delete_commit.clone() }),
            "{all:?}"
        );
        // La nota dell'Entity arriva dal nome citato.
        let note = crate::entity::prompt::note("src\\vecchio.rs", &all).unwrap();
        assert!(note.contains("src/nuovo.rs") && note.contains(&rename_commit), "{note}");
        let note = crate::entity::prompt::note("src/tolto.rs", &all).unwrap();
        assert!(note.contains(&delete_commit), "{note}");
        assert_eq!(crate::entity::prompt::note("src/mai.rs", &all), None);
        // Limite sul numero di commit più recenti.
        let last = renames(&base, 1).unwrap();
        assert!(!last.is_empty() && last.iter().all(|e| e.commit == delete_commit), "{last:?}");
        assert!(renames(&base, 0).unwrap().is_empty());
        // Cartella fuori da un repository: errore, nessun panico.
        let plain = base.join("non-repo");
        std::fs::create_dir_all(&plain).unwrap();
        if repo(&plain).is_none() {
            assert!(renames(&plain, 5).is_err());
        }
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn commits_del_giorno_parse() {
        let raw = "\x1eabc123\x1f2026-12-21\x1fprimo commit\n\na.txt\nsrc\\lib.rs\n\
                   \x1edef456\x1f2026-12-21\x1fsecondo\n\nsrc/lib.rs\n";
        let got = parse_commits(raw);
        assert_eq!(got.len(), 2);
        assert_eq!((got[0].hash.as_str(), got[0].date.as_str(), got[0].subject.as_str()), ("abc123", "2026-12-21", "primo commit"));
        assert_eq!(got[0].files, ["a.txt", "src/lib.rs"]);
        assert_eq!(got[1].subject, "secondo");
        assert_eq!(got[1].files, ["src/lib.rs"]);
        assert!(parse_commits("").is_empty());
        assert!(valid_day("2026-12-21"));
        assert!(!valid_day("2026-13-01"));
        assert!(!valid_day("2026-12-32"));
        assert!(!valid_day("21/12/2026"));
    }
}
