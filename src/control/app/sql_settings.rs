//! Scheda «SQL» del pannello impostazioni: a sinistra le connessioni salvate per gruppo (più le
//! impostazioni generali di `[sql]` con i driver ODBC installati), a destra il modulo della voce
//! scelta (src/control/app/conn_editor.rs): prova, password, apertura nel terminale.
//!
//! Le connessioni sono in `config.toml` (src/entity/sql.rs) senza password: la password si
//! salva nella Gestione credenziali di Windows (`platform::secrets`), mai nel file.

use super::App;
use super::conn_editor::{self, ConnUi, Page, Sel};
use super::ssh_settings::colors;
use crate::boundary::cli::sql_mcp;
use crate::boundary::platform::secrets;
use crate::boundary::system::sql::{self as runner, DataSource, Versions};
use crate::boundary::ui::conn_list::{self, Row};
use crate::boundary::ui::icons::Icon;
use crate::boundary::ui::form::{BROWSE, Button, Field, Id, Item, Kind, Style, Tone, check_color, check_number, check_port, check_required, parse_color};
use crate::control::workspace::Program;
use crate::entity::i18n::{fill, tr};
use crate::control::input::Waker;
use crate::entity::sql::{Auth, CliStatus, DriverSource, DriverState, Engine, PROFILES, SqlConnection, driver_choices, join_options, password_attr, split_options, sqlite_file_title, valid_version};

/// Letture e comandi lenti della scheda, su thread.
#[path = "sql_settings_jobs.rs"]
mod jobs;

/// Stato della scheda.
#[derive(Default)]
pub(super) struct SqlUi {
    pub(super) ui: ConnUi,
    /// Driver ODBC installati, riletti quando si apre la scheda (o l'errore di `SQLDrivers`).
    drivers: Vec<String>,
    drivers_err: Option<String>,
    /// Driver, DSN e stato dell'MCP sono arrivati almeno una volta.
    loaded: bool,
    /// Lavori in corso su thread.
    jobs: jobs::Jobs,
    /// La connessione selezionata ha una password salvata (letta quando la si seleziona).
    has_password: bool,
    /// Collegamento con un DSN di Windows invece che con un driver (scelto nel modulo).
    dsn_mode: bool,
    /// Ultima prova di connessione: nome della connessione, tono ed esito da mostrare.
    test: Option<(String, Tone, String)>,
    /// È partita l'installazione di un driver: tornando nella finestra si rileggono i driver.
    installing: bool,
    /// Versione scelta nel campo «Versione da installare»: vuota = la più recente, altrimenti
    /// `pacchetto|versione`.
    version: String,
    /// Pacchetto winget scelto nel menu del driver («da scaricare»): chiede la versione e
    /// aspetta «Installa».
    dl_pkg: Option<&'static str>,
    /// DSN di Windows (utente e di sistema), riletti quando si apre la scheda.
    dsns: Vec<DataSource>,
    dsns_err: Option<String>,
    /// Impronta della connessione all'avvio della prova (nome, impronta): una prova riuscita la
    /// salva in `cli_ok`.
    test_fps: Vec<(String, String)>,
    /// Il server MCP «spritzer-sql» è registrato in Claude Code, Codex, Copilot (riletto quando si
    /// apre la scheda e dopo ogni registrazione o rimozione).
    mcp: [bool; 3],
}

// Campi del modulo di una connessione.
const F_NAME: Id = 1;
const F_GROUP: Id = 2;
const F_COLOR: Id = 3;
const F_READONLY: Id = 4;
const F_MODE: Id = 5;
const F_DRIVER: Id = 6;
const F_DSN: Id = 7;
const F_ENGINE: Id = 8;
const F_SERVER: Id = 9;
const F_PORT: Id = 10;
const F_DATABASE: Id = 11;
const F_SID: Id = 12;
const F_AUTH: Id = 13;
const F_USER: Id = 14;
const F_OPTIONS: Id = 15;
const F_CLI: Id = 16;
/// Versione del driver da installare (non è un dato della connessione: sta in `SqlUi`).
const F_VERSION: Id = 17;
/// «Consenti modifiche dalla CLI e da MCP».
const F_CLI_WRITES: Id = 18;
// Pulsanti.
const B_TEST: Id = 100;
const B_OPEN: Id = 101;
const B_SAVE_PWD: Id = 102;
const B_FORGET_PWD: Id = 103;
const B_DELETE: Id = 104;
const B_DUP: Id = 105;
/// «Installa» la versione scelta nel campo `F_VERSION`.
const B_VER_INSTALL: Id = 109;
/// «Installa il driver» del motore `INSTALLABLE[j]` nelle impostazioni generali: `B_INSTALL_ENGINE + j`.
const B_INSTALL_ENGINE: Id = 400;
/// Motori con un driver ODBC da installare (SQLite e Oracle sono incorporati).
const INSTALLABLE: [Engine; 5] = [Engine::SqlServer, Engine::Postgres, Engine::MySql, Engine::Snowflake, Engine::Databricks];
const C_TEST: Id = 110;
const C_STRING: Id = 111;
/// «Prova connessione» nella sezione «CLI e MCP».
const B_TEST_CLI: Id = 113;
/// Copia del comando `spritzer-sql`.
const C_SQLCLI: Id = 114;
/// Riga da copiare per registrare l'MCP a mano.
const C_MCP: Id = 115;
/// «Registra in <agente>» (`B_MCP_ADD + j`) e «Rimuovi» (`B_MCP_REMOVE + j`) nelle impostazioni
/// generali, con `j` indice in `sql_mcp::Agent::ALL`.
const B_MCP_ADD: Id = 500;
const B_MCP_REMOVE: Id = 510;
// Impostazioni generali.
const G_ROWS: Id = 200;
const G_TIMEOUT: Id = 201;
const G_CELL: Id = 202;
const G_CONFIRM: Id = 203;
const G_AUTOCOMMIT: Id = 204;
const G_BATCH: Id = 205;
const G_BATCH_PAUSE: Id = 206;
const G_BATCH_COMMIT: Id = 207;
/// «Nuova connessione con» il driver installato `j`: `B_DRIVER + j`.
const B_DRIVER: Id = 300;

/// Codice della voce «integrato» del menu del driver (driver vuoto: Oracle `oracledb`, SQLite).
const DRIVER_BUILTIN: &str = "builtin";
/// Prefisso del codice delle voci «da scaricare»: `w|id del pacchetto winget`.
const DRIVER_DOWNLOAD: &str = "w|";

/// Nome delle connessioni nuove.
const NEW_NAME: &str = "Nuova connessione";

/// SID di Oracle: niente spazi né caratteri che romperebbero il descrittore.
fn check_sid(v: &str) -> Option<&'static str> {
    if v.contains(['(', ')', '=', ';', '{', '}']) || v.trim().contains(char::is_whitespace) {
        Some("SID non valido: niente spazi né ( ) = ; { }")
    } else {
        None
    }
}

/// Numero di righe o caratteri: almeno 1.
fn check_positive(v: &str) -> Option<&'static str> {
    check_number(v).or_else(|| (v.trim().parse::<u32>().ok() == Some(0)).then_some("serve un numero maggiore di zero"))
}

/// Il codice di un `Auth` (come in `config.toml`).
fn auth_code(a: Auth) -> &'static str {
    match a {
        Auth::Password => "password",
        Auth::Integrated => "integrated",
        Auth::None => "none",
    }
}

impl App {
    /// Rilegge driver ODBC, DSN e registrazioni MCP su un thread (l'enumerazione ODBC può essere
    /// lenta): l'esito arriva con `Wake::Sql`.
    fn sql_read_system(&mut self) {
        let waker: Waker = self.win.waker();
        self.sql_ui.jobs.read(waker, || jobs::System {
            drivers: runner::drivers(),
            dsns: runner::data_sources(),
            mcp: sql_mcp::status(&sql_mcp::Paths::from_env()),
        });
    }

    fn sql_system_arrived(&mut self, data: jobs::System, mcp_fresh: bool) {
        let before = std::mem::take(&mut self.sql_ui.drivers);
        let was_loaded = std::mem::replace(&mut self.sql_ui.loaded, true);
        match data.drivers {
            Ok(d) => (self.sql_ui.drivers, self.sql_ui.drivers_err) = (d, None),
            Err(e) => (self.sql_ui.drivers, self.sql_ui.drivers_err) = (Vec::new(), Some(e)),
        }
        match data.dsns {
            Ok(d) => (self.sql_ui.dsns, self.sql_ui.dsns_err) = (d, None),
            Err(e) => (self.sql_ui.dsns, self.sql_ui.dsns_err) = (Vec::new(), Some(e)),
        }
        if mcp_fresh {
            self.sql_ui.mcp = data.mcp;
        }
        // Se un'installazione sostituisce una versione della stessa serie l'elenco non cambia:
        // `installing` resta acceso (rileggere i driver a ogni ritorno costa poco) fino a un
        // cambio dell'elenco o a quando si riapre la scheda.
        if !self.sql_ui.installing || !was_loaded || self.sql_ui.drivers == before {
            return;
        }
        self.sql_ui.installing = false;
        if self.sql_ui.dl_pkg.is_some()
            && let Some((_, c)) = self.sql_conn()
        {
            let engine = c.engine();
            let new = self.sql_ui.drivers.iter().find(|d| Engine::from_driver(d) == engine && !before.contains(d)).cloned();
            if let Some(d) = new.or_else(|| engine.best_driver(&self.sql_ui.drivers).cloned()) {
                self.sql_apply(F_DRIVER, &d);
                self.status_msg = fill("Driver «{}» installato e scelto per la connessione.", &[&d]);
            }
        }
    }

    /// Lavori della scheda finiti.
    fn sql_jobs_arrived(&mut self) {
        while let Some(done) = self.sql_ui.jobs.next() {
            match done {
                jobs::Arrived::System { data, mcp_fresh, again } => {
                    self.sql_system_arrived(data, mcp_fresh);
                    if again {
                        self.sql_read_system();
                    }
                }
                jobs::Arrived::Mcp { line, status } => {
                    self.status_msg = line;
                    self.sql_ui.mcp = status;
                }
            }
        }
    }

    /// Installa il driver ODBC di `engine` con winget, in una console a parte. `pick`: vuoto = la
    /// più recente, altrimenti `pacchetto|versione` (campo `F_VERSION`).
    fn sql_install_driver(&mut self, engine: Engine, pkg: Option<&'static str>, pick: &str) {
        let Some((src, version)) = resolve_pick(engine, pkg, pick) else {
            self.status_msg = tr("Versione del driver non valida.").into();
            return;
        };
        let label = engine.profile().label;
        match runner::install_driver(src, version.as_deref()) {
            Ok(()) => {
                self.sql_ui.installing = true;
                self.status_msg = fill("Installazione del driver di {} in una finestra a parte: al termine torna qui.", &[label]);
            }
            Err(e) => self.status_msg = fill("Installazione del driver non avviata: {}", &[&e]),
        }
    }

    /// La finestra torna attiva: dopo un'installazione si rileggono i driver e, se la connessione
    /// selezionata non ne ha uno adatto, prende quello appena installato.
    pub(super) fn sql_focus_back(&mut self) {
        if self.sql_ui.installing {
            self.sql_read_system();
        }
    }

    /// La scheda «SQL» diventa visibile: rilegge i driver installati.
    pub(super) fn sql_page_opened(&mut self) {
        self.sql_ui.installing = false;
        self.sql_read_system();
        let n = self.config.sql.connections.len();
        let keep = match self.sql_ui.ui.sel() {
            Sel::Conn(i) => i < n,
            Sel::Other(_) => false,
            Sel::General => self.sql_ui.ui.opened || n == 0,
        };
        self.sql_ui.ui.opened = true;
        let sel = if keep { self.sql_ui.ui.sel() } else if n > 0 { Sel::Conn(0) } else { Sel::General };
        self.conn_select(Page::Sql, sel);
        self.sql_ui.ui.in_form = false;
    }

    fn sql_conn(&self) -> Option<(usize, &SqlConnection)> {
        match self.sql_ui.ui.sel() {
            Sel::Conn(i) => self.config.sql.connections.get(i).map(|c| (i, c)),
            _ => None,
        }
    }

    /// Selezione cambiata: password salvata e modo di collegamento della connessione.
    pub(super) fn sql_selected(&mut self) {
        let (has, dsn) = match self.sql_conn() {
            Some((_, c)) => (secrets::get(&runner::secret_key(&c.name)).is_some(), c.driver.trim().is_empty() && !c.dsn.trim().is_empty()),
            None => (false, false),
        };
        self.sql_ui.has_password = has;
        self.sql_ui.dsn_mode = dsn;
        (self.sql_ui.version, self.sql_ui.dl_pkg) = (String::new(), None);
        self.sql_want_versions();
    }

    /// La scelta della versione è visibile: nel menu del driver è stata scelta una voce «da scaricare».
    fn sql_versions_shown(&self) -> bool {
        !self.sql_ui.dsn_mode && self.sql_ui.drivers_err.is_none() && self.sql_ui.dl_pkg.is_some()
    }

    /// Se la scelta della versione è visibile, avvia la lettura delle versioni (una volta sola
    /// per pacchetto; mai all'avvio dell'app, solo quando servono).
    fn sql_want_versions(&self) {
        if self.sql_versions_shown()
            && let Some(p) = self.sql_ui.dl_pkg
        {
            runner::request_driver_versions(p);
        }
    }

    /// Righe dell'elenco, filtrate dalla ricerca.
    pub(super) fn sql_rows(&self) -> Vec<Row> {
        let s = &self.config.sql;
        let q = self.sql_ui.ui.list.search.text.clone();
        let mut v = Vec::new();
        // Senza connessioni la colonna mostra la schermata vuota (src/control/app/conn_editor.rs).
        if s.connections.is_empty() && q.trim().is_empty() {
            return v;
        }
        if conn_list::matches(&q, &[tr("Impostazioni generali"), "odbc driver"]) {
            v.push(conn_editor::general_row(tr("limiti, timeout, driver ODBC")));
        }
        for (g, idx) in s.groups() {
            let items: Vec<Row> = idx
                .into_iter()
                .map(|i| (i, &s.connections[i]))
                .filter(|(_, c)| conn_list::matches(&q, &[&c.name, &c.summary(), &c.group, &c.driver, &c.dsn, c.profile().label]))
                .map(|(i, c)| {
                    let mut sub = c.summary();
                    if sub.is_empty() {
                        sub = c.profile().label.to_string();
                    }
                    if c.read_only {
                        sub = fill("{} · sola lettura", &[&sub]);
                    }
                    Row::Item { key: Sel::Conn(i).key(), label: c.name.clone(), sub, swatch: parse_color(&c.color), icon: "", badge: Some(Icon::Sql(c.engine())) }
                })
                .collect();
            if !items.is_empty() {
                v.push(conn_editor::group_header(&g));
                v.extend(items);
            }
        }
        v
    }

    /// Modulo della voce selezionata.
    pub(super) fn sql_items(&self) -> Vec<Item> {
        match self.sql_ui.ui.sel() {
            Sel::Conn(_) => self.sql_conn_items(),
            _ => self.sql_general_items(),
        }
    }

    fn sql_general_items(&self) -> Vec<Item> {
        let s = &self.config.sql;
        let mut v = vec![
            Item::Title { text: tr("Impostazioni SQL").to_string(), sub: tr("Valgono per tutte le connessioni SQL").to_string(), swatch: None },
            Item::Section("Risultati".into()),
            Item::Field(Field::text(G_ROWS, "Righe lette al massimo", &s.row_limit.to_string()).help(tr("per ogni risultato; le altre si possono rileggere")).check(check_positive)),
            Item::Field(
                Field::text(G_TIMEOUT, "Timeout delle query (s)", &if s.timeout == 0 { String::new() } else { s.timeout.to_string() })
                    .placeholder(tr("nessuno"))
                    .help(tr("secondi prima di interrompere una query; vuoto o 0 = nessun limite"))
                    .check(|v| if v.trim().is_empty() { None } else { check_number(v) }),
            ),
            Item::Field(Field::text(G_CELL, "Caratteri al massimo per cella", &s.max_cell.to_string()).help(tr("almeno 16; il resto della cella si taglia")).check(check_positive)),
            Item::Field(Field::toggle(G_CONFIRM, "Conferma le modifiche", s.confirm_writes).help(tr("sulle connessioni in sola lettura chiede conferma prima di INSERT, UPDATE, DELETE…"))),
            Item::Section("Transazioni e blocchi".into()),
            Item::Field(Field::toggle(G_AUTOCOMMIT, "Autocommit", s.autocommit).help(tr("ogni istruzione viene confermata subito; spento = le modifiche restano in transazione finché non si preme Commit nella barra SQL"))),
            Item::Field(
                Field::text(G_BATCH, "Istruzioni per blocco", &s.batch_size.to_string())
                    .help(tr("negli script: 0 = tutte insieme; un blocco per volta con avanzamento e pausa"))
                    .check(|v| if v.trim().is_empty() { None } else { check_number(v) }),
            ),
            Item::Field(
                Field::text(G_BATCH_PAUSE, "Pausa fra i blocchi (ms)", &s.batch_pause_ms.to_string())
                    .help(tr("millisecondi di attesa fra un blocco e l'altro; 0 = nessuna"))
                    .check(|v| if v.trim().is_empty() { None } else { check_number(v) }),
            ),
            Item::Field(Field::toggle(G_BATCH_COMMIT, "Conferma ogni blocco", s.batch_commit).help(tr("in modalità Commit: conferma la transazione a fine blocco e la annulla se un'istruzione fallisce"))),
            Item::Section("Driver ODBC installati (64 bit)".into()),
        ];
        match &self.sql_ui.drivers_err {
            _ if !self.sql_ui.loaded => v.push(Item::Note { text: tr("Lettura dei driver ODBC…").to_string(), tone: Tone::Busy, copy: None }),
            Some(e) => v.push(Item::Note { text: fill("Driver ODBC: {}", &[e]), tone: Tone::Err, copy: Some(C_TEST) }),
            None if self.sql_ui.drivers.is_empty() => {
                v.push(Item::Note { text: tr("Nessun driver ODBC installato: installa il driver a 64 bit del tuo database.").to_string(), tone: Tone::Muted, copy: None })
            }
            None => {
                v.push(Item::Note { text: tr("Nuova connessione con uno dei driver installati:").to_string(), tone: Tone::Muted, copy: None });
                v.push(Item::Buttons(self.sql_ui.drivers.iter().enumerate().map(|(j, d)| Button::new(B_DRIVER + j as Id, d, Style::Normal)).collect()));
            }
        }
        if self.sql_ui.loaded && self.sql_ui.drivers_err.is_none() {
            let missing: Vec<Button> = INSTALLABLE
                .iter()
                .enumerate()
                .filter(|(_, e)| e.best_driver(&self.sql_ui.drivers).is_none())
                .map(|(j, e)| Button::new(B_INSTALL_ENGINE + j as Id, e.profile().label, Style::Normal))
                .collect();
            if !missing.is_empty() {
                v.push(Item::Note { text: tr("Installa il driver ODBC di un motore (winget):").to_string(), tone: Tone::Muted, copy: None });
                v.push(Item::Buttons(missing));
            }
        }
        v.push(Item::Note { text: tr("Le password non vanno in config.toml: stanno nella Gestione credenziali di Windows").to_string(), tone: Tone::Muted, copy: None });
        v.push(Item::Section("MCP spritzer-sql".into()));
        v.push(Item::Note { text: tr("Server MCP che fa interrogare agli agenti le connessioni provate (idonee alla CLI), anche con Spritzer chiuso. Punta a spritzer-sql.exe accanto a spritzer.exe.").to_string(), tone: Tone::Muted, copy: None });
        for (j, a) in sql_mcp::Agent::ALL.iter().enumerate() {
            let on = self.sql_ui.mcp[j];
            let busy = self.sql_ui.jobs.mcp_busy();
            let (state, tone) = match busy {
                Some((b, add)) if b == *a => (if add { "registrazione in corso…" } else { "rimozione in corso…" }, Tone::Busy),
                _ if !self.sql_ui.loaded => ("lettura in corso…", Tone::Busy),
                _ if on => ("registrato", Tone::Ok),
                _ => ("non registrato", Tone::Muted),
            };
            v.push(Item::Note { text: fill("{}: {}", &[a.label(), tr(state)]), tone, copy: None });
            v.push(Item::Buttons(vec![
                Button::new(B_MCP_ADD + j as Id, &fill("Registra in {}", &[a.label()]), Style::Normal).enabled(busy.is_none()),
                Button::new(B_MCP_REMOVE + j as Id, "Rimuovi", Style::Normal).enabled(on && busy.is_none()),
            ]));
        }
        let exe = sql_mcp::exe_path().display().to_string();
        v.push(Item::Preview { label: tr("Per registrarlo a mano in Claude Code").to_string(), text: sql_mcp::manual_command(sql_mcp::Agent::Claude, &exe), copy: C_MCP });
        v.extend(self.transfer_items(Page::Sql));
        v
    }

    fn sql_conn_items(&self) -> Vec<Item> {
        let Some((_, c)) = self.sql_conn() else { return Vec::new() };
        let p = c.profile();
        let engine = c.engine();
        let name = c.name.trim();
        let swatch = parse_color(&c.color);
        let mut sub = c.summary();
        sub = if sub.is_empty() { p.label.to_string() } else { format!("{} · {sub}", p.label) };
        let cs = c.connection_string();
        let mut v = vec![
            Item::Title { text: c.name.clone(), sub, swatch },
            Item::Buttons(vec![
                Button::new(B_TEST, "Prova connessione", Style::Primary).enabled(!cs.is_empty()),
                Button::new(B_OPEN, "Apri nel terminale", Style::Normal).enabled(!name.is_empty()),
                Button::new(B_DUP, "Duplica", Style::Normal),
                Button::new(super::conn_transfer::B_EXPORT_ONE, "Esporta…", Style::Normal),
                Button::new(B_DELETE, "Elimina", Style::Danger),
            ]),
        ];
        v.push(Item::Preview { label: tr("Comando spritzer-sql").to_string(), text: runner::spritzer_cli_command(name), copy: C_SQLCLI });
        if let Some((_, tone, text)) = self.sql_ui.test.as_ref().filter(|(n, _, _)| n == name) {
            v.push(Item::Note { text: text.clone(), tone: *tone, copy: (*tone == Tone::Err).then_some(C_TEST) });
        }
        // Generale.
        v.push(Item::Section("Generale".into()));
        v.push(Item::Field(Field::text(F_NAME, "Nome", &c.name).placeholder(tr("es. produzione")).help(tr("nome nella barra SQL, nei menu e nel launcher")).check(check_required)));
        v.push(Item::Field(conn_editor::group_field(F_GROUP, &c.group)));
        v.push(Item::Field(
            Field::text(F_COLOR, "Colore", c.color.trim()).placeholder(tr("nessuno")).help(tr("#rrggbb, es. #c0392b per la produzione")).check(check_color).swatch(swatch),
        ));
        v.push(Item::Field(Field::toggle(F_READONLY, "Sola lettura", c.read_only).help(tr("chiede conferma prima delle istruzioni che modificano"))));
        // Server: collegamento, motore, driver (o DSN) e parametri.
        v.push(Item::Section("Server".into()));
        let dsn = self.sql_ui.dsn_mode;
        v.push(Item::Field(
            Field::new(F_MODE, "Collegamento", Kind::Choice, if dsn { "dsn" } else { "driver" }).display(tr(if dsn { "DSN di Windows" } else { "Driver ODBC" })),
        ));
        let set = c.engine_set();
        let mut engine_field = Field::new(F_ENGINE, "Motore", Kind::Choice, set.map_or("", |e| e.profile().id))
            .placeholder(tr("scegli il motore"))
            .help(tr("decide dialetto e porta predefinita; il driver si sceglie dopo"))
            .warn(driver_mismatch(dsn, &c.driver, engine));
        if let Some(e) = set {
            engine_field = engine_field.display(e.profile().label);
        }
        v.push(Item::Field(engine_field));
        if dsn {
            let all = &self.sql_ui.dsns;
            let name = c.dsn.trim();
            let warn = match &self.sql_ui.dsns_err {
                Some(e) => Some(fill("DSN di Windows: {}", &[e])),
                None if self.sql_ui.loaded && !name.is_empty() && !all.iter().any(|d| d.name.eq_ignore_ascii_case(name)) => Some(tr("DSN non trovato su questo PC").to_string()),
                None => None,
            };
            v.push(Item::Field(
                Field::new(F_DSN, "DSN", Kind::Combo, name)
                    .placeholder(tr("nome dell'origine dati"))
                    .help(tr("configurata in «Origini dati ODBC (64 bit)» di Windows; ▾ elenca quelle del motore"))
                    .warn(warn),
            ));
        } else if set.is_none() {
            v.push(Item::Note { text: tr("Scegli il motore: il menu del driver mostra quelli adatti.").to_string(), tone: Tone::Muted, copy: None });
        } else {
            let d = c.driver.trim();
            let builtin = d.is_empty() && matches!(engine, Engine::Oracle | Engine::Sqlite);
            let missing = !d.is_empty() && self.sql_ui.loaded && self.sql_ui.drivers_err.is_none() && !self.sql_ui.drivers.iter().any(|i| i.eq_ignore_ascii_case(d));
            let warn = if self.sql_ui.dl_pkg.is_some() {
                None
            } else if missing {
                Some(tr("driver non più installato su questo PC: sceglierne un altro").to_string())
            } else if d.is_empty() && !builtin {
                Some(tr("serve un driver (o scegli il collegamento con un DSN)").to_string())
            } else if engine == Engine::Oracle && !d.is_empty() && Engine::from_driver(d) != Engine::Oracle {
                Some(fill("«{}» non è un driver Oracle: si usa quello integrato", &[d]))
            } else {
                None
            };
            let (code, display) = match self.sql_ui.dl_pkg {
                Some(pkg) => (format!("{DRIVER_DOWNLOAD}{pkg}"), self.sql_choices(F_DRIVER).into_iter().find(|(_, c)| *c == format!("{DRIVER_DOWNLOAD}{pkg}")).map(|(l, _)| l)),
                None if builtin => (DRIVER_BUILTIN.to_string(), self.sql_choices(F_DRIVER).into_iter().find(|(_, c)| c == DRIVER_BUILTIN).map(|(l, _)| l)),
                None => (d.to_string(), None),
            };
            let mut f = Field::new(F_DRIVER, "Driver", Kind::Choice, &code).placeholder(tr("scegli un driver con ▾")).help(tr("installati, integrato o da scaricare con winget")).warn(warn);
            if let Some(l) = display {
                f = f.display(l);
            }
            v.push(Item::Field(f));
            if self.sql_versions_shown() {
                v.extend(version_items(engine, self.sql_ui.dl_pkg, &self.sql_ui.version));
            }
        }
        let opt_dsn = |ph: &'static str| if dsn { tr("dal DSN").to_string() } else { tr(ph).to_string() };
        if engine == Engine::Sqlite {
            v.push(Item::Field(
                Field::new(F_SERVER, "File del database", Kind::Path { drop: false }, c.server.trim())
                    .placeholder(opt_dsn("C:\\dati\\app.db"))
                    .warn((!dsn && c.server.trim().is_empty()).then(|| tr("serve il file del database").to_string())),
            ));
        } else {
            let (label, ph, help) = match engine {
                Engine::Snowflake => ("Account", "es. xy12345.west-europe.azure", "account Snowflake (si aggiunge .snowflakecomputing.com)"),
                Engine::Databricks => ("Host", "es. adb-123.azuredatabricks.net", "host del workspace Databricks"),
                _ => ("Server", "es. db.example.com", "nome o indirizzo IP del server"),
            };
            v.push(Item::Field(
                Field::text(F_SERVER, label, c.server.trim())
                    .placeholder(opt_dsn(ph))
                    .help(tr(help))
                    .warn((!dsn && c.server.trim().is_empty()).then(|| tr("serve il server").to_string())),
            ));
            let port_ph = if dsn {
                tr("dal DSN").to_string()
            } else if p.default_port != 0 {
                fill("{} (predefinita)", &[&p.default_port.to_string()])
            } else {
                tr("predefinita del driver").to_string()
            };
            v.push(Item::Field(Field::text(F_PORT, "Porta", &if c.port == 0 { String::new() } else { c.port.to_string() }).placeholder(port_ph).check(check_port)));
            let (label, ph) = match engine {
                Engine::Oracle => ("Servizio", if c.sid.trim().is_empty() { "es. ORCLPDB1" } else { "non usato: c'è il SID" }),
                Engine::Databricks => ("Schema", "predefinito"),
                _ => ("Database", "predefinito dell'utente"),
            };
            v.push(Item::Field(Field::text(F_DATABASE, label, c.database.trim()).placeholder(opt_dsn(ph))));
            if engine == Engine::Oracle {
                v.push(Item::Field(Field::text(F_SID, "SID", c.sid.trim()).placeholder(tr("nessuno: si usa il servizio")).help(tr("solo per le istanze senza nome del servizio, es. ORCL")).check(check_sid)));
            }
        }
        // Autenticazione.
        v.push(Item::Section("Autenticazione".into()));
        v.push(Item::Field(Field::new(F_AUTH, "Autenticazione", Kind::Choice, auth_code(c.auth)).display(tr(c.auth.label())).help(tr(match c.auth {
            Auth::Password => "utente e password (la password si chiede o sta nella Gestione credenziali)",
            Auth::Integrated => "accesso di Windows, Active Directory o SSO del driver",
            Auth::None => "nessuna credenziale (SQLite, DSN che le contiene già)",
        }))));
        if c.auth == Auth::Password || (c.auth == Auth::Integrated && engine == Engine::Snowflake) {
            v.push(Item::Field(Field::text(F_USER, "Utente", c.user.trim()).placeholder(tr("nessuno"))));
        }
        if c.auth == Auth::Password {
            let (text, tone) = if self.sql_ui.has_password {
                (tr("Password salvata nella Gestione credenziali di Windows."), Tone::Ok)
            } else {
                (tr("Password non salvata: viene chiesta quando ti connetti."), Tone::Muted)
            };
            v.push(Item::Note { text: text.to_string(), tone, copy: None });
            v.push(Item::Buttons(vec![
                Button::new(B_SAVE_PWD, if self.sql_ui.has_password { "Cambia password…" } else { "Salva password…" }, Style::Normal).enabled(!name.is_empty()),
                Button::new(B_FORGET_PWD, "Dimentica password", Style::Normal).enabled(self.sql_ui.has_password),
            ]));
        }
        // Avanzate.
        v.push(Item::Section("Avanzate".into()));
        v.push(Item::Field(
            Field::text(F_OPTIONS, "Opzioni", &join_options(&c.options)).placeholder(tr("nessuna")).help(tr("attributi chiave=valore separati da ; es. Encrypt=yes; sslmode=require")),
        ));
        v.push(Item::Field(
            Field::text(F_CLI, "Riga di comando", c.cli.trim())
                .placeholder(tr("spritzer-sql (predefinito)"))
                .help(tr("per «Apri nel terminale»: vuoto = comando spritzer-sql della connessione; se compilato lo sostituisce")),
        ));
        // CLI e MCP.
        v.push(Item::Section("CLI e MCP".into()));
        let status = c.cli_status(self.sql_ui.has_password);
        match status.reason() {
            None => v.push(Item::Note { text: tr("Idonea alla CLI").to_string(), tone: Tone::Ok, copy: None }),
            Some(reason) => {
                v.push(Item::Note { text: fill("Non idonea: {}", &[tr(reason)]), tone: Tone::Muted, copy: None });
                if status != CliStatus::PasswordMissing {
                    v.push(Item::Buttons(vec![Button::new(B_TEST_CLI, "Prova connessione", Style::Normal).enabled(!cs.is_empty())]));
                }
            }
        }
        v.push(Item::Field(
            Field::toggle(F_CLI_WRITES, "Consenti modifiche dalla CLI e da MCP", c.cli_writes).help(tr("spento: dalla CLI e da MCP solo istruzioni di lettura; la prova riuscita rende la connessione idonea")),
        ));
        // Anteprima della stringa di connessione (il comando spritzer-sql è in evidenza sopra).
        v.push(Item::Preview {
            label: tr("Stringa di connessione (senza password)").to_string(),
            text: if cs.is_empty() { tr("(scegli un driver o un DSN)").to_string() } else { cs },
            copy: C_STRING,
        });
        v
    }

    pub(super) fn sql_validate(&self, id: Id, v: &str) -> Result<(), String> {
        if id == F_NAME
            && let Some((i, _)) = self.sql_conn()
            && self.config.sql.unique_name(v.trim(), Some(i)) != v.trim()
        {
            return Err(conn_editor::name_taken(v));
        }
        Ok(())
    }

    /// Valore confermato nel modulo.
    pub(super) fn sql_apply(&mut self, id: Id, v: &str) {
        let v = v.trim().to_string();
        let num = v.parse::<u32>().unwrap_or(0);
        match id {
            F_VERSION => {
                self.sql_ui.version = v;
                self.invalidate();
                return;
            }
            G_ROWS => self.config.sql.row_limit = num.max(1),
            G_TIMEOUT => self.config.sql.timeout = num,
            G_CELL => self.config.sql.max_cell = num.max(16),
            G_CONFIRM => self.config.sql.confirm_writes = v == "1",
            G_AUTOCOMMIT => self.config.sql.autocommit = v == "1",
            G_BATCH => self.config.sql.batch_size = num,
            G_BATCH_PAUSE => self.config.sql.batch_pause_ms = num,
            G_BATCH_COMMIT => self.config.sql.batch_commit = v == "1",
            _ => {
                let Some((i, _)) = self.sql_conn() else { return };
                match id {
                    F_NAME => {
                        if v.is_empty() || self.config.sql.unique_name(&v, Some(i)) != v {
                            return;
                        }
                        let old = std::mem::replace(&mut self.config.sql.connections[i].name, v.clone());
                        self.sql_renamed(&old, &v);
                    }
                    F_MODE => {
                        let dsn = v == "dsn";
                        self.sql_ui.dsn_mode = dsn;
                        self.sql_ui.dl_pkg = None;
                        let c = &mut self.config.sql.connections[i];
                        if dsn {
                            c.driver.clear();
                        } else {
                            c.dsn.clear();
                        }
                    }
                    F_DRIVER if v.starts_with(DRIVER_DOWNLOAD) => {
                        // Voce «da scaricare»: si sceglie la versione e poi «Installa».
                        let engine = self.config.sql.connections[i].engine();
                        self.sql_ui.dl_pkg = engine.driver_packages().iter().find(|p| p.id == &v[DRIVER_DOWNLOAD.len()..]).map(|p| p.id);
                        self.sql_ui.version.clear();
                        self.sql_want_versions();
                        self.invalidate();
                        return;
                    }
                    _ => {
                        let c = &mut self.config.sql.connections[i];
                        match id {
                            F_GROUP => c.group = v,
                            F_COLOR => c.color = v,
                            F_READONLY => c.read_only = v == "1",
                            F_DRIVER => {
                                self.sql_ui.dl_pkg = None;
                                // Driver nuovo: le opzioni proposte dal profilo se non ce n'erano.
                                c.driver = if v == DRIVER_BUILTIN { String::new() } else { v };
                                if c.options.is_empty() {
                                    c.options = c.profile().suggested.iter().map(|s| s.to_string()).collect();
                                }
                            }
                            F_DSN => c.dsn = v,
                            F_ENGINE => {
                                let old: Vec<String> = c.profile().suggested.iter().map(|s| s.to_string()).collect();
                                c.engine = v;
                                // Un driver che non è del nuovo motore si svuota (con «Altro (ODBC)» va bene ogni driver).
                                if c.engine() != Engine::Generic && Engine::from_driver(&c.driver) != c.engine() {
                                    c.driver.clear();
                                }
                                self.sql_ui.dl_pkg = None;
                                self.sql_ui.version.clear();
                                // Le opzioni suggerite dal motore di prima passano a quelle del nuovo.
                                if c.options.is_empty() || c.options == old {
                                    c.options = c.profile().suggested.iter().map(|s| s.to_string()).collect();
                                }
                                if c.engine() == Engine::Sqlite && c.auth == Auth::Password && c.user.trim().is_empty() {
                                    c.auth = Auth::None;
                                }
                            }
                            F_SERVER => c.server = v,
                            F_PORT => c.port = v.parse().unwrap_or(0),
                            F_DATABASE => c.database = v,
                            F_SID => c.sid = v,
                            F_AUTH => c.auth = Auth::ALL.into_iter().find(|&a| auth_code(a) == v).unwrap_or_default(),
                            F_USER => c.user = v,
                            F_OPTIONS => c.options = split_options(&v),
                            F_CLI => c.cli = v,
                            F_CLI_WRITES => c.cli_writes = v == "1",
                            _ => return,
                        }
                    }
                }
            }
        }
        self.sql_save();
        // Motore cambiato: una versione scelta per il driver di prima non vale più.
        if self.sql_conn().is_some_and(|(_, c)| resolve_pick(c.engine(), self.sql_ui.dl_pkg, &self.sql_ui.version).is_none()) {
            self.sql_ui.version.clear();
        }
        self.sql_want_versions();
    }

    /// Voci dei campi con ▾.
    pub(super) fn sql_choices(&self, id: Id) -> Vec<(String, String)> {
        match id {
            F_GROUP => conn_editor::group_choices(self.config.sql.group_names()),
            F_MODE => vec![(tr("Driver ODBC").to_string(), "driver".to_string()), (tr("DSN di Windows").to_string(), "dsn".to_string())],
            F_DRIVER => {
                let engine = self.sql_conn().map_or(Engine::Generic, |(_, c)| c.engine());
                driver_choices(engine, &self.sql_ui.drivers, engine.driver_packages())
                    .into_iter()
                    .map(|d| match d.state {
                        DriverState::Installed => (d.label, d.driver),
                        DriverState::Builtin => (tr(if engine == Engine::Oracle { "integrato (oracledb)" } else { "integrato" }).to_string(), DRIVER_BUILTIN.to_string()),
                        DriverState::Download(id) => {
                            let series = engine.driver_packages().iter().find(|p| p.id == id).map_or("", |p| p.series);
                            let label = if series.is_empty() { tr("da scaricare").to_string() } else { fill("da scaricare · {}", &[series]) };
                            (label, format!("{DRIVER_DOWNLOAD}{id}"))
                        }
                    })
                    .collect()
            }
            F_DSN => {
                let engine = self.sql_conn().map(|(_, c)| c.engine());
                let set = self.sql_conn().is_some_and(|(_, c)| c.engine_set().is_some());
                self.sql_ui
                    .dsns
                    .iter()
                    .filter(|d| !set || engine == Some(Engine::Generic) || Some(Engine::from_driver(&d.driver)) == engine)
                    .map(|d| (fill("{} · {}", &[&d.name, tr(if d.system { "di sistema" } else { "utente" })]), d.name.clone()))
                    .collect()
            }
            F_VERSION => self.sql_conn().map(|_| version_choices(self.sql_ui.dl_pkg)).unwrap_or_default(),
            F_ENGINE => PROFILES.iter().map(|p| (tr(p.label).to_string(), p.id.to_string())).collect(),
            F_AUTH => Auth::ALL.iter().map(|&a| (tr(a.label()).to_string(), auth_code(a).to_string())).collect(),
            _ => Vec::new(),
        }
    }

    /// Pulsanti del modulo (anche «Sfoglia…»).
    pub(super) fn sql_button(&mut self, id: Id) {
        match id {
            B_TEST | B_TEST_CLI => self.sql_test(),
            B_OPEN => {
                let Some(name) = self.sql_conn().map(|(_, c)| c.name.trim().to_string()).filter(|n| !n.is_empty()) else { return };
                self.conn_leave();
                self.settings = None;
                self.new_shell(Program::Sql(name));
            }
            B_SAVE_PWD => self.sql_save_password(),
            B_FORGET_PWD => {
                let Some(name) = self.sql_conn().map(|(_, c)| c.name.clone()) else { return };
                secrets::delete(&runner::secret_key(&name));
                self.sql_ui.has_password = false;
                self.status_msg = fill("Password di «{}» dimenticata.", &[&name]);
            }
            B_DUP => self.sql_duplicate(),
            B_VER_INSTALL => {
                if let Some(e) = self.sql_conn().map(|(_, c)| c.engine()) {
                    let pick = self.sql_ui.version.clone();
                    self.sql_install_driver(e, self.sql_ui.dl_pkg, &pick);
                }
            }
            _ if (B_INSTALL_ENGINE..B_INSTALL_ENGINE + INSTALLABLE.len() as Id).contains(&id) => {
                self.sql_install_driver(INSTALLABLE[(id - B_INSTALL_ENGINE) as usize], None, "");
            }
            _ if (B_MCP_ADD..B_MCP_ADD + 3).contains(&id) => self.sql_mcp_register(sql_mcp::Agent::ALL[(id - B_MCP_ADD) as usize]),
            _ if (B_MCP_REMOVE..B_MCP_REMOVE + 3).contains(&id) => self.sql_mcp_remove(sql_mcp::Agent::ALL[(id - B_MCP_REMOVE) as usize]),
            B_DELETE => {
                if let Some((i, _)) = self.sql_conn() {
                    self.sql_delete(i);
                }
            }
            _ if id == F_SERVER + BROWSE => {
                let start = self.sql_conn().map(|(_, c)| c.server.clone()).unwrap_or_default();
                if let Some(p) = self.win.pick_file("File del database SQLite", &start) {
                    self.sql_apply(F_SERVER, &p);
                }
            }
            _ if id >= B_DRIVER => {
                let d = self.sql_ui.drivers.get((id - B_DRIVER) as usize).cloned();
                if d.is_some() {
                    self.sql_add(d);
                }
            }
            _ => {}
        }
        self.invalidate();
    }

    /// «Registra in <agente>»: l'MCP punta a `spritzer-sql.exe` accanto all'eseguibile.
    fn sql_mcp_register(&mut self, agent: sql_mcp::Agent) {
        let exe = sql_mcp::exe_path();
        if !exe.is_file() {
            self.status_msg = fill("spritzer-sql.exe non trovato accanto a spritzer.exe ({}): niente da registrare.", &[&exe.display().to_string()]);
            return;
        }
        let exe = exe.display().to_string();
        self.sql_mcp_start(agent, true, move |paths| sql_mcp::register(agent, paths, &exe, &sql_mcp::run_claude));
    }

    /// «Rimuovi»: toglie l'MCP dall'agente.
    fn sql_mcp_remove(&mut self, agent: sql_mcp::Agent) {
        self.sql_mcp_start(agent, false, move |paths| sql_mcp::unregister(agent, paths, &sql_mcp::run_claude));
    }

    /// Registrazione o rimozione su un thread (`claude mcp` può metterci secondi): una alla volta.
    fn sql_mcp_start(&mut self, agent: sql_mcp::Agent, add: bool, run: impl FnOnce(&sql_mcp::Paths) -> Result<String, String> + Send + 'static) {
        let waker: Waker = self.win.waker();
        let started = self.sql_ui.jobs.mcp(waker, agent, add, move || {
            let paths = sql_mcp::Paths::from_env();
            let line = match run(&paths) {
                Ok(line) | Err(line) => line,
            };
            (line, sql_mcp::status(&paths))
        });
        if started {
            let state = tr(if add { "registrazione in corso…" } else { "rimozione in corso…" });
            self.status_msg = fill("{}: {}", &[agent.label(), state]);
        }
    }

    /// «Nuova» (o un driver installato): connessione con il driver indicato o il primo, nel
    /// gruppo della voce selezionata, col nome in modifica.
    pub(super) fn sql_add(&mut self, driver: Option<String>) {
        let group = self.sql_conn().map(|(_, c)| c.group.clone()).unwrap_or_default();
        let mut c = SqlConnection { name: self.config.sql.unique_name(tr(NEW_NAME), None), group, ..Default::default() };
        // Senza un driver la connessione parte senza motore: il modulo chiede di sceglierlo.
        if let Some(d) = driver {
            c.engine = Engine::from_driver(&d).profile().id.to_string();
            c.driver = d;
            c.options = c.profile().suggested.iter().map(|s| s.to_string()).collect();
            if c.engine() == Engine::Sqlite {
                c.auth = Auth::None;
            }
        }
        self.config.sql.connections.push(c);
        self.sql_save();
        self.conn_edit_new(Page::Sql, self.config.sql.connections.len() - 1);
    }

    /// Sceglie un file SQLite e crea la connessione incorporata che lo apre.
    pub(super) fn sql_open_sqlite_file(&mut self) {
        let start = self.sql_conn().map(|(_, c)| c.server.clone()).unwrap_or_default();
        let Some(path) = self.win.pick_file("File del database SQLite", &start) else { return };
        let name = self.config.sql.unique_name(&sqlite_file_title(&path), None);
        self.config.sql.connections.push(SqlConnection::for_sqlite_file(&name, &path));
        self.sql_save();
        self.conn_edit_new(Page::Sql, self.config.sql.connections.len() - 1);
    }

    /// «Duplica»: copia della connessione (la password salvata non si copia).
    pub(super) fn sql_duplicate(&mut self) {
        let Some((_, c)) = self.sql_conn() else { return };
        let mut c = c.clone();
        c.name = self.config.sql.unique_name(&fill("{} (copia)", &[c.name.trim()]), None);
        self.config.sql.connections.push(c);
        self.sql_save();
        self.conn_edit_new(Page::Sql, self.config.sql.connections.len() - 1);
    }

    pub(super) fn sql_duplicate_many(&mut self, indices: &[usize]) {
        let sources: Vec<SqlConnection> = indices.iter().filter_map(|&i| self.config.sql.connections.get(i).cloned()).collect();
        if sources.is_empty() {
            return;
        }
        let mut new_keys = Vec::with_capacity(sources.len());
        for mut c in sources {
            c.name = self.config.sql.unique_name(&fill("{} (copia)", &[c.name.trim()]), None);
            let idx = self.config.sql.connections.len();
            self.config.sql.connections.push(c);
            new_keys.push(Sel::Conn(idx).key());
        }
        let n = new_keys.len();
        self.sql_ui.ui.list.selected = new_keys.clone();
        if let Some(&first) = new_keys.first() {
            self.conn_select(Page::Sql, Sel::of(first));
        }
        self.sql_ui.ui.in_form = false;
        self.status_msg = fill("Duplicate {} connessioni SQL.", &[&n.to_string()]);
        self.sql_save();
    }

    /// Esiti delle prove di connessione e dei lavori della scheda (`Wake::Sql`).
    pub(super) fn sql_tests_arrived(&mut self) {
        self.sql_jobs_arrived();
        for (name, res) in runner::take_tests() {
            let (tone, text) = match res {
                Ok(dbms) if dbms.is_empty() => (Tone::Ok, tr("Connessione riuscita.").to_string()),
                Ok(dbms) => (Tone::Ok, fill("Connessione riuscita: {}.", &[&dbms])),
                Err(e) => (Tone::Err, e),
            };
            let fp = self.sql_ui.test_fps.iter().position(|(n, _)| *n == name).map(|k| self.sql_ui.test_fps.remove(k).1);
            if tone == Tone::Ok
                && let Some(fp) = fp
                && let Some(c) = self.config.sql.connections.iter_mut().find(|c| c.name.trim() == name.trim())
                && c.fingerprint() == fp
                && c.cli_ok != fp
            {
                // Prova riuscita con i parametri di adesso: la connessione è idonea alla CLI.
                c.cli_ok = fp;
                self.sql_save();
            }
            let short = if tone == Tone::Ok { text.clone() } else { tr("errore (dettagli nelle impostazioni SQL)").to_string() };
            self.status_msg = fill("Prova di «{}»: {}", &[&name, &short]);
            self.sql_ui.test = Some((name, tone, text));
        }
    }

    /// Una connessione rinominata: la password salvata e i terminali aperti seguono il nome; la
    /// connessione aperta col nome vecchio si chiude.
    fn sql_renamed(&mut self, old: &str, new: &str) {
        let (ko, kn) = (runner::secret_key(old), runner::secret_key(new));
        if let Some(pwd) = secrets::get(&ko) {
            let user = self.config.sql.find(new).map(|c| c.user.clone()).unwrap_or_default();
            if secrets::set(&kn, &user, &pwd).is_ok() {
                secrets::delete(&ko);
            }
        }
        runner::close(old);
        for (n, _) in self.sql_ui.test_fps.iter_mut().filter(|(n, _)| n == old) {
            *n = new.to_string();
        }
        if let Some((n, _, _)) = self.sql_ui.test.as_mut()
            && n == old
        {
            *n = new.to_string();
        }
        let mut any = false;
        for p in self.panes.values_mut() {
            if p.program == Program::Sql(old.to_string()) {
                p.program = Program::Sql(new.to_string());
                any = true;
            }
        }
        if any {
            self.save();
        }
    }

    /// Stringa di connessione completa (con la password salvata o chiesta) per la prova.
    fn sql_test(&mut self) {
        let Some(c) = self.sql_conn().map(|(_, c)| c.clone()) else { return };
        let mut cs = c.connection_string();
        if cs.is_empty() {
            self.status_msg = tr("La connessione non ha né un driver né un DSN.").into();
            return;
        }
        if c.needs_password() {
            let pwd = secrets::get(&runner::secret_key(&c.name)).or_else(|| {
                let label = fill("Password di «{}» per la connessione «{}»", &[c.user.trim(), c.name.trim()]);
                let v = self.win.prompt_secret("SQL", &label, colors(self.theme));
                self.eat_char();
                v
            });
            let Some(pwd) = pwd else { return };
            cs.push(';');
            cs.push_str(&password_attr(&pwd));
        }
        let name = c.name.trim().to_string();
        self.sql_ui.test = Some((name.clone(), Tone::Busy, tr("Prova in corso…").to_string()));
        self.sql_ui.test_fps.retain(|(n, _)| *n != name);
        self.sql_ui.test_fps.push((name.clone(), c.fingerprint()));
        runner::test_connection(&name, cs);
        self.invalidate();
    }

    fn sql_save_password(&mut self) {
        let Some(c) = self.sql_conn().map(|(_, c)| c.clone()) else { return };
        let label = fill("Password di «{}» per la connessione «{}» (salvata nella Gestione credenziali)", &[c.user.trim(), c.name.trim()]);
        let pwd = self.win.prompt_secret("SQL", &label, colors(self.theme));
        self.eat_char();
        let Some(pwd) = pwd else { return };
        match secrets::set(&runner::secret_key(&c.name), c.user.trim(), &pwd) {
            Ok(()) => {
                self.sql_ui.has_password = true;
                self.status_msg = fill("Password di «{}» salvata.", &[c.name.trim()]);
            }
            Err(e) => self.status_msg = fill("salvataggio della password: {}", &[&e]),
        }
        self.invalidate();
    }

    pub(super) fn sql_delete(&mut self, i: usize) {
        let Some(name) = self.config.sql.connections.get(i).map(|c| c.name.clone()) else { return };
        let text = fill("Eliminare la connessione «{}»? Anche la password salvata viene eliminata.", &[&name]);
        if !self.win.confirm("Elimina connessione SQL", &text, "Elimina", colors(self.theme)) {
            return;
        }
        secrets::delete(&runner::secret_key(&name));
        runner::close(&name);
        self.config.sql.connections.remove(i);
        self.sql_ui.ui.list.clear_multi();
        let n = self.config.sql.connections.len();
        self.conn_select(Page::Sql, if n == 0 { Sel::General } else { Sel::Conn(i.min(n - 1)) });
        self.sql_ui.ui.in_form = false;
        self.sql_save();
    }

    pub(super) fn sql_delete_many(&mut self, indices: &[usize]) {
        let mut valid: Vec<usize> = indices.iter().copied().filter(|&i| i < self.config.sql.connections.len()).collect();
        valid.sort_unstable();
        valid.dedup();
        if valid.is_empty() {
            return;
        }
        let text = fill("Eliminare {} connessioni SQL selezionate? Anche le password salvate verranno eliminate.", &[&valid.len().to_string()]);
        if !self.win.confirm("Elimina connessioni SQL", &text, "Elimina", colors(self.theme)) {
            return;
        }
        let first = valid[0];
        for &i in valid.iter().rev() {
            let name = self.config.sql.connections[i].name.clone();
            secrets::delete(&runner::secret_key(&name));
            runner::close(&name);
            self.config.sql.connections.remove(i);
        }
        self.sql_ui.ui.list.clear_multi();
        let n = self.config.sql.connections.len();
        self.conn_select(Page::Sql, if n == 0 { Sel::General } else { Sel::Conn(first.min(n - 1)) });
        self.sql_ui.ui.in_form = false;
        self.status_msg = fill("Eliminate {} connessioni SQL.", &[&valid.len().to_string()]);
        self.sql_save();
    }

    fn sql_save(&mut self) {
        if let Err(e) = self.config.save() {
            self.status_msg = fill("salvataggio impostazioni: {}", &[&e.to_string()]);
        }
        self.explorer.set_sql_config(&self.config.sql);
        self.invalidate();
    }
}

/// Pacchetto e versione da installare per la scelta `pick` del campo «Versione»: vuota = il
/// pacchetto `pkg` (o il primo del motore) alla versione più recente; altrimenti
/// `pacchetto|versione`, con un pacchetto del motore e una versione valida.
fn resolve_pick(engine: Engine, pkg: Option<&'static str>, pick: &str) -> Option<(DriverSource, Option<String>)> {
    if pick.is_empty() {
        return match pkg {
            Some(id) => engine.driver_packages().iter().find(|p| p.id == id).map(|p| (DriverSource::Winget(p.id), None)),
            None => Some((engine.driver_source()?, None)),
        };
    }
    let (id, ver) = pick.split_once('|')?;
    let p = engine.driver_packages().iter().find(|p| p.id == id)?;
    valid_version(ver).then(|| (DriverSource::Winget(p.id), Some(ver.to_string())))
}

/// Voci del menu «Versione da installare»: «più recente» e le versioni lette del pacchetto
/// scelto (con la serie davanti se ne ha una: «18 · 18.6.2.1»).
fn version_choices(pkg: Option<&'static str>) -> Vec<(String, String)> {
    let mut v = vec![(tr("più recente").to_string(), String::new())];
    if let Some(id) = pkg
        && let Some(Versions::Ready(list)) = runner::driver_versions(id)
    {
        let series = INSTALLABLE.iter().flat_map(|e| e.driver_packages()).find(|p| p.id == id).map_or("", |p| p.series);
        for ver in list {
            let label = if series.is_empty() { ver.clone() } else { format!("{series} · {ver}") };
            v.push((label, format!("{id}|{ver}")));
        }
    }
    v
}

/// Campo «Versione da installare», stato della lettura e pulsante «Installa».
fn version_items(engine: Engine, pkg: Option<&'static str>, pick: &str) -> Vec<Item> {
    let choices = version_choices(pkg);
    let (code, label) = choices.iter().find(|(_, c)| c == pick).map(|(l, c)| (c.clone(), l.clone())).unwrap_or_else(|| (String::new(), tr("più recente").to_string()));
    let mut v = Vec::new();
    match pkg.and_then(runner::driver_versions) {
        Some(Versions::Loading) => v.push(Item::Note { text: tr("Lettura delle versioni…").to_string(), tone: Tone::Busy, copy: None }),
        Some(Versions::Failed(e)) => v.push(Item::Note { text: fill("Versioni non lette: {}. Si può installare la più recente.", &[&e]), tone: Tone::Err, copy: None }),
        _ => {}
    }
    v.push(Item::Field(Field::new(F_VERSION, "Versione da installare", Kind::Choice, &code).display(label).help(tr("scegli con ▾ fra le versioni di winget"))));
    v.push(Item::Buttons(vec![Button::new(B_VER_INSTALL, &fill("Installa il driver di {}", &[engine.profile().label]), Style::Primary)]));
    v.push(Item::Note {
        text: tr("Nella stessa serie la versione nuova di solito sostituisce quella installata. L'installer può chiedere i permessi di amministratore e si apre in una finestra a parte.").to_string(),
        tone: Tone::Muted,
        copy: None,
    });
    v
}

/// Avviso se il driver scelto è di un altro motore (es. «SQL Server» con motore Oracle): la
/// stringa di connessione sarebbe quella del motore e il driver la rifiuterebbe.
fn driver_mismatch(dsn: bool, driver: &str, engine: Engine) -> Option<String> {
    let of_driver = Engine::from_driver(driver);
    // Oracle con un driver di un altro motore usa quello integrato (avviso sul campo del driver).
    if dsn || driver.trim().is_empty() || of_driver == Engine::Generic || of_driver == engine || engine == Engine::Oracle || engine == Engine::Generic {
        return None;
    }
    Some(fill(
        "il driver «{}» è per {}, non per {}: installa e scegli un driver ODBC di {}",
        &[driver.trim(), of_driver.profile().label, engine.profile().label, engine.profile().label],
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checks() {
        assert!(check_sid("").is_none());
        assert!(check_sid("ORCL").is_none());
        assert!(check_sid("OR CL").is_some());
        assert!(check_sid("ORCL)").is_some());
        assert!(check_positive("5").is_none());
        assert!(check_positive("0").is_some());
        assert!(check_positive("x").is_some());
        for a in Auth::ALL {
            assert_eq!(Auth::ALL.into_iter().find(|&b| auth_code(b) == auth_code(a)), Some(a));
        }
    }
}
