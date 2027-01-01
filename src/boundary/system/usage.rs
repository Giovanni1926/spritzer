//! Barra del consumo agenti (Claude Code / Codex) per il pane con il focus.
//!
//! Fonti, tutte locali e in sola lettura:
//! - **Claude Code**: transcript `%USERPROFILE%\.claude\projects\<cwd codificato>\*.jsonl`
//!   (o `CLAUDE_CONFIG_DIR\projects`). La cartella è il cwd con ogni carattere non
//!   alfanumerico ASCII sostituito da `-` (`C:\a b\c.d` → `C--a-b-c-d`). Si prende il file
//!   modificato più di recente e si sommano i `message.usage` dei messaggi `assistant`
//!   (deduplicati per `message.id`: Claude Code scrive una riga per blocco di contenuto).
//!   I limiti 5h/settimanali NON sono nei transcript: arrivano dal bridge `statusLine`
//!   (`src/boundary/cli/statusline.rs`), che salva il JSON di Claude Code in
//!   `%LOCALAPPDATA%\spritzer\cc\<session_id>.json`. Il session_id coincide con il nome del
//!   transcript, quindi l'associazione al pane è: cwd → transcript → session_id → JSON.
//!   I limiti sono dell'account: se il JSON della sessione non li ha, si usano quelli del JSON
//!   più recente di qualsiasi sessione (se il reset non è ancora passato).
//! - **Codex**: rollout `%USERPROFILE%\.codex\sessions\YYYY\MM\DD\rollout-*.jsonl`
//!   (o `CODEX_HOME\sessions`), il più recente il cui `session_meta.cwd` coincide con il cwd
//!   del pane. Eventi `token_count`: token totali/ultima chiamata e `rate_limits`.
//! - **GitHub Copilot CLI**: `COPILOT_HOME\session-state\<id>\events.jsonl` (default
//!   `%USERPROFILE%\.copilot`), il più recente il cui `session.start` (`data.context.cwd`)
//!   coincide con il cwd del pane (anche quando la CLI è avviata da una shell). Contesto
//!   dalla chiamata più recente, finestra da `maxPromptTokens` (128k se manca), modello da
//!   `usage.model`/`data.model`/`session.model_change`. Formato attuale `session.usage_record`
//!   (deduplicato per id evento): `inputTokens` comprende la cache (input netto = input - cache
//!   read/write), `reasoningTokens` è già dentro `outputTokens`. Ripiego senza usage_record:
//!   `session.shutdown` → `modelMetrics`, con delta fra shutdown successivi e deduplica per
//!   `usageId` o `sourceSessionId`+`sequence`. Nessun limite né costo in USD (Copilot fattura
//!   richieste premium; il costo stimato resta nel pannello consumo).
//!
//! Lettura in un thread di background, incrementale dall'ultimo offset, al più ogni
//! [`POLL`] e solo se c'è un pane agente con il focus e la barra è attiva; quando i dati
//! cambiano il thread sveglia la UI (`Wake::Usage`).
//!
//! ## Contesto della sessione (modello condiviso)
//! Per ogni agente `Snapshot::context_tokens` sono i token dell'ultima chiamata della sessione e
//! `Snapshot::context_window` è la finestra del modello quando è nota (`None` altrimenti). La
//! barra mostra «contesto usato / finestra» con barretta e percentuale solo se la finestra è
//! nota; senza finestra mostra solo i token usati, senza barretta né percentuale. La barra
//! riconosce l'agente anche quando è avviato dentro una shell, guardando i processi discendenti
//! del pane (`opencode`, `copilot`, `claude`, `codex`) oltre a OSC 7501, programma e titolo.
//!
//! ## Piani (fonti consultate il 2026-12-11)
//! - Claude: <https://support.claude.com/en/articles/11647753-how-do-usage-and-length-limits-work>,
//!   <https://support.claude.com/en/articles/11049741-what-is-the-max-plan>,
//!   <https://support.claude.com/en/articles/17728952-what-is-the-ultra-plan>,
//!   <https://code.claude.com/docs/en/statusline>. Pro: limite di sessione 5 h + limite
//!   settimanale su tutti i modelli; Max: 5×/20× Pro ogni 5 h e ogni settimana, più un limite
//!   settimanale separato per Fable; Ultra: 10× Pro a settimana, nessun limite 5 h se l'account
//!   è verificato; Team/Enterprise a posti: limiti per posto; limiti condivisi fra claude.ai e
//!   Claude Code. Anthropic NON pubblica numeri assoluti di token: si mostra solo la
//!   percentuale che Claude Code riceve (`rate_limits`). API: nessun limite di piano, si paga
//!   a consumo → si mostra la spesa stimata dai prezzi per token.
//! - Codex: <https://learn.chatgpt.com/docs/pricing> (ex developers.openai.com/codex/pricing).
//!   Plus e Business standard: messaggi locali per finestra di 5 h (stime per modello, non
//!   limiti fissi) + limiti settimanali; Pro ($100/$200/$500): al momento nessun limite 5 h;
//!   Enterprise/Edu con prezzi flessibili: a crediti, senza limiti fissi; API key: prezzi API,
//!   fuori dai limiti ChatGPT. Le percentuali arrivano da `rate_limits` nei rollout.
//!
//! ## Ripartizione del contesto (stima, stile `/context`)
//! La prima risposta della sessione dà la quota fissa (`input + cache_creation + cache_read`:
//! prompt di sistema, tool, MCP, memoria e primo messaggio); la crescita successiva sono i
//! messaggi. La memoria (CLAUDE.md, MEMORY.md) è stimata dalla dimensione dei file con i
//! rapporti calibrati di `entity::tokens` (prosa ≈2,17 caratteri per token). I tool MCP non
//! sono separabili dai file locali: restano nella quota
//! "sistema + tool". Buffer di autocompact: la compattazione scatta ~33k token prima della
//! finestra di autocompact (doc: 400k → ~367k, 1M → ~967k,
//! <https://code.claude.com/docs/en/model-config>); la finestra si ricava dalla statusLine
//! (`total_input_tokens / used_percentage`), da `CLAUDE_CODE_AUTO_COMPACT_WINDOW`, da
//! `autoCompactWindow` in settings.json, o vale 400k sui modelli 1M (default `auto`).

use crate::entity::config::Config;
use crate::entity::tokens::{self, ModelFamily, TextKind};
use crate::entity::layout::Rect;
use crate::boundary::cli::statusline::{Spend, StatusLine};
use crate::boundary::platform::gfx::{Draw, hex};
use crate::boundary::platform::os::{self, ProcessInfo};
use crate::boundary::system::pane_processes;
use crate::entity::theme::Theme;
use serde_json::Value;
use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use crate::control::input::{Wake, Waker};

pub use super::session_files::transcript::encode_project_dir;
pub(crate) use super::session_files::tail::Tail;
pub(crate) use super::session_files::transcript::{
    PaneSession, claude_home, claude_projects_dir, claude_transcript, codex_sessions_dir, copilot_home, copilot_sessions_dir, mtime,
    opencode_db_path, same_dir, session_transcript, session_transcript_in, subdirs_desc,
};

/// Messaggio con cui il thread di lettura chiede alla finestra di ridisegnare la barra.
/// Altezza della striscia (DIP), sopra la barra di stato.
pub const BAR_H: f32 = 24.0;
/// Intervallo minimo fra due controlli dei file.
const POLL: Duration = Duration::from_secs(2);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Agent {
    Claude,
    Codex,
    OpenCode,
    Copilot,
    /// Antigravity CLI: rilevata per icona e conversazioni, senza dati di consumo.
    Antigravity,
}

/// Nome dell'app per [`Agent`], come in `PaneState::app`.
pub fn app_name(agent: Agent) -> &'static str {
    match agent {
        Agent::Claude => "claude-code",
        Agent::Codex => "codex",
        Agent::OpenCode => "opencode",
        Agent::Copilot => "copilot",
        Agent::Antigravity => "antigravity",
    }
}

/// Riconosce l'agente dal campo `app` (OSC 7501 o programma avviato) o, in mancanza, dal titolo VT.
pub fn detect(app: Option<&str>, title: &str) -> Option<Agent> {
    let find = |s: &str| {
        let s = s.to_ascii_lowercase();
        if s.contains("claude") {
            Some(Agent::Claude)
        } else if s.contains("codex") {
            Some(Agent::Codex)
        } else if s.contains("opencode") {
            Some(Agent::OpenCode)
        } else if s.contains("copilot") {
            Some(Agent::Copilot)
        } else if s.contains("antigravity") || s == "agy" {
            Some(Agent::Antigravity)
        } else {
            None
        }
    };
    if let Some(a) = app.and_then(find) {
        return Some(a);
    }
    let t = title.to_ascii_lowercase();
    if t.contains("claude code") {
        Some(Agent::Claude)
    } else if t.contains("codex") {
        Some(Agent::Codex)
    } else if t.contains("opencode") {
        Some(Agent::OpenCode)
    } else if t.contains("copilot") {
        Some(Agent::Copilot)
    } else if t.contains("antigravity") {
        Some(Agent::Antigravity)
    } else {
        None
    }
}

/// `true` se il nome di un processo o il primo elemento della sua riga di comando è `agy`
/// (parola intera: «agy» compare dentro altre parole).
fn is_agy(s: &str) -> bool {
    let first = crate::boundary::system::programs::first_token(s);
    std::path::Path::new(first).file_stem().is_some_and(|n| n.eq_ignore_ascii_case("agy"))
}

/// Riconosce l'agente fra i processi discendenti del pane (nome dell'eseguibile, poi riga di
/// comando: copre gli agenti avviati dentro una shell o via `node`).
pub fn detect_processes(processes: &[ProcessInfo]) -> Option<Agent> {
    let find = |s: &str| {
        let s = s.to_ascii_lowercase();
        if s.contains("opencode") {
            Some(Agent::OpenCode)
        } else if s.contains("copilot") {
            Some(Agent::Copilot)
        } else if s.contains("claude") {
            Some(Agent::Claude)
        } else if s.contains("codex") {
            Some(Agent::Codex)
        } else if is_agy(&s) {
            Some(Agent::Antigravity)
        } else {
            None
        }
    };
    // Prima i discendenti (il processo radice è la shell o l'agente stesso).
    for p in processes.iter().skip(1) {
        if let Some(a) = find(&p.name) {
            return Some(a);
        }
    }
    for p in processes.iter().skip(1) {
        if let Some(a) = find(&p.cmdline) {
            return Some(a);
        }
    }
    // Il processo radice conta solo per nome: la riga di comando di una shell può citare un
    // comando senza che l'agente stia girando.
    processes.first().and_then(|p| find(&p.name))
}

/// Agente del pane: prima OSC 7501 / programma / titolo, poi i processi discendenti.
pub fn detect_pane(app: Option<&str>, title: &str, pid: Option<u32>) -> Option<Agent> {
    detect(app, title).or_else(|| detect_processes(&pane_processes::of(pid)))
}

/// Come [`detect_pane`], restituendo anche i processi del pane (per legare la sessione giusta).
pub fn detect_pane_agent(app: Option<&str>, title: &str, pid: Option<u32>) -> Option<(Agent, Vec<ProcessInfo>)> {
    let processes = pane_processes::of(pid);
    let agent = detect(app, title).or_else(|| detect_processes(&processes))?;
    Some((agent, processes))
}

/// Cosa osservare: agente e cartella di lavoro del pane con il focus.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Target {
    pub agent: Agent,
    pub cwd: String,
    /// File che lega il pane alla sua sessione di Claude Code
    /// ([`crate::boundary::cli::statusline::pane_session_file`]): con più sessioni nella stessa
    /// cartella, il transcript più recente potrebbe essere di un altro pane.
    pub pane_session: Option<PathBuf>,
    /// Processo radice del pane (la shell o l'agente avviato nella ConPTY): la sessione di
    /// Claude Code si trova fra i suoi discendenti ([`session_transcript`]).
    pub pid: Option<u32>,
    /// Processi del pane (radice e discendenti, con nome e riga di comando): servono a legare
    /// la sessione giusta anche per gli agenti avviati dentro una shell.
    pub processes: Vec<ProcessInfo>,
}

/// Limite di utilizzo (finestra 5h o settimanale).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Limit {
    pub used_percent: f64,
    pub window_minutes: Option<u64>,
    /// Istante del reset, secondi Unix.
    pub resets_at: Option<i64>,
}

/// Dati da mostrare per la sessione corrente.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Snapshot {
    pub model: String,
    pub input: u64,
    pub output: u64,
    pub cache_read: u64,
    pub cache_write: u64,
    /// Token dell'ultima chiamata (contesto attuale).
    pub context_tokens: u64,
    /// Finestra del modello, quando nota (`None` = sconosciuta: niente valori inventati).
    pub context_window: Option<u64>,
    pub cost_usd: Option<f64>,
    pub primary: Option<Limit>,
    pub secondary: Option<Limit>,
    /// Prompt della prima richiesta: sistema + tool + MCP + memoria + primo messaggio.
    pub base_tokens: u64,
    /// Stima dei token del primo messaggio utente (Claude).
    pub first_msg_tokens: u64,
    /// Stima dei token dei file di memoria (CLAUDE.md, MEMORY.md) caricati da Claude Code.
    pub memory_tokens: u64,
    /// Finestra di autocompact (Claude), se nota.
    pub autocompact_window: Option<u64>,
    /// Limite di spesa (gateway Claude).
    pub spend: Option<Spend>,
    /// Costo della sessione secondo Claude Code (`cost.total_cost_usd` della statusLine).
    pub cost_cc: Option<f64>,
    /// Istante (Unix) del JSON statusLine della sessione, se il bridge è attivo.
    pub statusline_at: Option<i64>,
    /// Richieste fatturate della sessione: risposte uniche dell'agente; per Copilot CLI
    /// corrisponde alle richieste premium (un `session.usage_record` per richiesta).
    pub requests: u64,
}

impl Snapshot {
    pub fn total(&self) -> u64 {
        self.input + self.output + self.cache_read + self.cache_write
    }

    /// Token dell'ultima chiamata della sessione, se noti.
    pub fn used_context(&self) -> Option<u64> {
        (self.context_tokens > 0).then_some(self.context_tokens)
    }

    /// Finestra del contesto, se nota.
    pub fn window(&self) -> Option<u64> {
        self.context_window.filter(|w| *w > 0)
    }
}

// ---------- prezzi Claude ----------

/// Prezzi in USD per milione di token. `cache_read` esplicito dove il listino lo dichiara
/// diverso dalla regola standard (0,1 × input); scrittura cache = 1,25 × input (TTL 5 min)
/// e 2 × input (TTL 1 h). Fonte: listino API Anthropic (cache del 2026-11-03).
/// | modello            | input | output | cache read | contesto |
/// |--------------------|-------|--------|------------|----------|
/// | fable-5-2/mythos-5-2 |  8  |   40   |   0,20     | 1M |
/// | fable-5-1, fable-5 / mythos | 10 | 50 | 1,00     | 1M |
/// | opus-5-5           |   4   |   20   |   0,20     | 1M |
/// | opus-5, opus-4-8/4-7/4-6 | 5 | 25 |   0,50     | 1M |
/// | sonnet-5-5         |   2   |   10   |   0,10     | 1M |
/// | sonnet-5           |   2   |   10   |   0,20     | 1M |
/// | sonnet-4-6         |   3   |   15   |   0,30     | 1M |
/// | haiku-5-5          |  0,10 |  0,50  |   0,01     | 1M |
/// | haiku-4-5          |   1   |    5   |   0,10     | 200k |
/// | altri opus / sonnet / haiku più vecchi | 15/75, 3/15, 1/5 | | | 200k |
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Price {
    pub input: f64,
    pub output: f64,
    pub cache_read: f64,
    pub context: u64,
}

pub fn claude_price(model: &str) -> Option<Price> {
    let m = model.to_ascii_lowercase();
    let p = |input: f64, output: f64, cache_read: Option<f64>, context: u64| Price {
        input,
        output,
        cache_read: cache_read.unwrap_or(input * 0.1),
        context,
    };
    const M1: u64 = 1_000_000;
    const K200: u64 = 200_000;
    Some(if m.contains("fable-5-2") || m.contains("mythos-5-2") {
        p(8.0, 40.0, Some(0.20), M1)
    } else if m.contains("fable") || m.contains("mythos") {
        p(10.0, 50.0, None, M1)
    } else if m.contains("opus-5-5") {
        p(4.0, 20.0, Some(0.20), M1)
    } else if m.contains("opus-5") || m.contains("opus-4-8") || m.contains("opus-4-7") || m.contains("opus-4-6") {
        p(5.0, 25.0, None, M1)
    } else if m.contains("opus-4-5") {
        p(5.0, 25.0, None, K200)
    } else if m.contains("opus") {
        p(15.0, 75.0, None, K200)
    } else if m.contains("sonnet-5-5") {
        p(2.0, 10.0, Some(0.10), M1)
    } else if m.contains("sonnet-5") {
        p(2.0, 10.0, None, M1)
    } else if m.contains("sonnet-4-6") {
        p(3.0, 15.0, None, M1)
    } else if m.contains("sonnet") {
        p(3.0, 15.0, None, K200)
    } else if m.contains("haiku-5-5") {
        p(0.10, 0.50, None, M1)
    } else if m.contains("haiku") {
        p(1.0, 5.0, None, K200)
    } else {
        return None;
    })
}

// ---------- Claude Code: transcript ----------

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct MsgUsage {
    pub(crate) input: u64,
    pub(crate) output: u64,
    pub(crate) cache_read: u64,
    pub(crate) cache_5m: u64,
    pub(crate) cache_1h: u64,
}

impl MsgUsage {
    pub(crate) fn from_json(u: &Value) -> Self {
        let n = |k: &str| u[k].as_u64().unwrap_or(0);
        let creation = n("cache_creation_input_tokens");
        let c1h = u["cache_creation"]["ephemeral_1h_input_tokens"].as_u64().unwrap_or(0).min(creation);
        Self { input: n("input_tokens"), output: n("output_tokens"), cache_read: n("cache_read_input_tokens"), cache_5m: creation - c1h, cache_1h: c1h }
    }
    fn prompt(&self) -> u64 {
        self.input + self.cache_read + self.cache_5m + self.cache_1h
    }
    pub(crate) fn cost(&self, p: &Price) -> f64 {
        (self.input as f64 * p.input
            + self.output as f64 * p.output
            + self.cache_read as f64 * p.cache_read
            + self.cache_5m as f64 * p.input * 1.25
            + self.cache_1h as f64 * p.input * 2.0)
            / 1e6
    }
}

/// Stato accumulato di una sessione Claude Code (un file transcript).
#[derive(Default)]
pub struct ClaudeSession {
    by_id: HashMap<String, (String, MsgUsage)>,
    last_model: String,
    /// Del thread principale.
    context: ClaudeContext,
    /// Caratteri del primo messaggio utente (prima della prima risposta).
    first_msg_chars: u64,
}

/// Contesto di un thread di Claude Code, seguendo il suo transcript.
#[derive(Default)]
pub(crate) struct ClaudeContext {
    /// Prompt della prima risposta: istruzioni, strumenti e primo messaggio.
    base: Option<u64>,
    used: Option<u64>,
}

impl ClaudeContext {
    pub(crate) fn reply(&mut self, u: &MsgUsage) {
        self.base.get_or_insert(u.prompt());
        self.used = Some(u.prompt() + u.output);
    }

    /// Conversazione riassunta: fino alla risposta dopo resta una stima. `postTokens` conta i soli
    /// messaggi, senza istruzioni e strumenti; alcune versioni non lo scrivono.
    pub(crate) fn compacted(&mut self, boundary: &Value) {
        let left = self.base.unwrap_or(0) + boundary["compactMetadata"]["postTokens"].as_u64().unwrap_or(0);
        self.used = self.used.map(|u| u.min(left));
    }

    pub(crate) fn used(&self) -> Option<u64> {
        self.used
    }
}

/// Stima i token del primo messaggio (prosa) con i rapporti calibrati.
pub fn estimate_tokens(chars: u64) -> u64 {
    tokens::estimate_chars(chars, TextKind::Prose, ModelFamily::Claude)
}

fn text_chars(content: &Value) -> u64 {
    match content {
        Value::String(s) => s.chars().count() as u64,
        Value::Array(a) => a.iter().map(|b| b["text"].as_str().map_or(0, |s| s.chars().count() as u64)).sum(),
        _ => 0,
    }
}

/// JSON di statusline con il suo mtime (secondi).
type Stamped = (i64, StatusLine);

impl ClaudeSession {
    pub fn feed_line(&mut self, line: &str) {
        if self.context.base.is_none()
            && self.first_msg_chars == 0
            && line.contains("\"user\"")
            && let Ok(v) = serde_json::from_str::<Value>(line)
            && v["type"] == "user"
        {
            if v["isMeta"].as_bool() != Some(true) && v["isSidechain"].as_bool() != Some(true) {
                self.first_msg_chars = text_chars(&v["message"]["content"]);
            }
            return;
        }
        if line.contains("\"compact_boundary\"") {
            if let Ok(v) = serde_json::from_str::<Value>(line)
                && v["subtype"] == "compact_boundary"
                && v["isSidechain"] != true
            {
                self.context.compacted(&v);
            }
            return;
        }
        // Filtro economico prima del parse: solo righe assistant con usage.
        if !line.contains("\"usage\"") {
            return;
        }
        let Ok(v) = serde_json::from_str::<Value>(line) else { return };
        if v["type"] != "assistant" {
            return;
        }
        let msg = &v["message"];
        if !msg["usage"].is_object() {
            return;
        }
        let model = msg["model"].as_str().unwrap_or_default();
        if model.starts_with('<') {
            return; // "<synthetic>": messaggi generati localmente, nessun consumo.
        }
        let usage = MsgUsage::from_json(&msg["usage"]);
        let id = msg["id"].as_str().or(v["requestId"].as_str()).or(v["uuid"].as_str()).unwrap_or_default().to_string();
        // Righe ripetute dello stesso messaggio: vale l'ultima (output_tokens definitivo).
        self.by_id.insert(id, (model.to_string(), usage));
        if v["isSidechain"].as_bool() != Some(true) {
            self.last_model = model.to_string();
            self.context.reply(&usage);
        }
    }

    pub fn snapshot(&self) -> Snapshot {
        let mut s = Snapshot { model: self.last_model.clone(), ..Default::default() };
        let mut cost = 0.0;
        let mut priced = true;
        for (model, u) in self.by_id.values() {
            s.input += u.input;
            s.output += u.output;
            s.cache_read += u.cache_read;
            s.cache_write += u.cache_5m + u.cache_1h;
            match claude_price(model) {
                Some(p) => cost += u.cost(&p),
                None => priced = false,
            }
        }
        s.cost_usd = (priced && !self.by_id.is_empty()).then_some(cost);
        s.context_tokens = self.context.used().unwrap_or(0);
        s.context_window = Some(claude_price(&self.last_model).map_or(200_000, |p| p.context));
        s.base_tokens = self.context.base.unwrap_or(0);
        s.first_msg_tokens = estimate_tokens(self.first_msg_chars);
        s.requests = self.by_id.len() as u64;
        s
    }
}

// ---------- Codex: rollout ----------

/// Stato accumulato di una sessione Codex (un file rollout).
#[derive(Default)]
pub struct CodexSession {
    pub cwd: Option<String>,
    snap: Snapshot,
}

impl CodexSession {
    pub fn feed_line(&mut self, line: &str) {
        let Ok(v) = serde_json::from_str::<Value>(line) else { return };
        // Formato attuale: {type, payload:{type,...}}; formato vecchio: campi al primo livello.
        let p = if v["payload"].is_object() { &v["payload"] } else { &v };
        let outer = v["type"].as_str().unwrap_or_default();
        let inner = p["type"].as_str().unwrap_or_default();
        if outer == "session_meta" || (self.cwd.is_none() && p["cwd"].is_string() && p["id"].is_string()) {
            self.cwd = p["cwd"].as_str().map(str::to_string);
        }
        if outer == "turn_context" {
            if let Some(m) = p["model"].as_str() {
                self.snap.model = m.to_string();
            }
            return;
        }
        if inner != "token_count" && outer != "token_count" {
            return;
        }
        let event_time = v["timestamp"].as_str().and_then(parse_rfc3339);
        let info = &p["info"];
        if info.is_object() {
            self.snap.requests += 1;
            let total = field(info, "total_token_usage", "totalTokenUsage");
            let n = |o: &Value, a: &str, b: &str| field(o, a, b).as_u64().unwrap_or(0);
            let cached = n(total, "cached_input_tokens", "cachedInputTokens");
            self.snap.input = n(total, "input_tokens", "inputTokens").saturating_sub(cached);
            self.snap.cache_read = cached;
            self.snap.output = n(total, "output_tokens", "outputTokens");
            let last = field(info, "last_token_usage", "lastTokenUsage");
            let lt = n(last, "total_tokens", "totalTokens");
            self.snap.context_tokens = if lt > 0 { lt } else { n(last, "input_tokens", "inputTokens") + n(last, "output_tokens", "outputTokens") };
            if self.snap.base_tokens == 0 {
                // Prima richiesta: istruzioni, tool, AGENTS.md e primo messaggio.
                self.snap.base_tokens = n(last, "input_tokens", "inputTokens");
            }
            if let Some(w) = field(info, "model_context_window", "modelContextWindow").as_u64().filter(|w| *w > 0) {
                self.snap.context_window = Some(w);
            }
        }
        let rl = field(p, "rate_limits", "rateLimits");
        if rl.is_object() {
            self.snap.primary = parse_limit(&rl["primary"], event_time).or(self.snap.primary.take());
            self.snap.secondary = parse_limit(&rl["secondary"], event_time).or(self.snap.secondary.take());
        }
    }

    pub fn snapshot(&self) -> Snapshot {
        self.snap.clone()
    }
}

pub(crate) fn field<'a>(v: &'a Value, snake: &str, camel: &str) -> &'a Value {
    if v[snake].is_null() { &v[camel] } else { &v[snake] }
}

pub(crate) fn parse_limit(v: &Value, event_time: Option<i64>) -> Option<Limit> {
    let used = field(v, "used_percent", "usedPercent").as_f64()?;
    let window_minutes = field(v, "window_minutes", "windowMinutes").as_u64();
    let at = field(v, "resets_at", "resetsAt");
    let resets_at = at
        .as_i64()
        .or_else(|| at.as_str().and_then(parse_rfc3339))
        .or_else(|| Some(event_time? + field(v, "resets_in_seconds", "resetsInSeconds").as_i64()?));
    Some(Limit { used_percent: used, window_minutes, resets_at })
}

/// `2026-12-11T10:20:30.123Z` / `+01:00` → secondi Unix.
pub fn parse_rfc3339(s: &str) -> Option<i64> {
    let b = s.as_bytes();
    if b.len() < 19 {
        return None;
    }
    let num = |r: std::ops::Range<usize>| s.get(r)?.parse::<i64>().ok();
    let (y, mo, d, h, mi, se) = (num(0..4)?, num(5..7)?, num(8..10)?, num(11..13)?, num(14..16)?, num(17..19)?);
    // Giorni dal 1970-01-01 (algoritmo "days from civil").
    let y2 = if mo <= 2 { y - 1 } else { y };
    let era = y2.div_euclid(400);
    let yoe = y2 - era * 400;
    let doy = (153 * (if mo > 2 { mo - 3 } else { mo + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    let mut t = days * 86_400 + h * 3600 + mi * 60 + se;
    let tail = &s[19..];
    let tz = tail.trim_start_matches(|c: char| c == '.' || c.is_ascii_digit());
    if let Some(sign) = tz.chars().next().filter(|c| *c == '+' || *c == '-') {
        let off = num(s.len() - tz.len() + 1..s.len() - tz.len() + 3)? * 3600 + num(s.len() - tz.len() + 4..s.len() - tz.len() + 6)? * 60;
        t -= if sign == '+' { off } else { -off };
    }
    Some(t)
}

#[derive(Default)]
struct ClaudeTracker {
    tail: Option<Tail>,
    session: ClaudeSession,
    /// JSON statusLine già letti: percorso → (mtime, dati).
    cc_cache: HashMap<PathBuf, (SystemTime, StatusLine)>,
    /// Stime lente da ricalcolare di rado: (cwd, quando, token memoria, autocompact da config).
    slow: Option<(String, Instant, u64, Option<u64>)>,
    /// Modello e finestra dell'ultima sessione di ogni pane (pid della shell): dopo `/clear` quella
    /// nuova non ha ancora un transcript che li dica.
    last_model: HashMap<u32, (String, u64)>,
}

impl ClaudeTracker {
    fn poll(&mut self, cwd: &str, pid: Option<u32>, processes: &[ProcessInfo], pane_session: Option<&Path>) -> Option<Snapshot> {
        // Prima la sessione che gira fra i processi del pane, poi quella legata al pane da
        // hook/statusLine, infine la più recente della cartella.
        let pids: Vec<u32> = if processes.is_empty() {
            pid.map(os::process_tree).unwrap_or_default()
        } else {
            processes.iter().map(|p| p.pid).collect()
        };
        let path = match session_transcript_in(&pids) {
            Some(PaneSession::Transcript(p)) => p,
            Some(PaneSession::Pending) => {
                self.tail = None;
                self.session = ClaudeSession::default();
                let limits = self.account_limits(cwd);
                let Some((model, window)) = pid.and_then(|p| self.last_model.get(&p)) else { return limits };
                return Some(Snapshot { model: model.clone(), context_window: Some(*window), ..limits.unwrap_or_default() });
            }
            None => pane_session.and_then(crate::boundary::cli::statusline::pane_transcript).or_else(|| claude_transcript(cwd))?,
        };
        if self.tail.as_ref().is_none_or(|t| t.path != path) {
            self.tail = Some(Tail::new(path.clone()));
            self.session = ClaudeSession::default();
        }
        let tail = self.tail.as_mut()?;
        let session = &mut self.session;
        if tail.read_new(|l| session.feed_line(l)).is_none() {
            self.tail = None;
            self.session = ClaudeSession::default();
            return None;
        }
        let mut s = self.session.snapshot();
        if self.slow.as_ref().is_none_or(|(c, t, ..)| c != cwd || t.elapsed() > Duration::from_secs(30)) {
            self.slow = Some((cwd.to_string(), Instant::now(), memory_estimate(cwd), configured_autocompact()));
        }
        let (_, _, memory, acw) = self.slow.clone()?;
        s.memory_tokens = memory;
        s.autocompact_window = acw;
        let session_id = path.file_stem().and_then(|n| n.to_str()).unwrap_or_default().to_string();
        let now = unix_now();
        if let Some(dir) = crate::boundary::cli::statusline::cc_dir() {
            let (own, newest) = self.read_cc(&dir, &session_id, cwd);
            apply_statusline(&mut s, own.as_ref().map(|(t, sl)| (sl, *t)), newest.as_ref().map(|(t, sl)| (sl, *t)), now);
        }
        if let (Some(pid), Some(window), false) = (pid, s.window(), s.model.is_empty()) {
            self.last_model.insert(pid, (s.model.clone(), window));
        }
        Some(s)
    }

    /// Sessione senza transcript: solo i limiti, che sono dell'account e non di una sessione.
    fn account_limits(&mut self, cwd: &str) -> Option<Snapshot> {
        let dir = crate::boundary::cli::statusline::cc_dir()?;
        let (_, newest) = self.read_cc(&dir, "", cwd);
        let mut s = Snapshot::default();
        apply_statusline(&mut s, None, newest.as_ref().map(|(t, sl)| (sl, *t)), unix_now());
        (s.primary.is_some() || s.secondary.is_some() || s.spend.is_some()).then_some(s)
    }

    /// JSON della sessione (per session_id, o per cwd se il nome non coincide) e JSON più
    /// recente con `rate_limits` fra tutte le sessioni. Toglie i file vecchi di oltre 7 giorni.
    fn read_cc(&mut self, dir: &Path, session_id: &str, cwd: &str) -> (Option<Stamped>, Option<Stamped>) {
        let Ok(rd) = std::fs::read_dir(dir) else { return (None, None) };
        let now = SystemTime::now();
        let mut seen = Vec::new();
        let (mut own, mut by_cwd, mut newest): (Option<Stamped>, Option<Stamped>, Option<Stamped>) = (None, None, None);
        for e in rd.flatten() {
            let p = e.path();
            let Some(t) = mtime(&p) else { continue };
            let age = now.duration_since(t).unwrap_or_default();
            if p.extension().is_none_or(|x| x != "json") {
                if age > Duration::from_secs(60) {
                    let _ = std::fs::remove_file(&p); // temporanei rimasti
                }
                continue;
            }
            if age > Duration::from_secs(7 * 86_400) {
                let _ = std::fs::remove_file(&p);
                continue;
            }
            let sl = match self.cc_cache.get(&p) {
                Some((m, sl)) if *m == t => sl.clone(),
                _ => {
                    let Some(sl) = std::fs::read(&p).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok()).map(|v| StatusLine::parse(&v)) else { continue };
                    self.cc_cache.insert(p.clone(), (t, sl.clone()));
                    sl
                }
            };
            seen.push(p);
            let secs = t.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64);
            if sl.session_id == session_id {
                own = Some((secs, sl.clone()));
            } else if same_dir(&sl.cwd, cwd) && by_cwd.as_ref().is_none_or(|(s, _)| secs > *s) {
                by_cwd = Some((secs, sl.clone()));
            }
            if sl.has_limits() && newest.as_ref().is_none_or(|(s, _)| secs > *s) {
                newest = Some((secs, sl));
            }
        }
        self.cc_cache.retain(|p, _| seen.contains(p));
        (own.or(by_cwd), newest)
    }
}

pub(crate) fn unix_now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

/// Unisce i dati della statusLine allo snapshot del transcript. `own` = JSON della sessione,
/// `newest` = JSON più recente con limiti (i limiti sono dell'account). Ogni JSON con l'istante
/// del file. Le finestre già resettate vengono scartate.
pub fn apply_statusline(s: &mut Snapshot, own: Option<(&StatusLine, i64)>, newest: Option<(&StatusLine, i64)>, now: i64) {
    if let Some((sl, at)) = own {
        if let Some(size) = sl.ctx_size.filter(|n| *n > 0) {
            s.context_window = Some(size);
        }
        if let Some(w) = sl.autocompact_window() {
            s.autocompact_window = Some(w);
        }
        s.cost_cc = sl.cost_usd;
        s.statusline_at = Some(at);
    }
    let src = match (own.filter(|(sl, _)| sl.has_limits()), newest) {
        (Some(o), Some(n)) => Some(if n.1 > o.1 { n } else { o }),
        (o, n) => o.or(n),
    };
    if let Some((sl, _)) = src {
        let live = |l: &Option<Limit>| l.clone().filter(|l| l.resets_at.is_none_or(|t| t > now));
        s.primary = live(&sl.five_hour);
        s.secondary = live(&sl.seven_day);
        s.spend = sl.spend.clone().filter(|sp| sp.resets_at.is_none_or(|t| t > now));
    }
}

/// `200000`, `200k`, `1M` → token.
pub fn parse_token_count(s: &str) -> Option<u64> {
    let s = s.trim();
    let (num, mul) = match s.chars().last()? {
        'k' | 'K' => (&s[..s.len() - 1], 1_000.0),
        'm' | 'M' => (&s[..s.len() - 1], 1_000_000.0),
        _ => (s, 1.0),
    };
    let v = num.trim().parse::<f64>().ok()? * mul;
    (v >= 1.0).then_some(v as u64)
}

/// Finestra di autocompact impostata dall'utente: variabile d'ambiente o settings.json.
fn configured_autocompact() -> Option<u64> {
    if let Some(v) = std::env::var("CLAUDE_CODE_AUTO_COMPACT_WINDOW").ok().and_then(|s| parse_token_count(&s)) {
        return Some(v.max(100_000));
    }
    let p = crate::boundary::cli::statusline::claude_settings_path()?;
    let v: Value = serde_json::from_slice(&std::fs::read(p).ok()?).ok()?;
    v["autoCompactWindow"].as_u64()
}

/// File di memoria che Claude Code carica per `cwd`: CLAUDE.md utente, CLAUDE.md /
/// CLAUDE.local.md / .claude/CLAUDE.md del cwd e delle cartelle superiori, MEMORY.md
/// dell'auto-memory del progetto.
pub fn memory_files(cwd: &str, claude_home: &Path) -> Vec<PathBuf> {
    let mut v = vec![claude_home.join("CLAUDE.md")];
    let mut dir = Some(Path::new(cwd));
    while let Some(d) = dir {
        for name in ["CLAUDE.md", "CLAUDE.local.md", ".claude\\CLAUDE.md"] {
            v.push(d.join(name));
        }
        dir = d.parent();
    }
    v.push(claude_home.join("projects").join(encode_project_dir(cwd)).join("memory").join("MEMORY.md"));
    v.retain(|p| p.is_file());
    v
}

fn memory_estimate(cwd: &str) -> u64 {
    let Some(home) = claude_home() else { return 0 };
    memory_files(cwd, &home)
        .iter()
        .filter_map(|p| std::fs::read_to_string(p).ok())
        .map(|s| tokens::estimate(&s, TextKind::Prose))
        .sum()
}

#[derive(Default)]
struct CodexTracker {
    tail: Option<Tail>,
    session: CodexSession,
    cwd_cache: HashMap<PathBuf, Option<String>>,
}

// ---------- opencode ----------

/// Nome modello `provider/id` del pannello consumo; `unknown` se manca l'id.
pub(crate) fn opencode_model_id(id: &str, provider: &str) -> String {
    if id.is_empty() {
        "unknown".to_string()
    } else if provider.is_empty() {
        id.to_string()
    } else {
        format!("{provider}/{id}")
    }
}

/// Provider e id di un messaggio opencode: campi piatti (`modelID`, `providerID`) del formato
/// precedente o oggetto `model: {id, providerID}` di `session_message`.
pub(crate) fn opencode_model_parts(v: &Value) -> (String, String) {
    if let Some(id) = v["modelID"].as_str().filter(|s| !s.is_empty()) {
        return (v["providerID"].as_str().unwrap_or_default().to_string(), id.to_string());
    }
    let m = &v["model"];
    let id = m["id"].as_str().unwrap_or_default();
    let provider = m["providerID"].as_str().or_else(|| m["providerId"].as_str()).unwrap_or_default();
    (provider.to_string(), id.to_string())
}

/// Nome modello di un messaggio opencode (`unknown` se manca), per i bucket del pannello.
pub(crate) fn opencode_model(v: &Value) -> String {
    let (provider, id) = opencode_model_parts(v);
    opencode_model_id(&id, &provider)
}

fn session_model_parts(v: &Value) -> (String, String) {
    if let Some(s) = v.as_str() {
        return match s.split_once('/') {
            Some((p, id)) => (p.to_string(), id.to_string()),
            None => (String::new(), s.to_string()),
        };
    }
    let id = v["id"].as_str().unwrap_or_default();
    let provider = v["providerID"].as_str().or_else(|| v["providerId"].as_str()).unwrap_or_default();
    (provider.to_string(), id.to_string())
}

/// Provider e id dal JSON salvato in `session_v2.model`.
pub(crate) fn opencode_session_model_parts(s: Option<&str>) -> (String, String) {
    s.and_then(|s| serde_json::from_str::<Value>(s).ok()).map(|v| session_model_parts(&v)).unwrap_or_default()
}

/// Nome modello dal JSON salvato in `session_v2.model` (vuoto se assente).
pub(crate) fn opencode_session_model(s: Option<&str>) -> String {
    let (provider, id) = opencode_session_model_parts(s);
    if id.is_empty() {
        String::new()
    } else if provider.is_empty() {
        id
    } else {
        format!("{provider}/{id}")
    }
}

/// Finestre di contesto dai cataloghi locali di opencode (cache per file e mtime).
#[derive(Default)]
struct OpencodeModels {
    cache: Option<CatalogFile>,
    config: Option<CatalogFile>,
}

struct CatalogFile {
    path: PathBuf,
    mtime: Option<SystemTime>,
    limits: HashMap<(String, String), u64>,
}

fn opencode_cache_models_path() -> Option<PathBuf> {
    if let Some(d) = std::env::var_os("XDG_CACHE_HOME") {
        return Some(PathBuf::from(d).join("opencode").join("models.json"));
    }
    Some(PathBuf::from(std::env::var_os("USERPROFILE")?).join(".cache").join("opencode").join("models.json"))
}

fn opencode_config_models_path() -> Option<PathBuf> {
    if let Some(d) = std::env::var_os("XDG_CONFIG_HOME") {
        return Some(PathBuf::from(d).join("opencode").join("models.json"));
    }
    Some(PathBuf::from(std::env::var_os("USERPROFILE")?).join(".config").join("opencode").join("models.json"))
}

fn limit_context(v: &Value) -> Option<u64> {
    v["limit"]["context"].as_u64().filter(|n| *n > 0).or_else(|| v["contextWindow"].as_u64().filter(|n| *n > 0))
}

/// Provider → models → id → `limit.context` (catalogo in cache, `provider`/`providers` di una
/// configurazione) e formato storico `models: [{provider, model|id, limit.context}]`.
fn collect_model_limits(v: &Value, out: &mut HashMap<(String, String), u64>) {
    let Some(obj) = v.as_object() else { return };
    if let Some(arr) = obj.get("models").and_then(Value::as_array) {
        for m in arr {
            let provider = m["provider"].as_str().or_else(|| m["providerID"].as_str()).unwrap_or_default();
            let id = m["id"].as_str().or_else(|| m["model"].as_str()).unwrap_or_default();
            if !id.is_empty()
                && let Some(c) = limit_context(m)
            {
                out.insert((provider.to_string(), id.to_string()), c);
            }
        }
    }
    let mut maps = Vec::new();
    for w in ["provider", "providers"] {
        if let Some(m) = obj.get(w).and_then(Value::as_object) {
            maps.push(m);
        }
    }
    if !obj.contains_key("models") && obj.values().any(|p| p.get("models").is_some_and(Value::is_object)) {
        maps.push(obj);
    }
    for map in maps {
        for (provider, pv) in map {
            let Some(models) = pv.get("models").and_then(Value::as_object) else { continue };
            for (id, mv) in models {
                let Some(c) = limit_context(mv) else { continue };
                out.insert((provider.clone(), id.clone()), c);
                if let Some(real) = mv["id"].as_str() {
                    out.entry((provider.clone(), real.to_string())).or_insert(c);
                }
            }
        }
    }
}

fn load_catalog<'a>(slot: &'a mut Option<CatalogFile>, path: Option<&Path>) -> Option<&'a HashMap<(String, String), u64>> {
    let path = path?;
    let m = mtime(path);
    if slot.as_ref().is_none_or(|c| c.path != path || c.mtime != m) {
        let limits = if m.is_some() {
            std::fs::read(path)
                .ok()
                .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
                .map(|v| {
                    let mut out = HashMap::new();
                    collect_model_limits(&v, &mut out);
                    out
                })
                .unwrap_or_default()
        } else {
            HashMap::new()
        };
        *slot = Some(CatalogFile { path: path.to_path_buf(), mtime: m, limits });
    }
    slot.as_ref().map(|c| &c.limits)
}

/// Finestra di contesto dei modelli noti, usata quando il modello non è nei cataloghi locali.
fn known_model_context(provider: &str, id: &str) -> Option<u64> {
    let (p, m) = (provider.to_ascii_lowercase(), id.to_ascii_lowercase());
    if p == "claude-agent" && matches!(m.as_str(), "opus" | "sonnet" | "fable" | "haiku") {
        return Some(1_000_000);
    }
    if m.starts_with("claude") {
        return claude_price(&m).map(|x| x.context);
    }
    if m.starts_with("deepseek") {
        if m.contains("free") {
            return Some(200_000);
        }
        return Some(if m.contains("v4") || m.contains("flash") { 1_048_576 } else { 163_840 });
    }
    if m.contains("gpt-5.4") || m.starts_with("gpt-6") {
        return Some(1_050_000);
    }
    if m.contains("gpt-5") {
        return Some(400_000);
    }
    if m.contains("gpt-4.1") {
        return Some(1_047_576);
    }
    if m.contains("gpt-4o") {
        return Some(128_000);
    }
    if m.contains("gemini") {
        return Some(1_048_576);
    }
    if m.contains("qwen3-coder") || m.contains("qwen3") {
        return Some(262_144);
    }
    if m.contains("llama") {
        return Some(131_072);
    }
    if m.contains("kimi") {
        return Some(262_144);
    }
    if m.contains("glm-5") {
        return Some(202_752);
    }
    if m.contains("minimax") {
        return Some(1_000_000);
    }
    None
}

impl OpencodeModels {
    fn window_with(&mut self, cache: Option<&Path>, config: Option<&Path>, provider: &str, id: &str) -> Option<u64> {
        if id.is_empty() {
            return None;
        }
        let key = (provider.to_string(), id.to_string());
        let from_cache = load_catalog(&mut self.cache, cache).and_then(|m| m.get(&key).copied());
        if from_cache.is_some() {
            return from_cache;
        }
        let from_config = load_catalog(&mut self.config, config).and_then(|m| m.get(&key).copied());
        from_config.or_else(|| known_model_context(provider, id))
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct AssistantUsage {
    input: u64,
    output: u64,
    reasoning: u64,
    cache_read: u64,
    cache_write: u64,
}

impl AssistantUsage {
    fn from_json(v: &Value) -> Option<Self> {
        let tokens = v.get("tokens")?.as_object()?;
        let num = |k: &str| tokens.get(k).and_then(Value::as_u64).unwrap_or(0);
        let cache = tokens.get("cache");
        let cn = |k: &str| cache.and_then(|c| c.get(k)).and_then(Value::as_u64).unwrap_or(0);
        Some(Self {
            input: num("input"),
            output: num("output"),
            reasoning: num("reasoning"),
            cache_read: cn("read"),
            cache_write: cn("write"),
        })
    }

    /// Contesto della chiamata: input + output + reasoning + cache read/write.
    fn context(&self) -> u64 {
        self.input
            .saturating_add(self.output)
            .saturating_add(self.reasoning)
            .saturating_add(self.cache_read)
            .saturating_add(self.cache_write)
    }
}

/// Sessione opencode del pane dal database locale, con contesto dell'ultima chiamata e finestra
/// del modello (cataloghi locali, poi tabella dei modelli noti).
#[derive(Default)]
struct OpencodeTracker {
    key: Option<(String, Option<u32>, Option<String>, Option<SystemTime>, Option<SystemTime>)>,
    value: Option<Snapshot>,
    models: OpencodeModels,
}

impl OpencodeTracker {
    fn poll(&mut self, cwd: &str, pid: Option<u32>, processes: &[ProcessInfo]) -> Option<Snapshot> {
        let db = opencode_db_path()?;
        let wal = db.with_file_name("opencode.db-wal");
        let hint = super::session_files::opencode::session_hint(pid, processes);
        let key = (cwd.to_string(), pid, hint.clone(), mtime(&db), mtime(&wal));
        if self.key.as_ref() != Some(&key) {
            self.key = Some(key);
            self.value = opencode_snapshot(cwd, &db, hint.as_deref(), &mut self.models);
        }
        self.value.clone()
    }
}

#[cfg(feature = "sqlite")]
fn opencode_assistant_messages(conn: &rusqlite::Connection, session_id: &str) -> Option<(AssistantUsage, AssistantUsage, (String, String))> {
    let parse_new = |rows: Vec<String>| -> Option<(AssistantUsage, (String, String))> {
        rows.into_iter().find_map(|d| {
            let v: Value = serde_json::from_str(&d).ok()?;
            let u = AssistantUsage::from_json(&v)?;
            Some((u, opencode_model_parts(&v)))
        })
    };
    let query_new = |conn: &rusqlite::Connection, desc: bool| -> Vec<String> {
        let ord = if desc { "DESC" } else { "ASC" };
        let sql = format!("SELECT data FROM session_message WHERE session_id = ?1 AND type = 'assistant' ORDER BY seq {ord} LIMIT 20");
        let Ok(mut st) = conn.prepare(&sql) else { return Vec::new() };
        let Ok(rows) = st.query_map([session_id], |r| r.get::<_, String>(0)) else { return Vec::new() };
        rows.flatten().collect()
    };
    let query_old = |conn: &rusqlite::Connection, desc: bool| -> Vec<String> {
        let ord = if desc { "DESC" } else { "ASC" };
        let sql = format!("SELECT data FROM message WHERE session_id = ?1 ORDER BY time_created {ord} LIMIT 20");
        let Ok(mut st) = conn.prepare(&sql) else { return Vec::new() };
        let Ok(rows) = st.query_map([session_id], |r| r.get::<_, String>(0)) else { return Vec::new() };
        rows.flatten().collect()
    };
    let parse_old = |rows: Vec<String>| -> Option<(AssistantUsage, (String, String))> {
        rows.into_iter().find_map(|d| {
            let v: Value = serde_json::from_str(&d).ok()?;
            if v["role"].as_str() != Some("assistant") {
                return None;
            }
            let u = AssistantUsage::from_json(&v)?;
            Some((u, opencode_model_parts(&v)))
        })
    };
    // Formato attuale (`session_message`), altrimenti il formato precedente (`message`).
    if let Some((last, last_model)) = parse_new(query_new(conn, true)) {
        let first = parse_new(query_new(conn, false)).map(|(u, _)| u).unwrap_or(last);
        return Some((first, last, last_model));
    }
    let (last, last_model) = parse_old(query_old(conn, true))?;
    let first = parse_old(query_old(conn, false)).map(|(u, _)| u).unwrap_or(last);
    Some((first, last, last_model))
}

#[cfg(feature = "sqlite")]
fn opencode_snapshot_at(db: &Path, cwd: &str, hint: Option<&str>, cache_models: Option<&Path>, config_models: Option<&Path>, models: &mut OpencodeModels) -> Option<Snapshot> {
    use rusqlite::{Connection, OpenFlags};
    let conn = Connection::open_with_flags(db, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX).ok()?;
    let _ = conn.busy_timeout(Duration::from_millis(500));
    type Row = (String, String, i64, f64, i64, i64, i64, i64, i64, Option<String>);
    // id, directory, time_updated, cost, input, output, reasoning, cache_read, cache_write, model
    const COLS: &str = "id, directory, time_updated, cost, tokens_input, tokens_output, tokens_reasoning, tokens_cache_read, tokens_cache_write, model";
    let row: Row = if let Some(sid) = hint {
        conn.query_row(
            &format!("SELECT {COLS} FROM session_v2 WHERE id = ?1 AND parent_id IS NULL AND time_archived IS NULL LIMIT 1"),
            [sid],
            |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                    r.get(6)?,
                    r.get(7)?,
                    r.get(8)?,
                    r.get(9)?,
                ))
            },
        )
        .ok()?
    } else {
        let mut st = conn
            .prepare(&format!(
                "SELECT {COLS} FROM session_v2 WHERE parent_id IS NULL AND time_archived IS NULL ORDER BY time_updated DESC LIMIT 5000"
            ))
            .ok()?;
        let mut rows = st
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, i64>(2)?,
                    r.get::<_, f64>(3)?,
                    r.get::<_, i64>(4)?,
                    r.get::<_, i64>(5)?,
                    r.get::<_, i64>(6)?,
                    r.get::<_, i64>(7)?,
                    r.get::<_, i64>(8)?,
                    r.get::<_, Option<String>>(9)?,
                ))
            })
            .ok()?;
        rows.by_ref().flatten().find(|r| same_dir(&r.1, cwd))?
    };
    let (session_id, _, _, cost, input, output, reasoning, cache_read, cache_write, raw_model) = row;
    let (first, last, (last_provider, last_id)) = opencode_assistant_messages(&conn, &session_id)?;
    let (sess_provider, sess_id) = opencode_session_model_parts(raw_model.as_deref());
    let (provider, model_id) = if sess_id.is_empty() { (last_provider, last_id) } else { (sess_provider, sess_id) };
    let model = if model_id.is_empty() {
        String::new()
    } else if provider.is_empty() {
        model_id.clone()
    } else {
        format!("{provider}/{model_id}")
    };
    let context_window = models.window_with(cache_models, config_models, &provider, &model_id);
    let n = |v: i64| v.max(0) as u64;
    Some(Snapshot {
        model,
        input: n(input),
        output: n(output).saturating_add(n(reasoning)),
        cache_read: n(cache_read),
        cache_write: n(cache_write),
        context_tokens: last.context(),
        context_window,
        cost_usd: Some(cost),
        base_tokens: first.context(),
        ..Default::default()
    })
}

#[cfg(feature = "sqlite")]
fn opencode_snapshot(cwd: &str, db: &Path, hint: Option<&str>, models: &mut OpencodeModels) -> Option<Snapshot> {
    let cache = opencode_cache_models_path();
    let config = opencode_config_models_path();
    opencode_snapshot_at(db, cwd, hint, cache.as_deref(), config.as_deref(), models)
}

#[cfg(not(feature = "sqlite"))]
fn opencode_snapshot(_cwd: &str, _db: &Path, _hint: Option<&str>, _models: &mut OpencodeModels) -> Option<Snapshot> {
    None
}

impl CodexTracker {
    fn find(&mut self, cwd: &str) -> Option<PathBuf> {
        super::session_files::transcript::find_codex_rollout(cwd, &mut self.cwd_cache)
    }

    fn poll(&mut self, cwd: &str) -> Option<Snapshot> {
        let path = self.find(cwd)?;
        if self.tail.as_ref().is_none_or(|t| t.path != path) {
            self.tail = Some(Tail::new(path));
            self.session = CodexSession::default();
        }
        let tail = self.tail.as_mut()?;
        let session = &mut self.session;
        if tail.read_new(|l| session.feed_line(l)).is_none() {
            self.tail = None;
            self.session = CodexSession::default();
            return None;
        }
        Some(self.session.snapshot())
    }
}

// ---------- GitHub Copilot CLI: events.jsonl ----------

/// Finestra di contesto assunta se `maxPromptTokens` manca.
const COPILOT_DEFAULT_WINDOW: u64 = 128_000;

/// Contatori di token di una chiamata o di un modello (input comprende la cache).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct CopilotTokens {
    input: u64,
    output: u64,
    cache_read: u64,
    cache_write: u64,
}

impl CopilotTokens {
    fn from_json(u: &Value) -> Self {
        let n = |snake: &str, camel: &str| field(u, snake, camel).as_u64().unwrap_or(0);
        Self {
            input: n("input_tokens", "inputTokens"),
            output: n("output_tokens", "outputTokens"),
            cache_read: n("cache_read_tokens", "cacheReadTokens"),
            cache_write: n("cache_write_tokens", "cacheWriteTokens"),
        }
    }

    fn delta(&self, prev: &Self) -> Self {
        Self {
            input: self.input.saturating_sub(prev.input),
            output: self.output.saturating_sub(prev.output),
            cache_read: self.cache_read.saturating_sub(prev.cache_read),
            cache_write: self.cache_write.saturating_sub(prev.cache_write),
        }
    }

    fn high(&self, prev: &Self) -> Self {
        Self {
            input: self.input.max(prev.input),
            output: self.output.max(prev.output),
            cache_read: self.cache_read.max(prev.cache_read),
            cache_write: self.cache_write.max(prev.cache_write),
        }
    }

    /// Input al netto della cache (`inputTokens` la comprende).
    fn net_input(&self) -> u64 {
        self.input.saturating_sub(self.cache_read.saturating_add(self.cache_write))
    }

    /// Token del contesto dell'ultima chiamata: input (cache compresa) + output.
    fn context(&self) -> u64 {
        self.input.saturating_add(self.output)
    }

    fn used(&self) -> u64 {
        self.input.saturating_add(self.output)
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct CopilotBaseline {
    tokens: CopilotTokens,
    requests: u64,
}

/// Stato accumulato di una sessione Copilot (un `events.jsonl`).
#[derive(Default)]
pub struct CopilotSession {
    pub cwd: Option<String>,
    snap: Snapshot,
    /// Id degli eventi `session.usage_record` già contati.
    seen_records: HashSet<String>,
    /// Chiavi degli `session.shutdown` già contati (`usageId` o `sourceSessionId`+`sequence`).
    seen_shutdowns: HashSet<String>,
    /// Il file contiene `session.usage_record` (formato attuale): gli shutdown si ignorano.
    has_usage_record: bool,
    /// Ultimo cumulativo per modello degli `session.shutdown`.
    shutdown_baselines: HashMap<String, CopilotBaseline>,
}

impl CopilotSession {
    pub fn feed_line(&mut self, line: &str) {
        // Righe enormi (payload di tool) che non servono: scartate senza parse.
        if !line.contains("session.usage_record")
            && !line.contains("session.start")
            && !line.contains("session.resume")
            && !line.contains("session.context_changed")
            && !line.contains("session.model_change")
            && !line.contains("session.shutdown")
        {
            return;
        }
        let Ok(v) = serde_json::from_str::<Value>(line) else { return };
        let data = &v["data"];
        match v["type"].as_str().unwrap_or_default() {
            "session.start" | "session.resume" | "session.context_changed" => {
                let c = data["context"]["cwd"]
                    .as_str()
                    .or_else(|| data["cwd"].as_str())
                    .or_else(|| field(data, "working_directory", "workingDirectory").as_str());
                if let Some(c) = c.filter(|c| !c.is_empty()) {
                    self.cwd = Some(c.to_string());
                }
            }
            "session.model_change" => {
                if let Some(m) = data["newModel"]
                    .as_str()
                    .or_else(|| data["model"].as_str())
                    .filter(|m| !m.is_empty())
                {
                    self.snap.model = m.to_string();
                }
            }
            "session.usage_record" => self.feed_usage_record(&v),
            "session.shutdown" => self.feed_shutdown(&v),
            _ => {}
        }
    }

    fn feed_usage_record(&mut self, v: &Value) {
        let data = &v["data"];
        let u = &data["usage"];
        if !u.is_object() {
            return;
        }
        let id = v["id"]
            .as_str()
            .or_else(|| u["accounting"]["usageId"].as_str())
            .or_else(|| u["usageId"].as_str())
            .or_else(|| data["usageId"].as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty());
        if let Some(id) = id
            && !self.seen_records.insert(id.to_string())
        {
            return;
        }
        if !self.has_usage_record {
            self.has_usage_record = true;
            // Eventuali dati di ripiego dai shutdown precedenti non si sommano ai record.
            let model = std::mem::take(&mut self.snap.model);
            self.snap = Snapshot { model, ..Default::default() };
        }
        let t = CopilotTokens::from_json(u);
        let s = &mut self.snap;
        s.requests += 1;
        // `inputTokens` comprende la cache: l'input "netto" è il resto.
        s.input += t.net_input();
        // `reasoningTokens` è già dentro `outputTokens`: non si somma di nuovo.
        s.output += t.output;
        s.cache_read += t.cache_read;
        s.cache_write += t.cache_write;
        s.context_tokens = t.context();
        if let Some(w) = field(u, "max_prompt_tokens", "maxPromptTokens").as_u64().filter(|w| *w > 0) {
            s.context_window = Some(w);
        } else if s.context_window.is_none() {
            s.context_window = Some(COPILOT_DEFAULT_WINDOW);
        }
        if s.base_tokens == 0 {
            s.base_tokens = t.input;
        }
        if let Some(m) = u["modelDisplayName"]
            .as_str()
            .or_else(|| u["model"].as_str())
            .or_else(|| data["model"].as_str())
            .filter(|m| !m.is_empty())
        {
            s.model = m.to_string();
        }
    }

    fn shutdown_key(&self, v: &Value, data: &Value) -> Option<String> {
        let text = |x: &Value| x.as_str().map(str::trim).filter(|s| !s.is_empty()).map(str::to_string);
        if let Some(id) = text(&data["usageId"])
            .or_else(|| text(&v["usageId"]))
            .or_else(|| text(&data["accounting"]["usageId"]))
            .or_else(|| text(&v["accounting"]["usageId"]))
            .or_else(|| text(&data["usage"]["usageId"]))
        {
            return Some(format!("usage:{id}"));
        }
        let src = text(&data["sourceSessionId"]).or_else(|| text(&v["sourceSessionId"]));
        let seq_value = |x: &Value| {
            x.as_u64()
                .or_else(|| x.as_i64().filter(|n| *n >= 0).map(|n| n as u64))
                .or_else(|| x.as_str().and_then(|s| s.trim().parse::<u64>().ok()))
        };
        let seq = seq_value(&data["sequence"]).or_else(|| seq_value(&v["sequence"]));
        if let (Some(src), Some(seq)) = (src, seq) {
            return Some(format!("seq:{src}:{seq}"));
        }
        text(&v["id"]).map(|id| format!("event:{id}"))
    }

    fn feed_shutdown(&mut self, v: &Value) {
        let data = &v["data"];
        if self.has_usage_record {
            return;
        }
        if let Some(key) = self.shutdown_key(v, data)
            && !self.seen_shutdowns.insert(key)
        {
            return;
        }
        let Some(mm) = data["modelMetrics"].as_object() else { return };
        let mut best: Option<(String, u64)> = None;
        for (model, metrics) in mm {
            let usage = &metrics["usage"];
            if !usage.is_object() {
                continue;
            }
            let cur = CopilotTokens::from_json(usage);
            let cur_requests = metrics["requests"]["count"].as_u64().unwrap_or(0);
            let prev = self.shutdown_baselines.get(model).copied().unwrap_or_default();
            let delta = cur.delta(&prev.tokens);
            let delta_requests = cur_requests.saturating_sub(prev.requests);
            self.shutdown_baselines.insert(
                model.clone(),
                CopilotBaseline {
                    tokens: cur.high(&prev.tokens),
                    requests: cur_requests.max(prev.requests),
                },
            );
            if delta.used() == 0 && delta_requests == 0 {
                continue;
            }
            let s = &mut self.snap;
            s.input += delta.net_input();
            s.output += delta.output;
            s.cache_read += delta.cache_read;
            s.cache_write += delta.cache_write;
            s.requests += delta_requests;
            if s.base_tokens == 0 {
                s.base_tokens = delta.input;
            }
            let used = delta.used();
            if used > 0 && best.as_ref().is_none_or(|(_, b)| used > *b) {
                best = Some((model.clone(), used));
            }
        }
        if let Some((model, _)) = best
            && self.snap.model.is_empty()
        {
            self.snap.model = model;
        }
    }

    pub fn snapshot(&self) -> Snapshot {
        self.snap.clone()
    }
}

#[derive(Default)]
struct CopilotTracker {
    tail: Option<Tail>,
    session: CopilotSession,
    cwd_cache: HashMap<PathBuf, Option<String>>,
}

impl CopilotTracker {
    fn find_in(&mut self, root: &Path, cwd: &str) -> Option<PathBuf> {
        super::session_files::transcript::find_copilot_events_in(root, cwd, &mut self.cwd_cache)
    }

    fn poll(&mut self, cwd: &str) -> Option<Snapshot> {
        let root = copilot_sessions_dir()?;
        self.poll_in(&root, cwd)
    }

    fn poll_in(&mut self, root: &Path, cwd: &str) -> Option<Snapshot> {
        let path = self.find_in(root, cwd)?;
        if self.tail.as_ref().is_none_or(|t| t.path != path) {
            self.tail = Some(Tail::new(path));
            self.session = CopilotSession::default();
        }
        let tail = self.tail.as_mut()?;
        let session = &mut self.session;
        if tail.read_new(|l| session.feed_line(l)).is_none() {
            self.tail = None;
            self.session = CopilotSession::default();
            return None;
        }
        Some(self.session.snapshot())
    }
}

// ---------- monitor (thread di background) ----------

#[derive(Default)]
struct State {
    target: Option<Target>,
    snapshot: Option<Snapshot>,
    quit: bool,
}

type Shared = Arc<(Mutex<State>, Condvar)>;

/// Posseduto dalla UI: comunica al thread cosa osservare e ne legge l'ultimo risultato.
pub struct Monitor {
    shared: Shared,
    waker: Waker,
    started: bool,
    visible: bool,
    /// Riquadro di dettaglio fissato con un click sulla barra.
    pinned: bool,
    /// Mouse sopra la barra (o sopra il riquadro aperto).
    hover: Cell<bool>,
    /// Rettangolo del riquadro all'ultimo disegno.
    popup_rect: Cell<Option<Rect>>,
    /// Conferma in attesa per "Collega Claude Code (statusLine)".
    pub link_pending: Option<Instant>,
}

impl Monitor {
    pub fn new(waker: Waker) -> Self {
        Self {
            shared: Arc::default(),
            waker,
            started: false,
            visible: false,
            pinned: false,
            hover: Cell::new(false),
            popup_rect: Cell::new(None),
            link_pending: None,
        }
    }

    fn invalidate(&self) {
        self.waker.wake(Wake::Usage);
    }

    /// Dati per [`draw`]: chiamare nel disegno con il rettangolo della barra.
    pub fn view(&self, strip: Rect, agent: Agent, config: &Config) -> View {
        let plan = match agent {
            Agent::Claude => config.claude_plan_effective().to_string(),
            Agent::Codex => config.codex_plan.clone(),
            Agent::OpenCode | Agent::Copilot | Agent::Antigravity => String::new(),
        };
        let snap = self.snapshot();
        let now = unix_now();
        let popup = (self.pinned || self.hover.get()).then(|| {
            let lines = popup_lines(agent, snap.as_ref(), &plan, now);
            popup_rect(strip, &lines)
        });
        self.popup_rect.set(popup);
        View { strip, agent, snap, plan, popup, pinned: self.pinned, now }
    }

    /// Movimento del mouse (dal hit-test del cursore): apre/chiude il riquadro al passaggio.
    /// Restituisce true se il punto è sulla barra o sul riquadro aperto.
    pub fn hover(&self, strip: Option<Rect>, x: f32, y: f32) -> bool {
        let Some(strip) = strip else {
            self.hover.set(false);
            self.popup_rect.set(None);
            return false;
        };
        let on_strip = strip.contains(x, y);
        let on_popup = self.popup_rect.get().is_some_and(|r| r.contains(x, y));
        let h = on_strip || (on_popup && self.hover.get());
        if h != self.hover.get() {
            self.hover.set(h);
            if !self.pinned {
                self.invalidate();
            }
        }
        on_strip || on_popup
    }

    /// Click: sulla barra fissa/chiude il riquadro; dentro il riquadro non fa nulla. Restituisce
    /// true se il click è stato consumato; un click altrove chiude il riquadro fissato.
    pub fn click(&mut self, strip: Option<Rect>, x: f32, y: f32) -> bool {
        if strip.is_some_and(|r| r.contains(x, y)) {
            self.pinned = !self.pinned;
            self.invalidate();
            return true;
        }
        if let Some(r) = self.popup_rect.get().filter(|r| r.contains(x, y)) {
            if self.pinned && close_rect(r).contains(x, y) {
                self.pinned = false;
                self.hover.set(false);
                self.invalidate();
            }
            return true;
        }
        if self.pinned {
            self.pinned = false;
            self.invalidate();
        }
        false
    }

    /// Aggiorna il pane osservato (`None` = barra spenta o pane senza agente: il thread
    /// resta fermo). Restituisce true se la visibilità della striscia è cambiata.
    pub fn sync(&mut self, target: Option<Target>) -> bool {
        let visible = target.is_some();
        {
            let (lock, cv) = &*self.shared;
            let mut s = lock.lock().unwrap();
            if s.target != target {
                s.target = target;
                s.snapshot = None;
                cv.notify_all();
            }
        }
        if visible && !self.started {
            self.started = true;
            let shared = self.shared.clone();
            let waker = self.waker.clone();
            let _ = std::thread::Builder::new().name("usage".into()).spawn(move || worker(shared, waker));
        }
        let changed = visible != self.visible;
        self.visible = visible;
        changed
    }

    pub fn snapshot(&self) -> Option<Snapshot> {
        self.shared.0.lock().unwrap().snapshot.clone()
    }
}

impl Drop for Monitor {
    fn drop(&mut self) {
        let (lock, cv) = &*self.shared;
        lock.lock().unwrap().quit = true;
        cv.notify_all();
    }
}

fn worker(shared: Shared, waker: Waker) {
    let (lock, cv) = &*shared;
    let mut claude = ClaudeTracker::default();
    let mut codex = CodexTracker::default();
    let mut opencode = OpencodeTracker::default();
    let mut copilot = CopilotTracker::default();
    loop {
        let target = {
            let mut s = lock.lock().unwrap();
            while s.target.is_none() && !s.quit {
                s = cv.wait(s).unwrap();
            }
            if s.quit {
                return;
            }
            s.target.clone().unwrap()
        };
        let snap = match target.agent {
            Agent::Claude => claude.poll(&target.cwd, target.pid, &target.processes, target.pane_session.as_deref()),
            Agent::Codex => codex.poll(&target.cwd),
            Agent::OpenCode => opencode.poll(&target.cwd, target.pid, &target.processes),
            Agent::Copilot => copilot.poll(&target.cwd),
            Agent::Antigravity => None,
        };
        let mut s = lock.lock().unwrap();
        if s.target.as_ref() == Some(&target) && s.snapshot != snap {
            s.snapshot = snap;
            waker.wake(Wake::Usage);
        }
        let _ = cv.wait_timeout_while(s, POLL, |s| s.target.as_ref() == Some(&target) && !s.quit);
    }
}

// ---------- formattazione e disegno ----------

/// `1234` → `1,2k`, `1_234_567` → `1,23M` (separatore decimale italiano).
pub fn fmt_tokens(n: u64) -> String {
    let s = if n >= 1_000_000 {
        format!("{:.2}M", n as f64 / 1e6)
    } else if n >= 10_000 {
        format!("{:.0}k", n as f64 / 1e3)
    } else if n >= 1_000 {
        format!("{:.1}k", n as f64 / 1e3)
    } else {
        n.to_string()
    };
    s.replace('.', if crate::entity::i18n::lang() == crate::entity::i18n::Lang::It { "," } else { "." })
}

fn fmt_window(minutes: Option<u64>, fallback: &str) -> String {
    match minutes {
        Some(300) => "5h".into(),
        Some(10080) => crate::entity::i18n::tr("sett.").into(),
        Some(m) if m % 1440 == 0 => format!("{}{}", m / 1440, crate::entity::i18n::tr("g")),
        Some(m) if m % 60 == 0 => format!("{}h", m / 60),
        Some(m) => format!("{m}m"),
        None => fallback.into(),
    }
}

pub(crate) fn fmt_reset(at: i64, now: i64) -> String {
    let d = (at - now).max(0);
    if d >= 86_400 {
        format!("{}{}{}h", d / 86_400, crate::entity::i18n::tr("g"), d % 86_400 / 3600)
    } else if d >= 3600 {
        format!("{}h{:02}", d / 3600, d % 3600 / 60)
    } else {
        format!("{}m", d / 60)
    }
}

pub(crate) fn fmt_usd(c: f64) -> String {
    format!("${c:.2}").replace('.', if crate::entity::i18n::lang() == crate::entity::i18n::Lang::It { "," } else { "." })
}

fn agent_name(agent: Agent) -> &'static str {
    match agent {
        Agent::Claude => "Claude Code",
        Agent::Codex => "Codex",
        Agent::OpenCode => "opencode",
        Agent::Copilot => "GitHub Copilot",
        Agent::Antigravity => "Antigravity",
    }
}

// ---------- piani ----------

/// Piani Claude: (id in config, etichetta). Vedi le fonti nella documentazione del modulo.
pub const CLAUDE_PLANS: &[(&str, &str)] = &[
    ("", "Non impostato"),
    ("pro", "Pro"),
    ("max5", "Max 5x"),
    ("max20", "Max 20x"),
    ("ultra", "Ultra"),
    ("team", "Team"),
    ("enterprise", "Enterprise"),
    ("api", "API (pay-as-you-go)"),
];

/// Piani Codex (ChatGPT o chiave API).
pub const CODEX_PLANS: &[(&str, &str)] = &[
    ("", "Non impostato"),
    ("free", "Free"),
    ("go", "Go"),
    ("plus", "Plus"),
    ("pro", "Pro"),
    ("business", "Business"),
    ("enterprise", "Enterprise / Edu"),
    ("api", "API key"),
];

const NO_PLANS: &[(&str, &str)] = &[("", "Non impostato")];

fn plans(agent: Agent) -> &'static [(&'static str, &'static str)] {
    match agent {
        Agent::Claude => CLAUDE_PLANS,
        Agent::Codex => CODEX_PLANS,
        Agent::OpenCode | Agent::Copilot | Agent::Antigravity => NO_PLANS,
    }
}

pub fn plan_label(agent: Agent, id: &str) -> &'static str {
    crate::entity::i18n::tr(plans(agent).iter().find(|(i, _)| *i == id).map_or("Personalizzato", |p| p.1))
}

/// Piano successivo/precedente nella lista (per le impostazioni).
pub fn next_plan(agent: Agent, id: &str, delta: i32) -> String {
    let p = plans(agent);
    let i = p.iter().position(|(x, _)| *x == id).unwrap_or(0) as i32;
    p[(i + delta).rem_euclid(p.len() as i32) as usize].0.to_string()
}

/// Come sono fatti i limiti del piano, in breve (fonti nella documentazione del modulo).
pub fn plan_note(agent: Agent, id: &str) -> &'static str {
    crate::entity::i18n::tr(match (agent, id) {
        (Agent::Claude, "pro") => "Pro: limite di sessione 5 h + limite settimanale (tutti i modelli)",
        (Agent::Claude, "max5" | "max20") => "Max: 5 h + settimanale, più un settimanale separato per Fable",
        (Agent::Claude, "ultra") => "Ultra: settimanale 10× Pro; nessun limite 5 h se verificato",
        (Agent::Claude, "team" | "enterprise") => "Team/Enterprise: limiti per posto o spesa del gateway",
        (Agent::Claude, "api") => "API: nessun limite di piano, si paga a consumo per token",
        (Agent::Codex, "free" | "go") => "Free/Go: limiti inclusi ridotti (5 h e/o settimanali)",
        (Agent::Codex, "plus" | "business") => "Plus/Business: messaggi per finestra di 5 h + settimanale",
        (Agent::Codex, "pro") => "Pro: al momento nessun limite 5 h; può valere il settimanale",
        (Agent::Codex, "enterprise") => "Enterprise/Edu: a crediti (prezzi flessibili) o come Plus",
        (Agent::Codex, "api") => "API key: prezzi API OpenAI, fuori dai limiti di ChatGPT",
        (Agent::OpenCode, _) => "Nessun limite di piano: token e costo dal database locale di opencode",
        (Agent::Copilot, _) => "Nessun limite di piano: Copilot fattura richieste premium, non token (dati da events.jsonl)",
        _ => "Piano non impostato: sceglilo nelle impostazioni (⚙)",
    })
}

// ---------- ripartizione del contesto ----------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SegKind {
    System,
    Memory,
    Messages,
    Free,
    Buffer,
    Reserved,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Segment {
    pub kind: SegKind,
    pub label: &'static str,
    pub tokens: u64,
    pub estimated: bool,
}

/// Margine fra la soglia di compattazione e la finestra di autocompact (vedi doc del modulo).
pub const AUTOCOMPACT_BUFFER: u64 = 33_000;

/// Ripartizione della finestra di contesto; la somma dei segmenti è `context_window`.
/// Senza finestra nota (non Claude) si mostrano solo istruzioni/tool e messaggi, senza "libero".
pub fn breakdown(agent: Agent, s: &Snapshot) -> Vec<Segment> {
    let seg = |kind, label, tokens, estimated| Segment { kind, label, tokens, estimated };
    let Some(window) = s.window() else {
        if agent == Agent::Claude {
            return Vec::new();
        }
        let used = s.context_tokens;
        let base = s.base_tokens.min(used);
        let mut v = Vec::new();
        if base > 0 {
            v.push(seg(SegKind::System, "Istruzioni + tool + 1° messaggio", base, true));
            v.push(seg(SegKind::Messages, "Messaggi", used - base, true));
        } else if used > 0 {
            v.push(seg(SegKind::Messages, "Usato", used, false));
        }
        v.retain(|g| g.tokens > 0);
        return v;
    };
    let used = s.context_tokens.min(window);
    let base = s.base_tokens.min(used);
    let mut v = Vec::new();
    match agent {
        Agent::Claude => {
            if s.base_tokens == 0 {
                v.push(seg(SegKind::Messages, "Usato", used, false));
            } else {
                let memory = s.memory_tokens.min(base);
                let first = s.first_msg_tokens.min(base - memory);
                let system = base - memory - first;
                v.push(seg(SegKind::System, "Sistema + tool + MCP", system, true));
                v.push(seg(SegKind::Memory, "Memoria (CLAUDE.md)", memory, true));
                v.push(seg(SegKind::Messages, "Messaggi", used - system - memory, s.first_msg_tokens > 0 || memory > 0));
            }
            let acw = s.autocompact_window.unwrap_or(if window >= 1_000_000 { 400_000 } else { window }).min(window);
            let threshold = acw.saturating_sub(AUTOCOMPACT_BUFFER);
            v.push(seg(SegKind::Free, "Libero", threshold.saturating_sub(used), false));
            v.push(seg(SegKind::Buffer, "Buffer autocompact", acw.saturating_sub(used.max(threshold)), true));
            v.push(seg(SegKind::Reserved, "Oltre la soglia di autocompact", window.saturating_sub(acw.max(used)), s.autocompact_window.is_none()));
        }
        Agent::Codex | Agent::OpenCode | Agent::Copilot | Agent::Antigravity => {
            if base > 0 {
                v.push(seg(SegKind::System, "Istruzioni + tool + 1° messaggio", base, true));
                v.push(seg(SegKind::Messages, "Messaggi", used - base, true));
            } else {
                v.push(seg(SegKind::Messages, "Usato", used, false));
            }
            v.push(seg(SegKind::Free, "Libero", window.saturating_sub(used), false));
        }
    }
    v.retain(|s| s.tokens > 0 || s.kind == SegKind::Free);
    v
}

fn seg_color(t: &Theme, k: SegKind) -> crate::entity::geom::Color {
    match k {
        SegKind::System => hex(t.terminal.ansi[4]),
        SegKind::Memory => hex(t.terminal.ansi[5]),
        SegKind::Messages => hex(t.accent),
        SegKind::Free => hex(t.surface),
        SegKind::Buffer => hex(t.muted),
        SegKind::Reserved => {
            let mut c = hex(t.muted);
            c.a = 0.35;
            c
        }
    }
}

// ---------- barra ----------

/// Indicatore con barretta (`segs` = barretta segmentata per il contesto).
#[derive(Debug, PartialEq)]
pub struct Meter {
    pub label: String,
    pub frac: f32,
    /// Barra e percentuale: false quando la finestra non è nota (solo token usati).
    pub bar: bool,
    pub text: String,
    pub segs: Vec<(SegKind, f32)>,
}

fn is_subscription(plan: &str) -> bool {
    !plan.is_empty() && plan != "api"
}

/// Totale token della sessione mostrato nel riepilogo: per opencode esclude la cache
/// (input + output, con il reasoning dentro output), che resta in una voce a parte.
fn session_total(agent: Agent, s: &Snapshot) -> u64 {
    match agent {
        Agent::OpenCode => s.input.saturating_add(s.output),
        _ => s.total(),
    }
}

pub fn summary(agent: Agent, s: &Snapshot, plan: &str) -> String {
    let i18n = crate::entity::i18n::tr;
    let model = s.model.strip_prefix("claude-").unwrap_or(&s.model);
    let mut out = agent_name(agent).to_string();
    if !model.is_empty() {
        out.push_str(&format!(" · {model}"));
    }
    out.push_str(&crate::entity::i18n::fill(
        " · sessione {} tok (in {} · out {} · cache {})",
        &[
            &fmt_tokens(session_total(agent, s)),
            &fmt_tokens(s.input),
            &fmt_tokens(s.output),
            &fmt_tokens(s.cache_read + s.cache_write),
        ],
    ));
    if let Some(c) = s.cost_usd {
        if agent == Agent::OpenCode {
            out.push_str(&crate::entity::i18n::fill(" · costo registrato {}", &[&fmt_usd(c)]));
        } else {
            let what = if plan == "api" {
                i18n("spesa ~")
            } else if is_subscription(plan) {
                i18n("valore API ~")
            } else {
                "~"
            };
            out.push_str(&format!(" · {what}{}", fmt_usd(c)));
        }
    }
    let no_limits = s.primary.is_none() && s.secondary.is_none() && s.spend.is_none();
    if agent == Agent::Claude && plan != "api" && no_limits && s.statusline_at.is_none() {
        out.push_str(i18n(" · limiti: collega la statusLine (⚙)"));
    }
    out
}

pub fn meters(agent: Agent, s: &Snapshot, now: i64) -> Vec<Meter> {
    let mut v = Vec::new();
    match s.window() {
        Some(window) => {
            let w = window as f32;
            let pct = s.context_tokens as f64 * 100.0 / window as f64;
            v.push(Meter {
                label: crate::entity::i18n::tr("contesto").into(),
                frac: (s.context_tokens as f32 / w).clamp(0.0, 1.0),
                bar: true,
                text: format!("{}/{} {:.0}%", fmt_tokens(s.context_tokens), fmt_tokens(window), pct),
                segs: breakdown(agent, s).iter().map(|g| (g.kind, g.tokens as f32 / w)).collect(),
            });
        }
        None if s.context_tokens > 0 => {
            v.push(Meter {
                label: crate::entity::i18n::tr("contesto").into(),
                frac: 0.0,
                bar: false,
                text: format!("{} tok", fmt_tokens(s.context_tokens)),
                segs: Vec::new(),
            });
        }
        None => {}
    }
    for (lim, fallback) in [(&s.primary, "5h"), (&s.secondary, "sett.")] {
        let Some(l) = lim else { continue };
        let mut text = format!("{:.0}%", l.used_percent);
        if let Some(at) = l.resets_at {
            text.push_str(&format!(" ↻{}", fmt_reset(at, now)));
        }
        v.push(Meter {
            label: fmt_window(l.window_minutes, fallback),
            frac: (l.used_percent as f32 / 100.0).clamp(0.0, 1.0),
            bar: true,
            text,
            segs: Vec::new(),
        });
    }
    if let Some(sp) = &s.spend {
        let text = match (sp.used_usd, sp.limit_usd) {
            (Some(u), Some(l)) => format!("${u:.0}/${l:.0}"),
            _ => format!("{:.0}%", sp.used_percent),
        };
        v.push(Meter {
            label: "spesa".into(),
            frac: (sp.used_percent as f32 / 100.0).clamp(0.0, 1.0),
            bar: true,
            text,
            segs: Vec::new(),
        });
    }
    v
}

pub(crate) fn level_color(t: &Theme, frac: f32) -> u32 {
    if frac >= 0.95 {
        t.err
    } else if frac >= 0.8 {
        t.warn
    } else {
        t.accent
    }
}

/// Spazio minimo lasciato al riepilogo quando ci sono i misuratori: i valori restano per esteso.
const MIN_SUMMARY_W: f32 = 80.0;
const METER_GAP: f32 = 8.0;
const LABEL_GAP: f32 = 2.0;
const BAR_W: f32 = 54.0;
const TEXT_GAP: f32 = 6.0;

/// Cosa disegnare: preparato da [`Monitor::view`].
pub struct View {
    pub strip: Rect,
    pub agent: Agent,
    pub snap: Option<Snapshot>,
    pub plan: String,
    /// Riquadro di dettaglio aperto (al passaggio del mouse o fissato con un click).
    pub popup: Option<Rect>,
    /// Riquadro fissato con un click: mostra il pulsante ✕.
    pub pinned: bool,
    pub now: i64,
}

/// Disegna la striscia e, se aperto, il riquadro di dettaglio.
pub fn draw(d: &mut Draw, t: &Theme, v: &View) {
    let r = v.strip;
    d.fill(r.x, r.y, r.w, r.h, hex(t.bg));
    match &v.snap {
        None => {
            d.ui_text(&crate::entity::i18n::fill("{} · nessuna sessione trovata per questa cartella", &[agent_name(v.agent)]), r.x + 8.0, r.y + 3.0, r.w - 16.0, r.h, hex(crate::entity::style::secondary(t)));
        }
        Some(s) => {
            draw_strip(d, t, r, &summary(v.agent, s, &v.plan), &meters(v.agent, s, v.now));
        }
    }
    if let Some(p) = v.popup {
        draw_popup(d, t, p, &popup_lines(v.agent, v.snap.as_ref(), &v.plan, v.now), v.pinned);
    }
}

/// Riassunto a sinistra e misuratori a destra, quanti ce ne stanno. La usano anche le conversazioni
/// (src/boundary/ui/chat/usage.rs).
pub fn draw_strip(d: &mut Draw, t: &Theme, r: Rect, summary: &str, ms: &[Meter]) {
    // Ogni misuratore prende la larghezza che serve a etichetta, barretta e valore per esteso.
    let measure = |m: &Meter| {
        let label_w = d.r.ui_text_width(&m.label) + 1.0;
        let text_w = d.r.ui_text_width(&m.text) + 1.0;
        let bar_w = if m.bar { BAR_W } else { 0.0 };
        let total = label_w + LABEL_GAP + if m.bar { bar_w + TEXT_GAP } else { 0.0 } + text_w + METER_GAP;
        (label_w, bar_w, text_w, total)
    };
    let avail = (r.w - 16.0 - MIN_SUMMARY_W).max(0.0);
    let mut layouts = Vec::new();
    let mut meters_w = 0.0;
    for m in ms {
        let l = measure(m);
        if meters_w + l.3 > avail {
            break;
        }
        meters_w += l.3;
        layouts.push((m, l));
    }
    // Se i misuratori lasciano poco spazio il riassunto finisce con «…», mai a metà di una lettera.
    let summary_w = (r.w - meters_w - 16.0).max(0.0);
    let summary = crate::control::workspace::fit_text(summary, summary_w, |s: &str| d.r.ui_text_width(s));
    d.ui_text(&summary, r.x + 8.0, r.y + 3.0, summary_w + 2.0, r.h, hex(t.fg));
    let mut x = r.x + r.w - meters_w;
    for (m, (label_w, bar_w, text_w, total)) in layouts {
        d.ui_text(&m.label, x, r.y + 3.0, label_w + 1.0, r.h, hex(crate::entity::style::secondary(t)));
        let mut text_x = x + label_w + LABEL_GAP;
        if m.bar {
            let (bx, by, bw, bh) = (text_x, r.y + r.h / 2.0 - 3.0, bar_w, 6.0);
            d.fill(bx, by, bw, bh, hex(t.surface));
            if m.segs.is_empty() {
                d.fill(bx, by, bw * m.frac, bh, hex(level_color(t, m.frac)));
            } else {
                seg_bar(d, t, bx, by, bw, bh, &m.segs);
            }
            text_x = bx + bw + TEXT_GAP;
        }
        let tc = if m.bar && m.segs.is_empty() && m.frac >= 0.8 { level_color(t, m.frac) } else { t.fg };
        d.ui_text(&m.text, text_x, r.y + 3.0, text_w + 1.0, r.h, hex(tc));
        x += total;
    }
}

fn seg_bar(d: &mut Draw, t: &Theme, x: f32, y: f32, w: f32, h: f32, segs: &[(SegKind, f32)]) {
    let mut sx = x;
    for (k, f) in segs {
        let sw = (w * f).min(x + w - sx);
        if sw > 0.0 {
            d.fill(sx, y, sw, h, seg_color(t, *k));
        }
        sx += sw;
    }
}

// ---------- riquadro di dettaglio ----------

#[derive(Debug, PartialEq)]
pub enum Line {
    Title(String),
    Header(String),
    Bar { label: String, frac: f32, text: String },
    Kv(String, String),
    CtxBar(Vec<(SegKind, f32)>),
    Seg { seg: Segment, pct: Option<f64> },
    Note(String),
}

impl Line {
    fn height(&self) -> f32 {
        match self {
            Line::Title(_) | Line::Header(_) => 24.0,
            Line::CtxBar(_) => 16.0,
            _ => 18.0,
        }
    }
}

const POPUP_W: f32 = 430.0;

pub(crate) fn ago(secs: i64) -> String {
    if secs < 90 {
        crate::entity::i18n::fill("{} s fa", &[&secs.to_string()])
    } else if secs < 5400 {
        crate::entity::i18n::fill("{} min fa", &[&(secs / 60).to_string()])
    } else {
        crate::entity::i18n::fill("{} h fa", &[&(secs / 3600).to_string()])
    }
}

/// Contenuto del riquadro: budget, reset, costo e ripartizione del contesto.
pub fn popup_lines(agent: Agent, snap: Option<&Snapshot>, plan: &str, now: i64) -> Vec<Line> {
    let plan_text = plan_label(agent, plan);
    let mut v = vec![Line::Title(crate::entity::i18n::fill("{} · piano {}", &[agent_name(agent), plan_text]))];
    let Some(s) = snap else {
        v.push(Line::Note("Nessuna sessione trovata per questa cartella".into()));
        v.push(Line::Note(plan_note(agent, plan).into()));
        return v;
    };
    if !s.model.is_empty() {
        v.push(Line::Kv("Modello".into(), s.model.clone()));
    }
    v.push(Line::Header("Budget".into()));
    let mut any = false;
    for (lim, name) in [(&s.primary, "Limite 5 ore"), (&s.secondary, "Limite settimanale")] {
        let Some(l) = lim else { continue };
        any = true;
        let label = match l.window_minutes {
            Some(300) | Some(10_080) | None => name.to_string(),
            Some(m) => crate::entity::i18n::fill("Limite {}", &[&fmt_window(Some(m), "")]),
        };
        let reset = l
            .resets_at
            .map(|at| crate::entity::i18n::fill(" · reset tra {}", &[&fmt_reset(at, now)]))
            .unwrap_or_default();
        let text = format!("{}{reset}", crate::entity::i18n::fill("{}% usato", &[&format!("{:.0}", l.used_percent)]));
        v.push(Line::Bar { label, frac: (l.used_percent / 100.0).clamp(0.0, 1.0) as f32, text });
    }
    if let Some(sp) = &s.spend {
        any = true;
        let usd = match (sp.used_usd, sp.limit_usd) {
            (Some(u), Some(l)) => format!(" · {} / {}", fmt_usd(u), fmt_usd(l)),
            _ => String::new(),
        };
        let period = match sp.period.as_deref() {
            Some("daily") => crate::entity::i18n::tr(" al giorno"),
            Some("weekly") => crate::entity::i18n::tr(" a settimana"),
            Some("monthly") => crate::entity::i18n::tr(" al mese"),
            _ => "",
        };
        let reset = sp
            .resets_at
            .map(|at| crate::entity::i18n::fill(" · reset tra {}", &[&fmt_reset(at, now)]))
            .unwrap_or_default();
        v.push(Line::Bar { label: "Limite di spesa".into(), frac: (sp.used_percent / 100.0).clamp(0.0, 1.0) as f32, text: format!("{:.0}%{usd}{period}{reset}", sp.used_percent) });
    }
    if !any {
        let note = match agent {
            Agent::Claude if plan == "api" => "Nessun limite di piano: API a consumo",
            Agent::Claude if s.statusline_at.is_none() => "Limiti 5 h / settimana: collega la statusLine nelle impostazioni",
            Agent::Claude => "Claude Code non ha inviato rate_limits (piano API/Team o prima risposta)",
            Agent::Codex if plan == "api" => "Nessun limite di piano: chiave API a consumo",
            Agent::Codex => "Il rollout non contiene ancora rate_limits",
            Agent::OpenCode => "Nessun limite di piano: token e costo dal database locale di opencode",
            Agent::Copilot => "Nessun limite di piano: Copilot conta richieste premium, non token",
            // Irraggiungibile: per Antigravity non c'è barra consumo.
            Agent::Antigravity => "",
        };
        v.push(Line::Note(note.into()));
    }
    if let Some(c) = s.cost_usd {
        let label = if agent == Agent::OpenCode {
            "Costo registrato da opencode"
        } else if plan == "api" {
            "Spesa stimata (prezzi API)"
        } else if is_subscription(plan) {
            "Valore a prezzi API (non addebitato)"
        } else {
            "Costo stimato (prezzi API)"
        };
        v.push(Line::Kv(label.into(), fmt_usd(c)));
    }
    if let Some(c) = s.cost_cc {
        v.push(Line::Kv("Costo secondo Claude Code".into(), fmt_usd(c)));
    }
    v.push(Line::Kv(
        "Token della sessione".into(),
        crate::entity::i18n::fill(
            "{} (in {} · out {} · cache {})",
            &[
                &fmt_tokens(session_total(agent, s)),
                &fmt_tokens(s.input),
                &fmt_tokens(s.output),
                &fmt_tokens(s.cache_read + s.cache_write),
            ],
        ),
    ));
    if let Some(window) = s.window() {
        let w = window as f64;
        let pct = format!("{:.1}", s.context_tokens as f64 * 100.0 / w).replace(
            '.',
            if crate::entity::i18n::lang() == crate::entity::i18n::Lang::It { "," } else { "." },
        );
        v.push(Line::Header(crate::entity::i18n::fill(
            "Contesto {} / {} ({}%)",
            &[&fmt_tokens(s.context_tokens), &fmt_tokens(window), &pct],
        )));
        let segs = breakdown(agent, s);
        v.push(Line::CtxBar(segs.iter().map(|g| (g.kind, (g.tokens as f64 / w) as f32)).collect()));
        let estimated = segs.iter().any(|g| g.estimated);
        for seg in segs {
            let pct = seg.tokens as f64 * 100.0 / w;
            v.push(Line::Seg { seg, pct: Some(pct) });
        }
        if agent == Agent::Claude && s.base_tokens > 0 {
            v.push(Line::Note("MCP incluso in sistema + tool: non separabile dai file locali".into()));
        }
        if estimated {
            v.push(Line::Note("~ = stima (prima risposta, dimensione dei file, soglie documentate)".into()));
        }
    } else if s.context_tokens > 0 {
        let segs = breakdown(agent, s);
        v.push(Line::Header(crate::entity::i18n::fill("Contesto {} tok", &[&fmt_tokens(s.context_tokens)])));
        let estimated = segs.iter().any(|g| g.estimated);
        for seg in segs {
            v.push(Line::Seg { seg, pct: None });
        }
        if estimated {
            v.push(Line::Note("~ = stima (prima risposta, dimensione dei file, soglie documentate)".into()));
        }
    }
    v.push(Line::Note(plan_note(agent, plan).into()));
    let src = match (agent, s.statusline_at) {
        (Agent::Claude, Some(at)) => crate::entity::i18n::fill("Dati: transcript + statusLine ({})", &[&ago((now - at).max(0))]),
        (Agent::Claude, None) => "Dati: transcript locale".to_string(),
        (Agent::Codex, _) => "Dati: rollout locale di Codex".to_string(),
        (Agent::OpenCode, _) => "Dati: database locale di opencode".to_string(),
        (Agent::Copilot, _) => "Dati: events.jsonl locale di GitHub Copilot".to_string(),
        (Agent::Antigravity, _) => String::new(),
    };
    v.push(Line::Note(src));
    v
}

/// Il riquadro sta sopra la barra, allineato a destra.
pub fn popup_rect(strip: Rect, lines: &[Line]) -> Rect {
    let h = 14.0 + lines.iter().map(Line::height).sum::<f32>();
    let w = POPUP_W.min(strip.w - 8.0).max(0.0);
    Rect::new(strip.x + strip.w - w - 4.0, (strip.y - h).max(0.0), w, h)
}

/// Area cliccabile del pulsante ✕ nell'angolo in alto a destra del riquadro fissato.
fn close_rect(r: Rect) -> Rect {
    Rect::new(r.x + r.w - 32.0, r.y + 6.0, 28.0, 28.0)
}

fn draw_popup(d: &mut Draw, t: &Theme, r: Rect, lines: &[Line], pinned: bool) {
    crate::boundary::ui::widgets::surface(d, t, r, crate::entity::style::Surface::Popup);
    d.push_clip(r.x, r.y, r.w, r.h);
    let (x, w) = (r.x + 12.0, r.w - 24.0);
    let mut y = r.y + 7.0;
    for l in lines {
        let lh = l.height();
        match l {
            Line::Title(s) => d.ui_text(s, x, y + 3.0, if pinned { w - 28.0 } else { w }, lh, hex(t.fg)),
            Line::Header(s) => {
                d.fill(x, y + 3.0, w, 1.0, hex(t.surface));
                d.ui_text(s, x, y + 6.0, w, lh, hex(t.accent));
            }
            Line::Bar { label, frac, text } => {
                d.ui_text(label, x, y, 130.0, lh, hex(crate::entity::style::secondary(t)));
                let (bx, by, bw) = (x + 134.0, y + 6.0, 80.0);
                d.fill_round(bx, by, bw, 6.0, 3.0, hex(t.surface));
                let c = level_color(t, *frac);
                d.fill_round(bx, by, if *frac > 0.0 { (bw * frac).max(6.0) } else { 0.0 }, 6.0, 3.0, hex(c));
                d.ui_text(text, bx + bw + 8.0, y, w - 134.0 - bw - 8.0, lh, hex(if *frac >= 0.8 { c } else { t.fg }));
            }
            Line::Kv(k, val) => {
                d.ui_text(k, x, y, 200.0, lh, hex(crate::entity::style::secondary(t)));
                d.ui_text(val, x + 204.0, y, w - 204.0, lh, hex(t.fg));
            }
            Line::CtxBar(segs) => {
                d.fill(x, y + 3.0, w, 8.0, hex(t.surface));
                seg_bar(d, t, x, y + 3.0, w, 8.0, segs);
            }
            Line::Seg { seg, pct } => {
                d.fill_round(x + 1.0, y + 5.0, 8.0, 8.0, 2.0, seg_color(t, seg.kind));
                if seg.kind == SegKind::Free {
                    d.outline_round(x + 1.0, y + 5.0, 8.0, 8.0, 2.0, hex(t.muted), 1.0);
                }
                d.ui_text(seg.label, x + 16.0, y, 220.0, lh, hex(t.fg));
                let tok = format!("{}{}", if seg.estimated { "~" } else { "" }, fmt_tokens(seg.tokens));
                let tw = d.r.ui_text_width(&tok);
                d.ui_text(&tok, x + 310.0 - tw, y, tw + 2.0, lh, hex(t.fg));
                if let Some(pct) = pct {
                    let p = format!("{}%", format!("{pct:.1}").replace('.', ","));
                    let pw = d.r.ui_text_width(&p);
                    d.ui_text(&p, x + w - pw, y, pw + 2.0, lh, hex(crate::entity::style::secondary(t)));
                }
            }
            Line::Note(s) => d.ui_text(s, x, y, w, lh, hex(crate::entity::style::secondary(t))),
        }
        y += lh;
    }
    if pinned {
        let c = close_rect(r);
        crate::boundary::ui::widgets::close_button(d, t, c, false);
    }
    d.pop_clip();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn antigravity_is_detected_from_app_title_and_processes() {
        for app in ["antigravity", "agy", "Antigravity-CLI"] {
            assert_eq!(detect(Some(app), ""), Some(Agent::Antigravity), "{app}");
        }
        assert_eq!(detect(None, "Antigravity CLI - progetto"), Some(Agent::Antigravity));
        // «agy» dentro un'altra parola non vale.
        assert_eq!(detect(Some("imagy"), "stagy"), None);
        assert!(is_agy("agy.exe") && is_agy("C:\\x\\agy\\bin\\agy.exe --continue") && is_agy("\"C:\\a b\\agy.exe\""));
        assert!(!is_agy("stagy.exe") && !is_agy("cmd /c echo agy"));
        assert_eq!(app_name(Agent::Antigravity), "antigravity");
    }

    #[test]
    fn detects_agents() {
        assert_eq!(detect(Some("claude"), ""), Some(Agent::Claude));
        assert_eq!(detect(Some("Codex"), ""), Some(Agent::Codex));
        assert_eq!(detect(Some("opencode"), ""), Some(Agent::OpenCode));
        assert_eq!(detect(Some("copilot"), ""), Some(Agent::Copilot));
        assert_eq!(detect(None, "? Claude Code"), Some(Agent::Claude));
        assert_eq!(detect(None, "opencode"), Some(Agent::OpenCode));
        assert_eq!(detect(None, "GitHub Copilot"), Some(Agent::Copilot));
        assert_eq!(detect(None, "pwsh"), None);
    }

    #[test]
    fn claude_sums_and_dedupes() {
        let mut s = ClaudeSession::default();
        let lines = [
            r#"{"type":"user","message":{"role":"user","content":"ciao"}}"#,
            r#"{"type":"assistant","isSidechain":false,"message":{"id":"msg_1","model":"claude-opus-5-5","usage":{"input_tokens":10,"cache_creation_input_tokens":1000,"cache_read_input_tokens":0,"output_tokens":5,"cache_creation":{"ephemeral_1h_input_tokens":1000,"ephemeral_5m_input_tokens":0}}}}"#,
            // stessa risposta, secondo blocco: output definitivo
            r#"{"type":"assistant","isSidechain":false,"message":{"id":"msg_1","model":"claude-opus-5-5","usage":{"input_tokens":10,"cache_creation_input_tokens":1000,"cache_read_input_tokens":0,"output_tokens":50,"cache_creation":{"ephemeral_1h_input_tokens":1000,"ephemeral_5m_input_tokens":0}}}}"#,
            r#"{"type":"assistant","message":{"id":"msg_2","model":"claude-opus-5-5","usage":{"input_tokens":20,"cache_creation_input_tokens":0,"cache_read_input_tokens":1000,"output_tokens":100}}}"#,
            r#"{"type":"assistant","message":{"id":"x","model":"<synthetic>","usage":{"input_tokens":0,"output_tokens":0}}}"#,
            "riga non json",
        ];
        for l in lines {
            s.feed_line(l);
        }
        let snap = s.snapshot();
        assert_eq!(snap.model, "claude-opus-5-5");
        assert_eq!((snap.input, snap.output, snap.cache_read, snap.cache_write), (30, 150, 1000, 1000));
        assert_eq!(snap.requests, 2, "msg_1 e msg_2 deduplicati; <synthetic> ignorato");
        assert_eq!(snap.context_tokens, 20 + 1000 + 100);
        assert_eq!(snap.context_window, Some(1_000_000));
        // 30*4 + 150*20 + 1000*0.20 + 1000*4*2 = 120 + 3000 + 200 + 8000 = 11320 / 1e6
        assert!((snap.cost_usd.unwrap() - 0.01132).abs() < 1e-9);
    }

    #[test]
    fn claude_context_shrinks_when_compacted() {
        let mut s = ClaudeSession::default();
        let answer = |id: &str, tokens: u64| format!(r#"{{"type":"assistant","message":{{"id":"{id}","model":"claude-opus-5-5","usage":{{"input_tokens":{tokens},"output_tokens":10}}}}}}"#);
        s.feed_line(&answer("m1", 30_000));
        s.feed_line(&answer("m2", 300_000));
        s.feed_line(r#"{"type":"system","subtype":"compact_boundary","compactMetadata":{"trigger":"auto","preTokens":300010,"postTokens":25000}}"#);
        assert_eq!(s.snapshot().context_tokens, 55_000);
        s.feed_line(&answer("m3", 56_000));
        assert_eq!(s.snapshot().context_tokens, 56_010, "la risposta dopo dice quello vero");
        // Versioni che non dicono quanto resta: almeno istruzioni e strumenti.
        s.feed_line(r#"{"type":"system","subtype":"compact_boundary","compactMetadata":{"trigger":"manual","preTokens":56010}}"#);
        assert_eq!(s.snapshot().context_tokens, 30_000);
    }

    #[test]
    fn copilot_events_cwd_dedupe_context() {
        let root = std::env::temp_dir().join(format!("spritzer-usage-copilot-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let mine = root.join("sess-a");
        let other = root.join("sess-b");
        std::fs::create_dir_all(&mine).unwrap();
        std::fs::create_dir_all(&other).unwrap();
        let rec = |id: &str, inp: u64, out: u64, cr: u64, cw: u64| {
            format!(r#"{{"type":"session.usage_record","data":{{"usage":{{"model":"claude-sonnet-4.5","modelDisplayName":"Claude Sonnet 4.5","inputTokens":{inp},"outputTokens":{out},"cacheReadTokens":{cr},"cacheWriteTokens":{cw},"maxPromptTokens":200000,"accounting":{{"usageId":"{id}"}}}}}}}}"#)
        };
        let events = [
            r#"{"type":"session.start","data":{"context":{"cwd":"C:\\Work\\App"}}}"#.to_string(),
            r#"{"type":"tool.execution_complete","data":{"x":"riga ignorata"}}"#.to_string(),
            rec("u1", 1000, 50, 400, 500),
            rec("u1", 1000, 50, 400, 500), // duplicato
            rec("u2", 2000, 100, 1500, 0),
        ];
        std::fs::write(mine.join("events.jsonl"), events.join("\n") + "\n").unwrap();
        std::fs::write(other.join("events.jsonl"), r#"{"type":"session.start","data":{"context":{"cwd":"C:\\Altro"}}}"#.to_string() + "\n").unwrap();
        let mut tr = CopilotTracker::default();
        let s = tr.poll_in(&root, "c:/work/app/").unwrap();
        assert_eq!(s.model, "Claude Sonnet 4.5");
        assert_eq!((s.input, s.output, s.cache_read, s.cache_write), (100 + 500, 150, 1900, 500));
        assert_eq!((s.context_tokens, s.context_window), (2100, Some(200_000)));
        assert_eq!(s.cost_usd, None);
        assert_eq!(s.requests, 2, "u1 duplicato deduplicato, u2 seconda richiesta premium");
        assert!(tr.poll_in(&root, r"C:\Mai").is_none());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn copilot_usage_record_model_context_reasoning_and_window() {
        let mut s = CopilotSession::default();
        let lines = [
            r#"{"type":"session.start","data":{"context":{"cwd":"C:\\work\\app"}}}"#,
            r#"{"type":"session.model_change","data":{"newModel":"gpt-5"}}"#,
            // Manca maxPromptTokens: finestra di ripiego 128k. Il modello arriva da data.model.
            // `reasoningTokens` è dentro outputTokens e non si somma.
            r#"{"id":"e1","type":"session.usage_record","data":{"model":"data-model","usage":{"inputTokens":1000,"outputTokens":100,"reasoningTokens":80,"cacheReadTokens":200,"cacheWriteTokens":300}}}"#,
            // Stesso id evento: duplicato, non conta.
            r#"{"id":"e1","type":"session.usage_record","data":{"model":"ignored","usage":{"inputTokens":99999,"outputTokens":99999}}}"#,
            r#"{"id":"e2","type":"session.usage_record","data":{"usage":{"model":"claude-sonnet-4.5","inputTokens":2000,"outputTokens":200,"reasoningTokens":150,"cacheReadTokens":600,"cacheWriteTokens":0,"maxPromptTokens":200000}}}"#,
            // Chiamata più recente: aggiorna il contesto; senza maxPromptTokens resta la finestra nota.
            r#"{"id":"e3","type":"session.usage_record","data":{"usage":{"inputTokens":300,"outputTokens":10,"cacheReadTokens":100,"cacheWriteTokens":0}}}"#,
        ];
        for l in lines {
            s.feed_line(l);
        }
        let snap = s.snapshot();
        assert_eq!(snap.model, "claude-sonnet-4.5");
        assert_eq!((snap.input, snap.output, snap.cache_read, snap.cache_write), (2100, 310, 900, 300));
        assert_eq!((snap.context_tokens, snap.context_window), (310, Some(200_000)));
        assert_eq!(snap.requests, 3);
        assert_eq!(snap.base_tokens, 1000);
        assert_eq!(snap.cost_usd, None, "nessun costo in dollari nella barra");

        // Sessione con solo session.model_change prima di un record senza modello.
        let mut m = CopilotSession::default();
        m.feed_line(r#"{"type":"session.model_change","data":{"newModel":"gpt-5"}}"#);
        m.feed_line(r#"{"id":"x1","type":"session.usage_record","data":{"usage":{"inputTokens":10,"outputTokens":2}}}"#);
        assert_eq!(m.snapshot().model, "gpt-5");
        assert_eq!(m.snapshot().context_window, Some(COPILOT_DEFAULT_WINDOW));
    }

    #[test]
    fn copilot_shutdown_fallback_deltas_and_dedupe() {
        let mut s = CopilotSession::default();
        let shutdown = |data: &str| format!(r#"{{"type":"session.shutdown","data":{data}}}"#);
        let lines = [
            r#"{"type":"session.start","data":{"context":{"cwd":"C:\\work\\app"}}}"#.to_string(),
            shutdown(
                r#"{"usageId":"sh1","modelMetrics":{"claude-sonnet-4.5":{"requests":{"count":2},"usage":{"inputTokens":1000,"outputTokens":100,"cacheReadTokens":200,"cacheWriteTokens":50}}}}"#,
            ),
            // Stesso usageId: shutdown ripetuto, ignorato.
            shutdown(
                r#"{"usageId":"sh1","modelMetrics":{"claude-sonnet-4.5":{"requests":{"count":9},"usage":{"inputTokens":9000,"outputTokens":900,"cacheReadTokens":0,"cacheWriteTokens":0}}}}"#,
            ),
            // Secondo shutdown dopo la ripresa: si conta solo il delta.
            shutdown(
                r#"{"sourceSessionId":"sess-1","sequence":1,"modelMetrics":{"claude-sonnet-4.5":{"requests":{"count":3},"usage":{"inputTokens":1500,"outputTokens":150,"cacheReadTokens":300,"cacheWriteTokens":50}},"gpt-4.1":{"requests":{"count":1},"usage":{"inputTokens":200,"outputTokens":20,"cacheReadTokens":0,"cacheWriteTokens":0}}}}"#,
            ),
            // sourceSessionId+sequence ripetuto: ignorato.
            shutdown(
                r#"{"sourceSessionId":"sess-1","sequence":1,"modelMetrics":{"gpt-4.1":{"requests":{"count":5},"usage":{"inputTokens":5000,"outputTokens":500}}}}"#,
            ),
        ];
        for l in lines {
            s.feed_line(&l);
        }
        let snap = s.snapshot();
        assert_eq!(snap.model, "claude-sonnet-4.5");
        assert_eq!((snap.input, snap.output, snap.cache_read, snap.cache_write), (1350, 170, 300, 50));
        assert_eq!(snap.requests, 4);
        assert_eq!(snap.cost_usd, None);
    }

    #[test]
    fn copilot_usage_record_replaces_shutdown_fallback() {
        let mut s = CopilotSession::default();
        s.feed_line(
            r#"{"type":"session.shutdown","data":{"usageId":"sh1","modelMetrics":{"claude-sonnet-4.5":{"usage":{"inputTokens":1000,"outputTokens":100,"cacheReadTokens":200,"cacheWriteTokens":50}}}}}"#,
        );
        assert_eq!((s.snapshot().input, s.snapshot().output), (750, 100));
        // Arriva il formato nuovo: i totali di ripiego non si sommano ai usage_record.
        s.feed_line(
            r#"{"id":"r1","type":"session.usage_record","data":{"usage":{"model":"gpt-4.1","inputTokens":1000,"outputTokens":50,"cacheReadTokens":400,"cacheWriteTokens":100,"reasoningTokens":30}}}"#,
        );
        // Un shutdown successivo si ignora perché il file usa i usage_record.
        s.feed_line(
            r#"{"type":"session.shutdown","data":{"usageId":"sh2","modelMetrics":{"gpt-4.1":{"usage":{"inputTokens":99999,"outputTokens":99999}}}}}"#,
        );
        let snap = s.snapshot();
        assert_eq!((snap.input, snap.output, snap.cache_read, snap.cache_write), (500, 50, 400, 100));
        assert_eq!((snap.context_tokens, snap.context_window), (1050, Some(COPILOT_DEFAULT_WINDOW)));
        assert_eq!(snap.model, "gpt-4.1");
        assert_eq!(snap.requests, 1);
    }

    #[test]
    fn codex_token_count_and_limits() {
        let mut s = CodexSession::default();
        let lines = [
            r#"{"timestamp":"2026-01-02T03:04:05.000Z","type":"session_meta","payload":{"id":"abc","cwd":"C:\\proj","cli_version":"0.1"}}"#,
            r#"{"timestamp":"2026-01-02T03:04:06.000Z","type":"turn_context","payload":{"cwd":"C:\\proj","model":"gpt-5-codex"}}"#,
            r#"{"timestamp":"2026-01-02T03:05:00.000Z","type":"event_msg","payload":{"type":"token_count","info":{"total_token_usage":{"input_tokens":5000,"cached_input_tokens":3000,"output_tokens":700,"reasoning_output_tokens":100,"total_tokens":5700},"last_token_usage":{"input_tokens":2500,"cached_input_tokens":2000,"output_tokens":300,"total_tokens":2800},"model_context_window":272000},"rate_limits":{"primary":{"used_percent":12.5,"window_minutes":300,"resets_in_seconds":600},"secondary":{"used_percent":40.0,"window_minutes":10080,"resets_at":1767400000}}}}"#,
            r#"{"timestamp":"2026-01-02T03:06:00.000Z","type":"event_msg","payload":{"type":"token_count","info":null,"rate_limits":null}}"#,
        ];
        for l in lines {
            s.feed_line(l);
        }
        assert_eq!(s.cwd.as_deref(), Some(r"C:\proj"));
        let snap = s.snapshot();
        assert_eq!(snap.model, "gpt-5-codex");
        assert_eq!((snap.input, snap.cache_read, snap.output), (2000, 3000, 700));
        assert_eq!((snap.context_tokens, snap.context_window), (2800, Some(272_000)));
        assert_eq!(snap.requests, 1, "solo il token_count con info");
        let p = snap.primary.unwrap();
        assert_eq!(p.window_minutes, Some(300));
        assert_eq!(p.resets_at, Some(parse_rfc3339("2026-01-02T03:05:00Z").unwrap() + 600));
        assert_eq!(snap.secondary.unwrap().resets_at, Some(1767400000));
        let ms = meters(Agent::Codex, &s.snapshot(), parse_rfc3339("2026-01-02T03:05:00Z").unwrap());
        assert_eq!(ms[1].label, "5h");
        assert_eq!(ms[1].text, "12% ↻10m");
        assert_eq!(ms[2].label, "sett.");
    }

    #[test]
    fn rfc3339() {
        assert_eq!(parse_rfc3339("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(parse_rfc3339("2000-03-01T00:00:00Z"), Some(951_868_800));
        assert_eq!(parse_rfc3339("2000-03-01T01:00:00+01:00"), Some(951_868_800));
    }

    #[test]
    fn formats() {
        assert_eq!(fmt_tokens(999), "999");
        assert_eq!(fmt_tokens(1234), "1,2k");
        assert_eq!(fmt_tokens(45_000), "45k");
        assert_eq!(fmt_tokens(1_234_567), "1,23M");
        assert!(claude_price("claude-haiku-4-5-20251001").unwrap().context == 200_000);
        let s = Snapshot { model: "claude-opus-5-5".into(), input: 1, output: 2, cost_usd: Some(0.5), ..Default::default() };
        assert_eq!(summary(Agent::Claude, &s, ""), "Claude Code · opus-5-5 · sessione 3 tok (in 1 · out 2 · cache 0) · ~$0,50 · limiti: collega la statusLine (⚙)");
        assert_eq!(summary(Agent::Claude, &s, "api"), "Claude Code · opus-5-5 · sessione 3 tok (in 1 · out 2 · cache 0) · spesa ~$0,50");
        let linked = Snapshot { statusline_at: Some(1), ..s.clone() };
        assert_eq!(summary(Agent::Claude, &linked, "max5"), "Claude Code · opus-5-5 · sessione 3 tok (in 1 · out 2 · cache 0) · valore API ~$0,50");
    }

    fn sum(v: &[Segment]) -> u64 {
        v.iter().map(|s| s.tokens).sum()
    }

    #[test]
    fn claude_base_and_first_message() {
        let mut s = ClaudeSession::default();
        for l in [
            r#"{"type":"user","isMeta":true,"message":{"role":"user","content":"<local-command-caveat>"}}"#,
            r#"{"type":"user","message":{"role":"user","content":[{"type":"text","text":"12345678"}]}}"#,
            r#"{"type":"assistant","message":{"id":"m1","model":"claude-opus-5-5","usage":{"input_tokens":5,"cache_creation_input_tokens":20000,"cache_read_input_tokens":0,"output_tokens":10}}}"#,
            r#"{"type":"user","message":{"role":"user","content":"secondo messaggio lungo lungo"}}"#,
            r#"{"type":"assistant","message":{"id":"m2","model":"claude-opus-5-5","usage":{"input_tokens":5,"cache_creation_input_tokens":100,"cache_read_input_tokens":20005,"output_tokens":10}}}"#,
        ] {
            s.feed_line(l);
        }
        let snap = s.snapshot();
        assert_eq!(snap.base_tokens, 20005);
        assert_eq!(snap.first_msg_tokens, 4);
        assert_eq!(snap.context_tokens, 20120);
    }

    #[test]
    fn claude_breakdown_sums_to_window() {
        let s = Snapshot {
            context_window: Some(1_000_000),
            context_tokens: 100_000,
            base_tokens: 30_000,
            first_msg_tokens: 1_000,
            memory_tokens: 4_000,
            ..Default::default()
        };
        let b = breakdown(Agent::Claude, &s);
        assert_eq!(sum(&b), 1_000_000);
        let get = |k: SegKind| b.iter().find(|g| g.kind == k).map_or(0, |g| g.tokens);
        assert_eq!(get(SegKind::System), 25_000);
        assert_eq!(get(SegKind::Memory), 4_000);
        assert_eq!(get(SegKind::Messages), 71_000);
        // Modello 1M senza altre informazioni: autocompact a 400k, compattazione a ~367k.
        assert_eq!(get(SegKind::Free), 267_000);
        assert_eq!(get(SegKind::Buffer), AUTOCOMPACT_BUFFER);
        assert_eq!(get(SegKind::Reserved), 600_000);
        // Finestra di autocompact nota (dalla statusLine) e contesto oltre la soglia.
        let s2 = Snapshot { context_window: Some(200_000), context_tokens: 180_000, base_tokens: 20_000, autocompact_window: Some(200_000), ..Default::default() };
        let b2 = breakdown(Agent::Claude, &s2);
        assert_eq!(sum(&b2), 200_000);
        assert!(b2.iter().all(|g| g.kind != SegKind::Reserved));
        assert_eq!(b2.iter().find(|g| g.kind == SegKind::Free).unwrap().tokens, 0);
        // Senza prima risposta: tutto "Usato".
        let s3 = Snapshot { context_window: Some(200_000), context_tokens: 5_000, ..Default::default() };
        assert_eq!(breakdown(Agent::Claude, &s3)[0].label, "Usato");
        assert!(breakdown(Agent::Claude, &Snapshot::default()).is_empty());
    }

    #[test]
    fn codex_breakdown() {
        let s = Snapshot { context_window: Some(272_000), context_tokens: 30_000, base_tokens: 12_000, ..Default::default() };
        let b = breakdown(Agent::Codex, &s);
        assert_eq!(sum(&b), 272_000);
        assert_eq!(b.iter().map(|g| g.tokens).collect::<Vec<_>>(), [12_000, 18_000, 242_000]);
        let ms = meters(Agent::Codex, &s, 0);
        assert_eq!(ms[0].segs.len(), 3);
        assert!(ms[0].bar);
        assert!(ms[0].text.ends_with('%'));
    }

    #[test]
    fn context_without_window_shows_only_tokens() {
        let s = Snapshot { context_tokens: 12_345, base_tokens: 4_000, ..Default::default() };
        let ms = meters(Agent::OpenCode, &s, 0);
        assert_eq!(ms.len(), 1);
        assert_eq!(ms[0].label, "contesto");
        assert!(!ms[0].bar, "niente barretta senza finestra");
        assert_eq!(ms[0].text, "12k tok");
        assert!(!ms[0].text.contains('%'));
        let b = breakdown(Agent::OpenCode, &s);
        assert_eq!(b.len(), 2);
        assert_eq!(b[0].kind, SegKind::System);
        assert_eq!(b[0].tokens, 4_000);
        assert_eq!(b[1].kind, SegKind::Messages);
        assert_eq!(b[1].tokens, 8_345);
        assert!(b.iter().all(|g| g.kind != SegKind::Free), "niente libero senza finestra");
        // Senza contesto né finestra non si mostra nulla (niente valori inventati).
        assert!(meters(Agent::OpenCode, &Snapshot::default(), 0).is_empty());
        // Claude senza finestra non cambia: nessuna ripartizione.
        assert!(breakdown(Agent::Claude, &s).is_empty());
    }

    #[test]
    fn popup_context_without_window_has_no_percentage() {
        let s = Snapshot { model: "gpt-4.1".into(), context_tokens: 12_000, base_tokens: 3_000, ..Default::default() };
        let lines = popup_lines(Agent::Copilot, Some(&s), "", 0);
        assert!(lines.iter().any(|l| matches!(l, Line::Header(h) if h == "Contesto 12k tok")));
        assert!(!lines.iter().any(|l| matches!(l, Line::Header(h) if h.contains('%'))));
        assert!(!lines.iter().any(|l| matches!(l, Line::CtxBar(_))));
        assert!(lines.iter().all(|l| !matches!(l, Line::Seg { pct: Some(_), .. })));
        assert!(lines.iter().any(|l| matches!(l, Line::Seg { seg, pct: None } if seg.label == "Messaggi" && seg.tokens == 9_000)));
    }

    #[test]
    fn detects_agents_from_descendant_processes() {
        let proc = |pid: u32, parent: u32, name: &str, cmdline: &str| ProcessInfo {
            pid,
            parent,
            name: name.into(),
            cmdline: cmdline.into(),
        };
        let pwsh = proc(10, 1, "pwsh.exe", "pwsh.exe");
        assert_eq!(detect_processes(&[pwsh.clone()]), None);
        let opencode = proc(11, 10, "opencode.exe", r"C:\bin\opencode.exe");
        assert_eq!(detect_processes(&[pwsh.clone(), opencode]), Some(Agent::OpenCode));
        let copilot = proc(12, 10, "node.exe", r"node C:\npm\@github\copilot\index.js");
        assert_eq!(detect_processes(&[pwsh.clone(), copilot]), Some(Agent::Copilot));
        let claude = proc(13, 10, "claude.exe", "claude.exe --resume");
        assert_eq!(detect_processes(&[pwsh.clone(), claude]), Some(Agent::Claude));
        let codex = proc(14, 10, "codex.exe", "codex.exe");
        assert_eq!(detect_processes(&[pwsh.clone(), codex]), Some(Agent::Codex));
        // Agente avviato direttamente come processo radice del pane.
        assert_eq!(detect_processes(&[proc(20, 1, "opencode.exe", "")]), Some(Agent::OpenCode));
        // Il testo di un comando nella riga di comando della shell non basta.
        let shell = proc(30, 1, "pwsh.exe", "pwsh.exe -c echo opencode");
        assert_eq!(detect_processes(&[shell]), None);
    }

    #[test]
    fn statusline_merge_prefers_newest_limits_and_drops_expired() {
        let own = StatusLine {
            session_id: "s1".into(),
            ctx_size: Some(1_000_000),
            ctx_input: Some(36_700),
            ctx_used_pct: Some(9.175),
            cost_usd: Some(1.5),
            five_hour: Some(Limit { used_percent: 10.0, window_minutes: Some(300), resets_at: Some(2_000) }),
            ..Default::default()
        };
        let other = StatusLine {
            five_hour: Some(Limit { used_percent: 30.0, window_minutes: Some(300), resets_at: Some(2_000) }),
            seven_day: Some(Limit { used_percent: 50.0, window_minutes: Some(10_080), resets_at: Some(500) }),
            ..Default::default()
        };
        let mut s = Snapshot { context_window: Some(200_000), ..Default::default() };
        apply_statusline(&mut s, Some((&own, 100)), Some((&other, 200)), 1_000);
        assert_eq!(s.context_window, Some(1_000_000));
        assert_eq!(s.autocompact_window, Some(400_000));
        assert_eq!(s.cost_cc, Some(1.5));
        assert_eq!(s.statusline_at, Some(100));
        assert_eq!(s.primary.as_ref().unwrap().used_percent, 30.0, "limiti dell'account dal JSON più recente");
        assert!(s.secondary.is_none(), "finestra settimanale già resettata");
        let mut s = Snapshot::default();
        apply_statusline(&mut s, Some((&own, 300)), Some((&other, 200)), 1_000);
        assert_eq!(s.primary.unwrap().used_percent, 10.0);
    }

    #[test]
    fn plans_cycle_and_notes() {
        assert_eq!(plan_label(Agent::Claude, ""), "Non impostato");
        assert_eq!(next_plan(Agent::Claude, "", 1), "pro");
        assert_eq!(next_plan(Agent::Claude, "", -1), "api");
        assert_eq!(next_plan(Agent::Codex, "api", 1), "");
        assert_eq!(plan_label(Agent::Codex, "business"), "Business");
        assert!(plan_note(Agent::Claude, "api").contains("consumo"));
        assert_eq!(parse_token_count("200k"), Some(200_000));
        assert_eq!(parse_token_count("1M"), Some(1_000_000));
        assert_eq!(parse_token_count("350000"), Some(350_000));
        assert_eq!(parse_token_count("x"), None);
    }

    #[test]
    fn popup_shows_budget_and_breakdown() {
        let s = Snapshot {
            model: "claude-opus-5-5".into(),
            context_window: Some(1_000_000),
            context_tokens: 50_000,
            base_tokens: 20_000,
            cost_usd: Some(2.0),
            primary: Some(Limit { used_percent: 85.0, window_minutes: Some(300), resets_at: Some(3_600 + 300) }),
            statusline_at: Some(3_590),
            ..Default::default()
        };
        let lines = popup_lines(Agent::Claude, Some(&s), "max5", 300);
        assert!(lines.contains(&Line::Bar { label: "Limite 5 ore".into(), frac: 0.85, text: "85% usato · reset tra 1h00".into() }));
        assert!(lines.contains(&Line::Kv("Valore a prezzi API (non addebitato)".into(), "$2,00".into())));
        assert!(lines.iter().any(|l| matches!(l, Line::Seg { seg, .. } if seg.label == "Messaggi" && seg.tokens == 30_000)));
        let r = popup_rect(Rect::new(0.0, 500.0, 1000.0, BAR_H), &lines);
        assert!(r.y + r.h <= 500.0 && r.x + r.w <= 1000.0);
        let api = popup_lines(Agent::Claude, Some(&Snapshot { primary: None, ..s }), "api", 300);
        assert!(api.contains(&Line::Note("Nessun limite di piano: API a consumo".into())));
    }

    #[test]
    fn finds_memory_files() {
        let root = std::env::temp_dir().join(format!("spritzer-mem-{}", std::process::id()));
        let home = root.join("home");
        let proj = root.join("proj").join("sub");
        std::fs::create_dir_all(&home).unwrap();
        std::fs::create_dir_all(proj.join(".claude")).unwrap();
        std::fs::write(home.join("CLAUDE.md"), "a").unwrap();
        std::fs::write(root.join("proj").join("CLAUDE.md"), "b").unwrap();
        std::fs::write(proj.join(".claude").join("CLAUDE.md"), "c").unwrap();
        let files = memory_files(proj.to_str().unwrap(), &home);
        assert_eq!(files.len(), 3);
        assert_eq!(estimate_tokens(9), 5);
        let _ = std::fs::remove_dir_all(root);
    }

    #[cfg(feature = "sqlite")]
    fn opencode_db(name: &str) -> (PathBuf, PathBuf) {
        let root = std::env::temp_dir().join(format!("spritzer-usage-opencode-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let db = root.join("opencode.db");
        let conn = rusqlite::Connection::open(&db).unwrap();
        conn.execute_batch(
            "CREATE TABLE session_v2(
                id TEXT PRIMARY KEY, directory TEXT NOT NULL, time_updated INTEGER NOT NULL,
                parent_id TEXT, time_archived INTEGER, cost REAL NOT NULL DEFAULT 0,
                tokens_input INTEGER NOT NULL DEFAULT 0, tokens_output INTEGER NOT NULL DEFAULT 0,
                tokens_reasoning INTEGER NOT NULL DEFAULT 0, tokens_cache_read INTEGER NOT NULL DEFAULT 0,
                tokens_cache_write INTEGER NOT NULL DEFAULT 0, model TEXT);
             CREATE TABLE session_message(
                id TEXT PRIMARY KEY, session_id TEXT NOT NULL, type TEXT NOT NULL, seq INTEGER NOT NULL,
                time_created INTEGER NOT NULL, time_updated INTEGER NOT NULL, data TEXT NOT NULL);
             CREATE TABLE message(
                id TEXT PRIMARY KEY, session_id TEXT NOT NULL, time_created INTEGER NOT NULL,
                time_updated INTEGER NOT NULL, data TEXT NOT NULL);",
        )
        .unwrap();
        (root, db)
    }

    fn assistant_json(
        input: u64,
        output: u64,
        reasoning: u64,
        cache_read: u64,
        cache_write: u64,
        model: Option<(&str, &str)>,
    ) -> String {
        let mut v = serde_json::json!({
            "tokens": {"input": input, "output": output, "reasoning": reasoning,
                       "cache": {"read": cache_read, "write": cache_write}},
            "time": {"created": 1000, "completed": 2000}
        });
        if let Some((provider, id)) = model {
            v["model"] = serde_json::json!({"id": id, "providerID": provider, "variant": "high"});
        }
        v.to_string()
    }

    fn legacy_assistant_json(
        input: u64,
        output: u64,
        reasoning: u64,
        cache_read: u64,
        cache_write: u64,
        provider: &str,
        model: &str,
    ) -> String {
        serde_json::json!({
            "role": "assistant",
            "modelID": model,
            "providerID": provider,
            "tokens": {"input": input, "output": output, "reasoning": reasoning,
                       "cache": {"read": cache_read, "write": cache_write}},
            "time": {"created": 1000, "completed": 2000}
        })
        .to_string()
    }

    #[cfg(feature = "sqlite")]
    #[allow(clippy::too_many_arguments)]
    fn insert_session(conn: &rusqlite::Connection, id: &str, cwd: &str, updated: i64, cost: f64, input: i64, output: i64, reasoning: i64, cr: i64, cw: i64, model: Option<&str>) {
        conn.execute(
            "INSERT INTO session_v2(id, directory, time_updated, cost, tokens_input, tokens_output, tokens_reasoning,
                tokens_cache_read, tokens_cache_write, model) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            rusqlite::params![id, cwd, updated, cost, input, output, reasoning, cr, cw, model],
        )
        .unwrap();
    }

    #[cfg(feature = "sqlite")]
    fn insert_msg(conn: &rusqlite::Connection, id: &str, session: &str, ty: &str, seq: i64, time: i64, data: &str) {
        conn.execute(
            "INSERT INTO session_message VALUES (?1, ?2, ?3, ?4, ?5, ?5, ?6)",
            rusqlite::params![id, session, ty, seq, time, data],
        )
        .unwrap();
    }

    #[cfg(feature = "sqlite")]
    #[test]
    fn opencode_snapshot_uses_last_assistant_and_cache_catalog() {
        let (root, db) = opencode_db("snapshot");
        let conn = rusqlite::Connection::open(&db).unwrap();
        let cwd = "C:/work/app";
        let model = serde_json::json!({"id": "deepseek-flash", "providerID": "deepseek", "variant": "high"}).to_string();
        insert_session(&conn, "s_new", cwd, 2000, 0.30286, 449_738, 58_234, 66_437, 53_533_184, 0, Some(&model));
        insert_session(&conn, "s_old", cwd, 1000, 9.0, 10, 20, 0, 0, 0, Some(&model));
        insert_session(&conn, "s_other", "C:/altro", 3000, 1.0, 10, 20, 0, 0, 0, Some(&model));
        insert_msg(&conn, "m1", "s_new", "user", 1, 1000, r#"{"text":"ciao"}"#);
        insert_msg(&conn, "m2", "s_new", "assistant", 2, 2000, &assistant_json(1000, 40, 10, 2000, 100, Some(("deepseek", "deepseek-flash"))));
        insert_msg(&conn, "m3", "s_new", "assistant", 3, 3000, &assistant_json(200, 30, 5, 30_000, 0, Some(("deepseek", "deepseek-flash"))));
        insert_msg(&conn, "m4", "s_new", "compaction", 4, 4000, r#"{"status":"completed"}"#);
        insert_msg(&conn, "m5", "s_new", "assistant", 5, 5000, &assistant_json(50, 10, 0, 5000, 0, Some(("deepseek", "deepseek-flash"))));
        drop(conn);
        let cache = root.join("models.json");
        std::fs::write(&cache, r#"{"deepseek":{"models":{"deepseek-flash":{"limit":{"context":1048576}}}}}"#).unwrap();
        let missing_cfg = root.join("config-models.json");
        let mut models = OpencodeModels::default();
        let s = opencode_snapshot_at(&db, cwd, None, Some(&cache), Some(&missing_cfg), &mut models).unwrap();
        assert_eq!(s.model, "deepseek/deepseek-flash");
        assert_eq!((s.input, s.output, s.cache_read, s.cache_write), (449_738, 58_234 + 66_437, 53_533_184, 0));
        assert!((s.cost_usd.unwrap() - 0.30286).abs() < 1e-9);
        // Contesto dell'ultima chiamata assistant: 50 + 10 + 0 + 5000 + 0.
        assert_eq!(s.context_tokens, 5_060);
        assert_eq!(s.context_window, Some(1_048_576));
        // Prima chiamata: 1000 + 40 + 10 + 2000 + 100.
        assert_eq!(s.base_tokens, 3_150);
        assert_eq!(session_total(Agent::OpenCode, &s), 449_738 + 58_234 + 66_437);
        let b = breakdown(Agent::OpenCode, &s);
        assert_eq!(sum(&b), 1_048_576);
        let get = |k: SegKind| b.iter().find(|g| g.kind == k).map_or(0, |g| g.tokens);
        assert_eq!(get(SegKind::System), 3_150);
        assert_eq!(get(SegKind::Messages), 5_060 - 3_150);
        assert_eq!(get(SegKind::Free), 1_048_576 - 5_060);
        let ms = meters(Agent::OpenCode, &s, 0);
        assert_eq!(ms[0].label, "contesto");
        assert!(ms[0].bar && ms[0].frac > 0.0 && ms[0].frac < 0.01);
        let expected_summary = format!(
            "opencode · deepseek/deepseek-flash · sessione {} tok (in {} · out {} · cache {}) · costo registrato {}",
            fmt_tokens(449_738 + 58_234 + 66_437),
            fmt_tokens(449_738),
            fmt_tokens(58_234 + 66_437),
            fmt_tokens(53_533_184),
            fmt_usd(0.30286)
        );
        assert_eq!(summary(Agent::OpenCode, &s, ""), expected_summary);
        let lines = popup_lines(Agent::OpenCode, Some(&s), "", 0);
        assert!(lines.contains(&Line::Kv("Costo registrato da opencode".into(), fmt_usd(0.30286))));
        assert!(lines.contains(&Line::Kv("Token della sessione".into(), format!(
            "{} (in {} · out {} · cache {})",
            fmt_tokens(449_738 + 58_234 + 66_437),
            fmt_tokens(449_738),
            fmt_tokens(58_234 + 66_437),
            fmt_tokens(53_533_184)
        ))));
        assert!(lines.iter().any(|l| matches!(l, Line::Header(h) if h.starts_with("Contesto 5,1k / 1,05M"))));
        assert!(lines.iter().any(|l| matches!(l, Line::Seg { seg, .. } if seg.label == "Messaggi" && seg.tokens == 5_060 - 3_150)));
        let _ = std::fs::remove_dir_all(root);
    }

    #[cfg(feature = "sqlite")]
    #[test]
    fn opencode_snapshot_legacy_message_and_config_models() {
        let (root, db) = opencode_db("legacy");
        let conn = rusqlite::Connection::open(&db).unwrap();
        conn.execute("DROP TABLE session_message", []).unwrap();
        let cwd = "C:/work/app";
        insert_session(&conn, "s1", cwd, 2000, 0.5, 600, 30, 5, 2100, 50, None);
        conn.execute(
            "INSERT INTO message VALUES ('u1', 's1', 1000, 1000, ?1)",
            [r#"{"role":"user","content":"ciao"}"#],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO message VALUES ('a1', 's1', 2000, 2000, ?1)",
            rusqlite::params![legacy_assistant_json(500, 10, 0, 100, 0, "ollama", "qwen3-coder:30b")],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO message VALUES ('a2', 's1', 3000, 3000, ?1)",
            rusqlite::params![legacy_assistant_json(100, 20, 5, 2000, 50, "ollama", "qwen3-coder:30b")],
        )
        .unwrap();
        drop(conn);
        let missing_cache = root.join("cache-missing.json");
        let config = root.join("config-models.json");
        std::fs::write(
            &config,
            r#"{"provider":{"ollama":{"models":{"qwen3-coder:30b":{"limit":{"context":131072}}}}}}"#,
        )
        .unwrap();
        let mut models = OpencodeModels::default();
        let s = opencode_snapshot_at(&db, cwd, None, Some(&missing_cache), Some(&config), &mut models).unwrap();
        assert_eq!(s.model, "ollama/qwen3-coder:30b", "modello dal messaggio legacy se session_v2 non lo ha");
        assert_eq!((s.input, s.output, s.cache_read, s.cache_write), (600, 35, 2100, 50));
        assert_eq!(s.context_tokens, 100 + 20 + 5 + 2000 + 50);
        assert_eq!(s.base_tokens, 500 + 10 + 100);
        assert_eq!(s.context_window, Some(131_072));
        assert_eq!(session_total(Agent::OpenCode, &s), 635);
        let _ = std::fs::remove_dir_all(root);
    }

    #[cfg(feature = "sqlite")]
    #[test]
    fn opencode_snapshot_hint_selects_session() {
        let (root, db) = opencode_db("hint");
        let conn = rusqlite::Connection::open(&db).unwrap();
        let cwd = "C:/work/app";
        let a_model = serde_json::json!({"id": "opus", "providerID": "claude-agent"}).to_string();
        let b_model = serde_json::json!({"id": "deepseek-flash", "providerID": "deepseek"}).to_string();
        insert_session(&conn, "a", cwd, 1000, 1.25, 100, 10, 0, 0, 0, Some(&a_model));
        insert_session(&conn, "b", cwd, 2000, 2.5, 200, 20, 0, 0, 0, Some(&b_model));
        insert_msg(&conn, "ma", "a", "assistant", 1, 1000, &assistant_json(10, 2, 0, 500, 0, Some(("claude-agent", "opus"))));
        insert_msg(&conn, "mb", "b", "assistant", 1, 2000, &assistant_json(20, 4, 0, 300, 0, Some(("deepseek", "deepseek-flash"))));
        drop(conn);
        let mut models = OpencodeModels::default();
        let missing = root.join("manca.json");
        let a = opencode_snapshot_at(&db, cwd, Some("a"), Some(&missing), Some(&missing), &mut models).unwrap();
        assert_eq!((a.model.as_str(), a.context_tokens, a.cost_usd), ("claude-agent/opus", 512, Some(1.25)));
        assert_eq!(a.context_window, Some(1_000_000), "tabella dei modelli noti");
        assert!(opencode_snapshot_at(&db, cwd, Some("missing"), Some(&missing), Some(&missing), &mut models).is_none());
        let b = opencode_snapshot_at(&db, cwd, None, Some(&missing), Some(&missing), &mut models).unwrap();
        assert_eq!((b.model.as_str(), b.context_tokens, b.cost_usd), ("deepseek/deepseek-flash", 324, Some(2.5)));
        assert_eq!(b.context_window, Some(1_048_576), "tabella dei modelli noti senza cataloghi");
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn opencode_window_catalog_config_and_known_models() {
        let root = std::env::temp_dir().join(format!("spritzer-usage-opencode-models-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let cache = root.join("cache.json");
        let config = root.join("config.json");
        std::fs::write(
            &cache,
            r#"{"deepseek":{"models":{"deepseek-flash":{"limit":{"context":1048576}}}}}"#,
        )
        .unwrap();
        std::fs::write(
            &config,
            r#"{"models":[{"provider":"ollama","model":"qwen3-coder:30b","limit":{"context":999}}]}"#,
        )
        .unwrap();
        let mut m = OpencodeModels::default();
        assert_eq!(m.window_with(Some(&cache), Some(&config), "deepseek", "deepseek-flash"), Some(1_048_576));
        assert_eq!(m.window_with(Some(&cache), Some(&config), "ollama", "qwen3-coder:30b"), Some(999));
        assert_eq!(m.window_with(Some(&cache), Some(&config), "x", "sconosciuto"), None);
        assert_eq!(m.window_with(None, None, "anthropic", "claude-opus-5-5"), Some(1_000_000));
        assert_eq!(m.window_with(None, None, "anthropic", "claude-haiku-4-5"), Some(200_000));
        assert_eq!(m.window_with(None, None, "opencode-go", "deepseek-v4.1-flash"), Some(1_048_576));
        assert_eq!(m.window_with(None, None, "opencode", "deepseek-v4.1-flash-free"), Some(200_000));
        // La cache vince sulla configurazione.
        std::fs::write(&config, r#"{"deepseek":{"models":{"deepseek-flash":{"limit":{"context":42}}}}}"#).unwrap();
        assert_eq!(m.window_with(Some(&cache), Some(&config), "deepseek", "deepseek-flash"), Some(1_048_576));
        let s = Snapshot {
            model: "x/sconosciuto".into(),
            input: 1000,
            output: 234,
            context_tokens: 1234,
            context_window: None,
            cost_usd: Some(0.0),
            ..Default::default()
        };
        let ms = meters(Agent::OpenCode, &s, 0);
        assert_eq!(ms.len(), 1);
        assert!(!ms[0].bar, "senza finestra niente barra né percentuale");
        assert_eq!(ms[0].text, "1,2k tok");
        assert!(!ms[0].text.contains('%'));
        let lines = popup_lines(Agent::OpenCode, Some(&s), "", 0);
        assert!(lines.contains(&Line::Header("Contesto 1,2k tok".into())));
        assert!(lines.iter().any(|l| matches!(l, Line::Seg { seg, pct: None } if seg.label == "Usato" && seg.tokens == 1234)));
        assert!(!lines.iter().any(|l| matches!(l, Line::CtxBar(_))));
        let _ = std::fs::remove_dir_all(root);
    }
}
