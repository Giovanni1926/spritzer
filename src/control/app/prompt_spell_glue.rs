//! Finestra del prompt: controllo ortografico e grammaticale del «Prima» (#188).
//!
//! Le regole stanno in `entity::prompt::spell`; qui si convertono le segnalazioni nelle note
//! della finestra (parole sconosciute con «Ignora» e «Aggiungi al dizionario», doppie maiuscole,
//! spazio prima della punteggiatura e apostrofo errato) e si salvano le scelte: le parole
//! ignorate nel workspace (`layout.json`) e quelle aggiunte al dizionario personale
//! (`config.toml`).

use super::App;
use crate::boundary::ui::explorer::{NoteSeverity, PromptNote};
use crate::entity::config::Config;
use crate::entity::i18n::{Lang, fill, lang, tr};
use crate::entity::prompt::review::Family;
use crate::entity::prompt::spell::{self, NoteKind, Spell};
use crate::entity::workspace_settings::WorkspaceSettings;

/// Note ortografiche per `text` secondo lingua dell'interfaccia, accensione, dizionario
/// personale e parole ignorate del workspace.
pub(super) fn notes(config: &Config, workspace: &WorkspaceSettings, text: &str) -> Vec<PromptNote> {
    if text.trim().is_empty() {
        return Vec::new();
    }
    let enabled = config.prompt_spell_check && config.spell_check;
    let spell = Spell::new(
        Lang::from_id(&config.language),
        enabled,
        config.spell_dictionary.iter().cloned(),
        workspace.spell_ignored.iter().cloned(),
    );
    spell.check(text).into_iter().map(convert).collect()
}

fn suggestions_line(suggestions: &[String]) -> Option<String> {
    (!suggestions.is_empty()).then(|| fill("forse: {}", &[&suggestions.join(", ")]))
}

fn convert(note: spell::Note) -> PromptNote {
    let (family, title, message, action, secondary_action) = match note.kind {
        NoteKind::UnknownWord => (
            Family::ParolaSconosciuta,
            tr("Parola sconosciuta").to_string(),
            suggestions_line(&note.suggestions).unwrap_or_else(|| note.text.clone()),
            Some(tr("Ignora").to_string()),
            Some(tr("Aggiungi al dizionario").to_string()),
        ),
        NoteKind::DoubleCapital => (
            Family::DoppieMaiuscole,
            tr("Doppie maiuscole").to_string(),
            String::new(),
            None,
            None,
        ),
        NoteKind::SpaceBeforePunctuation => (
            Family::SpazioPunteggiatura,
            tr("Spazio prima della punteggiatura").to_string(),
            String::new(),
            None,
            None,
        ),
        NoteKind::Apostrophe => (
            Family::Apostrofo,
            tr("Apostrofo errato").to_string(),
            suggestions_line(&note.suggestions).unwrap_or_default(),
            None,
            None,
        ),
    };
    PromptNote {
        range: note.range(),
        title,
        message,
        severity: NoteSeverity::Suggestion,
        family,
        action,
        secondary_action,
        choices: Vec::new(),
        files: Vec::new(),
    }
}

impl App {
    /// «Ignora» su una parola sconosciuta: la si ignora solo in questo workspace e si salva
    /// `layout.json`.
    pub(super) fn prompt_spell_ignore(&mut self, word: &str) {
        let Some(t) = self.tabs.get_mut(self.active) else { return };
        let mut spell = Spell::new(lang(), true, self.config.spell_dictionary.iter().cloned(), Vec::new());
        if !spell.ignore(word, &mut t.settings) {
            return;
        }
        self.save();
        self.status_msg = fill("Parola «{}» ignorata in questo workspace", &[word]);
        self.prompt_analyze_now();
        self.invalidate();
        self.dock_invalidate();
    }

    /// «Aggiungi al dizionario»: la parola va nel dizionario personale in `config.toml` e vale
    /// per tutti i workspace.
    pub(super) fn prompt_spell_add(&mut self, word: &str) {
        let dictionary = self.config.spell_dictionary.clone();
        let Some(t) = self.tabs.get_mut(self.active) else { return };
        let mut spell = Spell::new(lang(), true, dictionary, t.settings.spell_ignored.iter().cloned());
        if !spell.add_to_dictionary(word, &mut self.config, &mut t.settings) {
            return;
        }
        let saved = self.config.save();
        self.save();
        self.status_msg = match saved {
            Ok(()) => fill("Parola «{}» aggiunta al dizionario", &[word]),
            Err(e) => fill("salvataggio di config.toml: {}", &[&e.to_string()]),
        };
        self.prompt_analyze_now();
        self.invalidate();
        self.dock_invalidate();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn titles(notes: &[PromptNote]) -> Vec<(String, Option<String>, Option<String>)> {
        notes
            .iter()
            .map(|n| (n.title.clone(), n.action.clone(), n.secondary_action.clone()))
            .collect()
    }

    #[test]
    fn unknown_words_get_ignore_and_dictionary_actions() {
        let config = Config::default();
        let ws = WorkspaceSettings::default();
        let notes = notes(&config, &ws, "qwzx , perche' PARola");
        let n = titles(&notes);
        assert!(n.iter().any(|(t, a, s)| t == "Parola sconosciuta" && a.as_deref() == Some("Ignora") && s.as_deref() == Some("Aggiungi al dizionario")), "{n:?}");
        assert!(n.iter().any(|(t, a, s)| t == "Spazio prima della punteggiatura" && a.is_none() && s.is_none()));
        assert!(n.iter().any(|(t, a, s)| t == "Apostrofo errato" && a.is_none() && s.is_none()));
        assert!(n.iter().any(|(t, a, s)| t == "Doppie maiuscole" && a.is_none() && s.is_none()));
    }

    #[test]
    fn disabled_spell_check_returns_no_notes() {
        let config = Config { prompt_spell_check: false, ..Default::default() };
        assert!(notes(&config, &WorkspaceSettings::default(), "qwzx , perche'").is_empty());
        let config = Config { spell_check: false, ..Default::default() };
        assert!(notes(&config, &WorkspaceSettings::default(), "qwzx , perche'").is_empty());
    }

    #[test]
    fn language_and_workspace_ignored_words_are_respected() {
        let config = Config { language: "en".into(), ..Default::default() };
        let ws = WorkspaceSettings::default();
        let en = notes(&config, &ws, "hello wrod");
        assert_eq!(en.len(), 1);
        assert!(en[0].message.contains("word"), "{:?}", en[0].message);
        let config = Config::default();
        let ignored = WorkspaceSettings { spell_ignored: ["qwzx".to_string()].into_iter().collect(), ..Default::default() };
        assert!(notes(&config, &ignored, "qwzx").is_empty());
        // Codice fra backtick e percorsi non danno note.
        assert!(notes(&config, &ws, "vedi `qwzx , perche'` e src/entity/prompt/spell.rs").is_empty());
    }
}
