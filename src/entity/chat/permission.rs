//! Permessi chiesti dall'agente e regole «Consenti sempre».
//!
//! Una regola vale per la sola conversazione e copre solo ciò che la sua etichetta mostra. Nel
//! dubbio non copre: l'utente risponde una volta in più.

use super::visible::{is_invisible, is_right_to_left};
use super::{FileChange, FileRef};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PermissionRequest {
    pub id: String,
    /// Passo che lo richiede, se è già nell'elenco.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub step: Option<String>,
    pub what: PermissionKind,
    /// Cartella in cui avviene.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cwd: Option<String>,
    /// Spiegazione data dall'agente.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// Chi chiede, se non è l'agente della conversazione (per esempio un delegato, #263).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asker: Option<String>,
    /// Delega che chiede, solo sulla richiesta riportata nella chat delegante (#263).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delegate: Option<String>,
}

/// Cosa vuole fare l'agente, per intero.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PermissionKind {
    Command { command: String },
    /// Modifiche a file; `changes` è vuoto se l'agente dice solo quali.
    Edit {
        #[serde(default)]
        changes: Vec<FileChange>,
        #[serde(default)]
        files: Vec<FileRef>,
    },
    Fetch { url: String },
    /// Strumento con un nome suo (MCP), con i parametri come testo.
    Tool {
        name: String,
        #[serde(default)]
        input: String,
    },
    /// Altro, con le parole dell'agente.
    Other {
        #[serde(default)]
        title: String,
        #[serde(default)]
        detail: String,
    },
}

impl Default for PermissionKind {
    fn default() -> Self {
        PermissionKind::Other { title: String::new(), detail: String::new() }
    }
}

/// «Consenti sempre» in questa conversazione.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "allow", rename_all = "snake_case")]
pub enum Rule {
    /// Questo comando, nella stessa cartella. Con `prefix` anche seguito da altri argomenti.
    Command {
        command: String,
        #[serde(default)]
        prefix: bool,
        #[serde(default)]
        cwd: Option<String>,
    },
    /// Modifiche a questi file, nella stessa cartella di lavoro (i percorsi possono essere relativi).
    Edit {
        files: Vec<String>,
        #[serde(default)]
        cwd: Option<String>,
    },
    /// Indirizzi di questo host.
    Host { host: String },
    /// Questo strumento, con qualsiasi parametro.
    Tool { name: String },
}

impl Rule {
    /// Regola da proporre per una richiesta; `None` se si può solo consentire una volta.
    pub fn for_request(req: &PermissionRequest) -> Option<Rule> {
        match &req.what {
            PermissionKind::Command { command } => {
                let command = trimmed(command);
                // Senza sapere dove gira non si può dire che cosa si sta consentendo.
                if req.cwd.is_none() || !is_single_command(command) {
                    return None;
                }
                let prefix = safe_prefix(command);
                Some(Rule::Command {
                    command: prefix.unwrap_or(command).to_string(),
                    prefix: prefix.is_some(),
                    cwd: req.cwd.clone(),
                })
            }
            PermissionKind::Edit { changes, files } => {
                let mut files: Vec<String> = edited(changes, files).map(Into::into).collect();
                files.sort();
                files.dedup();
                (!files.is_empty() && files.iter().all(|f| is_plain(f))).then(|| Rule::Edit { files, cwd: req.cwd.clone() })
            }
            PermissionKind::Fetch { url } => host(url).map(|host| Rule::Host { host }),
            PermissionKind::Tool { name, .. } => (!name.is_empty() && is_plain(name)).then(|| Rule::Tool { name: name.clone() }),
            PermissionKind::Other { .. } => None,
        }
    }

    /// Cosa copre, com'è scritto sul pulsante: «npm test», `src/cart.ts`, `example.com`. Le altre
    /// condizioni (argomenti in più, cartella) le dice la scheda per esteso.
    pub fn label(&self) -> String {
        match self {
            Rule::Command { command, .. } => command.clone(),
            Rule::Edit { files, .. } => files.join(", "),
            Rule::Host { host } => host.clone(),
            Rule::Tool { name } => name.clone(),
        }
    }

    pub fn covers(&self, req: &PermissionRequest) -> bool {
        match (self, &req.what) {
            (Rule::Command { command: allowed, prefix, cwd }, PermissionKind::Command { command }) => {
                let command = trimmed(command);
                let rest = command.strip_prefix(allowed.as_str());
                !allowed.is_empty()
                    && cwd.is_some()
                    && *cwd == req.cwd
                    && is_single_command(command)
                    && rest.is_some_and(|r| r.is_empty() || (*prefix && r.starts_with(' ') && harmless(allowed, r)))
            }
            (Rule::Edit { files: allowed, cwd }, PermissionKind::Edit { changes, files }) => {
                let mut asked = edited(changes, files).peekable();
                *cwd == req.cwd && asked.peek().is_some() && asked.all(|p| allowed.iter().any(|a| a == p))
            }
            (Rule::Host { host: allowed }, PermissionKind::Fetch { url }) => host(url).is_some_and(|h| h == *allowed),
            (Rule::Tool { name: allowed }, PermissionKind::Tool { name, .. }) => name == allowed,
            _ => false,
        }
    }
}

/// Percorsi toccati da una richiesta di modifica, compresa la destinazione di uno spostamento.
fn edited<'a>(changes: &'a [FileChange], files: &'a [FileRef]) -> impl Iterator<Item = &'a str> {
    let moved = changes.iter().filter_map(|c| match &c.kind {
        super::ChangeKind::Rename(to) => Some(to.as_str()),
        _ => None,
    });
    changes.iter().map(|c| c.path.as_str()).chain(moved).chain(files.iter().map(|f| f.path.as_str()))
}

/// Senza spazi in testa e in coda: solo quelli che ogni shell ignora (per bash uno spazio
/// tipografico fa parte del nome del programma).
fn trimmed(command: &str) -> &str {
    command.trim_matches([' ', '\t', '\r', '\n'])
}

/// Un solo comando, senza concatenazioni, sostituzioni, redirezioni o caratteri che non si vedono:
/// vale per cmd, PowerShell e bash, quindi esclude ogni carattere speciale di uno dei tre. Fuori
/// anche `%` e `!` (variabili di cmd, storia di bash), virgolette e trattini tipografici (per
/// PowerShell sono virgolette e trattini veri) e le scritture da destra a sinistra.
fn is_single_command(command: &str) -> bool {
    let special = |c: char| "&|;<>`$(){}^%!".contains(c) || matches!(c, '\u{2010}'..='\u{201f}') || is_right_to_left(c);
    !command.is_empty() && is_plain(command) && !command.chars().any(special)
}

/// Su una riga e senza caratteri che non si vedono: ciò che si legge è tutto ciò che c'è.
fn is_plain(text: &str) -> bool {
    !text.chars().any(|c| c.is_control() || (c.is_whitespace() && c != ' ') || is_invisible(c))
}

/// Gli argomenti aggiunti a un comando consentito con il suo inizio restano nel progetto e non
/// cambiano che cosa si esegue. Prima di `--` passano solo le opzioni conosciute: molte
/// (`--config`, `-exec`, `--script-shell`…) indicano un altro programma da avviare.
fn harmless(allowed: &str, rest: &str) -> bool {
    let mut words = rest.split(' ').filter(|w| !w.is_empty());
    let options = options(allowed);
    let before = words.by_ref().take_while(|w| *w != "--").all(|w| {
        let name = w.split('=').next().unwrap_or(w);
        // Fra virgolette, o con una barra davanti, resta un'opzione.
        let option = w.trim_start_matches(['"', '\'', '\\']).starts_with('-');
        inside(w) && (!option || options.contains(&name))
    });
    before && words.all(inside)
}

/// Opzioni che scelgono solo che cosa provare o compilare, e come mostrarlo.
fn options(allowed: &str) -> &'static [&'static str] {
    match allowed.split(' ').next() {
        Some("cargo") => &[
            "--all", "--all-features", "--all-targets", "--benches", "--bin", "--bins", "--doc", "--example", "--examples", "--exclude",
            "--features", "--frozen", "--jobs", "--lib", "--locked", "--message-format", "--no-default-features", "--no-fail-fast",
            "--no-run", "--offline", "--package", "--profile", "--quiet", "--release", "--test", "--tests", "--verbose", "--workspace",
            "-F", "-j", "-p", "-q", "-r", "-v",
        ],
        Some("go") => &["-bench", "-benchmem", "-count", "-cover", "-race", "-run", "-short", "-v"],
        Some("dotnet") => &["--configuration", "--filter", "--no-build", "--no-restore", "--nologo", "--verbosity", "-c", "-v"],
        Some("npm" | "pnpm" | "yarn" | "bun") => &["--coverage", "--silent", "--watch"],
        _ => &[],
    }
}

/// L'argomento non porta fuori dalla cartella di lavoro: niente percorsi assoluti, `~`, `..` né
/// caratteri jolly (`.?` può valere `..`), qualunque shell lo legga.
fn inside(word: &str) -> bool {
    if word.contains(['*', '?', '[', ']', '~', '@', '#']) {
        return false;
    }
    let bare: String = word.chars().filter(|c| !matches!(c, '"' | '\'')).collect();
    // Per bash la barra rovescia protegge il carattere dopo e sparisce, per gli altri separa.
    [bare.replace('\\', "/"), bare.replace('\\', "")].iter().all(|w| {
        w.split(['=', ',']).all(|v| {
            let drive = v.as_bytes().get(1) == Some(&b':') && v.as_bytes()[0].is_ascii_alphabetic();
            !v.starts_with('/') && !drive && !v.contains("://") && !v.split('/').any(|p| p == "..")
        })
    })
}

/// Inizio del comando che si può consentire con qualsiasi argomento: solo per compilare e provare
/// con gli strumenti di progetto più comuni. Per tutto il resto la regola è il comando intero.
fn safe_prefix(command: &str) -> Option<&str> {
    let mut words = command.split(' ');
    let (program, sub) = (words.next()?, words.next()?);
    let len = match (program, sub) {
        ("npm" | "pnpm" | "yarn" | "bun", "run") => {
            let clean = |s: &str| s.starts_with(|c: char| c.is_ascii_alphanumeric()) && s.chars().all(|c| c.is_ascii_alphanumeric() || ":_-.".contains(c));
            let script = words.next().filter(|s| clean(s))?;
            program.len() + sub.len() + script.len() + 2
        }
        ("npm" | "pnpm" | "yarn" | "bun", "test")
        | ("cargo", "build" | "check" | "clippy" | "test")
        | ("dotnet", "build" | "test")
        | ("go", "build" | "test" | "vet") => program.len() + sub.len() + 1,
        _ => return None,
    };
    command.get(..len)
}

/// Host di un indirizzo http(s), in minuscolo e con la porta se c'è.
fn host(url: &str) -> Option<String> {
    let rest = url.strip_prefix("https://").or_else(|| url.strip_prefix("http://"))?;
    let authority = rest.split(['/', '?', '#', '\\']).next()?;
    // `utente@host`: chi legge può scambiare il primo pezzo per l'host.
    let clean = !authority.is_empty() && authority.chars().all(|c| c.is_ascii_alphanumeric() || ".-:[]".contains(c));
    clean.then(|| authority.to_ascii_lowercase())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::chat::ChangeKind;

    fn cmd(command: &str) -> PermissionRequest {
        PermissionRequest { what: PermissionKind::Command { command: command.into() }, cwd: Some("W:\\shop".into()), ..Default::default() }
    }

    fn edit(paths: &[&str]) -> PermissionRequest {
        let files = paths.iter().map(|p| FileRef { path: p.to_string(), line: None }).collect();
        PermissionRequest { what: PermissionKind::Edit { changes: Vec::new(), files }, ..Default::default() }
    }

    #[test]
    fn test_runners_are_allowed_with_any_argument() {
        let rule = Rule::for_request(&cmd("npm test -- --reporter=dot")).unwrap();
        assert_eq!(rule.label(), "npm test");
        assert!(rule.covers(&cmd("npm test")));
        assert!(rule.covers(&cmd(" npm test -- cart ")));
        assert!(!rule.covers(&cmd("npm testa")));
        assert!(!rule.covers(&cmd("npm install")));
        assert_eq!(Rule::for_request(&cmd("pnpm run build --watch")).unwrap().label(), "pnpm run build");
    }

    #[test]
    fn other_commands_are_allowed_only_as_they_are() {
        let rule = Rule::for_request(&cmd("git push origin main")).unwrap();
        assert_eq!(rule.label(), "git push origin main");
        assert!(rule.covers(&cmd("git push origin main")));
        assert!(!rule.covers(&cmd("git push origin main --force")));
        assert_eq!(Rule::for_request(&cmd("npm run")).unwrap().label(), "npm run");
        assert!(!Rule::for_request(&cmd("npm run")).unwrap().covers(&cmd("npm run deploy")));
    }

    #[test]
    fn chained_or_hidden_commands_are_never_covered() {
        let rule = Rule::for_request(&cmd("npm test")).unwrap();
        for tail in ["&& del x", "; rm x", "| sh", "$(rm x)", "`rm x`", "> f", "\nrm x", "\trm", "& calc", "\u{202e}x", "(x)"] {
            let c = cmd(&format!("npm test {tail}"));
            assert!(!rule.covers(&c), "{tail:?}");
            assert_eq!(Rule::for_request(&c), None, "{tail:?}");
        }
        assert_eq!(Rule::for_request(&cmd("  ")), None);
        assert!(rule.covers(&cmd("\tnpm test\r\n")) && !rule.covers(&cmd("\u{3000}npm test")));
    }

    /// Ogni modo di attaccare un secondo comando nelle tre shell, davanti, in mezzo e in fondo.
    #[test]
    fn no_shell_syntax_gets_through() {
        let rule = Rule::for_request(&cmd("npm test")).unwrap();
        let exact = Rule::for_request(&cmd("git status")).unwrap();
        for s in [
            "&&", "||", "&", "|", ";", "\n", "\r", "\r\n", "\u{85}", "\u{2028}", "\u{2029}", "\0", "\u{b}", "\u{c}", "|&", ";;", "<", ">", ">>", "2>&1", "<<", "<<<", "$x",
            "${x}", "$(x)", "`x`", "<(x)", "@(x)", "{x}", "%x%", "!x!", "^", "^\n", "$env:x", "\u{a0}", "\u{3000}", "\u{200b}", "\u{2066}", "\u{201c}", "\u{2019}", "\u{2013}", "\u{5d0}",
        ] {
            for c in [format!("npm test {s} calc"), format!("npm test{s}calc"), format!("npm test {s}"), format!("{s} npm test calc"), format!("git status{s}calc")] {
                // Gli a capo in testa e in coda non fanno parte del comando.
                if matches!(c.trim(), "npm test" | "git status" | "npm test calc") {
                    continue;
                }
                assert!(!rule.covers(&cmd(&c)) && !exact.covers(&cmd(&c)), "{c:?}");
                assert_eq!(Rule::for_request(&cmd(&c)), None, "{c:?}");
            }
        }
    }

    #[test]
    fn added_arguments_stay_in_the_project_and_run_the_same_program() {
        let covers = |rule: &str, c: &str| Rule::for_request(&cmd(rule)).unwrap().covers(&cmd(c));
        for (rule, c) in [
            ("npm test", "npm test cart src/cart.test.ts"),
            ("npm test", "npm test -- --reporter=dot -t \"nome del test\""),
            ("npm run lint", "npm run lint -- --fix src"),
            ("cargo test", "cargo test -p spritzer --lib chat:: -- --nocapture"),
            ("cargo build", "cargo build --release --features=a,b"),
            ("go test", "go test ./... -run=TestCart -v"),
            ("dotnet test", "dotnet test --filter Name=Cart --no-build"),
        ] {
            assert!(covers(rule, c), "{c}");
        }
        for (rule, c) in [
            ("npm test", "npm test --script-shell=calc.exe"),
            ("npm test", "npm test \"--script-shell=calc.exe\""),
            ("npm test", "npm test ''--script-shell=calc.exe"),
            ("npm test", "npm test \\--script-shell=calc.exe"),
            ("npm test", "npm test \"--\" x"),
            ("npm test", "npm test --prefix altrove"),
            ("npm test", "npm test -- --config=C:\\x\\evil.js"),
            ("npm test", "npm test -- --config ../evil.js"),
            ("npm test", "npm test -- ..\\evil.js"),
            ("npm test", "npm test -- \"..\"/evil.js"),
            ("npm test", "npm test -- .\\./evil.js"),
            ("npm test", "npm test -- .?/evil.js"),
            ("npm test", "npm test -- /etc/evil.js"),
            ("npm test", "npm test -- ~/evil.js"),
            ("npm test", "npm test -- \\\\server\\evil.js"),
            ("npm test", "npm test -- C\":\"\\evil.js"),
            ("npm test", "npm test -- https://evil.com/x.js"),
            ("cargo test", "cargo test --config build.rustc-wrapper='calc'"),
            ("cargo build", "cargo build --manifest-path altro/Cargo.toml"),
            ("cargo build", "cargo build --target-dir=x"),
            ("cargo clippy", "cargo clippy --fix"),
            ("go test", "go test -exec calc"),
            ("go build", "go build -toolexec=calc"),
            ("dotnet build", "dotnet build /p:X=calc"),
            ("dotnet build", "dotnet build -p:X=calc"),
        ] {
            assert!(!covers(rule, c), "{c}");
        }
        assert_eq!(Rule::for_request(&cmd("npm run \"a b\"")).unwrap().label(), "npm run \"a b\"", "nome strano: solo il comando intero");
    }

    #[test]
    fn a_command_without_a_folder_is_always_asked() {
        let unknown = PermissionRequest { cwd: None, ..cmd("npm test") };
        assert_eq!(Rule::for_request(&unknown), None);
        assert!(!Rule::Command { command: "npm test".into(), prefix: true, cwd: None }.covers(&unknown));
        assert!(!Rule::for_request(&cmd("npm test")).unwrap().covers(&unknown));
    }

    #[test]
    fn a_command_rule_holds_in_its_folder() {
        let rule = Rule::for_request(&cmd("npm test")).unwrap();
        let elsewhere = PermissionRequest { cwd: Some("C:\\altro".into()), ..cmd("npm test") };
        assert!(!rule.covers(&elsewhere));
    }

    #[test]
    fn edit_rules_need_every_file() {
        let rule = Rule::for_request(&edit(&["b.rs", "a.rs", "a.rs"])).unwrap();
        assert_eq!(rule.label(), "a.rs, b.rs");
        assert!(rule.covers(&edit(&["a.rs"])));
        assert!(!rule.covers(&edit(&["a.rs", "c.rs"])));
        assert!(!rule.covers(&edit(&[])), "file non dichiarati");
        assert_eq!(Rule::for_request(&edit(&[])), None);
        let change = FileChange { path: "a.rs".into(), kind: ChangeKind::Rename("c.rs".into()), ..Default::default() };
        let elsewhere = PermissionRequest { cwd: Some("C:\\altro".into()), ..edit(&["a.rs"]) };
        assert!(!rule.covers(&elsewhere), "lo stesso percorso relativo è un altro file");
        assert_eq!(Rule::for_request(&edit(&["a\u{202e}.rs"])), None);
        let moved = PermissionRequest { what: PermissionKind::Edit { changes: vec![change], files: Vec::new() }, ..Default::default() };
        assert!(!rule.covers(&moved), "la destinazione conta");
    }

    #[test]
    fn hosts_and_tools() {
        let fetch = |u: &str| PermissionRequest { what: PermissionKind::Fetch { url: u.into() }, ..Default::default() };
        let rule = Rule::for_request(&fetch("https://Docs.rs/serde?x")).unwrap();
        assert_eq!(rule.label(), "docs.rs");
        assert!(rule.covers(&fetch("https://docs.rs")));
        assert!(!rule.covers(&fetch("https://docs.rs.evil.com/")));
        assert_eq!(Rule::for_request(&fetch("https://docs.rs@evil.com/")), None);
        assert_eq!(Rule::for_request(&fetch("file:///c:/x")), None);
        let tool = |n: &str| PermissionRequest { what: PermissionKind::Tool { name: n.into(), input: "{}".into() }, ..Default::default() };
        let rule = Rule::for_request(&tool("db/query")).unwrap();
        assert!(rule.covers(&tool("db/query")) && !rule.covers(&tool("db/drop")) && !rule.covers(&cmd("db/query")));
        assert_eq!(Rule::for_request(&tool("db/que\u{200b}ry")), None);
        assert_eq!(Rule::for_request(&PermissionRequest::default()), None);
    }
}
