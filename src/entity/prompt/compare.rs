//! Finestra del prompt: confronto del «Dopo» fra destinazioni (issue #194).
//!
//! La finestra può mostrare affiancato, per più destinazioni (pane agente), il testo «Dopo» che
//! ciascuna riceverebbe dallo stesso «Prima» e dalle stesse regole, con il proprio contesto,
//! cache e costo (che il chiamante usa per produrre l'emissione di ciascuna destinazione).
//! Questo modulo è puro e indipendente da UI e piattaforma:
//! - [`compare`] calcola il «Dopo» per ogni destinazione disponibile chiamando lo stesso
//!   emettitore, registra quelle non disponibili con il motivo ed evidenzia le righe che
//!   differiscono fra le destinazioni;
//! - [`Comparison`] tiene la scelta della destinazione ([`Comparison::select`]) e, alla
//!   chiusura ([`Comparison::close`]), restituisce la destinazione scelta per tornare alla vista
//!   singola;
//! - [`UnavailableReason`] descrive in italiano e in inglese perché una destinazione non si può
//!   usare (agente uscito, dialogo aperto, pane non agente, incolla multiriga non attivo, ...).
//!
//! Il collegamento alla finestra (`prompt_glue.rs`, `prompt_view.rs`) e l'emissione del «Dopo»
//! (`emit.rs`) restano fuori da questo modulo.

use crate::entity::i18n::Lang;

/// Motivo per cui una destinazione non è disponibile per il confronto o l'invio.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UnavailableReason {
    /// Il processo dell'agente nel pane è uscito o il pane è stato chiuso.
    AgentExited,
    /// Nel pane c'è un dialogo aperto (permesso, domanda, piano da approvare).
    DialogOpen,
    /// Il pane non è un agente (per esempio una shell o l'editor).
    NotAgentPane,
    /// Il pane non ha l'incolla multiriga (bracketed paste) attivo.
    NoMultilinePaste,
    /// Non si conosce una sessione dell'agente nel pane.
    NoSession,
    /// Altro motivo già pronto per la visualizzazione.
    Other(String),
}

impl UnavailableReason {
    /// Testo del motivo nella lingua indicata.
    pub fn describe(&self, lang: Lang) -> String {
        let s = match self {
            UnavailableReason::AgentExited => match lang {
                Lang::It => "agente uscito",
                Lang::En => "agent exited",
            },
            UnavailableReason::DialogOpen => match lang {
                Lang::It => "dialogo aperto nel pane",
                Lang::En => "dialog open in pane",
            },
            UnavailableReason::NotAgentPane => match lang {
                Lang::It => "il pane non è un agente",
                Lang::En => "pane is not an agent",
            },
            UnavailableReason::NoMultilinePaste => match lang {
                Lang::It => "incolla multiriga non attivo",
                Lang::En => "multiline paste not active",
            },
            UnavailableReason::NoSession => match lang {
                Lang::It => "nessuna sessione dell'agente",
                Lang::En => "no agent session",
            },
            UnavailableReason::Other(text) => return text.clone(),
        };
        s.to_string()
    }
}

/// Disponibilità di una destinazione al momento del confronto.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Availability {
    Available,
    Unavailable(UnavailableReason),
}

impl Availability {
    pub fn is_available(&self) -> bool {
        matches!(self, Availability::Available)
    }
}

/// Una destinazione candidata al confronto: un pane agente con la sua identità e disponibilità.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Destination {
    /// Identità stabile del pane (per esempio l'id del pane), usata per la scelta.
    pub id: String,
    /// Etichetta mostrata nel confronto (per esempio «claude · spritzer»).
    pub label: String,
    /// Nome dell'agente (per esempio `claude`, `codex`, `opencode`).
    pub agent: String,
    pub availability: Availability,
}

impl Destination {
    /// Destinazione disponibile.
    pub fn available(
        id: impl Into<String>,
        label: impl Into<String>,
        agent: impl Into<String>,
    ) -> Self {
        Destination {
            id: id.into(),
            label: label.into(),
            agent: agent.into(),
            availability: Availability::Available,
        }
    }

    /// Destinazione non disponibile, con il motivo da mostrare.
    pub fn unavailable(
        id: impl Into<String>,
        label: impl Into<String>,
        agent: impl Into<String>,
        reason: UnavailableReason,
    ) -> Self {
        Destination {
            id: id.into(),
            label: label.into(),
            agent: agent.into(),
            availability: Availability::Unavailable(reason),
        }
    }

    pub fn is_available(&self) -> bool {
        self.availability.is_available()
    }
}

/// Testo «Dopo» prodotto per una destinazione, con il peso in token se noto.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Emitted {
    pub text: String,
    pub tokens: Option<u64>,
}

impl Emitted {
    pub fn new(text: impl Into<String>) -> Self {
        Emitted {
            text: text.into(),
            tokens: None,
        }
    }

    pub fn with_tokens(text: impl Into<String>, tokens: u64) -> Self {
        Emitted {
            text: text.into(),
            tokens: Some(tokens),
        }
    }
}

/// Esito del confronto per una destinazione.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// Il «Dopo» calcolato per questa destinazione.
    Ready { text: String, tokens: Option<u64> },
    /// La destinazione non è disponibile, con il motivo.
    Unavailable { reason: UnavailableReason },
}

impl Outcome {
    pub fn is_ready(&self) -> bool {
        matches!(self, Outcome::Ready { .. })
    }

    /// Il testo «Dopo», se la destinazione è disponibile.
    pub fn text(&self) -> Option<&str> {
        match self {
            Outcome::Ready { text, .. } => Some(text),
            Outcome::Unavailable { .. } => None,
        }
    }

    /// Il peso in token del «Dopo», se disponibile e noto.
    pub fn tokens(&self) -> Option<u64> {
        match self {
            Outcome::Ready { tokens, .. } => *tokens,
            Outcome::Unavailable { .. } => None,
        }
    }

    /// Il motivo di indisponibilità, se la destinazione non è disponibile.
    pub fn unavailable_reason(&self) -> Option<&UnavailableReason> {
        match self {
            Outcome::Ready { .. } => None,
            Outcome::Unavailable { reason } => Some(reason),
        }
    }
}

/// Una destinazione nel risultato del confronto.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ComparedDestination {
    pub destination: Destination,
    pub outcome: Outcome,
    /// Indici (0-based) delle righe del «Dopo» che differiscono da almeno un'altra destinazione.
    /// Vuoto per le destinazioni non disponibili o quando tutti i «Dopo» coincidono.
    pub changed_lines: Vec<usize>,
}

impl ComparedDestination {
    pub fn id(&self) -> &str {
        &self.destination.id
    }

    pub fn is_available(&self) -> bool {
        self.outcome.is_ready()
    }

    /// Vero se la riga `line` (0-based) va evidenziata come diversa da un'altra destinazione.
    pub fn is_line_changed(&self, line: usize) -> bool {
        self.changed_lines.binary_search(&line).is_ok()
    }
}

/// Confronto aperto: il «Dopo» di ogni destinazione, le differenze evidenziate e la scelta.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Comparison {
    destinations: Vec<ComparedDestination>,
    selected: Option<String>,
}

impl Comparison {
    /// Le destinazioni nell'ordine in cui sono state passate a [`compare`].
    pub fn destinations(&self) -> &[ComparedDestination] {
        &self.destinations
    }

    /// Id della destinazione scelta, se ce n'è una disponibile.
    pub fn selected_id(&self) -> Option<&str> {
        self.selected.as_deref()
    }

    pub fn selected_index(&self) -> Option<usize> {
        let id = self.selected.as_deref()?;
        self.destinations.iter().position(|d| d.id() == id)
    }

    /// La destinazione scelta.
    pub fn selected(&self) -> Option<&ComparedDestination> {
        self.selected_index().map(|i| &self.destinations[i])
    }

    /// Sceglie la destinazione con questo id. Restituisce falso se non esiste o non è disponibile;
    /// in quel caso la scelta resta com'era.
    pub fn select(&mut self, id: &str) -> bool {
        let found = self
            .destinations
            .iter()
            .any(|d| d.id() == id && d.is_available());
        if found {
            self.selected = Some(id.to_string());
        }
        found
    }

    /// Sceglie la destinazione all'indice `index`. Falso se l'indice non esiste o la destinazione
    /// non è disponibile.
    pub fn select_index(&mut self, index: usize) -> bool {
        match self.destinations.get(index) {
            Some(d) if d.is_available() => {
                self.selected = Some(d.id().to_string());
                true
            }
            _ => false,
        }
    }

    /// Vero se almeno una destinazione disponibile ha righe diverse dalle altre.
    pub fn has_differences(&self) -> bool {
        self.destinations
            .iter()
            .any(|d| d.is_available() && !d.changed_lines.is_empty())
    }

    /// Itera solo sulle destinazioni disponibili.
    pub fn available(&self) -> impl Iterator<Item = &ComparedDestination> {
        self.destinations.iter().filter(|d| d.is_available())
    }

    /// Itera solo sulle destinazioni non disponibili.
    pub fn unavailable(&self) -> impl Iterator<Item = &ComparedDestination> {
        self.destinations.iter().filter(|d| !d.is_available())
    }

    /// Chiude il confronto e torna alla vista singola: restituisce l'id della destinazione scelta
    /// (quella da mostrare nella vista singola), se ce n'è una disponibile.
    pub fn close(self) -> Option<String> {
        self.selected
    }
}

/// Confronta il «Dopo» fra `destinations` per lo stesso `prima` e le stesse regole.
///
/// `emit` viene chiamato solo per le destinazioni disponibili e riceve lo stesso `prima` per
/// tutte: è lì che il chiamante applica il contesto, la cache e il costo della destinazione. Se
/// `emit` restituisce un errore, la destinazione diventa indisponibile con quel motivo. Le
/// destinazioni già indisponibili non vengono passate a `emit`.
///
/// La destinazione scelta all'apertura è `current` se esiste ed è disponibile, altrimenti la
/// prima destinazione disponibile; se nessuna è disponibile la scelta è vuota. Le righe dei
/// «Dopo» disponibili che differiscono da almeno un'altra destinazione sono evidenziate in
/// `changed_lines` (in modo simmetrico fra le colonne).
pub fn compare<F>(
    prima: &str,
    destinations: &[Destination],
    current: Option<&str>,
    mut emit: F,
) -> Comparison
where
    F: FnMut(&str, &Destination) -> Result<Emitted, UnavailableReason>,
{
    let mut entries: Vec<ComparedDestination> = destinations
        .iter()
        .map(|dest| {
            let outcome = match &dest.availability {
                Availability::Unavailable(reason) => Outcome::Unavailable {
                    reason: reason.clone(),
                },
                Availability::Available => match emit(prima, dest) {
                    Ok(emitted) => Outcome::Ready {
                        text: emitted.text,
                        tokens: emitted.tokens,
                    },
                    Err(reason) => Outcome::Unavailable { reason },
                },
            };
            ComparedDestination {
                destination: dest.clone(),
                outcome,
                changed_lines: Vec::new(),
            }
        })
        .collect();

    highlight_differences(&mut entries);

    let selected = current
        .filter(|id| {
            entries
                .iter()
                .any(|d| d.id() == *id && d.is_available())
        })
        .map(|id| id.to_string())
        .or_else(|| {
            entries
                .iter()
                .find(|d| d.is_available())
                .map(|d| d.id().to_string())
        });

    Comparison {
        destinations: entries,
        selected,
    }
}

/// Evidenzia, per ogni destinazione disponibile, le righe che differiscono da almeno un'altra
/// destinazione: confronto a coppie fra tutti i «Dopo» disponibili, poi unione per colonna.
fn highlight_differences(entries: &mut [ComparedDestination]) {
    let ready: Vec<usize> = entries
        .iter()
        .enumerate()
        .filter(|(_, d)| d.is_available())
        .map(|(i, _)| i)
        .collect();

    for a in 0..ready.len() {
        for b in (a + 1)..ready.len() {
            let (ia, ib) = (ready[a], ready[b]);
            let (ca, cb) = {
                let ta = text_of(&entries[ia]);
                let tb = text_of(&entries[ib]);
                changed_lines(ta, tb)
            };
            entries[ia].changed_lines.extend(ca);
            entries[ib].changed_lines.extend(cb);
        }
    }

    for d in entries.iter_mut() {
        d.changed_lines.sort_unstable();
        d.changed_lines.dedup();
    }
}

fn text_of(entry: &ComparedDestination) -> &str {
    entry.outcome.text().unwrap_or("")
}

/// Righe (0-based) che differiscono fra due testi, rispettivamente nel primo e nel secondo.
///
/// Il confronto è per righe: una riga è evidenziata quando non fa parte della più lunga
/// sottosequenza comune di righe; le righe uguali prima del primo cambiamento e dopo l'ultimo
/// restano fuori. Le differenze di fine riga (`\n` contro `\r\n`) e l'eventuale a capo finale non
/// contano. Per testi enormi con una parte centrale molto diversa si evidenzia tutta la parte
/// centrale invece di allocare una matrice sproporzionata.
pub fn changed_lines(a: &str, b: &str) -> (Vec<usize>, Vec<usize>) {
    let al: Vec<&str> = a.lines().collect();
    let bl: Vec<&str> = b.lines().collect();
    line_diff_changes(&al, &bl)
}

fn line_diff_changes(a: &[&str], b: &[&str]) -> (Vec<usize>, Vec<usize>) {
    let n = a.len();
    let m = b.len();

    let mut prefix = 0;
    while prefix < n && prefix < m && a[prefix] == b[prefix] {
        prefix += 1;
    }
    let mut suffix = 0;
    while suffix < n - prefix && suffix < m - prefix && a[n - 1 - suffix] == b[m - 1 - suffix] {
        suffix += 1;
    }

    let an = n - prefix - suffix;
    let bm = m - prefix - suffix;
    let mut ca = Vec::new();
    let mut cb = Vec::new();

    if an == 0 {
        for j in 0..bm {
            cb.push(prefix + j);
        }
        return (ca, cb);
    }
    if bm == 0 {
        for i in 0..an {
            ca.push(prefix + i);
        }
        return (ca, cb);
    }

    // Oltre questa dimensione la matrice LCS sarebbe sproporzionata: si evidenzia tutta la
    // parte centrale cambiata.
    const MAX_CELLS: usize = 4_000_000;
    if an.saturating_mul(bm) > MAX_CELLS {
        ca.extend(prefix..prefix + an);
        cb.extend(prefix..prefix + bm);
        return (ca, cb);
    }

    let width = bm + 1;
    let mut dp = vec![0u32; (an + 1) * width];
    for i in (0..an).rev() {
        for j in (0..bm).rev() {
            dp[i * width + j] = if a[prefix + i] == b[prefix + j] {
                dp[(i + 1) * width + j + 1] + 1
            } else {
                dp[(i + 1) * width + j].max(dp[i * width + j + 1])
            };
        }
    }

    let mut i = 0;
    let mut j = 0;
    while i < an && j < bm {
        if a[prefix + i] == b[prefix + j] {
            i += 1;
            j += 1;
        } else if dp[(i + 1) * width + j] >= dp[i * width + j + 1] {
            ca.push(prefix + i);
            i += 1;
        } else {
            cb.push(prefix + j);
            j += 1;
        }
    }
    while i < an {
        ca.push(prefix + i);
        i += 1;
    }
    while j < bm {
        cb.push(prefix + j);
        j += 1;
    }
    (ca, cb)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dest(id: &str) -> Destination {
        Destination::available(id, format!("{id} · spritzer"), id)
    }

    #[test]
    fn same_dopo_has_no_highlights() {
        let destinations = vec![dest("claude"), dest("codex")];
        let cmp = compare("sistema", &destinations, None, |_, d| {
            Ok(Emitted::new(format!("uguale per {}", d.id)))
        });
        assert!(!cmp.has_differences());
        for d in cmp.destinations() {
            assert!(d.changed_lines.is_empty());
            assert!(d.is_available());
        }
        assert_eq!(cmp.selected_id(), Some("claude"));
    }

    #[test]
    fn two_destinations_changed_line_highlighted_on_both_sides() {
        let destinations = vec![dest("claude"), dest("codex")];
        let cmp = compare("sistema", &destinations, None, |_, d| {
            let text = if d.id == "claude" {
                "riga uno\nriga due\nriga tre"
            } else {
                "riga uno\nriga DUE\nriga tre"
            };
            Ok(Emitted::new(text))
        });
        assert!(cmp.has_differences());
        assert_eq!(cmp.destinations()[0].changed_lines, vec![1]);
        assert_eq!(cmp.destinations()[1].changed_lines, vec![1]);
        assert!(!cmp.destinations()[0].is_line_changed(0));
        assert!(cmp.destinations()[0].is_line_changed(1));
        assert!(!cmp.destinations()[0].is_line_changed(2));
    }

    #[test]
    fn three_destinations_highlight_all_differing_lines() {
        let destinations = vec![dest("a"), dest("b"), dest("c")];
        let cmp = compare("sistema", &destinations, None, |_, d| {
            let text = match d.id.as_str() {
                "a" => "uno\ndue\ntre\nquattro",
                "b" => "uno\nDUE\ntre\nquattro",
                _ => "uno\ndue\ntre\nQUATTRO",
            };
            Ok(Emitted::new(text))
        });
        assert!(cmp.has_differences());
        for d in cmp.destinations() {
            assert_eq!(d.changed_lines, vec![1, 3], "destinazione {}", d.id());
        }
    }

    #[test]
    fn one_different_destination_highlights_its_line_in_all_columns() {
        let destinations = vec![dest("a"), dest("b"), dest("c")];
        let cmp = compare("sistema", &destinations, None, |_, d| {
            let text = if d.id == "c" {
                "uno\nDUE\ntre"
            } else {
                "uno\ndue\ntre"
            };
            Ok(Emitted::new(text))
        });
        for d in cmp.destinations() {
            assert_eq!(d.changed_lines, vec![1], "destinazione {}", d.id());
        }
    }

    #[test]
    fn missing_line_marks_only_the_removed_line() {
        assert_eq!(
            changed_lines("uno\ndue\ntre", "uno\ntre"),
            (vec![1], Vec::new())
        );
        assert_eq!(
            changed_lines("uno\ntre", "uno\ndue\ntre"),
            (Vec::new(), vec![1])
        );
    }

    #[test]
    fn single_destination_has_no_differences() {
        let destinations = vec![dest("claude")];
        let cmp = compare("sistema", &destinations, None, |_, _| {
            Ok(Emitted::new("solo uno"))
        });
        assert!(!cmp.has_differences());
        assert_eq!(cmp.destinations()[0].changed_lines, Vec::<usize>::new());
        assert_eq!(cmp.selected_id(), Some("claude"));
        assert_eq!(cmp.available().count(), 1);
        assert_eq!(cmp.unavailable().count(), 0);
    }

    #[test]
    fn unavailable_destination_keeps_reason_and_is_not_emitted() {
        let destinations = vec![
            Destination::unavailable(
                "dead",
                "codex · spritzer",
                "codex",
                UnavailableReason::AgentExited,
            ),
            dest("claude"),
        ];
        let mut called = Vec::new();
        let cmp = compare("sistema", &destinations, Some("dead"), |_, d| {
            called.push(d.id.clone());
            Ok(Emitted::new("dopo"))
        });
        assert_eq!(called, vec!["claude"]);
        let dead = &cmp.destinations()[0];
        assert!(!dead.is_available());
        assert_eq!(dead.outcome.text(), None);
        assert_eq!(dead.outcome.tokens(), None);
        assert_eq!(
            dead.outcome.unavailable_reason(),
            Some(&UnavailableReason::AgentExited)
        );
        // La destinazione richiesta era indisponibile: si parte dalla prima disponibile.
        assert_eq!(cmp.selected_id(), Some("claude"));
        assert_eq!(cmp.unavailable().count(), 1);
        assert_eq!(cmp.available().count(), 1);
    }

    #[test]
    fn emit_error_marks_destination_unavailable_with_reason() {
        let destinations = vec![dest("claude")];
        let cmp = compare("sistema", &destinations, None, |_, _| {
            Err(UnavailableReason::DialogOpen)
        });
        assert_eq!(cmp.destinations()[0].changed_lines, Vec::<usize>::new());
        assert_eq!(
            cmp.destinations()[0].outcome.unavailable_reason(),
            Some(&UnavailableReason::DialogOpen)
        );
        assert_eq!(cmp.selected_id(), None);
        assert_eq!(cmp.selected(), None);
        assert_eq!(cmp.close(), None);
    }

    #[test]
    fn all_unavailable_leaves_no_selection() {
        let destinations = vec![
            Destination::unavailable("a", "a", "claude", UnavailableReason::DialogOpen),
            Destination::unavailable("b", "b", "codex", UnavailableReason::NoSession),
        ];
        let cmp = compare("sistema", &destinations, Some("a"), |_, _| {
            Ok(Emitted::new("non usato"))
        });
        assert_eq!(cmp.selected_id(), None);
        assert!(!cmp.has_differences());
        assert_eq!(cmp.close(), None);
    }

    #[test]
    fn empty_destinations_has_no_selection() {
        let cmp = compare("sistema", &[], None, |_, _| Ok(Emitted::new("")));
        assert!(cmp.destinations().is_empty());
        assert_eq!(cmp.selected_id(), None);
        assert!(!cmp.has_differences());
        assert_eq!(cmp.close(), None);
    }

    #[test]
    fn selection_moves_between_available_and_rejects_unavailable() {
        let destinations = vec![
            dest("claude"),
            dest("codex"),
            Destination::unavailable(
                "shell",
                "pwsh",
                "pwsh",
                UnavailableReason::NotAgentPane,
            ),
        ];
        let mut cmp = compare("sistema", &destinations, Some("claude"), |_, d| {
            Ok(Emitted::new(format!("dopo {}", d.id)))
        });
        assert_eq!(cmp.selected_id(), Some("claude"));
        assert_eq!(cmp.selected().map(|d| d.id()), Some("claude"));
        assert_eq!(cmp.selected_index(), Some(0));

        assert!(cmp.select("codex"));
        assert_eq!(cmp.selected_id(), Some("codex"));
        assert_eq!(cmp.selected_index(), Some(1));

        assert!(!cmp.select("shell"));
        assert_eq!(cmp.selected_id(), Some("codex"));

        assert!(!cmp.select("assente"));
        assert_eq!(cmp.selected_id(), Some("codex"));

        assert!(cmp.select_index(0));
        assert_eq!(cmp.selected_id(), Some("claude"));
        assert!(!cmp.select_index(2));
        assert!(!cmp.select_index(9));
        assert_eq!(cmp.selected_id(), Some("claude"));

        assert_eq!(cmp.close(), Some("claude".to_string()));
    }

    #[test]
    fn unknown_current_falls_back_to_first_available() {
        let destinations = vec![
            Destination::unavailable("a", "a", "claude", UnavailableReason::AgentExited),
            dest("b"),
            dest("c"),
        ];
        let cmp = compare("sistema", &destinations, Some("non-esiste"), |_, _| {
            Ok(Emitted::new("dopo"))
        });
        assert_eq!(cmp.selected_id(), Some("b"));
    }

    #[test]
    fn same_prima_and_tokens_reach_each_destination() {
        let destinations = vec![dest("claude"), dest("codex")];
        let mut seen = Vec::new();
        let cmp = compare("stesso prima", &destinations, None, |prima, d| {
            seen.push((prima.to_string(), d.agent.clone()));
            let tokens = if d.id == "claude" { 120 } else { 140 };
            Ok(Emitted::with_tokens(
                format!("{prima} per {}", d.agent),
                tokens,
            ))
        });
        assert_eq!(
            seen,
            vec![
                ("stesso prima".to_string(), "claude".to_string()),
                ("stesso prima".to_string(), "codex".to_string()),
            ]
        );
        assert_eq!(cmp.destinations()[0].outcome.tokens(), Some(120));
        assert_eq!(cmp.destinations()[1].outcome.tokens(), Some(140));
        assert_eq!(
            cmp.destinations()[0].outcome.text(),
            Some("stesso prima per claude")
        );
        assert_eq!(
            cmp.destinations()[1].outcome.text(),
            Some("stesso prima per codex")
        );
        assert_eq!(cmp.destinations()[0].changed_lines, vec![0]);
        assert_eq!(cmp.destinations()[1].changed_lines, vec![0]);
    }

    #[test]
    fn tokens_absent_stays_none() {
        let emitted = Emitted::new("testo");
        assert_eq!(emitted.tokens, None);
        let cmp = compare("p", &[dest("a")], None, |_, _| Ok(Emitted::new("testo")));
        assert_eq!(cmp.destinations()[0].outcome.tokens(), None);
    }

    #[test]
    fn crlf_and_trailing_newline_do_not_count_as_differences() {
        assert_eq!(changed_lines("uno\r\ndue\r\n", "uno\ndue"), (Vec::new(), Vec::new()));
        let destinations = vec![dest("a"), dest("b")];
        let cmp = compare("p", &destinations, None, |_, d| {
            let text = if d.id == "a" { "uno\r\ndue\r\n" } else { "uno\ndue" };
            Ok(Emitted::new(text))
        });
        assert!(!cmp.has_differences());
    }

    #[test]
    fn empty_versus_text_highlights_all_text_lines() {
        assert_eq!(changed_lines("", "x\ny"), (Vec::new(), vec![0, 1]));
        assert_eq!(changed_lines("x\ny", ""), (vec![0, 1], Vec::new()));
        assert_eq!(changed_lines("", ""), (Vec::new(), Vec::new()));
    }

    #[test]
    fn unavailable_reason_describes_in_both_languages() {
        let cases = [
            (UnavailableReason::AgentExited, "agente uscito", "agent exited"),
            (UnavailableReason::DialogOpen, "dialogo aperto nel pane", "dialog open in pane"),
            (UnavailableReason::NotAgentPane, "il pane non è un agente", "pane is not an agent"),
            (
                UnavailableReason::NoMultilinePaste,
                "incolla multiriga non attivo",
                "multiline paste not active",
            ),
            (
                UnavailableReason::NoSession,
                "nessuna sessione dell'agente",
                "no agent session",
            ),
        ];
        for (reason, it, en) in cases {
            assert_eq!(reason.describe(Lang::It), it);
            assert_eq!(reason.describe(Lang::En), en);
        }
        let other = UnavailableReason::Other("motivo su misura".to_string());
        assert_eq!(other.describe(Lang::It), "motivo su misura");
        assert_eq!(other.describe(Lang::En), "motivo su misura");
    }
}
