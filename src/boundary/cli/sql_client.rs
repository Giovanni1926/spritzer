//! Client a riga di comando `spritzer-sql`: interroga i database delle connessioni configurate
//! nella scheda SQL di Spritzer (CLI e server MCP).
//!
//! Per ora c'è l'ossatura: analisi degli argomenti, aiuto, versione, codici di uscita e
//! separazione fra stdout (dati) e stderr (messaggi ed errori). Le funzionalità di
//! interrogazione arrivano con le sotto-feature della issue #9.

use crate::boundary::cli::sql_mcp;
use crate::boundary::system::sql::catalog;
use crate::boundary::system::sql::{connect_string, secret_key};
use crate::entity::sql_catalog::ObjKind;
use crate::entity::sql_table_info::{self, ConsKind, TableInfo};
use crate::entity::config::Config;
use crate::entity::sql::{ColClass, Column, ResultSet, SqlConfig, SqlConnection};
use crate::entity::sql_view;
use crate::boundary::system::sql::exec::{self, ExecError, Options, Outcome, Tx};
use std::io::{Read, Write};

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
    Query(QueryArgs),
    /// `--mcp`: server MCP su stdio (src/boundary/cli/sql_mcp.rs).
    Mcp,
    /// `--mcp install` (`true`) o `--mcp uninstall` (`false`): registra o toglie il server negli
    /// agenti (Claude Code, Codex, Copilot).
    McpInstall(bool),
    /// `--connection NOME --tables [SCHEMA]`.
    Tables { connection: String, schema: Option<String>, format: OutFormat, timeout: Option<u32> },
    /// `--connection NOME --describe [SCHEMA.]TABELLA`.
    Describe { connection: String, table: String, format: OutFormat, timeout: Option<u32> },
}

/// Da dove viene lo script di `--connection NOME --query / --file`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ScriptSource {
    /// `--query "SQL"`.
    Inline(String),
    /// `--query -`: standard input.
    Stdin,
    /// `--file FILE`.
    File(String),
}

/// Argomenti di una query (`--connection NOME` con uno script).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QueryArgs {
    pub connection: String,
    pub source: ScriptSource,
    pub format: OutFormat,
    pub max_rows: Option<usize>,
    pub timeout: Option<u32>,
    pub autocommit: bool,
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
pub const OPTIONS: &[&str] = &["-h", "--help", "--version", "--list-connections", "--all", "--format", "--connection", "--query", "--file", "--max-rows", "--timeout", "--autocommit", "--tables", "--describe", "--mcp", "install", "uninstall"];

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
    let mut connection: Option<String> = None;
    let mut query: Option<String> = None;
    let mut file: Option<String> = None;
    let mut max_rows: Option<usize> = None;
    let mut timeout: Option<u32> = None;
    let mut autocommit = false;
    let mut mcp = false;
    let mut mcp_install: Option<bool> = None;
    let mut tables: Option<Option<String>> = None;
    let mut describe: Option<String> = None;
    let mut i = 0;
    fn value<'a>(args: &'a [String], i: &mut usize, what: &str) -> Result<&'a str, String> {
        *i += 1;
        args.get(*i).map(String::as_str).ok_or_else(|| format!("{} richiede un valore ({what})", args[*i - 1]))
    }
    while i < args.len() {
        let a = args[i].as_str();
        match a {
            "-h" | "--help" => help = true,
            "--version" => version = true,
            "--list-connections" => list = true,
            "--all" => all = true,
            "--autocommit" => autocommit = true,
            "--format" => {
                let v = value(args, &mut i, "tabella, tsv, csv, json, markdown")?;
                format = Some(OutFormat::parse(v).ok_or_else(|| format!("formato sconosciuto: {v} (usa tabella, tsv, csv, json o markdown)"))?);
            }
            "--mcp" => {
                mcp = true;
                // Sottocomando facoltativo: install o uninstall.
                match args.get(i + 1).map(String::as_str) {
                    Some("install") => (mcp_install, i) = (Some(true), i + 1),
                    Some("uninstall") => (mcp_install, i) = (Some(false), i + 1),
                    _ => {}
                }
            }
            "--tables" => {
                // Lo schema è facoltativo: se il prossimo argomento è un'opzione non è lo schema.
                let schema = args.get(i + 1).filter(|n| !n.starts_with('-')).cloned();
                if schema.is_some() {
                    i += 1;
                }
                tables = Some(schema);
            }
            "--describe" => describe = Some(value(args, &mut i, "[schema.]tabella")?.to_string()),
            "--connection" => connection = Some(value(args, &mut i, "nome della connessione")?.to_string()),
            "--query" => query = Some(value(args, &mut i, "istruzione SQL, oppure - per lo standard input")?.to_string()),
            "--file" => file = Some(value(args, &mut i, "file SQL")?.to_string()),
            "--max-rows" => {
                let v = value(args, &mut i, "numero di righe")?;
                max_rows = Some(v.trim().parse::<usize>().ok().filter(|n| *n >= 1).ok_or_else(|| format!("--max-rows richiede un intero maggiore di zero, non \"{v}\""))?);
            }
            "--timeout" => {
                let v = value(args, &mut i, "secondi")?;
                timeout = Some(v.trim().parse::<u32>().map_err(|_| format!("--timeout richiede un numero intero di secondi (0 = nessun limite), non \"{v}\""))?);
            }
            _ if a.starts_with('-') => return Err(format!("opzione sconosciuta: {a}")),
            _ => return Err(format!("argomento inatteso: {a}")),
        }
        i += 1;
    }
    if help || version {
        if args.len() > 1 {
            let extra = args.iter().find(|a| !matches!(a.as_str(), "-h" | "--help" | "--version")).unwrap_or(&args[1]);
            return Err(format!("argomento inatteso: {extra}"));
        }
        return Ok(if help { Action::Help } else { Action::Version });
    }
    let format = format.unwrap_or_default();
    if mcp {
        if list || all || connection.is_some() || query.is_some() || file.is_some() || tables.is_some() || describe.is_some() {
            return Err("--mcp non si combina con altri comandi".into());
        }
        return Ok(mcp_install.map_or(Action::Mcp, Action::McpInstall));
    }
    if list {
        if connection.is_some() || query.is_some() || file.is_some() {
            return Err("--list-connections non si combina con --connection, --query e --file".into());
        }
        return Ok(Action::ListConnections { all, format });
    }
    if all {
        return Err("--all si usa con --list-connections".into());
    }
    let Some(connection) = connection else {
        return Err(if query.is_some() || file.is_some() || tables.is_some() || describe.is_some() { "manca --connection NOME".into() } else { "manca il comando (per esempio --list-connections o --connection NOME --query \"SELECT 1\")".into() });
    };
    let uses_script = query.is_some() || file.is_some();
    if usize::from(uses_script) + usize::from(tables.is_some()) + usize::from(describe.is_some()) > 1 {
        return Err("--query/--file, --tables e --describe non si usano insieme".into());
    }
    if let Some(schema) = tables {
        return Ok(Action::Tables { connection, schema, format, timeout });
    }
    if let Some(table) = describe {
        return Ok(Action::Describe { connection, table, format, timeout });
    }
    let source = match (query, file) {
        (Some(_), Some(_)) => return Err("--query e --file non si usano insieme".into()),
        (Some(q), None) if q == "-" => ScriptSource::Stdin,
        (Some(q), None) => ScriptSource::Inline(q),
        (None, Some(f)) => ScriptSource::File(f),
        (None, None) => return Err("con --connection serve un comando: --query \"SQL\", --query -, --file FILE, --tables o --describe TABELLA".into()),
    };
    Ok(Action::Query(QueryArgs { connection, source, format, max_rows, timeout, autocommit }))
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

/// Tipo di una voce del catalogo per `--tables`.
fn kind_label(k: ObjKind) -> &'static str {
    match k {
        ObjKind::Table => "tabella",
        ObjKind::View => "vista",
        ObjKind::MatView => "vista materializzata",
        _ => "altro",
    }
}

/// `schema.tabella` o `tabella`; con più punti lo schema è tutto fino all'ultimo.
pub fn split_table(target: &str) -> (Option<&str>, &str) {
    match target.trim().rsplit_once('.') {
        Some((s, t)) if !s.is_empty() && !t.is_empty() => (Some(s), t),
        _ => (None, target.trim()),
    }
}

fn yn(v: Option<bool>) -> String {
    match v {
        Some(true) => "sì".into(),
        Some(false) => "no".into(),
        None => String::new(),
    }
}

/// Struttura di una tabella: nel formato tabella come il popup `Ctrl+click`; negli altri una
/// sezione per colonne, vincoli e indici (JSON: un oggetto con le tre liste).
pub fn render_info(info: &TableInfo, format: OutFormat) -> String {
    if format == OutFormat::Table {
        let mut text = format!("{}\n", if info.schema.is_empty() { info.table.clone() } else { format!("{}.{}", info.schema, info.table) });
        for l in sql_table_info::info_lines(info) {
            text.push_str(&l.text);
            text.push('\n');
        }
        return text;
    }
    let fk: Vec<&str> = info.constraints.as_ref().map(|v| v.iter().filter(|c| c.kind == ConsKind::Foreign).flat_map(|c| c.columns.iter().map(String::as_str)).collect()).unwrap_or_default();
    let columns = text_result(
        &["colonna", "tipo", "null", "default", "chiave"],
        info.columns
            .as_ref()
            .map(|v| {
                v.iter()
                    .map(|c| {
                        let mut keys = Vec::new();
                        if c.pk {
                            keys.push("PK");
                        }
                        if fk.contains(&c.name.as_str()) {
                            keys.push("FK");
                        }
                        vec![c.name.clone(), c.type_name.clone(), yn(c.nullable), c.default.clone().unwrap_or_default(), keys.join(" ")]
                    })
                    .collect()
            })
            .unwrap_or_default(),
    );
    let constraints = text_result(
        &["vincolo", "tipo", "colonne", "riferimento"],
        info.constraints
            .as_ref()
            .map(|v| {
                v.iter()
                    .map(|c| {
                        let mut target = String::new();
                        if c.kind == ConsKind::Foreign && !c.ref_table.is_empty() {
                            target = if c.ref_schema.is_empty() { c.ref_table.clone() } else { format!("{}.{}", c.ref_schema, c.ref_table) };
                            if !c.ref_columns.is_empty() {
                                target.push_str(&format!(" ({})", c.ref_columns.join(", ")));
                            }
                        } else if !c.condition.is_empty() {
                            target = c.condition.clone();
                        }
                        vec![c.name.clone(), c.kind.label().to_string(), c.columns.join(", "), target]
                    })
                    .collect()
            })
            .unwrap_or_default(),
    );
    let indexes = text_result(
        &["indice", "colonne", "unico"],
        info.indexes.as_ref().map(|v| v.iter().map(|i| vec![i.name.clone(), i.columns.join(", "), yes_no(i.unique)]).collect()).unwrap_or_default(),
    );
    let parts = [("colonne", columns), ("vincoli", constraints), ("indici", indexes)];
    let mut out = String::new();
    if format == OutFormat::Json {
        out.push_str("{\n");
        for (k, (name, rs)) in parts.iter().enumerate() {
            let body = render(rs, format);
            let body = body.trim_end().replace('\n', "\n  ");
            out.push_str(&format!("  \"{name}\": {body}{}\n", if k + 1 < parts.len() { "," } else { "" }));
        }
        out.push_str("}\n");
    } else {
        for (k, (name, rs)) in parts.iter().enumerate() {
            if k > 0 {
                out.push('\n');
            }
            out.push_str(&format!("# {name}\n"));
            out.push_str(&render(rs, format));
        }
    }
    out
}

/// Apre una connessione di sola lettura del catalogo e ne scrive il risultato (stdout) o l'errore.
fn run_catalog<W: Write, E: Write>(name: &str, timeout: Option<u32>, env: &mut Env, err: &mut E, read: impl FnOnce(&catalog::Reader) -> Result<String, String>, out: &mut W) -> i32 {
    let cfg = (env.cfg)();
    let conn = match pick_connection(&cfg, name, env.reason) {
        Ok(c) => c.clone(),
        Err(m) => {
            let _ = writeln!(err, "spritzer-sql: {m}");
            return EXIT_NOT_ALLOWED;
        }
    };
    let cs = match connect_string(&conn, || None) {
        Ok(cs) => cs,
        Err(e) => {
            let _ = writeln!(err, "spritzer-sql: {}", e.message());
            return EXIT_NOT_ALLOWED;
        }
    };
    let secs = timeout.unwrap_or(cfg.timeout);
    let secs = if secs == 0 { 120 } else { secs };
    let reader = match catalog::Reader::open(conn.name.trim(), cs, std::time::Duration::from_secs(secs.into())) {
        Ok(r) => r,
        Err(m) => {
            let _ = writeln!(err, "spritzer-sql: {m}");
            return EXIT_SQL_ERROR;
        }
    };
    match read(&reader) {
        Ok(text) => {
            let _ = out.write_all(text.as_bytes());
            EXIT_OK
        }
        Err(m) => {
            let _ = writeln!(err, "spritzer-sql: {m}");
            EXIT_SQL_ERROR
        }
    }
}

/// Dipendenze del programma, sostituibili nei test.
pub struct Env<'a> {
    /// Sezione `[sql]` della configurazione.
    pub cfg: &'a dyn Fn() -> SqlConfig,
    /// Perché una connessione non è idonea (`None` = idonea).
    pub reason: &'a dyn Fn(&SqlConnection) -> Option<&'static str>,
    /// Standard input (`--query -`).
    pub input: &'a mut dyn Read,
}

/// Connessione `name` (senza distinguere maiuscole) se esiste ed è idonea; altrimenti il motivo.
pub fn pick_connection<'a>(cfg: &'a SqlConfig, name: &str, reason: &dyn Fn(&SqlConnection) -> Option<&'static str>) -> Result<&'a SqlConnection, String> {
    let wanted = name.trim();
    let Some(c) = cfg.connections.iter().find(|c| c.name.trim().eq_ignore_ascii_case(wanted)) else {
        let names: Vec<&str> = cfg.connections.iter().filter(|c| reason(c).is_none()).map(|c| c.name.trim()).collect();
        let hint = if names.is_empty() { "nessuna connessione è idonea".to_string() } else { format!("idonee: {}", names.join(", ")) };
        return Err(format!("nessuna connessione con il nome \"{wanted}\" ({hint})"));
    };
    match reason(c) {
        None => Ok(c),
        Some(why) => Err(format!("la connessione \"{}\" non è idonea alla riga di comando: {why}. Provala nelle impostazioni SQL di Spritzer (sezione CLI e MCP).", c.name.trim())),
    }
}

fn read_script(source: &ScriptSource, input: &mut dyn Read) -> Result<String, String> {
    let bytes = match source {
        ScriptSource::Inline(q) => return Ok(q.clone()),
        ScriptSource::Stdin => {
            let mut b = Vec::new();
            input.read_to_end(&mut b).map_err(|e| format!("lettura dello standard input: {e}"))?;
            b
        }
        ScriptSource::File(f) => std::fs::read(f).map_err(|e| format!("impossibile leggere {f}: {e}"))?,
    };
    let text = String::from_utf8_lossy(&bytes);
    Ok(text.strip_prefix('\u{feff}').unwrap_or(&text).to_string())
}

/// Esegue uno script e ne scrive i risultati.
fn run_query<W: Write, E: Write>(q: &QueryArgs, env: &mut Env, out: &mut W, err: &mut E) -> i32 {
    let cfg = (env.cfg)();
    let conn = match pick_connection(&cfg, &q.connection, env.reason) {
        Ok(c) => c.clone(),
        Err(m) => {
            let _ = writeln!(err, "spritzer-sql: {m}");
            return EXIT_NOT_ALLOWED;
        }
    };
    let script = match read_script(&q.source, env.input) {
        Ok(s) => s,
        Err(m) => {
            let _ = writeln!(err, "spritzer-sql: {m}");
            return EXIT_BAD_ARGS;
        }
    };
    let opts = Options { allow_writes: conn.cli_writes, autocommit: q.autocommit, row_limit: q.max_rows, timeout: q.timeout };
    match exec::run_script(&cfg, &conn.name, &script, &opts) {
        Err(ExecError::WritesNotAllowed { index, position, .. }) => {
            let _ = writeln!(err, "spritzer-sql: l'istruzione {} (riga {}, colonna {}) modifica dati o schema e la connessione non consente le modifiche: lo script non è stato eseguito.", index + 1, position.line, position.column);
            let _ = writeln!(err, "Per consentirle attiva \"Consenti modifiche dalla CLI e da MCP\" nella connessione \"{}\" (impostazioni SQL).", conn.name.trim());
            EXIT_NOT_ALLOWED
        }
        Err(e @ ExecError::Empty) => {
            let _ = writeln!(err, "spritzer-sql: {e}");
            EXIT_BAD_ARGS
        }
        Err(e) => {
            let _ = writeln!(err, "spritzer-sql: {e}");
            EXIT_SQL_ERROR
        }
        Ok(outcome) => write_outcome(&outcome, q, out, err),
    }
}

/// Risultati su stdout, il resto (messaggi, righe toccate, troncamento, errori) su stderr.
fn write_outcome<W: Write, E: Write>(o: &Outcome, q: &QueryArgs, out: &mut W, err: &mut E) -> i32 {
    // I messaggi della connessione (tempo di apertura) non servono a chi scrive uno script: solo
    // l'abbandono dopo il timeout.
    for m in o.messages.iter().filter(|m| m.contains("abbandonata")) {
        let _ = writeln!(err, "{m}");
    }
    let mut first = true;
    for st in &o.statements {
        let n = st.index + 1;
        for rs in &st.results {
            if !first {
                let _ = writeln!(out);
            }
            first = false;
            let _ = out.write_all(render(rs, q.format).as_bytes());
            if rs.truncated {
                let _ = writeln!(err, "istruzione {n}: risultato troncato a {} righe (usa --max-rows per cambiare il limite)", rs.rows.len());
            }
        }
        for m in &st.messages {
            let _ = writeln!(err, "istruzione {n}: {m}");
        }
        if st.results.is_empty() && !(o.error.as_ref().is_some_and(|e| e.index == st.index)) {
            match st.affected {
                Some(k) => {
                    let _ = writeln!(err, "istruzione {n}: {k} righe toccate");
                }
                None => {
                    let _ = writeln!(err, "istruzione {n}: eseguita");
                }
            }
        }
    }
    if let Some(e) = &o.error {
        let _ = writeln!(err, "spritzer-sql: errore nell'istruzione {} (riga {}, colonna {}): {}", e.index + 1, e.position.line, e.position.column, e.message);
        if o.tx == Tx::RolledBack {
            let _ = writeln!(err, "Le modifiche dello script sono state annullate.");
        }
        return EXIT_SQL_ERROR;
    }
    EXIT_OK
}

/// Esegue il comando scrivendo su `out` (stdout) e `err` (stderr); restituisce il codice di
/// uscita. Separata da [`run`] per i test.
pub fn run_with<W: Write, E: Write>(args: &[String], env: &mut Env, out: &mut W, err: &mut E) -> i32 {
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
            let cfg = (env.cfg)();
            let table = connections_table(&cfg, all, env.reason);
            if table.rows.is_empty() {
                let _ = writeln!(err, "spritzer-sql: nessuna connessione idonea{}", if all { "" } else { " (--all elenca anche le non idonee con il motivo)" });
            }
            let _ = out.write_all(render(&table, format).as_bytes());
            EXIT_OK
        }
        Ok(Action::Mcp) => sql_mcp::serve(env, out),
        Ok(Action::McpInstall(install)) => {
            let exe = sql_mcp::exe_path().display().to_string();
            if sql_mcp::install_all(install, &sql_mcp::Paths::from_env(), &exe, &sql_mcp::run_claude, out) { EXIT_OK } else { EXIT_SQL_ERROR }
        }
        Ok(Action::Query(q)) => run_query(&q, env, out, err),
        Ok(Action::Tables { connection, schema, format, timeout }) => run_catalog(&connection, timeout, env, err, |r| {
            let (schema, objects) = catalog::list_tables(r, schema.as_deref())?;
            let rows = objects.iter().map(|o| vec![schema.clone(), o.name.clone(), kind_label(o.kind).to_string()]).collect();
            Ok(render(&text_result(&["schema", "nome", "tipo"], rows), format))
        }, out),
        Ok(Action::Describe { connection, table, format, timeout }) => run_catalog(&connection, timeout, env, err, |r| {
            let (schema, name) = split_table(&table);
            let info = catalog::describe_table(r, schema, name)?;
            if info.columns.as_ref().is_ok_and(Vec::is_empty) {
                return Err(format!("tabella \"{table}\" non trovata (o non visibile con questo utente)"));
            }
            Ok(render_info(&info, format))
        }, out),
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
    let mut input = std::io::stdin();
    let mut env = Env { cfg: &|| Config::load().sql, reason: &ineligible_reason, input: &mut input };
    run_with(args, &mut env, &mut out, &mut err)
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
        let code = run_with(&args(items), &mut Env { cfg: &|| SqlConfig::default(), reason: &|_| None, input: &mut std::io::empty() }, &mut out, &mut err);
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
        let code = run_with(&args(items), &mut Env { cfg: &sample, reason: &reason_of, input: &mut std::io::empty() }, &mut out, &mut err);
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
        let code = run_with(&args(&["--list-connections"]), &mut Env { cfg: &|| SqlConfig::default(), reason: &|_| None, input: &mut std::io::empty() }, &mut out, &mut err);
        assert_eq!(code, EXIT_OK);
        assert!(String::from_utf8(err).unwrap().contains("nessuna connessione idonea"));
    }

    /// Database SQLite temporaneo con `t(x, nome)` e la connessione `Prova` (idonea).
    struct Db {
        dir: std::path::PathBuf,
        file: std::path::PathBuf,
        cfg: SqlConfig,
    }

    impl Db {
        fn new(tag: &str, writes: bool) -> Db {
            let dir = std::env::temp_dir().join(format!("spritzer-sqlcli-{tag}-{}", std::process::id()));
            std::fs::create_dir_all(&dir).unwrap();
            let file = dir.join("prova.db");
            let _ = std::fs::remove_file(&file);
            rusqlite::Connection::open(&file).unwrap().execute_batch("CREATE TABLE t(x INTEGER, nome TEXT); INSERT INTO t VALUES (1, 'uno'), (2, NULL), (3, 'tre');").unwrap();
            let mut c = conn("Prova", "", &file.display().to_string());
            c.cli_writes = writes;
            Db { dir, file, cfg: SqlConfig { connections: vec![c, conn("Spenta", "", "x.db")], ..Default::default() } }
        }

        fn count(&self) -> i64 {
            rusqlite::Connection::open(&self.file).unwrap().query_row("SELECT count(*) FROM t", [], |r| r.get(0)).unwrap()
        }

        fn run(&self, items: &[&str], stdin: &str) -> (i32, String, String) {
            let mut out = Vec::new();
            let mut err = Vec::new();
            let mut input = stdin.as_bytes();
            let reason = |c: &SqlConnection| if c.name == "Spenta" { Some("mai provata") } else { None };
            let cfg = || self.cfg.clone();
            let code = run_with(&args(items), &mut Env { cfg: &cfg, reason: &reason, input: &mut input }, &mut out, &mut err);
            (code, String::from_utf8(out).unwrap(), String::from_utf8(err).unwrap())
        }
    }

    impl Drop for Db {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    #[test]
    fn query_parsing() {
        let q = |items: &[&str]| parse_args(&args(items));
        assert_eq!(
            q(&["--connection", "X", "--query", "select 1", "--format", "csv", "--max-rows", "5", "--timeout", "7", "--autocommit"]),
            Ok(Action::Query(QueryArgs { connection: "X".into(), source: ScriptSource::Inline("select 1".into()), format: OutFormat::Csv, max_rows: Some(5), timeout: Some(7), autocommit: true }))
        );
        assert!(matches!(q(&["--connection", "X", "--query", "-"]), Ok(Action::Query(QueryArgs { source: ScriptSource::Stdin, .. }))));
        assert!(matches!(q(&["--connection", "X", "--file", "a.sql"]), Ok(Action::Query(QueryArgs { source: ScriptSource::File(_), .. }))));
        for bad in [
            &["--connection", "X"][..],
            &["--query", "select 1"][..],
            &["--connection", "X", "--query", "a", "--file", "b"][..],
            &["--connection", "X", "--query"][..],
            &["--connection", "X", "--query", "a", "--max-rows", "0"][..],
            &["--connection", "X", "--query", "a", "--max-rows", "x"][..],
            &["--connection", "X", "--query", "a", "--timeout", "-1"][..],
            &["--list-connections", "--query", "a"][..],
        ] {
            assert!(q(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn query_prints_a_table_by_default() {
        let db = Db::new("table", false);
        let (code, out, err) = db.run(&["--connection", "prova", "--query", "select x, nome from t order by x"], "");
        assert_eq!(code, EXIT_OK, "{err}");
        assert!(out.starts_with('┌') && out.contains("uno"), "{out}");
        assert!(out.contains("NULL") && out.contains("tre"), "{out}");
        assert!(err.is_empty(), "{err}");
    }

    #[test]
    fn query_formats_reuse_the_exports() {
        let db = Db::new("fmt", false);
        let run = |fmt: &str| db.run(&["--connection", "Prova", "--query", "select x, nome from t order by x", "--format", fmt], "").1;
        assert_eq!(run("tsv"), "x\tnome\r\n1\tuno\r\n2\t\r\n3\ttre\n");
        assert!(run("csv").starts_with("x,nome\r\n1,uno"));
        assert!(run("markdown").starts_with("| x | nome |"));
        let json = run("json");
        assert!(json.contains("\"nome\"") && json.contains("null"), "{json}");
    }

    #[test]
    fn query_from_stdin_and_file_and_multiple_results() {
        let db = Db::new("src", false);
        let (code, out, _) = db.run(&["--connection", "Prova", "--query", "-", "--format", "tsv"], "select 1 as a;\nselect 2 as b");
        assert_eq!(code, EXIT_OK);
        assert!(out.contains("a\r\n1") && out.contains("b\r\n2"), "{out:?}");
        let file = db.dir.join("q.sql");
        std::fs::write(&file, "\u{feff}select count(*) as n from t").unwrap();
        let (code, out, err) = db.run(&["--connection", "Prova", "--file", &file.display().to_string(), "--format", "tsv"], "");
        assert_eq!(code, EXIT_OK, "{err}");
        assert_eq!(out, "n\r\n3\n");
        let (code, _, err) = db.run(&["--connection", "Prova", "--file", "non-esiste.sql"], "");
        assert_eq!(code, EXIT_BAD_ARGS);
        assert!(err.contains("non-esiste.sql"), "{err}");
    }

    #[test]
    fn query_truncation_goes_to_stderr() {
        let db = Db::new("trunc", false);
        let (code, out, err) = db.run(&["--connection", "Prova", "--query", "select x from t", "--max-rows", "2", "--format", "tsv"], "");
        assert_eq!(code, EXIT_OK);
        assert_eq!(out, "x\r\n1\r\n2\n");
        assert!(err.contains("troncato a 2 righe"), "{err}");
    }

    #[test]
    fn unknown_or_ineligible_connection_is_exit_3_with_reason() {
        let db = Db::new("elig", false);
        let (code, out, err) = db.run(&["--connection", "Boh", "--query", "select 1"], "");
        assert_eq!(code, EXIT_NOT_ALLOWED);
        assert!(out.is_empty());
        assert!(err.contains("Boh") && err.contains("idonee: Prova"), "{err}");
        let (code, _, err) = db.run(&["--connection", "spenta", "--query", "select 1"], "");
        assert_eq!(code, EXIT_NOT_ALLOWED);
        assert!(err.contains("mai provata"), "{err}");
    }

    #[test]
    fn writes_need_cli_writes() {
        let db = Db::new("nowrite", false);
        let (code, out, err) = db.run(&["--connection", "Prova", "--query", "insert into t values (9, 'nove')"], "");
        assert_eq!(code, EXIT_NOT_ALLOWED);
        assert!(out.is_empty());
        assert!(err.contains("non consente le modifiche") && err.contains("Consenti modifiche dalla CLI e da MCP"), "{err}");
        assert_eq!(db.count(), 3);
        let db = Db::new("write", true);
        let (code, _, err) = db.run(&["--connection", "Prova", "--query", "insert into t values (9, 'nove'); update t set nome = 'x' where x < 3"], "");
        assert_eq!(code, EXIT_OK, "{err}");
        assert!(err.contains("istruzione 1: 1 righe toccate") && err.contains("istruzione 2: 2 righe toccate"), "{err}");
        assert_eq!(db.count(), 4);
    }

    #[test]
    fn sql_error_is_exit_1_and_rolls_back() {
        let db = Db::new("sqlerr", true);
        let (code, out, err) = db.run(&["--connection", "Prova", "--query", "insert into t values (9, 'nove'); select * from manca"], "");
        assert_eq!(code, EXIT_SQL_ERROR);
        assert!(out.is_empty());
        assert!(err.contains("errore nell'istruzione 2") && err.contains("manca") && err.contains("annullate"), "{err}");
        assert_eq!(db.count(), 3);
        let (code, _, err) = db.run(&["--connection", "Prova", "--query", "insert into t values (9, 'nove'); select * from manca", "--autocommit"], "");
        assert_eq!(code, EXIT_SQL_ERROR);
        assert!(!err.contains("annullate"), "{err}");
        assert_eq!(db.count(), 4);
    }

    #[test]
    fn empty_script_is_a_usage_error() {
        let db = Db::new("empty", false);
        let (code, _, err) = db.run(&["--connection", "Prova", "--query", "  "], "");
        assert_eq!(code, EXIT_BAD_ARGS, "{err}");
    }

    #[test]
    fn catalog_parsing() {
        let q = |items: &[&str]| parse_args(&args(items));
        assert!(matches!(q(&["--connection", "X", "--tables"]), Ok(Action::Tables { schema: None, .. })));
        assert!(matches!(q(&["--connection", "X", "--tables", "main", "--format", "json"]), Ok(Action::Tables { schema: Some(s), format: OutFormat::Json, .. }) if s == "main"));
        assert!(matches!(q(&["--connection", "X", "--tables", "--format", "csv"]), Ok(Action::Tables { schema: None, format: OutFormat::Csv, .. })));
        assert!(matches!(q(&["--connection", "X", "--describe", "dbo.clienti"]), Ok(Action::Describe { table, .. }) if table == "dbo.clienti"));
        for bad in [&["--connection", "X", "--describe"][..], &["--tables"][..], &["--connection", "X", "--tables", "--query", "a"][..], &["--connection", "X", "--describe", "t", "--tables"][..]] {
            assert!(q(bad).is_err(), "{bad:?}");
        }
        assert_eq!(split_table("dbo.clienti"), (Some("dbo"), "clienti"));
        assert_eq!(split_table("clienti"), (None, "clienti"));
        assert_eq!(split_table("db.sch.t"), (Some("db.sch"), "t"));
    }

    fn catalog_db(tag: &str) -> Db {
        let db = Db::new(tag, false);
        rusqlite::Connection::open(&db.file)
            .unwrap()
            .execute_batch("CREATE TABLE clienti(id INTEGER PRIMARY KEY, nome TEXT NOT NULL, citta TEXT DEFAULT 'Roma'); CREATE INDEX ix_citta ON clienti(citta); CREATE TABLE ordini(id INTEGER PRIMARY KEY, cliente_id INTEGER REFERENCES clienti(id), tot REAL); CREATE VIEW v_ordini AS SELECT * FROM ordini;")
            .unwrap();
        db
    }

    #[test]
    fn tables_lists_tables_and_views() {
        let db = catalog_db("tables");
        let (code, out, err) = db.run(&["--connection", "prova", "--tables", "--format", "tsv"], "");
        assert_eq!(code, EXIT_OK, "{err}");
        let lines: Vec<&str> = out.lines().collect();
        assert_eq!(lines[0], "schema\tnome\ttipo");
        let body = out.replace('\r', "");
        for expected in ["main\tclienti\ttabella", "main\tordini\ttabella", "main\tt\ttabella", "main\tv_ordini\tvista"] {
            assert!(body.contains(expected), "{expected} in {body}");
        }
        let (code, out, _) = db.run(&["--connection", "prova", "--tables", "MAIN"], "");
        assert_eq!(code, EXIT_OK);
        assert!(out.contains("v_ordini") && out.starts_with('┌'), "{out}");
        let (code, _, err) = db.run(&["--connection", "prova", "--tables", "inesistente"], "");
        assert_eq!(code, EXIT_SQL_ERROR);
        assert!(err.contains("schema") && err.contains("main"), "{err}");
    }

    #[test]
    fn describe_shows_columns_constraints_and_indexes() {
        let db = catalog_db("describe");
        let (code, out, err) = db.run(&["--connection", "prova", "--describe", "ordini"], "");
        assert_eq!(code, EXIT_OK, "{err}");
        assert!(out.contains("Colonne (3)") && out.contains("PK") && out.contains("FK") && out.contains("FOREIGN KEY"), "{out}");
        assert!(out.contains("→ clienti"), "{out}");
        let (code, out, _) = db.run(&["--connection", "prova", "--describe", "main.clienti", "--format", "tsv"], "");
        assert_eq!(code, EXIT_OK);
        let body = out.replace('\r', "");
        assert!(body.contains("# colonne\ncolonna\ttipo\tnull\tdefault\tchiave\n"), "{body}");
        assert!(body.contains("nome\tTEXT\tno\t\t") && body.contains("citta\tTEXT\tsì\t'Roma'\t"), "{body}");
        assert!(body.contains("id\tINTEGER") && body.contains("\tPK"), "{body}");
        assert!(body.contains("# indici") && body.contains("ix_citta\tcitta\tno"), "{body}");
        let (_, json, _) = db.run(&["--connection", "prova", "--describe", "clienti", "--format", "json"], "");
        let v: serde_json::Value = serde_json::from_str(&json).unwrap_or_else(|e| panic!("{e}: {json}"));
        assert_eq!(v["colonne"].as_array().unwrap().len(), 3);
        assert_eq!(v["indici"][0]["indice"], "ix_citta");
        let (_, md, _) = db.run(&["--connection", "prova", "--describe", "clienti", "--format", "markdown"], "");
        assert!(md.contains("# colonne\n| colonna | tipo |"), "{md}");
    }

    #[test]
    fn describe_missing_table_and_ineligible_connection() {
        let db = catalog_db("missing");
        let (code, out, err) = db.run(&["--connection", "prova", "--describe", "manca"], "");
        assert_eq!(code, EXIT_SQL_ERROR);
        assert!(out.is_empty());
        assert!(err.contains("manca") && err.contains("non trovata"), "{err}");
        let (code, _, err) = db.run(&["--connection", "spenta", "--tables"], "");
        assert_eq!(code, EXIT_NOT_ALLOWED);
        assert!(err.contains("mai provata"), "{err}");
    }

    #[test]
    fn mcp_parsing() {
        let q = |items: &[&str]| parse_args(&args(items));
        assert_eq!(q(&["--mcp"]), Ok(Action::Mcp));
        assert_eq!(q(&["--mcp", "install"]), Ok(Action::McpInstall(true)));
        assert_eq!(q(&["--mcp", "uninstall"]), Ok(Action::McpInstall(false)));
        assert!(q(&["--mcp", "boh"]).is_err());
        assert!(q(&["--mcp", "--list-connections"]).is_err());
        assert!(q(&["install"]).is_err());
    }
}
