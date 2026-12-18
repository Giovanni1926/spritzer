//! Ricerca di testo con le opzioni della barra `Ctrl+F`: parola intera, maiuscole/minuscole,
//! espressione regolare. Logica pura: la usano l'editor (per riga, intervalli in byte) e
//! l'anteprima Markdown (per pezzo, intervalli in UTF-16).
//!
//! Di norma la ricerca è su una riga o un pezzo alla volta (la query non attraversa gli a capo).
//! Una query su più righe ([`is_multiline`]: testo con un a capo, o regex con `\n`) cerca invece
//! un blocco nel testo intero ([`Searcher::find_blocks`]): i fine riga `\r\n` del testo valgono
//! come `\n` ([`normalize_eol`]) e nella regex `^`/`$` restano inizio e fine riga.
//! Il motore è `regex-lite` (tempo lineare, nessun backtracking catastrofico); la query semplice
//! viene escapata e compilata una volta sola per ogni cambio di testo o di opzioni.

use regex_lite::{Regex, RegexBuilder};
use std::borrow::Cow;

/// Tetto alle occorrenze trovate: oltre non serve (contatore, evidenziazione) e si evita di
/// consumare memoria con espressioni che trovano quasi ovunque.
pub const MAX_MATCHES: usize = 10_000;

/// Opzioni scelte nella barra di ricerca. Predefinito: niente di attivo (maiuscole = minuscole).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Opts {
    pub whole_word: bool,
    pub case_sensitive: bool,
    pub regex: bool,
}

/// Ricerca compilata.
#[derive(Clone, Debug)]
pub struct Searcher {
    re: Regex,
    whole: bool,
    /// Cerca un blocco su più righe ([`is_multiline`]).
    multiline: bool,
}

/// Occorrenza di un blocco su più righe: riga e byte di inizio, riga e byte di fine (righe
/// 0-based, byte dentro la riga senza il fine riga).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Block {
    pub line: u32,
    pub start: u32,
    pub end_line: u32,
    pub end: u32,
}

/// La query cerca un blocco su più righe: contiene un a capo o, con la regex, l'escape `\n`.
/// Altre forme che accettano un a capo (`\s`, `[^x]`, `\x0A`) non bastano: senza un a capo
/// esplicito la ricerca resta per riga, come sempre.
pub fn is_multiline(query: &str, o: Opts) -> bool {
    if query.contains(['\n', '\r']) {
        return true;
    }
    if !o.regex {
        return false;
    }
    let mut it = query.chars();
    while let Some(c) = it.next() {
        if c == '\\' && it.next() == Some('n') {
            return true;
        }
    }
    false
}

/// Testo con i fine riga `\r\n` ridotti a `\n` (i `\r` isolati restano). Righe e byte dentro
/// le righe non cambiano: le posizioni trovate valgono anche per il testo originale.
pub fn normalize_eol(text: &str) -> Cow<'_, str> {
    if text.contains("\r\n") { Cow::Owned(text.replace("\r\n", "\n")) } else { Cow::Borrowed(text) }
}

/// Il carattere come frammento di espressione che ne accetta anche l'altra forma (maiuscola/minuscola).
fn fold_class(c: char) -> String {
    let one = |mut it: std::vec::IntoIter<char>| match (it.next(), it.next()) {
        (Some(x), None) => Some(x),
        _ => None,
    };
    let lower = one(c.to_lowercase().collect::<Vec<_>>().into_iter()).unwrap_or(c);
    let upper = one(c.to_uppercase().collect::<Vec<_>>().into_iter()).unwrap_or(c);
    let mut forms = vec![c];
    for x in [lower, upper] {
        if !forms.contains(&x) {
            forms.push(x);
        }
    }
    if forms.len() == 1 {
        return regex_lite::escape(&c.to_string());
    }
    let inner: String = forms.iter().map(|x| regex_lite::escape(&x.to_string())).collect();
    format!("[{inner}]")
}

/// Carattere di un identificatore (per i confini di «parola intera»).
pub fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

impl Searcher {
    /// Compila la ricerca. `Ok(None)` con query vuota; `Err` con un'espressione non valida.
    pub fn new(query: &str, o: Opts) -> Result<Option<Searcher>, String> {
        if query.is_empty() {
            return Ok(None);
        }
        let multiline = is_multiline(query, o);
        // A capo incollati da Windows o da un vecchio Mac: tutti `\n`, come il testo cercato.
        let query: Cow<str> = if query.contains('\r') { Cow::Owned(query.replace("\r\n", "\n").replace('\r', "\n")) } else { Cow::Borrowed(query) };
        let query: &str = &query;
        // regex-lite confronta senza maiuscole solo l'ASCII: nel testo semplice ogni lettera con
        // un'altra forma diventa una classe `[àÀ]`, così «città» trova anche «CITTÀ». Nelle
        // espressioni regolari vale `(?i)` del motore (solo ASCII).
        let pattern = if o.regex {
            query.to_string()
        } else if o.case_sensitive {
            regex_lite::escape(query)
        } else {
            query.chars().map(fold_class).collect()
        };
        let re = RegexBuilder::new(&pattern)
            .case_insensitive(o.regex && !o.case_sensitive)
            // Sul testo intero `^`/`$` restano inizio e fine riga, come nella ricerca per riga.
            .multi_line(multiline)
            .size_limit(1 << 20)
            .nest_limit(100)
            .build()
            .map_err(|e| e.to_string())?;
        Ok(Some(Searcher { re, whole: o.whole_word, multiline }))
    }

    /// La ricerca è di un blocco su più righe: si usa [`Searcher::find_blocks`] sul testo intero.
    pub fn multiline(&self) -> bool {
        self.multiline
    }

    /// Occorrenze (al più `limit`) nel testo intero, con riga e colonna di inizio e fine; i fine
    /// riga `\r\n` valgono come `\n`. Serve alle query su più righe, ma funziona con qualsiasi.
    pub fn find_blocks(&self, text: &str, limit: usize) -> Vec<Block> {
        let norm = normalize_eol(text);
        let t = norm.as_bytes();
        let mut out = Vec::new();
        // Riga corrente e suo inizio, avanzando in ordine (le occorrenze sono crescenti).
        let (mut line, mut line_start, mut pos) = (0usize, 0usize, 0usize);
        for (s, e) in self.find_in(&norm, limit) {
            for (i, &b) in t[pos..s].iter().enumerate() {
                if b == b'\n' {
                    line += 1;
                    line_start = pos + i + 1;
                }
            }
            pos = s;
            let (mut end_line, mut end_start) = (line, line_start);
            for (i, &b) in t[s..e].iter().enumerate() {
                if b == b'\n' {
                    end_line += 1;
                    end_start = s + i + 1;
                }
            }
            out.push(Block { line: line as u32, start: (s - line_start) as u32, end_line: end_line as u32, end: (e - end_start) as u32 });
        }
        out
    }

    /// Occorrenze non vuote e senza sovrapposizioni in `text`, come intervalli in byte,
    /// al massimo `limit`.
    pub fn find_in(&self, text: &str, limit: usize) -> Vec<(usize, usize)> {
        let mut out = Vec::new();
        for m in self.re.find_iter(text) {
            if out.len() >= limit {
                break;
            }
            // Le corrispondenze vuote (es. `a*`, `^`) non si possono selezionare: si saltano.
            if m.start() == m.end() || (self.whole && !self.is_whole(text, m.start(), m.end())) {
                continue;
            }
            out.push((m.start(), m.end()));
        }
        out
    }

    /// Come [`Searcher::find_in`], ma (inizio, lunghezza) in unità UTF-16.
    pub fn find_in_utf16(&self, text: &str, limit: usize) -> Vec<(u32, u32)> {
        let hits = self.find_in(text, limit);
        if hits.is_empty() {
            return Vec::new();
        }
        let mut out = Vec::with_capacity(hits.len());
        let (mut byte, mut u16s) = (0usize, 0u32);
        let units = |s: &str| s.chars().map(|c| c.len_utf16() as u32).sum::<u32>();
        for (s, e) in hits {
            u16s += units(&text[byte..s]);
            let len = units(&text[s..e]);
            out.push((u16s, len));
            u16s += len;
            byte = e;
        }
        out
    }

    fn is_whole(&self, text: &str, s: usize, e: usize) -> bool {
        let m = &text[s..e];
        let first = m.chars().next().is_some_and(is_word_char);
        let last = m.chars().next_back().is_some_and(is_word_char);
        let before = text[..s].chars().next_back().is_some_and(is_word_char);
        let after = text[e..].chars().next().is_some_and(is_word_char);
        !(first && before) && !(last && after)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(q: &str, o: Opts) -> Searcher {
        Searcher::new(q, o).unwrap().unwrap()
    }
    fn plain(q: &str) -> Searcher {
        s(q, Opts::default())
    }

    #[test]
    fn plain_is_case_insensitive_and_literal() {
        assert_eq!(plain("foo").find_in("Foo fOO bar", 100), vec![(0, 3), (4, 7)]);
        assert_eq!(plain("a.b").find_in("axb a.b", 100), vec![(4, 7)], "il punto non è un jolly");
        assert_eq!(plain("città").find_in("CITTÀ e città", 100).len(), 2);
    }

    #[test]
    fn case_sensitive_in_plain_and_regex() {
        let o = Opts { case_sensitive: true, ..Opts::default() };
        assert_eq!(s("Foo", o).find_in("Foo foo", 100), vec![(0, 3)]);
        let o = Opts { case_sensitive: true, regex: true, ..Opts::default() };
        assert_eq!(s("fo+", o).find_in("Foo foo", 100), vec![(4, 7)]);
        let o = Opts { regex: true, ..Opts::default() };
        assert_eq!(s("fo+", o).find_in("Foo foo", 100).len(), 2);
    }

    #[test]
    fn whole_word_boundaries() {
        let o = Opts { whole_word: true, ..Opts::default() };
        let w = s("foo", o);
        assert_eq!(w.find_in("foo foobar barfoo foo_x (foo) foo", 100), vec![(0, 3), (25, 28), (30, 33)]);
        assert_eq!(w.find_in("fooé é foo", 100), vec![(9, 12)], "le lettere accentate sono di parola");
        // Il confine si controlla solo dove la corrispondenza comincia/finisce con un carattere di parola.
        assert_eq!(s("foo(", o).find_in("xfoo( foo( foo(a", 100), vec![(6, 10), (11, 15)]);
    }

    #[test]
    fn whole_word_with_regex() {
        let o = Opts { whole_word: true, regex: true, ..Opts::default() };
        assert_eq!(s(r"\d+", o).find_in("a1 22 b3c 4", 100), vec![(3, 5), (10, 11)]);
    }

    #[test]
    fn regex_groups_and_invalid() {
        let o = Opts { regex: true, ..Opts::default() };
        assert_eq!(s("(ab)+", o).find_in("xababy", 100), vec![(1, 5)]);
        assert!(Searcher::new("(", o).is_err());
        assert!(Searcher::new("[a-", o).is_err());
        // Senza regex la stessa stringa è testo.
        assert_eq!(plain("(").find_in("f(x)", 100), vec![(1, 2)]);
    }

    #[test]
    fn empty_query_and_empty_matches() {
        assert!(Searcher::new("", Opts::default()).unwrap().is_none());
        let o = Opts { regex: true, ..Opts::default() };
        assert!(s("a*", o).find_in("bbb", 100).is_empty(), "solo corrispondenze vuote: nessuna");
        assert_eq!(s("a*", o).find_in("baab", 100), vec![(1, 3)]);
        assert!(s("^", o).find_in("abc", 100).is_empty());
    }

    #[test]
    fn cap_limits_matches() {
        let text = "a".repeat(50);
        assert_eq!(plain("a").find_in(&text, 10).len(), 10);
        assert_eq!(plain("a").find_in(&text, MAX_MATCHES).len(), 50);
    }

    #[test]
    fn utf16_ranges() {
        // 😀 vale 2 unità UTF-16 e 4 byte; è = 1 unità, 2 byte.
        assert_eq!(plain("x").find_in_utf16("😀èx x", 100), vec![(3, 1), (5, 1)]);
        assert_eq!(plain("è").find_in_utf16("😀è", 100), vec![(2, 1)]);
    }

    #[test]
    fn non_overlapping() {
        assert_eq!(plain("aa").find_in("aaaa", 100), vec![(0, 2), (2, 4)]);
    }

    fn blocks(q: &str, o: Opts, text: &str) -> Vec<(u32, u32, u32, u32)> {
        s(q, o).find_blocks(text, 100).into_iter().map(|b| (b.line, b.start, b.end_line, b.end)).collect()
    }

    #[test]
    fn multiline_detection() {
        let rx = Opts { regex: true, ..Opts::default() };
        assert!(is_multiline("a\nb", Opts::default()) && is_multiline("a\r\nb", Opts::default()));
        assert!(!is_multiline("a\\nb", Opts::default()), "senza regex `\\n` è testo");
        assert!(is_multiline("a\\nb", rx) && !is_multiline("a\\\\nb", rx) && !is_multiline(r"a\s+b", rx));
        assert!(!plain("foo").multiline() && plain("foo\nbar").multiline());
    }

    #[test]
    fn block_search_lf_and_crlf() {
        let q = "fn a() {\n    b();\n}";
        let lf = "x\n  fn a() {\n    b();\n}\nfn a() {\n    b();\n}";
        let crlf = lf.replace('\n', "\r\n");
        let want = vec![(1, 2, 3, 1), (4, 0, 6, 1)];
        assert_eq!(blocks(q, Opts::default(), lf), want);
        assert_eq!(blocks(q, Opts::default(), &crlf), want, "\\r\\n nel file vale \\n");
        // Query incollata con \r\n: uguale.
        assert_eq!(blocks(&q.replace('\n', "\r\n"), Opts::default(), &crlf), want);
        // Rientro diverso: niente.
        assert!(blocks("fn a() {\nb();", Opts::default(), lf).is_empty());
    }

    #[test]
    fn block_search_case_and_whole_word() {
        let text = "Foo bar\nBAZ qux\nfoo bar\nbaz";
        assert_eq!(blocks("foo bar\nbaz", Opts::default(), text), vec![(0, 0, 1, 3), (2, 0, 3, 3)]);
        let cs = Opts { case_sensitive: true, ..Opts::default() };
        assert_eq!(blocks("foo bar\nbaz", cs, text), vec![(2, 0, 3, 3)]);
        let ww = Opts { whole_word: true, ..Opts::default() };
        assert_eq!(blocks("bar\nba", ww, text), Vec::<(u32, u32, u32, u32)>::new(), "«ba» non è una parola intera");
        assert_eq!(blocks("bar\nbaz", ww, text), vec![(0, 4, 1, 3), (2, 4, 3, 3)]);
        assert_eq!(blocks("ar\nbaz", ww, text), Vec::<(u32, u32, u32, u32)>::new());
    }

    #[test]
    fn block_search_regex_with_newline() {
        let rx = Opts { regex: true, ..Opts::default() };
        let text = "let a = 1;\r\nlet b = 2;\r\nlet c = 3;";
        assert_eq!(blocks(r"a = \d;\nlet b", rx, text), vec![(0, 4, 1, 5)]);
        // `^`/`$` sono inizio e fine riga anche sul testo intero.
        assert_eq!(blocks(r"2;$\n^let", rx, text), vec![(1, 8, 2, 3)]);
        // `.` non attraversa gli a capo.
        assert!(blocks(r"1.let", rx, text).is_empty());
    }

    #[test]
    fn pathological_regex_is_linear() {
        let o = Opts { regex: true, ..Opts::default() };
        let text = "a".repeat(5000);
        assert!(s("(a*)*b", o).find_in(&text, 100).is_empty());
    }
}
