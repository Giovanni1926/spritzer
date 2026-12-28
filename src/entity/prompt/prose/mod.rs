//! Analisi della prosa del prompt: contrasti fra le richieste, pronomi senza riferimento,
//! ripetizioni e verbi vaghi, in italiano e in inglese.
//!
//! Port in Rust del prototipo SmallMonk, senza parser esterno. I passi, dal testo alle note:
//!
//! 1. [`extract`]: frasi della prosa, con gli intervalli in byte nel testo di partenza;
//! 2. [`normalize`]: copia interna con i refusi corretti (il testo dell'utente non cambia);
//! 3. [`clause`] con [`lexicon`]: proposizioni con verbo, oggetto, negazione, condizioni e ambito;
//! 4. [`props`]: pronomi risolti o senza riferimento;
//! 5. [`cards`] con [`dev_lexicon`]: schede con classe d'azione, bersagli e fatti confrontabili;
//! 6. [`pairs`]: quali coppie confrontare e con che verdetto, con l'aiuto di un [`Judge`];
//! 7. [`findings`]: risultati da mostrare.
//!
//! Li mette in fila [`analyze`]. Il giudice è l'analista di SmallMonk: [`ask`] scrive la richiesta e
//! legge la risposta.
//!
//! Tutto è puro e non aspetta mai: dizionari e analista rispondono con quello che hanno già
//! ([`Answer::Pending`] altrimenti) e l'analisi si rifà quando arrivano le risposte.

#![allow(dead_code)]

pub mod analyze;
pub mod ask;
pub mod cards;
pub mod clause;
pub mod dev_lexicon;
pub mod extract;
pub mod findings;
pub mod lexicon;
pub mod normalize;
pub mod pairs;
pub mod props;
pub mod sentence;

use std::ops::Range;

use crate::entity::i18n::Lang;

/// Parola letta in un altro modo nella copia interna: `nn` letto `non`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WordFix {
    /// Intervallo nel testo di partenza.
    pub range: Range<usize>,
    pub from: String,
    pub to: String,
}

/// Frase della prosa: una richiesta, una regola o un'affermazione.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sentence {
    /// Intervallo nel testo di partenza, senza spazi, segno d'elenco e punto finale.
    pub range: Range<usize>,
    /// Copia letta dall'analisi, con i refusi corretti, su una riga sola.
    pub text: String,
    /// Punti di corrispondenza (byte in `text`, byte nel testo di partenza), in ordine crescente:
    /// il primo è l'inizio della frase, l'ultimo la fine. Vedi [`Sentence::source_range`].
    pub map: Vec<(usize, usize)>,
    pub lang: Lang,
    /// Titolo o voce che introduce la frase («Vincoli», «Da non fare»), se c'è.
    pub heading: Option<String>,
    pub fixes: Vec<WordFix>,
    /// Parole che sembrano sbagliate senza una correzione chiara (intervalli in `text`): non
    /// possono reggere un contrasto da sole.
    pub unsure: Vec<Range<usize>>,
    /// I dizionari non hanno ancora risposto su qualche parola: la frase non si confronta.
    pub pending: bool,
}

impl Sentence {
    /// Intervallo nel testo di partenza di un intervallo di [`Sentence::text`]. Dentro una parola
    /// corretta non esce mai dalla parola di partenza.
    pub fn source_range(&self, range: Range<usize>) -> Range<usize> {
        let start = self.map.iter().rev().find(|(t, _)| *t <= range.start).map_or(self.range.start, |(t, s)| {
            let next = self.map.iter().find(|(n, _)| n > t).map_or(self.range.end, |(_, s)| *s);
            (s + (range.start - t)).min(next)
        });
        let end = self.map.iter().find(|(t, _)| *t >= range.end).map_or(self.range.end, |(t, s)| {
            let prev = self.map.iter().rev().find(|(p, _)| p < t).map_or(self.range.start, |(_, s)| *s);
            s.saturating_sub(t - range.end).max(prev)
        });
        start.min(end)..end
    }
}

/// Classe dell'azione chiesta dal verbo.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    /// Mantenere, lasciare com'è.
    Preserve,
    Remove,
    /// Aggiungere, installare, creare.
    Add,
    /// Modificare, riscrivere, rinominare, sostituire.
    Mutate,
    /// Analizzare, spiegare, controllare senza cambiare.
    Inspect,
    /// Restituire, rispondere, stampare.
    Emit,
    /// Eseguire, lanciare, avviare.
    Run,
    /// Saltare, disattivare, ignorare.
    Skip,
    /// Usare, adottare una tecnologia.
    Use,
    /// Consegnare: commit, push, merge, PR, deploy, rilascio.
    Deliver,
    #[default]
    Other,
}

/// Quanto pesa una richiesta.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Force {
    /// Divieto: `non …`, `mai …`, `do not …`, `evita di …`.
    Ban,
    /// Obbligo esplicito: `devi`, `sempre`, `obbligatorio`, `must`, `always`.
    Must,
    /// Richiesta semplice.
    #[default]
    Plain,
    /// Permesso o richiesta attenuata: `puoi`, `se serve`, `liberamente`, `feel free to`.
    Allowed,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Gender {
    Masc,
    Fem,
    #[default]
    Unknown,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Number {
    Sing,
    Plur,
    #[default]
    Unknown,
}

/// Nome (con i suoi aggettivi) di una proposizione. Gli intervalli sono in [`Sentence::text`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Term {
    /// Forma base in minuscolo; per identificatori, percorsi e codice il testo com'è scritto.
    pub lemma: String,
    /// Testo del gruppo: `la firma pubblica`.
    pub text: String,
    pub range: Range<usize>,
    pub gender: Gender,
    pub number: Number,
    /// Identificatore, percorso, codice in linea o nome del lessico tecnico.
    pub technical: bool,
    /// Aggettivi e complementi del nome, in forma base: `pubblico`, `ordine`.
    pub qualifiers: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Verb {
    /// Infinito in minuscolo: `modificare`, `install`.
    pub lemma: String,
    pub range: Range<usize>,
    pub action: Action,
}

/// Condizione, tempo o eccezione che limita la proposizione.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Condition {
    pub kind: ConditionKind,
    /// `se l'ordine non esiste`.
    pub text: String,
    pub range: Range<usize>,
    /// La negazione sta dentro la condizione, non nella richiesta.
    pub negated: bool,
    /// Parole di contenuto in forma base, per riconoscere `se X` e `se non X`.
    pub lemmas: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ConditionKind {
    /// `se …`, `quando …`, `if …`, `when …`.
    If,
    /// `altrimenti`, `in caso contrario`, `otherwise`, `else`.
    Otherwise,
    /// `prima di …`, `before …`, `finché non …`, `until …`.
    Before,
    /// `dopo …`, `una volta …`, `after …`, `once …`.
    After,
    /// `tranne …`, `a parte …`, `except …`, `unless …`.
    Except,
}

/// Dove vale la richiesta.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Scope {
    /// Ambiente in forma stabile: `local`, `ci`, `test`, `staging`, `preview`, `production`.
    pub env: Option<&'static str>,
    /// Tutti gli ambienti nominati, quando sono più d'uno (`in dev e in produzione`): allora `env` è
    /// vuoto, ma la richiesta vale solo in questi, non dappertutto. Altrimenti vuoto.
    pub envs: Vec<&'static str>,
    /// File, cartelle, moduli e componenti nominati come luogo (`in orders.rs`, `sull'endpoint /health`).
    pub places: Vec<String>,
    /// Chi: `admin`, `utente anonimo`.
    pub role: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pronoun {
    /// Come è scritto: `la` in `mantienila`, `it`, `questa`.
    pub form: String,
    pub range: Range<usize>,
    pub gender: Gender,
    pub number: Number,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ClauseKind {
    /// Chiede o vieta qualcosa (anche senza verbo: `nessuna dipendenza nuova`).
    #[default]
    Request,
    /// Descrive un fatto: `l'endpoint restituisce 500`.
    Statement,
    Question,
}

/// Proposizione: una sola azione con quello che la limita.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Clause {
    /// Indice della frase in [`Analysis::sentences`].
    pub sentence: usize,
    /// Intervallo in [`Sentence::text`].
    pub range: Range<usize>,
    /// Testo della proposizione, con i refusi corretti.
    pub text: String,
    pub lang: Option<Lang>,
    pub kind: ClauseKind,
    pub verb: Option<Verb>,
    /// Oggetto del verbo (o nome principale di una frase senza verbo).
    pub targets: Vec<Term>,
    /// Altri nomi della proposizione. Quelli che si abbandonano (`al posto di MySQL`, `da Jest a…`)
    /// e quelli che ne prendono il posto si riconoscono con [`Clause::dropped`] e
    /// [`Clause::adopted`].
    pub around: Vec<Term>,
    /// La richiesta stessa è negata; non conta la negazione dentro una condizione.
    pub negated: bool,
    pub force: Force,
    /// `solo`, `esclusivamente`, `only`.
    pub exclusive: bool,
    /// Ci pensa chi scrive (`il deploy lo faccio io`, `I'll do it myself`): l'agente non lo deve
    /// fare. È sempre anche un divieto ([`Force::Ban`] e `negated`).
    pub by_user: bool,
    pub conditions: Vec<Condition>,
    pub scope: Scope,
    pub pronouns: Vec<Pronoun>,
}

/// Risposta di chi lavora in sottofondo.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer<T> {
    Ready(T),
    /// Chiesta: arriva dopo.
    Pending,
    /// Non c'è (analista assente, o risposta non valida): si va avanti con le sole regole.
    Missing,
}

impl<T> Answer<T> {
    pub fn ready(self) -> Option<T> {
        match self {
            Answer::Ready(v) => Some(v),
            _ => None,
        }
    }
}

/// Che rapporto c'è fra due frasi, secondo chi giudica.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Opinion {
    /// Non possono valere insieme.
    Contrast,
    /// Dicono la stessa cosa.
    Repetition,
    Nothing,
}

/// Chi giudica quello che le regole non sanno decidere. Non blocca mai.
pub trait Judge {
    /// Confronto di due frasi già corrette e con i pronomi risolti.
    fn compare(&self, a: &str, b: &str) -> Answer<Opinion>;
    /// Una frase con un verbo vago dice lo stesso cosa cambiare?
    fn is_precise(&self, _text: &str) -> Answer<bool> {
        Answer::Missing
    }
}

/// Nessun giudice: solo le regole.
pub struct NoJudge;

impl Judge for NoJudge {
    fn compare(&self, _a: &str, _b: &str) -> Answer<Opinion> {
        Answer::Missing
    }
}

/// Tipo di risultato.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FindingKind {
    /// Due richieste che non possono valere insieme.
    Contrast,
    /// Pronome o rimando senza niente a cui riferirsi.
    Orphan,
    /// Due richieste che dicono la stessa cosa.
    Repetition,
    /// Frase che non c'entra col resto.
    Stray,
    /// Verbo vago senza aspetto né condizione verificabile.
    Vague,
}

/// Risultato da mostrare. Gli intervalli sono nel testo di partenza.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Finding {
    pub kind: FindingKind,
    /// Frase segnata; per una coppia, la seconda.
    pub range: Range<usize>,
    /// L'altra frase della coppia, quella che viene prima.
    pub other: Option<Range<usize>>,
    /// Sicuro abbastanza per «Da decidere»: lo dicono solo le regole. Quello che vede l'analista è un
    /// consiglio.
    pub certain: bool,
    /// Perché, in una frase nella lingua dell'interfaccia.
    pub reason: String,
    /// Testo da aggiungere o sostituire per risolvere (intervallo da rimpiazzare, testo nuovo).
    pub rewrite: Option<(Range<usize>, String)>,
    /// Correzioni di refusi da cui dipende il risultato («letto come «non»»).
    pub fixes: Vec<WordFix>,
}

/// Risultato di un'analisi.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Analysis {
    pub sentences: Vec<Sentence>,
    pub clauses: Vec<Clause>,
    pub findings: Vec<Finding>,
    /// Mancano ancora risposte dei dizionari o dell'analista: l'analisi va rifatta quando arrivano.
    pub pending: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn source_range_follows_fixed_words() {
        // «Nn tocare api» letto «Non toccare api», a partire dal byte 10.
        let s = Sentence {
            range: 10..23,
            text: "Non toccare api".into(),
            map: vec![(0, 10), (3, 12), (4, 13), (11, 19), (12, 20), (15, 23)],
            lang: Lang::It,
            heading: None,
            fixes: Vec::new(),
            unsure: Vec::new(),
            pending: false,
        };
        assert_eq!(s.source_range(0..3), 10..12);
        assert_eq!(s.source_range(4..11), 13..19);
        assert_eq!(s.source_range(12..15), 20..23);
        assert_eq!(s.source_range(0..15), 10..23);
        // A metà di una parola corretta si resta dentro la parola di partenza.
        let part = s.source_range(6..11);
        assert!(part.start >= 13 && part.end == 19);
    }
}
