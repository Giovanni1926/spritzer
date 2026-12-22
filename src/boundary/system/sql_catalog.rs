//! Catalogo delle connessioni SQL per l'explorer del database e il completamento, letto a pezzi:
//! prima i nomi degli schemi ([`request`]), poi solo i rami che si aprono ([`request_branch`]: una
//! pagina di una cartella, le colonne di una tabella, i nomi che iniziano con un prefisso per il
//! completamento, la definizione di una voce). Lo legge il thread della connessione (comandi
//! `Cmd::Catalog` e `Cmd::Branch`, dopo i lavori già in coda) e risponde con [`finish`] e
//! [`finish_branch`]; l'esito resta in una cache per nome di connessione e la UI viene svegliata con
//! `Wake::Sql`. Le definizioni non vanno nell'albero: si prendono con [`take_definitions`]. Nemmeno
//! la struttura di una tabella (popup di `Ctrl+click`): resta in una cache per connessione e
//! tabella ([`table_info`]) fino a «Aggiorna» o alla chiusura della connessione.
//!
//! Ogni richiesta inviata sta fra quelle in sospeso finché non arriva la risposta: la stessa non si
//! manda due volte, una risposta che nessuno aspetta si scarta, e se il thread della connessione
//! finisce ([`gone`]) le sue diventano errori.
//!
//! ODBC: query per motore (src/entity/sql_objects.rs) per SQL Server, PostgreSQL, MySQL e Oracle;
//! per gli altri `SQLTables` (schemi, tabelle e viste) e `SQLProcedures`, portabili fra i driver;
//! `SQLColumns` per le colonne. SQLite incorporato: src/boundary/system/sql_sqlite.rs. Il modello
//! è in src/entity/sql_catalog.rs.

use super::{CANCEL_GRACE, Cmd, WAKER, WORKERS, ensure_worker, lock, trace};
use crate::control::input::Wake;
use crate::entity::i18n::{fill, tr};
use crate::entity::prompt::claims::TableFacts;
use crate::entity::sql::{Engine, scrub_secrets};
use crate::entity::sql_catalog::{Answer, Branch, Catalog, Obj, ObjKind, PAGE, Page, Schemas, object_kinds};
use crate::entity::sql_objects::{DefQuery, PageQuery, definition_queries, join_source, name_matches, page_sql};
use crate::entity::sql_table_info::{self as ti, Part, TableInfo};
use crate::entity::sql_trace::count;
use odbc_api::buffers::RowVec;
use odbc_api::handles::Statement;
use odbc_api::parameter::VarCharArray;
use odbc_api::sys::{HStmt, SQLTablesW, SqlReturn};
use odbc_api::{Cursor, CursorImpl, CursorRow, ResultSetMetadata, TablesRow};
use std::cell::Cell;
use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant};

/// Colonne lette al massimo per tabella, e schemi al massimo (gli schemi non vanno a pagine).
pub const MAX_COLUMNS: usize = 200_000;
pub const MAX_SCHEMAS: usize = 100_000;

/// Righe in testo di una query del catalogo.
pub type Rows = Vec<Vec<Option<String>>>;

/// Stato del catalogo di una connessione: riguarda l'elenco degli schemi, ogni ramo ha poi il suo
/// ([`crate::entity::sql_catalog::Load`]).
#[derive(Clone, Debug)]
pub enum State {
    Loading,
    Ready(Arc<Catalog>),
    Failed(String),
}

/// Cosa si è chiesto: un ramo, o l'elenco degli schemi (`None`).
type What = Option<Branch>;

/// Definizione arrivata (o il motivo per cui non c'è), per la voce del ramo.
pub type Definition = (Branch, Result<String, String>);

/// Richiesta inviata e senza risposta.
struct Asked {
    /// Generazione del thread a cui è andata: solo la sua risposta vale.
    generation: u64,
    at: Instant,
    /// Già data per persa da [`expire`].
    expired: bool,
}

#[derive(Default)]
struct Store {
    states: HashMap<String, State>,
    asked: HashMap<(String, What), Asked>,
    /// Definizioni arrivate e non ancora prese dalla UI, per connessione.
    defs: HashMap<String, Vec<Definition>>,
    /// Strutture delle tabelle lette (o il motivo per cui non ci sono), per (connessione, schema,
    /// tabella).
    infos: HashMap<(String, String, String), Result<Arc<TableInfo>, String>>,
}

static STORE: LazyLock<Mutex<Store>> = LazyLock::new(|| Mutex::new(Store::default()));

thread_local! {
    /// Generazione della connessione servita da questo thread ([`bind`]); 0 = non dichiarata.
    static GENERATION: Cell<u64> = const { Cell::new(0) };
}

impl Store {
    /// Cambia il catalogo pronto della connessione `name`, se c'è.
    fn edit(&mut self, name: &str, f: impl FnOnce(&mut Catalog)) {
        if let Some(State::Ready(c)) = self.states.get_mut(name) {
            f(Arc::make_mut(c));
        }
    }

    fn set_loading(&mut self, name: &str, what: &What) {
        match what {
            // Un errore di prima non vale più: si riprova.
            Some(Branch::TableInfo { schema, table }) => {
                self.infos.remove(&(name.to_string(), schema.clone(), table.clone()));
            }
            Some(b) => self.edit(name, |c| c.set_loading(b)),
            // «Aggiorna»: l'albero di prima resta a vista finché non arrivano gli schemi.
            None if matches!(self.states.get(name), Some(State::Ready(_))) => {}
            None => {
                self.states.insert(name.to_string(), State::Loading);
            }
        }
    }

    fn set_failed(&mut self, name: &str, what: &What, msg: &str) {
        match what {
            Some(b @ Branch::Definition { .. }) => self.defs.entry(name.to_string()).or_default().push((b.clone(), Err(msg.to_string()))),
            Some(Branch::TableInfo { schema, table }) => {
                self.infos.insert((name.to_string(), schema.clone(), table.clone()), Err(msg.to_string()));
            }
            Some(b) => self.edit(name, |c| c.set_failed(b, msg)),
            None => {
                self.states.insert(name.to_string(), State::Failed(msg.to_string()));
            }
        }
    }

    /// I rami con una richiesta ancora in sospeso tornano «in lettura» (dopo che il catalogo è
    /// stato sostituito): non si chiedono una seconda volta.
    fn mark_asked(&mut self, name: &str) {
        let Some(State::Ready(c)) = self.states.get_mut(name) else { return };
        for ((_, what), _) in self.asked.iter().filter(|((n, _), a)| n == name && !a.expired) {
            if let Some(b) = what {
                Arc::make_mut(c).set_loading(b);
            }
        }
    }

    /// Risposta a `what` arrivata: da quanto la si aspettava. `None` se non l'aspetta nessuno (già
    /// arrivata, sostituita da una richiesta più recente, o chiesta di nuovo a un thread più recente
    /// di questo): va scartata.
    fn answered(&mut self, name: &str, what: What) -> Option<Duration> {
        let key = (name.to_string(), what);
        let from = GENERATION.get();
        if from != 0 && self.asked.get(&key).is_some_and(|a| a.generation != from) {
            return None;
        }
        self.asked.remove(&key).map(|a| a.at.elapsed())
    }

    /// Una nuova prima pagina della cartella sostituisce le pagine chieste prima (filtro cambiato,
    /// «Aggiorna»): le loro risposte non servono più.
    fn forget_folder(&mut self, name: &str, b: &Branch) {
        let Branch::Objects { schema, kind, offset: 0, .. } = b else { return };
        self.asked.retain(|(n, w), _| !(n == name && matches!(w, Some(Branch::Objects { schema: s, kind: k, .. }) if s == schema && k == kind)));
    }
}

/// Dichiara che questo thread risponde per la connessione di generazione `generation`: le sue
/// risposte in ritardo non si confondono con quelle di una connessione più recente con lo stesso
/// nome. Senza, si accettano le risposte a qualunque richiesta in sospeso.
pub(super) fn bind(generation: u64) {
    GENERATION.set(generation);
}

/// Stato del catalogo della connessione `name` (`None` = mai chiesto).
pub fn state(name: &str) -> Option<State> {
    expire(name);
    lock(&STORE).states.get(name).cloned()
}

/// Catalogo pronto della connessione `name`, se c'è (per il completamento).
pub fn ready(name: &str) -> Option<Arc<Catalog>> {
    match state(name)? {
        State::Ready(c) => Some(c),
        _ => None,
    }
}

/// L'elenco degli schemi di `name` è in (ri)lettura.
pub fn refreshing(name: &str) -> bool {
    lock(&STORE).asked.contains_key(&(name.to_string(), None))
}

/// Definizioni arrivate per la connessione `name` (le toglie dalla cache).
pub fn take_definitions(name: &str) -> Vec<Definition> {
    lock(&STORE).defs.remove(name).unwrap_or_default()
}

/// Struttura della tabella `schema.table` della connessione `name` se è già arrivata (o l'errore
/// della lettura); `None` se non è mai stata chiesta o è ancora in lettura.
pub fn table_info(name: &str, schema: &str, table: &str) -> Option<Result<Arc<TableInfo>, String>> {
    expire(name);
    lock(&STORE).infos.get(&(name.to_string(), schema.to_string(), table.to_string())).cloned()
}

/// Dimentica le strutture delle tabelle lette per la connessione `name` («Aggiorna», connessione
/// chiusa).
pub(super) fn forget_infos(name: &str) {
    lock(&STORE).infos.retain(|(n, _, _), _| n != name);
}

/// Richieste a un thread che non è più nel registro (connessione chiusa o abbandonata con il driver
/// bloccato) e che non ha risposto entro un'attesa ragionevole: il ramo mostra un errore invece di
/// restare in lettura. Se il thread poi risponde, la risposta vale.
fn expire(name: &str) {
    if !lock(&STORE).asked.iter().any(|((n, _), a)| n == name && !a.expired) {
        return;
    }
    let live = lock(&WORKERS).get(name).map(|w| w.generation);
    let mut st = lock(&STORE);
    let mut late: Vec<What> = Vec::new();
    for ((n, what), a) in &mut st.asked {
        if n == name && !a.expired && Some(a.generation) != live && a.at.elapsed() > CANCEL_GRACE * 2 {
            a.expired = true;
            late.push(what.clone());
        }
    }
    for what in late {
        st.set_failed(name, &what, tr("la connessione si è chiusa"));
    }
}

/// Chiede di (ri)leggere i nomi degli schemi della connessione `name`. Se non è aperta serve
/// `connect` (stringa di connessione completa, come per [`super::run`]): la connessione resta poi
/// aperta per le query.
pub fn request(name: &str, connect: Option<String>) -> Result<(), String> {
    forget_infos(name);
    ask(name, connect, None)
}

/// Chiede di (ri)leggere un ramo del catalogo pronto di `name` (`connect` come per [`request`]): il
/// ramo è subito «in lettura» e i dati arrivano con `Wake::Sql`. Niente se è già in sospeso.
pub fn request_branch(name: &str, connect: Option<String>, branch: Branch) {
    if let Err(e) = ask(name, connect, Some(branch.clone())) {
        fail_branch(name, branch, &e);
    }
}

/// Il ramo non si è potuto chiedere: mostra il motivo, e riaprendolo si riprova.
pub fn fail_branch(name: &str, branch: Branch, msg: &str) {
    lock(&STORE).set_failed(name, &Some(branch), msg);
}

fn ask(name: &str, connect: Option<String>, what: What) -> Result<(), String> {
    let mut workers = lock(&WORKERS);
    ensure_worker(&mut workers, name, connect)?;
    let generation = workers[name].generation;
    let key = (name.to_string(), what.clone());
    {
        // Prima dell'invio: la risposta può arrivare subito.
        let mut st = lock(&STORE);
        st.set_loading(name, &what);
        if st.asked.get(&key).is_some_and(|a| a.generation == generation) {
            return Ok(());
        }
        if let Some(b) = &what {
            st.forget_folder(name, b);
        }
        st.asked.insert(key.clone(), Asked { generation, at: Instant::now(), expired: false });
    }
    let cmd = match what {
        None => Cmd::Catalog,
        Some(b) => Cmd::Branch(b),
    };
    if workers[name].tx.send(cmd).is_err() {
        workers.remove(name);
        let mut st = lock(&STORE);
        st.asked.remove(&key);
        if matches!(st.states.get(name), Some(State::Loading)) {
            st.states.remove(name);
        }
        return Err(tr("la connessione si è chiusa").into());
    }
    Ok(())
}

fn wake() {
    if let Some(w) = WAKER.get() {
        w.wake(Wake::Sql);
    }
}

/// Nomi degli schemi arrivati (dal thread della connessione): tutti i rami sono da leggere.
pub(super) fn finish(name: &str, res: Result<Schemas, String>) {
    if sync_push(name, None, SyncAnswer::Schemas(res.clone())) {
        return;
    }
    let mut st = lock(&STORE);
    let Some(took) = st.answered(name, None) else { return };
    match res {
        Ok(schemas) => {
            let mut text = fill("schemi: {}", &[&count(schemas.names.len())]);
            if !schemas.default.is_empty() {
                text.push_str(&fill(" (predefinito {})", &[&schemas.default]));
            }
            st.states.insert(name.to_string(), State::Ready(Arc::new(Catalog::new(schemas))));
            st.mark_asked(name);
            drop(st);
            trace::timed(name, &text, took);
        }
        Err(e) => {
            st.set_failed(name, &None, &e);
            drop(st);
            trace::error(name, &fill("schemi: {}", &[&e]), Some(took));
        }
    }
    wake();
}

/// Di cosa si tratta, per la traccia delle connessioni.
fn describe(b: &Branch) -> String {
    let in_schema = |what: String, schema: &str| if schema.is_empty() { what } else { fill("{} dello schema {}", &[&what, schema]) };
    match b {
        Branch::Objects { schema, kind, filter, offset } => {
            let mut s = in_schema(tr(kind.label()).to_string(), schema);
            if *offset > 0 {
                s.push_str(&fill(" (dalla voce {})", &[&count(offset + 1)]));
            }
            if !filter.is_empty() {
                s.push_str(&fill(" (filtro «{}»)", &[filter]));
            }
            s
        }
        Branch::Columns { schema, table } => fill("colonne di {}", &[&if schema.is_empty() { table.clone() } else { format!("{schema}.{table}") }]),
        Branch::Lookup { schema, prefix } => in_schema(fill("nomi che iniziano con «{}»", &[prefix]), schema),
        Branch::Definition { schema, name, .. } => fill("definizione di {}", &[&if schema.is_empty() { name.clone() } else { format!("{schema}.{name}") }]),
        Branch::TableInfo { schema, table } => fill("struttura di {}", &[&if schema.is_empty() { table.clone() } else { format!("{schema}.{table}") }]),
    }
}

/// Ramo `b` arrivato (dal thread della connessione).
pub(super) fn finish_branch(name: &str, b: &Branch, res: Result<Answer, String>) {
    if sync_push(name, Some(b.clone()), SyncAnswer::Branch(res.clone())) {
        return;
    }
    let what = Some(b.clone());
    let mut st = lock(&STORE);
    let Some(took) = st.answered(name, what.clone()) else { return };
    match res {
        Ok(a) => {
            let result = match &a {
                Answer::Page(p) => format!("{}{}", count(p.rows.len()), if p.more { "+" } else { "" }),
                Answer::Columns(c) => count(c.len()),
                Answer::Text(t) => fill("{} righe", &[&count(t.lines().count())]),
                Answer::Info(i) => fill("{} colonne", &[&count(i.columns.as_ref().map_or(0, Vec::len))]),
            };
            match (b, a) {
                (Branch::Definition { .. }, Answer::Text(t)) => st.defs.entry(name.to_string()).or_default().push((b.clone(), Ok(t))),
                (Branch::TableInfo { schema, table }, Answer::Info(i)) => {
                    st.infos.insert((name.to_string(), schema.clone(), table.clone()), Ok(Arc::new(*i)));
                }
                (_, a) => st.edit(name, |c| c.apply(b, a)),
            }
            drop(st);
            trace::timed(name, &format!("{}: {result}", describe(b)), took);
        }
        Err(e) => {
            st.set_failed(name, &what, &e);
            drop(st);
            trace::error(name, &format!("{}: {e}", describe(b)), Some(took));
        }
    }
    wake();
}

/// Il thread (o il processo) che leggeva il catalogo di `name` è finito: le richieste rimaste senza
/// risposta alla sua generazione diventano errori con il messaggio `msg` (si potranno rifare).
pub(super) fn gone(name: &str, generation: u64, msg: &str) {
    forget_infos(name);
    let mut st = lock(&STORE);
    let left: Vec<What> = st.asked.iter().filter(|((n, _), a)| n == name && a.generation == generation).map(|((_, w), _)| w.clone()).collect();
    for what in &left {
        st.asked.remove(&(name.to_string(), what.clone()));
        st.set_failed(name, what, msg);
    }
    drop(st);
    if !left.is_empty() {
        trace::error(name, &fill("catalogo: {}", &[msg]), None);
        wake();
    }
}

// ---------- lettura sincrona (CLI e server MCP) ----------

/// Risposta consegnata a un [`Reader`].
#[derive(Clone, Debug)]
enum SyncAnswer {
    Schemas(Result<Schemas, String>),
    Branch(Result<Answer, String>),
}

/// Risposte per i lettori sincroni, per nome (univoco) del lettore: se il nome c'è, `finish` e
/// `finish_branch` consegnano qui invece che alla cache dell'app.
static SYNC: LazyLock<Mutex<HashMap<String, Vec<(What, SyncAnswer)>>>> = LazyLock::new(|| Mutex::new(HashMap::new()));

/// Consegna `ans` al lettore `name` se c'è; `false` se `name` non è un lettore sincrono.
fn sync_push(name: &str, what: What, ans: SyncAnswer) -> bool {
    match lock(&SYNC).get_mut(name) {
        Some(v) => {
            v.push((what, ans));
            true
        }
        None => false,
    }
}

/// Lettura **sincrona** del catalogo fuori dall'app (CLI e MCP): una connessione propria, aperta
/// con lo stesso thread dell'app (ODBC, SQLite, Oracle), che risponde ai comandi del catalogo
/// uno alla volta; niente cache né `Waker`. Si chiude quando il lettore viene lasciato.
pub struct Reader {
    name: String,
    tx: std::sync::mpsc::Sender<Cmd>,
    done: std::sync::mpsc::Receiver<()>,
    timeout: Duration,
}

impl Reader {
    /// Apre il thread della connessione con la stringa `cs` (password compresa). Il login avviene
    /// alla prima richiesta, che dà l'errore se non riesce.
    pub fn open(label: &str, cs: String, timeout: Duration) -> Result<Reader, String> {
        use std::sync::atomic::Ordering;
        let id = super::NEXT.fetch_add(1, Ordering::Relaxed);
        let name = format!("{label} (cli {id})");
        let (tx, rx) = std::sync::mpsc::channel();
        let (done_tx, done) = std::sync::mpsc::channel();
        lock(&SYNC).insert(name.clone(), Vec::new());
        let (body, _) = super::worker_body(&name, id, cs, rx);
        let spawned = std::thread::Builder::new().name(format!("sql-cat-{id}")).stack_size(super::STACK).spawn(move || {
            body();
            let _ = done_tx.send(());
        });
        if let Err(e) = spawned {
            lock(&SYNC).remove(&name);
            return Err(e.to_string());
        }
        Ok(Reader { name, tx, done, timeout })
    }

    fn ask(&self, what: What) -> Result<SyncAnswer, String> {
        let cmd = match &what {
            None => Cmd::Catalog,
            Some(b) => Cmd::Branch(b.clone()),
        };
        self.tx.send(cmd).map_err(|_| tr("la connessione si è chiusa").to_string())?;
        let start = Instant::now();
        let mut ended = false;
        loop {
            {
                let mut m = lock(&SYNC);
                if let Some(v) = m.get_mut(&self.name)
                    && let Some(k) = v.iter().position(|(w, _)| *w == what)
                {
                    return Ok(v.remove(k).1);
                }
            }
            if ended {
                return Err(tr("la connessione si è chiusa").to_string());
            }
            if self.timeout > Duration::ZERO && start.elapsed() > self.timeout {
                return Err(fill("nessuna risposta dal database entro {} s", &[&self.timeout.as_secs().to_string()]));
            }
            // Il thread finito: un ultimo giro per le risposte arrivate prima di chiudersi.
            ended = !matches!(self.done.recv_timeout(Duration::from_millis(20)), Err(std::sync::mpsc::RecvTimeoutError::Timeout));
        }
    }

    /// Nomi degli schemi, schema predefinito e motore.
    pub fn schemas(&self) -> Result<Schemas, String> {
        match self.ask(None)? {
            SyncAnswer::Schemas(r) => r,
            SyncAnswer::Branch(_) => Err("risposta inattesa".into()),
        }
    }

    /// Un ramo del catalogo (pagina di una cartella, colonne, struttura di una tabella…).
    pub fn branch(&self, b: Branch) -> Result<Answer, String> {
        match self.ask(Some(b))? {
            SyncAnswer::Branch(r) => r,
            SyncAnswer::Schemas(_) => Err("risposta inattesa".into()),
        }
    }
}

impl Drop for Reader {
    fn drop(&mut self) {
        let _ = self.tx.send(Cmd::Close);
        let _ = self.done.recv_timeout(Duration::from_secs(3));
        lock(&SYNC).remove(&self.name);
    }
}

/// Schema da usare: quello indicato (senza distinguere maiuscole), altrimenti il predefinito, o
/// l'unico se ce n'è uno solo; più schemi e nessun predefinito = errore con l'elenco.
pub fn resolve_schema(s: &Schemas, wanted: Option<&str>) -> Result<String, String> {
    let list = || s.names.iter().filter(|n| !n.is_empty()).cloned().collect::<Vec<_>>().join(", ");
    match wanted.map(str::trim).filter(|w| !w.is_empty()) {
        Some(w) => s
            .names
            .iter()
            .find(|n| n.as_str() == w)
            .or_else(|| s.names.iter().find(|n| n.eq_ignore_ascii_case(w)))
            .cloned()
            .ok_or_else(|| fill("schema «{}» non trovato (schemi: {})", &[w, &list()])),
        None if !s.default.is_empty() => Ok(s.default.clone()),
        None if s.names.len() == 1 => Ok(s.names[0].clone()),
        None => Err(fill("indica lo schema (schemi: {})", &[&list()])),
    }
}

/// Tabelle e viste dello schema (predefinito se manca), in ordine di nome: `(schema, voci)`.
pub fn list_tables(r: &Reader, schema: Option<&str>) -> Result<(String, Vec<Obj>), String> {
    let schemas = r.schemas()?;
    let schema = resolve_schema(&schemas, schema)?;
    let mut all: Vec<Obj> = Vec::new();
    for kind in object_kinds(schemas.engine).into_iter().filter(|k| k.has_columns()) {
        let mut offset = 0;
        loop {
            let b = Branch::Objects { schema: schema.clone(), kind, filter: String::new(), offset };
            let Answer::Page(page) = r.branch(b)? else { return Err("risposta inattesa".into()) };
            offset += page.rows.len();
            let more = page.more && !page.rows.is_empty();
            all.extend(page.rows);
            if !more {
                break;
            }
        }
    }
    all.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()).then_with(|| a.name.cmp(&b.name)));
    Ok((schema, all))
}

/// Struttura di `[schema.]table` (colonne, vincoli, indici, trigger) come nel popup `Ctrl+click`.
pub fn describe_table(r: &Reader, schema: Option<&str>, table: &str) -> Result<TableInfo, String> {
    let schemas = r.schemas()?;
    let schema = resolve_schema(&schemas, schema)?;
    match r.branch(Branch::TableInfo { schema, table: table.to_string() })? {
        Answer::Info(i) => Ok(*i),
        _ => Err("risposta inattesa".into()),
    }
}

/// Fatti sulla tabella per le affermazioni verificate del prompt (I-30): colonne e esistenza.
/// `None` se la lettura delle colonne è fallita (l'affermazione resta non verificabile).
pub fn table_facts_of(info: &TableInfo) -> Option<TableFacts> {
    let cols = info.columns.as_ref().ok()?;
    Some(TableFacts {
        exists: !cols.is_empty(),
        columns: cols.iter().map(|c| c.name.clone()).collect(),
    })
}

/// Fatti sulla tabella `schema.table` della connessione `name` se la sua struttura è già in cache.
pub fn cached_table_facts(name: &str, schema: &str, table: &str) -> Option<TableFacts> {
    let info = table_info(name, schema, table)?.ok()?;
    table_facts_of(&info)
}

/// Fatti sulla tabella `[schema.]table` letti in modo sincrono fuori dal thread dell'app (CLI,
/// MCP): `exists` falso se il database non elenca colonne per quella tabella.
pub fn read_table_facts(r: &Reader, schema: Option<&str>, table: &str) -> Result<TableFacts, String> {
    let info = describe_table(r, schema, table)?;
    match info.columns {
        Ok(cols) => Ok(TableFacts {
            exists: !cols.is_empty(),
            columns: cols.into_iter().map(|c| c.name).collect(),
        }),
        Err(e) => Err(e),
    }
}

// ---------- per tutti i driver ----------

/// Pagina da righe (nome, padre) lette chiedendone `PAGE + 1`.
pub(super) fn page_from(rows: Rows, kind: ObjKind) -> Page {
    let objs = rows
        .into_iter()
        .filter_map(|r| {
            let mut it = r.into_iter();
            let name = it.next().flatten()?;
            Some(Obj { name, kind, parent: it.next().flatten().unwrap_or_default() })
        })
        .collect();
    Page::from_rows(objs, PAGE)
}

/// Nomi di tabelle e viste che iniziano con `prefix` per il completamento: la prima pagina di ogni
/// cartella con colonne del motore `e`, letta con `read`, in una sola.
pub(super) fn lookup<E>(e: Engine, mut read: impl FnMut(ObjKind) -> Result<Page, E>) -> Result<Page, E> {
    let pages = object_kinds(e).into_iter().filter(|k| k.has_columns()).map(&mut read).collect::<Result<Vec<_>, E>>()?;
    Ok(Page::merge(pages, PAGE))
}

/// Testo della definizione: il primo dei modi di `queries` che dà testo, eseguiti con `run` (query,
/// righe al massimo). L'errore dell'ultimo tentativo se nessuno riesce; `none` se riescono ma vuoti.
pub(super) fn definition<E>(queries: Vec<DefQuery>, mut run: impl FnMut(&str, usize) -> Result<Rows, E>, none: impl FnOnce() -> E) -> Result<String, E> {
    let mut failed = None;
    for q in queries {
        let text = match q {
            DefQuery::Value { sql, col, prefix } => run(&sql, 1).map(|rows| rows.into_iter().next().and_then(|r| r.into_iter().nth(col).flatten()).map(|t| format!("{prefix}{t}"))),
            DefQuery::Source { sql } => run(&sql, 1_000_000).map(|rows| {
                let lines: Vec<(String, String)> = rows.into_iter().map(|r| (r.get(1).cloned().flatten().unwrap_or_default(), r.get(2).cloned().flatten().unwrap_or_default())).collect();
                Some(join_source(&lines))
            }),
        };
        match text {
            Ok(Some(t)) if !t.trim().is_empty() => return Ok(t),
            Ok(_) => {}
            Err(e) => failed = Some(e),
        }
    }
    Err(failed.unwrap_or_else(none))
}

/// Motivo quando la definizione non c'è.
pub(super) fn no_definition() -> String {
    tr("definizione non disponibile").into()
}

/// Righe al più per una query della struttura di una tabella.
const MAX_INFO_ROWS: usize = 100_000;

/// Struttura della tabella `schema.table` con le query del motore `e`
/// ([`crate::entity::sql_table_info::info_queries`]) eseguite con `run` (query, righe al massimo):
/// una query che non riesce lascia l'errore nella sua sezione.
pub(super) fn table_info_with(e: Engine, schema: &str, table: &str, own: &str, mut run: impl FnMut(&str, usize) -> Result<Rows, String>) -> TableInfo {
    let results = ti::info_queries(e, schema, table, own).into_iter().map(|q| (q.part, run(&q.sql, if q.part == Part::Columns { MAX_COLUMNS } else { MAX_INFO_ROWS }))).collect();
    ti::assemble(e, schema, table, results)
}

// ---------- lettura via ODBC ----------

type Conn<'c> = odbc_api::Connection<'c>;

fn err(e: odbc_api::Error) -> String {
    scrub_secrets(&e.to_string())
}

/// Testo di una cella di catalogo: UTF-8 se valido, altrimenti byte della code page (Latin-1).
fn text<const N: usize>(v: &VarCharArray<N>) -> String {
    let b = v.as_bytes().unwrap_or_default();
    match std::str::from_utf8(b) {
        Ok(s) => s.to_string(),
        Err(_) => b.iter().map(|&c| c as char).collect(),
    }
}

/// Tipo leggibile di una colonna da `TYPE_NAME`, `COLUMN_SIZE` e `DECIMAL_DIGITS`: la
/// lunghezza per testo e binari, precisione e scala per i decimali.
pub fn type_label(name: &str, size: Option<i32>, digits: Option<i16>) -> String {
    let n = name.trim().to_lowercase();
    if n.contains('(') {
        return n;
    }
    let sized = ["char", "binary", "varbinary", "bit varying"].iter().any(|k| n.contains(k));
    let scaled = ["decimal", "numeric", "number"].iter().any(|k| n.contains(k));
    match (size, digits) {
        (Some(s), _) if sized && s > 0 && s < 1 << 30 => format!("{n}({s})"),
        (Some(p), Some(d)) if scaled && p > 0 => format!("{n}({p},{d})"),
        _ => n,
    }
}

/// Nome da usare in un argomento «pattern» di `SQLTables`/`SQLColumns`: `_` e `%` sono caratteri
/// jolly, protetti con `\` (il carattere di protezione di quasi tutti i driver).
fn escape(name: &str) -> String {
    let mut out = String::with_capacity(name.len() + 2);
    for c in name.chars() {
        if matches!(c, '_' | '%' | '\\') {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// Argomenti (catalogo, schema, tabella) da provare in ordine finché uno non dà righe: catalogo
/// corrente, poi senza filtro del catalogo e, se il motore non ha schemi, senza filtro dello schema.
/// Prima con i caratteri jolly protetti, poi con i nomi com'è (driver che non conoscono `\`): le
/// righe di troppo le toglie chi legge, confrontando i nomi esatti.
fn attempts(current: &str, schema: &str, table: Option<&str>) -> Vec<(String, String, String)> {
    let mut out: Vec<(String, String, String)> = Vec::new();
    for esc in [true, false] {
        let pat = |s: &str| if esc { escape(s) } else { s.to_string() };
        let t = table.map_or_else(|| "%".to_string(), pat);
        let mut scopes = Vec::new();
        if !current.is_empty() {
            scopes.push((current, if schema.is_empty() { "%".to_string() } else { pat(schema) }));
        }
        scopes.push(("", if schema.is_empty() { "%".to_string() } else { pat(schema) }));
        if schema.is_empty() {
            scopes.push(("", String::new()));
        }
        for (c, s) in scopes {
            let a = (c.to_string(), s, t.clone());
            if !out.contains(&a) {
                out.push(a);
            }
        }
    }
    out
}

/// Una riga del catalogo del driver appartiene allo schema chiesto: nome esatto (o non dichiarato),
/// e catalogo corrente se il driver lo dichiara. `tried` = catalogo del tentativo: senza, e senza
/// schema, si accetta quello che il driver dà (i file di testo non dichiarano bene il catalogo).
fn belongs(row_cat: &str, row_schema: &str, current: &str, tried: &str, schema: &str) -> bool {
    let cat = row_cat.is_empty() || current.is_empty() || row_cat.eq_ignore_ascii_case(current) || (tried.is_empty() && schema.is_empty());
    cat && (row_schema == schema || row_schema.is_empty())
}

/// Schema corrente della sessione, se il motore ne ha uno e lo si sa chiedere; vuoto altrimenti.
fn default_schema(conn: &Conn<'_>, dbms: &str) -> String {
    let d = dbms.to_ascii_lowercase();
    let has = |names: &[&str]| names.iter().any(|n| d.contains(n));
    let sql = if has(&["sql server"]) {
        "SELECT SCHEMA_NAME()"
    } else if has(&["postgres", "redshift", "spark", "databricks", "snowflake", "duckdb"]) {
        "SELECT current_schema()"
    } else if has(&["oracle"]) {
        "SELECT SYS_CONTEXT('USERENV', 'CURRENT_SCHEMA') FROM DUAL"
    } else if has(&["db2"]) {
        "VALUES CURRENT SCHEMA"
    } else {
        return String::new();
    };
    let read = || -> Option<String> {
        let mut cur = conn.execute(sql, (), None).ok()??;
        let mut row: CursorRow<'_> = cur.next_row().ok()??;
        let mut buf = Vec::new();
        row.get_wide_text(1, &mut buf).ok()?.then(|| String::from_utf16_lossy(&buf).trim().to_string())
    };
    read().unwrap_or_default()
}

/// Schemi che non contengono mai tabelle dell'utente e che il driver elenca comunque: quelli dei
/// ruoli fissi di SQL Server e quelli interni di PostgreSQL (`pg_…`, nome riservato).
fn internal_schema(dbms: &str, name: &str) -> bool {
    const ROLES: [&str; 9] =
        ["db_accessadmin", "db_backupoperator", "db_datareader", "db_datawriter", "db_ddladmin", "db_denydatareader", "db_denydatawriter", "db_owner", "db_securityadmin"];
    let d = dbms.to_ascii_lowercase();
    (d.contains("sql server") && ROLES.contains(&name)) || (d.contains("postgres") && name.starts_with("pg_"))
}

/// Nomi degli schemi con `SQLTables` in modalità elenco (`SQL_ALL_SCHEMAS`: schema `%`, catalogo e
/// tabella **vuoti**). La si chiama direttamente: odbc-api passa NULL al posto di una stringa vuota,
/// che per molti driver vuol dire «nessun filtro», cioè tutte le tabelle. `None` se il driver non la
/// sa fare; i nomi vuoti e quelli di altri cataloghi si scartano.
fn list_schemas(conn: &Conn<'_>, current: &str) -> Option<Vec<String>> {
    let stmt = conn.preallocate().ok()?.into_handle();
    let (empty, all) = ([0u16], ['%' as u16, 0]);
    // Sicuro: handle di istruzione valido e nostro, stringhe vive per tutta la chiamata.
    let r = unsafe { SQLTablesW(stmt.as_sys(), empty.as_ptr(), 0, all.as_ptr(), 1, empty.as_ptr(), 0, empty.as_ptr(), 0) };
    if !matches!(r, SqlReturn::SUCCESS | SqlReturn::SUCCESS_WITH_INFO) {
        return None;
    }
    // Sicuro: `SQLTables` riuscita lascia l'istruzione in stato di cursore.
    let cursor = unsafe { CursorImpl::new(stmt) };
    let mut names: Vec<String> = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for row in cursor.bind_buffer(RowVec::<TablesRow>::new(100)).ok()? {
        let row = row.ok()?;
        let (cat, name) = (text(&row.catalog), text(&row.schema));
        let here = cat.is_empty() || current.is_empty() || cat.eq_ignore_ascii_case(current);
        if here && !name.is_empty() && seen.insert(name.clone()) {
            names.push(name);
        }
    }
    Some(names)
}

/// Nomi degli schemi. Se il driver non li elenca (o non ne ha: MySQL, file di testo) sono quelli
/// che dichiarano le tabelle (si scorrono i soli nomi, senza tenerle); MySQL ne ha uno solo, il
/// database corrente.
pub(super) fn load_schemas(conn: &Conn<'_>) -> Result<Schemas, String> {
    let dbms = conn.database_management_system_name().unwrap_or_default();
    let engine = Engine::from_driver(&dbms);
    let current = conn.current_catalog().unwrap_or_default();
    let mut names = list_schemas(conn, &current).unwrap_or_default();
    names.retain(|n| !internal_schema(&dbms, n));
    names.truncate(MAX_SCHEMAS);
    if names.is_empty() {
        names = if engine == Engine::MySql { vec![String::new()] } else { schemas_of_tables(conn, &current)? };
    }
    let default = Some(default_schema(conn, &dbms)).filter(|d| names.contains(d)).unwrap_or_default();
    Ok(Schemas { names, default, engine })
}

/// Schemi dichiarati dalle tabelle di `SQLTables`: il primo tentativo di [`attempts`] che dà righe.
fn schemas_of_tables(conn: &Conn<'_>, current: &str) -> Result<Vec<String>, String> {
    let mut failed = None;
    let mut worked = false;
    for (cat, sch, tab) in attempts(current, "", None) {
        let it = match conn.tables(&cat, &sch, &tab, "TABLE,VIEW") {
            Ok(it) => it,
            Err(e) => {
                failed = Some(err(e));
                continue;
            }
        };
        worked = true;
        let mut names: Vec<String> = Vec::new();
        for row in it {
            let row = row.map_err(err)?;
            if ObjKind::from_type(&text(&row.table_type)).is_none() {
                continue;
            }
            let s = text(&row.schema);
            if !names.contains(&s) {
                names.push(s);
                if names.len() >= MAX_SCHEMAS {
                    break;
                }
            }
        }
        if !names.is_empty() {
            return Ok(names);
        }
    }
    failed.filter(|_| !worked).map_or(Ok(Vec::new()), Err)
}

/// Legge un ramo del catalogo (non gli schemi).
pub(super) fn load_branch(conn: &Conn<'_>, b: &Branch) -> Result<Answer, String> {
    let engine = Engine::from_driver(&conn.database_management_system_name().unwrap_or_default());
    match b {
        Branch::Objects { schema, kind, filter, offset } => read_page(conn, engine, schema, *kind, filter, false, *offset).map(Answer::Page),
        Branch::Lookup { schema, prefix } => lookup(engine, |k| read_page(conn, engine, schema, k, prefix, true, 0)).map(Answer::Page),
        Branch::Columns { schema, table } => load_columns(conn, schema, table).map(Answer::Columns),
        Branch::Definition { schema, kind, name } => definition(definition_queries(engine, schema, *kind, name, ""), |sql, max| query_rows(conn, sql, max), no_definition).map(Answer::Text),
        Branch::TableInfo { schema, table } => Ok(Answer::Info(Box::new(odbc_table_info(conn, engine, schema, table)))),
    }
}

/// Una pagina di voci di tipo `kind`: con la query del motore se c'è, altrimenti (o se la query
/// non riesce, per tabelle e viste) con le funzioni di catalogo di ODBC.
fn read_page(conn: &Conn<'_>, engine: Engine, schema: &str, kind: ObjKind, filter: &str, prefix: bool, offset: usize) -> Result<Page, String> {
    let q = PageQuery { schema, kind, filter, prefix, offset, limit: PAGE + 1, own: "" };
    if let Some(sql) = page_sql(engine, &q) {
        match query_rows(conn, &sql, PAGE + 1) {
            Ok(rows) => return Ok(page_from(rows, kind)),
            Err(e) if !matches!(kind, ObjKind::Table | ObjKind::View) => return Err(e),
            Err(_) => {}
        }
    }
    let current = conn.current_catalog().unwrap_or_default();
    match kind {
        ObjKind::Table | ObjKind::View => tables_page(conn, &current, &q),
        ObjKind::Procedure => procedures_page(conn, &current, &q),
        _ => Ok(Page::default()),
    }
}

/// Righe in testo di una query, al più `max`.
fn query_rows(conn: &Conn<'_>, sql: &str, max: usize) -> Result<Rows, String> {
    let mut out = Vec::new();
    let Some(mut cur) = conn.execute(sql, (), None).map_err(err)? else { return Ok(out) };
    let n = usize::try_from(cur.num_result_cols().map_err(err)?).unwrap_or(0);
    read_rows(&mut cur, n, max, &mut out)?;
    Ok(out)
}

/// Righe in testo di un cursore (colonne `1..=n`), al più `max`.
fn read_rows(cur: &mut impl Cursor, n: usize, max: usize, out: &mut Rows) -> Result<(), String> {
    let mut buf = Vec::new();
    while out.len() < max
        && let Some(mut row) = cur.next_row().map_err(err)?
    {
        let mut r = Vec::with_capacity(n);
        for c in 1..=n {
            let some = row.get_wide_text(c as u16, &mut buf).map_err(err)?;
            r.push(some.then(|| String::from_utf16_lossy(&buf)));
        }
        out.push(r);
    }
    Ok(())
}

/// Pagina di tabelle o viste con `SQLTables`: il filtro per nome lo applica chi legge (i driver lo
/// trattano in modi diversi), si saltano le prime `offset` voci che lo soddisfano e se ne leggono
/// `limit` (l'ordine è quello di `SQLTables`: tipo, schema, nome). Il primo tentativo di
/// [`attempts`] che dà voci del tipo; l'errore solo se nessun tentativo è riuscito.
fn tables_page(conn: &Conn<'_>, current: &str, q: &PageQuery) -> Result<Page, String> {
    let mut failed = None;
    let mut worked = false;
    for (cat, sch, tab) in attempts(current, q.schema, None) {
        let it = match conn.tables(&cat, &sch, &tab, "TABLE,VIEW") {
            Ok(it) => it,
            Err(e) => {
                failed = Some(err(e));
                continue;
            }
        };
        worked = true;
        let (mut any, mut skipped) = (false, 0);
        let mut rows = Vec::new();
        for row in it {
            let row = row.map_err(err)?;
            if ObjKind::from_type(&text(&row.table_type)) != Some(q.kind) || !belongs(&text(&row.catalog), &text(&row.schema), current, &cat, q.schema) {
                continue;
            }
            any = true;
            let name = text(&row.table);
            if !name_matches(&name, q.filter, q.prefix) {
                continue;
            }
            if skipped < q.offset {
                skipped += 1;
                continue;
            }
            rows.push(Obj::new(name, q.kind));
            if rows.len() >= q.limit {
                break;
            }
        }
        if any {
            return Ok(Page::from_rows(rows, PAGE));
        }
    }
    failed.filter(|_| !worked).map_or(Ok(Page::default()), Err)
}

/// Lunghezza «stringa terminata da zero» negli argomenti delle funzioni di catalogo.
const SQL_NTS: i16 = -3;

// `SQLProcedures` non c'è in odbc-api: la si chiama dal gestore dei driver.
#[cfg_attr(windows, link(name = "odbc32"))]
#[cfg_attr(not(windows), link(name = "odbc"))]
unsafe extern "system" {
    fn SQLProceduresW(stmt: HStmt, catalog: *const u16, catalog_len: i16, schema: *const u16, schema_len: i16, procedure: *const u16, procedure_len: i16) -> SqlReturn;
}

/// Pagina di procedure con `SQLProcedures` (schema esatto, catalogo corrente); filtro e pagina come
/// per [`tables_page`]. SQL Server aggiunge `;1` ai nomi: si toglie.
fn procedures_page(conn: &Conn<'_>, current: &str, q: &PageQuery) -> Result<Page, String> {
    let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
    let (cat, sch, all) = (wide(current), wide(&escape(q.schema)), wide("%"));
    let ptr = |v: &Vec<u16>, s: &str| if s.is_empty() { std::ptr::null() } else { v.as_ptr() };
    let stmt = conn.preallocate().map_err(err)?.into_handle();
    // Sicuro: handle di istruzione valido e nostro, stringhe terminate da zero vive per tutta la chiamata.
    let r = unsafe { SQLProceduresW(stmt.as_sys(), ptr(&cat, current), SQL_NTS, ptr(&sch, q.schema), SQL_NTS, all.as_ptr(), SQL_NTS) };
    if !matches!(r, SqlReturn::SUCCESS | SqlReturn::SUCCESS_WITH_INFO) {
        return Err(tr("il driver non sa elencare le procedure").into());
    }
    // Sicuro: `SQLProcedures` riuscita lascia l'istruzione in stato di cursore.
    let mut cursor = unsafe { CursorImpl::new(stmt) };
    let mut rows = Vec::new();
    let mut skipped = 0;
    let mut buf = Vec::new();
    let mut cell = |row: &mut CursorRow<'_>, c: u16| -> Result<String, String> { Ok(if row.get_wide_text(c, &mut buf).map_err(err)? { String::from_utf16_lossy(&buf) } else { String::new() }) };
    while let Some(mut row) = cursor.next_row().map_err(err)? {
        let (rc, rs, name) = (cell(&mut row, 1)?, cell(&mut row, 2)?, cell(&mut row, 3)?);
        let name = match name.rsplit_once(';') {
            Some((n, v)) if v.chars().all(|c| c.is_ascii_digit()) => n.to_string(),
            _ => name,
        };
        if !belongs(&rc, &rs, current, current, q.schema) || !name_matches(&name, q.filter, q.prefix) {
            continue;
        }
        if skipped < q.offset {
            skipped += 1;
            continue;
        }
        rows.push(Obj::new(name, ObjKind::Procedure));
        if rows.len() >= q.limit {
            break;
        }
    }
    Ok(Page::from_rows(rows, PAGE))
}

/// Colonne (nome, tipo) della tabella `table` con `SQLColumns`: solo le righe con il nome esatto
/// della tabella, perché l'argomento è un pattern (`my_table` troverebbe anche `myxtable`).
pub(super) fn load_columns(conn: &Conn<'_>, schema: &str, table: &str) -> Result<Vec<(String, String)>, String> {
    let current = conn.current_catalog().unwrap_or_default();
    let mut failed = None;
    let mut worked = false;
    for (cat, sch, tab) in attempts(&current, schema, Some(table)) {
        let it = match conn.columns(&cat, &sch, &tab, "%") {
            Ok(it) => it,
            Err(e) => {
                failed = Some(err(e));
                continue;
            }
        };
        worked = true;
        let mut cols = Vec::new();
        for row in it {
            let row = row.map_err(err)?;
            if text(&row.table) != table || !belongs(&text(&row.catalog), &text(&row.schema), &current, &cat, schema) {
                continue;
            }
            if cols.len() >= MAX_COLUMNS {
                break;
            }
            cols.push((text(&row.column_name), type_label(&text(&row.type_name), row.column_size.into_opt(), row.decimal_digits.into_opt())));
        }
        if !cols.is_empty() {
            return Ok(cols);
        }
    }
    failed.filter(|_| !worked).map_or(Ok(Vec::new()), Err)
}

/// Struttura di una tabella via ODBC: con le query del motore se ne ha, altrimenti con le funzioni
/// di catalogo del driver (`SQLColumns`, `SQLPrimaryKeys`, `SQLForeignKeys`, `SQLStatistics`;
/// niente trigger né check: ODBC non li elenca).
fn odbc_table_info(conn: &Conn<'_>, engine: Engine, schema: &str, table: &str) -> TableInfo {
    if !ti::info_queries(engine, schema, table, "").is_empty() {
        return table_info_with(engine, schema, table, "", |sql, max| query_rows(conn, sql, max));
    }
    let current = conn.current_catalog().unwrap_or_default();
    let pks = odbc_primary_keys(conn, &current, schema, table);
    let mut columns = odbc_columns(conn, &current, schema, table);
    if let (Ok(cols), Ok(pk)) = (&mut columns, &pks) {
        for c in cols.iter_mut() {
            if pk.iter().any(|p| p.get(2) == c.first()) {
                c[4] = Some("Y".into());
            }
        }
    }
    let results = vec![
        (Part::Columns, columns),
        (Part::Constraints, pks),
        (Part::Constraints, odbc_foreign_keys(conn, &current, schema, table)),
        (Part::Indexes, odbc_statistics(conn, &current, schema, table)),
    ];
    ti::assemble(Engine::Generic, schema, table, results)
}

/// Colonne con `SQLColumns` nel formato di src/entity/sql_table_info.rs (nome, tipo, nullable,
/// default, chiave), come [`load_columns`].
fn odbc_columns(conn: &Conn<'_>, current: &str, schema: &str, table: &str) -> Result<Rows, String> {
    let mut failed = None;
    let mut worked = false;
    for (cat, sch, tab) in attempts(current, schema, Some(table)) {
        let it = match conn.columns(&cat, &sch, &tab, "%") {
            Ok(it) => it,
            Err(e) => {
                failed = Some(err(e));
                continue;
            }
        };
        worked = true;
        let mut rows: Rows = Vec::new();
        for row in it {
            let row = row.map_err(err)?;
            if text(&row.table) != table || !belongs(&text(&row.catalog), &text(&row.schema), current, &cat, schema) || rows.len() >= MAX_COLUMNS {
                continue;
            }
            let nullable = match row.nullable {
                0 => Some("N".to_string()),
                1 => Some("Y".to_string()),
                _ => None,
            };
            let default = Some(text(&row.column_default)).filter(|d| !d.is_empty());
            let ty = type_label(&text(&row.type_name), row.column_size.into_opt(), row.decimal_digits.into_opt());
            rows.push(vec![Some(text(&row.column_name)), Some(ty), nullable, default, Some("N".into())]);
        }
        if !rows.is_empty() {
            return Ok(rows);
        }
    }
    failed.filter(|_| !worked).map_or(Ok(Vec::new()), Err)
}

/// Argomento non «pattern» di una funzione di catalogo: `None` se vuoto.
fn opt(s: &str) -> Option<&str> {
    (!s.is_empty()).then_some(s)
}

/// Chiave primaria con `SQLPrimaryKeys`: righe (nome, `P`, colonna) in ordine di posizione.
fn odbc_primary_keys(conn: &Conn<'_>, current: &str, schema: &str, table: &str) -> Result<Rows, String> {
    let mut keys: Vec<(i16, Rows)> = Vec::new();
    for row in conn.primary_keys(opt(current), opt(schema), table).map_err(err)? {
        let row = row.map_err(err)?;
        let name = Some(text(&row.pk_name)).filter(|n| !n.is_empty()).unwrap_or_else(|| "PRIMARY KEY".into());
        keys.push((row.key_seq, vec![vec![Some(name), Some("P".into()), Some(text(&row.column)), None, None, None, None]]));
    }
    keys.sort_by_key(|k| k.0);
    Ok(keys.into_iter().flat_map(|k| k.1).collect())
}

/// Chiavi esterne della tabella con `SQLForeignKeys`: righe (nome, `R`, colonna, schema, tabella e
/// colonna a cui punta) per nome e posizione.
fn odbc_foreign_keys(conn: &Conn<'_>, current: &str, schema: &str, table: &str) -> Result<Rows, String> {
    let mut keys: Vec<(String, i16, Vec<Option<String>>)> = Vec::new();
    for row in conn.foreign_keys("", "", "", current, schema, table).map_err(err)? {
        let row = row.map_err(err)?;
        if text(&row.fk_table) != table {
            continue;
        }
        let name = Some(text(&row.fk_name)).filter(|n| !n.is_empty()).unwrap_or_else(|| format!("fk → {}", text(&row.pk_table)));
        let r = vec![Some(name.clone()), Some("R".into()), Some(text(&row.fk_column)), Some(text(&row.pk_schema)), Some(text(&row.pk_table)), Some(text(&row.pk_column)), None];
        keys.push((name, row.key_seq, r));
    }
    keys.sort_by(|a, b| (a.0.as_str(), a.1).cmp(&(b.0.as_str(), b.1)));
    Ok(keys.into_iter().map(|k| k.2).collect())
}

// `SQLStatistics` non c'è in odbc-api: la si chiama dal gestore dei driver.
#[cfg_attr(windows, link(name = "odbc32"))]
#[cfg_attr(not(windows), link(name = "odbc"))]
unsafe extern "system" {
    fn SQLStatisticsW(stmt: HStmt, catalog: *const u16, catalog_len: i16, schema: *const u16, schema_len: i16, table: *const u16, table_len: i16, unique: u16, reserved: u16) -> SqlReturn;
}

/// Indici con `SQLStatistics` (`SQL_INDEX_ALL`, `SQL_QUICK`): righe (nome, unico, colonna) per
/// nome e posizione, senza le statistiche della tabella.
fn odbc_statistics(conn: &Conn<'_>, current: &str, schema: &str, table: &str) -> Result<Rows, String> {
    let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
    let (cat, sch, tab) = (wide(current), wide(schema), wide(table));
    let ptr = |v: &Vec<u16>, s: &str| if s.is_empty() { std::ptr::null() } else { v.as_ptr() };
    let stmt = conn.preallocate().map_err(err)?.into_handle();
    // Sicuro: handle di istruzione valido e nostro, stringhe terminate da zero vive per tutta la chiamata.
    let r = unsafe { SQLStatisticsW(stmt.as_sys(), ptr(&cat, current), SQL_NTS, ptr(&sch, schema), SQL_NTS, tab.as_ptr(), SQL_NTS, 1, 0) };
    if !matches!(r, SqlReturn::SUCCESS | SqlReturn::SUCCESS_WITH_INFO) {
        return Err(tr("il driver non sa elencare gli indici").into());
    }
    // Sicuro: `SQLStatistics` riuscita lascia l'istruzione in stato di cursore.
    let mut cursor = unsafe { CursorImpl::new(stmt) };
    let mut buf = Vec::new();
    let mut cell = |row: &mut CursorRow<'_>, c: u16| -> Result<String, String> { Ok(if row.get_wide_text(c, &mut buf).map_err(err)? { String::from_utf16_lossy(&buf) } else { String::new() }) };
    let mut keys: Vec<(String, i64, Vec<Option<String>>)> = Vec::new();
    while let Some(mut row) = cursor.next_row().map_err(err)? {
        // Colonne in ordine crescente (`SQLGetData`).
        let (non_unique, name, kind, pos, col) = (cell(&mut row, 4)?, cell(&mut row, 6)?, cell(&mut row, 7)?, cell(&mut row, 8)?, cell(&mut row, 9)?);
        if name.is_empty() || kind.trim() == "0" || keys.len() >= MAX_INFO_ROWS {
            continue;
        }
        let unique = if non_unique.trim() == "0" { "Y" } else { "N" };
        keys.push((name.clone(), pos.trim().parse().unwrap_or(0), vec![Some(name), Some(unique.into()), Some(col)]));
    }
    keys.sort_by(|a, b| (a.0.as_str(), a.1).cmp(&(b.0.as_str(), b.1)));
    Ok(keys.into_iter().map(|k| k.2).collect())
}

/// Aspetta (al più 60 s) che `done` sia vera per lo stato del catalogo di `name`, e lo restituisce.
#[cfg(test)]
pub(super) fn wait_for(name: &str, done: impl Fn(&Catalog) -> bool) -> Arc<Catalog> {
    let t0 = Instant::now();
    loop {
        match state(name) {
            Some(State::Ready(c)) if done(&c) => return c,
            Some(State::Failed(e)) => panic!("catalogo di {name}: {e}"),
            st if t0.elapsed() > Duration::from_secs(60) => panic!("catalogo di {name}: {st:?}"),
            _ => std::thread::sleep(Duration::from_millis(20)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Worker, worker_end};
    use super::*;
    use crate::entity::sql_catalog::{Load, More};
    use std::sync::mpsc::{Receiver, channel};

    fn col(name: &str) -> crate::entity::sql_table_info::ColumnInfo {
        crate::entity::sql_table_info::ColumnInfo { name: name.into(), ..Default::default() }
    }

    fn ti(columns: Result<Vec<crate::entity::sql_table_info::ColumnInfo>, String>) -> TableInfo {
        TableInfo {
            schema: "main".into(),
            table: "ordini".into(),
            columns,
            constraints: Ok(Vec::new()),
            indexes: Ok(Vec::new()),
            triggers: Some(Ok(Vec::new())),
        }
    }

    #[test]
    fn table_facts_for_claims() {
        let facts = table_facts_of(&ti(Ok(vec![col("id"), col("cliente")]))).unwrap();
        assert!(facts.exists);
        assert_eq!(facts.columns, ["id", "cliente"]);
        let facts = table_facts_of(&ti(Ok(Vec::new()))).unwrap();
        assert!(!facts.exists && facts.columns.is_empty());
        assert!(table_facts_of(&ti(Err("negato".into()))).is_none());
    }

    #[cfg(feature = "sqlite")]
    #[test]
    fn read_table_facts_sqlite() {
        let dir = std::env::temp_dir().join(format!("spritzer-sqlcat-claims-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("prova.db");
        rusqlite::Connection::open(&file).unwrap().execute_batch("CREATE TABLE ordini(id INTEGER PRIMARY KEY, cliente TEXT);").unwrap();
        let cs = format!("{}{}", crate::entity::sql_catalog::SQLITE_SCHEME, file.display());
        let r = Reader::open("claims-test", cs, Duration::from_secs(30)).unwrap();
        let f = read_table_facts(&r, None, "ordini").unwrap();
        assert!(f.exists);
        assert_eq!(f.columns, ["id", "cliente"]);
        let missing = read_table_facts(&r, None, "inesistente").unwrap();
        assert!(!missing.exists && missing.columns.is_empty());
        drop(r);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn column_type_labels() {
        assert_eq!(type_label("VARCHAR", Some(50), None), "varchar(50)");
        assert_eq!(type_label("nvarchar", Some(1 << 30), None), "nvarchar");
        assert_eq!(type_label("decimal", Some(12), Some(2)), "decimal(12,2)");
        assert_eq!(type_label("INTEGER", Some(10), Some(0)), "integer");
        assert_eq!(type_label("numeric(5,1)", Some(5), Some(1)), "numeric(5,1)");
    }

    #[test]
    fn patterns_are_escaped_and_rows_filtered() {
        assert_eq!(escape("my_table%\\x"), "my\\_table\\%\\\\x");
        let a = |c: &str, s: &str, t: &str| (c.to_string(), s.to_string(), t.to_string());
        assert_eq!(attempts("db", "dbo", None), [a("db", "dbo", "%"), a("", "dbo", "%")]);
        assert_eq!(attempts("", "", None), [a("", "%", "%"), a("", "", "%")]);
        assert_eq!(
            attempts("db", "dbo", Some("my_table")),
            [a("db", "dbo", "my\\_table"), a("", "dbo", "my\\_table"), a("db", "dbo", "my_table"), a("", "dbo", "my_table")]
        );
        assert!(belongs("DB", "dbo", "db", "db", "dbo"));
        assert!(belongs("", "", "db", "", "dbo"));
        assert!(!belongs("db", "dbx", "db", "db", "dbo"));
        assert!(!belongs("altro", "dbo", "db", "", "dbo"));
        assert!(belongs("C:\\dati", "", "c:\\DATI\\", "", ""));
        assert!(!belongs("C:\\dati", "", "c:\\DATI\\", "c:\\DATI\\", ""));
        assert!(internal_schema("Microsoft SQL Server", "db_owner") && !internal_schema("Microsoft SQL Server", "dbo"));
        assert!(internal_schema("PostgreSQL", "pg_toast") && !internal_schema("Oracle", "pg_toast"));
    }

    #[test]
    fn shared_readers() {
        let rows = |n: usize| (0..n).map(|i| vec![Some(format!("t{i}")), None]).collect::<Rows>();
        let p = page_from(rows(PAGE + 1), ObjKind::Index);
        assert_eq!((p.rows.len(), p.more, p.rows[0].kind), (PAGE, true, ObjKind::Index));
        let p = page_from(vec![vec![Some("ix".into()), Some("t".into())], vec![None, None]], ObjKind::Index);
        assert_eq!((p.rows.len(), p.rows[0].parent.as_str(), p.more), (1, "t", false));
        // Completamento: una pagina per tabelle, viste (e viste materializzate) del motore.
        let mut asked = Vec::new();
        let p = lookup::<String>(Engine::Postgres, |k| {
            asked.push(k);
            Ok(Page { rows: vec![Obj::new(format!("{k:?}"), k)], more: false })
        })
        .unwrap();
        assert_eq!(asked, [ObjKind::Table, ObjKind::View, ObjKind::MatView]);
        assert_eq!(p.rows.len(), 3);
        // Definizione: il primo modo che dà testo; l'errore dell'ultimo se nessuno riesce.
        let qs = || vec![DefQuery::Value { sql: "a".into(), col: 1, prefix: "P ".into() }, DefQuery::Source { sql: "b".into() }];
        let ok = definition(qs(), |sql, _| if sql == "a" { Err("negato".to_string()) } else { Ok(vec![vec![None, Some("1".into()), Some("PROCEDURE p".into())]]) }, no_definition);
        assert_eq!(ok.unwrap(), "CREATE OR REPLACE PROCEDURE p\n/\n");
        let ok = definition(qs(), |_, _| Ok(vec![vec![None, Some("testo".into())]]), no_definition);
        assert_eq!(ok.unwrap(), "P testo");
        assert_eq!(definition(qs(), |_, _| Err("no".to_string()), no_definition), Err("no".to_string()));
        assert_eq!(definition(qs(), |_, _| Ok(Vec::new()), no_definition), Err(no_definition()));
    }

    /// Connessione finta nel registro: i comandi arrivano al test invece che a un driver.
    fn fake(name: &str, generation: u64) -> Receiver<Cmd> {
        let (tx, rx) = channel();
        lock(&WORKERS).insert(name.to_string(), Worker { generation, tx, grace: Duration::ZERO });
        rx
    }

    fn sent(rx: &Receiver<Cmd>) -> Vec<String> {
        rx.try_iter()
            .map(|c| match c {
                Cmd::Catalog => "catalogo".to_string(),
                Cmd::Branch(Branch::Objects { schema, kind, filter, offset }) => format!("{kind:?} {schema} {filter}@{offset}"),
                Cmd::Branch(Branch::Columns { schema, table }) => format!("colonne {schema}.{table}"),
                Cmd::Branch(Branch::Lookup { schema, prefix }) => format!("nomi {schema} {prefix}"),
                Cmd::Branch(Branch::Definition { name, .. }) => format!("definizione {name}"),
                _ => "altro".to_string(),
            })
            .collect()
    }

    fn schemas(names: &[&str]) -> Schemas {
        Schemas { names: names.iter().map(|s| s.to_string()).collect(), default: names[0].into(), engine: Engine::Generic }
    }

    fn tables(names: &[&str], more: bool) -> Result<Answer, String> {
        Ok(Answer::Page(Page { rows: names.iter().map(|n| Obj::new(*n, ObjKind::Table)).collect(), more }))
    }

    fn tb(schema: &str) -> Branch {
        Branch::first(schema, ObjKind::Table, "")
    }

    fn co(schema: &str, table: &str) -> Branch {
        Branch::Columns { schema: schema.into(), table: table.into() }
    }

    fn items(c: &Catalog, schema: usize) -> Load<Vec<Obj>> {
        c.schemas[schema].folder(ObjKind::Table).unwrap().items.clone()
    }

    #[test]
    fn only_opened_branches_are_asked_once() {
        let n = "test-cat-rami";
        let rx = fake(n, 901);
        request(n, None).unwrap();
        request(n, None).unwrap();
        assert!(matches!(state(n), Some(State::Loading)));
        assert_eq!(sent(&rx), ["catalogo"]);
        finish(n, Ok(schemas(&["a", "b"])));
        // Gli schemi da soli non chiedono altro.
        assert!(sent(&rx).is_empty());
        request_branch(n, None, tb("a"));
        request_branch(n, None, tb("a"));
        assert_eq!(sent(&rx), ["Table a @0"]);
        assert_eq!(items(&ready(n).unwrap(), 0), Load::Loading);
        finish_branch(n, &tb("a"), tables(&["t", "u"], false));
        request_branch(n, None, co("a", "t"));
        assert_eq!(sent(&rx), ["colonne a.t"]);
        // Cartella riletta con le colonne di una tabella in sospeso: restano «in lettura».
        request_branch(n, None, tb("a"));
        finish_branch(n, &tb("a"), tables(&["t"], false));
        assert_eq!(ready(n).unwrap().schemas[0].columns_of("t"), &Load::Loading);
        finish_branch(n, &co("a", "t"), Ok(Answer::Columns(vec![("id".into(), "int".into())])));
        assert_eq!(ready(n).unwrap().schemas[0].columns_of("t").ready().unwrap().len(), 1);
        // Un errore resta sul ramo e si può riprovare.
        sent(&rx);
        request_branch(n, None, tb("b"));
        finish_branch(n, &tb("b"), Err("negato".into()));
        let c = ready(n).unwrap();
        assert_eq!(items(&c, 1), Load::Failed("negato".into()));
        assert!(c.find_table(None, "t").is_some());
        request_branch(n, None, tb("b"));
        assert_eq!(sent(&rx), ["Table b @0", "Table b @0"]);
        // «Aggiorna»: l'albero resta finché non arrivano gli schemi, poi i rami sono da rileggere
        // (quello ancora in sospeso no).
        request(n, None).unwrap();
        assert!(refreshing(n) && ready(n).is_some());
        finish(n, Ok(schemas(&["a", "b"])));
        let c = ready(n).unwrap();
        assert!(!refreshing(n) && items(&c, 0).is_unread());
        assert_eq!(items(&c, 1), Load::Loading);
        lock(&WORKERS).remove(n);
    }

    #[test]
    fn pages_filters_and_definitions() {
        let n = "test-cat-pagine";
        let rx = fake(n, 921);
        request(n, None).unwrap();
        finish(n, Ok(schemas(&["a"])));
        request_branch(n, None, tb("a"));
        finish_branch(n, &tb("a"), tables(&["t1", "t2"], true));
        // «Carica altre…»: la pagina dopo; intanto si cambia il filtro, e la pagina vecchia non
        // serve più: la sua risposta si scarta.
        let next = Branch::Objects { schema: "a".into(), kind: ObjKind::Table, filter: String::new(), offset: 2 };
        request_branch(n, None, next.clone());
        assert_eq!(ready(n).unwrap().schemas[0].folder(ObjKind::Table).unwrap().more, More::Loading);
        let filtered = Branch::first("a", ObjKind::Table, "x");
        request_branch(n, None, filtered.clone());
        finish_branch(n, &next, tables(&["t3"], false));
        assert_eq!(items(&ready(n).unwrap(), 0), Load::Loading);
        finish_branch(n, &filtered, tables(&["x1"], false));
        assert_eq!(items(&ready(n).unwrap(), 0).ready().unwrap().len(), 1);
        assert_eq!(sent(&rx), ["catalogo", "Table a @0", "Table a @2", "Table a x@0"]);
        // Definizioni: non toccano l'albero, si prendono una volta; anche gli errori.
        let def = Branch::Definition { schema: "a".into(), kind: ObjKind::Procedure, name: "p".into() };
        request_branch(n, None, def.clone());
        let before = ready(n).unwrap();
        finish_branch(n, &def, Ok(Answer::Text("CREATE PROCEDURE p".into())));
        assert!(Arc::ptr_eq(&before, &ready(n).unwrap()));
        assert_eq!(take_definitions(n), [(def.clone(), Ok("CREATE PROCEDURE p".to_string()))]);
        assert!(take_definitions(n).is_empty());
        request_branch(n, None, def.clone());
        finish_branch(n, &def, Err("negato".into()));
        assert_eq!(take_definitions(n), [(def.clone(), Err("negato".to_string()))]);
        // Thread finito con una definizione in sospeso: arriva come errore.
        request_branch(n, None, def.clone());
        worker_end(n, 921, Instant::now());
        assert!(matches!(take_definitions(n).as_slice(), [(_, Err(_))]));
    }

    #[test]
    fn late_and_orphan_answers_are_harmless() {
        let n = "test-cat-ritardo";
        // Nessuno l'ha chiesto: niente stati inventati.
        finish(n, Ok(schemas(&["x"])));
        finish_branch(n, &tb("x"), tables(&["t"], false));
        assert!(state(n).is_none());
        let rx = fake(n, 911);
        request(n, None).unwrap();
        finish(n, Ok(schemas(&["a", "b"])));
        request_branch(n, None, tb("a"));
        // Connessione chiusa e riaperta: la richiesta va al thread nuovo, la risposta del vecchio
        // si scarta e non toglie l'attesa.
        let rx2 = fake(n, 912);
        assert_eq!(sent(&rx), ["catalogo", "Table a @0"]);
        request_branch(n, None, tb("a"));
        assert_eq!(sent(&rx2), ["Table a @0"]);
        std::thread::spawn(move || {
            bind(911);
            finish_branch(n, &tb("a"), tables(&["vecchia"], false));
            gone(n, 911, "chiusa");
        })
        .join()
        .unwrap();
        assert_eq!(items(&ready(n).unwrap(), 0), Load::Loading);
        std::thread::spawn(move || {
            bind(912);
            finish_branch(n, &tb("a"), tables(&["nuova"], false));
            finish_branch(n, &tb("a"), Err("doppia".into()));
        })
        .join()
        .unwrap();
        assert!(ready(n).unwrap().find_table(None, "nuova").is_some());
        // Il thread finisce: i rami in lettura diventano errori, gli altri restano.
        request_branch(n, None, co("a", "nuova"));
        request_branch(n, None, tb("b"));
        worker_end(n, 912, Instant::now());
        let c = ready(n).unwrap();
        assert!(matches!(c.schemas[0].columns_of("nuova"), Load::Failed(_)));
        assert!(matches!(&items(&c, 1), Load::Failed(_)));
        // Connessione chiusa e nessuna stringa per riaprirla: errore sul ramo, non un'attesa.
        request_branch(n, None, tb("b"));
        assert!(matches!(&items(&ready(n).unwrap(), 1), Load::Failed(_)));
    }

    /// ODBC reale: catalogo di una cartella di CSV con il driver di testo di Access (se c'è). Un
    /// solo livello senza nome, con le tabelle a pagine e filtrate; le colonne solo della tabella
    /// aperta.
    #[cfg(windows)]
    #[test]
    fn csv_catalog_with_text_driver_if_installed() {
        let Some(driver) = super::super::drivers().unwrap_or_default().into_iter().find(|d| d.starts_with("Microsoft Access Text Driver")) else {
            eprintln!("driver di testo non installato: test saltato");
            return;
        };
        let dir = std::env::temp_dir().join(format!("spritzer-sqlcat-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("clienti.csv"), "id,nome\n1,uno\n").unwrap();
        std::fs::write(dir.join("ordini.csv"), "id,cliente,importo\n1,1,2.5\n").unwrap();
        // Nomi che il carattere jolly `_` confonde.
        std::fs::write(dir.join("my_t.csv"), "giusta\n1\n").unwrap();
        std::fs::write(dir.join("myxt.csv"), "sbagliata\n1\n").unwrap();
        let cs = format!("Driver={{{driver}}};DBQ={};Extensions=csv", dir.display());
        let n = "test-catalogo-csv";
        request(n, Some(cs)).unwrap();
        let cat = wait_for(n, |_| true);
        assert_eq!(cat.schemas.len(), 1, "{cat:?}");
        let schema = cat.schemas[0].name.clone();
        let read = |b: Branch| {
            request_branch(n, None, b);
            wait_for(n, |c| !matches!(c.schemas[0].folder(ObjKind::Table).unwrap().items, Load::Unread | Load::Loading))
        };
        let cat = read(tb(&schema));
        assert_eq!(items(&cat, 0).ready().unwrap_or_else(|| panic!("{cat:?}")).len(), 4);
        assert!(cat.schemas[0].columns.is_empty());
        let columns = |table: &str| {
            request_branch(n, None, co(&schema, table));
            let cat = wait_for(n, |c| !matches!(c.schemas[0].columns_of(table), Load::Unread | Load::Loading));
            cat.schemas[0].columns_of(table).clone()
        };
        let names = |l: Load<Vec<crate::entity::sql_catalog::CatColumn>>| l.ready().unwrap_or_else(|| panic!("{l:?}")).iter().map(|c| c.name.clone()).collect::<Vec<_>>();
        assert_eq!(names(columns("ordini.csv")), ["id", "cliente", "importo"]);
        assert_eq!(names(columns("my_t.csv")), ["giusta"]);
        assert!(ready(n).unwrap().schemas[0].columns_of("clienti.csv").is_unread());
        // Filtro (senza distinguere maiuscole) e pagina oltre la fine.
        let cat = read(Branch::first(&schema, ObjKind::Table, "MY"));
        let got: Vec<String> = items(&cat, 0).ready().unwrap().iter().map(|o| o.name.clone()).collect();
        assert_eq!(got.len(), 2, "{got:?}");
        assert!(got.iter().all(|g| g.starts_with("my")));
        super::super::close(n);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
