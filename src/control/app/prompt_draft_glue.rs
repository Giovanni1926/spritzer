//! Finestra del prompt: bozza del «Prima» salvata da sola per workspace e destinazione (#177).
//! Modello in `entity/prompt/draft.rs`, file in `boundary/system/prompt_drafts.rs`.

use super::App;
use super::prompt_file_glue::RECOVERY_PREFIX;
use crate::boundary::platform::window::PromptColors;
use crate::boundary::system::prompt_drafts;
use crate::entity::i18n::{fill, tr};
use crate::entity::prompt::draft::{DEBOUNCE, Destination};
use crate::entity::prompt::file_sync::recovery_copy;

/// Timer della scrittura della bozza dopo una pausa.
pub(super) const DRAFT_TIMER: usize = 0x5055;

/// Modifica non ancora su disco. Porta con sé testo e chiave: vale anche se nel frattempo la
/// finestra si chiude o cambia il workspace.
struct Pending {
    root: String,
    dest: Destination,
    text: String,
}

#[derive(Default)]
pub(super) struct DraftState {
    root: String,
    /// Ultimo testo visto (salvato, ripreso o in attesa di scrittura).
    seen: String,
    pending: Option<Pending>,
}

impl App {
    /// Chiave della bozza: cartella del workspace e pane di destinazione (0 = nessuno).
    fn prompt_draft_key(&self) -> (String, Destination) {
        // Con un file collegato (#176) la bozza è la copia di recupero di quel file.
        if let Some(path) = self.prompt_file_path() {
            return (super::prompt_file_glue::recovery_key(path), 0);
        }
        let root = self.tabs.get(self.active).map(|t| t.cwd.clone()).unwrap_or_default();
        (root, self.prompt.destination.map_or(0, |d| d.0))
    }

    /// Dopo ogni evento, con il testo della finestra: una modifica arma la scrittura.
    pub(super) fn prompt_draft_track(&mut self, text: &str) {
        let (root, dest) = self.prompt_draft_key();
        if self.prompt.draft.root != root {
            // Finestra di un altro workspace: il suo testo non è una modifica.
            self.prompt_draft_flush();
            self.prompt.draft.root = root;
            self.prompt.draft.seen = text.to_string();
            return;
        }
        if self.prompt.draft.seen == text {
            return;
        }
        self.prompt.draft.seen = text.to_string();
        self.prompt.draft.pending = Some(Pending { root, dest, text: text.to_string() });
        self.win.set_timer(DRAFT_TIMER, DEBOUNCE.as_millis() as u32);
    }

    /// Scrive subito la modifica in attesa (pausa finita, finestra chiusa, uscita dall'app).
    pub(super) fn prompt_draft_flush(&mut self) {
        let Some(p) = self.prompt.draft.pending.take() else { return };
        self.win.kill_timer(DRAFT_TIMER);
        // Sul disco i segreti noti vanno con il loro nome al posto del valore. La copia di recupero
        // di un file (#176) invece non si scrive: ripresa, porterebbe l'etichetta nel file.
        let text = if p.text.trim().is_empty() {
            String::new()
        } else if p.root.starts_with(RECOVERY_PREFIX) {
            // Testo vuoto: la copia precedente si cancella.
            recovery_copy(&p.text, &self.prompt_known_secrets()).unwrap_or_default().to_string()
        } else {
            self.prompt_known_secrets().obscure(&p.text).text
        };
        if let Err(e) = prompt_drafts::save_draft(&p.root, p.dest, &text) {
            self.status_msg = fill("bozza del prompt non salvata: {}", &[&e.to_string()]);
            self.invalidate();
        }
    }

    /// Bozza da riproporre aprendo la finestra vuota sulla destinazione corrente.
    pub(super) fn prompt_draft_restore(&mut self) -> Option<String> {
        self.prompt_draft_flush();
        let (root, dest) = self.prompt_draft_key();
        let text = prompt_drafts::load_draft(&root, dest)?;
        self.prompt.draft.root = root;
        self.prompt.draft.seen = text.clone();
        Some(text)
    }

    /// La destinazione è appena cambiata da `old`: il testo in finestra la segue, e con lui la
    /// bozza.
    pub(super) fn prompt_draft_move(&mut self, old: Destination, text: &str) {
        let (root, dest) = self.prompt_draft_key();
        if dest == old || text.trim().is_empty() {
            return;
        }
        self.prompt.draft.pending = Some(Pending { root: root.clone(), dest, text: text.to_string() });
        self.prompt_draft_flush();
        let _ = prompt_drafts::delete_draft(&root, old);
    }

    /// Prompt inviato: la bozza non serve più. Il testo resta in finestra e torna bozza solo se
    /// viene modificato.
    pub(super) fn prompt_draft_sent(&mut self, text: &str) {
        self.prompt.draft.pending = None;
        self.win.kill_timer(DRAFT_TIMER);
        self.prompt.draft.seen = text.to_string();
        let (root, dest) = self.prompt_draft_key();
        let _ = prompt_drafts::delete_draft(&root, dest);
    }

    /// «Scarta bozza»: dopo conferma svuota il «Prima» (si riprende con Ctrl+Z).
    pub(super) fn prompt_draft_discard(&mut self) {
        let Some(snap) = self.explorer.prompt_snapshot() else { return };
        let t = self.theme;
        let colors = PromptColors { bg: t.mantle, fg: t.fg, muted: t.muted, field: t.surface, accent: t.accent, warn: t.warn, err: t.err };
        let text = tr("Il testo «Prima» si svuota e la bozza salvata si cancella. Ctrl+Z nella finestra lo riprende.");
        if !self.win.confirm(tr("Scartare la bozza?"), text, tr("Scarta"), colors) {
            return;
        }
        if self.explorer.edit_prompt_text(snap.console, "") {
            self.explorer.clear_prompt_templates(snap.console);
            self.prompt.attach.clear();
            self.prompt_draft_sent("");
            self.prompt_analyze_now();
        }
    }
}
