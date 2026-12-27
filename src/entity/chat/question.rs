//! Domande dell'agente e piani da approvare.

use serde::{Deserialize, Serialize};

/// Una o più domande fatte insieme.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct QuestionRequest {
    pub id: String,
    pub questions: Vec<Question>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Question {
    /// Id dato dall'agente, se ne ha uno.
    pub id: String,
    /// Etichetta breve.
    pub header: String,
    pub text: String,
    /// Vuoto per una domanda a risposta libera.
    pub options: Vec<Choice>,
    /// Si possono scegliere più opzioni.
    pub multi: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Choice {
    pub label: String,
    pub description: String,
}

/// Risposta a una domanda: opzioni scelte (le etichette) e parole proprie, sempre ammesse.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Answer {
    pub choices: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
}

impl Question {
    /// La risposta non è vuota, usa opzioni che esistono e, se non è a scelta multipla, una sola.
    pub fn accepts(&self, a: &Answer) -> bool {
        let text = a.text.as_deref().is_some_and(|t| !t.trim().is_empty());
        let known = a.choices.iter().all(|c| self.options.iter().any(|o| o.label == *c));
        let given = a.choices.len() + usize::from(text);
        known && given > 0 && (self.multi || given == 1)
    }
}

impl QuestionRequest {
    pub fn accepts(&self, answers: &[Answer]) -> bool {
        answers.len() == self.questions.len() && self.questions.iter().zip(answers).all(|(q, a)| q.accepts(a))
    }
}

/// Risposte in corso: una domanda alla volta, finché ce n'è una per ognuna.
#[derive(Clone, Debug, PartialEq)]
pub struct Answering {
    questions: Vec<Question>,
    at: usize,
    /// Opzioni scelte per ogni domanda, per posizione.
    picked: Vec<Vec<usize>>,
    words: Vec<Option<String>>,
}

impl Answering {
    pub fn new(request: &QuestionRequest) -> Self {
        let n = request.questions.len();
        Self { questions: request.questions.clone(), at: 0, picked: vec![Vec::new(); n], words: vec![None; n] }
    }

    /// Domanda da mostrare; `None` se la richiesta non ne ha.
    pub fn question(&self) -> Option<&Question> {
        self.questions.get(self.at)
    }

    /// Posizione della domanda e quante sono.
    pub fn progress(&self) -> (usize, usize) {
        (self.at, self.questions.len())
    }

    pub fn is_picked(&self, option: usize) -> bool {
        self.picked.get(self.at).is_some_and(|p| p.contains(&option))
    }

    /// Parole già date alla domanda, se ci si è tornati.
    pub fn words(&self) -> Option<&str> {
        self.words.get(self.at)?.as_deref()
    }

    /// Sceglie un'opzione. A scelta singola risponde e passa oltre; a scelta multipla la mette o la
    /// toglie, e si va avanti con [`Self::next`]. Restituisce le risposte quando ci sono tutte.
    pub fn pick(&mut self, option: usize) -> Option<Vec<Answer>> {
        let q = self.questions.get(self.at)?;
        q.options.get(option)?;
        let multi = q.multi;
        let picked = &mut self.picked[self.at];
        if multi {
            match picked.iter().position(|p| *p == option) {
                Some(i) => drop(picked.remove(i)),
                None => picked.push(option),
            }
            picked.sort_unstable();
            return None;
        }
        *picked = vec![option];
        self.words[self.at] = None;
        self.next()
    }

    /// Risponde con parole proprie: a scelta singola al posto dell'opzione, a scelta multipla insieme.
    pub fn say(&mut self, words: &str) -> Option<Vec<Answer>> {
        let multi = self.question()?.multi;
        if words.trim().is_empty() {
            return None;
        }
        if !multi {
            self.picked[self.at].clear();
        }
        self.words[self.at] = Some(words.trim().to_string());
        self.next()
    }

    /// La domanda mostrata ha una risposta: si può passare oltre.
    pub fn is_answered(&self) -> bool {
        self.questions.get(self.at).is_none_or(|q| q.accepts(&self.answer(self.at)))
    }

    /// Passa alla domanda dopo, se questa ha una risposta; dopo l'ultima restituisce tutto.
    pub fn next(&mut self) -> Option<Vec<Answer>> {
        if !self.is_answered() {
            return None;
        }
        if self.at + 1 < self.questions.len() {
            self.at += 1;
            return None;
        }
        Some((0..self.questions.len()).map(|i| self.answer(i)).collect())
    }

    /// Torna alla domanda prima; le risposte restano.
    pub fn back(&mut self) {
        self.at = self.at.saturating_sub(1);
    }

    fn answer(&self, i: usize) -> Answer {
        let label = |o: &usize| self.questions[i].options[*o].label.clone();
        Answer { choices: self.picked[i].iter().map(label).collect(), text: self.words[i].clone() }
    }
}

/// Piano proposto, in Markdown.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PlanRequest {
    pub id: String,
    pub text: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pick(labels: &[&str], text: Option<&str>) -> Answer {
        Answer { choices: labels.iter().map(|s| s.to_string()).collect(), text: text.map(Into::into) }
    }

    #[test]
    fn answers_are_checked_against_the_options() {
        let choice = |l: &str| Choice { label: l.into(), ..Default::default() };
        let mut q = Question { options: vec![choice("A"), choice("B")], ..Default::default() };
        assert!(q.accepts(&pick(&["A"], None)));
        assert!(q.accepts(&pick(&[], Some("altro"))));
        assert!(!q.accepts(&pick(&["C"], None)), "opzione inesistente");
        assert!(!q.accepts(&pick(&[], Some("  "))), "risposta vuota");
        assert!(!q.accepts(&pick(&["A", "B"], None)), "scelta singola");
        q.multi = true;
        assert!(q.accepts(&pick(&["A", "B"], Some("e poi"))));
        let r = QuestionRequest { id: "q".into(), questions: vec![q.clone(), q] };
        assert!(!r.accepts(&[pick(&["A"], None)]), "manca la seconda");
        assert!(r.accepts(&[pick(&["A"], None), pick(&["B"], None)]));
    }

    fn request(multi: &[bool]) -> QuestionRequest {
        let choice = |l: &str| Choice { label: l.into(), ..Default::default() };
        let q = |m: &bool| Question { options: vec![choice("A"), choice("B"), choice("C")], multi: *m, ..Default::default() };
        QuestionRequest { id: "q".into(), questions: multi.iter().map(q).collect() }
    }

    #[test]
    fn questions_are_answered_one_at_a_time() {
        let r = request(&[false, true]);
        let mut a = Answering::new(&r);
        assert_eq!((a.progress(), a.is_answered()), ((0, 2), false));
        assert_eq!(a.next(), None);
        assert_eq!(a.pick(9), None);
        assert_eq!(a.progress(), (0, 2), "senza risposta non si va avanti");
        assert_eq!(a.pick(1), None);
        assert_eq!(a.progress(), (1, 2));
        assert_eq!((a.pick(2), a.pick(0), a.pick(1), a.pick(1)), (None, None, None, None));
        assert!(a.is_picked(0) && !a.is_picked(1) && a.is_picked(2));
        let all = a.clone().next().unwrap();
        assert_eq!(all, [pick(&["B"], None), pick(&["A", "C"], None)]);
        assert!(r.accepts(&all));
        assert_eq!(a.say(" e D ").unwrap()[1], pick(&["A", "C"], Some("e D")), "parole insieme alle opzioni");
    }

    #[test]
    fn going_back_keeps_the_answers() {
        let mut a = Answering::new(&request(&[false, false]));
        a.pick(0);
        a.back();
        a.back();
        assert!(a.progress().0 == 0 && a.is_picked(0) && a.is_answered());
        assert_eq!(a.say("  "), None);
        assert_eq!(a.progress().0, 0);
        a.say("altro");
        a.back();
        assert_eq!((a.words(), a.is_picked(0)), (Some("altro"), false), "a scelta singola le parole prendono il posto");
        a.pick(2);
        assert_eq!(a.pick(1).unwrap(), [pick(&["C"], None), pick(&["B"], None)]);
    }

    #[test]
    fn free_and_missing_questions() {
        let free = QuestionRequest { id: "q".into(), questions: vec![Question::default()] };
        let mut a = Answering::new(&free);
        assert_eq!((a.pick(0), a.next()), (None, None));
        assert_eq!(a.say("sì"), Some(vec![pick(&[], Some("sì"))]));
        let mut none = Answering::new(&request(&[]));
        assert_eq!(none.question(), None);
        assert_eq!(none.say("x"), None);
        assert_eq!(none.next(), Some(Vec::new()));
    }
}
