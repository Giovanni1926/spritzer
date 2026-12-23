//! Lettura della configurazione installata di SQL Developer, DBeaver, WinSCP e MobaXterm, per
//! importarne le connessioni (il parsing e la mappatura sono in `src/entity/conn_import/`).
//!
//! Solo accesso al sistema: trova i file sotto `%APPDATA%` (per WinSCP legge le sessioni dal
//! registro e le riscrive come INI) e li restituisce come testo grezzo. Nessuna logica di dominio.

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
        if winscp_sessions_present() {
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
            let (mobaxterm_session_p, mobaxterm_passwords) = mobaxterm_registry();
            let sys_user = std::env::var("USERNAME").ok().filter(|s| !s.is_empty());
            let sys_host = std::env::var("COMPUTERNAME").ok().filter(|s| !s.is_empty());
            Ok(Readout { mobaxterm_session_p, mobaxterm_passwords, sys_user, sys_host, ..empty(text) })
        }
        Source::WinScp => {
            let text = winscp_ini().ok_or_else(miss)?;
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

// --------------------------------------------------------- WinSCP (registro)

const WINSCP_KEY: windows::core::PCWSTR = windows::core::w!("Software\\Martin Prikryl\\WinSCP 2\\Sessions");

fn winscp_sessions_present() -> bool {
    use windows::Win32::System::Registry::{HKEY, HKEY_CURRENT_USER, KEY_READ, RegCloseKey, RegOpenKeyExW};
    let mut key = HKEY::default();
    let ok = unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, WINSCP_KEY, None, KEY_READ, &mut key) }.is_ok();
    if ok {
        let _ = unsafe { RegCloseKey(key) };
    }
    ok
}

/// Sessioni di WinSCP dal registro HKCU, riscritte come INI `[Sessions\<nome>]` così che le legga
/// lo stesso parser dei file (`entity::conn_import::winscp`). `None` se non c'è la chiave.
fn winscp_ini() -> Option<String> {
    use windows::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, KEY_READ, RRF_RT_REG_DWORD, RRF_RT_REG_SZ, RegCloseKey, RegEnumKeyExW, RegGetValueW, RegOpenKeyExW,
    };
    use windows::core::{PCWSTR, PWSTR};

    let read_sz = |key: HKEY, value: PCWSTR| -> Option<String> {
        let mut buf = [0u16; 1024];
        let mut len = (buf.len() * 2) as u32;
        let r = unsafe { RegGetValueW(key, PCWSTR::null(), value, RRF_RT_REG_SZ, None, Some(buf.as_mut_ptr() as _), Some(&mut len)) };
        if r.is_err() {
            return None;
        }
        let n = (len as usize / 2).min(buf.len());
        Some(String::from_utf16_lossy(&buf[..n]).trim_end_matches('\0').to_string())
    };
    let read_dword = |key: HKEY, value: PCWSTR| -> Option<u32> {
        let mut v = 0u32;
        let mut len = 4u32;
        let r = unsafe { RegGetValueW(key, PCWSTR::null(), value, RRF_RT_REG_DWORD, None, Some(&mut v as *mut u32 as _), Some(&mut len)) };
        r.is_ok().then_some(v)
    };

    let mut root = HKEY::default();
    if unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, WINSCP_KEY, None, KEY_READ, &mut root) }.is_err() {
        return None;
    }
    let mut ini = String::new();
    for i in 0.. {
        let mut name = [0u16; 512];
        let mut len = name.len() as u32;
        if unsafe { RegEnumKeyExW(root, i, Some(PWSTR(name.as_mut_ptr())), &mut len, None, None, None, None) }.is_err() {
            break;
        }
        let session = String::from_utf16_lossy(&name[..len as usize]);
        let sub: Vec<u16> = session.encode_utf16().chain(Some(0)).collect();
        let mut sk = HKEY::default();
        if unsafe { RegOpenKeyExW(root, PCWSTR(sub.as_ptr()), None, KEY_READ, &mut sk) }.is_err() {
            continue;
        }
        let host = read_sz(sk, windows::core::w!("HostName")).unwrap_or_default();
        if !host.trim().is_empty() {
            ini.push_str(&format!("[Sessions\\{session}]\n"));
            ini.push_str(&format!("HostName={host}\n"));
            if let Some(u) = read_sz(sk, windows::core::w!("UserName")) {
                ini.push_str(&format!("UserName={u}\n"));
            }
            if let Some(p) = read_dword(sk, windows::core::w!("PortNumber")) {
                ini.push_str(&format!("PortNumber={p}\n"));
            }
            if let Some(k) = read_sz(sk, windows::core::w!("PublicKeyFile")) {
                ini.push_str(&format!("PublicKeyFile={k}\n"));
            }
            if let Some(d) = read_sz(sk, windows::core::w!("RemoteDirectory")) {
                ini.push_str(&format!("RemoteDirectory={d}\n"));
            }
            if let Some(pw) = read_sz(sk, windows::core::w!("Password")) {
                ini.push_str(&format!("Password={pw}\n"));
            }
            ini.push('\n');
        }
        let _ = unsafe { RegCloseKey(sk) };
    }
    let _ = unsafe { RegCloseKey(root) };
    Some(ini)
}

// ------------------------------------------------------ MobaXterm (registro)

const MOBA_KEY: windows::core::PCWSTR = windows::core::w!("Software\\Mobatek\\MobaXterm");
const MOBA_PASSWORDS_KEY: windows::core::PCWSTR = windows::core::w!("Software\\Mobatek\\MobaXterm\\P");

/// Legge `SessionP` e le password salvate nel registro dall'edizione installer di MobaXterm.
fn mobaxterm_registry() -> (Option<String>, Vec<(String, String)>) {
    use windows::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, KEY_READ, REG_SZ, RRF_RT_REG_SZ, RegCloseKey, RegEnumValueW, RegGetValueW, RegOpenKeyExW,
    };
    use windows::core::{PCWSTR, PWSTR};

    let mut session_p = None;
    let mut root = HKEY::default();
    if unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, MOBA_KEY, None, KEY_READ, &mut root) }.is_ok() {
        let mut buf = [0u16; 512];
        let mut len = (buf.len() * 2) as u32;
        if unsafe { RegGetValueW(root, PCWSTR::null(), windows::core::w!("SessionP"), RRF_RT_REG_SZ, None, Some(buf.as_mut_ptr() as _), Some(&mut len)) }.is_ok() {
            let n = (len as usize / 2).min(buf.len());
            let s = String::from_utf16_lossy(&buf[..n]).trim_end_matches('\0').to_string();
            if !s.is_empty() {
                session_p = Some(s);
            }
        }
        let _ = unsafe { RegCloseKey(root) };
    }

    let mut passwords = Vec::new();
    let mut pk = HKEY::default();
    if unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, MOBA_PASSWORDS_KEY, None, KEY_READ, &mut pk) }.is_ok() {
        for i in 0.. {
            let mut name = [0u16; 512];
            let mut name_len = name.len() as u32;
            let mut ty = 0u32;
            let mut data = [0u8; 2048];
            let mut data_len = data.len() as u32;
            let r = unsafe { RegEnumValueW(pk, i, Some(PWSTR(name.as_mut_ptr())), &mut name_len, None, Some(&mut ty), Some(data.as_mut_ptr()), Some(&mut data_len)) };
            if r.is_err() {
                break;
            }
            if ty == REG_SZ.0 && data_len >= 2 {
                let k = String::from_utf16_lossy(&name[..name_len as usize]);
                let units: Vec<u16> = data[..data_len as usize].as_chunks::<2>().0.iter().map(|b| u16::from_le_bytes(*b)).collect();
                let v = String::from_utf16_lossy(&units).trim_end_matches('\0').to_string();
                if !k.is_empty() && !v.is_empty() {
                    passwords.push((k, v));
                }
            }
        }
        let _ = unsafe { RegCloseKey(pk) };
    }

    (session_p, passwords)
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
