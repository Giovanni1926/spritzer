//! Profilo del modello (`model.json`, accanto ai pesi): quanto pesa il suo giudizio, quante coppie
//! confrontare, soglie e cornice. Un modello più preciso cambia profilo, non codice.

use serde::{Deserialize, Serialize};

/// Quanto conta un contrasto visto solo dal modello.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Level {
    /// Va in «Consigli».
    #[default]
    Advise,
    /// Va in «Da decidere».
    Decide,
}

/// Quali coppie arrivano al modello.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Breadth {
    /// Solo quelle scelte dalle regole: stesso bersaglio o stesso concetto.
    #[default]
    Filtered,
    /// Anche quelle senza niente in comune, dopo le altre e fino a [`Profile::max_pairs`]. È per un
    /// modello preciso: i suoi contrasti valgono anche senza un segno opposto visto dalle regole.
    Wide,
}

/// Soglie sui punteggi, quelle del prototipo.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Thresholds {
    /// Contraddizione in tutti e due i versi.
    pub contrast_both: f32,
    /// Contraddizione nel verso più forte, senza l'appoggio delle regole.
    pub contrast_alone: f32,
    /// Implicazione massima ammessa insieme a `contrast_alone`.
    pub contrast_alone_entailment: f32,
    /// Contraddizione nel verso più forte quando le regole vedono azioni opposte.
    pub contrast_backed: f32,
    /// Implicazione massima ammessa insieme a `contrast_backed`.
    pub contrast_backed_entailment: f32,
    /// Contraddizione fra un vincolo rigido e un permesso.
    pub contrast_allowed: f32,
    /// Implicazione in tutti e due i versi per una ripetizione.
    pub repetition: f32,
    /// Contraddizione massima ammessa insieme a `repetition`.
    pub repetition_contrast: f32,
}

impl Default for Thresholds {
    fn default() -> Self {
        Thresholds {
            contrast_both: 0.52,
            contrast_alone: 0.92,
            contrast_alone_entailment: 0.10,
            contrast_backed: 0.78,
            contrast_backed_entailment: 0.22,
            contrast_allowed: 0.48,
            repetition: 0.65,
            repetition_contrast: 0.25,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Profile {
    /// Nome del modello, per i messaggi e le misure.
    pub name: String,
    pub level: Level,
    pub breadth: Breadth,
    /// Coppie confrontate al massimo per prompt.
    pub max_pairs: usize,
    pub thresholds: Thresholds,
    /// Cornice attorno a ogni frase; `{}` è la frase.
    pub frame: String,
}

impl Default for Profile {
    fn default() -> Self {
        Profile {
            name: "minilmv2-l6-nli-it-en".into(),
            level: Level::Advise,
            breadth: Breadth::Filtered,
            max_pairs: 40,
            thresholds: Thresholds::default(),
            frame: "Il sistema deve rispettare questa regola: {}".into(),
        }
    }
}

impl Profile {
    /// Profilo scritto in `model.json`; i campi che mancano hanno il valore predefinito.
    pub fn parse(json: &str) -> Result<Self, String> {
        let profile: Profile = serde_json::from_str(json).map_err(|e| e.to_string())?;
        if !profile.frame.contains("{}") {
            return Err("frame senza {}".into());
        }
        Ok(profile)
    }

    /// La frase nella cornice, con gli spazi ridotti a uno e il punto finale.
    pub fn framed(&self, text: &str) -> String {
        let mut clean = text.split_whitespace().collect::<Vec<_>>().join(" ");
        if clean.is_empty() {
            return clean;
        }
        if !clean.ends_with(['.', '!', '?']) {
            clean.push('.');
        }
        self.frame.replacen("{}", &clean, 1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_fields_keep_the_defaults() {
        let p = Profile::parse(r#"{"level": "decide", "thresholds": {"contrast_both": 0.7}}"#).unwrap();
        assert_eq!(p.level, Level::Decide);
        assert_eq!(p.breadth, Breadth::Filtered);
        assert_eq!(p.thresholds.contrast_both, 0.7);
        assert_eq!(p.thresholds.contrast_alone, Thresholds::default().contrast_alone);
        assert!(Profile::parse(r#"{"frame": "senza posto"}"#).is_err());
    }

    #[test]
    fn frame_adds_the_full_stop_once() {
        let p = Profile::default();
        assert_eq!(p.framed("  Non toccare\n le API "), "Il sistema deve rispettare questa regola: Non toccare le API.");
        assert_eq!(p.framed("Fatto!"), "Il sistema deve rispettare questa regola: Fatto!");
        assert_eq!(p.framed("  "), "");
    }
}
