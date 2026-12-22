//! Nomi locali con lo stesso nome di un simbolo citato (#168): un parametro o una variabile
//! `subtotal` non è una chiamata alla funzione `subtotal`.
//!
//! Non è un parser: si cercano le dichiarazioni del nome (parametri, `let`, `const`, `for`,
//! `Tipo nome`…) nel testo senza commenti e stringhe e se ne ricava il tratto in cui valgono,
//! contando parentesi e rientri. Nel dubbio l'uso resta una chiamata: meglio un chiamante in più
//! che uno perso. Per questo restano sempre:
//! - `nome(`, tranne dentro una funzione che ha un parametro con quel nome;
//! - `x.nome` e `x::nome`, gli import e ciò che sta fuori dal tratto della dichiarazione;
//! - gli usi di una variabile che contiene una funzione o un modulo caricato con `require`.

use crate::entity::text::syntax::{Lang, State, Tok, highlight};
use std::ops::Range;

/// Parole che possono stare fra la parentesi e il nome di un parametro, o prima di un metodo.
const MODIFIERS: [&str; 18] = [
    "mut", "ref", "public", "private", "protected", "internal", "readonly", "override", "static", "async", "abstract",
    "get", "set", "export", "default", "final", "val", "vararg",
];

/// Parole dopo le quali un nome è un'espressione, non una dichiarazione `Tipo nome`.
const NOT_TYPES: [&str; 24] = [
    "return", "new", "throw", "else", "in", "is", "as", "case", "goto", "await", "yield", "typeof", "delete", "sizeof",
    "and", "or", "not", "out", "ref", "do", "instanceof", "import", "using", "when",
];

/// Parole seguite da `(…) {` che non sono metodi.
const CONTROL: [&str; 9] = ["if", "while", "for", "switch", "with", "return", "await", "else", "do"];

struct Scope {
    /// Inizio del nome dichiarato.
    at: usize,
    /// Dove il nome indica la dichiarazione.
    body: Range<usize>,
    param: bool,
}

/// Dichiarazioni locali di un nome in un file.
pub struct LocalNames {
    lang: Lang,
    name: String,
    /// Sorgente con commenti e stringhe sostituiti da spazi, negli stessi byte.
    text: String,
    /// Inizio di ogni riga.
    lines: Vec<usize>,
    scopes: Vec<Scope>,
}

impl LocalNames {
    /// Dichiarazioni locali di `name` nel testo `source` del file `path`.
    pub fn of(path: &str, source: &str, name: &str) -> LocalNames {
        let lang = Lang::from_path(std::path::Path::new(path));
        let (text, lines) = code_only(lang, source);
        let mut out = LocalNames { lang, name: name.to_string(), text, lines, scopes: Vec::new() };
        let known = matches!(lang, Lang::Rust | Lang::Js | Lang::C | Lang::CSharp | Lang::Java | Lang::Go | Lang::Python);
        if known && !name.is_empty() {
            let found: Vec<usize> = out.text.match_indices(name).map(|(i, _)| i).filter(|i| out.is_name(*i)).collect();
            out.scopes = found.into_iter().filter_map(|at| out.scope(at)).collect();
        }
        out
    }

    /// Vero se il nome alla riga `line` e al byte `col` (0-based) non è un uso del simbolo: è un
    /// parametro o una variabile locale, o la chiave di un oggetto.
    pub fn hides(&self, line: u32, col: u32) -> bool {
        let Some(at) = self.lines.get(line as usize).map(|s| s + col as usize) else { return false };
        // File cambiato rispetto all'indice: non si sa.
        if self.name.is_empty() || !self.is_name(at) {
            return false;
        }
        // In PowerShell e nelle shell `$nome` è sempre una variabile.
        if matches!(self.lang, Lang::PowerShell | Lang::Shell) {
            return at > 0 && self.byte(at - 1) == b'$';
        }
        if self.is_member(at) {
            return false;
        }
        let call = self.next(self.end(at)) == b'(';
        // In Java un metodo e una variabile possono avere lo stesso nome.
        let hides_calls = |s: &Scope| s.param && self.lang != Lang::Java;
        self.scopes.iter().any(|s| s.at == at || (s.body.contains(&at) && (!call || hides_calls(s)))) || self.is_key(at)
    }

    // ---------- lettura del testo ----------

    fn byte(&self, i: usize) -> u8 {
        self.text.as_bytes().get(i).copied().unwrap_or(0)
    }

    fn end(&self, at: usize) -> usize {
        at + self.name.len()
    }

    /// Il nome intero comincia in `at`.
    fn is_name(&self, at: usize) -> bool {
        self.text.get(at..).is_some_and(|t| t.starts_with(&self.name))
            && !is_id(self.byte(self.end(at)))
            && (at == 0 || !is_id(self.byte(at - 1)))
    }

    /// Posizione del primo byte non vuoto da `i` in poi.
    fn skip(&self, mut i: usize) -> usize {
        while self.byte(i).is_ascii_whitespace() {
            i += 1;
        }
        i
    }

    /// Primo byte non vuoto da `i` in poi (0 = fine del testo).
    fn next(&self, i: usize) -> u8 {
        self.byte(self.skip(i))
    }

    /// Posizione dopo l'ultimo byte non vuoto prima di `i`.
    fn back(&self, i: usize) -> usize {
        self.text[..i].trim_end().len()
    }

    /// Ultimo byte non vuoto prima di `i` (0 = inizio del testo).
    fn prev(&self, i: usize) -> u8 {
        self.back(i).checked_sub(1).map_or(0, |p| self.byte(p))
    }

    /// Parola che finisce subito prima di `i` (spazi esclusi) e dove comincia.
    fn word(&self, i: usize) -> (&str, usize) {
        let end = self.back(i);
        let start = end - self.text.as_bytes()[..end].iter().rev().take_while(|b| is_id(**b)).count();
        (&self.text[start..end], start)
    }

    fn line_start(&self, i: usize) -> usize {
        self.text[..i].rfind('\n').map_or(0, |p| p + 1)
    }

    fn line_end(&self, i: usize) -> usize {
        self.text[i..].find('\n').map_or(self.text.len(), |p| i + p)
    }

    /// `x.nome`, `x::nome`, `x->nome`; non `...nome` né `0..nome`.
    fn is_member(&self, at: usize) -> bool {
        let before = self.text[..self.back(at)].as_bytes();
        before.ends_with(b"::")
            || (before.ends_with(b".") && !before.ends_with(b".."))
            || (self.lang == Lang::C && before.ends_with(b"->"))
    }

    /// Chiave di un oggetto, campo di un tipo o argomento con nome: `{ nome: … }`, `f(nome=…)`.
    fn is_key(&self, at: usize) -> bool {
        let first = matches!(self.prev(self.before_modifiers(at)), b'{' | b',' | b';' | b'(');
        let first = first || (self.text[self.line_start(at)..at].trim().is_empty() && self.prev(at) != b'?');
        let after = &self.text[self.skip(self.end(at))..];
        let after = if self.lang == Lang::Js { after.strip_prefix('?').unwrap_or(after) } else { after };
        let colon = after.starts_with(':') && !after.starts_with("::");
        let equal = after.starts_with('=') && !after.starts_with("==");
        first
            && match (self.lang, self.opener(at).map(|o| self.byte(o))) {
                (Lang::Js | Lang::Rust | Lang::Go, Some(b'{')) => colon,
                (Lang::CSharp, Some(b'(')) => colon,
                (Lang::Python | Lang::Java, Some(b'(')) => equal,
                _ => false,
            }
    }

    /// Parentesi aperta che contiene `at`.
    fn opener(&self, at: usize) -> Option<usize> {
        let mut depth = 0usize;
        for (i, b) in self.text.as_bytes()[..at].iter().enumerate().rev() {
            match b {
                b')' | b']' | b'}' => depth += 1,
                b'(' | b'[' | b'{' if depth == 0 => return Some(i),
                b'(' | b'[' | b'{' => depth -= 1,
                _ => {}
            }
        }
        None
    }

    /// Chiusura della parentesi aperta in `open`; la fine del testo se manca.
    fn closer(&self, open: usize) -> usize {
        let mut depth = 0usize;
        for (i, b) in self.text.bytes().enumerate().skip(open) {
            match b {
                b'(' | b'[' | b'{' => depth += 1,
                b')' | b']' | b'}' => {
                    depth = depth.saturating_sub(1);
                    if depth == 0 {
                        return i;
                    }
                }
                _ => {}
            }
        }
        self.text.len()
    }

    /// Posizione dopo la chiusura della parentesi aperta in `open`.
    fn after(&self, open: usize) -> usize {
        (self.closer(open) + 1).min(self.text.len())
    }

    /// Fine del blocco `{ }` che contiene `at`; `None` fuori da ogni blocco.
    fn block_end(&self, at: usize) -> Option<usize> {
        let mut open = self.opener(at)?;
        while self.byte(open) != b'{' {
            open = self.opener(open)?;
        }
        Some(self.closer(open))
    }

    /// Nei linguaggi senza `;` obbligatorio l'istruzione finisce all'a capo in `nl`.
    fn stops_at(&self, nl: usize) -> bool {
        matches!(self.lang, Lang::Js | Lang::Go | Lang::Java)
            && !b"=+-*/%&|(,?:<.".contains(&self.prev(nl))
            && !b".?:+-*/%&|<=,){".contains(&self.next(nl))
    }

    /// Fine dell'espressione che comincia in `from`: `,`, `;`, una chiusura o l'a capo. Con
    /// `commas` le virgole ne fanno parte (dichiarazioni multiple).
    fn expr_end(&self, from: usize, commas: bool) -> usize {
        let mut i = self.skip(from);
        while i < self.text.len() {
            match self.byte(i) {
                b'(' | b'[' | b'{' => i = self.closer(i),
                b';' | b')' | b']' | b'}' => return i,
                b',' if !commas => return i,
                b'\n' if self.stops_at(i) => return i,
                _ => {}
            }
            i += 1;
        }
        self.text.len()
    }

    /// Corpo dopo le parentesi dei parametri (o di `for`, `catch`…) chiuse prima di `from`: un
    /// blocco o l'espressione dopo la freccia. Vuoto se non c'è (interfacce, prototipi).
    fn body(&self, from: usize) -> Range<usize> {
        let mut i = from;
        while i < self.text.len() {
            let rest = &self.text.as_bytes()[i..];
            let arrow = rest.starts_with(b"=>") || (self.lang == Lang::Java && rest.starts_with(b"->"));
            match self.byte(i) {
                _ if arrow => return self.arrow_body(i + 2),
                b'{' => return i..self.closer(i),
                b'(' | b'[' => i = self.closer(i),
                b'=' if self.lang == Lang::Java => return i..self.expr_end(i + 1, false),
                b';' | b')' | b']' | b'}' => break,
                b'\n' if self.stops_at(i) => break,
                _ => {}
            }
            i += 1;
        }
        from..from
    }

    fn arrow_body(&self, from: usize) -> Range<usize> {
        let start = self.skip(from);
        let end = if self.byte(start) == b'{' { self.closer(start) } else { self.expr_end(start, false) };
        start..end
    }

    // ---------- dichiarazioni ----------

    /// Tratto in cui vale la dichiarazione che comincia in `at`, se è una dichiarazione locale.
    fn scope(&self, at: usize) -> Option<Scope> {
        if self.is_member(at) {
            return None;
        }
        let param = |body| Scope { at, body, param: true };
        let local = |body| Scope { at, body, param: false };
        if self.lang == Lang::Python {
            return self.python_param(at).map(param).or_else(|| self.python_local(at).map(local));
        }
        self.typed_param(at)
            .or_else(|| self.lone_param(at))
            .or_else(|| self.listed_param(at))
            .map(param)
            .or_else(|| self.local(at).map(local))
    }

    /// Prima delle parole `mut`, `final`, `readonly`… e di `&`, `*`, `...` davanti al nome.
    fn before_modifiers(&self, at: usize) -> usize {
        let mut i = at;
        loop {
            let end = self.back(i);
            let (word, start) = self.word(i);
            let head = &self.text[..end];
            if MODIFIERS.contains(&word) {
                i = start;
            } else if head.ends_with("...") {
                i = end - 3;
            } else if self.lang == Lang::Rust && head.ends_with('&') && !head.ends_with("&&") {
                i = end - 1;
            } else {
                return i;
            }
        }
    }

    /// `nome: Tipo` in una lista fra parentesi (Rust, TypeScript, Kotlin) o `Tipo nome` (C, C#,
    /// Java): solo una dichiarazione si scrive così.
    fn typed_param(&self, at: usize) -> Option<Range<usize>> {
        let open = self.opener(at).filter(|o| self.byte(*o) == b'(')?;
        let first = matches!(self.prev(self.before_modifiers(at)), b'(' | b',');
        let after = &self.text[self.skip(self.end(at))..];
        let after = if self.lang == Lang::Js { after.strip_prefix('?').unwrap_or(after).trim_start() } else { after };
        let colon = matches!(self.lang, Lang::Rust | Lang::Js | Lang::Java) && after.starts_with(':') && !after.starts_with("::");
        ((first && colon) || self.follows_type(at)).then(|| self.body(self.after(open)))
    }

    /// `Tipo nome` seguito da `=`, `;`, `,`, `)`…
    fn follows_type(&self, at: usize) -> bool {
        if !matches!(self.lang, Lang::C | Lang::CSharp | Lang::Java) {
            return false;
        }
        let after = &self.text[self.skip(self.end(at))..];
        let next = after.bytes().next().unwrap_or(0);
        let ends = match next {
            b'=' => !after.starts_with("==") && !after.starts_with("=>"),
            b'[' => self.lang == Lang::C,
            b':' => self.opener(at).is_some_and(|o| self.word(o).0 == "for"),
            b';' | b',' | b')' => true,
            _ => after.starts_with("in ") && self.lang == Lang::CSharp,
        };
        let end = self.back(at);
        if !ends || end == 0 || end < self.line_start(at) {
            return false;
        }
        let is_type = |i: usize| {
            let (word, _) = self.word(i);
            !word.is_empty() && !word.as_bytes()[0].is_ascii_digit() && !NOT_TYPES.contains(&word)
        };
        let glued = end == at;
        let before = |i: usize| i > 0 && !self.byte(i - 1).is_ascii_whitespace();
        match self.byte(end - 1) {
            b if is_id(b) => is_type(at),
            b'>' | b']' => !glued && before(end - 1),
            b'?' => !glued && before(end - 1) && next != b':',
            // `Tipo *nome` o `Tipo* nome`, all'inizio di un'istruzione o di un parametro: non un prodotto.
            b'*' | b'&' if self.lang == Lang::C => {
                let (_, start) = self.word(end - 1);
                let head = self.prev(start);
                glued != before(end - 1) && is_type(end - 1) && (matches!(head, 0 | b'(' | b',' | b';' | b'{' | b'}') || is_id(head))
            }
            _ => false,
        }
    }

    /// Unico parametro senza parentesi: `nome => …`, `nome -> …`, `|nome| …`.
    fn lone_param(&self, at: usize) -> Option<Range<usize>> {
        let after = self.skip(self.end(at));
        let rest = &self.text[after..];
        match self.lang {
            Lang::Js | Lang::CSharp if rest.starts_with("=>") => Some(self.arrow_body(after + 2)),
            Lang::Java if rest.starts_with("->") && self.word(at).0 != "case" => {
                // Kotlin: `{ nome -> … }` fino alla fine del blocco.
                if self.prev(at) == b'{' { Some(after..self.block_end(at)?) } else { Some(self.arrow_body(after + 2)) }
            }
            Lang::Rust => self.closure_param(at),
            _ => None,
        }
    }

    fn closure_param(&self, at: usize) -> Option<Range<usize>> {
        let inside = |b: u8| is_id(b) || b.is_ascii_whitespace() || b",&:()<>'[]".contains(&b);
        let bytes = self.text.as_bytes();
        let open = at - bytes[..at].iter().rev().take_while(|b| inside(**b)).count();
        let close = self.end(at) + bytes[self.end(at)..].iter().take_while(|b| inside(**b)).count();
        if open == 0 || self.byte(open - 1) != b'|' || self.byte(close) != b'|' || self.byte(close + 1) == b'|' {
            return None;
        }
        // `a | nome | b` e `a || nome` sono espressioni.
        let (word, _) = self.word(open - 1);
        let starts = matches!(self.prev(open - 1), b'(' | b',' | b'=' | b'{' | b'[' | b';') || matches!(word, "move" | "return");
        starts.then(|| self.arrow_body(close + 1))
    }

    /// Nome in una lista di parametri senza tipi (JavaScript), con il tipo dopo (Go) o dentro un
    /// parametro scomposto (`({ nome, altro }) => …`).
    fn listed_param(&self, at: usize) -> Option<Range<usize>> {
        if !matches!(self.lang, Lang::Js | Lang::Go | Lang::Rust | Lang::CSharp | Lang::Java) {
            return None;
        }
        let mut pos = at;
        for _ in 0..4 {
            let open = self.opener(pos)?;
            let before = self.prev(self.before_modifiers(pos));
            let renamed = self.lang == Lang::Js && before == b':' && self.byte(open) == b'{';
            if !(matches!(before, b'(' | b',' | b'{' | b'[') || renamed) || (pos == at && self.is_label(at, open)) {
                return None;
            }
            if self.byte(open) == b'(' && self.is_params(open) {
                return Some(self.body(self.after(open)));
            }
            pos = self.pattern_start(open);
        }
        None
    }

    /// `{ nome: altro }`: il nome è la chiave, non ciò che si dichiara.
    fn is_label(&self, at: usize, open: usize) -> bool {
        self.byte(open) == b'{' && self.next(self.end(at)) == b':'
    }

    /// Inizio del motivo che si apre in `open`, con il percorso davanti (`Some(`, `a::B {`).
    fn pattern_start(&self, open: usize) -> usize {
        if self.lang != Lang::Rust {
            return open;
        }
        let path = |b: &&u8| is_id(**b) || **b == b':';
        let end = self.back(open);
        end - self.text.as_bytes()[..end].iter().rev().take_while(path).count()
    }

    /// La parentesi in `open` apre i parametri di una funzione con un corpo, non una chiamata.
    fn is_params(&self, open: usize) -> bool {
        let end = self.after(open);
        let after = &self.text[self.skip(end)..];
        let (head, start) = self.word(open);
        let (keyword, _) = self.word(start);
        match self.lang {
            Lang::Rust => keyword == "fn",
            Lang::CSharp => after.starts_with("=>"),
            Lang::Java => after.starts_with("->"),
            Lang::Go => {
                let line = &self.text[self.line_start(open)..open];
                line.rfind("func").is_some_and(|i| !line[i..].contains('{'))
            }
            Lang::Js => {
                let alone = self.text[self.line_start(self.before_modifiers(start))..self.before_modifiers(start)].trim().is_empty();
                after.starts_with("=>")
                    || head == "function"
                    || keyword == "function"
                    || (after.starts_with('{') && !head.is_empty() && !CONTROL.contains(&head))
                    || (after.starts_with(':') && alone && !head.is_empty())
                    || (after.starts_with(':') && (head.is_empty() || head == "async") && self.typed_arrow(end))
            }
            _ => false,
        }
    }

    /// `(a, b): Tipo =>` sulla stessa riga.
    fn typed_arrow(&self, from: usize) -> bool {
        let line = &self.text[from..self.line_end(from)];
        line.find("=>").is_some_and(|i| !line[..i].contains(['(', ';', '{']))
    }

    /// Variabile dichiarata dentro una funzione.
    fn local(&self, at: usize) -> Option<Range<usize>> {
        if self.follows_type(at) || self.go_assigned(at) {
            return self.after_statement(at, at);
        }
        let (mut pos, mut end) = (at, self.end(at));
        for _ in 0..5 {
            if self.lang == Lang::Rust
                && let Some(arm) = self.match_arm(pos, end)
            {
                return Some(arm);
            }
            let start = self.before_modifiers(pos);
            let (word, word_at) = self.word(start);
            match (self.lang, word) {
                (Lang::Rust, "let") => {
                    let condition = matches!(self.word(word_at).0, "if" | "while") || self.text[..self.back(word_at)].ends_with("&&");
                    if !condition {
                        return self.after_statement(pos, end);
                    }
                    let value = end + self.text[end..].find('=')?;
                    return Some(self.body(value + 1));
                }
                (Lang::Rust, "for") => return Some(self.body(end)),
                (Lang::Js, "const" | "let" | "var") | (Lang::Java, "val" | "var") | (Lang::Go, "var") | (Lang::CSharp, "var") => {
                    return self.after_statement(pos, end);
                }
                _ => {}
            }
            if !matches!(self.prev(start), b'(' | b',' | b'[' | b'{' | b':') {
                return None;
            }
            let open = self.opener(pos)?;
            if pos == at && self.is_label(at, open) {
                return None;
            }
            (pos, end) = (self.pattern_start(open), self.after(open));
        }
        None
    }

    /// Ramo di un `match`: il motivo fra `pos` e `end` è seguito da `=>` (anche con `if` o `|`).
    fn match_arm(&self, pos: usize, end: usize) -> Option<Range<usize>> {
        let rest = self.text.get(end..)?;
        let arrow = rest.find("=>")?;
        let between = rest[..arrow].trim();
        let guard = between.is_empty() || between.starts_with("if ") || between.starts_with('|');
        let starts = matches!(self.prev(pos), b'{' | b',' | b'}' | b'|' | b'(' | b'&');
        (guard && starts && !between.contains([';', '{', '}'])).then(|| end..self.arrow_body(end + arrow + 2).end)
    }

    /// `a, nome := …` in Go.
    fn go_assigned(&self, at: usize) -> bool {
        let list = |b: u8| is_id(b) || matches!(b, b',' | b' ' | b'\t');
        let rest = self.text[at..].trim_start_matches(|c: char| u8::try_from(c).is_ok_and(list));
        self.lang == Lang::Go && rest.starts_with(":=")
    }

    /// Dalla fine dell'istruzione che dichiara il nome alla fine del blocco: il valore iniziale
    /// (`let nome = nome(x);`) vede ancora il simbolo. `None` fuori da una funzione e se il valore è una
    /// funzione o un modulo. `at` ed `end` = inizio e fine del motivo dichiarato.
    fn after_statement(&self, at: usize, end: usize) -> Option<Range<usize>> {
        let block = self.block_end(at)?;
        // `for (const nome of …) { }`, `if nome := f(); nome > 0 { }`.
        if let Some(open) = self.opener(at).filter(|o| self.byte(*o) == b'(') {
            return Some(self.body(self.after(open)));
        }
        let line = self.text[self.line_start(at)..at].trim_start();
        if self.lang == Lang::Go && ["if ", "for ", "switch "].iter().any(|k| line.starts_with(k)) {
            let open = at + self.text[at..].find('{')?;
            return Some(open..self.closer(open));
        }
        let stop = self.expr_end(end, true);
        let value = self.text[end.min(stop)..stop].split_once('=').map_or("", |(_, v)| v.trim());
        (!is_function(value) && !loads_module(value)).then_some(stop..block)
    }

    // ---------- Python ----------

    fn python_param(&self, at: usize) -> Option<Range<usize>> {
        let line = self.line_start(at);
        if let Some(i) = self.text[line..at].rfind("lambda ")
            && !self.text[line + i..at].contains([':', '='])
        {
            return Some(at..self.line_end(at));
        }
        let open = self.opener(at).filter(|o| self.byte(*o) == b'(')?;
        let before = self.text[..self.back(at)].trim_end_matches('*').trim_end();
        let first = before.ends_with(['(', ',']);
        let (_, start) = self.word(open);
        (first && self.word(start).0 == "def").then(|| self.indented_body(open))
    }

    fn python_local(&self, at: usize) -> Option<Range<usize>> {
        // `[… for nome in …]`: vale dentro le parentesi.
        if let Some(open) = self.opener(at)
            && self.word(at).0 == "for"
        {
            return Some(open..self.closer(open));
        }
        let start = self.line_start(at);
        let line = &self.text[start..self.line_end(at)];
        let (code, col) = (line.trim_start(), at - start);
        let assigned = line.bytes().enumerate().find(|(i, b)| {
            *b == b'=' && line.as_bytes().get(i + 1) != Some(&b'=') && !(*i > 0 && b"=!<>".contains(&line.as_bytes()[i - 1]))
        });
        let declared = if code.starts_with("for ") {
            line.find(" in ").is_some_and(|i| col < i)
        } else if code.starts_with("import ") || code.starts_with("from ") {
            false
        } else if self.word(at).0 == "as" {
            code.starts_with("with ") || code.starts_with("async with ") || code.starts_with("except ")
        } else {
            // `nome = …`, `a, nome = …`, `(a, nome) = …`, `nome: float = …`, `nome += …`; non un
            // argomento con nome né `a[nome] = …`.
            let before = line[..col].trim_end();
            let first = before.is_empty() || (before.ends_with([',', '(', '*']) && !before.contains([':', '=']));
            let next = self.next(self.end(at));
            first
                && b"=,):+-*/%|&@".contains(&next)
                && assigned.is_some_and(|(i, _)| col < i && !is_function(line[i + 1..].trim()))
                && self.opener(at).is_none_or(|o| o >= start && self.text[start..o].trim().is_empty())
        };
        if !declared {
            return None;
        }
        // Una variabile vale in tutta la funzione che la contiene; fuori da una funzione è del modulo.
        let mut indent = line.len() - code.len();
        for from in self.lines.iter().rev().skip_while(|s| **s >= start) {
            let above = &self.text[*from..self.line_end(*from)];
            let body = above.trim_start();
            if body.is_empty() || above.len() - body.len() >= indent {
                continue;
            }
            if body.starts_with("def ") || body.starts_with("async def ") {
                return Some(self.indented_body(*from + above.find('(')?));
            }
            indent = above.len() - body.len();
        }
        None
    }

    /// Corpo rientrato della funzione con i parametri in `open`.
    fn indented_body(&self, open: usize) -> Range<usize> {
        let def = self.line_start(open);
        let indent = |s: &str| s.len() - s.trim_start().len();
        let base = indent(&self.text[def..self.line_end(def)]);
        let start = self.closer(open);
        let mut end = self.line_end(start.min(self.text.len()));
        while end < self.text.len() {
            let line = &self.text[end + 1..self.line_end(end + 1)];
            if !line.trim().is_empty() && indent(line) <= base {
                break;
            }
            end += 1 + line.len();
        }
        start..end
    }
}

fn is_id(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b >= 0x80
}

/// Il valore è una funzione: la variabile è la funzione citata, non un nome locale qualunque.
fn is_function(value: &str) -> bool {
    let starts = ["function", "async ", "func(", "func (", "lambda", "|", "move |"].iter().any(|k| value.starts_with(k));
    if starts {
        return true;
    }
    let name = value.trim_start_matches(|c: char| c.is_alphanumeric() || c == '_');
    let after = if let Some(open) = value.strip_prefix('(') {
        let mut depth = 1;
        let close = open.bytes().position(|b| {
            depth += i32::from(b == b'(') - i32::from(b == b')');
            depth == 0
        });
        close.map_or("", |i| &open[i + 1..])
    } else {
        name
    };
    let after = after.trim_start();
    // `(a): Tipo => …`, senza scambiare `a => …` più avanti nell'espressione.
    let typed = after.strip_prefix(':').and_then(|t| t.split_once("=>")).is_some_and(|(t, _)| !t.contains(['(', '{', ';', '\n']));
    after.starts_with("=>") || after.starts_with("->") || (value.starts_with('(') && typed)
}

fn loads_module(value: &str) -> bool {
    let value = value.strip_prefix("await ").unwrap_or(value).trim_start();
    value.starts_with("require(") || value.starts_with("import(")
}

/// Testo con commenti e stringhe sostituiti da spazi (stessi byte, stesse righe) e inizio delle righe.
fn code_only(lang: Lang, source: &str) -> (String, Vec<usize>) {
    let mut text = String::with_capacity(source.len());
    let mut lines = Vec::new();
    let mut state = State::Normal;
    for line in source.split_inclusive('\n') {
        let start = text.len();
        lines.push(start);
        let code = line.trim_end_matches(['\n', '\r']);
        let (spans, next) = highlight(lang, code, state);
        state = next;
        let mut at = 0;
        for (s, e, tok) in spans {
            if !matches!(tok, Tok::Str | Tok::Comment) || s < at || e > code.len() {
                continue;
            }
            text.push_str(&code[at..s]);
            text.extend(std::iter::repeat_n(' ', e - s));
            at = e;
        }
        text.push_str(&line[at..]);
    }
    (text, lines)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Usi di `subtotal` che contano: numero di riga (0-based) e testo da lì in poi, nell'ordine.
    fn uses(path: &str, src: &str) -> Vec<u32> {
        let names = LocalNames::of(path, src, "subtotal");
        let mut out = Vec::new();
        for (n, line) in src.lines().enumerate() {
            for (col, _) in line.match_indices("subtotal") {
                let at = names.lines[n] + col;
                if names.is_name(at) && !names.hides(n as u32, col as u32) {
                    out.push(n as u32);
                }
            }
        }
        out
    }

    #[test]
    fn typescript_parametro_omonimo_e_chiamata_vera() {
        let src = "\
import { subtotal } from './cart';
export function applyDiscount(discount: Discount, subtotal: number): number {
  if (subtotal > 100) { return subtotal * discount.rate; }
  return subtotal;
}
export function total(items: Item[]) {
  return subtotal(items) + shipping(items.map(subtotal), subtotal);
}
";
        assert_eq!(uses("src/cart.ts", src), [0, 6, 6, 6]);
    }

    #[test]
    fn javascript_variabili_frecce_e_scomposizioni() {
        let src = "\
function a(items) {
  const subtotal = compute(items);
  const { tax } = rates;
  return subtotal + tax;
}
const b = (subtotal, tax) => subtotal * tax;
const c = items.map(subtotal => subtotal + 1).filter(subtotal);
function d({ subtotal, tax }) { return subtotal + tax; }
function e(cart) {
  const { subtotal, tax } = cart;
  if (cart.ok) {
    return render({ subtotal, tax });
  }
}
function f() { return run(subtotal, 1); }
function g() { { const subtotal = 1; use(subtotal); } return xs.map(subtotal); }
";
        // Restano: `.filter(subtotal)`, `run(subtotal, 1)` e la callback fuori dal blocco.
        assert_eq!(uses("a.js", src), [6, 14, 15]);
    }

    #[test]
    fn javascript_metodi_interfacce_e_chiavi() {
        let src = "\
interface Order {
  subtotal: number;
  pay(subtotal: number): void;
}
class Cart {
  apply(discount: Discount, subtotal: number): number {
    return subtotal - discount;
  }
  plain(subtotal) {
    return this.subtotal(subtotal);
  }
}
const totals = { subtotal: subtotal(items), other: ok ? subtotal : null };
if (subtotal(items) > 0) { notify(subtotal); }
";
        // `this.subtotal(` è di un oggetto: non si sa quale, resta.
        assert_eq!(uses("a.ts", src), [9, 12, 12, 13, 13]);
    }

    #[test]
    fn la_funzione_stessa_e_i_moduli_non_sono_variabili() {
        let src = "\
describe('cart', () => {
  const { subtotal } = require('./cart');
  it('somma', () => { expect(subtotal([1])).toBe(1); run(subtotal); });
});
function hook() {
  const subtotal = (items) => items.length;
  return subtotal(xs) + ys.map(subtotal);
}
const subtotal = (items) => items.length;
export default subtotal;
";
        assert_eq!(uses("cart.spec.js", src), [1, 2, 2, 5, 6, 6, 8, 9]);
    }

    #[test]
    fn rust_let_closure_match_e_valore_iniziale() {
        let src = "\
use crate::cart::subtotal;
fn a(discount: f64, subtotal: f64) -> f64 { subtotal - discount }
fn b(items: &[Item]) -> f64 {
    let subtotal = subtotal(items);
    subtotal * 2.0
}
fn c(items: &[Item]) -> f64 { items.iter().map(subtotal).sum() }
fn d(x: Option<f64>) -> f64 {
    if let Some(subtotal) = x { return subtotal; }
    match x { Some(subtotal) => subtotal, None => subtotal(&[]) }
}
fn e(xs: &[f64]) { xs.iter().for_each(|subtotal| print(subtotal)); go(subtotal); }
fn f(xs: &[f64]) { for subtotal in xs { print(subtotal); } cart::subtotal(xs); }
fn g(o: Order) { let Order { subtotal, .. } = o; print(subtotal); }
";
        assert_eq!(uses("src/a.rs", src), [0, 3, 6, 9, 11, 12]);
    }

    #[test]
    fn java_csharp_e_c() {
        let java = "\
class Cart {
  double apply(Discount d, double subtotal) { return subtotal - d.of(subtotal); }
  double total(List<Item> items) {
    double subtotal = subtotal(items);
    return subtotal + tax(subtotal);
  }
  Object ref() { return use(this::subtotal, subtotal(items)); }
}
";
        assert_eq!(uses("Cart.java", java), [3, 6, 6]);
        let cs = "\
class Cart {
  decimal Apply(Discount d, decimal subtotal) => subtotal - d.Of(subtotal);
  decimal Total(List<Item> items) { return items.Sum(subtotal) + Run(subtotal: 3); }
}
";
        assert_eq!(uses("Cart.cs", cs), [2]);
        let c = "\
double apply(double discount, double *subtotal) { return *subtotal - discount; }
double total(double price) { return price * subtotal; }
void go(void) { run(subtotal); double subtotal = 1; use(subtotal); }
";
        assert_eq!(uses("cart.c", c), [1, 2]);
    }

    #[test]
    fn go_python_e_shell() {
        let go = "\
func apply(discount float64, subtotal float64) float64 { return subtotal - discount }
func total(items []Item) float64 {
	subtotal, err := load(items)
	return check(subtotal, err)
}
func run(items []Item) { each(items, subtotal) }
";
        assert_eq!(uses("cart.go", go), [5]);
        let py = "\
from cart import subtotal
def apply(discount, subtotal=0):
    return subtotal - discount

def total(items):
    if items:
        subtotal = sum(items)
    return subtotal

def run(items):
    pay(items, subtotal=1)
    return subtotal(items) + sum(map(subtotal, items))
";
        assert_eq!(uses("cart.py", py), [0, 11, 11]);
        assert_eq!(uses("cart.ps1", "$subtotal = 1\nuse $subtotal\nsubtotal 3\n"), [2]);
    }

    #[test]
    fn commenti_stringhe_e_posizioni_sbagliate() {
        let src = "function a(x /* subtotal: number */) {\n  // { const subtotal = 1\n  log('è {', subtotal);\n}\n";
        let col = src.lines().nth(2).unwrap().find("subtotal").unwrap() as u32;
        let names = LocalNames::of("a.ts", src, "subtotal");
        assert!(!names.hides(2, col), "una dichiarazione in un commento non vale");
        assert!(!names.hides(2, col + 1) && !names.hides(99, 0) && !names.hides(2, 999));
        assert_eq!(names.text.len(), src.len());
        assert!(!LocalNames::of("a.ts", "", "subtotal").hides(0, 0));
        assert!(!LocalNames::of("a.ts", "f(subtotal: number) {}", "").hides(0, 0));
    }
}
