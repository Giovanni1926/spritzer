//! Impostazioni proprie di un workspace, salvate nel `layout.json` di Spritzer insieme alla tab
//! (niente file nella cartella del progetto). I campi vuoti non si scrivono, e un `layout.json`
//! senza impostazioni si legge con i valori predefiniti.

use crate::entity::text::encoding::Encoding;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct WorkspaceSettings {
    /// Codifica predefinita dei file (nome di [`Encoding::name`]); `None` = quella globale.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub encoding: Option<String>,
    /// Codifica scelta per singoli file: percorso relativo alla cartella del workspace (assoluto
    /// se fuori) → nome della codifica.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub file_encodings: BTreeMap<String, String>,
}

impl WorkspaceSettings {
    /// Nessuna impostazione propria.
    pub fn is_empty(&self) -> bool {
        self.encoding.is_none() && self.file_encodings.is_empty()
    }

    /// Codifica predefinita del workspace, se impostata e conosciuta.
    pub fn default_encoding(&self) -> Option<Encoding> {
        self.encoding.as_deref().and_then(Encoding::from_name)
    }

    /// Codifica predefinita effettiva: quella del workspace, altrimenti `global`.
    pub fn effective_encoding(&self, global: Encoding) -> Encoding {
        self.default_encoding().unwrap_or(global)
    }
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
        };
        let back: WorkspaceSettings = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
        assert_eq!(back, s);
        assert_eq!(back.default_encoding(), Some(enc));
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
}
