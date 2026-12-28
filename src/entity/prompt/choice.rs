//! Scelte di «Pulisci»: quando un nome ha più candidati non decide l'app, lo chiede.
//!
//! [`Choice`] è un nome con i suoi candidati, in ordine di percorso e senza che uno valga più degli
//! altri. [`Report`] è ciò che resta di una pulizia finita: le modifiche, le menzioni lasciate
//! com'erano e le scelte.
//!
//! Una scelta è aperta finché nel testo c'è il suo nome senza un riferimento accanto. Lo si rilegge
//! a ogni modifica ([`Report::follow`]), quindi non c'è altro da ricordare: scrivere il riferimento
//! la chiude, annullarlo o riscrivere il nome la riapre.

use super::clean::{self, Changes, Cite, Outcome, What, Why};
use super::resolve::Candidate;
use crate::entity::i18n::{Lang, fill_lang, t};
use std::ops::Range;
use std::path::PathBuf;

/// Candidati elencati al massimo: gli altri si contano.
pub const MAX_SHOWN: usize = 20;

/// Un candidato con il suo percorso.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Place {
    pub candidate: Candidate,
    /// Percorso come lo vede l'agente.
    pub shown: String,
    /// Il file sul disco.
    pub path: PathBuf,
}

impl Place {
    /// Percorso e, per una definizione, la riga.
    pub fn label(&self) -> String {
        match self.candidate.line {
            Some(line) => format!("{}:{}", self.shown, line.saturating_add(1)),
            None => self.shown.clone(),
        }
    }
}

/// Un nome che può essere più cose.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Choice {
    /// La menzione nel testo di adesso.
    cite: Cite,
    places: Vec<Place>,
    /// La ricerca delle definizioni si è fermata a questo numero: ce ne sono altre.
    limit: Option<usize>,
    /// Candidati tolti perché il percorso contiene un segreto.
    secret: usize,
    /// La menzione è nel testo e non ha un riferimento.
    here: bool,
    /// «Lascia com'è».
    left: bool,
    /// Passo di annulla che ha scritto il riferimento, finché non lo si annulla.
    written: Option<u64>,
    counts: bool,
}

impl Choice {
    /// `limit` è il tetto della ricerca, se è stato superato.
    pub fn new(cite: Cite, mut places: Vec<Place>, limit: Option<usize>) -> Self {
        places.sort_by_cached_key(|p| (p.shown.to_lowercase(), p.shown.clone(), p.candidate.line));
        Self { cite, places, limit, secret: 0, here: true, left: false, written: None, counts: false }
    }

    /// Toglie i candidati con un segreto nel percorso; `false` se non ne resta nessuno.
    pub fn hide(&mut self, has_secret: impl Fn(&str) -> bool) -> bool {
        let before = self.places.len();
        self.places.retain(|p| !has_secret(&p.label()));
        self.secret += before - self.places.len();
        !self.places.is_empty()
    }

    pub fn cite(&self) -> &Cite {
        &self.cite
    }

    /// I candidati elencati.
    pub fn places(&self) -> &[Place] {
        &self.places[..self.places.len().min(MAX_SHOWN)]
    }

    pub fn is_open(&self) -> bool {
        self.here && !self.left
    }

    /// Perché il nome resta com'era, se non si sceglie.
    pub fn why(&self) -> Why {
        let same = self.places.windows(2).all(|w| w[0].shown == w[1].shown);
        if same && self.places.iter().all(|p| p.candidate.line.is_some()) { Why::ManyDefinitions } else { Why::ManyFiles }
    }

    /// «`keys.rs`: quale file?»
    pub fn title(&self, l: Lang) -> String {
        let lines = self.places.iter().filter(|p| p.candidate.line.is_some()).count();
        let ask = match lines {
            0 => "{}: quale file?",
            n if n == self.places.len() => "{}: quale definizione?",
            _ => "{}: quale file o definizione?",
        };
        fill_lang(l, ask, &[&format!("`{}`", self.cite.shown)])
    }

    /// Che cosa manca nell'elenco, se non c'è tutto.
    pub fn more(&self, l: Lang) -> Option<String> {
        let count = |n: usize, one: &'static str, many: &'static str| match n {
            0 => None,
            1 => Some(t(l, one).to_string()),
            n => Some(fill_lang(l, many, &[&n.to_string()])),
        };
        let rest = match self.limit {
            Some(limit) => Some(fill_lang(l, "Ce ne sono altri: la ricerca si ferma a {} definizioni.", &[&limit.to_string()])),
            None => count(self.places.len() - self.places().len(), "Un altro non è in elenco.", "Altri {} non sono in elenco."),
        };
        let how = rest.is_some().then(|| t(l, "Per usarne uno scrivi il percorso accanto al nome.").to_string());
        let secret = count(
            self.secret,
            "Un altro non si mostra: nel percorso c'è un segreto.",
            "Altri {} non si mostrano: nel percorso c'è un segreto.",
        );
        let all: Vec<String> = [rest, how, secret].into_iter().flatten().collect();
        (!all.is_empty()).then(|| all.join(" "))
    }
}

/// Il riferimento a un candidato scelto; `file` è il testo del suo file, se serve e si legge. A
/// differenza di una menzione certa si scrive sempre: il nome da solo non dice quale file è, e la
/// pulizia dopo lo chiederebbe ancora. `README.md` nella cartella dell'agente diventa `./README.md`.
pub fn reference(text: &str, cite: &Cite, place: &Place, file: Option<&str>) -> String {
    let target = clean::point(text, cite, &place.candidate, &place.shown, file);
    if cite.name().is_some_and(|n| n.eq_ignore_ascii_case(&target)) && !target.starts_with("./") { format!("./{target}") } else { target }
}

/// Una pulizia finita.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Report {
    changes: Changes,
    /// Menzioni lasciate com'erano, con il motivo.
    left: Vec<String>,
    choices: Vec<Choice>,
    /// Testo del campo in cui si sono cercate le menzioni; `None` appena finita la pulizia.
    text: Option<String>,
}

impl Report {
    /// `obscure` copre i segreti nelle righe da mostrare. Le posizioni delle menzioni sono quelle di
    /// prima dei riferimenti certi: le aggiorna [`Self::follow`].
    pub fn new(l: Lang, changes: Changes, outcomes: Vec<(Cite, Outcome)>, obscure: impl Fn(&str) -> String) -> Self {
        let left = clean::left_lines(l, &outcomes).iter().map(|line| obscure(line)).collect();
        let ask = |(_, o)| if let Outcome::Ask(c) = o { Some(c) } else { None };
        Self { changes, left, choices: outcomes.into_iter().filter_map(ask).collect(), text: None }
    }

    /// Tutte le scelte, anche chiuse: la posizione di una scelta non cambia.
    pub fn choices(&self) -> &[Choice] {
        &self.choices
    }

    /// Una riga per voce: le modifiche con il risparmio, i riferimenti scelti compresi, poi le
    /// menzioni lasciate com'erano.
    pub fn summary(&self, l: Lang) -> Vec<String> {
        let mut changes = self.changes.clone();
        changes.add(What::References, self.choices.iter().filter(|c| c.counts).count(), 0);
        let mut out = changes.lines(l);
        if out.is_empty() && !self.choices.iter().any(Choice::is_open) {
            out.push(t(l, "Niente da pulire").to_string());
        }
        let refused = self.choices.iter().filter(|c| c.left && c.here).filter_map(|c| clean::left_line(l, &c.cite, &c.why()));
        out.extend(self.left.iter().cloned().chain(refused));
        out
    }

    /// Il campo ora contiene `text`: ritrova le menzioni delle scelte. `loose` dà il materiale
    /// incollato senza tag, `has_step` se un passo di annulla vale ancora. `true` se qualcosa può
    /// essere cambiato.
    pub fn follow(&mut self, text: &str, loose: impl FnOnce() -> Vec<Range<usize>>, has_step: impl Fn(u64) -> bool) -> bool {
        if self.choices.is_empty() || self.text.as_deref() == Some(text) {
            return false;
        }
        self.text = Some(text.to_string());
        // Il nome del file c'è com'è scritto, il percorso può avere `\`.
        let named = |c: &Choice| c.cite.name().and_then(|n| n.rsplit('/').next()).is_some_and(|n| text.contains(n));
        let cites = if self.choices.iter().any(named) { clean::cites(text, &loose()) } else { Vec::new() };
        for c in &mut self.choices {
            let found = cites.iter().find(|now| now.same(&c.cite));
            c.here = found.is_some();
            if let Some(now) = found {
                c.cite = now.clone();
            }
            c.counts = c.written.is_some_and(&has_step);
        }
        true
    }

    /// Il riferimento della scelta `i` è stato scritto con il passo di annulla `step`.
    pub fn wrote(&mut self, i: usize, step: u64) {
        if let Some(c) = self.choices.get_mut(i) {
            c.written = Some(step);
        }
    }

    /// «Lascia com'è».
    pub fn leave(&mut self, i: usize) {
        if let Some(c) = self.choices.get_mut(i) {
            c.left = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::index::SymbolKind;

    fn cite() -> Cite {
        clean::cites("sistema `config` ora", &[]).remove(0)
    }

    fn file(shown: &str) -> Place {
        Place { candidate: Candidate::file(shown), shown: shown.into(), path: PathBuf::from(shown) }
    }

    fn def(shown: &str, line: u32) -> Place {
        Place { candidate: Candidate::symbol("config", shown, line, 0, SymbolKind::Fn), ..file(shown) }
    }

    fn labels(c: &Choice) -> Vec<String> {
        c.places().iter().map(Place::label).collect()
    }

    #[test]
    fn i_candidati_sono_in_ordine_di_percorso_e_di_riga() {
        let c = Choice::new(cite(), vec![def("src/b.rs", 99), file("src/config.rs"), def("src/b.rs", 8), file("Docs/config.md")], None);
        assert_eq!(labels(&c), ["Docs/config.md", "src/b.rs:9", "src/b.rs:100", "src/config.rs"]);
        assert_eq!((c.title(Lang::It).as_str(), c.why()), ("`config`: quale file o definizione?", Why::ManyFiles));
        assert_eq!(c.more(Lang::It), None);
        let same = Choice::new(cite(), vec![def("a.rs", 1), def("a.rs", 2)], None);
        assert_eq!((same.title(Lang::It).as_str(), same.why()), ("`config`: quale definizione?", Why::ManyDefinitions));
        assert_eq!(same.title(Lang::En), "`config`: which definition?");
    }

    #[test]
    fn troppi_candidati_si_contano() {
        let many = |n: usize| (0..n).map(|i| file(&format!("d{i:03}/config.rs"))).collect::<Vec<_>>();
        let c = Choice::new(cite(), many(MAX_SHOWN), None);
        assert_eq!((c.places().len(), c.more(Lang::It)), (MAX_SHOWN, None));
        let c = Choice::new(cite(), many(MAX_SHOWN + 1), None);
        let how = "Per usarne uno scrivi il percorso accanto al nome.";
        assert_eq!((c.places().len(), c.more(Lang::It)), (MAX_SHOWN, Some(format!("Un altro non è in elenco. {how}"))));
        assert_eq!(c.places()[0].shown, "d000/config.rs");
        let c = Choice::new(cite(), many(MAX_SHOWN + 14), None);
        assert_eq!(c.more(Lang::It), Some(format!("Altri 14 non sono in elenco. {how}")));
        // Oltre il tetto della ricerca non si sa quanti sono.
        let c = Choice::new(cite(), many(MAX_SHOWN + 1), Some(20));
        assert_eq!(c.more(Lang::It), Some(format!("Ce ne sono altri: la ricerca si ferma a 20 definizioni. {how}")));
    }

    #[test]
    fn ogni_testo_e_tradotto() {
        let many: Vec<Place> = (0..MAX_SHOWN + 3).map(|i| file(&format!("{i}/s.rs"))).collect();
        for (n, limit, hidden) in [(1, None, "0/"), (3, None, "/s"), (1, Some(20), "1")] {
            let mut c = Choice::new(cite(), many[..MAX_SHOWN + n].to_vec(), limit);
            assert_ne!(c.more(Lang::It), c.more(Lang::En));
            c.hide(|s| s.contains(hidden));
            assert_ne!(c.more(Lang::It), c.more(Lang::En));
            assert_ne!(c.title(Lang::It), c.title(Lang::En));
        }
    }
}
