//! Budget di costo di un prompt e di una sessione, espressi nella moneta dell'agente.
//!
//! I limiti sono per workspace (salvati in `layout.json`, vedi
//! [`crate::entity::workspace_settings::WorkspaceSettings`]). Prima di inviare un prompt si
//! confronta il costo stimato con i limiti configurati: se supera quello per prompt o quello per
//! sessione (speso finora più stima), l'invio si blocca con un avviso, salvo conferma esplicita
//! («Invia comunque»). Senza stima disponibile non si blocca nulla.
//!
//! [`PromptBudget`] tiene anche il contatore della sessione: si aggiorna a ogni invio riuscito e
//! torna a zero quando inizia una nuova sessione.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// Tolleranza nei confronti fra somme di costi in dollari: evita che `0.1 + 0.2` risulti sopra
/// `0.3` per l'arrotondamento in virgola mobile.
const EPS: f64 = 1e-9;

/// Limiti di costo configurabili per un workspace. `None` = nessun limite.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BudgetLimits {
    /// Costo massimo di un singolo prompt (stima).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_prompt: Option<f64>,
    /// Costo massimo della sessione: speso finora più stima del prompt.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_session: Option<f64>,
}

impl BudgetLimits {
    /// Nessun limite impostato.
    pub fn is_empty(&self) -> bool {
        self.max_prompt.is_none() && self.max_session.is_none()
    }

    /// Limite per prompt effettivo: ignora valori negativi o non finiti.
    pub fn prompt_limit(&self) -> Option<f64> {
        sanitize(self.max_prompt)
    }

    /// Limite per sessione effettivo: ignora valori negativi o non finiti.
    pub fn session_limit(&self) -> Option<f64> {
        sanitize(self.max_session)
    }
}

/// Perché l'invio è stato bloccato (o sarebbe stato bloccato con «Invia comunque»).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BudgetAlert {
    /// Stima del prompt controllato.
    pub estimate: f64,
    /// Speso nella sessione prima di questo prompt.
    pub spent: f64,
    /// Limite per prompt superato (`Some` solo se è il motivo del blocco).
    pub prompt_limit: Option<f64>,
    /// Limite per sessione superato (`Some` solo se è il motivo del blocco).
    pub session_limit: Option<f64>,
}

impl BudgetAlert {
    pub fn over_prompt(&self) -> bool {
        self.prompt_limit.is_some()
    }

    pub fn over_session(&self) -> bool {
        self.session_limit.is_some()
    }
}

/// Esito del controllo di budget di un prompt.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum BudgetCheck {
    /// Sotto i limiti, oppure nessuna stima disponibile: si invia senza avvisi.
    Allow,
    /// Almeno un limite superato: la finestra avvisa e blocca, salvo «Invia comunque».
    Block(BudgetAlert),
}

impl BudgetCheck {
    pub fn is_blocked(&self) -> bool {
        matches!(self, BudgetCheck::Block(_))
    }

    pub fn alert(&self) -> Option<BudgetAlert> {
        match self {
            BudgetCheck::Allow => None,
            BudgetCheck::Block(a) => Some(*a),
        }
    }
}

/// Budget di un workspace con il contatore di spesa della sessione corrente.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PromptBudget {
    limits: BudgetLimits,
    spent: f64,
}

impl PromptBudget {
    pub fn new(limits: BudgetLimits) -> Self {
        PromptBudget { limits, spent: 0.0 }
    }

    pub fn limits(&self) -> BudgetLimits {
        self.limits
    }

    /// Cambia i limiti (per esempio al cambio di workspace o di impostazioni), senza toccare lo
    /// speso della sessione.
    pub fn set_limits(&mut self, limits: BudgetLimits) {
        self.limits = limits;
    }

    /// Costo accumulato nella sessione corrente.
    pub fn spent(&self) -> f64 {
        self.spent
    }

    /// Quanto manca al limite di sessione (`None` se non c'è limite); zero se è già superato.
    pub fn session_remaining(&self) -> Option<f64> {
        self.limits.session_limit().map(|l| (l - self.spent).max(0.0))
    }

    /// Controlla un prompt di costo stimato `estimate` senza inviarlo. Senza stima (`None`,
    /// negativa o non finita) non blocca mai.
    pub fn check(&self, estimate: Option<f64>) -> BudgetCheck {
        let Some(estimate) = sanitize(estimate) else { return BudgetCheck::Allow };
        let prompt_limit = self.limits.prompt_limit().filter(|l| exceeds(estimate, *l));
        let spent_after = self.spent + estimate;
        let session_limit = self.limits.session_limit().filter(|l| exceeds(spent_after, *l));
        if prompt_limit.is_none() && session_limit.is_none() {
            BudgetCheck::Allow
        } else {
            BudgetCheck::Block(BudgetAlert { estimate, spent: self.spent, prompt_limit, session_limit })
        }
    }

    /// Prova a inviare il prompt. Se il controllo è bloccato e `override_confirmed` è falso non
    /// invia né aggiorna il contatore e restituisce l'avviso; altrimenti (sotto i limiti, senza
    /// stima o con «Invia comunque» confermato) aggiunge la stima al contatore della sessione.
    pub fn submit(&mut self, estimate: Option<f64>, override_confirmed: bool) -> Result<(), BudgetAlert> {
        match self.check(estimate) {
            BudgetCheck::Allow => {
                self.record(sanitize(estimate).unwrap_or(0.0));
                Ok(())
            }
            BudgetCheck::Block(alert) if override_confirmed => {
                self.record(alert.estimate);
                Ok(())
            }
            BudgetCheck::Block(alert) => Err(alert),
        }
    }

    /// Aggiunge un costo già noto al contatore della sessione (per esempio il costo effettivo
    /// arrivato dopo l'invio). I valori negativi o non finiti si ignorano.
    pub fn record(&mut self, cost: f64) {
        if let Some(c) = sanitize(Some(cost)) {
            if c > 0.0 {
                self.spent += c;
            }
        }
    }

    /// Toglie dal contatore un costo contato e poi non speso.
    pub fn refund(&mut self, cost: f64) {
        if let Some(c) = sanitize(Some(cost)) {
            self.spent = (self.spent - c).max(0.0);
        }
    }

    /// Nuova sessione: il contatore torna a zero, i limiti restano.
    pub fn reset_session(&mut self) {
        self.spent = 0.0;
    }
}

/// Contatore di una destinazione con i messaggi in coda già controllati. Un messaggio approvato
/// (sotto i limiti o con «Invia comunque») è già contato: quando parte, da solo o con «Invia
/// ora», non si richiede di nuovo; riscriverlo o toglierlo dalla coda restituisce il suo costo.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SessionLedger {
    budget: PromptBudget,
    /// Per id del messaggio in coda: testo approvato e costo contato.
    queued: HashMap<String, (String, f64)>,
}

impl SessionLedger {
    pub fn new(limits: BudgetLimits) -> Self {
        SessionLedger { budget: PromptBudget::new(limits), queued: HashMap::new() }
    }

    pub fn set_limits(&mut self, limits: BudgetLimits) {
        self.budget.set_limits(limits);
    }

    pub fn spent(&self) -> f64 {
        self.budget.spent()
    }

    /// Il messaggio in coda `id` è già stato approvato proprio con questo testo.
    pub fn approved(&self, id: &str, text: &str) -> bool {
        self.queued.get(id).is_some_and(|(t, _)| t == text)
    }

    /// Controllo di un messaggio di costo `estimate`; `replacing` è il messaggio in coda di cui
    /// prende il posto, il cui costo non conta due volte.
    pub fn check(&self, estimate: Option<f64>, replacing: Option<&str>) -> BudgetCheck {
        let mut budget = self.budget.clone();
        if let Some((_, amount)) = replacing.and_then(|id| self.queued.get(id)) {
            budget.refund(*amount);
        }
        budget.check(estimate)
    }

    /// Messaggio partito o messo in coda (`queued`: id e testo, se è rimasto in coda).
    /// Un messaggio già approvato con lo stesso testo resta com'è.
    pub fn sent(&mut self, estimate: Option<f64>, replacing: Option<&str>, queued: Option<(&str, &str)>) {
        if queued.is_some_and(|(id, text)| replacing == Some(id) && self.approved(id, text)) {
            return;
        }
        if let Some(id) = replacing {
            self.removed(id);
        }
        let Some(amount) = sanitize(estimate) else { return };
        self.budget.record(amount);
        if let Some((id, text)) = queued {
            self.queued.insert(id.to_string(), (text.to_string(), amount));
        }
    }

    /// Il messaggio in coda `id` non partirà più com'era.
    pub fn removed(&mut self, id: &str) {
        if let Some((_, amount)) = self.queued.remove(id) {
            self.budget.refund(amount);
        }
    }

    /// Nuova sessione: contatore e approvazioni si azzerano.
    pub fn reset_session(&mut self) {
        self.budget.reset_session();
        self.queued.clear();
    }
}

/// Valore di costo o limite valido: finito e non negativo.
fn sanitize(v: Option<f64>) -> Option<f64> {
    v.filter(|x| x.is_finite() && *x >= 0.0)
}

/// Supera il limite? Il valore uguale al limite passa.
fn exceeds(cost: f64, limit: f64) -> bool {
    cost > limit + EPS
}

#[cfg(test)]
mod tests {
    use super::*;

    fn limits(max_prompt: Option<f64>, max_session: Option<f64>) -> BudgetLimits {
        BudgetLimits { max_prompt, max_session }
    }

    #[test]
    fn chat_queued_message_already_approved_is_not_asked_again() {
        let mut l = SessionLedger::new(limits(Some(1.0), Some(3.0)));
        // Oltre il limite per prompt, confermato con «Invia comunque» e messo in coda.
        assert!(l.check(Some(2.0), None).is_blocked());
        l.sent(Some(2.0), None, Some(("m1", "lungo")));
        assert!(l.approved("m1", "lungo"), "parte o si manda ora senza altra domanda");
        assert!(!l.approved("m1", "lungo e riscritto"));
        assert!(!l.approved("m2", "lungo"), "un messaggio mai controllato si controlla");
        // «Invia ora»: nessun costo nuovo, l'approvazione resta.
        l.sent(None, Some("m1"), Some(("m1", "lungo")));
        assert_eq!((l.spent(), l.approved("m1", "lungo")), (2.0, true));
    }

    #[test]
    fn chat_rewritten_or_removed_queued_message_does_not_count_twice() {
        let mut l = SessionLedger::new(limits(None, Some(3.0)));
        l.sent(Some(2.0), None, Some(("m1", "uno")));
        // Un altro messaggio della stessa misura supera la sessione, riscrivere il primo no.
        assert!(l.check(Some(2.0), None).is_blocked());
        assert_eq!(l.check(Some(2.5), Some("m1")), BudgetCheck::Allow);
        let alert = l.check(Some(3.5), Some("m1")).alert().unwrap();
        assert_eq!(alert.spent, 0.0);
        assert_eq!(l.spent(), 2.0, "il controllo non tocca il contatore");
        l.sent(Some(2.5), Some("m1"), Some(("m1", "uno bis")));
        assert_eq!(l.spent(), 2.5);
        l.removed("m1");
        assert_eq!((l.spent(), l.approved("m1", "uno bis")), (0.0, false));
        // Senza stima non si blocca, non si conta e non vale come conferma.
        assert_eq!(l.check(None, None), BudgetCheck::Allow);
        l.sent(None, None, Some(("m2", "due")));
        assert_eq!((l.spent(), l.approved("m2", "due")), (0.0, false));
        l.sent(Some(1.0), None, Some(("m3", "tre")));
        l.reset_session();
        assert_eq!((l.spent(), l.approved("m3", "tre")), (0.0, false));
    }

    #[test]
    fn limits_serialize_only_set_fields() {
        let empty = BudgetLimits::default();
        assert!(empty.is_empty());
        assert_eq!(serde_json::to_string(&empty).unwrap(), "{}");

        let l = limits(Some(0.25), Some(2.0));
        let json = serde_json::to_string(&l).unwrap();
        assert_eq!(json, r#"{"max_prompt":0.25,"max_session":2.0}"#);
        assert_eq!(serde_json::from_str::<BudgetLimits>(&json).unwrap(), l);
        // Campi assenti in un layout vecchio: nessun limite.
        assert_eq!(serde_json::from_str::<BudgetLimits>("{}").unwrap(), empty);
        assert!(!l.is_empty());
    }

    #[test]
    fn invalid_limits_are_ignored() {
        let l = limits(Some(-1.0), Some(f64::NAN));
        assert_eq!(l.prompt_limit(), None);
        assert_eq!(l.session_limit(), None);
        let b = PromptBudget::new(l);
        assert_eq!(b.check(Some(100.0)), BudgetCheck::Allow);
    }

    #[test]
    fn no_limits_always_allows() {
        let b = PromptBudget::default();
        assert_eq!(b.check(Some(1000.0)), BudgetCheck::Allow);
        assert_eq!(b.session_remaining(), None);
    }

    #[test]
    fn under_limit_allows() {
        let b = PromptBudget::new(limits(Some(1.0), Some(5.0)));
        assert_eq!(b.check(Some(0.5)), BudgetCheck::Allow);
        // Uguale al limite passa: si blocca solo sopra.
        assert_eq!(b.check(Some(1.0)), BudgetCheck::Allow);
        assert!(!b.check(Some(0.5)).is_blocked());
        assert_eq!(b.check(Some(0.5)).alert(), None);
    }

    #[test]
    fn over_prompt_limit_blocks() {
        let b = PromptBudget::new(limits(Some(1.0), Some(5.0)));
        let alert = b.check(Some(1.5)).alert().unwrap();
        assert!(alert.over_prompt());
        assert!(!alert.over_session());
        assert_eq!(alert.estimate, 1.5);
        assert_eq!(alert.spent, 0.0);
        assert_eq!(alert.prompt_limit, Some(1.0));
        assert_eq!(alert.session_limit, None);
    }

    #[test]
    fn session_limit_counts_spent_plus_estimate() {
        let mut b = PromptBudget::new(limits(None, Some(1.0)));
        b.record(0.7);
        assert_eq!(b.check(Some(0.2)), BudgetCheck::Allow);
        let alert = b.check(Some(0.5)).alert().unwrap();
        assert!(!alert.over_prompt());
        assert!(alert.over_session());
        assert_eq!(alert.session_limit, Some(1.0));
        assert_eq!(alert.spent, 0.7);
    }

    #[test]
    fn both_limits_reported_together() {
        let mut b = PromptBudget::new(limits(Some(0.5), Some(1.0)));
        b.record(0.8);
        let alert = b.check(Some(0.6)).alert().unwrap();
        assert!(alert.over_prompt());
        assert!(alert.over_session());
        assert_eq!(alert.prompt_limit, Some(0.5));
        assert_eq!(alert.session_limit, Some(1.0));
    }

    #[test]
    fn no_estimate_never_blocks() {
        let mut b = PromptBudget::new(limits(Some(0.01), Some(0.01)));
        b.record(10.0);
        assert_eq!(b.check(None), BudgetCheck::Allow);
        assert_eq!(b.check(Some(f64::NAN)), BudgetCheck::Allow);
        assert_eq!(b.check(Some(-2.0)), BudgetCheck::Allow);
        assert_eq!(b.submit(None, false), Ok(()));
        assert_eq!(b.spent(), 10.0);
    }

    #[test]
    fn blocked_without_override_does_not_record() {
        let mut b = PromptBudget::new(limits(Some(0.5), None));
        assert!(b.submit(Some(1.0), false).is_err());
        assert_eq!(b.spent(), 0.0);
    }

    #[test]
    fn override_sends_and_records() {
        let mut b = PromptBudget::new(limits(Some(0.5), Some(1.0)));
        assert!(b.submit(Some(0.8), true).is_ok());
        assert_eq!(b.spent(), 0.8);
        // Ora la sessione è quasi al limite: il prompt successivo lo supera e si blocca.
        assert!(b.submit(Some(0.3), false).is_err());
        assert_eq!(b.spent(), 0.8);
    }

    #[test]
    fn counter_updates_after_each_send_and_resets_on_new_session() {
        let mut b = PromptBudget::new(limits(None, Some(1.0)));
        assert_eq!(b.session_remaining(), Some(1.0));
        assert_eq!(b.submit(Some(0.4), false), Ok(()));
        assert_eq!(b.submit(Some(0.3), false), Ok(()));
        assert_eq!(b.spent(), 0.7);
        let remaining = b.session_remaining().unwrap();
        assert!((remaining - 0.3).abs() < EPS, "resto inatteso: {remaining}");
        b.reset_session();
        assert_eq!(b.spent(), 0.0);
        assert_eq!(b.session_remaining(), Some(1.0));
        assert_eq!(b.limits(), limits(None, Some(1.0)));
    }

    #[test]
    fn record_ignores_invalid_and_set_limits_keeps_spent() {
        let mut b = PromptBudget::new(limits(Some(1.0), None));
        b.record(0.5);
        b.record(-1.0);
        b.record(f64::NAN);
        b.record(f64::INFINITY);
        assert_eq!(b.spent(), 0.5);
        b.set_limits(limits(None, Some(2.0)));
        assert_eq!(b.spent(), 0.5);
        assert_eq!(b.session_remaining(), Some(1.5));
    }

    #[test]
    fn float_sum_at_limit_does_not_block() {
        let mut b = PromptBudget::new(limits(None, Some(0.3)));
        b.record(0.1);
        assert_eq!(b.check(Some(0.2)), BudgetCheck::Allow);
    }
}
