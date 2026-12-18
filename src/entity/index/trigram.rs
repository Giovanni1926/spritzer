//! Trigrammi per filtrare i file candidati (piano §3 e §5.B): estrazione dai file (ASCII
//! case-folded, `u24`) e formula booleana dei trigrammi obbligatori di una query semplice o di
//! un'espressione regolare (algoritmo di Russ Cox, «Regular Expression Matching with a Trigram
//! Index»). Regola d'oro: **mai falsi negativi**; nel dubbio la formula è `Query::All`.
//!
//! Query su più righe (snippet incollato, regex con `\n`): nei file l'a capo può essere `\r\n`
//! mentre la ricerca lo confronta come `\n` (`entity::text::search::normalize_eol`), quindi i
//! trigrammi si prendono solo da sequenze che non attraversano un fine riga (`\n`/`\r` spezzano
//! la sequenza come un carattere qualsiasi): sovrainsieme sicuro dei candidati.
//!
//! Ondata 1, agente 1c.

use super::SearchOpts;

/// Formula dei trigrammi richiesti.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Query {
    /// Nessun vincolo: tutti i file sono candidati.
    All,
    /// Trigramma `u24` case-folded.
    Tri(u32),
    And(Vec<Query>),
    Or(Vec<Query>),
}

/// Trigramma `u24` da tre byte (già case-folded).
pub fn tri(a: u8, b: u8, c: u8) -> u32 {
    ((a as u32) << 16) | ((b as u32) << 8) | c as u32
}

fn fold(b: u8) -> u8 {
    b.to_ascii_lowercase()
}

/// Trigrammi distinti e ordinati di un testo (byte ASCII ripiegati in minuscolo; i byte non
/// ASCII restano come sono).
pub fn of_text(text: &str) -> Vec<u32> {
    let b = text.as_bytes();
    if b.len() < 3 {
        return Vec::new();
    }
    if b.len() < 1 << 16 {
        let mut v: Vec<u32> = b.windows(3).map(|w| tri(fold(w[0]), fold(w[1]), fold(w[2]))).collect();
        v.sort_unstable();
        v.dedup();
        return v;
    }
    // Testi grandi: bitmap da 2^24 bit (2 MB), poi lettura in ordine crescente.
    let mut bits = vec![0u64; 1 << 18];
    let mut t = ((fold(b[0]) as u32) << 8) | fold(b[1]) as u32;
    for &x in &b[2..] {
        t = ((t << 8) | fold(x) as u32) & 0x00FF_FFFF;
        bits[(t >> 6) as usize] |= 1u64 << (t & 63);
    }
    let mut out = Vec::new();
    for (i, &w) in bits.iter().enumerate() {
        let mut w = w;
        while w != 0 {
            out.push(((i as u32) << 6) | w.trailing_zeros());
            w &= w - 1;
        }
    }
    out
}

// ---------------------------------------------------------------------------------------------
// Costruzione e semplificazione delle formule
// ---------------------------------------------------------------------------------------------

fn push_unique(out: &mut Vec<Query>, q: Query) {
    if !out.contains(&q) {
        out.push(q);
    }
}

/// `And` semplificato: `All` è neutro, gli `And` annidati si appiattiscono.
fn and(parts: Vec<Query>) -> Query {
    let mut out = Vec::new();
    for p in parts {
        match p {
            Query::All => {}
            Query::And(v) => v.into_iter().for_each(|x| push_unique(&mut out, x)),
            x => push_unique(&mut out, x),
        }
    }
    match out.len() {
        0 => Query::All,
        1 => out.pop().unwrap(),
        _ => Query::And(out),
    }
}

/// `Or` semplificato: `All` è assorbente, gli `Or` annidati si appiattiscono.
fn or(parts: Vec<Query>) -> Query {
    let mut out = Vec::new();
    for p in parts {
        match p {
            Query::All => return Query::All,
            Query::Or(v) => v.into_iter().for_each(|x| push_unique(&mut out, x)),
            x => push_unique(&mut out, x),
        }
    }
    match out.len() {
        0 => Query::All,
        1 => out.pop().unwrap(),
        _ => Query::Or(out),
    }
}

/// Trigrammi di una stringa già ripiegata; meno di 3 byte → nessun vincolo.
fn tris_of_str(s: &[u8]) -> Query {
    and(s.windows(3).map(|w| Query::Tri(tri(w[0], w[1], w[2]))).collect())
}

/// Almeno una delle stringhe dell'insieme compare nel testo.
fn tris(set: &Set) -> Query {
    if set.is_empty() {
        return Query::All;
    }
    or(set.iter().map(|s| tris_of_str(s)).collect())
}

// ---------------------------------------------------------------------------------------------
// Piano per testo semplice
// ---------------------------------------------------------------------------------------------

/// Il carattere ha un'altra forma (maiuscola/minuscola) che `Searcher` accetta nel testo semplice.
fn has_case_forms(c: char) -> bool {
    let s = c.to_string();
    c.to_lowercase().collect::<String>() != s || c.to_uppercase().collect::<String>() != s
}

fn plan_plain(query: &str, opts: SearchOpts) -> Query {
    let mut parts = Vec::new();
    let mut run: Vec<u8> = Vec::new();
    let mut buf = [0u8; 4];
    for c in query.chars() {
        // Senza distinzione di maiuscole una lettera non ASCII può comparire nel testo in
        // un'altra forma (byte diversi): interrompe la sequenza di trigrammi.
        // Un fine riga può essere `\r\n` nel file: nessun trigramma lo attraversa.
        if c == '\n' || c == '\r' || (!opts.case_sensitive && !c.is_ascii() && has_case_forms(c)) {
            parts.push(tris_of_str(&run));
            run.clear();
            continue;
        }
        run.extend(c.encode_utf8(&mut buf).bytes().map(fold));
    }
    parts.push(tris_of_str(&run));
    and(parts)
}

// ---------------------------------------------------------------------------------------------
// Piano per espressioni regolari (Russ Cox)
// ---------------------------------------------------------------------------------------------

/// Insieme di stringhe (byte ripiegati), ordinato e senza doppioni.
type Set = Vec<Vec<u8>>;

const MAX_SET: usize = 16;
const MAX_EXACT_LEN: usize = 12;
const MAX_AFFIX_LEN: usize = 8;
const MAX_CLASS: usize = 8;
const MAX_DEPTH: usize = 40;

fn norm(mut s: Set) -> Set {
    s.sort();
    s.dedup();
    s
}

fn norm_pre(s: Set) -> Set {
    let s = norm(s.into_iter().map(|mut x| {
        x.truncate(MAX_AFFIX_LEN);
        x
    }).collect());
    if s.len() > MAX_SET { vec![Vec::new()] } else { s }
}

fn norm_suf(s: Set) -> Set {
    let s = norm(s.into_iter().map(|x| x[x.len().saturating_sub(MAX_AFFIX_LEN)..].to_vec()).collect());
    if s.len() > MAX_SET { vec![Vec::new()] } else { s }
}

fn cross(a: &Set, b: &Set) -> Set {
    let mut out = Vec::with_capacity(a.len() * b.len());
    for x in a {
        for y in b {
            let mut s = x.clone();
            s.extend_from_slice(y);
            out.push(s);
        }
    }
    norm(out)
}

/// Informazioni su una sottoespressione: `exact` = insieme completo delle stringhe che può
/// riconoscere; altrimenti ogni corrispondenza comincia con una stringa di `prefix` e finisce con
/// una di `suffix`. `m` = formula necessaria per qualsiasi corrispondenza.
#[derive(Clone)]
struct Info {
    exact: Option<Set>,
    prefix: Set,
    suffix: Set,
    m: Query,
}

impl Info {
    fn empty() -> Info {
        Info { exact: Some(vec![Vec::new()]), prefix: vec![], suffix: vec![], m: Query::All }
    }
    fn any() -> Info {
        Info { exact: None, prefix: vec![Vec::new()], suffix: vec![Vec::new()], m: Query::All }
    }
    fn lit(set: Set) -> Info {
        Info { exact: Some(norm(set)), prefix: vec![], suffix: vec![], m: Query::All }
    }
    fn pre(&self) -> Set {
        self.exact.clone().unwrap_or_else(|| self.prefix.clone())
    }
    fn suf(&self) -> Set {
        self.exact.clone().unwrap_or_else(|| self.suffix.clone())
    }
    /// Passa da `exact` a prefisso/suffisso, conservando i trigrammi dell'insieme esatto.
    fn inexact(mut self) -> Info {
        if let Some(e) = self.exact.take() {
            self.m = and(vec![self.m, tris(&e)]);
            self.prefix = e.clone();
            self.suffix = e;
        }
        self.prefix = norm_pre(self.prefix);
        self.suffix = norm_suf(self.suffix);
        self
    }
    /// Tiene a bada la dimensione degli insiemi.
    fn limit(self) -> Info {
        if let Some(e) = &self.exact {
            if e.len() > MAX_SET || e.iter().any(|s| s.len() > MAX_EXACT_LEN) {
                return self.inexact();
            }
            return self;
        }
        self.inexact()
    }
}

fn concat(x: Info, y: Info) -> Info {
    if let (Some(xe), Some(ye)) = (&x.exact, &y.exact)
        && xe.len() * ye.len() <= MAX_SET
    {
        return Info { exact: Some(cross(xe, ye)), prefix: vec![], suffix: vec![], m: and(vec![x.m.clone(), y.m.clone()]) }
            .limit();
    }
    let junction = tris(&cross(&x.suf(), &y.pre()));
    let prefix = match &x.exact {
        Some(xe) => cross(xe, &y.pre()),
        None => x.prefix.clone(),
    };
    let suffix = match &y.exact {
        Some(ye) => cross(&x.suf(), ye),
        None => y.suffix.clone(),
    };
    Info { exact: None, prefix: norm_pre(prefix), suffix: norm_suf(suffix), m: and(vec![x.m, y.m, junction]) }
}

fn alternate(x: Info, y: Info) -> Info {
    if let (Some(xe), Some(ye)) = (&x.exact, &y.exact) {
        let mut u = xe.clone();
        u.extend(ye.iter().cloned());
        return Info { exact: Some(norm(u)), prefix: vec![], suffix: vec![], m: or(vec![x.m.clone(), y.m.clone()]) }.limit();
    }
    let (x, y) = (x.inexact(), y.inexact());
    let mut p = x.prefix.clone();
    p.extend(y.prefix.iter().cloned());
    let mut s = x.suffix.clone();
    s.extend(y.suffix.iter().cloned());
    Info { exact: None, prefix: norm_pre(p), suffix: norm_suf(s), m: or(vec![x.m, y.m]) }
}

/// Almeno una ripetizione (`x+`, `x{n,m}` con n ≥ 1).
fn plus(x: Info) -> Info {
    let x = x.inexact();
    Info { exact: None, prefix: x.prefix, suffix: x.suffix, m: x.m }
}

fn finish(info: Info) -> Query {
    let i = info.inexact();
    and(vec![i.m, tris(&i.prefix), tris(&i.suffix)])
}

struct Parser {
    c: Vec<char>,
    i: usize,
}

fn lit_char(c: char, ci: bool) -> Info {
    if c == '\n' || c == '\r' {
        // Nel file l'a capo può essere `\r\n`: nessun trigramma attraverso il fine riga.
        Info::any()
    } else if c.is_ascii() {
        Info::lit(vec![vec![fold(c as u8)]])
    } else if ci {
        // Il confronto senza maiuscole potrebbe far corrispondere varianti non ASCII.
        Info::any()
    } else {
        Info::lit(vec![c.to_string().into_bytes()])
    }
}

impl Parser {
    fn peek(&self) -> Option<char> {
        self.c.get(self.i).copied()
    }
    fn next(&mut self) -> Option<char> {
        let c = self.peek()?;
        self.i += 1;
        Some(c)
    }

    fn alt(&mut self, ci: bool, depth: usize) -> Option<Info> {
        if depth > MAX_DEPTH {
            return None;
        }
        let mut ci = ci;
        let mut acc = self.concat(&mut ci, depth)?;
        while self.peek() == Some('|') {
            self.i += 1;
            let n = self.concat(&mut ci, depth)?;
            acc = alternate(acc, n);
        }
        Some(acc)
    }

    fn concat(&mut self, ci: &mut bool, depth: usize) -> Option<Info> {
        let mut acc = Info::empty();
        while !matches!(self.peek(), None | Some('|') | Some(')')) {
            let Some(mut a) = self.atom(ci, depth)? else { continue };
            loop {
                match self.peek() {
                    Some('*') => {
                        self.i += 1;
                        a = Info::any();
                    }
                    Some('+') => {
                        self.i += 1;
                        a = plus(a);
                    }
                    Some('?') => {
                        self.i += 1;
                        a = alternate(a, Info::empty());
                    }
                    Some('{') => {
                        self.i += 1;
                        let n = self.number()?;
                        if self.peek() == Some(',') {
                            self.i += 1;
                            if self.peek().is_some_and(|c| c.is_ascii_digit()) {
                                self.number()?;
                            }
                        }
                        if self.next()? != '}' {
                            return None;
                        }
                        a = if n == 0 { Info::any() } else { plus(a) };
                    }
                    _ => break,
                }
                // Marcatore di ripetizione pigra.
                if self.peek() == Some('?') {
                    self.i += 1;
                }
            }
            acc = concat(acc, a);
        }
        Some(acc)
    }

    fn number(&mut self) -> Option<u32> {
        let start = self.i;
        let mut n: u32 = 0;
        while let Some(d) = self.peek().and_then(|c| c.to_digit(10)) {
            n = n.saturating_mul(10).saturating_add(d);
            self.i += 1;
        }
        if self.i == start { None } else { Some(n) }
    }

    /// `Some(None)` = gruppo di soli flag (nessun atomo); `None` = sintassi non trattata.
    fn atom(&mut self, ci: &mut bool, depth: usize) -> Option<Option<Info>> {
        let c = self.next()?;
        let info = match c {
            '(' => {
                let mut gci = *ci;
                if self.peek() == Some('?') {
                    self.i += 1;
                    match self.peek()? {
                        ':' => self.i += 1,
                        'P' => {
                            self.i += 1;
                            if self.next()? != '<' {
                                return None;
                            }
                            while self.next()? != '>' {}
                        }
                        '<' => {
                            self.i += 1;
                            if matches!(self.peek()?, '=' | '!') {
                                return None;
                            }
                            while self.next()? != '>' {}
                        }
                        _ => {
                            let mut neg = false;
                            loop {
                                match self.next()? {
                                    '-' => neg = true,
                                    'i' => gci = !neg,
                                    'm' | 's' | 'u' | 'U' | 'R' => {}
                                    ')' => {
                                        *ci = gci;
                                        return Some(None);
                                    }
                                    ':' => break,
                                    _ => return None,
                                }
                            }
                        }
                    }
                }
                let inner = self.alt(gci, depth + 1)?;
                if self.next()? != ')' {
                    return None;
                }
                inner
            }
            '[' => self.class(*ci)?,
            '.' => Info::any(),
            '^' | '$' => Info::empty(),
            '\\' => {
                let e = self.next()?;
                match e {
                    'd' | 'D' | 'w' | 'W' | 's' | 'S' => Info::any(),
                    'b' | 'B' | 'A' | 'z' => Info::empty(),
                    _ => lit_char(self.esc_char(e)?, *ci),
                }
            }
            '*' | '+' | '?' | '{' => return None,
            c => lit_char(c, *ci),
        };
        Some(Some(info))
    }

    /// Carattere di un escape (`\n`, `\x41`, `\.`...); `None` per quelli non trattati.
    fn esc_char(&mut self, e: char) -> Option<char> {
        match e {
            'n' => Some('\n'),
            't' => Some('\t'),
            'r' => Some('\r'),
            'f' => Some('\x0C'),
            'v' => Some('\x0B'),
            'a' => Some('\x07'),
            'x' => {
                let mut v: u32 = 0;
                if self.peek() == Some('{') {
                    self.i += 1;
                    loop {
                        let c = self.next()?;
                        if c == '}' {
                            break;
                        }
                        v = v.checked_mul(16)?.checked_add(c.to_digit(16)?)?;
                    }
                } else {
                    for _ in 0..2 {
                        v = v * 16 + self.next()?.to_digit(16)?;
                    }
                }
                char::from_u32(v)
            }
            c if c.is_ascii_alphanumeric() => None,
            c => Some(c),
        }
    }

    /// Classe `[...]` (dopo la `[`): piccola ed esplicita → insieme esatto, altrimenti «qualsiasi».
    fn class(&mut self, ci: bool) -> Option<Info> {
        let mut any = false;
        if self.peek() == Some('^') {
            self.i += 1;
            any = true;
        }
        let mut set: Vec<char> = Vec::new();
        let mut first = true;
        loop {
            let c = self.next()?;
            if c == ']' && !first {
                break;
            }
            first = false;
            let lo = match c {
                '[' if self.peek() == Some(':') => return None,
                '\\' => {
                    let e = self.next()?;
                    if matches!(e, 'd' | 'D' | 'w' | 'W' | 's' | 'S') {
                        any = true;
                        continue;
                    }
                    self.esc_char(e)?
                }
                c => c,
            };
            if self.peek() == Some('-') && self.c.get(self.i + 1).is_some_and(|&n| n != ']') {
                self.i += 1;
                let h = self.next()?;
                let hi = if h == '\\' {
                    let e = self.next()?;
                    self.esc_char(e)?
                } else {
                    h
                };
                if hi < lo {
                    return None;
                }
                if hi as u32 - lo as u32 > MAX_CLASS as u32 {
                    any = true;
                } else {
                    set.extend((lo as u32..=hi as u32).filter_map(char::from_u32));
                }
            } else {
                set.push(lo);
            }
            if set.len() > 4 * MAX_CLASS {
                any = true;
            }
        }
        if any || set.is_empty() || set.contains(&'\n') || set.contains(&'\r') || (ci && set.iter().any(|c| !c.is_ascii())) {
            return Some(Info::any());
        }
        let strs: Set = norm(
            set.iter()
                .map(|c| if c.is_ascii() { vec![fold(*c as u8)] } else { c.to_string().into_bytes() })
                .collect(),
        );
        if strs.len() > MAX_CLASS {
            return Some(Info::any());
        }
        Some(Info::lit(strs))
    }
}

fn plan_regex(query: &str, opts: SearchOpts) -> Query {
    let mut p = Parser { c: query.chars().collect(), i: 0 };
    match p.alt(!opts.case_sensitive, 0) {
        Some(info) if p.i == p.c.len() => finish(info),
        _ => Query::All,
    }
}

/// Formula per una query con le opzioni della ricerca (sottostringa, maiuscole, parola intera,
/// regex). Query di meno di 3 byte o regex senza letterali utili → `Query::All`.
pub fn plan(query: &str, opts: SearchOpts) -> Query {
    if query.is_empty() {
        return Query::All;
    }
    if opts.regex { plan_regex(query, opts) } else { plan_plain(query, opts) }
}

// ---------------------------------------------------------------------------------------------
// Valutazione sull'indice
// ---------------------------------------------------------------------------------------------

fn intersect(a: &[u32], b: &[u32]) -> Vec<u32> {
    let (mut i, mut j) = (0, 0);
    let mut out = Vec::new();
    while i < a.len() && j < b.len() {
        match a[i].cmp(&b[j]) {
            std::cmp::Ordering::Less => i += 1,
            std::cmp::Ordering::Greater => j += 1,
            std::cmp::Ordering::Equal => {
                out.push(a[i]);
                i += 1;
                j += 1;
            }
        }
    }
    out
}

fn union(a: &[u32], b: &[u32]) -> Vec<u32> {
    let (mut i, mut j) = (0, 0);
    let mut out = Vec::with_capacity(a.len() + b.len());
    while i < a.len() && j < b.len() {
        match a[i].cmp(&b[j]) {
            std::cmp::Ordering::Less => {
                out.push(a[i]);
                i += 1;
            }
            std::cmp::Ordering::Greater => {
                out.push(b[j]);
                j += 1;
            }
            std::cmp::Ordering::Equal => {
                out.push(a[i]);
                i += 1;
                j += 1;
            }
        }
    }
    out.extend_from_slice(&a[i..]);
    out.extend_from_slice(&b[j..]);
    out
}

/// Valuta la formula con una funzione che dà i bucket (crescenti) di un trigramma (`None` =
/// trigramma assente nell'indice). `None` come risultato = tutti i bucket.
pub fn eval(q: &Query, lookup: &mut dyn FnMut(u32) -> Option<Vec<u32>>) -> Option<Vec<u32>> {
    match q {
        Query::All => None,
        Query::Tri(t) => Some(lookup(*t).unwrap_or_default()),
        Query::And(v) => {
            let mut acc: Option<Vec<u32>> = None;
            for c in v {
                let Some(r) = eval(c, lookup) else { continue };
                acc = Some(match acc {
                    None => r,
                    Some(a) => intersect(&a, &r),
                });
                if acc.as_ref().is_some_and(|a| a.is_empty()) {
                    break;
                }
            }
            acc
        }
        Query::Or(v) => {
            let mut acc: Vec<u32> = Vec::new();
            for c in v {
                let r = eval(c, lookup)?;
                acc = union(&acc, &r);
            }
            Some(acc)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::text::search::Searcher;

    fn t(s: &str) -> Query {
        let b = s.as_bytes();
        Query::Tri(tri(b[0], b[1], b[2]))
    }
    fn rx(case: bool) -> SearchOpts {
        SearchOpts { regex: true, case_sensitive: case, ..SearchOpts::default() }
    }

    #[test]
    fn of_text_sorted_folded() {
        assert_eq!(of_text("ab"), Vec::<u32>::new());
        let v = of_text("AbcABC");
        let expect = {
            let mut e = vec![tri(b'a', b'b', b'c'), tri(b'b', b'c', b'a'), tri(b'c', b'a', b'b')];
            e.sort();
            e
        };
        assert_eq!(v, expect);
        // Il percorso a bitmap dà lo stesso risultato di quello a ordinamento.
        let big = "Hello World, fn main() { città }\n".repeat(3000);
        assert!(big.len() > 1 << 16);
        let mut small: Vec<u32> = big.as_bytes().windows(3).map(|w| tri(fold(w[0]), fold(w[1]), fold(w[2]))).collect();
        small.sort_unstable();
        small.dedup();
        assert_eq!(of_text(&big), small);
    }

    #[test]
    fn plain_plans() {
        let o = SearchOpts::default();
        assert_eq!(plan("ab", o), Query::All);
        assert_eq!(plan("", o), Query::All);
        assert_eq!(plan("ABC", o), t("abc"));
        assert_eq!(plan("abcd", o), Query::And(vec![t("abc"), t("bcd")]));
        // Lettera non ASCII senza distinzione di maiuscole: la sequenza si interrompe.
        assert_eq!(plan("abcèdef", o), Query::And(vec![t("abc"), t("def")]));
        assert_eq!(plan("èab", o), Query::All);
        let cs = SearchOpts { case_sensitive: true, ..o };
        assert_eq!(plan("èab", cs), Query::And(vec![Query::Tri(tri(0xC3, 0xA8, b'a')), Query::Tri(tri(0xA8, b'a', b'b'))]));
    }

    #[test]
    fn regex_plans() {
        assert_eq!(plan("foo|bar", rx(false)), Query::Or(vec![t("bar"), t("foo")]));
        assert_eq!(plan("fo+bar", rx(false)), Query::And(vec![t("oba"), t("bar")]));
        assert_eq!(plan("^\\d+$", rx(false)), Query::All);
        assert_eq!(plan(".*", rx(false)), Query::All);
        assert_eq!(plan("foo|ba", rx(false)), Query::All, "un ramo corto annulla l'alternanza");
        assert_eq!(plan("(?i)ABC", rx(true)), t("abc"));
        assert_eq!(plan("a\\.b", rx(false)), t("a.b"));
        assert_eq!(plan("abc(", rx(false)), Query::All, "non valida: nessun filtro");
        assert_eq!(
            plan("(?:abc)?def", rx(false)),
            Query::Or(vec![Query::And(vec![t("abc"), t("bcd"), t("cde"), t("def")]), t("def")])
        );
        assert_eq!(plan("[ab]cd", rx(false)), Query::Or(vec![t("acd"), t("bcd")]));
        assert_eq!(plan("èèè", rx(false)), Query::All, "non ASCII e case-insensitive");
        assert_ne!(plan("èèè", rx(true)), Query::All);
    }

    #[test]
    fn eval_and_or() {
        let mut lookup = |x: u32| -> Option<Vec<u32>> {
            if x == tri(b'a', b'b', b'c') {
                Some(vec![1, 2, 5])
            } else if x == tri(b'b', b'c', b'd') {
                Some(vec![2, 5, 7])
            } else {
                None
            }
        };
        assert_eq!(eval(&Query::All, &mut lookup), None);
        assert_eq!(eval(&plan("abcd", SearchOpts::default()), &mut lookup), Some(vec![2, 5]));
        assert_eq!(eval(&plan("abcx", SearchOpts::default()), &mut lookup), Some(vec![]));
        let q = Query::Or(vec![t("abc"), t("bcd")]);
        assert_eq!(eval(&q, &mut lookup), Some(vec![1, 2, 5, 7]));
        let q = Query::Or(vec![t("abc"), Query::All]);
        assert_eq!(eval(&q, &mut lookup), None);
        let q = Query::And(vec![Query::All, t("abc")]);
        assert_eq!(eval(&q, &mut lookup), Some(vec![1, 2, 5]));
    }

    fn holds(q: &Query, set: &[u32]) -> bool {
        match q {
            Query::All => true,
            Query::Tri(x) => set.binary_search(x).is_ok(),
            Query::And(v) => v.iter().all(|c| holds(c, set)),
            Query::Or(v) => v.iter().any(|c| holds(c, set)),
        }
    }

    /// Generatore pseudo-casuale deterministico.
    struct Lcg(u64);
    impl Lcg {
        fn next(&mut self, n: usize) -> usize {
            self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            ((self.0 >> 33) as usize) % n
        }
    }

    #[test]
    fn no_false_negatives() {
        let vocab = [
            "foo", "Foo", "FOO", "foobar", "barfoo", "fn", "main", "fn main()", "let x = 1;", "SELECT * FROM t", "select",
            "città", "CITTÀ", "Straße", "STRASSE", "ſ", "K", "kelvin", "KELVIN", "a.b", "axb", "abab", "aaa", "x.y", "(a)",
            "foo(", "_id", "id_1", "123", "4567", "hello world", "Hello", "HELLO", "ab", "  ", "\t", "abc", "abcd", "ABCD",
            "[x]", "a{2}", "日本語", "bar", "baz", "foo_bar", "x=1", "a|b",
        ];
        let seps = [" ", "\n", "", "_", ", ", "\n\n"];
        let mut rng = Lcg(42);
        let mut texts: Vec<String> = Vec::new();
        for _ in 0..40 {
            let mut s = String::new();
            for _ in 0..1 + rng.next(12) {
                s.push_str(vocab[rng.next(vocab.len())]);
                s.push_str(seps[rng.next(seps.len())]);
            }
            texts.push(s.clone());
            texts.push(s.to_uppercase());
            texts.push(s.to_lowercase());
        }
        // Coppie (espressione, testo che la soddisfa): garantiscono molti positivi.
        let pairs: &[(&str, &str)] = &[
            ("foo|bar", "xxbarxx"),
            ("fo+bar", "a fooobar b"),
            ("fo+?bar", "fobar"),
            ("fo{2,3}bar", "foobar"),
            ("fo*bar", "fbar"),
            ("(?i)foo", "FOO"),
            ("(?i:foo)bar", "FOObar"),
            ("(?-i)foo", "foo"),
            ("a\\.b\\d", "a.b7"),
            ("\\bfn\\s+main\\b", "fn   main()"),
            ("[ab]cd", "bcd"),
            ("[a-c]xyz", "bxyz"),
            ("[^a]xyz", "qxyz"),
            ("[\\d]xyz", "5xyz"),
            ("(abc|abd)e", "abde"),
            ("(ab)+c", "ababc"),
            ("(?:abc){2}", "abcabc"),
            ("^hello world$", "hello world"),
            ("hello.*world", "hello big world"),
            ("hel+o\\s?wor", "hello wor"),
            ("(foo|bar)(baz|qux)", "barqux"),
            ("(foo|bar)(baz|qux)", "foobaz"),
            ("\\x41BC", "abc"),
            ("\\x{41}BC", "ABC"),
            ("città", "CITTÀ"),
            ("città", "città"),
            ("straße", "Straße"),
            ("ſ", "ſ"),
            ("k", "K"),
            ("kelvin", "KELVIN"),
            ("日本語", "日本語"),
            ("日.語", "日本語"),
            ("SELECT\\s+\\*", "select  *"),
            ("(?P<n>foo)bar", "foobar"),
            ("a.c.e.g", "abcdefg"),
            ("abcdefghijklmnopqrstuvwxyz", "ABCDEFGHIJKLMNOPQRSTUVWXYZ"),
            ("(a|b|c|d)(e|f|g|h)(i|j|k|l)", "bgk"),
            ("[a-z]+@[a-z]+\\.com", "me@x.com"),
            ("\\w+_id", "user_id"),
            ("(a*)*b", "aaab"),
            ("x{0}abc", "abc"),
            ("(?:foo)?bar", "bar"),
            ("foo\\n?bar", "foo\nbar"),
            ("[[]x]", "[x]"),
            ("a|b|c", "zzcz"),
            ("fn main", "fn main"),
            ("(?i)Straße", "STRAßE"),
        ];
        let simple = [
            "foo", "Foo", "a", "ab", "abc", "foobar", "fn main", "città", "CITTÀ", "straße", "ſ", "kelvin", "x.y", "(a)",
            "foo(", "  ", "\t", "_id", "SELECT", "select * from", "日本", "[x]", "a|b", "k", "K", "ABCD", "bar",
        ];
        let mut positives = 0usize;
        let mut check = |text: &str, query: &str, o: SearchOpts| {
            let Ok(Some(s)) = Searcher::new(query, o) else { return };
            if s.find_in(text, 1).is_empty() {
                return;
            }
            positives += 1;
            let q = plan(query, o);
            assert!(holds(&q, &of_text(text)), "falso negativo: query {query:?} opts {o:?} testo {text:?} formula {q:?}");
        };
        for bits in 0..8u8 {
            let o = SearchOpts { whole_word: bits & 1 != 0, case_sensitive: bits & 2 != 0, regex: bits & 4 != 0 };
            for text in &texts {
                for q in simple.iter().chain(pairs.iter().map(|(r, _)| r)) {
                    check(text, q, o);
                }
            }
            for (r, sample) in pairs {
                for text in [sample.to_string(), sample.to_uppercase(), sample.to_lowercase(), format!("zz {sample} yy\nq")] {
                    check(&text, r, o);
                }
            }
            for q in simple {
                for text in [q.to_string(), q.to_uppercase(), q.to_lowercase(), format!(" {q} ")] {
                    check(&text, q, o);
                }
            }
        }
        assert!(positives > 500, "il corpus deve avere molti positivi: {positives}");
    }

    #[test]
    fn multiline_plans_never_cross_line_ends() {
        let o = SearchOpts::default();
        // Il fine riga spezza la sequenza: niente «c\nd» né «\nde».
        assert_eq!(plan("abc\ndef", o), Query::And(vec![t("abc"), t("def")]));
        assert_eq!(plan("ab\ncd", o), Query::All);
        assert_eq!(plan("abc\r\ndef", o), Query::And(vec![t("abc"), t("def")]));
        assert_eq!(plan("abc\\ndef", rx(false)), Query::And(vec![t("abc"), t("def")]));
        assert_eq!(plan("abc[\\n]def", rx(false)), Query::And(vec![t("abc"), t("def")]));
    }

    #[test]
    fn multiline_no_false_negatives() {
        // Testi LF e CRLF, query su più righe (testo e regex) cercate a blocchi come nel motore.
        let lf = [
            "fn main() {\n    let x = 1;\n    foo(x);\n}\n",
            "SELECT a,\n       b\nFROM t\nWHERE x = 1;\n",
            "  città\nCITTÀ e basta\n\nfine",
            "ab\ncd\nef\n",
        ];
        let queries: &[(&str, bool)] = &[
            ("fn main() {\n    let x", false),
            ("let x = 1;\n    foo(x);\n}", false),
            ("x = 1;\n    FOO", false),
            ("b\nFROM t\nWHERE", false),
            ("città\ncittà e", false),
            ("ab\ncd", false),
            ("b\nc", false),
            ("\n\nfine", false),
            (r"let x = \d;\n\s+foo", true),
            (r"b$\n^FROM", true),
            (r"\{\n.*let", true),
            (r"ab[\n]cd", true),
            (r"(?i)select a,\n\s*B", true),
            (r"cd\r?\nef", true),
        ];
        let mut positives = 0usize;
        for text in lf.iter().flat_map(|t| [t.to_string(), t.replace('\n', "\r\n"), t.to_uppercase()]) {
            for &(q, regex) in queries {
                for bits in 0..4u8 {
                    let o = SearchOpts { whole_word: bits & 1 != 0, case_sensitive: bits & 2 != 0, regex };
                    let Ok(Some(s)) = Searcher::new(q, o) else { continue };
                    if s.find_blocks(&text, 1).is_empty() {
                        continue;
                    }
                    positives += 1;
                    let f = plan(q, o);
                    assert!(holds(&f, &of_text(&text)), "falso negativo: query {q:?} opts {o:?} testo {text:?} formula {f:?}");
                }
            }
        }
        assert!(positives > 40, "servono positivi anche con CRLF: {positives}");
    }
}
