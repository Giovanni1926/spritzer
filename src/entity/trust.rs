//! Fiducia nelle cartelle per gli agenti delle conversazioni (#253): la risposta dell'utente a «Ti
//! fidi di questa cartella?». Gli agenti avviati in background non mostrano la propria domanda e
//! possono eseguire hook e server MCP del progetto.
//!
//! Vale **solo per la cartella esatta**: non si estende a quelle che contiene né a quelle che la
//! contengono. Le chiavi sono percorsi già risolti (`boundary::system::trust::folder_key`).
//! Tutto ciò che non è un «sì» scritto e leggibile vale «no».

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Versione del file.
pub const VERSION: u32 = 1;

/// Contenuto di `trusted-folders.json`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Book {
    pub v: u32,
    /// Percorso risolto → `true` se l'utente si fida, `false` se ha detto di no.
    pub folders: BTreeMap<String, bool>,
}

impl Book {
    /// Legge il file. Illeggibile, di un'altra versione o con un valore strano: nessuna risposta.
    pub fn parse(bytes: &[u8]) -> Book {
        serde_json::from_slice::<Book>(bytes).ok().filter(|b| b.v == VERSION).unwrap_or_default()
    }

    /// Risposta data per la cartella con chiave `key`; `None` se non è mai stata chiesta.
    pub fn answer(&self, key: &str) -> Option<bool> {
        self.folders.get(key).copied()
    }

    pub fn set(&mut self, key: String, trusted: bool) {
        self.v = VERSION;
        self.folders.insert(key, trusted);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn risposta_solo_per_la_cartella_esatta() {
        let mut b = Book::default();
        assert_eq!(b.answer("C:\\p"), None);
        b.set("C:\\p".into(), true);
        assert_eq!(b.answer("C:\\p"), Some(true));
        for other in ["C:\\", "C:\\p\\sotto", "C:\\p2", "C:\\P", ""] {
            assert_eq!(b.answer(other), None, "{other}");
        }
        b.set("C:\\p".into(), false);
        assert_eq!(b.answer("C:\\p"), Some(false));
        let back = Book::parse(&serde_json::to_vec(&b).unwrap());
        assert_eq!(back, b);
    }

    #[test]
    fn file_rovinato_o_strano_non_da_fiducia() {
        for bad in [
            &b""[..],
            b"{",
            b"[]",
            br#"{"folders":{"C:\\p":true}}"#,
            br#"{"v":2,"folders":{"C:\\p":true}}"#,
            br#"{"v":1,"folders":{"C:\\p":"true"}}"#,
            br#"{"v":1,"folders":{"C:\\p":true,"C:\\q":1}}"#,
        ] {
            assert_eq!(Book::parse(bad).answer("C:\\p"), None, "{}", String::from_utf8_lossy(bad));
        }
    }
}
