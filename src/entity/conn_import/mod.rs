//! Importazione di connessioni da altri strumenti (SQL Developer, DBeaver → SQL; WinSCP,
//! MobaXterm → SSH), sia da un file scelto dall'utente sia dalla configurazione installata.
//!
//! Solo dati e calcolo: ogni parser prende il testo della configurazione (lo legge chi chiama,
//! `src/boundary/system/conn_import.rs` o la finestra dei file) e lo mappa su [`SqlConnection`] e
//! [`SshConnection`] di Spritzer. La decifratura delle password, dove è possibile, è in
//! [`decrypt`]. Il formato nativo `.spritzer-connections` non passa di qui: resta in
//! [`crate::entity::conn_transfer`].

pub mod decrypt;
mod dbeaver;
mod mobaxterm;
mod sqldeveloper;
mod winscp;

use crate::entity::conn_transfer::{SqlExport, SshExport};

/// Strumento d'origine riconosciuto dal contenuto.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    SqlDeveloper,
    DBeaver,
    WinScp,
    MobaXterm,
}

impl Source {
    /// Nome mostrato all'utente.
    pub fn label(self) -> &'static str {
        match self {
            Source::SqlDeveloper => "SQL Developer",
            Source::DBeaver => "DBeaver",
            Source::WinScp => "WinSCP",
            Source::MobaXterm => "MobaXterm",
        }
    }

    /// Descrizione breve mostrata nella schermata di importazione.
    pub fn subtitle(self) -> &'static str {
        match self {
            Source::SqlDeveloper => "Oracle SQL Developer · connections.json e password salvate",
            Source::DBeaver => "DBeaver · data-sources.json e credenziali salvate",
            Source::WinScp => "WinSCP · sessioni dal registro e password salvate",
            Source::MobaXterm => "MobaXterm · segnalibri SSH e password salvate",
        }
    }

    /// Tutti gli strumenti supportati per SQL (`true`) o SSH (`false`).
    pub fn all_for(sql: bool) -> &'static [Source] {
        if sql { &[Source::SqlDeveloper, Source::DBeaver] } else { &[Source::WinScp, Source::MobaXterm] }
    }

    /// `true` se importa connessioni SQL (altrimenti SSH).
    pub fn is_sql(self) -> bool {
        matches!(self, Source::SqlDeveloper | Source::DBeaver)
    }
}

/// Dati accessori per decifrare le password, procurati da chi chiama (nessuno è obbligatorio:
/// senza, le connessioni si importano senza password).
#[derive(Clone, Copy, Default)]
pub struct Secrets<'a> {
    /// Password scelta dall'utente all'esportazione (file esportati e cifrati di SQL Developer).
    pub user_password: Option<&'a str>,
    /// `db.system.id` di SQL Developer, per le password della configurazione locale.
    pub sqldev_id: Option<&'a str>,
    /// Contenuto cifrato di `credentials-config.json` di DBeaver.
    pub dbeaver_creds: Option<&'a [u8]>,
    /// `SessionP` di MobaXterm letto dal registro (se assente da `MobaXterm.ini`).
    pub mobaxterm_session_p: Option<&'a str>,
    /// Coppie `(chiave, ciphertext)` lette dal registro `HKCU\Software\Mobatek\MobaXterm\P`.
    pub mobaxterm_passwords: &'a [(String, String)],
    /// Utente Windows corrente (per le password MobaXterm nel registro).
    pub sys_user: Option<&'a str>,
    /// Nome computer Windows corrente (per le password MobaXterm nel registro).
    pub sys_host: Option<&'a str>,
}

/// Risultato di un'importazione: connessioni pronte da fondere nella configurazione (le password,
/// se presenti, sono già in chiaro, pronte per la Gestione credenziali).
#[derive(Debug, Default, PartialEq)]
pub struct Imported {
    pub sql: Vec<SqlExport>,
    pub ssh: Vec<SshExport>,
    /// Quante connessioni avevano una password salvata che non si è potuta decifrare (versione
    /// non gestita, chiave locale assente, master password…): importate senza password.
    pub undecrypted: usize,
}

/// Riconosce lo strumento d'origine dal contenuto del file; `None` se non è nessuno di questi
/// (il chiamante prova prima il formato nativo `.spritzer-connections`).
pub fn detect(text: &str) -> Option<Source> {
    let t = text.trim_start_matches('\u{feff}').trim_start();
    if t.starts_with('{') {
        let v: serde_json::Value = serde_json::from_str(t).ok()?;
        let conns = v.get("connections")?;
        if conns.is_array() {
            return Some(Source::SqlDeveloper); // lista di {name, info:{...}}
        }
        if conns.is_object() {
            return Some(Source::DBeaver); // mappa id -> {provider, configuration}
        }
        return None;
    }
    // INI.
    let lower = t.to_ascii_lowercase();
    if lower.contains("[bookmarks") {
        return Some(Source::MobaXterm);
    }
    if lower.contains("[sessions\\") || lower.contains("hostname=") {
        return Some(Source::WinScp);
    }
    None
}

/// Mappa il file dello strumento `source` su connessioni di Spritzer.
pub fn parse(source: Source, text: &str, secrets: Secrets) -> Result<Imported, String> {
    match source {
        Source::SqlDeveloper => sqldeveloper::parse(text, secrets),
        Source::DBeaver => dbeaver::parse(text, secrets),
        Source::WinScp => winscp::parse(text),
        Source::MobaXterm => mobaxterm::parse(text, secrets),
    }
}

/// Colore ARGB come lo scrive Java (intero con segno a 32 bit, es. `-65536` = rosso) in `#rrggbb`.
/// Scarta il nero e i valori fuori scala (nessun colore scelto).
pub(crate) fn java_color(argb: i64) -> String {
    let rgb = (argb as u32) & 0x00ff_ffff;
    if rgb == 0 { String::new() } else { format!("#{rgb:06x}") }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn riconosce_i_formati() {
        assert_eq!(detect(r#"{"connections":[{"name":"a","info":{}}]}"#), Some(Source::SqlDeveloper));
        assert_eq!(detect(r#"{"folders":{},"connections":{"x":{}}}"#), Some(Source::DBeaver));
        assert_eq!(detect("[Bookmarks]\nSubRep=\n"), Some(Source::MobaXterm));
        assert_eq!(detect("[Sessions\\prod]\nHostName=h\n"), Some(Source::WinScp));
        assert_eq!(detect("HostName=h\n"), Some(Source::WinScp));
        assert_eq!(detect("niente"), None);
        assert_eq!(detect(r#"{"format":"spritzer-connections"}"#), None);
    }

    #[test]
    fn colore_java() {
        assert_eq!(java_color(-65536), "#ff0000"); // rosso
        assert_eq!(java_color(-16776961), "#0000ff"); // blu
        assert_eq!(java_color(0), "");
    }
}
