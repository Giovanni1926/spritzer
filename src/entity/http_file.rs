//! File `.http` / `.rest` (formato dei client REST di VS Code e JetBrains): lettura tollerante
//! e scrittura canonica, per l'API explorer (`boundary/ui/explorer/api_form.rs`).
//!
//! ```http
//! @base = https://api.example.com
//! ### Crea utente
//! # @name crea-utente
//! POST {{base}}/users?verbose=1 HTTP/1.1
//! Content-Type: application/json
//!
//! { "name": "Ada" }
//! ```
//!
//! [`parse`] non fallisce mai: quello che non riconosce (commenti, metadati `# @…`, script di
//! risposta `> {% … %}`, redirezioni `>> file`) resta come testo opaco della richiesta, così
//! [`serialize`] lo riscrive e il giro lettura → scrittura non perde nulla. Il testo canonico si
//! rilegge identico (`serialize(parse(serialize(f))) == serialize(f)`).
//!
//! Qui anche query dell'URL, autenticazione (`Authorization`), variabili `{{nome}}` con gli
//! ambienti di `http-client.env.json` e la formattazione dei corpi JSON/XML.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Metodi proposti nel menu del Modulo.
pub const METHODS: [&str; 7] = ["GET", "POST", "PUT", "PATCH", "DELETE", "HEAD", "OPTIONS"];

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HttpFile {
    /// Commenti prima della prima richiesta (testo opaco, righe intere).
    pub comments: Vec<String>,
    /// Variabili del file (`@nome = valore`) prima della prima richiesta.
    pub vars: Vec<(String, String)>,
    pub requests: Vec<Request>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Request {
    /// La richiesta comincia con una riga `###` (la prima di un file può non averla).
    pub sep: bool,
    /// Testo dopo `###`.
    pub title: String,
    /// `# @name …` / `// @name …`.
    pub name: Option<String>,
    /// Righe opache prima della riga della richiesta (commenti, altri metadati `# @…`).
    pub comments: Vec<String>,
    /// Variabili scritte dentro il blocco della richiesta (valgono per tutto il file, come nei
    /// client di VS Code e JetBrains).
    pub vars: Vec<(String, String)>,
    pub method: String,
    pub url: String,
    /// `HTTP/1.1` ecc. in fondo alla riga della richiesta.
    pub version: Option<String>,
    pub headers: Vec<(String, String)>,
    pub body: String,
    /// Righe dopo il corpo: script di risposta `> …` e redirezioni `>> file`.
    pub post: Vec<String>,
}

impl Request {
    /// Richiesta vuota nuova (GET senza URL), con la riga `###`.
    pub fn new() -> Self {
        Request { sep: true, method: "GET".into(), ..Default::default() }
    }

    /// Nome da mostrare nel selettore: `@name`, titolo, o metodo + URL.
    pub fn label(&self) -> String {
        if let Some(n) = self.name.as_ref().filter(|n| !n.is_empty()) {
            return n.clone();
        }
        if !self.title.trim().is_empty() {
            return self.title.trim().to_string();
        }
        format!("{} {}", self.method, self.url).trim().to_string()
    }

    /// Valore del primo header con quel nome (maiuscole indifferenti).
    pub fn header(&self, name: &str) -> Option<&str> {
        header(&self.headers, name)
    }

    /// Imposta (o toglie, con `None`) un header, sostituendo il primo con quel nome e togliendo
    /// gli eventuali duplicati.
    pub fn set_header(&mut self, name: &str, value: Option<&str>) {
        set_header(&mut self.headers, name, value);
    }
}

pub fn header<'a>(headers: &'a [(String, String)], name: &str) -> Option<&'a str> {
    headers.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str())
}

pub fn set_header(headers: &mut Vec<(String, String)>, name: &str, value: Option<&str>) {
    let first = headers.iter().position(|(k, _)| k.eq_ignore_ascii_case(name));
    match (first, value) {
        (Some(i), Some(v)) => {
            headers[i].1 = v.to_string();
            let mut n = 0;
            headers.retain(|(k, _)| {
                let same = k.eq_ignore_ascii_case(name);
                n += same as usize;
                !same || n == 1
            });
        }
        (None, Some(v)) => headers.push((name.to_string(), v.to_string())),
        (_, None) => headers.retain(|(k, _)| !k.eq_ignore_ascii_case(name)),
    }
}

// ---------- lettura ----------

fn is_comment(t: &str) -> bool {
    t.starts_with('#') || t.starts_with("//")
}

/// `# @name x`, `// @name x`, `# @name=x`.
fn name_meta(t: &str) -> Option<String> {
    let rest = t.strip_prefix('#').or_else(|| t.strip_prefix("//"))?.trim_start();
    let rest = rest.strip_prefix("@name")?;
    if !(rest.is_empty() || rest.starts_with([' ', '\t', '='])) {
        return None;
    }
    Some(rest.trim_start_matches([' ', '\t', '=']).trim().to_string())
}

/// `@nome = valore`.
fn var_line(t: &str) -> Option<(String, String)> {
    let rest = t.strip_prefix('@')?;
    let end = rest.find(|c: char| !(c.is_alphanumeric() || matches!(c, '_' | '-' | '.' | '$'))).unwrap_or(rest.len());
    if end == 0 {
        return None;
    }
    let after = rest[end..].trim_start();
    let value = after.strip_prefix('=')?;
    Some((rest[..end].to_string(), value.trim().to_string()))
}

/// Il primo token è un metodo HTTP (lettere maiuscole, come `GET` o `PROPFIND`)?
fn is_method(tok: &str) -> bool {
    !tok.is_empty() && tok.len() <= 12 && tok.bytes().all(|b| b.is_ascii_uppercase())
}

/// Riga della richiesta → (metodo, url, versione).
fn request_line(t: &str) -> (String, String, Option<String>) {
    let mut toks: Vec<&str> = t.split_whitespace().collect();
    let method = if toks.len() > 1 && is_method(toks[0]) { toks.remove(0).to_string() } else { "GET".to_string() };
    let version = if toks.len() > 1 && toks.last().is_some_and(|v| v.to_ascii_uppercase().starts_with("HTTP/")) {
        toks.pop().map(str::to_string)
    } else {
        None
    };
    (method, toks.join(" "), version)
}

/// `Nome: valore` (nome senza spazi).
fn header_line(t: &str) -> Option<(String, String)> {
    let (k, v) = t.split_once(':')?;
    let k = k.trim();
    if k.is_empty() || k.contains(char::is_whitespace) {
        return None;
    }
    Some((k.to_string(), v.trim().to_string()))
}

/// Legge un file `.http`. Non fallisce mai.
pub fn parse(text: &str) -> HttpFile {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let lines: Vec<&str> = text.split('\n').map(|l| l.strip_suffix('\r').unwrap_or(l)).collect();
    // Blocchi separati dalle righe `###`: (titolo, righe); il primo blocco non ha separatore.
    let mut blocks: Vec<(Option<String>, Vec<&str>)> = vec![(None, Vec::new())];
    for l in lines {
        if let Some(rest) = l.trim_start().strip_prefix("###") {
            blocks.push((Some(rest.trim().to_string()), Vec::new()));
        } else if let Some(b) = blocks.last_mut() {
            b.1.push(l);
        }
    }
    let mut file = HttpFile::default();
    for (i, (title, lines)) in blocks.into_iter().enumerate() {
        let req = parse_block(&lines);
        match req {
            Some(mut r) => {
                r.sep = title.is_some();
                r.title = title.unwrap_or_default();
                if i == 0 {
                    // Variabili e commenti prima della prima richiesta senza `###`: del file.
                    file.vars.append(&mut r.vars);
                    file.comments.append(&mut r.comments);
                }
                file.requests.push(r);
            }
            None if i == 0 => {
                // Preambolo: solo commenti e variabili.
                for l in lines {
                    let t = l.trim();
                    if let Some(v) = var_line(t) {
                        file.vars.push(v);
                    } else if !t.is_empty() {
                        file.comments.push(t.to_string());
                    }
                }
            }
            None => {
                // `###` senza riga della richiesta: richiesta vuota che conserva commenti e variabili.
                let mut r = Request { sep: true, title: title.unwrap_or_default(), ..Default::default() };
                for l in lines {
                    let t = l.trim();
                    if let Some(n) = name_meta(t) {
                        r.name = Some(n);
                    } else if let Some(v) = var_line(t) {
                        r.vars.push(v);
                    } else if !t.is_empty() {
                        r.comments.push(t.to_string());
                    }
                }
                file.requests.push(r);
            }
        }
    }
    file
}

/// Blocco fra due `###` → richiesta (`None` se non c'è una riga della richiesta).
fn parse_block(lines: &[&str]) -> Option<Request> {
    let mut r = Request::default();
    let mut i = 0;
    // Prima della riga della richiesta: commenti, `@name`, variabili, righe vuote.
    loop {
        let t = lines.get(i)?.trim();
        if t.is_empty() {
        } else if let Some(n) = name_meta(t) {
            r.name = Some(n);
        } else if let Some(v) = var_line(t) {
            r.vars.push(v);
        } else if is_comment(t) {
            r.comments.push(t.to_string());
        } else {
            break;
        }
        i += 1;
    }
    let (method, mut url, version) = request_line(lines[i].trim());
    r.method = method;
    r.version = version;
    i += 1;
    // URL su più righe: righe rientrate che iniziano con `?` o `&`.
    while let Some(l) = lines.get(i) {
        let t = l.trim();
        if l.starts_with([' ', '\t']) && (t.starts_with('?') || t.starts_with('&')) {
            url.push_str(t);
            i += 1;
        } else {
            break;
        }
    }
    r.url = url;
    // Header fino alla prima riga vuota; i commenti fra gli header vanno coi commenti.
    while let Some(l) = lines.get(i) {
        let t = l.trim();
        if t.is_empty() {
            i += 1;
            break;
        }
        if let Some(h) = header_line(t) {
            r.headers.push(h);
        } else if is_comment(t) {
            r.comments.push(t.to_string());
        } else {
            break;
        }
        i += 1;
    }
    // Corpo fino in fondo al blocco, tranne script di risposta e redirezioni finali.
    let rest = &lines[i.min(lines.len())..];
    let mut end = rest.len();
    let mut post_start = rest.len();
    // Cerca dal fondo: righe vuote finali, poi `> …` / `>> …` (anche script `> {% … %}` su più righe).
    while end > 0 && rest[end - 1].trim().is_empty() {
        end -= 1;
    }
    let mut j = end;
    while j > 0 {
        let t = rest[j - 1].trim();
        if t.is_empty() {
            // Riga vuota fra due righe finali: resta fuori se sopra non c'è altro da prendere.
            j -= 1;
        } else if t.ends_with("%}") {
            // Script `> {% … %}`: risale fino alla riga che lo apre (anche la stessa).
            let Some(open) = (0..j).rev().find(|&k| rest[k].trim_start().starts_with("> {%")) else { break };
            j = open;
            post_start = j;
        } else if t.starts_with('>') && !t.starts_with("> {%") {
            // `> file.js`, `>> out.json`, `>>! out.json`
            j -= 1;
            post_start = j;
        } else {
            break;
        }
    }
    let post_start = post_start.min(end);
    r.post = rest[post_start..end].iter().map(|l| l.to_string()).collect();
    let mut body_end = post_start;
    while body_end > 0 && rest[body_end - 1].trim().is_empty() {
        body_end -= 1;
    }
    r.body = rest[..body_end].join("\n");
    Some(r)
}

// ---------- scrittura ----------

/// Testo canonico del file (fine riga `\n`).
pub fn serialize(f: &HttpFile) -> String {
    let mut out = String::new();
    for c in &f.comments {
        out.push_str(c);
        out.push('\n');
    }
    for (k, v) in &f.vars {
        out.push_str(&format!("@{k} = {v}\n"));
    }
    for (i, r) in f.requests.iter().enumerate() {
        if !out.is_empty() {
            out.push('\n');
        }
        if r.sep || i > 0 || !r.title.is_empty() {
            if r.title.is_empty() {
                out.push_str("###\n");
            } else {
                out.push_str(&format!("### {}\n", r.title));
            }
        }
        for c in &r.comments {
            out.push_str(c);
            out.push('\n');
        }
        if let Some(n) = &r.name {
            out.push_str(&format!("# @name {n}\n"));
        }
        for (k, v) in &r.vars {
            out.push_str(&format!("@{k} = {v}\n"));
        }
        if r.url.is_empty() && r.headers.is_empty() && r.body.is_empty() && r.method.is_empty() {
            continue;
        }
        let method = if r.method.is_empty() { "GET" } else { r.method.as_str() };
        out.push_str(method);
        out.push(' ');
        out.push_str(&r.url);
        if let Some(v) = &r.version {
            out.push(' ');
            out.push_str(v);
        }
        out.push('\n');
        for (k, v) in &r.headers {
            out.push_str(&format!("{k}: {v}\n"));
        }
        let body = r.body.trim_end_matches(['\n', '\r', ' ', '\t']);
        if !body.is_empty() {
            out.push('\n');
            out.push_str(body);
            out.push('\n');
        }
        if !r.post.is_empty() {
            out.push('\n');
            for l in &r.post {
                out.push_str(l);
                out.push('\n');
            }
        }
    }
    out
}

/// Indice della richiesta che contiene la riga `line` (0-based) del testo, per `Ctrl+Invio`
/// nel Sorgente.
pub fn request_at_line(text: &str, line: usize) -> usize {
    let mut seps = 0usize;
    let mut first_has_request = false;
    let mut in_first = true;
    for (i, l) in text.split('\n').enumerate() {
        let t = l.trim();
        if t.starts_with("###") {
            if i > line {
                break;
            }
            in_first = false;
            seps += 1;
        } else if in_first && !t.is_empty() && !is_comment(t) && var_line(t).is_none() {
            first_has_request = true;
        }
    }
    // Il blocco prima del primo `###` conta come richiesta solo se ne contiene una.
    if first_has_request { seps } else { seps.saturating_sub(1) }
}

// ---------- query dell'URL ----------

/// Coppie della query (`?a=1&b`), come scritte (nessuna decodifica: possono esserci `{{var}}`).
pub fn query_params(url: &str) -> Vec<(String, String)> {
    let url = url.split('#').next().unwrap_or("");
    let Some((_, q)) = url.split_once('?') else { return Vec::new() };
    q.split('&')
        .filter(|p| !p.is_empty())
        .map(|p| match p.split_once('=') {
            Some((k, v)) => (k.to_string(), v.to_string()),
            None => (p.to_string(), String::new()),
        })
        .collect()
}

/// URL con la query sostituita da `params` (vuota = senza `?`); l'ancora `#…` resta.
pub fn with_query(url: &str, params: &[(String, String)]) -> String {
    let (main, frag) = match url.split_once('#') {
        Some((m, f)) => (m, Some(f)),
        None => (url, None),
    };
    let base = main.split('?').next().unwrap_or("");
    let mut out = base.to_string();
    let parts: Vec<String> = params
        .iter()
        .filter(|(k, v)| !k.is_empty() || !v.is_empty())
        .map(|(k, v)| if v.is_empty() { k.clone() } else { format!("{k}={v}") })
        .collect();
    if !parts.is_empty() {
        out.push('?');
        out.push_str(&parts.join("&"));
    }
    if let Some(f) = frag {
        out.push('#');
        out.push_str(f);
    }
    out
}

// ---------- autenticazione ----------

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Auth {
    None,
    Basic { user: String, pass: String },
    Bearer { token: String },
    /// Altro schema (`Digest …`, token personalizzati): modificabile solo come header.
    Other(String),
}

/// Autenticazione scritta nell'header `Authorization`.
pub fn auth(headers: &[(String, String)]) -> Auth {
    let Some(v) = header(headers, "Authorization") else { return Auth::None };
    let v = v.trim();
    let (scheme, rest) = v.split_once(char::is_whitespace).unwrap_or((v, ""));
    let rest = rest.trim();
    if scheme.eq_ignore_ascii_case("Bearer") {
        return Auth::Bearer { token: rest.to_string() };
    }
    if scheme.eq_ignore_ascii_case("Basic") {
        // `Basic utente password` (JetBrains), `Basic utente:password` (VS Code), `Basic base64`.
        if let Some((u, p)) = rest.split_once(char::is_whitespace) {
            return Auth::Basic { user: u.to_string(), pass: p.trim().to_string() };
        }
        if let Some((u, p)) = rest.split_once(':') {
            return Auth::Basic { user: u.to_string(), pass: p.to_string() };
        }
        if let Some((u, p)) = b64_pair(rest) {
            return Auth::Basic { user: u, pass: p };
        }
        // Solo l'utente (password ancora da scrivere) o niente.
        return Auth::Basic { user: rest.to_string(), pass: String::new() };
    }
    Auth::Other(v.to_string())
}

/// Scrive l'autenticazione nell'header `Authorization` (Basic come `Basic utente password`).
pub fn set_auth(headers: &mut Vec<(String, String)>, a: &Auth) {
    let v = match a {
        Auth::None => None,
        Auth::Basic { user, pass } => Some(format!("Basic {user} {pass}").trim_end().to_string()),
        Auth::Bearer { token } => Some(format!("Bearer {token}")),
        Auth::Other(v) => Some(v.clone()),
    };
    set_header(headers, "Authorization", v.as_deref());
}

/// Valore di `Authorization` da inviare (già con le variabili risolte): `Basic u p` e
/// `Basic u:p` diventano `Basic base64(u:p)`.
pub fn wire_authorization(v: &str) -> String {
    match auth(&[("Authorization".into(), v.into())]) {
        Auth::Basic { user, pass } if !already_b64(v) => format!("Basic {}", b64_encode(format!("{user}:{pass}").as_bytes())),
        _ => v.to_string(),
    }
}

/// `Basic xxxx` con un solo token che è già `base64(utente:password)`?
fn already_b64(v: &str) -> bool {
    let rest = v.trim().get(5..).unwrap_or("").trim();
    !rest.contains(char::is_whitespace) && !rest.contains(':') && b64_pair(rest).is_some()
}

/// Token base64 di `utente:password`.
fn b64_pair(s: &str) -> Option<(String, String)> {
    let d = b64_decode(s)?;
    let (u, p) = d.split_once(':')?;
    Some((u.to_string(), p.to_string()))
}

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

pub fn b64_encode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for c in bytes.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        for k in 0..4 {
            if k <= c.len() {
                out.push(B64[(n >> (18 - 6 * k) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

fn b64_decode(s: &str) -> Option<String> {
    let s = s.trim_end_matches('=');
    let mut bits = 0u32;
    let mut n = 0;
    let mut out = Vec::new();
    for c in s.bytes() {
        let v = B64.iter().position(|&b| b == c)? as u32;
        bits = bits << 6 | v;
        n += 6;
        if n >= 8 {
            n -= 8;
            out.push((bits >> n & 0xFF) as u8);
        }
    }
    String::from_utf8(out).ok()
}

// ---------- variabili ----------

/// Ambienti letti da `http-client.env.json` (+ `http-client.private.env.json`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Envs {
    /// Nome ambiente → variabili (le private sovrascrivono le pubbliche).
    pub envs: BTreeMap<String, BTreeMap<String, String>>,
    /// File da cui sono stati letti.
    pub files: Vec<PathBuf>,
}

impl Envs {
    pub fn names(&self) -> Vec<String> {
        self.envs.keys().filter(|k| !k.starts_with('$')).cloned().collect()
    }

    /// Variabili dell'ambiente (con quelle di `$shared` come base, alla VS Code).
    pub fn vars(&self, env: &str) -> BTreeMap<String, String> {
        let mut out = self.envs.get("$shared").cloned().unwrap_or_default();
        if let Some(e) = self.envs.get(env) {
            out.extend(e.iter().map(|(k, v)| (k.clone(), v.clone())));
        }
        out
    }

    /// Aggiunge gli ambienti di un file JSON (`{ "dev": { "base": "…" } }`).
    pub fn merge_json(&mut self, json: &str) -> Result<(), String> {
        let v: serde_json::Value = serde_json::from_str(json).map_err(|e| e.to_string())?;
        let obj = v.as_object().ok_or("il file non contiene un oggetto JSON")?;
        for (env, vars) in obj {
            let Some(vars) = vars.as_object() else { continue };
            let slot = self.envs.entry(env.clone()).or_default();
            for (k, v) in vars {
                let s = match v {
                    serde_json::Value::String(s) => s.clone(),
                    serde_json::Value::Number(n) => n.to_string(),
                    serde_json::Value::Bool(b) => b.to_string(),
                    _ => continue,
                };
                slot.insert(k.clone(), s);
            }
        }
        Ok(())
    }
}

pub const ENV_FILE: &str = "http-client.env.json";
pub const PRIVATE_ENV_FILE: &str = "http-client.private.env.json";

/// Ambienti per un file `.http`: si cercano `http-client.env.json` e la sua versione privata
/// risalendo dalla cartella del file fino a `root` compresa (il primo trovato vince). Errori di
/// lettura: in `Err` accanto agli ambienti letti.
pub fn load_envs(file: &Path, root: Option<&Path>) -> (Envs, Option<String>) {
    let mut envs = Envs::default();
    let mut err = None;
    let mut dir = file.parent();
    while let Some(d) = dir {
        let public = d.join(ENV_FILE);
        let private = d.join(PRIVATE_ENV_FILE);
        if public.is_file() || private.is_file() {
            for p in [public, private] {
                if let Ok(text) = std::fs::read_to_string(&p) {
                    if let Err(e) = envs.merge_json(text.trim_start_matches('\u{feff}')) {
                        err = Some(format!("{}: {e}", p.display()));
                    }
                    envs.files.push(p);
                }
            }
            break;
        }
        if root.is_some_and(|r| d == r) {
            break;
        }
        dir = d.parent();
    }
    (envs, err)
}

/// Variabili visibili da una richiesta: quelle del file (preambolo e blocchi) sopra
/// quelle dell'ambiente scelto.
pub fn scope(file: &HttpFile, env: &BTreeMap<String, String>) -> BTreeMap<String, String> {
    let mut out = env.clone();
    for (k, v) in file.vars.iter().chain(file.requests.iter().flat_map(|r| r.vars.iter())) {
        out.insert(k.clone(), v.clone());
    }
    out
}

/// Nomi delle `{{variabili}}` nel testo, con la posizione in byte (inizio di `{{`, fine dopo `}}`).
pub fn var_spans(text: &str) -> Vec<(usize, usize, String)> {
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(s) = text[from..].find("{{").map(|i| from + i) {
        let Some(e) = text[s + 2..].find("}}").map(|i| s + 2 + i) else { break };
        out.push((s, e + 2, text[s + 2..e].trim().to_string()));
        from = e + 2;
    }
    out
}

/// Sostituisce le `{{variabili}}`; quelle mancanti tornano in `Err` (senza doppioni).
pub fn resolve(text: &str, vars: &BTreeMap<String, String>) -> Result<String, Vec<String>> {
    let mut missing = Vec::new();
    let out = resolve_depth(text, vars, &mut missing, 0);
    if missing.is_empty() { Ok(out) } else { Err(missing) }
}

fn resolve_depth(text: &str, vars: &BTreeMap<String, String>, missing: &mut Vec<String>, depth: u8) -> String {
    let mut out = String::with_capacity(text.len());
    let mut last = 0;
    for (s, e, name) in var_spans(text) {
        out.push_str(&text[last..s]);
        last = e;
        if let Some(v) = vars.get(&name) {
            if depth < 8 && v.contains("{{") {
                out.push_str(&resolve_depth(v, vars, missing, depth + 1));
            } else {
                out.push_str(v);
            }
        } else if let Some(v) = dynamic(&name) {
            out.push_str(&v);
        } else {
            if !missing.contains(&name) {
                missing.push(name);
            }
            out.push_str(&text[s..e]);
        }
    }
    out.push_str(&text[last..]);
    out
}

/// Valore risolto di una sola variabile (per il suggerimento al passaggio del mouse).
pub fn lookup(name: &str, vars: &BTreeMap<String, String>) -> Option<String> {
    if name.starts_with('$') {
        return dynamic(name).map(|_| crate::entity::i18n::tr("(valore generato a ogni invio)").to_string());
    }
    vars.get(name).map(|v| resolve(v, vars).unwrap_or_else(|_| v.clone()))
}

/// Variabili dinamiche: `$uuid`, `$timestamp`, `$isoTimestamp`, `$randomInt [min max]`
/// (e gli equivalenti JetBrains `$random.uuid`, `$random.integer(min, max)`).
fn dynamic(name: &str) -> Option<String> {
    let mut parts = name.split_whitespace();
    let head = parts.next()?;
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
    match head {
        "$uuid" | "$guid" | "$random.uuid" => Some(uuid4()),
        "$timestamp" => Some(now.as_secs().to_string()),
        "$isoTimestamp" => Some(iso8601(now.as_secs())),
        "$randomInt" => {
            let a: i64 = parts.next().and_then(|v| v.parse().ok()).unwrap_or(0);
            let b: i64 = parts.next().and_then(|v| v.parse().ok()).unwrap_or(1000);
            Some(random_in(a, b).to_string())
        }
        _ if head.starts_with("$random.integer") => {
            let args = name.split_once('(').and_then(|(_, r)| r.strip_suffix(')')).unwrap_or("");
            let mut it = args.split(',').map(|s| s.trim().parse::<i64>().ok());
            let a = it.next().flatten().unwrap_or(0);
            let b = it.next().flatten().unwrap_or(1000);
            Some(random_in(a, b).to_string())
        }
        _ => None,
    }
}

fn random_u64() -> u64 {
    use std::hash::{BuildHasher, Hasher};
    use std::sync::atomic::{AtomicU64, Ordering};
    static N: AtomicU64 = AtomicU64::new(0);
    let mut h = std::collections::hash_map::RandomState::new().build_hasher();
    h.write_u64(N.fetch_add(1, Ordering::Relaxed));
    h.write_u128(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos());
    h.finish()
}

/// Intero in `[a, b)` (o `a` se l'intervallo è vuoto).
fn random_in(a: i64, b: i64) -> i64 {
    if b <= a { a } else { a + (random_u64() % (b - a) as u64) as i64 }
}

fn uuid4() -> String {
    let (x, y) = (random_u64(), random_u64());
    let mut b = [0u8; 16];
    b[..8].copy_from_slice(&x.to_le_bytes());
    b[8..].copy_from_slice(&y.to_le_bytes());
    b[6] = b[6] & 0x0F | 0x40;
    b[8] = b[8] & 0x3F | 0x80;
    let h: String = b.iter().map(|v| format!("{v:02x}")).collect();
    format!("{}-{}-{}-{}-{}", &h[0..8], &h[8..12], &h[12..16], &h[16..20], &h[20..])
}

/// Secondi Unix → `AAAA-MM-GGThh:mm:ssZ`.
fn iso8601(secs: u64) -> String {
    let days = (secs / 86400) as i64;
    let rem = secs % 86400;
    // Algoritmo civil_from_days (H. Hinnant).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + (m <= 2) as i64;
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z", rem / 3600, rem % 3600 / 60, rem % 60)
}

// ---------- corpo ----------

/// Tipo del corpo, dal `Content-Type`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BodyKind {
    None,
    Json,
    Xml,
    Text,
    Form,
}

impl BodyKind {
    pub const ALL: [BodyKind; 5] = [BodyKind::None, BodyKind::Json, BodyKind::Xml, BodyKind::Text, BodyKind::Form];

    pub fn label(self) -> &'static str {
        match self {
            BodyKind::None => "Nessuno",
            BodyKind::Json => "JSON",
            BodyKind::Xml => "XML",
            BodyKind::Text => "Testo",
            BodyKind::Form => "Form",
        }
    }

    pub fn content_type(self) -> Option<&'static str> {
        match self {
            BodyKind::None => None,
            BodyKind::Json => Some("application/json"),
            BodyKind::Xml => Some("application/xml"),
            BodyKind::Text => Some("text/plain"),
            BodyKind::Form => Some("application/x-www-form-urlencoded"),
        }
    }

    pub fn of(content_type: Option<&str>, body: &str) -> BodyKind {
        let ct = content_type.unwrap_or("").to_ascii_lowercase();
        if ct.contains("json") {
            BodyKind::Json
        } else if ct.contains("xml") {
            BodyKind::Xml
        } else if ct.contains("x-www-form-urlencoded") {
            BodyKind::Form
        } else if !ct.is_empty() || !body.trim().is_empty() {
            BodyKind::Text
        } else {
            BodyKind::None
        }
    }
}

/// Corpo formattato per la lettura secondo il `Content-Type` (JSON e XML indentati, il resto
/// invariato). Se non si riesce a formattare torna il testo così com'è.
pub fn pretty(content_type: &str, body: &str) -> String {
    let ct = content_type.to_ascii_lowercase();
    let t = body.trim_start();
    if (ct.contains("json") || (ct.is_empty() && (t.starts_with('{') || t.starts_with('['))))
        && let Ok(v) = serde_json::from_str::<serde_json::Value>(body)
    {
        return serde_json::to_string_pretty(&v).unwrap_or_else(|_| body.to_string());
    }
    if ct.contains("xml") || (ct.contains("html") && t.starts_with("<?xml")) || (ct.is_empty() && t.starts_with('<')) {
        return indent_xml(body);
    }
    body.to_string()
}

/// Indenta un documento XML (due spazi per livello). Gli elementi con solo testo restano su una
/// riga; commenti, CDATA e istruzioni di elaborazione restano interi.
pub fn indent_xml(src: &str) -> String {
    #[derive(PartialEq)]
    enum Tok<'a> {
        Open(&'a str),
        Close(&'a str),
        Empty(&'a str),
        Other(&'a str),
        Text(&'a str),
    }
    let mut toks = Vec::new();
    let mut i = 0;
    let b = src.as_bytes();
    while i < b.len() {
        if b[i] == b'<' {
            let rest = &src[i..];
            let end = if rest.starts_with("<!--") {
                rest.find("-->").map(|e| e + 3)
            } else if rest.starts_with("<![CDATA[") {
                rest.find("]]>").map(|e| e + 3)
            } else {
                // Fine del tag fuori dalle virgolette.
                let mut q = None;
                rest.char_indices().skip(1).find_map(|(k, c)| match (q, c) {
                    (None, '"' | '\'') => {
                        q = Some(c);
                        None
                    }
                    (Some(o), c) if c == o => {
                        q = None;
                        None
                    }
                    (None, '>') => Some(k + 1),
                    _ => None,
                })
            };
            let Some(end) = end else { return src.to_string() };
            let tag = &rest[..end];
            toks.push(if tag.starts_with("</") {
                Tok::Close(tag)
            } else if tag.starts_with("<?") || tag.starts_with("<!") {
                Tok::Other(tag)
            } else if tag.ends_with("/>") {
                Tok::Empty(tag)
            } else {
                Tok::Open(tag)
            });
            i += end;
        } else {
            let end = src[i..].find('<').map_or(src.len(), |e| i + e);
            let text = src[i..end].trim();
            if !text.is_empty() {
                toks.push(Tok::Text(text));
            }
            i = end;
        }
    }
    let mut out = String::new();
    let mut depth = 0usize;
    let mut k = 0;
    let pad = |d: usize| "  ".repeat(d);
    while k < toks.len() {
        match &toks[k] {
            Tok::Open(t) => {
                // <a>testo</a> e <a></a> su una riga.
                if let (Some(Tok::Text(x)), Some(Tok::Close(c))) = (toks.get(k + 1), toks.get(k + 2)) {
                    out.push_str(&format!("{}{t}{x}{c}\n", pad(depth)));
                    k += 3;
                    continue;
                }
                if let Some(Tok::Close(c)) = toks.get(k + 1) {
                    out.push_str(&format!("{}{t}{c}\n", pad(depth)));
                    k += 2;
                    continue;
                }
                out.push_str(&format!("{}{t}\n", pad(depth)));
                depth += 1;
            }
            Tok::Close(t) => {
                depth = depth.saturating_sub(1);
                out.push_str(&format!("{}{t}\n", pad(depth)));
            }
            Tok::Empty(t) | Tok::Other(t) | Tok::Text(t) => out.push_str(&format!("{}{t}\n", pad(depth))),
        }
        k += 1;
    }
    out.trim_end().to_string()
}

/// Corpo JSON indentato (per «Formatta» nel Body); `None` se non è JSON valido.
pub fn format_json(body: &str) -> Option<String> {
    serde_json::from_str::<serde_json::Value>(body).ok().and_then(|v| serde_json::to_string_pretty(&v).ok())
}

#[cfg(test)]
mod tests {
    use super::*;

    const HAND: &str = "# Richieste di prova\r\n@base = https://api.example.com\r\n@token = abc\r\n\r\n### Crea utente\r\n# @name crea\r\nPOST {{base}}/users?verbose=1 HTTP/1.1\r\nContent-Type: application/json\r\nAuthorization: Bearer {{token}}\r\n\r\n{ \"name\": \"Ada\" }\r\n\r\n> {%\r\n  client.global.set(\"id\", response.body.id);\r\n%}\r\n\r\n###\r\nGET {{base}}/users\r\n    ?page=2\r\n    &size=10\r\nAccept: */*\r\nX-Dup: 1\r\nX-Dup: 2\r\n\r\n>> out.json\r\n";

    #[test]
    fn parses_hand_written_file() {
        let f = parse(HAND);
        assert_eq!(f.comments, vec!["# Richieste di prova"]);
        assert_eq!(f.vars, vec![("base".into(), "https://api.example.com".into()), ("token".into(), "abc".into())]);
        assert_eq!(f.requests.len(), 2);
        let a = &f.requests[0];
        assert_eq!((a.title.as_str(), a.name.as_deref()), ("Crea utente", Some("crea")));
        assert_eq!((a.method.as_str(), a.url.as_str(), a.version.as_deref()), ("POST", "{{base}}/users?verbose=1", Some("HTTP/1.1")));
        assert_eq!(a.headers.len(), 2);
        assert_eq!(a.body, "{ \"name\": \"Ada\" }");
        assert_eq!(a.post, vec!["> {%", "  client.global.set(\"id\", response.body.id);", "%}"]);
        let b = &f.requests[1];
        assert_eq!(b.url, "{{base}}/users?page=2&size=10");
        assert_eq!(b.headers, vec![("Accept".into(), "*/*".into()), ("X-Dup".into(), "1".into()), ("X-Dup".into(), "2".into())]);
        assert_eq!(b.body, "");
        assert_eq!(b.post, vec![">> out.json"]);
    }

    #[test]
    fn canonical_text_is_stable() {
        let f = parse(HAND);
        let s = serialize(&f);
        assert_eq!(parse(&s), f);
        assert_eq!(serialize(&parse(&s)), s);
    }

    #[test]
    fn single_request_without_separator() {
        let f = parse("GET https://example.com\n");
        assert_eq!(f.requests.len(), 1);
        assert!(!f.requests[0].sep);
        assert_eq!(f.requests[0].method, "GET");
        assert_eq!(serialize(&f), "GET https://example.com\n");
        let f = parse("https://example.com/x");
        assert_eq!((f.requests[0].method.as_str(), f.requests[0].url.as_str()), ("GET", "https://example.com/x"));
    }

    #[test]
    fn empty_and_comment_only() {
        assert_eq!(parse(""), HttpFile::default());
        let f = parse("# solo un commento\n@x = 1\n");
        assert!(f.requests.is_empty());
        assert_eq!(serialize(&f), "# solo un commento\n@x = 1\n");
        let f = parse("###\n# vuota\n");
        assert_eq!(f.requests.len(), 1);
        assert_eq!(serialize(&f), "###\n# vuota\n");
    }

    #[test]
    fn body_keeps_inner_blank_lines_and_comments() {
        let f = parse("POST http://h/x\nContent-Type: text/plain\n\nriga 1\n\n# non è un commento\nriga 3\n\n\n");
        assert_eq!(f.requests[0].body, "riga 1\n\n# non è un commento\nriga 3");
    }

    #[test]
    fn soap_round_trip() {
        let src = "POST http://www.dneonline.com/calculator.asmx\nContent-Type: text/xml; charset=utf-8\nSOAPAction: \"http://tempuri.org/Add\"\n\n<soap:Envelope xmlns:soap=\"http://schemas.xmlsoap.org/soap/envelope/\">\n  <soap:Body/>\n</soap:Envelope>\n";
        let f = parse(src);
        assert_eq!(f.requests[0].header("soapaction"), Some("\"http://tempuri.org/Add\""));
        assert_eq!(serialize(&f), src);
    }

    #[test]
    fn query_roundtrip() {
        let q = query_params("http://h/p?a=1&b&c={{x}}#top");
        assert_eq!(q, vec![("a".into(), "1".into()), ("b".into(), "".into()), ("c".into(), "{{x}}".into())]);
        assert_eq!(with_query("http://h/p?a=1&b&c={{x}}#top", &q), "http://h/p?a=1&b&c={{x}}#top");
        assert_eq!(with_query("http://h/p?a=1", &[]), "http://h/p");
        assert_eq!(with_query("http://h/p", &[("k".into(), "v".into())]), "http://h/p?k=v");
    }

    #[test]
    fn headers_set_and_dedupe() {
        let mut h = vec![("A".into(), "1".into()), ("a".into(), "2".into()), ("B".into(), "3".into())];
        set_header(&mut h, "A", Some("x"));
        assert_eq!(h, vec![("A".to_string(), "x".to_string()), ("B".into(), "3".into())]);
        set_header(&mut h, "c", Some("y"));
        set_header(&mut h, "b", None);
        assert_eq!(h, vec![("A".to_string(), "x".to_string()), ("c".into(), "y".into())]);
    }

    #[test]
    fn auth_forms() {
        let h = |v: &str| vec![("Authorization".to_string(), v.to_string())];
        assert_eq!(auth(&h("Basic ada s3cret")), Auth::Basic { user: "ada".into(), pass: "s3cret".into() });
        assert_eq!(auth(&h("Basic ada:s3cret")), Auth::Basic { user: "ada".into(), pass: "s3cret".into() });
        assert_eq!(auth(&h("Basic YWRhOnMzY3JldA==")), Auth::Basic { user: "ada".into(), pass: "s3cret".into() });
        assert_eq!(auth(&h("Bearer {{t}}")), Auth::Bearer { token: "{{t}}".into() });
        assert_eq!(auth(&h("Digest x")), Auth::Other("Digest x".into()));
        assert_eq!(auth(&[]), Auth::None);
        let mut hs = Vec::new();
        set_auth(&mut hs, &Auth::Basic { user: "ada".into(), pass: "s3cret".into() });
        assert_eq!(hs, h("Basic ada s3cret"));
        assert_eq!(wire_authorization("Basic ada s3cret"), "Basic YWRhOnMzY3JldA==");
        assert_eq!(wire_authorization("Basic YWRhOnMzY3JldA=="), "Basic YWRhOnMzY3JldA==");
        assert_eq!(wire_authorization("Bearer x"), "Bearer x");
        assert_eq!(auth(&h("Basic")), Auth::Basic { user: "".into(), pass: "".into() });
        assert_eq!(auth(&h("Basic ada")), Auth::Basic { user: "ada".into(), pass: "".into() });
        assert_eq!(wire_authorization("Basic ada"), format!("Basic {}", b64_encode(b"ada:")));
        set_auth(&mut hs, &Auth::Basic { user: String::new(), pass: String::new() });
        assert_eq!(auth(&hs), Auth::Basic { user: "".into(), pass: "".into() });
        set_auth(&mut hs, &Auth::None);
        assert!(hs.is_empty());
    }

    #[test]
    fn base64() {
        for s in ["", "a", "ab", "abc", "abcd", "ada:s3cret"] {
            assert_eq!(b64_decode(&b64_encode(s.as_bytes())).as_deref(), Some(s));
        }
        assert_eq!(b64_encode(b"ada:s3cret"), "YWRhOnMzY3JldA==");
    }

    #[test]
    fn variables_resolve() {
        let f = parse("@host = example.com\n@base = https://{{host}}\nGET {{base}}/x?t={{token}}\n");
        let mut env = BTreeMap::new();
        env.insert("token".to_string(), "T".to_string());
        env.insert("host".to_string(), "ignored.example".to_string());
        let vars = scope(&f, &env);
        assert_eq!(resolve(&f.requests[0].url, &vars).unwrap(), "https://example.com/x?t=T");
        assert_eq!(resolve("{{nope}} {{ also }} {{nope}}", &vars), Err(vec!["nope".to_string(), "also".to_string()]));
        let u = resolve("{{$uuid}}", &vars).unwrap();
        assert_eq!((u.len(), &u[14..15]), (36, "4"));
        let n: i64 = resolve("{{$randomInt 5 7}}", &vars).unwrap().parse().unwrap();
        assert!((5..7).contains(&n));
        assert!(resolve("{{$timestamp}}", &vars).unwrap().parse::<u64>().is_ok());
        assert_eq!(iso8601(0), "1970-01-01T00:00:00Z");
        assert_eq!(iso8601(1_700_000_000), "2023-11-14T22:13:20Z");
    }

    #[test]
    fn environments() {
        let mut e = Envs::default();
        e.merge_json(r#"{"$shared": {"v": "1"}, "dev": {"base": "http://localhost", "port": 8080}, "prod": {"base": "https://x"}}"#).unwrap();
        e.merge_json(r#"{"dev": {"token": "secret"}}"#).unwrap();
        assert_eq!(e.names(), vec!["dev".to_string(), "prod".to_string()]);
        let v = e.vars("dev");
        assert_eq!((v["base"].as_str(), v["port"].as_str(), v["token"].as_str(), v["v"].as_str()), ("http://localhost", "8080", "secret", "1"));
        assert!(e.merge_json("[]").is_err());
        let dir = std::env::temp_dir().join(format!("spritzer-envs-{}", std::process::id()));
        let sub = dir.join("api");
        std::fs::create_dir_all(&sub).unwrap();
        std::fs::write(dir.join(ENV_FILE), r#"{"dev": {"a": "1"}}"#).unwrap();
        std::fs::write(dir.join(PRIVATE_ENV_FILE), r#"{"dev": {"b": "2"}}"#).unwrap();
        let (envs, err) = load_envs(&sub.join("x.http"), Some(&dir));
        assert!(err.is_none());
        assert_eq!(envs.vars("dev").len(), 2);
        let (none, _) = load_envs(&sub.join("x.http"), Some(&sub));
        assert!(none.envs.is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn request_under_caret() {
        let t = "@a = 1\n### uno\nGET http://a\n\n### due\nGET http://b\n";
        assert_eq!(request_at_line(t, 0), 0);
        assert_eq!(request_at_line(t, 2), 0);
        assert_eq!(request_at_line(t, 5), 1);
        let t = "GET http://a\n###\nGET http://b\n";
        assert_eq!(request_at_line(t, 0), 0);
        assert_eq!(request_at_line(t, 2), 1);
    }

    #[test]
    fn formatting() {
        assert_eq!(pretty("application/json", "{\"a\":[1,2]}"), "{\n  \"a\": [\n    1,\n    2\n  ]\n}");
        assert_eq!(pretty("text/plain", "{\"a\":1}"), "{\"a\":1}");
        assert_eq!(pretty("application/json", "non json"), "non json");
        let xml = "<?xml version=\"1.0\"?><a x=\"1>2\"><b>testo</b><c/><d><e></e><!-- nota --></d></a>";
        assert_eq!(
            indent_xml(xml),
            "<?xml version=\"1.0\"?>\n<a x=\"1>2\">\n  <b>testo</b>\n  <c/>\n  <d>\n    <e></e>\n    <!-- nota -->\n  </d>\n</a>"
        );
        assert_eq!(pretty("text/xml; charset=utf-8", "<a><b>1</b></a>"), "<a>\n  <b>1</b>\n</a>");
        assert_eq!(BodyKind::of(Some("application/soap+xml"), ""), BodyKind::Xml);
        assert_eq!(BodyKind::of(None, ""), BodyKind::None);
    }
}
