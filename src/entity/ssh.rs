//! Connessioni SSH salvate in `config.toml` (`[ssh]` e `[[ssh.connections]]`) e host letti da
//! `~/.ssh/config`.
//!
//! Una connessione si apre come una shell qualsiasi: una ConPTY locale che esegue `ssh` con gli
//! argomenti costruiti qui ([`SshConnection::args`]). Password e passphrase non si salvano mai:
//! l'autenticazione la fanno `ssh` (che le chiede nel terminale) e l'agente (`ssh-agent`).

use serde::{Deserialize, Serialize};

/// Eseguibile usato quando `executable` è vuoto: l'OpenSSH di Windows (nel PATH da Windows 10 1809).
pub const DEFAULT_EXECUTABLE: &str = "ssh.exe";

/// Gruppo nei menu degli host importati da `~/.ssh/config`.
pub const IMPORTED_GROUP: &str = "~/.ssh/config";

/// Valori proposti per il keep-alive nelle impostazioni (secondi, 0 = spento).
pub const KEEPALIVE_STEPS: [u32; 6] = [0, 10, 15, 30, 60, 120];

/// Sezione `[ssh]` di `config.toml`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SshConfig {
    /// Eseguibile di `ssh` (nome nel PATH o percorso). Vuoto = [`DEFAULT_EXECUTABLE`].
    #[serde(skip_serializing_if = "String::is_empty")]
    pub executable: String,
    /// Mostra anche gli host di `~/.ssh/config` nei menu e nel launcher.
    pub import_ssh_config: bool,
    /// Secondi fra due messaggi keep-alive (`-o ServerAliveInterval=N`); 0 = non passato
    /// (vale quello di `~/.ssh/config`).
    pub keepalive: u32,
    /// Connessioni salvate. Ultimo campo: in TOML le tabelle vanno dopo i valori semplici.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub connections: Vec<SshConnection>,
}

impl Default for SshConfig {
    fn default() -> Self {
        Self { executable: String::new(), import_ssh_config: true, keepalive: 0, connections: Vec::new() }
    }
}

/// Una connessione salvata (`[[ssh.connections]]`).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SshConnection {
    /// Nome mostrato in menu, launcher, intestazione e tab. Unico fra le connessioni.
    pub name: String,
    /// Host o indirizzo IP; anche un alias di `~/.ssh/config`. Vuoto = si usa `name`.
    pub host: String,
    /// Utente remoto; vuoto = quello di `~/.ssh/config` o quello locale.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub user: String,
    /// Porta; 0 = predefinita (22 o quella di `~/.ssh/config`).
    #[serde(skip_serializing_if = "is_zero")]
    pub port: u16,
    /// File della chiave privata (`-i`, `IdentityFile`); `~` lo espande `ssh`.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub identity_file: String,
    /// Gruppo nei menu e nelle impostazioni; vuoto = senza gruppo.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub group: String,
    /// Comando da eseguire sul server al posto della shell di login.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub command: String,
    /// Cartella remota in cui partire (`cd` prima della shell o del comando).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub remote_dir: String,
    /// Host di salto (`-J`, `ProxyJump`), es. `utente@bastione:22`.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub proxy_jump: String,
    /// Opzioni libere passate con `-o`, una per voce: `StrictHostKeyChecking=accept-new`.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<String>,
}

fn is_zero(v: &u16) -> bool {
    *v == 0
}

impl SshConfig {
    /// Sezione com'è di default: non si scrive in `config.toml`.
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    pub fn executable(&self) -> &str {
        match self.executable.trim() {
            "" => DEFAULT_EXECUTABLE,
            s => s,
        }
    }

    /// Connessione da aprire per il nome `name`: quella salvata con quel nome, altrimenti un
    /// alias di `~/.ssh/config` (o un host) con lo stesso nome.
    pub fn resolve(&self, name: &str) -> SshConnection {
        self.connections
            .iter()
            .find(|c| c.name == name)
            .cloned()
            .unwrap_or_else(|| SshConnection { name: name.into(), host: name.into(), ..Default::default() })
    }

    /// Nome libero a partire da `base`: `base`, poi `base 2`, `base 3`, …
    pub fn unique_name(&self, base: &str, except: Option<usize>) -> String {
        let taken = |n: &str| self.connections.iter().enumerate().any(|(i, c)| Some(i) != except && c.name.eq_ignore_ascii_case(n));
        if !taken(base) {
            return base.to_string();
        }
        (2..).map(|k| format!("{base} {k}")).find(|n| !taken(n)).unwrap_or_default()
    }

    /// Gruppi in ordine alfabetico (senza distinguere maiuscole), con gli indici delle loro
    /// connessioni nell'ordine del file; le connessioni senza gruppo per ultime (nome vuoto).
    pub fn groups(&self) -> Vec<(String, Vec<usize>)> {
        let mut out: Vec<(String, Vec<usize>)> = Vec::new();
        for (i, c) in self.connections.iter().enumerate() {
            let g = c.group.trim();
            match out.iter_mut().find(|(n, _)| n.eq_ignore_ascii_case(g)) {
                Some((_, v)) => v.push(i),
                None => out.push((g.to_string(), vec![i])),
            }
        }
        out.sort_by(|(a, _), (b, _)| a.is_empty().cmp(&b.is_empty()).then_with(|| a.to_lowercase().cmp(&b.to_lowercase())));
        out
    }

    /// Nomi dei gruppi esistenti (alfabetici, senza quello vuoto).
    pub fn group_names(&self) -> Vec<String> {
        self.groups().into_iter().map(|(g, _)| g).filter(|g| !g.is_empty()).collect()
    }

    /// Gruppo successivo (o precedente, `delta` < 0) a `current` fra quelli esistenti più
    /// «senza gruppo» (stringa vuota): per spostare una connessione da un gruppo all'altro.
    pub fn next_group(&self, current: &str, delta: i32) -> String {
        let mut all = vec![String::new()];
        all.extend(self.group_names());
        let i = all.iter().position(|g| g.eq_ignore_ascii_case(current.trim())).unwrap_or(0);
        all[(i as i32 + delta).rem_euclid(all.len() as i32) as usize].clone()
    }

    /// Keep-alive successivo fra [`KEEPALIVE_STEPS`] (un valore scritto a mano riparte dal più vicino).
    pub fn next_keepalive(&self, delta: i32) -> u32 {
        let n = KEEPALIVE_STEPS.len() as i32;
        let i = KEEPALIVE_STEPS.iter().position(|&s| s >= self.keepalive).unwrap_or(KEEPALIVE_STEPS.len()) as i32;
        let exact = KEEPALIVE_STEPS.get(i as usize) == Some(&self.keepalive);
        let j = match (exact, delta > 0) {
            (true, _) => i + delta.signum(),
            (false, true) => i,
            (false, false) => i - 1,
        };
        KEEPALIVE_STEPS[j.rem_euclid(n) as usize]
    }
}

impl SshConnection {
    /// Connessione da una destinazione scritta come in `ssh`: `host`, `utente@host`,
    /// `host:porta`, `utente@[::1]:porta` (IPv6 tra parentesi quadre se c'è la porta).
    /// Il nome è l'host. `None` se manca l'host.
    pub fn from_target(target: &str) -> Option<SshConnection> {
        let t = target.trim();
        let (user, rest) = match t.rsplit_once('@') {
            Some((u, r)) => (u.trim(), r.trim()),
            None => ("", t),
        };
        let (host, port) = if let Some(r) = rest.strip_prefix('[') {
            let (h, after) = r.split_once(']')?;
            (h, after.strip_prefix(':').and_then(|p| p.parse().ok()).unwrap_or(0))
        } else {
            match rest.rsplit_once(':') {
                // Un solo «:»: porta. Più di uno: IPv6 senza porta.
                Some((h, p)) if !h.contains(':') => match p.parse::<u16>() {
                    Ok(p) => (h, p),
                    Err(_) => (rest, 0),
                },
                _ => (rest, 0),
            }
        };
        let host = host.trim();
        if host.is_empty() || host.contains(char::is_whitespace) {
            return None;
        }
        Some(SshConnection { name: host.into(), host: host.into(), user: user.into(), port, ..Default::default() })
    }

    /// Destinazione per `ssh`: `utente@host` (o solo l'host); host vuoto = il nome.
    pub fn destination(&self) -> String {
        let host = match self.host.trim() {
            "" => self.name.trim(),
            h => h,
        };
        match self.user.trim() {
            "" => host.to_string(),
            u => format!("{u}@{host}"),
        }
    }

    /// Riassunto per menu e impostazioni: `utente@host:porta`.
    pub fn summary(&self) -> String {
        let mut s = self.destination();
        if self.port != 0 {
            s.push_str(&format!(":{}", self.port));
        }
        s
    }

    /// Comando remoto: `cd <cartella> && <comando o shell di login>`, solo il comando, o
    /// nessuno (shell di login).
    pub fn remote_command(&self) -> Option<String> {
        let cmd = self.command.trim();
        let dir = self.remote_dir.trim();
        if dir.is_empty() {
            return (!cmd.is_empty()).then(|| cmd.to_string());
        }
        let then = if cmd.is_empty() { "exec \"$SHELL\" -l" } else { cmd };
        Some(format!("cd {} && {then}", posix_path(dir)))
    }

    /// Argomenti di `ssh` (senza l'eseguibile), nell'ordine: porta, chiave, salto, keep-alive,
    /// opzioni `-o`, `-t` se c'è un comando remoto, destinazione, comando remoto.
    pub fn args(&self, global: &SshConfig) -> Vec<String> {
        let mut a: Vec<String> = Vec::new();
        let mut push = |k: &str, v: String| {
            a.push(k.to_string());
            a.push(v);
        };
        if self.port != 0 {
            push("-p", self.port.to_string());
        }
        if !self.identity_file.trim().is_empty() {
            push("-i", self.identity_file.trim().to_string());
        }
        if !self.proxy_jump.trim().is_empty() {
            push("-J", self.proxy_jump.trim().to_string());
        }
        if global.keepalive > 0 {
            push("-o", format!("ServerAliveInterval={}", global.keepalive));
        }
        for o in &self.options {
            let o = o.trim();
            let o = o.strip_prefix("-o").map(str::trim_start).unwrap_or(o);
            if !o.is_empty() {
                push("-o", o.to_string());
            }
        }
        let remote = self.remote_command();
        if remote.is_some() {
            // Terminale anche con un comando remoto: senza `-t` ssh non alloca la pty.
            a.push("-t".into());
        }
        a.push(self.destination());
        a.extend(remote);
        a
    }
}

impl SshConnection {
    /// Argomenti di `scp` (senza l'eseguibile) per copiare `local` nella cartella remota
    /// `remote_dir` (vuota = home): porta (`-P`), chiave, salto, opzioni `-o` della connessione,
    /// `BatchMode=yes` (nessuna domanda di password senza console: serve una chiave), `-r`
    /// per le cartelle.
    pub fn scp_args(&self, global: &SshConfig, local: &str, remote_dir: &str, dir: bool) -> Vec<String> {
        let mut a: Vec<String> = vec!["-q".into(), "-o".into(), "BatchMode=yes".into()];
        if self.port != 0 {
            a.extend(["-P".into(), self.port.to_string()]);
        }
        if !self.identity_file.trim().is_empty() {
            a.extend(["-i".into(), self.identity_file.trim().to_string()]);
        }
        if !self.proxy_jump.trim().is_empty() {
            a.extend(["-J".into(), self.proxy_jump.trim().to_string()]);
        }
        if global.keepalive > 0 {
            a.extend(["-o".into(), format!("ServerAliveInterval={}", global.keepalive)]);
        }
        for o in &self.options {
            let o = o.trim();
            let o = o.strip_prefix("-o").map(str::trim_start).unwrap_or(o);
            if !o.is_empty() {
                a.extend(["-o".into(), o.to_string()]);
            }
        }
        if dir {
            a.push("-r".into());
        }
        a.push(local.to_string());
        // Host IPv6 tra parentesi quadre, altrimenti i «:» si confondono con il percorso.
        let dest = self.destination();
        let dest = match dest.rsplit_once('@') {
            Some((u, h)) if h.contains(':') => format!("{u}@[{h}]"),
            None if dest.contains(':') => format!("[{dest}]"),
            _ => dest,
        };
        let dir = remote_dir.trim();
        let target = if dir.is_empty() || dir == "~" { String::new() } else { format!("{}/", dir.trim_end_matches('/')) };
        a.push(format!("{dest}:{target}"));
        a
    }

    /// Cartella remota in cui mandare i file trascinati: quella riportata dal terminale (OSC 7,
    /// se è un percorso POSIX), altrimenti la cartella iniziale della connessione, altrimenti
    /// la home (vuota).
    pub fn upload_dir(&self, reported_cwd: &str) -> String {
        if reported_cwd.starts_with('/') {
            return reported_cwd.to_string();
        }
        self.remote_dir.trim().to_string()
    }
}

/// Opzioni `-o` scritte su una riga, separate da `;` (campo delle impostazioni).
pub fn split_options(s: &str) -> Vec<String> {
    s.split([';', '\n']).map(str::trim).filter(|o| !o.is_empty()).map(str::to_string).collect()
}

pub fn join_options(v: &[String]) -> String {
    v.join("; ")
}

/// Percorso per una shell POSIX remota: `~` iniziale lasciato fuori dalle virgolette (così la
/// shell lo espande), il resto tra apici singoli se contiene caratteri speciali.
pub fn posix_path(p: &str) -> String {
    if p == "~" {
        return p.into();
    }
    if let Some(rest) = p.strip_prefix("~/") {
        return format!("~/{}", posix_quote(rest));
    }
    posix_quote(p)
}

/// Parola per una shell POSIX: com'è se contiene solo caratteri sicuri, altrimenti tra apici
/// singoli (un apice diventa `'\''`).
pub fn posix_quote(s: &str) -> String {
    let safe = |c: char| c.is_ascii_alphanumeric() || "/._-+=:@,%".contains(c);
    if !s.is_empty() && s.chars().all(safe) {
        return s.into();
    }
    format!("'{}'", s.replace('\'', "'\\''"))
}

// ---------- ~/.ssh/config ----------

/// Host di `~/.ssh/config` (un alias di un blocco `Host` senza caratteri jolly).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ImportedHost {
    pub alias: String,
    /// `HostName`, `User`, `Port` del blocco (vuoti/0 se assenti): solo per mostrarli.
    pub host_name: String,
    pub user: String,
    pub port: u16,
}

impl ImportedHost {
    /// Riassunto per menu e impostazioni: `utente@hostname:porta` (quello che si conosce).
    pub fn summary(&self) -> String {
        let host = if self.host_name.is_empty() { &self.alias } else { &self.host_name };
        let mut s = if self.user.is_empty() { host.clone() } else { format!("{}@{host}", self.user) };
        if self.port != 0 {
            s.push_str(&format!(":{}", self.port));
        }
        s
    }

    /// Connessione salvata equivalente: punta all'alias, così valgono le impostazioni del blocco.
    pub fn to_connection(&self) -> SshConnection {
        SshConnection { name: self.alias.clone(), host: self.alias.clone(), ..Default::default() }
    }
}

/// Host di un file `~/.ssh/config`: alias dei blocchi `Host` senza `*`, `?` o `!`, una volta
/// sola, nell'ordine del file. `Match` chiude il blocco corrente; `Include` non viene seguito.
/// Come in `ssh`, per `HostName`/`User`/`Port` vale il primo valore trovato.
pub fn parse_ssh_config(text: &str) -> Vec<ImportedHost> {
    let mut hosts: Vec<ImportedHost> = Vec::new();
    // Indici in `hosts` degli alias del blocco corrente.
    let mut current: Vec<usize> = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let split = line.find(|c: char| c.is_whitespace() || c == '=').unwrap_or(line.len());
        let (key, rest) = line.split_at(split);
        let rest = rest.trim_start().strip_prefix('=').unwrap_or(rest).trim();
        match key.to_ascii_lowercase().as_str() {
            "host" => {
                current.clear();
                for pat in words(rest) {
                    if pat.contains(['*', '?', '!']) {
                        continue;
                    }
                    let i = match hosts.iter().position(|h| h.alias == pat) {
                        Some(i) => i,
                        None => {
                            hosts.push(ImportedHost { alias: pat, ..Default::default() });
                            hosts.len() - 1
                        }
                    };
                    current.push(i);
                }
            }
            "match" => current.clear(),
            k @ ("hostname" | "user" | "port") => {
                let Some(v) = words(rest).into_iter().next() else { continue };
                for &i in &current {
                    let h = &mut hosts[i];
                    match k {
                        "hostname" if h.host_name.is_empty() => h.host_name = v.clone(),
                        "user" if h.user.is_empty() => h.user = v.clone(),
                        "port" if h.port == 0 => h.port = v.parse().unwrap_or(0),
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }
    hosts
}

/// Parole di un valore di `ssh_config`, con le virgolette doppie che tengono insieme gli spazi.
fn words(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quoted = false;
    for c in s.chars() {
        match c {
            '"' => quoted = !quoted,
            c if c.is_whitespace() && !quoted => {
                if !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
            }
            c => cur.push(c),
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn conn(name: &str, host: &str, group: &str) -> SshConnection {
        SshConnection { name: name.into(), host: host.into(), group: group.into(), ..Default::default() }
    }

    #[test]
    fn minimal_connection_args() {
        let g = SshConfig::default();
        assert_eq!(conn("web", "web.example.com", "").args(&g), ["web.example.com"]);
        // Host vuoto: si usa il nome (alias di ~/.ssh/config).
        assert_eq!(conn("bastione", "", "").args(&g), ["bastione"]);
    }

    #[test]
    fn full_connection_args() {
        let g = SshConfig { keepalive: 30, ..Default::default() };
        let c = SshConnection {
            name: "db".into(),
            host: "10.0.0.5".into(),
            user: "mario".into(),
            port: 2222,
            identity_file: "~/.ssh/id_ed25519".into(),
            proxy_jump: "salto@bastione:22".into(),
            options: vec!["StrictHostKeyChecking=accept-new".into(), "-o ForwardAgent=yes".into(), " ".into()],
            ..Default::default()
        };
        assert_eq!(
            c.args(&g),
            [
                "-p", "2222", "-i", "~/.ssh/id_ed25519", "-J", "salto@bastione:22", "-o", "ServerAliveInterval=30",
                "-o", "StrictHostKeyChecking=accept-new", "-o", "ForwardAgent=yes", "mario@10.0.0.5",
            ]
        );
        assert_eq!(c.summary(), "mario@10.0.0.5:2222");
    }

    #[test]
    fn remote_command_and_dir() {
        let g = SshConfig::default();
        let mut c = conn("x", "h", "");
        c.command = "htop".into();
        assert_eq!(c.args(&g), ["-t", "h", "htop"]);
        c.remote_dir = "/srv/my app".into();
        assert_eq!(c.args(&g), ["-t", "h", "cd '/srv/my app' && htop"]);
        c.command.clear();
        c.remote_dir = "~/progetti/sito".into();
        assert_eq!(c.remote_command().unwrap(), "cd ~/progetti/sito && exec \"$SHELL\" -l");
        assert_eq!(posix_path("~/a b"), "~/'a b'");
        assert_eq!(posix_quote("it's"), "'it'\\''s'");
    }

    #[test]
    fn connection_from_target() {
        let t = |s: &str| SshConnection::from_target(s).map(|c| (c.user, c.host, c.port));
        assert_eq!(t("web.lan"), Some(("".into(), "web.lan".into(), 0)));
        assert_eq!(t(" mario@10.0.0.5:2222 "), Some(("mario".into(), "10.0.0.5".into(), 2222)));
        assert_eq!(t("fe80::1"), Some(("".into(), "fe80::1".into(), 0)));
        assert_eq!(t("root@[fe80::1]:22"), Some(("root".into(), "fe80::1".into(), 22)));
        assert_eq!(t("h:abc"), Some(("".into(), "h:abc".into(), 0)));
        assert_eq!(t(""), None);
        assert_eq!(t("me@"), None);
        assert_eq!(t("due parole"), None);
        assert_eq!(SshConnection::from_target("a@b").unwrap().name, "b");
    }

    #[test]
    fn groups_sorted_with_ungrouped_last() {
        let s = SshConfig {
            connections: vec![conn("a", "", ""), conn("b", "", "Lavoro"), conn("c", "", "casa"), conn("d", "", "lavoro"), conn("e", "", " ")],
            ..Default::default()
        };
        let g = s.groups();
        let names: Vec<&str> = g.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(names, ["casa", "Lavoro", ""]);
        assert_eq!(g[1].1, [1, 3]);
        assert_eq!(g[2].1, [0, 4]);
        assert_eq!(s.next_group("", 1), "casa");
        assert_eq!(s.next_group("LAVORO", 1), "");
        assert_eq!(s.next_group("", -1), "Lavoro");
    }

    #[test]
    fn unique_names_resolve_and_keepalive() {
        let s = SshConfig { connections: vec![conn("Nuova connessione", "", ""), conn("srv", "1.2.3.4", "")], ..Default::default() };
        assert_eq!(s.unique_name("Nuova connessione", None), "Nuova connessione 2");
        assert_eq!(s.unique_name("Nuova connessione", Some(0)), "Nuova connessione");
        assert_eq!(s.resolve("srv").host, "1.2.3.4");
        assert_eq!(s.resolve("alias").destination(), "alias");
        assert_eq!(s.executable(), DEFAULT_EXECUTABLE);
        let k = |v: u32, d: i32| SshConfig { keepalive: v, ..Default::default() }.next_keepalive(d);
        assert_eq!((k(0, 1), k(0, -1), k(120, 1), k(30, -1)), (10, 120, 0, 15));
        assert_eq!((k(20, 1), k(20, -1)), (30, 15));
        assert_eq!(split_options(" A=1; B=2 ;; "), ["A=1", "B=2"]);
        assert_eq!(join_options(&split_options("A=1;B=2")), "A=1; B=2");
    }

    #[test]
    fn ssh_config_hosts() {
        let text = "\
# commento
Host *
    ServerAliveInterval 60
Host web web-alias
    HostName web.example.com
    User deploy
    Port 2200
    Port 9999
Host=db
  HostName = 10.0.0.5
Host *.interno !x prod?
  User nessuno
Match host foo
  User altro
Host \"con spazio\" web
  User secondo
";
        let h = parse_ssh_config(text);
        let aliases: Vec<&str> = h.iter().map(|h| h.alias.as_str()).collect();
        assert_eq!(aliases, ["web", "web-alias", "db", "con spazio"]);
        assert_eq!(h[0], ImportedHost { alias: "web".into(), host_name: "web.example.com".into(), user: "deploy".into(), port: 2200 });
        assert_eq!(h[0].summary(), "deploy@web.example.com:2200");
        assert_eq!(h[2].summary(), "10.0.0.5");
        assert_eq!(h[3].user, "secondo");
        assert_eq!(h[2].to_connection(), SshConnection { name: "db".into(), host: "db".into(), ..Default::default() });
        assert!(parse_ssh_config("").is_empty());
    }

    #[test]
    fn toml_roundtrip_skips_empty_fields() {
        let s = SshConfig {
            executable: "C:\\Program Files\\OpenSSH\\ssh.exe".into(),
            import_ssh_config: false,
            keepalive: 15,
            connections: vec![conn("a", "h", "g"), SshConnection { port: 22, options: vec!["A=1".into()], ..conn("b", "", "") }],
        };
        let text = toml::to_string_pretty(&s).unwrap();
        assert!(text.contains("[[connections]]"));
        assert!(!text.contains("identity_file"));
        assert_eq!(toml::from_str::<SshConfig>(&text).unwrap(), s);
    }

    #[test]
    fn scp_arguments() {
        let g = SshConfig { keepalive: 30, ..Default::default() };
        let c = SshConnection {
            name: "web".into(),
            host: "web.lan".into(),
            user: "me".into(),
            port: 2222,
            identity_file: "C:\\k\\id".into(),
            proxy_jump: "bastion".into(),
            options: vec!["StrictHostKeyChecking=no".into()],
            ..Default::default()
        };
        assert_eq!(
            c.scp_args(&g, "C:\\a b.txt", "/srv/app/", false),
            [
                "-q", "-o", "BatchMode=yes", "-P", "2222", "-i", "C:\\k\\id", "-J", "bastion", "-o", "ServerAliveInterval=30", "-o",
                "StrictHostKeyChecking=no", "C:\\a b.txt", "me@web.lan:/srv/app/"
            ]
        );
        let plain = SshConnection { name: "pi".into(), ..Default::default() };
        let a = plain.scp_args(&SshConfig::default(), "C:\\d", "", true);
        assert_eq!(a, ["-q", "-o", "BatchMode=yes", "-r", "C:\\d", "pi:"]);
        let v6 = SshConnection { name: "x".into(), host: "::1".into(), user: "u".into(), ..Default::default() };
        assert_eq!(v6.scp_args(&SshConfig::default(), "f", "~", false).last().unwrap(), "u@[::1]:");
        // Cartella di destinazione: OSC 7 POSIX, poi la cartella iniziale, poi la home.
        let d = SshConnection { remote_dir: "~/www".into(), ..Default::default() };
        assert_eq!(d.upload_dir("/var/log"), "/var/log");
        assert_eq!(d.upload_dir("C:\\progetto"), "~/www");
        assert_eq!(plain.upload_dir(""), "");
    }
}
