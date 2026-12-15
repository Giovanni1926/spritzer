//! Scheda «SQL» del pannello impostazioni: impostazioni globali di `[sql]`, connessioni salvate
//! per gruppo (aggiungi, modifica, prova, salva la password, apri nel terminale, elimina) e
//! driver ODBC installati. Stesso disegno della scheda «SSH» (src/control/app/ssh_settings.rs).
//!
//! Le connessioni sono in `config.toml` (src/entity/sql.rs) senza password: la password si
//! salva nella Gestione credenziali di Windows (`platform::secrets`), mai nel file.

use super::App;
use super::ssh_settings::{Kind, RowView, View, colors, visible_rows};
use crate::boundary::platform::secrets;
use crate::boundary::system::sql as runner;
use crate::control::workspace::Program;
use crate::entity::i18n::{fill, tr};
use crate::entity::layout::Rect;
use crate::entity::sql::{Auth, Engine, PROFILES, SqlConnection, join_options, password_attr, split_options};

/// Stato della scheda.
#[derive(Default)]
pub(super) struct SqlUi {
    sel: usize,
    top: usize,
    /// Connessione aperta nel dettaglio (indice in `config.sql.connections`).
    editing: Option<usize>,
    /// Driver ODBC installati, riletti quando si apre la scheda (o l'errore di `SQLDrivers`).
    drivers: Vec<String>,
    drivers_err: Option<String>,
    /// La connessione nel dettaglio ha una password salvata (letta all'apertura del dettaglio).
    has_password: bool,
    /// Ultima prova di connessione: nome della connessione ed esito da mostrare.
    test: Option<(String, String)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Field {
    Name,
    Driver,
    Dsn,
    Engine,
    Server,
    Port,
    Database,
    Sid,
    User,
    Auth,
    Options,
    ReadOnly,
    Color,
    Cli,
    Group,
}

const FIELDS: [Field; 15] = [
    Field::Name,
    Field::Driver,
    Field::Dsn,
    Field::Engine,
    Field::Server,
    Field::Port,
    Field::Database,
    Field::Sid,
    Field::User,
    Field::Auth,
    Field::Options,
    Field::ReadOnly,
    Field::Color,
    Field::Cli,
    Field::Group,
];

#[derive(Clone, Debug, PartialEq)]
enum Row {
    MaxRows,
    Timeout,
    MaxCell,
    ConfirmWrites,
    Add,
    Header(String),
    Conn(usize),
    /// Driver installato (indice in `SqlUi::drivers`): Invio crea una connessione con quel driver.
    Driver(usize),
    Back,
    Field(Field),
    /// Stringa di connessione risultante, senza password (solo da leggere).
    Line,
    Test,
    Password,
    ForgetPassword,
    Open,
    Delete,
}

impl Row {
    fn kind(&self) -> Kind {
        match self {
            Row::ConfirmWrites | Row::Field(Field::Driver | Field::Engine | Field::Auth | Field::ReadOnly | Field::Group) => Kind::Cycle,
            Row::MaxRows | Row::Timeout | Row::MaxCell | Row::Field(_) => Kind::Edit,
            Row::Header(_) => Kind::Header,
            Row::Line => Kind::Info,
            _ => Kind::Action,
        }
    }

    fn selectable(&self) -> bool {
        !matches!(self.kind(), Kind::Header | Kind::Info)
    }
}

/// `#rrggbb` o vuoto.
fn valid_color(v: &str) -> bool {
    v.is_empty() || (v.len() == 7 && v.starts_with('#') && v[1..].chars().all(|c| c.is_ascii_hexdigit()))
}

/// Valore successivo di `cur` in `list` (ciclico; un valore fuori lista riparte dal primo).
fn cycle<'a>(list: &'a [String], cur: &str, delta: i32) -> Option<&'a String> {
    if list.is_empty() {
        return None;
    }
    let n = list.len() as i32;
    let i = match list.iter().position(|v| v.eq_ignore_ascii_case(cur.trim())) {
        Some(i) => (i as i32 + delta).rem_euclid(n),
        None if delta > 0 => 0,
        None => n - 1,
    };
    list.get(i as usize)
}

impl App {
    /// La scheda «SQL» diventa visibile: rilegge i driver installati.
    pub(super) fn sql_page_opened(&mut self) {
        match runner::drivers() {
            Ok(d) => (self.sql_ui.drivers, self.sql_ui.drivers_err) = (d, None),
            Err(e) => (self.sql_ui.drivers, self.sql_ui.drivers_err) = (Vec::new(), Some(e)),
        }
        self.sql_ui.editing = self.sql_ui.editing.filter(|&i| i < self.config.sql.connections.len());
        self.sql_fix_sel(1);
    }

    fn sql_drivers(&self) -> &[String] {
        &self.sql_ui.drivers
    }

    fn sql_rows(&self) -> Vec<Row> {
        if let Some(i) = self.sql_ui.editing {
            let mut v = vec![Row::Back];
            // Il SID esiste solo per Oracle.
            let oracle = self.config.sql.connections.get(i).is_some_and(|c| c.engine() == Engine::Oracle);
            v.extend(FIELDS.iter().filter(|&&f| f != Field::Sid || oracle).map(|&f| Row::Field(f)));
            v.extend([Row::Line, Row::Test]);
            if self.config.sql.connections.get(i).is_some_and(|c| c.auth == Auth::Password) {
                v.push(Row::Password);
                if self.sql_ui.has_password {
                    v.push(Row::ForgetPassword);
                }
            }
            v.extend([Row::Open, Row::Delete]);
            return v;
        }
        let mut v = vec![Row::MaxRows, Row::Timeout, Row::MaxCell, Row::ConfirmWrites, Row::Add];
        let groups = self.config.sql.groups();
        if groups.is_empty() {
            v.push(Row::Header(tr("Nessuna connessione salvata").to_string()));
        }
        for (g, idx) in groups {
            v.push(Row::Header(if g.is_empty() { tr("Senza gruppo").to_string() } else { g }));
            v.extend(idx.into_iter().map(Row::Conn));
        }
        v.push(Row::Header(match &self.sql_ui.drivers_err {
            Some(e) => fill("Driver ODBC: {}", &[e]),
            None if self.sql_ui.drivers.is_empty() => tr("Nessun driver ODBC installato").to_string(),
            None => tr("Driver ODBC installati (64 bit)").to_string(),
        }));
        v.extend((0..self.sql_drivers().len()).map(Row::Driver));
        v
    }

    fn sql_conn(&self) -> Option<&SqlConnection> {
        self.sql_ui.editing.and_then(|i| self.config.sql.connections.get(i))
    }

    /// Etichetta, valore e se il valore è un segnaposto.
    fn sql_row_text(&self, row: &Row) -> (String, String, bool) {
        let s = &self.config.sql;
        let v = |x: &str, empty: &'static str| if x.trim().is_empty() { (tr(empty).to_string(), true) } else { (x.trim().to_string(), false) };
        let yes_no = |b: bool| (tr(if b { "Sì" } else { "No" }).to_string(), false);
        let (label, (value, ph)) = match row {
            Row::MaxRows => ("Righe lette al massimo".to_string(), (s.row_limit.to_string(), false)),
            Row::Timeout => (
                "Timeout delle query".to_string(),
                if s.timeout == 0 { (tr("nessuno").to_string(), true) } else { (fill("{} s", &[&s.timeout.to_string()]), false) },
            ),
            Row::MaxCell => ("Caratteri al massimo per cella".to_string(), (s.max_cell.to_string(), false)),
            Row::ConfirmWrites => ("Conferma le modifiche su connessioni in sola lettura".to_string(), yes_no(s.confirm_writes)),
            Row::Add => ("+ Nuova connessione".to_string(), (tr("nome, poi driver e server").to_string(), true)),
            Row::Header(g) => (g.clone(), (String::new(), false)),
            Row::Conn(i) => {
                let c = &s.connections[*i];
                let mut sum = c.summary();
                if c.read_only {
                    sum = fill("{} · sola lettura", &[&sum]);
                }
                (c.name.clone(), (sum, false))
            }
            Row::Driver(j) => {
                let d = &self.sql_drivers()[*j];
                (d.clone(), (Engine::from_driver(d).profile().label.to_string(), true))
            }
            Row::Back => ("← Connessioni".to_string(), (String::new(), false)),
            Row::Field(f) => {
                let Some(c) = self.sql_conn() else { return (String::new(), String::new(), false) };
                let p = c.profile();
                match f {
                    Field::Name => ("Nome".into(), v(&c.name, "(senza nome)")),
                    Field::Driver => ("Driver ODBC".into(), v(&c.driver, "(nessuno: usa il DSN)")),
                    Field::Dsn => ("DSN (origine dati di Windows)".into(), v(&c.dsn, "(nessuno)")),
                    Field::Engine => (
                        "Motore".into(),
                        if c.engine.trim().is_empty() { (fill("{} (dal driver)", &[p.label]), true) } else { (p.label.to_string(), false) },
                    ),
                    Field::Server => ("Server".into(), v(&c.server, "(nessuno)")),
                    Field::Port => (
                        "Porta".into(),
                        if c.port != 0 {
                            (c.port.to_string(), false)
                        } else if p.default_port != 0 {
                            (fill("{} (predefinita)", &[&p.default_port.to_string()]), true)
                        } else {
                            (tr("(predefinita del driver)").to_string(), true)
                        },
                    ),
                    Field::Database if c.engine() == Engine::Oracle => ("Servizio".into(), v(&c.database, if c.sid.trim().is_empty() { "(nessuno)" } else { "(non usato: c'è il SID)" })),
                    Field::Database => ("Database".into(), v(&c.database, "(predefinito dell'utente)")),
                    Field::Sid => ("SID".into(), v(&c.sid, "(nessuno: si usa il servizio)")),
                    Field::User => ("Utente".into(), v(&c.user, "(nessuno)")),
                    Field::Auth => ("Autenticazione".into(), (tr(c.auth.label()).to_string(), false)),
                    Field::Options => ("Opzioni (chiave=valore separate da ;)".into(), v(&join_options(&c.options), "(nessuna)")),
                    Field::ReadOnly => ("Sola lettura (conferma le modifiche)".into(), yes_no(c.read_only)),
                    Field::Color => ("Colore (#rrggbb)".into(), v(&c.color, "(nessuno)")),
                    Field::Cli => ("Riga di comando per il terminale".into(), v(&c.cli, "(dal profilo del motore)")),
                    Field::Group => ("Gruppo".into(), v(&c.group, "Senza gruppo")),
                }
            }
            Row::Line => {
                let cs = self.sql_conn().map(|c| c.connection_string()).unwrap_or_default();
                let cs = if cs.is_empty() { tr("(scegli un driver o un DSN)").to_string() } else { cs };
                ("Stringa di connessione (senza password)".into(), (cs, true))
            }
            Row::Test => {
                let name = self.sql_conn().map(|c| c.name.trim().to_string()).unwrap_or_default();
                let res = self.sql_ui.test.as_ref().filter(|(n, _)| *n == name).map(|(_, r)| r.clone()).unwrap_or_default();
                ("Prova connessione".into(), (res, true))
            }
            Row::Password => (
                "Salva password".into(),
                (tr(if self.sql_ui.has_password { "salvata nella Gestione credenziali" } else { "non salvata: chiesta all'apertura" }).to_string(), true),
            ),
            Row::ForgetPassword => ("Dimentica la password salvata".into(), (String::new(), false)),
            Row::Open => ("▶ Apri nel terminale".into(), (String::new(), false)),
            Row::Delete => ("Elimina connessione".into(), (String::new(), false)),
        };
        (label, value, ph)
    }

    /// Dati per il disegno (calcolati prima del frame).
    pub(super) fn sql_view(&self) -> View {
        let rows = self.sql_rows();
        let hint = match rows.get(self.sql_ui.sel) {
            Some(Row::Conn(_)) => "Invio modifica · Canc elimina · Esc chiude",
            Some(Row::Driver(_)) => "Invio crea una connessione con questo driver",
            Some(Row::Field(Field::Driver)) => "←→ scegli fra i driver installati · Invio scrivi il nome",
            Some(Row::Field(Field::Group)) => "←→ sposta in un gruppo esistente · Invio scrivi un gruppo nuovo",
            _ if self.sql_ui.editing.is_some() => "Invio modifica · Canc elimina · Esc torna all'elenco",
            _ => "↑↓ scegli · Invio modifica/apri · ←→ cambia · PgSu/PgGiù scheda · Esc chiudi",
        };
        View {
            rows: rows
                .iter()
                .map(|r| {
                    let (label, value, placeholder) = self.sql_row_text(r);
                    RowView { label, value, kind: r.kind(), placeholder }
                })
                .collect(),
            sel: self.sql_ui.sel,
            top: self.sql_ui.top,
            hint,
            note: "Le password non vanno in config.toml: stanno nella Gestione credenziali di Windows",
        }
    }

    fn sql_fix_sel(&mut self, dir: i32) {
        let rows = self.sql_rows();
        let n = rows.len();
        let mut i = self.sql_ui.sel.min(n - 1);
        for _ in 0..n {
            if rows[i].selectable() {
                break;
            }
            i = (i as i32 + dir).rem_euclid(n as i32) as usize;
        }
        self.sql_ui.sel = i;
        let vis = visible_rows(self.settings_rect().h);
        let want_top = i.saturating_sub(1);
        if want_top < self.sql_ui.top {
            self.sql_ui.top = want_top;
        } else if i >= self.sql_ui.top + vis {
            self.sql_ui.top = i + 1 - vis;
        }
        self.sql_ui.top = self.sql_ui.top.min(n.saturating_sub(vis));
    }

    fn sql_move(&mut self, delta: i32) {
        let n = self.sql_rows().len() as i32;
        self.sql_ui.sel = (self.sql_ui.sel as i32 + delta).rem_euclid(n) as usize;
        self.sql_fix_sel(delta.signum());
    }

    /// Tasti con la scheda «SQL» aperta.
    pub(super) fn sql_key(&mut self, vk: u16) {
        let rows = self.sql_rows();
        let row = rows.get(self.sql_ui.sel).cloned();
        match vk {
            0x1B if self.sql_ui.editing.is_some() => self.sql_back(),
            0x1B => self.settings = None,
            0x26 => self.sql_move(-1),
            0x28 | 0x09 => self.sql_move(1),
            0x24 => {
                self.sql_ui.sel = 0;
                self.sql_fix_sel(1);
            }
            0x23 => {
                self.sql_ui.sel = rows.len() - 1;
                self.sql_fix_sel(-1);
            }
            0x25 => self.sql_cycle(row, -1),
            0x27 | 0x20 => self.sql_cycle(row, 1),
            0x0D => self.sql_activate(row),
            0x2E => match row {
                Some(Row::Conn(i)) => self.sql_delete(i),
                _ => {
                    if let Some(i) = self.sql_ui.editing {
                        self.sql_delete(i);
                    }
                }
            },
            _ => {}
        }
    }

    /// Click nel pannello `r`.
    pub(super) fn sql_click(&mut self, x: f32, y: f32, r: Rect) {
        let k = ((y - r.y - super::ssh_settings::TOP) / super::ssh_settings::ROW_H).floor();
        if k < 0.0 || k as usize >= visible_rows(r.h) {
            return;
        }
        let idx = self.sql_ui.top + k as usize;
        let Some(row) = self.sql_rows().get(idx).cloned() else { return };
        if !row.selectable() {
            return;
        }
        self.sql_ui.sel = idx;
        let value_x = r.x + r.w * 0.52;
        match row.kind() {
            Kind::Action => self.sql_activate(Some(row)),
            Kind::Edit if x >= value_x => self.sql_activate(Some(row)),
            Kind::Cycle if x >= value_x => self.sql_cycle(Some(row), if x < value_x + 24.0 { -1 } else { 1 }),
            _ => {}
        }
    }

    pub(super) fn sql_wheel(&mut self, delta: i32) {
        let vis = visible_rows(self.settings_rect().h);
        let max_top = self.sql_rows().len().saturating_sub(vis);
        let step = if delta > 0 { -3 } else { 3 };
        self.sql_ui.top = (self.sql_ui.top as i32 + step).clamp(0, max_top as i32) as usize;
    }

    /// Esiti delle prove di connessione (`Wake::Sql`).
    pub(super) fn sql_tests_arrived(&mut self) {
        for (name, res) in runner::take_tests() {
            let text = match res {
                Ok(dbms) if dbms.is_empty() => tr("connessione riuscita").to_string(),
                Ok(dbms) => fill("connessione riuscita: {}", &[&dbms]),
                Err(e) => fill("errore: {}", &[&e]),
            };
            self.status_msg = fill("Prova di «{}»: {}", &[&name, &text]);
            self.sql_ui.test = Some((name, text));
        }
    }

    fn sql_back(&mut self) {
        let Some(i) = self.sql_ui.editing.take() else { return };
        self.sql_ui.top = 0;
        self.sql_ui.sel = self.sql_rows().iter().position(|r| *r == Row::Conn(i)).unwrap_or(0);
        self.sql_fix_sel(1);
    }

    fn sql_edit(&mut self, i: usize, field: Option<Field>) {
        self.sql_ui.editing = Some(i);
        self.sql_ui.has_password = secrets::get(&runner::secret_key(&self.config.sql.connections[i].name)).is_some();
        self.sql_ui.top = 0;
        self.sql_ui.sel = field.and_then(|f| FIELDS.iter().position(|&g| g == f)).map_or(1, |k| k + 1);
        self.sql_fix_sel(1);
    }

    fn sql_cycle(&mut self, row: Option<Row>, delta: i32) {
        match row {
            Some(Row::ConfirmWrites) => self.config.sql.confirm_writes = !self.config.sql.confirm_writes,
            Some(Row::Field(f)) => {
                let Some(i) = self.sql_ui.editing else { return };
                match f {
                    Field::Driver => {
                        let Some(d) = cycle(self.sql_drivers(), &self.config.sql.connections[i].driver, delta).cloned() else { return };
                        self.config.sql.connections[i].driver = d;
                    }
                    Field::Engine => {
                        // «dal driver» (vuoto), poi i profili.
                        let mut ids = vec![String::new()];
                        ids.extend(PROFILES.iter().map(|p| p.id.to_string()));
                        let c = &mut self.config.sql.connections[i];
                        let cur = if c.engine.trim().is_empty() { String::new() } else { c.profile().id.to_string() };
                        c.engine = cycle(&ids, &cur, delta).cloned().unwrap_or_default();
                    }
                    Field::Auth => {
                        let c = &mut self.config.sql.connections[i];
                        let k = Auth::ALL.iter().position(|&a| a == c.auth).unwrap_or(0) as i32;
                        c.auth = Auth::ALL[(k + delta).rem_euclid(Auth::ALL.len() as i32) as usize];
                    }
                    Field::ReadOnly => self.config.sql.connections[i].read_only = !self.config.sql.connections[i].read_only,
                    Field::Group => {
                        let next = self.config.sql.next_group(&self.config.sql.connections[i].group, delta);
                        self.config.sql.connections[i].group = next;
                    }
                    _ => return,
                }
            }
            _ => return,
        }
        self.sql_save();
    }

    fn sql_activate(&mut self, row: Option<Row>) {
        let Some(row) = row else { return };
        match row {
            Row::MaxRows | Row::Timeout | Row::MaxCell => self.sql_edit_global(&row),
            Row::ConfirmWrites => self.sql_cycle(Some(row), 1),
            Row::Add => self.sql_add(None),
            Row::Conn(i) => self.sql_edit(i, None),
            Row::Driver(j) => {
                let d = self.sql_drivers().get(j).cloned();
                self.sql_add(d);
            }
            Row::Back => self.sql_back(),
            Row::Field(Field::Engine | Field::Auth | Field::ReadOnly) => self.sql_cycle(Some(row), 1),
            Row::Field(f) => self.sql_edit_field(f),
            Row::Test => self.sql_test(),
            Row::Password => self.sql_save_password(),
            Row::ForgetPassword => {
                let Some(name) = self.sql_conn().map(|c| c.name.clone()) else { return };
                secrets::delete(&runner::secret_key(&name));
                self.sql_ui.has_password = false;
                self.status_msg = fill("Password di «{}» dimenticata.", &[&name]);
                self.sql_fix_sel(-1);
            }
            Row::Open => {
                let Some(name) = self.sql_conn().map(|c| c.name.trim().to_string()).filter(|n| !n.is_empty()) else { return };
                self.settings = None;
                self.new_shell(Program::Sql(name));
            }
            Row::Delete => {
                if let Some(i) = self.sql_ui.editing {
                    self.sql_delete(i);
                }
            }
            Row::Header(_) | Row::Line => {}
        }
    }

    fn sql_edit_global(&mut self, row: &Row) {
        let s = &self.config.sql;
        let (label, cur) = match row {
            Row::MaxRows => ("Righe lette al massimo per risultato (almeno 1)", s.row_limit),
            Row::Timeout => ("Secondi prima di interrompere una query (0 = nessun limite)", s.timeout),
            _ => ("Caratteri tenuti al massimo per cella (almeno 16)", s.max_cell),
        };
        let Some(v) = self.sql_prompt(label, &cur.to_string()) else { return };
        let Ok(n) = v.trim().parse::<u32>() else {
            self.status_msg = fill("valore non valido: {}", &[v.trim()]);
            return;
        };
        let s = &mut self.config.sql;
        match row {
            Row::MaxRows => s.row_limit = n.max(1),
            Row::Timeout => s.timeout = n,
            _ => s.max_cell = n.max(16),
        }
        self.sql_save();
    }

    /// «Nuova connessione» (o Invio su un driver installato): si scrive il nome, poi si apre il
    /// dettaglio sul campo successivo da compilare.
    fn sql_add(&mut self, driver: Option<String>) {
        let Some(name) = self.sql_prompt("Nome della nuova connessione SQL", "") else { return };
        let name = name.trim();
        if name.is_empty() {
            return;
        }
        let mut c = SqlConnection { name: self.config.sql.unique_name(name, None), ..Default::default() };
        let next = match driver.or_else(|| self.sql_drivers().first().cloned()) {
            Some(d) => {
                c.driver = d;
                c.options = c.profile().suggested.iter().map(|s| s.to_string()).collect();
                Field::Server
            }
            None => Field::Driver,
        };
        if c.engine() == Engine::Sqlite {
            c.auth = Auth::None;
        }
        // Il gruppo della connessione selezionata, se c'era.
        if let Some(Row::Conn(i)) = self.sql_rows().get(self.sql_ui.sel) {
            c.group = self.config.sql.connections[*i].group.clone();
        }
        self.config.sql.connections.push(c);
        self.sql_save();
        self.sql_edit(self.config.sql.connections.len() - 1, Some(next));
    }

    fn sql_edit_field(&mut self, f: Field) {
        let Some(i) = self.sql_ui.editing else { return };
        let c = &self.config.sql.connections[i];
        let p = c.profile();
        let (label, cur) = match f {
            Field::Name => ("Nome della connessione".to_string(), c.name.clone()),
            Field::Driver => ("Nome del driver ODBC installato (vuoto = usa il DSN)".to_string(), c.driver.clone()),
            Field::Dsn => ("Origine dati ODBC di Windows (DSN)".to_string(), c.dsn.clone()),
            Field::Server => (
                match c.engine() {
                    Engine::Snowflake => tr("Account Snowflake (es. xy12345.west-europe.azure)").to_string(),
                    Engine::Sqlite => tr("File del database SQLite").to_string(),
                    _ => tr("Host o indirizzo del server").to_string(),
                },
                c.server.clone(),
            ),
            Field::Port => (
                fill("Porta (vuoto = predefinita, {})", &[&p.default_port.to_string()]),
                if c.port == 0 { String::new() } else { c.port.to_string() },
            ),
            Field::Database => ("Database (servizio per Oracle, schema per Databricks)".to_string(), c.database.clone()),
            Field::Sid => ("SID dell'istanza Oracle (vuoto = si usa il nome del servizio)".to_string(), c.sid.clone()),
            Field::User => ("Utente".to_string(), c.user.clone()),
            Field::Options => ("Attributi chiave=valore separati da ; (es. Encrypt=yes)".to_string(), join_options(&c.options)),
            Field::Color => ("Colore dell'etichetta, #rrggbb (es. #c0392b per la produzione)".to_string(), c.color.clone()),
            Field::Cli => ("Riga di comando per «Apri nel terminale» (vuoto = dal profilo)".to_string(), c.cli.clone()),
            Field::Group => ("Gruppo (vuoto = senza gruppo)".to_string(), c.group.clone()),
            Field::Engine | Field::Auth | Field::ReadOnly => return,
        };
        let Some(v) = self.sql_prompt(&label, &cur) else { return };
        let v = v.trim().to_string();
        let c = &mut self.config.sql.connections[i];
        match f {
            Field::Name => {
                if v.is_empty() {
                    self.status_msg = tr("il nome della connessione non può essere vuoto").into();
                    return;
                }
                if self.config.sql.unique_name(&v, Some(i)) != v {
                    self.status_msg = fill("esiste già una connessione «{}»", &[&v]);
                    return;
                }
                let old = std::mem::replace(&mut self.config.sql.connections[i].name, v.clone());
                self.sql_renamed(&old, &v);
            }
            Field::Driver => c.driver = v,
            Field::Dsn => c.dsn = v,
            Field::Server => c.server = v,
            Field::Port => match v.parse::<u16>() {
                _ if v.is_empty() => c.port = 0,
                Ok(p) if p > 0 => c.port = p,
                _ => {
                    self.status_msg = fill("porta non valida: {}", &[&v]);
                    return;
                }
            },
            Field::Database => c.database = v,
            Field::Sid => {
                if v.contains(['(', ')', '=', ';', '{', '}']) || v.contains(char::is_whitespace) {
                    self.status_msg = fill("SID non valido: {}", &[&v]);
                    return;
                }
                c.sid = v;
            }
            Field::User => c.user = v,
            Field::Options => c.options = split_options(&v),
            Field::Color => {
                if !valid_color(&v) {
                    self.status_msg = fill("colore non valido: {}", &[&v]);
                    return;
                }
                c.color = v;
            }
            Field::Cli => c.cli = v,
            Field::Group => c.group = v,
            Field::Engine | Field::Auth | Field::ReadOnly => {}
        }
        self.sql_save();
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
        let Some(c) = self.sql_conn().cloned() else { return };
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
        self.sql_ui.test = Some((name.clone(), tr("in corso…").to_string()));
        runner::test_connection(&name, cs);
        self.invalidate();
    }

    fn sql_save_password(&mut self) {
        let Some(c) = self.sql_conn().cloned() else { return };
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

    fn sql_delete(&mut self, i: usize) {
        let Some(name) = self.config.sql.connections.get(i).map(|c| c.name.clone()) else { return };
        let text = fill("Eliminare la connessione «{}»? Anche la password salvata viene eliminata.", &[&name]);
        if !self.win.confirm("Elimina connessione SQL", &text, "Elimina", colors(self.theme)) {
            return;
        }
        secrets::delete(&runner::secret_key(&name));
        runner::close(&name);
        self.config.sql.connections.remove(i);
        self.sql_ui.editing = None;
        self.sql_ui.sel = self.sql_ui.sel.min(self.sql_rows().len() - 1);
        self.sql_fix_sel(-1);
        self.sql_save();
    }

    fn sql_prompt(&mut self, label: &str, initial: &str) -> Option<String> {
        let v = self.win.prompt("SQL", label, initial, colors(self.theme));
        self.eat_char();
        v
    }

    fn sql_save(&mut self) {
        if let Err(e) = self.config.save() {
            self.status_msg = fill("salvataggio impostazioni: {}", &[&e.to_string()]);
        }
        self.explorer.set_sql_config(&self.config.sql);
        self.sql_fix_sel(1);
        self.invalidate();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colors_and_cycling() {
        assert!(valid_color(""));
        assert!(valid_color("#C0392b"));
        assert!(!valid_color("c0392b"));
        assert!(!valid_color("#c0392"));
        let list: Vec<String> = ["a", "b", "c"].iter().map(|s| s.to_string()).collect();
        assert_eq!(cycle(&list, "a", 1).map(String::as_str), Some("b"));
        assert_eq!(cycle(&list, "A", -1).map(String::as_str), Some("c"));
        assert_eq!(cycle(&list, "x", 1).map(String::as_str), Some("a"));
        assert_eq!(cycle(&list, "x", -1).map(String::as_str), Some("c"));
        assert_eq!(cycle(&[], "x", 1), None);
    }
}
