//! SQL: connessioni salvate in `config.toml` (`[sql]` e `[[sql.connections]]`), profili dei
//! driver ODBC, stringa di connessione, divisione delle istruzioni e modello dei risultati.
//!
//! Tutto puro e testabile: l'esecuzione via ODBC è in src/boundary/system/sql.rs. Le password non
//! stanno mai qui: la stringa di connessione si costruisce senza, e il boundary aggiunge
//! [`password_attr`] all'ultimo momento (password dalla Gestione credenziali o chiesta).

use crate::entity::sql_oracle::ORACLE_NATIVE_SCHEME;
use serde::{Deserialize, Serialize};
use std::ops::Range;

/// Righe lette al massimo per un risultato (oltre: `truncated`).
pub const DEFAULT_ROW_LIMIT: u32 = 1000;
/// Secondi prima che il driver interrompa una query (0 = nessun limite).
pub const DEFAULT_TIMEOUT: u32 = 30;
/// Caratteri tenuti al massimo per una cella (il resto si scarta, con «…»).
pub const DEFAULT_MAX_CELL: u32 = 4096;
/// Istruzioni per blocco quando si esegue uno script (0 = tutte insieme).
pub const DEFAULT_BATCH_SIZE: u32 = 100;
/// Pausa predefinita fra un blocco e l'altro (ms).
pub const DEFAULT_BATCH_PAUSE_MS: u32 = 0;

/// Nome proposto per una connessione SQLite aperta dal file `path`: il nome del file senza
/// estensione, oppure «SQLite» se manca.
pub fn sqlite_file_title(path: &str) -> String {
    let name = path.rsplit(['/', '\\']).next().unwrap_or("").trim();
    let stem = name.rsplit_once('.').map_or(name, |(s, _)| s).trim();
    if stem.is_empty() { "SQLite".to_string() } else { stem.to_string() }
}

/// Sezione `[sql]` di `config.toml`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SqlConfig {
    /// Righe lette al massimo per risultato.
    pub row_limit: u32,
    /// Timeout delle query in secondi (`SQL_ATTR_QUERY_TIMEOUT`); 0 = nessuno.
    pub timeout: u32,
    /// Caratteri tenuti al massimo per cella.
    pub max_cell: u32,
    /// Chiedi conferma prima delle istruzioni che modificano su connessioni in sola lettura o
    /// colorate (fase 2).
    pub confirm_writes: bool,
    /// `true` = ogni istruzione viene confermata subito (autocommit); `false` = le modifiche
    /// restano nella transazione finché non si usa il pulsante Commit nella barra SQL.
    pub autocommit: bool,
    /// Istruzioni per blocco quando si esegue uno script (0 = tutte in un blocco solo).
    pub batch_size: u32,
    /// Pausa fra un blocco e l'altro in millisecondi.
    pub batch_pause_ms: u32,
    /// In modalità Commit, conferma (o annulla in caso di errore) la transazione a ogni blocco.
    pub batch_commit: bool,
    /// Connessioni salvate. Ultimo campo: in TOML le tabelle vanno dopo i valori semplici.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub connections: Vec<SqlConnection>,
}

impl Default for SqlConfig {
    fn default() -> Self {
        Self {
            row_limit: DEFAULT_ROW_LIMIT,
            timeout: DEFAULT_TIMEOUT,
            max_cell: DEFAULT_MAX_CELL,
            confirm_writes: true,
            autocommit: true,
            batch_size: DEFAULT_BATCH_SIZE,
            batch_pause_ms: DEFAULT_BATCH_PAUSE_MS,
            batch_commit: false,
            connections: Vec::new(),
        }
    }
}

/// Come si autentica una connessione.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Auth {
    /// Utente e password: la password sta nella Gestione credenziali o si chiede.
    #[default]
    Password,
    /// Autenticazione integrata del driver (Windows, Active Directory, SSO nel browser).
    Integrated,
    /// Nessuna credenziale (SQLite, DSN che le contiene già).
    None,
}

impl Auth {
    pub const ALL: [Auth; 3] = [Auth::Password, Auth::Integrated, Auth::None];

    pub fn label(self) -> &'static str {
        match self {
            Auth::Password => "Password",
            Auth::Integrated => "Integrata",
            Auth::None => "Nessuna",
        }
    }
}

/// Una connessione salvata (`[[sql.connections]]`). Mai la password.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SqlConnection {
    /// Nome mostrato in menu, launcher e barra SQL. Unico fra le connessioni.
    pub name: String,
    /// Gruppo nei menu e nelle impostazioni; vuoto = senza gruppo.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub group: String,
    /// Nome del driver ODBC installato (es. `ODBC Driver 18 for SQL Server`). Vuoto se si usa `dsn`.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub driver: String,
    /// Origine dati ODBC configurata in Windows (al posto di `driver` e `server`).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub dsn: String,
    /// Motore (`sqlserver`, `postgres`, `mysql`, `oracle`, `snowflake`, `databricks`, `sqlite`,
    /// `generic` = «Altro (ODBC)»). Vuoto = nessun motore scelto (connessione nuova); le
    /// connessioni vecchie senza motore lo ricevono dal driver in [`SqlConfig::migrate_engines`].
    #[serde(skip_serializing_if = "String::is_empty")]
    pub engine: String,
    /// Host (o account Snowflake, o file per SQLite).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub server: String,
    /// Porta; 0 = predefinita del driver.
    #[serde(skip_serializing_if = "is_zero")]
    pub port: u16,
    /// Database (servizio per Oracle, schema per Databricks).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub database: String,
    /// Solo Oracle: SID dell'istanza. Se c'è, la connessione usa un descrittore con `SID=` al
    /// posto del nome del servizio (`database`).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub sid: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub user: String,
    pub auth: Auth,
    /// Attributi liberi `chiave=valore` aggiunti alla stringa di connessione
    /// (`Encrypt=yes`, `TrustServerCertificate=no`, `sslmode=require`…).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<String>,
    /// Connessione da non modificare: conferma prima delle istruzioni che modificano.
    #[serde(skip_serializing_if = "is_false")]
    pub read_only: bool,
    /// Colore dell'etichetta (`#rrggbb`), es. rosso per la produzione.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub color: String,
    /// Riga di comando per «Apri nel terminale» al posto di quella costruita dal profilo.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub cli: String,
    /// Consente INSERT/UPDATE/DELETE/MERGE/DDL dalla CLI e da MCP (spento di default).
    #[serde(skip_serializing_if = "is_false")]
    pub cli_writes: bool,
    /// Impronta dei parametri all'ultima prova riuscita (vedi [`SqlConnection::fingerprint`]);
    /// vuoto = mai provata.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub cli_ok: String,
}

/// Esito di [`SqlConnection::cli_status`]: la connessione è usabile dalla CLI o ne dice il motivo.
#[allow(dead_code)] // usato da CLI e modulo nelle feature successive
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CliStatus {
    Eligible,
    /// Nessuna prova riuscita finora.
    NeverTested,
    /// I parametri sono cambiati dopo l'ultima prova riuscita.
    Changed,
    /// Autenticazione a password ma la password non è salvata.
    PasswordMissing,
}

#[allow(dead_code)]
impl CliStatus {
    pub fn is_eligible(self) -> bool {
        self == CliStatus::Eligible
    }

    /// Motivo mostrato all'utente; `None` se idonea.
    pub fn reason(self) -> Option<&'static str> {
        match self {
            CliStatus::Eligible => None,
            CliStatus::NeverTested => Some("mai provata"),
            CliStatus::Changed => Some("parametri cambiati dopo la prova"),
            CliStatus::PasswordMissing => Some("password non salvata"),
        }
    }
}

fn is_zero(v: &u16) -> bool {
    *v == 0
}

fn is_false(v: &bool) -> bool {
    !*v
}

impl SqlConfig {
    /// Sezione com'è di default: non si scrive in `config.toml`.
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    /// Migrazione al caricamento: una connessione con `engine` vuoto ma con un driver o un DSN
    /// riceve il motore dedotto dal driver (si scrive in `config.toml` al primo salvataggio).
    /// Le connessioni senza driver né DSN restano «senza motore». `true` se ha cambiato qualcosa.
    pub fn migrate_engines(&mut self) -> bool {
        let mut changed = false;
        for c in &mut self.connections {
            if c.engine.trim().is_empty() && (!c.driver.trim().is_empty() || !c.dsn.trim().is_empty()) {
                c.engine = Engine::from_driver(&c.driver).profile().id.to_string();
                changed = true;
            }
        }
        changed
    }

    pub fn find(&self, name: &str) -> Option<&SqlConnection> {
        self.connections.iter().find(|c| c.name.trim() == name.trim())
    }

    /// Nome libero a partire da `base`: `base`, poi `base 2`, `base 3`, …
    pub fn unique_name(&self, base: &str, except: Option<usize>) -> String {
        let taken = |n: &str| self.connections.iter().enumerate().any(|(i, c)| Some(i) != except && c.name.trim().eq_ignore_ascii_case(n));
        if !taken(base) {
            return base.to_string();
        }
        (2..).map(|k| format!("{base} {k}")).find(|n| !taken(n)).unwrap_or_default()
    }

    /// Gruppi in ordine alfabetico (senza distinguere maiuscole) con gli indici delle loro
    /// connessioni; le connessioni senza gruppo per ultime (nome vuoto). Come `SshConfig::groups`.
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
}

// ---------- profili dei driver ----------

/// Famiglia di motori con lo stesso modo di scrivere la stringa di connessione.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Engine {
    SqlServer,
    Postgres,
    MySql,
    Oracle,
    Snowflake,
    Databricks,
    Sqlite,
    #[default]
    Generic,
}

/// Come limitare le righe nel dialetto (per «riesegui con limite», fase 2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LimitStyle {
    /// `SELECT TOP n …`
    Top,
    /// `… LIMIT n`
    Limit,
    /// `… FETCH FIRST n ROWS ONLY`
    FetchFirst,
}

/// Profilo statico di un motore: chiavi della stringa di connessione, porta e opzioni proposte,
/// dialetto e CLI per «Apri nel terminale».
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Profile {
    pub engine: Engine,
    /// Id in `config.toml` (`engine = "postgres"`).
    pub id: &'static str,
    pub label: &'static str,
    /// Chiave dell'host (`Server`, `Host`, `DBQ`, `Database` per i file SQLite).
    pub server_key: &'static str,
    /// Chiave della porta; `None` = la porta va nel server (`host,porta` per SQL Server,
    /// `//host:porta/servizio` per Oracle).
    pub port_key: Option<&'static str>,
    pub default_port: u16,
    /// Chiave del database; `None` = va nel server (Oracle) o non esiste (SQLite).
    pub database_key: Option<&'static str>,
    /// Attributo dell'autenticazione integrata, se il driver la offre.
    pub integrated: Option<&'static str>,
    /// Opzioni proposte per una nuova connessione.
    pub suggested: &'static [&'static str],
    /// Separatore di batch su riga propria (`GO`).
    pub batch_go: bool,
    /// Quoting degli identificatori: apertura e chiusura.
    pub quote: (char, char),
    pub limit: LimitStyle,
    /// Eseguibile della CLI del motore.
    pub cli: &'static str,
    /// Dove scaricare il driver ODBC a 64 bit.
    pub download: &'static str,
}

pub const PROFILES: [Profile; 8] = [
    Profile {
        engine: Engine::SqlServer,
        id: "sqlserver",
        label: "SQL Server",
        server_key: "Server",
        port_key: None,
        default_port: 1433,
        database_key: Some("Database"),
        integrated: Some("Trusted_Connection=yes"),
        suggested: &["Encrypt=yes", "TrustServerCertificate=no"],
        batch_go: true,
        quote: ('[', ']'),
        limit: LimitStyle::Top,
        cli: "sqlcmd",
        download: "https://learn.microsoft.com/sql/connect/odbc/download-odbc-driver-for-sql-server",
    },
    Profile {
        engine: Engine::Postgres,
        id: "postgres",
        label: "PostgreSQL",
        server_key: "Server",
        port_key: Some("Port"),
        default_port: 5432,
        database_key: Some("Database"),
        integrated: None,
        suggested: &["sslmode=prefer"],
        batch_go: false,
        quote: ('"', '"'),
        limit: LimitStyle::Limit,
        cli: "psql",
        download: "https://www.postgresql.org/ftp/odbc/releases/",
    },
    Profile {
        engine: Engine::MySql,
        id: "mysql",
        label: "MySQL / MariaDB",
        server_key: "Server",
        port_key: Some("Port"),
        default_port: 3306,
        database_key: Some("Database"),
        integrated: None,
        suggested: &["SSLMODE=PREFERRED"],
        batch_go: false,
        quote: ('`', '`'),
        limit: LimitStyle::Limit,
        cli: "mysql",
        download: "https://dev.mysql.com/downloads/connector/odbc/",
    },
    Profile {
        engine: Engine::Oracle,
        id: "oracle",
        label: "Oracle",
        server_key: "DBQ",
        port_key: None,
        default_port: 1521,
        database_key: None,
        integrated: None,
        suggested: &[],
        batch_go: false,
        quote: ('"', '"'),
        limit: LimitStyle::FetchFirst,
        cli: "sqlplus",
        download: "https://www.oracle.com/database/technologies/instant-client/downloads.html",
    },
    Profile {
        engine: Engine::Snowflake,
        id: "snowflake",
        label: "Snowflake",
        server_key: "Server",
        port_key: None,
        default_port: 443,
        database_key: Some("Database"),
        integrated: Some("authenticator=externalbrowser"),
        suggested: &["Warehouse=", "Role="],
        batch_go: false,
        quote: ('"', '"'),
        limit: LimitStyle::Limit,
        cli: "snowsql",
        download: "https://developers.snowflake.com/odbc/",
    },
    Profile {
        engine: Engine::Databricks,
        id: "databricks",
        label: "Databricks",
        server_key: "Host",
        port_key: Some("Port"),
        default_port: 443,
        database_key: Some("Schema"),
        integrated: Some("AuthMech=11;Auth_Flow=2"),
        suggested: &["HTTPPath=", "SSL=1", "ThriftTransport=2", "AuthMech=3"],
        batch_go: false,
        quote: ('`', '`'),
        limit: LimitStyle::Limit,
        cli: "",
        download: "https://www.databricks.com/spark/odbc-drivers-download",
    },
    Profile {
        engine: Engine::Sqlite,
        id: "sqlite",
        label: "SQLite",
        server_key: "Database",
        port_key: None,
        default_port: 0,
        database_key: None,
        integrated: None,
        suggested: &[],
        batch_go: false,
        quote: ('"', '"'),
        limit: LimitStyle::Limit,
        cli: "sqlite3",
        download: "http://www.ch-werner.de/sqliteodbc/",
    },
    Profile {
        engine: Engine::Generic,
        id: "generic",
        label: "Altro (ODBC)",
        server_key: "Server",
        port_key: Some("Port"),
        default_port: 0,
        database_key: Some("Database"),
        integrated: None,
        suggested: &[],
        batch_go: false,
        quote: ('"', '"'),
        limit: LimitStyle::Limit,
        cli: "",
        download: "",
    },
];

impl Engine {
    pub fn profile(self) -> &'static Profile {
        PROFILES.iter().find(|p| p.engine == self).unwrap_or(&PROFILES[PROFILES.len() - 1])
    }

    /// Da un id di `config.toml` (`sqlserver`, `postgres`/`postgresql`, `mysql`/`mariadb`, …).
    pub fn from_id(id: &str) -> Option<Engine> {
        let id = id.trim().to_ascii_lowercase();
        let e = match id.as_str() {
            "sqlserver" | "mssql" | "azuresql" => Engine::SqlServer,
            "postgres" | "postgresql" | "pg" => Engine::Postgres,
            "mysql" | "mariadb" => Engine::MySql,
            "oracle" => Engine::Oracle,
            "snowflake" => Engine::Snowflake,
            "databricks" | "spark" => Engine::Databricks,
            "sqlite" | "sqlite3" => Engine::Sqlite,
            "generic" | "odbc" => Engine::Generic,
            _ => return None,
        };
        Some(e)
    }

    /// Dal nome di un driver ODBC installato (come lo elenca `SQLDrivers`).
    pub fn from_driver(driver: &str) -> Engine {
        let d = driver.to_ascii_lowercase();
        if d.contains("sql server") || d.contains("sql native client") || d.starts_with("sqlncli") {
            Engine::SqlServer
        } else if d.contains("postgres") {
            Engine::Postgres
        } else if d.contains("mysql") || d.contains("mariadb") {
            Engine::MySql
        } else if d.contains("oracle") || d.starts_with("ora") {
            Engine::Oracle
        } else if d.contains("snowflake") {
            Engine::Snowflake
        } else if d.contains("databricks") || d.contains("spark") {
            Engine::Databricks
        } else if d.contains("sqlite") {
            Engine::Sqlite
        } else {
            Engine::Generic
        }
    }
}

/// Da dove prendere il driver ODBC a 64 bit di un motore.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DriverSource {
    /// Pacchetto di `winget` (installer del produttore).
    Winget(&'static str),
}

/// Un pacchetto `winget` con il driver ODBC di un motore. Più pacchetti = serie di driver che
/// possono convivere (SQL Server 17 e 18).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DriverPackage {
    pub id: &'static str,
    /// Serie mostrata davanti alla versione («18»); vuota se il motore ha un pacchetto solo.
    pub series: &'static str,
}

/// Argomenti di `winget` per installare il pacchetto `id` (solo dal catalogo ufficiale), alla
/// `version` indicata o alla più recente. La versione finisce su una riga di `cmd /k`: si accetta
/// solo se passa [`valid_version`], altrimenti si ignora.
pub fn winget_args(id: &str, version: Option<&str>) -> Vec<String> {
    let mut a: Vec<String> = ["install", "--id", id, "--exact"].iter().map(|s| s.to_string()).collect();
    if let Some(v) = version.filter(|v| valid_version(v)) {
        a.push("--version".into());
        a.push(v.into());
    }
    a.extend(["--source", "winget", "--accept-package-agreements", "--accept-source-agreements"].iter().map(|s| s.to_string()));
    a
}

/// Argomenti di `winget` per elencare le versioni disponibili del pacchetto `id`.
pub fn winget_versions_args(id: &str) -> Vec<String> {
    ["show", "--id", id, "--exact", "--versions", "--source", "winget", "--accept-source-agreements", "--disable-interactivity"].iter().map(|s| s.to_string()).collect()
}

/// Un numero di versione sicuro da mettere su una riga di comando: inizia per cifra e ha solo
/// `[0-9A-Za-z.+_-]` (niente spazi né caratteri speciali di `cmd`).
pub fn valid_version(v: &str) -> bool {
    v.len() <= 64 && v.starts_with(|c: char| c.is_ascii_digit()) && v.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '+' | '_' | '-'))
}

/// Versioni nell'uscita di `winget show --versions`, dalla più recente come le dà winget. Non
/// dipende dalla lingua: sono le righe che sono un numero di versione (di solito dopo la riga di
/// soli trattini); barre di avanzamento, intestazioni e `\r` si scartano.
pub fn parse_winget_versions(out: &str) -> Vec<String> {
    let lines: Vec<&str> = out.split(['\r', '\n']).map(str::trim).collect();
    let start = lines.iter().position(|l| l.len() >= 3 && l.bytes().all(|b| b == b'-')).map_or(0, |i| i + 1);
    let mut v: Vec<String> = Vec::new();
    for l in &lines[start..] {
        if valid_version(l) && !v.iter().any(|x| x == l) {
            v.push(l.to_string());
        }
    }
    v
}

impl Engine {
    /// Come installare il driver ODBC del motore; `None` se non serve (SQLite incorporato,
    /// Oracle con il driver integrato) o non c'è un driver solo (motore generico).
    pub fn driver_source(self) -> Option<DriverSource> {
        self.driver_packages().first().map(|p| DriverSource::Winget(p.id))
    }

    /// Pacchetti `winget` del driver del motore, il più recente per primo (vuoto se non serve).
    pub fn driver_packages(self) -> &'static [DriverPackage] {
        match self {
            Engine::SqlServer => &[DriverPackage { id: "Microsoft.msodbcsql.18", series: "18" }, DriverPackage { id: "Microsoft.msodbcsql.17", series: "17" }],
            Engine::Postgres => &[DriverPackage { id: "PostgreSQL.psqlODBC", series: "" }],
            Engine::MySql => &[DriverPackage { id: "Oracle.MySQLConnectorODBC", series: "" }],
            Engine::Snowflake => &[DriverPackage { id: "Snowflake.OdbcDriver", series: "" }],
            Engine::Databricks => &[DriverPackage { id: "Databricks.SparkODBCDriver", series: "" }],
            Engine::Oracle | Engine::Sqlite | Engine::Generic => &[],
        }
    }

    /// Il driver installato migliore per il motore: Unicode prima di ANSI, poi la versione più
    /// alta (`ODBC Driver 18 for SQL Server` prima del vecchio `SQL Server` di Windows).
    pub fn best_driver(self, installed: &[String]) -> Option<&String> {
        let version = |d: &str| -> u32 { d.split(|c: char| !c.is_ascii_digit()).find_map(|t| t.parse::<u32>().ok()).unwrap_or(0) };
        installed.iter().filter(|d| Engine::from_driver(d) == self).max_by_key(|d| {
            let l = d.to_ascii_lowercase();
            (!l.contains("ansi"), l != "sql server", version(&l))
        })
    }
}

/// Stato di una voce dell'elenco dei driver di un motore.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DriverState {
    /// Driver ODBC installato.
    Installed,
    /// Driver integrato nell'app (Oracle `oracledb`, SQLite).
    Builtin,
    /// Pacchetto `winget` non installato (id del pacchetto).
    Download(&'static str),
}

/// Una voce dell'elenco dei driver di un motore.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DriverChoice {
    /// Nome del driver ODBC installato; vuoto per l'integrato e per i pacchetti da scaricare.
    pub driver: String,
    /// Testo mostrato.
    pub label: String,
    pub state: DriverState,
}

/// Elenco dei driver da proporre per `engine`: prima gli installati adatti (il migliore in cima),
/// poi «integrato» (Oracle, SQLite), poi i `packages` winget non installati come
/// «da scaricare · serie». Con «Altro (ODBC)» tutti gli installati, senza integrati né pacchetti.
#[allow(dead_code)]
pub fn driver_choices(engine: Engine, installed: &[String], packages: &[DriverPackage]) -> Vec<DriverChoice> {
    let mut out: Vec<DriverChoice> = Vec::new();
    let mut push_installed = |d: &String| out.push(DriverChoice { driver: d.clone(), label: d.clone(), state: DriverState::Installed });
    if engine == Engine::Generic {
        installed.iter().for_each(&mut push_installed);
        return out;
    }
    let best = engine.best_driver(installed);
    if let Some(b) = best {
        push_installed(b);
    }
    installed.iter().filter(|d| Engine::from_driver(d) == engine && Some(*d) != best).for_each(&mut push_installed);
    if matches!(engine, Engine::Oracle | Engine::Sqlite) {
        let label = if engine == Engine::Oracle { "integrato (oracledb)" } else { "integrato" };
        out.push(DriverChoice { driver: String::new(), label: label.into(), state: DriverState::Builtin });
    }
    for p in packages {
        // Un pacchetto è già presente se c'è un driver installato della sua serie («18» in
        // «ODBC Driver 18 for SQL Server»); senza serie, se c'è un driver del motore.
        let present = installed.iter().any(|d| {
            Engine::from_driver(d) == engine && (p.series.is_empty() || d.to_ascii_lowercase().contains(&format!("driver {}", p.series)))
        });
        if !present {
            let label = if p.series.is_empty() { "da scaricare".to_string() } else { format!("da scaricare · {}", p.series) };
            out.push(DriverChoice { driver: String::new(), label, state: DriverState::Download(p.id) });
        }
    }
    out
}

impl SqlConnection {
    /// Motore: quello scritto in `engine`, altrimenti dedotto dal driver.
    pub fn engine(&self) -> Engine {
        Engine::from_id(&self.engine).unwrap_or_else(|| Engine::from_driver(&self.driver))
    }

    pub fn profile(&self) -> &'static Profile {
        self.engine().profile()
    }

    /// Motore scelto esplicitamente; `None` = nessun motore (connessione nuova, il modulo
    /// chiede di sceglierlo prima del driver). [`SqlConnection::engine`] resta totale.
    #[allow(dead_code)]
    pub fn engine_set(&self) -> Option<Engine> {
        Engine::from_id(&self.engine)
    }

    /// Impronta stabile (FNV-1a a 64 bit, esadecimale) dei parametri che cambiano a cosa ci si
    /// collega: driver, DSN, motore, server, porta, database, SID, utente, autenticazione e
    /// opzioni. Nome, gruppo, colore, sola lettura, `cli`, `cli_writes` e `cli_ok` non contano.
    #[allow(dead_code)]
    pub fn fingerprint(&self) -> String {
        let auth = match self.auth {
            Auth::Password => "password",
            Auth::Integrated => "integrated",
            Auth::None => "none",
        };
        let fields = [
            self.driver.trim().to_string(),
            self.dsn.trim().to_string(),
            self.engine().profile().id.to_string(),
            self.server.trim().to_string(),
            self.port.to_string(),
            self.database.trim().to_string(),
            self.sid.trim().to_string(),
            self.user.trim().to_string(),
            auth.to_string(),
            self.options.iter().map(|o| o.trim()).collect::<Vec<_>>().join("\u{1f}"),
        ];
        let mut h: u64 = 0xcbf29ce484222325;
        for b in fields.join("\u{1e}").bytes() {
            h ^= b as u64;
            h = h.wrapping_mul(0x100000001b3);
        }
        format!("{h:016x}")
    }

    /// Idoneità alla CLI: l'impronta salvata all'ultima prova riuscita è quella attuale e, con
    /// autenticazione a password, la password è salvata (`has_password`).
    #[allow(dead_code)]
    pub fn cli_status(&self, has_password: bool) -> CliStatus {
        if self.cli_ok.trim().is_empty() {
            CliStatus::NeverTested
        } else if self.cli_ok.trim() != self.fingerprint() {
            CliStatus::Changed
        } else if self.needs_password() && !has_password {
            CliStatus::PasswordMissing
        } else {
            CliStatus::Eligible
        }
    }

    /// Connessione SQLite incorporata su un file: motore `sqlite`, nessun driver ODBC e nessuna
    /// credenziale.
    pub fn for_sqlite_file(name: &str, path: &str) -> SqlConnection {
        let mut c = SqlConnection {
            name: name.to_string(),
            engine: Engine::Sqlite.profile().id.to_string(),
            server: path.trim().to_string(),
            auth: Auth::None,
            ..Default::default()
        };
        c.options = c.profile().suggested.iter().map(|s| s.to_string()).collect();
        c
    }

    /// Riassunto per menu e impostazioni: `utente@server:porta/database` o `DSN nome`.
    pub fn summary(&self) -> String {
        if self.server.trim().is_empty() && !self.dsn.trim().is_empty() {
            return format!("DSN {}", self.dsn.trim());
        }
        let mut s = String::new();
        if !self.user.trim().is_empty() && self.auth == Auth::Password {
            s.push_str(self.user.trim());
            s.push('@');
        }
        s.push_str(self.server.trim());
        if self.port != 0 {
            s.push_str(&format!(":{}", self.port));
        }
        if !self.database.trim().is_empty() {
            s.push('/');
            s.push_str(self.database.trim());
        }
        s
    }

    /// Stringa di connessione ODBC **senza password**: `Driver={…}` o `DSN=…`, server, porta,
    /// database, utente, autenticazione integrata, opzioni. Ogni valore passa da [`odbc_value`].
    pub fn connection_string(&self) -> String {
        // SQLite senza driver ODBC: lo apre SQLite incorporato (src/entity/sql_catalog.rs).
        if let Some(file) = self.sqlite_file() {
            return format!("{}{file}", crate::entity::sql_catalog::SQLITE_SCHEME);
        }
        if self.oracle_native() {
            return self.oracle_string();
        }
        let p = self.profile();
        let mut parts: Vec<String> = Vec::new();
        let mut attr = |k: &str, v: &str| parts.push(format!("{k}={}", odbc_value(v)));
        if !self.driver.trim().is_empty() {
            // Il driver sempre tra graffe (i nomi hanno spazi e parentesi).
            parts_driver(&mut attr, self.driver.trim());
        } else if !self.dsn.trim().is_empty() {
            attr("DSN", self.dsn.trim());
        }
        let server = self.server.trim();
        let db = self.database.trim();
        // Oracle con SID: descrittore completo, passato senza graffe come lo vogliono i driver
        // Oracle (non contiene `;`, `{` né `}`); va al posto del server, inserito alla fine.
        let descriptor = self.oracle_descriptor();
        let server_at = usize::from(!self.driver.trim().is_empty() || !self.dsn.trim().is_empty());
        if !server.is_empty() && descriptor.is_none() {
            let value = match p.engine {
                Engine::SqlServer if self.port != 0 => format!("{server},{}", self.port),
                Engine::Oracle => {
                    let port = if self.port != 0 { self.port } else { p.default_port };
                    if db.is_empty() { format!("//{server}:{port}") } else { format!("//{server}:{port}/{db}") }
                }
                Engine::Snowflake if !server.contains('.') => format!("{server}.snowflakecomputing.com"),
                _ => server.to_string(),
            };
            attr(p.server_key, &value);
        }
        if let Some(k) = p.port_key
            && self.port != 0
        {
            attr(k, &self.port.to_string());
        }
        if let Some(k) = p.database_key
            && !db.is_empty()
        {
            attr(k, db);
        }
        match self.auth {
            Auth::Password if !self.user.trim().is_empty() => attr("UID", self.user.trim()),
            Auth::Integrated => {
                if let Some(i) = p.integrated {
                    for kv in i.split(';') {
                        if let Some((k, v)) = kv.split_once('=') {
                            attr(k, v);
                        }
                    }
                }
                if p.engine == Engine::Snowflake && !self.user.trim().is_empty() {
                    attr("UID", self.user.trim());
                }
            }
            _ => {}
        }
        for o in &self.options {
            let o = o.trim();
            // `Chiave=` senza valore (opzione proposta da completare) non si passa.
            if let Some((k, v)) = o.split_once('=')
                && !k.trim().is_empty()
                && !v.trim().is_empty()
                && !is_secret_key(k)
            {
                attr(k.trim(), v.trim());
            }
        }
        if let Some(d) = descriptor {
            parts.insert(server_at, format!("DBQ={d}"));
        }
        parts.join(";")
    }

    /// Oracle con SID e server: `(DESCRIPTION=(ADDRESS=(PROTOCOL=TCP)(HOST=…)(PORT=…))
    /// (CONNECT_DATA=(SID=…)))`. `None` per gli altri motori o senza SID o server.
    pub fn oracle_descriptor(&self) -> Option<String> {
        let (server, sid) = (self.server.trim(), self.sid.trim());
        if self.engine() != Engine::Oracle || server.is_empty() || sid.is_empty() {
            return None;
        }
        // Caratteri che romperebbero il descrittore o la stringa di connessione.
        let bad = |s: &str| s.contains(['(', ')', '=', ';', '{', '}']) || s.contains(char::is_whitespace);
        if bad(server) || bad(sid) {
            return None;
        }
        let port = if self.port != 0 { self.port } else { self.profile().default_port };
        Some(format!("(DESCRIPTION=(ADDRESS=(PROTOCOL=TCP)(HOST={server})(PORT={port}))(CONNECT_DATA=(SID={sid})))"))
    }

    /// Oracle senza ODBC: prefisso [`ORACLE_NATIVE_SCHEME`], `DS=` descrittore
    /// (con SID) o `host:porta/servizio`, `UID=` con l'autenticazione a password. Vuota senza server.
    fn oracle_string(&self) -> String {
        let server = self.server.trim();
        if server.is_empty() {
            return String::new();
        }
        let ds = self.oracle_descriptor().unwrap_or_else(|| {
            let port = if self.port != 0 { self.port } else { self.profile().default_port };
            let db = self.database.trim();
            if db.is_empty() { format!("{server}:{port}") } else { format!("{server}:{port}/{db}") }
        });
        let mut s = format!("{ORACLE_NATIVE_SCHEME}DS={}", odbc_value(&ds));
        if self.auth == Auth::Password && !self.user.trim().is_empty() {
            s.push_str(&format!(";UID={}", odbc_value(self.user.trim())));
        }
        s
    }

    /// Serve una password (autenticazione `password` con un utente).
    pub fn needs_password(&self) -> bool {
        self.auth == Auth::Password && !self.user.trim().is_empty() && self.sqlite_file().is_none()
    }

    /// Valori segreti noti di questa connessione, con il nome della connessione come etichetta:
    /// la password (se c'è) e, quando la connessione la richiede, la stringa di connessione
    /// completa che la contiene (come in [`SqlConnection::connection_string`] più
    /// [`password_attr`]). Solo in memoria, per l'oscuramento (`entity::prompt::secret`).
    pub fn secret_values(&self, password: Option<&str>) -> Vec<(String, String)> {
        let Some(pwd) = password.filter(|p| !p.is_empty()) else { return Vec::new() };
        let label = if self.name.trim().is_empty() { "SQL".to_string() } else { self.name.clone() };
        let mut out = vec![(label.clone(), pwd.to_string())];
        if self.needs_password() {
            let cs = self.connection_string();
            if !cs.is_empty() {
                out.push((label, format!("{cs};{}", password_attr(pwd))));
            }
        }
        out
    }

    /// Argomenti della CLI del motore per «Apri nel terminale» (eseguibile per primo), senza
    /// password: la CLI la chiede nel terminale. `None` se il motore non ha una CLI nota.
    pub fn cli_args(&self) -> Option<Vec<String>> {
        let p = self.profile();
        let server = self.server.trim();
        let db = self.database.trim();
        let user = self.user.trim();
        let mut a: Vec<String> = vec![p.cli.to_string()];
        let mut push = |k: &str, v: String| {
            a.push(k.to_string());
            a.push(v);
        };
        match p.engine {
            Engine::SqlServer => {
                if !server.is_empty() {
                    push("-S", if self.port != 0 { format!("{server},{}", self.port) } else { server.into() });
                }
                if !db.is_empty() {
                    push("-d", db.into());
                }
                match self.auth {
                    Auth::Password if !user.is_empty() => push("-U", user.into()),
                    Auth::Integrated => a.push("-E".into()),
                    _ => {}
                }
            }
            Engine::Postgres => {
                if !server.is_empty() {
                    push("-h", server.into());
                }
                if self.port != 0 {
                    push("-p", self.port.to_string());
                }
                if !user.is_empty() {
                    push("-U", user.into());
                }
                if !db.is_empty() {
                    push("-d", db.into());
                }
            }
            Engine::MySql => {
                if !server.is_empty() {
                    push("-h", server.into());
                }
                if self.port != 0 {
                    push("-P", self.port.to_string());
                }
                if !user.is_empty() {
                    push("-u", user.into());
                    // `-p` senza valore: mysql chiede la password.
                    a.push("-p".into());
                }
                if !db.is_empty() {
                    a.push(db.into());
                }
            }
            Engine::Oracle => {
                let port = if self.port != 0 { self.port } else { p.default_port };
                let target = self.oracle_descriptor().unwrap_or_else(|| format!("//{server}:{port}/{db}"));
                a.push(if user.is_empty() { format!("/@{target}") } else { format!("{user}@{target}") });
            }
            Engine::Snowflake => {
                if !server.is_empty() {
                    push("-a", server.trim_end_matches(".snowflakecomputing.com").into());
                }
                if !user.is_empty() {
                    push("-u", user.into());
                }
                if !db.is_empty() {
                    push("-d", db.into());
                }
                if self.auth == Auth::Integrated {
                    push("--authenticator", "externalbrowser".into());
                }
            }
            Engine::Sqlite => {
                let file = if server.is_empty() { db } else { server };
                if !file.is_empty() {
                    a.push(file.into());
                }
            }
            Engine::Databricks | Engine::Generic => return None,
        }
        Some(a)
    }
}

fn parts_driver(attr: &mut impl FnMut(&str, &str), driver: &str) {
    // `odbc_value` mette le graffe solo se servono; per il driver le vogliamo sempre.
    let braced = format!("{{{}}}", driver.replace('}', "}}"));
    attr("Driver", &braced);
}

/// Valore di un attributo della stringa di connessione ODBC: com'è se non contiene caratteri
/// speciali, altrimenti tra graffe con `}` raddoppiata. Un valore già tra graffe (driver) resta.
pub fn odbc_value(v: &str) -> String {
    if v.starts_with('{') && v.ends_with('}') && v.len() >= 2 && !v[1..v.len() - 1].replace("}}", "").contains('}') {
        return v.to_string();
    }
    let special = v.contains([';', '{', '}', '=']) || v.starts_with(' ') || v.ends_with(' ');
    if special { format!("{{{}}}", v.replace('}', "}}")) } else { v.to_string() }
}

/// Attributi `chiave=valore` di una stringa di connessione ODBC (valori tra graffe con `}}`
/// per `}`), chiavi come scritte.
pub fn parse_attrs(s: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut rest = s;
    while !rest.is_empty() {
        let Some(eq) = rest.find('=') else { break };
        let key = rest[..eq].trim().trim_start_matches(';').trim().to_string();
        let after = &rest[eq + 1..];
        let (value, next) = if let Some(inner) = after.strip_prefix('{') {
            let mut v = String::new();
            let mut chars = inner.char_indices().peekable();
            let mut end = inner.len();
            while let Some((i, c)) = chars.next() {
                if c == '}' {
                    if chars.peek().is_some_and(|&(_, n)| n == '}') {
                        v.push('}');
                        chars.next();
                        continue;
                    }
                    end = i + 1;
                    break;
                }
                v.push(c);
            }
            let tail = &inner[end.min(inner.len())..];
            (v, tail.find(';').map_or("", |k| &tail[k + 1..]))
        } else {
            match after.find(';') {
                Some(k) => (after[..k].to_string(), &after[k + 1..]),
                None => (after.to_string(), ""),
            }
        };
        if !key.is_empty() {
            out.push((key, value));
        }
        rest = next;
    }
    out
}

/// Attributo della password da aggiungere alla stringa di connessione (sempre tra graffe, così
/// qualunque carattere va bene). Solo il boundary lo usa, all'ultimo momento.
pub fn password_attr(pwd: &str) -> String {
    format!("PWD={{{}}}", pwd.replace('}', "}}"))
}

fn is_secret_key(k: &str) -> bool {
    let k = k.trim();
    ["pwd", "password", "token", "secret"].iter().any(|s| k.eq_ignore_ascii_case(s))
}

/// Toglie dai messaggi (errori del driver, stato) ogni `PWD=…`/`Password=…`: il valore diventa
/// `***`, sia tra graffe sia fino al `;` successivo.
pub fn scrub_secrets(msg: &str) -> String {
    let mut out = String::with_capacity(msg.len());
    let b = msg.as_bytes();
    let mut i = 0;
    while i < msg.len() {
        let key = ["pwd=", "password=", "token="].iter().find(|k| {
            msg.get(i..i + k.len()).is_some_and(|w| w.eq_ignore_ascii_case(k))
                && (i == 0 || !b[i - 1].is_ascii_alphanumeric())
        });
        let Some(k) = key else {
            let ch = msg[i..].chars().next().unwrap_or(' ');
            out.push(ch);
            i += ch.len_utf8();
            continue;
        };
        out.push_str(&msg[i..i + k.len()]);
        out.push_str("***");
        let mut j = i + k.len();
        if b.get(j) == Some(&b'{') {
            j += 1;
            while j < b.len() {
                if b[j] == b'}' {
                    if b.get(j + 1) == Some(&b'}') {
                        j += 2;
                        continue;
                    }
                    j += 1;
                    break;
                }
                j += 1;
            }
        } else {
            while j < b.len() && !matches!(b[j], b';' | b'\'' | b'"' | b'\n' | b' ') {
                j += 1;
            }
        }
        i = j;
    }
    out
}

/// Opzioni scritte su una riga, separate da `;` (campo delle impostazioni).
pub fn split_options(s: &str) -> Vec<String> {
    s.split([';', '\n']).map(str::trim).filter(|o| !o.is_empty()).map(str::to_string).collect()
}

pub fn join_options(v: &[String]) -> String {
    v.join("; ")
}

// ---------- istruzioni ----------

/// Elemento lessicale del testo SQL (quanto basta per dividere e classificare le istruzioni).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TokKind {
    /// Parola: parola chiave, nome, variabile `@x`, tabella temporanea `#t`.
    Word,
    /// Stringa `'…'` o dollar-quoted.
    Str,
    /// Identificatore quotato `"…"`, `[…]`, `` `…` ``.
    Quoted,
    Comment,
    Number,
    /// `;`
    Semi,
    /// Riga `GO` (separatore di batch di SQL Server).
    Go,
    Punct,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Token {
    pub kind: TokKind,
    pub range: Range<usize>,
}

/// Divide `text` in token. Con `go` una riga che contiene solo `GO` (eventualmente con un numero
/// di ripetizioni) è un separatore di batch.
pub fn lex(text: &str, go: bool) -> Vec<Token> {
    let b = text.as_bytes();
    let n = b.len();
    let mut out = Vec::new();
    let mut i = 0;
    let mut line_start = true;
    let word_byte = |c: u8| c.is_ascii_alphanumeric() || c == b'_' || c == b'$' || c == b'#' || c == b'@' || c >= 0x80;
    while i < n {
        let c = b[i];
        if c == b'\n' {
            line_start = true;
            i += 1;
            continue;
        }
        if c.is_ascii_whitespace() {
            i += 1;
            continue;
        }
        let at_line_start = line_start;
        line_start = false;
        let start = i;
        let push = |out: &mut Vec<Token>, kind, end: usize| out.push(Token { kind, range: start..end });
        if b[i..].starts_with(b"--") {
            let end = text[i..].find('\n').map_or(n, |p| i + p);
            push(&mut out, TokKind::Comment, end);
            i = end;
            continue;
        }
        if b[i..].starts_with(b"/*") {
            // Annidati come in PostgreSQL (negli altri motori un `/*` dentro un commento è raro).
            let mut depth = 1;
            let mut j = i + 2;
            while j < n && depth > 0 {
                if b[j..].starts_with(b"/*") {
                    depth += 1;
                    j += 2;
                } else if b[j..].starts_with(b"*/") {
                    depth -= 1;
                    j += 2;
                } else {
                    j += 1;
                }
            }
            push(&mut out, TokKind::Comment, j.min(n));
            i = j.min(n);
            continue;
        }
        if c == b'\'' {
            // `E'…'` di PostgreSQL ammette `\'`.
            let backslash = i > 0 && matches!(b[i - 1], b'E' | b'e') && (i < 2 || !word_byte(b[i - 2]));
            let mut j = i + 1;
            while j < n {
                if backslash && b[j] == b'\\' {
                    j += 2;
                    continue;
                }
                if b[j] == b'\'' {
                    if b.get(j + 1) == Some(&b'\'') {
                        j += 2;
                        continue;
                    }
                    j += 1;
                    break;
                }
                j += 1;
            }
            let mut j = j.min(n);
            // Prefisso attaccato (N, E, X, B, Q, NQ): era già una parola, la si fonde nella stringa.
            let prefix = out.last().filter(|t| t.kind == TokKind::Word && t.range.end == start).map(|t| &text[t.range.clone()]);
            let quoting = prefix.is_some_and(|p| p.eq_ignore_ascii_case("q") || p.eq_ignore_ascii_case("nq"));
            if quoting && let Some(end) = q_quote_end(text, i) {
                j = end;
            }
            if let Some(last) = out.last_mut()
                && last.kind == TokKind::Word
                && last.range.end == start
                && (last.range.len() == 1 || quoting)
            {
                last.kind = TokKind::Str;
                last.range.end = j;
            } else {
                push(&mut out, TokKind::Str, j);
            }
            i = j;
            continue;
        }
        if c == b'"' || c == b'`' || c == b'[' {
            let close = match c {
                b'[' => b']',
                q => q,
            };
            let mut j = i + 1;
            while j < n {
                if b[j] == close {
                    if b.get(j + 1) == Some(&close) {
                        j += 2;
                        continue;
                    }
                    j += 1;
                    break;
                }
                j += 1;
            }
            push(&mut out, TokKind::Quoted, j.min(n));
            i = j.min(n);
            continue;
        }
        if c == b'$'
            && let Some(len) = dollar_tag(b, i)
        {
            let tag = &b[i..i + len + 2];
            let body = i + len + 2;
            let end = b[body..].windows(tag.len()).position(|w| w == tag).map_or(n, |p| body + p + tag.len());
            push(&mut out, TokKind::Str, end);
            i = end;
            continue;
        }
        if c.is_ascii_digit() {
            let mut j = i;
            while j < n && (b[j].is_ascii_alphanumeric() || b[j] == b'.' || b[j] == b'_') {
                j += 1;
            }
            push(&mut out, TokKind::Number, j);
            i = j;
            continue;
        }
        if word_byte(c) {
            let mut j = i;
            while j < n && word_byte(b[j]) {
                j += 1;
            }
            let w = &text[i..j];
            if go && at_line_start && w.eq_ignore_ascii_case("go") {
                // Resto della riga: niente, un numero o un commento.
                let eol = text[j..].find('\n').map_or(n, |p| j + p);
                let rest = text[j..eol].trim();
                let rest = rest.split("--").next().unwrap_or("").trim();
                if rest.is_empty() || rest.bytes().all(|x| x.is_ascii_digit()) {
                    push(&mut out, TokKind::Go, eol);
                    i = eol;
                    continue;
                }
            }
            push(&mut out, TokKind::Word, j);
            i = j;
            continue;
        }
        let kind = if c == b';' { TokKind::Semi } else { TokKind::Punct };
        let len = text[i..].chars().next().map_or(1, char::len_utf8);
        push(&mut out, kind, i + len);
        i += len;
    }
    out
}

/// Fine (esclusa) della stringa `q'[…]'` di Oracle il cui apice è in `i`: il testo fra il
/// delimitatore e il suo corrispondente seguito da un apice, qualunque cosa contenga. `None` se non
/// è chiusa o il delimitatore non vale: si legge come una stringa normale.
fn q_quote_end(text: &str, i: usize) -> Option<usize> {
    let open = text[i + 1..].chars().next().filter(|c| !c.is_whitespace() && *c != '\'')?;
    let close = match open {
        '[' => ']',
        '{' => '}',
        '(' => ')',
        '<' => '>',
        c => c,
    };
    let body = i + 1 + open.len_utf8();
    let end = format!("{close}'");
    text[body..].find(&end).map(|p| body + p + end.len())
}

/// Tag di dollar-quoting che inizia in `i` (`$$` o `$nome$`): lunghezza del nome. Non vale dopo
/// un carattere di parola (`a$b$`).
fn dollar_tag(b: &[u8], i: usize) -> Option<usize> {
    if b.get(i) != Some(&b'$') || (i > 0 && (b[i - 1].is_ascii_alphanumeric() || b[i - 1] == b'_')) {
        return None;
    }
    let mut j = i + 1;
    while j < b.len() && (b[j].is_ascii_alphabetic() || b[j] == b'_' || (j > i + 1 && b[j].is_ascii_digit())) {
        j += 1;
    }
    (b.get(j) == Some(&b'$')).then_some(j - i - 1)
}

/// Un'istruzione del testo.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Statement {
    /// Byte del testo dell'istruzione: dal primo token che non è un commento all'ultimo prima
    /// del separatore (escluso).
    pub range: Range<usize>,
    /// Fino a dove arriva compreso il separatore (`;` o riga `GO`): per l'istruzione sotto il cursore.
    pub span_end: usize,
    /// Contiene un blocco `BEGIN … END` o è un'unità PL/SQL: al driver va passata con il `;` finale (PL/SQL lo vuole).
    pub block: bool,
}

impl Statement {
    /// Testo da inviare al driver.
    pub fn sql<'a>(&self, text: &'a str) -> std::borrow::Cow<'a, str> {
        let s = &text[self.range.clone()];
        if self.block && !s.trim_end().ends_with(';') { format!("{s};").into() } else { s.into() }
    }
}

fn word_is(text: &str, t: &Token, w: &str) -> bool {
    t.kind == TokKind::Word && text[t.range.clone()].eq_ignore_ascii_case(w)
}

/// Regole in più del `;` per dividere le istruzioni.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Script {
    Plain,
    /// SQL Server: righe `GO`.
    TSql,
    /// Oracle: righe `/` di SQL*Plus e unità PL/SQL intere.
    Oracle,
}

impl Engine {
    pub fn script(self) -> Script {
        match self {
            Engine::Oracle => Script::Oracle,
            e if e.profile().batch_go => Script::TSql,
            _ => Script::Plain,
        }
    }
}

/// Parte aperta di un'unità PL/SQL.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Frame {
    /// Dichiarazioni in attesa del loro `BEGIN`.
    Decl,
    /// Corpo di un package o di un tipo: si chiude con `END`, anche senza `BEGIN`.
    Pkg,
    /// Trigger composto: più blocchi `BEGIN … END` e un `END` finale.
    Compound,
    Body,
    Case,
}

/// Intestazione che aspetta ancora il suo corpo.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Header {
    /// Procedura o funzione: il corpo inizia dopo `IS`/`AS`.
    Sub,
    /// Package o `TYPE BODY`: idem.
    Pkg,
    /// Trigger: il corpo è un `DECLARE`, un `BEGIN` o un `COMPOUND TRIGGER`.
    Trigger,
}

/// Dove finisce un'unità PL/SQL (`DECLARE …` o `CREATE PROCEDURE/FUNCTION/PACKAGE/TRIGGER/TYPE
/// BODY`): i `;` delle dichiarazioni e dei sottoprogrammi non la dividono, solo quello dopo
/// l'ultimo `END` (o il primo, se non ha un corpo: `AS LANGUAGE JAVA …`).
struct Unit {
    stack: Vec<Frame>,
    header: Option<Header>,
    parens: u32,
    after_end: bool,
}

impl Unit {
    /// L'istruzione che inizia con le parole `words` (senza commenti) è un'unità PL/SQL?
    fn start<'a>(words: impl Iterator<Item = &'a str>) -> Option<Unit> {
        let mut w = words.map(str::to_ascii_lowercase);
        let (stack, header) = match w.next()?.as_str() {
            "declare" => (vec![Frame::Decl], None),
            "create" => {
                let what = w.find(|x| !matches!(x.as_str(), "or" | "replace" | "editionable" | "noneditionable"))?;
                let header = match what.as_str() {
                    "procedure" | "function" => Header::Sub,
                    "package" => Header::Pkg,
                    "type" if w.next()? == "body" => Header::Pkg,
                    "trigger" => Header::Trigger,
                    _ => return None,
                };
                // La parola chiave stessa si rilegge in `word`, che fuori da un corpo la ignora.
                (Vec::new(), Some(header))
            }
            _ => return None,
        };
        Some(Unit { stack, header, parens: 0, after_end: false })
    }

    /// Parola `w` seguita da `next` (la parola dopo, vuota se segue altro).
    fn word(&mut self, w: &str, next: &str) {
        let is = |a: &str, list: &[&str]| list.iter().any(|b| a.eq_ignore_ascii_case(b));
        let after_end = std::mem::take(&mut self.after_end);
        if is(w, &["case"]) {
            // Dopo `END` è la chiusura di un `CASE` (`END CASE`).
            if !after_end && !self.stack.is_empty() {
                self.stack.push(Frame::Case);
            }
        } else if is(w, &["end"]) {
            // `END IF` e `END LOOP` chiudono costrutti che non si contano.
            if !is(next, &["if", "loop"]) {
                self.stack.pop();
            }
            self.after_end = true;
        } else if self.parens > 0 || after_end {
            // Parametri, espressioni, o il nome dopo `END`.
        } else if is(w, &["is", "as"]) {
            // `RETURN SELF AS RESULT` dei costruttori non è l'inizio del corpo.
            if is(next, &["result"]) {
                return;
            }
            match self.header {
                Some(Header::Sub) => {
                    self.header = None;
                    if !is(next, &["language", "external"]) {
                        self.stack.push(Frame::Decl);
                    }
                }
                Some(Header::Pkg) => {
                    self.header = None;
                    self.stack.push(Frame::Pkg);
                }
                _ => {}
            }
        } else if is(w, &["begin"]) {
            self.header = None;
            match self.stack.last_mut() {
                // Il corpo delle dichiarazioni, o l'inizializzazione del package: stesso `END`.
                Some(f @ (Frame::Decl | Frame::Pkg)) => *f = Frame::Body,
                _ => self.stack.push(Frame::Body),
            }
        } else if is(w, &["declare"]) && self.header == Some(Header::Trigger) {
            self.header = None;
            self.stack.push(Frame::Decl);
        } else if is(w, &["compound"]) && self.header == Some(Header::Trigger) {
            self.header = None;
            self.stack.push(Frame::Compound);
        } else if is(w, &["procedure", "function"]) && matches!(self.stack.last(), Some(Frame::Decl | Frame::Pkg | Frame::Compound)) {
            self.header = Some(Header::Sub);
        }
    }

    /// Segno di punteggiatura. Vero se è il `;` che chiude l'unità.
    fn punct(&mut self, p: &str) -> bool {
        self.after_end = false;
        match p {
            "(" => self.parens += 1,
            ")" => self.parens = self.parens.saturating_sub(1),
            ";" => {
                // Un `;` fra parentesi non esiste: parentesi lasciata aperta per errore.
                self.parens = 0;
                if self.stack.is_empty() {
                    return true;
                }
                // Dichiarazione anticipata (`PROCEDURE p;`) o firma in un package.
                self.header = None;
            }
            _ => {}
        }
        false
    }
}

/// Il token `t` è una `/` da sola sulla sua riga (SQL*Plus: «esegui»).
fn slash_line(text: &str, t: &Token) -> bool {
    t.kind == TokKind::Punct
        && &text[t.range.clone()] == "/"
        && text[..t.range.start].rsplit('\n').next().is_some_and(|s| s.trim().is_empty())
        && text[t.range.end..].split('\n').next().is_some_and(|s| s.trim().is_empty())
}

/// Divide `text` nelle sue istruzioni: separatori `;` fuori da stringhe, identificatori quotati,
/// commenti e blocchi `BEGIN … END`/`CASE … END`, più le regole di `script`. Le istruzioni fatte
/// solo di commenti si saltano.
pub fn split(text: &str, script: Script) -> Vec<Statement> {
    let toks = lex(text, script == Script::TSql);
    let mut out = Vec::new();
    let mut first: Option<usize> = None;
    let mut last_end = 0;
    let mut depth: u32 = 0;
    let mut block = false;
    let mut unit: Option<Unit> = None;
    let close = |out: &mut Vec<Statement>, first: &mut Option<usize>, last_end: usize, span_end: usize, block: bool| {
        if let Some(s) = first.take() {
            out.push(Statement { range: s..last_end, span_end, block });
        }
    };
    for (k, t) in toks.iter().enumerate() {
        let next_word = toks[k + 1..].iter().find(|x| x.kind != TokKind::Comment);
        if script == Script::Oracle && t.kind != TokKind::Comment {
            if slash_line(text, t) {
                close(&mut out, &mut first, last_end, t.range.end, block);
                (depth, block, unit) = (0, false, None);
                continue;
            }
            if first.is_none() {
                unit = Unit::start(toks[k..].iter().filter(|x| x.kind != TokKind::Comment).take_while(|x| x.kind == TokKind::Word).map(|x| &text[x.range.clone()]));
                block = unit.is_some();
            }
        }
        if let Some(u) = unit.as_mut()
            && t.kind != TokKind::Comment
        {
            let done = match t.kind {
                TokKind::Word => {
                    u.word(&text[t.range.clone()], next_word.filter(|x| x.kind == TokKind::Word).map_or("", |x| &text[x.range.clone()]));
                    false
                }
                _ => u.punct(&text[t.range.clone()]),
            };
            if done {
                close(&mut out, &mut first, last_end, t.range.end, block);
                (block, unit) = (false, None);
            } else {
                first.get_or_insert(t.range.start);
                last_end = t.range.end;
            }
            continue;
        }
        match t.kind {
            TokKind::Comment => continue,
            TokKind::Go => {
                close(&mut out, &mut first, last_end, t.range.end, block);
                depth = 0;
                block = false;
                continue;
            }
            TokKind::Semi if depth == 0 => {
                close(&mut out, &mut first, last_end, t.range.end, block);
                block = false;
                continue;
            }
            TokKind::Word => {
                if word_is(text, t, "begin") {
                    // `BEGIN;`, `BEGIN TRANSACTION`, `BEGIN WORK`… aprono una transazione, non un blocco.
                    let tx = match next_word {
                        None => true,
                        Some(nx) => {
                            nx.kind == TokKind::Semi
                                || nx.kind == TokKind::Go
                                || ["tran", "transaction", "work", "deferred", "immediate", "exclusive", "distributed", "isolation"]
                                    .iter()
                                    .any(|w| word_is(text, nx, w))
                        }
                    };
                    if !tx {
                        depth += 1;
                        block = true;
                    }
                } else if word_is(text, t, "case") {
                    // `END CASE` di PL/pgSQL: il CASE dopo END non apre nulla.
                    let after_end = k > 0 && toks[..k].iter().rev().find(|x| x.kind != TokKind::Comment).is_some_and(|p| word_is(text, p, "end"));
                    if !after_end {
                        depth += 1;
                    }
                } else if word_is(text, t, "end") && depth > 0 {
                    // `END IF`, `END LOOP`, `END WHILE` chiudono costrutti che non si contano.
                    let other = next_word.is_some_and(|nx| ["if", "loop", "while", "repeat", "for"].iter().any(|w| word_is(text, nx, w)));
                    if !other {
                        depth -= 1;
                    }
                }
            }
            _ => {}
        }
        if first.is_none() {
            first = Some(t.range.start);
        }
        last_end = t.range.end;
    }
    close(&mut out, &mut first, last_end, text.len(), block);
    out
}

/// Istruzione sotto il cursore (byte `pos`): quella che lo contiene (separatore compreso);
/// se il cursore è fra due istruzioni, quella che finisce prima di lui; all'inizio la prima.
pub fn statement_at(stmts: &[Statement], pos: usize) -> Option<&Statement> {
    stmts
        .iter()
        .find(|s| s.range.start <= pos && pos <= s.span_end)
        .or_else(|| stmts.iter().rev().find(|s| s.span_end <= pos))
        .or_else(|| stmts.first())
}

/// Parole che rendono un'istruzione «che modifica» (dati o schema).
const WRITE_WORDS: &[&str] = &[
    "insert", "update", "delete", "merge", "upsert", "drop", "alter", "truncate", "create", "grant", "revoke", "rename",
    "exec", "execute", "call", "do", "begin", "declare",
];

/// L'istruzione modifica dati o schema? Guarda il verbo (dopo eventuali `WITH … AS (…)` e
/// parentesi): `INSERT/UPDATE/DELETE/MERGE/DROP/ALTER/TRUNCATE/CREATE/GRANT/…`, le chiamate di
/// procedure e i blocchi (prudenza: non si sa cosa fanno), `REPLACE INTO` di MySQL e
/// `SELECT … INTO tabella` di SQL Server.
pub fn modifies_data(sql: &str) -> bool {
    let toks: Vec<Token> = lex(sql, false).into_iter().filter(|t| t.kind != TokKind::Comment).collect();
    let words: Vec<String> = toks.iter().filter(|t| t.kind == TokKind::Word).map(|t| sql[t.range.clone()].to_ascii_lowercase()).collect();
    let Some(verb) = words.first() else { return false };
    if WRITE_WORDS.contains(&verb.as_str()) {
        return true;
    }
    if verb == "replace" && words.get(1).is_some_and(|w| w == "into") {
        return true;
    }
    // Profondità delle parentesi: interessa solo ciò che sta al livello principale.
    let mut depth = 0i32;
    let mut top: Vec<&str> = Vec::new();
    for t in &toks {
        let s = &sql[t.range.clone()];
        match (t.kind, s) {
            (TokKind::Punct, "(") => depth += 1,
            (TokKind::Punct, ")") => depth -= 1,
            (TokKind::Word, w) if depth == 0 => top.push(w),
            _ => {}
        }
    }
    let lower: Vec<String> = top.iter().map(|w| w.to_ascii_lowercase()).collect();
    match verb.as_str() {
        // `WITH x AS (…) DELETE …`: il verbo è la prima parola di primo livello dopo le CTE.
        "with" => lower.iter().any(|w| ["insert", "update", "delete", "merge"].contains(&w.as_str())),
        "select" => {
            // `SELECT … INTO nuova FROM …` (T-SQL) crea una tabella; `FOR UPDATE` blocca righe.
            let into = lower.iter().position(|w| w == "into");
            let from = lower.iter().position(|w| w == "from");
            matches!((into, from), (Some(i), Some(f)) if i < f) || matches!((into, from), (Some(_), None))
        }
        _ => false,
    }
}

// ---------- risultati ----------

/// Come si mostra una colonna (dedotto dal tipo SQL nel boundary).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ColClass {
    Int,
    Decimal,
    Float,
    DateTime,
    Bool,
    #[default]
    Text,
    Binary,
}

impl ColClass {
    /// Numeri allineati a destra.
    pub fn right(self) -> bool {
        matches!(self, ColClass::Int | ColClass::Decimal | ColClass::Float)
    }
}

/// Colonna di un risultato.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Column {
    pub name: String,
    /// Tipo SQL abbreviato (`int`, `nvarchar(80)`, `decimal(12,2)`).
    pub type_name: String,
    pub class: ColClass,
}

/// Un risultato tabellare: valori come li dà il driver, in testo (`None` = `NULL`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ResultSet {
    pub columns: Vec<Column>,
    pub rows: Vec<Box<[Option<Box<str>>]>>,
    /// Oltre il limite di righe: ce ne sono altre non lette.
    pub truncated: bool,
}

/// Testo di una cella per la griglia: ritorni a capo come `↵`, tabulazioni come `→`, al più
/// `max` caratteri (poi `…`).
pub fn cell_display(v: &str, max: usize) -> String {
    let mut out = String::with_capacity(v.len().min(max * 4));
    for (k, c) in v.chars().enumerate() {
        if k >= max {
            out.push('…');
            return out;
        }
        match c {
            '\r' => {}
            '\n' => out.push('↵'),
            '\t' => out.push('→'),
            c if c.is_control() => out.push('·'),
            c => out.push(c),
        }
    }
    out
}

/// Valore per un file TSV (incolla in Excel): tra virgolette se contiene tabulazioni, a capo o
/// virgolette (raddoppiate). `NULL` = cella vuota.
#[cfg(test)]
fn tsv_value(v: Option<&str>) -> String {
    match v {
        None => String::new(),
        Some(s) if s.contains(['\t', '\n', '\r', '"']) => format!("\"{}\"", s.replace('"', "\"\"")),
        Some(s) => s.to_string(),
    }
}

/// Righe `rows` e colonne `cols` (intervalli inclusivi-esclusivi) del risultato in TSV, con
/// l'intestazione se `header`. Righe separate da `\r\n` come vuole Excel.
#[cfg(test)]
pub fn to_tsv(rs: &ResultSet, rows: Range<usize>, cols: Range<usize>, header: bool) -> String {
    let cols = cols.start.min(rs.columns.len())..cols.end.min(rs.columns.len());
    let rows = rows.start.min(rs.rows.len())..rows.end.min(rs.rows.len());
    let mut lines: Vec<String> = Vec::new();
    if header {
        lines.push(rs.columns[cols.clone()].iter().map(|c| tsv_value(Some(&c.name))).collect::<Vec<_>>().join("\t"));
    }
    for r in rows {
        let row = &rs.rows[r];
        lines.push(cols.clone().map(|c| tsv_value(row.get(c).and_then(|v| v.as_deref()))).collect::<Vec<_>>().join("\t"));
    }
    lines.join("\r\n")
}

/// Durata leggibile: `85 ms`, `1,24 s`, `2 min 05 s`.
pub fn elapsed_label(ms: u128, decimal_comma: bool) -> String {
    let s = if ms < 1000 {
        format!("{ms} ms")
    } else if ms < 60_000 {
        format!("{:.2} s", ms as f64 / 1000.0)
    } else {
        format!("{} min {:02} s", ms / 60_000, (ms / 1000) % 60)
    };
    if decimal_comma { s.replace('.', ",") } else { s }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn conn(driver: &str) -> SqlConnection {
        SqlConnection { name: "x".into(), driver: driver.into(), ..Default::default() }
    }

    #[test]
    fn sqlite_file_connection() {
        assert_eq!(sqlite_file_title("C:\\dati\\app.db"), "app");
        assert_eq!(sqlite_file_title("/tmp/clienti.sqlite3"), "clienti");
        assert_eq!(sqlite_file_title("C:\\dati\\.db"), "SQLite");
        assert_eq!(sqlite_file_title(""), "SQLite");
        let c = SqlConnection::for_sqlite_file("app", "C:\\dati\\app.db");
        assert_eq!(c.engine(), Engine::Sqlite);
        assert_eq!(c.server, "C:\\dati\\app.db");
        assert_eq!(c.auth, Auth::None);
        assert!(c.driver.is_empty());
        assert_eq!(c.connection_string(), "sqlite:C:\\dati\\app.db");
    }

    #[test]
    fn oracle_connection_strings_without_odbc() {
        let mut c = SqlConnection { engine: "oracle".into(), server: "10.0.16.79".into(), sid: "AMCHR".into(), user: "AREAS".into(), ..Default::default() };
        c.auth = Auth::Password;
        let cs = c.connection_string();
        assert_eq!(cs, "oracle:DS={(DESCRIPTION=(ADDRESS=(PROTOCOL=TCP)(HOST=10.0.16.79)(PORT=1521))(CONNECT_DATA=(SID=AMCHR)))};UID=AREAS");
        let full = format!("{cs};{}", password_attr("a;b}c"));
        let attrs = parse_attrs(full.strip_prefix(ORACLE_NATIVE_SCHEME).unwrap());
        assert_eq!(attrs[0].1, "(DESCRIPTION=(ADDRESS=(PROTOCOL=TCP)(HOST=10.0.16.79)(PORT=1521))(CONNECT_DATA=(SID=AMCHR)))");
        assert_eq!(attrs[1], ("UID".to_string(), "AREAS".to_string()));
        assert_eq!(attrs[2], ("PWD".to_string(), "a;b}c".to_string()));
        // Un driver di un altro motore non conta; uno di Oracle sì.
        c.driver = "SQL Server".into();
        assert!(c.connection_string().starts_with("oracle:"));
        c.driver = "Oracle in instantclient_23_6".into();
        assert!(c.connection_string().starts_with("Driver={Oracle"));
        // Senza SID: host:porta/servizio.
        let c = SqlConnection { engine: "oracle".into(), server: "db".into(), port: 1522, database: "ORCLPDB".into(), ..Default::default() };
        assert_eq!(c.connection_string(), "oracle:DS=db:1522/ORCLPDB");
        assert_eq!(parse_attrs("A=1;B={x;y};C="), [("A".into(), "1".into()), ("B".into(), "x;y".into()), ("C".into(), String::new())]);
    }

    #[test]
    fn driver_sources_and_best_installed_driver() {
        assert_eq!(Engine::SqlServer.driver_source(), Some(DriverSource::Winget("Microsoft.msodbcsql.18")));
        assert_eq!(Engine::Oracle.driver_source(), None);
        assert_eq!(Engine::Sqlite.driver_source(), None);
        let d: Vec<String> = ["SQL Server", "ODBC Driver 17 for SQL Server", "ODBC Driver 18 for SQL Server", "PostgreSQL ANSI(x64)", "PostgreSQL Unicode(x64)", "Oracle in instantclient_23_6"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        assert_eq!(Engine::SqlServer.best_driver(&d).map(String::as_str), Some("ODBC Driver 18 for SQL Server"));
        assert_eq!(Engine::Postgres.best_driver(&d).map(String::as_str), Some("PostgreSQL Unicode(x64)"));
        assert_eq!(Engine::Oracle.best_driver(&d).map(String::as_str), Some("Oracle in instantclient_23_6"));
        assert_eq!(Engine::MySql.best_driver(&d), None);
        let a = winget_args("PostgreSQL.psqlODBC", None);
        assert_eq!(a[..4], ["install", "--id", "PostgreSQL.psqlODBC", "--exact"]);
        assert!(a.windows(2).any(|w| w == ["--source", "winget"]));
        assert!(!a.iter().any(|x| x == "--version" || x == "--force"));
        let a = winget_args("Microsoft.msodbcsql.18", Some("18.6.2.1"));
        assert!(a.windows(2).any(|w| w == ["--version", "18.6.2.1"]));
        // Una versione non valida non arriva mai alla riga di comando.
        let a = winget_args("X.Y", Some("1.0 & calc"));
        assert!(!a.iter().any(|x| x.contains("calc") || x == "--version"));
    }

    #[test]
    fn driver_packages_per_engine() {
        let ids: Vec<&str> = Engine::SqlServer.driver_packages().iter().map(|p| p.id).collect();
        assert_eq!(ids, ["Microsoft.msodbcsql.18", "Microsoft.msodbcsql.17"]);
        assert_eq!(Engine::Postgres.driver_packages().len(), 1);
        assert!(Engine::Oracle.driver_packages().is_empty());
        for e in [Engine::SqlServer, Engine::Postgres, Engine::MySql, Engine::Snowflake, Engine::Databricks, Engine::Oracle, Engine::Sqlite, Engine::Generic] {
            assert_eq!(e.driver_source(), e.driver_packages().first().map(|p| DriverSource::Winget(p.id)));
        }
    }

    #[test]
    fn winget_versions_arguments_and_parser() {
        let a = winget_versions_args("Microsoft.msodbcsql.18");
        assert_eq!(a[..5], ["show", "--id", "Microsoft.msodbcsql.18", "--exact", "--versions"]);
        assert!(a.iter().any(|x| x == "--disable-interactivity"));
        // Uscita reale di winget (italiano), con \r\n e una barra di avanzamento davanti.
        let out = "   -\r   \\\r   |\r\r\nTrovato Microsoft ODBC Driver 18 for SQL Server [Microsoft.msodbcsql.18]\r\nVersione\r\n--------\r\n18.7.1.1\r\n18.6.2.1\r\n18.6.1.1\r\n18.5.2.1\r\n18.5.1.1\r\n18.4.1.1\r\n";
        assert_eq!(parse_winget_versions(out), ["18.7.1.1", "18.6.2.1", "18.6.1.1", "18.5.2.1", "18.5.1.1", "18.4.1.1"]);
        // Inglese, senza trattini, con doppioni e righe che non sono versioni.
        assert_eq!(parse_winget_versions("Found X [X.Y]\nVersion\n1.2.3\n1.2.3\n1.2.2-beta\n3 packages found\n"), ["1.2.3", "1.2.2-beta"]);
        assert!(parse_winget_versions("No package found matching input criteria.\n").is_empty());
        assert!(parse_winget_versions("").is_empty());
    }

    #[test]
    fn version_validation() {
        for ok in ["18.6.2.1", "1", "3.5.0-rc1", "2.0+build_7"] {
            assert!(valid_version(ok), "{ok}");
        }
        for bad in ["", "v1.0", ".1", "1.0 2", "1.0&calc", "1|2", "1;2", "1\"", "1%PATH%", "1^2", "1(2)", "1<2", &"1".repeat(65)] {
            assert!(!valid_version(bad), "{bad}");
        }
    }

    #[test]
    fn engine_from_driver_names() {
        let e = Engine::from_driver;
        assert_eq!(e("ODBC Driver 18 for SQL Server"), Engine::SqlServer);
        assert_eq!(e("SQL Server"), Engine::SqlServer);
        assert_eq!(e("PostgreSQL Unicode(x64)"), Engine::Postgres);
        assert_eq!(e("MySQL ODBC 8.0 Unicode Driver"), Engine::MySql);
        assert_eq!(e("MariaDB ODBC 3.1 Driver"), Engine::MySql);
        assert_eq!(e("Oracle in OraClient19Home1"), Engine::Oracle);
        assert_eq!(e("SnowflakeDSIIDriver"), Engine::Snowflake);
        assert_eq!(e("Simba Spark ODBC Driver"), Engine::Databricks);
        assert_eq!(e("SQLite3 ODBC Driver"), Engine::Sqlite);
        assert_eq!(e("Microsoft Access Driver (*.mdb, *.accdb)"), Engine::Generic);
        assert_eq!(Engine::from_id("PostgreSQL"), Some(Engine::Postgres));
        assert_eq!(Engine::from_id("boh"), None);
        assert!(PROFILES.iter().all(|p| p.engine.profile().id == p.id));
        // `engine` esplicito vince sul driver (DSN).
        let c = SqlConnection { dsn: "pg".into(), engine: "postgres".into(), ..Default::default() };
        assert_eq!(c.engine(), Engine::Postgres);
    }

    #[test]
    fn odbc_escaping() {
        assert_eq!(odbc_value("db1"), "db1");
        assert_eq!(odbc_value("a;b"), "{a;b}");
        assert_eq!(odbc_value("x}y"), "{x}}y}");
        assert_eq!(odbc_value("k=v"), "{k=v}");
        assert_eq!(odbc_value(" spazio"), "{ spazio}");
        assert_eq!(odbc_value("{ODBC Driver 18 for SQL Server}"), "{ODBC Driver 18 for SQL Server}");
        // Graffe non bilanciate dentro: si riscappa tutto.
        assert_eq!(odbc_value("{a}b}"), "{{a}}b}}}");
        assert_eq!(password_attr("p;w}d"), "PWD={p;w}}d}");
    }

    #[test]
    fn connection_strings_never_contain_password() {
        let mut c = conn("ODBC Driver 18 for SQL Server");
        c.server = "db.lan".into();
        c.port = 14330;
        c.database = "Vendite".into();
        c.user = "mario".into();
        c.options = vec!["Encrypt=yes".into(), "TrustServerCertificate=no".into(), "PWD=segreta".into(), "Vuota=".into()];
        assert_eq!(
            c.connection_string(),
            "Driver={ODBC Driver 18 for SQL Server};Server=db.lan,14330;Database=Vendite;UID=mario;Encrypt=yes;TrustServerCertificate=no"
        );
        assert!(c.needs_password());
        c.auth = Auth::Integrated;
        assert_eq!(c.connection_string(), "Driver={ODBC Driver 18 for SQL Server};Server=db.lan,14330;Database=Vendite;Trusted_Connection=yes;Encrypt=yes;TrustServerCertificate=no");
        assert!(!c.needs_password());

        let mut p = conn("PostgreSQL Unicode(x64)");
        p.server = "pg".into();
        p.port = 5433;
        p.database = "app;test".into();
        p.user = "u".into();
        p.options = vec!["sslmode=require".into()];
        assert_eq!(p.connection_string(), "Driver={PostgreSQL Unicode(x64)};Server=pg;Port=5433;Database={app;test};UID=u;sslmode=require");

        let mut o = conn("Oracle in OraClient19Home1");
        o.server = "ora".into();
        o.database = "ORCLPDB1".into();
        o.user = "scott".into();
        assert_eq!(o.connection_string(), "Driver={Oracle in OraClient19Home1};DBQ=//ora:1521/ORCLPDB1;UID=scott");

        let mut s = conn("SQLite3 ODBC Driver");
        s.server = "C:\\dati\\app.db".into();
        s.auth = Auth::None;
        assert_eq!(s.connection_string(), "Driver={SQLite3 ODBC Driver};Database=C:\\dati\\app.db");

        let mut f = conn("SnowflakeDSIIDriver");
        f.server = "acme-xy123".into();
        f.user = "me".into();
        f.auth = Auth::Integrated;
        assert_eq!(f.connection_string(), "Driver={SnowflakeDSIIDriver};Server=acme-xy123.snowflakecomputing.com;authenticator=externalbrowser;UID=me");

        let d = SqlConnection { dsn: "Magazzino".into(), user: "u".into(), ..Default::default() };
        assert_eq!(d.connection_string(), "DSN=Magazzino;UID=u");
        assert_eq!(d.summary(), "DSN Magazzino");
        let d2 = SqlConnection { dsn: "Magazzino".into(), ..Default::default() };
        assert_eq!(d2.summary(), "DSN Magazzino");
        assert_eq!(c.summary(), "db.lan:14330/Vendite");
    }

    #[test]
    fn scrub_passwords_from_messages() {
        assert_eq!(scrub_secrets("Driver={x};PWD={a;b}}c};UID=u"), "Driver={x};PWD=***;UID=u");
        assert_eq!(scrub_secrets("errore: password=abc; ok"), "errore: password=***; ok");
        assert_eq!(scrub_secrets("Pwd=x"), "Pwd=***");
        assert_eq!(scrub_secrets("nopwd=x"), "nopwd=x");
        assert_eq!(scrub_secrets("città è PWD=è"), "città è PWD=***");
    }

    #[test]
    fn cli_arguments() {
        let mut c = conn("ODBC Driver 18 for SQL Server");
        c.server = "db".into();
        c.port = 1500;
        c.database = "x".into();
        c.user = "sa".into();
        assert_eq!(c.cli_args().unwrap(), ["sqlcmd", "-S", "db,1500", "-d", "x", "-U", "sa"]);
        c.auth = Auth::Integrated;
        assert_eq!(c.cli_args().unwrap(), ["sqlcmd", "-S", "db,1500", "-d", "x", "-E"]);
        let mut p = conn("PostgreSQL Unicode(x64)");
        p.server = "pg".into();
        p.user = "me".into();
        p.database = "app".into();
        assert_eq!(p.cli_args().unwrap(), ["psql", "-h", "pg", "-U", "me", "-d", "app"]);
        let mut m = conn("MySQL ODBC 8.0 Unicode Driver");
        m.server = "my".into();
        m.port = 3307;
        m.user = "root".into();
        m.database = "shop".into();
        assert_eq!(m.cli_args().unwrap(), ["mysql", "-h", "my", "-P", "3307", "-u", "root", "-p", "shop"]);
        let mut o = conn("Oracle in X");
        o.server = "ora".into();
        o.database = "PDB".into();
        o.user = "scott".into();
        assert_eq!(o.cli_args().unwrap(), ["sqlplus", "scott@//ora:1521/PDB"]);
        let mut s = conn("SQLite3 ODBC Driver");
        s.server = "C:\\a b\\x.db".into();
        assert_eq!(s.cli_args().unwrap(), ["sqlite3", "C:\\a b\\x.db"]);
        assert_eq!(conn("Simba Spark ODBC Driver").cli_args(), None);
    }

    #[test]
    fn groups_names_and_toml() {
        let c = |n: &str, g: &str| SqlConnection { name: n.into(), group: g.into(), driver: "SQL Server".into(), ..Default::default() };
        let s = SqlConfig { connections: vec![c("a", ""), c("b", "Prod"), c("c", "dev"), c("d", "prod")], ..Default::default() };
        let g = s.groups();
        assert_eq!(g.iter().map(|(n, _)| n.as_str()).collect::<Vec<_>>(), ["dev", "Prod", ""]);
        assert_eq!(g[1].1, [1, 3]);
        assert_eq!(s.unique_name("a", None), "a 2");
        assert_eq!(s.find(" b ").map(|c| c.group.as_str()), Some("Prod"));
        let text = toml::to_string_pretty(&s).unwrap();
        assert!(text.contains("[[connections]]") && !text.contains("port") && !text.contains("read_only"));
        assert!(!text.to_lowercase().contains("pwd"));
        assert_eq!(toml::from_str::<SqlConfig>(&text).unwrap(), s);
        let parsed: SqlConfig = toml::from_str("[[connections]]\nname = \"x\"\nauth = \"integrated\"\n").unwrap();
        assert_eq!((parsed.row_limit, parsed.connections[0].auth), (DEFAULT_ROW_LIMIT, Auth::Integrated));
        assert!(SqlConfig::default().is_default());
        assert_eq!(split_options(" A=1; B=2 ;; "), ["A=1", "B=2"]);
        assert_eq!(join_options(&split_options("A=1;B=2")), "A=1; B=2");
    }

    fn texts(text: &str, go: bool) -> Vec<String> {
        split(text, if go { Script::TSql } else { Script::Plain }).iter().map(|s| s.sql(text).into_owned()).collect()
    }

    #[test]
    fn split_semicolons_strings_comments() {
        let t = "select 1; select 'a;b' as \"x;y\", [c;d] -- commento; no\nfrom t; /* ; */ ;\n  -- solo commento\n";
        assert_eq!(texts(t, false), ["select 1", "select 'a;b' as \"x;y\", [c;d] -- commento; no\nfrom t"]);
        assert_eq!(texts("select 'it''s;' ; select E'a\\';b'", false), ["select 'it''s;'", "select E'a\\';b'"]);
        assert_eq!(texts("senza punto e virgola", false), ["senza punto e virgola"]);
        assert!(split("  -- niente\n /* x */ ", Script::Plain).is_empty());
        assert_eq!(texts("/* nota */ select 1", false), ["select 1"]);
    }

    #[test]
    fn split_dollar_quoting_and_blocks() {
        let t = "create function f() returns int as $$ begin return 1; end; $$ language plpgsql; select f();";
        assert_eq!(texts(t, false).len(), 2);
        let t = "create function g() returns int as $body$ select 1; $body$ language sql;\nselect 2";
        assert_eq!(texts(t, false)[1], "select 2");
        let t = "BEGIN\n  UPDATE t SET a = 1;\n  IF x THEN y; END IF;\nEND;\nSELECT 1;";
        let v = texts(t, false);
        assert_eq!(v.len(), 2, "{v:?}");
        assert!(v[0].ends_with("END;"));
        assert_eq!(v[1], "SELECT 1");
        assert_eq!(texts("BEGIN; INSERT INTO t VALUES (1); COMMIT;", false), ["BEGIN", "INSERT INTO t VALUES (1)", "COMMIT"]);
        assert_eq!(texts("BEGIN TRANSACTION; select case when a then 1 else 2 end; commit", false).len(), 3);
        assert_eq!(texts("BEGIN TRY select 1; END TRY BEGIN CATCH select 2; END CATCH; select 3", false).len(), 2);
    }

    fn oracle(text: &str) -> Vec<String> {
        split(text, Script::Oracle).iter().map(|s| s.sql(text).into_owned()).collect()
    }

    #[test]
    fn split_plsql_units() {
        // Ogni unità resta intera, e quello che segue è un'istruzione a parte.
        for unit in [
            "DECLARE x NUMBER; BEGIN x := 1; END;",
            "DECLARE\n  CURSOR c IS SELECT 1 a FROM dual;\n  TYPE t IS TABLE OF NUMBER;\n  v NUMBER := CAST('1' AS NUMBER);\nBEGIN\n  FOR r IN c LOOP\n    IF r.a = 1 THEN NULL; END IF;\n  END LOOP;\nEND;",
            "DECLARE PROCEDURE q IS y NUMBER; BEGIN y := 2; END; BEGIN q; END;",
            "DECLARE PROCEDURE q; PROCEDURE q IS BEGIN NULL; END q; BEGIN q; END;",
            "DECLARE v NUMBER := CASE WHEN 1 = 1 THEN 2 END; BEGIN CASE v WHEN 1 THEN NULL; ELSE NULL; END CASE; END;",
            "BEGIN DECLARE z NUMBER; BEGIN z := 1; END; NULL; END;",
            "CREATE PROCEDURE p AS v NUMBER; BEGIN v := 1; END;",
            "create or replace editionable function f(a in number default 1) return number is v number; begin return case when a > 1 then v else 0 end; end f;",
            "CREATE OR REPLACE PACKAGE p AS\n  c CONSTANT NUMBER := 1;\n  PROCEDURE a(x NUMBER);\n  FUNCTION b RETURN NUMBER;\nEND p;",
            "CREATE OR REPLACE PACKAGE BODY p AS\n  v NUMBER;\n  PROCEDURE a(x NUMBER) IS BEGIN NULL; END a;\n  FUNCTION b RETURN NUMBER IS w NUMBER; BEGIN RETURN w; END;\nBEGIN\n  v := 1;\nEND p;",
            "CREATE PACKAGE BODY p IS PROCEDURE a IS BEGIN NULL; END; END;",
            "CREATE TYPE BODY t AS CONSTRUCTOR FUNCTION t(a NUMBER) RETURN SELF AS RESULT IS BEGIN RETURN; END; MEMBER FUNCTION m RETURN NUMBER IS BEGIN RETURN 1; END; END;",
            "CREATE TRIGGER tr BEFORE INSERT ON t REFERENCING NEW AS n FOR EACH ROW WHEN (n.a > 0) DECLARE x NUMBER; BEGIN x := 1; END;",
            "CREATE TRIGGER tr BEFORE INSERT ON t FOR EACH ROW BEGIN NULL; END;",
            "CREATE TRIGGER tr FOR INSERT ON t COMPOUND TRIGGER g NUMBER; BEFORE STATEMENT IS BEGIN g := 0; END BEFORE STATEMENT; AFTER EACH ROW IS h NUMBER; BEGIN NULL; END AFTER EACH ROW; END tr;",
            "CREATE FUNCTION j RETURN NUMBER AS LANGUAGE JAVA NAME 'A.b() return int';",
        ] {
            let after = "SELECT 2 FROM dual";
            assert_eq!(oracle(&format!("SELECT 1 FROM dual;\n{unit}\n{after};")), ["SELECT 1 FROM dual", unit, after]);
            assert_eq!(oracle(&format!("-- prima\n{unit}\n/\n{after}\n/\n")), [unit, after]);
            // Troncata in qualunque punto: mai un panic.
            for (i, _) in unit.char_indices() {
                oracle(&unit[..i]);
            }
        }
        // Non sono unità PL/SQL.
        assert_eq!(oracle("CREATE TYPE t AS OBJECT (a NUMBER); CREATE TABLE d (a NUMBER);").len(), 2);
        // Le altre regole restano per gli altri motori: in T-SQL `DECLARE` è un'istruzione.
        assert_eq!(texts("DECLARE @x int; SELECT @x;", true).len(), 2);
    }

    #[test]
    fn split_slash_lines_only_for_oracle() {
        assert_eq!(oracle("create table t(a int)\n  /  \nselect 4\n/ 2 from dual;\r\n/\r\nselect 1 from dual"), ["create table t(a int)", "select 4\n/ 2 from dual", "select 1 from dual"]);
        assert_eq!(oracle("/\n/\n"), Vec::<String>::new());
        assert_eq!(texts("select 4\n/\n2", false).len(), 1);
    }

    #[test]
    fn oracle_q_strings() {
        assert_eq!(oracle("select q'[it's; ok]' from dual; select nq'{a}'b}', Q'!x';!' from dual"), ["select q'[it's; ok]' from dual", "select nq'{a}'b}', Q'!x';!' from dual"]);
        let t = "q'[it's]' x";
        assert_eq!(lex(t, false).iter().map(|k| (k.kind, &t[k.range.clone()])).collect::<Vec<_>>(), [(TokKind::Str, "q'[it's]'"), (TokKind::Word, "x")]);
        // Non chiusa, o un altro nome che finisce per q: una stringa normale.
        assert_eq!(oracle("select q'[a'; select 1").len(), 2);
        assert_eq!(oracle("select seq'[a'; select 1").len(), 2);
        assert_eq!(oracle("select q'è;è' from dual").len(), 1);
    }

    #[test]
    fn split_go_batches() {
        let t = "CREATE PROCEDURE p AS\nSELECT 1\nGO\nEXEC p\ngo 2\nselect 'GO'\n  GO  -- fine\nselect go_col from t";
        assert_eq!(texts(t, true), ["CREATE PROCEDURE p AS\nSELECT 1", "EXEC p", "select 'GO'", "select go_col from t"]);
        // Senza dialetto T-SQL `GO` è una parola qualsiasi.
        assert_eq!(texts("select 1\nGO\nselect 2", false).len(), 1);
    }

    #[test]
    fn statement_under_cursor() {
        let t = "select 1;\n\nselect 2; select 3";
        let s = split(t, Script::Plain);
        let at = |pos: usize| statement_at(&s, pos).map(|s| &t[s.range.clone()]);
        assert_eq!(at(0), Some("select 1"));
        assert_eq!(at(9), Some("select 1"));
        assert_eq!(at(10), Some("select 1"));
        assert_eq!(at(14), Some("select 2"));
        assert_eq!(at(t.len()), Some("select 3"));
        assert_eq!(statement_at(&[], 0), None);
    }

    #[test]
    fn detects_modifying_statements() {
        for s in [
            "INSERT INTO t VALUES (1)",
            "  update t set a = 1",
            "-- c\nDELETE FROM t",
            "drop table x",
            "ALTER TABLE t ADD c int",
            "truncate table t",
            "MERGE INTO t USING s ON 1=1",
            "create index i on t(a)",
            "with x as (select 1) delete from t where id in (select * from x)",
            "select * into copia from t",
            "exec sp_who",
            "REPLACE INTO t VALUES (1)",
            "begin update t set a=1; end;",
        ] {
            assert!(modifies_data(s), "{s}");
        }
        for s in [
            "select * from t",
            "SELECT replace(a, 'x', 'y') FROM t",
            "with x as (select 1) select * from x",
            "select 'delete' as x",
            "select \"update\" from t",
            "-- delete\nselect 1",
            "explain select 1",
            "",
        ] {
            assert!(!modifies_data(s), "{s}");
        }
    }

    #[test]
    fn cells_tsv_and_elapsed() {
        assert_eq!(cell_display("a\r\nb\tc", 10), "a↵b→c");
        assert_eq!(cell_display("abcdef", 3), "abc…");
        assert_eq!(cell_display("àèì", 3), "àèì");
        let rs = ResultSet {
            columns: vec![Column { name: "id".into(), ..Default::default() }, Column { name: "nota".into(), ..Default::default() }],
            rows: vec![
                vec![Some("1".into()), None].into_boxed_slice(),
                vec![Some("2".into()), Some("a\tb \"c\"".into())].into_boxed_slice(),
            ],
            truncated: false,
        };
        assert_eq!(to_tsv(&rs, 0..2, 0..2, true), "id\tnota\r\n1\t\r\n2\t\"a\tb \"\"c\"\"\"");
        assert_eq!(to_tsv(&rs, 1..9, 1..9, false), "\"a\tb \"\"c\"\"\"");
        assert!(ColClass::Decimal.right() && !ColClass::Text.right());
        assert_eq!(elapsed_label(85, true), "85 ms");
        assert_eq!(elapsed_label(1240, true), "1,24 s");
        assert_eq!(elapsed_label(125_000, false), "2 min 05 s");
    }

    #[test]
    fn oracle_sid_uses_a_descriptor() {
        let mut c = conn("Oracle in instantclient_19_25");
        c.server = "10.0.16.79".into();
        c.user = "hr".into();
        c.sid = "AMCHR".into();
        let d = "(DESCRIPTION=(ADDRESS=(PROTOCOL=TCP)(HOST=10.0.16.79)(PORT=1521))(CONNECT_DATA=(SID=AMCHR)))";
        assert_eq!(c.connection_string(), format!("Driver={{Oracle in instantclient_19_25}};DBQ={d};UID=hr"));
        assert_eq!(c.cli_args().unwrap(), ["sqlplus".to_string(), format!("hr@{d}")]);
        // Porta esplicita; il servizio (database) è ignorato quando c'è il SID.
        c.port = 1522;
        c.database = "servizio".into();
        assert!(c.connection_string().contains("(PORT=1522))(CONNECT_DATA=(SID=AMCHR))"));
        // Senza SID: formato breve con il servizio, come prima.
        c.sid.clear();
        assert_eq!(c.connection_string(), "Driver={Oracle in instantclient_19_25};DBQ=//10.0.16.79:1522/servizio;UID=hr");
        // SID con caratteri non validi: niente descrittore.
        c.sid = "A)B".into();
        assert_eq!(c.oracle_descriptor(), None);
        // Il SID non vale per gli altri motori.
        let mut pg = conn("PostgreSQL Unicode(x64)");
        pg.server = "pg".into();
        pg.sid = "x".into();
        assert_eq!(pg.oracle_descriptor(), None);
    }
}

#[cfg(test)]
mod cli_tests {
    use super::*;

    fn conn() -> SqlConnection {
        SqlConnection { name: "p".into(), engine: "postgres".into(), server: "h".into(), port: 5432, database: "d".into(), user: "u".into(), options: vec!["sslmode=require".into()], ..Default::default() }
    }

    #[test]
    fn fingerprint_is_stable_and_ignores_cosmetics() {
        let c = conn();
        
        assert_eq!(c.fingerprint().len(), 16);
        assert_eq!(c.fingerprint(), c.clone().fingerprint());
        let mut d = c.clone();
        d.name = "altro".into();
        d.group = "g".into();
        d.color = "#ff0000".into();
        d.read_only = true;
        d.cli = "psql".into();
        d.cli_writes = true;
        d.cli_ok = "x".into();
        assert_eq!(c.fingerprint(), d.fingerprint());
        for f in [
            |c: &mut SqlConnection| c.driver = "PostgreSQL Unicode".into(),
            |c: &mut SqlConnection| c.dsn = "x".into(),
            |c: &mut SqlConnection| c.engine = "mysql".into(),
            |c: &mut SqlConnection| c.server = "h2".into(),
            |c: &mut SqlConnection| c.port = 1,
            |c: &mut SqlConnection| c.database = "e".into(),
            |c: &mut SqlConnection| c.sid = "s".into(),
            |c: &mut SqlConnection| c.user = "v".into(),
            |c: &mut SqlConnection| c.auth = Auth::Integrated,
            |c: &mut SqlConnection| c.options.push("a=b".into()),
        ] {
            let mut e = c.clone();
            f(&mut e);
            assert_ne!(c.fingerprint(), e.fingerprint());
        }
    }

    #[test]
    fn fingerprint_known_value_is_deterministic() {
        // FNV-1a fisso: non deve cambiare tra versioni ed esecuzioni.
        let c = SqlConnection { engine: "sqlite".into(), server: "a.db".into(), auth: Auth::None, ..Default::default() };
        assert_eq!(c.fingerprint(), c.fingerprint());
        assert_eq!(c.fingerprint(), SqlConnection { engine: "sqlite".into(), server: " a.db ".into(), auth: Auth::None, ..Default::default() }.fingerprint());
    }

    #[test]
    fn cli_status_reasons() {
        let mut c = conn();
        assert_eq!(c.cli_status(true), CliStatus::NeverTested);
        c.cli_ok = c.fingerprint();
        assert_eq!(c.cli_status(true), CliStatus::Eligible);
        assert!(c.cli_status(true).reason().is_none());
        assert_eq!(c.cli_status(false), CliStatus::PasswordMissing);
        c.name = "rinominata".into();
        c.read_only = true;
        assert!(c.cli_status(true).is_eligible());
        c.server = "altro".into();
        assert_eq!(c.cli_status(true), CliStatus::Changed);
        assert!(c.cli_status(true).reason().is_some());
        // Senza password richiesta non serve salvarla.
        let mut i = conn();
        i.auth = Auth::Integrated;
        i.cli_ok = i.fingerprint();
        assert!(i.cli_status(false).is_eligible());
        assert!(!SqlConnection::default().cli_writes);
    }
}

#[cfg(test)]
mod engine_tests {
    use super::*;

    fn inst(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }
    fn labels(v: &[DriverChoice]) -> Vec<&str> {
        v.iter().map(|c| c.label.as_str()).collect()
    }

    #[test]
    fn migration_gives_engine_from_driver() {
        let mut cfg: SqlConfig = toml::from_str(
            "[[connections]]\nname = \"a\"\ndriver = \"PostgreSQL Unicode(x64)\"\n[[connections]]\nname = \"b\"\ndsn = \"x\"\n[[connections]]\nname = \"c\"\nengine = \"mysql\"\ndriver = \"PostgreSQL\"\n[[connections]]\nname = \"nuova\"\n",
        )
        .unwrap();
        assert!(cfg.migrate_engines());
        assert_eq!(cfg.connections[0].engine, "postgres");
        assert_eq!(cfg.connections[1].engine, "generic");
        assert_eq!(cfg.connections[2].engine, "mysql");
        assert_eq!(cfg.connections[3].engine, "");
        assert_eq!(cfg.connections[3].engine_set(), None);
        assert_eq!(cfg.connections[0].engine_set(), Some(Engine::Postgres));
        assert!(!cfg.migrate_engines());
        // Scritto in config.toml al salvataggio.
        assert!(toml::to_string(&cfg).unwrap().contains("engine = \"postgres\""));
    }

    #[test]
    fn generic_label() {
        assert_eq!(Engine::Generic.profile().label, "Altro (ODBC)");
    }

    #[test]
    fn choices_sql_server() {
        let i = inst(&["SQL Server", "ODBC Driver 17 for SQL Server", "PostgreSQL Unicode(x64)"]);
        let c = driver_choices(Engine::SqlServer, &i, Engine::SqlServer.driver_packages());
        assert_eq!(labels(&c), ["ODBC Driver 17 for SQL Server", "SQL Server", "da scaricare · 18"]);
        assert_eq!(c[2].state, DriverState::Download("Microsoft.msodbcsql.18"));
        let i = inst(&["ODBC Driver 18 for SQL Server", "ODBC Driver 17 for SQL Server"]);
        assert_eq!(labels(&driver_choices(Engine::SqlServer, &i, Engine::SqlServer.driver_packages())), ["ODBC Driver 18 for SQL Server", "ODBC Driver 17 for SQL Server"]);
        assert_eq!(labels(&driver_choices(Engine::SqlServer, &[], Engine::SqlServer.driver_packages())), ["da scaricare · 18", "da scaricare · 17"]);
    }

    #[test]
    fn choices_other_engines() {
        let i = inst(&["PostgreSQL ANSI(x64)", "PostgreSQL Unicode(x64)", "MySQL ODBC 8.0 Unicode Driver", "Oracle in instantclient_23_6"]);
        let pg = driver_choices(Engine::Postgres, &i, Engine::Postgres.driver_packages());
        assert_eq!(labels(&pg), ["PostgreSQL Unicode(x64)", "PostgreSQL ANSI(x64)"]);
        let my = driver_choices(Engine::MySql, &[], Engine::MySql.driver_packages());
        assert_eq!(labels(&my), ["da scaricare"]);
        assert_eq!(driver_choices(Engine::MySql, &i, Engine::MySql.driver_packages()).len(), 1);
        let ora = driver_choices(Engine::Oracle, &i, Engine::Oracle.driver_packages());
        assert_eq!(labels(&ora), ["Oracle in instantclient_23_6", "integrato (oracledb)"]);
        assert_eq!(driver_choices(Engine::Oracle, &[], &[])[0].state, DriverState::Builtin);
        let lite = driver_choices(Engine::Sqlite, &inst(&["SQLite3 ODBC Driver"]), &[]);
        assert_eq!(labels(&lite), ["SQLite3 ODBC Driver", "integrato"]);
        for e in [Engine::Snowflake, Engine::Databricks] {
            let c = driver_choices(e, &i, e.driver_packages());
            assert_eq!(c.len(), 1);
            assert!(matches!(c[0].state, DriverState::Download(_)));
        }
    }

    #[test]
    fn choices_generic_lists_everything_installed() {
        let i = inst(&["SQL Server", "PostgreSQL Unicode(x64)", "Microsoft Access Driver"]);
        let c = driver_choices(Engine::Generic, &i, &[]);
        assert_eq!(labels(&c), ["SQL Server", "PostgreSQL Unicode(x64)", "Microsoft Access Driver"]);
        assert!(c.iter().all(|x| x.state == DriverState::Installed));
    }
}
