//! Controlli dell'hook per sessione della finestra del prompt (#161, I-26; #160, I-25).
//!
//! All'invio di un prompt dalla finestra (singolo, multi-destinazione o quando parte dalla coda)
//! verso un pane con `session_id` nota, scrive atomicamente
//! `%LOCALAPPDATA%\spritzer\controls\<session_id>.json` con il perimetro dichiarato nel prompt
//! (`prompt_task_scope`) e il comando di verifica estratto dal prompt (`verify`), preservando
//! eventuali altri campi e azzerando `scope` o `verify` se il prompt successivo della finestra
//! non li dichiara. Alla chiusura del pane, `/clear`, `SessionEnd` o uscita da Spritzer rimuove
//! i file dei controlli creati; nei test unitari `controls_dir` è `None` di default, così
//! `%LOCALAPPDATA%` non viene mai toccato.

use super::App;
use crate::boundary::cli::hook;
use crate::boundary::system::session_facts;
use crate::entity::layout::PaneId;
use crate::entity::prompt::glossary::is_clear_command;
use crate::entity::prompt::verify;
use std::collections::{BTreeSet, HashMap};
use std::path::PathBuf;

/// Controlli di una voce in coda: perimetro e verifica come dichiarati al momento dell'invio.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct QueuedControls {
    pub scope: Vec<String>,
    pub verify: Option<String>,
}

/// Stato dei file di controllo scritti per gli hook delle sessioni di destinazione.
#[derive(Default)]
pub(super) struct PromptControlsState {
    /// Cartella dei controlli (`None` nei test di default per non toccare `%LOCALAPPDATA%`).
    controls_dir: Option<PathBuf>,
    /// Ultima `session_id` su cui la finestra ha scritto controlli per ciascun pane.
    sessions: HashMap<PaneId, String>,
    /// Controlli salvati per ogni voce in coda `(pane, entry_id)`.
    queued: HashMap<(PaneId, u64), QueuedControls>,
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
        verify: Option<&str>,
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
            let _ = hook::sync_controls(dir, sid, scope, verify);
        }
    }

    pub(super) fn queue_push(&mut self, pane: PaneId, id: u64, scope: &[String], verify: Option<&str>) {
        self.queued.insert(
            (pane, id),
            QueuedControls {
                scope: scope.to_vec(),
                verify: verify.map(str::to_string),
            },
        );
    }

    pub(super) fn queue_take(&mut self, pane: PaneId, id: u64) -> QueuedControls {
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

/// Comando di verifica dichiarato nel prompt della finestra, da registrare per l'hook `Stop`.
pub(super) fn declared_verification(prompt_text: &str) -> Option<String> {
    verify::declared_verification(prompt_text)
}

impl App {
    /// Scrive i controlli di `pane` poco prima che il prompt parta sul terminale.
    pub(super) fn prompt_controls_on_send(
        &mut self,
        pane: PaneId,
        prompt_text: &str,
        scope: &[String],
        verify: Option<&str>,
    ) {
        let sid = pane_session_id(pane);
        self.prompt.controls.on_send_for_session(pane, sid.as_deref(), prompt_text, scope, verify);
    }

    pub(super) fn prompt_controls_queue_push(&mut self, pane: PaneId, id: u64, scope: &[String], verify: Option<&str>) {
        self.prompt.controls.queue_push(pane, id, scope, verify);
    }

    pub(super) fn prompt_controls_queue_take(&mut self, pane: PaneId, id: u64) -> QueuedControls {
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
        s.on_send_for_session(
            PaneId(1),
            Some("sess-no-dir"),
            "modifica solo src/a.rs",
            &["src/a.rs".into()],
            Some("cargo test"),
        );
        s.clear_all();
    }

    #[test]
    fn send_writes_scope_and_verify_preserves_context_and_clears_when_empty() {
        let dir = tmp_dir("sync");
        let mut s = PromptControlsState::default();
        s.set_controls_dir(Some(dir.clone()));

        // Preesistente `context`: viene preservato; `verify` vecchio viene sostituito.
        let file = hook::controls_file(&dir, "sess-1");
        std::fs::write(&file, r#"{"session_id":"sess-1","verify":"cargo check","context":"nota"}"#).unwrap();

        let scope = vec!["src/entity/sql.rs".to_string()];
        s.on_send_for_session(
            PaneId(1),
            Some("sess-1"),
            "modifica solo `src/entity/sql.rs` e correggi finché `cargo test sql::` passa",
            &scope,
            Some("cargo test sql::"),
        );
        let parsed = hook::PromptControls::parse(&std::fs::read_to_string(&file).unwrap()).unwrap();
        assert!(parsed.window);
        assert_eq!(parsed.pending, Some(true));
        assert_eq!(parsed.verify.as_deref(), Some("cargo test sql::"));
        assert_eq!(parsed.scope, ["src/entity/sql.rs"]);
        assert_eq!(parsed.context.len(), 1);

        // Nuovo prompt dalla finestra senza perimetro né verifica: azzera entrambi, preservando
        // gli altri campi.
        s.on_send_for_session(PaneId(1), Some("sess-1"), "spiegami questa funzione", &[], None);
        let raw: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
        assert!(raw.get("verify").is_none(), "verify deve essere azzerato: {raw}");
        assert_eq!(raw["context"], "nota");
        assert_eq!(raw["scope"], json!([]));

        // Un invio successivo con verifica diversa la imposta di nuovo.
        s.on_send_for_session(PaneId(1), Some("sess-1"), "esegui `npm test`", &[], Some("npm test"));
        let parsed = hook::PromptControls::parse(&std::fs::read_to_string(&file).unwrap()).unwrap();
        assert_eq!(parsed.verify.as_deref(), Some("npm test"));

        // Invio senza `session_id` nota: non scrive nulla di nuovo.
        s.on_send_for_session(PaneId(2), None, "solo src/x.rs", &["src/x.rs".into()], Some("cargo test"));
        assert!(!hook::controls_file(&dir, "unknown").exists());

        // `/clear` inviato dalla finestra rimuove il file dei controlli.
        s.on_send_for_session(PaneId(1), Some("sess-1"), " /clear ", &[], None);
        assert!(!file.exists());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn queued_prompts_keep_distinct_controls_and_cleanup_on_close() {
        let dir = tmp_dir("queue");
        let mut s = PromptControlsState::default();
        s.set_controls_dir(Some(dir.clone()));

        let p1 = PaneId(10);
        let p2 = PaneId(11);
        s.queue_push(p1, 1, &["src/entity/".into()], Some("cargo test"));
        s.queue_push(p1, 2, &[], None);
        s.queue_push(p2, 1, &["src/control/app.rs".into()], Some("cargo check"));

        // Parte la voce 1 di p1 dalla coda.
        let c1 = s.queue_take(p1, 1);
        s.on_send_for_session(p1, Some("s-10"), "solo src/entity/", &c1.scope, c1.verify.as_deref());
        let f10 = hook::controls_file(&dir, "s-10");
        let parsed = hook::PromptControls::parse(&std::fs::read_to_string(&f10).unwrap()).unwrap();
        assert_eq!(parsed.scope, ["src/entity/"]);
        assert_eq!(parsed.verify.as_deref(), Some("cargo test"));

        // Parte la voce 2 di p1 (senza perimetro né verifica): azzera entrambi.
        let c2 = s.queue_take(p1, 2);
        s.on_send_for_session(p1, Some("s-10"), "altro", &c2.scope, c2.verify.as_deref());
        let parsed = hook::PromptControls::parse(&std::fs::read_to_string(&f10).unwrap()).unwrap();
        assert!(parsed.scope.is_empty());
        assert!(parsed.verify.is_none());

        // La voce in coda conserva la propria verifica anche se nel frattempo il prompt cambia.
        let c2b = s.queue_take(p2, 1);
        assert_eq!(c2b.verify.as_deref(), Some("cargo check"));
        s.forget_pane(p2, Some("s-11"));
        s.on_send_for_session(p2, Some("s-11"), "solo src/a.rs", &["src/a.rs".into()], None);
        let f11 = hook::controls_file(&dir, "s-11");
        let parsed = hook::PromptControls::parse(&std::fs::read_to_string(&f11).unwrap()).unwrap();
        assert_eq!(parsed.scope, ["src/a.rs"]);
        assert!(parsed.verify.is_none());

        // Rimozione di una voce dalla coda di p2 e chiusura pane p1.
        s.queue_push(p2, 2, &[], Some("cargo test"));
        s.queue_drop(p2, 2);
        assert!(s.queue_take(p2, 2).scope.is_empty());
        s.forget_pane(p1, Some("s-10"));
        assert!(!Path::new(&f10).exists());

        s.clear_all();
        assert!(!f11.exists());
        let _ = std::fs::remove_dir_all(dir);
    }
}
