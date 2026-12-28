//! Stima dei token di un testo, calibrata per tipo di testo e famiglia di modello.
//!
//! Una stima grossolana a 4 caratteri per token dimezza i conteggi veri dei transcript:
//! nei transcript del progetto il rapporto misurato è circa 2,06 caratteri per token per il
//! codice Rust, 2,17 per la prosa e il Markdown in italiano, 1,9 per l'output di comandi.
//! Qui quei rapporti stanno in una tabella per famiglia di modello, che potrà essere
//! ricalcolata dallo storico dei prompt. Niente vocabolario BPE: peserebbe megabyte
//! contro il budget di ±50 KB e sbaglierebbe comunque di un fattore fra 1,6 e 1,9.
//!
//! La stessa stima serve al pannello del consumo (`usage.rs`) e al costo dei messaggi della conversazione.

/// Tipo di testo da stimare.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TextKind {
    /// Codice sorgente e configurazioni.
    Code,
    /// Prosa, Markdown e istruzioni in linguaggio naturale.
    Prose,
    /// Output di comandi, log, JSON e tracce.
    Output,
    /// Tipo sconosciuto o testo misto.
    Unknown,
}

impl TextKind {
    pub const ALL: [TextKind; 4] = [TextKind::Code, TextKind::Prose, TextKind::Output, TextKind::Unknown];

    const fn index(self) -> usize {
        match self {
            TextKind::Code => 0,
            TextKind::Prose => 1,
            TextKind::Output => 2,
            TextKind::Unknown => 3,
        }
    }
}

/// Famiglia di tokenizer di un modello.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ModelFamily {
    Claude,
    OpenAi,
    Google,
    Other,
}

impl ModelFamily {
    pub const ALL: [ModelFamily; 4] = [ModelFamily::Claude, ModelFamily::OpenAi, ModelFamily::Google, ModelFamily::Other];

    const fn index(self) -> usize {
        match self {
            ModelFamily::Claude => 0,
            ModelFamily::OpenAi => 1,
            ModelFamily::Google => 2,
            ModelFamily::Other => 3,
        }
    }

    /// Famiglia ricavata dal nome del modello (per esempio `claude-opus-5-5`, `gpt-5`,
    /// `gemini-2.5-pro`). I nomi sconosciuti o vuoti ricadono in `Other`.
    pub fn from_model(model: &str) -> Self {
        let m = model.trim().to_ascii_lowercase();
        if m.starts_with("claude") {
            ModelFamily::Claude
        } else if m.starts_with("gpt") || m.starts_with("o1") || m.starts_with("o3") || m.starts_with("o4") || m.contains("codex") {
            ModelFamily::OpenAi
        } else if m.starts_with("gemini") {
            ModelFamily::Google
        } else {
            ModelFamily::Other
        }
    }
}

/// Tabella dei rapporti caratteri/token per famiglia di modello e tipo di testo.
///
/// I valori di partenza sono i rapporti misurati sui transcript del progetto; le famiglie
/// diverse da Claude per ora usano gli stessi rapporti finché lo storico non li ricalcola.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RatioTable {
    /// `chars_per_token[family][kind]`: quanti caratteri valgono in media un token.
    chars_per_token: [[f64; 4]; 4],
}

impl RatioTable {
    /// Tabella di partenza, calibrata sui transcript del progetto.
    pub const DEFAULT: RatioTable = RatioTable {
        chars_per_token: [
            // Code, Prose, Output, Unknown
            [2.06, 2.17, 1.90, 2.10], // Claude
            [2.06, 2.17, 1.90, 2.10], // OpenAI
            [2.06, 2.17, 1.90, 2.10], // Google
            [2.06, 2.17, 1.90, 2.10], // Altro
        ],
    };

    /// Rapporto caratteri/token per la famiglia e il tipo di testo.
    pub fn ratio(&self, family: ModelFamily, kind: TextKind) -> f64 {
        self.chars_per_token[family.index()][kind.index()]
    }

    /// Imposta il rapporto per famiglia e tipo di testo (per esempio dallo storico dei
    /// prompt). I valori non positivi vengono ignorati.
    pub fn set(&mut self, family: ModelFamily, kind: TextKind, chars_per_token: f64) {
        if chars_per_token.is_finite() && chars_per_token > 0.0 {
            self.chars_per_token[family.index()][kind.index()] = chars_per_token;
        }
    }

    /// Stima i token di un numero di caratteri.
    pub fn estimate_chars(&self, chars: u64, kind: TextKind, family: ModelFamily) -> u64 {
        if chars == 0 {
            return 0;
        }
        let ratio = self.ratio(family, kind);
        (chars as f64 / ratio).ceil() as u64
    }

    /// Stima i token di un testo.
    pub fn estimate(&self, text: &str, kind: TextKind, family: ModelFamily) -> u64 {
        self.estimate_chars(text.chars().count() as u64, kind, family)
    }
}

/// Stima i token di un testo con la tabella di partenza, come testo di tipo `kind` per
/// modelli Claude.
pub fn estimate(text: &str, kind: TextKind) -> u64 {
    estimate_for(text, kind, ModelFamily::Claude)
}

/// Stima i token di un testo con la tabella di partenza per una famiglia di modello.
pub fn estimate_for(text: &str, kind: TextKind, family: ModelFamily) -> u64 {
    RatioTable::DEFAULT.estimate(text, kind, family)
}

/// Stima i token di un numero di caratteri con la tabella di partenza.
pub fn estimate_chars(chars: u64, kind: TextKind, family: ModelFamily) -> u64 {
    RatioTable::DEFAULT.estimate_chars(chars, kind, family)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_text_is_zero() {
        assert_eq!(estimate("", TextKind::Prose), 0);
        assert_eq!(estimate_chars(0, TextKind::Code, ModelFamily::Claude), 0);
    }

    #[test]
    fn italian_markdown_within_ten_percent() {
        // docs/ARCHITETTURA.md alla versione misurata: 202.622 caratteri, 91.753 token veri.
        let text = "x".repeat(202_622);
        let est = estimate(&text, TextKind::Prose);
        assert!((82_600..=100_900).contains(&est), "stima {est} fuori dal ±10% di 91.753");
        assert!(est >= 91_753 - 10_000 && est <= 91_753 + 10_000, "stima {est} troppo lontana");
    }

    #[test]
    fn rust_code_ratio() {
        let est = estimate_chars(202_622, TextKind::Code, ModelFamily::Claude);
        assert_eq!(est, 98_361);
        assert!((88_560..=108_240).contains(&est));
    }

    #[test]
    fn ratios_per_kind_and_family() {
        assert_eq!(estimate_chars(190, TextKind::Output, ModelFamily::Claude), 100);
        assert_eq!(estimate_chars(206, TextKind::Code, ModelFamily::OpenAi), 100);
        assert_eq!(estimate_chars(217, TextKind::Prose, ModelFamily::Google), 100);
        assert_eq!(estimate_chars(210, TextKind::Unknown, ModelFamily::Other), 100);
    }

    #[test]
    fn counts_chars_not_bytes() {
        // "è" è un carattere ma due byte UTF-8.
        assert_eq!(estimate("è", TextKind::Prose), 1);
        assert_eq!(estimate("èè", TextKind::Code), 1);
        assert_eq!(estimate("12345", TextKind::Prose), 3);
    }

    #[test]
    fn model_family_from_model() {
        assert_eq!(ModelFamily::from_model("claude-opus-5-5"), ModelFamily::Claude);
        assert_eq!(ModelFamily::from_model("Claude-Sonnet-4"), ModelFamily::Claude);
        assert_eq!(ModelFamily::from_model("gpt-5.1"), ModelFamily::OpenAi);
        assert_eq!(ModelFamily::from_model("o3-mini"), ModelFamily::OpenAi);
        assert_eq!(ModelFamily::from_model("codex-mini"), ModelFamily::OpenAi);
        assert_eq!(ModelFamily::from_model("gemini-2.5-pro"), ModelFamily::Google);
        assert_eq!(ModelFamily::from_model(""), ModelFamily::Other);
        assert_eq!(ModelFamily::from_model("llama-3"), ModelFamily::Other);
    }

    #[test]
    fn table_can_be_recalibrated() {
        let mut t = RatioTable::DEFAULT;
        assert_eq!(t.ratio(ModelFamily::Claude, TextKind::Prose), 2.17);
        t.set(ModelFamily::Claude, TextKind::Prose, 2.5);
        assert_eq!(t.ratio(ModelFamily::Claude, TextKind::Prose), 2.5);
        assert_eq!(t.estimate("101 chars", TextKind::Prose, ModelFamily::Claude), 4);
        // I valori non validi non cambiano la tabella.
        t.set(ModelFamily::Claude, TextKind::Prose, 0.0);
        t.set(ModelFamily::Claude, TextKind::Prose, -1.0);
        t.set(ModelFamily::Claude, TextKind::Prose, f64::NAN);
        assert_eq!(t.ratio(ModelFamily::Claude, TextKind::Prose), 2.5);
        assert_eq!(t.ratio(ModelFamily::OpenAi, TextKind::Prose), 2.17);
    }
}
