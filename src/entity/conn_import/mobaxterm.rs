//! Parser dei segnalibri SSH di MobaXterm (`MobaXterm.ini` o un export `.mxtsessions`). Diventano
//! connessioni SSH di Spritzer; i tipi non-SSH (RDP, VNC, telnet…) si ignorano.
//!
//! Sezioni `[Bookmarks]`, `[Bookmarks_1]`, … con `SubRep=<cartella>`, `ImgNum=<icona>` e righe
//! `<Nome>=#<tipo>#<icona>%host%porta%utente%...`. Il tipo SSH è `109`.

use super::{Imported, Secrets, decrypt};
use crate::entity::conn_transfer::SshExport;
use crate::entity::ssh::SshConnection;

/// Codice del tipo di sessione SSH nei segnalibri MobaXterm.
const SSH_TYPE: &str = "109";

/// Da `#109#<icona>%host%porta%utente%...` ricava (host, porta, utente); `None` se non è SSH.
fn ssh_fields(value: &str) -> Option<(String, u16, String)> {
    let body = value.strip_prefix('#')?;
    let (kind, rest) = body.split_once('#')?;
    if kind.trim() != SSH_TYPE {
        return None;
    }
    let f: Vec<&str> = rest.split('%').collect();
    // f[0] = icona; f[1] = host; f[2] = porta; f[3] = utente.
    let host = f.get(1).map(|s| s.trim()).unwrap_or("").to_string();
    if host.is_empty() {
        return None;
    }
    let port = f.get(2).and_then(|s| s.trim().parse().ok()).unwrap_or(0);
    let user = f.get(3).map(|s| s.trim()).unwrap_or("").to_string();
    Some((host, port, user))
}

/// Cerca la chiave di `[Passwords]` (o del registro `P`) che corrisponde alla connessione:
/// `user@host`, `user@host:porta`, `SSH:user@host`, `SSH:user@host:porta` o il nome del segnalibro.
fn find_cipher<'a>(entries: &'a [(String, String)], c: &SshConnection) -> Option<&'a str> {
    let mut keys = Vec::new();
    if !c.user.is_empty() {
        keys.push(format!("{}@{}", c.user, c.host));
        keys.push(format!("SSH:{}@{}", c.user, c.host));
        if c.port != 0 {
            keys.push(format!("{}@{}:{}", c.user, c.host, c.port));
            keys.push(format!("SSH:{}@{}:{}", c.user, c.host, c.port));
        }
    }
    keys.push(c.name.clone());
    entries.iter().find(|(k, _)| keys.iter().any(|cand| k.eq_ignore_ascii_case(cand))).map(|(_, v)| v.as_str())
}

pub fn parse(text: &str, secrets: Secrets) -> Result<Imported, String> {
    enum Sec {
        Other,
        Bookmarks,
        Misc,
        Passwords,
    }
    let mut conns: Vec<SshConnection> = Vec::new();
    let mut ini_passwords: Vec<(String, String)> = Vec::new();
    let mut ini_session_p: Option<String> = None;
    let mut ini_account: Option<String> = None;
    let mut ini_computer: Option<String> = None;
    let mut sec = Sec::Other;
    let mut group = String::new();

    for line in text.lines() {
        let line = line.trim();
        if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            sec = if name.eq_ignore_ascii_case("Bookmarks") || name.to_ascii_lowercase().starts_with("bookmarks_") {
                group = String::new();
                Sec::Bookmarks
            } else if name.eq_ignore_ascii_case("Misc") {
                Sec::Misc
            } else if name.eq_ignore_ascii_case("Passwords") {
                Sec::Passwords
            } else {
                Sec::Other
            };
            continue;
        }
        let Some((key, value)) = line.split_once('=') else { continue };
        let (key, value) = (key.trim(), value.trim());
        match sec {
            Sec::Bookmarks => match key {
                "SubRep" => group = value.to_string(),
                "ImgNum" => {}
                _ if value.starts_with('#') => {
                    if let Some((host, port, user)) = ssh_fields(value) {
                        conns.push(SshConnection { name: key.to_string(), host, port, user, group: group.clone(), ..Default::default() });
                    }
                }
                _ => {}
            },
            Sec::Misc => {
                if key.eq_ignore_ascii_case("SessionP") && !value.is_empty() {
                    ini_session_p = Some(value.to_string());
                } else if key.eq_ignore_ascii_case("MPSetAccount") && !value.is_empty() {
                    ini_account = Some(value.to_string());
                } else if key.eq_ignore_ascii_case("MPSetComputer") && !value.is_empty() {
                    ini_computer = Some(value.to_string());
                }
            }
            Sec::Passwords if !value.is_empty() => {
                ini_passwords.push((key.to_string(), value.to_string()));
            }
            _ => {}
        }
    }

    let session_p = ini_session_p.as_deref().or(secrets.mobaxterm_session_p);
    let sys_user = ini_account.as_deref().or(secrets.sys_user);
    let sys_host = ini_computer.as_deref().or(secrets.sys_host);

    let mut out = Imported::default();
    for conn in conns {
        let cipher_ini = find_cipher(&ini_passwords, &conn);
        let cipher_reg = find_cipher(secrets.mobaxterm_passwords, &conn);
        let cipher = cipher_ini.or(cipher_reg);
        let password = if let Some(ct) = cipher {
            let dec = session_p
                .and_then(|sp| decrypt::mobaxterm_password_ini(ct, sp))
                .or_else(|| sys_user.zip(sys_host).and_then(|(u, h)| decrypt::mobaxterm_password_reg(ct, u, h, &conn.user, &conn.host)));
            if dec.is_none() {
                out.undecrypted += 1;
            }
            dec
        } else {
            None
        };
        out.ssh.push(SshExport { conn, password });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn importa_solo_ssh() {
        let ini = "[Bookmarks]\nSubRep=Prod\nImgNum=41\n\
            web=#109#0%10.0.0.5%22%deploy%0%0%...\n\
            desktop=#91#1%10.0.0.9%3389%admin%\n";
        let r = parse(ini, Secrets::default()).unwrap();
        assert_eq!(r.ssh.len(), 1, "il segnalibro RDP (91) si ignora");
        let c = &r.ssh[0].conn;
        assert_eq!(c.name, "web");
        assert_eq!(c.host, "10.0.0.5");
        assert_eq!(c.port, 22);
        assert_eq!(c.user, "deploy");
        assert_eq!(c.group, "Prod");
    }

    #[test]
    fn piu_sezioni_e_cartelle() {
        let ini = "[Bookmarks]\nSubRep=\nw1=#109#0%h1%22%u1%\n\
            [Bookmarks_2]\nSubRep=clienti\nw2=#109#0%h2%2200%u2%\n";
        let r = parse(ini, Secrets::default()).unwrap();
        assert_eq!(r.ssh.len(), 2);
        assert_eq!(r.ssh[1].conn.group, "clienti");
        assert_eq!(r.ssh[1].conn.port, 2200);
    }

    #[test]
    fn importa_password_da_ini() {
        let enc = crate::entity::conn_import::decrypt::tests_support::encrypt_mobaxterm_ini("segreto42", "656078197542");
        let ini = format!("[Misc]\nSessionP=656078197542\n[Bookmarks]\nweb=#109#0%10.0.0.5%22%deploy%\n[Passwords]\ndeploy@10.0.0.5={enc}\n");
        let r = parse(&ini, Secrets::default()).unwrap();
        assert_eq!(r.ssh[0].password.as_deref(), Some("segreto42"));
        assert_eq!(r.undecrypted, 0);
    }

    #[test]
    fn fuori_da_bookmarks_niente() {
        let ini = "[Misc]\nx=#109#0%h%22%u%\n";
        assert!(parse(ini, Secrets::default()).unwrap().ssh.is_empty());
    }
}
