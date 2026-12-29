//! Vocabolario neutro fra una conversazione e il motore di un agente: eventi, comandi e righe
//! registrate. I nomi JSON sono anche il formato dei file salvati: si aggiungono campi (con
//! `#[serde(default)]`) e varianti, non si rinominano quelli che ci sono.

use super::delegation::DelegateCard;
use super::{Answer, FileDiff, PermissionRequest, PlanRequest, QuestionRequest, Rule};
use serde::{Deserialize, Serialize};

/// Agenti con cui si può parlare in una conversazione.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Engine {
    Claude,
    Codex,
    Copilot,
    Opencode,
    Antigravity,
}

impl Engine {
    pub const ALL: [Engine; 5] = [Engine::Claude, Engine::Codex, Engine::Copilot, Engine::Opencode, Engine::Antigravity];

    /// Nome usato nei file (`.spritzer/agents.json`, layout) e dalla riga di comando.
    pub fn id(self) -> &'static str {
        match self {
            Engine::Claude => "claude",
            Engine::Codex => "codex",
            Engine::Copilot => "copilot",
            Engine::Opencode => "opencode",
            Engine::Antigravity => "antigravity",
        }
    }

    pub fn from_id(id: &str) -> Option<Engine> {
        Self::ALL.into_iter().find(|e| e.id() == id)
    }

    /// Nome mostrato all'utente.
    pub fn name(self) -> &'static str {
        match self {
            Engine::Claude => "Claude Code",
            Engine::Codex => "Codex",
            Engine::Copilot => "GitHub Copilot",
            Engine::Opencode => "opencode",
            Engine::Antigravity => "Antigravity",
        }
    }
}

/// Come l'agente tratta i permessi. Ogni motore traduce questi nomi nei propri; una modalità
/// senza controlli non esiste di proposito.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PermissionMode {
    /// Chiede sempre.
    #[default]
    Ask,
    /// Accetta le modifiche ai file, chiede per il resto.
    AcceptEdits,
    /// Pianifica: legge e propone, non modifica.
    Plan,
    /// Decide l'agente quando chiedere (solo se la prevede).
    Auto,
}

// ---------- ciò che l'agente dichiara ----------

/// Modelli, modalità e capacità dichiarati dall'agente.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AgentOptions {
    pub models: Vec<ModelOption>,
    pub modes: Vec<PermissionMode>,
    /// L'agente accetta immagini allegate.
    pub images: bool,
    /// Il turno si può interrompere.
    pub interrupt: bool,
    /// La sessione si può riprendere dopo la fine del processo.
    pub resume: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ModelOption {
    /// Identificativo da rimandare all'agente.
    pub id: String,
    pub name: String,
    pub provider: Option<String>,
    pub description: Option<String>,
    /// Livelli di ragionamento di questo modello; vuoto se non ne ha.
    pub efforts: Vec<EffortOption>,
    pub default_effort: Option<String>,
    /// `None` se l'agente non lo dice: vale [`AgentOptions::images`].
    pub images: Option<bool>,
    /// Modello vero dietro un nome come `default` o `sonnet`, se l'agente lo dice.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub resolved: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct EffortOption {
    pub id: String,
    pub name: String,
}

/// Comando o skill per il menu `/` (nome senza barra).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SlashCommand {
    pub name: String,
    pub description: String,
    /// Suggerimento sugli argomenti.
    pub hint: Option<String>,
    pub skill: bool,
    /// Funziona solo nel terminale: non va nel menu; scritto a mano si propone il terminale.
    pub terminal: bool,
}

// ---------- messaggi e passi ----------

/// Messaggio mandato all'agente.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct UserMessage {
    /// Lo assegna la conversazione all'invio.
    pub id: String,
    pub text: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub attachments: Vec<Attachment>,
    /// Chi lo manda, se non è l'utente («Compito da …» nelle deleghe).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    /// Quanti resoconti di deleghe porta, se è Spritzer che risveglia il delegante (#289).
    #[serde(skip_serializing_if = "no_reports")]
    pub reports: u32,
    /// Contesto che Spritzer aggiunge per il solo agente (le variabili «$env»): non si mostra e non
    /// si salva.
    #[serde(skip)]
    pub context: Option<String>,
}

fn no_reports(n: &u32) -> bool {
    *n == 0
}

impl UserMessage {
    pub fn text(text: impl Into<String>) -> Self {
        Self { text: text.into(), ..Self::default() }
    }
}

/// File allegato: il contenuto lo legge il motore al momento dell'invio.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Attachment {
    pub path: String,
    /// Tipo MIME (`image/png`).
    pub mime: String,
}

/// Punto di un file.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct FileRef {
    pub path: String,
    /// Riga, da 1.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line: Option<u32>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StepKind {
    Read,
    Search,
    Execute,
    Edit,
    Delete,
    Move,
    Fetch,
    /// Lavoro passato a un subagente dell'agente stesso.
    Task,
    /// Strumento MCP o altro strumento con un nome suo.
    Tool,
    /// Tipo che questa versione non conosce.
    #[default]
    #[serde(other)]
    Other,
}

/// Uso di uno strumento.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Step {
    pub id: String,
    pub kind: StepKind,
    /// Su cosa lavora: comando, nome del file, testo cercato, `server/strumento`.
    pub title: String,
    /// Descrizione o parametri per esteso.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<FileRef>,
    /// Passo [`StepKind::Task`] dentro cui avviene, se è di un subagente.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    /// Di un [`StepKind::Task`]: tipo di agente avviato (`Explore`, `general-purpose`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
    /// Di un [`StepKind::Task`]: modello con cui lavora il subagente.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
}

impl Step {
    /// Tipo di agente e modello di un subagente, «Explore · claude-haiku-5-5»; `None` se l'agente
    /// non dice né l'uno né l'altro.
    pub fn who(&self) -> Option<String> {
        let parts: Vec<&str> = [&self.agent, &self.model].into_iter().flatten().map(String::as_str).filter(|p| !p.is_empty()).collect();
        (!parts.is_empty()).then(|| super::visible(&parts.join(" · ")))
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StepStatus {
    #[default]
    Running,
    Done,
    Failed,
    /// Rifiutato dall'utente.
    Denied,
    Interrupted,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChangeKind {
    Add,
    #[default]
    Modify,
    Delete,
    /// Spostato o rinominato: il percorso nuovo.
    Rename(String),
}

/// Modifica a un file, proposta (in un permesso) o fatta.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct FileChange {
    /// Una modifica con lo stesso id sostituisce la precedente.
    pub id: String,
    /// Passo che l'ha fatta.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub step: Option<String>,
    pub path: String,
    pub kind: ChangeKind,
    pub diff: FileDiff,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TodoStatus {
    #[default]
    Pending,
    Active,
    Done,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Todo {
    pub text: String,
    pub status: TodoStatus,
}

/// Consumo. In un evento i campi assenti lasciano il valore di prima.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Usage {
    /// Token prodotti nel turno in corso.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub turn_tokens: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub context_used: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub context_window: Option<u64>,
    /// Costo della sessione in dollari, se l'agente lo dichiara.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cost_usd: Option<f64>,
    /// Limiti dell'abbonamento.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub limits: Vec<UsageLimit>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct UsageLimit {
    /// Finestra del limite (`5h`, `7d`).
    pub name: String,
    pub used_percent: f64,
    /// Millisecondi Unix.
    pub resets_at: Option<u64>,
}

// ---------- errori ----------

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorKind {
    /// Eseguibile non trovato.
    NotInstalled,
    /// Versione troppo vecchia per questa conversazione.
    Version,
    /// Accesso mancante o scaduto.
    Auth,
    /// Limite di utilizzo raggiunto.
    Limit,
    /// Risposta che Spritzer non capisce: il formato è cambiato.
    Protocol,
    /// Processo non partito o terminato da solo.
    Process,
    /// La sessione da riprendere non esiste più.
    SessionLost,
    /// L'utente non ha ancora detto di fidarsi della cartella.
    Untrusted,
    #[default]
    #[serde(other)]
    Other,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ChatError {
    pub kind: ErrorKind,
    /// Frase per l'utente.
    pub message: String,
    /// Testo tecnico (stderr, risposta grezza).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

impl ChatError {
    pub fn new(kind: ErrorKind, message: impl Into<String>) -> Self {
        Self { kind, message: message.into(), detail: None }
    }

    pub fn detail(mut self, detail: impl Into<String>) -> Self {
        self.detail = Some(detail.into()).filter(|d: &String| !d.trim().is_empty());
        self
    }

    /// Si risolve aprendo l'agente nel terminale (`/login`, aggiornamento).
    pub fn needs_terminal(&self) -> bool {
        matches!(self.kind, ErrorKind::Auth | ErrorKind::Version)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TurnEnd {
    Completed,
    Interrupted,
    #[serde(other)]
    Failed,
}

// ---------- risposte ----------

/// Risposta a una richiesta dell'agente. Non esiste «consenti sempre»: quello lo ricorda la
/// conversazione ([`Rule`]) e all'agente si risponde ogni volta «consenti una volta», perché
/// alcuni salverebbero la regola per tutto il progetto.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "reply", rename_all = "snake_case")]
pub enum Reply {
    /// Permesso: consenti questa volta.
    Allow,
    /// Permesso: consenti questa volta e, in questa conversazione, anche tutte le richieste di
    /// permesso successive. Lo stato vive nella conversazione: all'agente si risponde `Allow`.
    AllowAll,
    /// Domanda: una risposta per ogni domanda, nello stesso ordine.
    Answers { answers: Vec<Answer> },
    /// Piano: approvato, si prosegue con questa modalità.
    Approve { mode: PermissionMode },
    /// Permesso rifiutato, domanda lasciata senza risposta o piano da rivedere, con
    /// l'eventuale indicazione su cosa fare invece.
    Deny {
        #[serde(default)]
        message: Option<String>,
    },
}

// ---------- eventi e comandi ----------

/// Cosa succede in una conversazione. Li produce il motore, tranne quelli segnati *(locale)*, che
/// nascono dalle azioni dell'utente e li produce la [`Conversation`](super::Conversation).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ChatEvent {
    /// Dati della sessione; i campi assenti lasciano il valore di prima.
    Session {
        /// Id con cui l'agente la riprende.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        title: Option<String>,
        /// Versione dell'agente.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        version: Option<String>,
    },
    /// Modelli, modalità e capacità (sostituisce l'elenco di prima).
    Options { options: AgentOptions },
    /// Comandi e skill (sostituisce l'elenco di prima).
    Commands { commands: Vec<SlashCommand> },
    /// Modello, livello o modalità in uso; i campi assenti restano com'erano.
    Selected {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        model: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        effort: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        mode: Option<PermissionMode>,
    },

    /// *(locale)* Messaggio mandato all'agente: comincia un turno.
    User { message: UserMessage },
    /// *(locale)* Messaggio messo in coda, o modificato se l'id c'è già.
    Queued { message: UserMessage },
    /// *(locale)* Messaggio tolto dalla coda.
    Unqueued { id: String },

    /// L'agente lavora. Serve solo per i turni che comincia da sé: quelli dell'utente cominciano
    /// con `User`.
    TurnStarted,
    /// Pezzo di risposta in Markdown, da aggiungere al blocco `item`.
    Text { item: String, text: String },
    /// Blocco finito; `text`, se c'è, è il testo intero e sostituisce i pezzi.
    TextDone {
        item: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        text: Option<String>,
    },
    /// Pezzo di ragionamento (anche vuoto, se l'agente dice solo che sta ragionando).
    Thinking {
        item: String,
        #[serde(default)]
        text: String,
    },
    ThinkingDone {
        item: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        text: Option<String>,
    },
    /// Passo cominciato, o aggiornato se l'id c'è già.
    Step { step: Step },
    /// Modello di un subagente, saputo dopo che il suo passo è cominciato.
    StepModel { id: String, model: String },
    /// Uscita di un passo in corso: da aggiungere, o intera con `replace`.
    StepOutput {
        id: String,
        text: String,
        #[serde(default)]
        replace: bool,
    },
    StepDone {
        id: String,
        status: StepStatus,
        /// Esito in breve («27 test passati»).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        summary: Option<String>,
        /// Uscita intera: sostituisce quella arrivata a pezzi.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        output: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        exit_code: Option<i32>,
    },
    /// Modifica fatta a un file.
    File { change: FileChange },

    /// *(locale)* Scheda di una delega a un agente del progetto (#262): creata o aggiornata per
    /// `card.id`. Si salva con i messaggi della conversazione delegante.
    Delegate { card: DelegateCard },

    /// L'agente aspetta un permesso.
    Permission { request: PermissionRequest },
    /// L'agente aspetta la risposta a una o più domande.
    Question { request: QuestionRequest },
    /// L'agente propone un piano e aspetta l'approvazione.
    Plan { request: PlanRequest },
    /// Richiesta chiusa. *(locale)* con `reply`; senza, l'ha ritirata l'agente.
    Answered {
        id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reply: Option<Reply>,
        /// «Consenti sempre» scelto dall'utente con questa risposta.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        rule: Option<Rule>,
        /// Risposta data da una regola già scelta, senza chiedere.
        #[serde(default)]
        auto: bool,
    },

    /// Elenco delle cose da fare (sostituisce quello di prima).
    Todos { items: Vec<Todo> },
    Usage { usage: Usage },
    /// Avviso passeggero dell'agente («Riassumo la conversazione»); `None` lo toglie.
    Status {
        #[serde(default)]
        text: Option<String>,
    },
    /// Errore da mostrare. Non chiude il turno: quello lo fa `TurnEnded` o `Exited`.
    Error { error: ChatError },
    TurnEnded { end: TurnEnd },
    /// Il processo dell'agente è terminato da solo.
    Exited {
        #[serde(default)]
        code: Option<i32>,
        /// Ultime righe di stderr.
        #[serde(default, skip_serializing_if = "String::is_empty")]
        stderr: String,
    },
}

/// Cosa la conversazione chiede al motore.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ChatCommand {
    /// Comincia un turno.
    Send { message: UserMessage },
    /// Ferma il turno. Il motore chiude anche le richieste in sospeso e poi manda `TurnEnded`.
    Interrupt,
    Answer { id: String, reply: Reply },
    /// Dal messaggio dopo. Se l'agente non accetta, il motore manda `Selected` con il valore vero.
    SetModel { model: String },
    SetEffort { effort: String },
    SetMode { mode: PermissionMode },
    /// Comando con la barra che il motore esegue fuori dai turni (`/btw`, `/mcp`, `/skills`): non è
    /// un messaggio e non va in coda.
    Aside { text: String },
}

// ---------- registrazione ----------

/// Evento con il momento in cui è arrivato: una riga dei file registrati.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Recorded {
    /// Millisecondi Unix (nelle registrazioni di prova conta solo la differenza fra le righe).
    pub at: u64,
    pub event: ChatEvent,
}

impl Recorded {
    /// Riga JSON senza a capo.
    pub fn to_line(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }

    /// `None` se la riga è vuota, tronca o di un tipo sconosciuto.
    pub fn from_line(line: &str) -> Option<Self> {
        serde_json::from_str(line.trim()).ok()
    }

    /// Eventi di un file registrato; le righe non valide si saltano.
    pub fn parse(text: &str) -> Vec<Self> {
        text.lines().filter_map(Self::from_line).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recorded_line_round_trips() {
        let events = [
            ChatEvent::TurnStarted,
            ChatEvent::Text { item: "m1".into(), text: "riga\n«due»".into() },
            ChatEvent::File {
                change: FileChange {
                    id: "f".into(),
                    path: "a.rs".into(),
                    kind: ChangeKind::Rename("b.rs".into()),
                    diff: FileDiff::from_texts("x\n", "y\n"),
                    ..Default::default()
                },
            },
            ChatEvent::Answered { id: "p".into(), reply: Some(Reply::Deny { message: None }), rule: None, auto: false },
            ChatEvent::Answered { id: "a".into(), reply: Some(Reply::AllowAll), rule: None, auto: false },
            ChatEvent::Selected { model: None, effort: None, mode: Some(PermissionMode::AcceptEdits) },
        ];
        for event in events {
            let r = Recorded { at: 5, event };
            let line = r.to_line();
            assert!(!line.contains('\n'), "{line}");
            assert_eq!(Recorded::from_line(&line), Some(r));
        }
    }

    #[test]
    fn unknown_types_and_broken_lines_are_skipped() {
        let text = concat!(
            "{\"at\":1,\"event\":{\"type\":\"turn_started\",\"futuro\":true}}\n",
            "{\"at\":2,\"event\":{\"type\":\"ologramma\"}}\n",
            "non json\n\n",
            "{\"at\":3,\"event\":{\"type\":\"step\",\"step\":{\"id\":\"s\",\"kind\":\"teletrasporto\"}}}\n",
            "{\"at\":4,\"event\":{\"type\":\"te",
        );
        let got = Recorded::parse(text);
        assert_eq!(got.len(), 2);
        assert_eq!(got[0].event, ChatEvent::TurnStarted);
        let ChatEvent::Step { step } = &got[1].event else { panic!("{:?}", got[1]) };
        assert_eq!(step.kind, StepKind::Other);
    }

    #[test]
    fn engines_have_stable_ids() {
        for e in Engine::ALL {
            assert_eq!(Engine::from_id(e.id()), Some(e));
            assert_eq!(serde_json::to_value(e).unwrap(), e.id());
        }
        assert_eq!(Engine::from_id("gemini"), None);
    }

    #[test]
    fn only_login_and_version_errors_need_the_terminal() {
        assert!(ChatError::new(ErrorKind::Auth, "x").needs_terminal());
        assert!(!ChatError::new(ErrorKind::Limit, "x").needs_terminal());
        assert_eq!(ChatError::new(ErrorKind::Other, "x").detail("  ").detail, None);
    }
}
