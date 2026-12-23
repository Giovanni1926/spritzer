//! Tasti della finestra del prompt (#192), lato vista: quando la finestra ha la tastiera,
//! navigazione delle note nell'ordine del pannello «Revisione» (cursore nel «Prima», nota
//! aperta, gruppo riaperto) e il pulsante sotto il mouse per i suggerimenti con la scorciatoia.
//! I tasti li smista il control (`src/control/app/prompt_keys_glue.rs`).

use super::review_panel::{next_note_after, review_order};
use super::{Hit, PromptAnalysis, PromptNote, PromptTransform, PromptView, byte_line_col, line_starts};
use crate::boundary::ui::explorer::Explorer;
use crate::boundary::ui::explorer::editor::Editor;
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

/// Dove finisce ogni nota vecchia in `new`: prima le note identiche, poi quelle con la stessa
/// famiglia, titolo e motivo (il testo si è spostato) scegliendo la posizione più vicina.
fn note_map_for_review(old: &[PromptNote], new: &[PromptNote]) -> Vec<Option<usize>> {
    let mut used = vec![false; new.len()];
    let mut map = vec![None; old.len()];
    for (oi, old_note) in old.iter().enumerate() {
        if let Some(ni) = (0..new.len()).find(|&i| !used[i] && new[i] == *old_note) {
            used[ni] = true;
            map[oi] = Some(ni);
        }
    }
    for (oi, old_note) in old.iter().enumerate() {
        if map[oi].is_some() {
            continue;
        }
        let nearest = (0..new.len())
            .filter(|&i| {
                !used[i]
                    && new[i].family == old_note.family
                    && new[i].title == old_note.title
                    && new[i].message == old_note.message
            })
            .min_by_key(|&i| new[i].range.start.abs_diff(old_note.range.start));
        if let Some(ni) = nearest {
            used[ni] = true;
            map[oi] = Some(ni);
        }
    }
    // Ultimo tentativo: la stessa famiglia e lo stesso titolo, per una nota il cui motivo è stato
    // aggiornato da dati arrivati in sottofondo.
    for (oi, old_note) in old.iter().enumerate() {
        if map[oi].is_some() {
            continue;
        }
        let nearest = (0..new.len())
            .filter(|&i| !used[i] && new[i].family == old_note.family && new[i].title == old_note.title)
            .min_by_key(|&i| new[i].range.start.abs_diff(old_note.range.start));
        if let Some(ni) = nearest {
            used[ni] = true;
            map[oi] = Some(ni);
        }
    }
    map
}

impl PromptView {
    /// Prima di sostituire le note con quelle di `new`: la nota aperta e il cursore seguono la
    /// loro nota; una nota appena risolta lascia il posto alla successiva nell'ordine del pannello.
    /// Gruppi e scorrimento restano com'erano.
    pub(super) fn keep_note_cursor(&mut self, new: &PromptAnalysis) {
        let map = note_map_for_review(&self.analysis.notes, &new.notes);
        let old_open = self.review.open();
        let old_cursor = self.note_cursor;
        let pending = self.review.take_pending_after();
        if let Some(anchor) = pending {
            match next_note_after(new, &anchor) {
                Some(i) => {
                    self.set_review_open_from(Some(i), new);
                    self.review.request_reveal(i);
                }
                None => self.set_review_open_from(None, new),
            }
            return;
        }
        let mapped_cursor = old_cursor.and_then(|i| map.get(i).copied().flatten());
        let mapped_open = old_open.and_then(|i| map.get(i).copied().flatten());
        if let Some(i) = mapped_open {
            // Una nuova analisi non cambia nota aperta, gruppi né scorrimento: nessun gruppo
            // viene riaperto qui.
            self.review.set_open(Some(i));
            self.note_cursor = Some(i);
        } else if old_open.is_some() {
            self.review.set_open(None);
            self.note_cursor = None;
        } else {
            self.note_cursor = mapped_cursor;
        }
    }

    /// Sposta la nota corrente nell'ordine del pannello (saltando i consigli coperti e le note
    /// ignorate); apre il suo gruppo e la porta a vista.
    fn step_note(&mut self, forward: bool) -> Option<usize> {
        let order = review_order(&self.analysis);
        let current = self.note_cursor.and_then(|i| order.iter().position(|&x| x == i));
        let pos = step(current, order.len(), forward)?;
        let i = order[pos];
        self.reveal_note(i);
        Some(i)
    }

    /// Seleziona la nota `i`, apre il suo gruppo, la porta a vista nel pannello e chiede la
    /// scheda sulla parola.
    pub(super) fn reveal_note(&mut self, i: usize) {
        self.set_review_open(Some(i));
        self.review.request_reveal(i);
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

impl Editor {
    /// Passa un tasto al testo: se il «Prima» cambia, l'ultimo gesto è scrivere (stringendo la
    /// finestra si resta sul testo). Vale per ogni editor, senza effetti fuori dalla finestra del
    /// prompt.
    pub(in crate::boundary::ui::explorer) fn prompt_typing<R>(&mut self, key: impl FnOnce(&mut Editor) -> R) -> R {
        let before = self.buf.version;
        let out = key(self);
        if self.buf.version != before
            && let Some(p) = self.prompt.as_deref_mut()
        {
            p.mark_writing();
        }
        out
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

    /// Azzera i template aperti e usati del prompt (dopo un invio riuscito).
    pub fn prompt_clear_templates(&mut self) {
        self.each_prompt_editor_mut(|e| {
            if let Some(p) = e.prompt.as_deref_mut() {
                p.clear_templates();
            }
        });
    }

    /// Passa alla nota successiva o precedente nell'ordine del pannello: il cursore del «Prima»
    /// va sulla sua parola. `false` se non ci sono note.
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

    /// Segna che la nota `i` è stata risolta: la prossima analisi apre la successiva nell'ordine
    /// del pannello.
    pub fn prompt_review_mark_advance(&mut self, c: Console, i: usize) {
        let _ = self.with_console_mut(c, |e| {
            if let Some(p) = e.prompt.as_deref_mut() {
                p.mark_review_advance(i);
            }
        });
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
    use super::super::review_panel::PanelGroup;
    use super::super::{NoteSeverity, PromptNote};
    use super::*;
    use crate::entity::console::ConsoleKind;
    use crate::entity::layout::Rect;
    use crate::entity::prompt::review::Family;

    fn note(title: &str, family: Family, severity: NoteSeverity, start: usize) -> PromptNote {
        PromptNote {
            range: start..start + 2,
            title: title.into(),
            message: "motivo".into(),
            severity,
            family,
            action: None,
            secondary_action: None,
            choices: Vec::new(),
            files: Vec::new(),
        }
    }

    #[test]
    fn only_keys_that_change_the_text_count_as_writing() {
        let mut e = Editor::console(Console { kind: ConsoleKind::Prompt, n: 1 }, std::path::Path::new(r"C:\ws"), "");
        let writing = |e: &Editor| e.prompt.as_deref().expect("finestra del prompt").writing;
        e.prompt_typing(|e| e.key(0x27, false, false, false));
        assert!(!writing(&e), "una freccia non è scrittura");
        e.prompt_typing(|e| e.char_unit(u16::from(b'a')));
        assert_eq!(e.buf.text(), "a");
        assert!(writing(&e));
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
    fn current_note_follows_the_new_analysis() {
        let mut p = PromptView::new();
        p.analysis.notes = vec![
            note("a", Family::Enfasi, NoteSeverity::Suggestion, 0),
            note("b", Family::Enfasi, NoteSeverity::Suggestion, 5),
        ];
        assert_eq!(p.step_note(true), Some(0));
        assert_eq!(p.step_note(true), Some(1));
        // Testo spostato e una nota nuova in cima: la corrente resta «b».
        p.apply_analysis(
            PromptAnalysis {
                notes: vec![
                    note("c", Family::Enfasi, NoteSeverity::Suggestion, 0),
                    note("a", Family::Enfasi, NoteSeverity::Suggestion, 3),
                    note("b", Family::Enfasi, NoteSeverity::Suggestion, 8),
                ],
                ..Default::default()
            },
            1,
        );
        assert_eq!(p.note_cursor, Some(2));
        assert_eq!(p.review_open_index(), Some(2));
        p.apply_analysis(PromptAnalysis { notes: vec![note("a", Family::Enfasi, NoteSeverity::Suggestion, 3)], ..Default::default() }, 2);
        assert_eq!(p.note_cursor, None);
        assert_eq!(p.review_open_index(), None);
    }

    #[test]
    fn keyboard_follows_the_panel_order_and_opens_closed_groups() {
        let mut p = PromptView::new();
        p.analysis.notes = vec![
            note("ortografia", Family::ParolaSconosciuta, NoteSeverity::Suggestion, 0),
            note("consiglio", Family::VerbiVaghi, NoteSeverity::Suggestion, 10),
            note("decidere", Family::FileRiferimento, NoteSeverity::Warning, 20),
            note("informazione", Family::Variabile, NoteSeverity::Info, 30),
        ];
        assert!(!p.review.is_group_open(PanelGroup::Spelling));
        // Primo Alt+Giù: prima cosa da decidere.
        assert_eq!(p.step_note(true), Some(2));
        assert_eq!(p.review_open_index(), Some(2));
        // Poi i consigli.
        assert_eq!(p.step_note(true), Some(1));
        // Poi Ortografia, che si apre da sola.
        assert_eq!(p.step_note(true), Some(0));
        assert!(p.review.is_group_open(PanelGroup::Spelling));
        // Infine Informazioni, e a capo si torna alla prima cosa da decidere.
        assert_eq!(p.step_note(true), Some(3));
        assert_eq!(p.step_note(true), Some(2));
        assert_eq!(p.step_note(false), Some(3));
    }

    #[test]
    fn keyboard_skips_ignored_notes() {
        let mut p = PromptView::new();
        p.analysis.notes = vec![
            note("ignorata", Family::FileRiferimento, NoteSeverity::Warning, 0),
            note("aperta", Family::FileNonSalvato, NoteSeverity::Warning, 10),
        ];
        p.analysis.checks = vec![crate::boundary::ui::explorer::NoteCheck::Checked, crate::boundary::ui::explorer::NoteCheck::None];
        assert_eq!(p.step_note(true), Some(1));
        assert_eq!(p.step_note(true), Some(1));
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

    #[test]
    fn current_note_is_the_open_one_and_has_its_action_for_alt_enter() {
        let mut ex = Explorer::new(true, 0.45, crate::entity::theme::by_name("Dracula"));
        ex.open_console(ConsoleKind::Prompt);
        let c = ex.find_console_kind(ConsoleKind::Prompt).unwrap();
        let mut n = note("Quale file intendi?", Family::FileRiferimento, NoteSeverity::Warning, 0);
        n.action = Some("Applica".into());
        ex.set_prompt_analysis(c, PromptAnalysis { notes: vec![n], ..Default::default() }, 0);
        assert!(ex.prompt_step_note(c, true));
        let (i, can, _) = ex.prompt_current_note(c).expect("nota corrente");
        assert_eq!(i, 0);
        assert!(can, "Alt+Invio può applicarla");
        // Una nota senza azione né candidati non si applica.
        ex.set_prompt_analysis(
            c,
            PromptAnalysis { notes: vec![note("Informativa", Family::Variabile, NoteSeverity::Info, 0)], ..Default::default() },
            1,
        );
        assert!(ex.prompt_step_note(c, true));
        assert!(!ex.prompt_current_note(c).unwrap().1);
    }

    #[test]
    fn cursor_offsets_follow_a_change_elsewhere() {
        let old = "sistema il file";
        let new = "correggi il file";
        assert_eq!(super::super::super::remap_offset(old, new, 0), 0);
        assert_eq!(super::super::super::remap_offset(old, new, 10), 11);
        assert_eq!(super::super::super::remap_offset(old, new, old.len()), new.len());
        let appended = format!("{old} altro");
        assert_eq!(super::super::super::remap_offset(old, &appended, old.len() - 4), old.len() - 4);
        assert_eq!(super::super::super::remap_offset("ciao mondo", "ciao bel mondo", 10), "ciao bel mondo".len());
    }

    #[test]
    fn note_map_matches_identical_notes_then_moved_ones() {
        let a = note("a", Family::Enfasi, NoteSeverity::Suggestion, 0);
        let b = note("b", Family::Enfasi, NoteSeverity::Suggestion, 5);
        let map = note_map_for_review(&[a.clone(), b.clone()], &[note("c", Family::Enfasi, NoteSeverity::Suggestion, 0), b.clone(), a.clone()]);
        assert_eq!(map, vec![Some(2), Some(1)]);
        // Stessa nota spostata nel testo.
        let moved = note("a", Family::Enfasi, NoteSeverity::Suggestion, 20);
        assert_eq!(note_map_for_review(&[a], &[moved]), vec![Some(0)]);
    }
}
