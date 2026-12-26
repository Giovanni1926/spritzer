//! Gruppi, priorità e presentazione delle note del Prompt Cleaner (#202).
//!
//! Ogni nota porta una famiglia stabile, scelta da chi la produce; da famiglia e gravità si
//! ricavano il gruppo (Da decidere, Consigli, Ortografia, Informazioni) e l'ordine nel gruppo,
//! poi la posizione nel testo. Questo modulo è puro: non conosce la vista né `PromptNote`, riceve
//! solo i metadati delle note ([`Meta`]) e restituisce indici e righe.
//!
//! Le altre regole sono quelle della scheda «Revisione» (STUDIO-PROMPT-CLEANER.md): più consigli
//! della stessa famiglia sono una riga sola con il numero, i consigli oltre il quinto restano
//! dietro «Mostra altri N», un consiglio che cade tutto dentro una cosa da decidere sulla stessa
//! parola aspetta che quella sia risolta, e risolta una nota si passa alla successiva nell'ordine
//! del pannello.

use crate::entity::i18n::Lang;
use std::cmp::Ordering;
use std::ops::Range;
use std::time::{Duration, Instant};

/// Numero di consigli mostrati all'apertura della scheda «Revisione».
pub const MAX_ADVICE: usize = 5;

/// I quattro gruppi del pannello, nell'ordine in cui compaiono.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Group {
    Decide,
    Advice,
    Spelling,
    Info,
}

impl Group {
    /// Titolo del gruppo nella lingua dell'interfaccia.
    pub fn label(self, lang: Lang) -> &'static str {
        match (self, lang) {
            (Group::Decide, Lang::It) => "Da decidere",
            (Group::Decide, Lang::En) => "To decide",
            (Group::Advice, Lang::It) => "Consigli",
            (Group::Advice, Lang::En) => "Suggestions",
            (Group::Spelling, Lang::It) => "Ortografia",
            (Group::Spelling, Lang::En) => "Spelling",
            (Group::Info, Lang::It) => "Informazioni",
            (Group::Info, Lang::En) => "Information",
        }
    }
}

/// Gravità della nota, come la vede la vista: informativa, consiglio, avviso.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Severity {
    Info,
    Suggestion,
    Warning,
}

/// Famiglia stabile di una nota: la sceglie chi produce la nota, non si ricava dal titolo.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Family {
    // Da decidere.
    FileRiferimento,
    CopiaIstruzioni,
    TermineAltrove,
    Variabile,
    FileNonSalvato,
    OperazioneRischiosa,
    AffermazioneSmentita,
    TabellaInesistente,
    MaterialeTagliato,
    VincoloProgetto,
    /// Due richieste che non possono valere insieme (analisi della prosa).
    ContrastoRichieste,
    // Consigli.
    /// Pronome senza niente a cui riferirsi (analisi della prosa).
    RiferimentoOrfano,
    /// Due richieste che dicono la stessa cosa (analisi della prosa).
    RipetizioneRichieste,
    /// Frase che non c'entra col resto (analisi della prosa).
    FraseEstranea,
    VerificaAssente,
    SessioneNuova,
    NotaPassaggio,
    CaselleMancanti,
    RispostaDomanda,
    ConsegnaBranchCondiviso,
    DivisioneLavoro,
    FileProbabile,
    Contraddizioni,
    VerbiVaghi,
    RequisitiAttenuati,
    RichiesteSparse,
    FormaRisposta,
    MaterialeNonDelimitato,
    Negazioni,
    FormuleAVuoto,
    Enfasi,
    TabelleNonCollegate,
    Link,
    BudgetProgetto,
    VincoliNonValidi,
    FileGrande,
    RegolaPercorsi,
    // Ortografia.
    ParolaSconosciuta,
    DoppieMaiuscole,
    SpazioPunteggiatura,
    Apostrofo,
    // Informazioni.
    ConnessioneUsata,
    AffermazioneConfermata,
    DatiPersonali,
    IstruzioniMateriale,
    RaggioAzione,
    StimaCompito,
    TestoRipetuto,
    ConflittoIstruzioni,
    PesoIstruzioni,
    RiferimentiIstruzioni,
    // Menzione già risolta: non sta nell'elenco delle note, ha un gruppo solo per completezza.
    Menzione,
}

impl Family {
    /// Tutte le famiglie, per i test di copertura della tabella famiglia → gruppo.
    pub const ALL: &'static [Family] = &[
        Family::FileRiferimento,
        Family::CopiaIstruzioni,
        Family::TermineAltrove,
        Family::Variabile,
        Family::FileNonSalvato,
        Family::OperazioneRischiosa,
        Family::AffermazioneSmentita,
        Family::TabellaInesistente,
        Family::MaterialeTagliato,
        Family::VincoloProgetto,
        Family::ContrastoRichieste,
        Family::RiferimentoOrfano,
        Family::RipetizioneRichieste,
        Family::FraseEstranea,
        Family::VerificaAssente,
        Family::SessioneNuova,
        Family::NotaPassaggio,
        Family::CaselleMancanti,
        Family::RispostaDomanda,
        Family::ConsegnaBranchCondiviso,
        Family::DivisioneLavoro,
        Family::FileProbabile,
        Family::Contraddizioni,
        Family::VerbiVaghi,
        Family::RequisitiAttenuati,
        Family::RichiesteSparse,
        Family::FormaRisposta,
        Family::MaterialeNonDelimitato,
        Family::Negazioni,
        Family::FormuleAVuoto,
        Family::Enfasi,
        Family::TabelleNonCollegate,
        Family::Link,
        Family::BudgetProgetto,
        Family::VincoliNonValidi,
        Family::FileGrande,
        Family::RegolaPercorsi,
        Family::ParolaSconosciuta,
        Family::DoppieMaiuscole,
        Family::SpazioPunteggiatura,
        Family::Apostrofo,
        Family::ConnessioneUsata,
        Family::AffermazioneConfermata,
        Family::DatiPersonali,
        Family::IstruzioniMateriale,
        Family::RaggioAzione,
        Family::StimaCompito,
        Family::TestoRipetuto,
        Family::ConflittoIstruzioni,
        Family::PesoIstruzioni,
        Family::RiferimentiIstruzioni,
        Family::Menzione,
    ];

    /// Gruppo della nota: la tavola famiglia → gruppo di STUDIO-PROMPT-CLEANER.md.
    ///
    /// La gravità decide per le note che possono essere una cosa da decidere, un consiglio o
    /// un'informazione (variabile, operazione rischiosa) e per i file di istruzioni, dove gli
    /// avvisi vanno in «Da decidere», i suggerimenti in «Consigli» e i pesi in «Informazioni».
    pub fn group(self, severity: Severity) -> Group {
        match self {
            Family::FileRiferimento
            | Family::TermineAltrove
            | Family::FileNonSalvato
            | Family::AffermazioneSmentita
            | Family::TabellaInesistente
            | Family::MaterialeTagliato
            | Family::VincoloProgetto => Group::Decide,
            Family::Variabile => match severity {
                Severity::Info => Group::Info,
                Severity::Suggestion | Severity::Warning => Group::Decide,
            },
            Family::OperazioneRischiosa | Family::ContrastoRichieste => match severity {
                Severity::Info => Group::Info,
                Severity::Suggestion => Group::Advice,
                Severity::Warning => Group::Decide,
            },
            Family::CopiaIstruzioni | Family::FileGrande | Family::RegolaPercorsi | Family::PesoIstruzioni | Family::RiferimentiIstruzioni => {
                match severity {
                    Severity::Info => Group::Info,
                    Severity::Suggestion => Group::Advice,
                    Severity::Warning => Group::Decide,
                }
            }
            Family::VerificaAssente
            | Family::SessioneNuova
            | Family::NotaPassaggio
            | Family::CaselleMancanti
            | Family::RispostaDomanda
            | Family::ConsegnaBranchCondiviso
            | Family::DivisioneLavoro
            | Family::FileProbabile
            | Family::Contraddizioni
            | Family::VerbiVaghi
            | Family::RequisitiAttenuati
            | Family::RichiesteSparse
            | Family::FormaRisposta
            | Family::MaterialeNonDelimitato
            | Family::Negazioni
            | Family::FormuleAVuoto
            | Family::Enfasi
            | Family::TabelleNonCollegate
            | Family::Link
            | Family::BudgetProgetto
            | Family::VincoliNonValidi
            | Family::RiferimentoOrfano
            | Family::RipetizioneRichieste
            | Family::FraseEstranea => Group::Advice,
            Family::ParolaSconosciuta
            | Family::DoppieMaiuscole
            | Family::SpazioPunteggiatura
            | Family::Apostrofo => Group::Spelling,
            Family::ConnessioneUsata
            | Family::AffermazioneConfermata
            | Family::DatiPersonali
            | Family::IstruzioniMateriale
            | Family::RaggioAzione
            | Family::StimaCompito
            | Family::TestoRipetuto
            | Family::ConflittoIstruzioni
            | Family::Menzione => Group::Info,
        }
    }

    /// Famiglia di stile (verbi vaghi, requisiti attenuati, richieste sparse, enfasi, negazioni,
    /// formule a vuoto): non ha segno nel testo né simbolo nel margine finché la nota non si apre.
    pub fn is_style(self) -> bool {
        matches!(
            self,
            Family::VerbiVaghi
                | Family::RequisitiAttenuati
                | Family::Enfasi
                | Family::Negazioni
                | Family::FormuleAVuoto
                | Family::RichiesteSparse
        )
    }

    /// La famiglia è dell'ortografia: il menu della nota offre «Aggiungi al dizionario» per una
    /// parola sconosciuta.
    pub fn is_spelling(self) -> bool {
        matches!(
            self,
            Family::ParolaSconosciuta | Family::DoppieMaiuscole | Family::SpazioPunteggiatura | Family::Apostrofo
        )
    }

    /// Ordine dentro il gruppo (prima i numeri più bassi), poi la posizione nel testo.
    pub fn rank(self, severity: Severity) -> usize {
        match self {
            Family::FileRiferimento => 0,
            Family::CopiaIstruzioni => match self.group(severity) {
                Group::Decide => 1,
                Group::Advice => 24,
                _ => 12,
            },
            Family::TermineAltrove => 2,
            Family::Variabile => match self.group(severity) {
                Group::Decide => 3,
                _ => 0,
            },
            Family::FileNonSalvato => 4,
            Family::OperazioneRischiosa => match self.group(severity) {
                Group::Decide => 5,
                Group::Advice => 8,
                _ => 2,
            },
            Family::AffermazioneSmentita => 6,
            Family::TabellaInesistente => 7,
            Family::MaterialeTagliato => 8,
            Family::VincoloProgetto => 9,
            Family::FileGrande => match self.group(severity) {
                Group::Decide => 10,
                Group::Info => 13,
                _ => 22,
            },
            Family::RegolaPercorsi => match self.group(severity) {
                Group::Decide => 11,
                Group::Info => 14,
                _ => 23,
            },
            Family::PesoIstruzioni => match self.group(severity) {
                Group::Decide => 12,
                Group::Advice => 25,
                _ => 10,
            },
            Family::RiferimentiIstruzioni => match self.group(severity) {
                Group::Decide => 13,
                Group::Advice => 26,
                _ => 11,
            },
            Family::ContrastoRichieste => match self.group(severity) {
                Group::Decide => 14,
                _ => 9,
            },
            Family::RiferimentoOrfano => 9,
            Family::RipetizioneRichieste => 27,
            Family::FraseEstranea => 28,
            Family::VerificaAssente => 0,
            Family::SessioneNuova => 1,
            Family::NotaPassaggio => 2,
            Family::CaselleMancanti => 3,
            Family::RispostaDomanda => 4,
            Family::ConsegnaBranchCondiviso => 5,
            Family::DivisioneLavoro => 6,
            Family::FileProbabile => 7,
            Family::Contraddizioni => 9,
            Family::VerbiVaghi => 10,
            Family::RequisitiAttenuati => 11,
            Family::RichiesteSparse => 12,
            Family::FormaRisposta => 13,
            Family::MaterialeNonDelimitato => 14,
            Family::Negazioni => 15,
            Family::FormuleAVuoto => 16,
            Family::Enfasi => 17,
            Family::TabelleNonCollegate => 18,
            Family::Link => 19,
            Family::BudgetProgetto => 20,
            Family::VincoliNonValidi => 21,
            Family::ParolaSconosciuta => 0,
            Family::DoppieMaiuscole => 1,
            Family::SpazioPunteggiatura => 2,
            Family::Apostrofo => 3,
            Family::ConnessioneUsata => 1,
            Family::AffermazioneConfermata => 3,
            Family::DatiPersonali => 4,
            Family::IstruzioniMateriale => 5,
            Family::RaggioAzione => 6,
            Family::StimaCompito => 7,
            Family::TestoRipetuto => 8,
            Family::ConflittoIstruzioni => 9,
            Family::Menzione => 15,
        }
    }
}

/// Metadati minimi di una nota per il riordino e la presentazione.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Meta {
    pub family: Family,
    pub severity: Severity,
    pub range: Range<usize>,
}

impl Meta {
    pub fn new(family: Family, severity: Severity, range: Range<usize>) -> Self {
        Self { family, severity, range }
    }

    pub fn group(&self) -> Group {
        self.family.group(self.severity)
    }

    pub fn rank(&self) -> usize {
        self.family.rank(self.severity)
    }
}

/// Confronto fra due note: gruppo, ordine della famiglia nel gruppo, posizione nel testo.
pub fn compare(a: &Meta, b: &Meta) -> Ordering {
    (a.group(), a.rank(), a.range.start, a.range.end).cmp(&(b.group(), b.rank(), b.range.start, b.range.end))
}

/// Indici delle note nell'ordine del pannello. L'ordinamento è stabile: a parità di gruppo,
/// famiglia e posizione resta l'ordine di arrivo.
pub fn order_indices(metas: &[Meta]) -> Vec<usize> {
    let mut order: Vec<usize> = (0..metas.len()).collect();
    order.sort_by(|&a, &b| compare(&metas[a], &metas[b]));
    order
}

/// Vero se il consiglio `index` cade tutto dentro una cosa da decidere sulla stessa parola: in
/// quel caso resta nascosto finché la cosa da decidere non è risolta. Un contrasto copre una frase
/// intera, non una parola: non nasconde e non si nasconde.
pub fn hidden_by_decision(metas: &[Meta], index: usize) -> bool {
    let Some(meta) = metas.get(index) else { return false };
    if meta.group() != Group::Advice || meta.range.start >= meta.range.end || meta.family == Family::ContrastoRichieste {
        return false;
    }
    metas.iter().enumerate().any(|(j, other)| {
        j != index
            && other.group() == Group::Decide
            && other.family != Family::ContrastoRichieste
            && other.range.start <= meta.range.start
            && meta.range.end <= other.range.end
    })
}

/// Una riga del pannello: più consigli della stessa famiglia stanno nella stessa riga con il
/// numero; le altre note stanno da sole.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub family: Family,
    pub group: Group,
    /// Indici delle note nella riga, nell'ordine del pannello (per un consiglio unito, nell'ordine
    /// del testo).
    pub indices: Vec<usize>,
}

impl Row {
    /// Numero di note unite nella riga («Verbo vago ×3»).
    pub fn count(&self) -> usize {
        self.indices.len()
    }
}

/// Disposizione completa delle note: righe ordinate e unite, indici nascosti perché coperti da
/// una cosa da decidere, e quanti consigli restano oltre i primi [`MAX_ADVICE`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Arrangement {
    pub rows: Vec<Row>,
    /// Indici delle note nascoste (consigli coperti da una cosa da decidere).
    pub hidden: Vec<usize>,
    /// Righe di consigli oltre le prime [`MAX_ADVICE`], dietro «Mostra altri N».
    pub more_advice: usize,
}

impl Arrangement {
    /// Consigli mostrati all'apertura (al massimo [`MAX_ADVICE`] righe).
    pub fn shown_advice(&self) -> usize {
        self.rows.iter().filter(|r| r.group == Group::Advice).count().min(MAX_ADVICE)
    }

    /// Note consigli racchiuse nelle righe mostrate all'apertura.
    pub fn shown_advice_notes(&self) -> usize {
        self.rows
            .iter()
            .filter(|r| r.group == Group::Advice)
            .take(MAX_ADVICE)
            .map(Row::count)
            .sum()
    }
}

/// Dispone le note: toglie i consigli coperti da una cosa da decidere, ordina le rimanenti e unisce
/// i consigli della stessa famiglia in una riga.
pub fn arrange(metas: &[Meta]) -> Arrangement {
    let hidden: Vec<usize> = (0..metas.len()).filter(|&i| hidden_by_decision(metas, i)).collect();
    let order: Vec<usize> = order_indices(metas).into_iter().filter(|i| !hidden.contains(i)).collect();
    let mut rows: Vec<Row> = Vec::new();
    for i in order {
        let m = &metas[i];
        let group = m.group();
        if group == Group::Advice
            && let Some(last) = rows.last_mut()
            && last.group == Group::Advice
            && last.family == m.family
        {
            last.indices.push(i);
            continue;
        }
        rows.push(Row { family: m.family, group, indices: vec![i] });
    }
    let advice_rows = rows.iter().filter(|r| r.group == Group::Advice).count();
    let more_advice = advice_rows.saturating_sub(MAX_ADVICE);
    Arrangement { rows, hidden, more_advice }
}

/// Prima nota visibile dopo la nota `resolved` nell'ordine del pannello; `None` a fine elenco.
/// A fine di un gruppo si passa alla prima del gruppo successivo.
pub fn next_after(metas: &[Meta], resolved: usize) -> Option<usize> {
    let arrangement = arrange(metas);
    let sequence: Vec<usize> = arrangement.rows.iter().flat_map(|r| r.indices.iter().copied()).collect();
    let pos = sequence.iter().position(|&i| i == resolved)?;
    sequence.get(pos + 1).copied()
}

/// Prima nota visibile dell'elenco che, nell'ordine del pannello, viene dopo la nota risolta
/// `anchor` (che può non esserci più nell'elenco nuovo). A fine di un gruppo si passa al primo
/// del gruppo successivo; a fine elenco `None`.
pub fn next_after_meta(metas: &[Meta], anchor: &Meta) -> Option<usize> {
    let arrangement = arrange(metas);
    arrangement
        .rows
        .iter()
        .flat_map(|r| r.indices.iter().copied())
        .find(|&i| compare(&metas[i], anchor) == Ordering::Greater)
}

/// Indice della nota precedente visibile prima di `from`, a giro; per `Alt+Su`/`Alt+Giù`.
pub fn step_visible(metas: &[Meta], from: Option<usize>, forward: bool) -> Option<usize> {
    let arrangement = arrange(metas);
    let sequence: Vec<usize> = arrangement.rows.iter().flat_map(|r| r.indices.iter().copied()).collect();
    if sequence.is_empty() {
        return None;
    }
    match (from.and_then(|i| sequence.iter().position(|&x| x == i)), forward) {
        (Some(p), true) => sequence.get((p + 1) % sequence.len()).copied(),
        (Some(p), false) => sequence.get((p + sequence.len() - 1) % sequence.len()).copied(),
        (None, true) => sequence.first().copied(),
        (None, false) => sequence.last().copied(),
    }
}

/// Quanto aspettano le note nuove sulla frase in corso senza scrivere (ms).
pub const HOLD_MS: u32 = 2000;
/// Dopo quanto dall'ultima modifica chi scrive si considera fermo, e partono le ricerche che leggono
/// tutto il progetto o usano il modello (ms).
pub const SETTLE_MS: u32 = 700;

/// Caratteri che chiudono una frase.
fn is_terminator(c: char) -> bool {
    matches!(c, '.' | '!' | '?' | '\n' | '\r')
}

/// Abbreviazioni comuni che finiscono con il punto: il punto non chiude la frase.
fn is_abbreviation(word: &str) -> bool {
    let w = word.trim_matches(|c: char| !c.is_alphanumeric() && c != '.');
    if w.is_empty() {
        return false;
    }
    // Iniziale singola: «G. Rossi», «v. 3».
    if w.chars().count() == 1 && w.chars().all(|c| c.is_alphabetic()) {
        return true;
    }
    matches!(
        w.to_lowercase().as_str(),
        "es" | "ecc"
            | "sig"
            | "sigg"
            | "dott"
            | "ing"
            | "prof"
            | "avv"
            | "art"
            | "vol"
            | "pag"
            | "pagg"
            | "fig"
            | "tab"
            | "cfr"
            | "vs"
            | "etc"
            | "e.g"
            | "i.e"
            | "n"
            | "num"
            | "tel"
            | "ca"
            | "min"
            | "max"
            | "al"
            | "circ"
            | "sez"
            | "cap"
            | "par"
            | "ord"
            | "ed"
            | "ediz"
            | "trad"
            | "sec"
            | "sen"
            | "on"
    )
}

/// Vero se il punto in `i` chiude davvero una frase: no dentro percorsi, versioni, numeri,
/// ellissi o abbreviazioni come `es.` e `sig.`.
fn is_sentence_dot(text: &str, i: usize) -> bool {
    let after = text[i + 1..].chars().next();
    if after.is_some_and(|c| c.is_alphanumeric() || matches!(c, '_' | '.' | '-' | '/' | '\\' | '@' | ':')) {
        return false;
    }
    if text[..i].chars().next_back() == Some('.') {
        return false;
    }
    let start = text[..i]
        .char_indices()
        .rev()
        .take_while(|(_, c)| !c.is_whitespace() && !matches!(c, '(' | '[' | '"' | '\'' | '«' | '“'))
        .map(|(j, _)| j)
        .last()
        .unwrap_or(i);
    !is_abbreviation(&text[start..i])
}

/// Vero se il carattere in `i` separa due frasi.
fn is_sentence_boundary(text: &str, i: usize, c: char) -> bool {
    match c {
        '.' => is_sentence_dot(text, i),
        '!' | '?' | '\n' => true,
        // In CRLF il confine è il \n, non il \r.
        '\r' => text[i + 1..].chars().next() != Some('\n'),
        _ => false,
    }
}

/// Frase in corso che contiene il cursore (byte): dall'ultimo `.`, `!`, `?` o a capo prima
/// del cursore fino al successivo (o alla fine del testo). Punti in percorsi (`sql.rs`),
/// versioni, ellissi e abbreviazioni non chiudono la frase. L'intervallo include il
/// terminatore finale quando c'è.
pub fn current_sentence(text: &str, cursor: usize) -> Range<usize> {
    let mut cursor = cursor.min(text.len());
    while cursor > 0 && !text.is_char_boundary(cursor) {
        cursor -= 1;
    }
    let mut start = 0;
    let mut end = text.len();
    for (i, c) in text.char_indices() {
        if !is_terminator(c) || !is_sentence_boundary(text, i, c) {
            continue;
        }
        let after = i + c.len_utf8();
        if after <= cursor {
            start = after;
        } else {
            end = after;
            break;
        }
    }
    // Gli spazi subito dopo il terminatore non fanno parte della frase nuova.
    while start < cursor {
        match text[start..].chars().next() {
            Some(c @ (' ' | '\t')) => start += c.len_utf8(),
            _ => break,
        }
    }
    start..end
}

/// Vero se l'intervallo della nota tocca la frase in corso. Una nota senza intervallo (un
/// avviso puntuale) tocca la frase se il suo punto ci sta dentro.
pub fn touches_sentence(range: &Range<usize>, sentence: &Range<usize>) -> bool {
    if sentence.start == sentence.end {
        return range.start <= sentence.start && sentence.start <= range.end;
    }
    if range.start == range.end {
        return sentence.start <= range.start && range.start <= sentence.end;
    }
    range.start < sentence.end && sentence.start < range.end
}

/// Chiave stabile di una nota a vista: famiglia, gravità, titolo e testo segnalato. Una nota
/// con la stessa chiave resta a vista anche dopo una modifica; se il testo cambia è nuova.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NoteKey {
    pub family: Family,
    pub severity: Severity,
    pub title: String,
    pub excerpt: String,
}

impl NoteKey {
    pub fn new(family: Family, severity: Severity, title: impl Into<String>, excerpt: impl Into<String>) -> Self {
        Self { family, severity, title: title.into(), excerpt: excerpt.into() }
    }
}

/// Nota candidata al trattenimento: intervallo nel testo e chiave stabile.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Candidate {
    pub range: Range<usize>,
    /// L'altra frase di una nota che ne riguarda due.
    pub other: Option<Range<usize>>,
    pub key: NoteKey,
}

impl Candidate {
    pub fn new(range: Range<usize>, key: NoteKey) -> Self {
        Self { range, other: None, key }
    }

    /// La nota riguarda anche la frase `other`: aspetta mentre si scrive in una delle due.
    pub fn with_other(self, other: Option<Range<usize>>) -> Self {
        Self { other, ..self }
    }

    fn touches(&self, sentence: &Range<usize>) -> bool {
        touches_sentence(&self.range, sentence) || self.other.as_ref().is_some_and(|o| touches_sentence(o, sentence))
    }
}

/// Esito del trattenimento: indici delle note da mostrare subito e di quelle in attesa.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Hold {
    pub shown: Vec<usize>,
    pub held: Vec<usize>,
}

/// Decide quali note mostrare: con `release` tutte; altrimenti una nota nuova che tocca la
/// frase in corso aspetta, mentre una già a vista (stessa chiave) resta e una fuori dalla
/// frase si vede subito.
pub fn hold_on_sentence(
    candidates: &[Candidate],
    sentence: &Range<usize>,
    visible: &[NoteKey],
    release: bool,
) -> Hold {
    let mut shown = Vec::new();
    let mut held = Vec::new();
    for (i, candidate) in candidates.iter().enumerate() {
        if release || !candidate.touches(sentence) || visible.contains(&candidate.key) {
            shown.push(i);
        } else {
            held.push(i);
        }
    }
    Hold { shown, held }
}

/// Note trattenute sulla frase in corso: la frase che le tocca e le loro chiavi.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Pending {
    pub sentence: Range<usize>,
    pub keys: Vec<NoteKey>,
}

impl Pending {
    pub fn new(sentence: Range<usize>, keys: Vec<NoteKey>) -> Self {
        Self { sentence, keys }
    }

    /// Vero se c'è almeno una nota in attesa.
    pub fn waiting(&self) -> bool {
        !self.keys.is_empty()
    }

    /// Vero se il cursore è uscito dalla frase in attesa (testo invariato).
    pub fn left(&self, text: &str, cursor: usize) -> bool {
        self.waiting() && current_sentence(text, cursor) != self.sentence
    }
}

/// Ritardo del timer di attesa, dato il tempo passato dall'ultima modifica: ciò che resta della
/// pausa (almeno 1 ms); spento se non c'è nessuna nota in attesa.
pub fn hold_timer_delay(pending: Option<&Pending>, since_edit: Duration) -> Option<u32> {
    let since = u32::try_from(since_edit.as_millis()).unwrap_or(u32::MAX);
    pending.filter(|p| p.waiting()).map(|_| HOLD_MS.saturating_sub(since).max(1))
}

/// Lunghezza totale degli intervalli incollati.
pub fn pasted_len(ranges: &[Range<usize>]) -> usize {
    ranges.iter().map(Range::len).sum()
}

/// Decide se l'analisi mostra subito tutte le note: quando è chiesto (`force`, per invio, pesi,
/// apertura) o quando c'è un incollato nuovo (la lunghezza degli intervalli incollati cresce).
/// Restituisce anche la nuova lunghezza da ricordare.
pub fn release_for_analysis(force: bool, pasted_before: usize, pasted: &[Range<usize>]) -> (bool, usize) {
    let total = pasted_len(pasted);
    (force || total > pasted_before, total)
}

/// Stato delle note a vista e di quelle trattenute sulla frase in corso.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HoldState {
    pub visible: Vec<NoteKey>,
    pub pending: Option<Pending>,
    /// Ultima versione del testo vista e quando: la pausa si conta da lì.
    edit: Option<(u64, Instant)>,
    /// Versione del testo le cui note sono già state rilasciate.
    released: Option<u64>,
}

impl HoldState {
    /// Segna la modifica che ha portato il testo alla versione `version`. Una versione già vista
    /// non sposta l'inizio della pausa.
    pub fn edited(&mut self, version: u64, now: Instant) {
        if self.edit.is_none_or(|(v, _)| v != version) {
            self.edit = Some((version, now));
        }
    }

    /// Decide se l'analisi della versione `version` mostra tutte le note: quando è chiesto
    /// (`force`), quando le note di questa versione erano già uscite o quando la pausa dall'ultima
    /// modifica è finita. Così un dato arrivato in sottofondo non libera le note in attesa e non
    /// rinvia la loro uscita.
    pub fn release_for(&mut self, version: u64, force: bool, now: Instant) -> bool {
        self.edited(version, now);
        let release = force
            || self.released == Some(version)
            || self.since_edit(now) >= Duration::from_millis(u64::from(HOLD_MS));
        if release {
            self.released = Some(version);
        }
        release
    }

    /// Quello che manca perché chi scrive si sia fermato davvero ([`SETTLE_MS`] dall'ultima modifica);
    /// `None` se è già fermo. Una pausa fra due parole non basta.
    pub fn settle_left(&self, now: Instant) -> Option<u32> {
        self.edit?;
        let since = u32::try_from(self.since_edit(now).as_millis()).unwrap_or(u32::MAX);
        (since < SETTLE_MS).then(|| SETTLE_MS - since)
    }

    fn since_edit(&self, now: Instant) -> Duration {
        self.edit.map_or(Duration::ZERO, |(_, at)| now.saturating_duration_since(at))
    }

    /// Applica il trattenimento alle note candidate e aggiorna lo stato: le note a vista sono
    /// quelle mostrate in questo giro, quelle in attesa sono le nuove sulla frase in corso.
    pub fn apply(&mut self, candidates: &[Candidate], text: &str, cursor: usize, release: bool) -> Hold {
        let sentence = current_sentence(text, cursor);
        let hold = hold_on_sentence(candidates, &sentence, &self.visible, release);
        let keys_of = |indices: &[usize]| -> Vec<NoteKey> {
            indices.iter().filter_map(|&i| candidates.get(i).map(|c| c.key.clone())).collect()
        };
        self.visible = keys_of(&hold.shown);
        let pending_keys = keys_of(&hold.held);
        self.pending = if pending_keys.is_empty() { None } else { Some(Pending::new(sentence, pending_keys)) };
        hold
    }

    /// Ritardo del timer di attesa da armare, se c'è una nota in attesa.
    pub fn timer_delay(&self, now: Instant) -> Option<u32> {
        hold_timer_delay(self.pending.as_ref(), self.since_edit(now))
    }

    /// Quello che resta della pausa dall'ultima modifica, per chi aspetta senza una nota sua.
    pub fn pause_left(&self, now: Instant) -> u32 {
        let since = u32::try_from(self.since_edit(now).as_millis()).unwrap_or(u32::MAX);
        HOLD_MS.saturating_sub(since).max(1)
    }

    /// Vero se il cursore è uscito dalla frase delle note in attesa.
    pub fn left(&self, text: &str, cursor: usize) -> bool {
        self.pending.as_ref().is_some_and(|p| p.left(text, cursor))
    }

    /// Azzera note a vista, note in attesa e pausa (apertura della finestra, file nuovo).
    pub fn clear(&mut self) {
        *self = Self::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn meta(family: Family, severity: Severity, range: Range<usize>) -> Meta {
        Meta::new(family, severity, range)
    }

    #[test]
    fn settling_counts_from_the_last_edit() {
        let start = Instant::now();
        let at = |ms: u64| start + Duration::from_millis(ms);
        let mut hold = HoldState::default();
        assert_eq!(hold.settle_left(start), None, "nessuna modifica: niente da aspettare");
        hold.edited(1, at(0));
        assert_eq!(hold.settle_left(at(300)), Some(SETTLE_MS - 300));
        // Un tasto nuovo ricomincia la pausa, la stessa versione no.
        hold.edited(1, at(400));
        assert_eq!(hold.settle_left(at(400)), Some(SETTLE_MS - 400));
        hold.edited(2, at(500));
        assert_eq!(hold.settle_left(at(600)), Some(SETTLE_MS - 100));
        assert_eq!(hold.settle_left(at(500 + u64::from(SETTLE_MS))), None);
    }

    #[test]
    fn every_family_has_a_group_and_a_label() {
        for &family in Family::ALL {
            for severity in [Severity::Info, Severity::Suggestion, Severity::Warning] {
                let group = family.group(severity);
                assert!(!group.label(Lang::It).is_empty(), "{family:?}");
                assert!(!group.label(Lang::En).is_empty(), "{family:?}");
                // L'ordine è definito in ogni gruppo in cui la famiglia può cadere.
                let _ = family.rank(severity);
            }
        }
    }

    #[test]
    fn the_study_table_maps_families_to_groups() {
        use Family::*;
        use Group::*;
        use Severity::{Suggestion, Warning};
        let cases = [
            (FileRiferimento, Suggestion, Decide),
            (TermineAltrove, Warning, Decide),
            (Variabile, Warning, Decide),
            (Variabile, Suggestion, Decide),
            (Variabile, Severity::Info, Info),
            (FileNonSalvato, Warning, Decide),
            (OperazioneRischiosa, Warning, Decide),
            (OperazioneRischiosa, Suggestion, Advice),
            (OperazioneRischiosa, Severity::Info, Info),
            (AffermazioneSmentita, Warning, Decide),
            (TabellaInesistente, Warning, Decide),
            (MaterialeTagliato, Warning, Decide),
            (VincoloProgetto, Warning, Decide),
            (VerificaAssente, Suggestion, Advice),
            (SessioneNuova, Suggestion, Advice),
            (NotaPassaggio, Suggestion, Advice),
            (CaselleMancanti, Suggestion, Advice),
            (ConsegnaBranchCondiviso, Warning, Advice),
            (DivisioneLavoro, Severity::Info, Advice),
            (FileProbabile, Suggestion, Advice),
            (Contraddizioni, Suggestion, Advice),
            (VerbiVaghi, Suggestion, Advice),
            (RequisitiAttenuati, Suggestion, Advice),
            (RichiesteSparse, Suggestion, Advice),
            (FormaRisposta, Suggestion, Advice),
            (MaterialeNonDelimitato, Suggestion, Advice),
            (Negazioni, Suggestion, Advice),
            (FormuleAVuoto, Suggestion, Advice),
            (Enfasi, Suggestion, Advice),
            (TabelleNonCollegate, Suggestion, Advice),
            (Link, Warning, Advice),
            (BudgetProgetto, Suggestion, Advice),
            (VincoliNonValidi, Warning, Advice),
            (ParolaSconosciuta, Suggestion, Spelling),
            (DoppieMaiuscole, Suggestion, Spelling),
            (SpazioPunteggiatura, Suggestion, Spelling),
            (Apostrofo, Suggestion, Spelling),
            (ConnessioneUsata, Severity::Info, Info),
            (AffermazioneConfermata, Suggestion, Info),
            (DatiPersonali, Severity::Info, Info),
            (IstruzioniMateriale, Warning, Info),
            (RaggioAzione, Severity::Info, Info),
            (StimaCompito, Severity::Info, Info),
            (TestoRipetuto, Severity::Info, Info),
            (ConflittoIstruzioni, Severity::Info, Info),
        ];
        for (family, severity, expected) in cases {
            assert_eq!(family.group(severity), expected, "{family:?}/{severity:?}");
        }
    }

    #[test]
    fn spelling_families_are_recognized() {
        assert!(Family::ParolaSconosciuta.is_spelling());
        assert!(Family::Apostrofo.is_spelling());
        assert!(!Family::VerbiVaghi.is_spelling());
        assert!(!Family::FileNonSalvato.is_spelling());
    }

    #[test]
    fn style_families_are_recognized() {
        use Family::*;
        for family in [
            VerbiVaghi,
            RequisitiAttenuati,
            Enfasi,
            Negazioni,
            FormuleAVuoto,
            RichiesteSparse,
        ] {
            assert!(family.is_style(), "{family:?}");
        }
        for family in [
            Contraddizioni,
            Link,
            OperazioneRischiosa,
            VerificaAssente,
            ParolaSconosciuta,
            FileRiferimento,
            ConnessioneUsata,
        ] {
            assert!(!family.is_style(), "{family:?}");
        }
    }

    #[test]
    fn instructions_group_by_severity() {
        use Family::*;
        // Avvisi in Da decidere, suggerimenti in Consigli, pesi in Informazioni.
        assert_eq!(FileRiferimento.group(Severity::Warning), Group::Decide);
        assert_eq!(CopiaIstruzioni.group(Severity::Warning), Group::Decide);
        assert_eq!(CopiaIstruzioni.group(Severity::Suggestion), Group::Advice);
        assert_eq!(FileGrande.group(Severity::Suggestion), Group::Advice);
        assert_eq!(RegolaPercorsi.group(Severity::Suggestion), Group::Advice);
        assert_eq!(PesoIstruzioni.group(Severity::Info), Group::Info);
        assert_eq!(RiferimentiIstruzioni.group(Severity::Info), Group::Info);
    }

    #[test]
    fn order_puts_groups_then_families_then_text() {
        let metas = [
            meta(Family::Enfasi, Severity::Suggestion, 4..8),
            meta(Family::VerbiVaghi, Severity::Suggestion, 20..25),
            meta(Family::Apostrofo, Severity::Suggestion, 2..3),
            meta(Family::FileRiferimento, Severity::Warning, 30..35),
            meta(Family::Variabile, Severity::Info, 10..12),
            meta(Family::VerbiVaghi, Severity::Suggestion, 1..5),
            meta(Family::VerificaAssente, Severity::Warning, 0..0),
        ];
        let order = order_indices(&metas);
        let groups: Vec<Group> = order.iter().map(|&i| metas[i].group()).collect();
        assert_eq!(
            groups,
            [
                Group::Decide,
                Group::Advice,
                Group::Advice,
                Group::Advice,
                Group::Advice,
                Group::Spelling,
                Group::Info,
            ]
        );
        // Decide: FileRiferimento. Consigli: Verifica assente (rank 0), Verbi vaghi per testo
        // (rank 10), poi Enfasi (rank 17). Ortografia: Apostrofo. Informazioni: Variabile.
        assert_eq!(order, vec![3, 6, 5, 1, 0, 2, 4]);
    }

    #[test]
    fn merge_advice_of_the_same_family_into_one_row_with_count() {
        let metas = [
            meta(Family::VerbiVaghi, Severity::Suggestion, 10..15),
            meta(Family::VerbiVaghi, Severity::Suggestion, 2..7),
            meta(Family::Enfasi, Severity::Suggestion, 20..24),
            meta(Family::VerbiVaghi, Severity::Suggestion, 30..35),
            meta(Family::FileRiferimento, Severity::Warning, 0..1),
        ];
        let arranged = arrange(&metas);
        // FileRiferimento da solo; i tre verbi vaghi in una riga ordinata per testo; enfasi da sola.
        let rows: Vec<(Family, Vec<usize>)> =
            arranged.rows.iter().map(|r| (r.family, r.indices.clone())).collect();
        assert_eq!(
            rows,
            vec![
                (Family::FileRiferimento, vec![4]),
                (Family::VerbiVaghi, vec![1, 0, 3]),
                (Family::Enfasi, vec![2]),
            ]
        );
        assert_eq!(arranged.rows[1].count(), 3);
    }

    #[test]
    fn first_five_advice_rows_are_shown_and_the_rest_counted() {
        let metas: Vec<Meta> = [
            Family::VerbiVaghi,
            Family::Enfasi,
            Family::FormaRisposta,
            Family::Negazioni,
            Family::RichiesteSparse,
            Family::MaterialeNonDelimitato,
            Family::FormuleAVuoto,
        ]
        .into_iter()
        .enumerate()
        .map(|(i, f)| meta(f, Severity::Suggestion, i * 10..i * 10 + 2))
        .collect();
        let arranged = arrange(&metas);
        assert_eq!(arranged.rows.iter().filter(|r| r.group == Group::Advice).count(), 7);
        assert_eq!(arranged.shown_advice(), MAX_ADVICE);
        assert_eq!(arranged.more_advice, 2);
        assert_eq!(arranged.shown_advice_notes(), MAX_ADVICE);
    }

    #[test]
    fn advice_inside_a_decision_on_the_same_word_stays_hidden_until_resolved() {
        let decision = meta(Family::FileRiferimento, Severity::Warning, 0..5);
        let inside = meta(Family::VerbiVaghi, Severity::Suggestion, 1..4);
        let outside = meta(Family::Enfasi, Severity::Suggestion, 6..9);
        let metas = [decision.clone(), inside.clone(), outside.clone()];
        assert!(hidden_by_decision(&metas, 1));
        assert!(!hidden_by_decision(&metas, 2));
        let arranged = arrange(&metas);
        assert_eq!(arranged.hidden, vec![1]);
        assert!(arranged.rows.iter().all(|r| r.indices != vec![1]));
        // Risolta la cosa da decidere, il consiglio compare.
        let resolved = [inside.clone(), outside.clone()];
        assert!(!hidden_by_decision(&resolved, 0));
        let after = arrange(&resolved);
        assert!(after.hidden.is_empty());
        assert_eq!(after.rows.iter().map(|r| r.indices[0]).collect::<Vec<_>>(), vec![0, 1]);
    }

    #[test]
    fn next_note_crosses_group_and_stops_at_the_end() {
        let metas = [
            meta(Family::VerbiVaghi, Severity::Suggestion, 10..12),
            meta(Family::VerificaAssente, Severity::Warning, 0..0),
            meta(Family::FileRiferimento, Severity::Warning, 20..25),
            meta(Family::FileNonSalvato, Severity::Warning, 30..34),
            meta(Family::Enfasi, Severity::Suggestion, 1..2),
        ];
        // Ordine: FileRiferimento (2), FileNonSalvato (3), VerificaAssente (1), Verbi vaghi (0),
        // Enfasi (4).
        assert_eq!(next_after(&metas, 2), Some(3));
        // Fine gruppo «Da decidere» → inizio «Consigli».
        assert_eq!(next_after(&metas, 3), Some(1));
        assert_eq!(next_after(&metas, 1), Some(0));
        assert_eq!(next_after(&metas, 0), Some(4));
        // Fine elenco.
        assert_eq!(next_after(&metas, 4), None);
    }

    #[test]
    fn next_note_skips_a_hidden_advice() {
        let metas = [
            meta(Family::FileRiferimento, Severity::Warning, 0..5),
            meta(Family::VerbiVaghi, Severity::Suggestion, 1..4),
            meta(Family::Enfasi, Severity::Suggestion, 6..9),
        ];
        assert_eq!(next_after(&metas, 0), Some(2));
    }

    #[test]
    fn next_after_meta_follows_the_new_order_and_opens_unmasked_advice() {
        let anchor = meta(Family::FileRiferimento, Severity::Warning, 0..5);
        // Tolta la cosa da decidere, il consiglio prima nascosto è il successivo.
        let metas = [
            meta(Family::VerbiVaghi, Severity::Suggestion, 1..4),
            meta(Family::Enfasi, Severity::Suggestion, 6..9),
        ];
        assert_eq!(next_after_meta(&metas, &anchor), Some(0));
        let decide_first = meta(Family::FileRiferimento, Severity::Warning, 20..25);
        let decide_last = meta(Family::FileNonSalvato, Severity::Warning, 30..34);
        let advice_last = meta(Family::Enfasi, Severity::Suggestion, 6..9);
        let all = [
            meta(Family::VerbiVaghi, Severity::Suggestion, 1..4),
            decide_first.clone(),
            decide_last.clone(),
            advice_last.clone(),
        ];
        // Dentro «Da decidere» passa alla cosa successiva.
        assert_eq!(next_after_meta(&all, &decide_first), Some(2));
        // Fine gruppo «Da decidere» → primo «Consigli».
        assert_eq!(next_after_meta(&all, &decide_last), Some(0));
        // Fine elenco: nessuna nota successiva.
        assert_eq!(next_after_meta(&all, &advice_last), None);
        // Ortografia e Informazioni vengono dopo i Consigli, come nel pannello.
        let late = [
            meta(Family::ParolaSconosciuta, Severity::Suggestion, 0..3),
            meta(Family::FileRiferimento, Severity::Warning, 10..12),
        ];
        assert_eq!(next_after_meta(&late, &meta(Family::FileRiferimento, Severity::Warning, 10..12)), Some(0));
    }

    #[test]
    fn visible_steps_wrap_and_start_from_ends() {
        let metas = [
            meta(Family::Enfasi, Severity::Suggestion, 10..12),
            meta(Family::FileRiferimento, Severity::Warning, 0..4),
        ];
        assert_eq!(step_visible(&metas, None, true), Some(1));
        assert_eq!(step_visible(&metas, None, false), Some(0));
        assert_eq!(step_visible(&metas, Some(1), true), Some(0));
        assert_eq!(step_visible(&metas, Some(0), true), Some(1));
        assert_eq!(step_visible(&metas, Some(0), false), Some(1));
    }

    #[test]
    fn current_sentence_starts_ends_and_clamps_the_cursor() {
        let text = "Fai una cosa";
        assert_eq!(current_sentence(text, 0), 0..text.len());
        assert_eq!(current_sentence(text, text.len()), 0..text.len());
        assert_eq!(current_sentence(text, 5), 0..text.len());
        // Cursore oltre la fine o dentro un carattere multibyte: resta nel testo.
        assert_eq!(current_sentence(text, text.len() + 10), 0..text.len());
        let utf8 = "Perché sì";
        let mid = utf8.find('é').unwrap() + 1;
        assert!(!utf8.is_char_boundary(mid), "il cursore deve stare dentro il carattere multibyte");
        assert_eq!(current_sentence(utf8, mid), 0..utf8.len());
        assert_eq!(current_sentence("", 0), 0..0);
    }

    #[test]
    fn current_sentence_follows_newlines_and_punctuation() {
        let text = "prima riga\nseconda riga";
        assert_eq!(current_sentence(text, 3), 0..11);
        assert_eq!(current_sentence(text, 12), 11..text.len());
        // Dopo un a capo il cursore è nella riga nuova.
        assert_eq!(current_sentence(text, 11), 11..text.len());

        let text = "Uno. Due! Tre? Quattro";
        assert_eq!(current_sentence(text, 0), 0..4);
        assert_eq!(current_sentence(text, 6), 5..9);
        assert_eq!(current_sentence(text, 11), 10..14);
        assert_eq!(current_sentence(text, text.len()), 15..text.len());
    }

    #[test]
    fn dots_in_paths_versions_and_abbreviations_do_not_end_the_sentence() {
        let text = "Vedi sql.rs e apri es. il file. Poi chiudi subito";
        let first = current_sentence(text, 8);
        assert_eq!(&text[first.clone()], "Vedi sql.rs e apri es. il file.");
        assert!(first.end < text.len());
        let second = current_sentence(text, text.len());
        assert_eq!(text[second.clone()].trim(), "Poi chiudi subito");
        assert!(second.start >= first.end);

        // Abbreviazioni, iniziali, versioni ed ellissi non chiudono la frase.
        for text in [
            "Vedi sig. Rossi domani.",
            "Versione 1.2 pronta.",
            "Aspetta... forse oggi.",
            "Come dice G. Bianchi, va bene.",
            "Fai ecc. e poi dimmi.",
        ] {
            assert_eq!(current_sentence(text, 3), 0..text.len(), "{text}");
        }
    }

    #[test]
    fn new_note_on_current_sentence_waits_and_existing_note_stays() {
        let existing = Candidate::new(
            0..8,
            NoteKey::new(Family::VerbiVaghi, Severity::Suggestion, "Verbo vago", "Correggi"),
        );
        let fresh = Candidate::new(
            9..15,
            NoteKey::new(Family::ParolaSconosciuta, Severity::Suggestion, "Parola sconosciuta", "questo"),
        );
        let first = "Correggi questo errore";
        let mut state = HoldState::default();
        // Apertura o invio: la nota già presente si vede subito e resta a vista.
        let shown = state.apply(&[existing.clone()], first, first.len(), true);
        assert_eq!(shown.shown, vec![0]);
        assert!(shown.held.is_empty());
        assert_eq!(state.timer_delay(Instant::now()), None);

        // Nuova modifica nella stessa frase: la nuova aspetta, quella già a vista resta.
        let edited = "Correggi questo errore grave";
        let held = state.apply(&[existing.clone(), fresh.clone()], edited, edited.len(), false);
        assert_eq!(held.shown, vec![0]);
        assert_eq!(held.held, vec![1]);
        let pending = state.pending.as_ref().expect("nota in attesa");
        assert!(pending.waiting());
        assert_eq!(pending.keys.len(), 1);
        assert_eq!(pending.keys[0].title, "Parola sconosciuta");
        assert_eq!(state.timer_delay(Instant::now()), Some(HOLD_MS));

        // Il click o le frecce dentro la frase non fanno uscire e non nascondono niente.
        assert!(!state.left(edited, 10));
        assert_eq!(state.apply(&[existing.clone(), fresh.clone()], edited, 10, false).held, vec![1]);

        // Uscire dalla frase (senza modifiche) sblocca le note in attesa.
        let moved = "Correggi questo errore grave\nAltra frase";
        assert!(state.left(moved, moved.len()));
        // Timer scaduto o invio: tutte le note tornano a vista.
        let released = state.apply(&[existing, fresh], edited, edited.len(), true);
        assert_eq!(released.shown, vec![0, 1]);
        assert!(released.held.is_empty());
        assert_eq!(state.pending, None);
        assert_eq!(state.timer_delay(Instant::now()), None);
    }

    #[test]
    fn note_outside_current_sentence_is_shown_at_once_and_text_change_makes_it_new() {
        let text = "Prima frase. Seconda frase";
        let outside = Candidate::new(
            13..19,
            NoteKey::new(Family::VerbiVaghi, Severity::Suggestion, "Verbo vago", "Seconda"),
        );
        let inside = Candidate::new(
            0..5,
            NoteKey::new(Family::Enfasi, Severity::Suggestion, "Enfasi", "Prima"),
        );
        let mut state = HoldState::default();
        // Cursore nella prima frase: la nota della seconda si vede subito, quella in corso aspetta.
        let hold = state.apply(&[inside.clone(), outside.clone()], text, 2, false);
        assert_eq!(hold.shown, vec![1]);
        assert_eq!(hold.held, vec![0]);

        // Una nota a vista diventa nuova quando cambia il testo segnalato.
        let changed = Candidate::new(
            0..5,
            NoteKey::new(Family::Enfasi, Severity::Suggestion, "Enfasi", "PRIMA"),
        );
        let mut visible_state = HoldState::default();
        visible_state.apply(&[inside], text, text.len(), true);
        assert_eq!(visible_state.timer_delay(Instant::now()), None);
        let again = visible_state.apply(&[changed], text, 2, false);
        assert!(again.shown.is_empty());
        assert_eq!(again.held, vec![0]);
        assert_eq!(visible_state.timer_delay(Instant::now()), Some(HOLD_MS));
    }

    #[test]
    fn a_note_on_two_sentences_waits_while_either_is_being_written() {
        let text = "Non toccare il parser. Parla di altro. Riscrivi il parser";
        let (first, second) = (0..21, 39..57);
        let key = NoteKey::new(Family::ContrastoRichieste, Severity::Warning, "Contrasto", "a / b");
        let pair = Candidate::new(second.clone(), key.clone()).with_other(Some(first.clone()));
        for (cursor, waits) in [(5, true), (30, false), (text.len(), true)] {
            let hold = HoldState::default().apply(std::slice::from_ref(&pair), text, cursor, false);
            assert_eq!(hold.held.len(), usize::from(waits), "cursore a {cursor}");
        }
        // Senza l'altra frase la nota aspetta solo sulla sua.
        let alone = Candidate::new(second, key);
        assert_eq!(HoldState::default().apply(&[alone], text, 5, false).shown, vec![0]);
        // Già a vista: resta, anche scrivendo altrove nella prima frase.
        let mut state = HoldState::default();
        state.apply(std::slice::from_ref(&pair), text, 5, true);
        assert_eq!(state.apply(std::slice::from_ref(&pair), text, 5, false).shown, vec![0]);
    }

    #[test]
    fn the_rest_of_the_pause_counts_from_the_last_edit() {
        let now = Instant::now();
        let mut state = HoldState::default();
        state.edited(1, now);
        assert_eq!(state.pause_left(now), HOLD_MS);
        assert_eq!(state.pause_left(now + Duration::from_millis(500)), HOLD_MS - 500);
        assert_eq!(state.pause_left(now + Duration::from_secs(9)), 1);
    }

    #[test]
    fn timer_only_runs_when_a_note_is_waiting() {
        let key = NoteKey::new(Family::Enfasi, Severity::Suggestion, "Enfasi", "testo");
        assert_eq!(hold_timer_delay(None, Duration::ZERO), None);
        assert_eq!(hold_timer_delay(Some(&Pending::new(0..5, Vec::new())), Duration::ZERO), None);
        assert_eq!(hold_timer_delay(Some(&Pending::new(0..5, vec![key])), Duration::ZERO), Some(HOLD_MS));

        let mut state = HoldState::default();
        assert_eq!(state.timer_delay(Instant::now()), None);
        let candidate = Candidate::new(0..5, NoteKey::new(Family::Enfasi, Severity::Suggestion, "Enfasi", "testo"));
        state.apply(&[candidate], "testo", 5, false);
        assert_eq!(state.timer_delay(Instant::now()), Some(HOLD_MS));
        state.apply(&[], "testo", 5, false);
        assert_eq!(state.timer_delay(Instant::now()), None);
        assert_eq!(state.pending, None);
    }

    #[test]
    fn a_new_paste_shows_notes_immediately() {
        let pasted = [0..500];
        let (release, total) = release_for_analysis(false, 0, &pasted);
        assert!(release, "un incollato nuovo non aspetta");
        assert_eq!(total, 500);
        // La scrittura successiva non è un incollato nuovo.
        let (release, total) = release_for_analysis(false, total, &pasted);
        assert!(!release);
        assert_eq!(total, 500);
        // L'invio o l'apertura forzano sempre la visualizzazione immediata.
        assert!(release_for_analysis(true, 500, &pasted).0);
    }

    fn waiting_note() -> Candidate {
        Candidate::new(0..5, NoteKey::new(Family::Enfasi, Severity::Suggestion, "Enfasi", "testo"))
    }

    /// Un giro di analisi come lo fa il collegamento: decisione, note mostrate, ritardo del timer.
    fn analyze(state: &mut HoldState, version: u64, force: bool, now: Instant) -> (usize, Option<u32>) {
        let release = state.release_for(version, force, now);
        let hold = state.apply(&[waiting_note()], "testo", 5, release);
        (hold.shown.len(), state.timer_delay(now))
    }

    #[test]
    fn data_on_an_unfinished_sentence_keeps_the_note_until_the_pause_ends() {
        let start = Instant::now();
        let at = |ms: u64| start + Duration::from_millis(ms);
        let mut state = HoldState::default();
        state.edited(1, start);
        assert_eq!(analyze(&mut state, 1, false, at(120)), (0, Some(HOLD_MS - 120)));
        // Un dato arrivato in sottofondo: la nota resta trattenuta.
        assert_eq!(analyze(&mut state, 1, false, at(800)), (0, Some(HOLD_MS - 800)));
        // Finita la pausa la nota esce.
        assert_eq!(analyze(&mut state, 1, false, at(2000)), (1, None));
    }

    #[test]
    fn many_data_in_a_row_do_not_postpone_the_release() {
        let start = Instant::now();
        let mut state = HoldState::default();
        state.edited(1, start);
        for ms in (100..u64::from(HOLD_MS)).step_by(100) {
            let now = start + Duration::from_millis(ms);
            let (shown, delay) = analyze(&mut state, 1, false, now);
            assert_eq!(shown, 0);
            assert_eq!(ms + u64::from(delay.expect("timer armato")), u64::from(HOLD_MS), "a {ms} ms");
        }
        assert_eq!(analyze(&mut state, 1, false, start + Duration::from_millis(u64::from(HOLD_MS))).0, 1);
    }

    #[test]
    fn data_after_a_release_shows_at_once_and_a_new_edit_waits_again() {
        let now = Instant::now();
        let mut state = HoldState::default();
        // Gesto esplicito (invio, apertura): la versione è rilasciata.
        assert_eq!(analyze(&mut state, 1, true, now), (1, None));
        assert!(state.release_for(1, false, now), "i dati dopo il rilascio escono subito");
        // Una nuova modifica riparte con la sua pausa.
        state.edited(2, now);
        assert!(!state.release_for(2, false, now));
        // La stessa versione rivista non sposta l'inizio della pausa.
        state.edited(2, now + Duration::from_millis(1500));
        assert!(state.release_for(2, false, now + Duration::from_millis(2000)));
    }

    #[test]
    fn clear_forgets_the_release_and_the_pause() {
        let now = Instant::now();
        let mut state = HoldState::default();
        assert!(state.release_for(1, true, now));
        state.clear();
        assert!(!state.release_for(1, false, now));
    }

    #[test]
    fn timer_delay_is_what_remains_of_the_pause() {
        let key = NoteKey::new(Family::Enfasi, Severity::Suggestion, "Enfasi", "testo");
        let pending = Pending::new(0..5, vec![key]);
        assert_eq!(hold_timer_delay(Some(&pending), Duration::from_millis(500)), Some(HOLD_MS - 500));
        assert_eq!(hold_timer_delay(Some(&pending), Duration::from_secs(60)), Some(1));
    }
}
