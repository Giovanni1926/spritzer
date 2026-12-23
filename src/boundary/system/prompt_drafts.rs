//! Bozze del testo «Prima» della finestra del prompt su disco: un file JSON per workspace in
//! `%LOCALAPPDATA%\spritzer\prompt-drafts\<hash16>.json`, con `hash16` = primi 16 caratteri
//! esadecimali dello SHA-256 della chiave normalizzata del workspace
//! (`entity::prompt::draft::workspace_key`). Nel file le bozze per destinazione (id del pane
//! agente); scrittura atomica (`.json.tmp` + `rename`), il file si cancella quando non contiene più
//! bozze. La lettura è tollerante (file mancante, illeggibile o corrotto = nessuna bozza, come un
//! file scritto per un altro workspace); un testo oltre 200 KB si rifiuta senza toccare la bozza
//! precedente. Modello e limiti in `src/entity/prompt/draft.rs`.

use crate::entity::prompt::draft::{Destination, DraftError, DraftTemplates, Drafts, VERSION, workspace_key};
use sha2::{Digest, Sha256};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// Errore nel salvataggio o nella cancellazione di una bozza.
#[derive(Debug)]
pub enum Error {
    /// Il testo supera il limite di 200 KB.
    TooLarge,
    /// `%LOCALAPPDATA%` non è impostata: non si sa dove salvare.
    NoDataDir,
    /// Errore di lettura o scrittura su disco.
    Io(io::Error),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::TooLarge => f.write_str("la bozza supera il limite di 200 KB"),
            Error::NoDataDir => f.write_str("LOCALAPPDATA non impostata"),
            Error::Io(e) => write!(f, "errore disco: {e}"),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Error::Io(e) => Some(e),
            _ => None,
        }
    }
}

impl From<DraftError> for Error {
    fn from(e: DraftError) -> Self {
        match e {
            DraftError::TooLarge => Error::TooLarge,
        }
    }
}

impl From<io::Error> for Error {
    fn from(e: io::Error) -> Self {
        Error::Io(e)
    }
}

/// Cartella delle bozze: `%LOCALAPPDATA%\spritzer\prompt-drafts`. `None` se `%LOCALAPPDATA%`
/// manca o è vuota. Non la crea: la crea il salvataggio.
pub fn dir() -> Option<PathBuf> {
    let base = std::env::var_os("LOCALAPPDATA").filter(|v| !v.is_empty())?;
    Some(PathBuf::from(base).join("spritzer").join("prompt-drafts"))
}

/// Nome del file delle bozze di un workspace: `<hash16>.json`.
pub fn file_name(workspace_root: &str) -> String {
    let digest = Sha256::digest(workspace_key(workspace_root).as_bytes());
    let mut name = String::with_capacity(21);
    for b in &digest[..8] {
        name.push_str(&format!("{b:02x}"));
    }
    name.push_str(".json");
    name
}

/// File delle bozze di un workspace dentro la cartella `dir`.
pub fn path_in(dir: &Path, workspace_root: &str) -> PathBuf {
    dir.join(file_name(workspace_root))
}

/// File delle bozze di un workspace nella cartella dati; `None` se `%LOCALAPPDATA%` manca.
pub fn path(workspace_root: &str) -> Option<PathBuf> {
    dir().map(|d| path_in(&d, workspace_root))
}

fn tmp_path(p: &Path) -> PathBuf {
    let mut s = p.as_os_str().to_owned();
    s.push(".tmp");
    PathBuf::from(s)
}

/// Carica le bozze di `workspace_root` da `p`: vuote se il file manca, non si legge o è corrotto,
/// oppure se è stato scritto per un altro workspace (collisione dell'hash nel nome).
pub fn load_from(p: &Path, workspace_root: &str) -> Drafts {
    let Ok(bytes) = fs::read(p) else { return Drafts::default() };
    let Ok(d) = serde_json::from_slice::<Drafts>(&bytes) else { return Drafts::default() };
    if d.workspace != workspace_key(workspace_root) {
        return Drafts::default();
    }
    d
}

/// Scrive atomicamente le bozze di `workspace_root` in `p` (file temporaneo + rename), aggiornando
/// versione e chiave del workspace. Se `drafts` è vuoto cancella il file (se c'era).
pub fn save_to(p: &Path, workspace_root: &str, drafts: &Drafts) -> io::Result<()> {
    if drafts.is_empty() {
        return match fs::remove_file(p) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(e),
        };
    }
    if let Some(dir) = p.parent() {
        fs::create_dir_all(dir)?;
    }
    let stored = Drafts {
        v: VERSION,
        workspace: workspace_key(workspace_root),
        drafts: drafts.drafts.clone(),
        templates: drafts.templates.clone(),
    };
    let text = serde_json::to_vec_pretty(&stored).map_err(io::Error::other)?;
    let tmp = tmp_path(p);
    if let Err(e) = fs::write(&tmp, text) {
        let _ = fs::remove_file(&tmp);
        return Err(e);
    }
    if let Err(e) = fs::rename(&tmp, p) {
        let _ = fs::remove_file(&tmp);
        return Err(e);
    }
    Ok(())
}

/// Carica le bozze del workspace dalla cartella dati; vuote se manca la cartella dati o il file.
pub fn load(workspace_root: &str) -> Drafts {
    Store::system().map(|s| s.load(workspace_root)).unwrap_or_default()
}

/// Salva le bozze del workspace nella cartella dati (vuote = cancella il file).
pub fn save(workspace_root: &str, drafts: &Drafts) -> Result<(), Error> {
    Store::system().ok_or(Error::NoDataDir)?.save(workspace_root, drafts)
}

/// Testo della bozza della destinazione `destination` nel workspace, se c'è.
pub fn load_draft(workspace_root: &str, destination: Destination) -> Option<String> {
    Store::system().and_then(|s| s.load_draft(workspace_root, destination))
}

/// Testo e template della bozza della destinazione `destination` nel workspace, se c'è.
pub fn load_draft_with_templates(
    workspace_root: &str,
    destination: Destination,
) -> Option<(String, Option<DraftTemplates>)> {
    Store::system().and_then(|s| s.load_draft_with_templates(workspace_root, destination))
}

/// Salva la bozza della destinazione (testo vuoto la cancella, con i suoi template); `true` se è
/// cambiato qualcosa. I template già salvati restano. Oltre 200 KB restituisce
/// [`Error::TooLarge`] senza toccare il file.
pub fn save_draft(
    workspace_root: &str,
    destination: Destination,
    text: &str,
) -> Result<bool, Error> {
    Store::system().ok_or(Error::NoDataDir)?.save_draft(workspace_root, destination, text)
}

/// Salva testo e template della bozza della destinazione (`#224`); testo vuoto la cancella.
/// Oltre 200 KB restituisce [`Error::TooLarge`] senza toccare il file.
pub fn save_draft_with_templates(
    workspace_root: &str,
    destination: Destination,
    text: &str,
    templates: &DraftTemplates,
) -> Result<bool, Error> {
    Store::system().ok_or(Error::NoDataDir)?.save_draft_with_templates(
        workspace_root,
        destination,
        text,
        templates,
    )
}

/// Cancella la bozza della destinazione (dopo un invio riuscito o «Scarta bozza»); `true` se
/// c'era. Se era l'ultima del workspace si cancella anche il file.
pub fn delete_draft(workspace_root: &str, destination: Destination) -> Result<bool, Error> {
    Store::system().ok_or(Error::NoDataDir)?.delete_draft(workspace_root, destination)
}

/// Cancella tutte le bozze del workspace; `true` se il file esisteva.
pub fn delete_workspace(workspace_root: &str) -> Result<bool, Error> {
    Store::system().ok_or(Error::NoDataDir)?.delete_workspace(workspace_root)
}

/// Cartella delle bozze usata dalle funzioni comode (sul disco vero) e dai test (cartella
/// temporanea, senza toccare `%LOCALAPPDATA%`).
#[derive(Clone, Debug)]
pub struct Store {
    dir: PathBuf,
}

impl Store {
    /// Cartella dati del sistema; `None` se `%LOCALAPPDATA%` manca.
    pub fn system() -> Option<Store> {
        dir().map(Store::new)
    }

    pub fn new(dir: impl Into<PathBuf>) -> Store {
        Store { dir: dir.into() }
    }

    pub fn path(&self, workspace_root: &str) -> PathBuf {
        path_in(&self.dir, workspace_root)
    }

    pub fn load(&self, workspace_root: &str) -> Drafts {
        load_from(&self.path(workspace_root), workspace_root)
    }

    pub fn save(&self, workspace_root: &str, drafts: &Drafts) -> Result<(), Error> {
        save_to(&self.path(workspace_root), workspace_root, drafts)?;
        Ok(())
    }

    pub fn load_draft(&self, workspace_root: &str, destination: Destination) -> Option<String> {
        self.load(workspace_root).get(destination).map(str::to_string)
    }

    pub fn load_draft_with_templates(
        &self,
        workspace_root: &str,
        destination: Destination,
    ) -> Option<(String, Option<DraftTemplates>)> {
        let drafts = self.load(workspace_root);
        let text = drafts.get(destination)?.to_string();
        Some((text, drafts.templates(destination).cloned()))
    }

    pub fn save_draft(
        &self,
        workspace_root: &str,
        destination: Destination,
        text: &str,
    ) -> Result<bool, Error> {
        let p = self.path(workspace_root);
        let mut drafts = load_from(&p, workspace_root);
        let changed = drafts.set(destination, text)?;
        if !changed {
            return Ok(false);
        }
        save_to(&p, workspace_root, &drafts)?;
        Ok(true)
    }

    pub fn save_draft_with_templates(
        &self,
        workspace_root: &str,
        destination: Destination,
        text: &str,
        templates: &DraftTemplates,
    ) -> Result<bool, Error> {
        let p = self.path(workspace_root);
        let mut drafts = load_from(&p, workspace_root);
        let changed = drafts.set_with_templates(destination, text, templates)?;
        if !changed {
            return Ok(false);
        }
        save_to(&p, workspace_root, &drafts)?;
        Ok(true)
    }

    pub fn delete_draft(
        &self,
        workspace_root: &str,
        destination: Destination,
    ) -> Result<bool, Error> {
        let p = self.path(workspace_root);
        let mut drafts = load_from(&p, workspace_root);
        if !drafts.remove(destination) {
            return Ok(false);
        }
        save_to(&p, workspace_root, &drafts)?;
        Ok(true)
    }

    pub fn delete_workspace(&self, workspace_root: &str) -> Result<bool, Error> {
        match fs::remove_file(self.path(workspace_root)) {
            Ok(()) => Ok(true),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
            Err(e) => Err(e.into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::prompt::draft;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("spritzer-test-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn file_names_are_stable_per_normalized_workspace() {
        assert_eq!(file_name(r"C:\Proj"), file_name("c:/proj/"));
        assert_eq!(file_name(r"C:\Proj"), file_name(r"\\?\C:\Proj"));
        assert_ne!(file_name(r"C:\Proj"), file_name(r"D:\Proj"));
        let n = file_name(r"C:\Proj");
        assert_eq!(n.len(), 21);
        assert!(n.ends_with(".json"));
        assert!(n[..16].bytes().all(|b| b.is_ascii_hexdigit()));
        assert_eq!(tmp_path(Path::new(r"C:\x\a.json")), PathBuf::from(r"C:\x\a.json.tmp"));
    }

    #[test]
    fn save_load_roundtrip_after_restart_with_debounce_pending() {
        let dir = temp_dir("prompt-drafts-restart");
        {
            let s = Store::new(&dir);
            assert!(s.save_draft(r"C:\Proj", 3, "prima bozza").unwrap());
            assert!(s.save_draft(r"C:\Proj", 3, "bozza aggiornata").unwrap());
            assert!(!s.save_draft(r"C:\Proj", 3, "bozza aggiornata").unwrap());
            let p = s.path(r"C:\Proj");
            assert!(!tmp_path(&p).exists(), "nessun file temporaneo rimasto");
            assert!(s.save_draft(r"C:\Proj", 8, "altra destinazione").unwrap());
        }
        // Nuovo Store come dopo un riavvio o un crash: si rilegge da disco.
        let s = Store::new(&dir);
        assert_eq!(s.load_draft(r"C:\Proj", 3).as_deref(), Some("bozza aggiornata"));
        assert_eq!(s.load_draft(r"C:\Proj", 8).as_deref(), Some("altra destinazione"));
        // Stesso workspace scritto in altro modo: stesso file.
        assert_eq!(s.load_draft("c:/proj/", 3).as_deref(), Some("bozza aggiornata"));
        // Dopo un invio riuscito si cancella solo la bozza inviata.
        assert!(s.delete_draft(r"C:\Proj", 3).unwrap());
        assert!(!s.delete_draft(r"C:\Proj", 3).unwrap());
        assert_eq!(s.load_draft(r"C:\Proj", 3), None);
        assert_eq!(s.load_draft(r"C:\Proj", 8).as_deref(), Some("altra destinazione"));
        // L'ultima bozza cancella anche il file.
        assert!(s.delete_draft(r"C:\Proj", 8).unwrap());
        assert!(!s.path(r"C:\Proj").exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn workspaces_and_destinations_are_separate() {
        let dir = temp_dir("prompt-drafts-separate");
        let s = Store::new(&dir);
        assert!(s.save_draft(r"C:\Uno", 1, "a").unwrap());
        assert!(s.save_draft(r"D:\Due", 1, "b").unwrap());
        assert_ne!(s.path(r"C:\Uno"), s.path(r"D:\Due"));
        assert_eq!(s.load_draft(r"C:\Uno", 1).as_deref(), Some("a"));
        assert_eq!(s.load_draft(r"D:\Due", 1).as_deref(), Some("b"));
        // Destinazioni diverse nello stesso workspace, nello stesso file.
        assert!(s.save_draft(r"C:\Uno", 2, "c").unwrap());
        assert_eq!(s.load_draft(r"C:\Uno", 1).as_deref(), Some("a"));
        assert_eq!(s.load_draft(r"C:\Uno", 2).as_deref(), Some("c"));
        assert_eq!(s.load(r"C:\Uno").len(), 2);
        assert_eq!(s.load(r"D:\Due").len(), 1);
        // Cancellare una bozza non tocca l'altra destinazione.
        assert!(s.delete_draft(r"C:\Uno", 1).unwrap());
        assert_eq!(s.load_draft(r"C:\Uno", 2).as_deref(), Some("c"));
        assert!(s.path(r"C:\Uno").exists());
        // Cancellare il workspace toglie tutto solo di lui.
        assert!(s.delete_workspace(r"C:\Uno").unwrap());
        assert!(!s.delete_workspace(r"C:\Uno").unwrap());
        assert!(s.load(r"C:\Uno").is_empty());
        assert_eq!(s.load_draft(r"D:\Due", 1).as_deref(), Some("b"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn templates_roundtrip_on_disk_with_two_templates_and_unknown_id() {
        let dir = temp_dir("prompt-drafts-templates");
        let two = DraftTemplates::new(vec!["bug".into(), "feature".into()], true);
        {
            let s = Store::new(&dir);
            assert!(s.save_draft_with_templates(r"C:\Proj", 3, "Richiesta", &two).unwrap());
            assert!(!s.save_draft_with_templates(r"C:\Proj", 3, "Richiesta", &two).unwrap());
            assert!(!tmp_path(&s.path(r"C:\Proj")).exists());
            // Un id sconosciuto resta nel file e viene ignorato dal ripristino dello stato.
            let unknown = DraftTemplates::new(
                vec!["sconosciuto".into(), "bug".into(), "bug".into(), "feature".into()],
                false,
            );
            assert!(s.save_draft_with_templates(r"C:\Proj", 4, "Altra", &unknown).unwrap());
        }
        // Nuovo Store come dopo un riavvio: si rilegge tutto da disco.
        let s = Store::new(&dir);
        let (text, templates) = s.load_draft_with_templates(r"C:\Proj", 3).unwrap();
        assert_eq!(text, "Richiesta");
        assert_eq!(templates, Some(two.clone()));
        let (text, templates) = s.load_draft_with_templates(r"C:\Proj", 4).unwrap();
        assert_eq!(text, "Altra");
        let templates = templates.unwrap();
        assert_eq!(templates.used, vec!["sconosciuto", "bug", "bug", "feature"]);
        assert!(!templates.open);
        // Un file di oggi (senza il campo templates) si legge senza errori.
        let p = s.path(r"C:\Proj");
        let old = serde_json::json!({
            "v": 1,
            "workspace": r"c:\proj",
            "drafts": {"3": "formato di oggi"},
        });
        fs::write(&p, serde_json::to_vec(&old).unwrap()).unwrap();
        let loaded = s.load(r"C:\Proj");
        assert_eq!(loaded.get(3), Some("formato di oggi"));
        assert_eq!(loaded.templates(3), None);
        assert_eq!(s.load_draft_with_templates(r"C:\Proj", 3), Some(("formato di oggi".into(), None)));

        // Salvare solo il testo non cancella i template già presenti.
        let s = Store::new(&dir);
        assert!(s.save_draft_with_templates(r"C:\Proj", 5, "testo", &two).unwrap());
        assert!(s.save_draft(r"C:\Proj", 5, "testo aggiornato").unwrap());
        assert_eq!(s.load_draft_with_templates(r"C:\Proj", 5), Some(("testo aggiornato".into(), Some(two.clone()))));

        // Dopo l'invio (o «Scarta bozza») la bozza sparisce con i suoi template.
        assert!(s.delete_draft(r"C:\Proj", 5).unwrap());
        assert_eq!(s.load_draft_with_templates(r"C:\Proj", 5), None);
        assert!(s.delete_workspace(r"C:\Proj").unwrap());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn templates_move_with_the_destination() {
        let dir = temp_dir("prompt-drafts-move");
        let s = Store::new(&dir);
        let two = DraftTemplates::new(vec!["feature".into(), "bug".into()], true);
        assert!(s.save_draft_with_templates(r"C:\Proj", 1, "stesso testo", &two).unwrap());
        // Cambio di destinazione: la bozza nuova porta testo e template, la vecchia sparisce.
        assert!(s.save_draft_with_templates(r"C:\Proj", 2, "stesso testo", &two).unwrap());
        assert!(s.delete_draft(r"C:\Proj", 1).unwrap());
        assert_eq!(s.load_draft_with_templates(r"C:\Proj", 1), None);
        let (text, templates) = s.load_draft_with_templates(r"C:\Proj", 2).unwrap();
        assert_eq!(text, "stesso testo");
        assert_eq!(templates, Some(two));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn limit_and_empty_text() {
        let dir = temp_dir("prompt-drafts-limit");
        let s = Store::new(&dir);
        assert!(s.save_draft(r"C:\Proj", 4, "piccola").unwrap());
        let big = "x".repeat(draft::MAX_BYTES + 1);
        assert!(matches!(s.save_draft(r"C:\Proj", 4, &big), Err(Error::TooLarge)));
        assert_eq!(s.load_draft(r"C:\Proj", 4).as_deref(), Some("piccola"));
        let exact = "x".repeat(draft::MAX_BYTES);
        assert!(s.save_draft(r"C:\Proj", 4, &exact).unwrap());
        assert_eq!(s.load_draft(r"C:\Proj", 4).map(|t| t.len()), Some(draft::MAX_BYTES));
        // Testo vuoto: cancella la bozza e il file rimasto vuoto.
        assert!(s.save_draft(r"C:\Proj", 4, "").unwrap());
        assert_eq!(s.load_draft(r"C:\Proj", 4), None);
        assert!(!s.path(r"C:\Proj").exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn missing_corrupt_or_foreign_file_gives_empty() {
        let dir = temp_dir("prompt-drafts-bad");
        let s = Store::new(&dir);
        assert!(s.load(r"C:\Proj").is_empty());
        assert_eq!(s.load_draft(r"C:\Proj", 1), None);
        fs::create_dir_all(&dir).unwrap();
        let p = s.path(r"C:\Proj");
        fs::write(&p, b"{ non json").unwrap();
        assert!(s.load(r"C:\Proj").is_empty());
        // File scritto per un altro workspace (collisione dell'hash nel nome): si ignora.
        let mut foreign = Drafts::new(r"D:\Altro");
        foreign.set(1, "x").unwrap();
        fs::write(&p, serde_json::to_vec(&foreign).unwrap()).unwrap();
        assert!(s.load(r"C:\Proj").is_empty());
        // Salvare sopra un file corrotto lo riscrive con il workspace giusto.
        fs::write(&p, b"rovinato").unwrap();
        assert!(s.save_draft(r"C:\Proj", 3, "nuova").unwrap());
        assert_eq!(s.load_draft(r"C:\Proj", 3).as_deref(), Some("nuova"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn write_errors_are_reported_without_tmp_left() {
        let base = temp_dir("prompt-drafts-ioerr");
        fs::create_dir_all(&base).unwrap();
        let blocker = base.join("non-cartella");
        fs::write(&blocker, b"x").unwrap();
        let s = Store::new(&blocker);
        assert!(matches!(s.save_draft(r"C:\Proj", 1, "testo"), Err(Error::Io(_))));
        assert!(matches!(s.delete_draft(r"C:\Proj", 1), Ok(false)));
        assert!(matches!(s.delete_workspace(r"C:\Proj"), Ok(false)));
        assert_eq!(Error::TooLarge.to_string(), "la bozza supera il limite di 200 KB");
        assert_eq!(Error::NoDataDir.to_string(), "LOCALAPPDATA non impostata");
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn save_to_is_atomic_and_overwrites() {
        let dir = temp_dir("prompt-drafts-atomic");
        let p = path_in(&dir, r"C:\Proj");
        let mut d = Drafts::new(r"C:\Proj");
        d.set(1, "uno").unwrap();
        save_to(&p, r"C:\Proj", &d).unwrap();
        assert!(!tmp_path(&p).exists());
        d.set(1, "due").unwrap();
        d.set(2, "tre").unwrap();
        save_to(&p, r"C:\Proj", &d).unwrap();
        assert!(!tmp_path(&p).exists());
        let back = load_from(&p, "c:/proj/");
        assert_eq!(back.v, VERSION);
        assert_eq!(back.workspace, r"c:\proj");
        assert_eq!(back.get(1), Some("due"));
        assert_eq!(back.get(2), Some("tre"));
        // Salvare un insieme vuoto cancella il file.
        save_to(&p, r"C:\Proj", &Drafts::new(r"C:\Proj")).unwrap();
        assert!(!p.exists());
        // Salvare di nuovo un insieme vuoto non dà errore.
        save_to(&p, r"C:\Proj", &Drafts::new(r"C:\Proj")).unwrap();
        let _ = fs::remove_dir_all(&dir);
    }
}
