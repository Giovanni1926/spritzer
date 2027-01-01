//! Workspace (tab legata a una cartella), programmi da avviare nelle nuove shell, voci del menu `▾`
//! della barra delle tab e sidebar (espansa/compressa).

use crate::entity::chat::Engine;
use crate::entity::config::Config;
use crate::entity::layout::{Axis, Layout, PaneId, Rect};
use crate::boundary::platform::gfx::{Draw, hex};
use crate::entity::theme::Theme;
use crate::boundary::system::programs::Launchable;
use crate::boundary::ui::es;
use crate::boundary::ui::icons::Icon;
use crate::boundary::ui::menu::{Menu, MenuItem};
use crate::boundary::ui::{structure, widgets};
use crate::entity::geom::Color;
use crate::entity::style::glyph::{self, Size, Zone};
use crate::entity::style;
use crate::entity::chat::agents::{self, AgentId, AgentItem, AgentKind};
use crate::entity::chat::{Conversation, items, visible};
use crate::entity::i18n::tr;
use crate::entity::subagent::{SubStatus, Subagent, agent_sub_status};

/// Chiave effimera di un workspace per legare i pane ai comandi dei terminali (#163).
fn new_tab_key() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(1);
    format!("ws-{}", NEXT.fetch_add(1, Ordering::Relaxed))
}

/// Un workspace: una tab con il suo layout di pane e la sua cartella.
#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct Tab {
    /// Chiave stabile del workspace in questa sessione (non si salva: si rigenera al riavvio).
    #[serde(skip_serializing, skip_deserializing, default = "new_tab_key")]
    pub key: String,
    pub name: String,
    pub layout: Layout,
    /// Cartella del workspace: le nuove shell aperte con `+` partono da qui.
    #[serde(default)]
    pub cwd: String,
    /// Workspace aperto in un worktree git (vedi `src/boundary/system/git.rs`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worktree: Option<crate::boundary::system::git::WorktreeTag>,
    /// Terminali del workspace in background, fuori dalla pagina (inviati dall'utente o oltre il
    /// limite `max_panes`): restano come tab nella barra in alto; un click li riporta nella pagina.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub parked: Vec<PaneId>,
    /// Riquadro dei terminali in background: la foglia del layout che mostra uno di loro (questo
    /// id), con piccole tab nell'intestazione per passare agli altri in `parked`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deck: Option<PaneId>,
    /// Tab dei documenti che l'explorer aveva aperte in questo workspace quando si è passati a
    /// un altro (con la loro vista e quella a vista): si riaprono al ritorno. Solo in memoria, non
    /// finisce in `layout.json`.
    #[serde(skip)]
    pub docs: crate::entity::doc_tabs::DocSet,
    /// Impostazioni del workspace (codifica predefinita…); assenti nei layout vecchi.
    #[serde(default, skip_serializing_if = "crate::entity::workspace_settings::WorkspaceSettings::is_empty")]
    pub settings: crate::entity::workspace_settings::WorkspaceSettings,
}

impl Tab {
    pub fn new(name: String, layout: Layout, cwd: String) -> Self {
        Self { key: new_tab_key(), name, layout, cwd, worktree: None, parked: Vec::new(), deck: None, docs: Default::default(), settings: Default::default() }
    }

    /// Ricorda le tab dei documenti aperte (insieme vuoto = nessuna).
    pub fn remember_docs(&mut self, docs: crate::entity::doc_tabs::DocSet) {
        self.docs = docs;
    }

    /// Le tab ricordate, da riaprire: le toglie dalla memoria.
    pub fn take_docs(&mut self) -> crate::entity::doc_tabs::DocSet {
        std::mem::take(&mut self.docs)
    }

    /// Invia in background il terminale `id` della pagina: lascia il layout (il fratello prende
    /// il suo posto; se era l'ultimo il layout diventa la foglia `placeholder` senza terminale) e
    /// passa fra quelli in tab. Se era nel riquadro, il riquadro sparisce e lui torna primo fra
    /// quelli in background. False se `id` non è nella pagina.
    pub fn send_to_background(&mut self, id: PaneId, placeholder: PaneId) -> bool {
        if !self.layout.contains(id) {
            return false;
        }
        if !self.layout.close(id) {
            self.layout = Layout::new(placeholder);
        }
        if self.deck == Some(id) {
            self.deck = None;
            self.parked.insert(0, id);
        } else {
            self.parked.push(id);
        }
        true
    }

    /// Il riquadro punta a una foglia che non c'è più (sostituita, chiusa): non è più un riquadro.
    pub fn fix_deck(&mut self) {
        if self.deck.is_some_and(|d| !self.layout.contains(d)) {
            self.deck = None;
        }
    }

    /// Piccole tab del riquadro: il terminale mostrato e quelli in background, in ordine di
    /// creazione (stabile mentre si passa dall'uno all'altro). Vuoto se il riquadro non c'è.
    pub fn deck_tabs(&self) -> Vec<PaneId> {
        let Some(d) = self.deck else { return Vec::new() };
        let mut v: Vec<PaneId> = std::iter::once(d).chain(self.parked.iter().copied()).collect();
        v.sort_by_key(|p| p.0);
        v
    }

    /// Nel riquadro passa al terminale in background `other`: prende la foglia del riquadro e
    /// quello mostrato torna in background nella stessa posizione. True se fatto.
    pub fn deck_switch(&mut self, other: PaneId) -> bool {
        let Some(d) = self.deck else { return false };
        let Some(i) = self.parked.iter().position(|p| *p == other) else { return false };
        if !self.layout.replace_pane(d, other) {
            return false;
        }
        self.parked[i] = d;
        self.deck = Some(other);
        true
    }

    /// Scambia il terminale in background `other` con quello che ha il focus nella pagina: `other`
    /// prende la sua foglia (stessa posizione e dimensione) e il focus; il terminale uscito va in
    /// background nella posizione che `other` lasciava libera. Se la foglia col focus era quella
    /// del riquadro, il riquadro segue `other`. Restituisce il terminale uscito; `None` (nulla
    /// cambia) se `other` non è in background o il focus non è su una foglia della pagina.
    pub fn swap_focused(&mut self, other: PaneId) -> Option<PaneId> {
        let out = self.layout.focus;
        self.swap_paged(out, other)
    }

    /// Scambia il terminale della pagina `out` con quello in background `other`: `other` prende
    /// la foglia di `out` (stessa posizione e dimensione) e il focus; `out` va in background nella
    /// posizione che `other` lasciava libera. Se la foglia di `out` era quella del riquadro, il
    /// riquadro segue `other`. Restituisce `out`; `None` (nulla cambia) se `other` non è in
    /// background o `out` non è una foglia della pagina.
    pub fn swap_paged(&mut self, out: PaneId, other: PaneId) -> Option<PaneId> {
        let i = self.parked.iter().position(|p| *p == other)?;
        if out == other || !self.layout.replace_pane(out, other) {
            return None;
        }
        self.parked[i] = out;
        if self.deck == Some(out) {
            self.deck = Some(other);
        }
        self.layout.focus = other;
        Some(out)
    }

    /// Tutti i terminali del workspace: quelli nella pagina (ordine di layout), poi quelli in tab.
    pub fn all_panes(&self) -> Vec<PaneId> {
        let mut v = self.layout.panes();
        v.extend(self.parked.iter().copied());
        v
    }

    pub fn contains(&self, id: PaneId) -> bool {
        self.layout.contains(id) || self.parked.contains(&id)
    }

    /// Toglie un terminale in tab. True se c'era.
    pub fn unpark(&mut self, id: PaneId) -> bool {
        let n = self.parked.len();
        self.parked.retain(|p| *p != id);
        self.parked.len() != n
    }

    /// Workspace vero (con nome o cartella), anche senza terminali. Il segnaposto della
    /// schermata vuota non lo è: nome e cartella vuoti, layout con un id senza terminale.
    pub fn is_real(&self) -> bool {
        !self.name.is_empty() || !self.cwd.is_empty()
    }

    /// Il workspace va tenuto (elenchi, salvataggio): è vero o ha almeno un terminale vivo.
    pub fn keep(&self, live: impl Fn(PaneId) -> bool) -> bool {
        self.is_real() || self.all_panes().into_iter().any(live)
    }

    /// Ha almeno un terminale vivo (nella pagina o in tab)?
    pub fn has_live(&self, live: impl Fn(PaneId) -> bool) -> bool {
        self.all_panes().into_iter().any(live)
    }

    /// Toglie il terminale `id` (già terminato). In tab sparisce solo dalla barra; nella pagina
    /// il fratello prende il suo posto; se era l'ultimo della pagina entra il primo di quelli in
    /// tab (restituito, va ridisegnato); se era l'ultimo del workspace il layout diventa una
    /// foglia `placeholder` senza terminale e il workspace resta, vuoto.
    /// Se `id` era nel riquadro dei terminali in background, il riquadro passa al primo di quelli
    /// rimasti (restituito, va ridisegnato) o sparisce.
    pub fn drop_pane(&mut self, id: PaneId, placeholder: PaneId) -> Option<PaneId> {
        if self.deck == Some(id) {
            if !self.parked.is_empty() {
                let next = self.parked.remove(0);
                self.layout.replace_pane(id, next);
                self.deck = Some(next);
                return Some(next);
            }
            self.deck = None;
        }
        if self.unpark(id) || self.layout.close(id) {
            return None;
        }
        if !self.layout.contains(id) {
            return None;
        }
        if self.parked.is_empty() {
            self.layout = Layout::new(placeholder);
            None
        } else {
            let next = self.parked.remove(0);
            self.layout = Layout::new(next);
            Some(next)
        }
    }

    /// Dopo la riapertura: toglie i terminali che non sono ripartiti (`live` falso). Se nella
    /// pagina non ne resta nessuno entra il primo in tab, altrimenti il layout diventa la foglia
    /// `placeholder`. True se il workspace va tenuto (vero o con terminali vivi).
    pub fn settle_restored(&mut self, live: impl Fn(PaneId) -> bool, placeholder: PaneId) -> bool {
        self.parked.retain(|p| live(*p));
        for p in self.layout.panes() {
            if !live(p) {
                self.layout.close(p);
            }
        }
        if !self.layout.panes().into_iter().any(&live) {
            self.layout = if self.parked.is_empty() { Layout::new(placeholder) } else { Layout::new(self.parked.remove(0)) };
        }
        if !self.layout.contains(self.layout.focus) {
            self.layout.focus = self.layout.panes()[0];
        }
        self.fix_deck();
        self.keep(live)
    }
}

/// Programma da avviare in una nuova shell (salvato per pane in `layout.json`).
/// Le varianti senza dati si salvano come stringa (`"claude"`), le altre come oggetto
/// (`{"wsl":"Ubuntu"}`): i layout salvati prima di WSL e template si leggono uguali.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Program {
    #[default]
    Shell,
    /// Bash di Git for Windows (`bash.exe --login -i`).
    GitBash,
    Claude,
    Codex,
    OpenCode,
    Copilot,
    /// Antigravity CLI (`agy`).
    Antigravity,
    /// Shell WSL nella distribuzione indicata.
    Wsl(String),
    /// Sandbox Linux: Alpine nel kernel Linux in WebAssembly di unkernel, eseguito nel WebView2
    /// dell'app, con la cartella del pane montata in sola lettura su `/work`.
    Sandbox,
    /// Template del launcher (src/entity/config.rs): comando eseguito con cmd /c.
    Template { name: String, command: String },
    /// Connessione SSH di nome indicato (salvata in `config.toml` o alias di `~/.ssh/config`):
    /// `ssh` con gli argomenti della connessione (src/entity/ssh.rs).
    Ssh(String),
    /// Connessione SQL salvata di nome indicato: il comando `spritzer-sql` della connessione
    /// («Apri nel terminale», src/boundary/system/sql.rs).
    Sql(String),
    /// Sessione esistente di un agente ripresa dalla sezione SESSIONI dell'explorer
    /// (src/boundary/system/sessions.rs): `agent` è `"claude"`, `"codex"`, `"opencode"`, `"copilot"` o
    /// `"antigravity"`; con `fork` si apre una
    /// sessione nuova che parte da quella.
    Resume { agent: String, id: String, fork: bool },
    /// Conversazione con un agente, disegnata da Spritzer: non ha un terminale e il processo parte
    /// al primo messaggio (src/control/app/chat_glue.rs). In `layout.json` è `{"chat":"claude"}`
    /// nel campo `program_ext` (src/boundary/system/persist.rs).
    Chat(Engine),
}

impl Program {
    /// Come va salvato in `layout.json`: un fork si salva come agente semplice (rilanciarlo al
    /// riavvio creerebbe un nuovo fork ogni volta); una ripresa si salva com'è.
    pub fn persisted(&self) -> Program {
        match self {
            Program::Resume { agent, fork: true, .. } if agent == "codex" => Program::Codex,
            Program::Resume { agent, fork: true, .. } if agent == "opencode" => Program::OpenCode,
            Program::Resume { agent, fork: true, .. } if agent == "copilot" => Program::Copilot,
            Program::Resume { agent, fork: true, .. } if agent == "antigravity" => Program::Antigravity,
            Program::Resume { fork: true, .. } => Program::Claude,
            p => p.clone(),
        }
    }

    /// Riga di comando da avviare nella ConPTY nella cartella `cwd`. Claude, Codex e i template
    /// passano da `cmd.exe /d /s /c`, così funzionano anche gli shim `.cmd` di npm; con un
    /// comando vuoto si apre la shell.
    pub fn command_line(&self, config: &Config, cwd: &str) -> String {
        let cmd = match self {
            Program::Shell => String::new(),
            Program::GitBash => {
                let bash = crate::boundary::system::programs::detected().and_then(|d| d.git_bash.clone());
                let exe = bash.map(|p| crate::boundary::system::programs::quote_arg(&p.to_string_lossy())).unwrap_or_else(|| "bash.exe".into());
                return if config.shell_integration {
                    crate::boundary::system::programs::git_bash_command(&exe)
                } else {
                    format!("{exe} --login -i")
                };
            }
            Program::Claude => crate::boundary::system::programs::agent_command(config.claude_command.trim(), "claude"),
            Program::Codex => crate::boundary::system::programs::agent_command(config.codex_command.trim(), "codex"),
            Program::OpenCode => crate::boundary::system::programs::agent_command(config.opencode_command.trim(), "opencode"),
            Program::Copilot => crate::boundary::system::programs::agent_command(config.copilot_command.trim(), "copilot"),
            Program::Antigravity => crate::boundary::system::programs::agent_command(config.antigravity_command.trim(), "antigravity"),
            Program::Wsl(distro) => return crate::boundary::system::programs::wsl_command(distro, cwd),
            // Nessun terminale: il motore si avvia per conto suo.
            Program::Chat(_) => return String::new(),
            // Nessun processo: la sandbox gira nel WebView2 (src/boundary/platform/win32/sandbox).
            Program::Sandbox => return "Linux sandbox (unkernel)".into(),
            Program::Template { command, .. } => command.trim().to_string(),
            Program::Ssh(name) => return crate::boundary::system::ssh::command_line(&config.ssh, name),
            Program::Sql(name) => sql_terminal_command(config, name),
            Program::Resume { agent, id, fork } => resume_command(config, agent, id, *fork),
        };
        if !cmd.is_empty() {
            return crate::control::pty::cmd_line(&cmd);
        }
        let line = match config.shell_command.trim() {
            "" => crate::control::pty::default_shell(),
            s => s.to_string(),
        };
        if config.shell_integration {
            crate::boundary::system::programs::with_shell_integration(&line)
        } else {
            line
        }
    }

    /// Comando configurato (primo elemento) e chiave di `config.toml` da correggere se il
    /// comando non si trova (`claude_command`, `codex_command`, …). `None` per shell e sandbox.
    pub fn missing_command(&self, config: &Config) -> Option<(String, Option<&'static str>)> {
        let first = |s: &str| crate::boundary::system::programs::first_token(s).to_string();
        let agent = |agent: &str| match agent {
            "codex" => (first(&config.codex_command), Some("codex_command")),
            "opencode" => (first(&config.opencode_command), Some("opencode_command")),
            "copilot" => (first(&config.copilot_command), Some("copilot_command")),
            "antigravity" => (first(&config.antigravity_command), Some("antigravity_command")),
            _ => (first(&config.claude_command), Some("claude_command")),
        };
        Some(match self {
            Program::Shell | Program::Sandbox | Program::Chat(_) => return None,
            Program::Claude => agent("claude"),
            Program::Codex => agent("codex"),
            Program::OpenCode => agent("opencode"),
            Program::Copilot => agent("copilot"),
            Program::Antigravity => agent("antigravity"),
            Program::Resume { agent: a, .. } => agent(a),
            Program::Template { command, .. } => (first(command), None),
            Program::GitBash | Program::Wsl(_) | Program::Ssh(_) | Program::Sql(_) => (first(&self.command_line(config, "")), None),
        })
    }

    /// Nome dell'app per il riconoscimento degli agenti quando il programma non invia OSC 7501.
    pub fn app(&self) -> Option<&'static str> {
        match self {
            Program::Shell | Program::GitBash | Program::Wsl(_) | Program::Sandbox => None,
            Program::Claude => Some("claude-code"),
            Program::Codex => Some("codex"),
            Program::OpenCode => Some("opencode"),
            Program::Copilot => Some("copilot"),
            Program::Antigravity => Some("antigravity"),
            Program::Template { command, .. } => crate::boundary::system::programs::app_from_command(command),
            Program::Ssh(_) | Program::Sql(_) => None,
            Program::Resume { agent, .. } if agent == "codex" => Some("codex"),
            Program::Resume { agent, .. } if agent == "opencode" => Some("opencode"),
            Program::Resume { agent, .. } if agent == "copilot" => Some("copilot"),
            Program::Resume { agent, .. } if agent == "antigravity" => Some("antigravity"),
            Program::Resume { .. } => Some("claude-code"),
            Program::Chat(engine) => Some(match engine {
                Engine::Claude => "claude-code",
                other => other.id(),
            }),
        }
    }

    /// Un agente (Claude Code, Codex, …): nel menu «Nuova shell qui» sta sotto «Agenti».
    pub fn is_agent(&self) -> bool {
        self.app().is_some()
    }

    /// Nome fisso dell'intestazione e della tab (al posto del titolo della console); un nome
    /// scelto dall'utente vince. Per SSH il nome della connessione.
    pub fn label(&self) -> Option<&str> {
        match self {
            Program::Sandbox => Some("Linux sandbox"),
            Program::Ssh(name) | Program::Sql(name) => Some(name),
            _ => None,
        }
    }
}

/// Riga di comando per «Apri nel terminale» sulla connessione SQL `name`: l'eventuale override
/// scritto in `cli` così com'è, altrimenti una shell PowerShell che esegue il comando
/// `spritzer-sql` della connessione e resta aperta (`-NoExit`). Vuota se la connessione non c'è.
fn sql_terminal_command(config: &Config, name: &str) -> String {
    let Some(c) = config.sql.find(name) else { return String::new() };
    if !c.cli.trim().is_empty() {
        return c.cli.trim().to_string();
    }
    let script = crate::boundary::system::sql::spritzer_cli_script(name);
    format!("{} -NoExit -Command \"{script}\"", crate::control::pty::default_shell())
}

/// Argomenti che riprendono l'ultima sessione della cartella (id vuoto in `Program::Resume`: il
/// riavvio per le variabili cambiate non ha trovato la sessione del pane).
pub fn continue_args(agent: &str) -> &'static str {
    match agent {
        "codex" => "resume --last",
        _ => "--continue",
    }
}

/// Riga di comando che riprende (o, con `fork`, duplica) la sessione `id` dell'agente:
/// `claude --resume <id> [--fork-session]`, `codex resume|fork <id>`, `agy --conversation <id>`. Con l'id vuoto riprende
/// l'ultima sessione della cartella ([`continue_args`]); vuota (= shell) se l'id non è valido.
fn resume_command(config: &Config, agent: &str, id: &str, fork: bool) -> String {
    use crate::boundary::system::programs::{agent_command, quote_arg};
    if id.is_empty() && !fork {
        let base = match agent {
            "codex" => agent_command(config.codex_command.trim(), "codex"),
            "opencode" => agent_command(config.opencode_command.trim(), "opencode"),
            "copilot" => agent_command(config.copilot_command.trim(), "copilot"),
            "antigravity" => agent_command(config.antigravity_command.trim(), "antigravity"),
            _ => agent_command(config.claude_command.trim(), "claude"),
        };
        return format!("{base} {}", continue_args(agent));
    }
    if !crate::boundary::system::sessions::valid_id(id) {
        return String::new();
    }
    let id = quote_arg(id);
    match agent {
        "codex" => {
            let base = agent_command(config.codex_command.trim(), "codex");
            format!("{base} {} {id}", if fork { "fork" } else { "resume" })
        }
        "opencode" => {
            let base = agent_command(config.opencode_command.trim(), "opencode");
            format!("{base} --session {id}{}", if fork { " --fork" } else { "" })
        }
        "copilot" => {
            let base = agent_command(config.copilot_command.trim(), "copilot");
            format!("{base} --resume={id}")
        }
        // `agy` non ha un fork: si riprende la conversazione.
        "antigravity" => {
            let base = agent_command(config.antigravity_command.trim(), "antigravity");
            format!("{base} --conversation {id}")
        }
        _ => {
            let base = agent_command(config.claude_command.trim(), "claude");
            format!("{base} --resume {id}{}", if fork { " --fork-session" } else { "" })
        }
    }
}

/// Nome di default di un workspace: il nome della cartella, altrimenti il primo numero libero.
pub fn default_name(cwd: &str, existing: &[&str]) -> String {
    let base = basename(cwd);
    if !base.is_empty() {
        return base.to_string();
    }
    (1..).map(|n: u32| n.to_string()).find(|n| !existing.contains(&n.as_str())).unwrap_or_default()
}

/// Asse dello split per una nuova shell: pane più largo che alto → affiancati (verticale).
pub fn split_axis(w: f32, h: f32) -> Axis {
    if w > h { Axis::Vertical } else { Axis::Horizontal }
}

/// Migrazione: cartella mancante = cartella del primo pane, altrimenti la home.
pub fn fill_cwd(tab: &mut Tab, first_pane_cwd: Option<&str>, home: &str) {
    if tab.cwd.is_empty() {
        tab.cwd = first_pane_cwd.filter(|c| !c.is_empty()).unwrap_or(home).to_string();
    }
}

pub fn home() -> String {
    std::env::var("USERPROFILE").unwrap_or_else(|_| "C:\\".into())
}

pub fn basename(path: &str) -> &str {
    let p = path.trim_end_matches(['\\', '/']);
    p.rsplit(['\\', '/']).next().unwrap_or(p)
}

/// Cartella abbreviata per la sidebar: home → `~`, percorsi lunghi → `…\penultima\ultima`.
pub fn short_path(path: &str, home: &str) -> String {
    let path = path.trim_end_matches(['\\', '/']);
    let mut s = path.to_string();
    if !home.is_empty() && path.len() >= home.len() && path[..home.len()].eq_ignore_ascii_case(home) {
        let rest = &path[home.len()..];
        if rest.is_empty() || rest.starts_with(['\\', '/']) {
            s = format!("~{rest}");
        }
    }
    let parts: Vec<&str> = s.split(['\\', '/']).collect();
    if parts.len() > 3 {
        s = format!("…\\{}\\{}", parts[parts.len() - 2], parts[parts.len() - 1]);
    }
    s
}

/// Tab della barra superiore che stanno nello spazio disponibile (logica comune con le tab dei
/// documenti del pannello dell'editor).
pub use crate::entity::doc_tabs::fit_tabs;

// ---------- menu `▾` ----------

/// Scelta fatta nel menu `▾`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MenuChoice {
    /// Nuova shell nel workspace attivo.
    Shell(Program),
    /// Conversazione nuova nel workspace attivo.
    NewChat,
    /// Nuovo workspace: si sceglie prima la cartella, poi il programma.
    Workspace,
    /// Apre il popup di scelta del workspace attivo.
    PickWorkspace,
    /// Nuovo workspace in un worktree git nuovo (si chiede il nome del branch).
    NewWorktree,
    /// Nuovo workspace in un worktree esistente: indice nella lista passata a [`worktree_items`].
    OpenWorktree(usize),
}

const ID_WORKSPACE: u32 = 1;
const ID_PROGRAM: u32 = 10;
const ID_NEW_WORKTREE: u32 = 2;
const ID_PICK_WS: u32 = 3;
/// Nel menu del programma del nuovo workspace: nessun terminale (workspace vuoto).
const ID_NO_TERMINAL: u32 = 4;
const ID_NEW_CHAT: u32 = 5;
const ID_WORKTREE: u32 = 100;
/// Connessioni SSH: `ID_SSH` + indice nell'elenco di `ssh::launchables` (i worktree stanno sotto).
const ID_SSH: u32 = 10_000;
/// Voci di programma al massimo (gli id da `ID_PROGRAM` non devono arrivare a `ID_WORKTREE`).
const MAX_PROGRAMS: usize = (ID_WORKTREE - ID_PROGRAM) as usize;

/// Voci dei programmi avviabili (src/boundary/system/programs.rs) con icona; quelle non installate sono
/// disattivate con la nota «non installato». Più distribuzioni WSL vanno in un sottomenu.
/// L'id è `ID_PROGRAM` + indice nell'elenco di `programs::programs()`.
fn program_items(ssh: &[Launchable]) -> Vec<MenuItem> {
    let mut items = items_for(&crate::boundary::system::programs::programs());
    items.extend(ssh_items(ssh));
    items
}

/// Sottomenu «SSH» con le connessioni (`ssh` = `ssh::launchables`, gruppo in `note`): un sottomenu per gruppo, poi le connessioni senza
/// gruppo. Vuoto se non ce ne sono.
fn ssh_items(ssh: &[Launchable]) -> Vec<MenuItem> {
    use crate::boundary::system::programs::Group;
    let sub = group_items(ssh, Group::Ssh, Icon::Ssh);
    if sub.is_empty() { Vec::new() } else { vec![MenuItem::separator(), MenuItem::sub("SSH", sub).icon(Icon::Ssh)] }
}

/// Voci delle connessioni di tipo `kind` in `all`, un sottomenu per gruppo.
fn group_items(all: &[Launchable], kind: crate::boundary::system::programs::Group, icon: Icon) -> Vec<MenuItem> {
    let item = |i: usize| MenuItem::new(ID_SSH + i as u32, &all[i].label).shortcut(&all[i].detail).icon(all[i].icon.clone());
    let mut groups: Vec<(&str, Vec<MenuItem>)> = Vec::new();
    let mut loose = Vec::new();
    for (i, l) in all.iter().enumerate().filter(|(_, l)| l.group == kind) {
        if l.note.is_empty() {
            loose.push(item(i));
        } else if let Some((_, v)) = groups.iter_mut().find(|(g, _)| *g == l.note) {
            v.push(item(i));
        } else {
            groups.push((&l.note, vec![item(i)]));
        }
    }
    let mut sub: Vec<MenuItem> = groups.into_iter().map(|(g, v)| MenuItem::sub(g, v).icon(icon.clone())).collect();
    if !sub.is_empty() && !loose.is_empty() {
        sub.push(MenuItem::separator());
    }
    sub.extend(loose);
    sub
}

fn items_for(list: &[crate::boundary::system::programs::Launchable]) -> Vec<MenuItem> {
    use crate::boundary::system::programs::Group;
    let item = |i: usize, l: &crate::boundary::system::programs::Launchable, label: &str| {
        let it = MenuItem::new(ID_PROGRAM + i as u32, label).shortcut(&l.note).icon(l.icon.clone());
        if l.enabled { it } else { it.disabled() }
    };
    let list = &list[..list.len().min(MAX_PROGRAMS)];
    let wsl: Vec<usize> = (0..list.len()).filter(|&i| list[i].group == Group::Wsl).collect();
    // Raggruppate per tipo: prima le shell (con WSL), poi gli agenti; SSH resta in fondo.
    let base = |agents: bool| -> Vec<MenuItem> {
        list.iter()
            .enumerate()
            .filter(|(_, l)| l.group != Group::Wsl && l.program.is_agent() == agents)
            .map(|(i, l)| item(i, l, &l.label))
            .collect()
    };
    let mut items = vec![MenuItem::header("Shell")];
    items.extend(base(false));
    match wsl.as_slice() {
        [] => {}
        [i] => items.push(item(*i, &list[*i], &crate::boundary::system::programs::full_label(&list[*i]))),
        many => {
            let sub = many.iter().map(|&i| item(i, &list[i], &list[i].label)).collect();
            items.push(MenuItem::sub("WSL", sub).icon(crate::boundary::ui::icons::Icon::Distro(String::new())));
        }
    }
    let agents = base(true);
    if !agents.is_empty() {
        items.push(MenuItem::header("Agenti"));
        items.extend(agents);
    }
    items
}

fn program_from_id(id: u32) -> Option<Program> {
    let i = id.checked_sub(ID_PROGRAM)? as usize;
    if i >= MAX_PROGRAMS {
        return None;
    }
    crate::boundary::system::programs::programs().into_iter().nth(i).filter(|l| l.enabled).map(|l| l.program)
}

/// Menu `▾`: nuova shell (sottomenu con il programma, connessioni `ssh` comprese), nuova
/// conversazione e nuovo workspace da cartella.
pub fn plus_menu(ssh: &[Launchable]) -> Menu {
    Menu {
        items: vec![
            MenuItem::sub("Nuova shell qui", program_items(ssh)),
            MenuItem::new(ID_NEW_CHAT, "Nuova conversazione"),
            MenuItem::new(ID_WORKSPACE, "Nuovo workspace da cartella…"),
            MenuItem::separator(),
            MenuItem::new(ID_PICK_WS, "Scegli workspace…"),
        ],
    }
}

/// Voci worktree da aggiungere in fondo a `plus_menu` quando la cartella del workspace attivo
/// è in un repository git (`worktrees` = `git worktree list`, vuota se non è un repository).
pub fn worktree_items(worktrees: &[crate::boundary::system::git::Worktree]) -> Vec<MenuItem> {
    if worktrees.is_empty() {
        return Vec::new();
    }
    let list: Vec<MenuItem> = worktrees
        .iter()
        .enumerate()
        .map(|(i, w)| {
            let item = MenuItem::new(ID_WORKTREE + i as u32, &w.label());
            if w.bare || w.prunable || w.missing { item.disabled() } else { item }
        })
        .collect();
    vec![
        MenuItem::separator(),
        MenuItem::new(ID_NEW_WORKTREE, "Nuovo workspace in un worktree…"),
        MenuItem::sub("Apri worktree esistente", list),
    ]
}

/// Traduce l'id scelto in `plus_menu` (con le eventuali `worktree_items`); `ssh` come in `plus_menu`.
pub fn plus_choice(id: u32, ssh: &[Launchable]) -> Option<MenuChoice> {
    if id >= ID_SSH {
        return ssh_choice(id, ssh).map(MenuChoice::Shell);
    }
    if id == ID_WORKSPACE {
        return Some(MenuChoice::Workspace);
    }
    if id == ID_NEW_CHAT {
        return Some(MenuChoice::NewChat);
    }
    if id == ID_PICK_WS {
        return Some(MenuChoice::PickWorkspace);
    }
    if id == ID_NEW_WORKTREE {
        return Some(MenuChoice::NewWorktree);
    }
    if id >= ID_WORKTREE {
        return Some(MenuChoice::OpenWorktree((id - ID_WORKTREE) as usize));
    }
    program_from_id(id).map(MenuChoice::Shell)
}

/// Voce del launcher per una conversazione nuova.
pub fn chat_launchable(engine: Engine) -> Launchable {
    Launchable {
        program: Program::Chat(engine),
        label: crate::entity::i18n::tr("Nuova conversazione").into(),
        detail: String::new(),
        icon: crate::boundary::ui::icons::Icon::Chat,
        enabled: true,
        note: String::new(),
        cwd: None,
        group: crate::boundary::system::programs::Group::Base,
    }
}

/// Seconda scelta dopo la cartella: quale programma avviare nel nuovo workspace.
pub fn program_menu(folder: &str, ssh: &[Launchable]) -> Menu {
    let title = crate::entity::i18n::fill("Avvia in {}", &[basename(folder)]);
    let mut items = vec![MenuItem::new(0, &title).disabled(), MenuItem::separator()];
    items.extend(program_items(ssh));
    items.push(MenuItem::separator());
    items.push(MenuItem::new(ID_NO_TERMINAL, "Nessun terminale (solo workspace)"));
    Menu { items }
}

/// Traduce l'id scelto in `program_menu`: `Some(None)` = workspace senza terminali.
pub fn program_choice(id: u32, ssh: &[Launchable]) -> Option<Option<Program>> {
    if id == ID_NO_TERMINAL {
        return Some(None);
    }
    if id >= ID_SSH {
        return ssh_choice(id, ssh).map(Some);
    }
    program_from_id(id).map(Some)
}

fn ssh_choice(id: u32, ssh: &[Launchable]) -> Option<Program> {
    ssh.get(id.checked_sub(ID_SSH)? as usize).map(|l| l.program.clone())
}

// ---------- sidebar ----------

pub const SIDEBAR_W: f32 = 244.0;
pub const SIDEBAR_COLLAPSED_W: f32 = 44.0;
/// Limiti della colonna di sinistra espansa quando se ne trascina il bordo.
pub const LEFT_MIN_W: f32 = 160.0;
pub const LEFT_MAX_W: f32 = 600.0;

/// Larghezza della colonna di sinistra entro i limiti: 160–600 DIP e mai oltre metà finestra
/// (`win_w`, DIP); con una finestra stretta vale comunque il minimo.
pub fn clamp_left_w(w: f32, win_w: f32) -> f32 {
    let max = LEFT_MAX_W.min(win_w / 2.0).max(LEFT_MIN_W);
    let w = if w.is_finite() { w } else { crate::entity::config::DEFAULT_SIDEBAR_W };
    w.clamp(LEFT_MIN_W, max)
}

/// Doppio click sul bordo della colonna di sinistra: larghezza che mostra per intero il nome
/// più lungo (`needed`), entro i limiti; se la colonna è già così (`current`) torna a quella
/// predefinita.
pub fn fit_left_w(needed: f32, current: f32, win_w: f32) -> f32 {
    let target = clamp_left_w(needed, win_w);
    if (target - current).abs() < 1.0 {
        clamp_left_w(crate::entity::config::DEFAULT_SIDEBAR_W, win_w)
    } else {
        target
    }
}
const HEADER_H: f32 = style::SECTION_H;
/// Riga workspace espansa: nome, cartella, shell (la terza riga ospita anche il branch git).
pub const AGENT_ROW_H: f32 = style::AGENT_ROW_H;
/// Altezza di una riga workspace nella scelta (come la vecchia sidebar).
pub const WS_ROW_H: f32 = 60.0;
const COL_AGENT_H: f32 = 28.0;
/// Riga di un subagent sotto il suo agente.
pub const SUB_ROW_H: f32 = style::ROW_H;
/// Zona del pulsante ▸/▾ a destra della riga di un agente con subagent.
const FOLD_W: f32 = 30.0;
const SECTION_GAP: f32 = 14.0;
/// Larghezza della zona del pulsante «/» a destra dell'intestazione WORKSPACE.
const TOGGLE_W: f32 = 30.0;

/// Stato della colonna workspace. `collapsed` e le sezioni ripiegate sono salvati nel layout
/// (`persist::Saved::sidebar_ui`); `hidden` resta in `Saved::sidebar` per compatibilità.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct SidebarState {
    /// Compressa: solo iniziali, pallino di stato e numero di shell.
    pub collapsed: bool,
    pub ws_folded: bool,
    pub agents_folded: bool,
    /// Colonna di destra (agenti) ridotta a una striscia; indipendente da `collapsed`.
    pub agents_collapsed: bool,
    #[serde(skip)]
    pub hidden: bool,
}

impl SidebarState {
    /// Larghezza della colonna di destra (agenti): nascosta, striscia o normale.
    pub fn agents_width(self) -> f32 {
        if self.hidden {
            0.0
        } else if self.agents_collapsed {
            SIDEBAR_COLLAPSED_W
        } else {
            SIDEBAR_W
        }
    }

    /// Pulsante del pannello Agenti: riduce/espande solo quel pannello; se era nascosto lo mostra.
    pub fn toggle_agents_collapse(&mut self) {
        if self.hidden {
            self.hidden = false;
        } else {
            self.agents_collapsed = !self.agents_collapsed;
        }
    }

    #[cfg(test)]
    pub fn width(self) -> f32 {
        if self.hidden {
            0.0
        } else if self.collapsed {
            SIDEBAR_COLLAPSED_W
        } else {
            SIDEBAR_W
        }
    }

    /// `Ctrl+B s` e pulsante «/»: espansa <-> compressa; se era nascosta la mostra.
    pub fn toggle_collapse(&mut self) {
        if self.hidden {
            self.hidden = false;
        } else {
            self.collapsed = !self.collapsed;
        }
    }

    /// `Ctrl+B S`: nasconde/mostra del tutto (ricorda se era espansa o compressa).
    pub fn toggle_hidden(&mut self) {
        self.hidden = !self.hidden;
    }

    pub fn label(self) -> &'static str {
        if self.hidden {
            "nascosta"
        } else if self.collapsed {
            "compressa"
        } else {
            "espansa"
        }
    }
}
/// Riga di un workspace nella scelta (popup), come nella vecchia sidebar.
pub struct WsRow {
    pub name: String,
    pub folder: String,
    pub shells: usize,
    pub dot: Option<Color>,
    pub active: bool,
    /// Branch git della cartella (`main`, `feat/x · worktree`); vuoto se non è un repository.
    pub branch: String,
}

/// Riga di un agente nella colonna di destra.
pub struct AgentRow {
    pub title: String,
    pub sub: String,
    pub dot: Option<Color>,
    pub selected: bool,
    /// Subagent di Claude Code lanciati dall'agente (vedi `entity::subagent`).
    pub subs: Vec<SubRow>,
    /// Righe dei subagent aperte (▾) o piegate (▸).
    pub open: bool,
}

impl AgentRow {
    pub fn shape(&self) -> AgentShape {
        AgentShape { subs: self.subs.len(), open: self.open }
    }
}

/// Riga di un subagent o di un delegato: stato, descrizione e cosa sta facendo. Per le righe di
/// una conversazione `agent` è l'id con cui si trova la sua scheda (#291); i subagent dei terminali
/// non ne hanno.
pub struct SubRow {
    pub status: SubStatus,
    pub title: String,
    pub activity: String,
    pub agent: Option<AgentId>,
}

impl SubRow {
    pub fn from_subagent(s: &Subagent) -> Self {
        let title = if s.description.is_empty() { s.kind.clone() } else { s.description.clone() };
        let activity = if s.last_tool.is_empty() { s.kind.clone() } else { s.last_tool.clone() };
        SubRow { status: s.status, title, activity, agent: None }
    }

    /// Delega o subagente di una conversazione: per la delega motore e modello, per il subagente
    /// chi è (tipo di agente e modello) e ciò che sta facendo.
    pub fn from_agent(a: &AgentItem) -> Self {
        let title = if a.name.is_empty() { tr("Subagente").to_string() } else { visible(&a.name) };
        let doing = match (a.kind, &a.activity) {
            (AgentKind::Delegate(engine), _) => Some(engine.name().to_string()),
            (AgentKind::Subagent, Some(now)) => Some(visible(format!("{} {}", items::verb(now.kind, false), now.what).trim_end())),
            (AgentKind::Subagent, None) => None,
        };
        // Di una delega prima il motore, di un subagente prima chi è.
        let mut parts = [a.who.clone(), doing];
        if matches!(a.kind, AgentKind::Delegate(_)) {
            parts.reverse();
        }
        let mut activity = parts.into_iter().flatten().collect::<Vec<_>>().join(" · ");
        if activity.is_empty() {
            activity = tr("subagente").to_string();
        }
        SubRow { status: agent_sub_status(a.state), title, activity, agent: Some(a.id.clone()) }
    }

    /// Una riga per ogni agente attivo della conversazione (al lavoro o in attesa di un permesso),
    /// con l'ordine dell'elenco nella chat: i finiti restano solo nella scheda fra i messaggi.
    pub fn from_conversation(conv: &Conversation) -> Vec<Self> {
        agents::list(conv).iter().filter(|a| a.state.busy()).map(Self::from_agent).collect()
    }
}

/// Quante righe di subagent ha un agente e se sono aperte: basta per la geometria.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AgentShape {
    pub subs: usize,
    pub open: bool,
}

/// Righe dei subagent aperte: la scelta dell'utente (▸/▾) se c'è, altrimenti aperte finché
/// almeno uno lavora.
pub fn subs_open(choice: Option<bool>, statuses: impl IntoIterator<Item = SubStatus>) -> bool {
    choice.unwrap_or_else(|| statuses.into_iter().any(|s| matches!(s, SubStatus::Running | SubStatus::Waiting)))
}

/// Testo accorciato con «…» finché `measure` non sta in `w`.
pub fn fit_text(text: &str, w: f32, measure: impl Fn(&str) -> f32) -> String {
    if w <= 0.0 {
        return String::new();
    }
    if measure(text) <= w {
        return text.to_string();
    }
    let chars: Vec<char> = text.chars().collect();
    // Ricerca binaria sul numero di caratteri tenuti.
    let (mut lo, mut hi) = (0usize, chars.len());
    while lo < hi {
        let mid = (lo + hi).div_ceil(2);
        let cand: String = chars[..mid].iter().collect::<String>() + "…";
        if measure(&cand) <= w { lo = mid } else { hi = mid - 1 }
    }
    if lo == 0 {
        return if measure("…") <= w { "…".into() } else { String::new() };
    }
    chars[..lo].iter().collect::<String>().trim_end().to_string() + "…"
}

/// Percorso accorciato con «…» all'inizio finché `measure` non sta in `w`: la parte finale
/// (la cartella del workspace) resta sempre visibile. Si taglia a un separatore se possibile.
pub fn fit_path(path: &str, w: f32, measure: impl Fn(&str) -> f32) -> String {
    if w <= 0.0 {
        return String::new();
    }
    if measure(path) <= w {
        return path.to_string();
    }
    let chars: Vec<char> = path.chars().collect();
    // Ricerca binaria sul numero di caratteri finali tenuti.
    let (mut lo, mut hi) = (0usize, chars.len());
    while lo < hi {
        let mid = (lo + hi).div_ceil(2);
        let cand = "…".to_string() + &chars[chars.len() - mid..].iter().collect::<String>();
        if measure(&cand) <= w { lo = mid } else { hi = mid - 1 }
    }
    if lo == 0 {
        return if measure("…") <= w { "…".into() } else { String::new() };
    }
    let tail: String = chars[chars.len() - lo..].iter().collect();
    // Se dentro la coda c'è un separatore, si parte da lì (niente nome di cartella a metà).
    let tail = match tail.find(['\\', '/']) {
        Some(i) if i > 0 && i + 1 < tail.len() => tail[i..].to_string(),
        _ => tail,
    };
    "…".to_string() + &tail
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SidebarHit {
    /// Pulsante «/» che comprime/espande la colonna.
    Toggle,
    /// Titolo della sezione AGENTI.
    SectionAgents,
    Agent(usize),
    /// Pulsante ▸/▾ dei subagent dell'agente.
    Fold(usize),
    /// Subagent `.1` dell'agente `.0`.
    Sub(usize, usize),
}

/// Zona cliccabile: `y` relativa alla cima della colonna e altezza.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SidebarItem {
    pub hit: SidebarHit,
    pub y: f32,
    pub h: f32,
}

/// Geometria della sezione AGENTI (in cima alla colonna di destra; `y` relativa a `TAB_H`).
pub fn agent_items(st: SidebarState, agents: &[AgentShape]) -> Vec<SidebarItem> {
    let mut v = Vec::new();
    let mut y = 0.0;
    let mut push = |hit, y: &mut f32, h: f32| {
        v.push(SidebarItem { hit, y: *y, h });
        *y += h;
    };
    if st.agents_collapsed {
        push(SidebarHit::Toggle, &mut y, HEADER_H);
        for i in 0..agents.len() {
            push(SidebarHit::Agent(i), &mut y, COL_AGENT_H);
        }
        return v;
    }
    push(SidebarHit::SectionAgents, &mut y, es(HEADER_H));
    if !st.agents_folded {
        for (i, a) in agents.iter().enumerate() {
            push(SidebarHit::Agent(i), &mut y, es(AGENT_ROW_H));
            if a.open {
                for j in 0..a.subs {
                    push(SidebarHit::Sub(i, j), &mut y, es(SUB_ROW_H));
                }
            }
        }
    }
    v
}

/// Cosa c'è nella colonna di destra (agenti) in (`x` dalla sinistra della colonna, `y` relativa a `TAB_H`).
pub fn agents_hit(st: SidebarState, x: f32, y: f32, agents: &[AgentShape]) -> Option<SidebarHit> {
    agents_hit_zone(st, x, y, agents).map(|(hit, _)| hit)
}

/// Come [`agents_hit`], con la zona dell'elemento (stesse coordinate relative alla colonna): serve
/// ai tooltip dei pulsanti.
pub fn agents_hit_zone(st: SidebarState, x: f32, y: f32, agents: &[AgentShape]) -> Option<(SidebarHit, Rect)> {
    if st.hidden || x < 0.0 || x >= st.agents_width() {
        return None;
    }
    let w = st.agents_width();
    let it = agent_items(st, agents).into_iter().find(|i| y >= i.y && y < i.y + i.h)?;
    if it.hit == SidebarHit::SectionAgents && x >= w - TOGGLE_W {
        return Some((SidebarHit::Toggle, Rect::new(w - TOGGLE_W, it.y, TOGGLE_W, it.h)));
    }
    if let SidebarHit::Agent(i) = it.hit
        && !st.agents_collapsed
        && agents.get(i).is_some_and(|a| a.subs > 0)
        && x >= w - es(FOLD_W)
        && y < it.y + es(24.0)
    {
        return Some((SidebarHit::Fold(i), Rect::new(w - es(FOLD_W), it.y, es(FOLD_W), es(24.0))));
    }
    Some((it.hit, Rect::new(0.0, it.y, w, it.h)))
}

fn initial(name: &str) -> String {
    name.chars().find(|c| !c.is_whitespace()).map(|c| c.to_uppercase().collect()).unwrap_or_else(|| "?".into())
}

/// Stato più urgente fra quelli dei pane di un workspace (`blocked` > `working` > `done`).
pub fn urgent<'a>(states: impl Iterator<Item = &'a str>) -> Option<&'a str> {
    states.max_by_key(|s| match *s {
        "blocked" => 3,
        "working" => 2,
        "done" => 1,
        _ => 0,
    })
}

/// Esito di un tasto o di un click sulla scelta workspace.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PickerEvent {
    None,
    Close,
    Choose(usize),
    /// «×» sulla riga (o `Canc` sulla riga selezionata): chiude il workspace della riga.
    CloseWs(usize),
    /// Ingranaggio sulla riga: impostazioni del workspace della riga.
    Settings(usize),
}

/// Popup di scelta del workspace (`Ctrl+B w` o pulsante nella barra delle tab): le righe sono
/// quelle della vecchia sidebar (pallino di stato, nome, cartella, shell e branch), con una
/// riga attiva evidenziata e la selezione da tastiera.
pub struct WsPicker {
    rows: Vec<WsRow>,
    sel: usize,
    hover: Option<usize>,
    /// Il puntatore è sulla «×» della riga `hover`.
    hover_close: bool,
    /// Il puntatore è sull'ingranaggio della riga `hover`.
    hover_gear: bool,
    rect: Rect,
}

/// Intestazione del popup (titolo WORKSPACE).
const PICK_HEADER_H: f32 = style::SECTION_H;
/// Margine interno attorno alle righe.
const PICK_PAD: f32 = 6.0;
/// Lato della zona cliccabile della «×» di chiusura, in alto a destra nella riga.
const CLOSE_W: f32 = 24.0;

impl WsPicker {
    pub fn new(rows: Vec<WsRow>, active: usize) -> Self {
        let h = PICK_HEADER_H + rows.len() as f32 * WS_ROW_H + PICK_PAD * 2.0;
        let sel = active.min(rows.len().saturating_sub(1));
        Self { rows, sel, hover: None, hover_close: false, hover_gear: false, rect: Rect::new(0.0, 0.0, SIDEBAR_W, h) }
    }

    /// Posiziona il popup in (x, y) DIP, tenendolo dentro l'area client `bounds`.
    pub fn open_at(&mut self, x: f32, y: f32, bounds: (f32, f32)) {
        let r = self.rect;
        let x = if x + r.w > bounds.0 { (bounds.0 - r.w).max(0.0) } else { x };
        let y = if y + r.h > bounds.1 { (bounds.1 - r.h).max(0.0) } else { y };
        self.rect = Rect::new(x.max(0.0), y.max(0.0), r.w, r.h);
    }

    /// Rettangolo del popup (per i ritagli del browser).
    pub fn rect(&self) -> Rect {
        self.rect
    }

    fn row_rect(&self, i: usize) -> Rect {
        Rect::new(self.rect.x + PICK_PAD, self.rect.y + PICK_HEADER_H + i as f32 * WS_ROW_H, self.rect.w - 2.0 * PICK_PAD, WS_ROW_H)
    }

    fn row_at(&self, x: f32, y: f32) -> Option<usize> {
        if !self.rect.contains(x, y) {
            return None;
        }
        let i = ((y - self.rect.y - PICK_HEADER_H) / WS_ROW_H).floor();
        (i >= 0.0 && (i as usize) < self.rows.len()).then_some(i as usize)
    }

    /// Zona della «×» che chiude il workspace della riga `i`.
    fn close_rect(&self, i: usize) -> Rect {
        let rr = self.row_rect(i);
        Rect::new(rr.x + rr.w - CLOSE_W - 2.0, rr.y + 2.0, CLOSE_W, CLOSE_W)
    }

    fn close_at(&self, x: f32, y: f32) -> Option<usize> {
        self.row_at(x, y).filter(|i| self.close_rect(*i).contains(x, y))
    }

    /// Zona dell'ingranaggio (impostazioni del workspace) della riga `i`, a sinistra della «×».
    fn gear_rect(&self, i: usize) -> Rect {
        let cr = self.close_rect(i);
        Rect::new(cr.x - CLOSE_W, cr.y, CLOSE_W, CLOSE_W)
    }

    fn gear_at(&self, x: f32, y: f32) -> Option<usize> {
        self.row_at(x, y).filter(|i| self.gear_rect(*i).contains(x, y))
    }

    /// Ingranaggio sotto il puntatore: (zona, riga), per il tooltip.
    pub fn gear_hit(&self, x: f32, y: f32) -> Option<Rect> {
        self.gear_at(x, y).map(|i| self.gear_rect(i))
    }

    /// Il punto è su una riga (per il cursore a manina).
    pub fn over_row(&self, x: f32, y: f32) -> bool {
        self.row_at(x, y).is_some()
    }

    /// Movimento del mouse; true se va ridisegnato (hover cambiato).
    pub fn mouse_move(&mut self, x: f32, y: f32) -> bool {
        let h = self.row_at(x, y);
        let hc = self.close_at(x, y).is_some();
        let hg = self.gear_at(x, y).is_some();
        if h != self.hover || hc != self.hover_close || hg != self.hover_gear {
            self.hover = h;
            self.hover_close = hc;
            self.hover_gear = hg;
            true
        } else {
            false
        }
    }

    pub fn click(&mut self, x: f32, y: f32) -> PickerEvent {
        if let Some(i) = self.close_at(x, y) {
            return PickerEvent::CloseWs(i);
        }
        if let Some(i) = self.gear_at(x, y) {
            return PickerEvent::Settings(i);
        }
        match self.row_at(x, y) {
            Some(i) => PickerEvent::Choose(i),
            None if self.rect.contains(x, y) => PickerEvent::None,
            None => PickerEvent::Close,
        }
    }

    pub fn key(&mut self, vk: u16) -> PickerEvent {
        match vk {
            0x1B => PickerEvent::Close,
            0x0D => PickerEvent::Choose(self.sel),
            0x2E if !self.rows.is_empty() => PickerEvent::CloseWs(self.sel),
            0x26 => {
                self.sel = self.sel.saturating_sub(1);
                PickerEvent::None
            }
            0x28 | 0x09 => {
                self.sel = (self.sel + 1).min(self.rows.len().saturating_sub(1));
                PickerEvent::None
            }
            _ => PickerEvent::None,
        }
    }

    /// Disegna il popup (righe come la vecchia sidebar).
    pub fn draw(&self, d: &mut Draw, t: &Theme) {
        let r = self.rect;
        crate::boundary::ui::widgets::surface(d, t, r, crate::entity::style::Surface::Popup); // #101
        structure::section_label(d, t, crate::entity::i18n::tr("Workspace"), r.x + PICK_PAD + style::COLUMN_PAD_X, r.y, r.w - 36.0, PICK_HEADER_H, 1.0);
        // Il testo delle righe comincia a 28 e si ferma a 12 dal bordo della riga.
        let text_w = r.w - 2.0 * PICK_PAD - style::COLUMN_TEXT_X - style::COLUMN_PAD_X;
        for (i, w) in self.rows.iter().enumerate() {
            let rr = self.row_rect(i);
            let hot = self.hover == Some(i) || i == self.sel;
            crate::boundary::ui::widgets::list_row(d, t, rr, w.active, true, hot);
            d.ellipse(rr.x + 18.0, rr.y + 14.0, style::DOT / 2.0, style::DOT / 2.0, w.dot.unwrap_or(hex(t.muted)), None);
            let mut shells = if w.shells == 1 { "1 shell".to_string() } else { crate::entity::i18n::fill("{} shell", &[&w.shells.to_string()]) };
            if !w.branch.is_empty() {
                shells = format!("{shells} · ⎇ {}", w.branch);
            }
            let name = fit_text(&w.name, text_w - 2.0 * CLOSE_W, |s: &str| d.r.ui_text_width(s));
            let folder = fit_path(&w.folder, text_w, |s: &str| d.r.ui_text_width(s));
            let shells = fit_text(&shells, text_w, |s: &str| d.r.ui_text_width(s));
            d.ui_text(&name, rr.x + style::COLUMN_TEXT_X, rr.y + 5.0, text_w - 2.0 * CLOSE_W, 18.0, hex(t.fg));
            d.ui_text(&folder, rr.x + style::COLUMN_TEXT_X, rr.y + 22.0, text_w, 16.0, hex(crate::entity::style::secondary(t)));
            d.ui_text(&shells, rr.x + style::COLUMN_TEXT_X, rr.y + 38.0, text_w, 16.0, hex(crate::entity::style::secondary(t)));
            // «×»: chiude il workspace (rossa sotto il puntatore).
            let cr = self.close_rect(i);
            let over = self.hover == Some(i) && self.hover_close;
            widgets::close_glyph(d, t, cr, Zone::Raised, over);
            // Ingranaggio: impostazioni del workspace (sulla riga sotto il puntatore e su quella attiva).
            if self.hover == Some(i) || w.active {
                let gr = self.gear_rect(i);
                let over = self.hover == Some(i) && self.hover_gear;
                widgets::icon_button(d, t, gr, glyph::SETTINGS, Size::Column, Zone::Raised, over, hex(if over { t.fg } else { t.muted }));
            }
        }
    }
}

/// Disegna la colonna di destra: sezione AGENTI in alto (la sezione git la disegna l'explorer
/// in fondo alla stessa colonna). Il pulsante «/» comprime/espande la colonna.
pub fn draw_agents(d: &mut Draw, t: &Theme, st: SidebarState, r: Rect, agents: &[AgentRow]) {
    if r.w <= 0.0 || r.h <= 0.0 {
        return;
    }
    let o = crate::entity::style::tones(t);
    d.fill(r.x, r.y, r.w, r.h, hex(o.chrome));
    d.push_clip(r.x + 1.0, r.y, r.w - 1.0, r.h);
    let shapes: Vec<AgentShape> = agents.iter().map(AgentRow::shape).collect();
    let items = agent_items(st, &shapes);
    // Stessa griglia delle altre colonne: pallini e frecce nella loro fascia, testo a 28.
    let text_x = structure::column_text_x(r.x);
    let mark_x = structure::column_mark_x(r.x);
    let end = r.x + r.w - style::COLUMN_PAD_X;
    let text_w = (end - text_x).max(0.0);
    for it in &items {
        let y = r.y + it.y;
        match it.hit {
            SidebarHit::SectionAgents => {
                // Freccia ed etichetta di sezione Semibold 11, senza maiuscolo forzato.
                structure::column_arrow(d, t, r.x, 0.0, y, it.h, !st.agents_folded);
                let label = crate::entity::i18n::tr("Agenti");
                structure::section_label(d, t, label, text_x, y, (r.x + r.w - TOGGLE_W - text_x).max(0.0), it.h, crate::boundary::ui::explorer_scale());
                // Comprimi il pannello: la freccia va verso il bordo destro.
                widgets::icon(d, glyph::OPEN_PANE, Rect::new(r.x + r.w - TOGGLE_W, y, TOGGLE_W, it.h), Size::Header, hex(t.muted));
                if agents.is_empty() && !st.agents_folded {
                    d.etext("Nessun agente attivo", text_x, structure::row_text_y(y + it.h, es(SUB_ROW_H)), text_w, es(18.0), hex(crate::entity::style::secondary(t)));
                }
            }
            SidebarHit::Toggle => {
                // Espandi il pannello compresso: la freccia va verso il resto della finestra.
                widgets::icon(d, glyph::CLOSE_PANE, Rect::new(r.x, y, r.w, it.h), Size::Header, hex(t.muted));
            }
            SidebarHit::Agent(i) => {
                let Some(a) = agents.get(i) else { continue };
                if st.agents_collapsed {
                    if i == 0 {
                        d.fill(r.x + 8.0, y - SECTION_GAP / 2.0, r.w - 16.0, 1.0, hex(t.surface));
                    }
                    if a.selected {
                        structure::row_selected(d, t, r.x, r.w, y, it.h, false);
                    }
                    d.ellipse(r.x + 12.0, y + 14.0, 4.0, 4.0, a.dot.unwrap_or(hex(t.muted)), None);
                    d.ui_text(&initial(&a.title), r.x + 22.0, y + 5.0, 16.0, 18.0, hex(t.fg));
                    // Subagent: solo un piccolo contatore (in colore «al lavoro» se uno gira).
                    if !a.subs.is_empty() {
                        let running = a.subs.iter().any(|s| matches!(s.status, SubStatus::Running | SubStatus::Waiting));
                        let n = if a.subs.len() > 9 { "+".to_string() } else { a.subs.len().to_string() };
                        let (bx, by, bs) = (r.x + 30.0, y + 1.0, 13.0);
                        let small = crate::entity::style::FONT_SMALL;
                        let nw = d.r.ui_text_width_sized(&n, small, true);
                        d.fill_round(bx, by, bs, bs, bs / 2.0, hex(if running { t.warn } else { t.surface }));
                        d.ui_text_sized(&n, bx + (bs - nw) / 2.0, by - 0.5, nw + 2.0, bs, hex(if running { t.base } else { t.fg }), small, true);
                    }
                } else {
                    if a.selected {
                        // Un solo riquadro arrotondato per l'agente e le righe aperte dei subagent.
                        let open_subs = if a.open { a.subs.len() as f32 * es(SUB_ROW_H) } else { 0.0 };
                        structure::row_selected(d, t, r.x, r.w, y, it.h + open_subs, false);
                    }
                    d.ellipse(mark_x, y + es(13.0), es(4.0), es(4.0), a.dot.unwrap_or(hex(t.muted)), None);
                    let title_w = if a.subs.is_empty() { text_w } else { (r.x + r.w - es(FOLD_W) - 4.0 - text_x).max(0.0) };
                    // Titolo e sottoriga (16 + 2 + 16) centrati nei 44 della riga.
                    let title = fit_text(&a.title, title_w, |s: &str| d.r.etext_width(s));
                    d.etext(&title, text_x, y + es(4.0), title_w, es(18.0), hex(t.fg));
                    // Sottoriga: testo secondario 11 DIP (per la scala del testo degli explorer).
                    let small = crate::entity::style::FONT_SMALL * crate::boundary::ui::explorer_scale();
                    let sub = fit_text(&a.sub, text_w, |s: &str| d.r.ui_text_width_sized(s, small, false));
                    d.ui_text_sized(&sub, text_x, y + es(22.0), text_w, es(16.0), hex(crate::entity::style::secondary(t)), small, false);
                    if !a.subs.is_empty() {
                        let fx = r.x + r.w - es(FOLD_W);
                        widgets::tree_arrow(d, Rect::new(fx, y + es(5.0), es(12.0), es(16.0)), a.open, es(glyph::Size::Arrow.dip()), hex(t.muted));
                        d.etext(&a.subs.len().to_string(), fx + es(12.0), y + es(4.0), es(FOLD_W) - es(12.0), es(18.0), hex(crate::entity::style::secondary(t)));
                    }
                }
            }
            SidebarHit::Sub(i, j) => {
                let Some(s) = agents.get(i).and_then(|a| a.subs.get(j)) else { continue };
                let ty = structure::row_text_y(y, it.h);
                d.etext("└", mark_x - es(3.0), ty, es(12.0), es(18.0), hex(crate::entity::style::secondary(t)));
                let sr = Rect::new(text_x, y, es(12.0), it.h);
                match s.status {
                    SubStatus::Running => d.ellipse(sr.cx(), sr.cy(), 3.0, 3.0, hex(t.warn), None),
                    SubStatus::Waiting => widgets::icon(d, glyph::WARNING, sr, Size::Header, hex(t.err)),
                    SubStatus::Done => widgets::icon(d, glyph::CHECK_MARK, sr, Size::Header, hex(t.ok)),
                    SubStatus::Failed => widgets::icon(d, glyph::ERROR, sr, Size::Header, hex(t.err)),
                    SubStatus::Stopped => d.ellipse(sr.cx(), sr.cy(), 3.0, 3.0, hex(t.muted), None),
                }
                let x0 = text_x + es(style::TREE_INDENT);
                let w = (end - x0).max(0.0);
                let rr = d.r;
                let measure = |s: &str| rr.etext_width(s);
                let title_max = if s.activity.is_empty() { w } else { (w * 0.6).max(w - measure(&s.activity) - 6.0) };
                let title = fit_text(&s.title, title_max, measure);
                let used = if title.is_empty() { 0.0 } else { measure(&title) + 6.0 };
                let activity = fit_text(&s.activity, w - used, measure);
                d.etext(&title, x0, ty, title_max, es(18.0), hex(t.fg));
                if !activity.is_empty() {
                    d.etext(&activity, x0 + used, ty, (w - used).max(0.0), es(18.0), hex(crate::entity::style::secondary(t)));
                }
            }
            SidebarHit::Fold(_) => {}
        }
    }
    d.pop_clip();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::chat::delegation::{DelegateCard, DelegateStatus};
    use crate::entity::chat::{ChatEvent, Engine, Step, StepKind, StepStatus, UserMessage};
    use crate::entity::layout::PaneId;

    #[test]
    fn name_is_folder_basename_or_first_free_number() {
        assert_eq!(default_name("C:\\Users\\me\\proj\\", &[]), "proj");
        assert_eq!(default_name("C:/src/spritzer", &[]), "spritzer");
        assert_eq!(default_name("", &["1", "2"]), "3");
    }

    #[test]
    fn axis_follows_pane_shape() {
        assert_eq!(split_axis(800.0, 400.0), Axis::Vertical);
        assert_eq!(split_axis(400.0, 800.0), Axis::Horizontal);
        assert_eq!(split_axis(500.0, 500.0), Axis::Horizontal);
    }

    #[test]
    fn fill_cwd_prefers_first_pane_then_home() {
        let mut t = Tab::new("1".into(), Layout::new(PaneId(1)), String::new());
        fill_cwd(&mut t, Some("C:\\work"), "C:\\Users\\me");
        assert_eq!(t.cwd, "C:\\work");
        let mut t = Tab::new("1".into(), Layout::new(PaneId(1)), String::new());
        fill_cwd(&mut t, Some(""), "C:\\Users\\me");
        assert_eq!(t.cwd, "C:\\Users\\me");
        let mut t = Tab::new("1".into(), Layout::new(PaneId(1)), "E:\\keep".into());
        fill_cwd(&mut t, Some("C:\\work"), "C:\\Users\\me");
        assert_eq!(t.cwd, "E:\\keep");
    }

    #[test]
    fn program_lines_come_from_config() {
        let mut c = Config::default();
        let shell = Program::Shell.command_line(&c, "");
        assert!(shell.contains("powershell.exe") || shell.contains("pwsh.exe"));
        assert!(shell.contains("-NoExit -EncodedCommand "), "integrazione OSC 133 attiva di default: {shell}");
        c.shell_integration = false;
        let plain = Program::Shell.command_line(&c, "");
        assert!(plain.contains("powershell.exe") || plain.contains("pwsh.exe"));
        assert!(!plain.contains("-EncodedCommand"), "spenta: {plain}");
        c.shell_integration = true;
        let bash = Program::GitBash.command_line(&c, "");
        assert!(bash.contains("--init-file") && bash.ends_with(" -i"), "{bash}");
        c.shell_integration = false;
        assert!(Program::GitBash.command_line(&c, "").ends_with(" --login -i"));
        c.shell_integration = true;
        assert!(Program::Claude.command_line(&c, "").ends_with("/d /s /c \"claude\""));
        assert!(Program::Codex.command_line(&c, "").ends_with("/c \"codex\""));
        assert!(Program::OpenCode.command_line(&c, "").ends_with("/c \"opencode\""));
        assert!(Program::Copilot.command_line(&c, "").ends_with("/c \"copilot\""));
        assert!(Program::Antigravity.command_line(&c, "").ends_with("/c \"agy\""));
        assert_eq!(Program::Antigravity.app(), Some("antigravity"));
        assert!(Program::Antigravity.is_agent());
        assert_eq!(Program::Antigravity.missing_command(&c), Some(("agy".into(), Some("antigravity_command"))));
        assert_eq!(serde_json::to_value(Program::Antigravity).unwrap(), "antigravity");
        c.claude_command = "claude --continue".into();
        assert!(Program::Claude.command_line(&c, "").ends_with("/c \"claude --continue\""));
        c.shell_command = "cmd.exe /k".into();
        assert_eq!(Program::Shell.command_line(&c, ""), "cmd.exe /k");
        c.codex_command = " ".into();
        assert_eq!(Program::Codex.command_line(&c, ""), "cmd.exe /k");
        assert_eq!(Program::Wsl("Ubuntu".into()).command_line(&c, "C:\\src"), "wsl.exe -d Ubuntu --cd C:\\src");
        let tpl = Program::Template { name: "Dev".into(), command: "npm run dev".into() };
        assert!(tpl.command_line(&c, "").ends_with("/c \"npm run dev\""));
        assert_eq!(tpl.app(), None);
        assert_eq!(Program::Template { name: "R".into(), command: "claude /review".into() }.app(), Some("claude-code"));
        assert_eq!(serde_json::to_value(Program::Claude).unwrap(), "claude");
        assert_eq!(serde_json::to_value(Program::OpenCode).unwrap(), "opencode");
        assert_eq!(serde_json::to_value(Program::Copilot).unwrap(), "copilot");
        assert_eq!(serde_json::to_value(Program::Sandbox).unwrap(), "sandbox");
        assert_eq!((Program::Sandbox.label(), Program::Shell.label()), (Some("Linux sandbox"), None));
    }

    #[test]
    fn resume_lines_and_persistence() {
        let c = Config::default();
        let r = |agent: &str, fork| Program::Resume { agent: agent.into(), id: "ab-12".into(), fork };
        assert!(r("claude", false).command_line(&c, "").ends_with("/c \"claude --resume ab-12\""));
        assert!(r("claude", true).command_line(&c, "").ends_with("/c \"claude --resume ab-12 --fork-session\""));
        assert!(r("codex", false).command_line(&c, "").ends_with("/c \"codex resume ab-12\""));
        assert!(r("codex", true).command_line(&c, "").ends_with("/c \"codex fork ab-12\""));
        assert!(r("opencode", false).command_line(&c, "").ends_with("/c \"opencode --session ab-12\""));
        assert!(r("opencode", true).command_line(&c, "").ends_with("/c \"opencode --session ab-12 --fork\""));
        assert!(r("copilot", false).command_line(&c, "").ends_with("/c \"copilot --resume=ab-12\""));
        assert_eq!((r("claude", false).app(), r("codex", true).app()), (Some("claude-code"), Some("codex")));
        assert_eq!((r("opencode", false).app(), r("copilot", false).app()), (Some("opencode"), Some("copilot")));
        assert!(r("antigravity", false).command_line(&c, "").ends_with("/c \"agy --conversation ab-12\""));
        assert!(r("antigravity", true).command_line(&c, "").ends_with("/c \"agy --conversation ab-12\""));
        assert_eq!((r("antigravity", false).app(), r("antigravity", true).persisted()), (Some("antigravity"), Program::Antigravity));
        // Id non valido: niente argomenti sulla riga di comando, si apre la shell.
        let bad = Program::Resume { agent: "claude".into(), id: "x\" & calc".into(), fork: false };
        assert_eq!(bad.command_line(&c, ""), Program::Shell.command_line(&c, ""));
        // Id vuoto: riprende l'ultima sessione della cartella.
        let last = |agent: &str| Program::Resume { agent: agent.into(), id: String::new(), fork: false };
        assert!(last("claude").command_line(&c, "").ends_with("/c \"claude --continue\""));
        assert!(last("codex").command_line(&c, "").ends_with("/c \"codex resume --last\""));
        assert!(last("opencode").command_line(&c, "").ends_with("/c \"opencode --continue\""));
        assert!(last("copilot").command_line(&c, "").ends_with("/c \"copilot --continue\""));
        assert!(last("antigravity").command_line(&c, "").ends_with("/c \"agy --continue\""));
        // Una ripresa si salva com'è, un fork come agente semplice.
        assert_eq!(r("claude", false).persisted(), r("claude", false));
        assert_eq!((r("claude", true).persisted(), r("codex", true).persisted()), (Program::Claude, Program::Codex));
        assert_eq!((r("opencode", true).persisted(), r("copilot", true).persisted()), (Program::OpenCode, Program::Copilot));
        let s = serde_json::to_string(&r("codex", false)).unwrap();
        assert_eq!(s, r#"{"resume":{"agent":"codex","id":"ab-12","fork":false}}"#);
        assert_eq!(serde_json::from_str::<Program>(&s).unwrap(), r("codex", false));
    }

    #[test]
    fn program_serde_is_compatible() {
        // Formato dei layout salvati prima di WSL e template.
        for (json, p) in [
            ("\"shell\"", Program::Shell),
            ("\"claude\"", Program::Claude),
            ("\"codex\"", Program::Codex),
            ("\"opencode\"", Program::OpenCode),
            ("\"copilot\"", Program::Copilot),
            ("\"antigravity\"", Program::Antigravity),
            ("\"gitbash\"", Program::GitBash),
            ("{\"chat\":\"claude\"}", Program::Chat(Engine::Claude)),
            ("{\"chat\":\"antigravity\"}", Program::Chat(Engine::Antigravity)),
        ] {
            assert_eq!(serde_json::from_str::<Program>(json).unwrap(), p);
            assert_eq!(serde_json::to_string(&p).unwrap(), json);
        }
        let wsl = Program::Wsl("Ubuntu-22.04".into());
        let s = serde_json::to_string(&wsl).unwrap();
        assert_eq!(s, r#"{"wsl":"Ubuntu-22.04"}"#);
        assert_eq!(serde_json::from_str::<Program>(&s).unwrap(), wsl);
        let tpl = Program::Template { name: "Dev".into(), command: "npm run dev".into() };
        let s = serde_json::to_string(&tpl).unwrap();
        assert_eq!(serde_json::from_str::<Program>(&s).unwrap(), tpl);
    }

    #[test]
    fn wsl_entries_grouped_in_menu() {
        use crate::boundary::system::programs::{Detected, Distro, Found, programs_from};
        let d = |n: &str| Distro { name: n.into(), default: false };
        let one = Detected {
            claude: Found::Missing,
            codex: Found::InPath,
            opencode: Found::Missing,
            copilot: Found::Missing,
            antigravity: Found::Missing,
            git_bash: None,
            wsl: vec![d("Ubuntu")],
        };
        // Raggruppate per tipo: «Shell» (PowerShell, Git Bash, sandbox, WSL), poi «Agenti».
        let items = items_for(&programs_from(Some(&one)));
        let labels: Vec<&str> = items.iter().map(|i| i.label.as_str()).collect();
        assert_eq!(labels, ["Shell", "PowerShell", "Git Bash", "Linux sandbox", "WSL · Ubuntu", "Agenti", "Claude Code", "Codex", "opencode", "GitHub Copilot", "Antigravity"]);
        assert!(items[0].header && items[5].header);
        assert!(!items[2].enabled, "Git Bash non trovato");
        assert!(!items[6].enabled);
        assert_eq!(items[6].shortcut, crate::boundary::system::programs::NOT_INSTALLED);
        assert!(items[7].enabled);
        // Gli id restano l'indice nell'elenco dei programmi.
        assert_eq!((items[1].id, items[6].id, items[4].id), (ID_PROGRAM, ID_PROGRAM + 2, ID_PROGRAM + 8));
        let two = Detected { wsl: vec![d("Debian"), d("Ubuntu")], ..one };
        let items = items_for(&programs_from(Some(&two)));
        assert_eq!(items.len(), 11);
        assert_eq!(items[4].label, "WSL");
        assert_eq!(items[4].submenu.iter().map(|i| i.id).collect::<Vec<_>>(), [ID_PROGRAM + 8, ID_PROGRAM + 9]);
    }

    #[test]
    fn ssh_program_line_label_and_serde() {
        let mut c = Config::default();
        c.ssh.connections.push(crate::entity::ssh::SshConnection { name: "web".into(), host: "web.lan".into(), user: "me".into(), ..Default::default() });
        let p = Program::Ssh("web".into());
        assert_eq!(p.command_line(&c, "C:\\src"), "ssh.exe me@web.lan");
        assert_eq!(Program::Ssh("alias".into()).command_line(&c, ""), "ssh.exe alias");
        assert_eq!((p.label(), p.app(), Program::Shell.label()), (Some("web"), None, None));
        let s = serde_json::to_string(&p).unwrap();
        assert_eq!(s, r#"{"ssh":"web"}"#);
        assert_eq!(serde_json::from_str::<Program>(&s).unwrap(), p);
    }

    #[test]
    fn ssh_entries_grouped_in_menu() {
        use crate::boundary::system::ssh::launchables;
        use crate::entity::ssh::{ImportedHost, SshConfig, SshConnection};
        let c = |n: &str, g: &str| SshConnection { name: n.into(), group: g.into(), ..Default::default() };
        assert!(ssh_items(&[]).is_empty());
        let cfg = SshConfig { connections: vec![c("a", ""), c("b", "Lavoro"), c("d", "Lavoro")], ..Default::default() };
        let ssh = launchables(&cfg, &[ImportedHost { alias: "pi".into(), ..Default::default() }]);
        let items = ssh_items(&ssh);
        assert_eq!(items.len(), 2);
        let sub = &items[1].submenu;
        let labels: Vec<&str> = sub.iter().map(|i| i.label.as_str()).collect();
        assert_eq!(labels, ["Lavoro", crate::entity::ssh::IMPORTED_GROUP, "", "a"]);
        assert_eq!(sub[0].submenu.iter().map(|i| i.id).collect::<Vec<_>>(), [ID_SSH, ID_SSH + 1]);
        assert_eq!(plus_choice(ID_SSH + 3, &ssh), Some(MenuChoice::Shell(Program::Ssh("pi".into()))));
        assert_eq!(program_choice(ID_SSH + 1, &ssh), Some(Some(Program::Ssh("d".into()))));
        assert_eq!(program_choice(ID_SSH + 9, &ssh), None);
        assert_eq!(plus_choice(ID_WORKTREE + 1, &ssh), Some(MenuChoice::OpenWorktree(1)));
    }

    #[test]
    fn sql_cli_runs_in_a_terminal() {
        use crate::entity::sql::{SqlConfig, SqlConnection};
        let c = Config {
            sql: SqlConfig {
                connections: vec![
                    SqlConnection { name: "pg".into(), driver: "PostgreSQL Unicode(x64)".into(), server: "h".into(), user: "me".into(), group: "Dev".into(), ..Default::default() },
                ],
                ..Default::default()
            },
            ..Default::default()
        };
        let p = Program::Sql("pg".into());
        let line = p.command_line(&c, "");
        assert!(line.contains("-NoExit -Command"), "{line}");
        assert!(line.contains("spritzer-sql.exe") && line.contains("--connection 'pg'"), "{line}");
        assert!(!line.contains("psql"), "{line}");
        assert_eq!(p.label(), Some("pg"));
        assert_eq!(serde_json::to_string(&p).unwrap(), r#"{"sql":"pg"}"#);
        // La riga scritta in `cli` resta un override facoltativo.
        let custom = Config {
            sql: SqlConfig {
                connections: vec![SqlConnection { name: "pg".into(), cli: "psql -h h -U me".into(), ..Default::default() }],
                ..Default::default()
            },
            ..Default::default()
        };
        assert!(p.command_line(&custom, "").ends_with("/c \"psql -h h -U me\""), "{}", p.command_line(&custom, ""));
    }

    #[test]
    fn short_path_abbreviates() {
        assert_eq!(short_path("C:\\Users\\me", "C:\\Users\\me"), "~");
        assert_eq!(short_path("c:\\users\\me\\src", "C:\\Users\\me"), "~\\src");
        assert_eq!(short_path("C:\\Users\\meX", "C:\\Users\\me"), "C:\\Users\\meX");
        assert_eq!(short_path("D:\\a\\b\\c\\d", ""), "…\\c\\d");
    }

    #[test]
    fn left_width_limits_and_fit() {
        // Limiti 160–600 e mai oltre metà finestra (ma mai sotto il minimo).
        assert_eq!(clamp_left_w(100.0, 2000.0), LEFT_MIN_W);
        assert_eq!(clamp_left_w(900.0, 2000.0), LEFT_MAX_W);
        assert_eq!(clamp_left_w(500.0, 800.0), 400.0);
        assert_eq!(clamp_left_w(300.0, 200.0), LEFT_MIN_W);
        assert_eq!(clamp_left_w(f32::NAN, 2000.0), 244.0);
        assert_eq!(clamp_left_w(275.0, 2000.0), 275.0);
        // Doppio click: si adatta al nome più lungo, entro i limiti; già adattata torna a 244.
        assert_eq!(fit_left_w(340.0, 244.0, 2000.0), 340.0);
        assert_eq!(fit_left_w(340.0, 340.0, 2000.0), 244.0);
        assert_eq!(fit_left_w(1200.0, 244.0, 2000.0), LEFT_MAX_W);
        assert_eq!(fit_left_w(1200.0, LEFT_MAX_W, 2000.0), 244.0);
        assert_eq!(fit_left_w(80.0, 300.0, 2000.0), LEFT_MIN_W);
    }

    #[test]
    fn sidebar_state_cycle() {
        let mut s = SidebarState::default();
        assert_eq!((s.width(), s.label()), (SIDEBAR_W, "espansa"));
        s.toggle_collapse();
        assert_eq!((s.width(), s.label()), (SIDEBAR_COLLAPSED_W, "compressa"));
        s.toggle_hidden();
        assert_eq!((s.width(), s.label()), (0.0, "nascosta"));
        // `s` da nascosta la mostra com'era (compressa); `S` di nuovo la nasconde.
        s.toggle_collapse();
        assert_eq!(s.label(), "compressa");
        s.toggle_collapse();
        assert_eq!(s.label(), "espansa");
        s.toggle_hidden();
        s.toggle_hidden();
        assert_eq!(s.label(), "espansa");
    }

    #[test]
    fn sidebar_state_serde_is_compatible() {
        let s: SidebarState = serde_json::from_str("{}").unwrap();
        assert_eq!(s, SidebarState::default());
        let s: SidebarState = serde_json::from_str(r#"{"collapsed":true,"agents_folded":true}"#).unwrap();
        assert!(s.collapsed && s.agents_folded && !s.ws_folded && !s.hidden);
    }

    #[test]
    fn parked_panes_listed_after_page() {
        use crate::entity::layout::PaneId as P;
        let mut layout = Layout::new(P(1));
        layout.split(P(1), Axis::Vertical, P(2));
        let mut t = Tab::new("w".into(), layout, String::new());
        t.parked = vec![P(3), P(4)];
        assert_eq!(t.all_panes(), vec![P(1), P(2), P(3), P(4)]);
        assert!(t.unpark(P(3)) && !t.unpark(P(3)));
    }

    #[test]
    fn send_to_background_and_placeholder() {
        use crate::entity::layout::PaneId as P;
        let mut layout = Layout::new(P(1));
        layout.split(P(1), Axis::Vertical, P(2));
        let mut t = Tab::new("w".into(), layout, "C:\\w".into());
        assert!(t.send_to_background(P(2), P(90)));
        assert_eq!((t.layout.panes(), t.parked.clone(), t.layout.focus), (vec![P(1)], vec![P(2)], P(1)));
        assert!(!t.send_to_background(P(2), P(90)), "già in background");
        // L'ultimo della pagina: resta la foglia segnaposto, il workspace ha ancora terminali.
        assert!(t.send_to_background(P(1), P(90)));
        assert_eq!(t.layout.panes(), vec![P(90)]);
        assert_eq!(t.parked, vec![P(2), P(1)]);
        assert!(t.has_live(|p| p == P(1)));
        assert!(t.unpark(P(1)));
    }

    #[test]
    fn swap_with_deck_moves_the_deck_with_its_terminal() {
        // Trascinare un terminale sul riquadro dei terminali in background lo scambia con quello
        // mostrato nel riquadro: il riquadro (con le sue piccole tab) segue il suo terminale.
        use crate::entity::layout::PaneId as P;
        let mut layout = Layout::new(P(1));
        layout.split(P(1), Axis::Vertical, P(5));
        let mut t = Tab::new("w".into(), layout, "C:\\w".into());
        t.parked = vec![P(3)];
        t.deck = Some(P(5));
        assert!(t.layout.swap_panes(P(1), P(5)));
        t.fix_deck();
        assert_eq!(t.layout.panes(), vec![P(5), P(1)]);
        assert_eq!((t.deck, t.parked.clone()), (Some(P(5)), vec![P(3)]));
        assert_eq!(t.deck_tabs(), vec![P(3), P(5)]);
    }

    #[test]
    fn deck_switch_background_and_close() {
        use crate::entity::layout::PaneId as P;
        let mut layout = Layout::new(P(1));
        layout.split(P(1), Axis::Vertical, P(5));
        let mut t = Tab::new("w".into(), layout, "C:\\w".into());
        t.parked = vec![P(3), P(4)];
        t.deck = Some(P(5));
        assert_eq!(t.deck_tabs(), vec![P(3), P(4), P(5)], "ordine di creazione");
        // Passa a 3: prende la foglia del riquadro, 5 torna in background al posto di 3.
        assert!(t.deck_switch(P(3)));
        assert_eq!(t.layout.panes(), vec![P(1), P(3)]);
        assert_eq!((t.deck, t.parked.clone()), (Some(P(3)), vec![P(5), P(4)]));
        assert_eq!(t.deck_tabs(), vec![P(3), P(4), P(5)], "ordine stabile");
        assert!(!t.deck_switch(P(1)), "non in background");
        // Chiuso quello del riquadro: entra il primo in background.
        assert_eq!(t.drop_pane(P(3), P(90)), Some(P(5)));
        assert_eq!((t.layout.panes(), t.deck, t.parked.clone()), (vec![P(1), P(5)], Some(P(5)), vec![P(4)]));
        // Inviato in background quello del riquadro: il riquadro sparisce, lui torna primo.
        assert!(t.send_to_background(P(5), P(90)));
        assert_eq!((t.layout.panes(), t.deck, t.parked.clone()), (vec![P(1)], None, vec![P(5), P(4)]));
        assert!(t.deck_tabs().is_empty() && !t.deck_switch(P(4)));
        // Chiuso l'ultimo del riquadro senza altri in background: il riquadro sparisce.
        t.parked.clear();
        t.layout.split(P(1), Axis::Vertical, P(6));
        t.deck = Some(P(6));
        assert_eq!(t.drop_pane(P(6), P(90)), None);
        assert_eq!((t.layout.panes(), t.deck), (vec![P(1)], None));
        // Foglia del riquadro sostituita (terminale nuovo al suo posto): non è più un riquadro.
        t.deck = Some(P(1));
        t.layout.replace_pane(P(1), P(7));
        t.fix_deck();
        assert_eq!(t.deck, None);
    }

    #[test]
    fn swap_focused_takes_leaf_and_parks_outgoing_in_place() {
        use crate::entity::layout::PaneId as P;
        let mut layout = Layout::new(P(1));
        layout.split(P(1), Axis::Vertical, P(2));
        layout.focus = P(2);
        let mut t = Tab::new("w".into(), layout, "C:\\w".into());
        t.parked = vec![P(3), P(4), P(5)];
        assert_eq!(t.swap_focused(P(4)), Some(P(2)));
        assert_eq!(t.layout.panes(), vec![P(1), P(4)], "stessa foglia");
        assert_eq!((t.layout.focus, t.parked.clone(), t.deck), (P(4), vec![P(3), P(2), P(5)], None));
        // Non in background, oppure già col focus: nulla cambia.
        assert_eq!(t.swap_focused(P(1)), None);
        assert_eq!(t.swap_focused(P(4)), None);
        assert_eq!((t.layout.panes(), t.parked.clone()), (vec![P(1), P(4)], vec![P(3), P(2), P(5)]));
        // Scambio ripetuto: torna com'era.
        assert_eq!(t.swap_focused(P(2)), Some(P(4)));
        assert_eq!((t.layout.panes(), t.parked.clone()), (vec![P(1), P(2)], vec![P(3), P(4), P(5)]));
    }

    #[test]
    fn swap_paged_parks_outgoing_and_focuses_incoming() {
        use crate::entity::layout::PaneId as P;
        let mut layout = Layout::new(P(1));
        layout.split(P(1), Axis::Vertical, P(2));
        // Trascinato il pane 1 (senza focus su di esso: qui il focus resta sul 2).
        layout.focus = P(2);
        let mut t = Tab::new("w".into(), layout, "C:\\w".into());
        t.parked = vec![P(3), P(4)];
        assert_eq!(t.swap_paged(P(1), P(4)), Some(P(1)));
        assert_eq!(t.layout.panes(), vec![P(4), P(2)], "stessa foglia del pane trascinato");
        assert_eq!((t.layout.focus, t.parked.clone(), t.deck), (P(4), vec![P(3), P(1)], None));
        // Incoming non in background, out non in pagina o coincidente: nulla cambia.
        assert_eq!(t.swap_paged(P(2), P(2)), None);
        assert_eq!(t.swap_paged(P(99), P(3)), None);
        assert_eq!(t.swap_paged(P(2), P(4)), None);
        assert_eq!((t.layout.panes(), t.layout.focus, t.parked.clone()), (vec![P(4), P(2)], P(4), vec![P(3), P(1)]));
        // Se il trascinato era nel riquadro, il riquadro segue il terminale entrante.
        t.deck = Some(P(2));
        assert_eq!(t.swap_paged(P(2), P(1)), Some(P(2)));
        assert_eq!((t.deck, t.parked.clone(), t.layout.focus), (Some(P(1)), vec![P(3), P(2)], P(1)));
    }

    #[test]
    fn swap_focused_in_deck_moves_the_deck() {
        use crate::entity::layout::PaneId as P;
        let mut layout = Layout::new(P(1));
        layout.split(P(1), Axis::Vertical, P(5));
        layout.focus = P(5);
        let mut t = Tab::new("w".into(), layout, "C:\\w".into());
        t.parked = vec![P(3), P(4)];
        t.deck = Some(P(5));
        assert_eq!(t.swap_focused(P(3)), Some(P(5)));
        assert_eq!((t.deck, t.parked.clone(), t.layout.focus), (Some(P(3)), vec![P(5), P(4)], P(3)));
        assert_eq!(t.deck_tabs(), vec![P(3), P(4), P(5)]);
        // Focus fuori dal riquadro: il riquadro resta dov'è.
        t.layout.focus = P(1);
        assert_eq!(t.swap_focused(P(4)), Some(P(1)));
        assert_eq!((t.deck, t.layout.panes(), t.parked.clone()), (Some(P(3)), vec![P(4), P(3)], vec![P(5), P(1)]));
    }

    #[test]
    fn deck_survives_serde_and_is_optional() {
        use crate::entity::layout::PaneId as P;
        let mut t = Tab::new("w".into(), Layout::new(P(1)), "C:\\w".into());
        let json = serde_json::to_string(&t).unwrap();
        assert!(!json.contains("deck"), "assente se non c'è");
        let back: Tab = serde_json::from_str(&json).unwrap();
        assert_eq!(back.deck, None);
        t.parked = vec![P(2)];
        t.deck = Some(P(1));
        let back: Tab = serde_json::from_str(&serde_json::to_string(&t).unwrap()).unwrap();
        assert_eq!((back.deck, back.parked), (Some(P(1)), vec![P(2)]));
    }

    #[test]
    fn tabs_fit_or_overflow_keeping_active() {
        // Ci stanno tutte: nessun menu.
        assert_eq!(fit_tabs(&[50.0, 50.0], 1, 200.0, 4.0, 30.0), (vec![0, 1], false));
        // Troppe: le prime che stanno, più il pulsante del menu.
        assert_eq!(fit_tabs(&[50.0; 5], 0, 200.0, 4.0, 30.0), (vec![0, 1, 2], true));
        // L'attiva oltre il bordo prende il posto dell'ultima visibile.
        assert_eq!(fit_tabs(&[50.0; 5], 4, 200.0, 4.0, 30.0), (vec![0, 1, 4], true));
        // Anche se da sola non ci sta, l'attiva resta visibile.
        assert_eq!(fit_tabs(&[50.0, 300.0], 1, 100.0, 4.0, 30.0), (vec![1], true));
    }

    #[test]
    fn agent_hits_and_toggle() {
        let st = SidebarState::default();
        let one = [AgentShape::default()];
        assert_eq!(agents_hit(st, 10.0, 5.0, &one), Some(SidebarHit::SectionAgents));
        assert_eq!(agents_hit(st, SIDEBAR_W - 10.0, 5.0, &one), Some(SidebarHit::Toggle));
        assert_eq!(agents_hit(st, 10.0, HEADER_H + 1.0, &one), Some(SidebarHit::Agent(0)));
        // Senza subagent il bordo destro della riga è ancora l'agente.
        assert_eq!(agents_hit(st, SIDEBAR_W - 5.0, HEADER_H + 1.0, &one), Some(SidebarHit::Agent(0)));
        assert_eq!(agents_hit(st, 10.0, HEADER_H + AGENT_ROW_H + 1.0, &one), None);
        assert_eq!(agents_hit(st, SIDEBAR_W + 1.0, 5.0, &one), None);
    }

    #[test]
    fn subagent_rows_layout_and_hits() {
        let st = SidebarState::default();
        let shapes = [AgentShape { subs: 2, open: true }, AgentShape { subs: 3, open: false }, AgentShape::default()];
        let items = agent_items(st, &shapes);
        let hits: Vec<SidebarHit> = items.iter().map(|i| i.hit).collect();
        use SidebarHit::*;
        assert_eq!(hits, vec![SectionAgents, Agent(0), Sub(0, 0), Sub(0, 1), Agent(1), Agent(2)]);
        let y_sub1 = HEADER_H + AGENT_ROW_H + SUB_ROW_H + 1.0;
        assert_eq!(agents_hit(st, 50.0, y_sub1, &shapes), Some(Sub(0, 1)));
        // Le righe dei subagent spostano gli agenti successivi.
        let y_a1 = HEADER_H + AGENT_ROW_H + 2.0 * SUB_ROW_H + 1.0;
        assert_eq!(agents_hit(st, 50.0, y_a1, &shapes), Some(Agent(1)));
        // ▸/▾ a destra della prima riga dell'agente; la seconda riga resta l'agente.
        assert_eq!(agents_hit(st, SIDEBAR_W - 5.0, y_a1, &shapes), Some(Fold(1)));
        assert_eq!(agents_hit(st, SIDEBAR_W - 5.0, y_a1 + 25.0, &shapes), Some(Agent(1)));
        assert_eq!(agents_hit(st, SIDEBAR_W - 5.0, y_a1 + AGENT_ROW_H, &shapes), Some(Agent(2)));
        // Sezione ripiegata o colonna ridotta: niente righe dei subagent né ▸/▾.
        let folded = SidebarState { agents_folded: true, ..Default::default() };
        assert_eq!(agent_items(folded, &shapes).len(), 1);
        let strip = SidebarState { agents_collapsed: true, ..Default::default() };
        assert_eq!(agent_items(strip, &shapes).len(), 4);
        assert_eq!(agents_hit(strip, SIDEBAR_COLLAPSED_W - 2.0, HEADER_H + 1.0, &shapes), Some(Agent(0)));
    }

    #[test]
    fn subagent_fold_state() {
        let running = [SubStatus::Done, SubStatus::Running];
        let finished = [SubStatus::Done, SubStatus::Failed];
        assert!(subs_open(None, running));
        assert!(!subs_open(None, finished));
        assert!(!subs_open(Some(false), running));
        assert!(subs_open(Some(true), finished));
        assert!(subs_open(None, [SubStatus::Waiting]), "un permesso in attesa tiene aperte le righe");
        assert!(!subs_open(None, [SubStatus::Stopped]));
        assert!(!subs_open(None, []));
    }

    /// Conversazione con queste deleghe (id e stato) e questi subagenti al lavoro.
    fn chat_con_agenti(deleghe: &[(&str, DelegateStatus)], subagenti: &[&str]) -> Conversation {
        let mut c = Conversation::default();
        c.send(UserMessage::text("vai"), 1);
        for (i, (id, status)) in deleghe.iter().enumerate() {
            let mut card = DelegateCard::new(id, "documentatore", Engine::Copilot, "Commenta", 100 + i as u64);
            card.status = *status;
            card.ended_at = (!matches!(status, DelegateStatus::Running | DelegateStatus::WaitingPermission)).then(|| 200 + i as u64);
            c.apply(ChatEvent::Delegate { card }, 2);
        }
        for id in subagenti {
            let step = Step { id: (*id).into(), kind: StepKind::Task, title: format!("cerca {id}"), ..Default::default() };
            c.apply(ChatEvent::Step { step }, 3);
        }
        c
    }

    fn row_ids(rows: &[SubRow]) -> Vec<&str> {
        rows.iter()
            .filter_map(|r| r.agent.as_ref())
            .map(|a| match a {
                AgentId::Delegate(id) | AgentId::Step(id) => id.as_str(),
            })
            .collect()
    }

    #[test]
    fn solo_gli_agenti_attivi_della_chat_in_colonna() {
        let mut c = chat_con_agenti(
            &[("d1", DelegateStatus::Finished), ("d2", DelegateStatus::Running), ("d3", DelegateStatus::WaitingPermission), ("d4", DelegateStatus::Rejected)],
            &["t1", "t2"],
        );
        let step = Step { id: "r".into(), kind: StepKind::Read, title: "a.rs".into(), parent: Some("t2".into()), ..Default::default() };
        c.apply(ChatEvent::Step { step }, 4);
        let rows = SubRow::from_conversation(&c);
        assert_eq!(row_ids(&rows), ["d3", "d2", "t1", "t2"], "solo gli attivi, prima chi aspetta un permesso poi chi lavora");
        let status: Vec<SubStatus> = rows.iter().map(|r| r.status).collect();
        use SubStatus::{Running, Waiting};
        assert_eq!(status, [Waiting, Running, Running, Running]);
        assert_eq!((rows[1].title.as_str(), rows[1].activity.as_str()), ("documentatore", "GitHub Copilot"));
        assert_eq!((rows[2].title.as_str(), rows[2].activity.as_str()), ("cerca t1", "subagente"), "nessun passo ancora");
        assert_eq!(rows[3].activity, "Letto a.rs", "che cosa sta facendo");
    }

    #[test]
    fn con_tutti_gli_agenti_finiti_non_ci_sono_righe() {
        let c = chat_con_agenti(&[("d1", DelegateStatus::Finished), ("d2", DelegateStatus::Rejected)], &[]);
        assert!(SubRow::from_conversation(&c).is_empty());
        let mut c = chat_con_agenti(&[], &["t1"]);
        c.apply(ChatEvent::StepDone { id: "t1".into(), status: StepStatus::Done, summary: None, output: None, exit_code: None }, 9);
        assert!(SubRow::from_conversation(&c).is_empty());
    }

    #[test]
    fn le_righe_della_chat_si_richiudono_quando_hanno_finito_tutti() {
        let open = |choice, c: &Conversation| subs_open(choice, SubRow::from_conversation(c).iter().map(|r| r.status));
        let mut c = chat_con_agenti(&[("d1", DelegateStatus::Finished)], &["t1"]);
        assert!(open(None, &c), "il subagente lavora");
        assert!(!open(Some(false), &c), "▸ dell'utente");
        c.apply(ChatEvent::StepDone { id: "t1".into(), status: StepStatus::Done, summary: None, output: None, exit_code: None }, 9);
        assert!(!open(None, &c), "finito l'ultimo attivo non resta nessuna riga da tenere aperta");
        assert!(open(None, &chat_con_agenti(&[("d1", DelegateStatus::WaitingPermission)], &[])));
    }

    #[test]
    fn il_click_sulla_riga_porta_al_suo_agente() {
        let c = chat_con_agenti(&[("d1", DelegateStatus::Running), ("d2", DelegateStatus::Running)], &["t1"]);
        let rows = SubRow::from_conversation(&c);
        let shapes = [AgentShape::default(), AgentShape { subs: rows.len(), open: true }];
        let st = SidebarState::default();
        for (j, id) in [AgentId::Delegate("d1".into()), AgentId::Delegate("d2".into()), AgentId::Step("t1".into())].iter().enumerate() {
            let hit = SidebarHit::Sub(1, j);
            let zone = agent_items(st, &shapes).into_iter().find(|i| i.hit == hit).unwrap();
            assert_eq!(agents_hit(st, 50.0, zone.y + zone.h / 2.0, &shapes), Some(hit));
            assert_eq!(rows[j].agent.as_ref(), Some(id), "due deleghe allo stesso agente restano distinte");
        }
    }

    #[test]
    fn tab_remembers_open_document() {
        use crate::entity::workdoc::{DocKind, OpenDoc};
        let mut t = Tab::new("a".into(), Layout::new(PaneId(1)), r"C:\Work\App".into());
        let inside = OpenDoc { path: r"c:\work\app\src\a.rs".into(), kind: DocKind::Split, view: Default::default() };
        let outside = OpenDoc { path: r"C:\Other\b.rs".into(), kind: DocKind::Edit, view: Default::default() };
        let set = crate::entity::doc_tabs::DocSet { docs: vec![inside.clone(), outside.clone()], active: Some(0) };
        t.remember_docs(set.clone());
        assert_eq!(t.take_docs(), set);
        assert!(t.take_docs().is_empty());
    }

    #[test]
    fn subrow_from_subagent_prefers_description_and_last_tool() {
        let mut s = Subagent {
            tool_use_id: "t".into(),
            agent_id: None,
            kind: "Explore".into(),
            description: "Cerca".into(),
            prompt_head: String::new(),
            status: SubStatus::Running,
            last_tool: String::new(),
            tools: 0,
            started: None,
            ended: None,
            file_id: None,
            transcript: None,
        };
        let r = SubRow::from_subagent(&s);
        assert_eq!((r.title.as_str(), r.activity.as_str()), ("Cerca", "Explore"));
        s.last_tool = "Read a.rs".into();
        s.description.clear();
        let r = SubRow::from_subagent(&s);
        assert_eq!((r.title.as_str(), r.activity.as_str()), ("Explore", "Read a.rs"));
    }

    #[test]
    fn fit_path_keeps_the_tail() {
        let m = |s: &str| s.chars().count() as f32 * 10.0;
        assert_eq!(fit_path("~\\a\\b", 100.0, m), "~\\a\\b");
        assert_eq!(fit_path("~\\progetti\\spritzer", 100.0, m), "…\\spritzer");
        assert_eq!(fit_path("~\\progetti\\spritzer", 60.0, m), "…itzer");
        assert_eq!(fit_path("abc", 0.0, m), "");
    }

    #[test]
    fn fit_text_adds_ellipsis() {
        let m = |s: &str| s.chars().count() as f32 * 10.0;
        assert_eq!(fit_text("abcdef", 60.0, m), "abcdef");
        assert_eq!(fit_text("abcdef", 50.0, m), "abcd…");
        assert_eq!(fit_text("ab cdef", 40.0, m), "ab…");
        assert_eq!(fit_text("abcdef", 10.0, m), "…");
        assert_eq!(fit_text("abcdef", 5.0, m), "");
        assert_eq!(fit_text("abcdef", 0.0, m), "");
    }

    #[test]
    fn agents_toggle_leaves_left_column_alone() {
        let mut s = SidebarState::default();
        let left = s.width();
        assert_eq!(s.agents_width(), SIDEBAR_W);
        s.toggle_agents_collapse();
        assert!(s.agents_collapsed && !s.collapsed);
        assert_eq!((s.width(), s.agents_width()), (left, SIDEBAR_COLLAPSED_W));
        s.toggle_collapse();
        assert_eq!(s.agents_width(), SIDEBAR_COLLAPSED_W);
        s.toggle_agents_collapse();
        assert_eq!(s.agents_width(), SIDEBAR_W);
        s.hidden = true;
        s.toggle_agents_collapse();
        assert!(!s.hidden);
    }

    #[test]
    fn agent_hits_folded_collapsed_hidden() {
        // AGENTI ripiegata: nessuna riga agente.
        let st = SidebarState { agents_folded: true, ..Default::default() };
        let one = [AgentShape::default()];
        assert_eq!(agents_hit(st, 10.0, HEADER_H + 1.0, &one), None);
        // Agenti ridotti: striscia con il pulsante in cima, poi le iniziali.
        let st = SidebarState { agents_collapsed: true, ..Default::default() };
        assert_eq!(agents_hit(st, 10.0, 5.0, &one), Some(SidebarHit::Toggle));
        assert_eq!(agents_hit(st, 10.0, HEADER_H + 1.0, &one), Some(SidebarHit::Agent(0)));
        assert_eq!(agents_hit(st, 10.0, HEADER_H + COL_AGENT_H + 1.0, &one), None);
        assert_eq!(agents_hit(st, SIDEBAR_COLLAPSED_W + 1.0, 5.0, &one), None);
        // La colonna di sinistra compressa non tocca gli agenti.
        let st = SidebarState { collapsed: true, ..Default::default() };
        assert_eq!(agents_hit(st, 10.0, 5.0, &one), Some(SidebarHit::SectionAgents));
        // Nascosta: niente.
        let st = SidebarState { hidden: true, ..Default::default() };
        assert_eq!(agents_hit(st, 10.0, 5.0, &one), None);
    }

    #[test]
    fn menu_ids_map_to_choices() {
        assert_eq!(plus_choice(1, &[]), Some(MenuChoice::Workspace));
        assert_eq!(plus_choice(11, &[]), Some(MenuChoice::Shell(Program::GitBash)));
        assert_eq!(plus_choice(12, &[]), Some(MenuChoice::Shell(Program::Claude)));
        assert_eq!(plus_choice(14, &[]), Some(MenuChoice::Shell(Program::OpenCode)));
        assert_eq!(plus_choice(15, &[]), Some(MenuChoice::Shell(Program::Copilot)));
        assert_eq!(plus_choice(16, &[]), Some(MenuChoice::Shell(Program::Antigravity)));
        assert_eq!(plus_choice(17, &[]), Some(MenuChoice::Shell(Program::Sandbox)));
        assert_eq!(plus_choice(18, &[]), None);
        assert_eq!(plus_choice(0, &[]), None);
        assert_eq!(program_choice(13, &[]), Some(Some(Program::Codex)));
        assert_eq!(program_choice(0, &[]), None); // titolo disabilitato
        let pm = program_menu("C:\\x\\proj", &[]);
        assert_eq!(program_choice(pm.items.last().unwrap().id, &[]), Some(None), "ultima voce: nessun terminale");
        assert_eq!(program_menu("C:\\x\\proj", &[]).items[0].label, "Avvia in proj");
        let plus = plus_menu(&[]).items;
        assert_eq!(plus.len(), 5);
        assert_eq!(plus[1].label, "Nuova conversazione");
        assert_eq!(plus_choice(plus[1].id, &[]), Some(MenuChoice::NewChat));
        assert_eq!(program_choice(ID_NEW_CHAT, &[]), None, "un workspace nuovo parte da un terminale");
    }

    #[test]
    fn worktree_menu_items_and_ids() {
        use crate::boundary::system::git::Worktree;
        assert!(worktree_items(&[]).is_empty());
        let w = |b: &str, missing: bool| Worktree { path: "C:\\w".into(), branch: Some(b.into()), head: "abc".into(), missing, ..Default::default() };
        let items = worktree_items(&[w("main", false), w("feat", true)]);
        assert_eq!(items.len(), 3);
        assert_eq!(items[1].label, "Nuovo workspace in un worktree…");
        assert_eq!(items[2].submenu.len(), 2);
        assert!(items[2].submenu[0].enabled);
        assert!(!items[2].submenu[1].enabled, "cartella mancante: voce disattivata");
        assert_eq!(plus_choice(items[1].id, &[]), Some(MenuChoice::NewWorktree));
        assert_eq!(plus_choice(items[2].submenu[1].id, &[]), Some(MenuChoice::OpenWorktree(1)));
    }

    #[test]
    fn real_workspace_survives_without_terminals() {
        use crate::entity::layout::PaneId as P;
        let placeholder = Tab::new(String::new(), Layout::new(P(9)), String::new());
        assert!(!placeholder.is_real());
        assert!(!placeholder.keep(|_| false), "segnaposto senza terminali: scartato");
        assert!(placeholder.keep(|p| p == P(9)), "con un terminale vivo resta");
        let empty = Tab::new("w".into(), Layout::new(P(9)), "C:\\w".into());
        assert!(empty.is_real() && empty.keep(|_| false) && !empty.has_live(|_| false));
    }

    #[test]
    fn drop_pane_keeps_workspace_with_placeholder_leaf() {
        use crate::entity::layout::PaneId as P;
        let mut layout = Layout::new(P(1));
        layout.split(P(1), Axis::Vertical, P(2));
        let mut t = Tab::new("w".into(), layout, "C:\\w".into());
        t.parked = vec![P(3)];
        assert_eq!(t.drop_pane(P(3), P(50)), None, "in tab: sparisce dalla barra");
        assert_eq!(t.drop_pane(P(1), P(50)), None, "il fratello prende il posto");
        assert_eq!(t.layout.panes(), vec![P(2)]);
        t.parked = vec![P(4)];
        assert_eq!(t.drop_pane(P(2), P(50)), Some(P(4)), "entra il primo in tab");
        assert_eq!(t.layout.panes(), vec![P(4)]);
        assert_eq!(t.drop_pane(P(4), P(50)), None);
        assert_eq!(t.layout.panes(), vec![P(50)], "ultimo: foglia segnaposto");
        assert_eq!(t.layout.focus, P(50));
        assert!(t.parked.is_empty() && t.keep(|_| false));
        assert_eq!(t.drop_pane(P(77), P(51)), None, "id sconosciuto: nulla cambia");
        assert_eq!(t.layout.panes(), vec![P(50)]);
    }

    #[test]
    fn restored_workspace_without_live_panes() {
        use crate::entity::layout::PaneId as P;
        // Salvato vuoto: la foglia senza terminale non riparte, il workspace resta.
        let mut t = Tab::new("w".into(), Layout::new(P(5)), "C:\\w".into());
        assert!(t.settle_restored(|_| false, P(60)));
        assert_eq!(t.layout.panes(), vec![P(60)]);
        // Un terminale non ripartito nella pagina: lo sostituisce il primo in tab vivo.
        let mut layout = Layout::new(P(1));
        layout.split(P(1), Axis::Vertical, P(2));
        let mut t = Tab::new("w".into(), layout, "C:\\w".into());
        t.parked = vec![P(3), P(4)];
        let live = |p: P| p == P(2) || p == P(4);
        assert!(t.settle_restored(live, P(60)));
        assert_eq!(t.layout.panes(), vec![P(2)]);
        assert_eq!(t.layout.focus, P(2));
        assert_eq!(t.parked, vec![P(4)]);
        let mut t = Tab::new("w".into(), Layout::new(P(1)), "C:\\w".into());
        t.parked = vec![P(3)];
        assert!(t.settle_restored(|p| p == P(3), P(60)));
        assert_eq!((t.layout.panes(), t.parked.is_empty()), (vec![P(3)], true));
        // Segnaposto salvato (vecchie versioni): scartato.
        let mut t = Tab::new(String::new(), Layout::new(P(7)), String::new());
        assert!(!t.settle_restored(|_| false, P(60)));
    }

    #[test]
    fn picker_close_button_and_delete_key() {
        let row = |n: &str| WsRow { name: n.into(), folder: String::new(), shells: 0, dot: None, active: false, branch: String::new() };
        let mut p = WsPicker::new(vec![row("a"), row("b")], 0);
        p.open_at(0.0, 0.0, (1000.0, 1000.0));
        let r1 = p.row_rect(1);
        let c1 = p.close_rect(1);
        assert_eq!(p.click(c1.x + c1.w / 2.0, c1.y + c1.h / 2.0), PickerEvent::CloseWs(1));
        assert_eq!(p.click(r1.x + 30.0, r1.y + r1.h / 2.0), PickerEvent::Choose(1));
        assert!(p.mouse_move(c1.x + 1.0, c1.y + 1.0) && p.hover_close);
        assert_eq!(p.key(0x2E), PickerEvent::CloseWs(0));
    }
}
