//! JSON, JSONC e JSON Lines: formattatore a token. Commenti, ordine delle chiavi, numeri e
//! escape delle stringhe restano byte per byte; cambiano solo gli spazi fra i token. Segnaposto
//! `{{variabile}}` senza virgolette (file `.http`) valgono come valori.

use super::{Options, FormatError, changed, invalid};
use crate::entity::i18n::{fill, tr};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Tk {
    LBrace,
    RBrace,
    LBracket,
    RBracket,
    Comma,
    Colon,
    Str,
    Atom,
    LineC,
    BlockC,
}

#[derive(Clone, Debug)]
pub(crate) struct Tok {
    pub k: Tk,
    pub s: usize,
    pub e: usize,
    /// Fra il token precedente e questo c'è un a capo.
    pub nl: bool,
}

/// Lunghezza di un segnaposto `{{nome}}` che comincia in `i` (0 se non lo è).
pub(crate) fn placeholder_len(b: &[u8], i: usize) -> usize {
    if !b[i..].starts_with(b"{{") {
        return 0;
    }
    let mut j = i + 2;
    while j < b.len() && j < i + 200 {
        match b[j] {
            b'}' => return if b.get(j + 1) == Some(&b'}') && j > i + 2 { j + 2 - i } else { 0 },
            c if c.is_ascii_alphanumeric() || matches!(c, b'_' | b' ' | b'.' | b'$' | b':' | b'-') => j += 1,
            _ => return 0,
        }
    }
    0
}

pub(crate) fn lex(text: &str) -> Result<Vec<Tok>, FormatError> {
    let b = text.as_bytes();
    let n = b.len();
    let mut out: Vec<Tok> = Vec::new();
    let mut i = 0;
    let mut nl = false;
    while i < n {
        let c = b[i];
        if c == b'\n' {
            nl = true;
            i += 1;
            continue;
        }
        if c.is_ascii_whitespace() {
            i += 1;
            continue;
        }
        let s = i;
        let (k, e) = match c {
            b'/' if b.get(i + 1) == Some(&b'/') => {
                let mut e = text[i..].find('\n').map_or(n, |p| i + p);
                while e > s && b[e - 1].is_ascii_whitespace() {
                    e -= 1;
                }
                (Tk::LineC, e)
            }
            b'/' if b.get(i + 1) == Some(&b'*') => match text[i + 2..].find("*/") {
                Some(p) => (Tk::BlockC, i + 2 + p + 2),
                None => return Err(invalid(text, i, tr("commento non chiuso").to_string())),
            },
            b'"' | b'\'' => {
                let mut j = i + 1;
                loop {
                    match b.get(j) {
                        None | Some(b'\n') => return Err(invalid(text, i, tr("stringa non chiusa").to_string())),
                        Some(b'\\') => j += 2,
                        Some(&q) if q == c => break,
                        _ => j += 1,
                    }
                }
                (Tk::Str, j + 1)
            }
            b'{' if placeholder_len(b, i) == 0 => (Tk::LBrace, i + 1),
            b'}' => (Tk::RBrace, i + 1),
            b'[' => (Tk::LBracket, i + 1),
            b']' => (Tk::RBracket, i + 1),
            b',' => (Tk::Comma, i + 1),
            b':' => (Tk::Colon, i + 1),
            b'/' => return Err(invalid(text, i, tr("carattere inatteso").to_string())),
            _ => {
                let mut j = i;
                while j < n {
                    let ch = b[j];
                    if ch.is_ascii_whitespace() || matches!(ch, b'}' | b'[' | b']' | b',' | b':' | b'"' | b'\'') {
                        break;
                    }
                    if ch == b'/' && matches!(b.get(j + 1), Some(b'/' | b'*')) {
                        break;
                    }
                    if ch == b'{' {
                        let p = placeholder_len(b, j);
                        if p == 0 {
                            break;
                        }
                        j += p;
                        continue;
                    }
                    j += 1;
                }
                if j == i {
                    return Err(invalid(text, i, tr("carattere inatteso").to_string()));
                }
                (Tk::Atom, j)
            }
        };
        out.push(Tok { k, s, e, nl });
        nl = false;
        i = e;
    }
    Ok(out)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum St {
    /// Oggetto: nome o chiusura.
    KeyOrClose,
    Colon,
    Value,
    /// Lista: valore o chiusura.
    ValOrClose,
    CommaOrClose,
}

/// Controlla la struttura; restituisce l'intervallo (primo e ultimo token) di ogni valore di primo livello.
fn validate(text: &str, toks: &[Tok]) -> Result<Vec<(usize, usize)>, FormatError> {
    let err = |i: usize, r: &str| invalid(text, toks[i].s, tr_dyn(r));
    // (è oggetto, stato, indice del token che apre)
    let mut stack: Vec<(bool, St, usize)> = Vec::new();
    let mut tops: Vec<(usize, usize)> = Vec::new();
    for (i, t) in toks.iter().enumerate() {
        match t.k {
            Tk::LineC | Tk::BlockC => continue,
            Tk::LBrace | Tk::LBracket | Tk::Str | Tk::Atom => {
                let key = matches!(stack.last(), Some((true, St::KeyOrClose, _))) && matches!(t.k, Tk::Str | Tk::Atom);
                if key {
                    stack.last_mut().unwrap().1 = St::Colon;
                    continue;
                }
                match stack.last() {
                    None => tops.push((i, i)),
                    Some((true, St::KeyOrClose, _)) => return Err(err(i, "atteso il nome di una proprietà")),
                    Some((true, St::Colon, _)) => return Err(err(i, "manca «:» dopo il nome")),
                    Some((_, St::CommaOrClose, _)) => return Err(err(i, "manca una virgola")),
                    _ => {}
                }
                if matches!(t.k, Tk::LBrace | Tk::LBracket) {
                    stack.push((t.k == Tk::LBrace, if t.k == Tk::LBrace { St::KeyOrClose } else { St::ValOrClose }, i));
                } else {
                    value_done(&mut stack, &mut tops, i);
                }
            }
            Tk::Colon => match stack.last_mut() {
                Some((true, st @ St::Colon, _)) => *st = St::Value,
                _ => return Err(err(i, "«:» inatteso")),
            },
            Tk::Comma => match stack.last_mut() {
                Some((obj, st @ St::CommaOrClose, _)) => *st = if *obj { St::KeyOrClose } else { St::ValOrClose },
                _ => return Err(err(i, "virgola inattesa")),
            },
            Tk::RBrace | Tk::RBracket => {
                let want_obj = t.k == Tk::RBrace;
                match stack.last() {
                    Some(&(obj, st, _)) if obj == want_obj => {
                        if matches!(st, St::Colon | St::Value) {
                            return Err(err(i, "manca il valore"));
                        }
                    }
                    _ => return Err(err(i, "chiusura senza apertura")),
                }
                stack.pop();
                value_done(&mut stack, &mut tops, i);
            }
        }
    }
    if let Some(&(obj, _, open)) = stack.last() {
        return Err(invalid(text, toks[open].s, fill("manca la chiusura di «{}»", &[if obj { "{" } else { "[" }])));
    }
    Ok(tops)
}

fn value_done(stack: &mut [(bool, St, usize)], tops: &mut [(usize, usize)], i: usize) {
    match stack.last_mut() {
        Some(top) => top.1 = St::CommaOrClose,
        None => {
            if let Some(t) = tops.last_mut() {
                t.1 = i;
            }
        }
    }
}

/// Traduzione di un motivo scelto a runtime fra quelli noti.
fn tr_dyn(r: &str) -> String {
    match r {
        "atteso il nome di una proprietà" => tr("atteso il nome di una proprietà"),
        "manca «:» dopo il nome" => tr("manca «:» dopo il nome"),
        "manca una virgola" => tr("manca una virgola"),
        "«:» inatteso" => tr("«:» inatteso"),
        "virgola inattesa" => tr("virgola inattesa"),
        "manca il valore" => tr("manca il valore"),
        "chiusura senza apertura" => tr("chiusura senza apertura"),
        _ => r,
    }
    .to_string()
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Sep {
    None,
    Space,
    Newline,
}

struct W<'a> {
    out: String,
    depth: usize,
    unit: &'a str,
    at_bol: bool,
    sep: Sep,
}

impl W<'_> {
    fn newline(&mut self) {
        if !self.out.is_empty() && !self.out.ends_with('\n') {
            self.out.push('\n');
        }
        self.at_bol = true;
    }

    fn put(&mut self, s: &str) {
        match self.sep {
            Sep::Newline => self.newline(),
            Sep::Space if !self.at_bol => self.out.push(' '),
            _ => {}
        }
        self.sep = Sep::None;
        if self.at_bol {
            for _ in 0..self.depth {
                self.out.push_str(self.unit);
            }
            self.at_bol = false;
        }
        self.out.push_str(s);
    }
}

pub(crate) fn format(text: &str, opts: &Options) -> Result<String, FormatError> {
    let toks = lex(text)?;
    let tops = validate(text, &toks)?;
    // Più valori di primo livello, ognuno su una riga: JSON Lines, restano compatti uno per riga.
    let compact = tops.len() >= 2 && tops.iter().all(|&(a, z)| !text[toks[a].s..toks[z].e].contains('\n'));
    let unit = opts.unit(2);
    let mut w = W { out: String::with_capacity(text.len() + text.len() / 4), depth: 0, unit: &unit, at_bol: true, sep: Sep::None };
    let mut nesting = 0usize;
    let mut i = 0;
    while i < toks.len() {
        let t = &toks[i];
        let s = &text[t.s..t.e];
        match t.k {
            Tk::LineC | Tk::BlockC => {
                if !t.nl && !w.out.is_empty() {
                    // In coda a quanto precede (anche dopo `{` o `,`, il cui a capo è ancora da fare).
                    w.out.push(' ');
                    w.out.push_str(s);
                    if t.k == Tk::LineC {
                        w.sep = Sep::Newline;
                    }
                } else {
                    w.sep = Sep::Newline;
                    w.put(s);
                    w.sep = Sep::Newline;
                }
            }
            Tk::LBrace | Tk::LBracket => {
                if nesting == 0 && !w.out.is_empty() {
                    w.sep = Sep::Newline;
                }
                w.put(s);
                let close = if t.k == Tk::LBrace { Tk::RBrace } else { Tk::RBracket };
                if toks.get(i + 1).is_some_and(|n| n.k == close) {
                    w.put(&text[toks[i + 1].s..toks[i + 1].e]);
                    i += 1;
                    if nesting == 0 {
                        w.sep = Sep::None;
                    }
                } else {
                    nesting += 1;
                    if compact {
                        w.sep = Sep::None;
                    } else {
                        w.depth += 1;
                        w.sep = Sep::Newline;
                    }
                }
            }
            Tk::RBrace | Tk::RBracket => {
                nesting = nesting.saturating_sub(1);
                if compact {
                    w.sep = Sep::None;
                } else {
                    w.depth = w.depth.saturating_sub(1);
                    w.sep = Sep::Newline;
                }
                w.put(s);
            }
            Tk::Comma => {
                w.put(s);
                w.sep = if compact { Sep::Space } else { Sep::Newline };
            }
            Tk::Colon => {
                w.put(s);
                w.sep = Sep::Space;
            }
            Tk::Str | Tk::Atom => {
                if nesting == 0 && !w.out.is_empty() {
                    w.sep = Sep::Newline;
                }
                w.put(s);
            }
        }
        i += 1;
    }
    let out = w.out;
    // Verifica: stessi token (e stessi testi) prima e dopo.
    let after = lex(&out).map_err(|_| changed(text))?;
    if after.len() != toks.len() || after.iter().zip(&toks).any(|(a, b)| a.k != b.k || out[a.s..a.e] != text[b.s..b.e]) {
        return Err(changed(text));
    }
    Ok(out)
}
