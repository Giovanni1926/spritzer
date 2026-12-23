//! Indice di ricerca del workspace: Cerca file (doppio `Shift`), Cerca nei file e `Ctrl+Click`
//! su definizioni e usage. Piano completo in `docs/studi/PIANO-RICERCA-E-INDICE.md`.
//!
//! Qui solo il dominio puro (niente file system, niente thread): tipi condivisi, codifiche
//! compresse, formato `.spx` su `Read + Seek`, estrazione di simboli e trigrammi, scelta dei file
//! candidati, politica del ciclo di vita degli indici per workspace, matcher fuzzy e doppio Shift.
//! Il motore che lavora sul disco e sui thread è `crate::boundary::system::index`.
//!
//! Contratto fra le ondate del piano: i tipi di questo file e le firme `pub` dei sotto-moduli
//! sono usati da più parti; si possono **aggiungere** funzioni, ma cambiare una firma esistente
//! va concordato (e riportato nel piano).

pub mod codec;
pub mod double_shift;
pub mod facts;
pub mod files;
pub mod fuzzy;
pub mod lifecycle;
pub mod list_change;
pub mod plan;
pub mod spx;
pub mod symbols;
pub mod trigram;

use crate::entity::text::syntax::Lang;
use std::path::PathBuf;
use std::sync::Arc;

pub use crate::entity::text::search::Opts as SearchOpts;
pub use files::{FileList, FileRef};
pub use list_change::{ListChange, ListTracker, OnDisk};

/// Posizione di un file nella `FileTable` dell'indice (ordinata per percorso relativo).
pub type FileId = u32;

/// Versione del formato `.spx`: cambia se cambiano schema, codifiche o regole del lexer usate
/// per l'estrazione (un indice di un'altra versione si ricostruisce da zero). Versione 2:
/// aggiunta la sezione con la riga di `#[cfg(test)]` per file (#168).
pub const FORMAT_VERSION: u16 = 2;

/// File per bucket dei trigrammi = `1 << BUCKET_SHIFT` (8).
pub const BUCKET_SHIFT: u8 = 3;

/// Bit di contesto di un identificatore in un file (`IdIndex`): è definito lì.
pub const CTX_DEF: u8 = 0b01;
/// Bit di contesto: è usato nel codice (fuori da commenti e stringhe).
pub const CTX_CODE: u8 = 0b10;

/// Oltre questa dimensione un file non si indicizza né si cerca (byte).
pub const MAX_FILE_BYTES: u64 = 4 * 1024 * 1024;

/// Tipo di una definizione.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum SymbolKind {
    Fn,
    Method,
    Struct,
    Enum,
    Trait,
    Interface,
    Class,
    Type,
    Const,
    Static,
    Var,
    Module,
    Macro,
    /// Oggetto SQL (`CREATE TABLE|VIEW|FUNCTION|PROCEDURE|...`).
    Sql,
    Other,
}

impl SymbolKind {
    const ALL: [SymbolKind; 15] = [
        SymbolKind::Fn,
        SymbolKind::Method,
        SymbolKind::Struct,
        SymbolKind::Enum,
        SymbolKind::Trait,
        SymbolKind::Interface,
        SymbolKind::Class,
        SymbolKind::Type,
        SymbolKind::Const,
        SymbolKind::Static,
        SymbolKind::Var,
        SymbolKind::Module,
        SymbolKind::Macro,
        SymbolKind::Sql,
        SymbolKind::Other,
    ];

    /// Byte salvato nel `.spx`.
    pub fn to_u8(self) -> u8 {
        Self::ALL.iter().position(|k| *k == self).unwrap_or(Self::ALL.len() - 1) as u8
    }

    /// Dal byte del `.spx`; valori sconosciuti = `Other`.
    pub fn from_u8(b: u8) -> SymbolKind {
        Self::ALL.get(b as usize).copied().unwrap_or(SymbolKind::Other)
    }
}

/// Lingua salvata nel `.spx` come byte (`Lang` non ha una rappresentazione stabile da sola).
pub fn lang_to_u8(l: Lang) -> u8 {
    LANGS.iter().position(|x| *x == l).unwrap_or(0) as u8
}

/// Inverso di [`lang_to_u8`]; valori sconosciuti = `Plain`.
pub fn lang_from_u8(b: u8) -> Lang {
    LANGS.get(b as usize).copied().unwrap_or(Lang::Plain)
}

const LANGS: [Lang; 21] = [
    Lang::Plain,
    Lang::Rust,
    Lang::Toml,
    Lang::Json,
    Lang::Markdown,
    Lang::Python,
    Lang::Js,
    Lang::C,
    Lang::CSharp,
    Lang::Go,
    Lang::Java,
    Lang::PowerShell,
    Lang::Yaml,
    Lang::Html,
    Lang::Css,
    Lang::Shell,
    Lang::Batch,
    Lang::Http,
    Lang::Sql,
    // Posti liberi per linguaggi futuri: restano Plain finché non servono.
    Lang::Plain,
    Lang::Plain,
];

/// Voce della `FileTable`: un file indicizzato del workspace.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileEntry {
    /// Percorso relativo alla cartella del workspace, separatore `/`.
    pub path: String,
    /// Ultima modifica, secondi Unix.
    pub mtime: i64,
    pub size: u64,
    pub lang: Lang,
}

/// Definizione trovata in un file (posizioni 0-based; `col` in byte nella riga).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Def {
    pub name: String,
    pub kind: SymbolKind,
    pub line: u32,
    pub col: u32,
}

/// Definizione nell'indice: in quale file e dove.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DefLoc {
    pub file: FileId,
    pub line: u32,
    pub col: u32,
    pub kind: SymbolKind,
}

/// Tutto ciò che l'indice sa di un file, estratto da `facts::extract` (usato dalla costruzione
/// iniziale e dal `DirtyOverlay`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FileFacts {
    pub defs: Vec<Def>,
    /// Identificatori **case-folded** (minuscole) con i bit `CTX_*` uniti per file, ordinati e
    /// senza doppioni.
    pub ids: Vec<(String, u8)>,
    /// Trigrammi ASCII case-folded come `u24` (`b0 << 16 | b1 << 8 | b2`), ordinati, senza doppioni.
    pub trigrams: Vec<u32>,
    /// Riga 0-based del primo `#[cfg(test)]` del file, se c'è (#168).
    pub cfg_test: Option<u32>,
}

/// Documento aperto con modifiche non salvate, o mai salvato (console momentanee): si cerca in
/// memoria al posto del file su disco (piano §4-bis).
#[derive(Clone, Debug)]
pub struct UnsavedDoc {
    /// Percorso assoluto del file, o percorso virtuale della console (dentro la cartella del
    /// workspace, inesistente sul disco).
    pub path: PathBuf,
    /// Titolo da mostrare per i documenti senza file («Console SQL 1»); vuoto per i file.
    pub title: String,
    pub lang: Lang,
    pub text: Arc<str>,
}

/// Da dove viene un risultato.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Origin {
    /// File su disco del workspace (percorso relativo, `/`).
    Disk(String),
    /// Documento non salvato (percorso assoluto o virtuale, come in [`UnsavedDoc::path`]).
    Unsaved(PathBuf),
}

/// Occorrenza trovata da Cerca nei file o dagli usage del `Ctrl+Click`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hit {
    pub origin: Origin,
    /// Riga 0-based.
    pub line: u32,
    /// Byte di inizio e fine dell'occorrenza nella riga.
    pub start: u32,
    pub end: u32,
    /// Testo della riga (accorciato a ~400 byte attorno all'occorrenza).
    pub line_text: String,
    /// Inizio di `line_text` nella riga originale, in byte (0 se non accorciata).
    pub line_offset: u32,
    /// Occorrenza su più righe (ricerca di uno snippet): riga e byte di fine del blocco. In quel
    /// caso `end` è la fine della prima riga (quella mostrata in `line_text`).
    pub block_end: Option<(u32, u32)>,
}

/// Stato dell'indice di un workspace (piano §4-ter / §4-quater). Tutto ciò che non è `Ready` o
/// `Updating` è *dumb mode*: le funzioni ripiegano sulla scansione diretta.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum IndexState {
    /// Nessun indice caricato né in costruzione.
    #[default]
    Absent,
    /// Elenco dei file in arrivo (`found` finora).
    Discovering { found: u32 },
    /// Costruzione di simboli e trigrammi.
    Building { done: u32, total: u32 },
    /// Indice pronto e aggiornato.
    Ready,
    /// Indice usabile, con `pending` file cambiati da ricalcolare (trattati come candidati sempre).
    Updating { pending: u32 },
    /// Errore (disco pieno, permessi): le ricerche continuano in scansione diretta.
    Error(String),
}

impl IndexState {
    /// L'indice non è usabile per filtrare i candidati.
    pub fn is_dumb(&self) -> bool {
        !matches!(self, IndexState::Ready | IndexState::Updating { .. })
    }

    /// Lavoro in background in corso (per l'indicatore della barra di stato).
    pub fn busy(&self) -> bool {
        matches!(self, IndexState::Discovering { .. } | IndexState::Building { .. } | IndexState::Updating { .. })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kind_and_lang_roundtrip() {
        for k in SymbolKind::ALL {
            assert_eq!(SymbolKind::from_u8(k.to_u8()), k);
        }
        for l in [Lang::Plain, Lang::Rust, Lang::Sql, Lang::PowerShell, Lang::Http] {
            assert_eq!(lang_from_u8(lang_to_u8(l)), l);
        }
        assert_eq!(lang_from_u8(250), Lang::Plain);
    }

    #[test]
    fn dumb_states() {
        assert!(IndexState::Absent.is_dumb());
        assert!(IndexState::Building { done: 1, total: 2 }.is_dumb());
        assert!(!IndexState::Ready.is_dumb());
        assert!(!IndexState::Updating { pending: 3 }.is_dumb());
    }
}
