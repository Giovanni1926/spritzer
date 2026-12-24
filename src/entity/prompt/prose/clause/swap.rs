//! Quello che una proposizione dice di lasciare, quello che ne prende il posto, e i divieti che
//! sono solo un tetto. Si legge dalle parole intorno ai nomi, senza altri dati nella scheda.

use super::super::{Clause, Term};
use super::reader::within;

/// Formule prima di quello che si lascia: `usa Postgres al posto di MySQL`.
const LEFT: &str = "al posto di|al posto del|al posto dello|al posto dell'|al posto della|al posto dei|al posto degli|\
     al posto delle|invece di|invece del|invece dello|invece dell'|invece della|invece dei|invece degli|invece delle|\
     anziché|piuttosto che|in sostituzione di|in sostituzione del|in sostituzione della|per sostituire|\
     sostituendo|instead of|rather than|in place of|to replace|replacing";
/// Verbi che scambiano una cosa con un'altra: `sostituisci moment con date-fns`.
const SWAPS: &str = "sostituire rimpiazzare replace swap";
/// Verbi che scambiano solo se dicono anche con che cosa.
const CHANGES: &str = "cambiare scambiare change exchange substitute";
/// Verbi che portano da una cosa all'altra: `migra da Jest a Vitest`.
const MOVES: &str = "migrare passare spostare portare aggiornare convertire cambiare andare tradurre riscrivere \
     trasformare upgradare downgradare switchare migrate move switch upgrade downgrade update port convert change go \
     transition translate rewrite transform";
/// Verbi che scelgono una cosa invece di un'altra: `preferisci Postgres a MySQL`.
const PREFERS: &str = "preferire prefer favor choose scegliere";
const WITH: &str = "con col with by for";
const FROM: &str = "da dal dallo dalla dall' dai dagli dalle from";
const TO: &str = "a ad al allo alla all' ai agli alle verso to su";

impl Clause {
    /// Nomi di `targets` e `around` che la richiesta abbandona: MySQL in `usa Postgres al posto di
    /// MySQL`, moment in `sostituisci moment con date-fns`, Jest in `migra da Jest a Vitest`. Non sono
    /// cose chieste. Si riconoscono dalle parole che li precedono nel testo.
    pub fn dropped(&self) -> Vec<&Term> {
        self.traded().into_iter().filter(|(_, side)| *side == Side::Left).map(|(t, _)| t).collect()
    }

    /// Nomi che prendono il posto di quelli in [`Clause::dropped`], quando non sono già l'oggetto del
    /// verbo: date-fns e Vitest negli stessi esempi. È come se la richiesta dicesse di usarli.
    pub fn adopted(&self) -> Vec<&Term> {
        self.traded().into_iter().filter(|(_, side)| *side == Side::Taken).map(|(t, _)| t).collect()
    }

    /// Vero se la negazione dice solo un massimo: `non modificare più di 3 file`, `don't add more than
    /// two dependencies`. La richiesta non è negata né vietata: vale il numero, come tetto.
    pub fn is_cap(&self) -> bool {
        let text = self.text.to_lowercase();
        let words: Vec<&str> = text.split(|c: char| c.is_whitespace() || c == ',').collect();
        let more = words.windows(2).position(|w| matches!(w, ["più", "di"] | ["more", "than"]));
        !self.negated && more.is_some_and(|at| words[..at].iter().any(|w| within("non not don't never mai no", w)))
    }

    fn traded(&self) -> Vec<(&Term, Side)> {
        let verb = self.verb.as_ref().map_or("", |v| v.lemma.as_str());
        let mut terms: Vec<&Term> = self.targets.iter().chain(&self.around).filter(|t| !t.range.is_empty()).collect();
        terms.sort_by_key(|t| t.range.start);
        let link = |t: &Term| self.before(t).split_whitespace().next_back().unwrap_or("").to_string();
        // Un file da cui si sposta qualcosa resta: `sposta la funzione da utils.rs a helpers.rs`.
        let path =
            |t: &Term| t.lemma.contains(['/', '\\']) || t.lemma.rsplit_once('.').is_some_and(|(_, e)| e.len() < 5);
        let to = terms.iter().rposition(|t| within(TO, &link(t)));
        let from = terms.iter().position(|t| within(FROM, &link(t)) && !path(t));
        let moves = within(MOVES, verb) && matches!((from, to), (Some(f), Some(t)) if f < t);
        let with = terms.iter().position(|t| within(WITH, &link(t)));
        let swaps = within(SWAPS, verb) || within(CHANGES, verb) && with.is_some();
        let over = |t: &Term| within("over rispetto", &link(t)) || verb == "preferire" && within(TO, &link(t));
        let mut out: Vec<(&Term, Side)> = Vec::new();
        for (n, t) in terms.iter().enumerate() {
            let direct = self.targets.contains(t);
            let side = if self.left_out(t) || !direct && within(PREFERS, verb) && over(t) {
                Some(Side::Left)
            } else if moves && Some(n) == from {
                Some(Side::Left)
            } else if moves && Some(n) == to || swaps && Some(n) == with {
                Some(Side::Taken)
            } else if swaps && direct && with.is_none_or(|w| n < w) {
                Some(Side::Left)
            } else {
                // `al posto di MySQL o MariaDB`: come quello prima.
                let last = out.last().filter(|(last, _)| n > 0 && last.range == terms[n - 1].range);
                last.filter(|(last, _)| self.joined(last, t)).map(|(_, side)| *side)
            };
            out.extend(side.map(|side| (*t, side)));
        }
        out
    }

    /// Testo della proposizione prima di un nome, in minuscolo.
    fn before(&self, t: &Term) -> String {
        let end = t.range.start.saturating_sub(self.range.start);
        self.text.get(..end).unwrap_or_default().trim_end().to_lowercase().replace('’', "'")
    }

    fn left_out(&self, t: &Term) -> bool {
        let before = self.before(t);
        LEFT.split('|').any(|f| {
            before.strip_suffix(f).is_some_and(|head| head.is_empty() || head.ends_with(|c: char| !c.is_alphanumeric()))
        })
    }

    /// Vero se fra due nomi c'è solo una congiunzione o una virgola.
    fn joined(&self, a: &Term, b: &Term) -> bool {
        let at = |i: usize| i.saturating_sub(self.range.start);
        let between = self.text.get(at(a.range.end)..at(b.range.start)).unwrap_or(".").to_lowercase();
        between
            .split(|c: char| c.is_whitespace() || c == ',')
            .all(|w| w.is_empty() || within("e ed o né and or nor", w))
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Side {
    Left,
    Taken,
}
