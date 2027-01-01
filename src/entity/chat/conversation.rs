//! Stato di una conversazione: ciò che la vista disegna e le regole su coda, permessi e turni.

use super::delegation::DelegateCard;
use super::*;

/// Uscita tenuta per ogni passo, in byte: oltre si butta l'inizio.
const MAX_OUTPUT: usize = 256 * 1024;
/// Lunghezza massima del titolo ricavato dal primo messaggio, in caratteri.
const TITLE_LEN: usize = 60;

/// Blocco del registro, in ordine di arrivo.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    /// Quando è comparso (millisecondi Unix).
    pub at: u64,
    /// Cresce a ogni modifica: con la posizione nell'elenco (che non cambia) è la chiave per
    /// riusare un blocco già impaginato.
    pub rev: u32,
    pub kind: EntryKind,
}

#[derive(Clone, Debug, PartialEq)]
pub enum EntryKind {
    User(UserMessage),
    /// Risposta in Markdown.
    Text { item: String, text: String, done: bool },
    /// `ended` manca finché l'agente ragiona.
    Thinking { item: String, text: String, ended: Option<u64> },
    Step(StepState),
    File(FileChange),
    /// Piano proposto; `reply` manca finché aspetta o se è stato ritirato.
    Plan { request: PlanRequest, reply: Option<Reply> },
    /// Domande a cui si è risposto o no, come sopra.
    Question { request: QuestionRequest, reply: Option<Reply> },
    Error(ChatError),
    /// Il turno si è chiuso prima della fine (interrotto o fallito).
    Stopped(TurnEnd),
    /// Scheda di una delega a un agente del progetto (#262).
    Delegate(DelegateCard),
}

#[derive(Clone, Debug, PartialEq)]
pub struct StepState {
    pub step: Step,
    pub status: StepStatus,
    pub summary: Option<String>,
    pub output: String,
    /// L'inizio dell'uscita è stato buttato.
    pub truncated: bool,
    pub exit_code: Option<i32>,
    pub ended: Option<u64>,
}

/// Richiesta che aspetta l'utente.
#[derive(Clone, Debug, PartialEq)]
pub enum Pending {
    Permission(PermissionRequest),
    Question(QuestionRequest),
    Plan(PlanRequest),
}

impl Pending {
    pub fn id(&self) -> &str {
        match self {
            Pending::Permission(r) => &r.id,
            Pending::Question(r) => &r.id,
            Pending::Plan(r) => &r.id,
        }
    }

    /// Chi chiede, se la richiesta viene da un delegato (#263).
    pub fn asker(&self) -> Option<&str> {
        match self {
            Pending::Permission(r) => r.asker.as_deref(),
            _ => None,
        }
    }

    /// La risposta è del tipo giusto per questa richiesta.
    pub fn accepts(&self, reply: &Reply) -> bool {
        match (self, reply) {
            (_, Reply::Deny { .. }) => true,
            (Pending::Permission(_), Reply::Allow | Reply::AllowAll) | (Pending::Plan(_), Reply::Approve { .. }) => true,
            (Pending::Question(q), Reply::Answers { answers }) => q.accepts(answers),
            _ => false,
        }
    }
}

/// Stato da mostrare in pane, tab e colonna Agenti.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Activity {
    /// Nessun messaggio ancora.
    New,
    Working,
    /// Aspetta una risposta dell'utente.
    Waiting,
    /// Ultimo turno finito.
    Done,
    /// Ultimo turno fermato dall'utente.
    Interrupted,
    Failed,
}

/// Effetto di un'azione o di un evento, già applicato alla conversazione.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Outcome {
    /// Tutto ciò che è successo, in ordine: sono le righe da salvare.
    pub events: Vec<Recorded>,
    /// Da mandare al motore, in ordine.
    pub commands: Vec<ChatCommand>,
}

#[derive(Clone, Copy, Debug)]
struct Turn {
    started: u64,
    /// Primo blocco del turno: gli id dei blocchi di testo valgono da qui in poi.
    first: usize,
}

#[derive(Clone, Debug, Default)]
pub struct Conversation {
    entries: Vec<Entry>,
    /// Eventi applicati finora: se è lo stesso di prima non è cambiato niente.
    changes: u64,
    pending: Vec<Pending>,
    queue: Queue,
    rules: Vec<Rule>,
    /// «Consenti tutto»: i permessi, in attesa e futuri, si consentono da soli. Non si salva e non
    /// vale per domande e piani.
    allow_all: bool,
    session: Option<String>,
    title: Option<String>,
    version: Option<String>,
    options: AgentOptions,
    commands: Vec<SlashCommand>,
    /// I comandi non sono più attesi (#248): sono arrivati, o non arriveranno prima.
    commands_settled: bool,
    model: Option<String>,
    effort: Option<String>,
    mode: PermissionMode,
    todos: Vec<Todo>,
    usage: Usage,
    status: Option<String>,
    turn: Option<Turn>,
    last_end: Option<TurnEnd>,
    /// Messaggi creati finora: numera i prossimi.
    messages: u32,
    /// L'utente ha chiesto di fermare il turno e il motore non ha ancora risposto.
    interrupting: bool,
    /// Messaggio da mandare appena il turno interrotto si chiude («Invia ora»).
    send_next: Option<String>,
    /// Messaggio in coda che l'utente sta riscrivendo: finché non ha finito non parte. Come
    /// `interrupting` è solo di questa sessione dell'app, non un evento.
    editing: Option<String>,
}

impl Conversation {
    pub fn new(mode: PermissionMode) -> Self {
        Self { mode, ..Self::default() }
    }

    /// Riapre una conversazione dai suoi eventi, senza rifare nessun comando. Il turno rimasto a
    /// metà risulta interrotto, richieste, regole «sempre» e «consenti tutto» non valgono più e la
    /// coda resta ferma. Anche una modalità che lascia fare senza chiedere va scelta di nuovo: si
    /// torna a chiedere.
    /// Restituisce anche gli eventi nuovi, da aggiungere a quelli salvati.
    pub fn restore(events: impl IntoIterator<Item = Recorded>) -> (Self, Vec<Recorded>) {
        let mut c = Self::default();
        let mut last = 0;
        for r in events {
            last = r.at;
            c.fold(r.event, r.at);
        }
        let mut added = Vec::new();
        if c.turn.is_some() {
            let end = Recorded { at: last, event: ChatEvent::TurnEnded { end: TurnEnd::Interrupted } };
            c.fold(end.event.clone(), last);
            added.push(end);
        }
        // Una delega in corso alla chiusura non riparte: la scheda torna «Interrotta».
        let active: Vec<DelegateCard> = c
            .entries
            .iter()
            .filter_map(|e| match &e.kind {
                EntryKind::Delegate(card) if card.is_active() => Some(card.clone()),
                _ => None,
            })
            .collect();
        for mut card in active {
            card.interrupt_at(last);
            let event = ChatEvent::Delegate { card };
            c.fold(event.clone(), last);
            added.push(Recorded { at: last, event });
        }
        c.stop_steps(last);
        c.pending.clear();
        c.rules.clear();
        c.allow_all = false;
        c.queue.hold_all();
        c.status = None;
        if matches!(c.mode, PermissionMode::AcceptEdits | PermissionMode::Auto) {
            c.mode = PermissionMode::Ask;
        }
        (c, added)
    }

    /// Conversazione da leggere soltanto, fatta di blocchi già pronti. `end` è `None` se il lavoro,
    /// cominciato a `started`, è ancora in corso.
    pub(super) fn reading(entries: Vec<Entry>, changes: u64, title: String, started: u64, end: Option<TurnEnd>) -> Self {
        let turn = end.is_none().then_some(Turn { started, first: 0 });
        Self { entries, changes, title: Some(title), turn, last_end: end, ..Self::default() }
    }

    // ---------- lettura ----------

    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    /// Una delega o un subagente è al lavoro: la sua scheda mostra il tempo che passa.
    pub fn has_timers(&self) -> bool {
        self.entries.iter().any(|e| match &e.kind {
            EntryKind::Delegate(c) => c.is_active(),
            EntryKind::Step(s) => s.status == StepStatus::Running && (s.step.kind == StepKind::Task || s.step.parent.is_some()),
            _ => false,
        })
    }

    /// Cresce a ogni evento applicato: con lo stesso valore i blocchi sono gli stessi.
    pub fn changes(&self) -> u64 {
        self.changes
    }

    /// Richieste in attesa, dalla più vecchia: se ne mostra una alla volta.
    pub fn pending(&self) -> &[Pending] {
        &self.pending
    }

    pub fn queue(&self) -> &[Queued] {
        self.queue.items()
    }

    /// Messaggio in coda che l'utente sta riscrivendo.
    pub fn editing(&self) -> Option<&str> {
        self.editing.as_deref()
    }

    /// Testi già mandati dall'utente, dal più vecchio, senza ripetizioni di fila e senza i
    /// compiti arrivati da altri.
    pub fn sent_texts(&self) -> Vec<&str> {
        let mut out: Vec<&str> = self
            .entries
            .iter()
            .filter_map(|e| match &e.kind {
                EntryKind::User(m) if m.from.is_none() && !m.text.trim().is_empty() => Some(m.text.as_str()),
                _ => None,
            })
            .collect();
        out.dedup();
        out
    }

    pub fn rules(&self) -> &[Rule] {
        &self.rules
    }

    /// «Consenti tutto» è attivo su questa conversazione.
    pub fn allow_all(&self) -> bool {
        self.allow_all
    }

    /// Allinea le richieste di un delegato riportate in questa conversazione (#263): toglie le
    /// precedenti con `prefix` e mette quelle `items`, senza toccare le richieste dell'agente qui.
    /// Restituisce `true` se qualcosa è cambiato.
    pub fn set_mirrored(&mut self, prefix: &str, items: Vec<Pending>) -> bool {
        let before = self.pending.clone();
        let ids: Vec<String> = items.iter().map(|p| p.id().to_string()).collect();
        let mut rest: Vec<Option<Pending>> = items.into_iter().map(Some).collect();
        for p in &mut self.pending {
            if p.id().starts_with(prefix)
                && let Some(pos) = rest.iter().position(|q| q.as_ref().is_some_and(|q| q.id() == p.id()))
                && let Some(q) = rest[pos].take()
            {
                *p = q;
            }
        }
        self.pending.retain(|p| !p.id().starts_with(prefix) || ids.iter().any(|id| id == p.id()));
        for q in rest.into_iter().flatten() {
            if !self.pending.iter().any(|p| p.id() == q.id()) {
                self.pending.push(q);
            }
        }
        let changed = self.pending != before;
        if changed {
            self.changes += 1;
        }
        changed
    }

    /// Id con cui l'agente riprende la sessione.
    pub fn session(&self) -> Option<&str> {
        self.session.as_deref()
    }

    pub fn agent_version(&self) -> Option<&str> {
        self.version.as_deref()
    }

    /// Titolo dato dall'agente, altrimenti la prima riga del primo messaggio.
    pub fn title(&self) -> Option<String> {
        if self.title.is_some() {
            return self.title.clone();
        }
        let text = self.entries.iter().find_map(|e| match &e.kind {
            EntryKind::User(m) => m.text.lines().map(str::trim).find(|l| !l.is_empty()),
            _ => None,
        })?;
        let mut title: String = text.chars().take(TITLE_LEN).collect();
        if text.chars().nth(TITLE_LEN).is_some() {
            title.truncate(title.trim_end().len());
            title.push('…');
        }
        Some(title)
    }

    pub fn options(&self) -> &AgentOptions {
        &self.options
    }

    pub fn slash_commands(&self) -> &[SlashCommand] {
        &self.commands
    }

    /// L'agente deve ancora dire che comandi ha, che è diverso dal non averne. Smette di essere
    /// atteso anche se esce, dà un errore o comincia un turno senza averli detti.
    pub fn awaiting_commands(&self) -> bool {
        !self.commands_settled
    }

    pub fn model(&self) -> Option<&str> {
        self.model.as_deref()
    }

    /// Il modello scelto col suo nome vero, quando l'agente lo dichiara (`default` → l'id).
    pub fn model_resolved(&self) -> Option<&str> {
        let chosen = self.model()?;
        let option = self.options.models.iter().find(|o| o.id == chosen);
        Some(option.and_then(|o| o.resolved.as_deref()).unwrap_or(chosen))
    }

    pub fn effort(&self) -> Option<&str> {
        self.effort.as_deref()
    }

    pub fn mode(&self) -> PermissionMode {
        self.mode
    }

    pub fn todos(&self) -> &[Todo] {
        &self.todos
    }

    pub fn usage(&self) -> &Usage {
        &self.usage
    }

    /// Avviso passeggero dell'agente.
    pub fn status(&self) -> Option<&str> {
        self.status.as_deref()
    }

    /// Inizio del turno in corso (millisecondi Unix).
    pub fn turn_started(&self) -> Option<u64> {
        self.turn.map(|t| t.started)
    }

    pub fn is_interrupting(&self) -> bool {
        self.interrupting
    }

    /// «Invia ora» ha chiesto di mandare un messaggio appena il turno si chiude: il prossimo
    /// `TurnEnded` interrotto è suo, non un gesto esplicito dell'utente. Da leggere prima di
    /// applicare l'evento, che lo consuma.
    pub fn sending_now(&self) -> bool {
        self.send_next.is_some()
    }

    /// Inizio del ragionamento in corso, se l'ultima cosa che l'agente fa è ragionare.
    pub fn thinking_since(&self) -> Option<u64> {
        match self.entries.last() {
            Some(Entry { at, kind: EntryKind::Thinking { ended: None, .. }, .. }) => Some(*at),
            _ => None,
        }
    }

    pub fn activity(&self) -> Activity {
        match (self.turn, self.last_end) {
            _ if !self.pending.is_empty() => Activity::Waiting,
            (Some(_), _) => Activity::Working,
            (None, None) => Activity::New,
            (None, Some(TurnEnd::Completed)) => Activity::Done,
            (None, Some(TurnEnd::Interrupted)) => Activity::Interrupted,
            (None, Some(TurnEnd::Failed)) => Activity::Failed,
        }
    }

    // ---------- azioni dell'utente ----------

    /// Manda un messaggio, o lo mette in coda se l'agente lavora.
    pub fn send(&mut self, mut message: UserMessage, now: u64) -> Outcome {
        let mut out = Outcome::default();
        if message.text.trim().is_empty() && message.attachments.is_empty() {
            return out;
        }
        message.id = format!("u{}", self.messages + 1);
        if self.turn.is_some() {
            self.record(ChatEvent::Queued { message }, now, &mut out);
        } else {
            self.start_turn(message, now, &mut out);
        }
        out
    }

    /// L'utente comincia a riscrivere un messaggio in coda, che resta fermo finché non finisce con
    /// [`Self::edit_queued`] o [`Self::cancel_edit`]. `false` se intanto è già partito.
    pub fn start_edit(&mut self, id: &str) -> bool {
        let found = self.queue.get(id).is_some();
        if found {
            self.editing = Some(id.to_string());
        }
        found
    }

    /// Lascia il messaggio com'era. Se intanto toccava a lui, parte.
    pub fn cancel_edit(&mut self, now: u64) -> Outcome {
        let mut out = Outcome::default();
        self.editing = None;
        self.resume(now, &mut out);
        out
    }

    /// Riscrive un messaggio in coda. Vuoto lo toglie.
    pub fn edit_queued(&mut self, id: &str, text: &str, now: u64) -> Outcome {
        let mut out = Outcome::default();
        let Some(old) = self.queue.get(id) else { return out };
        let message = UserMessage { text: text.to_string(), ..old.clone() };
        let empty = text.trim().is_empty() && message.attachments.is_empty();
        let event = if empty { ChatEvent::Unqueued { id: id.to_string() } } else { ChatEvent::Queued { message } };
        self.record(event, now, &mut out);
        self.done_editing(id, now, &mut out);
        out
    }

    pub fn remove_queued(&mut self, id: &str, now: u64) -> Outcome {
        let mut out = Outcome::default();
        if self.queue.get(id).is_some() {
            self.record(ChatEvent::Unqueued { id: id.to_string() }, now, &mut out);
            self.done_editing(id, now, &mut out);
        }
        out
    }

    fn done_editing(&mut self, id: &str, now: u64, out: &mut Outcome) {
        if self.editing.as_deref() == Some(id) {
            self.editing = None;
            self.resume(now, out);
        }
    }

    /// Ad agente fermo manda il messaggio che aspettava solo la fine della modifica.
    fn resume(&mut self, now: u64, out: &mut Outcome) {
        if self.turn.is_none()
            && let Some(message) = self.queue.next(self.editing.as_deref()).cloned()
        {
            self.start_turn(message, now, out);
        }
    }

    /// «Invia ora»: interrompe il turno, se c'è, e manda questo messaggio appena si chiude.
    pub fn send_queued_now(&mut self, id: &str, now: u64) -> Outcome {
        let Some(message) = self.queue.get(id).cloned() else { return Outcome::default() };
        if self.turn.is_some() {
            let out = self.interrupt();
            self.send_next = Some(message.id);
            return out;
        }
        let mut out = Outcome::default();
        self.start_turn(message, now, &mut out);
        out
    }

    /// Ferma il turno. Resta «al lavoro» finché il motore non conferma con `TurnEnded`.
    pub fn interrupt(&mut self) -> Outcome {
        let mut out = Outcome::default();
        self.send_next = None;
        if self.turn.is_some() && !self.interrupting {
            self.interrupting = true;
            out.commands.push(ChatCommand::Interrupt);
        }
        out
    }

    /// Risponde a una richiesta. `always` è la regola da ricordare («Consenti sempre»): vale solo
    /// con [`Reply::Allow`] e se copre la richiesta; subito dopo si consentono anche le altre in
    /// attesa che copre. [`Reply::AllowAll`] accende «Consenti tutto» su questa conversazione:
    /// consente la richiesta corrente e tutte le altre di permesso, in attesa o successive, sempre
    /// con [`Reply::Allow`] verso il motore e senza creare regole. Una risposta del tipo sbagliato
    /// o a una richiesta già chiusa non fa nulla.
    pub fn answer(&mut self, id: &str, reply: Reply, always: Option<Rule>, now: u64) -> Outcome {
        let mut out = Outcome::default();
        let Some(asked) = self.pending.iter().find(|p| p.id() == id) else { return out };
        if !asked.accepts(&reply) {
            return out;
        }
        let allow_all = reply == Reply::AllowAll;
        let reply = if allow_all { Reply::Allow } else { reply };
        let rule = always.filter(|r| !allow_all && matches!(asked, Pending::Permission(p) if reply == Reply::Allow && r.covers(p)));
        let mode = match reply {
            Reply::Approve { mode } => Some(mode),
            _ => None,
        };
        let has_rule = rule.is_some();
        self.record(ChatEvent::Answered { id: id.to_string(), reply: Some(reply.clone()), rule, auto: false }, now, &mut out);
        out.commands.push(ChatCommand::Answer { id: id.to_string(), reply });
        if mode.is_some() {
            self.record(ChatEvent::Selected { model: None, effort: None, mode }, now, &mut out);
        }
        if allow_all {
            self.allow_all = true;
        }
        if has_rule || allow_all {
            self.allow_covered(now, &mut out);
        }
        out
    }

    /// Accende «Consenti tutto» senza rispondere a una scheda (per esempio dalla chat delegante,
    /// per un permesso riportato di un delegato): i permessi in attesa e quelli successivi di
    /// questa conversazione si consentono da soli. Domande e piani restano da rispondere.
    pub fn allow_all_permissions(&mut self, now: u64) -> Outcome {
        let mut out = Outcome::default();
        if self.allow_all {
            return out;
        }
        self.allow_all = true;
        self.changes += 1;
        self.allow_covered(now, &mut out);
        out
    }

    /// «Consenti tutto» scelto fra i permessi: l'agente lavora davvero, quindi non resta a
    /// pianificare.
    pub fn choose_allow_all(&mut self, now: u64) -> Outcome {
        let mut out = if self.mode == PermissionMode::Plan { self.set_mode(PermissionMode::Ask, now) } else { Outcome::default() };
        let more = self.allow_all_permissions(now);
        out.commands.extend(more.commands);
        out.events.extend(more.events);
        out
    }

    pub fn set_model(&mut self, model: &str, now: u64) -> Outcome {
        let mut out = Outcome::default();
        self.record(ChatEvent::Selected { model: Some(model.into()), effort: None, mode: None }, now, &mut out);
        out.commands.push(ChatCommand::SetModel { model: model.into() });
        out
    }

    pub fn set_effort(&mut self, effort: &str, now: u64) -> Outcome {
        let mut out = Outcome::default();
        self.record(ChatEvent::Selected { model: None, effort: Some(effort.into()), mode: None }, now, &mut out);
        out.commands.push(ChatCommand::SetEffort { effort: effort.into() });
        out
    }

    /// Sceglie la modalità dei permessi; spegne «Consenti tutto».
    pub fn set_mode(&mut self, mode: PermissionMode, now: u64) -> Outcome {
        self.allow_all = false;
        let mut out = Outcome::default();
        self.record(ChatEvent::Selected { model: None, effort: None, mode: Some(mode) }, now, &mut out);
        out.commands.push(ChatCommand::SetMode { mode });
        out
    }

    // ---------- eventi del motore ----------

    /// Applica un evento del motore e ciò che ne segue: i permessi già consentiti con «sempre» o
    /// con «consenti tutto» si danno da soli e a turno finito parte il prossimo messaggio in coda.
    pub fn apply(&mut self, event: ChatEvent, now: u64) -> Outcome {
        let mut out = Outcome::default();
        let was_working = self.turn.is_some();
        let asks = matches!(event, ChatEvent::Permission { .. });
        self.record(event, now, &mut out);
        if asks {
            self.allow_covered(now, &mut out);
        }
        if was_working && self.turn.is_none() {
            let wanted = self.send_next.take().and_then(|id| self.queue.get(&id).cloned());
            if let Some(message) = wanted.or_else(|| self.queue.next(self.editing.as_deref()).cloned()) {
                self.start_turn(message, now, &mut out);
            }
        }
        out
    }

    fn start_turn(&mut self, message: UserMessage, now: u64, out: &mut Outcome) {
        if self.editing.as_deref() == Some(message.id.as_str()) {
            self.editing = None;
        }
        self.record(ChatEvent::User { message: message.clone() }, now, out);
        out.commands.push(ChatCommand::Send { message });
    }

    fn allow_covered(&mut self, now: u64, out: &mut Outcome) {
        // Le richieste rimandate da un delegato non si rispondono con le regole della chat
        // delegante: hanno le loro, nella conversazione del delegato (#263). «Consenti tutto» della
        // chat delegante invece le consente, ma lo smista chi tiene la delega (`chat_delegate_glue`).
        let covered = |p: &Pending| {
            matches!(p, Pending::Permission(r) if r.delegate.is_none() && (self.allow_all || self.rules.iter().any(|rule| rule.covers(r))))
        };
        let ids: Vec<String> = self.pending.iter().filter(|p| covered(p)).map(|p| p.id().to_string()).collect();
        for id in ids {
            self.record(ChatEvent::Answered { id: id.clone(), reply: Some(Reply::Allow), rule: None, auto: true }, now, out);
            out.commands.push(ChatCommand::Answer { id, reply: Reply::Allow });
        }
    }

    fn record(&mut self, event: ChatEvent, at: u64, out: &mut Outcome) {
        out.events.push(Recorded { at, event: event.clone() });
        self.fold(event, at);
    }

    // ---------- stato = somma degli eventi ----------

    /// Unico punto che cambia lo stato: la usano gli eventi dal vivo e quelli riletti.
    fn fold(&mut self, event: ChatEvent, at: u64) {
        self.changes += 1;
        self.commands_settled |= matches!(
            event,
            ChatEvent::Commands { .. } | ChatEvent::Exited { .. } | ChatEvent::Error { .. } | ChatEvent::TurnStarted | ChatEvent::User { .. }
        );
        match event {
            ChatEvent::Session { id, title, version } => {
                self.session = id.or(self.session.take());
                self.title = title.filter(|t| !t.trim().is_empty()).or(self.title.take());
                self.version = version.or(self.version.take());
            }
            ChatEvent::Options { options } => self.options = options,
            ChatEvent::Commands { commands } => self.commands = commands,
            ChatEvent::Selected { model, effort, mode } => {
                // La finestra del contesto è del modello di prima.
                if model.is_some() && self.model.is_some() && model != self.model {
                    self.usage.context_window = None;
                }
                self.model = model.or(self.model.take());
                self.effort = effort.or(self.effort.take());
                self.mode = mode.unwrap_or(self.mode);
            }
            ChatEvent::User { message } => {
                // Un turno ancora aperto resta così solo nei file di un'app chiusa di colpo. A turno
                // chiuso non c'è niente da interrompere: la coda non si deve fermare.
                if self.turn.is_some() {
                    self.end_turn(TurnEnd::Interrupted, at);
                }
                self.count_message(&message.id);
                self.queue.remove(&message.id);
                self.push(EntryKind::User(message), at);
                self.begin_turn(at);
            }
            ChatEvent::Queued { message } => {
                self.count_message(&message.id);
                self.queue.put(message);
            }
            ChatEvent::Unqueued { id } => self.queue.remove(&id),
            ChatEvent::TurnStarted => {
                if self.turn.is_none() {
                    self.begin_turn(at);
                }
            }
            ChatEvent::Text { item, text } => self.add_text(item, &text, false, false, at),
            ChatEvent::TextDone { item, text } => {
                let whole = text.is_some();
                self.add_text(item, text.as_deref().unwrap_or(""), whole, true, at);
            }
            ChatEvent::Thinking { item, text } => self.add_thinking(item, &text, false, false, at),
            ChatEvent::ThinkingDone { item, text } => {
                let whole = text.is_some();
                self.add_thinking(item, text.as_deref().unwrap_or(""), whole, true, at);
            }
            ChatEvent::Step { mut step } => match self.step_mut(&step.id) {
                Some(s) => {
                    // Chi è il subagente si può sapere dopo: un aggiornamento senza non lo cancella.
                    step.agent = step.agent.or(s.step.agent.take());
                    step.model = step.model.or(s.step.model.take());
                    s.step = step;
                }
                None => self.push(
                    EntryKind::Step(StepState {
                        step,
                        status: StepStatus::Running,
                        summary: None,
                        output: String::new(),
                        truncated: false,
                        exit_code: None,
                        ended: None,
                    }),
                    at,
                ),
            },
            ChatEvent::StepModel { id, model } => {
                if let Some(s) = self.step_mut(&id) {
                    s.step.model = Some(model);
                }
            }
            ChatEvent::StepOutput { id, text, replace } => {
                if let Some(s) = self.step_mut(&id) {
                    s.add_output(&text, replace);
                }
            }
            ChatEvent::StepDone { id, status, summary, output, exit_code } => {
                if let Some(s) = self.step_mut(&id) {
                    s.status = status;
                    s.summary = summary.or(s.summary.take());
                    s.exit_code = exit_code.or(s.exit_code);
                    s.ended = (status != StepStatus::Running).then_some(at);
                    if let Some(o) = output {
                        s.add_output(&o, true);
                    }
                }
            }
            ChatEvent::File { change } => {
                let same = |k: &mut EntryKind| matches!(k, EntryKind::File(f) if f.id == change.id);
                match self.find(0, same) {
                    Some(EntryKind::File(f)) => *f = change,
                    _ => self.push(EntryKind::File(change), at),
                }
            }
            ChatEvent::Delegate { card } => {
                let same = |k: &mut EntryKind| matches!(k, EntryKind::Delegate(c) if c.id == card.id);
                match self.find(0, same) {
                    Some(EntryKind::Delegate(c)) => *c = card,
                    _ => self.push(EntryKind::Delegate(card), at),
                }
            }
            ChatEvent::Permission { request } => self.ask(Pending::Permission(request)),
            ChatEvent::Question { request } => {
                self.push(EntryKind::Question { request: request.clone(), reply: None }, at);
                self.ask(Pending::Question(request));
            }
            ChatEvent::Plan { request } => {
                self.push(EntryKind::Plan { request: request.clone(), reply: None }, at);
                self.ask(Pending::Plan(request));
            }
            ChatEvent::Answered { id, reply, rule, .. } => self.close_request(&id, reply, rule, at),
            ChatEvent::Todos { items } => self.todos = items,
            ChatEvent::Usage { usage } => {
                let u = &mut self.usage;
                u.turn_tokens = usage.turn_tokens.or(u.turn_tokens);
                u.context_used = usage.context_used.or(u.context_used);
                u.context_window = usage.context_window.or(u.context_window);
                u.cost_usd = usage.cost_usd.or(u.cost_usd);
                if !usage.limits.is_empty() {
                    u.limits = usage.limits;
                }
            }
            ChatEvent::Status { text } => self.status = text,
            ChatEvent::Error { error } => self.push(EntryKind::Error(error), at),
            ChatEvent::TurnEnded { end } => self.end_turn(end, at),
            ChatEvent::Exited { code, stderr } => {
                // Il motore può aver già spiegato perché (accesso mancante, limite).
                let explained = matches!(self.entries.last(), Some(Entry { kind: EntryKind::Error(_), .. }));
                if !explained && (self.turn.is_some() || code != Some(0)) {
                    let error = ChatError::new(ErrorKind::Process, "L'agente si è chiuso da solo").detail(stderr);
                    self.push(EntryKind::Error(error), at);
                }
                self.pending.clear();
                self.end_turn(TurnEnd::Failed, at);
                self.stop_steps(at);
                if code != Some(0) {
                    self.last_end = Some(TurnEnd::Failed);
                }
            }
        }
    }

    fn push(&mut self, kind: EntryKind, at: u64) {
        // Il ragionamento finisce quando comincia altro, anche se l'agente non lo dice.
        if let Some(Entry { rev, kind: EntryKind::Thinking { ended: ended @ None, .. }, .. }) = self.entries.last_mut() {
            *ended = Some(at);
            *rev += 1;
        }
        self.entries.push(Entry { at, rev: 0, kind });
    }

    /// Ultimo blocco, da `first` in poi, che soddisfa `is`; lo segna come modificato.
    fn find(&mut self, first: usize, is: impl Fn(&mut EntryKind) -> bool) -> Option<&mut EntryKind> {
        let entry = self.entries.get_mut(first..)?.iter_mut().rev().find_map(|e| is(&mut e.kind).then_some(e))?;
        entry.rev += 1;
        Some(&mut entry.kind)
    }

    /// Da qui in poi valgono gli id dei blocchi di testo. A turno chiuso solo l'ultimo blocco: è
    /// quello che un agente al lavoro in secondo piano sta ancora scrivendo.
    fn turn_first(&self) -> usize {
        self.turn.map_or(self.entries.len().saturating_sub(1), |t| t.first)
    }

    fn step_mut(&mut self, id: &str) -> Option<&mut StepState> {
        match self.find(0, |k| matches!(k, EntryKind::Step(s) if s.step.id == id))? {
            EntryKind::Step(s) => Some(s),
            _ => None,
        }
    }

    fn add_text(&mut self, id: String, part: &str, whole: bool, finished: bool, at: u64) {
        let first = self.turn_first();
        match self.find(first, |k| matches!(k, EntryKind::Text { item, .. } if *item == id)) {
            Some(EntryKind::Text { text, done, .. }) => {
                if whole {
                    text.clear();
                }
                text.push_str(part);
                *done = finished;
            }
            _ if part.is_empty() => {}
            _ => self.push(EntryKind::Text { item: id, text: part.to_string(), done: finished }, at),
        }
    }

    fn add_thinking(&mut self, id: String, part: &str, whole: bool, finished: bool, at: u64) {
        let first = self.turn_first();
        match self.find(first, |k| matches!(k, EntryKind::Thinking { item, .. } if *item == id)) {
            Some(EntryKind::Thinking { text, ended, .. }) => {
                if whole {
                    text.clear();
                }
                text.push_str(part);
                if finished && ended.is_none() {
                    *ended = Some(at);
                }
            }
            _ => self.push(EntryKind::Thinking { item: id, text: part.to_string(), ended: finished.then_some(at) }, at),
        }
    }

    fn ask(&mut self, p: Pending) {
        match self.pending.iter_mut().find(|q| q.id() == p.id()) {
            Some(q) => *q = p,
            None => self.pending.push(p),
        }
    }

    fn close_request(&mut self, id: &str, reply: Option<Reply>, rule: Option<Rule>, at: u64) {
        // Un permesso non ha un blocco suo: ciò che l'utente ha scritto rifiutandolo si legge come
        // un messaggio.
        let permission = self.pending.iter().any(|p| matches!(p, Pending::Permission(r) if r.id == id));
        if let Some(Reply::Deny { message: Some(words) }) = &reply
            && permission
            && !words.trim().is_empty()
        {
            self.push(EntryKind::User(UserMessage::text(words.trim())), at);
        }
        self.pending.retain(|p| p.id() != id);
        if let Some(rule) = rule.filter(|r| !self.rules.contains(r)) {
            self.rules.push(rule);
        }
        let asked = |k: &mut EntryKind| match k {
            EntryKind::Question { request, .. } => request.id == id,
            EntryKind::Plan { request, .. } => request.id == id,
            _ => false,
        };
        if let Some(EntryKind::Question { reply: r, .. } | EntryKind::Plan { reply: r, .. }) = self.find(0, asked) {
            *r = reply;
        }
    }

    fn count_message(&mut self, id: &str) {
        let n = id.strip_prefix('u').and_then(|n| n.parse().ok()).unwrap_or(0);
        self.messages = self.messages.max(n);
    }

    fn begin_turn(&mut self, at: u64) {
        // Un elenco di cose da fare finito non riguarda il turno nuovo.
        if self.todos.iter().all(|t| t.status == TodoStatus::Done) {
            self.todos.clear();
        }
        self.turn = Some(Turn { started: at, first: self.entries.len() });
        self.usage.turn_tokens = None;
    }

    /// Il processo non c'è più: ciò che era in corso, anche in secondo piano, è interrotto.
    fn stop_steps(&mut self, at: u64) {
        for e in &mut self.entries {
            if let EntryKind::Step(s) = &mut e.kind
                && s.status == StepStatus::Running
            {
                (s.status, s.ended) = (StepStatus::Interrupted, Some(at));
                e.rev += 1;
            }
        }
    }

    /// La sessione dell'agente non esiste più: il prossimo messaggio ne comincia un'altra.
    pub fn forget_session(&mut self) {
        self.session = None;
    }

    fn end_turn(&mut self, end: TurnEnd, at: u64) {
        // Con Esc premuto mentre il turno finiva da sé la coda si ferma lo stesso.
        if end != TurnEnd::Completed || self.interrupting {
            self.queue.hold_all();
        }
        self.interrupting = false;
        let Some(turn) = self.turn.take() else { return };
        self.last_end = Some(end);
        self.status = None;
        self.pending.clear();
        for e in &mut self.entries[turn.first..] {
            let open = match &mut e.kind {
                EntryKind::Text { done, .. } if !*done => {
                    *done = true;
                    true
                }
                EntryKind::Thinking { ended: ended @ None, .. } => {
                    *ended = Some(at);
                    true
                }
                // Un subagente può continuare dopo il turno: finisce quando lo dice l'agente.
                EntryKind::Step(s) if end == TurnEnd::Completed && (s.step.kind == StepKind::Task || s.step.parent.is_some()) => false,
                EntryKind::Step(s) if s.status == StepStatus::Running => {
                    s.status = if end == TurnEnd::Completed { StepStatus::Done } else { StepStatus::Interrupted };
                    s.ended = Some(at);
                    true
                }
                _ => false,
            };
            e.rev += u32::from(open);
        }
        if end != TurnEnd::Completed {
            self.push(EntryKind::Stopped(end), at);
        }
    }
}

impl StepState {
    fn add_output(&mut self, text: &str, replace: bool) {
        if replace {
            self.output.clear();
            self.truncated = false;
        }
        self.output.push_str(text);
        if self.output.len() > MAX_OUTPUT {
            // Si taglia a metà del limite, così non si sposta tutto a ogni pezzo che arriva.
            let mut cut = self.output.len() - MAX_OUTPUT / 2;
            while !self.output.is_char_boundary(cut) {
                cut += 1;
            }
            self.output.drain(..cut);
            self.truncated = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chat() -> Conversation {
        Conversation::new(PermissionMode::Ask)
    }

    fn sent(out: &Outcome) -> Vec<&str> {
        let text = |c: &ChatCommand| matches!(c, ChatCommand::Send { .. });
        out.commands.iter().filter(|c| text(c)).map(|c| if let ChatCommand::Send { message } = c { message.text.as_str() } else { "" }).collect()
    }

    fn text(item: &str, t: &str) -> ChatEvent {
        ChatEvent::Text { item: item.into(), text: t.into() }
    }

    fn step(id: &str) -> ChatEvent {
        ChatEvent::Step { step: Step { id: id.into(), kind: StepKind::Execute, title: "npm test".into(), ..Default::default() } }
    }

    fn permission(id: &str, command: &str) -> ChatEvent {
        let what = PermissionKind::Command { command: command.into() };
        ChatEvent::Permission { request: PermissionRequest { id: id.into(), what, cwd: Some("C:\\p".into()), ..Default::default() } }
    }

    fn end(end: TurnEnd) -> ChatEvent {
        ChatEvent::TurnEnded { end }
    }

    #[test]
    fn text_after_the_turn_joins_the_same_block() {
        let mut c = chat();
        c.send(UserMessage::text("ciao"), 0);
        c.apply(text("a", "prima"), 0);
        c.apply(end(TurnEnd::Completed), 0);
        for part in ["un ", "pezzo"] {
            c.apply(text("b", part), 0);
        }
        let last = &c.entries().last().unwrap().kind;
        assert!(matches!(last, EntryKind::Text { text, .. } if text == "un pezzo"), "{last:?}");
    }

    #[test]
    fn a_turn_streams_into_entries() {
        let mut c = chat();
        assert_eq!(c.activity(), Activity::New);
        assert!(c.send(UserMessage::text("  "), 0).commands.is_empty(), "messaggio vuoto");
        assert_eq!(sent(&c.send(UserMessage::text("\n Ciao \nmondo"), 10)), ["\n Ciao \nmondo"]);
        assert_eq!((c.activity(), c.title().as_deref(), c.turn_started()), (Activity::Working, Some("Ciao"), Some(10)));
        c.apply(ChatEvent::Thinking { item: "t".into(), text: String::new() }, 20);
        assert_eq!(c.thinking_since(), Some(20));
        c.apply(text("m", "Parto"), 30);
        assert_eq!(c.thinking_since(), None);
        assert!(matches!(c.entries()[1].kind, EntryKind::Thinking { ended: Some(30), .. }), "il testo chiude il ragionamento");
        let rev = c.entries()[2].rev;
        c.apply(text("m", " da qui"), 31);
        assert!(c.entries()[2].rev > rev);
        c.apply(ChatEvent::TextDone { item: "m".into(), text: Some("Parto da qui.".into()) }, 32);
        assert!(matches!(&c.entries()[2].kind, EntryKind::Text { text, done: true, .. } if text == "Parto da qui."));
        c.apply(end(TurnEnd::Completed), 40);
        assert_eq!((c.activity(), c.turn_started(), c.entries().len()), (Activity::Done, None, 3));
        // Lo stesso id in un turno nuovo è un blocco nuovo.
        c.send(UserMessage::text("ancora"), 50);
        c.apply(text("m", "Bis"), 51);
        assert_eq!(c.entries().len(), 5);
    }

    #[test]
    fn steps_update_in_place_and_close_with_the_turn() {
        let mut c = chat();
        c.send(UserMessage::text("vai"), 0);
        c.apply(step("s1"), 1);
        c.apply(step("s2"), 2);
        c.apply(ChatEvent::StepOutput { id: "s1".into(), text: "a".into(), replace: false }, 3);
        c.apply(ChatEvent::StepOutput { id: "s1".into(), text: "b".into(), replace: false }, 4);
        c.apply(ChatEvent::StepOutput { id: "ignoto".into(), text: "b".into(), replace: false }, 4);
        let done = ChatEvent::StepDone { id: "s1".into(), status: StepStatus::Failed, summary: Some("1 fallito".into()), output: None, exit_code: Some(1) };
        c.apply(done, 5);
        c.apply(end(TurnEnd::Interrupted), 6);
        let EntryKind::Step(s1) = &c.entries()[1].kind else { panic!() };
        assert_eq!((s1.status, s1.output.as_str(), s1.exit_code, s1.ended), (StepStatus::Failed, "ab", Some(1), Some(5)));
        let EntryKind::Step(s2) = &c.entries()[2].kind else { panic!() };
        assert_eq!((s2.status, s2.ended), (StepStatus::Interrupted, Some(6)));
        assert_eq!(c.entries()[3].kind, EntryKind::Stopped(TurnEnd::Interrupted));
    }

    #[test]
    fn long_output_keeps_the_end() {
        let mut c = chat();
        c.send(UserMessage::text("vai"), 0);
        c.apply(step("s"), 1);
        c.apply(ChatEvent::StepOutput { id: "s".into(), text: "è".repeat(MAX_OUTPUT), replace: false }, 2);
        c.apply(ChatEvent::StepOutput { id: "s".into(), text: "fine".into(), replace: false }, 3);
        let EntryKind::Step(s) = &c.entries()[1].kind else { panic!() };
        assert!(s.truncated && s.output.len() <= MAX_OUTPUT && s.output.ends_with("èfine"));
    }

    #[test]
    fn queue_runs_one_message_per_finished_turn() {
        let mut c = chat();
        c.send(UserMessage::text("uno"), 0);
        assert!(c.send(UserMessage::text("due"), 1).commands.is_empty());
        c.send(UserMessage::text("tre"), 2);
        let id = c.queue()[0].message.id.clone();
        c.edit_queued(&id, "due bis", 3);
        assert_eq!(sent(&c.apply(end(TurnEnd::Completed), 4)), ["due bis"]);
        assert_eq!(c.queue().len(), 1);
        let last = c.queue()[0].message.id.clone();
        c.remove_queued(&last, 5);
        assert!(c.apply(end(TurnEnd::Completed), 6).commands.is_empty());
        assert_eq!(c.activity(), Activity::Done);
    }

    #[test]
    fn interruption_holds_the_queue() {
        let mut c = chat();
        c.send(UserMessage::text("uno"), 0);
        c.send(UserMessage::text("due"), 1);
        assert_eq!(c.interrupt().commands, [ChatCommand::Interrupt]);
        assert!(c.interrupt().commands.is_empty(), "una volta sola");
        assert_eq!(c.activity(), Activity::Working);
        // Il turno finisce da sé mentre arriva Esc: la coda resta ferma comunque.
        assert!(c.apply(end(TurnEnd::Completed), 2).commands.is_empty());
        assert!(c.queue()[0].held);
        assert_eq!(sent(&c.send(UserMessage::text("tre"), 3)), ["tre"]);
        assert!(c.apply(end(TurnEnd::Completed), 4).commands.is_empty(), "quelli fermi non partono da soli");
        let id = c.queue()[0].message.id.clone();
        assert_eq!(sent(&c.send_queued_now(&id, 5)), ["due"]);
        assert!(c.queue().is_empty());
    }

    #[test]
    fn send_now_interrupts_then_sends() {
        let mut c = chat();
        c.send(UserMessage::text("uno"), 0);
        c.send(UserMessage::text("due"), 1);
        c.send(UserMessage::text("tre"), 2);
        let id = c.queue()[1].message.id.clone();
        assert_eq!(c.send_queued_now(&id, 3).commands, [ChatCommand::Interrupt]);
        assert_eq!(sent(&c.apply(end(TurnEnd::Interrupted), 4)), ["tre"]);
        assert_eq!(c.queue().len(), 1);
        assert!(c.queue()[0].held);
    }

    #[test]
    fn the_queue_empties_one_message_per_turn() {
        let mut c = chat();
        for (i, t) in ["uno", "due", "tre", "quattro"].iter().enumerate() {
            c.send(UserMessage::text(*t), i as u64);
        }
        for (i, t) in ["due", "tre", "quattro"].iter().enumerate() {
            assert_eq!(sent(&c.apply(end(TurnEnd::Completed), 10 + i as u64)), [*t]);
            assert!(c.queue().iter().all(|q| !q.held), "quelli dopo partono ai turni seguenti");
        }
        assert!(c.queue().is_empty());
        assert!(c.apply(end(TurnEnd::Completed), 20).commands.is_empty());
    }

    #[test]
    fn a_message_being_edited_waits_for_the_user() {
        let mut c = chat();
        for (i, t) in ["uno", "due", "tre"].iter().enumerate() {
            c.send(UserMessage::text(*t), i as u64);
        }
        let id = c.queue()[0].message.id.clone();
        assert!(c.start_edit(&id) && !c.start_edit("u99"));
        assert_eq!(c.editing(), Some(id.as_str()));
        assert!(c.apply(end(TurnEnd::Completed), 4).commands.is_empty(), "nemmeno quelli dopo: l'ordine resta");
        assert_eq!(sent(&c.edit_queued(&id, "due bis", 5)), ["due bis"], "finita la modifica parte");
        assert_eq!(c.editing(), None);

        // Annullare la modifica lo fa partire com'era; toglierlo fa partire quello dopo.
        let id = c.queue()[0].message.id.clone();
        c.send(UserMessage::text("quattro"), 6);
        assert!(c.start_edit(&id));
        c.apply(end(TurnEnd::Completed), 7);
        assert_eq!(sent(&c.cancel_edit(8)), ["tre"]);
        c.send(UserMessage::text("cinque"), 9);
        let id = c.queue()[0].message.id.clone();
        assert!(c.start_edit(&id));
        c.apply(end(TurnEnd::Completed), 10);
        assert_eq!(sent(&c.remove_queued(&id, 11)), ["cinque"]);

        // Dopo un'interruzione i messaggi sono fermi: modificarli non li manda.
        c.send(UserMessage::text("sei"), 12);
        c.interrupt();
        c.apply(end(TurnEnd::Interrupted), 13);
        let id = c.queue()[0].message.id.clone();
        assert!(c.start_edit(&id));
        assert!(c.edit_queued(&id, "sei bis", 14).commands.is_empty());
        assert_eq!(c.queue()[0].message.text, "sei bis");
    }

    #[test]
    fn sent_texts_are_only_those_of_the_user() {
        let mut c = chat();
        for t in ["uno", "uno", "due"] {
            c.send(UserMessage::text(t), 0);
            c.apply(end(TurnEnd::Completed), 1);
        }
        c.send(UserMessage { from: Some("Claude".into()), ..UserMessage::text("compito") }, 2);
        c.send(UserMessage::text("in coda"), 3);
        assert_eq!(c.sent_texts(), ["uno", "due"]);
    }

    #[test]
    fn always_is_remembered_here_and_never_told_to_the_agent() {
        let mut c = chat();
        c.send(UserMessage::text("prova"), 0);
        c.apply(permission("p1", "npm test -- a"), 1);
        c.apply(permission("p2", "npm test -- b"), 1);
        c.apply(permission("p3", "git push"), 1);
        assert_eq!((c.activity(), c.pending().len()), (Activity::Waiting, 3));
        let Pending::Permission(req) = &c.pending()[0] else { panic!() };
        let rule = Rule::for_request(req);
        let out = c.answer("p1", Reply::Allow, rule, 2);
        let allow = |id: &str| ChatCommand::Answer { id: id.into(), reply: Reply::Allow };
        assert_eq!(out.commands, [allow("p1"), allow("p2")], "copre anche quella già in attesa");
        assert_eq!(c.pending().len(), 1);
        let out = c.apply(permission("p4", "npm test"), 3);
        assert_eq!(out.commands, [allow("p4")]);
        assert!(matches!(out.events[1].event, ChatEvent::Answered { auto: true, .. }));
        assert!(c.apply(permission("p5", "npm test && del x"), 4).commands.is_empty());
    }

    #[test]
    fn allow_all_answers_permissions_but_leaves_questions_and_plans() {
        let mut c = chat();
        c.send(UserMessage::text("vai"), 0);
        c.apply(permission("p1", "npm test -- a"), 1);
        c.apply(permission("p2", "git push"), 1);
        c.apply(ChatEvent::Question { request: QuestionRequest { id: "q1".into(), questions: vec![Question::default()] } }, 2);
        let allow = |id: &str| ChatCommand::Answer { id: id.into(), reply: Reply::Allow };
        let out = c.answer("p1", Reply::AllowAll, None, 3);
        assert!(c.allow_all());
        assert_eq!(out.commands, [allow("p1"), allow("p2")], "anche quella già in attesa");
        assert!(matches!(out.events[0].event, ChatEvent::Answered { reply: Some(Reply::Allow), auto: false, .. }));
        assert!(matches!(out.events[1].event, ChatEvent::Answered { ref id, reply: Some(Reply::Allow), auto: true, .. } if id == "p2"));
        assert!(c.rules().is_empty(), "«Consenti tutto» non crea regole");
        assert_eq!(c.pending().len(), 1, "la domanda resta da rispondere");
        assert!(matches!(c.pending()[0], Pending::Question(_)));
        // Anche una domanda fatta dopo resta una scheda.
        let out = c.apply(ChatEvent::Question { request: QuestionRequest { id: "q2".into(), questions: vec![Question::default()] } }, 4);
        assert!(out.commands.is_empty());
        assert_eq!(c.pending().len(), 2);
        // I permessi successivi si consentono da soli e senza regole.
        let out = c.apply(permission("p3", "rm -r x"), 5);
        assert_eq!(out.commands, [allow("p3")]);
        assert!(matches!(out.events[1].event, ChatEvent::Answered { ref id, reply: Some(Reply::Allow), auto: true, .. } if id == "p3"));
        assert!(c.rules().is_empty());
        // Il piano resta da approvare.
        let out = c.apply(ChatEvent::Plan { request: PlanRequest { id: "pl".into(), text: "# Piano".into() } }, 6);
        assert!(out.commands.is_empty());
        assert!(c.pending().iter().any(|p| p.id() == "pl"));
        assert!(c.pending().iter().all(|p| !matches!(p, Pending::Permission(_))));
    }

    #[test]
    fn allow_all_permissions_answers_the_open_permission_without_a_card() {
        let mut c = chat();
        c.send(UserMessage::text("vai"), 0);
        c.apply(permission("p1", "git push"), 1);
        let out = c.allow_all_permissions(2);
        assert!(c.allow_all());
        assert_eq!(out.commands, [ChatCommand::Answer { id: "p1".into(), reply: Reply::Allow }]);
        assert!(matches!(out.events[0].event, ChatEvent::Answered { ref id, auto: true, .. } if id == "p1"));
        assert!(out.events.iter().all(|r| !matches!(&r.event, ChatEvent::Answered { rule: Some(_), .. })));
        assert_eq!(c.allow_all_permissions(3), Outcome::default(), "già attivo");
        assert_eq!(c.apply(permission("p2", "rm x"), 4).commands, [ChatCommand::Answer { id: "p2".into(), reply: Reply::Allow }]);
    }

    #[test]
    fn allow_all_does_not_survive_reopening() {
        let mut c = chat();
        let mut log = Vec::new();
        log.extend(c.send(UserMessage::text("vai"), 1).events);
        log.extend(c.apply(permission("p1", "npm test"), 2).events);
        log.extend(c.answer("p1", Reply::AllowAll, None, 3).events);
        assert!(c.allow_all());
        log.extend(c.apply(permission("p2", "git push"), 4).events);
        let (mut r, _) = Conversation::restore(log);
        assert!(!r.allow_all());
        assert!(r.rules().is_empty());
        let out = r.apply(permission("p3", "rm x"), 5);
        assert!(out.commands.is_empty(), "a conversazione riaperta si torna a chiedere");
        assert_eq!(r.pending().len(), 1);
        // Una domanda non accetta «Consenti tutto».
        r.apply(ChatEvent::Question { request: QuestionRequest { id: "q".into(), questions: vec![Question::default()] } }, 6);
        assert!(r.answer("q", Reply::AllowAll, None, 7).commands.is_empty());
        assert!(!r.allow_all());
    }

    #[test]
    fn allow_all_leaves_mirrored_delegate_requests_to_the_delegation() {
        let mut c = chat();
        c.send(UserMessage::text("vai"), 0);
        c.allow_all_permissions(1);
        let mirrored = Pending::Permission(PermissionRequest {
            id: "delegate-d1-p1".into(),
            what: PermissionKind::Command { command: "cargo test".into() },
            cwd: Some("C:\\p".into()),
            asker: Some("documentatore (GitHub Copilot)".into()),
            delegate: Some("d1".into()),
            ..Default::default()
        });
        c.set_mirrored("delegate-", vec![mirrored]);
        assert!(c.pending().iter().any(|p| p.id() == "delegate-d1-p1"));
        let out = c.apply(permission("own", "rm x"), 2);
        assert_eq!(out.commands, [ChatCommand::Answer { id: "own".into(), reply: Reply::Allow }]);
        assert!(c.pending().iter().any(|p| p.id() == "delegate-d1-p1"), "lo smista la delega");
    }

    /// Un messaggio mandato altrove che dal campo non risponde a niente.
    #[test]
    fn a_message_sent_while_a_request_waits_goes_in_the_queue() {
        let mut c = chat();
        c.send(UserMessage::text("vai"), 0);
        c.apply(permission("p", "rm x"), 1);
        let out = c.send(UserMessage::text("1"), 2);
        assert!(out.commands.is_empty(), "{out:?}");
        assert_eq!((c.pending().len(), c.queue().len()), (1, 1));
        c.answer("p", Reply::Allow, None, 3);
        assert_eq!(c.queue().len(), 1, "parte a turno finito");
    }

    #[test]
    fn changing_mode_does_not_answer_an_open_request() {
        for mode in [PermissionMode::AcceptEdits, PermissionMode::Auto, PermissionMode::Plan, PermissionMode::Ask] {
            let mut c = chat();
            c.send(UserMessage::text("vai"), 0);
            c.apply(permission("p", "rm x"), 1);
            let out = c.set_mode(mode, 2);
            assert!(!out.commands.iter().any(|c| matches!(c, ChatCommand::Answer { .. })), "{mode:?}");
            assert_eq!((c.pending().len(), c.mode()), (1, mode));
        }
    }

    #[test]
    fn words_given_with_a_denial_are_read_as_a_message() {
        let mut c = chat();
        c.send(UserMessage::text("vai"), 0);
        c.apply(permission("p", "rm x"), 1);
        c.answer("p", Reply::Deny { message: Some(" usa git rm ".into()) }, None, 2);
        assert!(matches!(&c.entries()[1].kind, EntryKind::User(m) if m.text == "usa git rm"));
        assert_eq!((c.activity(), c.turn_started()), (Activity::Working, Some(0)), "il turno continua");
        c.apply(permission("q", "rm y"), 3);
        c.answer("q", Reply::Deny { message: None }, None, 4);
        assert_eq!(c.entries().len(), 2);
    }

    #[test]
    fn wrong_or_late_answers_do_nothing() {
        let mut c = chat();
        c.send(UserMessage::text("prova"), 0);
        c.apply(permission("p", "git push"), 1);
        assert_eq!(c.answer("p", Reply::Approve { mode: PermissionMode::Ask }, None, 2), Outcome::default());
        let other = Rule::Tool { name: "x".into() };
        c.answer("p", Reply::Allow, Some(other), 3);
        assert!(c.rules().is_empty(), "una regola che non copre la richiesta non si ricorda");
        assert_eq!(c.answer("p", Reply::Allow, None, 4), Outcome::default());
        c.apply(permission("q", "git push"), 5);
        c.apply(ChatEvent::Answered { id: "q".into(), reply: None, rule: None, auto: false }, 6);
        assert_eq!(c.activity(), Activity::Working, "ritirata dall'agente");
    }

    #[test]
    fn approving_a_plan_changes_the_mode() {
        let mut c = Conversation::new(PermissionMode::Plan);
        c.send(UserMessage::text("prova"), 0);
        c.apply(ChatEvent::Plan { request: PlanRequest { id: "pl".into(), text: "# Piano".into() } }, 1);
        let reply = Reply::Approve { mode: PermissionMode::AcceptEdits };
        let out = c.answer("pl", reply.clone(), None, 2);
        assert_eq!(out.commands, [ChatCommand::Answer { id: "pl".into(), reply: reply.clone() }]);
        assert_eq!(c.mode(), PermissionMode::AcceptEdits);
        assert!(matches!(&c.entries()[1].kind, EntryKind::Plan { reply: Some(r), .. } if *r == reply));
    }

    #[test]
    fn a_dead_process_closes_the_turn_with_one_error() {
        let mut c = chat();
        c.send(UserMessage::text("uno"), 0);
        c.send(UserMessage::text("due"), 0);
        c.apply(permission("p", "git push"), 1);
        let out = c.apply(ChatEvent::Exited { code: Some(1), stderr: "boom".into() }, 2);
        assert!(out.commands.is_empty(), "la coda non riparte su un processo morto");
        assert_eq!((c.activity(), c.pending().len()), (Activity::Failed, 0));
        assert!(matches!(&c.entries()[1].kind, EntryKind::Error(e) if e.kind == ErrorKind::Process && e.detail.as_deref() == Some("boom")));
        // Se il motore ha già spiegato l'errore non se ne aggiunge un altro.
        let mut c = chat();
        c.apply(ChatEvent::Error { error: ChatError::new(ErrorKind::Auth, "Accesso mancante") }, 0);
        c.apply(ChatEvent::Exited { code: Some(1), stderr: String::new() }, 1);
        assert_eq!(c.entries().len(), 1);
        // Uscita pulita a riposo: niente da dire.
        let mut c = chat();
        c.apply(ChatEvent::Exited { code: Some(0), stderr: String::new() }, 1);
        assert!(c.entries().is_empty());
    }

    #[test]
    fn restore_gives_the_same_log_and_stops_what_was_running() {
        let mut c = chat();
        let mut log = Vec::new();
        log.extend(c.send(UserMessage::text("uno"), 1).events);
        log.extend(c.apply(ChatEvent::Session { id: Some("s-1".into()), title: None, version: None }, 2).events);
        log.extend(c.apply(permission("p1", "npm test"), 3).events);
        let Pending::Permission(req) = &c.pending()[0] else { panic!() };
        let rule = Rule::for_request(req);
        log.extend(c.answer("p1", Reply::Allow, rule, 4).events);
        log.extend(c.apply(text("m", "Fatto"), 5).events);
        log.extend(c.send(UserMessage::text("due"), 6).events);
        log.extend(c.apply(permission("p2", "git push"), 7).events);
        let file: String = log.iter().map(|r| r.to_line() + "\n").collect();
        let (mut r, added) = Conversation::restore(Recorded::parse(&file));
        assert_eq!(added, [Recorded { at: 7, event: end(TurnEnd::Interrupted) }]);
        assert_eq!((r.session(), r.activity()), (Some("s-1"), Activity::Interrupted));
        assert!(r.pending().is_empty() && r.rules().is_empty() && r.queue()[0].held);
        assert_eq!(r.entries()[0], c.entries()[0]);
        assert_eq!(r.entries().len(), c.entries().len() + 1);
        r.send(UserMessage::text("tre"), 8);
        assert!(matches!(&r.entries().last().unwrap().kind, EntryKind::User(m) if m.id == "u3"), "gli id non si ripetono");
    }

    #[test]
    fn allow_all_is_chosen_and_dropped_like_a_mode() {
        let mut c = chat();
        c.set_mode(PermissionMode::Plan, 1);
        let out = c.choose_allow_all(2);
        assert_eq!(out.commands, [ChatCommand::SetMode { mode: PermissionMode::Ask }], "non resta a pianificare");
        assert!(c.allow_all());
        c.send(UserMessage::text("vai"), 3);
        assert_eq!(c.apply(permission("p1", "git push && rm x"), 4).commands, [ChatCommand::Answer { id: "p1".into(), reply: Reply::Allow }]);
        c.set_mode(PermissionMode::Ask, 5);
        assert!(!c.allow_all() && c.apply(permission("p2", "git push"), 6).commands.is_empty(), "torna a chiedere");
        // Anche una richiesta già aperta passa.
        assert_eq!(c.choose_allow_all(7).commands, [ChatCommand::Answer { id: "p2".into(), reply: Reply::Allow }]);
    }

    /// Il passo di un subagente in secondo piano continua dopo il turno; se l'agente esce, o alla
    /// riapertura, non resta in corso per sempre.
    #[test]
    fn background_steps_end_with_the_agent() {
        let status = |c: &Conversation| c.entries().iter().filter_map(|e| if let EntryKind::Step(s) = &e.kind { Some((s.status, s.ended)) } else { None }).collect::<Vec<_>>();
        let running = (StepStatus::Running, None);
        let mut c = chat();
        let mut log = Vec::new();
        log.extend(c.send(UserMessage::text("vai"), 1).events);
        let task = Step { id: "t".into(), kind: StepKind::Task, title: "cerca".into(), ..Default::default() };
        log.extend(c.apply(ChatEvent::Step { step: task }, 2).events);
        log.extend(c.apply(end(TurnEnd::Completed), 3).events);
        let child = Step { id: "x".into(), kind: StepKind::Read, title: "a.rs".into(), parent: Some("t".into()), ..Default::default() };
        log.extend(c.apply(ChatEvent::Step { step: child }, 4).events);
        assert_eq!(status(&c), [running, running]);
        let file: String = log.iter().map(|r| r.to_line() + "\n").collect();
        let (back, _) = Conversation::restore(Recorded::parse(&file));
        assert_eq!(status(&back), [(StepStatus::Interrupted, Some(4)); 2]);
        c.apply(ChatEvent::Exited { code: Some(0), stderr: String::new() }, 9);
        assert_eq!(status(&c), [(StepStatus::Interrupted, Some(9)); 2]);
    }

    #[test]
    fn restore_never_brings_back_a_mode_that_does_not_ask() {
        use PermissionMode::{AcceptEdits, Ask, Auto, Plan};
        for (chosen, back) in [(Ask, Ask), (AcceptEdits, Ask), (Auto, Ask), (Plan, Plan)] {
            let log = chat().set_mode(chosen, 1).events;
            assert_eq!(Conversation::restore(log).0.mode(), back);
        }
    }

    #[test]
    fn usage_and_session_events_fill_only_what_they_carry() {
        let mut c = chat();
        c.apply(ChatEvent::Usage { usage: Usage { context_used: Some(10), context_window: Some(100), ..Default::default() } }, 0);
        c.apply(ChatEvent::Usage { usage: Usage { context_used: Some(20), ..Default::default() } }, 0);
        assert_eq!((c.usage().context_used, c.usage().context_window), (Some(20), Some(100)));
        // La finestra è del modello: detto il primo nome resta, cambiandolo no.
        let model = |m: &str| ChatEvent::Selected { model: Some(m.into()), effort: None, mode: None };
        c.apply(model("a"), 0);
        c.apply(model("a"), 0);
        assert_eq!(c.usage().context_window, Some(100));
        c.apply(model("b"), 0);
        assert_eq!((c.usage().context_used, c.usage().context_window), (Some(20), None));
        c.apply(ChatEvent::Session { id: Some("a".into()), title: Some("Titolo".into()), version: None }, 0);
        c.apply(ChatEvent::Session { id: None, title: None, version: Some("2.1".into()) }, 0);
        assert_eq!((c.session(), c.title().as_deref(), c.agent_version()), (Some("a"), Some("Titolo"), Some("2.1")));
    }
}
