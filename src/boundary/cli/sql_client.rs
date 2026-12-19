//! Client a riga di comando `spritzer-sql`: interroga i database delle connessioni configurate
//! nella scheda SQL di Spritzer (CLI e server MCP).
//!
//! Per ora c'è l'ossatura: analisi degli argomenti, aiuto, versione, codici di uscita e
//! separazione fra stdout (dati) e stderr (messaggi ed errori). Le funzionalità di
//! interrogazione arrivano con le sotto-feature della issue #9.

use crate::boundary::system::sql::secret_key;
use crate::entity::config::Config;
use crate::entity::sql::{ColClass, Column, ResultSet, SqlConfig, SqlConnection};
use crate::entity::sql_view;
use std::io::Write;

/// Riuscito.
pub const EXIT_OK: i32 = 0;
/// Errore SQL o di connessione.
pub const EXIT_SQL_ERROR: i32 = 1;
/// Argomenti sbagliati o opzione sconosciuta.
pub const EXIT_BAD_ARGS: i32 = 2;
/// Connessione non idonea alla CLI o modifica non consentita.
pub const EXIT_NOT_ALLOWED: i32 = 3;

/// Comando riconosciuto dagli argomenti.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    Help,
    Version,
    ListConnections { all: bool, format: OutFormat },
}

/// Formato dell'output (`--format`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum OutFormat {
    /// Tabella di testo a passo fisso.
    #[default]
    Table,
    Tsv,
    Csv,
    Json,
    Markdown,
}

impl OutFormat {
    pub fn parse(s: &str) -> Option<OutFormat> {
        Some(match s.trim().to_ascii_lowercase().as_str() {
            "tabella" | "table" | "text" | "testo" => OutFormat::Table,
            "tsv" => OutFormat::Tsv,
            "csv" => OutFormat::Csv,
            "json" => OutFormat::Json,
            "markdown" | "md" => OutFormat::Markdown,
            _ => return None,
        })
    }

    fn view(self) -> sql_view::Format {
        match self {
            OutFormat::Table => sql_view::Format::Text,
            OutFormat::Tsv => sql_view::Format::Tsv,
            OutFormat::Csv => sql_view::Format::Csv,
            OutFormat::Json => sql_view::Format::Json,
            OutFormat::Markdown => sql_view::Format::Markdown,
        }
    }
}

/// Il risultato nel formato scelto (con le intestazioni), una riga per volta con `\n` finale.
pub fn render(rs: &ResultSet, format: OutFormat) -> String {
    let rows: Vec<usize> = (0..rs.rows.len()).collect();
    let mut text = sql_view::export(format.view(), rs, &rows, 0..rs.columns.len(), true, "");
    if !text.ends_with('\n') {
        text.push('\n');
    }
    text
}

/// Risultato di sole colonne di testo.
pub fn text_result(columns: &[&str], rows: Vec<Vec<String>>) -> ResultSet {
    ResultSet {
        columns: columns.iter().map(|c| Column { name: (*c).to_string(), type_name: String::new(), class: ColClass::Text }).collect(),
        rows: rows.into_iter().map(|r| r.into_iter().map(|v| Some(v.into_boxed_str())).collect::<Vec<_>>().into_boxed_slice()).collect(),
        truncated: false,
    }
}

pub const HELP: &str = "\
spritzer-sql — interroga dalla riga di comando i database delle connessioni configurate nella
scheda SQL di Spritzer.

Uso:
  spritzer-sql --help | -h
  spritzer-sql --version
  spritzer-sql --list-connections [--all] [--format FORMAT]
  spritzer-sql --connection NOME (--query \"SQL\" | --query - | --file FILE) [--format FORMAT] [--max-rows N] [--timeout SECONDI] [--autocommit]
  spritzer-sql --connection NOME --tables [SCHEMA] [--format FORMAT]
  spritzer-sql --connection NOME --describe [SCHEMA.]TABELLA [--format FORMAT]
  spritzer-sql --mcp
  spritzer-sql --mcp install | uninstall

Opzioni:
  -h, --help                 mostra questo aiuto ed esce
  --version                  mostra la versione ed esce
  --list-connections         elenca le connessioni idonee alla riga di comando; --all aggiunge
                             le non idonee con il motivo
  --connection NOME          connessione da usare (il nome non distingue maiuscole e minuscole)
  --query SQL                istruzione o script SQL; con - lo legge dallo standard input
  --file FILE                legge lo script SQL dal file
  --format FORMAT            formato dell'output: tabella (predefinito), tsv, csv, json, markdown
  --max-rows N               numero massimo di righe per risultato
  --timeout SECONDI          timeout della query
  --autocommit               esegue ogni istruzione in autocommit invece che in un'unica transazione
  --tables [SCHEMA]          elenca tabelle e viste (schema predefinito se manca)
  --describe TABELLA         mostra colonne, vincoli e indici di [SCHEMA.]TABELLA
  --mcp                      avvia il server MCP su stdio; install e uninstall lo registrano o
                             lo rimuovono dagli agenti

Regole:
  - Si usano solo le connessioni idonee alla CLI: servono una prova di connessione riuscita e,
    se la connessione usa una password, la password salvata nella Gestione credenziali di
    Windows (non viene mai chiesta a terminale).
  - Le istruzioni che modificano i dati (INSERT, UPDATE, DELETE, MERGE, DDL) sono consentite
    solo se è attivo «Consenti modifiche dalla CLI e da MCP» nella connessione.
  - I dati vanno su stdout; avvisi, riepiloghi ed errori su stderr.

Codici di uscita:
  0  riuscito
  1  errore SQL o di connessione
  2  argomenti sbagliati
  3  connessione non idonea o modifica non consentita

Esempi:
  spritzer-sql --list-connections
  spritzer-sql --list-connections --format json --all
  spritzer-sql --connection \"NOME\" --query \"SELECT 1\"
  spritzer-sql --connection \"NOME\" --query \"SELECT * FROM clienti\" --format tsv --max-rows 50
  Get-Content query.sql | spritzer-sql --connection \"NOME\" --query -
  spritzer-sql --connection \"NOME\" --file query.sql --timeout 30
  spritzer-sql --connection \"NOME\" --tables
  spritzer-sql --connection \"NOME\" --describe dbo.clienti
  spritzer-sql --mcp
";

/// Opzioni e comandi riconosciuti da [`parse_args`]: ognuno deve comparire in [`HELP`] (test).
/// Chi aggiunge un'opzione la mette qui e la descrive nell'aiuto.
pub const OPTIONS: &[&str] = &["-h", "--help", "--version", "--list-connections", "--all", "--format"];

/// Analizza gli argomenti (senza il nome del programma) e restituisce il comando da eseguire.
pub fn parse_args(args: &[String]) -> Result<Action, String> {
    if args.is_empty() {
        return Ok(Action::Help);
    }
    let mut help = false;
    let mut version = false;
    let mut list = false;
    let mut all = false;
    let mut format: Option<OutFormat> = None;
    let mut i = 0;
    while i < args.len() {
        let a = args[i].as_str();
        match a {
            "-h" | "--help" => help = true,
            "--version" => version = true,
            "--list-connections" => list = true,
            "--all" => all = true,
            "--format" => {
                i += 1;
                let v = args.get(i).ok_or("--format richiede un valore (tabella, tsv, csv, json, markdown)")?;
                format = Some(OutFormat::parse(v).ok_or_else(|| format!("formato sconosciuto: {v} (usa tabella, tsv, csv, json o markdown)"))?);
            }
            _ if a.starts_with('-') => return Err(format!("opzione sconosciuta: {a}")),
            _ => return Err(format!("argomento inatteso: {a}")),
        }
        i += 1;
    }
    let format_or_default = format.unwrap_or_default();
    if help || version {
        if args.len() > 1 {
            let extra = args.iter().find(|a| !matches!(a.as_str(), "-h" | "--help" | "--version")).unwrap_or(&args[1]);
            return Err(format!("argomento inatteso: {extra}"));
        }
        return Ok(if help { Action::Help } else { Action::Version });
    }
    if list {
        return Ok(Action::ListConnections { all, format: format_or_default });
    }
    if all {
        return Err("--all si usa con --list-connections".into());
    }
    Err("manca il comando (per esempio --list-connections)".into())
}

/// Testo di `--version`.
pub fn version_text() -> String {
    format!("spritzer-sql {}", env!("CARGO_PKG_VERSION"))
}

/// Perché una connessione non è usabile dalla CLI, `None` se lo è.
pub fn ineligible_reason(c: &SqlConnection) -> Option<&'static str> {
    let has_password = !c.needs_password() || crate::boundary::platform::secrets::get(&secret_key(&c.name)).is_some();
    c.cli_status(has_password).reason()
}

/// Server e database in una cella: `server/database`, o `DSN nome`.
fn endpoint(c: &SqlConnection) -> String {
    if c.server.trim().is_empty() && !c.dsn.trim().is_empty() {
        return format!("DSN {}", c.dsn.trim());
    }
    match c.database.trim() {
        "" => c.server.trim().to_string(),
        db => format!("{}/{db}", c.server.trim()),
    }
}

fn yes_no(v: bool) -> String {
    if v { "sì" } else { "no" }.to_string()
}

/// L'elenco di `--list-connections`: le idonee, con `all` anche le altre con il motivo.
pub fn connections_table(cfg: &SqlConfig, all: bool, reason: &dyn Fn(&SqlConnection) -> Option<&'static str>) -> ResultSet {
    let mut rows = Vec::new();
    for c in &cfg.connections {
        let why = reason(c);
        if why.is_some() && !all {
            continue;
        }
        let mut row = vec![c.name.trim().to_string(), c.group.trim().to_string(), c.profile().label.to_string(), endpoint(c), yes_no(c.read_only), yes_no(c.cli_writes)];
        if all {
            row.push(yes_no(why.is_none()));
            row.push(why.unwrap_or_default().to_string());
        }
        rows.push(row);
    }
    let mut columns = vec!["nome", "gruppo", "motore", "server/database", "sola lettura", "modifiche consentite"];
    if all {
        columns.extend(["idonea", "motivo"]);
    }
    text_result(&columns, rows)
}

/// Esegue il comando scrivendo su `out` (stdout) e `err` (stderr); restituisce il codice di
/// uscita. Separata da [`run`] per i test: `cfg` è la sezione `[sql]` e `reason` dice perché una
/// connessione non è idonea.
pub fn run_with<W: Write, E: Write>(args: &[String], cfg: &dyn Fn() -> SqlConfig, reason: &dyn Fn(&SqlConnection) -> Option<&'static str>, out: &mut W, err: &mut E) -> i32 {
    match parse_args(args) {
        Ok(Action::Help) => {
            let _ = out.write_all(HELP.as_bytes());
            EXIT_OK
        }
        Ok(Action::Version) => {
            let _ = writeln!(out, "{}", version_text());
            EXIT_OK
        }
        Ok(Action::ListConnections { all, format }) => {
            let cfg = cfg();
            let table = connections_table(&cfg, all, reason);
            if table.rows.is_empty() {
                let _ = writeln!(err, "spritzer-sql: nessuna connessione idonea{}", if all { "" } else { " (--all elenca anche le non idonee con il motivo)" });
            }
            let _ = out.write_all(render(&table, format).as_bytes());
            EXIT_OK
        }
        Err(message) => {
            let _ = writeln!(err, "spritzer-sql: {message}");
            let _ = writeln!(err, "Prova \"spritzer-sql --help\" per l'elenco dei comandi e delle opzioni.");
            EXIT_BAD_ARGS
        }
    }
}

/// Punto d'ingresso dell'eseguibile console `spritzer-sql`.
pub fn run(args: &[String]) -> i32 {
    let stdout = std::io::stdout();
    let stderr = std::io::stderr();
    let mut out = stdout.lock();
    let mut err = stderr.lock();
    run_with(args, &|| Config::load().sql, &ineligible_reason, &mut out, &mut err)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| s.to_string()).collect()
    }

    fn execute(items: &[&str]) -> (i32, String, String) {
        let mut out = Vec::new();
        let mut err = Vec::new();
        let code = run_with(&args(items), &|| SqlConfig::default(), &|_| None, &mut out, &mut err);
        (code, String::from_utf8(out).unwrap(), String::from_utf8(err).unwrap())
    }

    #[test]
    fn exit_codes() {
        assert_eq!((EXIT_OK, EXIT_SQL_ERROR, EXIT_BAD_ARGS, EXIT_NOT_ALLOWED), (0, 1, 2, 3));
    }

    #[test]
    fn no_args_and_help_print_help_on_stdout() {
        for command in [&[][..], &["--help"][..], &["-h"][..]] {
            let (code, out, err) = execute(command);
            assert_eq!(code, EXIT_OK);
            assert_eq!(out, HELP);
            assert!(err.is_empty());
            assert!(out.starts_with("spritzer-sql —"));
        }
        assert_eq!(parse_args(&args(&[])), Ok(Action::Help));
        assert_eq!(parse_args(&args(&["--help"])), Ok(Action::Help));
        assert_eq!(parse_args(&args(&["-h"])), Ok(Action::Help));
    }

    #[test]
    fn version() {
        let (code, out, err) = execute(&["--version"]);
        assert_eq!(code, EXIT_OK);
        assert_eq!(out, format!("spritzer-sql {}\n", env!("CARGO_PKG_VERSION")));
        assert!(err.is_empty());
        assert_eq!(parse_args(&args(&["--version"])), Ok(Action::Version));
    }

    #[test]
    fn unknown_or_wrong_arguments_exit_2_on_stderr() {
        for bad in ["--bogus", "-x", "query.sql"] {
            let (code, out, err) = execute(&[bad]);
            assert_eq!(code, EXIT_BAD_ARGS, "{bad}");
            assert!(out.is_empty(), "{bad}");
            assert!(err.contains(bad), "{err}");
            assert!(err.contains("--help"), "{err}");
        }
        let (code, out, err) = execute(&["--help", "extra"]);
        assert_eq!(code, EXIT_BAD_ARGS);
        assert!(out.is_empty());
        assert!(err.contains("extra"));
        assert!(parse_args(&args(&["--bogus"])).unwrap_err().contains("sconosciuta"));
        assert!(parse_args(&args(&["query.sql"])).unwrap_err().contains("inatteso"));
    }

    #[test]
    fn every_recognized_option_is_in_the_help() {
        for option in OPTIONS {
            assert!(HELP.contains(option), "l'aiuto non cita {option}");
            // Riconosciuta: mai «opzione sconosciuta».
            if let Err(e) = parse_args(&args(&[option])) {
                assert!(!e.contains("sconosciuta"), "{option}: {e}");
            }
        }
    }

    #[test]
    fn help_describes_every_command_option_rules_and_exit_codes() {
        for expected in [
            "--help", "-h", "--version",
            "--list-connections", "--all", "--connection", "--query", "--file",
            "--format", "--max-rows", "--timeout", "--autocommit",
            "--tables", "--describe", "--mcp", "install", "uninstall",
            "tabella", "tsv", "csv", "json", "markdown",
            "Gestione credenziali", "Consenti modifiche dalla CLI e da MCP",
            "0  riuscito", "1  errore SQL o di connessione", "2  argomenti sbagliati",
            "3  connessione non idonea o modifica non consentita",
            "Esempi:",
        ] {
            assert!(HELP.contains(expected), "l'aiuto non cita {expected}");
        }
    }

    fn conn(name: &str, group: &str, server: &str) -> SqlConnection {
        SqlConnection { name: name.into(), group: group.into(), engine: "sqlite".into(), server: server.into(), auth: crate::entity::sql::Auth::None, ..Default::default() }
    }

    fn sample() -> SqlConfig {
        let mut ok = conn("Prova", "Test", "c:/dati/prova.db");
        ok.cli_writes = true;
        let mut pg = conn("Altra", "", "host");
        pg.database = "db1".into();
        pg.read_only = true;
        SqlConfig { connections: vec![ok, pg], ..Default::default() }
    }

    fn reason_of(c: &SqlConnection) -> Option<&'static str> {
        if c.name == "Prova" { None } else { Some("mai provata") }
    }

    fn execute_list(items: &[&str]) -> (i32, String, String) {
        let mut out = Vec::new();
        let mut err = Vec::new();
        let code = run_with(&args(items), &sample, &reason_of, &mut out, &mut err);
        (code, String::from_utf8(out).unwrap(), String::from_utf8(err).unwrap())
    }

    #[test]
    fn list_connections_shows_only_eligible_by_default() {
        let (code, out, err) = execute_list(&["--list-connections"]);
        assert_eq!(code, EXIT_OK);
        assert!(err.is_empty());
        assert!(out.contains("Prova") && out.contains("c:/dati/prova.db") && out.contains("Test"), "{out}");
        assert!(!out.contains("Altra"), "{out}");
        assert!(out.contains("┌"), "tabella di testo di default: {out}");
    }

    #[test]
    fn list_connections_all_adds_reason_and_formats() {
        let (_, out, _) = execute_list(&["--list-connections", "--all", "--format", "tsv"]);
        let lines: Vec<&str> = out.lines().collect();
        assert_eq!(lines[0], "nome\tgruppo\tmotore\tserver/database\tsola lettura\tmodifiche consentite\tidonea\tmotivo");
        assert!(lines[1].starts_with("Prova\tTest\t") && lines[1].contains("\tno\tsì\tsì\t"), "{}", lines[1]);
        assert!(lines[2].contains("host/db1") && lines[2].ends_with("\tno\tmai provata"), "{}", lines[2]);
        let (_, json, _) = execute_list(&["--list-connections", "--all", "--format", "json"]);
        assert!(json.contains("\"motivo\"") && json.contains("mai provata"), "{json}");
        let (_, md, _) = execute_list(&["--list-connections", "--format", "markdown"]);
        assert!(md.starts_with("| nome | gruppo"), "{md}");
        let (_, csv, _) = execute_list(&["--list-connections", "--format", "csv"]);
        assert!(csv.starts_with("nome,gruppo"), "{csv}");
    }

    #[test]
    fn list_connections_bad_arguments() {
        for bad in [&["--format", "xml"][..], &["--list-connections", "--format"][..], &["--all"][..]] {
            let (code, out, err) = execute_list(bad);
            assert_eq!(code, EXIT_BAD_ARGS, "{bad:?}");
            assert!(out.is_empty());
            assert!(err.contains("--help"), "{err}");
        }
    }

    #[test]
    fn list_connections_empty_says_so_on_stderr() {
        let mut out = Vec::new();
        let mut err = Vec::new();
        let code = run_with(&args(&["--list-connections"]), &|| SqlConfig::default(), &|_| None, &mut out, &mut err);
        assert_eq!(code, EXIT_OK);
        assert!(String::from_utf8(err).unwrap().contains("nessuna connessione idonea"));
    }
}
