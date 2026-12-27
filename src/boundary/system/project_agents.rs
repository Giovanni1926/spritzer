//! `.spritzer/agents.json` su disco e gli agenti accettati. Il modello è
//! `entity::chat::project_agents`.
//!
//! Il file sta nel progetto: si legge solo se, seguiti i collegamenti, è dentro la cartella. Le
//! accettazioni stanno nei dati dell'utente (`%APPDATA%\spritzer\accepted-agents.json`), mai nel
//! progetto. Ogni scrittura è atomica e rifiutata se il file è cambiato da quando è stato letto.

use crate::boundary::system::trust;
use crate::entity::chat::project_agents::{self as model, Book, MAX_BYTES, Parsed, ProjectAgent};
use crate::entity::i18n::{fill, tr};
use std::collections::BTreeSet;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

const BOM: &[u8] = &[0xEF, 0xBB, 0xBF];

pub fn path(root: &Path) -> PathBuf {
    root.join(".spritzer").join("agents.json")
}

/// Il file com'era quando è stato letto.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Loaded {
    /// `None`: il file non c'è.
    pub bytes: Option<Vec<u8>>,
    pub parsed: Parsed,
}

/// Data e lunghezza del file, per accorgersi senza leggerlo che è cambiato.
pub fn stamp(root: &Path) -> Option<(Option<SystemTime>, u64)> {
    std::fs::metadata(path(root)).ok().map(|m| (m.modified().ok(), m.len()))
}

/// Dove sta davvero il file: `Ok(None)` se non c'è. `Err` se esce dalla cartella del progetto o
/// non è un file.
fn resolve(root: &Path) -> Result<Option<PathBuf>, String> {
    let file = path(root);
    let outside = || tr(".spritzer/agents.json è un collegamento che porta fuori dal progetto").to_string();
    let base = std::fs::canonicalize(root).map_err(|e| e.to_string())?;
    let inside = |p: &Path| std::fs::canonicalize(p).map_err(|e| e.to_string()).and_then(|p| if p.starts_with(&base) { Ok(p) } else { Err(outside()) });
    if let Err(e) = std::fs::symlink_metadata(&file) {
        if e.kind() != io::ErrorKind::NotFound {
            return Err(e.to_string());
        }
        let dir = root.join(".spritzer");
        if std::fs::symlink_metadata(&dir).is_ok() {
            inside(&dir)?;
        }
        return Ok(None);
    }
    let real = inside(&file)?;
    if !real.is_file() {
        return Err(tr(".spritzer/agents.json non è un file").to_string());
    }
    Ok(Some(real))
}

/// I byte del file, al massimo uno oltre il limite.
fn read(real: &Path) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    std::fs::File::open(real)?.take(MAX_BYTES as u64 + 1).read_to_end(&mut bytes)?;
    Ok(bytes)
}

fn text_of(bytes: &[u8]) -> Result<&str, std::str::Utf8Error> {
    std::str::from_utf8(bytes.strip_prefix(BOM).unwrap_or(bytes))
}

pub fn load(root: &Path) -> Loaded {
    let broken = |reason: String| Loaded { bytes: None, parsed: Parsed::broken(1, reason) };
    let real = match resolve(root) {
        Ok(Some(real)) => real,
        Ok(None) => return Loaded::default(),
        Err(reason) => return broken(reason),
    };
    match read(&real) {
        Ok(bytes) => {
            let parsed = if bytes.len() > MAX_BYTES {
                Parsed::broken(1, tr("il file è troppo grande").to_string())
            } else {
                match text_of(&bytes) {
                    Ok(text) => model::parse(text),
                    Err(_) => Parsed::broken(1, tr("il file non è in UTF-8").to_string()),
                }
            };
            Loaded { bytes: Some(bytes), parsed }
        }
        Err(e) => broken(e.to_string()),
    }
}

/// Modifica chiesta dal modulo o dall'elenco. `index` è il posto dell'agente nel file letto.
#[derive(Clone, Debug)]
pub enum Change {
    Add(ProjectAgent),
    Update { index: usize, agent: ProjectAgent },
    Delete { index: usize },
}

fn new_text(loaded: &Loaded, change: &Change) -> Result<String, String> {
    let cannot = || tr("Il file degli agenti ha errori: correggilo a mano").to_string();
    if loaded.parsed.broken {
        return Err(cannot());
    }
    let listed = &loaded.parsed.agents;
    let check = |a: &ProjectAgent, skip: Option<usize>| {
        model::check(a)?;
        if listed.iter().any(|l| Some(l.index) != skip && model::same_name(&l.agent.name, &a.name)) {
            return Err(fill("Esiste già un agente «{}»", &[&a.name]));
        }
        Ok::<(), String>(())
    };
    let text = match &loaded.bytes {
        Some(b) => Some(text_of(b).map_err(|_| cannot())?),
        None => None,
    };
    let at = |index: usize| listed.iter().find(|l| l.index == index).map(|l| &l.agent).ok_or_else(cannot);
    let out = match change {
        Change::Add(a) => {
            check(a, None)?;
            if listed.len() >= model::MAX_AGENTS {
                return Err(fill("Ci sono già {} agenti", &[&model::MAX_AGENTS.to_string()]));
            }
            match text {
                Some(t) => model::add(t, a),
                None => Some(model::new_file(a)),
            }
        }
        Change::Update { index, agent } => {
            check(agent, Some(*index))?;
            model::update(text.ok_or_else(cannot)?, *index, at(*index)?, agent)
        }
        Change::Delete { index } => model::remove(text.ok_or_else(cannot)?, *index),
    };
    let out = out.ok_or_else(cannot)?;
    // Ciò che si scrive deve rileggersi come previsto.
    let back = model::parse(&out);
    let written = match change {
        Change::Add(a) | Change::Update { agent: a, .. } => back.agents.iter().any(|l| l.agent == *a),
        Change::Delete { .. } => !back.broken,
    };
    if !written {
        return Err(if out.len() > MAX_BYTES { tr("il file è troppo grande").to_string() } else { cannot() });
    }
    Ok(out)
}

/// Scrive la modifica, se il file è ancora quello di `loaded`.
pub fn save(root: &Path, loaded: &Loaded, change: &Change) -> Result<(), String> {
    let text = new_text(loaded, change)?;
    let mut bytes = if loaded.bytes.as_deref().is_some_and(|b| b.starts_with(BOM)) { BOM.to_vec() } else { Vec::new() };
    bytes.extend_from_slice(text.as_bytes());
    let changed = || tr("Il file degli agenti è cambiato nel frattempo: non lo sovrascrivo").to_string();
    let io = |e: io::Error| fill("Non riesco a scrivere il file degli agenti: {}", &[&e.to_string()]);
    let real = resolve(root)?;
    let target = match &real {
        Some(real) => real.clone(),
        None => {
            std::fs::create_dir_all(root.join(".spritzer")).map_err(io)?;
            resolve(root)?;
            std::fs::canonicalize(root.join(".spritzer")).map_err(io)?.join("agents.json")
        }
    };
    let tmp = target.with_extension(format!("json.{}.tmp", std::process::id()));
    let _ = std::fs::remove_file(&tmp);
    // `create_new`: non si scrive attraverso un collegamento messo al posto del temporaneo.
    let result = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&tmp)
        .and_then(|mut f| f.write_all(&bytes).and_then(|()| f.sync_all()))
        .map_err(io)
        .and_then(|()| {
            let now = match resolve(root)? {
                Some(real) => Some(read(&real).map_err(io)?),
                None => None,
            };
            if now != loaded.bytes {
                return Err(changed());
            }
            std::fs::rename(&tmp, &target).map_err(io)
        });
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result
}

/// `%APPDATA%\spritzer\accepted-agents.json`.
pub fn book_path() -> Option<PathBuf> {
    Some(trust::path()?.with_file_name("accepted-agents.json"))
}

pub fn load_book(file: Option<&Path>) -> Book {
    file.and_then(|f| std::fs::read(f).ok()).map(|b| Book::parse(&b)).unwrap_or_default()
}

/// Rilegge il libro, applica `change` e lo riscrive.
pub fn change_book(file: Option<&Path>, change: impl FnOnce(&mut Book)) -> io::Result<()> {
    let file = file.ok_or_else(|| io::Error::other("APPDATA"))?;
    let mut book = load_book(Some(file));
    change(&mut book);
    book.v = model::BOOK_VERSION;
    if let Some(parent) = file.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let tmp = file.with_extension(format!("{}.tmp", std::process::id()));
    std::fs::write(&tmp, serde_json::to_vec_pretty(&book).map_err(io::Error::other)?)?;
    std::fs::rename(tmp, file)
}

/// Per la delega (#261): gli agenti di `root` accesi e accettati, se la cartella è fidata. Il
/// file si legge adesso: ciò che non corrisponde a un'accettazione non compare.
pub fn usable(root: &Path, trust_file: Option<&Path>, book_file: Option<&Path>, off: &BTreeSet<String>) -> Vec<ProjectAgent> {
    let Some(key) = trust::folder_key(root) else { return Vec::new() };
    model::usable(&load(root).parsed, &load_book(book_file), &key, trust::is_trusted(trust_file, root), off)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::chat::Engine;

    fn temp(name: &str) -> (PathBuf, PathBuf, PathBuf) {
        let base = std::env::temp_dir().join(format!("spritzer-agents-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let project = base.join("progetto");
        std::fs::create_dir_all(&project).unwrap();
        (base.clone(), project, base.join("dati"))
    }

    fn agent(name: &str) -> ProjectAgent {
        ProjectAgent { name: name.into(), engine: Engine::Claude, model: None, effort: None, goal: "g".into() }
    }

    fn put(project: &Path, bytes: &[u8]) {
        std::fs::create_dir_all(project.join(".spritzer")).unwrap();
        std::fs::write(path(project), bytes).unwrap();
    }

    #[test]
    fn senza_file_poi_aggiunta_modifica_ed_eliminazione() {
        let (base, project, _) = temp("giro");
        assert_eq!(load(&project), Loaded::default());
        save(&project, &load(&project), &Change::Add(agent("a"))).unwrap();
        save(&project, &load(&project), &Change::Add(agent("b"))).unwrap();
        assert!(save(&project, &load(&project), &Change::Add(agent("A"))).is_err(), "nome doppio");
        assert!(save(&project, &load(&project), &Change::Add(agent(""))).is_err());
        let new = ProjectAgent { goal: "nuovo".into(), ..agent("b") };
        save(&project, &load(&project), &Change::Update { index: 1, agent: new.clone() }).unwrap();
        save(&project, &load(&project), &Change::Delete { index: 0 }).unwrap();
        let l = load(&project);
        assert_eq!(l.parsed.agents.iter().map(|l| &l.agent).collect::<Vec<_>>(), [&new]);
        let left: Vec<_> = std::fs::read_dir(project.join(".spritzer")).unwrap().map(|e| e.unwrap().file_name()).collect();
        assert_eq!(left, ["agents.json"], "niente temporanei");
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn non_sovrascrive_una_modifica_fatta_fuori() {
        let (base, project, _) = temp("conflitto");
        let before = load(&project);
        put(&project, b"{\"agents\":[]}");
        assert!(save(&project, &before, &Change::Add(agent("a"))).unwrap_err().contains("cambiato"));
        let read = load(&project);
        put(&project, b"{ \"agents\": [] }");
        assert!(save(&project, &read, &Change::Add(agent("a"))).is_err());
        assert_eq!(std::fs::read(path(&project)).unwrap(), b"{ \"agents\": [] }");
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn bom_conservato_e_file_illeggibili() {
        let (base, project, _) = temp("bom");
        put(&project, b"\xEF\xBB\xBF{\"agents\":[]}");
        save(&project, &load(&project), &Change::Add(agent("a"))).unwrap();
        assert!(std::fs::read(path(&project)).unwrap().starts_with(BOM));
        for bad in [vec![b' '; MAX_BYTES + 10], b"{\"agents\":[\xff]}".to_vec(), b"{".to_vec()] {
            put(&project, &bad);
            let l = load(&project);
            assert!(l.parsed.broken && l.parsed.agents.is_empty());
            assert!(save(&project, &l, &Change::Add(agent("a"))).is_err());
            assert_eq!(std::fs::read(path(&project)).unwrap(), bad, "non si riscrive");
        }
        std::fs::remove_file(path(&project)).unwrap();
        std::fs::create_dir(path(&project)).unwrap();
        assert!(load(&project).parsed.broken);
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn un_collegamento_fuori_dal_progetto_non_si_segue() {
        let (base, project, _) = temp("fuori");
        let other = base.join("altrove");
        std::fs::create_dir_all(&other).unwrap();
        std::fs::write(other.join("agents.json"), b"{\"agents\":[]}").unwrap();
        // Le giunzioni non chiedono permessi particolari, a differenza dei collegamenti simbolici.
        let link = project.join(".spritzer");
        let made = std::process::Command::new("cmd").args(["/c", "mklink", "/J"]).arg(&link).arg(&other).output().unwrap();
        assert!(made.status.success());
        let l = load(&project);
        assert!(l.parsed.broken && l.parsed.problems[0].reason.contains("fuori"));
        assert!(save(&project, &l, &Change::Add(agent("a"))).is_err());
        std::fs::remove_file(other.join("agents.json")).unwrap();
        assert!(load(&project).parsed.broken, "anche senza il file");
        assert!(save(&project, &Loaded::default(), &Change::Add(agent("a"))).is_err());
        assert!(!other.join("agents.json").exists());
        let _ = std::fs::remove_dir(&link);
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn delega_solo_agenti_accettati_di_cartelle_fidate() {
        let (base, project, data) = temp("delega");
        let (trusted, book) = (data.join("trusted-folders.json"), data.join("accepted-agents.json"));
        let (t, b) = (Some(trusted.as_path()), Some(book.as_path()));
        let none = BTreeSet::new();
        save(&project, &load(&project), &Change::Add(agent("a"))).unwrap();
        let key = trust::folder_key(&project).unwrap();
        change_book(b, |book| book.accept(&key, &agent("a"))).unwrap();
        assert!(usable(&project, t, b, &none).is_empty(), "cartella non fidata");
        trust::set(t, &project, true).unwrap();
        assert_eq!(usable(&project, t, b, &none), [agent("a")]);
        put(&project, br#"{"agents":[{"name":"a","engine":"claude","goal":"altro"}]}"#);
        assert!(usable(&project, t, b, &none).is_empty(), "cambiato fuori da Spritzer");
        std::fs::write(&book, "rotto").unwrap();
        assert_eq!(load_book(b), Book::default());
        let _ = std::fs::remove_dir_all(base);
    }
}
