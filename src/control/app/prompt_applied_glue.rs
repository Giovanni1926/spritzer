//! Note applicate della finestra del prompt (#208): dati per «Fatte e ignorate» con
//! «Ripristina» e voci del menu «⋯» della nota aperta.

use super::prompt_claims_glue::CorrectionRef;
use crate::boundary::ui::explorer::PromptNote;
use crate::entity::prompt::lint::RuleId;
use crate::entity::prompt::resolve::Candidate;
use std::ops::Range;

/// Nota applicata con «Ripristina» in «Fatte e ignorate» (#208).
#[derive(Clone)]
pub(super) struct AppliedNote {
    pub(super) note: PromptNote,
    pub(super) kind: AppliedKind,
}

/// Come ripristinare una nota applicata.
#[derive(Clone)]
pub(super) enum AppliedKind {
    /// Correzione meccanica o verifica: sostituisce `range` (che contiene ancora `after`) con
    /// `before`; la nota resta ripristinabile solo finché il testo scritto è identico.
    Text { range: std::ops::Range<usize>, before: String, after: String },
    /// Scelta fra candidati: «Ripristina» dimentica la scelta e riapre il menu.
    Choice { mention: String, candidates: Vec<Candidate> },
    /// «Aggiungi la correzione» di un'affermazione smentita.
    Correction(CorrectionRef),
}

/// Voce del menu «⋯» della nota aperta (#208).
#[derive(Clone)]
pub(super) enum NoteMenuAction {
    MuteRule(RuleId),
    SpellAdd(String),
}

/// La nota applicata corrisponde alla nota mostrata `n` (per il suo indice nella vista).
pub(super) fn applied_matches_note(a: &AppliedNote, n: &PromptNote) -> bool {
    let base = a.note.title == n.title && a.note.family == n.family;
    match &a.kind {
        AppliedKind::Text { range, .. } => base && n.range == *range,
        AppliedKind::Choice { .. } | AppliedKind::Correction(_) => base && n.range == a.note.range,
    }
}

/// Sostituzione di `range` con `replacement` vista dal testo nuovo: intervallo, testo di prima e
/// testo di dopo, per «Ripristina». Una cancellazione non lascia niente da confrontare: si ancora a
/// un carattere vicino, così «Ripristina» sparisce se anche quello cambia.
pub(super) fn applied_change(text: &str, range: Range<usize>, replacement: &str) -> (Range<usize>, String, String) {
    let before = text.get(range.clone()).unwrap_or_default();
    let written = range.start..range.start + replacement.len();
    if !replacement.is_empty() {
        return (written, before.to_string(), replacement.to_string());
    }
    if let Some(next) = text.get(range.end..).and_then(|t| t.chars().next()) {
        return (range.start..range.start + next.len_utf8(), format!("{before}{next}"), next.to_string());
    }
    match text.get(..range.start).and_then(|t| t.chars().next_back()) {
        Some(prev) => (range.start - prev.len_utf8()..range.start, format!("{prev}{before}"), prev.to_string()),
        None => (written, before.to_string(), String::new()),
    }
}

/// Lunghezza in byte del prefisso comune fra `a` e `b` (su confini di carattere).
pub(super) fn common_prefix_len(a: &str, b: &str) -> usize {
    let mut n = 0;
    for ((ia, ca), (_, cb)) in a.char_indices().zip(b.char_indices()) {
        if ca != cb {
            break;
        }
        n = ia + ca.len_utf8();
    }
    n
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Applica la modifica e la ripristina come fa la finestra.
    fn round_trip(text: &str, range: Range<usize>, replacement: &str) {
        let (written, before, after) = applied_change(text, range.clone(), replacement);
        let mut next = text.to_string();
        next.replace_range(range, replacement);
        assert_eq!(&next[written.clone()], after, "«Ripristina» deve riconoscere il testo scritto");
        next.replace_range(written, &before);
        assert_eq!(next, text);
    }

    #[test]
    fn a_change_can_be_restored_even_after_a_deletion() {
        round_trip("usa SUBITO il file", 4..10, "subito");
        round_trip("Non toccare il parser.", 21..21, ", tranne in locale");
        round_trip("- è uno\n- due\n", 0..9, "");
        round_trip("- uno\n- dué", 5..12, "");
        round_trip("tutto", 0..5, "");
    }
}
