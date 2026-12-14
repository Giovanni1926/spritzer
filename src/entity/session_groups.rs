//! Gruppi delle sessioni degli agenti nella sezione SESSIONI dell'explorer: l'utente crea gruppi
//! con un nome e ci mette le sessioni. Gruppi e assegnazioni valgono per cartella del workspace e
//! si salvano in `%APPDATA%\spritzer\sessions.json` (lettura e scrittura in
//! `src/boundary/system/session_groups.rs`).
//!
//! Una sessione si identifica con la chiave `<agente>:<id>` ([`session_key`]), per esempio
//! `claude:6ce223b3-…` o `codex:abc-1`. Le operazioni qui sono pure: niente disco.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Versione del formato scritto da questa versione di spritzer.
pub const VERSION: u64 = 1;

/// Lunghezza massima del nome di un gruppo (caratteri).
pub const NAME_MAX: usize = 60;

/// Chiave di una sessione: agente (`claude`, `codex`) e id.
pub fn session_key(agent: &str, id: &str) -> String {
    format!("{agent}:{id}")
}

/// Chiave di una cartella: senza `\\?\`, barre rovesciate, niente separatore in coda, minuscole
/// (su Windows `C:\Proj` e `c:/proj/` sono la stessa cartella).
pub fn folder_key(cwd: &str) -> String {
    cwd.trim_start_matches(r"\\?\").replace('/', "\\").trim_end_matches('\\').to_lowercase()
}

/// Nome non accettabile per un gruppo.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NameError {
    /// Vuoto (o solo spazi).
    Empty,
    /// Esiste già un gruppo con questo nome (senza distinguere maiuscole e minuscole).
    Exists,
}

/// Nome ripulito: su una riga, spazi compressi, al più [`NAME_MAX`] caratteri.
pub fn clean_name(name: &str) -> Result<String, NameError> {
    let one = name.split_whitespace().collect::<Vec<_>>().join(" ");
    if one.is_empty() {
        return Err(NameError::Empty);
    }
    Ok(one.chars().take(NAME_MAX).collect())
}

/// Lunghezza massima del nome personalizzato di una sessione (caratteri).
pub const SESSION_NAME_MAX: usize = 120;

/// Un gruppo: nome e chiavi delle sessioni (in ordine di inserimento).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Group {
    pub name: String,
    pub sessions: Vec<String>,
}

/// Gruppi di una cartella, nell'ordine di creazione. Una sessione sta in al più un gruppo.
/// Contiene anche i nomi personalizzati delle sessioni (chiave sessione -> nome): valgono solo in
/// spritzer, i transcript degli agenti non si toccano.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct FolderGroups {
    pub groups: Vec<Group>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub names: BTreeMap<String, String>,
}

impl FolderGroups {
    /// Indice del gruppo con questo nome (senza distinguere maiuscole e minuscole).
    pub fn find(&self, name: &str) -> Option<usize> {
        let n = name.trim().to_lowercase();
        self.groups.iter().position(|g| g.name.to_lowercase() == n)
    }

    /// Indice del gruppo che contiene la sessione.
    pub fn group_of(&self, key: &str) -> Option<usize> {
        self.groups.iter().position(|g| g.sessions.iter().any(|k| k == key))
    }

    /// Nuovo gruppo vuoto in fondo. Restituisce il suo indice.
    pub fn create(&mut self, name: &str) -> Result<usize, NameError> {
        let name = clean_name(name)?;
        if self.find(&name).is_some() {
            return Err(NameError::Exists);
        }
        self.groups.push(Group { name, sessions: Vec::new() });
        Ok(self.groups.len() - 1)
    }

    /// Rinomina il gruppo `old`. Cambiare solo maiuscole/minuscole dello stesso nome è permesso.
    /// `Ok(false)` se il gruppo non esiste.
    pub fn rename(&mut self, old: &str, new: &str) -> Result<bool, NameError> {
        let new = clean_name(new)?;
        let Some(i) = self.find(old) else { return Ok(false) };
        if self.find(&new).is_some_and(|j| j != i) {
            return Err(NameError::Exists);
        }
        self.groups[i].name = new;
        Ok(true)
    }

    /// Elimina il gruppo: le sue sessioni tornano senza gruppo. True se esisteva.
    pub fn remove(&mut self, name: &str) -> bool {
        let Some(i) = self.find(name) else { return false };
        self.groups.remove(i);
        true
    }

    /// Mette la sessione nel gruppo `name` (togliendola dall'eventuale gruppo precedente).
    /// False se il gruppo non esiste o la sessione c'era già.
    pub fn assign(&mut self, key: &str, name: &str) -> bool {
        let Some(i) = self.find(name) else { return false };
        if self.groups[i].sessions.iter().any(|k| k == key) {
            return false;
        }
        self.unassign(key);
        self.groups[i].sessions.push(key.to_string());
        true
    }

    /// Toglie la sessione dal suo gruppo. True se ne aveva uno.
    pub fn unassign(&mut self, key: &str) -> bool {
        let mut any = false;
        for g in &mut self.groups {
            let before = g.sessions.len();
            g.sessions.retain(|k| k != key);
            any |= g.sessions.len() != before;
        }
        any
    }

    /// Nome personalizzato della sessione, se l'utente gliene ha dato uno.
    pub fn custom_name(&self, key: &str) -> Option<&str> {
        self.names.get(key).map(String::as_str)
    }

    /// Dà alla sessione il nome `name` (ripulito, su una riga, al più [`SESSION_NAME_MAX`]
    /// caratteri). Un nome vuoto o uguale al titolo originale `title` toglie il nome
    /// personalizzato. True se qualcosa è cambiato.
    pub fn rename_session(&mut self, key: &str, name: &str, title: &str) -> bool {
        let one: String = name.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(SESSION_NAME_MAX).collect();
        if one.is_empty() || one == title {
            return self.names.remove(key).is_some();
        }
        self.names.insert(key.to_string(), one.clone()).as_deref() != Some(one.as_str())
    }

    /// Toglie il nome personalizzato. True se c'era.
    pub fn clear_session_name(&mut self, key: &str) -> bool {
        self.names.remove(key).is_some()
    }

    pub fn is_empty(&self) -> bool {
        self.groups.is_empty() && self.names.is_empty()
    }
}

/// Tutti i gruppi salvati, per cartella ([`folder_key`]).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SessionGroups {
    pub v: u64,
    pub folders: BTreeMap<String, FolderGroups>,
}

impl SessionGroups {
    /// Gruppi della cartella (vuoti se non ce ne sono).
    pub fn folder(&self, cwd: &str) -> FolderGroups {
        self.folders.get(&folder_key(cwd)).cloned().unwrap_or_default()
    }

    /// Applica `f` ai gruppi della cartella; le cartelle rimaste senza gruppi spariscono dal file.
    /// Restituisce quello che restituisce `f`.
    pub fn edit<R>(&mut self, cwd: &str, f: impl FnOnce(&mut FolderGroups) -> R) -> R {
        let key = folder_key(cwd);
        let entry = self.folders.entry(key.clone()).or_default();
        let r = f(entry);
        if entry.is_empty() {
            self.folders.remove(&key);
        }
        r
    }

    /// Dimentica la sessione in tutte le cartelle (dopo averne eliminato il transcript).
    pub fn forget(&mut self, key: &str) -> bool {
        let mut any = false;
        for f in self.folders.values_mut() {
            any |= f.unassign(key);
            any |= f.clear_session_name(key);
        }
        any
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder() -> FolderGroups {
        let mut f = FolderGroups::default();
        f.create("Bug").unwrap();
        f.create("Feature").unwrap();
        f
    }

    #[test]
    fn keys() {
        assert_eq!(session_key("claude", "abc-1"), "claude:abc-1");
        assert_eq!(folder_key(r"C:\Work\Proj\"), folder_key("c:/work/proj"));
        assert_eq!(folder_key(r"\\?\C:\work"), r"c:\work");
    }

    #[test]
    fn names_are_cleaned_and_unique() {
        assert_eq!(clean_name("  a \n b  "), Ok("a b".into()));
        assert_eq!(clean_name("   "), Err(NameError::Empty));
        assert_eq!(clean_name(&"x".repeat(100)).unwrap().chars().count(), NAME_MAX);
        let mut f = folder();
        assert_eq!(f.create("bug"), Err(NameError::Exists));
        assert_eq!(f.create(""), Err(NameError::Empty));
        assert_eq!(f.create("Altro"), Ok(2));
        assert_eq!(f.find("FEATURE"), Some(1));
    }

    #[test]
    fn assign_moves_between_groups() {
        let mut f = folder();
        assert!(f.assign("claude:a", "Bug"));
        assert!(!f.assign("claude:a", "bug"), "già nel gruppo");
        assert!(f.assign("codex:x", "Bug"));
        assert_eq!(f.group_of("claude:a"), Some(0));
        // Spostata: sta in un solo gruppo.
        assert!(f.assign("claude:a", "Feature"));
        assert_eq!(f.group_of("claude:a"), Some(1));
        assert_eq!(f.groups[0].sessions, ["codex:x"]);
        assert!(!f.assign("claude:b", "inesistente"));
        assert_eq!(f.group_of("claude:b"), None);
        assert!(f.unassign("claude:a"));
        assert!(!f.unassign("claude:a"));
        assert_eq!(f.group_of("claude:a"), None);
    }

    #[test]
    fn rename_and_remove() {
        let mut f = folder();
        f.assign("claude:a", "Bug");
        assert_eq!(f.rename("Bug", "Feature"), Err(NameError::Exists));
        assert_eq!(f.rename("Bug", "  "), Err(NameError::Empty));
        assert_eq!(f.rename("Bug", "BUG"), Ok(true), "solo maiuscole: permesso");
        assert_eq!(f.rename("bug", "Errori"), Ok(true));
        assert_eq!(f.rename("nessuno", "x"), Ok(false));
        assert_eq!(f.groups[0].name, "Errori");
        assert_eq!(f.group_of("claude:a"), Some(0));
        // Eliminare il gruppo lascia le sessioni senza gruppo.
        assert!(f.remove("errori"));
        assert!(!f.remove("errori"));
        assert_eq!(f.group_of("claude:a"), None);
        assert_eq!(f.groups.len(), 1);
    }

    #[test]
    fn folders_are_separate_and_tidy() {
        let mut g = SessionGroups::default();
        g.edit(r"C:\p", |f| {
            f.create("A").unwrap();
            f.assign("claude:a", "A")
        });
        assert_eq!(g.folder("c:/p/").groups.len(), 1);
        assert!(g.folder(r"C:\altro").is_empty());
        // Una cartella senza più gruppi sparisce.
        g.edit(r"C:\p", |f| f.remove("A"));
        assert!(g.folders.is_empty());
        g.edit(r"C:\altro", |f| f.create("x").map(|_| ())).unwrap();
        // Leggere una cartella non la crea.
        let _ = g.folder(r"C:\terza");
        assert_eq!(g.folders.len(), 1);
    }

    #[test]
    fn forget_removes_everywhere() {
        let mut g = SessionGroups::default();
        g.edit("C:\\p", |f| {
            f.create("A").unwrap();
            f.assign("claude:a", "A");
        });
        g.edit("C:\\q", |f| {
            f.create("B").unwrap();
            f.assign("claude:a", "B");
        });
        assert!(g.forget("claude:a"));
        assert!(!g.forget("claude:a"));
        assert_eq!(g.folder("C:\\p").group_of("claude:a"), None);
        assert_eq!(g.folder("C:\\q").groups.len(), 1, "il gruppo resta, anche vuoto");
    }

    #[test]
    fn session_names() {
        let mut f = FolderGroups::default();
        assert_eq!(f.custom_name("claude:a"), None);
        assert!(f.rename_session("claude:a", "  Mio \n nome ", "titolo"));
        assert_eq!(f.custom_name("claude:a"), Some("Mio nome"));
        assert!(!f.rename_session("claude:a", "Mio nome", "titolo"), "già così");
        assert!(f.rename_session("claude:a", "Altro", "titolo"));
        // Uguale al titolo originale o vuoto: toglie il nome.
        assert!(f.rename_session("claude:a", "titolo", "titolo"));
        assert_eq!(f.custom_name("claude:a"), None);
        assert!(!f.rename_session("claude:a", "  ", "titolo"));
        f.rename_session("claude:a", "x", "t");
        assert!(f.rename_session("claude:a", "", "t"));
        f.rename_session("claude:a", &"y".repeat(500), "t");
        assert_eq!(f.custom_name("claude:a").unwrap().chars().count(), SESSION_NAME_MAX);
        assert!(f.clear_session_name("claude:a"));
        assert!(!f.clear_session_name("claude:a"));
    }

    #[test]
    fn names_keep_folder_and_forget_clears_them() {
        let mut g = SessionGroups::default();
        g.edit(r"C:\p", |f| f.rename_session("codex:x", "Nome", "t"));
        assert_eq!(g.folders.len(), 1, "una cartella con soli nomi resta");
        assert_eq!(g.folder(r"C:\p").custom_name("codex:x"), Some("Nome"));
        assert!(g.forget("codex:x"));
        assert!(g.folder(r"C:\p").names.is_empty());
        g.edit(r"C:\p", |_| {});
        assert!(g.folders.is_empty(), "senza gruppi né nomi la cartella sparisce");
    }

    #[test]
    fn names_serialization() {
        let mut g = SessionGroups { v: VERSION, ..Default::default() };
        g.edit(r"C:\Proj", |f| f.rename_session("claude:a", "Nome", "t"));
        let text = serde_json::to_string(&g).unwrap();
        assert!(text.contains(r#""names":{"claude:a":"Nome"}"#), "{text}");
        assert_eq!(serde_json::from_str::<SessionGroups>(&text).unwrap(), g);
        // Senza nomi il campo non si scrive; un file vecchio senza `names` si legge.
        let mut h = SessionGroups::default();
        h.edit(r"C:\Proj", |f| f.create("A").map(|_| ())).unwrap();
        assert!(!serde_json::to_string(&h).unwrap().contains("names"));
        let old: SessionGroups = serde_json::from_str(r#"{"v":1,"folders":{"c:\\p":{"groups":[{"name":"A","sessions":["claude:a"]}]}}}"#).unwrap();
        assert!(old.folder(r"C:\p").names.is_empty());
    }

    #[test]
    fn serialization_roundtrip_and_defaults() {
        let mut g = SessionGroups { v: VERSION, ..Default::default() };
        g.edit(r"C:\Proj", |f| {
            f.create("Bug").unwrap();
            f.assign("codex:x", "Bug");
        });
        let text = serde_json::to_string(&g).unwrap();
        assert!(text.contains(r#""c:\\proj""#), "{text}");
        assert!(text.contains(r#""codex:x""#), "{text}");
        let back: SessionGroups = serde_json::from_str(&text).unwrap();
        assert_eq!(back, g);
        // Campi mancanti: valori predefiniti (file vecchi o scritti a mano).
        let back: SessionGroups = serde_json::from_str(r#"{"folders":{"c:\\p":{"groups":[{"name":"A"}]}}}"#).unwrap();
        assert_eq!(back.v, 0);
        assert_eq!(back.folder("C:\\p").groups, [Group { name: "A".into(), sessions: vec![] }]);
        let empty: SessionGroups = serde_json::from_str("{}").unwrap();
        assert_eq!(empty, SessionGroups::default());
    }
}
