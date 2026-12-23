//! Scorciatoie della finestra del prompt (#192): i tasti della tabella locale della keymap, che
//! valgono solo con la tastiera nella finestra (anche staccata), la scorciatoia globale che la
//! apre e il testo delle scorciatoie nei suggerimenti.

use super::App;
use super::prompt_glue::PromptOpen;
use crate::boundary::platform::clipboard;
use crate::boundary::ui::explorer::{FIXED_TRANSFORM, PromptTransform};
use crate::entity::i18n::{fill, tr};
use crate::entity::keymap::{Action, Chord, Keymap};

/// L'ultima trasformazione ancora annullabile.
fn last_undoable(transforms: &[PromptTransform]) -> Option<usize> {
    transforms.iter().rev().find(|t| !t.undone && t.id != FIXED_TRANSFORM).map(|t| t.id)
}

/// Il suggerimento `text` con in più la scorciatoia dell'azione `a`, se ha tasti.
fn tip_with_keys(text: String, a: Action, keymap: &Keymap) -> String {
    let key = |a: Action| keymap.shortcut(a);
    match a {
        Action::PromptSend => {
            let text = match key(a) {
                Some(k) => format!("{text} ({k})"),
                None => text,
            };
            match key(Action::PromptPasteAndSend) {
                Some(k) => format!("{text}\n{}", fill("{}: incolla gli appunti e invia", &[&k])),
                None => text,
            }
        }
        Action::PromptUndo => match key(a) {
            Some(k) => format!("{text}\n{}", fill("{}: annulla l'ultima, finita la scrittura da annullare", &[&k])),
            None => text,
        },
        Action::PromptNextNote => match (key(Action::PromptPrevNote), key(a), key(Action::PromptApplyNote)) {
            (Some(p), Some(n), Some(ap)) => format!("{text}\n\n{}", fill("{} / {}: nota precedente o successiva · {}: applica", &[&p, &n, &ap])),
            _ => text,
        },
        _ => match key(a) {
            Some(k) => format!("{text} ({k})"),
            None => text,
        },
    }
}

impl App {
    /// Tasto premuto con la tastiera nella finestra del prompt: `true` se è un suo tasto.
    /// `Ctrl+Z` passa all'editor finché c'è scrittura da annullare.
    pub(super) fn prompt_window_key(&mut self, chord: Chord) -> bool {
        let Some(a) = self.keymap.prompt_window(chord) else { return false };
        if a == Action::PromptUndo
            && let Some(snap) = self.explorer.prompt_snapshot()
            && self.explorer.prompt_can_undo(snap.console)
        {
            return false;
        }
        self.run_action(a);
        true
    }

    /// Azioni della finestra del prompt, dalla scorciatoia globale o dai tasti della finestra.
    pub(super) fn prompt_action(&mut self, a: Action) {
        if a == Action::PromptWindow {
            self.open_prompt_window(PromptOpen::Tools);
            return;
        }
        // Trasformazioni e note valgono per il testo analizzato: dopo una modifica si ricalcolano.
        let Some(mut snap) = self.explorer.prompt_snapshot() else { return };
        if snap.version != snap.analyzed_version {
            self.prompt_analyze_now();
            let Some(fresh) = self.explorer.prompt_snapshot() else { return };
            snap = fresh;
        }
        let console = snap.console;
        match a {
            Action::PromptSend => {
                if self.prompt_has_destination() {
                    self.prompt_send(true);
                } else {
                    self.status_msg = tr("Nessuna destinazione").to_string();
                }
            }
            Action::PromptPasteAndSend => {
                if !self.prompt_has_destination() {
                    self.status_msg = tr("Nessuna destinazione").to_string();
                } else {
                    // Gli appunti vanno in fondo al «Prima» come incollati e partono con i
                    // controlli e l'oscuramento di «Invia».
                    match clipboard::get_text().filter(|t| !t.trim().is_empty()) {
                        Some(text) => {
                            if self.explorer.append_prompt_pasted(console, &text) {
                                self.prompt_send(true);
                            }
                        }
                        None => self.status_msg = tr("Appunti vuoti").to_string(),
                    }
                }
            }
            Action::PromptCopy => {
                if !snap.after.is_empty() {
                    clipboard::set_text(&snap.after);
                    self.status_msg = tr("«Dopo» copiato").to_string();
                }
            }
            Action::PromptCapture => self.prompt_capture_screenshot(),
            Action::PromptUndo => {
                if let Some(id) = last_undoable(&self.explorer.prompt_transforms(console)) {
                    if !self.prompt.undone.contains(&id) {
                        self.prompt.undone.push(id);
                    }
                    self.prompt_analyze_now();
                }
            }
            Action::PromptPrevNote | Action::PromptNextNote => {
                if !self.explorer.prompt_step_note(console, a == Action::PromptNextNote) {
                    self.status_msg = tr("Nessuna nota").to_string();
                }
            }
            Action::PromptApplyNote => match self.explorer.prompt_current_note(console) {
                Some((i, true, (x, y))) => self.prompt_note_action(i, None, x, y),
                Some(_) => self.status_msg = tr("La nota corrente non ha un'azione").to_string(),
                None => self.status_msg = tr("Nessuna nota corrente").to_string(),
            },
            _ => {}
        }
        self.invalidate();
        self.dock_invalidate();
    }

    /// Suggerimento della finestra principale con la scorciatoia, sui pulsanti del prompt.
    pub(super) fn prompt_tip(&self, x: f32, y: f32, text: String) -> String {
        match self.explorer.prompt_hit_action(x, y) {
            Some(a) => tip_with_keys(text, a, &self.keymap),
            None => text,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn transform(id: usize, undone: bool) -> PromptTransform {
        PromptTransform { id, label: String::new(), saving_pct: None, undone, block: None }
    }

    #[test]
    fn undo_takes_the_last_active_transform() {
        assert_eq!(last_undoable(&[]), None);
        assert_eq!(last_undoable(&[transform(FIXED_TRANSFORM, false)]), None);
        let list = [transform(FIXED_TRANSFORM, false), transform(1, false), transform(2, false), transform(3, true)];
        assert_eq!(last_undoable(&list), Some(2));
    }

    #[test]
    fn tips_show_the_window_keys() {
        let k = Keymap::default();
        assert!(tip_with_keys("Invia".into(), Action::PromptSend, &k).starts_with("Invia (Ctrl+Enter)\nCtrl+Shift+Enter"));
        assert_eq!(tip_with_keys("Copia".into(), Action::PromptCopy, &k), "Copia (Ctrl+Shift+C)");
        assert!(tip_with_keys("Annulla".into(), Action::PromptUndo, &k).contains("Ctrl+Z"));
        let row = tip_with_keys("nota".into(), Action::PromptNextNote, &k);
        assert!(row.contains("Alt+Up / Alt+Down") && row.contains("Alt+Enter"), "{row}");
    }
}
