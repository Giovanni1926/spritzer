//! Lettura della configurazione installata di SQL Developer, DBeaver, WinSCP e MobaXterm, per
//! importarne le connessioni (il parsing e la mappatura sono in `src/entity/conn_import/`).
//!
//! Solo accesso al sistema: trova i file sotto `%APPDATA%` (per WinSCP legge le sessioni dal
//! registro e le riscrive come INI) e li restituisce come testo grezzo. Nessuna logica di dominio.

use crate::boundary::platform::conn_registry;
use crate::entity::conn_import::{self, Secrets, Source};
use std::path::{Path, PathBuf};

/// Stato rilevato di un'app per la schermata di scelta dell'importazione.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppProbe {
    pub source: Source,
    /// La configurazione dell'app è stata trovata sulla macchina.
    pub installed: bool,
    /// Quante connessioni sono leggibili nella configurazione trovata.
    pub connections: usize,
    /// Quante connessioni hanno una password salvata decifrabile.
    pub passwords: usize,
}

/// Testo della configurazione di uno strumento, più i dati che servono a decifrarne le password.
pub struct Readout {
    /// Contenuto da passare a `entity::conn_import::parse`.
    pub text: String,
    /// `db.system.id` di SQL Developer (per le password locali).
    pub sqldev_id: Option<String>,
    /// `credentials-config.json` cifrato di DBeaver.
    pub dbeaver_creds: Option<Vec<u8>>,
    /// `SessionP` di MobaXterm dal registro.
    pub mobaxterm_session_p: Option<String>,
    /// Password di MobaXterm dal registro (`HKCU\Software\Mobatek\MobaXterm\P`).
    pub mobaxterm_passwords: Vec<(String, String)>,
    /// Utente Windows corrente (per le password MobaXterm nel registro).
    pub sys_user: Option<String>,
    /// Nome computer Windows corrente (per le password MobaXterm nel registro).
    pub sys_host: Option<String>,
}

impl Readout {
    /// Costruisce [`Secrets`] da passare a `entity::conn_import::parse`.
    pub fn secrets(&self) -> Secrets<'_> {
        Secrets {
            user_password: None,
            sqldev_id: self.sqldev_id.as_deref(),
            dbeaver_creds: self.dbeaver_creds.as_deref(),
            mobaxterm_session_p: self.mobaxterm_session_p.as_deref(),
            mobaxterm_passwords: &self.mobaxterm_passwords,
            sys_user: self.sys_user.as_deref(),
            sys_host: self.sys_host.as_deref(),
        }
    }
}

fn appdata() -> Option<PathBuf> {
    std::env::var_os("APPDATA").map(PathBuf::from).filter(|p| p.is_dir())
}

/// Sottocartella più recente di `parent` il cui nome inizia con `prefix` (per `SQL Developer\
/// system<versione>` e `DBeaverData\workspace<n>`).
fn newest_child(parent: &Path, prefix: &str) -> Option<PathBuf> {
    std::fs::read_dir(parent)
        .ok()?
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().starts_with(prefix) && e.path().is_dir())
        .max_by_key(|e| e.metadata().and_then(|m| m.modified()).ok())
        .map(|e| e.path())
}

/// File `connections.json` di SQL Developer (installazione `system` più recente).
fn sqldev_dir() -> Option<PathBuf> {
    newest_child(&appdata()?.join("SQL Developer"), "system")
}

/// File `.dbeaver` del workspace DBeaver più recente.
fn dbeaver_dir() -> Option<PathBuf> {
    let base = appdata()?.join("DBeaverData");
    let ws = newest_child(&base, "workspace")?;
    Some(ws.join("General").join(".dbeaver"))
}

fn mobaxterm_ini() -> Option<PathBuf> {
    let p = appdata()?.join("MobaXterm").join("MobaXterm.ini");
    p.is_file().then_some(p)
}

/// Strumenti di cui si trova la configurazione, fra quelli di tipo `sql` o `ssh` secondo `sql`.
pub fn available(sql: bool) -> Vec<Source> {
    let mut out = Vec::new();
    if sql {
        if sqldev_dir().map(|d| d.join("o.jdeveloper.db.connection").join("connections.json").is_file()).unwrap_or(false) {
            out.push(Source::SqlDeveloper);
        }
        if dbeaver_dir().map(|d| d.join("data-sources.json").is_file()).unwrap_or(false) {
            out.push(Source::DBeaver);
        }
    } else {
        if conn_registry::winscp_sessions_present() {
            out.push(Source::WinScp);
        }
        if mobaxterm_ini().is_some() {
            out.push(Source::MobaXterm);
        }
    }
    out
}

/// Rileva stato, numero di connessioni e password di tutte le app supportate per SQL o SSH.
pub fn probe(sql: bool) -> Vec<AppProbe> {
    let found = available(sql);
    Source::all_for(sql)
        .iter()
        .map(|&source| {
            if !found.contains(&source) {
                return AppProbe { source, installed: false, connections: 0, passwords: 0 };
            }
            let (connections, passwords) = read(source)
                .ok()
                .and_then(|r| conn_import::parse(source, &r.text, r.secrets()).ok())
                .map(|imp| {
                    if sql {
                        (imp.sql.len(), imp.sql.iter().filter(|e| e.password.is_some()).count())
                    } else {
                        (imp.ssh.len(), imp.ssh.iter().filter(|e| e.password.is_some()).count())
                    }
                })
                .unwrap_or((0, 0));
            AppProbe { source, installed: true, connections, passwords }
        })
        .collect()
}

/// Legge la configurazione dello strumento installato.
pub fn read(source: Source) -> Result<Readout, String> {
    let miss = || crate::entity::i18n::fill("configurazione di {} non trovata", &[source.label()]);
    let empty = |text| Readout {
        text,
        sqldev_id: None,
        dbeaver_creds: None,
        mobaxterm_session_p: None,
        mobaxterm_passwords: Vec::new(),
        sys_user: None,
        sys_host: None,
    };
    match source {
        Source::SqlDeveloper => {
            let dir = sqldev_dir().ok_or_else(miss)?;
            let text = std::fs::read_to_string(dir.join("o.jdeveloper.db.connection").join("connections.json")).map_err(|e| e.to_string())?;
            let sqldev_id = std::fs::read_to_string(dir.join("o.sqldeveloper").join("product-preferences.xml")).ok().and_then(|xml| product_pref(&xml, "db.system.id"));
            Ok(Readout { sqldev_id, ..empty(text) })
        }
        Source::DBeaver => {
            let dir = dbeaver_dir().ok_or_else(miss)?;
            let text = std::fs::read_to_string(dir.join("data-sources.json")).map_err(|e| e.to_string())?;
            let dbeaver_creds = std::fs::read(dir.join("credentials-config.json")).ok();
            Ok(Readout { dbeaver_creds, ..empty(text) })
        }
        Source::MobaXterm => {
            let text = std::fs::read_to_string(mobaxterm_ini().ok_or_else(miss)?).map_err(|e| e.to_string())?;
            let (mobaxterm_session_p, mobaxterm_passwords) = conn_registry::mobaxterm_registry();
            let sys_user = std::env::var("USERNAME").ok().filter(|s| !s.is_empty());
            let sys_host = std::env::var("COMPUTERNAME").ok().filter(|s| !s.is_empty());
            Ok(Readout { mobaxterm_session_p, mobaxterm_passwords, sys_user, sys_host, ..empty(text) })
        }
        Source::WinScp => {
            let text = conn_registry::winscp_ini().ok_or_else(miss)?;
            Ok(empty(text))
        }
    }
}

/// Valore `v` della preferenza `n="<name>"` dentro `product-preferences.xml` di SQL Developer.
fn product_pref(xml: &str, name: &str) -> Option<String> {
    let needle = format!("n=\"{name}\"");
    let at = xml.find(&needle)?;
    let after = &xml[at + needle.len()..];
    let vq = after.find("v=\"")? + 3;
    let rest = &after[vq..];
    let end = rest.find('"')?;
    let v = rest[..end].trim();
    (!v.is_empty()).then(|| v.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preferenza_di_prodotto() {
        let xml = r#"<preferences><value n="other" v="x"/><value n="db.system.id" v="abc-123"/></preferences>"#;
        assert_eq!(product_pref(xml, "db.system.id").as_deref(), Some("abc-123"));
        assert_eq!(product_pref(xml, "assente"), None);
    }
}
