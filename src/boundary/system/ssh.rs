//! SSH: riga di comando di `ssh` per la ConPTY, lettura di `~/.ssh/config` e voci per i menu
//! `+`/`▾` e il launcher. Il modello (connessioni, gruppi, argomenti) è in src/entity/ssh.rs.

use crate::boundary::system::programs::{Group, Launchable, quote_arg};
use crate::boundary::ui::icons::Icon;
use crate::control::workspace::Program;
use crate::entity::ssh::{IMPORTED_GROUP, ImportedHost, SshConfig, SshConnection, parse_ssh_config};
use std::path::PathBuf;

/// Chiave della password nella Gestione credenziali di Windows per la connessione SSH `name`.
pub fn secret_key(name: &str) -> String {
    format!("spritzer:ssh:{}", name.trim())
}

/// Riga di comando di Windows per aprire `conn`: eseguibile e argomenti con le regole di
/// `CommandLineToArgvW` (ssh.exe è un programma C: legge gli argomenti così).
pub fn connection_line(cfg: &SshConfig, conn: &SshConnection) -> String {
    let mut parts = vec![quote_arg(cfg.executable())];
    parts.extend(conn.args(cfg).iter().map(|a| quote_arg(a)));
    parts.join(" ")
}

/// Riga di comando per la connessione di nome `name` (salvata, o alias di `~/.ssh/config`).
pub fn command_line(cfg: &SshConfig, name: &str) -> String {
    connection_line(cfg, &cfg.resolve(name))
}

/// Eseguibile di `scp` accanto a quello di `ssh` configurato (`C:\x\ssh.exe` → `C:\x\scp.exe`;
/// `ssh.exe` nel PATH → `scp.exe`).
pub fn scp_executable(cfg: &SshConfig) -> String {
    let ssh = cfg.executable();
    let p = std::path::Path::new(ssh);
    match p.file_stem().and_then(|s| s.to_str()) {
        Some(stem) if stem.eq_ignore_ascii_case("ssh") => {
            let ext = p.extension().and_then(|e| e.to_str()).map(|e| format!(".{e}")).unwrap_or_default();
            p.with_file_name(format!("scp{ext}")).to_string_lossy().into_owned()
        }
        _ => "scp.exe".into(),
    }
}

/// `%USERPROFILE%\.ssh\config`.
pub fn config_path() -> Option<PathBuf> {
    let home = std::env::var_os("USERPROFILE")?;
    Some(PathBuf::from(home).join(".ssh").join("config"))
}

/// Chiavi private proposte per «File chiave»: i file di `~/.ssh` con accanto il `.pub` o che
/// iniziano con `id_`, scritti come `~/.ssh/nome`. Si leggono solo i nomi, mai il contenuto.
pub fn key_files() -> Vec<String> {
    let Some(dir) = config_path().and_then(|p| p.parent().map(PathBuf::from)) else { return Vec::new() };
    let Ok(rd) = std::fs::read_dir(&dir) else { return Vec::new() };
    let names: Vec<String> = rd.flatten().filter(|e| e.path().is_file()).filter_map(|e| e.file_name().to_str().map(str::to_string)).collect();
    let mut v: Vec<String> = names
        .iter()
        .filter(|n| !n.ends_with(".pub") && (n.starts_with("id_") || names.contains(&format!("{n}.pub"))))
        .filter(|n| !matches!(n.as_str(), "config" | "known_hosts" | "authorized_keys"))
        .map(|n| format!("~/.ssh/{n}"))
        .collect();
    v.sort();
    v
}

/// Host di `~/.ssh/config` se l'importazione è attiva (file assente o illeggibile = nessuno).
pub fn imported_hosts(cfg: &SshConfig) -> Vec<ImportedHost> {
    if !cfg.import_ssh_config {
        return Vec::new();
    }
    config_path().and_then(|p| std::fs::read_to_string(p).ok()).map(|t| parse_ssh_config(&t)).unwrap_or_default()
}

/// Voci avviabili: le connessioni salvate per gruppo (come [`SshConfig::groups`]), poi gli host
/// di `~/.ssh/config` che non hanno già una connessione salvata con lo stesso nome. Il gruppo
/// della voce è in `note` (vuoto = senza gruppo), il riassunto `utente@host:porta` in `detail`.
pub fn launchables(cfg: &SshConfig, imported: &[ImportedHost]) -> Vec<Launchable> {
    let item = |name: &str, detail: String, group: &str| Launchable {
        program: Program::Ssh(name.to_string()),
        label: name.to_string(),
        detail,
        icon: Icon::Ssh,
        enabled: true,
        note: group.to_string(),
        cwd: None,
        group: Group::Ssh,
    };
    let mut v = Vec::new();
    for (group, idx) in cfg.groups() {
        for i in idx {
            let c = &cfg.connections[i];
            if !c.name.trim().is_empty() {
                v.push(item(c.name.trim(), c.summary(), &group));
            }
        }
    }
    for h in imported {
        if !cfg.connections.iter().any(|c| c.name.trim() == h.alias) {
            v.push(item(&h.alias, h.summary(), IMPORTED_GROUP));
        }
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_lines() {
        let mut cfg = SshConfig::default();
        assert_eq!(command_line(&cfg, "web"), "ssh.exe web");
        cfg.executable = "C:\\Program Files\\OpenSSH\\ssh.exe".into();
        cfg.keepalive = 15;
        cfg.connections.push(SshConnection {
            name: "db".into(),
            host: "10.0.0.5".into(),
            user: "mario".into(),
            port: 2222,
            identity_file: "C:\\Users\\Mario Rossi\\.ssh\\id_ed25519".into(),
            remote_dir: "/srv/app".into(),
            ..Default::default()
        });
        assert_eq!(
            command_line(&cfg, "db"),
            "\"C:\\Program Files\\OpenSSH\\ssh.exe\" -p 2222 -i \"C:\\Users\\Mario Rossi\\.ssh\\id_ed25519\" \
             -o ServerAliveInterval=15 -t mario@10.0.0.5 \"cd /srv/app && exec \\\"$SHELL\\\" -l\""
        );
    }

    #[test]
    fn launchables_grouped_then_imported() {
        let c = |n: &str, g: &str| SshConnection { name: n.into(), host: format!("{n}.lan"), group: g.into(), ..Default::default() };
        let cfg = SshConfig { connections: vec![c("solo", ""), c("web", "Lavoro"), c("", "Lavoro"), c("nas", "Casa")], ..Default::default() };
        let imported = [
            ImportedHost { alias: "web".into(), ..Default::default() },
            ImportedHost { alias: "pi".into(), user: "pi".into(), host_name: "10.0.0.9".into(), port: 0 },
        ];
        let v = launchables(&cfg, &imported);
        let got: Vec<(&str, &str, &str)> = v.iter().map(|l| (l.label.as_str(), l.note.as_str(), l.detail.as_str())).collect();
        assert_eq!(got, [("nas", "Casa", "nas.lan"), ("web", "Lavoro", "web.lan"), ("solo", "", "solo.lan"), ("pi", IMPORTED_GROUP, "pi@10.0.0.9")]);
        assert_eq!(v[3].program, Program::Ssh("pi".into()));
        assert!(v.iter().all(|l| l.group == Group::Ssh && l.enabled));
    }
}
