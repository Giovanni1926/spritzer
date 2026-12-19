//! Vista «Modulo» dell'API explorer: un file `.http` (src/entity/http_file.rs) mostrato come
//! una schermata Request / Response alla Postman, disegnata con Direct2D nei colori del tema.
//!
//! ```text
//! Richiesta: [Crea utente ▾]   Ambiente: [dev ▾]
//! [POST ▾] [ {{base}}/users?verbose=1                    ] [ Invia ]
//! Params(1) │ Header(2) │ Auth │ Body │ SOAP │ Variabili
//!   tabella chiave/valore, autenticazione, corpo, SOAP…
//! ═════════════════════ divisore trascinabile ═════════════════════
//! 201 Created   142 ms   1,2 KB                  [Copia] [Salva risposta…]
//! Body │ Header(8) │ Grezzo
//!   testo della risposta (sola lettura, selezionabile, Ctrl+F)
//! ```
//!
//! Il `Buffer` dell'editor resta l'unica fonte di verità: il Modulo lo rilegge quando cambia
//! versione e ogni modifica confermata (Invio, uscita dal campo, scelta da menu) lo riscrive col
//! testo canonico in un solo passo di annulla, così «Salva», `Ctrl+Z` e la conferma alla
//! chiusura funzionano come nel Sorgente. La risposta resta in memoria finché il pannello è
//! aperto. L'invio passa da `boundary::system::api_client` (thread + `Wake::Api`).

use super::editor::{self, Editor, KeyOut, TextDrag};
use crate::boundary::platform::gfx::{Draw, hex};
use crate::boundary::platform::window::{Answer, MessageKind, PromptColors, Window};
use crate::boundary::ui::header::CursorKind;
use crate::boundary::system::api_client;
use crate::boundary::ui::menu::{Menu, MenuItem};
use crate::entity::http_file::{self as hf, Auth, BodyKind, Envs, HttpFile, Request};
use crate::entity::i18n::{fill, tr};
use crate::entity::layout::Rect;
use crate::entity::soap::{self, Operation, Version};
use crate::entity::text::buffer::{Buffer, col_at, vcol};
use crate::entity::text::syntax::Lang;
use crate::entity::theme::Theme;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

const TOP_H: f32 = 32.0;
const NOTE_H: f32 = 24.0;
const LINE_H: f32 = 40.0;
const TABS_H: f32 = 30.0;
const ROW_H: f32 = 28.0;
const DIV_H: f32 = 7.0;
const SUM_H: f32 = 32.0;
const PAD: f32 = 10.0;
const DEL_W: f32 = 28.0;

/// Schede della richiesta.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tab {
    Params,
    Headers,
    Auth,
    Body,
    Soap,
    Vars,
}

impl Tab {
    const ALL: [Tab; 6] = [Tab::Params, Tab::Headers, Tab::Auth, Tab::Body, Tab::Soap, Tab::Vars];

    fn label(self) -> &'static str {
        match self {
            Tab::Params => "Params",
            Tab::Headers => "Header",
            Tab::Auth => "Auth",
            Tab::Body => "Body",
            Tab::Soap => "SOAP",
            Tab::Vars => "Variabili",
        }
    }

    /// Etichetta corta per i pannelli stretti.
    fn short(self) -> &'static str {
        match self {
            Tab::Params => "Par",
            Tab::Headers => "Hdr",
            Tab::Auth => "Auth",
            Tab::Body => "Body",
            Tab::Soap => "SOAP",
            Tab::Vars => "Var",
        }
    }
}

/// Schede della risposta.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RespTab {
    Body,
    Headers,
    Raw,
}

/// Cosa si sta modificando nel campo a una riga.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Target {
    Url,
    /// Cella della tabella della scheda `tab` (`col` 0 = chiave, 1 = valore); `row` = numero di
    /// righe → riga nuova.
    Cell { tab: Tab, row: usize, col: u8 },
    AuthUser,
    AuthPass,
    Token,
}

/// Campo a una riga in modifica (URL, celle, autenticazione): caret e selezione in byte.
struct Field {
    target: Target,
    text: String,
    caret: usize,
    anchor: usize,
    scroll: f32,
    /// Stati precedenti per `Ctrl+Z` dentro il campo.
    history: Vec<(String, usize)>,
}

impl Field {
    fn new(target: Target, text: String) -> Self {
        let n = text.len();
        Field { target, text, caret: n, anchor: n, scroll: 0.0, history: Vec::new() }
    }

    fn sel(&self) -> (usize, usize) {
        (self.caret.min(self.anchor), self.caret.max(self.anchor))
    }

    fn snapshot(&mut self) {
        if self.history.last().is_none_or(|(t, _)| *t != self.text) {
            self.history.push((self.text.clone(), self.caret));
        }
    }

    fn insert(&mut self, s: &str) {
        self.snapshot();
        let (a, b) = self.sel();
        let s: String = s.chars().filter(|c| *c != '\n' && *c != '\r').collect();
        self.text.replace_range(a..b, &s);
        self.caret = a + s.len();
        self.anchor = self.caret;
    }

    fn left(&self, p: usize, word: bool) -> usize {
        let t = &self.text[..p];
        if !word {
            return t.char_indices().next_back().map_or(0, |(i, _)| i);
        }
        let trimmed = t.trim_end_matches(|c: char| !c.is_alphanumeric());
        trimmed.rfind(|c: char| !c.is_alphanumeric()).map_or(0, |i| i + trimmed[i..].chars().next().map_or(1, char::len_utf8))
    }

    fn right(&self, p: usize, word: bool) -> usize {
        let t = &self.text[p..];
        if !word {
            return p + t.chars().next().map_or(0, char::len_utf8);
        }
        let skip = t.len() - t.trim_start_matches(|c: char| !c.is_alphanumeric()).len();
        let rest = &t[skip..];
        p + skip + rest.find(|c: char| !c.is_alphanumeric()).unwrap_or(rest.len())
    }
}

/// Elemento cliccabile della schermata.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Hit {
    ReqPicker,
    EnvPicker,
    Method,
    Url,
    Send,
    Tab(Tab),
    Cell { row: usize, col: u8 },
    DelRow(usize),
    AddRow,
    /// 0 nessuna, 1 Basic, 2 Bearer.
    AuthKind(u8),
    AuthUser,
    AuthPass,
    Token,
    BodyKind(BodyKind),
    Format,
    BodyText,
    Soap(Version),
    ImportWsdl,
    Op(usize),
    RespTab(RespTab),
    Copy,
    SaveResp,
    Divider,
    RespText,
    Content,
}

/// Risposta arrivata.
struct Resp {
    status: u32,
    reason: String,
    version: String,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
    elapsed_ms: u64,
    content_type: String,
    /// Corpo come testo (`None` se binario).
    text: Option<String>,
}

enum Net {
    Idle,
    Sending(u64),
    Done(Box<Resp>),
    Failed(String),
}

/// Menu aperto dal Modulo (per interpretare l'id scelto).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Pending {
    Method,
    Request,
    Env,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Drag {
    None,
    Divider,
    Field,
    Body(TextDrag),
    Resp(TextDrag),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Focus {
    None,
    Field,
    Body,
    Resp,
}

/// Cosa deve fare l'explorer dopo un evento del Modulo.
pub enum Out {
    None,
    /// Aprire un menu del tema con l'angolo in (x, y) DIP; la scelta torna con [`ApiForm::menu_chosen`].
    Menu(Menu, f32, f32),
    /// Catturare il mouse (trascinamento in corso).
    Capture,
    /// Rileggere l'albero (file creato).
    Refresh,
    /// Aprire un file nel pannello (ambienti).
    Open(PathBuf),
}

/// Finestra e tema per i dialoghi modali (WSDL, salvataggio della risposta, avvisi).
#[derive(Clone, Copy)]
pub struct Ui {
    pub win: Option<Window>,
    pub theme: &'static Theme,
}

impl Ui {
    fn colors(&self) -> PromptColors {
        let t = self.theme;
        PromptColors { bg: t.mantle, fg: t.fg, muted: t.muted, field: t.surface, accent: t.accent, warn: t.warn, err: t.err }
    }

    fn message(&self, text: &str, kind: MessageKind) -> Answer {
        match self.win {
            Some(w) => w.message(text, kind, self.colors()),
            None => Answer::Cancel,
        }
    }

    fn prompt(&self, title: &str, label: &str, initial: &str) -> Option<String> {
        self.win?.prompt(title, label, initial, self.colors())
    }
}

pub struct ApiForm {
    path: PathBuf,
    root: Option<PathBuf>,
    file: HttpFile,
    /// Versione del buffer letta in `file` (`u64::MAX` = mai letta).
    version: u64,
    index: usize,
    tab: Tab,
    resp_tab: RespTab,
    field: Option<Field>,
    focus: Focus,
    /// Area di testo del corpo e testo della richiesta che vi è caricato.
    body: Editor,
    body_src: Option<(usize, String)>,
    /// Testo della risposta (sola lettura).
    resp: Editor,
    net: Net,
    /// Rapporto altezza Request / area del Modulo.
    split: f32,
    req_scroll: f32,
    req_max_scroll: f32,
    envs: Envs,
    env: Option<String>,
    env_err: Option<String>,
    /// WSDL importato: sorgente e operazioni (o errore); `wsdl_loading` = scaricamento in corso.
    wsdl: Option<(String, Result<Vec<Operation>, String>)>,
    wsdl_loading: Option<u64>,
    pending: Option<Pending>,
    drag: Drag,
    hits: Vec<(Hit, Rect)>,
    area: Rect,
    cw: f32,
    ch: f32,
    pt: f32,
    /// Rettangolo del campo attivo all'ultimo disegno (per caret e mouse).
    field_rect: Rect,
    /// Console momentanea (nessun file): «Salva risposta» propone un «Salva con nome».
    console: Option<crate::entity::console::Console>,
}

impl Drop for ApiForm {
    fn drop(&mut self) {
        if let Net::Sending(id) = self.net {
            api_client::cancel(id);
        }
        if let Some(id) = self.wsdl_loading {
            api_client::cancel(id);
        }
    }
}

fn method_color(t: &Theme, m: &str) -> u32 {
    match m {
        "GET" => t.ok,
        "POST" => t.warn,
        "PUT" => t.ansi[4],
        "PATCH" => t.ansi[5],
        "DELETE" => t.err,
        _ => t.ansi[6],
    }
}

fn size_text(n: usize) -> String {
    let sep = |s: String| if crate::entity::i18n::lang() == crate::entity::i18n::Lang::It { s.replace('.', ",") } else { s };
    if n < 1024 {
        format!("{n} B")
    } else if n < 1024 * 1024 {
        sep(format!("{:.1} KB", n as f64 / 1024.0))
    } else {
        sep(format!("{:.1} MB", n as f64 / 1048576.0))
    }
}

fn lang_of(content_type: &str) -> Lang {
    let ct = content_type.to_ascii_lowercase();
    if ct.contains("json") {
        Lang::Json
    } else if ct.contains("xml") || ct.contains("html") {
        Lang::Html
    } else {
        Lang::Plain
    }
}

fn body_lang(k: BodyKind) -> Lang {
    match k {
        BodyKind::Json => Lang::Json,
        BodyKind::Xml => Lang::Html,
        _ => Lang::Plain,
    }
}

/// Estensione proposta per salvare la risposta.
fn response_ext(content_type: &str, binary: bool) -> &'static str {
    let ct = content_type.to_ascii_lowercase();
    if ct.contains("json") {
        "json"
    } else if ct.contains("xml") {
        "xml"
    } else if ct.contains("html") {
        "html"
    } else if ct.contains("png") {
        "png"
    } else if ct.contains("jpeg") {
        "jpg"
    } else if ct.contains("pdf") {
        "pdf"
    } else if binary {
        "bin"
    } else {
        "txt"
    }
}

impl ApiForm {
    pub fn new(path: &Path, root: Option<&Path>) -> Self {
        let mut f = ApiForm {
            path: path.to_path_buf(),
            root: root.map(Path::to_path_buf),
            file: HttpFile::default(),
            version: u64::MAX,
            index: 0,
            tab: Tab::Params,
            resp_tab: RespTab::Body,
            field: None,
            focus: Focus::None,
            body: Editor::scratch("", Lang::Plain, false),
            body_src: None,
            resp: Editor::scratch("", Lang::Plain, true),
            net: Net::Idle,
            split: 0.5,
            req_scroll: 0.0,
            req_max_scroll: 0.0,
            envs: Envs::default(),
            env: None,
            env_err: None,
            wsdl: None,
            wsdl_loading: None,
            pending: None,
            drag: Drag::None,
            hits: Vec::new(),
            area: editor::zero(),
            cw: 8.0,
            ch: 16.0,
            pt: 10.0,
            field_rect: editor::zero(),
            console: None,
        };
        f.load_envs();
        f.env = f.envs.names().into_iter().next();
        f
    }

    /// Modulo di una console momentanea (`None` = di un file).
    pub fn for_console(mut self, c: Option<crate::entity::console::Console>) -> Self {
        self.console = c;
        self
    }

    /// La console è stata salvata come file `path`: da qui è il Modulo di quel file.
    pub fn set_file(&mut self, path: &Path) {
        self.path = path.to_path_buf();
        self.console = None;
    }

    fn load_envs(&mut self) {
        let (envs, err) = hf::load_envs(&self.path, self.root.as_deref());
        self.envs = envs;
        self.env_err = err;
        if self.env.as_ref().is_some_and(|e| !self.envs.envs.contains_key(e)) {
            self.env = None;
        }
    }

    /// Variabili visibili dalla richiesta (file + ambiente scelto).
    fn vars(&self) -> BTreeMap<String, String> {
        let env = self.env.as_deref().map(|e| self.envs.vars(e)).unwrap_or_default();
        hf::scope(&self.file, &env)
    }

    // ---------- modello ----------

    /// Rilegge il buffer se è cambiato (Sorgente, annulla).
    fn sync(&mut self, buf: &Buffer) {
        if self.version == buf.version {
            return;
        }
        self.file = hf::parse(&buf.text());
        self.version = buf.version;
        self.index = self.index.min(self.file.requests.len().saturating_sub(1));
        // Il campo in modifica resta (il testo è suo); il corpo si ricarica se non è attivo.
        if self.focus != Focus::Body {
            self.body_src = None;
        }
    }

    fn req(&self) -> Option<&Request> {
        self.file.requests.get(self.index)
    }

    /// Richiesta da modificare (creata se il file non ne ha).
    fn req_mut(&mut self) -> &mut Request {
        if self.file.requests.is_empty() {
            self.file.requests.push(Request { sep: false, method: "GET".into(), ..Default::default() });
            self.index = 0;
        }
        let i = self.index.min(self.file.requests.len() - 1);
        &mut self.file.requests[i]
    }

    /// Riscrive il buffer col testo canonico (un passo di annulla).
    fn write(&mut self, buf: &mut Buffer) {
        buf.set_text(&hf::serialize(&self.file));
        self.version = buf.version;
    }

    /// Righe chiave/valore della scheda.
    fn rows(&self, tab: Tab) -> Vec<(String, String)> {
        match tab {
            Tab::Params => self.req().map(|r| hf::query_params(&r.url)).unwrap_or_default(),
            Tab::Headers => self.req().map(|r| r.headers.clone()).unwrap_or_default(),
            Tab::Vars => self.file.vars.clone(),
            _ => Vec::new(),
        }
    }

    fn set_rows(&mut self, tab: Tab, rows: Vec<(String, String)>) {
        match tab {
            Tab::Params => {
                let r = self.req_mut();
                r.url = hf::with_query(&r.url, &rows);
            }
            Tab::Headers => self.req_mut().headers = rows,
            Tab::Vars => self.file.vars = rows,
            _ => {}
        }
    }

    fn field_value(&self, target: Target) -> String {
        let auth = self.req().map(|r| hf::auth(&r.headers)).unwrap_or(Auth::None);
        match target {
            Target::Url => self.req().map(|r| r.url.clone()).unwrap_or_default(),
            Target::Cell { tab, row, col } => self.rows(tab).get(row).map(|(k, v)| if col == 0 { k.clone() } else { v.clone() }).unwrap_or_default(),
            Target::AuthUser => match auth {
                Auth::Basic { user, .. } => user,
                _ => String::new(),
            },
            Target::AuthPass => match auth {
                Auth::Basic { pass, .. } => pass,
                _ => String::new(),
            },
            Target::Token => match auth {
                Auth::Bearer { token } => token,
                _ => String::new(),
            },
        }
    }

    /// Porta nel modello il campo in modifica e lo chiude.
    fn commit_field(&mut self, buf: &mut Buffer) {
        let Some(f) = self.field.take() else { return };
        if self.focus == Focus::Field {
            self.focus = Focus::None;
        }
        if f.text == self.field_value(f.target) {
            return;
        }
        let text = f.text;
        match f.target {
            Target::Url => self.req_mut().url = text.trim().to_string(),
            Target::Cell { tab, row, col } => {
                let mut rows = self.rows(tab);
                if row >= rows.len() {
                    if text.trim().is_empty() {
                        return;
                    }
                    rows.push(Default::default());
                }
                let last = rows.len() - 1;
                let r = &mut rows[row.min(last)];
                if col == 0 {
                    r.0 = text.trim().to_string();
                } else {
                    r.1 = text;
                }
                self.set_rows(tab, rows);
            }
            Target::AuthUser | Target::AuthPass | Target::Token => {
                let r = self.req_mut();
                let a = match (hf::auth(&r.headers), f.target) {
                    (Auth::Basic { pass, .. }, Target::AuthUser) => Auth::Basic { user: text.trim().to_string(), pass },
                    (Auth::Basic { user, .. }, Target::AuthPass) => Auth::Basic { user, pass: text.trim().to_string() },
                    (_, Target::Token) => Auth::Bearer { token: text.trim().to_string() },
                    (a, _) => a,
                };
                hf::set_auth(&mut r.headers, &a);
            }
        }
        self.write(buf);
    }

    /// Porta nel modello il testo del corpo, se l'area di testo (caricata con il corpo di questa
    /// richiesta) è stata modificata.
    fn commit_body(&mut self, buf: &mut Buffer) {
        let Some((i, src)) = &self.body_src else { return };
        let text = self.body.buf.text();
        if *i != self.index || text.trim_end() == src.trim_end() {
            return;
        }
        self.req_mut().body = text.trim_end().to_string();
        self.body_src = Some((self.index, self.req().map(|r| r.body.clone()).unwrap_or_default()));
        self.write(buf);
    }

    /// Porta nel buffer tutto ciò che è ancora nei campi (prima di salvare, inviare, cambiare vista).
    pub fn commit(&mut self, buf: &mut Buffer) {
        self.sync(buf);
        self.commit_field(buf);
        if self.focus == Focus::Body {
            self.commit_body(buf);
        }
    }

    // ---------- invio ----------

    /// Invia la richiesta mostrata (variabili risolte).
    pub fn send(&mut self, buf: &mut Buffer) {
        self.commit(buf);
        if let Net::Sending(id) = self.net {
            api_client::cancel(id);
        }
        self.net = match self.prepare() {
            Ok(call) => Net::Sending(api_client::start(call)),
            Err(e) => Net::Failed(e),
        };
        self.resp_tab = RespTab::Body;
        self.load_resp_view();
    }

    /// Seleziona la richiesta `i` (Ctrl+Invio nel Sorgente).
    pub fn select(&mut self, buf: &Buffer, i: usize) {
        self.sync(buf);
        if i != self.index {
            self.field = None;
            self.focus = Focus::None;
            self.index = i.min(self.file.requests.len().saturating_sub(1));
            self.body_src = None;
        }
    }

    fn prepare(&self) -> Result<api_client::Request, String> {
        let r = self.req().filter(|r| !r.url.trim().is_empty()).ok_or_else(|| tr("La richiesta non ha un URL.").to_string())?;
        let vars = self.vars();
        let mut missing = Vec::new();
        let mut res = |s: &str| match hf::resolve(s, &vars) {
            Ok(v) => v,
            Err(m) => {
                for x in m {
                    if !missing.contains(&x) {
                        missing.push(x);
                    }
                }
                s.to_string()
            }
        };
        let mut url = res(r.url.trim());
        let headers: Vec<(String, String)> = r
            .headers
            .iter()
            .map(|(k, v)| {
                let v = res(v);
                let v = if k.eq_ignore_ascii_case("Authorization") { hf::wire_authorization(&v) } else { v };
                (k.clone(), v)
            })
            .collect();
        // `< ./file.json`: corpo letto da un file accanto alla richiesta.
        let body = match r.body.trim().strip_prefix("< ").filter(|p| !p.contains('\n')) {
            Some(p) => {
                let p = self.path.parent().map(|d| d.join(p.trim())).unwrap_or_else(|| PathBuf::from(p.trim()));
                std::fs::read(&p).map_err(|e| fill("Corpo non leggibile da {}: {}", &[&p.display().to_string(), &e.to_string()]))?
            }
            None => res(&r.body).into_bytes(),
        };
        if !missing.is_empty() {
            return Err(fill("Variabili non definite: {}", &[&missing.join(", ")]));
        }
        if !url.contains("://") {
            url = format!("http://{url}");
        }
        Ok(api_client::call(if r.method.is_empty() { "GET" } else { &r.method }, &url, headers, body))
    }

    /// Una risposta è arrivata (`Wake::Api`): la prende se è di questo Modulo.
    pub fn on_reply(&mut self) {
        if let Net::Sending(id) = self.net
            && let Some(res) = api_client::take(id)
        {
            self.net = match res {
                Ok(r) => {
                    let content_type = r.header("Content-Type").unwrap_or("").to_string();
                    let head = &r.body[..r.body.len().min(8000)];
                    let text = if head.contains(&0) { None } else { String::from_utf8(r.body.clone()).ok() };
                    Net::Done(Box::new(Resp { status: r.status, reason: r.reason, version: r.version, headers: r.headers, body: r.body, elapsed_ms: r.elapsed_ms, content_type, text }))
                }
                Err(e) => Net::Failed(e),
            };
            self.load_resp_view();
        }
        if let Some(id) = self.wsdl_loading
            && let Some(res) = api_client::take(id)
        {
            self.wsdl_loading = None;
            let src = self.wsdl.as_ref().map(|w| w.0.clone()).unwrap_or_default();
            let ops = match res {
                Ok(r) if (200..300).contains(&r.status) => soap::parse_wsdl(&String::from_utf8_lossy(&r.body)),
                Ok(r) => Err(format!("HTTP {} {}", r.status, r.reason)),
                Err(e) => Err(e),
            };
            self.wsdl = Some((src, ops));
        }
    }

    /// Testo della risposta per la scheda scelta.
    fn load_resp_view(&mut self) {
        let (text, lang) = match &self.net {
            Net::Done(r) => match self.resp_tab {
                RespTab::Body => match &r.text {
                    Some(t) => (hf::pretty(&r.content_type, t), lang_of(&r.content_type)),
                    None => (
                        fill("{} byte di dati binari ({}): «Salva risposta…» li scrive su file.", &[&r.body.len().to_string(), &r.content_type]),
                        Lang::Plain,
                    ),
                },
                RespTab::Headers => {
                    let w = r.headers.iter().map(|(k, _)| k.chars().count()).max().unwrap_or(0);
                    (r.headers.iter().map(|(k, v)| format!("{k}:{}{v}", " ".repeat(w + 2 - k.chars().count()))).collect::<Vec<_>>().join("\n"), Lang::Yaml)
                }
                RespTab::Raw => {
                    let mut s = format!("{} {} {}\n", r.version, r.status, r.reason);
                    for (k, v) in &r.headers {
                        s.push_str(&format!("{k}: {v}\n"));
                    }
                    s.push('\n');
                    s.push_str(&r.text.clone().unwrap_or_else(|| String::from_utf8_lossy(&r.body).into_owned()));
                    (s, Lang::Plain)
                }
            },
            Net::Failed(e) => (e.clone(), Lang::Plain),
            _ => (String::new(), Lang::Plain),
        };
        self.resp.replace_text(&text, lang);
    }

    // ---------- azioni ----------

    fn set_auth_kind(&mut self, k: u8, buf: &mut Buffer) {
        let r = self.req_mut();
        let a = match (k, hf::auth(&r.headers)) {
            (0, _) => Auth::None,
            (1, a @ Auth::Basic { .. }) => a,
            (1, _) => Auth::Basic { user: String::new(), pass: String::new() },
            (_, a @ Auth::Bearer { .. }) => a,
            _ => Auth::Bearer { token: String::new() },
        };
        hf::set_auth(&mut r.headers, &a);
        self.write(buf);
    }

    fn set_body_kind(&mut self, k: BodyKind, buf: &mut Buffer) {
        self.commit_body(buf);
        let r = self.req_mut();
        r.set_header("Content-Type", k.content_type());
        self.body_src = None;
        self.write(buf);
    }

    fn format_body(&mut self, buf: &mut Buffer) {
        self.commit_body(buf);
        let Some(r) = self.req() else { return };
        let formatted = match BodyKind::of(r.header("Content-Type"), &r.body) {
            BodyKind::Json => hf::format_json(&r.body),
            BodyKind::Xml => Some(hf::indent_xml(&r.body)),
            _ => None,
        };
        if let Some(f) = formatted.filter(|f| *f != r.body) {
            self.req_mut().body = f;
            self.body_src = None;
            self.write(buf);
        }
    }

    fn set_soap_version(&mut self, v: Version, buf: &mut Buffer) {
        self.commit_body(buf);
        let r = self.req_mut();
        if soap::version(&r.headers).is_some() {
            soap::switch_version(r, v);
        } else {
            r.method = "POST".into();
            soap::set_headers(&mut r.headers, v, "");
        }
        self.body_src = None;
        self.write(buf);
    }

    fn apply_op(&mut self, i: usize, buf: &mut Buffer) {
        let Some(op) = self.wsdl.as_ref().and_then(|w| w.1.as_ref().ok()).and_then(|ops| ops.get(i)).cloned() else { return };
        let r = self.req_mut();
        let v = soap::version(&r.headers).filter(|v| op.versions.contains(v)).unwrap_or(op.versions[0]);
        soap::apply(r, v, &op);
        self.body_src = None;
        self.write(buf);
        self.tab = Tab::Body;
    }

    fn import_wsdl(&mut self, ui: Ui) {
        let initial = match &self.wsdl {
            Some((src, _)) => src.clone(),
            None => {
                let url = self.req().map(|r| r.url.clone()).unwrap_or_default();
                soap::wsdl_url(&hf::resolve(&url, &self.vars()).unwrap_or(url))
            }
        };
        let Some(src) = ui.prompt("Importa WSDL", "URL o file del WSDL (relativo alla cartella della richiesta)", &initial) else { return };
        let src = src.trim().to_string();
        if src.is_empty() {
            return;
        }
        let lower = src.to_ascii_lowercase();
        if lower.starts_with("http://") || lower.starts_with("https://") {
            if let Some(id) = self.wsdl_loading.take() {
                api_client::cancel(id);
            }
            self.wsdl_loading = Some(api_client::start(api_client::call("GET", &src, Vec::new(), Vec::new())));
            self.wsdl = Some((src, Ok(Vec::new())));
        } else {
            let p = self.path.parent().map(|d| d.join(&src)).unwrap_or_else(|| PathBuf::from(&src));
            let ops = std::fs::read_to_string(&p).map_err(|e| e.to_string()).and_then(|x| soap::parse_wsdl(&x));
            self.wsdl = Some((src, ops));
        }
    }

    fn copy_response(&self) {
        // Errore di rete (o di preparazione): si copia sempre per intero.
        let text = match &self.net {
            Net::Failed(e) => e.clone(),
            _ => self.resp.buf.text(),
        };
        if !text.is_empty() {
            editor::clipboard_set(&text);
        }
    }

    fn save_response(&mut self, ui: Ui) -> Out {
        let Net::Done(r) = &self.net else { return Out::None };
        let stem = match self.console {
            Some(c) => c.suggested_name().rsplit_once('.').map_or_else(|| "risposta".into(), |(s, _)| s.to_string()),
            None => self.path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "risposta".into()),
        };
        let proposed = format!("{stem}.response.{}", response_ext(&r.content_type, r.text.is_none()));
        let bytes = match &r.text {
            Some(t) => hf::pretty(&r.content_type, t).into_bytes(),
            None => r.body.clone(),
        };
        // Console: non c'è un file accanto a cui scrivere, «Salva con nome» nella cartella del
        // workspace.
        if self.console.is_some() {
            let Some(w) = ui.win else { return Out::None };
            let dir = self.path.parent().map(|d| d.to_string_lossy().into_owned()).unwrap_or_default();
            let Some(path) = w.save_file("Salva risposta", &dir, &proposed) else { return Out::None };
            return match editor::write_atomic(Path::new(&path), &bytes) {
                Ok(()) => Out::Refresh,
                Err(e) => {
                    ui.message(&fill("Salvataggio non riuscito:\n{}", &[&e.to_string()]), MessageKind::Error);
                    Out::None
                }
            };
        }
        let Some(name) = ui.prompt("Salva risposta", "Nome del file (accanto alla richiesta)", &proposed) else { return Out::None };
        let name = name.trim();
        if name.is_empty() || name.contains(['/', '\\', ':', '*', '?', '"', '<', '>', '|']) {
            ui.message(&fill("Nome di file non valido: «{}»", &[name]), MessageKind::Warning);
            return Out::None;
        }
        let path = self.path.parent().map(|d| d.join(name)).unwrap_or_else(|| PathBuf::from(name));
        if path.exists() && ui.message(&fill("«{}» esiste già. Sostituirlo?", &[name]), MessageKind::YesNo) != Answer::Yes {
            return Out::None;
        }
        match editor::write_atomic(&path, &bytes) {
            Ok(()) => Out::Refresh,
            Err(e) => {
                ui.message(&fill("Salvataggio non riuscito:\n{}", &[&e.to_string()]), MessageKind::Error);
                Out::None
            }
        }
    }

    // ---------- menu ----------

    fn rect_of(&self, h: Hit) -> Rect {
        self.hits.iter().find(|(x, _)| *x == h).map_or(self.area, |(_, r)| *r)
    }

    fn open_menu(&mut self, p: Pending) -> Out {
        let (anchor, items) = match p {
            Pending::Method => (Hit::Method, hf::METHODS.iter().enumerate().map(|(i, m)| MenuItem::new(i as u32 + 1, m)).collect()),
            Pending::Request => {
                let mut items: Vec<MenuItem> = self.file.requests.iter().enumerate().map(|(i, r)| MenuItem::new(i as u32 + 1, &r.label())).collect();
                items.push(MenuItem::separator());
                items.push(MenuItem::new(1000, "Nuova richiesta"));
                (Hit::ReqPicker, items)
            }
            Pending::Env => {
                self.load_envs();
                let mut items = vec![MenuItem::new(1, "Nessun ambiente")];
                items.extend(self.envs.names().iter().enumerate().map(|(i, n)| MenuItem::new(10 + i as u32, n)));
                items.push(MenuItem::separator());
                if self.envs.files.is_empty() {
                    items.push(MenuItem::new(3, "Crea http-client.env.json"));
                } else {
                    items.push(MenuItem::new(2, "Apri http-client.env.json"));
                }
                (Hit::EnvPicker, items)
            }
        };
        self.pending = Some(p);
        let r = self.rect_of(anchor);
        Out::Menu(Menu { items }, r.x, r.y + r.h)
    }

    /// Voce scelta nel menu aperto dal Modulo.
    pub fn menu_chosen(&mut self, id: u32, buf: &mut Buffer) -> Out {
        self.sync(buf);
        match self.pending.take() {
            Some(Pending::Method) => {
                if let Some(m) = (id as usize).checked_sub(1).and_then(|i| hf::METHODS.get(i)) {
                    self.req_mut().method = m.to_string();
                    self.write(buf);
                }
            }
            Some(Pending::Request) => {
                self.field = None;
                self.body_src = None;
                if id == 1000 {
                    let mut r = Request::new();
                    r.title = tr("Nuova richiesta").to_string();
                    self.file.requests.push(r);
                    self.index = self.file.requests.len() - 1;
                    self.write(buf);
                } else if let Some(i) = (id as usize).checked_sub(1).filter(|i| *i < self.file.requests.len()) {
                    self.index = i;
                }
            }
            Some(Pending::Env) => match id {
                1 => self.env = None,
                2 => return self.envs.files.first().cloned().map_or(Out::None, Out::Open),
                3 => {
                    let p = self.path.parent().unwrap_or(Path::new(".")).join(hf::ENV_FILE);
                    if !p.exists() {
                        let _ = editor::write_atomic(&p, b"{\n  \"dev\": {\n    \"base\": \"http://localhost:8080\"\n  },\n  \"prod\": {\n    \"base\": \"https://api.example.com\"\n  }\n}\n");
                    }
                    return Out::Open(p);
                }
                n => self.env = self.envs.names().get(n.saturating_sub(10) as usize).cloned(),
            },
            None => {}
        }
        Out::None
    }

    // ---------- mouse ----------

    fn hit_at(&self, x: f32, y: f32) -> Option<Hit> {
        self.hits.iter().rev().find(|(_, r)| r.contains(x, y)).map(|(h, _)| *h)
    }

    fn field_target(&self, h: Hit) -> Option<Target> {
        Some(match h {
            Hit::Url => Target::Url,
            Hit::Cell { row, col } => Target::Cell { tab: self.tab, row, col },
            Hit::AddRow => Target::Cell { tab: self.tab, row: self.rows(self.tab).len(), col: 0 },
            Hit::AuthUser => Target::AuthUser,
            Hit::AuthPass => Target::AuthPass,
            Hit::Token => Target::Token,
            _ => return None,
        })
    }

    /// Byte del campo sotto la x.
    fn field_pos(&self, f: &Field, x: f32) -> usize {
        let v = ((x - self.field_rect.x - 8.0 + f.scroll) / self.cw.max(1.0)).round().max(0.0) as usize;
        col_at(&f.text, v)
    }

    /// Pressione del tasto sinistro nel Modulo.
    pub fn mouse_down(&mut self, x: f32, y: f32, shift: bool, buf: &mut Buffer, ui: Ui) -> Out {
        self.sync(buf);
        let hit = self.hit_at(x, y);
        let target = hit.and_then(|h| self.field_target(h));
        // Click sul campo già in modifica: sposta il caret o seleziona.
        if let (Some(t), Some(f)) = (target, &self.field)
            && (f.target == t || (hit == Some(Hit::AddRow) && matches!(f.target, Target::Cell { row, .. } if row >= self.rows(self.tab).len())))
        {
            let p = self.field_pos(f, x);
            let f = self.field.as_mut().unwrap();
            f.caret = p;
            if !shift {
                f.anchor = p;
            }
            self.focus = Focus::Field;
            self.drag = Drag::Field;
            return Out::Capture;
        }
        self.commit_field(buf);
        if self.focus == Focus::Body && hit != Some(Hit::BodyText) {
            self.commit_body(buf);
        }
        if let Some(t) = target {
            // Il commit può aver cambiato le righe: la cella nuova resta quella cliccata.
            let text = self.field_value(t);
            let mut f = Field::new(t, text);
            if let Some((_, r)) = self.hits.iter().find(|(h, _)| Some(*h) == hit) {
                self.field_rect = *r;
                let p = self.field_pos(&f, x);
                f.caret = p;
                f.anchor = p;
            }
            self.field = Some(f);
            self.focus = Focus::Field;
            self.drag = Drag::Field;
            return Out::Capture;
        }
        self.focus = Focus::None;
        let Some(hit) = hit else { return Out::None };
        match hit {
            Hit::ReqPicker => return self.open_menu(Pending::Request),
            Hit::EnvPicker => return self.open_menu(Pending::Env),
            Hit::Method => return self.open_menu(Pending::Method),
            Hit::Send => {
                if let Net::Sending(id) = self.net {
                    api_client::cancel(id);
                    self.net = Net::Idle;
                    self.load_resp_view();
                } else {
                    self.send(buf);
                }
            }
            Hit::Tab(t) => {
                self.tab = t;
                self.req_scroll = 0.0;
            }
            Hit::DelRow(i) => {
                let mut rows = self.rows(self.tab);
                if i < rows.len() {
                    rows.remove(i);
                    self.set_rows(self.tab, rows);
                    self.write(buf);
                }
            }
            Hit::AuthKind(k) => self.set_auth_kind(k, buf),
            Hit::BodyKind(k) => self.set_body_kind(k, buf),
            Hit::Format => self.format_body(buf),
            Hit::BodyText => {
                self.focus = Focus::Body;
                if let Some(d) = self.body.text_mouse_down(x, y, shift) {
                    self.drag = Drag::Body(d);
                    return Out::Capture;
                }
            }
            Hit::Soap(v) => self.set_soap_version(v, buf),
            Hit::ImportWsdl => self.import_wsdl(ui),
            Hit::Op(i) => self.apply_op(i, buf),
            Hit::RespTab(t) => {
                self.resp_tab = t;
                self.load_resp_view();
            }
            Hit::Copy => self.copy_response(),
            Hit::SaveResp => return self.save_response(ui),
            Hit::Divider => {
                self.drag = Drag::Divider;
                return Out::Capture;
            }
            Hit::RespText => {
                self.focus = Focus::Resp;
                if let Some(d) = self.resp.text_mouse_down(x, y, shift) {
                    self.drag = Drag::Resp(d);
                    return Out::Capture;
                }
            }
            _ => {}
        }
        Out::None
    }

    pub fn double_click(&mut self, x: f32, y: f32) {
        match self.hit_at(x, y) {
            Some(Hit::BodyText) => {
                let p = self.body.pos_at(x, y);
                self.body.buf.select_word(p);
            }
            Some(Hit::RespText) => {
                let p = self.resp.pos_at(x, y);
                self.resp.buf.select_word(p);
            }
            _ => {
                if let Some(f) = &mut self.field {
                    f.anchor = 0;
                    f.caret = f.text.len();
                }
            }
        }
    }

    pub fn mouse_drag(&mut self, x: f32, y: f32) {
        match self.drag {
            Drag::Divider => {
                if self.area.h > 0.0 {
                    self.split = ((y - self.area.y) / self.area.h).clamp(0.15, 0.85);
                }
            }
            Drag::Field => {
                if let Some(f) = &self.field {
                    let p = self.field_pos(f, x);
                    if let Some(f) = &mut self.field {
                        f.caret = p;
                    }
                }
            }
            Drag::Body(d) => self.body.text_mouse_drag(d, x, y),
            Drag::Resp(d) => self.resp.text_mouse_drag(d, x, y),
            Drag::None => {}
        }
    }

    pub fn mouse_up(&mut self) {
        self.drag = Drag::None;
    }

    pub fn wheel(&mut self, x: f32, y: f32, delta: i32, horizontal: bool) {
        match self.hit_at(x, y) {
            Some(Hit::BodyText) => self.body.wheel(x, y, delta, horizontal),
            Some(Hit::RespText) => self.resp.wheel(x, y, delta, horizontal),
            _ => {
                self.req_scroll = (self.req_scroll - delta as f32 / 120.0 * ROW_H * 2.0).clamp(0.0, self.req_max_scroll);
            }
        }
    }

    pub fn cursor_at(&self, x: f32, y: f32) -> CursorKind {
        match self.hit_at(x, y) {
            Some(Hit::Url | Hit::Cell { .. } | Hit::AuthUser | Hit::AuthPass | Hit::Token) => CursorKind::IBeam,
            Some(Hit::BodyText) if self.body.over_text(x, y) => CursorKind::IBeam,
            Some(Hit::RespText) if self.resp.over_text(x, y) => CursorKind::IBeam,
            Some(Hit::Divider) => CursorKind::SizeNS,
            Some(Hit::Content | Hit::BodyText | Hit::RespText) | None => CursorKind::Arrow,
            Some(_) => CursorKind::Hand,
        }
    }

    /// Pulsante sotto il punto e testo (tradotto) del suo tooltip, con gli stessi rettangoli dei
    /// click: le icone e i pulsanti con una scorciatoia o un effetto non ovvio.
    pub fn tooltip_at(&self, x: f32, y: f32) -> Option<(Rect, &'static str)> {
        let (h, r) = self.hits.iter().rev().find(|(_, r)| r.contains(x, y))?;
        let text = match h {
            Hit::Send if matches!(self.net, Net::Sending(_)) => "Annulla la richiesta in corso",
            Hit::Send => "Invia la richiesta (Ctrl+Invio)",
            Hit::Method => "Metodo HTTP",
            Hit::ReqPicker => "Scegli la richiesta del file",
            Hit::EnvPicker => "Scegli l'ambiente delle variabili",
            Hit::DelRow(_) => "Elimina la riga",
            Hit::Format => "Formatta il corpo",
            Hit::Copy if matches!(self.net, Net::Failed(_)) => "Copia l'errore negli appunti (Ctrl+C)",
            Hit::Copy => "Copia la risposta negli appunti",
            Hit::SaveResp => "Salva la risposta in un file",
            _ => return None,
        };
        Some((*r, crate::entity::i18n::tr(text)))
    }

    /// Identificativo dell'elemento sotto il punto (cambia → ridisegno per l'hover).
    pub fn hover_key(&self, x: f32, y: f32) -> u32 {
        let i = self.hits.iter().rposition(|(_, r)| r.contains(x, y)).map_or(0, |i| i as u32 + 1);
        // Sull'URL il suggerimento dipende dalla variabile sotto il mouse.
        let col = if self.hit_at(x, y) == Some(Hit::Url) { ((x - self.area.x) / self.cw.max(1.0)) as u32 } else { 0 };
        i * 1000 + col
    }

    // ---------- tastiera ----------

    /// Tasto premuto con il Modulo attivo.
    pub fn key(&mut self, vk: u16, ctrl: bool, shift: bool, alt: bool, buf: &mut Buffer) -> KeyOut {
        self.sync(buf);
        let typing = matches!(self.focus, Focus::Field | Focus::Body) || self.resp.find.as_ref().is_some_and(|f| f.active);
        if ctrl && alt {
            return if typing { KeyOut::Char } else { KeyOut::Done };
        }
        if alt {
            return KeyOut::Pass;
        }
        if ctrl {
            match vk {
                0x42 | 0xBC | 0xBB | 0xBD | 0x30 => return KeyOut::Pass,
                0x53 => {
                    self.commit(buf);
                    return KeyOut::Save;
                }
                0x57 => return KeyOut::Close,
                0x0D => {
                    self.send(buf);
                    return KeyOut::Done;
                }
                0x46 => {
                    // Ctrl+F: cerca nella risposta (o nel corpo se è lì la tastiera).
                    if self.focus == Focus::Body {
                        self.body.open_find();
                    } else {
                        self.focus = Focus::Resp;
                        self.resp.open_find();
                    }
                    return KeyOut::Done;
                }
                _ => {}
            }
        }
        match self.focus {
            Focus::Field => self.field_key(vk, ctrl, shift, buf),
            Focus::Body => match self.body.key(vk, ctrl, shift, alt) {
                KeyOut::Blur => {
                    self.commit_body(buf);
                    self.focus = Focus::None;
                    KeyOut::Done
                }
                o => o,
            },
            // Ctrl+C senza selezione davanti a un errore: copia l'errore intero.
            Focus::Resp if ctrl && vk == 0x43 && matches!(self.net, Net::Failed(_)) && self.resp.buf.selected_text().is_empty() => {
                self.copy_response();
                KeyOut::Done
            }
            Focus::Resp => match self.resp.key(vk, ctrl, shift, alt) {
                KeyOut::Blur => {
                    self.focus = Focus::None;
                    KeyOut::Done
                }
                o => o,
            },
            Focus::None => {
                match vk {
                    0x5A if ctrl && shift => {
                        buf.redo();
                    }
                    0x5A if ctrl => {
                        buf.undo();
                    }
                    0x59 if ctrl => {
                        buf.redo();
                    }
                    0x43 if ctrl && matches!(self.net, Net::Failed(_)) => self.copy_response(),
                    0x1B => return KeyOut::Blur,
                    _ => {}
                }
                KeyOut::Done
            }
        }
    }

    fn field_key(&mut self, vk: u16, ctrl: bool, shift: bool, buf: &mut Buffer) -> KeyOut {
        let Some(f) = self.field.as_mut() else {
            self.focus = Focus::None;
            return KeyOut::Done;
        };
        let mv = |f: &mut Field, p: usize| {
            f.caret = p;
            if !shift {
                f.anchor = p;
            }
        };
        match vk {
            0x1B => {
                self.field = None;
                self.focus = Focus::None;
            }
            0x0D => self.commit_field(buf),
            0x09 => {
                let (target, empty) = (f.target, f.text.trim().is_empty());
                let next = match target {
                    Target::Cell { tab, row, col } => {
                        if shift {
                            if col == 1 { Some(Target::Cell { tab, row, col: 0 }) } else { row.checked_sub(1).map(|row| Target::Cell { tab, row, col: 1 }) }
                        } else if col == 0 {
                            Some(Target::Cell { tab, row, col: 1 })
                        } else {
                            Some(Target::Cell { tab, row: row + 1, col: 0 })
                        }
                    }
                    Target::AuthUser if !shift => Some(Target::AuthPass),
                    Target::AuthPass if shift => Some(Target::AuthUser),
                    _ => None,
                };
                let new_row_empty = matches!(target, Target::Cell { row, col: 0, .. } if empty && row >= self.rows(self.tab).len());
                self.commit_field(buf);
                if let Some(t) = next.filter(|_| !new_row_empty) {
                    let rows = self.rows(self.tab).len();
                    // Dopo l'ultima riga si apre la riga nuova (una sola).
                    let t = match t {
                        Target::Cell { tab, row, col } if row > rows => Target::Cell { tab, row: rows, col },
                        t => t,
                    };
                    self.field = Some(Field::new(t, self.field_value(t)));
                    if let Some(f) = &mut self.field {
                        f.anchor = 0;
                    }
                    self.focus = Focus::Field;
                }
            }
            0x25 => {
                let p = if f.caret != f.anchor && !shift && !ctrl { f.sel().0 } else { f.left(f.caret, ctrl) };
                mv(f, p);
            }
            0x27 => {
                let p = if f.caret != f.anchor && !shift && !ctrl { f.sel().1 } else { f.right(f.caret, ctrl) };
                mv(f, p);
            }
            0x24 => mv(f, 0),
            0x23 => {
                let n = f.text.len();
                mv(f, n);
            }
            0x08 => {
                if f.caret == f.anchor {
                    f.anchor = f.left(f.caret, ctrl);
                }
                f.insert("");
            }
            0x2E => {
                if f.caret == f.anchor {
                    f.anchor = f.right(f.caret, ctrl);
                }
                f.insert("");
            }
            0x41 if ctrl => {
                f.anchor = 0;
                f.caret = f.text.len();
            }
            0x43 | 0x58 if ctrl => {
                let (a, b) = f.sel();
                if a < b {
                    editor::clipboard_set(&f.text[a..b]);
                    if vk == 0x58 {
                        f.insert("");
                    }
                }
            }
            0x56 if ctrl => {
                if let Some(t) = editor::clipboard_get() {
                    f.insert(t.trim_end_matches(['\r', '\n']));
                }
            }
            0x5A if ctrl => {
                if let Some((t, c)) = f.history.pop() {
                    f.text = t;
                    f.caret = c.min(f.text.len());
                    f.anchor = f.caret;
                }
            }
            _ if ctrl => {}
            0x20 | 0x30..=0x5A | 0x60..=0x6F | 0xBA..=0xE2 => return KeyOut::Char,
            _ => {}
        }
        KeyOut::Done
    }

    /// Unità UTF-16 di `WM_CHAR`.
    pub fn char_unit(&mut self, unit: u16) {
        match self.focus {
            Focus::Field => {
                if let (Some(f), Some(c)) = (self.field.as_mut(), char::from_u32(unit as u32))
                    && !c.is_control()
                {
                    f.insert(c.encode_utf8(&mut [0; 4]));
                }
            }
            Focus::Body => self.body.char_unit(unit),
            Focus::Resp => self.resp.char_unit(unit),
            Focus::None => {}
        }
    }

    /// Caret per la finestra dell'IME.
    pub fn caret_point(&self) -> Option<(f32, f32, f32)> {
        match self.focus {
            Focus::Field => {
                let f = self.field.as_ref()?;
                let r = self.field_rect;
                let x = r.x + 8.0 - f.scroll + vcol(&f.text, f.caret) as f32 * self.cw;
                Some((x, r.y + 3.0, r.h - 6.0))
            }
            Focus::Body => self.body.text_caret(),
            _ => None,
        }
    }

    /// Riassunto per la barra di stato dell'editor.
    pub fn status_text(&self) -> String {
        let Some(r) = self.req() else { return tr("Nessuna richiesta").to_string() };
        let mut parts = vec![if r.method.is_empty() { "GET".to_string() } else { r.method.clone() }];
        if let Some(v) = soap::version(&r.headers) {
            parts.push(v.label().to_string());
        } else {
            let k = BodyKind::of(r.header("Content-Type"), &r.body);
            if k != BodyKind::None {
                parts.push(tr(k.label()).to_string());
            }
        }
        parts.push(fill("{} header", &[&r.headers.len().to_string()]));
        if let Some(e) = &self.env {
            parts.push(e.clone());
        }
        parts.join("  ·  ")
    }

    // ---------- disegno ----------

    fn hit(&mut self, h: Hit, r: Rect) {
        self.hits.push((h, r));
    }

    /// Pulsante: `style` 0 normale, 1 scelto (chip), 2 principale (accento).
    #[allow(clippy::too_many_arguments)]
    fn button(&mut self, d: &mut Draw, t: &Theme, h: Hit, r: Rect, label: &str, style: u8, hover: Option<(f32, f32)>) {
        let hov = hover.is_some_and(|(x, y)| r.contains(x, y));
        let (bg, fg) = match style {
            2 => (Some(hex(t.accent).with_alpha(if hov { 1.0 } else { 0.9 })), hex(t.bg)),
            1 => (Some(hex(t.surface)), hex(t.fg)),
            _ => (hov.then(|| hex(t.surface).with_alpha(0.6)), hex(if hov { t.fg } else { t.muted })),
        };
        if let Some(bg) = bg {
            d.fill_round(r.x, r.y, r.w, r.h, 4.0, bg);
        }
        if style == 0 {
            d.outline(r.x, r.y, r.w, r.h, hex(t.surface), 1.0);
        }
        let lw = d.r.ui_text_width(label);
        d.ui_text(label, r.x + ((r.w - lw) / 2.0).max(4.0), r.y + (r.h - 18.0) / 2.0, r.w - 4.0, r.h, fg);
        self.hit(h, r);
    }

    /// Larghezza di un pulsante con l'etichetta.
    fn bw(d: &Draw, label: &str) -> f32 {
        d.r.ui_text_width(label) + 20.0
    }

    /// Testo monospazio con le `{{variabili}}` colorate (definite: accento, mancanti: errore).
    #[allow(clippy::too_many_arguments)]
    fn mono_vars(&self, d: &mut Draw, text: &str, x0: f32, y: f32, w: f32, fg: u32, t: &Theme, vars: &BTreeMap<String, String>) {
        let mut last = 0;
        let draw = |d: &mut Draw, s: usize, e: usize, c: u32| {
            if s < e {
                let x = x0 + vcol(text, s) as f32 * self.cw;
                d.text_pt(&text[s..e], x, y, w + self.cw * (e - s) as f32, self.ch, hex(c), self.pt, false, false);
            }
        };
        for (s, e, name) in hf::var_spans(text) {
            draw(d, last, s, fg);
            let defined = vars.contains_key(&name) || hf::resolve(&format!("{{{{{name}}}}}"), &BTreeMap::new()).is_ok();
            draw(d, s, e, if defined { t.accent } else { t.err });
            last = e;
        }
        draw(d, last, text.len(), fg);
    }

    /// Campo a una riga: testo (o il campo in modifica con caret e selezione).
    #[allow(clippy::too_many_arguments)]
    fn draw_field(&mut self, d: &mut Draw, t: &Theme, h: Hit, r: Rect, value: &str, placeholder: &str, vars: &BTreeMap<String, String>, framed: bool) {
        let target = self.field_target(h);
        let active = self.field.as_ref().is_some_and(|f| Some(f.target) == target);
        if framed || active {
            d.fill(r.x, r.y, r.w, r.h, hex(t.bg));
            d.outline(r.x, r.y, r.w, r.h, hex(if active { t.accent } else { t.surface }), 1.0);
        }
        self.hit(h, r);
        d.push_clip(r.x + 2.0, r.y, (r.w - 4.0).max(0.0), r.h);
        let ty = r.y + (r.h - self.ch) / 2.0;
        if active {
            self.field_rect = r;
            let cw = self.cw;
            let view = (r.w - 16.0).max(cw);
            let f = self.field.as_mut().unwrap();
            let cx = vcol(&f.text, f.caret) as f32 * cw;
            if cx - f.scroll > view {
                f.scroll = cx - view;
            } else if cx < f.scroll {
                f.scroll = cx;
            }
            let (text, scroll, (a, b), caret) = (f.text.clone(), f.scroll, f.sel(), f.caret);
            let x0 = r.x + 8.0 - scroll;
            if a < b {
                let (c0, c1) = (vcol(&text, a), vcol(&text, b));
                d.fill(x0 + c0 as f32 * cw, r.y + 3.0, (c1 - c0) as f32 * cw, r.h - 6.0, hex(t.accent).with_alpha(0.3));
            }
            self.mono_vars(d, &text, x0, ty, r.w, t.fg, t, vars);
            let focused = self.focus == Focus::Field;
            if crate::boundary::ui::blink::show(focused) {
                d.fill(x0 + vcol(&text, caret) as f32 * cw - 0.5, r.y + 4.0, 1.5, r.h - 8.0, hex(if focused { t.cursor } else { t.muted }));
            }
        } else if value.is_empty() {
            d.ui_text(placeholder, r.x + 8.0, r.y + (r.h - 18.0) / 2.0, r.w - 12.0, r.h, hex(t.muted).with_alpha(0.7));
        } else {
            self.mono_vars(d, value, r.x + 8.0, ty, r.w - 12.0, t.fg, t, vars);
        }
        d.pop_clip();
    }

    /// Disegna il Modulo nel corpo dell'editor (sotto l'intestazione, sopra la barra di stato).
    #[allow(clippy::too_many_arguments)]
    pub fn draw(&mut self, d: &mut Draw, r: Rect, t: &Theme, focused: bool, hover: Option<(f32, f32)>, zoom: f32, buf: &mut Buffer) {
        self.sync(buf);
        self.hits.clear();
        self.area = r;
        self.pt = d.r.font_size() * zoom.min(1.6);
        let (adv, ch) = d.r.mono_metrics_pt(self.pt);
        self.cw = adv.max(1.0);
        self.ch = ch;
        let vars = self.vars();
        d.push_clip(r.x, r.y, r.w, r.h);
        d.fill(r.x, r.y, r.w, r.h, hex(t.bg));
        let mut y = r.y;

        // Selettori di richiesta (anche per aggiungerne) e ambiente.
        {
            d.fill(r.x, y, r.w, TOP_H, hex(t.mantle));
            let mut x = r.x + PAD;
            d.ui_text("Richiesta:", x, y + 7.0, 90.0, 18.0, hex(t.muted));
            x += d.r.ui_text_width("Richiesta:") + 6.0;
            let label = format!("{} ▾", self.req().map(|q| q.label()).filter(|l| !l.is_empty()).unwrap_or_else(|| tr("Nuova richiesta").to_string()));
            let w = Self::bw(d, &label).min(r.w * 0.45);
            self.button(d, t, Hit::ReqPicker, Rect::new(x, y + 4.0, w, TOP_H - 8.0), &label, 0, hover);
            x += w + 16.0;
            d.ui_text("Ambiente:", x, y + 7.0, 90.0, 18.0, hex(t.muted));
            x += d.r.ui_text_width("Ambiente:") + 6.0;
            let label = format!("{} ▾", self.env.clone().unwrap_or_else(|| tr("nessuno").to_string()));
            let w = Self::bw(d, &label).min((r.x + r.w - x - PAD).max(40.0));
            self.button(d, t, Hit::EnvPicker, Rect::new(x, y + 4.0, w, TOP_H - 8.0), &label, 0, hover);
            y += TOP_H;
        }
        // Avvisi di lettura.
        let note = if let Some(e) = &self.env_err {
            Some(e.clone())
        } else if buf.lines.iter().any(|l| !l.trim().is_empty()) && self.req().is_none_or(|q| q.url.is_empty()) {
            Some(tr("Manca la riga «METODO URL» della richiesta: scrivi l'URL qui sotto o correggi il Sorgente.").to_string())
        } else {
            None
        };
        if let Some(n) = note {
            d.fill(r.x, y, r.w, NOTE_H, hex(t.warn).with_alpha(0.15));
            d.ui_text(&n, r.x + PAD, y + 3.0, r.w - 2.0 * PAD, 18.0, hex(t.warn));
            y += NOTE_H;
        }

        // Riga della richiesta: metodo, URL, Invia.
        let req = self.req().cloned().unwrap_or_else(Request::new);
        let method = if req.method.is_empty() { "GET".to_string() } else { req.method.clone() };
        let ly = y + 6.0;
        let lh = LINE_H - 12.0;
        let mw = 84.0;
        let mr = Rect::new(r.x + PAD, ly, mw, lh);
        let hov = hover.is_some_and(|(x, y)| mr.contains(x, y));
        d.fill_round(mr.x, mr.y, mr.w, mr.h, 4.0, hex(t.surface).with_alpha(if hov { 1.0 } else { 0.7 }));
        d.ui_text(&format!("{method} ▾"), mr.x + 10.0, mr.y + (lh - 18.0) / 2.0, mw - 12.0, lh, hex(method_color(t, &method)));
        self.hit(Hit::Method, mr);
        let sending = matches!(self.net, Net::Sending(_));
        let send_label = if sending { "Annulla" } else { "Invia" };
        let sw = Self::bw(d, send_label).max(80.0);
        let sr = Rect::new(r.x + r.w - PAD - sw, ly, sw, lh);
        self.button(d, t, Hit::Send, sr, send_label, if sending { 0 } else { 2 }, hover);
        let ur = Rect::new(mr.x + mw + 6.0, ly, (sr.x - mr.x - mw - 12.0).max(40.0), lh);
        self.draw_field(d, t, Hit::Url, ur, &req.url, "URL (es. https://api.example.com/users)", &vars, true);
        y += LINE_H;

        // Schede della richiesta.
        let counts = |tab: Tab| -> usize {
            match tab {
                Tab::Params => hf::query_params(&req.url).len(),
                Tab::Headers => req.headers.len(),
                Tab::Vars => self.file.vars.len(),
                _ => 0,
            }
        };
        let labels: Vec<String> = Tab::ALL.iter().map(|&tb| if counts(tb) > 0 { format!("{} ({})", tr(tb.label()), counts(tb)) } else { tr(tb.label()).to_string() }).collect();
        let full: f32 = labels.iter().map(|l| d.r.ui_text_width(l) + 22.0).sum();
        let short = full > r.w - 2.0 * PAD;
        d.fill(r.x, y + TABS_H - 1.0, r.w, 1.0, hex(t.surface));
        let mut x = r.x + PAD;
        for (i, &tb) in Tab::ALL.iter().enumerate() {
            let label = if short { tb.short().to_string() } else { labels[i].clone() };
            let w = d.r.ui_text_width(&label) + 22.0;
            let tr_ = Rect::new(x, y, w, TABS_H);
            let on = tb == self.tab;
            let hov = hover.is_some_and(|(hx, hy)| tr_.contains(hx, hy));
            d.ui_text(&label, x + 11.0, y + 6.0, w, 18.0, hex(if on || hov { t.fg } else { t.muted }));
            if on {
                d.fill(x + 4.0, y + TABS_H - 2.0, w - 8.0, 2.0, hex(t.accent));
            }
            self.hit(Hit::Tab(tb), tr_);
            x += w;
        }
        y += TABS_H;

        // Divisore fra Request e Response.
        let min_top = y + 70.0;
        let max_top = (r.y + r.h - 110.0).max(min_top);
        let div_y = (r.y + self.split * r.h).clamp(min_top, max_top);
        let content = Rect::new(r.x, y, r.w, (div_y - y).max(0.0));
        self.hit(Hit::Content, content);
        d.push_clip(content.x, content.y, content.w, content.h);
        match self.tab {
            Tab::Params | Tab::Headers | Tab::Vars => self.draw_table(d, t, content, &vars, hover),
            Tab::Auth => self.draw_auth(d, t, content, &req, &vars, hover),
            Tab::Body => self.draw_body(d, t, content, &req, focused, hover, zoom),
            Tab::Soap => self.draw_soap(d, t, content, &req, hover),
        }
        d.pop_clip();
        let dr = Rect::new(r.x, div_y, r.w, DIV_H);
        let dh = self.drag == Drag::Divider || hover.is_some_and(|(x, y)| dr.contains(x, y));
        d.fill(r.x, div_y, r.w, DIV_H, hex(t.mantle));
        d.fill(r.x, div_y + DIV_H / 2.0 - 0.5, r.w, 1.0, hex(if dh { t.accent } else { t.surface }));
        self.hit(Hit::Divider, dr);

        self.draw_response(d, t, Rect::new(r.x, div_y + DIV_H, r.w, (r.y + r.h - div_y - DIV_H).max(0.0)), focused, hover, zoom);
        // Suggerimento sulla variabile sotto il mouse nell'URL.
        if let Some((hx, hy)) = hover
            && self.hit_at(hx, hy) == Some(Hit::Url)
            && self.field.as_ref().is_none_or(|f| f.target != Target::Url)
        {
            let v = ((hx - ur.x - 8.0) / self.cw).max(0.0) as usize;
            let at = col_at(&req.url, v);
            if let Some((_, _, name)) = hf::var_spans(&req.url).into_iter().find(|(s, e, _)| (*s..*e).contains(&at)) {
                let (text, color) = match hf::lookup(&name, &vars) {
                    Some(v) => (format!("{name} = {v}"), t.fg),
                    None => (fill("«{}» non definita", &[&name]), t.err),
                };
                let w = (d.r.ui_text_width(&text) + 16.0).min(r.w - 2.0 * PAD);
                let tx = hx.min(r.x + r.w - PAD - w).max(r.x + PAD);
                let tyy = ur.y + ur.h + 4.0;
                d.fill_round(tx, tyy, w, 24.0, 4.0, hex(t.mantle));
                d.outline(tx, tyy, w, 24.0, hex(t.surface), 1.0);
                d.ui_text(&text, tx + 8.0, tyy + 3.0, w - 12.0, 18.0, hex(color));
            }
        }
        d.pop_clip();
    }

    fn draw_table(&mut self, d: &mut Draw, t: &Theme, c: Rect, vars: &BTreeMap<String, String>, hover: Option<(f32, f32)>) {
        let rows = self.rows(self.tab);
        let editing_new = self.field.as_ref().is_some_and(|f| matches!(f.target, Target::Cell { tab, row, .. } if tab == self.tab && row >= rows.len()));
        let n = rows.len() + editing_new as usize;
        let total = 24.0 + (n + 1) as f32 * ROW_H + 40.0;
        self.req_max_scroll = (total - c.h).max(0.0);
        self.req_scroll = self.req_scroll.clamp(0.0, self.req_max_scroll);
        let x0 = c.x + PAD;
        let w = c.w - 2.0 * PAD;
        let kw = (w * 0.38).max(80.0);
        let vw = (w - kw - DEL_W).max(40.0);
        let mut y = c.y + 6.0 - self.req_scroll;
        let (kl, vl) = if self.tab == Tab::Vars { ("Nome", "Valore") } else { ("Chiave", "Valore") };
        d.ui_text(kl, x0 + 8.0, y, kw, 18.0, hex(t.muted));
        d.ui_text(vl, x0 + kw + 8.0, y, vw, 18.0, hex(t.muted));
        y += 22.0;
        let clip = |r: Rect| -> Option<Rect> {
            let top = r.y.max(c.y);
            let bot = (r.y + r.h).min(c.y + c.h);
            (bot > top).then(|| Rect::new(r.x, top, r.w, bot - top))
        };
        for i in 0..n {
            let (k, v) = rows.get(i).cloned().unwrap_or_default();
            d.fill(x0, y + ROW_H - 1.0, w, 1.0, hex(t.surface).with_alpha(0.6));
            if let Some(kr) = clip(Rect::new(x0, y + 1.0, kw - 2.0, ROW_H - 2.0)) {
                self.draw_field(d, t, Hit::Cell { row: i, col: 0 }, kr, &k, "", vars, false);
            }
            if let Some(vr) = clip(Rect::new(x0 + kw, y + 1.0, vw - 2.0, ROW_H - 2.0)) {
                self.draw_field(d, t, Hit::Cell { row: i, col: 1 }, vr, &v, "", vars, false);
            }
            if i < rows.len()
                && let Some(xr) = clip(Rect::new(x0 + kw + vw, y + 2.0, DEL_W - 4.0, ROW_H - 4.0))
            {
                self.button(d, t, Hit::DelRow(i), xr, "✕", 0, hover);
            }
            y += ROW_H;
        }
        if !editing_new && let Some(ar) = clip(Rect::new(x0, y + 4.0, Self::bw(d, "+ Aggiungi"), ROW_H - 6.0)) {
            self.button(d, t, Hit::AddRow, ar, "+ Aggiungi", 0, hover);
        }
        y += ROW_H + 6.0;
        if self.tab == Tab::Vars {
            let info = match (&self.env, self.envs.files.first()) {
                (Some(e), Some(f)) => fill("Ambiente «{}»: {} variabili da {}", &[e, &self.envs.vars(e).len().to_string(), &f.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()]),
                (None, Some(_)) => tr("Nessun ambiente scelto (menu «Ambiente» in alto).").to_string(),
                _ => tr("Nessun http-client.env.json: si crea dal menu «Ambiente».").to_string(),
            };
            d.ui_text(&info, x0, y, w, 18.0, hex(t.muted));
        } else if self.tab == Tab::Params && rows.is_empty() {
            d.ui_text("I parametri si leggono e scrivono nella query dell'URL.", x0, y, w, 18.0, hex(t.muted));
        }
    }

    fn draw_auth(&mut self, d: &mut Draw, t: &Theme, c: Rect, req: &Request, vars: &BTreeMap<String, String>, hover: Option<(f32, f32)>) {
        self.req_max_scroll = 0.0;
        let auth = hf::auth(&req.headers);
        let kind = match auth {
            Auth::None => 0,
            Auth::Basic { .. } => 1,
            Auth::Bearer { .. } => 2,
            Auth::Other(_) => 3,
        };
        let mut x = c.x + PAD;
        let y = c.y + 8.0;
        for (k, label) in [(0u8, "Nessuna"), (1, "Basic"), (2, "Bearer")] {
            let w = Self::bw(d, label);
            self.button(d, t, Hit::AuthKind(k), Rect::new(x, y, w, 26.0), label, (k == kind) as u8, hover);
            x += w + 4.0;
        }
        let mut y = y + 38.0;
        let lw = 90.0;
        let fw = (c.w - 2.0 * PAD - lw).max(60.0);
        let row = |s: &mut Self, d: &mut Draw, label: &str, h: Hit, value: &str, y: f32| {
            d.ui_text(label, c.x + PAD, y + 5.0, lw, 18.0, hex(t.muted));
            s.draw_field(d, t, h, Rect::new(c.x + PAD + lw, y, fw, 28.0), value, "", vars, true);
        };
        match &auth {
            Auth::Basic { user, pass } => {
                row(self, d, "Utente", Hit::AuthUser, user, y);
                y += 34.0;
                row(self, d, "Password", Hit::AuthPass, pass, y);
                y += 38.0;
                d.ui_text("Scritto come «Authorization: Basic utente password», codificato in base64 all'invio.", c.x + PAD, y, c.w - 2.0 * PAD, 18.0, hex(t.muted));
            }
            Auth::Bearer { token } => {
                row(self, d, "Token", Hit::Token, token, y);
                y += 38.0;
                d.ui_text("Scritto come «Authorization: Bearer token»; puoi usare {{variabili}}.", c.x + PAD, y, c.w - 2.0 * PAD, 18.0, hex(t.muted));
            }
            Auth::Other(v) => {
                d.ui_text(&fill("Header Authorization personalizzato: {}", &[v]), c.x + PAD, y, c.w - 2.0 * PAD, 18.0, hex(t.muted));
            }
            Auth::None => {
                d.ui_text("Nessuna autenticazione.", c.x + PAD, y, c.w - 2.0 * PAD, 18.0, hex(t.muted));
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_body(&mut self, d: &mut Draw, t: &Theme, c: Rect, req: &Request, focused: bool, hover: Option<(f32, f32)>, zoom: f32) {
        self.req_max_scroll = 0.0;
        let kind = BodyKind::of(req.header("Content-Type"), &req.body);
        let mut x = c.x + PAD;
        let y = c.y + 6.0;
        for k in BodyKind::ALL {
            let label = tr(k.label());
            let w = Self::bw(d, label);
            self.button(d, t, Hit::BodyKind(k), Rect::new(x, y, w, 24.0), label, (k == kind) as u8, hover);
            x += w + 4.0;
        }
        if matches!(kind, BodyKind::Json | BodyKind::Xml) {
            let w = Self::bw(d, "Formatta");
            self.button(d, t, Hit::Format, Rect::new(c.x + c.w - PAD - w, y, w, 24.0), "Formatta", 0, hover);
        }
        // Area di testo: ricaricata dal modello se non la si sta modificando.
        let want = (self.index, req.body.clone());
        let lang = if soap::version(&req.headers).is_some() { Lang::Html } else { body_lang(kind) };
        if self.focus != Focus::Body && self.body_src.as_ref() != Some(&want) {
            self.body.replace_text(&req.body, lang);
            self.body_src = Some(want);
        }
        self.body.lang = lang;
        let area = Rect::new(c.x, y + 32.0, c.w, (c.y + c.h - y - 32.0).max(0.0));
        d.fill(area.x, area.y - 1.0, area.w, 1.0, hex(t.surface));
        self.body.draw_area(d, area, t, focused && self.focus == Focus::Body, hover, zoom);
        self.hit(Hit::BodyText, area);
    }

    fn draw_soap(&mut self, d: &mut Draw, t: &Theme, c: Rect, req: &Request, hover: Option<(f32, f32)>) {
        let current = soap::version(&req.headers);
        let mut x = c.x + PAD;
        let mut y = c.y + 8.0 - self.req_scroll;
        for v in [Version::V11, Version::V12] {
            let w = Self::bw(d, v.label());
            self.button(d, t, Hit::Soap(v), Rect::new(x, y, w, 26.0), v.label(), (current == Some(v)) as u8, hover);
            x += w + 4.0;
        }
        let w = Self::bw(d, "Importa WSDL…");
        self.button(d, t, Hit::ImportWsdl, Rect::new((x + 12.0).max(c.x + c.w - PAD - w), y, w, 26.0), "Importa WSDL…", 0, hover);
        y += 36.0;
        let info = match (current, soap::action(&req.headers)) {
            (Some(v), Some(a)) if !a.is_empty() => fill("{} · azione «{}»", &[v.label(), &a]),
            (Some(v), _) => v.label().to_string(),
            (None, _) => tr("Non è una richiesta SOAP: scegli la versione o importa un WSDL.").to_string(),
        };
        d.ui_text(&info, c.x + PAD, y, c.w - 2.0 * PAD, 18.0, hex(t.muted));
        y += 26.0;
        let mut total = 70.0;
        if self.wsdl_loading.is_some() {
            d.ui_text("Caricamento del WSDL…", c.x + PAD, y, c.w - 2.0 * PAD, 18.0, hex(t.muted));
        } else if let Some((src, res)) = &self.wsdl {
            let (src, res) = (src.clone(), res.clone());
            d.ui_text(&src, c.x + PAD, y, c.w - 2.0 * PAD, 18.0, hex(t.muted).with_alpha(0.8));
            y += 24.0;
            match res {
                Err(e) => d.ui_text(&e, c.x + PAD, y, c.w - 2.0 * PAD, 40.0, hex(t.err)),
                Ok(ops) => {
                    d.ui_text("Operazioni (clic: genera busta, header e URL):", c.x + PAD, y, c.w - 2.0 * PAD, 18.0, hex(t.muted));
                    y += 24.0;
                    for (i, op) in ops.iter().enumerate() {
                        let rr = Rect::new(c.x + PAD, y, c.w - 2.0 * PAD, 26.0);
                        let hov = hover.is_some_and(|(hx, hy)| rr.contains(hx, hy));
                        if hov {
                            d.fill_round(rr.x, rr.y, rr.w, rr.h, 4.0, hex(t.surface).with_alpha(0.6));
                        }
                        let params = if op.params.is_empty() { String::new() } else { format!("({})", op.params.join(", ")) };
                        d.ui_text(&op.name, rr.x + 8.0, rr.y + 4.0, rr.w * 0.4, 18.0, hex(t.fg));
                        d.ui_text(&params, rr.x + rr.w * 0.4, rr.y + 4.0, rr.w * 0.6 - 8.0, 18.0, hex(t.muted));
                        if rr.y + rr.h > c.y && rr.y < c.y + c.h {
                            self.hit(Hit::Op(i), rr);
                        }
                        y += 28.0;
                    }
                    total += 48.0 + ops.len() as f32 * 28.0;
                }
            }
        } else {
            d.ui_text("«Importa WSDL…» legge le operazioni del servizio da un URL (…?WSDL) o da un file.", c.x + PAD, y, c.w - 2.0 * PAD, 18.0, hex(t.muted));
        }
        self.req_max_scroll = (total + 40.0 - c.h).max(0.0);
    }

    fn draw_response(&mut self, d: &mut Draw, t: &Theme, r: Rect, focused: bool, hover: Option<(f32, f32)>, zoom: f32) {
        if r.h <= 0.0 {
            return;
        }
        d.fill(r.x, r.y, r.w, SUM_H, hex(t.mantle));
        let ty = r.y + (SUM_H - 18.0) / 2.0;
        let mut right = r.x + r.w - PAD;
        let mut show_tabs = false;
        match &self.net {
            Net::Idle => d.ui_text("Premi «Invia» (Ctrl+Invio) per vedere la risposta.", r.x + PAD, ty, r.w - 2.0 * PAD, 18.0, hex(t.muted)),
            Net::Sending(_) => {
                d.fill(r.x, r.y, r.w * 0.35, 2.0, hex(t.accent));
                d.ui_text("Invio in corso…", r.x + PAD, ty, r.w - 2.0 * PAD, 18.0, hex(t.muted));
            }
            Net::Failed(_) => {
                d.ui_text("Errore", r.x + PAD, ty, r.w - 2.0 * PAD, 18.0, hex(t.err));
                show_tabs = false;
                // «Copia errore»: il testo è anche selezionabile e Ctrl+C lo copia.
                let label = "Copia errore";
                let w = Self::bw(d, label);
                self.button(d, t, Hit::Copy, Rect::new(right - w, r.y + 5.0, w, SUM_H - 10.0), label, 0, hover);
            }
            Net::Done(resp) => {
                let (status, reason, ms, size, n) = (resp.status, resp.reason.clone(), resp.elapsed_ms, resp.body.len(), resp.headers.len());
                show_tabs = true;
                let color = match status {
                    200..=299 => t.ok,
                    300..=399 => t.warn,
                    _ => t.err,
                };
                let s = format!("{status} {reason}");
                d.ui_text(&s, r.x + PAD, ty, r.w * 0.4, 18.0, hex(color));
                let mut x = r.x + PAD + d.r.ui_text_width(&s) + 16.0;
                for part in [format!("{ms} ms"), size_text(size)] {
                    d.ui_text(&part, x, ty, 100.0, 18.0, hex(t.muted));
                    x += d.r.ui_text_width(&part) + 14.0;
                }
                let copy_label = if status >= 400 { "Copia errore" } else { "Copia" };
                for (h, label) in [(Hit::SaveResp, "Salva risposta…"), (Hit::Copy, copy_label)] {
                    let w = Self::bw(d, label);
                    if right - w < x {
                        break;
                    }
                    right -= w;
                    self.button(d, t, h, Rect::new(right, r.y + 5.0, w, SUM_H - 10.0), label, 0, hover);
                    right -= 6.0;
                }
                // Schede della risposta.
                let y = r.y + SUM_H;
                d.fill(r.x, y + TABS_H - 1.0, r.w, 1.0, hex(t.surface));
                let mut x = r.x + PAD;
                for (tb, label) in [(RespTab::Body, tr("Body").to_string()), (RespTab::Headers, format!("{} ({n})", tr("Header"))), (RespTab::Raw, tr("Grezzo").to_string())] {
                    let w = d.r.ui_text_width(&label) + 22.0;
                    let rr = Rect::new(x, y, w, TABS_H);
                    let on = tb == self.resp_tab;
                    let hov = hover.is_some_and(|(hx, hy)| rr.contains(hx, hy));
                    d.ui_text(&label, x + 11.0, y + 6.0, w, 18.0, hex(if on || hov { t.fg } else { t.muted }));
                    if on {
                        d.fill(x + 4.0, y + TABS_H - 2.0, w - 8.0, 2.0, hex(t.accent));
                    }
                    self.hit(Hit::RespTab(tb), rr);
                    x += w;
                }
            }
        }
        let top = r.y + SUM_H + if show_tabs { TABS_H } else { 0.0 };
        let area = Rect::new(r.x, top, r.w, (r.y + r.h - top).max(0.0));
        if matches!(self.net, Net::Done(_) | Net::Failed(_)) && area.h > 0.0 {
            self.resp.draw_area(d, area, t, focused && self.focus == Focus::Resp, hover, zoom);
            self.hit(Hit::RespText, area);
        }
    }
}

/// Modello di un nuovo file `.http` (menu «Nuova richiesta API…» dell'explorer).
pub fn template(soap: bool) -> &'static str {
    if soap {
        "### Operazione SOAP\n# Usa la scheda SOAP del Modulo per importare il WSDL e generare la busta.\nPOST http://www.dneonline.com/calculator.asmx\nContent-Type: text/xml; charset=utf-8\nSOAPAction: \"http://tempuri.org/Add\"\n\n<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<soap:Envelope xmlns:soap=\"http://schemas.xmlsoap.org/soap/envelope/\" xmlns:tns=\"http://tempuri.org/\">\n  <soap:Body>\n    <tns:Add>\n      <tns:intA>2</tns:intA>\n      <tns:intB>3</tns:intB>\n    </tns:Add>\n  </soap:Body>\n</soap:Envelope>\n"
    } else {
        "@base = https://httpbin.org\n\n### Richiesta di prova\nGET {{base}}/get?saluto=ciao\nAccept: application/json\n"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn form(text: &str) -> (ApiForm, Buffer) {
        let mut f = ApiForm::new(Path::new("x.http"), None);
        let b = Buffer::new(text);
        f.sync(&b);
        (f, b)
    }

    #[test]
    fn field_edits_rewrite_the_buffer() {
        let (mut f, mut b) = form("GET http://h/a?x=1\nAccept: */*\n");
        f.field = Some(Field::new(Target::Url, "http://h/b?x=2".into()));
        f.commit_field(&mut b);
        assert_eq!(b.text(), "GET http://h/b?x=2\nAccept: */*\n");
        // Nuova riga nella tabella degli header (chiave, poi valore).
        f.tab = Tab::Headers;
        f.field = Some(Field::new(Target::Cell { tab: Tab::Headers, row: 1, col: 0 }, "X-A".into()));
        f.commit_field(&mut b);
        f.field = Some(Field::new(Target::Cell { tab: Tab::Headers, row: 1, col: 1 }, "1".into()));
        f.commit_field(&mut b);
        assert_eq!(b.text(), "GET http://h/b?x=2\nAccept: */*\nX-A: 1\n");
        // Params ↔ query.
        f.field = Some(Field::new(Target::Cell { tab: Tab::Params, row: 0, col: 1 }, "{{v}}".into()));
        f.commit_field(&mut b);
        assert!(b.text().starts_with("GET http://h/b?x={{v}}\n"));
        // Un solo passo di annulla per modifica.
        b.undo();
        assert!(b.text().starts_with("GET http://h/b?x=2\n"));
    }

    #[test]
    fn auth_and_body_kind() {
        let (mut f, mut b) = form("POST http://h/\n\n{\"a\":1}\n");
        f.set_auth_kind(2, &mut b);
        f.field = Some(Field::new(Target::Token, "{{token}}".into()));
        f.commit_field(&mut b);
        assert!(b.text().contains("Authorization: Bearer {{token}}"));
        f.set_body_kind(BodyKind::Json, &mut b);
        f.format_body(&mut b);
        assert!(b.text().contains("Content-Type: application/json"));
        assert!(b.text().contains("{\n  \"a\": 1\n}"));
        f.set_auth_kind(0, &mut b);
        assert!(!b.text().contains("Authorization"));
    }

    #[test]
    fn body_area_edits_only_when_loaded() {
        let (mut f, mut b) = form("POST http://h/\n\nuno\n");
        f.commit_body(&mut b);
        assert_eq!(b.text(), "POST http://h/\n\nuno\n", "area non caricata: niente da portare");
        f.body.replace_text("uno", Lang::Plain);
        f.body_src = Some((0, "uno".into()));
        f.body.buf.set_text("due");
        f.focus = Focus::Body;
        f.commit(&mut b);
        assert_eq!(b.text(), "POST http://h/\n\ndue\n");
    }

    #[test]
    fn prepare_resolves_variables_and_basic_auth() {
        let (f, _) = form("@base = http://localhost:9\nGET {{base}}/x\nAuthorization: Basic ada s3cret\n");
        let call = f.prepare().unwrap();
        assert_eq!(call.url, "http://localhost:9/x");
        assert_eq!(call.headers[0].1, "Basic YWRhOnMzY3JldA==");
        let (f, _) = form("GET {{nope}}/x\n");
        assert!(f.prepare().unwrap_err().contains("nope"));
        let (f, _) = form("GET localhost:9/x\n");
        assert_eq!(f.prepare().unwrap().url, "http://localhost:9/x");
    }

    #[test]
    fn tab_moves_through_cells() {
        let (mut f, mut b) = form("GET http://h/\nA: 1\n");
        f.tab = Tab::Headers;
        f.field = Some(Field::new(Target::Cell { tab: Tab::Headers, row: 0, col: 0 }, "A".into()));
        f.focus = Focus::Field;
        f.key(0x09, false, false, false, &mut b);
        assert_eq!(f.field.as_ref().unwrap().target, Target::Cell { tab: Tab::Headers, row: 0, col: 1 });
        f.key(0x09, false, false, false, &mut b);
        assert_eq!(f.field.as_ref().unwrap().target, Target::Cell { tab: Tab::Headers, row: 1, col: 0 });
        // Riga nuova vuota: Tab non crea righe.
        f.key(0x09, false, false, false, &mut b);
        assert!(f.field.is_none());
        assert_eq!(b.text(), "GET http://h/\nA: 1\n");
    }

    #[test]
    fn field_editing_keys() {
        let mut fl = Field::new(Target::Url, "abc def".into());
        assert_eq!(fl.left(7, true), 4);
        assert_eq!(fl.right(0, true), 3);
        fl.anchor = 4;
        fl.insert("X");
        assert_eq!(fl.text, "abc X");
        fl.insert("a\nb");
        assert_eq!(fl.text, "abc Xab");
    }

    #[test]
    fn templates_parse() {
        assert_eq!(hf::parse(template(false)).requests.len(), 1);
        let s = hf::parse(template(true));
        assert_eq!(soap::version(&s.requests[0].headers), Some(Version::V11));
    }
}
