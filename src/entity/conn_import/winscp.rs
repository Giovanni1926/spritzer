//! Parser delle sessioni di WinSCP, in formato INI (`WinSCP.ini`, o sintetizzato dal registro in
//! `src/boundary/system/conn_import.rs`). Diventano connessioni SSH di Spritzer.
//!
//! Sezioni `[Sessions\<nome>]` con nome codificato (`%XX`) e `/` come separatore di cartella.
//! Chiavi: `HostName`, `PortNumber` (default 22), `UserName`, `PublicKeyFile` (→ `identity_file`),
//! `RemoteDirectory`, `Password` (offuscata, vedi [`super::decrypt::winscp_password`]).

use super::{Imported, decrypt};
use crate::entity::conn_transfer::SshExport;
use crate::entity::ssh::SshConnection;

/// Decodifica `%XX` di WinSCP (il resto è già testo).
fn decode(name: &str) -> String {
    let b = name.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() && let Ok(v) = u8::from_str_radix(&name[i + 1..i + 3], 16) {
            out.push(v);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

pub fn parse(text: &str) -> Result<Imported, String> {
    let mut out = Imported::default();
    let mut section: Option<String> = None;
    let mut cur: Vec<(String, String)> = Vec::new();
    let flush = |section: &Option<String>, cur: &mut Vec<(String, String)>, out: &mut Imported| {
        let Some(sec) = section else {
            cur.clear();
            return;
        };
        // `Sessions\path/name` → gruppo = path, nome = ultimo segmento.
        let raw = sec.strip_prefix("Sessions\\").or_else(|| sec.strip_prefix("Sessions/"));
        let Some(raw) = raw else {
            cur.clear();
            return;
        };
        let full = decode(raw.trim());
        if full.eq_ignore_ascii_case("Default Settings") {
            cur.clear();
            return;
        }
        let get = |k: &str| cur.iter().find(|(key, _)| key.eq_ignore_ascii_case(k)).map(|(_, v)| v.trim().to_string()).unwrap_or_default();
        let host = get("HostName");
        if host.is_empty() {
            cur.clear();
            return;
        }
        let (group, name) = match full.rsplit_once('/') {
            Some((g, n)) => (g.replace('/', " / "), n.to_string()),
            None => (String::new(), full.clone()),
        };
        let user = get("UserName");
        let raw_pwd = get("Password");
        let password = if raw_pwd.is_empty() {
            None
        } else {
            let dec = decrypt::winscp_password(&raw_pwd, &user, &host);
            if dec.is_none() {
                out.undecrypted += 1;
            }
            dec
        };
        let conn = SshConnection {
            name,
            host,
            user,
            port: get("PortNumber").parse().unwrap_or(0),
            identity_file: get("PublicKeyFile"),
            group,
            remote_dir: get("RemoteDirectory"),
            ..Default::default()
        };
        out.ssh.push(SshExport { conn, password });
        cur.clear();
    };

    for line in text.lines() {
        let line = line.trim();
        if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            flush(&section, &mut cur, &mut out);
            section = Some(name.to_string());
        } else if let Some((k, v)) = line.split_once('=') {
            cur.push((k.trim().to_string(), v.to_string()));
        }
    }
    flush(&section, &mut cur, &mut out);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sessione_in_cartella() {
        let ini = "[Sessions\\Prod/web%2001]\nHostName=10.0.0.1\nUserName=root\nPortNumber=2222\nRemoteDirectory=/var/www\n\n[Sessions\\Default%20Settings]\nHostName=x\n";
        let r = parse(ini).unwrap();
        assert_eq!(r.ssh.len(), 1, "le impostazioni predefinite non sono una sessione");
        let c = &r.ssh[0].conn;
        assert_eq!(c.name, "web 01");
        assert_eq!(c.group, "Prod");
        assert_eq!(c.host, "10.0.0.1");
        assert_eq!(c.user, "root");
        assert_eq!(c.port, 2222);
        assert_eq!(c.remote_dir, "/var/www");
        assert!(r.ssh[0].password.is_none());
    }

    #[test]
    fn importa_password_offuscata() {
        let enc = crate::entity::conn_import::decrypt::tests_support::encrypt_winscp("root", "10.0.0.1", "pass123");
        let ini = format!("[Sessions\\web]\nHostName=10.0.0.1\nUserName=root\nPassword={enc}\n");
        let r = parse(&ini).unwrap();
        assert_eq!(r.ssh[0].password.as_deref(), Some("pass123"));
        assert_eq!(r.undecrypted, 0);
    }

    #[test]
    fn senza_host_si_salta() {
        let ini = "[Sessions\\vuota]\nUserName=u\n";
        assert!(parse(ini).unwrap().ssh.is_empty());
    }

    #[test]
    fn porta_predefinita() {
        let ini = "[Sessions\\s]\nHostName=h\n";
        assert_eq!(parse(ini).unwrap().ssh[0].conn.port, 0);
    }
}
