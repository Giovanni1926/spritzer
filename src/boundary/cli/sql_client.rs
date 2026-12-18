//! Client a riga di comando `spritzer-sql`: interroga i database delle connessioni configurate
//! nella scheda SQL di Spritzer (CLI e server MCP).
//!
//! Per ora c'è l'ossatura: analisi degli argomenti, aiuto, versione, codici di uscita e
//! separazione fra stdout (dati) e stderr (messaggi ed errori). Le funzionalità di
//! interrogazione arrivano con le sotto-feature della issue #9.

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
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Help,
    Version,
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
pub const OPTIONS: &[&str] = &["-h", "--help", "--version"];

/// Analizza gli argomenti (senza il nome del programma) e restituisce il comando da eseguire.
pub fn parse_args(args: &[String]) -> Result<Action, String> {
    let first = match args.first() {
        None => return Ok(Action::Help),
        Some(a) => a.as_str(),
    };
    let action = match first {
        "-h" | "--help" => Action::Help,
        "--version" => Action::Version,
        _ if first.starts_with('-') => return Err(format!("opzione sconosciuta: {first}")),
        _ => return Err(format!("argomento inatteso: {first}")),
    };
    if let Some(extra) = args.get(1) {
        return Err(format!("argomento inatteso: {extra}"));
    }
    Ok(action)
}

/// Testo di `--version`.
pub fn version_text() -> String {
    format!("spritzer-sql {}", env!("CARGO_PKG_VERSION"))
}

/// Esegue il comando scrivendo su `out` (stdout) e `err` (stderr); restituisce il codice di
/// uscita. Separata da [`run`] per i test.
pub fn run_with<W: Write, E: Write>(args: &[String], out: &mut W, err: &mut E) -> i32 {
    match parse_args(args) {
        Ok(Action::Help) => {
            let _ = out.write_all(HELP.as_bytes());
            EXIT_OK
        }
        Ok(Action::Version) => {
            let _ = writeln!(out, "{}", version_text());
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
    run_with(args, &mut out, &mut err)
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
        let code = run_with(&args(items), &mut out, &mut err);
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
}
