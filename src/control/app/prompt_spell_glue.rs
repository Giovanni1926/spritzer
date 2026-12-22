//! Finestra del prompt: controllo ortografico e grammaticale del «Prima» (#188).
//!
//! Le regole stanno in `entity::prompt::spell`; qui si convertono le segnalazioni nelle note
//! della finestra (parole sconosciute, doppie maiuscole, spazio prima della punteggiatura e
//! apostrofo errato, ognuna con le forme proposte, «Ignora» e «Aggiungi al dizionario») e si
//! salvano le scelte: le parole ignorate nel workspace (`layout.json`) e quelle aggiunte al
//! dizionario personale (`config.toml`). «Correggi tutte» calcola in un solo passo la prima
//! forma proposta per ogni segnalazione che ne ha una (#209). L'ignoramento generale delle note
//! segue #208; le parole già ignorate (`spell_ignored`) restano rispettate.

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
    let (family, title, message) = match note.kind {
        NoteKind::UnknownWord => (
            Family::ParolaSconosciuta,
            tr("Parola sconosciuta").to_string(),
            suggestions_line(&note.suggestions).unwrap_or_else(|| note.text.clone()),
        ),
        NoteKind::DoubleCapital => (
            Family::DoppieMaiuscole,
            tr("Doppie maiuscole").to_string(),
            suggestions_line(&note.suggestions).unwrap_or_default(),
        ),
        NoteKind::SpaceBeforePunctuation => (
            Family::SpazioPunteggiatura,
            tr("Spazio prima della punteggiatura").to_string(),
            suggestions_line(&note.suggestions).unwrap_or_default(),
        ),
        NoteKind::Apostrophe => (
            Family::Apostrofo,
            tr("Apostrofo errato").to_string(),
            suggestions_line(&note.suggestions).unwrap_or_default(),
        ),
    };
    PromptNote {
        range: note.range(),
        title,
        message,
        severity: NoteSeverity::Suggestion,
        family,
        action: Some(tr("Ignora").to_string()),
        secondary_action: Some(tr("Aggiungi al dizionario").to_string()),
        choices: note.suggestions,
        files: Vec::new(),
    }
}

/// Sostituzioni di «Correggi tutte»: la prima forma proposta per ogni segnalazione che ne ha
/// una, calcolate sul testo corrente.
pub(super) fn fix_all_edits(config: &Config, workspace: &WorkspaceSettings, text: &str) -> Vec<(std::ops::Range<usize>, String)> {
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
    spell
        .check(text)
        .into_iter()
        .filter_map(|n| n.suggestions.first().map(|s| (n.range(), s.clone())))
        .collect()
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

    /// Applica una correzione ortografica singola (dalla scheda o dal tasto) in un passo di
    /// annulla, poi apre la nota successiva.
    pub(super) fn prompt_spell_replace(
        &mut self,
        console: crate::entity::console::Console,
        i: usize,
        range: std::ops::Range<usize>,
        replacement: String,
    ) {
        let Some(snap) = self.explorer.prompt_snapshot() else { return };
        let Some(next) = spell::apply_edits(&snap.text, vec![(range, replacement)]) else { return };
        if self.explorer.edit_prompt_text(console, &next) {
            self.explorer.prompt_review_mark_advance(console, i);
            self.prompt_analyze_now();
            self.invalidate();
            self.dock_invalidate();
        }
    }

    /// Applica la forma scelta alle note ortografiche `indices` (tutte le ripetizioni di una
    /// riga) in un solo passo di annulla.
    pub(super) fn prompt_spell_fix(&mut self, indices: &[usize], choice: usize) {
        let Some(snap) = self.explorer.prompt_snapshot() else { return };
        if snap.version != snap.analyzed_version {
            self.prompt_analyze_now();
            return;
        }
        let mut edits = Vec::new();
        for &i in indices {
            if let Some(super::prompt_glue::NoteDo::Spell { range, suggestions, .. }) = self.prompt.actions.get(i)
                && let Some(rep) = suggestions.get(choice)
            {
                edits.push((range.clone(), rep.clone()));
            }
        }
        let Some(next) = spell::apply_edits(&snap.text, edits) else { return };
        if self.explorer.edit_prompt_text(snap.console, &next) {
            if let Some(&first) = indices.first() {
                self.explorer.prompt_review_mark_advance(snap.console, first);
            }
            self.prompt_analyze_now();
            self.invalidate();
            self.dock_invalidate();
        }
    }

    /// «Correggi tutte»: applica la prima forma proposta a ogni nota ortografica che ne ha una,
    /// in un solo passo di `Ctrl+Z`; le altre restano.
    pub(super) fn prompt_spell_fix_all(&mut self) {
        let Some(snap) = self.explorer.prompt_snapshot() else { return };
        if snap.version != snap.analyzed_version {
            self.prompt_analyze_now();
            return;
        }
        let workspace = self.tabs.get(self.active).map(|t| t.settings.clone()).unwrap_or_default();
        let edits = fix_all_edits(&self.config, &workspace, &snap.text);
        let Some(next) = spell::apply_edits(&snap.text, edits) else { return };
        if self.explorer.edit_prompt_text(snap.console, &next) {
            self.prompt_analyze_now();
            self.invalidate();
            self.dock_invalidate();
        }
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
    fn spelling_notes_offer_ignore_dictionary_and_proposed_forms() {
        let config = Config::default();
        let ws = WorkspaceSettings::default();
        let found = notes(&config, &ws, "caza , perche' PARola");
        let n = titles(&found);
        for (title, a, s) in &n {
            assert_eq!(a.as_deref(), Some("Ignora"), "{title}: {n:?}");
            assert_eq!(s.as_deref(), Some("Aggiungi al dizionario"), "{title}: {n:?}");
        }
        assert!(n.iter().any(|(t, _, _)| t == "Parola sconosciuta"), "{n:?}");
        assert!(n.iter().any(|(t, _, _)| t == "Spazio prima della punteggiatura"), "{n:?}");
        assert!(n.iter().any(|(t, _, _)| t == "Apostrofo errato"), "{n:?}");
        assert!(n.iter().any(|(t, _, _)| t == "Doppie maiuscole"), "{n:?}");
        // Ogni regola ha la sua forma proposta come pulsante; senza forme vicine la nota resta
        // con soli «Ignora» e «Aggiungi al dizionario».
        for note in &found {
            assert!(!note.choices.is_empty(), "{}: {:?}", note.title, note.message);
        }
        let no_form = notes(&config, &ws, "qqqqqq");
        assert_eq!(no_form.len(), 1);
        assert!(no_form[0].choices.is_empty(), "{:?}", no_form[0].choices);
    }

    #[test]
    fn fix_all_edits_corrects_every_kind_it_and_en_and_keeps_code_paths() {
        let config = Config::default();
        let ws = WorkspaceSettings::default();
        let text = "Città: caza e perche' PARola l' acqua , `caza , perche'` src/entity/caza.rs";
        let edits = fix_all_edits(&config, &ws, text);
        let fixed = spell::apply_edits(text, edits).expect("correzioni");
        assert_eq!(fixed, "Città: casa e perché Parola l'acqua, `caza , perche'` src/entity/caza.rs");
        let en = Config { language: "en".into(), ..Default::default() };
        let en_text = "helo wrod";
        let en_edits = fix_all_edits(&en, &ws, en_text);
        assert_eq!(spell::apply_edits(en_text, en_edits).as_deref(), Some("hello word"));
        // Una parola senza forma vicina non entra nelle sostituzioni e resta com'è.
        let lone = "qqqqqq";
        assert!(spell::apply_edits(lone, fix_all_edits(&config, &ws, lone)).is_none());
        // Controllo spento: nessuna correzione.
        let off = Config { spell_check: false, ..Default::default() };
        assert!(fix_all_edits(&off, &ws, "caza").is_empty());
    }

    #[test]
    fn repeated_words_are_corrected_all_in_one_pass() {
        let config = Config::default();
        let ws = WorkspaceSettings::default();
        let text = "caza e caza";
        let found = notes(&config, &ws, text);
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].choices.first().map(String::as_str), Some("casa"));
        let edits = fix_all_edits(&config, &ws, text);
        assert_eq!(spell::apply_edits(text, edits).as_deref(), Some("casa e casa"));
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
