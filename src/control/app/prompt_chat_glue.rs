//! Prompt Cleaner e conversazioni (#252): la matita sotto il campo, la conversazione fra le
//! destinazioni, l'invio al suo campo o alla sua coda e, per stime e consigli, agente, modello e
//! contesto presi dalla conversazione invece che da un terminale.
//!
//! La matita copia testo e allegati nella finestra e lascia il campo com'è: si svuota solo dopo
//! l'invio, e solo se nel frattempo non è stato cambiato ([`Origin`]).

use super::App;
use super::chat_glue::ChatPane;
use super::panes::PaneState;
use super::prompt_glue::PromptOpen;
use crate::boundary::system::{session_facts, usage};
use crate::boundary::ui::chat::usage::{has_usage, snapshot};
use crate::entity::chat::{Attachment, Conversation, Engine, EntryKind, UserMessage};
use crate::entity::i18n::tr;
use crate::entity::layout::PaneId;
use crate::entity::prompt::destination::Destination;
use crate::entity::prompt::session::SessionFacts;

/// Caratteri dell'ultima risposta tenuti per i consigli (la coda, dove stanno le domande).
const REPLY_TAIL: usize = 4_000;

/// Il campo da cui è partita la finestra con la matita.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Origin {
    pane: PaneId,
    /// Testo del campo al momento del click.
    text: String,
    /// Immagini allegate al campo: la finestra non le mostra, partono con il messaggio.
    images: Vec<Attachment>,
}

/// Parte dei dati della conversazione che cambia consigli, barra e stime: senza, ogni pezzo di
/// risposta in arrivo farebbe rifare l'analisi.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Signature {
    open: bool,
    context: Option<u64>,
    model: String,
}

#[derive(Default)]
pub(super) struct ChatPromptState {
    origin: Option<Origin>,
    seen: Option<(PaneId, Signature)>,
}

impl ChatPromptState {
    /// La finestra si chiude, si scarta la bozza o si riapre da altrove: il campo resta com'è.
    pub(super) fn forget_origin(&mut self) {
        self.origin = None;
    }
}

/// Agente del consumo di una conversazione; Antigravity non ne ha uno noto.
fn usage_agent(engine: Engine) -> Option<usage::Agent> {
    match engine {
        Engine::Claude => Some(usage::Agent::Claude),
        Engine::Codex => Some(usage::Agent::Codex),
        Engine::Copilot => Some(usage::Agent::Copilot),
        Engine::Opencode => Some(usage::Agent::OpenCode),
        Engine::Antigravity => None,
    }
}

/// I fatti della sessione che la conversazione conosce: file modificati, contesto e ultima
/// risposta conclusa.
fn facts_of(conv: &Conversation) -> SessionFacts {
    let usage = conv.usage();
    let mut facts = SessionFacts { context_tokens: usage.context_used, context_window: usage.context_window, ..SessionFacts::default() };
    for e in conv.entries() {
        match &e.kind {
            EntryKind::File(f) => facts.record_modified(f.path.clone()),
            EntryKind::Text { text, done: true, .. } => {
                facts.last_response_at = Some((e.at / 1000) as i64);
                let skip = text.chars().count().saturating_sub(REPLY_TAIL);
                facts.last_reply = Some(text.chars().skip(skip).collect());
            }
            _ => {}
        }
    }
    facts
}

/// La conversazione come destinazione; `state` è quello del pane.
fn destination_of(pane: PaneId, engine: Engine, conv: &Conversation, state: Option<String>, cwd: String) -> Destination {
    Destination {
        pane,
        agent: engine.name().to_string(),
        state,
        model: conv.model().unwrap_or_default().to_string(),
        session: conv.session().unwrap_or_default().to_string(),
        cwd,
        context_tokens: conv.usage().context_used,
    }
}

/// Voce del menu delle destinazioni: agente e titolo (una conversazione nuova ha solo l'agente).
fn menu_name(agent: &str, name: &str) -> String {
    if name == agent { name.to_string() } else { format!("{agent}: {name}") }
}

/// Il campo dopo «Incolla senza inviare»: il testo ripulito prende il posto di quello portato dalla
/// matita (se non è cambiato), altrimenti si aggiunge in fondo.
fn pasted_field(field: &str, taken: Option<&str>, text: &str) -> String {
    if field.trim().is_empty() || taken == Some(field) { text.to_string() } else { format!("{}\n\n{text}", field.trim_end()) }
}

fn is_image(a: &Attachment) -> bool {
    a.mime.starts_with("image/")
}

/// Allegati del campo di una conversazione. Il campo non ne ha ancora: li porta #248.
fn field_attachments(_chat: &ChatPane) -> Vec<Attachment> {
    Vec::new()
}

/// Svuota il campo dopo l'invio (`Ctrl+Z` lo riporta). #248 toglie qui anche gli allegati.
fn clear_field(chat: &mut ChatPane) {
    chat.view.composer.set_text("");
}

impl App {
    fn prompt_chat(&self, id: PaneId) -> Option<&ChatPane> {
        self.panes.get(&id).and_then(PaneState::chat)
    }

    /// Un posto che può ricevere il prompt: un agente in un terminale o una conversazione.
    pub(super) fn is_prompt_target(&self, id: PaneId) -> bool {
        self.is_agent_pane(id) || self.prompt_chat(id).is_some()
    }

    /// La matita sotto il campo: apre la finestra con quella conversazione come destinazione e con
    /// testo e allegati del campo, che resta com'è.
    pub(super) fn chat_prompt_cleaner(&mut self, id: PaneId) {
        let Some(chat) = self.prompt_chat(id) else { return };
        if chat.view.composer.editing().is_some() {
            return;
        }
        let text = chat.view.composer.text();
        let (images, files): (Vec<Attachment>, Vec<Attachment>) = field_attachments(chat).into_iter().partition(is_image);
        // Ripetere il click senza aver toccato il campo non deve coprire il lavoro in finestra.
        let again = self.prompt.chat.origin.as_ref().is_some_and(|o| o.pane == id && o.text == text)
            && self.explorer.prompt_snapshot().is_some();
        self.open_prompt_window(PromptOpen::Chat(id));
        if !again && let Some(snap) = self.explorer.prompt_snapshot() {
            if !text.trim().is_empty() && snap.text != text {
                // Il testo di un file collegato non si copre: quello del campo va in coda.
                if self.prompt.file.is_some() {
                    self.explorer.append_prompt_pasted(snap.console, &text);
                } else if self.explorer.edit_prompt_text(snap.console, &text) {
                    // Un passo solo: `Ctrl+Z` riporta ciò che c'era in finestra.
                    self.explorer.clear_prompt_templates(snap.console);
                }
            }
            if !files.is_empty() {
                self.prompt_attach_paths(files.iter().map(|a| a.path.clone().into()).collect());
            }
            self.prompt_analyze_now();
            if let Some(snap) = self.explorer.prompt_snapshot() {
                self.prompt_draft_track(&snap.text);
            }
        }
        self.prompt.chat.origin = Some(Origin { pane: id, text, images });
        self.prompt_sync_view_inner(true);
        self.invalidate();
        self.dock_invalidate();
    }

    /// Consegna `text` alla conversazione `dest`: con `enter` è un messaggio (in coda se l'agente
    /// lavora), altrimenti va nel campo. Vero se è partito.
    pub(super) fn prompt_chat_deliver(&mut self, dest: PaneId, text: &str, enter: bool) -> bool {
        if !enter {
            self.prompt_chat_paste(dest, text);
            return false;
        }
        let Some(busy) = self.prompt_chat(dest).map(ChatPane::turn_open) else { return false };
        let mut message = UserMessage::text(text);
        if let Some(o) = self.prompt.chat.origin.as_ref().filter(|o| o.pane == dest) {
            message.attachments = o.images.clone();
        }
        message.attachments.extend(
            self.prompt
                .attach
                .list
                .items()
                .iter()
                .filter_map(|i| i.screenshot())
                .map(|s| Attachment { path: s.path.display().to_string(), mime: "image/png".into() }),
        );
        self.chat_send(dest, message);
        if busy {
            self.status_msg = tr("prompt in coda: parte alla fine del turno").to_string();
        }
        true
    }

    /// «Incolla senza inviare» verso una conversazione.
    fn prompt_chat_paste(&mut self, dest: PaneId, text: &str) {
        let taken = self.prompt.chat.origin.as_ref().filter(|o| o.pane == dest).map(|o| o.text.clone());
        let Some(chat) = self.chat_mut(dest) else { return };
        if chat.view.composer.editing().is_some() {
            self.status_msg = tr("il campo sta modificando un messaggio in coda: salvalo o annulla, poi riprova").to_string();
            return;
        }
        let next = pasted_field(&chat.view.composer.text(), taken.as_deref(), text);
        chat.view.composer.set_text(&next);
        self.prompt.chat.forget_origin();
        self.chat_draft_later();
        self.invalidate();
    }

    /// Un invio è riuscito: il campo da cui era partita la finestra si svuota, se è ancora com'era.
    pub(super) fn prompt_chat_sent(&mut self) {
        let Some(origin) = self.prompt.chat.origin.take() else { return };
        let Some(chat) = self.chat_mut(origin.pane) else { return };
        if chat.view.composer.editing().is_some() || chat.view.composer.text() != origin.text {
            return;
        }
        clear_field(chat);
        self.chat_draft_later();
        self.invalidate();
    }

    /// La conversazione `id` come destinazione.
    pub(super) fn prompt_chat_destination(&self, id: PaneId) -> Option<Destination> {
        let p = self.panes.get(&id)?;
        let chat = p.chat()?;
        Some(destination_of(id, chat.engine, &chat.conversation, p.state.clone(), p.cwd.clone()))
    }

    /// Nome di una destinazione nel menu.
    pub(super) fn prompt_destination_name(&self, d: &Destination) -> String {
        let name = self.pane_name(d.pane);
        if self.prompt_chat(d.pane).is_some() { menu_name(&d.agent, &name) } else { name }
    }

    /// Agente del pane di destinazione: dalla conversazione o riconosciuto nel terminale.
    pub(super) fn prompt_agent(&self, id: PaneId) -> Option<usage::Agent> {
        let p = self.panes.get(&id)?;
        match p.chat() {
            Some(chat) => usage_agent(chat.engine),
            None => usage::detect(p.app(), p.title()),
        }
    }

    /// Fatti della sessione del pane: dalla conversazione o dai transcript.
    pub(super) fn prompt_facts(&self, id: PaneId) -> Option<SessionFacts> {
        match self.prompt_chat(id) {
            Some(chat) => Some(facts_of(&chat.conversation)),
            None => session_facts::snapshot(u64::from(id.0)),
        }
    }

    /// Ora dell'ultima risposta nel pane.
    pub(super) fn prompt_last_response(&self, id: PaneId) -> Option<i64> {
        match self.prompt_chat(id) {
            Some(chat) => facts_of(&chat.conversation).last_response_at,
            None => session_facts::last_response_at(u64::from(id.0)),
        }
    }

    /// Consumo della conversazione `id` per la stima del costo: `None` se è un terminale,
    /// `Some(None)` se l'agente non ha ancora detto nulla.
    pub(super) fn prompt_chat_usage(&self, id: PaneId) -> Option<Option<(usage::Agent, usage::Snapshot)>> {
        let chat = self.prompt_chat(id)?;
        let agent = usage_agent(chat.engine).filter(|_| has_usage(&chat.conversation));
        Some(agent.map(|a| (a, snapshot(&chat.conversation))))
    }

    /// La conversazione `id` è cambiata: se è la destinazione della finestra aperta e sono cambiati
    /// turno, contesto o modello, si rifanno consigli, barra e stime.
    pub(super) fn prompt_chat_changed(&mut self, id: PaneId) {
        if self.prompt.destination != Some(id) {
            return;
        }
        let Some(chat) = self.prompt_chat(id) else { return };
        let c = &chat.conversation;
        let now = Signature { open: chat.turn_open(), context: c.usage().context_used, model: c.model().unwrap_or_default().to_string() };
        let seen = Some((id, now));
        // La finestra si guarda dopo: la sua istantanea copia tutto il testo.
        if self.prompt.chat.seen == seen || self.explorer.prompt_snapshot().is_none() {
            return;
        }
        self.prompt.chat.seen = seen;
        self.prompt_session_changed();
        self.prompt_sync_view_inner(true);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::chat::{ChatEvent, TurnEnd, Usage};

    #[test]
    fn i_fatti_vengono_dalla_conversazione() {
        let mut c = Conversation::default();
        assert_eq!(facts_of(&c), SessionFacts::default());
        c.send(UserMessage::text("ciao"), 1_000);
        c.apply(ChatEvent::Text { item: "t".into(), text: "Quale file?".into() }, 5_000);
        assert_eq!(facts_of(&c).last_reply, None, "la risposta in arrivo non conta");
        c.apply(ChatEvent::TurnEnded { end: TurnEnd::Completed }, 6_000);
        c.apply(ChatEvent::Usage { usage: Usage { context_used: Some(150_000), context_window: Some(200_000), ..Usage::default() } }, 7_000);
        let f = facts_of(&c);
        assert_eq!((f.context_tokens, f.context_window, f.last_response_at), (Some(150_000), Some(200_000), Some(5)));
        assert_eq!(f.last_reply.as_deref(), Some("Quale file?"));
    }

    #[test]
    fn destinazione_con_agente_stato_e_contesto() {
        let mut c = Conversation::default();
        c.set_model("opus", 1);
        let d = destination_of(PaneId(3), Engine::Claude, &c, Some("working".into()), "C:\\p".into());
        assert_eq!((d.agent.as_str(), d.model.as_str(), d.session.as_str(), d.context_tokens), ("Claude Code", "opus", "", None));
        assert_eq!(d.state_label(), Some("al lavoro"));
    }

    #[test]
    fn nel_menu_agente_e_titolo() {
        assert_eq!(menu_name("Claude Code", "Carrello"), "Claude Code: Carrello");
        assert_eq!(menu_name("Codex", "Codex"), "Codex");
    }

    #[test]
    fn incolla_senza_inviare_non_perde_il_testo_del_campo() {
        assert_eq!(pasted_field("", None, "pulito"), "pulito");
        assert_eq!(pasted_field("bozza", Some("bozza"), "pulito"), "pulito");
        assert_eq!(pasted_field("bozza e altro", Some("bozza"), "pulito"), "bozza e altro\n\npulito");
        assert_eq!(pasted_field("mio\n", None, "pulito"), "mio\n\npulito");
    }

    #[test]
    fn solo_le_immagini_partono_senza_passare_dalla_finestra() {
        let a = |mime: &str| Attachment { path: "x".into(), mime: mime.into() };
        assert!(is_image(&a("image/png")) && !is_image(&a("text/plain")));
        assert_eq!(usage_agent(Engine::Antigravity), None);
        assert_eq!(usage_agent(Engine::Opencode), Some(usage::Agent::OpenCode));
    }
}
