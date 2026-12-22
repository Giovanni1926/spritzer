//! Tasti della finestra del prompt (#192), lato vista: quando la finestra ha la tastiera,
//! navigazione delle note (cursore nel «Prima», riga evidenziata nell'elenco, scheda) e il
//! pulsante sotto il mouse per i suggerimenti con la scorciatoia. I tasti li smista il control
//! (`src/control/app/prompt_keys_glue.rs`).

use super::{Hit, PromptAnalysis, PromptTransform, PromptView, ROW_H, byte_line_col, line_starts};
use crate::boundary::ui::explorer::Explorer;
use crate::entity::console::Console;
use crate::entity::keymap::Action;
use crate::entity::text::buffer::Pos;

/// Nota dopo (`forward`) o prima di `current` fra `len`, a giro; senza nota corrente la prima o
/// l'ultima.
fn step(current: Option<usize>, len: usize, forward: bool) -> Option<usize> {
    if len == 0 {
        return None;
    }
    Some(match current.filter(|i| *i < len) {
        Some(i) if forward => (i + 1) % len,
        Some(i) => (i + len - 1) % len,
        None if forward => 0,
        None => len - 1,
    })
}

/// Scorrimento dell'elenco, alto `h`, con cui la riga `i` si vede tutta.
fn scroll_to_row(scroll: f32, i: usize, h: f32) -> f32 {
    let top = i as f32 * ROW_H;
    let view = (h - 8.0).max(ROW_H);
    if top < scroll {
        top
    } else if top + ROW_H > scroll + view {
        top + ROW_H - view
    } else {
        scroll
    }
}

impl PromptView {
    /// Prima di sostituire le note con quelle di `new`: la nota corrente segue la sua (identica,
    /// o con lo stesso titolo e motivo se il testo si è spostato).
    pub(super) fn keep_note_cursor(&mut self, new: &PromptAnalysis) {
        self.note_cursor = self.note_cursor.and_then(|i| {
            let old = self.analysis.notes.get(i)?;
            new.notes
                .iter()
                .position(|n| n == old)
                .or_else(|| new.notes.iter().position(|n| n.title == old.title && n.message == old.message))
        });
    }

    /// Sposta la nota corrente; l'elenco scorre fino alla sua riga e la scheda si apre al
    /// prossimo disegno, quando la parola è a vista.
    fn step_note(&mut self, forward: bool) -> Option<usize> {
        let i = step(self.note_cursor, self.analysis.notes.len(), forward)?;
        self.reveal_note(i);
        Some(i)
    }

    /// Seleziona la nota `i`, porta l'elenco alla sua riga e chiede la scheda.
    pub(super) fn reveal_note(&mut self, i: usize) {
        self.note_cursor = Some(i);
        if let Some(list) = self.layout.list {
            let toolbar = self.list_toolbar_h();
            let h = (list.h - toolbar).max(super::ROW_H);
            self.list_scroll = scroll_to_row(self.list_scroll, i, h);
        } else {
            self.list_scroll = 0.0;
        }
        self.card.request(i);
    }

    /// Azione di cui il pulsante (o la riga di nota) sotto il punto ha la scorciatoia.
    fn hit_action(&self, x: f32, y: f32) -> Option<Action> {
        match self.hits.iter().rev().find(|(_, r)| r.contains(x, y)) {
            Some((Hit::Send, _)) => Some(Action::PromptSend),
            Some((Hit::Copy, _)) => Some(Action::PromptCopy),
            Some((Hit::Transform(_), _)) => Some(Action::PromptUndo),
            Some(_) => None,
            None => self.note_tips.iter().any(|(_, r)| r.contains(x, y)).then_some(Action::PromptNextNote),
        }
    }
}

impl Explorer {
    /// La tastiera è della finestra del prompt (pannello attivo, anche in una finestra
    /// staccata dentro [`Explorer::with_floating`]): solo qui valgono i suoi tasti,
    /// tranne mentre si scrive nel pannello «Libreria» (#178).
    pub fn prompt_focused(&self) -> bool {
        self.renaming.is_none()
            && self.creating.is_none()
            && self.focus_editor()
            && self.image.is_none()
            && self.diff.is_none()
            && self
                .editor
                .as_ref()
                .is_some_and(|e| e.is_prompt_console() && !e.prompt.as_deref().is_some_and(|p| p.library.has_focus() || p.microplan.has_focus() || p.settings.is_open()))
    }

    /// C'è ancora qualcosa da annullare nella scrittura del «Prima».
    pub fn prompt_can_undo(&mut self, c: Console) -> bool {
        self.with_console_mut(c, |e| e.buf.can_undo()).unwrap_or(false)
    }

    /// Trasformazioni mostrate nella finestra.
    pub fn prompt_transforms(&mut self, c: Console) -> Vec<PromptTransform> {
        self.with_console_mut(c, |e| e.prompt.as_deref().map(|p| p.analysis.transforms.clone()))
            .flatten()
            .unwrap_or_default()
    }

    /// Passa alla nota successiva o precedente: il cursore del «Prima» va sulla sua parola.
    /// `false` se non ci sono note.
    pub fn prompt_step_note(&mut self, c: Console, forward: bool) -> bool {
        self.with_console_mut(c, |e| {
            let text = e.buf.text();
            let Some(p) = e.prompt.as_deref_mut() else { return false };
            let Some(i) = p.step_note(forward) else { return false };
            let range = p.analysis.notes[i].range.clone();
            // Le note senza un tratto di testo (riassuntive) non muovono il cursore.
            if !range.is_empty() {
                let mut at = range.start.min(text.len());
                while !text.is_char_boundary(at) {
                    at -= 1;
                }
                let (line, col) = byte_line_col(&line_starts(&text), &text, at);
                e.buf.move_to(Pos::new(line, col), false);
                e.ensure_visible();
            }
            true
        })
        .unwrap_or(false)
    }

    /// Nota corrente, se ha un'azione, e il punto in cui aprire il suo eventuale menu.
    pub fn prompt_current_note(&mut self, c: Console) -> Option<(usize, bool, (f32, f32))> {
        self.with_console_mut(c, |e| {
            let p = e.prompt.as_deref()?;
            let i = p.note_cursor?;
            let note = p.analysis.notes.get(i)?;
            let at = p
                .note_words
                .iter()
                .find(|(k, _)| *k == i)
                .map(|(_, r)| (r.x, r.y + r.h))
                .or_else(|| p.layout.list.map(|l| (l.x, l.y)))
                .unwrap_or_default();
            Some((i, note.action.is_some() || !note.choices.is_empty(), at))
        })
        .flatten()
    }

    /// Scorciatoia da aggiungere al suggerimento sotto il punto, nella finestra principale.
    pub fn prompt_hit_action(&self, x: f32, y: f32) -> Option<Action> {
        self.editor.as_ref()?.prompt.as_deref()?.hit_action(x, y)
    }
}

#[cfg(test)]
mod tests {
    use super::super::{NoteSeverity, PromptNote};
    use super::*;
    use crate::entity::layout::Rect;
    use crate::entity::prompt::review::Family;

    fn note(title: &str, start: usize) -> PromptNote {
        PromptNote {
            range: start..start + 2,
            title: title.into(),
            message: "motivo".into(),
            severity: NoteSeverity::Info,
            family: Family::Enfasi,
            action: None,
            secondary_action: None,
            choices: Vec::new(),
            files: Vec::new(),
        }
    }

    #[test]
    fn stepping_wraps_and_starts_from_the_ends() {
        assert_eq!(step(None, 0, true), None);
        assert_eq!(step(None, 3, true), Some(0));
        assert_eq!(step(None, 3, false), Some(2));
        assert_eq!(step(Some(2), 3, true), Some(0));
        assert_eq!(step(Some(0), 3, false), Some(2));
        // Indice rimasto da un'analisi con più note.
        assert_eq!(step(Some(7), 3, true), Some(0));
    }

    #[test]
    fn list_scrolls_only_as_needed() {
        let h = 3.0 * ROW_H + 8.0;
        assert_eq!(scroll_to_row(0.0, 2, h), 0.0);
        assert_eq!(scroll_to_row(0.0, 4, h), 2.0 * ROW_H);
        assert_eq!(scroll_to_row(2.0 * ROW_H, 1, h), ROW_H);
    }

    #[test]
    fn current_note_follows_the_new_analysis() {
        let mut p = PromptView::new();
        p.analysis.notes = vec![note("a", 0), note("b", 5)];
        assert_eq!(p.step_note(true), Some(0));
        assert_eq!(p.step_note(true), Some(1));
        // Testo spostato e una nota nuova in cima: la corrente resta «b».
        p.apply_analysis(PromptAnalysis { notes: vec![note("c", 0), note("a", 3), note("b", 8)], ..Default::default() }, 1);
        assert_eq!(p.note_cursor, Some(2));
        p.apply_analysis(PromptAnalysis { notes: vec![note("a", 3)], ..Default::default() }, 2);
        assert_eq!(p.note_cursor, None);
    }

    #[test]
    fn buttons_and_note_rows_name_their_action() {
        let mut p = PromptView::new();
        p.hits = vec![(Hit::Send, Rect::new(0.0, 0.0, 10.0, 10.0)), (Hit::Copy, Rect::new(20.0, 0.0, 10.0, 10.0))];
        p.note_tips = vec![(0, Rect::new(0.0, 40.0, 100.0, 10.0))];
        assert_eq!(p.hit_action(5.0, 5.0), Some(Action::PromptSend));
        assert_eq!(p.hit_action(25.0, 5.0), Some(Action::PromptCopy));
        assert_eq!(p.hit_action(50.0, 45.0), Some(Action::PromptNextNote));
        assert_eq!(p.hit_action(50.0, 90.0), None);
    }
}
