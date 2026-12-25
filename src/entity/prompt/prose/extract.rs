//! Frasi della prosa del prompt, con gli intervalli in byte nel testo di partenza.
//!
//! Come [`crate::entity::prompt::impact::request_spans`] divide righe, elenchi e frasi, ma qui
//! servono anche i titoli, le righe a capo automatico e la lingua: la divisione in richieste
//! (`trova la causa e correggila`) la fa [`super::clause`]. Materiale incollato, blocchi di codice,
//! citazioni, tabelle e righe di codice o di log restano fuori.

use std::ops::Range;

use crate::entity::i18n::Lang;
use crate::entity::prompt::spell_lang::{self, Casing};

use super::lexicon::{self, Forms};
use super::{Sentence, clause};

/// Lunghezza da cui una riga senza punto finale può essere andata a capo da sola.
const WRAPPED_LINE: usize = 60;
/// Parole massime di una voce che introduce delle frasi (`Da non fare:`).
const MAX_LABEL_WORDS: usize = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TokenKind {
    /// Parola in minuscolo, con l'apostrofo dritto. L'articolo eliso è una parola a sé (`l'`).
    Word,
    /// Identificatore, percorso, comando, codice fra backtick: com'è scritto, senza backtick.
    Code,
    /// Testo fra virgolette, senza virgolette.
    Quote,
    /// Numero, versione o quantità con l'unità (`404`, `18.2`, `50ms`).
    Number,
    Punct,
}

/// Parola o segno di una frase.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Token {
    pub range: Range<usize>,
    pub text: String,
    pub kind: TokenKind,
    /// Parola scritta tutta maiuscola (`CI`, `API`).
    pub upper: bool,
    /// Comincia con una maiuscola.
    pub capital: bool,
}

impl Token {
    pub fn is(&self, text: &str) -> bool {
        self.kind != TokenKind::Quote && self.kind != TokenKind::Code && self.text == text
    }

    pub fn is_punct(&self) -> bool {
        self.kind == TokenKind::Punct
    }
}

// ---------------------------------------------------------------------------------------------
// Parole
// ---------------------------------------------------------------------------------------------

/// Parole e segni di `text`. Percorsi, codice, URL e identificatori sono una parola sola.
pub fn tokens(text: &str) -> Vec<Token> {
    let mut out: Vec<Token> = Vec::new();
    let mut i = 0;
    while let Some(c) = text[i..].chars().next() {
        if c.is_whitespace() {
            i += c.len_utf8();
            continue;
        }
        let glued = out.last().is_some_and(|t| t.range.end == i && !t.is_punct());
        let (len, kind, inner) = next_token(text, i, c, glued);
        let raw = &text[i..i + len];
        let shown = &raw[inner];
        let letters = shown.chars().filter(|c| c.is_alphabetic());
        let upper = kind == TokenKind::Word && letters.clone().count() > 1 && letters.clone().all(char::is_uppercase);
        let token = match kind {
            TokenKind::Word => shown.replace('’', "'").to_lowercase(),
            _ => shown.trim().to_string(),
        };
        let capital = shown.starts_with(char::is_uppercase);
        out.push(Token { range: i..i + len, text: token, kind, upper, capital });
        i += len;
    }
    out
}

/// Lunghezza, tipo e parte da leggere della parola che comincia a `i`. `glued`: attaccata alla
/// parola di prima.
fn next_token(text: &str, i: usize, c: char, glued: bool) -> (usize, TokenKind, Range<usize>) {
    let rest = &text[i..];
    let first = c.len_utf8();
    let whole = |len: usize, kind| (len, kind, 0..len);
    if c == '`' {
        let ticks = rest.len() - rest.trim_start_matches('`').len();
        if let Some(end) = closing_ticks(rest, ticks) {
            return (end, TokenKind::Code, ticks..end - ticks);
        }
        return whole(ticks, TokenKind::Punct);
    }
    if let Some(end) = quoted(rest, c, glued) {
        let close = rest[..end].chars().next_back().map_or(1, char::len_utf8);
        return (end, TokenKind::Quote, first..end - close);
    }
    // `'s` di `user's`, dopo la sua parola.
    if glued && (c == '\'' || c == '’') {
        let tail = rest[first..].chars().take_while(|c| c.is_alphabetic()).map(char::len_utf8).sum::<usize>();
        if tail > 0 && matches!(rest[first..first + tail].to_lowercase().as_str(), "s" | "ll" | "re" | "ve" | "d" | "m")
        {
            return whole(first + tail, TokenKind::Word);
        }
    }
    // Un segno attaccato alla parola di prima la separa dalla seguente: `REST/GraphQL`, `causa.Poi`.
    if glued && !c.is_alphanumeric() && c != '.' {
        return whole(first, TokenKind::Punct);
    }
    if let Some(len) = version_len(rest) {
        return whole(len, TokenKind::Code);
    }
    let end =
        rest.find(|c: char| c.is_whitespace() || matches!(c, '`' | '"' | '“' | '”' | '«' | '»')).unwrap_or(rest.len());
    if let Some(len) = code_len(&rest[..end]).filter(|_| !glued) {
        return whole(len, TokenKind::Code);
    }
    if c.is_ascii_digit() {
        return whole(number_len(rest), TokenKind::Number);
    }
    if c.is_alphanumeric() {
        return whole(word_len(rest), TokenKind::Word);
    }
    if rest.starts_with("...") {
        return whole(rest.len() - rest.trim_start_matches('.').len(), TokenKind::Punct);
    }
    whole(first, TokenKind::Punct)
}

/// Fine del primo gruppo di `ticks` backtick dopo quello con cui comincia `s`.
fn closing_ticks(s: &str, ticks: usize) -> Option<usize> {
    let mut at = ticks;
    while let Some(p) = s[at..].find('`') {
        let run = s[at + p..].len() - s[at + p..].trim_start_matches('`').len();
        if run == ticks {
            return Some(at + p + run);
        }
        at += p + run;
    }
    None
}

/// Fine di un testo fra virgolette che comincia con `open`.
fn quoted(s: &str, open: char, glued: bool) -> Option<usize> {
    let close = match open {
        '"' => '"',
        '“' => '”',
        '«' => '»',
        '\'' | '‘' if !glued => {
            let start = open.len_utf8();
            s[start..].chars().next().filter(|c| c.is_alphanumeric())?;
            // Un apostrofo dentro una parola (`l'ordine`) non chiude.
            return s[start..]
                .match_indices(['\'', '’'])
                .map(|(p, q)| start + p + q.len())
                .find(|end| !s[*end..].starts_with(char::is_alphanumeric));
        }
        _ => return None,
    };
    let start = open.len_utf8();
    let end = s[start..].find(close).filter(|p| *p > 0)?;
    Some(start + end + close.len_utf8())
}

/// Versione con il segno di confronto: `>=18`, `>= 18.2`, `^1.2`, `~3`.
fn version_len(s: &str) -> Option<usize> {
    let sign = s.len() - s.trim_start_matches(['<', '>', '=', '≥', '≤', '^', '~']).len();
    if sign == 0 {
        return None;
    }
    let gap = usize::from(s[sign..].starts_with(' '));
    s[sign + gap..].starts_with(|c: char| c.is_ascii_digit()).then(|| sign + gap + number_len(&s[sign + gap..]))
}

/// Numero con decimali, versione, intervallo (`15-20`) e unità corta (`50ms`, `80%`).
fn number_len(s: &str) -> usize {
    let mut len = 0;
    let mut chars = s.char_indices().peekable();
    while let Some((i, c)) = chars.next() {
        let digit_next = chars.peek().is_some_and(|(_, n)| n.is_ascii_digit());
        if c.is_ascii_digit() || (matches!(c, '.' | ',' | '-' | '–') && digit_next) {
            len = i + c.len_utf8();
        } else {
            break;
        }
    }
    let unit: String = s[len..].chars().take_while(|c| c.is_alphanumeric()).collect();
    if s[len..].starts_with('%') {
        len + 1
    } else if unit.chars().count() <= 4 {
        len + unit.len()
    } else {
        len
    }
}

/// Parola con apostrofi e trattini interni; si ferma dopo un articolo eliso (`l'`, `dell'`) e
/// prima di `'s`.
fn word_len(s: &str) -> usize {
    let mut len = 0;
    let mut chars = s.char_indices().peekable();
    while let Some((i, c)) = chars.next() {
        let next = chars.peek().map(|(_, n)| *n);
        let inside = next.is_some_and(char::is_alphanumeric);
        if c.is_alphanumeric() || (c == '-' && inside) {
            len = i + c.len_utf8();
            continue;
        }
        if c != '\'' && c != '’' {
            break;
        }
        let head = s[..i].to_lowercase();
        let end = i + c.len_utf8();
        if inside && is_elided(&head) {
            return end;
        }
        // `don't` e `doesn't` (anche `do'nt`) sono una parola, `user's` due.
        if inside && head.ends_with('n') && next == Some('t') {
            return end + 1;
        }
        if s[end..].to_lowercase().starts_with("nt") && !s[end + 2..].starts_with(char::is_alphanumeric) {
            return end + 2;
        }
        if !inside && matches!(head.as_str(), "po" | "mo" | "di" | "fa" | "va" | "da" | "sta") {
            return end;
        }
        break;
    }
    len.max(s.chars().next().map_or(0, char::len_utf8))
}

/// Parola italiana che davanti a una vocale perde l'ultima lettera.
fn is_elided(head: &str) -> bool {
    matches!(
        head,
        "l" | "un"
            | "d"
            | "c"
            | "n"
            | "s"
            | "m"
            | "t"
            | "v"
            | "gl"
            | "dell"
            | "dall"
            | "nell"
            | "sull"
            | "all"
            | "coll"
            | "quest"
            | "quell"
            | "bell"
            | "sant"
            | "grand"
            | "anch"
            | "neanch"
            | "senz"
            | "tutt"
            | "nessun"
            | "qualcun"
            | "alcun"
            | "ciascun"
            | "quant"
            | "mezz"
            | "buon"
            | "ch"
            | "dov"
            | "cos"
            | "com"
            | "quand"
            | "nient"
            | "qualcos"
            | "nessund"
            | "finch"
            | "perch"
    )
}

/// Lunghezza del codice con cui comincia `chunk` (senza spazi dentro), se lo è: la punteggiatura
/// attorno resta fuori.
fn code_len(chunk: &str) -> Option<usize> {
    let mut depth = 0i32;
    let cut = chunk.char_indices().find(|(_, c)| {
        match c {
            '(' | '[' | '{' | '<' => depth += 1,
            ')' | ']' | '}' | '>' => depth -= 1,
            _ => {}
        }
        depth == 0 && matches!(c, ',' | ';')
    });
    let mut core = &chunk[..cut.map_or(chunk.len(), |(i, _)| i)];
    while let Some(last) = core.chars().next_back() {
        let count = |c: char| core.matches(c).count();
        let kept = match last {
            ')' => count('(') >= count(')'),
            ']' => count('[') >= count(']'),
            '}' => count('{') >= count('}'),
            '>' => count('<') >= count('>'),
            '.' | ',' | ';' | ':' | '!' | '?' | '*' | '\'' | '’' | '…' => false,
            _ => true,
        };
        if kept {
            break;
        }
        core = &core[..core.len() - last.len_utf8()];
    }
    is_code(core).then_some(core.len())
}

fn is_code(s: &str) -> bool {
    let alnum = |c: char| c.is_ascii_alphanumeric();
    let Some(first) = s.chars().next() else { return false };
    if !s.contains(char::is_alphanumeric) {
        return false;
    }
    if s.contains("://") || s.contains("::") || s.contains('\\') || s.contains('@') || s.starts_with("www.") {
        return true;
    }
    let second = s.chars().nth(1).unwrap_or(' ');
    match first {
        '-' => return second == '-' || (s.len() <= 3 && second.is_ascii_alphabetic()),
        '$' | '%' => return second.is_ascii_alphabetic() || second == '{',
        '#' => return second.is_ascii_digit(),
        '*' if second == '.' => return true,
        '/' | '~' | '.' | '<' => return second.is_ascii_alphanumeric() || matches!(second, '.' | '/'),
        c if !c.is_alphanumeric() => return false,
        _ => {}
    }
    if s.contains('_') || (s.contains('=') && !s.ends_with('=')) || (s.contains('<') && s.ends_with('>')) {
        return true;
    }
    // `foo()` e `foo(bar)`, ma non `file(s)`.
    if let Some((name, args)) = s.split_once('(') {
        return args.len() != 2 && args.ends_with(')') && name.chars().all(|c| alnum(c) || c == '.') || args == ")";
    }
    if s.contains('/') {
        return is_path(s);
    }
    if s.contains('.') && !first.is_ascii_digit() {
        return is_dotted(s);
    }
    if first.is_ascii_digit() {
        return false;
    }
    let lower = s.to_lowercase();
    let word = s.chars().all(|c| c.is_alphanumeric());
    if word && s.chars().any(|c| c.is_ascii_digit()) {
        return true;
    }
    word && spell_lang::casing(s) == Casing::Identifier && !lexicon::is_tech_name(&lower)
}

/// Percorso con `/`, distinto da due parole alternative (`e/o`, `REST/GraphQL`).
fn is_path(s: &str) -> bool {
    const FOLDERS: &[&str] = &[
        "api",
        "app",
        "assets",
        "bin",
        "build",
        "cmd",
        "components",
        "config",
        "crates",
        "dist",
        "docs",
        "examples",
        "feature",
        "fix",
        "hotfix",
        "internal",
        "lib",
        "migrations",
        "origin",
        "packages",
        "pages",
        "pkg",
        "public",
        "release",
        "scripts",
        "server",
        "src",
        "static",
        "target",
        "templates",
        "test",
        "tests",
        "tools",
        "utils",
    ];
    let parts: Vec<&str> = s.split('/').collect();
    if parts.len() > 2 || parts.iter().any(|p| p.is_empty()) {
        return true;
    }
    if parts.iter().all(|p| p.chars().all(|c| c.is_ascii_digit())) {
        return true;
    }
    FOLDERS.contains(&parts[0])
        || parts.iter().any(|p| p.contains(['.', '-', '*']) || p.contains(|c: char| c.is_ascii_digit()))
}

/// Nome con i punti (`orders.rs`, `console.log`), distinto da un'abbreviazione (`e.g.`) e da un
/// punto senza spazio dopo (`la causa.Poi correggi`).
fn is_dotted(s: &str) -> bool {
    let parts: Vec<&str> = s.split('.').collect();
    let clean = |p: &&str| !p.is_empty() && p.chars().all(|c| c.is_alphanumeric() || c == '-');
    if !parts.iter().all(clean) || parts.iter().all(|p| p.chars().count() <= 2) && parts[parts.len() - 1].len() < 2 {
        return false;
    }
    !parts.windows(2).any(|p| {
        p[0].chars().all(char::is_lowercase)
            && p[1].starts_with(char::is_uppercase)
            && p[1].chars().skip(1).all(char::is_lowercase)
    })
}

// ---------------------------------------------------------------------------------------------
// Righe e blocchi
// ---------------------------------------------------------------------------------------------

enum Block {
    /// Titolo; `None` chiude quello di prima (`</vincoli>`).
    Heading(Option<String>),
    Gap,
    /// Righe di uno stesso capoverso o di una stessa voce di elenco.
    Text {
        lines: Vec<Range<usize>>,
        item: bool,
    },
}

/// Frasi della prosa di `text`. `skip` sono gli intervalli da non leggere (materiale incollato);
/// `default_lang` vale dove le parole non dicono la lingua.
pub fn sentences(text: &str, skip: &[Range<usize>], default_lang: Lang) -> Vec<Sentence> {
    let masked = mask(text, skip);
    let blocks = blocks(&masked);
    let mut out: Vec<Sentence> = Vec::new();
    let mut title: Option<String> = None;
    // Voce (`Vincoli:`) e se ciò che introduce è un elenco.
    let mut label: Option<(String, Option<bool>)> = None;
    for (n, block) in blocks.iter().enumerate() {
        let (lines, item) = match block {
            Block::Heading(h) => {
                title = h.clone();
                label = None;
                continue;
            }
            Block::Gap => {
                label = label.filter(|(_, used)| *used != Some(false));
                continue;
            }
            Block::Text { lines, item } => (lines, *item),
        };
        match &mut label {
            Some((_, Some(true))) if !item => label = None,
            Some((_, used)) => {
                used.get_or_insert(item);
            }
            None => {}
        }
        let joined = Joined::of(&masked, lines);
        let tokens = tokens(&joined.text);
        let mut spans = spans(&tokens);
        let more = blocks[n + 1..].iter().any(|b| matches!(b, Block::Text { .. }));
        let next_is_list =
            matches!(blocks[n + 1..].iter().find(|b| !matches!(b, Block::Gap)), Some(Block::Text { item: true, .. }));
        let mut inline: Option<String> = None;
        if let Some((head, at)) = spans.first().and_then(|s| inline_label(&tokens, s.clone())) {
            inline = Some(joined.text[head].to_string());
            spans[0].start = at;
        }
        // Una riga che finisce con i due punti introduce quelle dopo; una voce corta senza verbo
        // lo fa anche senza, se segue un elenco.
        let ends_with_colon = tokens.last().is_some_and(|t| t.is(":"));
        let introduces = more && ends_with_colon || !item && next_is_list && spans.len() == 1 && is_bare_label(&tokens);
        let last = if introduces { spans.pop() } else { None };
        let heading = || {
            let bans = |h: &&String| clause::heading_bans(h);
            inline.as_ref().or(title.as_ref().filter(bans)).or(label.as_ref().map(|l| &l.0)).or(title.as_ref()).cloned()
        };
        let found = spans.iter().filter_map(|s| {
            let s = trim_span(&tokens, s.clone());
            let range = tokens[s.clone()].first()?.range.start..tokens[s.clone()].last()?.range.end;
            let readable = tokens[s].iter().any(|t| !t.is_punct() && t.kind != TokenKind::Number);
            readable.then(|| joined.sentence(range, heading()))
        });
        out.extend(found);
        if let Some(span) = last {
            let span = trim_span(&tokens, span);
            if let (Some(a), Some(b)) = (tokens[span.clone()].first(), tokens[span].last()) {
                label = Some((joined.text[a.range.start..b.range.end].to_string(), None));
            }
        }
    }
    set_languages(&mut out, default_lang);
    out
}

/// Il testo con spazi al posto degli intervalli di `skip`: gli a capo e i byte restano.
fn mask(text: &str, skip: &[Range<usize>]) -> String {
    text.char_indices().fold(String::with_capacity(text.len()), |mut out, (i, c)| {
        if c != '\n' && skip.iter().any(|r| r.contains(&i)) {
            out.extend(std::iter::repeat_n(' ', c.len_utf8()));
        } else {
            out.push(c);
        }
        out
    })
}

fn blocks(text: &str) -> Vec<Block> {
    let mut lines: Vec<Range<usize>> = Vec::new();
    let mut at = 0;
    for line in text.split_inclusive('\n') {
        let lead = line.len() - line.trim_start().len();
        lines.push(at + lead.min(line.trim_end().len())..at + line.trim_end().len());
        at += line.len();
    }
    let mut out: Vec<Block> = Vec::new();
    let mut fence: Option<&str> = None;
    let mut tables: Vec<bool> = lines.iter().map(|l| is_table_rule(&text[l.clone()])).collect();
    // L'intestazione e le righe di una tabella stanno attorno alla riga di trattini.
    for i in 0..tables.len() {
        if tables[i] {
            if i > 0 {
                tables[i - 1] = true;
            }
            let rows = lines[i + 1..].iter().take_while(|l| text[(*l).clone()].contains('|')).count();
            tables[i + 1..i + 1 + rows].fill(true);
        }
    }
    for (n, line) in lines.iter().enumerate() {
        let t = &text[line.clone()];
        if let Some(mark) = fence {
            if t.starts_with(mark) {
                fence = None;
            }
            continue;
        }
        if let Some(mark) = ["```", "~~~"].into_iter().find(|m| t.starts_with(m)) {
            // Un blocco aperto e chiuso sulla stessa riga non prosegue.
            if !t[mark.len()..].contains(mark) {
                fence = Some(mark);
            }
            out.push(Block::Gap);
            continue;
        }
        if t.is_empty() || tables[n] || t.starts_with('|') {
            out.push(Block::Gap);
            continue;
        }
        if t.chars().all(|c| matches!(c, '-' | '=' | '*' | '_' | ' ')) && t.len() >= 3 {
            // Una riga di uguali sotto una riga sola è un titolo.
            match out.last() {
                Some(Block::Text { lines, item: false }) if t.starts_with('=') && lines.len() == 1 => {
                    let title = clean_heading(&text[lines[0].clone()]);
                    out.pop();
                    out.push(Block::Heading(Some(title)));
                }
                _ => out.push(Block::Gap),
            }
            continue;
        }
        let hashes = t.len() - t.trim_start_matches('#').len();
        if (1..=6).contains(&hashes) && t[hashes..].starts_with([' ', '\t']) {
            out.push(Block::Heading(Some(clean_heading(&t[hashes..]))));
            continue;
        }
        if let Some(tag) = tag_line(t) {
            out.push(Block::Heading(tag));
            continue;
        }
        let quote = t.starts_with('>') && version_len(t).is_none();
        if quote || looks_like_code(t) || looks_like_log(t) {
            out.push(Block::Gap);
            continue;
        }
        if let Some(skip) = list_marker(t) {
            out.push(Block::Text { lines: vec![line.start + skip..line.end], item: true });
            continue;
        }
        let indented = line.start > 0 && matches!(text.as_bytes()[line.start - 1], b' ' | b'\t');
        match out.last_mut() {
            Some(Block::Text { lines, item })
                if (*item && indented) || wraps(&text[lines[lines.len() - 1].clone()], t) =>
            {
                lines.push(line.clone());
            }
            _ => out.push(Block::Text { lines: vec![line.clone()], item: false }),
        }
    }
    out
}

/// Vero se `next` continua la riga `line`, andata a capo a metà frase.
fn wraps(line: &str, next: &str) -> bool {
    if line.ends_with(['.', '!', '?', ';', ':', '…']) {
        return false;
    }
    let last = tokens(line).pop();
    if last.as_ref().is_some_and(|t| t.is(",") || (t.kind == TokenKind::Word && clause::is_dangling(&t.text))) {
        return true;
    }
    let words = tokens(next);
    let Some(first) = words.first() else { return false };
    // Una riga che comincia con un imperativo sicuro è un'altra richiesta.
    let orders = first.kind == TokenKind::Word
        && lexicon::italian_verbs(&first.text)
            .iter()
            .any(|v| v.forms.has(Forms::IMPERATIVE) && !v.forms.has(Forms::THIRD));
    line.chars().count() >= WRAPPED_LINE && !next.starts_with(char::is_uppercase) && !orders
}

/// Byte del segno d'elenco con gli spazi che lo seguono: `- `, `1. `, `a) `, `- [ ] `.
fn list_marker(t: &str) -> Option<usize> {
    let first = t.chars().next()?;
    let sign = if matches!(first, '-' | '*' | '+' | '•' | '–' | '—' | '·') {
        first.len_utf8()
    } else {
        let digits = t.bytes().take_while(u8::is_ascii_digit).count();
        let head = if digits > 0 { digits } else { usize::from(first.is_ascii_lowercase()) };
        let close = t[head..].chars().next()?;
        if head == 0 || !(close == ')' || (close == '.' && digits > 0)) {
            return None;
        }
        head + 1
    };
    let rest = t[sign..].trim_start();
    if rest.is_empty() || rest.len() == t.len() - sign {
        return None;
    }
    let boxed = ["[ ]", "[x]", "[X]"].iter().find_map(|b| rest.strip_prefix(b)).map(str::trim_start);
    Some(t.len() - boxed.unwrap_or(rest).len())
}

fn clean_heading(t: &str) -> String {
    let t = t.trim().trim_end_matches('#').replace(['*', '`'], "");
    t.trim().trim_end_matches(':').split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Riga con un solo tag: `<vincoli>` fa da titolo, `</vincoli>` lo chiude.
fn tag_line(t: &str) -> Option<Option<String>> {
    let inner = t.strip_prefix('<')?.strip_suffix('>')?;
    if inner.contains(['<', '>']) || inner.is_empty() {
        return None;
    }
    let name = |s: &str| s.split_whitespace().next().unwrap_or_default().replace(['_', '-'], " ");
    Some((!inner.starts_with('/') && !inner.ends_with('/')).then(|| name(inner)))
}

fn is_table_rule(t: &str) -> bool {
    t.contains('|') && t.contains("--") && t.chars().all(|c| matches!(c, '|' | '-' | ':' | ' '))
}

/// Riga di codice scritta senza recinto.
fn looks_like_code(t: &str) -> bool {
    let bare: String = {
        let mut out = String::new();
        for (i, part) in t.split('`').enumerate() {
            out.push_str(if i % 2 == 0 { part } else { "x" });
        }
        out
    };
    let t = bare.trim();
    let signs = t.chars().filter(|c| matches!(c, '{' | '}' | '(' | ')' | ';' | '=' | '<' | '>' | '[' | ']')).count();
    if matches!(t, "{" | "}" | "};" | ")" | ");" | "});" | "]" | "],") || t.starts_with("//") || t.starts_with("/*") {
        return true;
    }
    if (t.ends_with('{') && signs > 1) || (t.ends_with([';', '}']) && signs >= 2) || t.starts_with("</") {
        return true;
    }
    if t.starts_with('"') && t.contains("\":") {
        return true;
    }
    if t.starts_with("$ ")
        || t.starts_with("PS ") && t.contains('>')
        || t.starts_with("SELECT ") && t.contains(" FROM ")
    {
        return true;
    }
    const OPENERS: &[&str] = &[
        "#include ",
        "@",
        "async fn ",
        "const ",
        "def ",
        "export const ",
        "export default ",
        "export function ",
        "fn ",
        "function ",
        "impl ",
        "let ",
        "pub ",
        "return (",
        "static ",
        "struct ",
        "var ",
    ];
    if signs > 0 && OPENERS.iter().any(|k| t.starts_with(k)) {
        return true;
    }
    t.starts_with("import ") && t.contains(" from '")
        || t.starts_with("import ") && t.contains(" from \"")
        || t.starts_with("use ") && t.ends_with(';')
}

/// Riga di log o di traccia: livello, data e ora, `at file:riga`.
fn looks_like_log(t: &str) -> bool {
    const LEVELS: &[&str] = &["TRACE", "DEBUG", "INFO", "WARN", "WARNING", "ERROR", "FATAL", "CRITICAL"];
    let level = t.trim_start_matches('[');
    if LEVELS.iter().any(|l| {
        level
            .strip_prefix(l)
            .is_some_and(|r| r.starts_with([']', ':', ' ']) && (t.starts_with('[') || r.starts_with(':')))
    }) {
        return true;
    }
    let digits = |s: &str, shape: &str| {
        s.len() >= shape.len()
            && s.bytes().zip(shape.bytes()).all(|(c, p)| if p == b'0' { c.is_ascii_digit() } else { c == p })
    };
    let bare = t.trim_start_matches('[');
    if digits(bare, "0000-00-00T") || digits(bare, "0000-00-00 00:") || digits(bare, "00:00:00") {
        return true;
    }
    let traced = t.starts_with("at ") && t.contains(':') && (t.contains('(') || t.contains('/'));
    traced
        || ["Traceback (", "thread '", "error[", "Caused by:", "npm ERR!", "error: ", "warning: "]
            .iter()
            .any(|s| t.starts_with(s))
        || t.starts_with("File \"") && t.contains(", line ")
}

// ---------------------------------------------------------------------------------------------
// Frasi di un blocco
// ---------------------------------------------------------------------------------------------

/// Righe di un blocco unite in una, con i tratti uguali fra il testo unito e quello di partenza
/// (byte nel testo unito, byte nel testo di partenza, lunghezza).
struct Joined {
    text: String,
    runs: Vec<(usize, usize, usize)>,
}

impl Joined {
    fn of(text: &str, lines: &[Range<usize>]) -> Joined {
        let mut out = Joined { text: String::new(), runs: Vec::new() };
        for line in lines {
            let content = &text[line.clone()];
            let marks = emphasis(content);
            let mut spaced = true;
            for (i, c) in content.char_indices() {
                if marks.iter().any(|m| m.contains(&i)) {
                    continue;
                }
                if c.is_whitespace() {
                    spaced = true;
                    continue;
                }
                if spaced && !out.text.is_empty() {
                    out.text.push(' ');
                }
                spaced = false;
                out.push(line.start + i, c);
            }
        }
        out
    }

    fn push(&mut self, source: usize, c: char) {
        let at = self.text.len();
        match self.runs.last_mut() {
            Some((t, s, len)) if *t + *len == at && *s + *len == source => *len += c.len_utf8(),
            // Uno spazio solo fra due parole: il tratto resta uguale anche lì.
            Some((t, s, len)) if *t + *len + 1 == at && *s + *len + 1 == source => *len += 1 + c.len_utf8(),
            _ => self.runs.push((at, source, c.len_utf8())),
        }
        self.text.push(c);
    }

    fn sentence(&self, range: Range<usize>, heading: Option<String>) -> Sentence {
        let mut map: Vec<(usize, usize)> = Vec::new();
        for (t, s, len) in &self.runs {
            let (from, to) = (range.start.max(*t), range.end.min(t + len));
            if from < to {
                for point in [from, to] {
                    let p = (point - range.start, s + (point - t));
                    if map.last() != Some(&p) {
                        map.push(p);
                    }
                }
            }
        }
        let start = map.first().map_or(0, |p| p.1);
        Sentence {
            range: start..map.last().map_or(start, |p| p.1),
            text: self.text[range].to_string(),
            map,
            lang: Lang::It,
            heading,
            fixes: Vec::new(),
            unsure: Vec::new(),
            pending: false,
        }
    }
}

/// Asterischi del grassetto e del corsivo Markdown, a coppie; quelli di `*.rs` restano.
fn emphasis(line: &str) -> Vec<Range<usize>> {
    let mut out = Vec::new();
    let mut open: Option<Range<usize>> = None;
    let mut code = false;
    let mut i = 0;
    while let Some(c) = line[i..].chars().next() {
        code ^= c == '`';
        if c != '*' || code {
            i += c.len_utf8();
            continue;
        }
        let run = line[i..].len() - line[i..].trim_start_matches('*').len();
        let before = line[..i].chars().next_back();
        let after = line[i + run..].chars().next();
        match &open {
            Some(o)
                if o.len() == run
                    && before.is_some_and(|c| !c.is_whitespace())
                    && !after.is_some_and(char::is_alphanumeric) =>
            {
                out.push(o.clone());
                out.push(i..i + run);
                open = None;
            }
            _ if after.is_some_and(|c| !c.is_whitespace())
                && !before.is_some_and(|c| c.is_alphanumeric() || matches!(c, '/' | '.')) =>
            {
                open = Some(i..i + run);
            }
            _ => {}
        }
        i += run;
    }
    out
}

/// Intervalli di parole delle frasi: finiscono con punto, punto e virgola, esclamativo o
/// interrogativo (che resta nella frase).
fn spans(tokens: &[Token]) -> Vec<Range<usize>> {
    const SHORT: &[&str] =
        &["es", "p.es", "cfr", "vs", "ecc", "etc", "e.g", "i.e", "max", "min", "approx", "circa", "nr", "pag"];
    let mut out = Vec::new();
    let mut start = 0;
    let mut open = 0usize;
    for (i, t) in tokens.iter().enumerate() {
        let next = tokens.get(i + 1);
        if t.is("(") {
            open += 1;
        } else if t.is(")") {
            open = open.saturating_sub(1);
        }
        // `… 2) aggiungi`: voce numerata in mezzo alla riga.
        if t.kind == TokenKind::Number && open == 0 && next.is_some_and(|n| n.is(")")) && t.text.len() <= 2 {
            if start < i {
                out.push(start..i);
            }
            start = i + 2;
            continue;
        }
        if !t.is_punct() {
            continue;
        }
        let glued = next.is_some_and(|n| n.range.start == t.range.end);
        let previous = i.checked_sub(1).map(|p| &tokens[p]);
        let lower_next = next.is_some_and(|n| !n.capital && !n.is_punct());
        let ends = match t.text.as_str() {
            ";" | "!" | "?" => true,
            "." => {
                let marker = i == start + 1 && previous.is_some_and(|p| p.kind == TokenKind::Number) && next.is_some();
                let short = previous.is_some_and(|p| SHORT.contains(&p.text.as_str())) && lower_next;
                // `e.g.` si legge a pezzi: un punto attaccato alla lettera dopo non chiude.
                let inner = glued && lower_next;
                if marker {
                    start = i + 1;
                }
                !marker && !short && !inner
            }
            s if s.starts_with("...") || s == "…" => !lower_next,
            _ => false,
        };
        if ends {
            let end = if t.is("?") { i + 1 } else { i };
            if start < end {
                out.push(start..end);
            }
            start = i + 1;
        }
    }
    if start < tokens.len() {
        out.push(start..tokens.len());
    }
    out
}

/// Toglie i segni ai bordi, tranne l'interrogativo in fondo.
fn trim_span(tokens: &[Token], mut span: Range<usize>) -> Range<usize> {
    while span.start < span.end && tokens[span.start].is_punct() {
        span.start += 1;
    }
    while span.start < span.end && tokens[span.end - 1].is_punct() && !tokens[span.end - 1].is("?") {
        let closes = tokens[span.end - 1].is(")") && tokens[span.clone()].iter().any(|t| t.is("("));
        if closes {
            break;
        }
        span.end -= 1;
    }
    span
}

/// Voce all'inizio della riga (`Vincoli: non toccare…`): intervallo del testo della voce e prima
/// parola di quello che segue. Una condizione, un divieto o un ordine restano nella frase.
fn inline_label(tokens: &[Token], span: Range<usize>) -> Option<(Range<usize>, usize)> {
    let colon = span.clone().take(MAX_LABEL_WORDS + 1).find(|i| tokens[*i].is(":"))?;
    let words = &tokens[span.start..colon];
    let spaced = tokens.get(colon + 1).is_some_and(|n| n.range.start > tokens[colon].range.end);
    if words.is_empty() || colon + 1 >= span.end || !spaced || !words.iter().all(|t| t.kind == TokenKind::Word) {
        return None;
    }
    let head = words[0].range.start..words[words.len() - 1].range.end;
    clause::is_label(&words.iter().map(|t| t.text.as_str()).collect::<Vec<_>>()).then_some((head, colon + 1))
}

/// Riga corta di sole parole, senza un ordine: `Vincoli`, `Cose da non fare`.
fn is_bare_label(tokens: &[Token]) -> bool {
    tokens.len() <= MAX_LABEL_WORDS
        && tokens.iter().all(|t| t.kind == TokenKind::Word)
        && clause::is_label(&tokens.iter().map(|t| t.text.as_str()).collect::<Vec<_>>())
}

/// Lingua di ogni frase dalle sue parole; dove non si capisce vale quella della frase prima, e per
/// la prima quella di tutto il testo.
fn set_languages(sentences: &mut [Sentence], default_lang: Lang) {
    let weight = |s: &Sentence| -> i32 {
        tokens(&s.text).iter().filter(|t| t.kind == TokenKind::Word && !t.upper).map(word_weight).sum()
    };
    let weights: Vec<i32> = sentences.iter().map(weight).collect();
    let mut lang = spell_lang::sentence_language(weights.iter().copied(), default_lang);
    for (s, w) in sentences.iter_mut().zip(weights) {
        lang = spell_lang::sentence_language([w], lang);
        s.lang = lang;
    }
}

fn word_weight(t: &Token) -> i32 {
    let w = t.text.as_str();
    // `i` minuscolo è l'articolo: in inglese il pronome è sempre maiuscolo.
    if w == "i" && !t.capital {
        return 2;
    }
    // `on aggiungere`: all'inizio può essere `non`.
    if w == "on" && t.range.start == 0 {
        return 0;
    }
    if let Some(head) = w.strip_suffix('\'') {
        return if is_elided(head) { 2 } else { 0 };
    }
    if w.contains('\'') {
        return -2;
    }
    // `Node`, `React`, `Express`: il nome di uno strumento non dice la lingua.
    if lexicon::is_tool(w) {
        return 0;
    }
    // `on committare`: un infinito italiano pesa quanto una parola inglese di una frase scritta male.
    if lexicon::italian_verbs(w).iter().any(|v| v.forms.has(lexicon::Forms::INFINITIVE) && lexicon::is_everyday(&v.lemma)) {
        return 2;
    }
    let (italian, english) = (lexicon::knows_italian(w), lexicon::english_verb(w));
    // «Improve performance»: un ordine inglese all'inizio decide per la frase.
    let order = t.range.start == 0 && !italian && !lexicon::is_invariable(w) && english.as_ref().is_some_and(|v| v.lemma == w);
    spell_lang::language_weight(w, italian, english.is_some()) - i32::from(order)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(text: &str) -> Vec<Sentence> {
        sentences(text, &[], Lang::It)
    }

    fn texts(text: &str) -> Vec<String> {
        read(text).into_iter().map(|s| s.text).collect()
    }

    fn words(text: &str) -> Vec<(String, TokenKind)> {
        tokens(text).into_iter().map(|t| (t.text, t.kind)).collect()
    }

    #[test]
    fn code_paths_and_versions_are_one_word() {
        for code in [
            "orders.rs",
            "src/orders.rs",
            "`a b c`",
            "statusLine",
            "snake_case",
            "foo()",
            "std::fs::read",
            "https://a.it/x?y=1",
            ">=18",
            ">= 18.2",
            "package.json",
            ".gitignore",
            "--no-verify",
            "@scope/pkg",
            "/health",
            "KEY=valore",
            "Vec<String>",
            "feature/login",
            "C:\\dev\\x",
            "*.rs",
            "v18",
        ] {
            let found = words(&format!("usa {code}, poi"));
            assert_eq!(found[1].1, TokenKind::Code, "{code}: {found:?}");
            assert_eq!(found[1].0, code.trim_matches('`'));
            assert_eq!(found.len(), 4, "{code}: {found:?}");
        }
        assert_eq!(words("Node 18.2")[1], ("18.2".into(), TokenKind::Number));
        assert_eq!(words("sotto i 50 ms o 50ms")[5].1, TokenKind::Number);
        for prose in ["REST/GraphQL", "e/o", "input/output"] {
            assert_eq!(words(prose).len(), 3, "{prose}");
        }
        assert!(words("usa TypeScript e JSON, file(s)").iter().all(|w| w.1 != TokenKind::Code));
        assert_eq!(words("mostra \"non trovato\" subito")[1], ("non trovato".into(), TokenKind::Quote));
    }

    #[test]
    fn apostrophes_split_italian_articles_and_keep_english_negations() {
        let w = |t: &str| words(t).into_iter().map(|w| w.0).collect::<Vec<_>>();
        assert_eq!(w("l'ordine dell’API"), ["l'", "ordine", "dell'", "api"]);
        assert_eq!(w("don't touch user's"), ["don't", "touch", "user", "'s"]);
        assert_eq!(w("it's un po' strano"), ["it", "'s", "un", "po'", "strano"]);
        assert_eq!(w("usa 'zod' qui"), ["usa", "zod", "qui"]);
    }

    #[test]
    fn sentences_have_the_range_of_the_source() {
        let text = "Aggiungi un test.  Non toccare `orders.rs`; poi basta!\n- **Rinomina** il campo\n2. Usa Node 18.2.";
        let found = read(text);
        assert_eq!(
            found.iter().map(|s| s.text.as_str()).collect::<Vec<_>>(),
            ["Aggiungi un test", "Non toccare `orders.rs`", "poi basta", "Rinomina il campo", "Usa Node 18.2"]
        );
        assert_eq!(&text[found[0].range.clone()], "Aggiungi un test");
        assert_eq!(&text[found[1].range.clone()], "Non toccare `orders.rs`");
        assert_eq!(&text[found[3].range.clone()], "Rinomina** il campo");
        let field = found[3].text.find("campo").unwrap();
        assert_eq!(&text[found[3].source_range(field..field + 5)], "campo");
        assert_eq!(&text[found[3].source_range(0..8)], "Rinomina");
    }

    #[test]
    fn wrapped_lines_are_one_sentence_and_short_lines_are_not() {
        let text = "Rinomina il campo totale in amount dappertutto, anche nei punti che lo leggono dal\n  database, e aggiorna i test.";
        let found = read(text);
        assert_eq!(found.len(), 1);
        assert!(found[0].text.contains("dal database, e"));
        let at = found[0].text.find("database").unwrap();
        assert_eq!(&text[found[0].source_range(at..at + 8)], "database");
        assert_eq!(texts("aggiungi i test\nrinomina il campo\nnon toccare le api").len(), 3);
    }

    #[test]
    fn everything_that_is_not_prose_stays_out() {
        let text = "Correggi il bug.\n```rust\nNon toccare. fn main() {}\n```\n> Non committare.\n\n| a | b |\n|---|---|\n| Non | usare |\n\n\
                    2024-05-01 12:00:00 ERROR Non trovato\n[ERROR] fallito\nlet x = foo(1);\n~~~\nAggiungi X\n~~~\nAggiungi un test.";
        assert_eq!(texts(text), ["Correggi il bug", "Aggiungi un test"]);
        let pasted = "Analizza questo: Non toccare X. Elimina Y.\nPoi correggi.";
        let from = pasted.find("Non").unwrap();
        let skip = [from..pasted.find('\n').unwrap()];
        let found: Vec<String> = sentences(pasted, &skip, Lang::It).into_iter().map(|s| s.text).collect();
        assert_eq!(found, ["Poi correggi"], "«Analizza questo:» introduce la frase dopo");
    }

    #[test]
    fn headings_and_labels_introduce_the_sentences_below() {
        let text = "# Contesto\nIl server è lento.\n\n## Vincoli\n- Non toccare le API.\n\nDa non fare:\n- commit\n- push\n\nAggiungi i test.\nStaging: usa il db finto";
        let found: Vec<(String, Option<String>)> = read(text).into_iter().map(|s| (s.text, s.heading)).collect();
        let h = |i: usize| found[i].1.as_deref();
        assert_eq!(found.len(), 6);
        assert_eq!((h(0), h(1)), (Some("Contesto"), Some("Vincoli")));
        assert_eq!((h(2), h(3)), (Some("Da non fare"), Some("Da non fare")));
        assert_eq!(h(4), Some("Vincoli"), "finito l'elenco vale di nuovo il titolo");
        assert_eq!((found[5].0.as_str(), h(5)), ("usa il db finto", Some("Staging")));
        let tagged = read("<vincoli>\nNon toccare le API.\n</vincoli>\nAggiungi i test.");
        assert_eq!(tagged[0].heading.as_deref(), Some("vincoli"));
        assert_eq!(tagged[1].heading, None);
        assert_eq!(texts("Se fallisce: riprova"), ["Se fallisce: riprova"]);
    }

    #[test]
    fn each_sentence_has_its_language() {
        let langs = |t: &str| read(t).into_iter().map(|s| s.lang).collect::<Vec<_>>();
        assert_eq!(langs("Fai il merge della PR e skippa i test. Do not touch the API."), [Lang::It, Lang::En]);
        assert_eq!(langs("Install zod. Refactor orders.rs."), [Lang::En, Lang::En]);
        assert_eq!(sentences("tokio", &[], Lang::En)[0].lang, Lang::En);
    }

    #[test]
    fn questions_keep_their_mark_and_abbreviations_do_not_end() {
        assert_eq!(texts("Perché fallisce? Correggilo"), ["Perché fallisce?", "Correggilo"]);
        assert_eq!(texts("Usa un nome chiaro, es. total_amount. Poi basta").len(), 2);
        assert_eq!(texts("1) apri il file 2) correggi il bug"), ["apri il file", "correggi il bug"]);
        assert_eq!(texts("Trova la causa.Poi correggila"), ["Trova la causa", "Poi correggila"]);
        assert!(read("").is_empty() && read("---\n\n404.\n").is_empty());
    }
}
