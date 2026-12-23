//! Finestra del prompt: controlli puri per l'invio sicuro a un agente (I-06).
//!
//! Prima di mandare un prompt a un pane, la destinazione deve essere un agente con il
//! bracketed paste attivo, lo schermo non deve mostrare un dialogo e l'agente non deve essere
//! al lavoro (in quel caso il messaggio entra nella coda del pane, `queue.rs`). Qui ci
//! sono soltanto la decisione e i testi: lo stato del pane lo raccolgono le parti dell'app.

use crate::entity::i18n::{fill_lang, Lang};

/// Etichette dei pulsanti della finestra (testi del dizionario, vedi `i18n.rs`).
pub const SEND_TO_LABEL: &str = "Invia a {} ▾";
pub const PASTE_WITHOUT_SEND_LABEL: &str = "Incolla senza inviare";
pub const COPY_LABEL: &str = "Copia";

/// Stato del pane di destinazione, come lo vede il controllo prima dell'invio.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Target {
    /// Il pane esegue ancora un agente (non è tornato alla shell).
    pub agent: bool,
    /// Il terminale di destinazione ha il bracketed paste attivo.
    pub bracketed_paste: bool,
    /// Sullo schermo c'è un dialogo (permesso, `AskUserQuestion`, approvazione del piano).
    pub dialog: bool,
    /// L'agente sta lavorando (OSC 7501 o `spritzer hook`).
    pub working: bool,
}

/// Perché l'invio non parte.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// L'agente è uscito e il pane è tornato alla shell (o non è mai stato un agente).
    NotAgent,
    /// L'agente non ha attivato il bracketed paste: un testo su più righe non può partire
    /// come un solo messaggio.
    NoBracketedPaste,
    /// Sullo schermo c'è un dialogo: si riprova quando si chiude.
    DialogOpen,
}

/// Esito del controllo d'invio.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SendCheck {
    /// Parte subito.
    Ready,
    /// L'agente è al lavoro: il messaggio va nella coda del pane e parte alla fine del turno (#180).
    ConfirmQueued,
    /// Non parte; la finestra spiega il motivo.
    Refused(Refusal),
}

/// Decide se e come mandare il prompt a `target`.
pub fn check_send(target: Target) -> SendCheck {
    if !target.agent {
        return SendCheck::Refused(Refusal::NotAgent);
    }
    if !target.bracketed_paste {
        return SendCheck::Refused(Refusal::NoBracketedPaste);
    }
    if target.dialog {
        return SendCheck::Refused(Refusal::DialogOpen);
    }
    if target.working {
        return SendCheck::ConfirmQueued;
    }
    SendCheck::Ready
}

impl SendCheck {
    /// Testo da mostrare nella finestra per questo esito (`None` se parte senza avvisi).
    pub fn notice(self, lang: Lang, agent: &str) -> Option<String> {
        let it = match self {
            SendCheck::Ready => return None,
            SendCheck::ConfirmQueued => {
                "«{}» sta lavorando: il messaggio finirà in coda e partirà dopo la conferma."
            }
            SendCheck::Refused(Refusal::NotAgent) => {
                "«{}» non è più in esecuzione: il pane è tornato alla shell. Scegli un altro agente."
            }
            SendCheck::Refused(Refusal::NoBracketedPaste) => {
                "«{}» non ha il bracketed paste attivo: il messaggio non è partito."
            }
            SendCheck::Refused(Refusal::DialogOpen) => {
                "«{}» mostra un dialogo (permesso, domanda o approvazione del piano): rispondi e riprova."
            }
        };
        // `fill_lang` traduce il testo italiano; i segnaposto `{}` restano nell'inglese.
        Some(fill_lang(lang, it, &[agent]))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn target(agent: bool, bracketed_paste: bool, dialog: bool, working: bool) -> Target {
        Target { agent, bracketed_paste, dialog, working }
    }

    #[test]
    fn sends_immediately_to_a_ready_agent() {
        assert_eq!(check_send(target(true, true, false, false)), SendCheck::Ready);
        assert_eq!(SendCheck::Ready.notice(Lang::It, "Claude Code"), None);
        assert_eq!(SendCheck::Ready.notice(Lang::En, "Claude Code"), None);
    }

    #[test]
    fn exits_and_shells_are_refused() {
        // Agente uscito, pane tornato alla shell.
        let out = check_send(target(false, true, false, false));
        assert_eq!(out, SendCheck::Refused(Refusal::NotAgent));
        // Una shell non è mai una destinazione, anche con bracketed paste.
        assert_eq!(check_send(target(false, false, false, false)), SendCheck::Refused(Refusal::NotAgent));
        let msg = out.notice(Lang::It, "Claude Code").unwrap();
        assert!(msg.contains("Claude Code") && msg.contains("shell"));
        let msg_en = out.notice(Lang::En, "Claude Code").unwrap();
        assert!(msg_en.contains("Claude Code") && msg_en.contains("shell"));
    }

    #[test]
    fn browsed_paste_must_be_active() {
        let out = check_send(target(true, false, false, false));
        assert_eq!(out, SendCheck::Refused(Refusal::NoBracketedPaste));
        let msg = out.notice(Lang::It, "Codex").unwrap();
        assert!(msg.contains("Codex") && msg.contains("bracketed paste"));
        let msg_en = out.notice(Lang::En, "Codex").unwrap();
        assert!(msg_en.contains("Codex") && msg_en.contains("bracketed paste"));
    }

    #[test]
    fn open_dialog_blocks_sending() {
        let out = check_send(target(true, true, true, false));
        assert_eq!(out, SendCheck::Refused(Refusal::DialogOpen));
        // Anche se l'agente risulta al lavoro, il dialogo ha la precedenza.
        assert_eq!(check_send(target(true, true, true, true)), SendCheck::Refused(Refusal::DialogOpen));
        let msg = out.notice(Lang::It, "Claude Code").unwrap();
        assert!(msg.contains("dialogo"));
        let msg_en = out.notice(Lang::En, "Claude Code").unwrap();
        assert!(msg_en.contains("dialog"));
    }

    #[test]
    fn working_agent_warns_about_the_queue() {
        let out = check_send(target(true, true, false, true));
        assert_eq!(out, SendCheck::ConfirmQueued);
        let msg = out.notice(Lang::It, "Claude Code").unwrap();
        assert!(msg.contains("coda"));
        let msg_en = out.notice(Lang::En, "Claude Code").unwrap();
        assert!(msg_en.contains("queued"));
    }

    #[test]
    fn labels_are_translated() {
        use crate::entity::i18n::{fill_lang, t};
        assert_eq!(fill_lang(Lang::It, SEND_TO_LABEL, &["Claude Code"]), "Invia a Claude Code ▾");
        assert_eq!(fill_lang(Lang::En, SEND_TO_LABEL, &["Claude Code"]), "Send to Claude Code ▾");
        assert_eq!(t(Lang::It, PASTE_WITHOUT_SEND_LABEL), "Incolla senza inviare");
        assert_eq!(t(Lang::En, PASTE_WITHOUT_SEND_LABEL), "Paste without sending");
        assert_eq!(t(Lang::En, COPY_LABEL), "Copy");
    }
}
