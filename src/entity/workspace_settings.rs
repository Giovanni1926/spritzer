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
    /// Limiti di costo per prompt e per sessione (nella moneta dell'agente); vuoti = nessun
    /// limite.
    #[serde(default, skip_serializing_if = "BudgetLimits::is_empty")]
    pub budget: BudgetLimits,
    /// Parole ignorate dal controllo ortografico di questo workspace (in minuscolo).
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub spell_ignored: BTreeSet<String>,
    /// Scelte dell'ultima conversazione del workspace, con cui partono quelle nuove (#253).
    #[serde(skip_serializing_if = "Option::is_none", deserialize_with = "crate::entity::chat::start::lenient")]
    pub last_chat: Option<crate::entity::chat::start::LastChat>,
    /// Agenti del progetto spenti nell'ultima conversazione (#260); quelli nuovi partono accesi.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub agents_off: BTreeSet<String>,
}

impl WorkspaceSettings {
    /// Nessuna impostazione propria.
    pub fn is_empty(&self) -> bool {
        self.encoding.is_none()
            && self.file_encodings.is_empty()
            && self.budget.is_empty()
            && self.spell_ignored.is_empty()
            && self.last_chat.is_none()
            && self.agents_off.is_empty()
    }

    /// Limite di costo per prompt, se impostato a un valore finito e non negativo.
    pub fn prompt_max_cost_prompt(&self) -> Option<f64> {
        self.budget.prompt_limit()
    }

    /// Imposta (`Some`) o toglie (`None`) il limite di costo per prompt; un valore non finito o
    /// negativo toglie il limite. true se è cambiato qualcosa.
    pub fn set_prompt_max_cost_prompt(&mut self, limit: Option<f64>) -> bool {
        let limit = valid_cost(limit);
        let changed = self.budget.max_prompt != limit;
        self.budget.max_prompt = limit;
        changed
    }

    /// Limite di costo per sessione, se impostato a un valore finito e non negativo.
    pub fn prompt_max_cost_session(&self) -> Option<f64> {
        self.budget.session_limit()
    }

    /// Imposta (`Some`) o toglie (`None`) il limite di costo per sessione; un valore non finito o
    /// negativo toglie il limite. true se è cambiato qualcosa.
    pub fn set_prompt_max_cost_session(&mut self, limit: Option<f64>) -> bool {
        let limit = valid_cost(limit);
        let changed = self.budget.max_session != limit;
        self.budget.max_session = limit;
        changed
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

/// Un limite di costo vale solo se è un numero finito e non negativo; tutto il resto equivale a
/// nessun limite.
fn valid_cost(limit: Option<f64>) -> Option<f64> {
    limit.filter(|v| v.is_finite() && *v >= 0.0)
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
    fn agenti_spenti_ricordati_per_workspace() {
        let mut s = WorkspaceSettings::default();
        assert!(s.is_empty());
        s.agents_off.insert("documentatore".to_string());
        assert!(!s.is_empty());
        let json = serde_json::to_string(&s).unwrap();
        assert_eq!(json, r#"{"agents_off":["documentatore"]}"#);
        let back: WorkspaceSettings = serde_json::from_str(&json).unwrap();
        assert_eq!(back.agents_off, BTreeSet::from(["documentatore".to_string()]));
        let old: WorkspaceSettings = serde_json::from_str("{}").unwrap();
        assert!(old.agents_off.is_empty(), "un layout.json senza il campo parte con tutti accesi");
        assert_eq!(serde_json::to_string(&old).unwrap(), "{}");
    }

    #[test]
    fn round_trip() {
        let enc = Encoding::all()[1];
        let s = WorkspaceSettings {
            encoding: Some(enc.name().to_string()),
            file_encodings: BTreeMap::from([("src/a.txt".to_string(), "windows-1252".to_string())]),
            ..WorkspaceSettings::default()
        };
        let back: WorkspaceSettings = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
        assert_eq!(back, s);
        assert_eq!(back.default_encoding(), Some(enc));
    }

    /// Le scelte della finestra Prompt Cleaner salvate da una versione vecchia si leggono senza
    /// errori e spariscono al primo salvataggio; il resto del workspace resta.
    #[test]
    fn settings_of_the_removed_prompt_window_are_ignored() {
        let old: WorkspaceSettings = serde_json::from_str(
            r#"{"encoding":"utf-16le","prompt_lint_disabled":["verbi_vaghi"],"budget":{"max_prompt":0.5},
                "spell_ignored":["sccache"],"prompt_notes_ignored":[{"rule":"enfasi","excerpt":"subito"}]}"#,
        )
        .unwrap();
        assert_eq!(old.encoding.as_deref(), Some("utf-16le"));
        assert_eq!(old.budget.max_prompt, Some(0.5));
        assert!(old.spell_ignored.contains("sccache"));
        assert_eq!(serde_json::to_string(&old).unwrap(), r#"{"encoding":"utf-16le","budget":{"max_prompt":0.5},"spell_ignored":["sccache"]}"#);
        let only_old: WorkspaceSettings = serde_json::from_str(r#"{"prompt_lint_disabled":["enfasi"]}"#).unwrap();
        assert!(only_old.is_empty());
    }

    #[test]
    fn budget_is_persisted_in_layout_and_empty_is_omitted() {
        let mut s = WorkspaceSettings {
            budget: BudgetLimits { max_prompt: Some(0.5), max_session: None },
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
    fn prompt_cost_limits_validate_and_reset() {
        let mut s = WorkspaceSettings::default();
        assert_eq!(s.prompt_max_cost_prompt(), None);
        assert_eq!(s.prompt_max_cost_session(), None);
        assert!(s.set_prompt_max_cost_prompt(Some(0.5)));
        assert!(!s.set_prompt_max_cost_prompt(Some(0.5)));
        assert_eq!(s.budget.max_prompt, Some(0.5));
        assert!(s.set_prompt_max_cost_session(Some(120.0)));
        assert_eq!(s.prompt_max_cost_session(), Some(120.0));
        // Valori negativi, infiniti o NaN tolgono il limite; zero resta un limite valido.
        for bad in [Some(-1.0), Some(f64::INFINITY), Some(f64::NAN), None] {
            let mut t = s.clone();
            assert!(t.set_prompt_max_cost_prompt(bad));
            assert_eq!(t.budget.max_prompt, None, "{bad:?}");
            assert_eq!(t.prompt_max_cost_prompt(), None);
            assert!(!t.set_prompt_max_cost_prompt(bad));
        }
        let mut zero = s.clone();
        assert!(zero.set_prompt_max_cost_prompt(Some(0.0)));
        assert_eq!(zero.budget.max_prompt, Some(0.0));
        assert_eq!(zero.prompt_max_cost_prompt(), Some(0.0));
        // Scritto a mano nel layout.json con un valore non valido: nessun limite.
        let negative: WorkspaceSettings = serde_json::from_str("{\"budget\":{\"max_session\":-3}}").unwrap();
        assert_eq!(negative.prompt_max_cost_session(), None);
        assert!(!negative.is_empty());
        // Roundtrip JSON con tutti i campi della finestra del prompt.
        let json = serde_json::to_string(&s).unwrap();
        assert!(json.contains("\"budget\":{\"max_prompt\":0.5,\"max_session\":120.0}"), "{json}");
        let back: WorkspaceSettings = serde_json::from_str(&json).unwrap();
        assert_eq!(back, s);
        // Un layout.json vecchio senza chiavi: nessun limite e si può riscrivere vuoto.
        let old: WorkspaceSettings = serde_json::from_str("{}").unwrap();
        assert!(old.is_empty());
        assert_eq!(serde_json::to_string(&old).unwrap(), "{}");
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
