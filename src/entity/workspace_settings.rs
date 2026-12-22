//! Impostazioni proprie di un workspace, salvate nel `layout.json` di Spritzer insieme alla tab
//! (niente file nella cartella del progetto). I campi vuoti non si scrivono, e un `layout.json`
//! senza impostazioni si legge con i valori predefiniti.

use crate::entity::prompt::budget::BudgetLimits;
use crate::entity::text::encoding::Encoding;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WorkspaceSettings {
    /// Codifica predefinita dei file (nome di [`Encoding::name`]); `None` = quella globale.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub encoding: Option<String>,
    /// Codifica scelta per singoli file: percorso relativo alla cartella del workspace (assoluto
    /// se fuori) → nome della codifica.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub file_encodings: BTreeMap<String, String>,
<<<<<<< HEAD
<<<<<<< HEAD
    /// Regole del lint del prompt spente in questo workspace: identificatori stabili delle regole
    /// (`entity::prompt::lint::RuleId::id`). Si riaccendono dalle impostazioni del workspace.
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub prompt_lint_disabled: BTreeSet<String>,
=======
    /// Limiti di costo per prompt e per sessione (nella moneta dell'agente); vuoti = nessun
    /// limite.
    #[serde(skip_serializing_if = "BudgetLimits::is_empty")]
    pub budget: BudgetLimits,
>>>>>>> feature/186-budget
=======
    /// Parole ignorate dal controllo ortografico di questo workspace (in minuscolo).
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub spell_ignored: BTreeSet<String>,
>>>>>>> feature/188-ortografia
}

impl WorkspaceSettings {
    /// Nessuna impostazione propria.
    pub fn is_empty(&self) -> bool {
<<<<<<< HEAD
<<<<<<< HEAD
        self.encoding.is_none() && self.file_encodings.is_empty() && self.prompt_lint_disabled.is_empty()
    }

    /// La regola del lint del prompt è spenta in questo workspace.
    pub fn prompt_lint_rule_disabled(&self, id: &str) -> bool {
        self.prompt_lint_disabled.contains(id)
    }

    /// Spegne (`true`) o riaccende (`false`) la regola del lint del prompt `id`; true se è
    /// cambiato qualcosa.
    pub fn set_prompt_lint_rule_disabled(&mut self, id: &str, disabled: bool) -> bool {
        if disabled {
            self.prompt_lint_disabled.insert(id.to_string())
        } else {
            self.prompt_lint_disabled.remove(id)
        }
=======
        self.encoding.is_none() && self.file_encodings.is_empty() && self.budget.is_empty()
>>>>>>> feature/186-budget
=======
        self.encoding.is_none() && self.file_encodings.is_empty() && self.spell_ignored.is_empty()
>>>>>>> feature/188-ortografia
    }

    /// Codifica predefinita del workspace, se impostata e conosciuta.
    pub fn default_encoding(&self) -> Option<Encoding> {
        self.encoding.as_deref().and_then(Encoding::from_name)
    }

    /// Codifica predefinita effettiva: quella del workspace, altrimenti `global`.
    pub fn effective_encoding(&self, global: Encoding) -> Encoding {
        self.default_encoding().unwrap_or(global)
    }

    /// Ricorda (`Some`) o dimentica (`None`) la codifica del file `path` (assoluto) nel workspace
    /// con cartella `root`. true se è cambiato qualcosa.
    pub fn set_file_encoding(&mut self, root: &str, path: &str, enc: Option<Encoding>) -> bool {
        let key = file_key(root, path);
        match enc {
            Some(e) => self.file_encodings.insert(key, e.name().to_string()).as_deref() != Some(e.name()),
            None => self.file_encodings.remove(&key).is_some(),
        }
    }

    /// Codifiche ricordate per file, con chiave il percorso assoluto normalizzato
    /// ([`norm_path`]); le codifiche sconosciute si saltano.
    pub fn file_encodings_abs(&self, root: &str) -> HashMap<String, Encoding> {
        self.file_encodings
            .iter()
            .filter_map(|(k, v)| {
                let enc = Encoding::from_name(v)?;
                let abs = if is_absolute(k) { k.clone() } else { format!("{}/{k}", root.trim_end_matches(['/', '\\'])) };
                Some((norm_path(&abs), enc))
            })
            .collect()
    }
}

/// Percorso confrontabile: `/` come separatore, minuscole (file system Windows), senza `/` finale.
pub fn norm_path(p: &str) -> String {
    p.replace('\\', "/").trim_end_matches('/').to_lowercase()
}

fn is_absolute(p: &str) -> bool {
    let b = p.as_bytes();
    p.starts_with('/') || p.starts_with('\\') || (b.len() >= 2 && b[1] == b':')
}

/// Chiave di `file_encodings`: percorso relativo a `root` con `/` se `path` è dentro, altrimenti
/// il percorso assoluto (con `/`).
pub fn file_key(root: &str, path: &str) -> String {
    let p = path.replace('\\', "/");
    let r = root.replace('\\', "/");
    let r = r.trim_end_matches('/');
    if !r.is_empty()
        && p.len() > r.len() + 1
        && p.is_char_boundary(r.len())
        && p[..r.len()].eq_ignore_ascii_case(r)
        && p.as_bytes()[r.len()] == b'/'
    {
        return p[r.len() + 1..].to_string();
    }
    p
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_serializes_to_empty_object_and_back() {
        let s = WorkspaceSettings::default();
        assert!(s.is_empty());
        assert_eq!(serde_json::to_string(&s).unwrap(), "{}");
        assert_eq!(serde_json::from_str::<WorkspaceSettings>("{}").unwrap(), s);
    }

    #[test]
    fn round_trip() {
        let enc = Encoding::all()[1];
        let s = WorkspaceSettings {
            encoding: Some(enc.name().to_string()),
            file_encodings: BTreeMap::from([("src/a.txt".to_string(), "windows-1252".to_string())]),
<<<<<<< HEAD
<<<<<<< HEAD
            ..WorkspaceSettings::default()
=======
            ..Default::default()
>>>>>>> feature/186-budget
=======
            spell_ignored: BTreeSet::from(["qwerty".to_string()]),
>>>>>>> feature/188-ortografia
        };
        let back: WorkspaceSettings = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
        assert_eq!(back, s);
        assert_eq!(back.default_encoding(), Some(enc));
    }

    #[test]
    fn budget_is_persisted_in_layout_and_empty_is_omitted() {
        let mut s = WorkspaceSettings {
            budget: crate::entity::prompt::budget::BudgetLimits { max_prompt: Some(0.5), max_session: None },
            ..Default::default()
        };
        let json = serde_json::to_string(&s).unwrap();
        assert_eq!(json, r#"{"budget":{"max_prompt":0.5}}"#);
        assert!(!s.is_empty());
        let back: WorkspaceSettings = serde_json::from_str(&json).unwrap();
        assert_eq!(back, s);
        s.budget.max_session = Some(5.0);
        let json = serde_json::to_string(&s).unwrap();
        let back: WorkspaceSettings = serde_json::from_str(&json).unwrap();
        assert_eq!(back.budget.max_session, Some(5.0));
        s.budget = Default::default();
        assert!(s.is_empty());
        assert_eq!(serde_json::to_string(&s).unwrap(), "{}");
    }

    #[test]
    fn effective_encoding_falls_back_to_global() {
        let global = Encoding::fallback_default();
        let other = *Encoding::all().iter().find(|e| **e != global).unwrap();
        let mut s = WorkspaceSettings::default();
        assert_eq!(s.effective_encoding(global), global);
        s.encoding = Some("sconosciuta".into());
        assert_eq!(s.effective_encoding(global), global);
        s.encoding = Some(other.name().into());
        assert_eq!(s.effective_encoding(global), other);
    }

    #[test]
    fn file_keys_relative_inside_absolute_outside() {
        assert_eq!(file_key("C:\\ws\\prog", "C:\\ws\\prog\\src\\a.txt"), "src/a.txt");
        assert_eq!(file_key("c:/WS/prog/", "C:\\ws\\prog\\b.txt"), "b.txt");
        assert_eq!(file_key("C:\\ws\\prog", "C:\\ws\\progetto\\b.txt"), "C:/ws/progetto/b.txt");
        assert_eq!(file_key("C:\\ws\\prog", "D:\\x.txt"), "D:/x.txt");
    }

    #[test]
    fn prompt_lint_rules_turn_off_and_on_per_workspace() {
        let mut s = WorkspaceSettings::default();
        assert!(s.is_empty());
        assert!(!s.prompt_lint_rule_disabled("riferimenti_non_risolti"));
        assert!(s.set_prompt_lint_rule_disabled("riferimenti_non_risolti", true));
        assert!(!s.set_prompt_lint_rule_disabled("riferimenti_non_risolti", true));
        assert!(s.prompt_lint_rule_disabled("riferimenti_non_risolti"));
        assert!(!s.is_empty());
        let json = serde_json::to_string(&s).unwrap();
        assert!(json.contains("\"prompt_lint_disabled\":[\"riferimenti_non_risolti\"]"), "{json}");
        let back: WorkspaceSettings = serde_json::from_str(&json).unwrap();
        assert_eq!(back, s);
        // Un altro workspace non ha la regola spenta.
        assert!(!WorkspaceSettings::default().prompt_lint_rule_disabled("riferimenti_non_risolti"));
        // Un layout.json senza il campo si legge con l'insieme vuoto.
        let old: WorkspaceSettings = serde_json::from_str("{\"encoding\":\"utf-16le\"}").unwrap();
        assert!(old.prompt_lint_disabled.is_empty());
        assert!(s.set_prompt_lint_rule_disabled("riferimenti_non_risolti", false));
        assert!(!s.set_prompt_lint_rule_disabled("riferimenti_non_risolti", false));
        assert!(s.is_empty());
    }

    #[test]
    fn set_file_encoding_adds_and_removes() {
        let w = Encoding::fallback_default();
        let mut s = WorkspaceSettings::default();
        assert!(s.set_file_encoding("C:\\ws", "C:\\ws\\a.txt", Some(w)));
        assert!(!s.set_file_encoding("C:\\ws", "C:\\ws\\a.txt", Some(w)));
        assert!(s.set_file_encoding("C:\\ws", "D:\\b.txt", Some(Encoding::Utf16Le)));
        assert_eq!(s.file_encodings.get("a.txt").map(String::as_str), Some(w.name()));
        let abs = s.file_encodings_abs("C:\\ws");
        assert_eq!(abs.get(&norm_path("C:\\WS\\A.txt")), Some(&w));
        assert_eq!(abs.get(&norm_path("d:/b.txt")), Some(&Encoding::Utf16Le));
        assert!(s.set_file_encoding("C:\\ws", "C:\\ws\\a.txt", None));
        assert!(!s.set_file_encoding("C:\\ws", "C:\\ws\\a.txt", None));
        assert_eq!(s.file_encodings.len(), 1);
    }
}
