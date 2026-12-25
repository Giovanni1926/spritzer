//! Lessico del mestiere: cosa chiede una proposizione sugli assi del lavoro di sviluppo.
//!
//! Un asse ha valori che si escludono (`main` o un branch, `obbligatorio` o `facoltativo`, `npm` o
//! `yarn`). Le formule che portano a un valore stanno in tabelle, italiano e inglese insieme:
//!
//! - [`work`]: git e consegna, test, modo di lavorare, dipendenze, compatibilità, struttura;
//! - [`tech`]: gruppi di tecnologie alternative;
//! - [`traits`] e [`contrary`]: stati e stili di una cosa (attivo/spento, lingua, a pezzi/tutto insieme);
//! - [`species`]: cose della stessa specie, quando una è l'unica ammessa («solo via email»);
//! - [`perimeter`]: su quali parti del progetto si può lavorare;
//! - [`stays`]: cosa deve restare com'è;
//! - [`hands`]: chi vuole solo un'analisi, e i percorsi da non toccare;
//! - [`presence`]: cose escluse e usate, qualunque siano;
//! - [`numbers`]: numeri esatti, frequenze, versioni;
//! - [`order`]: cosa viene prima e cosa dopo.
//!
//! [`scene`] dice di che cosa parla la proposizione: serve a non confrontare il timeout di lettura
//! con quello di connessione.

mod contrary;
mod numbers;
mod order;
mod pattern;
mod perimeter;
pub mod presence;
pub mod scene;
mod species;
mod stays;
mod tech;
mod traits;
pub mod hands;
pub mod work;
#[cfg(test)]
mod cases;


use std::ops::Range;

use super::cards::{is_limit, is_request, Card, Claim, Fact, Policy, Word};
use super::props::Prop;
use super::{Clause, Force};
use pattern::Phrases;

pub use work::WORK_LABELS;

/// Una proposizione mentre se ne cercano i fatti.
pub struct Reading<'a> {
    pub prop: &'a Prop,
    pub clause: &'a Clause,
    pub words: &'a [Word],
    /// Chiede qualcosa, anche detto come un fatto.
    request: bool,
    /// Parole dentro una condizione, un tempo o un'eccezione.
    limited: Vec<bool>,
    /// Parole che negano, e fin dove arrivano.
    negators: Vec<Range<usize>>,
}

/// Fatti di una proposizione. Li chiama [`super::cards::card`], dopo le soglie numeriche
/// ([`super::cards::bounds`]); il confronto è lo stesso per tutti gli assi
/// ([`super::cards::disagree`]) e le esenzioni (ambienti, condizioni, luoghi, eccezioni) le applica
/// [`super::pairs`]. Più [`Claim::One`] sullo stesso asse sono un elenco di valori che vanno tutti
/// bene. Gli intervalli sono in [`super::Sentence::text`].
pub fn facts(prop: &Prop, words: &[Word], scene: &scene::Scene) -> Vec<Fact> {
    let reading = Reading::new(prop, words);
    let mut out = Vec::new();
    work::read(&reading, &mut out);
    tech::read(&reading, &mut out);
    traits::read(&reading, &mut out);
    contrary::read(&reading, &mut out);
    species::read(&reading, &mut out);
    perimeter::read(&reading, scene, &mut out);
    stays::read(&reading, scene, &mut out);
    hands::read(&reading, &mut out);
    numbers::read(&reading, &mut out);
    order::read(&reading, &mut out);
    // «Aspetta 2 secondi prima del controllo»: il «prima» non è un caso particolare.
    out.iter_mut().filter(|f| f.axis == "attesa fissa").for_each(|f| f.only = true);
    // «Non toccare il formato JSON»: vuole tenerlo, non toglierlo.
    let keeps = prop.clause.negated && prop.clause.verb.as_ref().is_some_and(|v| UNTOUCHED.contains(&v.lemma.as_str()));
    if keeps {
        out.retain(|f| !matches!(f.policy, Policy::Single | Policy::Thing | Policy::State | Policy::Listed) || !matches!(f.claim, Claim::Not(_)));
    }
    out
}

/// Verbi che, negati, chiedono di lasciare una cosa com'è.
const UNTOUCHED: &[&str] = &[
    "modificare", "alterare", "toccare", "cambiare", "rimuovere", "eliminare", "togliere", "cancellare", "rompere", "perdere", "rinominare", "sostituire", "abbandonare", "modify", "alter",
    "touch", "change", "remove", "delete", "drop", "break", "lose", "rename", "replace", "edit", "mess", "ditch",
];

/// Aggiunge alle schede l'ordine detto con due proposizioni: «prima le migrazioni, poi i container».
pub fn sequence(props: &[Prop], cards: &mut [Card]) {
    order::sequence(props, cards);
    work::asked_about(props, cards);
}

impl<'a> Reading<'a> {
    fn new(prop: &'a Prop, words: &'a [Word]) -> Self {
        let clause = &prop.clause;
        let base = clause.range.start;
        let limited = words
            .iter()
            .map(|w| clause.conditions.iter().any(|c| c.range.start < base + w.range.end && base + w.range.start < c.range.end && is_limit(clause, c)))
            .collect();
        let mut reading = Reading { prop, clause, words, request: is_request(prop, words), limited, negators: Vec::new() };
        reading.negators = (0..words.len()).filter_map(|i| reading.negator(i)).collect();
        reading
    }

    fn text(&self, i: usize) -> &str {
        self.words.get(i).map_or("", |w| w.text.as_str())
    }

    /// Parola che nega in `i`: fin dove arriva.
    fn negator(&self, i: usize) -> Option<Range<usize>> {
        let next = self.text(i + 1);
        let reach = match self.text(i) {
            "non" | "not" if matches!(next, "solo" | "only" | "just" | "soltanto") => return None,
            // «Non è vietato», «non dimenticare di».
            "non" | "not" if next.starts_with("dimentica") || next.starts_with("scorda") || next == "forget" => return None,
            "t" if self.text(i.wrapping_sub(1)) == "don" && next == "forget" => return None,
            "non" | "not" | "never" | "cannot" | "mai" | "neanche" | "nemmeno" | "né" | "nor" | "neither" => usize::MAX,
            "t" if matches!(
                self.text(i.wrapping_sub(1)),
                "don" | "doesn" | "didn" | "shouldn" | "mustn" | "can" | "won" | "isn" | "aren" | "wouldn" | "couldn" | "needn"
            ) =>
            {
                usize::MAX
            }
            "vietato" | "vietata" | "vietati" | "vietate" | "proibito" | "proibita" | "evita" | "evitare" | "evitate" | "evitando" | "avoid"
            | "avoiding" | "forbidden" | "banned" | "prohibited" | "smetti" | "stop" => usize::MAX,
            "senza" | "without" | "niente" | "nessun" | "nessuna" | "nessuno" | "no" | "zero" | "basta" => 6,
            _ => return None,
        };
        let turn = |w: &Word| matches!(w.text.as_str(), "ma" | "but" | "bensì" | "invece" | "instead" | "però" | "however" | "anzi" | "rather");
        let mut end = i + 1;
        while end < self.words.len() && end - i <= reach && !turn(&self.words[end]) {
            end += 1;
        }
        Some(i..end)
    }

    /// Le parole `span` sono negate. Una formula che contiene già il suo «senza» o «niente» non lo
    /// è due volte.
    fn negated(&self, span: &Range<usize>) -> bool {
        // In italiano «non … mai» e «non … nessuno» negano una volta sola.
        let weak = |n: &Range<usize>| matches!(self.text(n.start), "mai" | "nessun" | "nessuna" | "nessuno" | "niente" | "neanche" | "nemmeno" | "né" | "nor" | "neither" | "no");
        let reach = |n: &&Range<usize>| n.start < span.start && span.start < n.end;
        let strong = self.negators.iter().filter(reach).filter(|n| !weak(n)).count();
        let count = if self.negators.iter().filter(reach).any(weak) && !self.negators.iter().filter(reach).any(|n| matches!(self.text(n.start), "non" | "not" | "t" | "never")) { strong + 1 } else { strong };
        if count == 0 && self.negators.is_empty() {
            // Un titolo («Da non fare») nega senza scriverlo nella frase.
            return self.clause.negated;
        }
        count % 2 == 1
    }

    /// «Non serve», «no need to»: non vieta, lascia liberi.
    fn waived(&self) -> bool {
        self.clause.negated && self.clause.force == Force::Allowed
    }

    /// «Solo su un branch», «npm only»: quel valore e nessun altro.
    fn only(&self, span: &Range<usize>) -> bool {
        let near = |i: usize| matches!(self.text(i), "solo" | "soltanto" | "only" | "esclusivamente" | "unicamente" | "exclusively" | "solely");
        self.clause.exclusive || (span.start.saturating_sub(3)..=span.end).any(near)
    }

    fn free(&self, span: &Range<usize>) -> bool {
        !self.limited[span.clone()].iter().any(|l| *l)
    }

    /// Intervallo di alcune parole nel testo della frase.
    fn range(&self, span: &Range<usize>) -> Range<usize> {
        let base = self.clause.range.start;
        base + self.words[span.start].range.start..base + self.words[span.end - 1].range.end
    }

    fn quote(&self, span: &Range<usize>) -> String {
        let from = self.words[span.start].range.start;
        self.clause.text.get(from..self.words[span.end - 1].range.end).unwrap_or_default().to_string()
    }

    fn has(&self, list: &[&str]) -> bool {
        self.words.iter().any(|w| list.contains(&w.text.as_str()))
    }

    fn has_stem(&self, stems: &[&str]) -> bool {
        self.words.iter().any(|w| stems.iter().any(|s| w.text.starts_with(s)))
    }
}

fn self_only(r: &Reading, span: &Range<usize>) -> bool {
    r.only(span) && !r.negated(span)
}

/// Assi dove il momento detto con una condizione è il valore stesso.
const TIMED: &[&str] = &["quando controlla", "obbligatorio", "salvataggio", "quando parte", "caricamento"];

/// Asse scritto come tabella.
struct Axis {
    name: &'static str,
    policy: Policy,
    /// Nomi dell'asse (`tema`, `lingua`): non dicono di che cosa si parla.
    nouns: &'static [&'static str],
    /// Valore e formule. Con due soli valori negarne uno vuol dire chiedere l'altro.
    values: &'static [(&'static str, &'static str)],
}

/// Formule di più assi insieme, con asse e valore.
struct Table {
    axes: &'static [Axis],
    phrases: Phrases<(usize, usize)>,
}

impl Table {
    fn new(axes: &'static [Axis]) -> Self {
        let list = axes.iter().enumerate().flat_map(|(a, axis)| axis.values.iter().enumerate().map(move |(v, (_, text))| (*text, (a, v))));
        Table { axes, phrases: Phrases::new(list) }
    }

    /// Un fatto per ogni valore nominato fuori dalle condizioni.
    fn read(&self, r: &Reading, out: &mut Vec<Fact>) {
        for (span, (a, v)) in self.phrases.find(r.words, |x, y| x.0 == y.0) {
            let axis = &self.axes[*a];
            // «Controlla solo quando l'utente preme Invio»: qui il momento è il valore.
            let when = TIMED.contains(&axis.name);
            if !when && !r.free(&span) {
                continue;
            }
            let negated = r.negated(&span);
            let claim = match (negated, axis.values.len()) {
                (false, _) => Claim::One(axis.values[*v].0.into()),
                (true, 2) => Claim::One(axis.values[1 - v].0.into()),
                (true, _) => Claim::Not(axis.values[*v].0.into()),
            };
            // «Non è obbligatorio»: la citazione deve dire anche il «non».
            let from = if negated && axis.values.len() == 2 { r.negators.iter().map(|n| n.start).filter(|n| *n < span.start).max() } else { None };
            let shown = r.quote(&(from.filter(|f| span.start - f <= 4).unwrap_or(span.start)..span.end));
            let loose = if span.len() > 2 { self.phrases.skipped(r.words, &span).into_iter().map(|i| r.range(&(i..i + 1))).collect() } else { Vec::new() };
            out.push(Fact { policy: axis.policy, nouns: axis.nouns, only: self_only(r, &span) || !r.free(&span), loose, ..Fact::new(axis.name, claim, r.range(&span), shown) });
        }
    }
}
