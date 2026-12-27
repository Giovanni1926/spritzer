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
use crate::boundary::platform::gfx;
use crate::boundary::system::{session_facts, usage};
use crate::boundary::ui::chat::usage::{has_usage, snapshot};
use crate::entity::chat::commands::{accepts_images, image_mime, terminal_command};
use crate::entity::chat::{Attachment, Conversation, Engine, EntryKind, UserMessage};
use crate::entity::i18n::{fill, tr};
use crate::entity::layout::PaneId;
use crate::entity::prompt::attachments::Screenshot;
use crate::entity::prompt::destination::Destination;
use crate::entity::prompt::session::SessionFacts;
use std::path::PathBuf;

/// Caratteri dell'ultima risposta tenuti per i consigli (la coda, dove stanno le domande).
const REPLY_TAIL: usize = 4_000;

/// Il campo da cui è partita la finestra con la matita.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Origin {
    pane: PaneId,
    /// Testo del campo al momento del click.
    text: String,
    /// Immagini allegate al campo al momento del click.
    attached: Vec<Attachment>,
    /// Quelle che la finestra non ha potuto mostrare: partono comunque con il messaggio.
    hidden: Vec<Attachment>,
}

impl Origin {
    /// Il campo è ancora com'era quando la matita lo ha letto.
    fn matches(&self, pane: PaneId, text: &str, attached: &[Attachment]) -> bool {
        self.pane == pane && self.text == text && self.attached == attached
    }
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

/// Allegati del campo di una conversazione (solo immagini: gli altri file sono menzioni nel testo).
fn field_attachments(chat: &ChatPane) -> Vec<Attachment> {
    chat.view.composer.attached.list()
}

/// Svuota il campo dopo l'invio: testo (`Ctrl+Z` lo riporta) e allegati.
fn clear_field(chat: &mut ChatPane) {
    chat.view.composer.set_text("");
    chat.view.composer.attached.take();
}

/// Allegato di un messaggio per l'immagine salvata in `path`.
fn image(path: String) -> Attachment {
    let mime = image_mime(&path).unwrap_or("image/png").to_string();
    Attachment { path, mime }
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
        let attached = field_attachments(chat);
        // Ripetere il click senza aver toccato il campo non deve coprire il lavoro in finestra.
        let again = self.prompt.chat.origin.clone().filter(|o| o.matches(id, &text, &attached) && self.explorer.prompt_snapshot().is_some());
        self.open_prompt_window(PromptOpen::Chat(id));
        let mut hidden = again.as_ref().map(|o| o.hidden.clone()).unwrap_or_default();
        if again.is_none() && let Some(snap) = self.explorer.prompt_snapshot() {
            if !text.trim().is_empty() && snap.text != text {
                // Il testo di un file collegato non si copre: quello del campo va in coda.
                if self.prompt.file.is_some() {
                    self.explorer.append_prompt_pasted(snap.console, &text);
                } else if self.explorer.edit_prompt_text(snap.console, &text) {
                    // Un passo solo: `Ctrl+Z` riporta ciò che c'era in finestra.
                    self.explorer.clear_prompt_templates(snap.console);
                }
            }
            hidden = self.prompt_chat_carry(&attached);
            self.prompt_analyze_now();
            if let Some(snap) = self.explorer.prompt_snapshot() {
                self.prompt_draft_track(&snap.text);
            }
        }
        self.prompt.chat.origin = Some(Origin { pane: id, text, attached, hidden });
        self.prompt_sync_view_inner(true);
        self.invalidate();
        self.dock_invalidate();
    }

    /// Mette le immagini del campo fra gli allegati della finestra, con la miniatura. Restituisce
    /// quelle che non ci sono entrate (illeggibili, troppo grandi, oltre il limite).
    fn prompt_chat_carry(&mut self, attached: &[Attachment]) -> Vec<Attachment> {
        let max = self.config.effective_prompt_max_attachments();
        self.prompt.attach.list.set_limit(max);
        let mut left = Vec::new();
        for a in attached {
            if self.prompt.attach.list.items().iter().any(|i| i.path == a.path) {
                continue;
            }
            let shot = std::fs::read(&a.path).ok().and_then(|bytes| {
                let raster = gfx::decode_image(&bytes).ok()?;
                Screenshot::new(PathBuf::from(&a.path), &raster, bytes.len()).ok()
            });
            if shot.is_none_or(|s| self.prompt.attach.add_screenshot(s).is_err()) {
                left.push(a.clone());
            }
        }
        self.prompt_attach_sync();
        left
    }

    /// Consegna `text` alla conversazione `dest`: con `enter` è un messaggio (in coda se l'agente
    /// lavora), altrimenti va nel campo. Vero se è partito.
    pub(super) fn prompt_chat_deliver(&mut self, dest: PaneId, text: &str, enter: bool) -> bool {
        if !enter {
            self.prompt_chat_paste(dest, text);
            return false;
        }
        // Senza fiducia il prompt resta nella finestra e la conversazione fa la domanda (#253).
        if !self.chat_may_send(dest) {
            return false;
        }
        self.chat_apply_pending(dest);
        let Some(chat) = self.prompt_chat(dest) else { return false };
        let (busy, conv) = (chat.turn_open(), &chat.conversation);
        // Gli stessi blocchi del campo: comandi da terminale e modelli che non leggono immagini.
        if let Some(name) = terminal_command(text, conv.slash_commands()) {
            self.status_msg = fill("«/{}» si usa nel terminale: apri l'agente in un terminale e scrivilo lì", &[name]);
            return false;
        }
        let no_images = accepts_images(conv.options(), conv.model()) == Some(false);
        let mut message = UserMessage::text(text);
        if let Some(o) = self.prompt.chat.origin.as_ref().filter(|o| o.pane == dest) {
            message.attachments = o.hidden.clone();
        }
        message.attachments.extend(
            self.prompt.attach.list.items().iter().filter_map(|i| i.screenshot()).map(|s| image(s.path.display().to_string())),
        );
        if no_images && !message.attachments.is_empty() {
            self.status_msg = tr("Il modello non accetta immagini: toglile o cambia modello").to_string();
            return false;
        }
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
        // Una scheda aperta non deve prendere come risposta il prossimo tasto.
        chat.view.cards.hold();
        self.prompt.chat.forget_origin();
        self.chat_draft_later();
        self.invalidate();
    }

    /// Un invio è riuscito: il campo da cui era partita la finestra si svuota, se è ancora com'era.
    pub(super) fn prompt_chat_sent(&mut self) {
        let Some(origin) = self.prompt.chat.origin.take() else { return };
        let Some(chat) = self.chat_mut(origin.pane) else { return };
        let composer = &chat.view.composer;
        if composer.editing().is_some() || !origin.matches(origin.pane, &composer.text(), &field_attachments(chat)) {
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
    fn il_campo_si_svuota_solo_se_testo_e_allegati_sono_quelli() {
        let shot = image("C:\\p\\a.jpg".into());
        assert_eq!(shot.mime, "image/jpeg");
        let o = Origin { pane: PaneId(1), text: "ciao".into(), attached: vec![shot.clone()], hidden: Vec::new() };
        assert!(o.matches(PaneId(1), "ciao", std::slice::from_ref(&shot)));
        assert!(!o.matches(PaneId(2), "ciao", std::slice::from_ref(&shot)));
        assert!(!o.matches(PaneId(1), "ciao!", std::slice::from_ref(&shot)));
        assert!(!o.matches(PaneId(1), "ciao", &[]));
        assert!(!o.matches(PaneId(1), "ciao", &[shot, image("b.png".into())]));
    }

    #[test]
    fn agente_del_consumo() {
        assert_eq!(usage_agent(Engine::Antigravity), None);
        assert_eq!(usage_agent(Engine::Opencode), Some(usage::Agent::OpenCode));
    }
}
