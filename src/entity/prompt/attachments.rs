//! Dominio della finestra del prompt: allegati e riferimenti dal workspace (#182).
//!
//! Nella finestra «Prima/Dopo» si trascinano file, cartelle o la selezione dell'albero dei file:
//! un file o una cartella aggiungono un riferimento (`file:inizio-fine` per un intervallo di
//! righe, `cartella/` per una cartella) e, tenendo `Ctrl`, il contenuto di un file come blocco
//! incluso. L'elenco si toglie con «×», tiene al massimo [`MAX_ATTACHMENTS`] voci e rifiuta con
//! una nota un file inesistente, un file binario o un allegato oltre il limite. All'invio i
//! riferimenti e i blocchi si aggiungono al testo del «Dopo» ([`Attachments::append_to`]).
//!
//! Qui il dominio è puro: non legge il disco. Il chiamante prepara un [`Candidate`] con
//! esistenza, tipo, contenuto ed eventuale intervallo; [`is_binary`] lo aiuta a riconoscere un
//! file binario dai byte e [`Candidate::from_bytes`] costruisce il candidato da quei byte.

use crate::entity::i18n::{self, Lang};

/// Numero massimo di allegati ammessi nella finestra.
pub const MAX_ATTACHMENTS: usize = 10;

/// Byte iniziali in cui si cerca lo zero che tradisce un file binario.
const BINARY_PROBE: usize = 8192;

/// Testo della nota per un file inesistente (`{}` è il percorso).
pub const NOTE_MISSING: &str = "{} non esiste: non aggiunto agli allegati";
/// Testo della nota per un file binario (`{}` è il percorso).
pub const NOTE_BINARY: &str = "{} è binario: non aggiunto agli allegati";
/// Testo della nota oltre il limite (`{}` sono il massimo e il percorso).
pub const NOTE_LIMIT: &str = "massimo {} allegati: {} non aggiunto";

/// Intervallo di righe 1-based, estremi inclusi (`file:inizio-fine`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Lines {
    pub start: u32,
    pub end: u32,
}

impl Lines {
    /// Intervallo normalizzato: `start` almeno 1 e `end` non prima di `start`.
    pub fn new(start: u32, end: u32) -> Self {
        let start = start.max(1);
        Self { start, end: end.max(start) }
    }

    /// Una sola riga.
    pub fn line(line: u32) -> Self {
        Self::new(line, line)
    }

    /// Riferimento nel formato `path:inizio-fine`.
    pub fn pointer(self, path: &str) -> String {
        format!("{}:{}-{}", path, self.start, self.end)
    }
}

/// Vero se i byte sembrano di un file binario: uno zero nei primi [`BINARY_PROBE`] byte o un
/// contenuto che non è testo UTF-8 valido.
pub fn is_binary(bytes: &[u8]) -> bool {
    if bytes.is_empty() {
        return false;
    }
    let probe = &bytes[..bytes.len().min(BINARY_PROBE)];
    probe.contains(&0) || std::str::from_utf8(bytes).is_err()
}

/// Voce pronta per il modello degli allegati, preparata dal chiamante dopo aver guardato il
/// file (esistenza, cartella, contenuto, eventuale selezione di righe).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Candidate {
    pub path: String,
    pub exists: bool,
    pub is_dir: bool,
    pub binary: bool,
    pub text: Option<String>,
    pub lines: Option<Lines>,
}

impl Candidate {
    /// File di testo esistente con il suo contenuto.
    pub fn file(path: impl Into<String>, text: impl Into<String>) -> Self {
        Self {
            path: path.into(),
            exists: true,
            is_dir: false,
            binary: false,
            text: Some(text.into()),
            lines: None,
        }
    }

    /// Cartella esistente.
    pub fn folder(path: impl Into<String>) -> Self {
        Self {
            path: path.into(),
            exists: true,
            is_dir: true,
            binary: false,
            text: None,
            lines: None,
        }
    }

    /// Percorso che non esiste nel workspace.
    pub fn missing(path: impl Into<String>) -> Self {
        Self {
            path: path.into(),
            exists: false,
            is_dir: false,
            binary: false,
            text: None,
            lines: None,
        }
    }

    /// File esistente letto dai suoi byte: riconosce un binario e, se è testo, ne conserva il
    /// contenuto.
    pub fn from_bytes(path: impl Into<String>, bytes: &[u8]) -> Self {
        let binary = is_binary(bytes);
        Self {
            path: path.into(),
            exists: true,
            is_dir: false,
            binary,
            text: if binary { None } else { Some(String::from_utf8_lossy(bytes).into_owned()) },
            lines: None,
        }
    }

    /// Associa l'intervallo di righe selezionato.
    pub fn with_lines(mut self, lines: Lines) -> Self {
        self.lines = Some(lines);
        self
    }

    /// Segna il candidato come file binario (per costruire una fixture senza byte).
    pub fn with_binary(mut self) -> Self {
        self.binary = true;
        self.text = None;
        self
    }
}

/// Tipo di allegato nell'elenco.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    /// Riferimento a un file intero.
    File,
    /// Riferimento a una cartella.
    Folder,
    /// Riferimento a un intervallo di righe (`file:inizio-fine`).
    Range,
    /// Contenuto incluso come blocco nel «Dopo» (`Ctrl`).
    Content,
}

/// Voce dell'elenco degli allegati.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Attachment {
    pub path: String,
    pub kind: Kind,
    pub lines: Option<Lines>,
    pub content: Option<String>,
}

impl Attachment {
    /// Riferimento breve: `path`, `path:inizio-fine` o `cartella/`.
    pub fn reference(&self) -> String {
        match self.kind {
            Kind::File | Kind::Content => self.path.clone(),
            Kind::Folder => folder_reference(&self.path),
            Kind::Range => match self.lines {
                Some(lines) => lines.pointer(&self.path),
                None => self.path.clone(),
            },
        }
    }

    /// Testo da mostrare nella riga dell'elenco (con «×» per rimuoverla).
    pub fn label(&self) -> String {
        match self.kind {
            Kind::Content => i18n::fill("contenuto di {}", &[&self.reference()]),
            _ => self.reference(),
        }
    }

    /// Testo che l'allegato aggiunge al «Dopo»: il riferimento o il blocco con il contenuto.
    pub fn prompt_text(&self) -> String {
        match self.kind {
            Kind::Content => {
                let content = self.content.as_deref().unwrap_or("").trim_end_matches(['\r', '\n']);
                format!("--- {} ---\n{}\n--- fine {} ---", self.path, content, self.path)
            }
            _ => self.reference(),
        }
    }
}

fn folder_reference(path: &str) -> String {
    let p = path.replace('\\', "/");
    let p = p.trim_end_matches('/');
    format!("{p}/")
}

/// Motivo di una nota sugli allegati.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum NoteKind {
    Missing,
    Binary,
    Limit,
}

/// Nota prodotta da un allegato rifiutato.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Note {
    pub kind: NoteKind,
    pub path: String,
    /// Limite in vigore quando l'allegato è stato rifiutato.
    pub limit: usize,
}

impl Note {
    /// Testo localizzato nella lingua dell'interfaccia.
    pub fn message(&self) -> String {
        self.message_lang(i18n::lang())
    }

    /// Testo localizzato in una lingua esplicita.
    pub fn message_lang(&self, lang: Lang) -> String {
        match self.kind {
            NoteKind::Missing => i18n::fill_lang(lang, NOTE_MISSING, &[&self.path]),
            NoteKind::Binary => i18n::fill_lang(lang, NOTE_BINARY, &[&self.path]),
            NoteKind::Limit => {
                let max = self.limit.to_string();
                i18n::fill_lang(lang, NOTE_LIMIT, &[&max, &self.path])
            }
        }
    }
}

/// Elenco degli allegati della finestra, con le note degli ultimi rifiuti.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Attachments {
    items: Vec<Attachment>,
    notes: Vec<Note>,
    /// Limite scelto nelle impostazioni; `None` = [`MAX_ATTACHMENTS`].
    max: Option<usize>,
}

impl Attachments {
    pub fn new() -> Self {
        Self::default()
    }

    /// Voci nell'ordine in cui sono state aggiunte.
    pub fn items(&self) -> &[Attachment] {
        &self.items
    }

    /// Note dei rifiuti (file inesistente, binario, limite).
    pub fn notes(&self) -> &[Note] {
        &self.notes
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// Vero quando non si possono aggiungere altri allegati.
    pub fn is_full(&self) -> bool {
        self.items.len() >= self.limit()
    }

    /// Numero massimo di voci in vigore.
    pub fn limit(&self) -> usize {
        self.max.unwrap_or(MAX_ATTACHMENTS)
    }

    /// Limite dall'impostazione `prompt_max_attachments`; le voci già presenti restano.
    pub fn set_limit(&mut self, max: usize) {
        self.max = Some(max);
    }

    /// Copia in cui ogni contenuto incluso passa da `f` (oscuramento e riduzioni).
    pub fn map_content(&self, mut f: impl FnMut(&str) -> String) -> Self {
        self.map_content_indexed(|_, content| f(content))
    }

    /// Come [`Self::map_content`], passando anche l'indice della voce (per la posizione delle
    /// riduzioni nel «Dopo», #207).
    pub fn map_content_indexed(&self, mut f: impl FnMut(usize, &str) -> String) -> Self {
        let mut out = self.clone();
        for (i, item) in out.items.iter_mut().enumerate() {
            item.content = item.content.as_deref().map(|content| f(i, content));
        }
        out
    }

    /// Contenuto riletto di un file cambiato dopo l'allegato: aggiorna i blocchi di `path`.
    pub fn update_content(&mut self, path: &str, text: &str) {
        for item in self.items.iter_mut().filter(|i| i.kind == Kind::Content && i.path == path) {
            item.content = Some(match item.lines {
                Some(lines) => slice_lines(text, lines),
                None => text.to_string(),
            });
        }
    }

    /// Toglie la voce all'indice (il pulsante «×» dell'elenco). `None` se l'indice non esiste.
    pub fn remove(&mut self, index: usize) -> Option<Attachment> {
        (index < self.items.len()).then(|| self.items.remove(index))
    }

    pub fn clear(&mut self) {
        self.items.clear();
    }

    pub fn clear_notes(&mut self) {
        self.notes.clear();
    }

    /// Aggiunge un candidato; `include_content` è vero tenendo `Ctrl` (blocco incluso).
    ///
    /// Restituisce l'indice della nuova voce, oppure `None` dopo aver messo in [`Self::notes`]
    /// la nota del rifiuto (inesistente, binario o limite raggiunto).
    pub fn add(&mut self, candidate: Candidate, include_content: bool) -> Option<usize> {
        if !candidate.exists {
            self.notes.push(Note { kind: NoteKind::Missing, path: candidate.path, limit: self.limit() });
            return None;
        }
        if candidate.binary {
            self.notes.push(Note { kind: NoteKind::Binary, path: candidate.path, limit: self.limit() });
            return None;
        }
        if self.is_full() {
            self.notes.push(Note { kind: NoteKind::Limit, path: candidate.path, limit: self.limit() });
            return None;
        }
        let (kind, content, lines) = if candidate.is_dir {
            // Una cartella resta un riferimento anche tenendo Ctrl: non ha un unico contenuto.
            (Kind::Folder, None, None)
        } else if include_content {
            let text = candidate.text.unwrap_or_default();
            let content = match candidate.lines {
                Some(lines) => slice_lines(&text, lines),
                None => text,
            };
            (Kind::Content, Some(content), candidate.lines)
        } else if let Some(lines) = candidate.lines {
            (Kind::Range, None, Some(lines))
        } else {
            (Kind::File, None, None)
        };
        self.items.push(Attachment { path: candidate.path, kind, lines, content });
        Some(self.items.len() - 1)
    }

    /// Testo di tutti gli allegati come appare nel «Dopo», uno per riga (i blocchi su più righe).
    pub fn prompt_text(&self) -> String {
        self.items.iter().map(Attachment::prompt_text).collect::<Vec<_>>().join("\n")
    }

    /// Il «Dopo»: il prompt con i riferimenti e i blocchi degli allegati in coda. Senza allegati
    /// il prompt resta identico.
    pub fn append_to(&self, prompt: &str) -> String {
        let extra = self.prompt_text();
        if extra.is_empty() {
            return prompt.to_string();
        }
        if prompt.is_empty() {
            return extra;
        }
        if prompt.ends_with('\n') {
            format!("{prompt}{extra}")
        } else {
            format!("{prompt}\n\n{extra}")
        }
    }
}

/// Righe `lines` (1-based, estremi inclusi) di `text`, unite con `\n`.
pub fn slice_lines(text: &str, lines: Lines) -> String {
    text.lines()
        .enumerate()
        .filter(|(i, _)| {
            let n = *i as u32 + 1;
            n >= lines.start && n <= lines.end
        })
        .map(|(_, line)| line)
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_e_cartella_diventano_riferimenti() {
        let mut a = Attachments::new();
        assert_eq!(a.add(Candidate::file("src/lib.rs", "pub fn main() {}"), false), Some(0));
        assert_eq!(a.add(Candidate::folder(r"docs\kb"), false), Some(1));
        assert_eq!(a.len(), 2);
        assert_eq!(a.items()[0].kind, Kind::File);
        assert_eq!(a.items()[0].reference(), "src/lib.rs");
        assert_eq!(a.items()[1].kind, Kind::Folder);
        assert_eq!(a.items()[1].reference(), "docs/kb/");
        assert_eq!(a.prompt_text(), "src/lib.rs\ndocs/kb/");
        assert_eq!(a.append_to("Sistema il bug."), "Sistema il bug.\n\nsrc/lib.rs\ndocs/kb/");
    }

    #[test]
    fn selezione_di_righe_diventa_riferimento_con_intervallo() {
        let mut a = Attachments::new();
        let c = Candidate::file("src/main.rs", "uno\ndue\ntre\nquattro\ncinque\n").with_lines(Lines::new(2, 4));
        assert_eq!(a.add(c, false), Some(0));
        let item = &a.items()[0];
        assert_eq!(item.kind, Kind::Range);
        assert_eq!(item.label(), "src/main.rs:2-4");
        assert_eq!(a.prompt_text(), "src/main.rs:2-4");
        // Con Ctrl si include solo l'intervallo scelto.
        let mut b = Attachments::new();
        let c = Candidate::file("src/main.rs", "uno\ndue\ntre\nquattro\ncinque\n").with_lines(Lines::line(3));
        assert_eq!(b.add(c, true), Some(0));
        assert_eq!(b.items()[0].kind, Kind::Content);
        assert_eq!(b.items()[0].content.as_deref(), Some("tre"));
        assert!(b.prompt_text().contains("--- src/main.rs ---\ntre\n--- fine src/main.rs ---"));
    }

    #[test]
    fn ctrl_include_il_contenuto_come_blocco() {
        let mut a = Attachments::new();
        let c = Candidate::file("src/formatta.rs", "fn f() {\n    1\n}\n");
        assert_eq!(a.add(c, true), Some(0));
        let item = &a.items()[0];
        assert_eq!(item.kind, Kind::Content);
        assert_eq!(item.label(), "contenuto di src/formatta.rs");
        let dopo = a.append_to("Spiega questa funzione.");
        assert!(dopo.starts_with("Spiega questa funzione.\n\n--- src/formatta.rs ---\nfn f() {"));
        assert!(dopo.ends_with("--- fine src/formatta.rs ---"));
    }

    #[test]
    fn rimozione_con_x_per_indice() {
        let mut a = Attachments::new();
        a.add(Candidate::file("a.rs", "a"), false);
        a.add(Candidate::file("b.rs", "b"), false);
        a.add(Candidate::folder("cartella"), false);
        let removed = a.remove(1).expect("voce rimossa");
        assert_eq!(removed.path, "b.rs");
        assert_eq!(a.items().iter().map(|i| i.path.as_str()).collect::<Vec<_>>(), vec!["a.rs", "cartella"]);
        assert_eq!(a.remove(9), None);
        assert_eq!(a.len(), 2);
    }

    #[test]
    fn fixture_binaria_produce_nota_senza_allegato() {
        let png = [0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x01];
        assert!(is_binary(&png));
        assert!(!is_binary("testo normale\ncon accenti è".as_bytes()));
        assert!(!is_binary(b""));
        let mut a = Attachments::new();
        let c = Candidate::from_bytes("assets/logo.png", &png);
        assert_eq!(a.add(c, true), None);
        assert!(a.is_empty());
        assert_eq!(a.notes().len(), 1);
        assert_eq!(a.notes()[0].kind, NoteKind::Binary);
        assert_eq!(a.notes()[0].path, "assets/logo.png");
        assert!(a.notes()[0].message().contains("binario"));
        assert!(a.notes()[0].message_lang(Lang::En).contains("binary"));
    }

    #[test]
    fn file_inesistente_produce_nota_senza_allegato() {
        let mut a = Attachments::new();
        assert_eq!(a.add(Candidate::missing("src/manca.rs"), false), None);
        assert_eq!(a.add(Candidate::missing("src/anche_ctrl.rs"), true), None);
        assert!(a.is_empty());
        assert_eq!(a.notes().len(), 2);
        assert!(a.notes().iter().all(|n| n.kind == NoteKind::Missing));
        assert!(a.notes()[0].message().contains("non esiste"));
        assert!(a.notes()[0].message().contains("src/manca.rs"));
        assert!(a.notes()[0].message_lang(Lang::En).contains("does not exist"));
    }

    #[test]
    fn limite_di_dieci_allegati() {
        let mut a = Attachments::new();
        for i in 0..MAX_ATTACHMENTS {
            assert_eq!(a.add(Candidate::file(format!("f{i}.rs"), "x"), false), Some(i));
        }
        assert!(a.is_full());
        assert_eq!(a.add(Candidate::file("undici.rs", "x"), false), None);
        assert_eq!(a.len(), MAX_ATTACHMENTS);
        let last = a.notes().last().expect("nota limite");
        assert_eq!(last.kind, NoteKind::Limit);
        assert_eq!(last.path, "undici.rs");
        assert!(last.message().contains("10"));
        assert!(last.message_lang(Lang::En).contains("at most 10"));
        // Togliendo una voce ce ne sta una nuova.
        assert!(a.remove(0).is_some());
        assert!(!a.is_full());
        assert_eq!(a.add(Candidate::file("nuovo.rs", "x"), false), Some(MAX_ATTACHMENTS - 1));
        assert_eq!(a.len(), MAX_ATTACHMENTS);
    }

    #[test]
    fn cartella_con_ctrl_resta_riferimento() {
        let mut a = Attachments::new();
        assert_eq!(a.add(Candidate::folder("src"), true), Some(0));
        assert_eq!(a.items()[0].kind, Kind::Folder);
        assert_eq!(a.prompt_text(), "src/");
    }

    #[test]
    fn dopo_invariato_senza_allegati() {
        let a = Attachments::new();
        assert_eq!(a.prompt_text(), "");
        assert_eq!(a.append_to("Solo testo"), "Solo testo");
        assert_eq!(a.append_to(""), "");
    }

    #[test]
    fn piu_allegati_e_blocchi_nel_dopo() {
        let mut a = Attachments::new();
        a.add(Candidate::file("src/a.rs", "x"), false);
        a.add(Candidate::folder("src/dir"), false);
        a.add(Candidate::file("src/b.rs", "let b = 1;"), true);
        let dopo = a.append_to("Controlla.\n");
        assert!(dopo.starts_with("Controlla.\nsrc/a.rs\nsrc/dir/\n--- src/b.rs ---"));
        assert!(dopo.contains("--- src/b.rs ---\nlet b = 1;\n--- fine src/b.rs ---"));
    }

    #[test]
    fn limite_configurabile_nella_nota() {
        let mut a = Attachments::new();
        a.set_limit(2);
        for f in ["a", "b", "c"] {
            a.add(Candidate::file(f, "x"), false);
        }
        assert_eq!(a.len(), 2);
        assert!(a.notes()[0].message_lang(Lang::En).contains("at most 2"));
    }

    #[test]
    fn contenuto_mappato_e_riletto() {
        let mut a = Attachments::new();
        a.add(Candidate::file("a.rs", "uno\ndue\ntre").with_lines(Lines::line(2)), true);
        a.add(Candidate::file("b.rs", "x"), false);
        let mapped = a.map_content(str::to_uppercase);
        assert_eq!(mapped.items()[0].content.as_deref(), Some("DUE"));
        assert_eq!(a.items()[0].content.as_deref(), Some("due"));
        a.update_content("a.rs", "uno\nnuovo\ntre");
        a.update_content("b.rs", "ignorato");
        assert_eq!(a.items()[0].content.as_deref(), Some("nuovo"));
        assert_eq!(a.items()[1].content, None);
    }

    #[test]
    fn slice_lines_estremi_inclusi() {
        let text = "a\nb\nc\nd\n";
        assert_eq!(slice_lines(text, Lines::new(2, 3)), "b\nc");
        assert_eq!(slice_lines(text, Lines::new(10, 20)), "");
        assert_eq!(Lines::new(0, 0).pointer("f"), "f:1-1");
        assert_eq!(Lines::new(5, 2).pointer("f"), "f:5-5");
    }
}
