//! SQL: clausole a capo (SELECT, FROM, WHERE, GROUP BY, ORDER BY, HAVING, JOIN, UNION, VALUES,
//! SET…), colonne del SELECT una per riga, AND/OR rientrati, sottoquery rientrate, CASE…END
//! leggibile, parole chiave sicure in maiuscolo. Si formattano solo `SELECT`, `WITH`, `INSERT`,
//! `UPDATE`, `DELETE` e `VALUES`; ogni altra istruzione (DDL, blocchi PL/SQL e T-SQL, `MERGE`,
//! comandi di SQL*Plus, la riga `/`) resta com'era, a parte gli spazi a fine riga. Identificatori,
//! stringhe, commenti e numeri non cambiano; un commento `--` è sempre seguito da un a capo.
//! Il `lex` di `entity::sql` non conosce `q'[…]'` di Oracle: prima di leggere il testo quelle
//! stringhe si mascherano con una stringa della stessa lunghezza.

use super::{Options, FormatError, changed, invalid, trim_lines};
use crate::entity::i18n::tr;
use crate::entity::sql::{self as q, TokKind, Token};

/// Oltre questa profondità di parentesi non si formatta (costo lineare garantito).
const MAX_DEPTH: usize = 200;

fn word_byte(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_' || c == b'$' || c == b'#' || c == b'@' || c >= 0x80
}

/// Copia di `text` (stessa lunghezza in byte) con le stringhe `q'[…]'` di Oracle sostituite da
/// `'xxx'`; `None` se non ce ne sono.
fn mask_q(text: &str) -> Option<String> {
    let b = text.as_bytes();
    let n = b.len();
    let mut out: Option<Vec<u8>> = None;
    let mut i = 0;
    while i < n {
        let c = b[i];
        match c {
            b'-' if b.get(i + 1) == Some(&b'-') => i = text[i..].find('\n').map_or(n, |p| i + p),
            b'/' if b.get(i + 1) == Some(&b'*') => {
                let (mut depth, mut j) = (1, i + 2);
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
                i = j.min(n);
            }
            b'\'' => {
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
                i = j.min(n);
            }
            b'"' | b'`' | b'[' => {
                let close = if c == b'[' { b']' } else { c };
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
                i = j.min(n);
            }
            _ if word_byte(c) => {
                let start = i;
                let mut j = i;
                while j < n && word_byte(b[j]) {
                    j += 1;
                }
                // `q'`, `nq'` a inizio parola.
                let w = &b[start..j];
                let qlen = if w.eq_ignore_ascii_case(b"q") {
                    Some(1)
                } else if w.eq_ignore_ascii_case(b"nq") {
                    Some(2)
                } else {
                    None
                };
                if let Some(ql) = qlen
                    && j == start + ql
                    && b.get(j) == Some(&b'\'')
                    && let Some(d) = text[j + 1..].chars().next()
                    && !d.is_whitespace()
                    && d != '\''
                {
                    let close = match d {
                        '[' => ']',
                        '(' => ')',
                        '{' => '}',
                        '<' => '>',
                        o => o,
                    };
                    let pat = format!("{close}'");
                    let from = j + 1 + d.len_utf8();
                    let end = text[from..].find(&pat).map_or(n, |p| from + p + pat.len());
                    let buf = out.get_or_insert_with(|| b.to_vec());
                    buf[start] = b'\'';
                    for x in &mut buf[start + 1..end - 1] {
                        *x = b'x';
                    }
                    buf[end - 1] = b'\'';
                    i = end;
                } else {
                    i = j;
                }
            }
            _ => i += 1,
        }
    }
    out.map(|v| String::from_utf8(v).unwrap_or_default())
}

/// Token di `text` (le stringhe `q'…'` mascherate), ranges sul testo originale.
fn tokens(text: &str) -> (String, Vec<Token>) {
    let masked = mask_q(text).unwrap_or_else(|| text.to_string());
    let toks = q::lex(&masked, true);
    (masked, toks)
}

/// Scrittura del testo: righe con rientro, `\n` solo quando serve.
struct L {
    out: String,
    unit: String,
    /// Siamo all'inizio della riga (c'è al più il rientro).
    bol: bool,
    line_start: usize,
    line_indent: usize,
    /// Prima di scrivere ancora va a capo a questo rientro (dopo un commento `--`).
    force: Option<usize>,
}

impl L {
    fn nl(&mut self, ind: usize) {
        self.force = None;
        if self.bol {
            self.out.truncate(self.line_start);
        } else {
            let t = self.out.trim_end_matches(' ').len();
            self.out.truncate(t);
            if !self.out.is_empty() {
                self.out.push('\n');
            }
        }
        self.line_start = self.out.len();
        for _ in 0..ind {
            self.out.push_str(&self.unit);
        }
        self.line_indent = ind;
        self.bol = true;
    }

    fn put(&mut self, s: &str, space: bool) {
        if let Some(ind) = self.force.take() {
            self.nl(ind);
        }
        if !self.bol && space {
            self.out.push(' ');
        }
        self.out.push_str(s);
        self.bol = false;
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Fk {
    Top,
    Sub,
    Plain,
    Case,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Cl {
    None,
    Select,
    From,
    Join,
    Where,
    GroupBy,
    OrderBy,
    Set,
    Values,
    With,
    Other,
}

struct Frame {
    kind: Fk,
    base: usize,
    clause: Cl,
    /// Elenco del SELECT/SET/VALUES su più righe.
    multi: bool,
    multi_from: bool,
    between: u32,
    close_indent: usize,
    /// Indice del primo elemento dell'elenco, davanti al quale si va a capo.
    first_item: usize,
    case_ci: usize,
    case_multi: bool,
}

impl Frame {
    fn new(kind: Fk, base: usize) -> Frame {
        Frame { kind, base, clause: Cl::None, multi: false, multi_from: false, between: 0, close_indent: 0, first_item: usize::MAX, case_ci: 0, case_multi: false }
    }
}

struct Item {
    kind: TokKind,
    s: usize,
    e: usize,
    /// A capo fra il token precedente e questo.
    nl: usize,
    ws: bool,
    /// Minuscolo (parole e segni).
    lw: String,
}

/// Parole chiave sicure: sempre in maiuscolo (se non qualificate da un punto).
const UPPER: &[&str] = &[
    "and", "or", "not", "in", "is", "null", "as", "on", "like", "between", "exists", "case", "when", "then", "else", "end", "distinct", "union",
    "intersect", "except", "minus", "using", "any", "some",
];
/// Parole dopo le quali una `(` va staccata.
const SPACE_PAREN: &[&str] = &[
    "select", "from", "where", "having", "by", "in", "and", "or", "not", "on", "join", "as", "using", "exists", "any", "all", "some", "when", "then", "else",
    "union", "intersect", "except", "minus", "set", "values", "into", "like", "between", "case", "is", "distinct", "limit", "offset", "with", "insert", "update",
    "delete", "apply",
];
const JOIN_PREFIX: &[&str] = &["natural", "inner", "left", "right", "full", "cross", "outer", "semi", "anti"];
const CLAUSE_STOP: &[&str] = &[
    "from", "where", "group", "order", "having", "union", "intersect", "except", "minus", "limit", "offset", "fetch", "window", "qualify", "returning", "into",
];

struct Eng<'a> {
    src: &'a str,
    items: Vec<Item>,
    /// Per ogni `(` l'indice della `)` che la chiude.
    close: Vec<usize>,
    /// Per ogni `CASE` l'indice dell'`END` che lo chiude (`usize::MAX` se manca).
    case_end: Vec<usize>,
    /// `when_pref[k]` = numero di `WHEN` nei token prima di `k`.
    when_pref: Vec<usize>,
    w: L,
    frames: Vec<Frame>,
    /// Ultimo token (non commento) scritto.
    prev: Option<usize>,
    /// Prima parola dell'istruzione (minuscola).
    first: String,
}

impl Eng<'_> {
    fn is_word(&self, p: usize, w: &str) -> bool {
        self.items.get(p).is_some_and(|i| i.kind == TokKind::Word && i.lw == w)
    }

    fn is_punct(&self, p: usize, s: &str) -> bool {
        self.items.get(p).is_some_and(|i| i.kind == TokKind::Punct && i.lw == s)
    }

    fn next_sig(&self, p: usize) -> Option<usize> {
        (p + 1..self.items.len()).find(|&k| self.items[k].kind != TokKind::Comment)
    }

    fn text(&self, p: usize) -> &str {
        &self.src[self.items[p].s..self.items[p].e]
    }

    /// Numero di parole di un JOIN che comincia in `p`.
    fn join_len(&self, p: usize) -> Option<usize> {
        let mut k = p;
        let mut pre = 0;
        while self.items.get(k).is_some_and(|i| i.kind == TokKind::Word && JOIN_PREFIX.contains(&i.lw.as_str())) && pre < 3 {
            k += 1;
            pre += 1;
        }
        if self.is_word(k, "join") || (pre == 0 && self.is_word(k, "straight_join")) {
            return Some(k + 1 - p);
        }
        if pre > 0 && self.is_word(k, "apply") && (self.is_word(p, "cross") || self.is_word(p, "outer")) {
            return Some(k + 1 - p);
        }
        None
    }

    /// Dopo `p` (inizio di un elenco): quante virgole di primo livello prima della prossima clausola.
    fn commas(&self, from: usize, stop_at_join: bool) -> usize {
        let mut k = from;
        let mut n = 0;
        let mut case_depth = 0;
        while k < self.items.len() {
            let it = &self.items[k];
            match it.kind {
                TokKind::Punct if it.lw == "(" => {
                    k = self.close[k].max(k);
                }
                TokKind::Punct if it.lw == ")" => break,
                TokKind::Punct if it.lw == "," && case_depth == 0 => n += 1,
                TokKind::Semi | TokKind::Go => break,
                TokKind::Word => {
                    if it.lw == "case" {
                        case_depth += 1;
                    } else if it.lw == "end" && case_depth > 0 {
                        case_depth -= 1;
                    } else if case_depth == 0 && self.is_stop(k) {
                        break;
                    } else if case_depth == 0 && stop_at_join && self.join_len(k).is_some() {
                        break;
                    }
                }
                _ => {}
            }
            k += 1;
        }
        n
    }

    /// La parola in `k` apre una nuova clausola (fine dell'elenco che si sta contando)?
    fn is_stop(&self, k: usize) -> bool {
        let it = &self.items[k];
        let nx = self.next_sig(k);
        let yes = match it.lw.as_str() {
            "start" => nx.is_some_and(|n| self.is_word(n, "with")),
            "connect" => nx.is_some_and(|n| self.is_word(n, "by")),
            "for" => nx.is_some_and(|n| ["update", "share", "no", "key", "xml", "json"].iter().any(|w| self.is_word(n, w))),
            w => CLAUSE_STOP.contains(&w),
        };
        yes && !self.dotted(k)
    }

    fn dotted(&self, p: usize) -> bool {
        let before = (0..p).rev().find(|&k| self.items[k].kind != TokKind::Comment);
        before.is_some_and(|b| self.is_punct(b, ".")) || self.next_sig(p).is_some_and(|n| self.is_punct(n, "."))
    }

    /// Prima posizione dopo `SELECT` e i suoi modificatori (DISTINCT, TOP n, suggerimenti `/*+`).
    fn after_select_mods(&self, p: usize) -> usize {
        let mut j = p + 1;
        loop {
            let Some(it) = self.items.get(j) else { return j };
            let t = &self.src[it.s..it.e];
            if it.kind == TokKind::Comment && t.starts_with("/*+") {
                j += 1;
            } else if it.kind == TokKind::Word && matches!(it.lw.as_str(), "distinct" | "all" | "unique" | "distinctrow") {
                j += 1;
            } else if it.kind == TokKind::Word && it.lw == "top" {
                j += 1;
                match self.items.get(j) {
                    Some(n) if n.kind == TokKind::Number => j += 1,
                    Some(n) if n.kind == TokKind::Punct && n.lw == "(" => j = self.close[j].max(j) + 1,
                    _ => {}
                }
                if self.is_word(j, "percent") {
                    j += 1;
                }
                if self.is_word(j, "with") && self.is_word(j + 1, "ties") {
                    j += 2;
                }
            } else {
                return j;
            }
        }
    }

    fn space(&self, p: usize) -> bool {
        if self.w.bol {
            return false;
        }
        let cur = &self.items[p];
        let Some(pv) = self.prev else { return false };
        let prev = &self.items[pv];
        if cur.kind == TokKind::Punct && matches!(cur.lw.as_str(), ")" | "," | ".") {
            return false;
        }
        if prev.kind == TokKind::Punct && matches!(prev.lw.as_str(), "(" | ".") {
            return false;
        }
        if prev.kind == TokKind::Punct && prev.lw == "," {
            return true;
        }
        if cur.kind == TokKind::Punct && cur.lw == "(" && prev.kind == TokKind::Word && SPACE_PAREN.contains(&prev.lw.as_str()) {
            return true;
        }
        cur.ws
    }

    fn word_out(&self, p: usize, upper: bool) -> String {
        if upper { self.items[p].lw.to_ascii_uppercase() } else { self.text(p).to_string() }
    }

    fn top(&mut self) -> &mut Frame {
        self.frames.last_mut().expect("pila vuota")
    }

    fn emit(&mut self, s: &str, p: usize) {
        let sp = self.space(p);
        self.w.put(s, sp);
        self.prev = Some(p);
    }

    fn run(&mut self) -> Result<(), FormatError> {
        let n = self.items.len();
        let mut p = 0;
        let mut started = false;
        while p < n {
            // Primo elemento di un elenco su più righe: si va a capo davanti.
            if let Some(f) = self.frames.last()
                && f.first_item == p
            {
                if self.items[p].kind == TokKind::Comment {
                    // Un commento subito dopo SELECT/SET/VALUES resta sulla loro riga.
                    self.top().first_item = p + 1;
                } else if f.multi {
                    let ind = f.base + 1;
                    self.top().first_item = usize::MAX;
                    self.w.nl(ind);
                }
            }
            let (kind, lw) = (self.items[p].kind, self.items[p].lw.clone());
            match kind {
                TokKind::Comment => {
                    let t = self.text(p).trim_end().to_string();
                    let trailing = self.items[p].nl == 0 && started && !self.w.bol;
                    if trailing {
                        // In coda, senza consumare l'a capo già deciso.
                        self.w.out.push(' ');
                        self.w.out.push_str(&t);
                    } else {
                        let next_clause = self.next_sig(p).is_some_and(|k| self.starts_clause(k));
                        let f = self.frames.last().expect("pila vuota");
                        let ind = if next_clause || f.clause == Cl::None { f.base } else { f.base + 1 };
                        self.w.nl(ind);
                        self.w.put(&t, false);
                        self.w.force = Some(ind);
                    }
                    if t.starts_with("--") && self.w.force.is_none() {
                        self.w.force = Some(self.w.line_indent);
                    }
                    p += 1;
                    continue;
                }
                TokKind::Punct if lw == "(" => {
                    let next = self.next_sig(p);
                    let sub = next.is_some_and(|k| self.is_word(k, "select") || self.is_word(k, "with"));
                    if self.frames.len() >= MAX_DEPTH {
                        return Err(invalid(self.src, self.items[p].s, tr("troppe parentesi annidate").to_string()));
                    }
                    self.emit("(", p);
                    if sub {
                        let ci = self.w.line_indent;
                        let mut f = Frame::new(Fk::Sub, ci + 1);
                        f.close_indent = ci;
                        self.frames.push(f);
                        self.w.nl(ci + 1);
                    } else {
                        self.frames.push(Frame::new(Fk::Plain, 0));
                    }
                }
                TokKind::Punct if lw == ")" => {
                    while self.frames.last().is_some_and(|f| f.kind == Fk::Case) {
                        self.frames.pop();
                    }
                    match self.frames.last().map(|f| (f.kind, f.close_indent)) {
                        Some((Fk::Sub, ci)) => {
                            self.frames.pop();
                            self.w.nl(ci);
                            self.emit(")", p);
                        }
                        Some((Fk::Plain, _)) => {
                            self.frames.pop();
                            self.emit(")", p);
                        }
                        _ => return Err(invalid(self.src, self.items[p].s, tr("parentesi non bilanciate").to_string())),
                    }
                }
                TokKind::Punct if lw == "," => {
                    self.emit(",", p);
                    let f = self.frames.last().expect("pila vuota");
                    if matches!(f.kind, Fk::Top | Fk::Sub) {
                        let b = f.base;
                        // L'a capo viene al prossimo token: un commento in coda alla virgola resta sulla riga.
                        match f.clause {
                            Cl::Select | Cl::Set | Cl::Values if f.multi => self.w.force = Some(b + 1),
                            Cl::From if f.multi_from => self.w.force = Some(b + 1),
                            Cl::With => self.w.force = Some(b),
                            _ => {}
                        }
                    }
                }
                TokKind::Word => {
                    p = self.word(p)?;
                    started = true;
                    continue;
                }
                _ => {
                    let t = self.text(p).to_string();
                    self.emit(&t, p);
                }
            }
            started = true;
            p += 1;
        }
        Ok(())
    }

    /// Il token `p` comincia una clausola (per il rientro dei commenti)?
    fn starts_clause(&self, p: usize) -> bool {
        let it = &self.items[p];
        it.kind == TokKind::Word
            && (matches!(it.lw.as_str(), "select" | "from" | "where" | "group" | "order" | "having" | "union" | "intersect" | "except" | "minus" | "limit" | "set" | "values")
                || self.join_len(p).is_some())
    }

    fn clause(&mut self, p: usize, text: &str, cl: Cl) {
        let b = self.frames.last().expect("pila vuota").base;
        self.w.nl(b);
        self.emit(text, p);
        self.top().clause = cl;
    }

    /// Una parola; restituisce l'indice del prossimo token.
    fn word(&mut self, p: usize) -> Result<usize, FormatError> {
        let lw = self.items[p].lw.clone();
        let dotted = self.dotted(p);
        let fk = self.frames.last().expect("pila vuota").kind;
        let in_clause = matches!(fk, Fk::Top | Fk::Sub);
        let base = self.frames.last().expect("pila vuota").base;
        let next = self.next_sig(p);
        if !dotted {
            // CASE … END.
            if lw == "case" {
                let end = Some(self.case_end[p]).filter(|&e| e != usize::MAX);
                let span = end.map_or(0, |e| self.items[e].e - self.items[p].s);
                let whens = end.map_or(0, |e| self.when_pref[e] - self.when_pref[p]);
                let ci = self.w.line_indent;
                let mut f = Frame::new(Fk::Case, ci);
                f.case_ci = ci;
                f.case_multi = span > 60 || whens >= 2;
                self.emit("CASE", p);
                self.frames.push(f);
                return Ok(p + 1);
            }
            if fk == Fk::Case {
                let (ci, multi) = {
                    let f = self.frames.last().expect("pila vuota");
                    (f.case_ci, f.case_multi)
                };
                match lw.as_str() {
                    "when" | "else" => {
                        if multi {
                            self.w.nl(ci + 1);
                        }
                        let t = self.word_out(p, true);
                        self.emit(&t, p);
                        return Ok(p + 1);
                    }
                    "end" => {
                        self.frames.pop();
                        if multi {
                            self.w.nl(ci);
                        }
                        self.emit("END", p);
                        return Ok(p + 1);
                    }
                    _ => {}
                }
            }
            if in_clause {
                match lw.as_str() {
                    "with" if self.prev.is_none() => {
                        self.clause(p, "WITH", Cl::With);
                        return Ok(p + 1);
                    }
                    "select" => {
                        self.clause(p, "SELECT", Cl::Select);
                        let first = self.after_select_mods(p);
                        let multi = self.commas(first, false) > 0;
                        let f = self.top();
                        f.multi = multi;
                        f.first_item = first;
                        return Ok(p + 1);
                    }
                    "from" => {
                        let after_delete = self.prev.is_some_and(|k| self.is_word(k, "delete"));
                        if after_delete {
                            self.emit("FROM", p);
                            self.top().clause = Cl::From;
                        } else {
                            self.clause(p, "FROM", Cl::From);
                        }
                        let multi = self.commas(p + 1, true) > 0;
                        self.top().multi_from = multi;
                        return Ok(p + 1);
                    }
                    "where" => {
                        self.clause(p, "WHERE", Cl::Where);
                        return Ok(p + 1);
                    }
                    "having" => {
                        self.clause(p, "HAVING", Cl::Where);
                        return Ok(p + 1);
                    }
                    "group" | "order" if next.is_some_and(|k| self.is_word(k, "by")) => {
                        let by = next.unwrap_or(p);
                        let (t, cl) = if lw == "group" { ("GROUP BY", Cl::GroupBy) } else { ("ORDER BY", Cl::OrderBy) };
                        self.clause(p, t, cl);
                        return Ok(by + 1);
                    }
                    "union" | "intersect" | "except" | "minus" => {
                        let mut t = lw.to_ascii_uppercase();
                        let mut k = p + 1;
                        if let Some(n) = next
                            && (self.is_word(n, "all") || self.is_word(n, "distinct"))
                        {
                            t.push(' ');
                            t.push_str(&self.items[n].lw.to_ascii_uppercase());
                            k = n + 1;
                        }
                        self.clause(p, &t, Cl::Other);
                        return Ok(k);
                    }
                    "limit" | "offset" | "fetch" | "window" | "qualify" | "returning" => {
                        self.clause(p, &lw.to_ascii_uppercase(), Cl::Other);
                        return Ok(p + 1);
                    }
                    "for" if next.is_some_and(|k| ["update", "share", "no", "key", "xml", "json"].iter().any(|w| self.is_word(k, w))) => {
                        self.clause(p, "FOR", Cl::Other);
                        return Ok(p + 1);
                    }
                    "connect" | "start" if next.is_some_and(|k| self.is_word(k, if lw == "connect" { "by" } else { "with" })) => {
                        let nx = next.unwrap_or(p);
                        let t = format!("{} {}", lw.to_ascii_uppercase(), self.items[nx].lw.to_ascii_uppercase());
                        self.clause(p, &t, Cl::Other);
                        return Ok(nx + 1);
                    }
                    "set" if self.first == "update" && fk == Fk::Top => {
                        self.clause(p, "SET", Cl::Set);
                        let multi = self.commas(p + 1, false) > 0;
                        let f = self.top();
                        f.multi = multi;
                        f.first_item = p + 1;
                        return Ok(p + 1);
                    }
                    "values" => {
                        self.clause(p, "VALUES", Cl::Values);
                        let multi = self.commas(p + 1, false) > 0;
                        let f = self.top();
                        f.multi = multi;
                        f.first_item = p + 1;
                        return Ok(p + 1);
                    }
                    "insert" | "update" | "delete" if self.prev.is_none() => {
                        self.clause(p, &lw.to_ascii_uppercase(), Cl::Other);
                        // `INSERT INTO`: INTO resta sulla riga.
                        if lw == "insert"
                            && let Some(n) = next
                            && self.is_word(n, "into")
                        {
                            self.emit("INTO", n);
                            return Ok(n + 1);
                        }
                        return Ok(p + 1);
                    }
                    "between" => {
                        self.top().between += 1;
                    }
                    "and" | "or" if matches!(self.frames.last().map(|f| f.clause), Some(Cl::Where)) => {
                        if lw == "and" && self.top().between > 0 {
                            self.top().between -= 1;
                        } else {
                            self.w.nl(base + 1);
                        }
                        let t = lw.to_ascii_uppercase();
                        self.emit(&t, p);
                        return Ok(p + 1);
                    }
                    _ => {}
                }
                if let Some(len) = self.join_len(p) {
                    let b = self.frames.last().expect("pila vuota").base;
                    self.w.nl(b + 1);
                    for k in p..p + len {
                        let t = self.items[k].lw.to_ascii_uppercase();
                        self.emit(&t, k);
                    }
                    self.top().clause = Cl::Join;
                    return Ok(p + len);
                }
            }
        }
        // Parola comune: maiuscola solo se sicuramente una parola chiave.
        let upper = !dotted
            && (UPPER.contains(&lw.as_str())
                || (matches!(lw.as_str(), "asc" | "desc") && in_clause && self.frames.last().is_some_and(|f| f.clause == Cl::OrderBy))
                || (lw == "all" && (next.is_some_and(|k| self.is_punct(k, "(")) || self.prev.is_some_and(|k| ["union", "select", "intersect", "except", "minus"].iter().any(|w| self.is_word(k, w)))))
                || (lw == "into" && self.first == "insert"));
        let t = self.word_out(p, upper);
        self.emit(&t, p);
        Ok(p + 1)
    }

}

/// Formatta una istruzione (token `toks` di `src`).
fn layout(src: &str, toks: &[Token], unit: &str) -> Result<String, FormatError> {
    let mut items = Vec::with_capacity(toks.len());
    let mut prev_end = toks[0].range.start;
    for t in toks {
        let gap = &src[prev_end..t.range.start];
        let text = &src[t.range.clone()];
        items.push(Item {
            kind: t.kind,
            s: t.range.start,
            e: t.range.end,
            nl: gap.matches('\n').count(),
            ws: !gap.is_empty(),
            lw: if matches!(t.kind, TokKind::Word | TokKind::Punct) { text.to_ascii_lowercase() } else { String::new() },
        });
        prev_end = t.range.end;
    }
    // Parentesi: indice della chiusura di ciascuna apertura.
    let mut close = vec![usize::MAX; items.len()];
    let mut stack: Vec<usize> = Vec::new();
    for (k, it) in items.iter().enumerate() {
        if it.kind == TokKind::Punct {
            if it.lw == "(" {
                stack.push(k);
            } else if it.lw == ")" {
                match stack.pop() {
                    Some(o) => close[o] = k,
                    None => return Err(invalid(src, it.s, tr("parentesi non bilanciate").to_string())),
                }
            }
        }
    }
    if let Some(&o) = stack.last() {
        return Err(invalid(src, items[o].s, tr("parentesi non bilanciate").to_string()));
    }
    let mut case_end = vec![usize::MAX; items.len()];
    let mut when_pref = vec![0usize; items.len() + 1];
    let mut cases: Vec<usize> = Vec::new();
    for (k, it) in items.iter().enumerate() {
        when_pref[k + 1] = when_pref[k] + usize::from(it.kind == TokKind::Word && it.lw == "when");
        if it.kind == TokKind::Word {
            if it.lw == "case" {
                cases.push(k);
            } else if it.lw == "end"
                && let Some(c) = cases.pop()
            {
                case_end[c] = k;
            }
        }
    }
    let first = items.iter().find(|i| i.kind == TokKind::Word).map(|i| i.lw.clone()).unwrap_or_default();
    let mut e = Eng {
        src,
        items,
        close,
        case_end,
        when_pref,
        w: L { out: String::new(), unit: unit.to_string(), bol: true, line_start: 0, line_indent: 0, force: None },
        frames: vec![Frame::new(Fk::Top, 0)],
        prev: None,
        first,
    };
    e.run()?;
    Ok(e.w.out)
}

/// Istruzione che si sa formattare?
fn formattable(src: &str, toks: &[Token]) -> bool {
    let words: Vec<String> = toks.iter().filter(|t| t.kind == TokKind::Word).take(2).map(|t| src[t.range.clone()].to_ascii_lowercase()).collect();
    match words.first().map(String::as_str) {
        Some("select" | "with" | "update" | "delete" | "values") => toks.first().is_some_and(|t| t.kind == TokKind::Word),
        Some("insert") => toks.first().is_some_and(|t| t.kind == TokKind::Word) && words.get(1).is_some_and(|w| w == "into"),
        _ => false,
    }
}

/// Il token occupa da solo la sua riga?
fn alone_on_line(text: &str, r: &std::ops::Range<usize>) -> bool {
    let ls = text[..r.start].rfind('\n').map_or(0, |p| p + 1);
    let le = text[r.end..].find('\n').map_or(text.len(), |p| r.end + p);
    text[ls..r.start].trim().is_empty() && text[r.end..le].trim().is_empty()
}

struct Out {
    s: String,
    /// L'ultima riga finisce con un commento `--`.
    line_comment: bool,
}

impl Out {
    fn line(&mut self, blank: bool) {
        if !self.s.is_empty() {
            self.s.push('\n');
            if blank {
                self.s.push('\n');
            }
        }
        self.line_comment = false;
    }

    fn append(&mut self, t: &str) {
        if self.line_comment {
            self.s.push('\n');
            self.line_comment = false;
        }
        self.s.push_str(t);
    }
}

pub(crate) fn format(text: &str, opts: &Options) -> Result<String, FormatError> {
    let (masked, toks) = tokens(text);
    let stmts = q::split(&masked, q::Script::TSql);
    let unit = opts.unit(4);
    let mut out = Out { s: String::with_capacity(text.len() + text.len() / 4), line_comment: false };
    let mut ti = 0;
    let mut prev_end = 0usize;
    let gap = |out: &mut Out, t: &Token, prev_end: usize, first: bool| {
        let between = &text[prev_end..t.range.start];
        let t_text = &text[t.range.clone()];
        match t.kind {
            TokKind::Comment => {
                let trailing = !first && !between.contains('\n');
                let body = if t_text.starts_with("--") { t_text.trim_end() } else { t_text };
                if trailing && !out.line_comment {
                    out.s.push(' ');
                } else {
                    out.line(between.matches('\n').count() >= 2 && !first);
                }
                out.s.push_str(body);
                out.line_comment = t_text.starts_with("--");
            }
            TokKind::Semi => out.append(";"),
            _ => {
                out.line(between.matches('\n').count() >= 2 && !first);
                out.s.push_str(t_text.trim_end());
            }
        }
    };
    let mut first = true;
    for st in &stmts {
        while ti < toks.len() && toks[ti].range.start < st.range.start {
            gap(&mut out, &toks[ti], prev_end, first);
            prev_end = toks[ti].range.end;
            first = false;
            ti += 1;
        }
        let s_idx = ti;
        while ti < toks.len() && toks[ti].range.start < st.range.end {
            ti += 1;
        }
        // Una riga con la sola `/` (SQL*Plus) chiude l'istruzione che la precede.
        let all = &toks[s_idx..ti];
        let mut pieces: Vec<&[Token]> = Vec::new();
        let mut from_k = 0;
        for (k, t) in all.iter().enumerate() {
            if t.kind == TokKind::Punct && &text[t.range.clone()] == "/" && alone_on_line(text, &t.range) {
                pieces.push(&all[from_k..k]);
                pieces.push(&all[k..k + 1]);
                from_k = k + 1;
            }
        }
        pieces.push(&all[from_k..]);
        for stoks in pieces {
            if stoks.is_empty() {
                continue;
            }
            let between = &text[prev_end..stoks[0].range.start];
            out.line(between.matches('\n').count() >= 2 && !first);
            let slash = stoks.len() == 1 && stoks[0].kind == TokKind::Punct && &text[stoks[0].range.clone()] == "/" && alone_on_line(text, &stoks[0].range);
            if slash {
                out.s.push('/');
            } else if !st.block && formattable(&masked, stoks) {
                let body = layout(text, stoks, &unit)?;
                out.s.push_str(&body);
            } else {
                // Com'era, dall'inizio della riga se prima c'è solo rientro; spazi a fine riga tolti.
                let s = stoks[0].range.start;
                let ls = text[..s].rfind('\n').map_or(0, |p| p + 1);
                let from = if text[ls..s].trim().is_empty() { ls } else { s };
                let e = stoks[stoks.len() - 1].range.end;
                let prot: Vec<std::ops::Range<usize>> = stoks
                    .iter()
                    .filter(|t| matches!(t.kind, TokKind::Str | TokKind::Quoted | TokKind::Comment) && text[t.range.clone()].contains('\n'))
                    .map(|t| t.range.start - from..t.range.end - from)
                    .collect();
                out.s.push_str(&trim_lines(&text[from..e], &prot));
            }
            prev_end = stoks[stoks.len() - 1].range.end;
            first = false;
        }
    }
    while ti < toks.len() {
        gap(&mut out, &toks[ti], prev_end, first);
        prev_end = toks[ti].range.end;
        first = false;
        ti += 1;
    }
    let result = out.s;
    // Verifica: stessi token (parole chiave senza badare alle maiuscole).
    let sig = |s: &str| -> Vec<(TokKind, String)> {
        let (_, tk) = tokens(s);
        tk.into_iter()
            .map(|t| {
                let x = &s[t.range.clone()];
                (t.kind, if t.kind == TokKind::Word { x.to_ascii_lowercase() } else { x.trim_end().to_string() })
            })
            .collect()
    };
    if sig(text) != sig(&result) {
        return Err(changed(text));
    }
    Ok(result)
}
