//! Formattazione del testo dell'editor (`Ctrl+Shift+L`): funzioni pure da testo a testo, senza
//! programmi esterni. Un formattatore per formato (`json`, `sql`, `xml`, `css`, `http`,
//! `markdown`, `simple` per TOML e YAML); i linguaggi di programmazione non si toccano (senza un
//! parser si romperebbe il codice) e danno [`FormatError::Unsupported`].
//!
//! Garanzie, verificate dai test: le fine riga entrano e escono come `\n`; la presenza dell'a capo
//! finale si conserva; nessun panic su testo troncato o strano; tempo lineare (i formattatori
//! lavorano a token con pile esplicite, senza ricorsione); formattare due volte dà lo stesso
//! testo. Per JSON, SQL, XML/HTML e CSS la sequenza dei token significativi dopo la formattazione
//! è confrontata con quella di prima (a parte le maiuscole delle parole chiave SQL): se differisce
//! non si restituisce nulla e il testo non cambia.

mod css;
mod http;
mod json;
mod markdown;
mod simple;
mod sql;
mod xml;

use super::syntax::Lang;
use crate::entity::i18n::{fill, tr};

/// Opzioni di formattazione.
#[derive(Clone, Debug, Default)]
pub struct Options {
    /// Rientra con i tab (file che li usano) invece che con gli spazi.
    pub tabs: bool,
}

impl Options {
    /// Rientro di un livello: `spaces` spazi, o un tab.
    pub(crate) fn unit(&self, spaces: usize) -> String {
        if self.tabs { "\t".into() } else { " ".repeat(spaces) }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FormatError {
    /// Per questo formato non c'è un formattatore.
    Unsupported,
    /// Il testo non è valido (o il risultato non avrebbe gli stessi token): riga e colonna (da 1,
    /// colonna in caratteri) e motivo, già nella lingua dell'interfaccia.
    Invalid { line: usize, col: usize, reason: String },
}

impl FormatError {
    /// Messaggio breve per la barra di stato.
    pub fn message(&self) -> String {
        match self {
            FormatError::Unsupported => tr("Nessun formattatore per questo tipo di file").to_string(),
            FormatError::Invalid { line, col, reason } => fill("Formattazione non riuscita (riga {}, colonna {}): {}", &[&line.to_string(), &col.to_string(), reason]),
        }
    }

    /// Lo stesso errore con la riga spostata (per un frammento che parte dalla riga `lines` + 1).
    pub fn shifted(self, lines: usize) -> FormatError {
        match self {
            FormatError::Invalid { line, col, reason } => FormatError::Invalid { line: line + lines, col, reason },
            e => e,
        }
    }
}

/// Errore alla posizione `at` (byte) di `text`.
pub(crate) fn invalid(text: &str, at: usize, reason: String) -> FormatError {
    let mut at = at.min(text.len());
    while !text.is_char_boundary(at) {
        at -= 1;
    }
    let head = &text[..at];
    let line = head.matches('\n').count() + 1;
    let col = head.rsplit('\n').next().map_or(0, |l| l.chars().count()) + 1;
    FormatError::Invalid { line, col, reason }
}

/// Errore senza posizione precisa (verifica finale fallita): riga 1, colonna 1.
pub(crate) fn changed(text: &str) -> FormatError {
    invalid(text, 0, tr("il risultato avrebbe cambiato il contenuto").to_string())
}

/// Formati per cui esiste un formattatore.
pub fn supported(lang: Lang) -> bool {
    matches!(lang, Lang::Json | Lang::Sql | Lang::Html | Lang::Css | Lang::Http | Lang::Markdown | Lang::Toml | Lang::Yaml)
}

/// Formatta `text` (fine riga qualsiasi) secondo `lang`. Il risultato ha fine riga `\n`; ha l'a
/// capo finale solo se ce l'aveva il testo.
pub fn format(text: &str, lang: Lang, opts: &Options) -> Result<String, FormatError> {
    if !supported(lang) {
        return Err(FormatError::Unsupported);
    }
    let lf = text.replace("\r\n", "\n").replace('\r', "\n");
    let ends_nl = lf.ends_with('\n');
    let core = lf.trim_end();
    if core.is_empty() {
        return Ok(lf);
    }
    let mut out = match lang {
        Lang::Json => json::format(core, opts)?,
        Lang::Sql => sql::format(core, opts)?,
        Lang::Html => xml::format(core, opts)?,
        Lang::Css => css::format(core, opts)?,
        Lang::Http => http::format(core, opts)?,
        Lang::Markdown => markdown::format(core),
        Lang::Toml => simple::toml(core)?,
        Lang::Yaml => simple::yaml(core)?,
        _ => return Err(FormatError::Unsupported),
    };
    let end = out.trim_end().len();
    out.truncate(end);
    if ends_nl {
        out.push('\n');
    }
    Ok(out)
}

/// Rientra di `base` tutte le righe non vuote di `text` dopo la prima (o tutte, con `first`).
pub fn indent_lines(text: &str, base: &str, first: bool) -> String {
    if base.is_empty() {
        return text.to_string();
    }
    let mut out = String::with_capacity(text.len() + base.len() * 8);
    for (i, l) in text.split('\n').enumerate() {
        if i > 0 {
            out.push('\n');
        }
        if !l.is_empty() && (i > 0 || first) {
            out.push_str(base);
        }
        out.push_str(l);
    }
    out
}

/// Taglia da `text` i caratteri bianchi a fine riga, tranne dove la riga continua dentro un
/// token che attraversa l'a capo (`protected`: intervalli di byte ordinati e disgiunti).
pub(crate) fn trim_lines(text: &str, protected: &[std::ops::Range<usize>]) -> String {
    let mut out = String::with_capacity(text.len());
    let mut p = 0;
    let mut start = 0;
    for line in text.split_inclusive('\n') {
        let end = start + line.len();
        let nl = line.ends_with('\n');
        let body_end = end - nl as usize;
        while p < protected.len() && protected[p].end <= body_end {
            p += 1;
        }
        // L'a capo (byte `body_end`) è dentro un token protetto?
        let inside = nl && p < protected.len() && protected[p].start <= body_end && body_end < protected[p].end;
        let body = &text[start..body_end];
        out.push_str(if inside { body } else { body.trim_end() });
        if nl {
            out.push('\n');
        }
        start = end;
    }
    out
}

#[cfg(test)]
mod tests;
