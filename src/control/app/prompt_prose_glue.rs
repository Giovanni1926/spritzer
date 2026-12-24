//! Analisi della prosa del Prompt Cleaner: stato del modello, conferma della prima accensione e
//! operazioni chieste dalle impostazioni.

use super::App;
use crate::boundary::platform::window::PromptColors;
use crate::boundary::ui::explorer::PromptSetting;
use crate::entity::nli::ModelState;

/// Peso del modello da scaricare.
const MODEL_BYTES: u64 = 88_400_000;

const CONFIRM_TEXT: &str = "Per trovare le frasi in contrasto si scarica un modello di 88 MB (MiniLMv2, licenza MIT, da GitHub).\n\nMentre lavora usa circa 125 MB di memoria e la libera dopo un minuto. I testi restano sul computer.\n\nSenza il modello funzionano le sole regole.";

/// Stato in memoria del modello. Mancano download, lettura da disco ed eliminazione dei file
/// (`boundary::system::prose`).
#[derive(Default)]
pub(super) struct ProseState {
    pub(super) model: ModelState,
}

impl ProseState {
    fn download(&mut self) {
        if matches!(self.model, ModelState::Absent | ModelState::Failed(_)) {
            self.model = ModelState::Downloading { done: 0, total: MODEL_BYTES };
        }
    }

    fn cancel(&mut self) {
        if matches!(self.model, ModelState::Downloading { .. }) {
            self.model = ModelState::Absent;
        }
    }

    fn delete(&mut self) {
        if matches!(self.model, ModelState::Ready { .. }) {
            self.model = ModelState::Absent;
        }
    }

    /// Lo stato da mostrare: la cartella locale di `prompt_nli_dir` vale sul resto.
    fn shown(&self, local_dir: &str) -> ModelState {
        let dir = local_dir.trim();
        if dir.is_empty() { self.model.clone() } else { ModelState::Local(dir.to_string()) }
    }
}

/// Risposta alla conferma della prima accensione.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ProseChoice {
    Download,
    RulesOnly,
    Cancel,
}

/// Accendere l'analisi senza modello chiede conferma.
pub(super) fn needs_confirm(key: &PromptSetting, value: &str, model: &ModelState) -> bool {
    *key == PromptSetting::Prose && value == "1" && *model == ModelState::Absent
}

/// Pulsante scelto nella conferma (Esc o chiusura = Annulla).
fn confirm_choice(button: Option<usize>) -> ProseChoice {
    match button {
        Some(0) => ProseChoice::Download,
        Some(1) => ProseChoice::RulesOnly,
        _ => ProseChoice::Cancel,
    }
}

impl App {
    pub(super) fn prompt_prose_model_state(&self) -> ModelState {
        self.prose.shown(&self.config.prompt_nli_dir)
    }

    pub(super) fn prompt_prose_download(&mut self) {
        self.prose.download();
        self.prompt_settings_sync();
    }

    pub(super) fn prompt_prose_cancel(&mut self) {
        self.prose.cancel();
        self.prompt_settings_sync();
    }

    pub(super) fn prompt_prose_delete(&mut self) {
        self.prose.delete();
        self.prompt_settings_sync();
    }

    /// Conferma della prima accensione: «Scarica», «Solo regole» o «Annulla».
    pub(super) fn prompt_prose_ask(&mut self) -> ProseChoice {
        let t = self.theme;
        let colors = PromptColors { bg: t.mantle, fg: t.fg, muted: t.muted, field: t.surface, accent: t.accent, warn: t.warn, err: t.err };
        confirm_choice(self.win.choose(CONFIRM_TEXT, &["Scarica", "Solo regole", "Annulla"], colors))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::i18n::{Lang, t_str};

    #[test]
    fn confirm_only_when_turning_on_without_the_model() {
        assert!(needs_confirm(&PromptSetting::Prose, "1", &ModelState::Absent));
        assert!(!needs_confirm(&PromptSetting::Prose, "0", &ModelState::Absent));
        assert!(!needs_confirm(&PromptSetting::Templates, "1", &ModelState::Absent));
        for state in [
            ModelState::Downloading { done: 0, total: 1 },
            ModelState::Ready { bytes: 1 },
            ModelState::Local("x".into()),
            ModelState::Failed("x".into()),
        ] {
            assert!(!needs_confirm(&PromptSetting::Prose, "1", &state), "{state:?}");
        }
    }

    #[test]
    fn confirm_buttons_and_escape() {
        assert_eq!(confirm_choice(Some(0)), ProseChoice::Download);
        assert_eq!(confirm_choice(Some(1)), ProseChoice::RulesOnly);
        assert_eq!(confirm_choice(Some(2)), ProseChoice::Cancel);
        assert_eq!(confirm_choice(None), ProseChoice::Cancel);
    }

    #[test]
    fn confirm_text_is_translated() {
        let en = t_str(Lang::En, CONFIRM_TEXT);
        assert!(en.contains("88 MB") && en.contains("MIT") && en.contains("125 MB"), "{en}");
        assert_ne!(en, CONFIRM_TEXT);
    }

    #[test]
    fn download_cancel_delete_and_local_folder() {
        let mut s = ProseState::default();
        assert_eq!(s.shown(""), ModelState::Absent);
        s.delete();
        s.cancel();
        assert_eq!(s.model, ModelState::Absent);
        s.download();
        assert_eq!(s.model, ModelState::Downloading { done: 0, total: MODEL_BYTES });
        s.cancel();
        assert_eq!(s.model, ModelState::Absent);
        s.model = ModelState::Failed("rete".into());
        s.download();
        assert!(matches!(s.model, ModelState::Downloading { .. }));
        s.model = ModelState::Ready { bytes: 5 };
        s.download();
        assert_eq!(s.model, ModelState::Ready { bytes: 5 });
        assert_eq!(s.shown("  C:/m "), ModelState::Local("C:/m".into()));
        s.delete();
        assert_eq!(s.model, ModelState::Absent);
    }
}
