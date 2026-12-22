//! Note applicate della finestra del prompt (#208): dati per «Fatte e ignorate» con
//! «Ripristina» e voci del menu «⋯» della nota aperta.

use super::prompt_claims_glue::CorrectionRef;
use crate::boundary::ui::explorer::PromptNote;
use crate::entity::prompt::lint::RuleId;
use crate::entity::prompt::resolve::Candidate;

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
