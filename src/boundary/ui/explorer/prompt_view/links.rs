//! Collegamento fra le parole (o frasi) del «Prima» e le note del pannello: mouse, click e salto
//! al testo.

use super::PromptView;
use crate::entity::prompt::review;
use std::ops::Range;

impl PromptView {
    /// Note del pannello sotto la parola nel «Prima», dalla piu importante; una frase intera lascia
    /// il primo posto alla nota su un tratto più stretto che contiene.
    fn word_notes_at(&self, x: f32, y: f32) -> Vec<usize> {
        let Some(spot) = super::super::prompt_card::spot_at(&self.note_words, x, y) else { return Vec::new() };
        let panel = self.analysis.notes.len();
        let mut notes: Vec<usize> = spot.notes.into_iter().filter(|&i| i < panel).collect();
        let narrow = spot.anchor.w;
        let wider = |i: usize| {
            self.analysis.other_range(i).is_some()
                && self.note_words.iter().filter(|(k, r)| *k == i && r.contains(x, y)).all(|(_, r)| r.w > narrow)
        };
        // Sopra un riferimento risolto dentro la frase risponde il riferimento, con la sua scheda.
        if self.note_words.iter().any(|(k, r)| *k >= panel && r.w <= narrow && r.contains(x, y)) {
            notes.retain(|&i| !wider(i));
        }
        notes.sort_by(|&a, &b| {
            let by_importance = || review::compare(&self.analysis.notes[a].review_meta(), &self.analysis.notes[b].review_meta());
            wider(a).cmp(&wider(b)).then_with(by_importance)
        });
        notes
    }

    /// Nota da illuminare sotto il punto: la prima, o quella aperta se è un'altra delle note su due
    /// frasi che stanno lì.
    fn hovered_word_note(&self, x: f32, y: f32) -> Option<usize> {
        let notes = self.word_notes_at(x, y);
        let first = *notes.first()?;
        let sentence = |i: usize| self.analysis.other_range(i).is_some();
        let open = self.review.open().filter(|&i| sentence(first) && sentence(i) && notes.contains(&i));
        Some(open.unwrap_or(first))
    }

    /// La frase della nota `i`: la sua, o con `other` quella dell'altro capo.
    fn phrase_range(&self, i: usize, other: bool) -> Option<Range<usize>> {
        if other {
            self.analysis.other_range(i)
        } else {
            self.analysis.notes.get(i).map(|n| n.range.clone())
        }
    }

    /// Il punto del «Prima» e la parola di una nota del pannello (cursore a manina). Su una frase
    /// intera il puntatore resta quello del testo: lì si clicca per scrivere.
    pub(crate) fn pointer_is_linked_word(&self, x: f32, y: f32) -> bool {
        self.review_visible && self.word_notes_at(x, y).first().is_some_and(|&i| self.analysis.other_range(i).is_none())
    }

    /// Aggiorna la nota illuminata dal collegamento parola ↔ nota; true se e cambiata.
    pub(crate) fn update_link_hover(&mut self, x: f32, y: f32) -> bool {
        let linked = if self.review_visible && !self.card.contains(x, y) {
            self.hovered_word_note(x, y).or_else(|| self.review.note_at(x, y))
        } else {
            None
        };
        self.review.set_hover_note(linked)
    }

    pub(crate) fn clear_link_hover(&mut self) -> bool {
        self.review.set_hover_note(None)
    }

    /// Click su una parola con «Revisione» a vista: apre la nota piu importante fra quelle
    /// sulla parola; ai click successivi passa alle altre. Restituisce l'intervallo della parola a
    /// cui portare il cursore; `None` su una frase in contrasto, dove il cursore va dove si è
    /// cliccato, per poterla correggere.
    pub(crate) fn click_link_word(&mut self, x: f32, y: f32) -> Option<Range<usize>> {
        if !self.review_visible {
            return None;
        }
        let notes = self.word_notes_at(x, y);
        let target = match self.review.open().and_then(|cur| notes.iter().position(|&n| n == cur)) {
            Some(pos) => notes[(pos + 1) % notes.len()],
            None => *notes.first()?,
        };
        self.set_review_open(Some(target));
        self.review.request_reveal(target);
        self.review.set_hover_note(Some(target));
        if self.analysis.other_range(target).is_some() {
            return None;
        }
        self.phrase_range(target, false)
    }

    pub(crate) fn take_text_jump_range(&mut self) -> Option<Range<usize>> {
        let (i, other) = self.text_jump.take()?;
        self.phrase_range(i, other)
    }
}
