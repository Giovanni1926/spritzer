//! Estrazione di definizioni (`DEF` + `SymbolKind`) e usi nel codice (`CODE`) sopra il lexer di
//! `entity::text::syntax` (piano §5.C.1): commenti, stringhe e numeri non producono token; un
//! identificatore dopo una parola chiave dichiarativa del linguaggio è una definizione, gli altri
//! identificatori non-keyword sono usi.
//!
//! Ondata 1, agente 1b.

use super::{CTX_CODE, CTX_DEF, SymbolKind};
use crate::entity::text::syntax::{Lang, State};

/// Identificatore trovato nel testo.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Token {
    /// Nome com'è scritto (non case-folded).
    pub name: String,
    /// Riga 0-based.
    pub line: u32,
    /// Byte di inizio nella riga.
    pub col: u32,
    /// `CTX_DEF` o `CTX_CODE`.
    pub ctx: u8,
    /// Tipo, solo per le definizioni.
    pub kind: Option<SymbolKind>,
}

/// Tutti i token di un testo intero (righe separate da `\n`, `\r\n` tollerato).
pub fn extract(lang: Lang, text: &str) -> Vec<Token> {
    let _ = (lang, text, CTX_CODE, CTX_DEF);
    Vec::new()
}

/// Identificatore di codice sotto il byte `col` di una riga, con lo stato del lexer a inizio
/// riga (quello che l'editor ha già per l'evidenziazione). `None` in commenti, stringhe,
/// numeri, parole chiave o fuori da un identificatore. Restituisce `(inizio, fine)` in byte.
pub fn ident_at(lang: Lang, line: &str, state: State, col: usize) -> Option<(usize, usize)> {
    let _ = (lang, line, state, col);
    None
}

/// Il linguaggio ha regole di definizione (gli altri file vanno solo nei trigrammi).
pub fn has_symbols(lang: Lang) -> bool {
    !matches!(lang, Lang::Plain | Lang::Markdown | Lang::Json | Lang::Yaml | Lang::Toml | Lang::Css | Lang::Html | Lang::Http | Lang::Batch)
}
