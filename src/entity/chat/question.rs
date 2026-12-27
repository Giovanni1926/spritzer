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
}
