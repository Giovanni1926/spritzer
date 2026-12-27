//! Avvio da riga di comando in stile `wt.exe`: `spritzer -w C:\progetto -t claude -t pwsh --title build`.
//!
//! Logica pura: analisi degli argomenti in un [`Launch`] (gruppi di workspace con i loro
//! terminali) e classificazione del programma di un terminale. Il `Launch` è serializzabile in
//! JSON: lo invia il processo lanciato alla finestra già aperta (src/boundary/cli/launch.rs).
//!
//! Sintassi: ogni `-w` apre un nuovo gruppo; ogni `-t` aggiunge un terminale al gruppo corrente
//! (senza `-w` prima, il gruppo è quello della cartella corrente); `-d`, `--title` e `--bg`
//! riguardano il terminale indicato subito prima. Per i flag lunghi vale anche `--flag=valore`.

use serde::{Deserialize, Serialize};

/// Un terminale richiesto.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Term {
    /// Programma come scritto dall'utente (vedi [`Term::kind`]).
    pub program: String,
    /// Cartella di partenza (assoluta o relativa al workspace); `None` = quella del workspace.
    #[serde(default)]
    pub dir: Option<String>,
    /// Nome dell'intestazione (come la rinomina manuale).
    #[serde(default)]
    pub title: Option<String>,
    /// Aperto in background come tab invece che nella pagina.
    #[serde(default)]
    pub background: bool,
}

/// Un workspace e i terminali da aprirvi.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Group {
    /// Cartella del workspace; `None` = quella corrente del processo che lancia.
    #[serde(default)]
    pub folder: Option<String>,
    #[serde(default)]
    pub terminals: Vec<Term>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Launch {
    pub groups: Vec<Group>,
}

/// Programma di un terminale, riconosciuto dal nome.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Shell predefinita dell'app.
    Shell,
    /// Git Bash (`gitbash`).
    GitBash,
    Claude,
    Codex,
    OpenCode,
    Copilot,
    /// Antigravity CLI (`agy` o `antigravity`).
    Antigravity,
    /// Shell WSL nella distribuzione indicata.
    Wsl(String),
    /// Connessione SSH salvata (o alias di `~/.ssh/config`) con quel nome.
    Ssh(String),
    /// Riga di comando qualsiasi (`pwsh`, `cmd`, `wsl`, ...).
    Command(String),
}

impl Term {
    pub fn kind(&self) -> Kind {
        let p = self.program.trim();
        let lower = p.to_lowercase();
        match lower.as_str() {
            "shell" => return Kind::Shell,
            "gitbash" | "git-bash" => return Kind::GitBash,
            "claude" => return Kind::Claude,
            "codex" => return Kind::Codex,
            "opencode" => return Kind::OpenCode,
            "copilot" => return Kind::Copilot,
            "agy" | "antigravity" => return Kind::Antigravity,
            _ => {}
        }
        // I prefissi sono ASCII: l'indice in `lower` vale anche in `p`.
        if let Some(rest) = lower.strip_prefix("ssh:") {
            return Kind::Ssh(p[p.len() - rest.len()..].trim().to_string());
        }
        if let Some(rest) = lower.strip_prefix("wsl:") {
            return Kind::Wsl(p[p.len() - rest.len()..].trim().to_string());
        }
        Kind::Command(p.to_string())
    }
}

impl Launch {
    /// Rende assolute le cartelle dei workspace rispetto a `cwd` (la cartella corrente di chi
    /// lancia): i gruppi senza cartella (terminali senza `-w`) prendono `cwd`.
    pub fn with_default_folder(mut self, cwd: &str) -> Self {
        for g in &mut self.groups {
            g.folder = Some(match g.folder.take() {
                None => cwd.to_string(),
                Some(f) if cwd.is_empty() || std::path::Path::new(&f).is_absolute() => f,
                Some(f) => std::path::Path::new(cwd).join(f).to_string_lossy().into_owned(),
            });
        }
        self
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }

    pub fn from_json(data: &[u8]) -> Option<Self> {
        serde_json::from_slice(data).ok()
    }
}

const VALUE_FLAGS: [&str; 8] = ["-w", "--workspace", "-t", "--terminal", "-d", "--dir", "--title", "--bg"];

/// Chiede l'aiuto (`-h` / `--help`)?
pub fn wants_help(args: &[String]) -> bool {
    args.iter().any(|a| a == "-h" || a == "--help")
}

/// Testo d'aiuto (italiano; la lingua dell'interfaccia non è ancora nota a questo punto).
pub const HELP: &str = concat!(
    "spritzer [opzioni]\n",
    "\n",
    "  -w, --workspace <cartella>   apre (o riusa) il workspace di quella cartella e lo rende attivo\n",
    "  -t, --terminal <programma>   aggiunge un terminale: pwsh, powershell, cmd, shell, claude, codex,\n",
    "                               opencode, copilot, agy (antigravity), wsl, wsl:<distro>,\n",
    "                               ssh:<connessione>\n",
    "                               o una riga di comando tra virgolette\n",
    "\n",
    "Opzioni del terminale indicato subito prima:\n",
    "  -d, --dir <cartella>         cartella di partenza (default: quella del workspace)\n",
    "      --title <nome>           nome dell'intestazione\n",
    "      --bg                     aperto in background come tab\n",
    "\n",
    "  -h, --help                   questo testo\n",
    "  --version                    versione\n",
    "\n",
    "Ogni -w inizia un nuovo gruppo; l'ultimo workspace indicato resta attivo. Senza -w i terminali\n",
    "vanno nel workspace della cartella corrente. Se spritzer è già aperto il comando va a quella finestra.\n",
    "\n",
    "Esempio:\n",
    "  spritzer -w C:\\progetto -t claude -t pwsh --title build -w D:\\altro -t ssh:server --bg",
);

/// Analizza gli argomenti (senza il nome del programma). Le virgolette le ha già tolte la shell.
pub fn parse(args: &[String]) -> Result<Launch, String> {
    let mut groups: Vec<Group> = Vec::new();
    let mut i = 0;
    while i < args.len() {
        let raw = args[i].as_str();
        i += 1;
        // `--flag=valore` (solo per i flag lunghi).
        let (flag, inline) = match raw.strip_prefix("--").and_then(|_| raw.split_once('=')) {
            Some((f, v)) => (f, Some(v.to_string())),
            None => (raw, None),
        };
        if !VALUE_FLAGS.contains(&flag) {
            return Err(if raw.starts_with('-') { format!("opzione sconosciuta: {raw}") } else { format!("argomento inatteso: {raw}") });
        }
        if flag == "--bg" {
            if inline.is_some() {
                return Err("--bg non vuole un valore".into());
            }
            last_term(&mut groups, flag)?.background = true;
            continue;
        }
        let value = match inline {
            Some(v) => v,
            None => match args.get(i) {
                Some(v) if !VALUE_FLAGS.contains(&v.as_str()) => {
                    i += 1;
                    v.clone()
                }
                _ => return Err(format!("{flag}: valore mancante")),
            },
        };
        if value.trim().is_empty() {
            return Err(format!("{flag}: valore vuoto"));
        }
        match flag {
            "-w" | "--workspace" => groups.push(Group { folder: Some(value), terminals: Vec::new() }),
            "-t" | "--terminal" => {
                let term = Term { program: value, ..Default::default() };
                match term.kind() {
                    Kind::Ssh(n) | Kind::Wsl(n) if n.is_empty() => return Err(format!("{flag}: nome mancante in «{}»", term.program)),
                    _ => {}
                }
                match groups.last_mut() {
                    Some(g) => g.terminals.push(term),
                    None => groups.push(Group { folder: None, terminals: vec![term] }),
                }
            }
            "-d" | "--dir" => last_term(&mut groups, flag)?.dir = Some(value),
            "--title" => last_term(&mut groups, flag)?.title = Some(value),
            _ => unreachable!(),
        }
    }
    if groups.is_empty() {
        return Err("nessun workspace o terminale indicato (vedi --help)".into());
    }
    Ok(Launch { groups })
}

/// Ultimo terminale indicato, a cui si riferiscono `-d`, `--title` e `--bg`.
fn last_term<'a>(groups: &'a mut [Group], flag: &str) -> Result<&'a mut Term, String> {
    groups.last_mut().and_then(|g| g.terminals.last_mut()).ok_or_else(|| format!("{flag}: va indicato dopo un terminale (-t)"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn help_mantiene_indentazione() {
        assert!(HELP.contains("\n  -w, --workspace"));
        assert!(HELP.contains("\n                               opencode, copilot"));
        assert!(HELP.contains("\n      --title <nome>"));
    }

    fn p(s: &str) -> Result<Launch, String> {
        parse(&s.split_whitespace().map(String::from).collect::<Vec<_>>())
    }

    fn args(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn groups_and_order() {
        let l = p("-w C:\\a -t claude -t pwsh -w D:\\b -t ssh:srv").unwrap();
        assert_eq!(l.groups.len(), 2);
        assert_eq!(l.groups[0].folder.as_deref(), Some("C:\\a"));
        assert_eq!(l.groups[0].terminals.iter().map(|t| t.program.as_str()).collect::<Vec<_>>(), ["claude", "pwsh"]);
        assert_eq!(l.groups[1].terminals[0].kind(), Kind::Ssh("srv".into()));
    }

    #[test]
    fn terminal_options_bind_to_previous_terminal() {
        let l = p("-w C:\\a -t claude --title build --bg -d sub -t pwsh").unwrap();
        let t = &l.groups[0].terminals;
        assert_eq!((t[0].title.as_deref(), t[0].background, t[0].dir.as_deref()), (Some("build"), true, Some("sub")));
        assert_eq!((t[1].title.as_deref(), t[1].background, t[1].dir.as_deref()), (None, false, None));
    }

    #[test]
    fn terminals_without_workspace_and_empty_workspace() {
        let l = p("-t cmd -t pwsh").unwrap();
        assert_eq!(l.groups.len(), 1);
        assert_eq!(l.groups[0].folder, None);
        assert_eq!(l.clone().with_default_folder("C:\\cwd").groups[0].folder.as_deref(), Some("C:\\cwd"));
        let rel = p("-w sub -t cmd").unwrap().with_default_folder("C:\\cwd");
        assert_eq!(rel.groups[0].folder.as_deref(), Some("C:\\cwd\\sub"));
        let l = p("-w C:\\a -w C:\\b").unwrap();
        assert!(l.groups.iter().all(|g| g.terminals.is_empty()));
        // -t dopo un gruppo senza cartella resta nel gruppo; -w dopo -t apre un gruppo nuovo.
        let l = p("-t cmd -w C:\\b -t pwsh").unwrap();
        assert_eq!((l.groups[0].folder.clone(), l.groups[1].folder.clone()), (None, Some("C:\\b".into())));
    }

    #[test]
    fn repeated_same_workspace_stays_two_groups() {
        assert_eq!(p("-w C:\\a -t cmd -w C:\\a -t pwsh").unwrap().groups.len(), 2);
    }

    #[test]
    fn long_flags_and_equals() {
        let l = p("--workspace=C:\\a --terminal=claude --title=x --dir=sub --bg").unwrap();
        let t = &l.groups[0].terminals[0];
        assert_eq!((l.groups[0].folder.as_deref(), t.program.as_str(), t.title.as_deref(), t.dir.as_deref(), t.background), (Some("C:\\a"), "claude", Some("x"), Some("sub"), true));
        // Il valore dopo il primo `=` può contenere spazi e altri `=`.
        let l = parse(&args(&["--terminal=cmd /k echo a=b"])).unwrap();
        assert_eq!(l.groups[0].terminals[0].program, "cmd /k echo a=b");
    }

    #[test]
    fn quoted_command_line_is_one_argument() {
        let l = parse(&args(&["-w", "C:\\my dir", "-t", "ssh user@host -p 22", "-t", "wsl:Ubuntu 22"])).unwrap();
        assert_eq!(l.groups[0].folder.as_deref(), Some("C:\\my dir"));
        assert_eq!(l.groups[0].terminals[0].kind(), Kind::Command("ssh user@host -p 22".into()));
        assert_eq!(l.groups[0].terminals[1].kind(), Kind::Wsl("Ubuntu 22".into()));
    }

    #[test]
    fn kinds() {
        let k = |s: &str| Term { program: s.into(), ..Default::default() }.kind();
        assert_eq!(k("Claude"), Kind::Claude);
        assert_eq!(k(" codex "), Kind::Codex);
        assert_eq!(k("opencode"), Kind::OpenCode);
        assert_eq!(k("COPILOT"), Kind::Copilot);
        assert_eq!((k("agy"), k(" Antigravity ")), (Kind::Antigravity, Kind::Antigravity));
        assert_eq!(k("shell"), Kind::Shell);
        assert_eq!(k("pwsh"), Kind::Command("pwsh".into()));
        assert_eq!(k("wsl"), Kind::Command("wsl".into()));
        assert_eq!(k("WSL:Debian"), Kind::Wsl("Debian".into()));
        assert_eq!(k("SSH:Sidi2"), Kind::Ssh("Sidi2".into()));
    }

    #[test]
    fn errors() {
        assert!(p("").unwrap_err().contains("nessun"));
        assert!(p("-x").unwrap_err().contains("sconosciuta"));
        assert!(p("--bogus=1").unwrap_err().contains("sconosciuta"));
        assert!(p("pwsh").unwrap_err().contains("inatteso"));
        assert!(p("-w").unwrap_err().contains("mancante"));
        assert!(p("-w -t cmd").unwrap_err().contains("mancante"));
        assert!(p("-t cmd -d").unwrap_err().contains("mancante"));
        assert!(p("-w C:\\a --bg").unwrap_err().contains("-t"));
        assert!(p("--title x -t cmd").unwrap_err().contains("-t"));
        assert!(p("-d x").unwrap_err().contains("-t"));
        assert!(p("-t cmd --bg=1").unwrap_err().contains("valore"));
        assert!(p("-t ssh:").unwrap_err().contains("nome"));
        assert!(p("-t wsl:").unwrap_err().contains("nome"));
        assert!(parse(&args(&["-t", " "])).unwrap_err().contains("vuoto"));
    }

    #[test]
    fn help_and_json_roundtrip() {
        assert!(wants_help(&args(&["-t", "cmd", "--help"])));
        assert!(!wants_help(&args(&["-t", "cmd"])));
        let l = p("-w C:\\a -t claude --title x --bg -w D:\\b").unwrap();
        assert_eq!(Launch::from_json(l.to_json().as_bytes()), Some(l));
        assert_eq!(Launch::from_json(b"not json"), None);
    }
}
