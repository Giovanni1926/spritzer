//! Finestra del prompt: invio a più destinazioni con «Dopo» separati (#181).
//!
//! Funzioni pure, indipendenti dalla UI e dal sistema:
//! - [`Candidate`] e [`DestinationState`]: i pane agente attivi della tab corrente con il loro
//!   stato;
//! - [`Selection`]: la scelta della finestra, a destinazione singola (normale) o a più
//!   destinazioni (`enter_multi`, `toggle`, `cancel`, `can_send`);
//! - [`compute_afters`]: ricalcola il «Dopo» di ogni destinazione scelta con il contesto
//!   proprio di quella destinazione ([`DestinationContext`]: fatti della sessione, cache, costo),
//!   mai con quello di un'altra;
//! - [`send_many`]: invio sequenziale con validazione fresca a ogni turno; una destinazione non
//!   valida (dialogo aperto, agente uscito) si salta con nota; un errore di scrittura non ferma
//!   le altre; l'annullamento ferma le rimanenti; a fine invio la scelta torna alla destinazione
//!   singola (la prima inviata, altrimenti quella che c'era prima).
//!
//! La finestra (`prompt_view.rs`) e il collegamento all'app (`prompt_glue.rs`) restano fuori:
//! qui arrivano solo i dati già raccolti.

use crate::entity::i18n::{self, Lang};
use crate::entity::layout::PaneId;

/// Un pane agente della tab corrente che può ricevere il prompt.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Candidate {
    pub id: PaneId,
    /// Nome mostrato nella scelta (es. «claude · spritzer»).
    pub name: String,
    /// App dell'agente (OSC 7501, programma o titolo: `claude-code`, `codex`, …), se nota.
    pub app: Option<String>,
    /// Stato del pane al momento della scelta.
    pub state: DestinationState,
}

impl Candidate {
    pub fn new(
        id: PaneId,
        name: impl Into<String>,
        app: Option<&str>,
        state: DestinationState,
    ) -> Self {
        Self { id, name: name.into(), app: app.map(str::to_string), state }
    }
}

/// Stato di un pane agente per la scelta e per la validazione all'invio.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DestinationState {
    /// Pronto: a riposo o ha finito il turno; riceve il messaggio subito.
    Ready,
    /// Al lavoro: valido, il messaggio finisce in coda.
    Working,
    /// Mostra un dialogo (permesso, domanda, approvazione del piano): il testo sceglierebbe
    /// un'opzione, quindi si salta.
    DialogOpen,
    /// L'agente è uscito, il pane è chiuso o non è più un agente: si salta.
    Exited,
}

impl DestinationState {
    /// Stato di un pane agente vivo dallo stato riportato dall'agente (`working`, `blocked`,
    /// `done`, `idle`, …) e dal fatto che sullo schermo ci sia un dialogo di richiesta.
    pub fn from_agent(state: Option<&str>, dialog_on_screen: bool) -> Self {
        if dialog_on_screen || state == Some("blocked") {
            Self::DialogOpen
        } else if state == Some("working") {
            Self::Working
        } else {
            Self::Ready
        }
    }

    /// Vero se la destinazione può ricevere il messaggio (subito o in coda).
    pub fn is_valid(self) -> bool {
        matches!(self, Self::Ready | Self::Working)
    }

    /// Motivo per cui la destinazione non è valida, se non lo è.
    pub fn skip_reason(self) -> Option<SkipReason> {
        match self {
            Self::Ready | Self::Working => None,
            Self::DialogOpen => Some(SkipReason::DialogOpen),
            Self::Exited => Some(SkipReason::AgentExited),
        }
    }

    /// Etichetta breve per la lista delle destinazioni.
    pub fn label(self, lang: Lang) -> &'static str {
        match self {
            Self::Ready => i18n::t(lang, "pronto"),
            Self::Working => i18n::t(lang, "al lavoro"),
            Self::DialogOpen => i18n::t(lang, "dialogo aperto"),
            Self::Exited => i18n::t(lang, "agente uscito"),
        }
    }
}

/// Perché una destinazione viene saltata.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SkipReason {
    DialogOpen,
    AgentExited,
}

impl SkipReason {
    /// Nota mostrata per la destinazione saltata, con il suo nome.
    pub fn note(self, lang: Lang, name: &str) -> String {
        let template = match self {
            Self::DialogOpen => "«{}»: dialogo aperto, invio saltato",
            Self::AgentExited => "«{}»: l'agente è uscito, invio saltato",
        };
        i18n::fill_lang(lang, template, &[name])
    }
}

/// Scelta delle destinazioni della finestra: una destinazione singola (comportamento normale)
/// oppure più destinazioni scelte fra i pane agente della tab corrente.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Selection {
    /// Destinazione singola: quella attuale o, in modalità a più destinazioni, quella che c'era
    /// prima e a cui si torna annullando.
    single: Option<PaneId>,
    /// `Some` quando la finestra è in modalità a più destinazioni: id selezionati nell'ordine
    /// dei candidati (vuoto = nessuna destinazione scelta).
    multi: Option<Vec<PaneId>>,
}

impl Selection {
    pub fn new(single: Option<PaneId>) -> Self {
        Self { single, multi: None }
    }

    /// Destinazione singola della finestra.
    pub fn single(&self) -> Option<PaneId> {
        self.single
    }

    /// Sceglie la destinazione singola (menu «Invia a» della finestra).
    pub fn set_single(&mut self, id: Option<PaneId>) {
        self.single = id;
    }

    /// Vero se la finestra è in modalità a più destinazioni.
    pub fn is_multi(&self) -> bool {
        self.multi.is_some()
    }

    /// Destinazioni scelte, nell'ordine in cui ricevono il prompt.
    pub fn selected(&self) -> Vec<PaneId> {
        match &self.multi {
            Some(v) => v.clone(),
            None => self.single.into_iter().collect(),
        }
    }

    /// Vero se c'è almeno una destinazione scelta: il pulsante «Invia» è attivo.
    pub fn can_send(&self) -> bool {
        match &self.multi {
            Some(v) => !v.is_empty(),
            None => self.single.is_some(),
        }
    }

    /// Passa alla scelta a più destinazioni; la destinazione singola, se è fra i candidati,
    /// parte già selezionata. La singola resta ricordata per [`Selection::cancel`]. True se il
    /// modo è cambiato.
    pub fn enter_multi(&mut self, candidates: &[Candidate]) -> bool {
        if self.multi.is_some() {
            return false;
        }
        let initial = self.single.filter(|id| candidates.iter().any(|c| c.id == *id));
        self.multi = Some(initial.into_iter().collect());
        true
    }

    /// Seleziona o deseleziona `id` nella scelta a più destinazioni. La selezione resta
    /// nell'ordine dei candidati. True se è cambiata; falso in modalità singola o se `id` non è
    /// fra i candidati.
    pub fn toggle(&mut self, id: PaneId, candidates: &[Candidate]) -> bool {
        let Some(chosen) = &mut self.multi else { return false };
        if !candidates.iter().any(|c| c.id == id) {
            return false;
        }
        if let Some(i) = chosen.iter().position(|x| *x == id) {
            chosen.remove(i);
            return true;
        }
        chosen.push(id);
        chosen.sort_by_key(|x| candidates.iter().position(|c| c.id == *x).unwrap_or(usize::MAX));
        true
    }

    /// Annulla la scelta a più destinazioni senza inviare: torna alla destinazione singola di
    /// prima. True se era in modalità a più destinazioni.
    pub fn cancel(&mut self) -> bool {
        self.multi.take().is_some()
    }

    /// A fine invio la finestra torna alla destinazione singola: la prima destinazione inviata
    /// con successo, altrimenti quella che c'era prima. Vale solo per l'invio a più
    /// destinazioni.
    fn finish_send(&mut self, first_sent: Option<PaneId>) {
        if self.multi.take().is_some()
            && let Some(id) = first_sent
        {
            self.single = Some(id);
        }
    }
}

/// Contesto proprio di una destinazione, da cui si ricalcola il suo «Dopo».
///
/// Sono i tre dati che cambiano da un agente all'altro: che cosa la sessione ha già letto e
/// modificato (`facts`), lo stato della cache (`cache`) e il costo del prompt nella moneta
/// dell'agente (`cost`). I tipi sono generici: li decide chi calcola il «Dopo».
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DestinationContext<F, C, K> {
    pub facts: F,
    pub cache: C,
    pub cost: K,
}

/// Il «Dopo» di una destinazione, calcolato con il contesto proprio di quella destinazione.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ComputedAfter<F, C, K, D> {
    /// Destinazione a cui appartiene il «Dopo», con lo stato noto al momento del calcolo.
    pub target: Candidate,
    /// Contesto proprio della destinazione, da cui il «Dopo» è stato calcolato.
    pub context: DestinationContext<F, C, K>,
    /// Il «Dopo» di questa destinazione.
    pub after: D,
}

/// Ricalcola il «Dopo» di ogni destinazione scelta, con il contesto proprio di ciascuna.
///
/// Per ogni destinazione in `selection.selected()`, nell'ordine della scelta, chiede il suo
/// contesto a `context_for` e lo passa a `compute`: il contesto di una destinazione non viene
/// mai riusato per un'altra. Le destinazioni non più presenti fra i `candidates` sono ignorate.
pub fn compute_afters<F, C, K, D>(
    selection: &Selection,
    candidates: &[Candidate],
    mut context_for: impl FnMut(&Candidate) -> DestinationContext<F, C, K>,
    mut compute: impl FnMut(&Candidate, &DestinationContext<F, C, K>) -> D,
) -> Vec<ComputedAfter<F, C, K, D>> {
    selection
        .selected()
        .into_iter()
        .filter_map(|id| candidates.iter().find(|c| c.id == id))
        .map(|target| {
            let context = context_for(target);
            let after = compute(target, &context);
            ComputedAfter { target: target.clone(), context, after }
        })
        .collect()
}

/// Esito della scrittura del «Dopo» in una destinazione, come lo riporta chi invia.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WriteResult {
    /// Scritto nel pane.
    Sent,
    /// Scrittura non riuscita (errore del pane).
    Failed(String),
    /// L'utente ha annullato: non si prosegue con le destinazioni rimanenti.
    Cancelled,
}

/// Esito dell'invio per una destinazione.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SendOutcome {
    /// Inviato. `queued` se l'agente stava lavorando: il messaggio finisce in coda.
    Sent { queued: bool },
    /// Saltata perché non valida al momento del suo turno, con il motivo della nota.
    Skipped(SkipReason),
    /// Il pane non ha accettato la scrittura, con l'errore.
    Failed(String),
    /// Non inviata perché l'invio a più destinazioni è stato annullato prima del suo turno.
    Cancelled,
}

/// Esito e nome di una destinazione nell'invio a più destinazioni.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SendResult {
    pub id: PaneId,
    pub name: String,
    pub outcome: SendOutcome,
}

impl SendResult {
    /// Nota da mostrare per questa destinazione, se l'esito non è un invio riuscito.
    pub fn note(&self, lang: Lang) -> Option<String> {
        match &self.outcome {
            SendOutcome::Sent { .. } => None,
            SendOutcome::Skipped(reason) => Some(reason.note(lang, &self.name)),
            SendOutcome::Failed(err) => {
                Some(i18n::fill_lang(lang, "«{}»: invio non riuscito ({})", &[&self.name, err]))
            }
            SendOutcome::Cancelled => {
                Some(i18n::fill_lang(lang, "«{}»: invio annullato", &[&self.name]))
            }
        }
    }
}

/// Esito dell'invio a più destinazioni, una voce per destinazione nell'ordine di invio.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SendReport {
    pub results: Vec<SendResult>,
}

impl SendReport {
    /// Le destinazioni che hanno ricevuto il «Dopo».
    pub fn sent(&self) -> Vec<&SendResult> {
        self.results
            .iter()
            .filter(|r| matches!(r.outcome, SendOutcome::Sent { .. }))
            .collect()
    }

    /// Prima destinazione inviata con successo.
    pub fn first_sent(&self) -> Option<PaneId> {
        self.results
            .iter()
            .find(|r| matches!(r.outcome, SendOutcome::Sent { .. }))
            .map(|r| r.id)
    }

    /// Note da mostrare per le destinazioni saltate, fallite o annullate.
    pub fn notes(&self, lang: Lang) -> Vec<String> {
        self.results.iter().filter_map(|r| r.note(lang)).collect()
    }
}

/// Perché l'invio a più destinazioni non è partito.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SendRefusal {
    /// Nessuna destinazione selezionata.
    NoDestination,
}

/// Invia il «Dopo» in sequenza alle destinazioni scelte.
///
/// - `state_of` restituisce lo stato fresco al momento del turno della destinazione (`None` =
///   agente uscito o pane non più agente); una destinazione con dialogo aperto o uscita viene
///   saltata con la sua nota.
/// - `prepare` ricalcola il «Dopo» per quella destinazione con il proprio contesto, subito prima
///   dell'invio; non viene chiamato per le destinazioni saltate.
/// - `send` scrive il testo nel pane: un errore non ferma le altre destinazioni; `Cancelled`
///   interrompe l'invio e segna le rimanenti come annullate.
///
/// Senza destinazioni selezionate restituisce [`SendRefusal::NoDestination`] e non cambia la
/// scelta. A fine invio, anche parziale, la finestra torna alla destinazione singola: la prima
/// inviata con successo, altrimenti quella di prima.
pub fn send_many<A>(
    selection: &mut Selection,
    candidates: &[Candidate],
    mut state_of: impl FnMut(PaneId) -> Option<DestinationState>,
    mut prepare: impl FnMut(PaneId) -> A,
    mut send: impl FnMut(PaneId, &A) -> WriteResult,
) -> Result<SendReport, SendRefusal> {
    let targets = selection.selected();
    if targets.is_empty() {
        return Err(SendRefusal::NoDestination);
    }
    let mut results = Vec::with_capacity(targets.len());
    let mut cancelled = false;
    for id in targets {
        let name = candidates
            .iter()
            .find(|c| c.id == id)
            .map_or_else(|| format!("pane {}", id.0), |c| c.name.clone());
        if cancelled {
            results.push(SendResult { id, name, outcome: SendOutcome::Cancelled });
            continue;
        }
        let state = state_of(id).unwrap_or(DestinationState::Exited);
        if let Some(reason) = state.skip_reason() {
            results.push(SendResult { id, name, outcome: SendOutcome::Skipped(reason) });
            continue;
        }
        let prepared = prepare(id);
        let outcome = match send(id, &prepared) {
            WriteResult::Sent => SendOutcome::Sent { queued: state == DestinationState::Working },
            WriteResult::Failed(err) => SendOutcome::Failed(err),
            WriteResult::Cancelled => {
                cancelled = true;
                SendOutcome::Cancelled
            }
        };
        results.push(SendResult { id, name, outcome });
    }
    let report = SendReport { results };
    selection.finish_send(report.first_sent());
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: u32 = 1;
    const B: u32 = 2;
    const C: u32 = 3;
    const D: u32 = 4;

    fn a() -> PaneId {
        PaneId(A)
    }
    fn b() -> PaneId {
        PaneId(B)
    }
    fn c() -> PaneId {
        PaneId(C)
    }
    fn d() -> PaneId {
        PaneId(D)
    }

    fn candidates() -> Vec<Candidate> {
        vec![
            Candidate::new(a(), "claude", Some("claude-code"), DestinationState::Ready),
            Candidate::new(b(), "codex", Some("codex"), DestinationState::Working),
            Candidate::new(c(), "opencode", Some("opencode"), DestinationState::DialogOpen),
        ]
    }

    #[test]
    fn multi_selection_follows_candidates_order_and_dedupes() {
        let candidates = candidates();
        let mut sel = Selection::new(Some(a()));
        assert!(!sel.is_multi());
        assert_eq!(sel.selected(), vec![a()]);
        assert!(sel.can_send());
        assert!(!sel.toggle(b(), &candidates), "in modalità singola non si seleziona");

        assert!(sel.enter_multi(&candidates));
        assert!(sel.is_multi());
        assert_eq!(sel.selected(), vec![a()], "la singola parte già selezionata");

        assert!(sel.toggle(c(), &candidates));
        assert!(sel.toggle(b(), &candidates));
        assert_eq!(sel.selected(), vec![a(), b(), c()], "ordine dei candidati, non dei click");

        assert!(sel.toggle(b(), &candidates));
        assert_eq!(sel.selected(), vec![a(), c()]);
        assert!(!sel.toggle(PaneId(99), &candidates), "id sconosciuto: non si aggiunge");
        assert!(!sel.enter_multi(&candidates), "già in modalità a più destinazioni");
        assert_eq!(sel.single(), Some(a()), "la singola resta ricordata");
    }

    #[test]
    fn entering_multi_without_current_candidate_starts_empty() {
        let candidates = candidates();
        let mut sel = Selection::new(Some(PaneId(99)));
        assert!(sel.enter_multi(&candidates));
        assert!(sel.selected().is_empty());
        assert!(!sel.can_send());

        assert!(sel.toggle(b(), &candidates));
        assert_eq!(sel.selected(), vec![b()]);
        assert!(sel.can_send());
        assert!(sel.toggle(b(), &candidates));
        assert!(sel.selected().is_empty());
        assert!(!sel.can_send());
    }

    #[test]
    fn cancel_returns_to_single_without_changing_single() {
        let candidates = candidates();
        let mut sel = Selection::new(Some(a()));
        sel.enter_multi(&candidates);
        sel.toggle(b(), &candidates);
        assert_eq!(sel.selected(), vec![a(), b()]);

        assert!(sel.cancel());
        assert!(!sel.is_multi());
        assert_eq!(sel.single(), Some(a()));
        assert_eq!(sel.selected(), vec![a()]);
        assert!(sel.can_send());
        assert!(!sel.cancel(), "già singola: nulla da annullare");
    }

    #[test]
    fn no_selected_destination_refuses_send() {
        let candidates = candidates();
        let mut sel = Selection::new(None);
        assert!(!sel.can_send());
        assert!(sel.enter_multi(&candidates));
        assert!(!sel.can_send());
        let res = send_many::<()>(
            &mut sel,
            &candidates,
            |_| panic!("non deve validare senza destinazioni"),
            |_| panic!("non deve preparare senza destinazioni"),
            |_, _| -> WriteResult { panic!("non deve inviare senza destinazioni") },
        );
        assert_eq!(res, Err(SendRefusal::NoDestination));
        assert!(sel.is_multi(), "la scelta resta aperta e vuota");
        assert!(sel.selected().is_empty());

        let mut single_none = Selection::new(None);
        let res = send_many::<()>(
            &mut single_none,
            &candidates,
            |_| None,
            |_| (),
            |_, _| WriteResult::Sent,
        );
        assert_eq!(res, Err(SendRefusal::NoDestination));
        assert_eq!(single_none.single(), None);
    }

    #[test]
    fn two_destinations_recompute_after_with_their_own_context() {
        let candidates = candidates();
        let mut sel = Selection::new(Some(a()));
        sel.enter_multi(&candidates);
        sel.toggle(b(), &candidates);

        let context = |id: PaneId| match id.0 {
            A => DestinationContext { facts: "A: letto sql.rs", cache: "4 min", cost: 12 },
            B => DestinationContext { facts: "B: toccato usage.rs", cache: "scaduta", cost: 30 },
            _ => panic!("contesto inatteso"),
        };
        let mut seen = Vec::new();
        let outs = compute_afters(
            &sel,
            &candidates,
            |target| context(target.id),
            |target, got| {
                seen.push((target.id, got.facts, got.cost));
                format!("{} -> {} / {} / {}", target.name, got.facts, got.cache, got.cost)
            },
        );

        assert_eq!(outs.len(), 2);
        assert_eq!(outs[0].target.id, a());
        assert_eq!(outs[1].target.id, b());
        assert_eq!(
            outs[0].context,
            DestinationContext { facts: "A: letto sql.rs", cache: "4 min", cost: 12 }
        );
        assert_eq!(
            outs[1].context,
            DestinationContext { facts: "B: toccato usage.rs", cache: "scaduta", cost: 30 }
        );
        assert_ne!(outs[0].context, outs[1].context);
        assert_eq!(outs[0].after, "claude -> A: letto sql.rs / 4 min / 12");
        assert_eq!(outs[1].after, "codex -> B: toccato usage.rs / scaduta / 30");
        assert_ne!(outs[0].after, outs[1].after);
        assert_eq!(
            seen,
            vec![(a(), "A: letto sql.rs", 12), (b(), "B: toccato usage.rs", 30)]
        );
    }

    #[test]
    fn compute_afters_ignores_destinations_no_longer_candidates() {
        let all = candidates();
        let mut sel = Selection::new(Some(a()));
        sel.enter_multi(&all);
        sel.toggle(b(), &all);

        let now = vec![all[0].clone()];
        let outs = compute_afters(
            &sel,
            &now,
            |target| DestinationContext { facts: target.id.0, cache: (), cost: () },
            |target, ctx| format!("{}:{}", target.name, ctx.facts),
        );
        assert_eq!(outs.len(), 1);
        assert_eq!(outs[0].target.id, a());
        assert_eq!(outs[0].after, "claude:1");
        assert_eq!(sel.selected(), vec![a(), b()], "la selezione conserva B per l'invio");
    }

    #[test]
    fn partial_send_skips_invalid_destinations_with_notes() {
        let candidates = vec![
            Candidate::new(a(), "claude", Some("claude-code"), DestinationState::Ready),
            Candidate::new(b(), "codex", Some("codex"), DestinationState::DialogOpen),
            Candidate::new(c(), "opencode", Some("opencode"), DestinationState::Exited),
            Candidate::new(d(), "copilot", Some("copilot"), DestinationState::Working),
        ];
        let mut sel = Selection::new(Some(a()));
        sel.enter_multi(&candidates);
        for id in [b(), c(), d()] {
            assert!(sel.toggle(id, &candidates));
        }

        let mut prepared = Vec::new();
        let mut written = Vec::new();
        let report = send_many(
            &mut sel,
            &candidates,
            |id| match id.0 {
                A => Some(DestinationState::Ready),
                B => Some(DestinationState::DialogOpen),
                C => None, // agente uscito: il pane non c'è più
                D => Some(DestinationState::Working),
                _ => None,
            },
            |id| {
                prepared.push(id);
                format!("dopo di {}", id.0)
            },
            |id, payload| {
                written.push((id, payload.clone()));
                WriteResult::Sent
            },
        )
        .unwrap();

        assert_eq!(prepared, vec![a(), d()], "B e C si saltano senza preparare il Dopo");
        assert_eq!(
            written,
            vec![(a(), "dopo di 1".to_string()), (d(), "dopo di 4".to_string())]
        );
        assert_eq!(report.results.len(), 4);
        assert_eq!(report.results[0].id, a());
        assert_eq!(report.results[0].outcome, SendOutcome::Sent { queued: false });
        assert_eq!(report.results[1].outcome, SendOutcome::Skipped(SkipReason::DialogOpen));
        assert_eq!(report.results[2].outcome, SendOutcome::Skipped(SkipReason::AgentExited));
        assert_eq!(report.results[3].outcome, SendOutcome::Sent { queued: true });
        assert_eq!(
            report.sent().iter().map(|r| r.id).collect::<Vec<_>>(),
            vec![a(), d()]
        );
        assert_eq!(report.first_sent(), Some(a()));
        assert_eq!(
            report.notes(Lang::It),
            vec![
                "«codex»: dialogo aperto, invio saltato".to_string(),
                "«opencode»: l'agente è uscito, invio saltato".to_string(),
            ]
        );
        let en = report.notes(Lang::En);
        assert_eq!(en.len(), 2);
        assert!(en[0].contains("codex") && en[0].contains("dialog open"));
        assert!(en[1].contains("opencode") && en[1].contains("agent has exited"));
        assert!(!sel.is_multi(), "a fine invio si torna alla destinazione singola");
        assert_eq!(sel.single(), Some(a()), "la prima inviata");
    }

    #[test]
    fn skipped_first_destination_returns_single_to_first_sent() {
        let candidates = candidates();
        let mut sel = Selection::new(Some(a()));
        sel.enter_multi(&candidates);
        sel.toggle(b(), &candidates);
        let report = send_many(
            &mut sel,
            &candidates,
            |id| {
                Some(if id == a() {
                    DestinationState::DialogOpen
                } else {
                    DestinationState::Ready
                })
            },
            |_| (),
            |_, _| WriteResult::Sent,
        )
        .unwrap();

        assert_eq!(report.results[0].outcome, SendOutcome::Skipped(SkipReason::DialogOpen));
        assert_eq!(report.results[1].outcome, SendOutcome::Sent { queued: false });
        assert_eq!(report.first_sent(), Some(b()));
        assert!(!sel.is_multi());
        assert_eq!(sel.single(), Some(b()));
    }

    #[test]
    fn all_skipped_returns_to_previous_single() {
        let candidates = candidates();
        let mut sel = Selection::new(Some(a()));
        sel.enter_multi(&candidates);
        sel.toggle(b(), &candidates);
        let report = send_many(
            &mut sel,
            &candidates,
            |_| Some(DestinationState::DialogOpen),
            |_| (),
            |_, _| -> WriteResult { panic!("non deve inviare") },
        )
        .unwrap();

        assert_eq!(report.sent().len(), 0);
        assert_eq!(report.first_sent(), None);
        assert_eq!(report.notes(Lang::It).len(), 2);
        assert!(!sel.is_multi());
        assert_eq!(sel.single(), Some(a()), "nessuna inviata: resta la singola di prima");
    }

    #[test]
    fn cancellation_during_send_stops_remaining_and_returns_single() {
        let candidates = candidates();
        let mut sel = Selection::new(Some(a()));
        sel.enter_multi(&candidates);
        sel.toggle(b(), &candidates);
        sel.toggle(c(), &candidates);
        let calls = std::cell::RefCell::new(Vec::new());
        let report = send_many(
            &mut sel,
            &candidates,
            |_| Some(DestinationState::Ready),
            |id| {
                calls.borrow_mut().push(("prep", id));
            },
            |id, _| {
                calls.borrow_mut().push(("send", id));
                if id == b() { WriteResult::Cancelled } else { WriteResult::Sent }
            },
        )
        .unwrap();

        assert_eq!(
            report.results.iter().map(|r| r.outcome.clone()).collect::<Vec<_>>(),
            vec![
                SendOutcome::Sent { queued: false },
                SendOutcome::Cancelled,
                SendOutcome::Cancelled,
            ]
        );
        assert_eq!(
            calls.into_inner(),
            vec![
                ("prep", a()),
                ("send", a()),
                ("prep", b()),
                ("send", b()),
            ],
            "C non si prepara né si invia dopo l'annullamento"
        );
        assert_eq!(
            report.notes(Lang::It),
            vec![
                "«codex»: invio annullato".to_string(),
                "«opencode»: invio annullato".to_string(),
            ]
        );
        assert!(!sel.is_multi());
        assert_eq!(sel.single(), Some(a()));
    }

    #[test]
    fn failed_write_is_noted_and_other_destinations_still_receive() {
        let candidates = candidates();
        let mut sel = Selection::new(Some(a()));
        sel.enter_multi(&candidates);
        sel.toggle(b(), &candidates);
        let report = send_many(
            &mut sel,
            &candidates,
            |_| Some(DestinationState::Ready),
            |_| (),
            |id, _| {
                if id == a() {
                    WriteResult::Failed("pane chiuso".into())
                } else {
                    WriteResult::Sent
                }
            },
        )
        .unwrap();

        assert_eq!(report.results[0].outcome, SendOutcome::Failed("pane chiuso".into()));
        assert_eq!(report.results[1].outcome, SendOutcome::Sent { queued: false });
        assert_eq!(
            report.notes(Lang::It),
            vec!["«claude»: invio non riuscito (pane chiuso)".to_string()]
        );
        assert_eq!(sel.single(), Some(b()), "la prima inviata con successo");
    }

    #[test]
    fn single_destination_send_keeps_single() {
        let candidates = candidates();
        let mut sel = Selection::new(Some(a()));
        let report = send_many(
            &mut sel,
            &candidates,
            |_| Some(DestinationState::Ready),
            |_| (),
            |_, _| WriteResult::Sent,
        )
        .unwrap();
        assert_eq!(report.results.len(), 1);
        assert_eq!(report.results[0].outcome, SendOutcome::Sent { queued: false });
        assert_eq!(sel.single(), Some(a()));
        assert!(!sel.is_multi());

        let mut sel = Selection::new(Some(b()));
        let report = send_many(
            &mut sel,
            &candidates,
            |_| Some(DestinationState::DialogOpen),
            |_| (),
            |_, _| -> WriteResult { panic!("non deve inviare") },
        )
        .unwrap();
        assert_eq!(report.results[0].outcome, SendOutcome::Skipped(SkipReason::DialogOpen));
        assert_eq!(
            report.notes(Lang::It),
            vec!["«codex»: dialogo aperto, invio saltato".to_string()]
        );
        assert_eq!(sel.single(), Some(b()), "la finestra resta sulla destinazione singola");
    }

    #[test]
    fn destination_states_and_labels() {
        assert_eq!(DestinationState::from_agent(None, false), DestinationState::Ready);
        assert_eq!(DestinationState::from_agent(Some("done"), false), DestinationState::Ready);
        assert_eq!(DestinationState::from_agent(Some("idle"), false), DestinationState::Ready);
        assert_eq!(DestinationState::from_agent(Some("error"), false), DestinationState::Ready);
        assert_eq!(DestinationState::from_agent(Some("working"), false), DestinationState::Working);
        assert_eq!(DestinationState::from_agent(Some("blocked"), false), DestinationState::DialogOpen);
        assert_eq!(DestinationState::from_agent(None, true), DestinationState::DialogOpen);
        assert_eq!(DestinationState::from_agent(Some("working"), true), DestinationState::DialogOpen);

        assert!(DestinationState::Ready.is_valid());
        assert!(DestinationState::Working.is_valid());
        assert!(!DestinationState::DialogOpen.is_valid());
        assert!(!DestinationState::Exited.is_valid());
        assert_eq!(DestinationState::Ready.skip_reason(), None);
        assert_eq!(DestinationState::Working.skip_reason(), None);
        assert_eq!(DestinationState::DialogOpen.skip_reason(), Some(SkipReason::DialogOpen));
        assert_eq!(DestinationState::Exited.skip_reason(), Some(SkipReason::AgentExited));

        assert_eq!(DestinationState::Ready.label(Lang::It), "pronto");
        assert_eq!(DestinationState::Working.label(Lang::It), "al lavoro");
        assert_eq!(DestinationState::DialogOpen.label(Lang::It), "dialogo aperto");
        assert_eq!(DestinationState::Exited.label(Lang::It), "agente uscito");
        assert_eq!(DestinationState::Ready.label(Lang::En), "ready");
        assert_eq!(DestinationState::Working.label(Lang::En), "working");
        assert_eq!(DestinationState::DialogOpen.label(Lang::En), "dialog open");
        assert_eq!(DestinationState::Exited.label(Lang::En), "agent exited");
    }
}
