//! Controlli dell'hook per sessione della finestra del prompt (#161, I-26; struttura pronta
//! anche per `verify` di #160).
//!
//! All'invio di un prompt dalla finestra (singolo, multi-destinazione o quando parte dalla coda)
//! verso un pane con `session_id` nota, scrive atomicamente
//! `%LOCALAPPDATA%\spritzer\controls\<session_id>.json` con il perimetro dichiarato nel prompt
//! (`prompt_task_scope`), preservando eventuali altri campi e azzerando `scope` se il prompt
//! successivo della finestra non ne dichiara uno. Alla chiusura del pane, `/clear`, `SessionEnd`
//! o uscita da Spritzer rimuove i file dei controlli creati; nei test unitari `controls_dir` è
//! `None` di default, così `%LOCALAPPDATA%` non viene mai toccato.

use super::App;
use crate::boundary::cli::hook;
use crate::boundary::system::session_facts;
use crate::entity::layout::PaneId;
use crate::entity::prompt::glossary::is_clear_command;
use std::collections::{BTreeSet, HashMap};
use std::path::PathBuf;

/// Stato dei file di controllo scritti per gli hook delle sessioni di destinazione.
#[derive(Default)]
pub(super) struct PromptControlsState {
    /// Cartella dei controlli (`None` nei test di default per non toccare `%LOCALAPPDATA%`).
    controls_dir: Option<PathBuf>,
    /// Ultima `session_id` su cui la finestra ha scritto controlli per ciascun pane.
    sessions: HashMap<PaneId, String>,
    /// Perimetro salvato per ogni voce in coda `(pane, entry_id)`.
    queued: HashMap<(PaneId, u64), Vec<String>>,
}

impl PromptControlsState {
    pub(super) fn set_controls_dir(&mut self, dir: Option<PathBuf>) {
        self.controls_dir = dir;
    }

    /// Aggiorna il file dei controlli quando un prompt viene scritto nel pane `pane` (subito o in
    /// uscita dalla coda). Con `/clear` rimuove i controlli della sessione.
    pub(super) fn on_send_for_session(
        &mut self,
        pane: PaneId,
        session_id: Option<&str>,
        prompt_text: &str,
        scope: &[String],
    ) {
        if is_clear_command(prompt_text) {
            self.forget_pane(pane, session_id);
            return;
        }
        let sid = session_id.map(str::trim).filter(|s| !s.is_empty());
        if let Some(old) = self.sessions.get(&pane).cloned()
            && sid != Some(old.as_str())
        {
            self.sessions.remove(&pane);
            self.remove_if_unused(&old);
        }
        let Some(sid) = sid else { return };
        self.sessions.insert(pane, sid.to_string());
        if let Some(dir) = &self.controls_dir {
            let _ = hook::sync_controls_scope(dir, sid, scope);
        }
    }

    pub(super) fn queue_push(&mut self, pane: PaneId, id: u64, scope: &[String]) {
        self.queued.insert((pane, id), scope.to_vec());
    }

    pub(super) fn queue_take(&mut self, pane: PaneId, id: u64) -> Vec<String> {
        self.queued.remove(&(pane, id)).unwrap_or_default()
    }

    pub(super) fn queue_drop(&mut self, pane: PaneId, id: u64) {
        self.queued.remove(&(pane, id));
    }

    pub(super) fn queue_clear(&mut self, panes: &[PaneId]) {
        self.queued.retain(|(p, _), _| !panes.contains(p));
    }

    /// Rimuove i controlli associati al pane (chiusura pane, fine sessione, `/clear`).
    pub(super) fn forget_pane(&mut self, pane: PaneId, current_session: Option<&str>) {
        if let Some(old) = self.sessions.remove(&pane) {
            self.remove_if_unused(&old);
        }
        if let Some(cur) = current_session.map(str::trim).filter(|s| !s.is_empty()) {
            self.remove_if_unused(cur);
        }
    }

    /// Chiusura dell'app: rimuove tutti i file dei controlli ancora registrati.
    pub(super) fn clear_all(&mut self) {
        let sids: BTreeSet<String> = self.sessions.values().cloned().collect();
        self.sessions.clear();
        self.queued.clear();
        if let Some(dir) = &self.controls_dir {
            for sid in sids {
                let _ = hook::clear_controls_file(dir, &sid);
            }
        }
    }

    fn remove_if_unused(&self, session_id: &str) {
        if let Some(dir) = &self.controls_dir
            && !self.sessions.values().any(|s| s == session_id)
        {
            let _ = hook::clear_controls_file(dir, session_id);
        }
    }
}

fn pane_session_id(pane: PaneId) -> Option<String> {
    let from_identity = session_facts::identity(u64::from(pane.0)).session;
    let s = from_identity.trim();
    if !s.is_empty() {
        return Some(s.to_string());
    }
    session_facts::session_id(u64::from(pane.0))
        .flatten()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

impl App {
    /// Scrive i controlli di `pane` poco prima che il prompt parta sul terminale.
    pub(super) fn prompt_controls_on_send(&mut self, pane: PaneId, prompt_text: &str, scope: &[String]) {
        let sid = pane_session_id(pane);
        self.prompt.controls.on_send_for_session(pane, sid.as_deref(), prompt_text, scope);
    }

    pub(super) fn prompt_controls_queue_push(&mut self, pane: PaneId, id: u64, scope: &[String]) {
        self.prompt.controls.queue_push(pane, id, scope);
    }

    pub(super) fn prompt_controls_queue_take(&mut self, pane: PaneId, id: u64) -> Vec<String> {
        self.prompt.controls.queue_take(pane, id)
    }

    pub(super) fn prompt_controls_queue_drop(&mut self, pane: PaneId, id: u64) {
        self.prompt.controls.queue_drop(pane, id);
    }

    pub(super) fn prompt_controls_queue_clear(&mut self, panes: &[PaneId]) {
        self.prompt.controls.queue_clear(panes);
    }

    pub(super) fn prompt_controls_forget(&mut self, pane: PaneId) {
        let sid = pane_session_id(pane);
        self.prompt.controls.forget_pane(pane, sid.as_deref());
    }

    pub(super) fn prompt_controls_shutdown(&mut self) {
        self.prompt.controls.clear_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};
    use std::path::Path;

    fn tmp_dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("spritzer-controls-glue-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn default_has_no_dir_and_touches_nothing() {
        let mut s = PromptControlsState::default();
        assert!(s.controls_dir.is_none());
        s.on_send_for_session(PaneId(1), Some("sess-no-dir"), "modifica solo src/a.rs", &["src/a.rs".into()]);
        s.clear_all();
    }

    #[test]
    fn send_writes_scope_preserves_other_fields_and_clears_when_empty() {
        let dir = tmp_dir("sync");
        let mut s = PromptControlsState::default();
        s.set_controls_dir(Some(dir.clone()));

        // Preesistente `verify` (es. #160) e `context`: vengono preservati.
        let file = hook::controls_file(&dir, "sess-1");
        std::fs::write(&file, r#"{"session_id":"sess-1","verify":"cargo test","context":"nota"}"#).unwrap();

        let scope = vec!["src/entity/sql.rs".to_string()];
        s.on_send_for_session(PaneId(1), Some("sess-1"), "modifica solo `src/entity/sql.rs`", &scope);
        let parsed = hook::PromptControls::parse(&std::fs::read_to_string(&file).unwrap()).unwrap();
        assert!(parsed.window);
        assert_eq!(parsed.pending, Some(true));
        assert_eq!(parsed.verify.as_deref(), Some("cargo test"));
        assert_eq!(parsed.scope, ["src/entity/sql.rs"]);
        assert_eq!(parsed.context.len(), 1);

        // Nuovo prompt dalla finestra senza perimetro: azzera `scope` preservando gli altri campi.
        s.on_send_for_session(PaneId(1), Some("sess-1"), "spiegami questa funzione", &[]);
        let raw: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
        assert_eq!(raw["verify"], "cargo test");
        assert_eq!(raw["context"], "nota");
        assert_eq!(raw["scope"], json!([]));

        // Invio senza `session_id` nota: non scrive nulla di nuovo.
        s.on_send_for_session(PaneId(2), None, "solo src/x.rs", &["src/x.rs".into()]);
        assert!(!hook::controls_file(&dir, "unknown").exists());

        // `/clear` inviato dalla finestra rimuove il file dei controlli.
        s.on_send_for_session(PaneId(1), Some("sess-1"), " /clear ", &[]);
        assert!(!file.exists());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn queued_prompts_keep_distinct_scopes_and_cleanup_on_close() {
        let dir = tmp_dir("queue");
        let mut s = PromptControlsState::default();
        s.set_controls_dir(Some(dir.clone()));

        let p1 = PaneId(10);
        let p2 = PaneId(11);
        s.queue_push(p1, 1, &["src/entity/".into()]);
        s.queue_push(p1, 2, &[]);
        s.queue_push(p2, 1, &["src/control/app.rs".into()]);

        // Parte la voce 1 di p1 dalla coda.
        let sc1 = s.queue_take(p1, 1);
        s.on_send_for_session(p1, Some("s-10"), "solo src/entity/", &sc1);
        let f10 = hook::controls_file(&dir, "s-10");
        assert_eq!(
            hook::PromptControls::parse(&std::fs::read_to_string(&f10).unwrap()).unwrap().scope,
            ["src/entity/"]
        );

        // Parte la voce 2 di p1 (senza perimetro): azzera `scope`.
        let sc2 = s.queue_take(p1, 2);
        s.on_send_for_session(p1, Some("s-10"), "altro", &sc2);
        assert!(
            hook::PromptControls::parse(&std::fs::read_to_string(&f10).unwrap())
                .unwrap()
                .scope
                .is_empty()
        );

        // Rimozione di una voce dalla coda di p2.
        s.queue_drop(p2, 1);
        assert!(s.queue_take(p2, 1).is_empty());

        // Chiusura pane p1 e shutdown puliscono i file su disco.
        s.forget_pane(p1, Some("s-10"));
        assert!(!Path::new(&f10).exists());

        s.on_send_for_session(p2, Some("s-11"), "solo src/a.rs", &["src/a.rs".into()]);
        let f11 = hook::controls_file(&dir, "s-11");
        assert!(f11.exists());
        s.clear_all();
        assert!(!f11.exists());
        let _ = std::fs::remove_dir_all(dir);
    }
}
