//! Destinazioni della finestra del prompt dai pane della tab corrente (#184).
//!
//! Costruisce il modello puro di `entity::prompt::destination` dai pane vivi: l'elenco dei pane
//! agente della tab, la barra ricordando l'ultima scelta e l'aggiornamento quando i pane si
//! aprono o si chiudono. La finestra (#137) e `prompt_glue.rs` chiamano questi metodi.

#![allow(dead_code)] // chiamato da prompt_glue.rs (#137)

use super::App;
use crate::entity::layout::PaneId;
use crate::entity::prompt::destination::{self, Destination, DestinationBar};

impl App {
    /// Destinazioni della tab corrente: i pane agente in ordine di layout. Modello, contesto e
    /// sessione si riempiono quando i dati della sessione sono disponibili (qui la sessione si
    /// ricava dal legame statusLine/hook del pane, quando c'è).
    pub(super) fn prompt_destinations(&self) -> Vec<Destination> {
        let window = self.win.id().to_string();
        let tab = &self.tabs[self.active];
        tab.all_panes()
            .into_iter()
            .filter_map(|id| {
                let p = self.panes.get(&id)?;
                if p.app().is_none() && p.state.is_none() {
                    return None;
                }
                let session = crate::boundary::cli::statusline::pane_session_file(&window, &id.0.to_string())
                    .and_then(|f| crate::boundary::cli::statusline::pane_transcript(&f))
                    .and_then(|t| t.file_stem().map(|s| s.to_string_lossy().into_owned()))
                    .unwrap_or_default();
                Some(Destination {
                    pane: id,
                    agent: destination::agent_label(p.app()),
                    state: p.state.clone(),
                    model: String::new(),
                    session,
                    cwd: p.cwd.clone(),
                    context_tokens: None,
                })
            })
            .collect()
    }

    /// Barra della destinazione pronta per una finestra del prompt: riparte dalla scelta fatta
    /// nell'ultima finestra (`remembered`) se il pane esiste ancora, altrimenti dal pane agente
    /// con il focus, poi dal primo agente della tab.
    pub(super) fn prompt_destination_bar(&self, remembered: Option<PaneId>) -> DestinationBar {
        let focus = self.tabs[self.active].layout.focus;
        DestinationBar::open(self.prompt_destinations(), remembered, Some(focus))
    }

    /// Aggiorna una barra aperta dopo aperture, chiusure o cambi di stato dei pane.
    pub(super) fn refresh_prompt_destination(&self, bar: &mut DestinationBar) -> destination::Change {
        bar.refresh(self.prompt_destinations())
    }
}
