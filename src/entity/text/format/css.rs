//! CSS (e SCSS/Less con le graffe): una dichiarazione per riga, rientro di 2, un selettore per
//! riga. Commenti, stringhe e `url()` restano intatti; fra i token si cambiano solo gli spazi
//! (mai si aggiunge o si toglie un carattere significativo, nemmeno il `;` finale).

use super::{Options, FormatError, changed, invalid};
use crate::entity::i18n::{fill, tr};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ck {
    Word,
    Str,
    Comment,
    LineComment,
    LBrace,
    RBrace,
    Semi,
    Colon,
    Comma,
    LParen,
    RParen,
}

#[derive(Clone, Debug)]
struct Tok {
    k: Ck,
    s: usize,
    e: usize,
    /// Spazio bianco prima del token.
    ws: bool,
    /// A capo prima del token.
    nl: usize,
}

fn lex(text: &str) -> Result<Vec<Tok>, FormatError> {
    let b = text.as_bytes();
    let n = b.len();
    let mut out: Vec<Tok> = Vec::new();
    let mut i = 0;
    let (mut ws, mut nl) = (false, 0usize);
    while i < n {
        let c = b[i];
        if c.is_ascii_whitespace() {
            ws = true;
            nl += (c == b'\n') as usize;
            i += 1;
            continue;
        }
        let s = i;
        let (k, e) = if b[i..].starts_with(b"/*") {
            match text[i + 2..].find("*/") {
                Some(p) => (Ck::Comment, i + 2 + p + 2),
                None => return Err(invalid(text, i, tr("commento non chiuso").to_string())),
            }
        } else if b[i..].starts_with(b"//") {
            let mut e = text[i..].find('\n').map_or(n, |p| i + p);
            while e > s && b[e - 1].is_ascii_whitespace() {
                e -= 1;
            }
            (Ck::LineComment, e)
        } else if c == b'"' || c == b'\'' {
            let mut j = i + 1;
            loop {
                match b.get(j) {
                    None => return Err(invalid(text, i, tr("stringa non chiusa").to_string())),
                    Some(b'\\') => j += 2,
                    Some(&q) if q == c => break,
                    _ => j += 1,
                }
            }
            (Ck::Str, j + 1)
        } else {
            match c {
                b'{' => (Ck::LBrace, i + 1),
                b'}' => (Ck::RBrace, i + 1),
                b';' => (Ck::Semi, i + 1),
                b':' => (Ck::Colon, i + 1),
                b',' => (Ck::Comma, i + 1),
                b'(' => (Ck::LParen, i + 1),
                b')' => (Ck::RParen, i + 1),
                _ => {
                    let mut j = i;
                    while j < n {
                        let ch = b[j];
                        if ch.is_ascii_whitespace() || matches!(ch, b'{' | b'}' | b';' | b':' | b',' | b'(' | b')' | b'"' | b'\'') || b[j..].starts_with(b"/*") {
                            // `#{…}` (interpolazione SCSS) fa parte della parola.
                            if ch == b'{' && j > i && b[j - 1] == b'#' {
                                let mut depth = 0;
                                while j < n {
                                    match b[j] {
                                        b'{' => depth += 1,
                                        b'}' => {
                                            depth -= 1;
                                            if depth == 0 {
                                                j += 1;
                                                break;
                                            }
                                        }
                                        _ => {}
                                    }
                                    j += 1;
                                }
                                continue;
                            }
                            break;
                        }
                        if ch == b'\\' {
                            j += 2;
                            continue;
                        }
                        j += 1;
                    }
                    let j = j.min(n);
                    // `url(…)` senza virgolette: tutto fino alla `)` è un token.
                    if text[i..j].eq_ignore_ascii_case("url") && b.get(j) == Some(&b'(') {
                        let mut p = j + 1;
                        while p < n && b[p].is_ascii_whitespace() {
                            p += 1;
                        }
                        if p < n && b[p] != b'"' && b[p] != b'\'' {
                            let Some(close) = text[p..].find(')') else { return Err(invalid(text, i, tr("«(» non chiusa").to_string())) };
                            (Ck::Word, p + close + 1)
                        } else {
                            (Ck::Word, j)
                        }
                    } else {
                        (Ck::Word, j.max(i + 1))
                    }
                }
            }
        };
        out.push(Tok { k, s, e, ws, nl });
        ws = false;
        nl = 0;
        i = e;
    }
    Ok(out)
}

struct W {
    out: String,
    unit: String,
}

impl W {
    /// Comincia una riga nuova al livello `depth`; con `blank` lascia prima una riga vuota.
    fn begin(&mut self, depth: usize, blank: bool) {
        if !self.out.is_empty() {
            self.out.push('\n');
            if blank {
                self.out.push('\n');
            }
        }
        for _ in 0..depth {
            self.out.push_str(&self.unit);
        }
    }
}

/// Testo dei token `toks` con gli spazi di partenza (uno o niente), a capo dopo un commento `//`.
fn join(text: &str, toks: &[Tok], w: &mut W, depth: usize, split_commas: bool) {
    let mut paren = 0i32;
    let mut prev: Option<Ck> = None;
    for (i, t) in toks.iter().enumerate() {
        let s = &text[t.s..t.e];
        match prev {
            None => {}
            Some(Ck::LineComment) => {
                w.out.push('\n');
                for _ in 0..depth + 1 {
                    w.out.push_str(&w.unit.clone());
                }
            }
            Some(Ck::Comma) if split_commas && paren == 0 => {
                w.out.push('\n');
                for _ in 0..depth {
                    w.out.push_str(&w.unit.clone());
                }
            }
            Some(Ck::Comma) => w.out.push(' '),
            Some(Ck::LParen) => {}
            Some(_) if matches!(t.k, Ck::Comma | Ck::RParen) => {}
            Some(_) => {
                if t.ws {
                    w.out.push(' ');
                }
            }
        }
        match t.k {
            Ck::LParen => paren += 1,
            Ck::RParen => paren -= 1,
            _ => {}
        }
        w.out.push_str(s);
        prev = Some(t.k);
        let _ = i;
    }
}

pub(crate) fn format(text: &str, opts: &Options) -> Result<String, FormatError> {
    let toks = lex(text)?;
    let any = |k: Ck| toks.iter().any(|t| t.k == k);
    if !any(Ck::LBrace) && !any(Ck::RBrace) && !any(Ck::Semi) && toks.iter().any(|t| t.nl > 0 && t.k != Ck::Comment) && toks.len() > 2 {
        return Err(invalid(text, 0, tr("sintassi con rientro (Sass) non supportata").to_string()));
    }
    let mut w = W { out: String::with_capacity(text.len() + text.len() / 4), unit: opts.unit(2) };
    let mut depth = 0usize;
    // Parentesi graffe aperte: posizione nel testo, per il messaggio.
    let mut opens: Vec<usize> = Vec::new();
    let mut stmt: Vec<Tok> = Vec::new();
    // Dopo `{` non si lascia una riga vuota.
    let mut after_open = true;
    let mut i = 0;
    while i < toks.len() {
        let t = &toks[i];
        match t.k {
            Ck::Comment | Ck::LineComment if stmt.is_empty() => {
                let trailing = t.nl == 0 && !w.out.is_empty();
                if trailing {
                    w.out.push(' ');
                } else {
                    w.begin(depth, t.nl >= 2 && !after_open);
                }
                w.out.push_str(&text[t.s..t.e]);
                after_open = false;
            }
            Ck::LBrace => {
                let blank = stmt.first().is_some_and(|f| f.nl >= 2) && !after_open;
                let split = !stmt.first().is_some_and(|f| text[f.s..f.e].starts_with('@'));
                w.begin(depth, blank);
                join(text, &stmt, &mut w, depth, split);
                if !stmt.is_empty() {
                    w.out.push(' ');
                }
                w.out.push('{');
                stmt.clear();
                opens.push(t.s);
                if toks.get(i + 1).is_some_and(|n| n.k == Ck::RBrace) {
                    w.out.push('}');
                    opens.pop();
                    i += 1;
                    after_open = false;
                } else {
                    depth += 1;
                    after_open = true;
                }
            }
            Ck::RBrace => {
                if opens.pop().is_none() {
                    return Err(invalid(text, t.s, fill("chiusura «{}» senza apertura", &["}"])));
                }
                if !stmt.is_empty() {
                    emit_stmt(text, &stmt, &mut w, depth, false, after_open);
                    stmt.clear();
                }
                depth -= 1;
                w.begin(depth, false);
                w.out.push('}');
                after_open = false;
            }
            Ck::Semi => {
                if stmt.is_empty() {
                    // `;` solo: si attacca alla riga precedente.
                    w.out.push(';');
                } else {
                    emit_stmt(text, &stmt, &mut w, depth, true, after_open);
                    stmt.clear();
                }
                after_open = false;
            }
            _ => stmt.push(t.clone()),
        }
        i += 1;
    }
    if let Some(&o) = opens.last() {
        return Err(invalid(text, o, fill("manca la chiusura di «{}»", &["{"])));
    }
    if !stmt.is_empty() {
        emit_stmt(text, &stmt, &mut w, depth, false, after_open);
    }
    let out = w.out;
    let sig = |s: &str| lex(s).map(|v| v.into_iter().map(|t| (t.k, s[t.s..t.e].to_string())).collect::<Vec<_>>());
    if sig(text)? != sig(&out).map_err(|_| changed(text))? {
        return Err(changed(text));
    }
    Ok(out)
}

/// Dichiarazione (`nome: valore`) o istruzione `@…`, con `;` se c'era.
fn emit_stmt(text: &str, stmt: &[Tok], w: &mut W, depth: usize, semi: bool, after_open: bool) {
    let blank = stmt.first().is_some_and(|f| f.nl >= 2) && !after_open;
    w.begin(depth, blank);
    let at_rule = text[stmt[0].s..stmt[0].e].starts_with('@');
    let mut paren = 0i32;
    let colon = if at_rule {
        None
    } else {
        stmt.iter().position(|t| {
            match t.k {
                Ck::LParen => paren += 1,
                Ck::RParen => paren -= 1,
                _ => {}
            }
            t.k == Ck::Colon && paren == 0
        })
    };
    match colon {
        Some(c) => {
            join(text, &stmt[..c], w, depth, false);
            w.out.push(':');
            if c + 1 < stmt.len() {
                w.out.push(' ');
                // Il primo token del valore non ha spazio davanti.
                let mut first = stmt[c + 1..].to_vec();
                first[0].ws = false;
                join(text, &first, w, depth, false);
            }
        }
        None => join(text, stmt, w, depth, false),
    }
    if semi {
        w.out.push(';');
    }
}
