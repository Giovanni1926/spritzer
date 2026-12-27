//! Barra della destinazione della finestra del prompt: descrizione della destinazione,
//! elenco dei pane agente della tab, cambio di destinazione con ricalcolo e scelta ricordata.
//!
//! Tutto puro e indipendente dalla piattaforma: l'interfaccia (`prompt_view.rs`) mostra i campi
//! in intestazione e apre l'elenco dei pane agente, mentre `prompt_glue.rs` collega il modello ai
//! pane vivi e conserva il ricordo fra una finestra e l'altra.
//!
//! Regole:
//! - l'intestazione mostra agente, stato, modello, sessione, cartella di lavoro e token di
//!   contesto; i campi non noti si vedono come [`EMPTY`];
//! - cambiare destinazione fa ricalcolare «Dopo», note, scadenza della cache e costo
//!   ([`Recompute::ALL`]); scegliere la stessa destinazione non ricalcola niente;
//! - senza pane agente nella tab non c'è destinazione: la barra avvisa
//!   ([`Notice::NoDestinations`]) e la scelta resta disabilitata;
//! - la destinazione scelta a mano si ricorda per la finestra successiva
//!   ([`DestinationBar::remembered`]): all'apertura vince la ricordata, poi la preferita
//!   (pane con il focus), poi la prima disponibile.

use crate::entity::i18n::{self, Lang};
use crate::entity::layout::PaneId;
use crate::entity::style;

/// Testo mostrato al posto di un campo che non si conosce.
pub const EMPTY: &str = "—";

/// Nome mostrato di un agente dal suo `app` (OSC 7501 o programma avviato).
pub fn agent_label(app: Option<&str>) -> String {
    match app {
        Some("claude-code" | "claude") => "Claude Code".into(),
        Some("codex") => "Codex".into(),
        Some("opencode") => "opencode".into(),
        Some("copilot") => "GitHub Copilot CLI".into(),
        Some("antigravity" | "agy") => "Antigravity".into(),
        Some(other) => other.into(),
        None => String::new(),
    }
}

/// Peso in token abbreviato per l'intestazione (`150k`, `1,5k`, `950`).
pub fn format_tokens(n: u64) -> String {
    let s = if n >= 1_000_000 {
        format!("{:.2}M", n as f64 / 1e6)
    } else if n >= 10_000 {
        format!("{:.0}k", n as f64 / 1e3)
    } else if n >= 1_000 {
        format!("{:.1}k", n as f64 / 1e3)
    } else {
        n.to_string()
    };
    s.replace('.', if i18n::lang() == Lang::It { "," } else { "." })
}

/// Una destinazione possibile: un pane agente della tab corrente con i suoi dati.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Destination {
    pub pane: PaneId,
    /// Nome mostrato dell'agente (es. `Claude Code`), vuoto se sconosciuto.
    pub agent: String,
    /// Stato dell'agente: `working`, `blocked`, `done`, `error`, `idle`, o `None`.
    pub state: Option<String>,
    /// Modello in uso, vuoto se non noto.
    pub model: String,
    /// Identificativo della sessione dell'agente, vuoto se non noto.
    pub session: String,
    /// Cartella di lavoro corrente, vuota se non nota.
    pub cwd: String,
    /// Token di contesto usati nell'ultima richiesta, `None` se non noti.
    pub context_tokens: Option<u64>,
}

/// Campo mostrato nell'intestazione della finestra.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Field {
    Agent,
    State,
    Model,
    Session,
    Cwd,
    Context,
}

impl Field {
    /// Ordine dei campi nell'intestazione.
    pub const ALL: [Field; 6] = [
        Field::Agent,
        Field::State,
        Field::Model,
        Field::Session,
        Field::Cwd,
        Field::Context,
    ];

    /// Etichetta italiana del campo (il disegno la traduce con `i18n::tr`).
    pub fn label(self) -> &'static str {
        match self {
            Field::Agent => "Agente",
            Field::State => "Stato",
            Field::Model => "Modello",
            Field::Session => "Sessione",
            Field::Cwd => "Cartella",
            Field::Context => "Contesto",
        }
    }
}

impl Destination {
    /// Etichetta dello stato dell'agente, se noto.
    pub fn state_label(&self) -> Option<&'static str> {
        style::state_label(self.state.as_deref())
    }

    /// Testo da mostrare per un campo: valore o [`EMPTY`] se assente.
    pub fn field(&self, field: Field) -> String {
        let text = match field {
            Field::Agent => self.agent.trim().to_string(),
            Field::State => match self.state_label() {
                Some(label) => label.to_string(),
                None => match self.state.as_deref() {
                    Some("idle") | Some("") | None => EMPTY.to_string(),
                    Some(other) => other.to_string(),
                },
            },
            Field::Model => self.model.trim().to_string(),
            Field::Session => self.session.trim().to_string(),
            Field::Cwd => self.cwd.trim().to_string(),
            Field::Context => self
                .context_tokens
                .map(|n| format!("{} token", format_tokens(n)))
                .unwrap_or_default(),
        };
        if text.is_empty() { EMPTY.to_string() } else { text }
    }

    /// I sei campi dell'intestazione, con etichetta e valore.
    pub fn fields(&self) -> Vec<(&'static str, String)> {
        Field::ALL
            .iter()
            .map(|f| (f.label(), self.field(*f)))
            .collect()
    }
}

/// Cosa ricalcolare al cambio di destinazione.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Recompute {
    /// Testo della sezione «Dopo».
    pub after: bool,
    /// Note dell'analisi (lint, riferimenti, sessioni).
    pub notes: bool,
    /// Scadenza della cache della sessione.
    pub cache: bool,
    /// Costo del prompt nella moneta dell'agente.
    pub cost: bool,
}

impl Recompute {
    /// Tutto quello che dipende dalla destinazione.
    pub const ALL: Recompute = Recompute { after: true, notes: true, cache: true, cost: true };
    /// Niente da ricalcolare.
    pub const NONE: Recompute = Recompute { after: false, notes: false, cache: false, cost: false };

    pub fn any(self) -> bool {
        self.after || self.notes || self.cache || self.cost
    }
}

/// Esito di una scelta o di un aggiornamento delle destinazioni.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    /// Stessa destinazione (o pane non presente nell'elenco): niente da ricalcolare.
    Unchanged,
    /// Destinazione diversa: ricalcola le parti indicate.
    Changed(Recompute),
}

/// Avviso mostrato dalla barra quando manca qualcosa.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Notice {
    /// Nessun pane agente nella tab: elenco disabilitato e invio spento.
    NoDestinations,
    /// Ci sono destinazioni ma nessuna è selezionata.
    Choose,
}

impl Notice {
    /// Testo italiano dell'avviso (il disegno lo traduce con `i18n::tr`).
    pub fn text(self) -> &'static str {
        match self {
            Notice::NoDestinations => "Nessun pane agente in questa tab: apri un agente per scegliere la destinazione.",
            Notice::Choose => "Scegli una destinazione dall'elenco.",
        }
    }
}

/// Stato della barra della destinazione di una finestra del prompt.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DestinationBar {
    destinations: Vec<Destination>,
    selected: Option<PaneId>,
    remembered: Option<PaneId>,
}

impl DestinationBar {
    /// Apre la barra con le destinazioni della tab. Sceglie in ordine: la destinazione
    /// ricordata dall'ultima finestra, quella preferita (pane con il focus), la prima.
    pub fn open(
        destinations: Vec<Destination>,
        remembered: Option<PaneId>,
        preferred: Option<PaneId>,
    ) -> Self {
        let has = |id: PaneId| destinations.iter().any(|d| d.pane == id);
        let remembered = remembered.filter(|id| has(*id));
        let selected = remembered
            .or_else(|| preferred.filter(|id| has(*id)))
            .or_else(|| destinations.first().map(|d| d.pane));
        Self { destinations, selected, remembered }
    }

    /// Le destinazioni della tab, in ordine di layout.
    pub fn destinations(&self) -> &[Destination] {
        &self.destinations
    }

    /// Pane della destinazione scelta.
    pub fn selected_id(&self) -> Option<PaneId> {
        self.selected
    }

    /// Destinazione scelta, con i suoi campi.
    pub fn selected(&self) -> Option<&Destination> {
        let id = self.selected?;
        self.destinations.iter().find(|d| d.pane == id)
    }

    /// Ultima destinazione scelta a mano, da passare alla finestra successiva.
    pub fn remembered(&self) -> Option<PaneId> {
        self.remembered
    }

    /// L'elenco si può aprire solo se c'è almeno un pane agente.
    pub fn choose_enabled(&self) -> bool {
        !self.destinations.is_empty()
    }

    /// L'invio è possibile solo con una destinazione scelta.
    pub fn send_enabled(&self) -> bool {
        self.selected.is_some()
    }

    /// Avviso da mostrare, se manca una destinazione.
    pub fn notice(&self) -> Option<Notice> {
        if self.destinations.is_empty() {
            Some(Notice::NoDestinations)
        } else if self.selected.is_none() {
            Some(Notice::Choose)
        } else {
            None
        }
    }

    /// Sceglie il pane `pane` dall'elenco. Se la destinazione cambia la ricorda e chiede di
    /// ricalcolare «Dopo», note, cache e costo; un pane fuori elenco viene ignorato.
    pub fn choose(&mut self, pane: PaneId) -> Change {
        if !self.destinations.iter().any(|d| d.pane == pane) {
            return Change::Unchanged;
        }
        self.remembered = Some(pane);
        if self.selected == Some(pane) {
            return Change::Unchanged;
        }
        self.selected = Some(pane);
        Change::Changed(Recompute::ALL)
    }

    /// Aggiorna le destinazioni della tab (pane aperti o chiusi, stato cambiato). Se la
    /// destinazione scelta sparisce, passa alla ricordata se ancora presente, altrimenti alla
    /// prima disponibile, e chiede il ricalcolo; senza pane agente la scelta si svuota.
    pub fn refresh(&mut self, destinations: Vec<Destination>) -> Change {
        let before = self.selected;
        self.destinations = destinations;
        let has = |id: PaneId| self.destinations.iter().any(|d| d.pane == id);
        if before.is_some_and(&has) {
            return Change::Unchanged;
        }
        let next = self
            .remembered
            .filter(|id| has(*id))
            .or_else(|| self.destinations.first().map(|d| d.pane));
        self.selected = next;
        if before.is_some() || next.is_some() {
            Change::Changed(Recompute::ALL)
        } else {
            Change::Unchanged
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pane(n: u32) -> PaneId {
        PaneId(n)
    }

    fn dest(n: u32, agent: &str, state: Option<&str>) -> Destination {
        Destination {
            pane: pane(n),
            agent: agent.into(),
            state: state.map(str::to_string),
            model: "claude-opus-5-5".into(),
            session: "abc-123".into(),
            cwd: "C:\\work\\spritzer".into(),
            context_tokens: Some(150_000),
        }
    }

    #[test]
    fn header_shows_all_destination_fields() {
        let d = dest(1, "Claude Code", Some("working"));
        let fields: Vec<(&str, String)> = d.fields();
        assert_eq!(
            fields,
            [
                ("Agente", "Claude Code".to_string()),
                ("Stato", "al lavoro".to_string()),
                ("Modello", "claude-opus-5-5".to_string()),
                ("Sessione", "abc-123".to_string()),
                ("Cartella", "C:\\work\\spritzer".to_string()),
                ("Contesto", "150k token".to_string()),
            ]
        );
    }

    #[test]
    fn unknown_fields_show_empty_marker() {
        let d = Destination {
            pane: pane(2),
            agent: String::new(),
            state: None,
            model: String::new(),
            session: String::new(),
            cwd: String::new(),
            context_tokens: None,
        };
        for field in Field::ALL {
            assert_eq!(d.field(field), EMPTY, "{field:?}");
        }
        assert_eq!(d.field(Field::Context), EMPTY);
    }

    #[test]
    fn agent_states_are_distinct() {
        let working = dest(1, "Claude Code", Some("working"));
        let blocked = dest(2, "Claude Code", Some("blocked"));
        let done = dest(3, "Codex", Some("done"));
        let error = dest(4, "Codex", Some("error"));
        let idle = dest(5, "opencode", Some("idle"));
        assert_eq!(working.field(Field::State), "al lavoro");
        assert_eq!(blocked.field(Field::State), "in attesa");
        assert_eq!(done.field(Field::State), "finito");
        assert_eq!(error.field(Field::State), "errore");
        assert_eq!(idle.field(Field::State), EMPTY);
        // Lo stato non cambia gli altri campi della destinazione.
        assert_eq!(working.field(Field::Agent), blocked.field(Field::Agent));
    }

    #[test]
    fn agent_labels_and_token_format() {
        assert_eq!(agent_label(Some("claude-code")), "Claude Code");
        assert_eq!(agent_label(Some("codex")), "Codex");
        assert_eq!(agent_label(Some("opencode")), "opencode");
        assert_eq!(agent_label(Some("copilot")), "GitHub Copilot CLI");
        assert_eq!(agent_label(Some("antigravity")), "Antigravity");
        assert_eq!(agent_label(Some("altro")), "altro");
        assert_eq!(agent_label(None), "");
        assert_eq!(format_tokens(950), "950");
        assert_eq!(format_tokens(150_000), "150k");
    }

    #[test]
    fn choosing_another_destination_recomputes_everything() {
        let mut bar = DestinationBar::open(
            vec![dest(1, "Claude Code", Some("working")), dest(2, "Codex", None)],
            None,
            Some(pane(1)),
        );
        assert_eq!(bar.selected_id(), Some(pane(1)));
        assert_eq!(bar.choose(pane(1)), Change::Unchanged);
        assert_eq!(bar.choose(pane(2)), Change::Changed(Recompute::ALL));
        assert_eq!(bar.selected_id(), Some(pane(2)));
        assert_eq!(bar.selected().unwrap().agent, "Codex");
        assert_eq!(bar.remembered(), Some(pane(2)));
        assert_eq!(bar.notice(), None);
        assert!(bar.choose_enabled() && bar.send_enabled());
    }

    #[test]
    fn choosing_unknown_pane_changes_nothing() {
        let mut bar = DestinationBar::open(vec![dest(1, "Claude Code", None)], None, Some(pane(1)));
        assert_eq!(bar.choose(pane(9)), Change::Unchanged);
        assert_eq!(bar.selected_id(), Some(pane(1)));
        assert_eq!(bar.remembered(), None);
    }

    #[test]
    fn no_destination_warns_and_disables_choice() {
        let mut bar = DestinationBar::open(vec![], Some(pane(1)), Some(pane(1)));
        assert!(bar.destinations().is_empty());
        assert_eq!(bar.selected_id(), None);
        assert_eq!(bar.selected(), None);
        assert_eq!(bar.remembered(), None);
        assert!(!bar.choose_enabled());
        assert!(!bar.send_enabled());
        assert_eq!(bar.notice(), Some(Notice::NoDestinations));
        assert!(!Notice::NoDestinations.text().is_empty());
        assert_eq!(bar.choose(pane(1)), Change::Unchanged);
    }

    #[test]
    fn remembered_choice_wins_on_next_window() {
        let destinations = || vec![dest(1, "Claude Code", None), dest(2, "Codex", None)];
        let mut first = DestinationBar::open(destinations(), None, Some(pane(1)));
        assert_eq!(first.selected_id(), Some(pane(1)));
        assert_eq!(first.choose(pane(2)), Change::Changed(Recompute::ALL));
        let remembered = first.remembered();

        // La finestra successiva ha il focus sul pane 1 ma ricorda il 2.
        let second = DestinationBar::open(destinations(), remembered, Some(pane(1)));
        assert_eq!(second.selected_id(), Some(pane(2)));
        assert_eq!(second.remembered(), Some(pane(2)));

        // Se il pane ricordato non esiste più, vale la preferita.
        let third = DestinationBar::open(vec![dest(1, "Claude Code", None)], remembered, Some(pane(1)));
        assert_eq!(third.selected_id(), Some(pane(1)));
        assert_eq!(third.remembered(), None);
    }

    #[test]
    fn refresh_follows_pane_opens_and_closes() {
        let mut bar = DestinationBar::open(
            vec![dest(1, "Claude Code", None), dest(2, "Codex", None)],
            None,
            Some(pane(1)),
        );
        bar.choose(pane(2));
        // Stessa destinazione ancora presente: nessun ricalcolo.
        assert_eq!(bar.refresh(vec![dest(1, "Claude Code", None), dest(2, "Codex", Some("working"))]), Change::Unchanged);
        // Il pane scelto esce: si torna alla ricordata se c'è, altrimenti alla prima.
        assert_eq!(bar.refresh(vec![dest(1, "Claude Code", None)]), Change::Changed(Recompute::ALL));
        assert_eq!(bar.selected_id(), Some(pane(1)));
        // Nessun pane agente: scelta svuotata e avviso.
        assert_eq!(bar.refresh(vec![]), Change::Changed(Recompute::ALL));
        assert_eq!(bar.selected_id(), None);
        assert_eq!(bar.notice(), Some(Notice::NoDestinations));
        // Un agente torna nella tab: si seleziona da solo e ricalcola.
        assert_eq!(bar.refresh(vec![dest(2, "Codex", None)]), Change::Changed(Recompute::ALL));
        assert_eq!(bar.selected_id(), Some(pane(2)));
    }
}
