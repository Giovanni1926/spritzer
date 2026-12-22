//! Indice momentaneo dei termini di una sessione di destinazione (I-37).
//!
//! Per ogni sessione di destinazione ricorda a che cosa si riferiscono i termini come li scrive
//! l'utente: una destinazione fra file, simbolo, etichetta e tabella, con conteggio, origine
//! (risoluzione, scelta in «Scegli» o insieme di lavoro della sessione) e stato (confermato o
//! probabile).
//!
//! Le regole sono pure e indipendenti dalla piattaforma:
//! - [`normalize`] mette il termine in minuscolo, toglie gli articoli e unisce singolare e
//!   plurale;
//! - [`extract_terms`] riconosce percorsi, identificatori, etichette fra virgolette o backtick e
//!   gruppi nominali collegati da preposizioni («pannello del consumo»);
//! - [`Glossary`] tiene la mappa per sessione, non richiede di scegliere di nuovo un termine già
//!   confermato, propone i completamenti, segnala con una [`Note`] lo stesso termine che porta
//!   altrove (per esempio dopo una rinomina) e si svuota con `/clear` o alla fine della sessione.
//!
//! La parte che collega l'indice alla finestra (`prompt_glue.rs`) e all'hook (`hook.rs`) usa
//! questo modulo; qui non c'è nessuna dipendenza da UI o da file.

use std::collections::{BTreeMap, HashSet};

/// Tipo di destinazione di un termine.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DestinationKind {
    File,
    Symbol,
    Label,
    Table,
}

/// A che cosa porta un termine: un file, un simbolo, un'etichetta dell'interfaccia o una
/// tabella.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Destination {
    File(String),
    Symbol(String),
    Label(String),
    Table(String),
}

impl Destination {
    /// Tipo della destinazione.
    pub fn kind(&self) -> DestinationKind {
        match self {
            Destination::File(_) => DestinationKind::File,
            Destination::Symbol(_) => DestinationKind::Symbol,
            Destination::Label(_) => DestinationKind::Label,
            Destination::Table(_) => DestinationKind::Table,
        }
    }

    /// Testo della destinazione (percorso, nome del simbolo, etichetta o tabella).
    pub fn text(&self) -> &str {
        match self {
            Destination::File(s)
            | Destination::Symbol(s)
            | Destination::Label(s)
            | Destination::Table(s) => s,
        }
    }
}

/// Da dove viene il collegamento fra termine e destinazione.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Origin {
    /// Dalla risoluzione dei riferimenti.
    Resolution,
    /// Da una scelta fatta in «Scegli».
    Choice,
    /// Dall'insieme di lavoro della sessione.
    WorkingSet,
}

/// Quanto è solido il collegamento.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Confidence {
    /// Confermato dall'utente (per esempio con «Scegli»): non si richiede più.
    Confirmed,
    /// Solo probabile, dedotto da una risoluzione o dall'insieme di lavoro.
    Probable,
}

/// Voce dell'indice: un termine scritto come lo scrive l'utente e la sua destinazione.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// Termine come lo scrive l'utente, senza articolo iniziale.
    pub term: String,
    /// Destinazione a cui porta il termine.
    pub destination: Destination,
    /// Quante volte il termine è comparso o è stato collegato.
    pub count: u32,
    /// Origine del collegamento.
    pub origin: Origin,
    /// Stato del collegamento.
    pub state: Confidence,
}

/// Esito di [`Glossary::lookup`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Lookup {
    /// Il termine non è nell'indice.
    None,
    /// Una destinazione unica: confermata o l'unica probabile.
    One {
        destination: Destination,
        state: Confidence,
        origin: Origin,
    },
    /// Più destinazioni probabili e nessuna confermata: serve «Scegli».
    Many(Vec<Destination>),
}

impl Lookup {
    /// Vero se va chiesta una scelta in «Scegli».
    pub fn needs_choice(&self) -> bool {
        matches!(self, Lookup::Many(_))
    }

    /// Destinazione quando è unica.
    pub fn destination(&self) -> Option<&Destination> {
        match self {
            Lookup::One { destination, .. } => Some(destination),
            _ => None,
        }
    }
}

/// Nota di incoerenza dell'indice.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Note {
    /// Lo stesso termine ora porta a un'altra destinazione, per esempio dopo una rinomina o un
    /// nuovo collegamento.
    Elsewhere {
        term: String,
        previous: Destination,
        other: Destination,
    },
}

impl Note {
    /// Termine a cui si riferisce la nota.
    pub fn term(&self) -> &str {
        match self {
            Note::Elsewhere { term, .. } => term,
        }
    }
}

/// Completamento proposto nella sezione «Prima».
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Completion {
    pub term: String,
    pub destination: Destination,
    pub state: Confidence,
}

/// Che cosa ha estratto [`extract_terms`] da un testo.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TermKind {
    Path,
    Identifier,
    Quoted,
    NounGroup,
}

/// Termine estratto da un testo, con il tipo riconosciuto.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExtractedTerm {
    pub text: String,
    pub kind: TermKind,
}

/// Articoli (anche apostrofati, dopo la separazione sulla punteggiatura) da togliere nella
/// normalizzazione.
const ARTICLES: &[&str] = &[
    "il", "lo", "la", "i", "gli", "le", "l", "un", "uno", "una", "the", "a", "an", "d", "dell",
    "all", "nell", "sull", "dall", "coll",
];

/// Preposizioni (semplici e articolate) che collegano i nomi di un gruppo nominale.
const CONNECTORS: &[&str] = &[
    "di", "del", "dello", "della", "dei", "degli", "delle", "d", "da", "dal", "dallo", "dalla",
    "dai", "dagli", "dalle", "a", "al", "allo", "alla", "ai", "agli", "alle", "in", "nel",
    "nello", "nella", "nei", "negli", "nelle", "con", "col", "coi", "su", "sul", "sullo",
    "sulla", "sui", "sugli", "sulle", "per", "tra", "fra", "of", "in", "on", "for", "with",
];

/// Parole comuni che non cominciano né finiscono un gruppo nominale.
const STOPWORDS: &[&str] = &[
    "il", "lo", "la", "i", "gli", "le", "l", "un", "uno", "una", "the", "a", "an", "e", "ed",
    "o", "od", "ma", "che", "chi", "cui", "non", "né", "ne", "si", "ci", "mi", "ti", "vi",
    "è", "sono", "sei", "siamo", "siete", "essere", "ha", "ho", "hai", "abbiamo", "avete",
    "hanno", "avere", "fa", "fanno", "fare", "va", "vanno", "andare", "può", "puo", "deve",
    "devono", "viene", "vengono", "sta", "stanno", "come", "dove", "quando", "cosa", "anche",
    "più", "piu", "molto", "poco", "tutto", "tutti", "tutta", "tutte", "questa", "questo",
    "questi", "queste", "quello", "quella", "quelli", "quelle", "mio", "mia", "tuo", "tua",
    "suo", "sua", "nostro", "nostra", "vostro", "vostra", "loro", "is", "are", "be", "it",
    "this", "that", "not", "no", "yes", "and", "or", "to", "of", "in", "on", "for", "with",
    "the", "a", "an",
];

/// Estensioni di file riconosciute anche senza cartella (`usage.rs`, `CLAUDE.md`).
const FILE_EXTENSIONS: &[&str] = &[
    "rs", "md", "json", "toml", "sql", "http", "rest", "ts", "js", "py", "css", "html", "xml",
    "yaml", "yml", "txt", "ps1", "sh", "webp", "png", "svg", "csv", "tsv", "lock",
];

/// Radice canonica di una parola: minuscolo già applicato dal chiamante, unisce singolare e
/// plurale togliendo la vocale finale (o la `s` inglese prima della vocale).
fn stem_word(word: &str) -> String {
    let chars: Vec<char> = word.chars().collect();
    if chars.len() <= 3 {
        return word.to_string();
    }
    let mut end = chars.len();
    if end >= 4 && chars[end - 1] == 's' {
        let prev = chars[end - 2];
        let prev2 = chars[end - 3];
        if prev != 's' && prev != 'u' && !(prev == 'i' && (prev2 == 's' || prev2 == 't')) {
            end -= 1;
        }
    }
    if end >= 4
        && matches!(
            chars[end - 1],
            'a' | 'e' | 'i' | 'o' | 'à' | 'è' | 'é' | 'ì' | 'ò' | 'ù'
        )
    {
        end -= 1;
    }
    chars[..end].iter().collect()
}

fn is_article(word: &str) -> bool {
    ARTICLES.contains(&word)
}

fn push_normalized_word(parts: &mut Vec<String>, current: &mut String) {
    let word = std::mem::take(current);
    if !word.is_empty() && !is_article(&word) && !is_connector(&word) {
        parts.push(stem_word(&word));
    }
}

/// Normalizza un termine: minuscole, senza articoli né preposizioni, con singolare e plurale
/// uniti.
///
/// Esempio: `"Il pannello del consumo"`, `"i pannelli del consumo"` e `"i pannelli dei consumi"`
/// danno tutti `"pannell consum"`.
pub fn normalize(term: &str) -> String {
    let lower = term.to_lowercase();
    let mut parts = Vec::new();
    let mut current = String::new();
    for c in lower.chars() {
        if c.is_alphanumeric() {
            current.push(c);
        } else {
            push_normalized_word(&mut parts, &mut current);
        }
    }
    push_normalized_word(&mut parts, &mut current);
    parts.join(" ")
}

/// Forma mostrata di un termine: spazi compattati e articolo iniziale tolto.
fn display_term(term: &str) -> String {
    let trimmed = term.trim().trim_matches(|c: char| {
        matches!(
            c,
            '"' | '\'' | '`' | '«' | '»' | '“' | '”' | '‘' | '’' | '.' | ',' | ';' | ':'
        )
    });
    let words: Vec<&str> = trimmed.split_whitespace().collect();
    let start = words
        .iter()
        .position(|w| {
            let cleaned: String = w
                .trim_matches(|c: char| !c.is_alphanumeric() && c != '\'')
                .to_lowercase();
            let cleaned = cleaned.trim_end_matches('\'').to_string();
            !cleaned.is_empty() && !is_article(&cleaned)
        })
        .unwrap_or(words.len());
    words[start..].join(" ")
}

fn is_connector(word: &str) -> bool {
    CONNECTORS.contains(&word)
}

fn is_content_word(word: &str) -> bool {
    word.chars().count() >= 3 && !is_connector(word) && !STOPWORDS.contains(&word)
}

fn clean_chunk(raw: &str) -> &str {
    raw.trim_matches(|c: char| {
        matches!(
            c,
            '.' | ','
                | ';'
                | ':'
                | '!'
                | '?'
                | '('
                | ')'
                | '['
                | ']'
                | '{'
                | '}'
                | '<'
                | '>'
                | '"'
                | '\''
                | '`'
                | '«'
                | '»'
                | '“'
                | '”'
        )
    })
}

fn path_like(text: &str) -> bool {
    if text.contains("://") || text.contains(char::is_whitespace) {
        return false;
    }
    if text.contains('/') || text.contains('\\') {
        return text.chars().any(|c| c.is_alphanumeric());
    }
    if let Some(dot) = text.rfind('.') {
        if dot > 0 && dot + 1 < text.len() {
            let ext = &text[dot + 1..];
            return text[..dot]
                .chars()
                .all(|c| c.is_alphanumeric() || matches!(c, '-' | '_'))
                && !ext.is_empty()
                && ext.chars().all(|c| c.is_ascii_alphanumeric())
                && FILE_EXTENSIONS
                    .iter()
                    .any(|known| known.eq_ignore_ascii_case(ext));
        }
    }
    false
}

fn identifier_like(text: &str) -> bool {
    if text.chars().count() < 3 {
        return false;
    }
    let chars: Vec<char> = text.chars().collect();
    if !chars[0].is_alphabetic() && chars[0] != '_' {
        return false;
    }
    if !chars.iter().all(|c| c.is_alphanumeric() || *c == '_' || *c == ':') {
        return false;
    }
    if text.contains("::") {
        return text.split("::").all(|part| {
            !part.is_empty() && part.chars().all(|c| c.is_alphanumeric() || c == '_')
        });
    }
    if chars.contains(&'_') {
        return chars.iter().any(|c| c.is_alphabetic());
    }
    chars
        .windows(2)
        .any(|w| w[0].is_lowercase() && w[1].is_uppercase())
}

fn overlap(ranges: &[(usize, usize)], start: usize, end: usize) -> bool {
    ranges.iter().any(|&(a, b)| start < b && a < end)
}

fn classify_quoted(content: &str) -> TermKind {
    if path_like(content) {
        TermKind::Path
    } else if identifier_like(content) {
        TermKind::Identifier
    } else {
        TermKind::Quoted
    }
}

/// Estrae dal testo percorsi, identificatori, etichette fra virgolette o backtick e gruppi
/// nominali collegati da preposizioni («pannello del consumo»).
///
/// Le occorrenze sono restituite nell'ordine del testo; le parti già riconosciute come
/// virgolettate, percorsi o identificatori non vengono rilette come gruppi nominali.
pub fn extract_terms(text: &str) -> Vec<ExtractedTerm> {
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    let mut consumed: Vec<(usize, usize)> = Vec::new();
    let mut terms: Vec<ExtractedTerm> = Vec::new();

    // 1. Virgolette, caporali, virgolette basse e backtick.
    let mut i = 0;
    while i < chars.len() {
        let (pos, ch) = chars[i];
        let closer = match ch {
            '"' => Some('"'),
            '`' => Some('`'),
            '«' => Some('»'),
            '“' => Some('”'),
            '\'' if i == 0 || !chars[i - 1].1.is_alphanumeric() => Some('\''),
            _ => None,
        };
        if let Some(close_ch) = closer {
            if let Some(rel) = chars[i + 1..].iter().position(|&(_, c)| c == close_ch) {
                let j = i + 1 + rel;
                let content_start = pos + ch.len_utf8();
                let content_end = chars[j].0;
                let content = text[content_start..content_end].trim();
                if !content.is_empty() {
                    let kind = classify_quoted(content);
                    terms.push(ExtractedTerm {
                        text: content.to_string(),
                        kind,
                    });
                    consumed.push((pos, chars[j].0 + close_ch.len_utf8()));
                    i = j + 1;
                    continue;
                }
            }
        }
        i += 1;
    }

    // 2. Percorsi e identificatori separati da spazi.
    let mut chunks: Vec<(usize, usize)> = Vec::new();
    let mut chunk_start: Option<usize> = None;
    for (pos, ch) in text.char_indices() {
        if ch.is_whitespace() {
            if let Some(start) = chunk_start.take() {
                chunks.push((start, pos));
            }
        } else if chunk_start.is_none() {
            chunk_start = Some(pos);
        }
    }
    if let Some(start) = chunk_start {
        chunks.push((start, text.len()));
    }
    for (start, end) in chunks {
        if overlap(&consumed, start, end) {
            continue;
        }
        let raw = &text[start..end];
        let token = clean_chunk(raw);
        if token.is_empty() || path_like(token) && token.contains("://") {
            continue;
        }
        let kind = if path_like(token) {
            Some(TermKind::Path)
        } else if identifier_like(token) {
            Some(TermKind::Identifier)
        } else {
            None
        };
        if let Some(kind) = kind {
            terms.push(ExtractedTerm {
                text: token.to_string(),
                kind,
            });
            consumed.push((start, end));
        }
    }

    // 3. Gruppi nominali: parola di contenuto, eventuale preposizione, altra parola di
    // contenuto, fino a tre nomi.
    struct Word {
        text: String,
        lower: String,
        start: usize,
        end: usize,
    }
    let mut words: Vec<Word> = Vec::new();
    let mut word_start: Option<usize> = None;
    let mut word_end = 0;
    let flush = |words: &mut Vec<Word>,
                 word_start: &mut Option<usize>,
                 word_end: usize| {
        if let Some(start) = word_start.take() {
            let slice = &text[start..word_end];
            words.push(Word {
                text: slice.to_string(),
                lower: slice.to_lowercase(),
                start,
                end: word_end,
            });
        }
    };
    for (pos, ch) in text.char_indices() {
        if ch.is_alphabetic() {
            if word_start.is_none() {
                word_start = Some(pos);
            }
            word_end = pos + ch.len_utf8();
        } else {
            flush(&mut words, &mut word_start, word_end);
        }
    }
    flush(&mut words, &mut word_start, word_end);
    let words: Vec<Word> = words
        .into_iter()
        .filter(|w| !overlap(&consumed, w.start, w.end))
        .collect();

    let mut idx = 0;
    while idx < words.len() {
        if !is_content_word(&words[idx].lower) {
            idx += 1;
            continue;
        }
        let start_idx = idx;
        let mut parts = vec![words[idx].text.clone()];
        let mut last = idx;
        let mut j = idx + 1;
        let mut nouns = 1;
        while j + 1 < words.len() && nouns < 3 {
            if is_connector(&words[j].lower) && is_content_word(&words[j + 1].lower) {
                parts.push(words[j].text.clone());
                parts.push(words[j + 1].text.clone());
                last = j + 1;
                j += 2;
                nouns += 1;
            } else {
                break;
            }
        }
        if last > start_idx {
            terms.push(ExtractedTerm {
                text: parts.join(" "),
                kind: TermKind::NounGroup,
            });
            idx = j;
        } else {
            idx += 1;
        }
    }

    terms
}

/// Vero se il testo è il comando slash `/clear` (anche con spazi attorno).
pub fn is_clear_command(text: &str) -> bool {
    text.trim().eq_ignore_ascii_case("/clear")
}

#[derive(Clone, Debug, Default)]
struct Bucket {
    display: String,
    entries: Vec<Entry>,
}

impl Bucket {
    fn best_index(&self) -> Option<usize> {
        if let Some(index) = self
            .entries
            .iter()
            .position(|entry| entry.state == Confidence::Confirmed)
        {
            return Some(index);
        }
        self.entries
            .iter()
            .enumerate()
            .max_by(|(_, a), (_, b)| a.count.cmp(&b.count))
            .map(|(index, _)| index)
    }

    fn best(&self) -> Option<&Entry> {
        self.best_index().map(|index| &self.entries[index])
    }
}

#[derive(Clone, Debug, Default)]
struct SessionGlossary {
    terms: BTreeMap<String, Bucket>,
    notes: Vec<Note>,
}

/// Indice momentaneo dei termini, uno per sessione di destinazione.
#[derive(Clone, Debug, Default)]
pub struct Glossary {
    sessions: BTreeMap<String, SessionGlossary>,
}

impl Glossary {
    /// Registra che `term` porta a `destination` nella sessione `session`.
    ///
    /// Se il termine non c'era, la voce nasce con conteggio 1. Se c'era già verso la stessa
    /// destinazione, il conteggio cresce e, quando `confidence` è [`Confidence::Confirmed`], la
    /// voce diventa confermata. Se c'era verso un'altra destinazione:
    /// - con [`Confidence::Confirmed`] la nuova scelta sostituisce la precedente (che torna
    ///   probabile) e le note del termine si azzerano;
    /// - con [`Confidence::Probable`] la nuova voce si aggiunge e viene restituita una
    ///   [`Note::Elsewhere`] sull'incoerenza.
    pub fn record(
        &mut self,
        session: &str,
        term: &str,
        destination: Destination,
        origin: Origin,
        confidence: Confidence,
    ) -> Option<Note> {
        let key = normalize(term);
        let display = display_term(term);
        if key.is_empty() || display.is_empty() || destination.text().trim().is_empty() {
            return None;
        }
        let sess = self.sessions.entry(session.to_string()).or_default();
        let note = {
            let bucket = sess.terms.entry(key.clone()).or_insert_with(|| Bucket {
                display: display.clone(),
                entries: Vec::new(),
            });
            if let Some(i) = bucket
                .entries
                .iter()
                .position(|entry| entry.destination == destination)
            {
                bucket.entries[i].count = bucket.entries[i].count.saturating_add(1);
                if confidence == Confidence::Confirmed {
                    let was_confirmed = bucket.entries[i].state == Confidence::Confirmed;
                    for (idx, entry) in bucket.entries.iter_mut().enumerate() {
                        if idx != i && entry.state == Confidence::Confirmed {
                            entry.state = Confidence::Probable;
                        }
                    }
                    bucket.entries[i].state = Confidence::Confirmed;
                    if !was_confirmed || origin == Origin::Choice {
                        bucket.entries[i].origin = origin;
                    }
                }
                None
            } else if confidence == Confidence::Confirmed {
                for entry in bucket.entries.iter_mut() {
                    if entry.state == Confidence::Confirmed {
                        entry.state = Confidence::Probable;
                    }
                }
                bucket.entries.push(Entry {
                    term: display.clone(),
                    destination,
                    count: 1,
                    origin,
                    state: Confidence::Confirmed,
                });
                None
            } else {
                let previous = bucket.best().map(|entry| entry.destination.clone());
                bucket.entries.push(Entry {
                    term: display.clone(),
                    destination: destination.clone(),
                    count: 1,
                    origin,
                    state: Confidence::Probable,
                });
                previous.map(|previous| Note::Elsewhere {
                    term: display.clone(),
                    previous,
                    other: destination,
                })
            }
        };
        if let Some(note) = &note {
            if !sess.notes.contains(note) {
                sess.notes.push(note.clone());
            }
        }
        if confidence == Confidence::Confirmed {
            sess.notes.retain(|note| normalize(note.term()) != key);
        }
        note
    }

    /// Registra una scelta fatta in «Scegli»: destinazione confermata dall'utente.
    pub fn choose(&mut self, session: &str, term: &str, destination: Destination) {
        let _ = self.record(
            session,
            term,
            destination,
            Origin::Choice,
            Confidence::Confirmed,
        );
    }

    /// Cerca la destinazione di `term` nella sessione.
    ///
    /// Una scelta confermata vince sempre e non richiede altre domande; senza conferme, una sola
    /// voce probabile è una risposta e più voci probabili chiedono «Scegli».
    pub fn lookup(&self, session: &str, term: &str) -> Lookup {
        let key = normalize(term);
        let Some(bucket) = self
            .sessions
            .get(session)
            .and_then(|sess| sess.terms.get(&key))
        else {
            return Lookup::None;
        };
        if let Some(entry) = bucket
            .entries
            .iter()
            .find(|entry| entry.state == Confidence::Confirmed)
        {
            return Lookup::One {
                destination: entry.destination.clone(),
                state: entry.state,
                origin: entry.origin,
            };
        }
        match bucket.entries.as_slice() {
            [] => Lookup::None,
            [entry] => Lookup::One {
                destination: entry.destination.clone(),
                state: entry.state,
                origin: entry.origin,
            },
            entries => Lookup::Many(
                entries
                    .iter()
                    .map(|entry| entry.destination.clone())
                    .collect(),
            ),
        }
    }

    /// Vero se per `term` serve ancora una scelta in «Scegli».
    pub fn needs_choice(&self, session: &str, term: &str) -> bool {
        self.lookup(session, term).needs_choice()
    }

    /// Tutte le voci della sessione, in ordine di termine normalizzato.
    pub fn entries(&self, session: &str) -> impl Iterator<Item = &Entry> + '_ {
        self.sessions
            .get(session)
            .into_iter()
            .flat_map(|sess| sess.terms.values().flat_map(|bucket| bucket.entries.iter()))
    }

    /// Solo le voci confermate della sessione (quelle che l'hook può rimandare nel pane).
    pub fn confirmed(&self, session: &str) -> Vec<&Entry> {
        self.entries(session)
            .filter(|entry| entry.state == Confidence::Confirmed)
            .collect()
    }

    /// Conteggio della voce principale del termine, 0 se il termine non è nell'indice.
    pub fn count(&self, session: &str, term: &str) -> u32 {
        let key = normalize(term);
        self.sessions
            .get(session)
            .and_then(|sess| sess.terms.get(&key))
            .and_then(Bucket::best)
            .map(|entry| entry.count)
            .unwrap_or(0)
    }

    /// Note di incoerenza della sessione.
    pub fn notes(&self, session: &str) -> &[Note] {
        self.sessions
            .get(session)
            .map(|sess| sess.notes.as_slice())
            .unwrap_or(&[])
    }

    /// Conta le occorrenze dei termini già presenti nell'indice trovate in `text`. Restituisce
    /// quante occorrenze sono state riconosciute. I termini nuovi non entrano nell'indice: serve
    /// prima una risoluzione o una scelta.
    pub fn observe_prompt(&mut self, session: &str, text: &str) -> usize {
        let Some(sess) = self.sessions.get_mut(session) else {
            return 0;
        };
        let mut matched = 0;
        for extracted in extract_terms(text) {
            let key = normalize(&extracted.text);
            if let Some(bucket) = sess.terms.get_mut(&key) {
                if let Some(index) = bucket.best_index() {
                    let entry = &mut bucket.entries[index];
                    entry.count = entry.count.saturating_add(1);
                    matched += 1;
                }
            }
        }
        matched
    }

    /// Voci dell'indice i cui termini compaiono in `text` (per il rimando nell'hook e per le
    /// incoerenze nel prompt). Una voce per termine, nell'ordine in cui compare.
    pub fn mentions(&self, session: &str, text: &str) -> Vec<&Entry> {
        let Some(sess) = self.sessions.get(session) else {
            return Vec::new();
        };
        let mut seen = HashSet::new();
        let mut found = Vec::new();
        for extracted in extract_terms(text) {
            let key = normalize(&extracted.text);
            if !seen.insert(key.clone()) {
                continue;
            }
            if let Some(entry) = sess.terms.get(&key).and_then(Bucket::best) {
                found.push(entry);
            }
        }
        found
    }

    /// Completamenti per il prefisso scritto nella sezione «Prima»: i termini della sessione
    /// che cominciano con il prefisso (o con una sua parola), o il cui termine normalizzato
    /// comincia con il prefisso normalizzato. Prima i confermati, poi i più ricorrenti.
    pub fn complete(&self, session: &str, prefix: &str) -> Vec<Completion> {
        let Some(sess) = self.sessions.get(session) else {
            return Vec::new();
        };
        let lower_prefix = prefix.trim().to_lowercase();
        let norm_prefix = normalize(prefix);
        if lower_prefix.is_empty() {
            return Vec::new();
        }
        let mut matches: Vec<(bool, u32, Completion)> = Vec::new();
        for (key, bucket) in &sess.terms {
            let Some(entry) = bucket.best() else {
                continue;
            };
            let display_lower = bucket.display.to_lowercase();
            let starts = display_lower.starts_with(&lower_prefix)
                || (!norm_prefix.is_empty() && key.starts_with(&norm_prefix))
                || display_lower
                    .split_whitespace()
                    .any(|word| word.starts_with(&lower_prefix));
            if !starts {
                continue;
            }
            matches.push((
                entry.state == Confidence::Confirmed,
                entry.count,
                Completion {
                    term: bucket.display.clone(),
                    destination: entry.destination.clone(),
                    state: entry.state,
                },
            ));
        }
        matches.sort_by(|a, b| {
            b.0.cmp(&a.0)
                .then_with(|| b.1.cmp(&a.1))
                .then_with(|| a.2.term.cmp(&b.2.term))
        });
        matches.into_iter().map(|(_, _, item)| item).collect()
    }

    /// Sposta le voci di `from` sotto `to` (la sessione ha preso il suo identificativo).
    pub fn rename_session(&mut self, from: &str, to: &str) {
        if let Some(session) = self.sessions.remove(from) {
            self.sessions.insert(to.to_string(), session);
        }
    }

    /// Dimentica il termine `term` nella sessione (per annullare una scelta).
    pub fn forget_term(&mut self, session: &str, term: &str) {
        if let Some(sess) = self.sessions.get_mut(session) {
            sess.terms.remove(&normalize(term));
        }
    }

    /// Svuota la sessione (per `/clear` o perché la sessione è finita).
    pub fn clear_session(&mut self, session: &str) {
        self.sessions.remove(session);
    }

    /// Svuota la sessione alla fine della sessione di destinazione.
    pub fn end_session(&mut self, session: &str) {
        self.clear_session(session);
    }

    /// Svuota tutte le sessioni.
    pub fn clear_all(&mut self) {
        self.sessions.clear();
    }

    /// Se `prompt` è `/clear`, svuota la sessione e restituisce vero.
    pub fn apply_clear(&mut self, session: &str, prompt: &str) -> bool {
        if is_clear_command(prompt) {
            self.clear_session(session);
            true
        } else {
            false
        }
    }

    /// Vero se non c'è nessuna voce in nessuna sessione.
    pub fn is_empty(&self) -> bool {
        self.sessions.values().all(|sess| sess.terms.is_empty())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(path: &str) -> Destination {
        Destination::File(path.to_string())
    }

    #[test]
    fn normalizes_case_articles_and_plurals() {
        assert_eq!(normalize("Il Pannello del Consumo"), "pannell consum");
        assert_eq!(normalize("i pannelli del consumo"), "pannell consum");
        assert_eq!(normalize("i pannelli dei consumi"), "pannell consum");
        assert_eq!(normalize("la griglia di dati"), "grigli dat");
        assert_eq!(normalize("la griglia"), "grigli");
        assert_eq!(normalize("le griglie"), "grigli");
        assert_eq!(normalize("l'errore"), "error");
        assert_eq!(normalize("gli errori"), "error");
        assert_eq!(normalize("un'etichetta"), "etichett");
        assert_eq!(normalize("le etichette"), "etichett");
        assert_eq!(normalize("il file"), "fil");
        assert_eq!(normalize("i files"), "fil");
        assert_eq!(normalize("  il   pannello  "), "pannell");
        assert_eq!(normalize(""), "");
        assert_eq!(normalize("`Usa_Panel`"), "usa panel");
    }

    #[test]
    fn extracts_nominal_group_from_prompt() {
        let terms = extract_terms("nel pannello del consumo la percentuale è sbagliata");
        assert_eq!(
            terms,
            vec![ExtractedTerm {
                text: "pannello del consumo".into(),
                kind: TermKind::NounGroup,
            }]
        );
        let terms = extract_terms("il pannello del consumo non si aggiorna");
        assert_eq!(
            terms,
            vec![ExtractedTerm {
                text: "pannello del consumo".into(),
                kind: TermKind::NounGroup,
            }]
        );
    }

    #[test]
    fn extracts_paths_and_identifiers() {
        let terms = extract_terms("guarda src/boundary/system/usage.rs e docs/kb/");
        let paths: Vec<&str> = terms
            .iter()
            .filter(|t| t.kind == TermKind::Path)
            .map(|t| t.text.as_str())
            .collect();
        assert_eq!(paths, vec!["src/boundary/system/usage.rs", "docs/kb/"]);

        let terms = extract_terms("rinomina SessionGlossary, usage_panel e entity::sql");
        let ids: Vec<&str> = terms
            .iter()
            .filter(|t| t.kind == TermKind::Identifier)
            .map(|t| t.text.as_str())
            .collect();
        assert_eq!(ids, vec!["SessionGlossary", "usage_panel", "entity::sql"]);
    }

    #[test]
    fn extracts_quoted_labels_and_backticked_code() {
        let terms = extract_terms("chiama \"pannello del consumo\" e «griglia», poi `usage_panel` e `src/x.rs`");
        assert!(terms.contains(&ExtractedTerm {
            text: "pannello del consumo".into(),
            kind: TermKind::Quoted,
        }));
        assert!(terms.contains(&ExtractedTerm {
            text: "griglia".into(),
            kind: TermKind::Quoted,
        }));
        assert!(terms.contains(&ExtractedTerm {
            text: "usage_panel".into(),
            kind: TermKind::Identifier,
        }));
        assert!(terms.contains(&ExtractedTerm {
            text: "src/x.rs".into(),
            kind: TermKind::Path,
        }));
        // Il gruppo nominale dentro le virgolette non viene estratto una seconda volta.
        assert_eq!(
            terms
                .iter()
                .filter(|t| t.kind == TermKind::NounGroup)
                .count(),
            0
        );
    }

    #[test]
    fn ignores_urls_and_unclosed_quotes() {
        let terms = extract_terms("vedi https://example.com/a/b e un \" senza chiusura");
        assert!(terms.iter().all(|t| t.kind == TermKind::NounGroup));
        assert!(terms.is_empty());
    }

    #[test]
    fn choice_is_not_asked_again() {
        let mut glossary = Glossary::default();
        let usage = file("src/boundary/system/usage.rs");
        assert_eq!(glossary.lookup("claude:1", "pannello del consumo"), Lookup::None);

        glossary.choose("claude:1", "il pannello del consumo", usage.clone());
        assert_eq!(
            glossary.lookup("claude:1", "i pannelli del consumo"),
            Lookup::One {
                destination: usage.clone(),
                state: Confidence::Confirmed,
                origin: Origin::Choice,
            }
        );
        assert!(!glossary.needs_choice("claude:1", "pannello del consumo"));

        assert_eq!(
            glossary.observe_prompt("claude:1", "il pannello del consumo non si aggiorna"),
            1
        );
        assert_eq!(glossary.count("claude:1", "pannello del consumo"), 2);
        assert!(!glossary.needs_choice("claude:1", "pannello del consumo"));
        assert_eq!(
            glossary.complete("claude:1", "pann")[0].term,
            "pannello del consumo"
        );
    }

    #[test]
    fn multiple_probable_destinations_need_a_choice() {
        let mut glossary = Glossary::default();
        let panel = file("src/boundary/ui/usage_panel.rs");
        let usage = file("src/boundary/system/usage.rs");
        glossary.record(
            "claude:1",
            "pannello del consumo",
            panel.clone(),
            Origin::Resolution,
            Confidence::Probable,
        );
        glossary.record(
            "claude:1",
            "pannello del consumo",
            usage.clone(),
            Origin::WorkingSet,
            Confidence::Probable,
        );
        assert_eq!(
            glossary.lookup("claude:1", "pannello del consumo"),
            Lookup::Many(vec![panel.clone(), usage.clone()])
        );
        assert!(glossary.needs_choice("claude:1", "pannello del consumo"));

        glossary.choose("claude:1", "pannello del consumo", usage.clone());
        assert_eq!(
            glossary.lookup("claude:1", "pannello del consumo"),
            Lookup::One {
                destination: usage,
                state: Confidence::Confirmed,
                origin: Origin::Choice,
            }
        );
        assert!(!glossary.needs_choice("claude:1", "pannello del consumo"));
    }

    #[test]
    fn same_destination_upgrades_to_confirmed() {
        let mut glossary = Glossary::default();
        let usage = file("src/boundary/system/usage.rs");
        glossary.record(
            "s",
            "pannello del consumo",
            usage.clone(),
            Origin::Resolution,
            Confidence::Probable,
        );
        glossary.record(
            "s",
            "pannello del consumo",
            usage.clone(),
            Origin::Choice,
            Confidence::Confirmed,
        );
        let entries: Vec<_> = glossary.entries("s").cloned().collect();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].count, 2);
        assert_eq!(entries[0].state, Confidence::Confirmed);
        assert_eq!(entries[0].origin, Origin::Choice);
    }

    #[test]
    fn notes_term_pointing_elsewhere() {
        let mut glossary = Glossary::default();
        let usage = file("src/boundary/system/usage.rs");
        let renamed = file("src/boundary/system/usage_stats.rs");
        glossary.choose("s", "pannello del consumo", usage.clone());

        let note = glossary.record(
            "s",
            "pannello del consumo",
            renamed.clone(),
            Origin::Resolution,
            Confidence::Probable,
        );
        assert_eq!(
            note,
            Some(Note::Elsewhere {
                term: "pannello del consumo".into(),
                previous: usage.clone(),
                other: renamed.clone(),
            })
        );
        assert_eq!(glossary.notes("s").len(), 1);
        assert_eq!(glossary.notes("s")[0].term(), "pannello del consumo");
        // La scelta confermata resta quella stabile finché l'utente non ne fa un'altra.
        assert_eq!(
            glossary.lookup("s", "pannello del consumo").destination(),
            Some(&usage)
        );

        // Una nuova scelta esplicita sostituisce la precedente e azzera la nota.
        glossary.choose("s", "pannello del consumo", renamed.clone());
        assert!(glossary.notes("s").is_empty());
        assert_eq!(
            glossary.lookup("s", "pannello del consumo"),
            Lookup::One {
                destination: renamed,
                state: Confidence::Confirmed,
                origin: Origin::Choice,
            }
        );
    }

    #[test]
    fn clears_with_slash_clear_or_session_end() {
        let mut glossary = Glossary::default();
        let usage = file("src/boundary/system/usage.rs");
        glossary.choose("claude:1", "pannello del consumo", usage.clone());
        glossary.choose("claude:2", "pannello del consumo", usage);
        assert!(!is_clear_command("non /clear"));
        assert!(!is_clear_command("/clear altro"));
        assert!(is_clear_command(" /CLEAR "));

        assert!(!glossary.apply_clear("claude:1", "il pannello del consumo"));
        assert_eq!(glossary.entries("claude:1").count(), 1);

        assert!(glossary.apply_clear("claude:1", "/clear"));
        assert_eq!(
            glossary.lookup("claude:1", "pannello del consumo"),
            Lookup::None
        );
        assert_eq!(glossary.entries("claude:1").count(), 0);
        assert!(glossary.complete("claude:1", "pann").is_empty());
        // L'altra sessione non viene toccata.
        assert!(glossary
            .lookup("claude:2", "pannello del consumo")
            .destination()
            .is_some());

        glossary.end_session("claude:2");
        assert_eq!(
            glossary.lookup("claude:2", "pannello del consumo"),
            Lookup::None
        );
        assert!(glossary.is_empty());
    }

    #[test]
    fn sessions_are_independent() {
        let mut glossary = Glossary::default();
        let panel = file("src/boundary/ui/usage_panel.rs");
        let usage = file("src/boundary/system/usage.rs");
        glossary.choose("a", "pannello", panel.clone());
        glossary.choose("b", "pannello", usage.clone());
        assert_eq!(glossary.lookup("a", "pannello").destination(), Some(&panel));
        assert_eq!(glossary.lookup("b", "pannello").destination(), Some(&usage));
        assert_eq!(glossary.confirmed("a").len(), 1);
        assert_eq!(glossary.confirmed("b").len(), 1);
    }

    #[test]
    fn completions_prefer_confirmed_and_match_words() {
        let mut glossary = Glossary::default();
        let panel = file("src/boundary/ui/usage_panel.rs");
        glossary.record(
            "s",
            "pannello del consumo",
            panel.clone(),
            Origin::Resolution,
            Confidence::Probable,
        );
        glossary.record(
            "s",
            "pannello del consumo",
            panel.clone(),
            Origin::Resolution,
            Confidence::Probable,
        );
        // La scelta in «Scegli» conferma il termine già ricorrente (conteggio 3).
        glossary.choose("s", "pannello del consumo", panel);
        glossary.choose("s", "tabella del consumo", file("tables.sql"));
        glossary.record(
            "s",
            "pannello dei dati",
            file("src/data.rs"),
            Origin::Resolution,
            Confidence::Confirmed,
        );

        let completions = glossary.complete("s", "PANN");
        let terms: Vec<&str> = completions.iter().map(|c| c.term.as_str()).collect();
        assert!(terms.contains(&"pannello del consumo"));
        assert!(terms.contains(&"pannello dei dati"));
        assert_eq!(completions[0].term, "pannello del consumo");
        assert_eq!(completions[1].term, "pannello dei dati");

        let by_word = glossary.complete("s", "consumo");
        assert!(by_word.iter().any(|c| c.term == "pannello del consumo"));
        assert!(by_word.iter().any(|c| c.term == "tabella del consumo"));
        assert!(by_word
            .iter()
            .all(|c| c.state == Confidence::Confirmed || c.term == "pannello del consumo"));
        assert!(glossary.complete("s", "").is_empty());
        assert!(glossary.complete("nessuna", "pann").is_empty());
    }

    #[test]
    fn mentions_find_bound_terms_in_text() {
        let mut glossary = Glossary::default();
        let usage = file("src/boundary/system/usage.rs");
        glossary.choose("s", "pannello del consumo", usage.clone());
        let found = glossary.mentions("s", "sistema il pannello del consumo");
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].destination, usage);
        assert!(glossary.mentions("s", "cambia la griglia").is_empty());
        assert!(glossary.mentions("altra", "il pannello del consumo").is_empty());
    }

    #[test]
    fn destination_kinds_and_text() {
        assert_eq!(file("src/x.rs").kind(), DestinationKind::File);
        let symbol = Destination::Symbol("usage_panel".into());
        assert_eq!(symbol.kind(), DestinationKind::Symbol);
        assert_eq!(symbol.text(), "usage_panel");
        assert_eq!(
            Destination::Label("Consumo".into()).kind(),
            DestinationKind::Label
        );
        assert_eq!(
            Destination::Table("sessioni".into()).kind(),
            DestinationKind::Table
        );
    }

    #[test]
    fn ignores_empty_records() {
        let mut glossary = Glossary::default();
        assert_eq!(
            glossary.record(
                "s",
                "il",
                file("x.rs"),
                Origin::Resolution,
                Confidence::Probable
            ),
            None
        );
        assert_eq!(
            glossary.record(
                "s",
                "pannello",
                file("  "),
                Origin::Resolution,
                Confidence::Probable
            ),
            None
        );
        assert!(glossary.is_empty());
        let _ = glossary.record("s", "pannello", file("x.rs"), Origin::Resolution, Confidence::Probable);
        assert!(!glossary.is_empty());
    }
}
