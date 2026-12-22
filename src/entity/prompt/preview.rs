//! Anteprima del codice nella scheda del Prompt Cleaner (#197): dove porta il collegamento al file
//! ([`CodeSpot`]), quali righe mostrare attorno all'occorrenza ([`extract`]) e cosa selezionare
//! aprendo il file ([`selection`]). La lettura del file sta in `control/app/prompt_preview_glue.rs`.

use crate::entity::text::syntax::{self, Lang, State};

/// Righe mostrate prima e dopo l'occorrenza.
pub const CONTEXT: usize = 3;
/// Righe di un'anteprima piena.
pub const LINES: usize = 2 * CONTEXT + 1;
/// Caratteri al massimo per riga: oltre, la scheda non li mostrerebbe comunque.
const MAX_COLS: usize = 200;
/// Oltre questa dimensione il file non si legge: solo il nome.
pub const MAX_BYTES: u64 = 1024 * 1024;

/// Punto di un file citato: viaggia a parte dal testo mostrato, che può essere oscurato (#154).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct CodeSpot {
    /// Percorso relativo alla radice del workspace con `/` (o assoluto).
    pub path: String,
    /// Riga 0-based; `None` per un file citato senza riga.
    pub line: Option<u32>,
    /// Colonna in byte 0-based.
    pub col: u32,
    /// Nome da selezionare aprendo il file; vuoto se non ce n'è.
    pub name: String,
}

/// Righe di un'anteprima.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CodeLines {
    pub lang: Lang,
    /// Stato dell'evidenziatore all'inizio della prima riga.
    pub state: State,
    pub lines: Vec<String>,
    /// Indice in `lines` della riga dell'occorrenza.
    pub hit: Option<usize>,
}

impl CodeLines {
    /// Passa le righe, unite, a `obscure` (un valore può stare a cavallo di più righe) e le
    /// accorcia: l'accorciamento viene dopo, per non lasciare mezzo segreto.
    pub fn mask(&mut self, obscure: &dyn Fn(&str) -> String) {
        let joined = obscure(&self.lines.join("\n"));
        self.lines = joined.split('\n').map(|l| l.chars().take(MAX_COLS).collect()).collect();
        self.hit = self.hit.filter(|h| *h < self.lines.len());
    }
}

/// Le righe attorno alla riga `line` (0-based) di `text`; senza riga le prime. Con una riga oltre
/// la fine (file cambiato dopo l'indice) le ultime disponibili, senza evidenza. `None` se il testo
/// è vuoto.
pub fn extract(lang: Lang, text: &str, line: Option<u32>) -> Option<CodeLines> {
    let all: Vec<&str> = text.lines().collect();
    if all.is_empty() {
        return None;
    }
    let want = line.map(|l| l as usize);
    let (first, hit) = match want {
        None => (0, None),
        Some(l) if l >= all.len() => (all.len().saturating_sub(LINES), None),
        Some(l) => {
            let first = l.saturating_sub(CONTEXT);
            (first, Some(l - first))
        }
    };
    let end = match hit {
        Some(h) => (first + h + CONTEXT + 1).min(all.len()),
        None => (first + LINES).min(all.len()),
    };
    let state = all[..first].iter().fold(State::default(), |st, l| syntax::highlight(lang, l, st).1);
    Some(CodeLines { lang, state, lines: all[first..end].iter().map(|l| l.to_string()).collect(), hit })
}

/// Byte da selezionare nella riga `line`: `name` alla colonna `col`, o dove si trova ora, o il
/// solo punto `col`.
pub fn selection(line: &str, col: u32, name: &str) -> (usize, usize) {
    let col = col as usize;
    if name.is_empty() {
        return (col, col);
    }
    let here = line.get(col..).is_some_and(|rest| rest.starts_with(name));
    match here.then_some(col).or_else(|| line.find(name)) {
        Some(at) => (at, at + name.len()),
        None => (col, col),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file() -> String {
        (0..20).map(|i| format!("riga {i}\r\n")).collect()
    }

    fn lines(line: Option<u32>) -> (Vec<String>, Option<usize>) {
        let c = extract(Lang::Plain, &file(), line).unwrap();
        (c.lines, c.hit)
    }

    #[test]
    fn lines_at_the_start_middle_and_end() {
        let (l, hit) = lines(Some(0));
        assert_eq!((l.len(), l[0].as_str(), hit), (4, "riga 0", Some(0)));
        let (l, hit) = lines(Some(10));
        assert_eq!((l.len(), l[0].as_str(), hit), (LINES, "riga 7", Some(3)));
        let (l, hit) = lines(Some(19));
        assert_eq!((l.len(), l[0].as_str(), hit), (4, "riga 16", Some(3)));
        let (l, hit) = lines(None);
        assert_eq!((l.len(), l[0].as_str(), hit), (LINES, "riga 0", None));
    }

    #[test]
    fn line_past_the_end_shows_what_is_left() {
        let (l, hit) = lines(Some(500));
        assert_eq!((l.len(), l.last().unwrap().as_str(), hit), (LINES, "riga 19", None));
        let c = extract(Lang::Plain, "una", Some(u32::MAX)).unwrap();
        assert_eq!((c.lines, c.hit), (vec!["una".to_string()], None));
    }

    #[test]
    fn empty_file_has_no_preview() {
        assert!(extract(Lang::Rust, "", Some(0)).is_none());
        assert!(extract(Lang::Rust, "", None).is_none());
    }

    #[test]
    fn highlight_state_reaches_the_first_line() {
        let text = "/*\n a\n b\n c\n d\n e\n*/\n";
        let c = extract(Lang::Rust, text, Some(5)).unwrap();
        assert_eq!(c.lines[0], " b");
        assert_ne!(c.state, State::Normal);
    }

    #[test]
    fn masked_and_cut_lines() {
        let mut c = extract(Lang::Plain, &format!("a segreto\n{}", "x".repeat(500)), None).unwrap();
        c.mask(&|s| s.replace("segreto", "***"));
        assert_eq!(c.lines[0], "a ***");
        assert_eq!(c.lines[1].len(), MAX_COLS);
    }

    #[test]
    fn selection_follows_the_name() {
        assert_eq!(selection("fn parse_status() {", 3, "parse_status"), (3, 15));
        assert_eq!(selection("pub fn parse_status() {", 3, "parse_status"), (7, 19));
        assert_eq!(selection("altro", 3, "parse_status"), (3, 3));
        assert_eq!(selection("è", 1, "x"), (1, 1));
        assert_eq!(selection("abc", 2, ""), (2, 2));
    }
}
