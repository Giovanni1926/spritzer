//! Variabili dinamiche del prompt: `{{file}}`, `{{selection}}`, `{{branch}}`, `{{cwd}}` e
//! `{{date}}`.
//!
//! Nella finestra del prompt le variabili restano evidenziate nella sezione «Prima» (con
//! l'elenco dei valori risolti) e si espandono nel «Dopo»: la risoluzione è pura, riceve il testo
//! e i valori già risolti dal chiamante in [`Context`] (documento attivo, selezione dell'editor,
//! branch e cartella della destinazione, data di oggi).
//!
//! - Una variabile sconosciuta o una variabile nota senza valore non si espande: il testo resta
//!   invariato e si produce una [`Note`] con l'intervallo di byte nel testo originale.
//! - Dentro i blocchi di codice recintati (``` o ~~~) e il codice in linea (`…`) non si espande
//!   nulla e non compaiono occorrenze.
//! - Gli intervalli sono estremi a metà esclusi, in byte del testo passato.

use crate::entity::i18n::Lang;
use std::ops::Range;

/// Variabile nota del prompt.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Variable {
    /// Documento attivo nell'editor.
    File,
    /// Testo selezionato nell'editor.
    Selection,
    /// Branch git della destinazione.
    Branch,
    /// Cartella della destinazione.
    Cwd,
    /// Data di oggi.
    Date,
}

impl Variable {
    /// Tutte le variabili, nell'ordine in cui si mostrano nell'elenco.
    pub const ALL: [Variable; 5] = [
        Variable::File,
        Variable::Selection,
        Variable::Branch,
        Variable::Cwd,
        Variable::Date,
    ];

    /// Nome scritto fra le doppie graffe.
    pub const fn name(self) -> &'static str {
        match self {
            Variable::File => "file",
            Variable::Selection => "selection",
            Variable::Branch => "branch",
            Variable::Cwd => "cwd",
            Variable::Date => "date",
        }
    }

    /// Variabile dal nome esatto (sensibile alle maiuscole).
    pub fn from_name(name: &str) -> Option<Variable> {
        Variable::ALL.into_iter().find(|v| v.name() == name)
    }

    /// Token come appare nel testo: `{{file}}`.
    pub fn token(self) -> String {
        token(self.name())
    }
}

/// Token `{{nome}}` come appare nel testo.
pub fn token(name: &str) -> String {
    let mut s = String::with_capacity(name.len() + 4);
    s.push_str("{{");
    s.push_str(name);
    s.push_str("}}");
    s
}

/// Valori con cui risolvere le variabili. Un campo `None` o vuoto significa «senza valore».
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Context {
    pub file: Option<String>,
    pub selection: Option<String>,
    pub branch: Option<String>,
    pub cwd: Option<String>,
    pub date: Option<String>,
}

impl Context {
    pub fn new() -> Self {
        Self::default()
    }

    /// Imposta il valore di una variabile (catena).
    pub fn with(mut self, var: Variable, value: impl Into<String>) -> Self {
        self.set(var, value);
        self
    }

    /// Imposta il valore di una variabile.
    pub fn set(&mut self, var: Variable, value: impl Into<String>) {
        let value = value.into();
        match var {
            Variable::File => self.file = Some(value),
            Variable::Selection => self.selection = Some(value),
            Variable::Branch => self.branch = Some(value),
            Variable::Cwd => self.cwd = Some(value),
            Variable::Date => self.date = Some(value),
        }
    }

    /// Valore grezzo della variabile, se impostato e non vuoto.
    pub fn value(&self, var: Variable) -> Option<&str> {
        let raw = match var {
            Variable::File => self.file.as_deref(),
            Variable::Selection => self.selection.as_deref(),
            Variable::Branch => self.branch.as_deref(),
            Variable::Cwd => self.cwd.as_deref(),
            Variable::Date => self.date.as_deref(),
        }?;
        (!raw.trim().is_empty()).then_some(raw)
    }
}

/// Occorrenza di una variabile nel testo, fuori dal codice, con il valore risolto.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Resolved {
    /// Inizio del token `{{…}}` (byte).
    pub start: usize,
    /// Fine del token, dopo `}}` (byte).
    pub end: usize,
    /// Nome fra le doppie graffe (es. `file`, `pippo`).
    pub name: String,
    /// Variabile nota; `None` se sconosciuta.
    pub kind: Option<Variable>,
    /// Valore con cui si espande; `None` se sconosciuta o senza valore.
    pub value: Option<String>,
}

impl Resolved {
    /// Vero se la variabile si espande con un valore.
    pub fn is_resolved(&self) -> bool {
        self.value.is_some()
    }
}

/// Motivo di una nota su una variabile che resta invariata.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NoteKind {
    /// Nome non riconosciuto.
    Unknown(String),
    /// Variabile nota, ma senza valore nel contesto.
    Missing(Variable),
}

impl NoteKind {
    /// Messaggio per l'utente nella lingua scelta.
    pub fn message(&self, lang: Lang) -> String {
        match self {
            NoteKind::Unknown(name) => {
                let tok = token(name);
                match lang {
                    Lang::It => format!("variabile sconosciuta {tok}: resta invariata"),
                    Lang::En => format!("unknown variable {tok}: left unchanged"),
                }
            }
            NoteKind::Missing(var) => {
                let tok = var.token();
                match lang {
                    Lang::It => format!("{tok} senza valore: resta invariata"),
                    Lang::En => format!("{tok} has no value: left unchanged"),
                }
            }
        }
    }
}

/// Nota su una variabile non espansa; gli intervalli si riferiscono al testo originale.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Note {
    pub start: usize,
    pub end: usize,
    pub kind: NoteKind,
}

/// Testo espanso («Dopo») e note delle variabili rimaste invariate.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Expansion {
    pub text: String,
    pub notes: Vec<Note>,
}

/// Risolve le variabili nel testo senza espanderlo: tutte le occorrenze fuori dal codice, con il
/// valore trovato (per l'elenco e l'evidenziazione nella sezione «Prima»).
pub fn resolve(text: &str, ctx: &Context) -> Vec<Resolved> {
    scan(text)
        .into_iter()
        .map(|occ| {
            let kind = Variable::from_name(&occ.name);
            let value = kind.and_then(|v| ctx.value(v)).map(str::to_string);
            Resolved {
                start: occ.start,
                end: occ.end,
                name: occ.name,
                kind,
                value,
            }
        })
        .collect()
}

/// Come [`resolve`], senza le occorrenze che toccano i tratti `skip` (materiale incollato: un
/// template Jinja o Vue resta com'è). I tratti sono anche invisibili al riconoscimento del codice,
/// così un backtick spaiato in un log non nasconde le variabili scritte a mano.
pub fn resolve_outside(text: &str, ctx: &Context, skip: &[Range<usize>]) -> Vec<Resolved> {
    let mut bytes = text.as_bytes().to_vec();
    for range in skip {
        let end = range.end.min(bytes.len());
        for b in &mut bytes[range.start.min(end)..end] {
            if *b != b'\n' && *b != b'\r' {
                *b = b'.';
            }
        }
    }
    // Un tratto a metà di un carattere lascerebbe byte non validi: in quel caso niente maschera.
    match String::from_utf8(bytes) {
        Ok(visible) => resolve(&visible, ctx),
        Err(_) => resolve(text, ctx),
    }
}

/// Testo con i valori al posto delle variabili e gli intervalli spostati di conseguenza.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Substitution {
    pub text: String,
    /// Tratti incollati, senza i valori inseriti (che valgono come scritti a mano).
    pub pasted: Vec<Range<usize>>,
    /// Tratti che non contengono variabili, uno per ciascuno di quelli ricevuti.
    pub fixed: Vec<Range<usize>>,
}

/// Sostituisce in un solo passaggio le variabili risolte di `items` (ordinate, di [`resolve`] sullo
/// stesso testo): un valore che contiene `{{…}}` non si espande di nuovo.
pub fn substitute(text: &str, items: &[Resolved], pasted: &[Range<usize>], fixed: &[Range<usize>]) -> Substitution {
    let done: Vec<(&Resolved, &str)> = items.iter().filter_map(|i| Some((i, i.value.as_deref()?))).collect();
    let mut out = String::with_capacity(text.len());
    let mut last = 0;
    for (item, value) in &done {
        out.push_str(&text[last..item.start]);
        out.push_str(value);
        last = item.end;
    }
    out.push_str(&text[last..]);
    // Posizione nel testo nuovo di `at`, che non cade dentro una variabile sostituita.
    let shift = |at: usize| {
        done.iter()
            .take_while(|(i, _)| i.end <= at)
            .fold(at, |p, (i, value)| p + value.len() - (i.end - i.start))
    };
    let mut kept = Vec::new();
    for range in pasted {
        let mut from = range.start;
        for (item, _) in done.iter().filter(|(i, _)| i.start < range.end && range.start < i.end) {
            if from < item.start {
                kept.push(shift(from)..shift(item.start));
            }
            from = item.end;
        }
        if from < range.end {
            kept.push(shift(from)..shift(range.end));
        }
    }
    let fixed = fixed.iter().map(|r| shift(r.start)..shift(r.end)).collect();
    Substitution { text: out, pasted: kept, fixed }
}

/// Espande le variabili fuori dal codice. Una variabile sconosciuta o senza valore resta com'è
/// nel testo e produce una [`Note`].
pub fn expand(text: &str, ctx: &Context) -> Expansion {
    let resolved = resolve(text, ctx);
    let mut out = String::with_capacity(text.len());
    let mut notes = Vec::new();
    let mut last = 0;
    for item in &resolved {
        out.push_str(&text[last..item.start]);
        match (&item.kind, &item.value) {
            (Some(_), Some(value)) => out.push_str(value),
            (Some(var), None) => {
                out.push_str(&text[item.start..item.end]);
                notes.push(Note {
                    start: item.start,
                    end: item.end,
                    kind: NoteKind::Missing(*var),
                });
            }
            (None, _) => {
                out.push_str(&text[item.start..item.end]);
                notes.push(Note {
                    start: item.start,
                    end: item.end,
                    kind: NoteKind::Unknown(item.name.clone()),
                });
            }
        }
        last = item.end;
    }
    out.push_str(&text[last..]);
    Expansion { text: out, notes }
}

/// Occorrenza grezza durante la scansione.
struct Raw {
    start: usize,
    end: usize,
    name: String,
}

/// Trova le occorrenze di variabili fuori dal codice, in ordine di posizione.
fn scan(text: &str) -> Vec<Raw> {
    let code = code_ranges(text);
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i + 1 < bytes.len() {
        if bytes[i] == b'{' && bytes[i + 1] == b'{' && !in_ranges(&code, i) {
            if let Some((end, name)) = parse_at(text, i + 2) {
                out.push(Raw {
                    start: i,
                    end,
                    name: name.to_string(),
                });
                i = end;
                continue;
            }
        }
        i += 1;
    }
    out
}

/// Interpreta `{{nome}}` a partire dal primo carattere del nome (`from`). `None` se non c'è una
/// chiusura `}}` prima di un a capo o se il nome non è un identificatore semplice.
fn parse_at(text: &str, from: usize) -> Option<(usize, &str)> {
    let rest = &text[from..];
    let mut close = None;
    for (idx, ch) in rest.char_indices() {
        if ch == '\n' || ch == '\r' || ch == '{' {
            return None;
        }
        if ch == '}' {
            if rest.as_bytes().get(idx + 1) == Some(&b'}') {
                close = Some(idx);
            }
            break;
        }
    }
    let close = close?;
    if close == 0 {
        return None;
    }
    let name = &rest[..close];
    let mut bytes = name.bytes();
    let first = bytes.next()?;
    if !(first.is_ascii_alphabetic() || first == b'_') {
        return None;
    }
    if !bytes.all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.')) {
        return None;
    }
    Some((from + close + 2, name))
}

fn in_ranges(ranges: &[(usize, usize)], at: usize) -> bool {
    let idx = ranges.partition_point(|&(_, end)| end <= at);
    ranges.get(idx).is_some_and(|&(start, end)| start <= at && at < end)
}

/// Intervalli (byte, estremi a metà esclusi) del codice: blocchi recintati e codice in linea.
fn code_ranges(text: &str) -> Vec<(usize, usize)> {
    let fenced = fenced_ranges(text);
    let mut out = fenced.clone();
    let mut pos = 0;
    for &(start, end) in &fenced {
        if pos < start {
            out.extend(inline_ranges(text, pos, start));
        }
        pos = end;
    }
    if pos < text.len() {
        out.extend(inline_ranges(text, pos, text.len()));
    }
    out.sort_unstable();
    out
}

/// Righe di un blocco di codice recintato (``` o ~~~), dalla riga di apertura alla sua fine.
fn fenced_ranges(text: &str) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut open: Option<(u8, usize, usize)> = None; // carattere, lunghezza, inizio
    let mut pos = 0;
    for line in text.split_inclusive('\n') {
        let start = pos;
        pos += line.len();
        let content = line.strip_suffix('\n').unwrap_or(line);
        let content = content.strip_suffix('\r').unwrap_or(content);
        match open {
            Some((marker, len, block_start)) => {
                if closes_fence(content, marker, len) {
                    out.push((block_start, pos));
                    open = None;
                }
            }
            None => {
                if let Some((marker, len)) = opens_fence(content) {
                    open = Some((marker, len, start));
                }
            }
        }
    }
    if let Some((_, _, block_start)) = open {
        out.push((block_start, text.len()));
    }
    out
}

fn opens_fence(line: &str) -> Option<(u8, usize)> {
    let indent = line.bytes().take_while(|&b| b == b' ').count();
    if indent > 3 {
        return None;
    }
    let rest = &line[indent..];
    let marker = *rest.as_bytes().first()?;
    if marker != b'`' && marker != b'~' {
        return None;
    }
    let len = rest.bytes().take_while(|&b| b == marker).count();
    if len < 3 {
        return None;
    }
    let info = &rest[len..];
    if marker == b'`' && info.contains('`') {
        return None;
    }
    Some((marker, len))
}

fn closes_fence(line: &str, marker: u8, len: usize) -> bool {
    let indent = line.bytes().take_while(|&b| b == b' ').count();
    if indent > 3 {
        return false;
    }
    let rest = &line[indent..];
    let run = rest.bytes().take_while(|&b| b == marker).count();
    run >= len && rest[run..].trim().is_empty()
}

/// Codice in linea fra backtick di pari lunghezza dentro un segmento fuori dai blocchi.
fn inline_ranges(text: &str, start: usize, end: usize) -> Vec<(usize, usize)> {
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    let mut i = start;
    while i < end {
        if bytes[i] != b'`' {
            i += 1;
            continue;
        }
        let open_len = bytes[i..end].iter().take_while(|&&b| b == b'`').count();
        let mut j = i + open_len;
        let mut found = None;
        while j < end {
            if bytes[j] != b'`' {
                j += 1;
                continue;
            }
            let run = bytes[j..end].iter().take_while(|&&b| b == b'`').count();
            if run == open_len {
                found = Some(j + run);
                break;
            }
            j += run;
        }
        match found {
            Some(close_end) => {
                out.push((i, close_end));
                i = close_end;
            }
            None => i += open_len,
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ctx() -> Context {
        Context::new()
            .with(Variable::File, "src/entity/prompt/variables.rs")
            .with(Variable::Selection, "fn esempio() {\n    println!(\"ciao\");\n}")
            .with(Variable::Branch, "feature/179-variabili")
            .with(Variable::Cwd, "C:\\repo")
            .with(Variable::Date, "2026-12-22")
    }

    #[test]
    fn names_and_tokens() {
        let names: Vec<&str> = Variable::ALL.iter().map(|v| v.name()).collect();
        assert_eq!(names, ["file", "selection", "branch", "cwd", "date"]);
        assert_eq!(Variable::from_name("selection"), Some(Variable::Selection));
        assert_eq!(Variable::from_name("Selection"), None);
        assert_eq!(Variable::Cwd.token(), "{{cwd}}");
        assert_eq!(token("pippo"), "{{pippo}}");
    }

    #[test]
    fn every_variable_is_expanded() {
        let text = "File {{file}}\nSel: {{selection}}\nBranch {{branch}} in {{cwd}} il {{date}}.";
        let ex = expand(text, &ctx());
        assert!(ex.notes.is_empty());
        assert_eq!(
            ex.text,
            "File src/entity/prompt/variables.rs\nSel: fn esempio() {\n    println!(\"ciao\");\n}\nBranch feature/179-variabili in C:\\repo il 2026-12-22."
        );
    }

    #[test]
    fn multiline_selection_is_kept_as_is() {
        let sel = "prima riga\nseconda riga\n\tterza";
        let c = Context::new().with(Variable::Selection, sel);
        let ex = expand("Ecco:\n{{selection}}\nFine", &c);
        assert_eq!(ex.text, format!("Ecco:\n{sel}\nFine"));
        assert!(ex.notes.is_empty());
    }

    #[test]
    fn missing_value_keeps_token_and_adds_note() {
        let c = Context::new().with(Variable::File, "a.rs");
        let text = "Guarda {{file}} e {{selection}}.";
        let ex = expand(text, &c);
        assert_eq!(
            ex.text, "Guarda a.rs e {{selection}}.",
            "la variabile senza valore resta invariata"
        );
        assert_eq!(ex.notes.len(), 1);
        assert_eq!(ex.notes[0].start, "Guarda {{file}} e ".len());
        assert_eq!(ex.notes[0].end, "Guarda {{file}} e {{selection}}".len());
        assert_eq!(ex.notes[0].kind, NoteKind::Missing(Variable::Selection));
        assert_eq!(
            ex.notes[0].kind.message(Lang::It),
            "{{selection}} senza valore: resta invariata"
        );
        assert_eq!(
            ex.notes[0].kind.message(Lang::En),
            "{{selection}} has no value: left unchanged"
        );
    }

    #[test]
    fn empty_or_blank_value_counts_as_missing() {
        let mut c = ctx();
        c.selection = Some(String::new());
        c.file = Some("   \t".into());
        let ex = expand("{{file}} e {{selection}}", &c);
        assert_eq!(ex.text, "{{file}} e {{selection}}");
        assert_eq!(ex.notes.len(), 2);
        assert_eq!(ex.notes[0].kind, NoteKind::Missing(Variable::File));
        assert_eq!(ex.notes[1].kind, NoteKind::Missing(Variable::Selection));
    }

    #[test]
    fn unknown_variable_keeps_token_and_adds_note() {
        let ex = expand("Ciao {{pippo}} e {{file}}!", &ctx());
        assert_eq!(ex.text, "Ciao {{pippo}} e src/entity/prompt/variables.rs!");
        assert_eq!(ex.notes.len(), 1);
        assert_eq!(ex.notes[0].start, 5);
        assert_eq!(ex.notes[0].end, 14);
        assert_eq!(ex.notes[0].kind, NoteKind::Unknown("pippo".into()));
        assert_eq!(
            ex.notes[0].kind.message(Lang::It),
            "variabile sconosciuta {{pippo}}: resta invariata"
        );
        assert_eq!(
            ex.notes[0].kind.message(Lang::En),
            "unknown variable {{pippo}}: left unchanged"
        );
    }

    #[test]
    fn resolve_lists_values_and_notes_candidates() {
        let c = Context::new().with(Variable::Cwd, "D:\\proj");
        let text = "{{cwd}} {{branch}} {{boh}} {{cwd}}";
        let got = resolve(text, &c);
        assert_eq!(got.len(), 4);
        assert_eq!(got[0].start, 0);
        assert_eq!(got[0].end, 7);
        assert_eq!(got[0].kind, Some(Variable::Cwd));
        assert_eq!(got[0].value.as_deref(), Some("D:\\proj"));
        assert!(got[0].is_resolved());
        assert_eq!(got[1].kind, Some(Variable::Branch));
        assert_eq!(got[1].value, None);
        assert!(!got[1].is_resolved());
        assert_eq!(got[2].kind, None);
        assert_eq!(got[2].name, "boh");
        assert_eq!(got[3].value.as_deref(), Some("D:\\proj"));
    }

    #[test]
    fn nothing_inside_fenced_code_blocks() {
        let text = "{{file}}\n```rust\nlet a = \"{{file}}\";\n```\n{{date}}";
        let ex = expand(text, &ctx());
        assert!(ex.notes.is_empty());
        assert_eq!(
            ex.text,
            "src/entity/prompt/variables.rs\n```rust\nlet a = \"{{file}}\";\n```\n2026-12-22"
        );
        let occ = resolve(text, &ctx());
        assert_eq!(occ.len(), 2);
        assert_eq!(occ[0].name, "file");
        assert_eq!(occ[1].name, "date");
    }

    #[test]
    fn tilde_fence_and_longer_closing_fence() {
        let text = "~~~\n{{file}}\n```\n{{file}}\n~~~~\n{{file}}";
        let got = resolve(text, &ctx());
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].start, text.rfind("{{file}}").unwrap());
        let ex = expand(text, &ctx());
        assert_eq!(
            ex.text,
            "~~~\n{{file}}\n```\n{{file}}\n~~~~\nsrc/entity/prompt/variables.rs"
        );
    }

    #[test]
    fn unclosed_fence_hides_everything_after() {
        let text = "{{cwd}} prima\n```\n{{file}}\n{{date}}";
        let ex = expand(text, &ctx());
        assert_eq!(ex.text, "C:\\repo prima\n```\n{{file}}\n{{date}}");
        assert!(ex.notes.is_empty());
    }

    #[test]
    fn indented_fence_with_info_string() {
        let text = "   ```text\n{{branch}}\n   ```\n{{branch}}";
        let ex = expand(text, &ctx());
        assert_eq!(
            ex.text,
            "   ```text\n{{branch}}\n   ```\nfeature/179-variabili"
        );
    }

    #[test]
    fn inline_code_is_not_expanded() {
        let text = "Scrivi `{{file}}` e ``{{date}}`` ma {{date}} sì.";
        let ex = expand(text, &ctx());
        assert_eq!(ex.text, "Scrivi `{{file}}` e ``{{date}}`` ma 2026-12-22 sì.");
        assert!(ex.notes.is_empty());
        // Backtick spaiati restano testo normale.
        let ex = expand("un ` solo e {{file}}", &ctx());
        assert_eq!(ex.text, "un ` solo e src/entity/prompt/variables.rs");
    }

    #[test]
    fn invalid_tokens_are_literals() {
        let text = "{{}} {{ file }} {{7}} {{file";
        let ex = expand(text, &ctx());
        assert_eq!(ex.text, text);
        assert!(ex.notes.is_empty());
        assert!(resolve(text, &ctx()).is_empty());
    }

    #[test]
    fn offsets_with_multibyte_text() {
        // «è» occupa due byte: gli intervalli delle note restano in byte.
        let c = Context::new();
        let missing = "Perché {{file}}?";
        let ex = expand(missing, &c);
        assert_eq!(ex.text, missing);
        assert_eq!(ex.notes.len(), 1);
        let note = &ex.notes[0];
        assert_eq!(&missing[note.start..note.end], "{{file}}");
        let unknown = "Perché {{pippo}}?";
        let ex = expand(unknown, &c);
        assert_eq!(ex.text, unknown);
        assert_eq!(ex.notes.len(), 1);
        let note = &ex.notes[0];
        assert_eq!(&unknown[note.start..note.end], "{{pippo}}");
    }

    #[test]
    fn pasted_material_is_not_resolved_and_does_not_hide_written_variables() {
        let text = "log ` spaiato {{date}}\n{{file}} e `x`";
        let pasted = [0.."log ` spaiato {{date}}".len()];
        let got = resolve_outside(text, &ctx(), &pasted);
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].name, "file");
        assert_eq!(&text[got[0].start..got[0].end], "{{file}}");
    }

    #[test]
    fn substitution_moves_pasted_and_fixed_ranges() {
        let text = "{{date}} A {{branch}} B";
        let c = Context::new().with(Variable::Date, "2026-12-22").with(Variable::Branch, "m");
        let items = resolve(text, &c);
        let at = |s: &str| {
            let i = text.find(s).unwrap();
            i..i + s.len()
        };
        let s = substitute(text, &items, &[at("A {{branch}} B")], &[at("B")]);
        assert_eq!(s.text, "2026-12-22 A m B");
        let parts: Vec<&str> = s.pasted.iter().map(|r| &s.text[r.clone()]).collect();
        assert_eq!(parts, ["A ", " B"]);
        assert_eq!(&s.text[s.fixed[0].clone()], "B");
    }

    #[test]
    fn substituted_values_are_not_expanded_again() {
        let c = Context::new().with(Variable::Selection, "{{file}} {{date}}").with(Variable::File, "x");
        let items = resolve("{{selection}}", &c);
        assert_eq!(substitute("{{selection}}", &items, &[], &[]).text, "{{file}} {{date}}");
    }

    #[test]
    fn adjacent_and_repeated_variables() {
        let c = Context::new().with(Variable::Branch, "main");
        let ex = expand("{{branch}}{{branch}}-{{file}}{{branch}}", &c);
        assert_eq!(ex.text, "mainmain-{{file}}main");
        assert_eq!(ex.notes.len(), 1);
        assert_eq!(ex.notes[0].start, 21);
        assert_eq!(ex.notes[0].end, 29);
    }
}
