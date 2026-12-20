//! Pannello consumo completo (Claude Code, Codex, opencode, GitHub Copilot), indipendente dal
//! pane con il focus.
//!
//! Si apre con `Ctrl+B u` o con il pulsante `◔` nella barra delle tab; Esc o un click fuori lo
//! chiudono, rotella e frecce lo scorrono. Mostra:
//! - **Claude Code**: limiti 5 h / settimanali reali dal bridge statusLine (`src/boundary/cli/statusline.rs`)
//!   se c'è un JSON con `rate_limits` non scaduto; altrimenti il blocco di 5 h in corso stimato
//!   dai transcript (stile ccusage: il blocco parte dall'ora piena del primo messaggio e dura
//!   5 h) confrontato con una soglia indicativa del piano. Costi oggi / ultimi 7 giorni / mese
//!   dai `message.usage` di tutti i transcript (`~/.claude/projects/**/*.jsonl`, compresi i
//!   `subagents`) con il listino di [`usage::claude_price`]; ripartizione per modello; sessioni
//!   attive (transcript con risposte negli ultimi 15 minuti).
//! - **Codex**: rollout `~/.codex/sessions/YYYY/MM/DD/rollout-*.jsonl`: limiti dall'evento
//!   `token_count` più recente (`rate_limits.primary/secondary`), token per giorno dalle
//!   differenze di `total_token_usage` (gli eventi ripetuti valgono zero), costo stimato con
//!   [`codex_price`].
//! - **opencode**: `opencode.db` locale (SQLite): messaggi `assistant` con `tokens` e `cost`
//!   per giorno/modello (costo effettivo registrato da opencode, niente stima), sessioni attive
//!   dalla tabella `session` (aggiornate negli ultimi 15 minuti).
//! - **GitHub Copilot CLI**: `%COPILOT_HOME%\session-state\<id>\events.jsonl`. I token arrivano
//!   dagli eventi persistiti `session.usage_record` (per chiamata) o, se assenti, da
//!   `session.shutdown` → `data.modelMetrics` (cumulativi per sessione: si contano le
//!   differenze); il costo è stimato a prezzi API con [`copilot_price`] perché Copilot
//!   addebita AI credit / richieste premium, non dollari per token.
//!
//! Lettura in un thread di background solo mentre il pannello è aperto, ogni [`POLL`]:
//! incrementale per file (offset di [`usage::Tail`]), i file non modificati dall'inizio del
//! periodo non vengono aperti. Si tengono solo aggregati per (giorno locale, modello), gli hash
//! degli id dei messaggi (deduplica fra transcript ripresi/forkati) e gli eventi delle ultime
//! 24 h per il blocco di 5 h: niente transcript in memoria. Al cambio di giorno si riparte da
//! zero (il periodo si sposta). Quando i dati sono pronti il thread sveglia la UI (`Wake::Usage`).

use crate::entity::config::Config;
use crate::entity::layout::Rect;
use crate::boundary::platform::gfx::{Draw, hex};
use crate::boundary::cli::statusline::{Spend, StatusLine};
use crate::entity::theme::Theme;
use {super::widgets, crate::entity::style};
use crate::boundary::system::usage::{self, Limit, MsgUsage, Tail, fmt_reset, fmt_tokens, fmt_usd};
use serde_json::Value;
use std::cell::Cell;
use std::collections::hash_map::DefaultHasher;
use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use crate::control::input::{Wake, Waker};

/// Intervallo fra due letture mentre il pannello è aperto.
const POLL: Duration = Duration::from_secs(5);
/// Una sessione è "attiva" se ha risposto negli ultimi 15 minuti.
const ACTIVE_SECS: i64 = 15 * 60;
const BLOCK_SECS: i64 = 5 * 3600;
const DAY: i64 = 86_400;

// ---------- date locali ----------

pub use crate::boundary::platform::os::local_offset;

/// Giorno locale (giorni dal 1970-01-01) di un istante Unix.
pub fn local_day(ts: i64, tz: i64) -> i64 {
    (ts + tz).div_euclid(DAY)
}

/// (anno, mese, giorno) → giorni dal 1970-01-01 (algoritmo "days from civil").
pub fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// Giorni dal 1970-01-01 → (anno, mese, giorno).
pub fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + (m <= 2) as i64, m, d)
}

/// Primo giorno del mese del giorno dato.
pub fn month_start(day: i64) -> i64 {
    let (y, m, _) = civil_from_days(day);
    days_from_civil(y, m, 1)
}

/// Primo giorno da leggere: il più vecchio fra inizio mese e "oggi − 6" (ultimi 7 giorni).
pub fn range_start(today: i64) -> i64 {
    month_start(today).min(today - 6)
}

// ---------- prezzi Codex ----------

/// Prezzi OpenAI in USD per milione di token: (input, input in cache, output).
/// Listino API OpenAI verificato su platform.openai.com/docs/pricing (dic 2026):
/// gpt-5.3-codex e gpt-5.2: 1,75 / 0,175 / 14; gpt-5.1: 1,25 / 0,125 / 10;
/// gpt-5.4-mini: 0,75 / 0,075 / 4,5; gpt-5.4-nano: 0,20 / 0,02 / 1,25.
/// Modelli sconosciuti: nessuna stima (`None`). I token di ragionamento sono già compresi in `output_tokens`.
pub fn codex_price(model: &str) -> Option<(f64, f64, f64)> {
    let m = model.to_ascii_lowercase();
    Some(if m.contains("nano") {
        (0.20, 0.02, 1.25)
    } else if m.contains("mini") && !m.contains("codex") {
        (0.75, 0.075, 4.5)
    } else if m.contains("codex") || m.contains("gpt-5.2") {
        (1.75, 0.175, 14.0)
    } else if m.contains("gpt-5") {
        (1.25, 0.125, 10.0)
    } else {
        return None;
    })
}

/// Prezzi API (USD per milione di token) dei modelli usati da GitHub Copilot:
/// (input, output, cache read, cache write). Riusa i listini Claude e OpenAI del pannello;
/// `None` per i modelli senza prezzo noto. I nomi con il punto (`claude-sonnet-4.5`) si
/// normalizzano in trattini per i listini esistenti.
pub fn copilot_price(model: &str) -> Option<(f64, f64, f64, f64)> {
    let m = model.to_ascii_lowercase();
    if m.contains("claude") {
        let p = usage::claude_price(&m.replace('.', "-"))?;
        return Some((p.input, p.output, p.cache_read, p.input * 1.25));
    }
    if m.contains("gpt-4.1-nano") {
        return Some((0.10, 0.40, 0.025, 0.10));
    }
    if m.contains("gpt-4.1-mini") {
        return Some((0.40, 1.60, 0.10, 0.40));
    }
    if m.contains("gpt-4.1") {
        return Some((2.00, 8.00, 0.50, 2.00));
    }
    if m.contains("gpt-4o-mini") {
        return Some((0.15, 0.60, 0.075, 0.15));
    }
    if m.contains("gpt-4o") {
        return Some((2.50, 10.00, 1.25, 2.50));
    }
    codex_price(&m).map(|(input, cached, output)| (input, output, cached, input))
}

// ---------- aggregati ----------

/// Token e costo sommati (un giorno × modello, o un periodo).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Bucket {
    /// Input non in cache.
    pub input: u64,
    pub output: u64,
    pub cache_read: u64,
    pub cache_write: u64,
    /// Costo a prezzi API dei token con prezzo noto.
    pub cost: f64,
    /// Token di modelli senza prezzo noto (esclusi da `cost`).
    pub unpriced: u64,
}

impl Bucket {
    pub fn total(&self) -> u64 {
        self.input + self.output + self.cache_read + self.cache_write
    }

    fn add(&mut self, o: &Bucket) {
        self.input += o.input;
        self.output += o.output;
        self.cache_read += o.cache_read;
        self.cache_write += o.cache_write;
        self.cost += o.cost;
        self.unpriced += o.unpriced;
    }

    fn from_claude(model: &str, u: &MsgUsage) -> Self {
        let mut b = Bucket { input: u.input, output: u.output, cache_read: u.cache_read, cache_write: u.cache_5m + u.cache_1h, ..Default::default() };
        match usage::claude_price(model) {
            Some(p) => b.cost = u.cost(&p),
            None => b.unpriced = b.total(),
        }
        b
    }

    fn from_codex(model: &str, input: u64, cached: u64, output: u64) -> Self {
        let mut b = Bucket { input, output, cache_read: cached, ..Default::default() };
        match codex_price(model) {
            Some((pi, pc, po)) => b.cost = (input as f64 * pi + cached as f64 * pc + output as f64 * po) / 1e6,
            None => b.unpriced = b.total(),
        }
        b
    }

    /// `input_total` include già cache read e write (come in `inputTokens` di Copilot):
    /// si separa la parte non in cache per applicare i tre prezzi.
    fn from_copilot(model: &str, input_total: u64, cache_read: u64, cache_write: u64, output: u64) -> Self {
        let input = input_total.saturating_sub(cache_read).saturating_sub(cache_write);
        let mut b = Bucket { input, output, cache_read, cache_write, ..Default::default() };
        match copilot_price(model) {
            Some((pi, po, pr, pw)) => {
                b.cost = (input as f64 * pi
                    + output as f64 * po
                    + cache_read as f64 * pr
                    + cache_write as f64 * pw)
                    / 1e6;
            }
            None => b.unpriced = b.total(),
        }
        b
    }
}

type Buckets = HashMap<(i64, String), Bucket>;

/// Riassunto per periodo e per modello (mese corrente, costo decrescente).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Periods {
    pub today: Bucket,
    pub week: Bucket,
    pub month: Bucket,
    pub models: Vec<(String, Bucket)>,
}

pub fn summarize(buckets: &Buckets, today: i64) -> Periods {
    let mut p = Periods::default();
    let ms = month_start(today);
    let mut models: HashMap<&str, Bucket> = HashMap::new();
    for ((day, model), b) in buckets {
        if *day == today {
            p.today.add(b);
        }
        if *day > today - 7 && *day <= today {
            p.week.add(b);
        }
        if *day >= ms && *day <= today {
            p.month.add(b);
            models.entry(model).or_default().add(b);
        }
    }
    p.models = models.into_iter().map(|(m, b)| (m.to_string(), b)).collect();
    p.models.sort_by(|a, b| b.1.cost.total_cmp(&a.1.cost).then(b.1.total().cmp(&a.1.total())));
    p
}

/// Sessione mostrata fra quelle attive.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Session {
    /// Cartella di lavoro (ultimo componente) o id della sessione.
    pub name: String,
    pub model: String,
    pub tokens: u64,
    pub cost: f64,
    /// Ultima risposta (Unix).
    pub last: i64,
}

#[derive(Clone, Debug, Default)]
struct SessionAcc {
    cwd: String,
    model: String,
    tokens: u64,
    cost: f64,
    last: i64,
}

fn short_name(cwd: &str, fallback: &str) -> String {
    let c = cwd.trim_end_matches(['\\', '/']);
    let n = c.rsplit(['\\', '/']).next().unwrap_or_default();
    if n.is_empty() { fallback.chars().take(8).collect() } else { n.to_string() }
}

fn active_sessions<'a>(it: impl Iterator<Item = (&'a String, &'a SessionAcc, f64, u64)>, now: i64) -> Vec<Session> {
    let mut v: Vec<Session> = it
        .filter(|(_, s, ..)| now - s.last <= ACTIVE_SECS)
        .map(|(id, s, extra_cost, extra_tok)| Session { name: short_name(&s.cwd, id), model: s.model.clone(), tokens: s.tokens + extra_tok, cost: s.cost + extra_cost, last: s.last })
        .collect();
    v.sort_by_key(|s| std::cmp::Reverse(s.last));
    v
}

// ---------- Claude Code ----------

/// Blocco di 5 h in corso (stima dai transcript).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Block {
    pub start: i64,
    pub end: i64,
    pub tokens: u64,
    pub cost: f64,
}

/// Blocco attivo a `now` (stile ccusage): parte dall'ora piena del primo messaggio dopo la
/// fine del blocco precedente (o dopo 5 h di pausa) e dura 5 h. `events` = (istante, token, costo).
pub fn current_block(events: &mut [(i64, u64, f64)], now: i64) -> Option<Block> {
    events.sort_by_key(|e| e.0);
    let mut cur: Option<Block> = None;
    let mut last = i64::MIN;
    for &(ts, tok, cost) in events.iter() {
        let new_block = match &cur {
            None => true,
            Some(b) => ts >= b.end || ts - last >= BLOCK_SECS,
        };
        if new_block {
            let start = ts - ts.rem_euclid(3600);
            cur = Some(Block { start, end: start + BLOCK_SECS, tokens: 0, cost: 0.0 });
        }
        let b = cur.as_mut()?;
        b.tokens += tok;
        b.cost += cost;
        last = ts;
    }
    cur.filter(|b| now >= b.start && now < b.end)
}

/// Soglie indicative per blocco di 5 h, in USD a prezzi API. Valori della comunità
/// (Claude-Code-Usage-Monitor), NON pubblicati da Anthropic: servono solo come ordine di
/// grandezza quando la statusLine non è collegata.
pub fn claude_block_budget(plan: &str) -> Option<f64> {
    match plan {
        "pro" => Some(18.0),
        "max5" => Some(35.0),
        "max20" => Some(140.0),
        _ => None,
    }
}

/// Limiti reali dell'account dal bridge statusLine.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Bridge {
    /// Istante (Unix) del JSON.
    pub at: i64,
    pub five_hour: Option<Limit>,
    pub seven_day: Option<Limit>,
    pub spend: Option<Spend>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ClaudeReport {
    pub bridge: Option<Bridge>,
    pub block: Option<Block>,
    pub periods: Periods,
    pub sessions: Vec<Session>,
}

/// Ultima risposta vista in un transcript: Claude Code scrive una riga per blocco di
/// contenuto con lo stesso `message.id`, l'ultima ha l'`output_tokens` definitivo. Si conta
/// quando arriva un id diverso (o, in lettura, come "in sospeso").
struct Pending {
    key: u64,
    ts: i64,
    model: String,
    session: String,
    usage: MsgUsage,
}

/// Aggregatore dei transcript di Claude Code.
#[derive(Default)]
pub struct ClaudeAgg {
    /// Fuso locale (s) e primo giorno del periodo: i messaggi precedenti si ignorano.
    pub tz: i64,
    pub start_day: i64,
    /// Gli eventi più vecchi di così non servono al blocco di 5 h.
    pub recent_cutoff: i64,
    buckets: Buckets,
    seen: HashSet<u64>,
    pending: HashMap<PathBuf, Pending>,
    recent: Vec<(i64, u64, f64)>,
    sessions: HashMap<String, SessionAcc>,
}

fn hash_key(parts: &[&str]) -> u64 {
    let mut h = DefaultHasher::new();
    parts.hash(&mut h);
    h.finish()
}

/// Id della sessione di un transcript: nome del file, o della cartella della sessione per
/// i subagent (`<sessione>\subagents\agent-*.jsonl`).
fn session_of(file: &Path) -> String {
    let parent = file.parent();
    if parent.and_then(|p| p.file_name()).is_some_and(|n| n == "subagents")
        && let Some(n) = parent.and_then(Path::parent).and_then(|p| p.file_name())
    {
        return n.to_string_lossy().into_owned();
    }
    file.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

impl ClaudeAgg {
    pub fn feed(&mut self, file: &Path, line: &str) {
        // Filtro economico prima del parse: solo righe con usage.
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
        if model.is_empty() || model.starts_with('<') {
            return; // "<synthetic>": nessun consumo.
        }
        let Some(ts) = v["timestamp"].as_str().and_then(usage::parse_rfc3339) else { return };
        let id = msg["id"].as_str().unwrap_or_default();
        let req = v["requestId"].as_str().unwrap_or_default();
        let key = if id.is_empty() && req.is_empty() { hash_key(&[v["uuid"].as_str().unwrap_or(line)]) } else { hash_key(&[id, req]) };
        let usage = MsgUsage::from_json(&msg["usage"]);
        let session = session_of(file);
        let s = self.sessions.entry(session.clone()).or_default();
        if let Some(c) = v["cwd"].as_str().filter(|c| !c.is_empty())
            && (v["isSidechain"].as_bool() != Some(true) || s.cwd.is_empty())
        {
            s.cwd = c.to_string();
        }
        if v["isSidechain"].as_bool() != Some(true) || s.model.is_empty() {
            s.model = model.to_string();
        }
        s.last = s.last.max(ts);
        match self.pending.get_mut(file) {
            Some(p) if p.key == key => p.usage = usage,
            _ => {
                let p = Pending { key, ts, model: model.to_string(), session, usage };
                if let Some(old) = self.pending.insert(file.to_path_buf(), p) {
                    self.commit(old);
                }
            }
        }
    }

    fn commit(&mut self, p: Pending) {
        let day = local_day(p.ts, self.tz);
        if day < self.start_day || !self.seen.insert(p.key) {
            return;
        }
        let b = Bucket::from_claude(&p.model, &p.usage);
        if p.ts >= self.recent_cutoff {
            self.recent.push((p.ts, b.total(), b.cost));
        }
        if let Some(s) = self.sessions.get_mut(&p.session) {
            s.tokens += b.total();
            s.cost += b.cost;
        }
        self.buckets.entry((day, p.model)).or_default().add(&b);
    }

    /// Toglie gli eventi che non servono più al blocco di 5 h e le sessioni ferme da giorni.
    pub fn prune(&mut self, now: i64) {
        self.recent_cutoff = now - DAY;
        let cut = self.recent_cutoff;
        self.recent.retain(|e| e.0 >= cut);
        self.sessions.retain(|_, s| s.last >= now - 2 * DAY);
    }

    pub fn report(&self, now: i64) -> ClaudeReport {
        let mut buckets = self.buckets.clone();
        let mut recent = self.recent.clone();
        let mut extra: HashMap<&str, (f64, u64)> = HashMap::new();
        let mut keys = HashSet::new();
        for p in self.pending.values() {
            let day = local_day(p.ts, self.tz);
            if day < self.start_day || self.seen.contains(&p.key) || !keys.insert(p.key) {
                continue;
            }
            let b = Bucket::from_claude(&p.model, &p.usage);
            if p.ts >= self.recent_cutoff {
                recent.push((p.ts, b.total(), b.cost));
            }
            let e = extra.entry(&p.session).or_default();
            e.0 += b.cost;
            e.1 += b.total();
            buckets.entry((day, p.model.clone())).or_default().add(&b);
        }
        let sessions = active_sessions(
            self.sessions.iter().map(|(id, s)| {
                let (c, t) = extra.get(id.as_str()).copied().unwrap_or_default();
                (id, s, c, t)
            }),
            now,
        );
        ClaudeReport { bridge: None, block: current_block(&mut recent, now), periods: summarize(&buckets, local_day(now, self.tz)), sessions }
    }
}

// ---------- Codex ----------

#[derive(Default)]
struct CodexFile {
    /// Ultimo `total_token_usage`: (input, cached, output).
    total: (u64, u64, u64),
    model: String,
    session: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct CodexReport {
    /// Limiti dall'evento più recente: (istante, 5 h / primario, settimanale / secondario).
    pub limits: Option<(i64, Option<Limit>, Option<Limit>)>,
    pub periods: Periods,
    pub sessions: Vec<Session>,
}

/// Consumo per periodo e sessioni attive di un agente senza limiti di piano locali
/// (opencode, GitHub Copilot).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ActivityReport {
    pub periods: Periods,
    pub sessions: Vec<Session>,
}

/// Aggregatore dei rollout di Codex.
#[derive(Default)]
pub struct CodexAgg {
    pub tz: i64,
    pub start_day: i64,
    buckets: Buckets,
    files: HashMap<PathBuf, CodexFile>,
    sessions: HashMap<String, SessionAcc>,
    limits: Option<(i64, Option<Limit>, Option<Limit>)>,
}

impl CodexAgg {
    pub fn feed(&mut self, file: &Path, line: &str) {
        // I rollout contengono anche output dei tool e messaggi lunghi: si analizzano solo
        // le righe che possono servire.
        if !line.contains("token_count") && !line.contains("session_meta") && !line.contains("turn_context") {
            return;
        }
        let Ok(v) = serde_json::from_str::<Value>(line) else { return };
        let p = if v["payload"].is_object() { &v["payload"] } else { &v };
        let outer = v["type"].as_str().unwrap_or_default();
        let inner = p["type"].as_str().unwrap_or_default();
        let f = self.files.entry(file.to_path_buf()).or_insert_with(|| CodexFile {
            session: file.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
            ..Default::default()
        });
        if outer == "session_meta" {
            if let Some(id) = p["id"].as_str() {
                f.session = id.to_string();
            }
            if let Some(c) = p["cwd"].as_str() {
                self.sessions.entry(f.session.clone()).or_default().cwd = c.to_string();
            }
            return;
        }
        if outer == "turn_context" {
            if let Some(m) = p["model"].as_str() {
                f.model = m.to_string();
            }
            return;
        }
        if inner != "token_count" && outer != "token_count" {
            return;
        }
        let Some(ts) = v["timestamp"].as_str().and_then(usage::parse_rfc3339) else { return };
        let rl = usage::field(p, "rate_limits", "rateLimits");
        if rl.is_object() && self.limits.as_ref().is_none_or(|l| ts >= l.0) {
            let (a, b) = (usage::parse_limit(&rl["primary"], Some(ts)), usage::parse_limit(&rl["secondary"], Some(ts)));
            if a.is_some() || b.is_some() {
                self.limits = Some((ts, a, b));
            }
        }
        let total = usage::field(usage::field(p, "info", "info"), "total_token_usage", "totalTokenUsage");
        if !total.is_object() {
            return;
        }
        let n = |a: &str, b: &str| usage::field(total, a, b).as_u64().unwrap_or(0);
        let now_total = (n("input_tokens", "inputTokens"), n("cached_input_tokens", "cachedInputTokens"), n("output_tokens", "outputTokens"));
        // Totale cumulativo della sessione: conta la differenza; se cala, il contatore è ripartito.
        let prev = if now_total.0 < f.total.0 || now_total.2 < f.total.2 { (0, 0, 0) } else { f.total };
        f.total = now_total;
        let (di, dc, dout) = (now_total.0 - prev.0, now_total.1.saturating_sub(prev.1), now_total.2 - prev.2);
        let day = local_day(ts, self.tz);
        let s = self.sessions.entry(f.session.clone()).or_default();
        s.last = s.last.max(ts);
        s.model = f.model.clone();
        if (di == 0 && dout == 0) || day < self.start_day {
            return;
        }
        let model = if f.model.is_empty() { "codex".to_string() } else { f.model.clone() };
        let b = Bucket::from_codex(&model, di.saturating_sub(dc), dc.min(di), dout);
        s.tokens += b.total();
        s.cost += b.cost;
        self.buckets.entry((day, model)).or_default().add(&b);
    }

    pub fn prune(&mut self, now: i64) {
        self.sessions.retain(|_, s| s.last == 0 || s.last >= now - 2 * DAY);
    }

    pub fn report(&self, now: i64) -> CodexReport {
        CodexReport {
            limits: self.limits.clone(),
            periods: summarize(&self.buckets, local_day(now, self.tz)),
            sessions: active_sessions(self.sessions.iter().map(|(id, s)| (id, s, 0.0, 0)), now),
        }
    }
}

// ---------- opencode ----------

/// Ultimo report opencode; si ricalcola solo se cambiano database/WAL o il giorno iniziale.
#[derive(Default)]
struct OpencodeCache {
    key: Option<(i64, i64, Option<SystemTime>, Option<SystemTime>)>,
    value: Option<ActivityReport>,
}

impl OpencodeCache {
    fn scan(&mut self, db: &Path, tz: i64, start_day: i64, now: i64) -> Option<ActivityReport> {
        let wal = db.with_file_name("opencode.db-wal");
        let key = (tz, start_day, usage::mtime(db), usage::mtime(&wal));
        if self.key.as_ref() != Some(&key) {
            self.key = Some(key);
            self.value = opencode_activity(db, tz, start_day, now);
        }
        let mut r = self.value.clone()?;
        r.sessions.retain(|s| now - s.last <= ACTIVE_SECS);
        Some(r)
    }
}

fn opencode_model_id(id: &str, provider: &str) -> String {
    if id.is_empty() {
        "unknown".to_string()
    } else if provider.is_empty() {
        id.to_string()
    } else {
        format!("{provider}/{id}")
    }
}

/// Nome modello di un messaggio opencode: campi piatti (`modelID`, `providerID`) o oggetto
/// `model: {id, providerID}`.
fn opencode_model(v: &Value) -> String {
    if let Some(id) = v["modelID"].as_str() {
        return opencode_model_id(id, v["providerID"].as_str().unwrap_or_default());
    }
    let m = &v["model"];
    if let Some(id) = m["id"].as_str() {
        return opencode_model_id(id, m["providerID"].as_str().or_else(|| m["providerId"].as_str()).unwrap_or_default());
    }
    "unknown".to_string()
}

/// Nome modello dal JSON salvato in `session.model`.
fn opencode_session_model(s: Option<&str>) -> String {
    let Some(v) = s.and_then(|s| serde_json::from_str::<Value>(s).ok()) else { return String::new() };
    let id = v["id"].as_str().unwrap_or_default();
    if id.is_empty() {
        return String::new();
    }
    opencode_model_id(id, v["providerID"].as_str().or_else(|| v["providerId"].as_str()).unwrap_or_default())
}

#[cfg(feature = "sqlite")]
fn opencode_activity(db: &Path, tz: i64, start_day: i64, now: i64) -> Option<ActivityReport> {
    use rusqlite::{Connection, OpenFlags};
    let conn = Connection::open_with_flags(db, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX).ok()?;
    let _ = conn.busy_timeout(Duration::from_millis(500));
    let since_ms = (start_day * DAY - tz) * 1000;
    // I messaggi possono essere aggiornati sul posto (stesso id): si tiene l'ultimo letto;
    // session_message (formato v2) vince su message a parità di id, come fa opencode.
    let mut by_id: HashMap<String, (i64, String, Bucket)> = HashMap::new();

    let mut load = |sql: &str, from_data: bool| {
        let Ok(mut st) = conn.prepare(sql) else { return };
        let Ok(rows) = st.query_map([since_ms], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?, r.get::<_, String>(2)?))) else {
            return;
        };
        for (id, ms, data) in rows.flatten() {
            let Ok(v) = serde_json::from_str::<Value>(&data) else { continue };
            if !from_data && v["role"].as_str() != Some("assistant") {
                continue;
            }
            let tokens = &v["tokens"];
            if !tokens.is_object() {
                continue;
            }
            let n = |o: &Value, k: &str| o[k].as_u64().unwrap_or(0);
            let input = n(tokens, "input");
            let output = n(tokens, "output").saturating_add(n(tokens, "reasoning"));
            let cache_read = n(&tokens["cache"], "read");
            let cache_write = n(&tokens["cache"], "write");
            let cost = v["cost"].as_f64().unwrap_or(0.0).max(0.0);
            if input + output + cache_read + cache_write == 0 && cost == 0.0 {
                continue;
            }
            let ts = v["time"]["created"].as_i64().unwrap_or(ms);
            let b = Bucket { input, output, cache_read, cache_write, cost, ..Default::default() };
            by_id.insert(id, (ts / 1000, opencode_model(&v), b));
        }
    };
    load("SELECT id, time_created, data FROM message WHERE time_created >= ?1", false);
    load("SELECT id, time_created, data FROM session_message WHERE time_created >= ?1 AND type IN ('assistant','compaction')", true);

    let mut buckets: Buckets = HashMap::new();
    for (ts, model, b) in by_id.values() {
        let day = local_day(*ts, tz);
        if day < start_day {
            continue;
        }
        buckets.entry((day, model.clone())).or_default().add(b);
    }

    let since_active = (now - ACTIVE_SECS) * 1000;
    let mut sessions = Vec::new();
    if let Ok(mut st) = conn.prepare(
        "SELECT id, directory, time_updated, cost, tokens_input, tokens_output, tokens_reasoning, tokens_cache_read, tokens_cache_write, model FROM session WHERE parent_id IS NULL AND time_archived IS NULL AND time_updated >= ?1 ORDER BY time_updated DESC LIMIT 50",
    ) && let Ok(rows) = st.query_map([since_active], |r| {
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
    }) {
        for (id, dir, updated, cost, input, output, reasoning, cache_read, cache_write, model) in rows.flatten() {
            let tokens = (input.max(0) + output.max(0) + reasoning.max(0) + cache_read.max(0) + cache_write.max(0)) as u64;
            sessions.push(Session {
                name: short_name(&dir, &id),
                model: opencode_session_model(model.as_deref()),
                tokens,
                cost,
                last: updated / 1000,
            });
        }
    }
    Some(ActivityReport { periods: summarize(&buckets, local_day(now, tz)), sessions })
}

#[cfg(not(feature = "sqlite"))]
fn opencode_activity(_db: &Path, _tz: i64, _start_day: i64, _now: i64) -> Option<ActivityReport> {
    None
}

// ---------- GitHub Copilot CLI ----------

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct RawUsage {
    /// Input totale, cache read/write compresi.
    input: u64,
    output: u64,
    cache_read: u64,
    cache_write: u64,
}

impl RawUsage {
    fn from_json(u: &Value) -> Self {
        let n = |a: &str, b: &str| u[a].as_u64().or_else(|| u[b].as_u64()).unwrap_or(0);
        Self {
            input: n("inputTokens", "input_tokens"),
            output: n("outputTokens", "output_tokens"),
            cache_read: n("cacheReadTokens", "cache_read_tokens"),
            cache_write: n("cacheWriteTokens", "cache_write_tokens"),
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

    fn used(&self) -> u64 {
        self.input + self.output
    }
}

#[derive(Default)]
struct CopilotFile {
    session: String,
    /// Il file ha eventi `session.usage_record` (per chiamata): si ignorano i `session.shutdown`.
    native: bool,
    baselines: HashMap<String, RawUsage>,
    model: String,
}

/// Aggregatore degli eventi di stato di GitHub Copilot CLI (`events.jsonl`).
#[derive(Default)]
struct CopilotAgg {
    tz: i64,
    start_day: i64,
    buckets: Buckets,
    files: HashMap<PathBuf, CopilotFile>,
    sessions: HashMap<String, SessionAcc>,
    /// Id degli eventi `session.usage_record` già contati (uniq per file/sessione).
    seen: HashSet<u64>,
}

fn json_cwd(v: &Value) -> Option<&str> {
    match v {
        Value::Object(m) => {
            for (k, val) in m {
                if (k.eq_ignore_ascii_case("cwd") || k.eq_ignore_ascii_case("gitroot"))
                    && let Some(s) = val.as_str().map(str::trim).filter(|s| !s.is_empty())
                {
                    return Some(s);
                }
            }
            m.values().find_map(json_cwd)
        }
        Value::Array(a) => a.iter().find_map(json_cwd),
        _ => None,
    }
}

impl CopilotAgg {
    fn feed(&mut self, file: &Path, line: &str) {
        if !line.contains("session.shutdown")
            && !line.contains("session.usage_record")
            && !line.contains("session.start")
            && !line.contains("session.resume")
            && !line.contains("session.context_changed")
            && !line.contains("session.model_change")
        {
            return;
        }
        let Ok(v) = serde_json::from_str::<Value>(line) else { return };
        let ty = v["type"].as_str().unwrap_or_default();
        let data = &v["data"];
        let ts = v["timestamp"].as_str().and_then(usage::parse_rfc3339);
        let fallback_sid = file.parent().and_then(|p| p.file_name()).and_then(|n| n.to_str()).unwrap_or_default().to_string();
        let sid = self
            .files
            .entry(file.to_path_buf())
            .or_insert_with(|| CopilotFile { session: fallback_sid, ..Default::default() })
            .session
            .clone();

        match ty {
            "session.start" | "session.resume" | "session.context_changed" => {
                if let Some(cwd) = json_cwd(data) {
                    self.sessions.entry(sid.clone()).or_default().cwd = cwd.to_string();
                }
                if let Some(t) = ts {
                    let s = self.sessions.entry(sid).or_default();
                    s.last = s.last.max(t);
                }
            }
            "session.model_change" => {
                if let Some(m) = data["newModel"].as_str().or_else(|| data["model"].as_str()) {
                    if let Some(f) = self.files.get_mut(file) {
                        f.model = m.to_string();
                    }
                    let s = self.sessions.entry(sid).or_default();
                    s.model = m.to_string();
                    if let Some(t) = ts {
                        s.last = s.last.max(t);
                    }
                }
            }
            "session.usage_record" => {
                if let Some(f) = self.files.get_mut(file) {
                    f.native = true;
                }
                let Some(t) = ts else { return };
                let usage = &data["usage"];
                if !usage.is_object() {
                    return;
                }
                if let Some(id) = v["id"].as_str().filter(|s| !s.is_empty())
                    && !self.seen.insert(hash_key(&[id]))
                {
                    return;
                }
                let fallback_model = self.files.get(file).map(|f| f.model.clone()).unwrap_or_default();
                let model = usage["model"]
                    .as_str()
                    .or_else(|| data["model"].as_str())
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
                    .unwrap_or_else(|| if fallback_model.is_empty() { "unknown".into() } else { fallback_model });
                if let Some(f) = self.files.get_mut(file) {
                    f.model = model.clone();
                }
                let s = self.sessions.entry(sid).or_default();
                s.last = s.last.max(t);
                s.model = model.clone();
                let day = local_day(t, self.tz);
                if day < self.start_day {
                    return;
                }
                let u = RawUsage::from_json(usage);
                if u.used() == 0 {
                    return;
                }
                let b = Bucket::from_copilot(&model, u.input, u.cache_read, u.cache_write, u.output);
                s.tokens += b.total();
                s.cost += b.cost;
                self.buckets.entry((day, model)).or_default().add(&b);
            }
            "session.shutdown" => {
                if self.files.get(file).is_some_and(|f| f.native) {
                    return;
                }
                let Some(t) = ts else { return };
                let Some(mm) = data["modelMetrics"].as_object() else { return };
                let day = local_day(t, self.tz);
                let mut deltas: Vec<(String, RawUsage)> = Vec::new();
                for (model, metrics) in mm {
                    let usage = &metrics["usage"];
                    if !usage.is_object() {
                        continue;
                    }
                    let cur = RawUsage::from_json(usage);
                    let prev = self.files.get(file).and_then(|f| f.baselines.get(model)).copied().unwrap_or_default();
                    let delta = cur.delta(&prev);
                    deltas.push((model.clone(), cur.high(&prev)));
                    if day < self.start_day || delta.used() == 0 {
                        continue;
                    }
                    let b = Bucket::from_copilot(model, delta.input, delta.cache_read, delta.cache_write, delta.output);
                    if b.total() > 0 {
                        if let Some(f) = self.files.get_mut(file) {
                            f.model = model.clone();
                        }
                        let s = self.sessions.entry(sid.clone()).or_default();
                        s.last = s.last.max(t);
                        s.model = model.clone();
                        s.tokens += b.total();
                        s.cost += b.cost;
                        self.buckets.entry((day, model.clone())).or_default().add(&b);
                    }
                }
                if let Some(f) = self.files.get_mut(file) {
                    for (model, total) in deltas {
                        f.baselines.insert(model, total);
                    }
                }
                let s = self.sessions.entry(sid).or_default();
                s.last = s.last.max(t);
            }
            _ => {}
        }
    }

    fn prune(&mut self, now: i64) {
        self.sessions.retain(|_, s| s.last == 0 || s.last >= now - 2 * DAY);
    }

    fn report(&self, now: i64) -> ActivityReport {
        ActivityReport {
            periods: summarize(&self.buckets, local_day(now, self.tz)),
            sessions: active_sessions(self.sessions.iter().map(|(id, s)| (id, s, 0.0, 0)), now),
        }
    }
}

// ---------- lettura dei file ----------

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Report {
    pub claude: Option<ClaudeReport>,
    pub codex: Option<CodexReport>,
    pub opencode: Option<ActivityReport>,
    pub copilot: Option<ActivityReport>,
    /// Fuso locale usato (s), per gli orari di reset.
    pub tz: i64,
}

fn secs(t: SystemTime) -> i64 {
    t.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

fn is_jsonl(p: &Path) -> bool {
    p.extension().is_some_and(|x| x == "jsonl")
}

fn read_dir(p: &Path) -> impl Iterator<Item = PathBuf> {
    std::fs::read_dir(p).into_iter().flatten().flatten().map(|e| e.path())
}

/// Transcript di Claude Code: `projects\<progetto>\*.jsonl` e `...\<sessione>\subagents\*.jsonl`.
fn claude_files(root: &Path) -> Vec<PathBuf> {
    let mut v = Vec::new();
    for proj in read_dir(root).filter(|p| p.is_dir()) {
        for p in read_dir(&proj) {
            if is_jsonl(&p) {
                v.push(p);
            } else if p.is_dir() {
                v.extend(read_dir(&p.join("subagents")).filter(|p| is_jsonl(p)));
            }
        }
    }
    v
}

/// Rollout di Codex nelle cartelle `YYYY\MM\DD` dal giorno `from_day` in poi.
fn codex_files(root: &Path, from_day: i64) -> Vec<PathBuf> {
    let num = |p: &Path| p.file_name().and_then(|n| n.to_str()).and_then(|n| n.parse::<i64>().ok());
    let mut v = Vec::new();
    for y in read_dir(root) {
        let Some(yn) = num(&y) else { continue };
        for m in read_dir(&y) {
            let Some(mn) = num(&m) else { continue };
            for d in read_dir(&m) {
                let Some(dn) = num(&d) else { continue };
                if days_from_civil(yn, mn, dn) < from_day {
                    continue;
                }
                v.extend(read_dir(&d).filter(|p| is_jsonl(p) && p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with("rollout-"))));
            }
        }
    }
    v
}

/// File di stato delle sessioni GitHub Copilot CLI (`session-state\<id>\events.jsonl`).
fn copilot_files(root: &Path) -> Vec<PathBuf> {
    read_dir(root)
        .filter(|p| p.is_dir())
        .map(|d| d.join("events.jsonl"))
        .filter(|p| p.is_file())
        .collect()
}

/// Stato del thread di lettura: sopravvive alla chiusura del pannello (riapertura economica).
#[derive(Default)]
struct Scanner {
    day: Option<i64>,
    claude: ClaudeAgg,
    claude_tails: HashMap<PathBuf, Tail>,
    codex: CodexAgg,
    codex_tails: HashMap<PathBuf, Tail>,
    opencode: OpencodeCache,
    copilot: CopilotAgg,
    copilot_tails: HashMap<PathBuf, Tail>,
    /// JSON statusLine già letti: percorso → (mtime, dati).
    cc_cache: HashMap<PathBuf, (SystemTime, StatusLine)>,
}

/// Legge le righe nuove di ogni file modificato dall'inizio del periodo. Restituisce false
/// se un file è stato troncato (gli aggregati vanno ricostruiti).
fn feed_files(files: Vec<PathBuf>, since: i64, tails: &mut HashMap<PathBuf, Tail>, mut feed: impl FnMut(&Path, &str)) -> bool {
    for p in files {
        if usage::mtime(&p).is_none_or(|t| secs(t) < since) {
            continue;
        }
        let tail = tails.entry(p.clone()).or_insert_with(|| Tail::new(p.clone()));
        if tail.read_new(|l| feed(&p, l)).is_none() {
            return false;
        }
    }
    true
}

impl Scanner {
    fn scan(&mut self, now: i64) -> Report {
        let tz = local_offset();
        let today = local_day(now, tz);
        if self.day != Some(today) {
            // Nuovo giorno (o primo giro): il periodo si sposta, si riparte da zero.
            let cc_cache = std::mem::take(&mut self.cc_cache);
            *self = Scanner { day: Some(today), cc_cache, ..Default::default() };
        }
        let start = range_start(today);
        let since = start * DAY - tz;
        let mut report = Report { tz, ..Default::default() };

        if let Some(root) = usage::claude_projects_dir().filter(|r| r.is_dir()) {
            let agg = &mut self.claude;
            (agg.tz, agg.start_day) = (tz, start);
            agg.prune(now);
            if !feed_files(claude_files(&root), since, &mut self.claude_tails, |p, l| agg.feed(p, l)) {
                (self.claude, self.claude_tails) = Default::default();
                self.day = None;
            }
            let mut r = self.claude.report(now);
            r.bridge = self.bridge();
            report.claude = Some(r);
        }
        if let Some(root) = usage::codex_sessions_dir().filter(|r| r.is_dir()) {
            let agg = &mut self.codex;
            (agg.tz, agg.start_day) = (tz, start);
            agg.prune(now);
            // Le sessioni lunghe restano nella cartella del giorno di avvio.
            if !feed_files(codex_files(&root, start - 7), since, &mut self.codex_tails, |p, l| agg.feed(p, l)) {
                (self.codex, self.codex_tails) = Default::default();
                self.day = None;
            }
            report.codex = Some(self.codex.report(now));
        }
        if let Some(root) = usage::copilot_sessions_dir().filter(|r| r.is_dir()) {
            let agg = &mut self.copilot;
            (agg.tz, agg.start_day) = (tz, start);
            agg.prune(now);
            if !feed_files(copilot_files(&root), since, &mut self.copilot_tails, |p, l| agg.feed(p, l)) {
                (self.copilot, self.copilot_tails) = Default::default();
                self.day = None;
            }
            report.copilot = Some(self.copilot.report(now));
        }
        if let Some(db) = usage::opencode_db_path().filter(|p| p.is_file()) {
            report.opencode = self.opencode.scan(&db, tz, start, now);
        }
        report
    }

    /// JSON statusLine più recente con `rate_limits` (i limiti sono dell'account).
    fn bridge(&mut self) -> Option<Bridge> {
        let dir = crate::boundary::cli::statusline::cc_dir()?;
        let mut best: Option<(i64, &StatusLine)> = None;
        let mut seen = HashSet::new();
        for p in read_dir(&dir).filter(|p| p.extension().is_some_and(|x| x == "json")) {
            let Some(t) = usage::mtime(&p) else { continue };
            seen.insert(p.clone());
            if self.cc_cache.get(&p).is_none_or(|(m, _)| *m != t) {
                let Some(sl) = std::fs::read(&p).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok()).map(|v| StatusLine::parse(&v)) else {
                    continue;
                };
                self.cc_cache.insert(p.clone(), (t, sl));
            }
        }
        self.cc_cache.retain(|p, _| seen.contains(p));
        for (t, sl) in self.cc_cache.values() {
            let at = secs(*t);
            if sl.has_limits() && best.is_none_or(|(b, _)| at > b) {
                best = Some((at, sl));
            }
        }
        best.map(|(at, sl)| Bridge { at, five_hour: sl.five_hour.clone(), seven_day: sl.seven_day.clone(), spend: sl.spend.clone() })
    }
}

// ---------- thread e stato UI ----------

#[derive(Default)]
struct State {
    /// Pannello aperto: il thread legge.
    active: bool,
    report: Option<Arc<Report>>,
    quit: bool,
}

type Shared = Arc<(Mutex<State>, Condvar)>;

fn worker(shared: Shared, waker: Waker) {
    let (lock, cv) = &*shared;
    let mut scanner = Scanner::default();
    loop {
        {
            let mut s = lock.lock().unwrap();
            while !s.active && !s.quit {
                s = cv.wait(s).unwrap();
            }
            if s.quit {
                return;
            }
        }
        let report = scanner.scan(usage::unix_now());
        let mut s = lock.lock().unwrap();
        if s.report.as_deref() != Some(&report) {
            s.report = Some(Arc::new(report));
            waker.wake(Wake::Usage);
        }
        let _ = cv.wait_timeout_while(s, POLL, |s| s.active && !s.quit);
    }
}

/// Pannello consumo: posseduto dalla UI.
pub struct Panel {
    shared: Shared,
    waker: Waker,
    started: bool,
    open: bool,
    /// Scorrimento del contenuto (DIP) e massimo all'ultimo disegno.
    scroll: f32,
    max_scroll: Cell<f32>,
    /// Altezza del contenuto all'ultimo disegno (per il rettangolo del pannello).
    content_h: Cell<f32>,
    /// Altezza visibile del contenuto all'ultimo disegno (per PgUp/PgDn).
    page: Cell<f32>,
}

impl Drop for Panel {
    fn drop(&mut self) {
        let (lock, cv) = &*self.shared;
        lock.lock().unwrap().quit = true;
        cv.notify_all();
    }
}

impl Panel {
    pub fn new(waker: Waker) -> Self {
        Self { shared: Arc::default(), waker, started: false, open: false, scroll: 0.0, max_scroll: Cell::new(0.0), content_h: Cell::new(0.0), page: Cell::new(300.0) }
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    fn set_active(&self, active: bool) {
        let (lock, cv) = &*self.shared;
        lock.lock().unwrap().active = active;
        cv.notify_all();
    }

    pub fn open(&mut self) {
        self.open = true;
        self.scroll = 0.0;
        if !self.started {
            self.started = true;
            let shared = self.shared.clone();
            let waker = self.waker.clone();
            let _ = std::thread::Builder::new().name("usage-panel".into()).spawn(move || worker(shared, waker));
        }
        self.set_active(true);
    }

    pub fn close(&mut self) {
        self.open = false;
        self.set_active(false);
    }

    pub fn toggle(&mut self) {
        if self.open { self.close() } else { self.open() }
    }

    fn scroll_by(&mut self, dy: f32) {
        self.scroll = (self.scroll + dy).clamp(0.0, self.max_scroll.get());
    }

    /// Tasti con il pannello aperto (li cattura tutti).
    pub fn key(&mut self, vk: u16) {
        match vk {
            0x1B | 0x0D => self.close(), // Esc, Invio
            0x26 => self.scroll_by(-40.0),
            0x28 => self.scroll_by(40.0),
            0x21 => self.scroll_by(-self.page.get()),
            0x22 | 0x20 => self.scroll_by(self.page.get()),
            0x24 => self.scroll = 0.0,
            0x23 => self.scroll = self.max_scroll.get(),
            _ => {}
        }
    }

    pub fn wheel(&mut self, delta: i32) {
        self.scroll_by(-(delta as f32) / 120.0 * 54.0);
    }

    /// Click con il pannello aperto: fuori lo chiude, il pulsante ✕ pure.
    pub fn click(&mut self, client_w: f32, client_h: f32, x: f32, y: f32) {
        let r = self.rect_for(client_w, client_h);
        if !r.contains(x, y) || (y < r.y + 40.0 && x > r.x + r.w - 40.0) {
            self.close();
        }
    }

    fn rect_for(&self, client_w: f32, client_h: f32) -> Rect {
        panel_rect(client_w, client_h, self.content_h.get())
    }

    /// Dati per [`draw`]; `None` se il pannello è chiuso.
    pub fn view(&self, config: &Config, client_w: f32, client_h: f32) -> Option<View> {
        if !self.open {
            return None;
        }
        let report = self.shared.0.lock().unwrap().report.clone();
        let rows = rows(report.as_deref(), config.claude_plan_effective(),&config.codex_plan, usage::unix_now());
        let content: f32 = rows.iter().map(Row::height).sum();
        self.content_h.set(content);
        let rect = panel_rect(client_w, client_h, content);
        let visible = (rect.h - HEAD_H - FOOT_H).max(0.0);
        self.page.set((visible - 40.0).max(40.0));
        self.max_scroll.set((content - visible).max(0.0));
        Some(View { rect, rows, scroll: self.scroll.min(self.max_scroll.get()), content })
    }
}

// ---------- contenuto ----------

/// Riga del pannello.
#[derive(Clone, Debug, PartialEq)]
pub enum Row {
    Header(String),
    Bar { label: String, frac: f32, text: String },
    Kv(String, String),
    /// Riga di tabella; `true` = intestazione.
    Cols(Vec<String>, bool),
    Note(String),
    Gap,
}

impl Row {
    fn height(&self) -> f32 {
        match self {
            Row::Header(_) => 30.0,
            Row::Gap => 8.0,
            _ => 20.0,
        }
    }
}

/// Orario di un reset: "alle 18:30" se entro un giorno, altrimenti "ven 12/12 18:30".
pub fn fmt_clock(at: i64, now: i64, tz: i64) -> String {
    let local = at + tz;
    let (h, m) = (local.rem_euclid(DAY) / 3600, local.rem_euclid(3600) / 60);
    let day = local.div_euclid(DAY);
    if day == local_day(now, tz) || at - now < 12 * 3600 {
        crate::entity::i18n::fill("alle {}", &[&format!("{h:02}:{m:02}")])
    } else {
        const WD: [&str; 7] = ["dom", "lun", "mar", "mer", "gio", "ven", "sab"];
        let (_, mo, d) = civil_from_days(day);
        let wd = crate::entity::i18n::tr(WD[(day + 4).rem_euclid(7) as usize]);
        format!("{wd} {d:02}/{mo:02} {h:02}:{m:02}")
    }
}

fn ago(secs: i64) -> String {
    let secs = secs.max(0);
    if secs < 90 {
        crate::entity::i18n::fill("{} s fa", &[&secs.to_string()])
    } else if secs < 5400 {
        crate::entity::i18n::fill("{} min fa", &[&(secs / 60).to_string()])
    } else {
        crate::entity::i18n::fill("{} h fa", &[&(secs / 3600).to_string()])
    }
}

/// `claude-opus-5-5-20261101` → `opus-5-5`.
fn short_model(m: &str) -> String {
    let m = m.strip_prefix("claude-").unwrap_or(m);
    match m.rsplit_once('-') {
        Some((head, date)) if date.len() == 8 && date.bytes().all(|b| b.is_ascii_digit()) => head.to_string(),
        _ => m.to_string(),
    }
}

fn cost_text(b: &Bucket) -> String {
    let mut s = fmt_usd(b.cost);
    if b.unpriced > 0 {
        s.push('+'); // parte dei token senza prezzo noto
    }
    s
}

fn period_text(b: &Bucket) -> String {
    crate::entity::i18n::fill("{} · {} token", &[&cost_text(b), &fmt_tokens(b.total())])
}

fn limit_bar(rows: &mut Vec<Row>, label: &str, l: &Limit, now: i64, tz: i64) {
    let reset = l
        .resets_at
        .map(|at| {
            crate::entity::i18n::fill(" · reset tra {} ({})", &[&fmt_reset(at, now), &fmt_clock(at, now, tz)])
        })
        .unwrap_or_default();
    let text = format!("{}{reset}", crate::entity::i18n::fill("{}% usato", &[&format!("{:.0}", l.used_percent)]));
    rows.push(Row::Bar { label: label.into(), frac: (l.used_percent / 100.0).clamp(0.0, 1.0) as f32, text });
}

fn live(l: &Option<Limit>, now: i64) -> Option<Limit> {
    l.clone().filter(|l| l.resets_at.is_none_or(|t| t > now))
}

fn plan_cost_label(plan: &str) -> &'static str {
    if plan == "api" {
        "Spesa stimata (prezzi API)"
    } else if !plan.is_empty() {
        "Valore a prezzi API (non addebitato con l'abbonamento)"
    } else {
        "Costo stimato (prezzi API)"
    }
}

fn periods_rows(rows: &mut Vec<Row>, p: &Periods, what: &str, cache_rw: bool) {
    rows.push(Row::Note(what.into()));
    rows.push(Row::Kv("Oggi".into(), period_text(&p.today)));
    rows.push(Row::Kv("Ultimi 7 giorni".into(), period_text(&p.week)));
    rows.push(Row::Kv("Mese corrente".into(), period_text(&p.month)));
    if p.models.is_empty() {
        return;
    }
    rows.push(Row::Gap);
    let cache = if cache_rw { "Cache r/w" } else { "Cache" };
    rows.push(Row::Cols(vec!["Modello (mese)".into(), "Input".into(), "Output".into(), cache.into(), "Costo".into()], true));
    for (m, b) in &p.models {
        let c = if cache_rw { format!("{}/{}", fmt_tokens(b.cache_read), fmt_tokens(b.cache_write)) } else { fmt_tokens(b.cache_read) };
        rows.push(Row::Cols(vec![short_model(m), fmt_tokens(b.input), fmt_tokens(b.output), c, cost_text(b)], false));
    }
    if p.models.iter().any(|(_, b)| b.unpriced > 0) {
        rows.push(Row::Note("+ = modello senza prezzo noto: costo parziale".into()));
    }
}

fn sessions_rows(rows: &mut Vec<Row>, sessions: &[Session], now: i64) {
    rows.push(Row::Gap);
    if sessions.is_empty() {
        rows.push(Row::Note("Nessuna sessione attiva negli ultimi 15 minuti".into()));
        return;
    }
    rows.push(Row::Cols(vec!["Sessioni attive".into(), "Modello".into(), "Token".into(), "Costo".into(), "Ultima".into()], true));
    for s in sessions.iter().take(12) {
        rows.push(Row::Cols(vec![s.name.clone(), short_model(&s.model), fmt_tokens(s.tokens), fmt_usd(s.cost), ago(now - s.last)], false));
    }
}

/// Contenuto del pannello (senza titolo e piè di pagina).
pub fn rows(report: Option<&Report>, claude_plan: &str, codex_plan: &str, now: i64) -> Vec<Row> {
    let mut v = Vec::new();
    let Some(r) = report else {
        v.push(Row::Note("Lettura di transcript e rollout in corso…".into()));
        return v;
    };
    let tz = r.tz;

    let plan = usage::plan_label(usage::Agent::Claude, claude_plan);
    v.push(Row::Header(crate::entity::i18n::fill("Claude Code · piano {}", &[plan])));
    match &r.claude {
        None => v.push(Row::Note("Nessuna cartella ~/.claude/projects".into())),
        Some(c) => {
            let bridge = c.bridge.as_ref().filter(|b| live(&b.five_hour, now).is_some() || live(&b.seven_day, now).is_some() || b.spend.is_some());
            if let Some(b) = bridge {
                if let Some(l) = live(&b.five_hour, now) {
                    limit_bar(&mut v, "Limite 5 ore", &l, now, tz);
                }
                if let Some(l) = live(&b.seven_day, now) {
                    limit_bar(&mut v, "Limite settimanale", &l, now, tz);
                }
                if let Some(sp) = b.spend.as_ref().filter(|sp| sp.resets_at.is_none_or(|t| t > now)) {
                    let usd = match (sp.used_usd, sp.limit_usd) {
                        (Some(u), Some(l)) => format!(" · {} / {}", fmt_usd(u), fmt_usd(l)),
                        _ => String::new(),
                    };
                    v.push(Row::Bar { label: "Limite di spesa".into(), frac: (sp.used_percent / 100.0).clamp(0.0, 1.0) as f32, text: format!("{:.0}%{usd}", sp.used_percent) });
                }
                v.push(Row::Note(crate::entity::i18n::fill("Limiti reali dalla statusLine di Claude Code ({})", &[&ago(now - b.at)])));
            } else if claude_plan == "api" {
                v.push(Row::Note("Nessun limite di piano: API a consumo".into()));
            } else {
                match (&c.block, claude_block_budget(claude_plan)) {
                    (Some(b), Some(budget)) => {
                        let frac = (b.cost / budget).clamp(0.0, 1.0) as f32;
                        let text = crate::entity::i18n::fill(
                            "~{}% ({} di ~{}) · reset tra {} ({})",
                            &[&format!("{:.0}", b.cost * 100.0 / budget), &fmt_usd(b.cost), &fmt_usd(budget), &fmt_reset(b.end, now), &fmt_clock(b.end, now, tz)],
                        );
                        v.push(Row::Bar { label: "Blocco 5 ore (stima)".into(), frac, text });
                        v.push(Row::Note("Soglia indicativa (valori della comunità, non ufficiali)".into()));
                    }
                    (Some(b), None) => {
                        let text = crate::entity::i18n::fill(
                            "{} · {} token · reset tra {} ({})",
                            &[&fmt_usd(b.cost), &fmt_tokens(b.tokens), &fmt_reset(b.end, now), &fmt_clock(b.end, now, tz)],
                        );
                        v.push(Row::Kv("Blocco 5 ore (stima)".into(), text));
                    }
                    (None, _) => v.push(Row::Kv("Blocco 5 ore (stima)".into(), "nessun messaggio nelle ultime 5 ore".into())),
                }
                v.push(Row::Note("Limiti reali 5 h / settimana: collega la statusLine nelle impostazioni (⚙)".into()));
            }
            v.push(Row::Gap);
            periods_rows(&mut v, &c.periods, plan_cost_label(claude_plan), true);
            sessions_rows(&mut v, &c.sessions, now);
        }
    }

    let plan = usage::plan_label(usage::Agent::Codex, codex_plan);
    v.push(Row::Header(crate::entity::i18n::fill("Codex · piano {}", &[plan])));
    match &r.codex {
        None => v.push(Row::Note("Nessuna cartella ~/.codex/sessions".into())),
        Some(c) => {
            let mut any = false;
            if let Some((at, primary, secondary)) = &c.limits {
                for (l, fallback) in [(primary, "Limite 5 ore"), (secondary, "Limite settimanale")] {
                    let Some(l) = live(l, now) else { continue };
                    let label = match l.window_minutes {
                        Some(300) | Some(10_080) | None => fallback.to_string(),
                        Some(m) if m % 1440 == 0 => crate::entity::i18n::fill("Limite {} giorni", &[&(m / 1440).to_string()]),
                        Some(m) => crate::entity::i18n::fill("Limite {} ore", &[&format!("{:.0}", (m as f64 / 60.0).round())]),
                    };
                    limit_bar(&mut v, &label, &l, now, tz);
                    any = true;
                }
                if any {
                    v.push(Row::Note(crate::entity::i18n::fill("Limiti dall'ultimo rollout ({})", &[&ago(now - at)])));
                }
            }
            if !any {
                let note = if codex_plan == "api" { "Nessun limite di piano: chiave API a consumo" } else { "Nessun rate_limits recente nei rollout" };
                v.push(Row::Note(note.into()));
            }
            v.push(Row::Gap);
            periods_rows(&mut v, &c.periods, plan_cost_label(codex_plan), false);
            sessions_rows(&mut v, &c.sessions, now);
        }
    }

    v.push(Row::Header("opencode".into()));
    match &r.opencode {
        None => v.push(Row::Note("Nessun database locale di opencode".into())),
        Some(o) => {
            periods_rows(&mut v, &o.periods, "Costo registrato da opencode (database locale)", true);
            sessions_rows(&mut v, &o.sessions, now);
        }
    }

    v.push(Row::Header("GitHub Copilot".into()));
    match &r.copilot {
        None => v.push(Row::Note("Nessuna cartella ~/.copilot/session-state".into())),
        Some(c) => {
            periods_rows(&mut v, &c.periods, "Costo stimato (prezzi API; Copilot addebita AI credit)", true);
            sessions_rows(&mut v, &c.sessions, now);
        }
    }
    v
}

// ---------- disegno ----------

const PANEL_W: f32 = 700.0;
const HEAD_H: f32 = style::PANEL_TITLE_H;
const FOOT_H: f32 = style::PANEL_FOOTER_H;

/// Pannello centrato, alto quanto il contenuto (al massimo la finestra meno un margine).
pub fn panel_rect(client_w: f32, client_h: f32, content_h: f32) -> Rect {
    let w = PANEL_W.min(client_w - 40.0).max(0.0);
    let h = (HEAD_H + content_h + FOOT_H).min(client_h - 40.0).max(0.0);
    Rect::new((client_w - w) / 2.0, ((client_h - h) / 2.0).max(10.0), w, h)
}

/// Cosa disegnare: preparato da [`Panel::view`].
pub struct View {
    pub rect: Rect,
    pub rows: Vec<Row>,
    pub scroll: f32,
    pub content: f32,
}

pub fn draw(d: &mut Draw, t: &Theme, v: &View, client_w: f32, client_h: f32) {
    let r = v.rect;
    super::veil(d, t, client_w, client_h, 0.6);
    d.fill(r.x, r.y, r.w, r.h, hex(t.mantle));
    d.outline(r.x, r.y, r.w, r.h, hex(t.surface), 1.0);
    widgets::panel_title(d, t, r, "Consumo agenti", r.w - 80.0);
    widgets::close_button(d, t, Rect::new(r.x + r.w - 40.0, style::center_y(r.y, HEAD_H, 30.0), 30.0, 30.0), false);

    let (top, bottom) = (r.y + HEAD_H, r.y + r.h - FOOT_H);
    let (x, w) = (r.x + style::PANEL_PAD_CONTENT, r.w - 2.0 * style::PANEL_PAD_CONTENT);
    d.push_clip(r.x, top, r.w, (bottom - top).max(0.0));
    let mut y = top - v.scroll;
    for row in &v.rows {
        let lh = row.height();
        if y + lh >= top && y <= bottom {
            draw_row(d, t, row, x, y, w, lh);
        }
        y += lh;
    }
    d.pop_clip();
    // Barretta di scorrimento condivisa (scrollbar.rs), titolo e piede di widgets.rs.
    let visible = bottom - top;
    if let Some(bar) = super::scrollbar::Bar::new(true, Rect::new(r.x + r.w - 10.0, top, 10.0, visible), visible, v.content - visible, v.scroll) {
        bar.draw(d, t, None);
    }
    widgets::panel_footer(d, t, r, FOOT_H);
    let hint = "↑↓ PgSu/PgGiù rotella scorri · Esc chiudi · Ctrl+B u riapre · aggiornato ogni 5 s";
    d.ui_text(hint, r.x + style::PANEL_PAD_TITLE, style::center_y(bottom, FOOT_H, 18.0), r.w - 2.0 * style::PANEL_PAD_TITLE, 18.0, hex(t.muted));
}

fn draw_row(d: &mut Draw, t: &Theme, row: &Row, x: f32, y: f32, w: f32, lh: f32) {
    match row {
        Row::Header(s) => {
            widgets::section_label(d, s, x, y + 10.0, w, lh, hex(t.accent));
        }
        Row::Bar { label, frac, text } => {
            d.ui_text(label, x, y, 170.0, lh, hex(t.muted));
            let (bx, by, bw) = (x + 174.0, y + 6.0, 110.0);
            d.fill_round(bx, by, bw, 6.0, 3.0, hex(style::tones(t).selected));
            let c = usage::level_color(t, *frac);
            d.fill_round(bx, by, if *frac > 0.0 { (bw * frac).max(6.0) } else { 0.0 }, 6.0, 3.0, hex(c));
            d.ui_text(text, bx + bw + 10.0, y, w - 174.0 - bw - 10.0, lh, hex(if *frac >= 0.8 { c } else { t.fg }));
        }
        Row::Kv(k, val) => {
            d.ui_text(k, x, y, 170.0, lh, hex(t.muted));
            d.ui_text(val, x + 174.0, y, w - 174.0, lh, hex(t.fg));
        }
        Row::Cols(cols, header) => {
            // Prima colonna larga a sinistra, le altre allineate a destra.
            let first = w * 0.34;
            let cw = (w - first) / (cols.len().max(2) - 1) as f32;
            let c = hex(if *header { t.muted } else { t.fg });
            for (i, s) in cols.iter().enumerate() {
                if i == 0 {
                    d.ui_text(s, x, y, first - 8.0, lh, c);
                } else {
                    let tw = d.r.ui_text_width(s).min(cw - 4.0);
                    d.ui_text(s, x + first + cw * i as f32 - tw, y, tw + 2.0, lh, c);
                }
            }
        }
        Row::Note(s) => d.ui_text(s, x, y, w, lh, hex(t.muted)),
        Row::Gap => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ts(s: &str) -> i64 {
        usage::parse_rfc3339(s).unwrap()
    }

    #[allow(clippy::too_many_arguments)]
    fn claude_line(id: &str, req: &str, ts: &str, model: &str, input: u64, output: u64, cache_read: u64, cache_write: u64) -> String {
        format!(
            r#"{{"type":"assistant","timestamp":"{ts}","requestId":"{req}","cwd":"C:\\proj\\app","message":{{"id":"{id}","model":"{model}","usage":{{"input_tokens":{input},"output_tokens":{output},"cache_read_input_tokens":{cache_read},"cache_creation_input_tokens":{cache_write}}}}}}}"#
        )
    }

    #[test]
    fn civil_dates_roundtrip() {
        for d in [-1000, 0, 59, 10_000, 20_000, 20_798] {
            let (y, m, dd) = civil_from_days(d);
            assert_eq!(days_from_civil(y, m, dd), d);
        }
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        let today = days_from_civil(2026, 12, 11);
        assert_eq!(month_start(today), days_from_civil(2026, 12, 1));
        assert_eq!(range_start(today), days_from_civil(2026, 12, 1));
        // A inizio mese gli ultimi 7 giorni sconfinano nel mese precedente.
        let d3 = days_from_civil(2026, 12, 3);
        assert_eq!(range_start(d3), days_from_civil(2026, 11, 27));
        // Fuso: 23:30 UTC del 10 è già l'11 a +01:00.
        assert_eq!(local_day(ts("2026-12-10T23:30:00Z"), 3600), today);
        assert_eq!(local_day(ts("2026-12-10T23:30:00Z"), 0), today - 1);
    }

    #[test]
    fn prices() {
        let opus = usage::claude_price("claude-opus-5-5").unwrap();
        let u = MsgUsage { input: 1_000_000, output: 1_000_000, cache_read: 1_000_000, cache_5m: 1_000_000, cache_1h: 0 };
        // 4 + 20 + 0,20 + 4 × 1,25
        assert!((u.cost(&opus) - 29.2).abs() < 1e-9);
        assert!(usage::claude_price("claude-sonnet-4-6").is_some() && usage::claude_price("claude-haiku-4-5").is_some());
        assert_eq!(codex_price("gpt-5-codex"), Some((1.75, 0.175, 14.0)));
        assert_eq!(codex_price("gpt-5.1-codex-mini"), Some((1.75, 0.175, 14.0)));
        assert_eq!(codex_price("gpt-5.2"), Some((1.75, 0.175, 14.0)));
        assert_eq!(codex_price("gpt-5.4-mini"), Some((0.75, 0.075, 4.5)));
        assert_eq!(codex_price("gpt-5.4-nano"), Some((0.20, 0.02, 1.25)));
        assert_eq!(codex_price("o3"), None);
        let b = Bucket::from_codex("gpt-5-codex", 1_000_000, 2_000_000, 100_000);
        assert!((b.cost - (1.75 + 0.35 + 1.4)).abs() < 1e-9);
        assert_eq!(Bucket::from_codex("ignoto", 10, 0, 5).unpriced, 15);
        assert_eq!(copilot_price("gpt-5-codex"), Some((1.75, 14.0, 0.175, 1.75)));
        assert_eq!(copilot_price("gpt-4.1"), Some((2.0, 8.0, 0.5, 2.0)));
        let sonnet = copilot_price("claude-sonnet-4.5").unwrap();
        assert!((sonnet.0 - 3.0).abs() < 1e-9 && (sonnet.1 - 15.0).abs() < 1e-9 && (sonnet.3 - 3.75).abs() < 1e-9);
        assert_eq!(copilot_price("modello-sconosciuto"), None);
    }

    #[test]
    fn claude_aggregates_by_day_model_and_dedupes() {
        let now = ts("2026-12-11T11:44:00Z");
        let mut a = ClaudeAgg { tz: 0, start_day: range_start(local_day(now, 0)), recent_cutoff: now - DAY, ..Default::default() };
        let f1 = Path::new(r"C:\p\proj\s1.jsonl");
        let f2 = Path::new(r"C:\p\proj\s2.jsonl");
        let sub = Path::new(r"C:\p\proj\s1\subagents\agent-x.jsonl");
        for l in [
            // mese precedente fuori dal periodo (oltre i 7 giorni): ignorato
            claude_line("m0", "r0", "2026-11-01T10:00:00Z", "claude-opus-5-5", 1000, 1000, 0, 0),
            // ieri
            claude_line("m1", "r1", "2026-12-10T10:00:00Z", "claude-sonnet-4-6", 1_000_000, 0, 0, 0),
            // oggi: due righe dello stesso messaggio (vale l'ultima)
            claude_line("m2", "r2", "2026-12-11T10:00:00Z", "claude-opus-5-5", 100, 10, 0, 0),
            claude_line("m2", "r2", "2026-12-11T10:00:01Z", "claude-opus-5-5", 100, 500, 0, 0),
            "riga rotta {".into(),
            r#"{"type":"assistant","timestamp":"2026-12-11T10:00:02Z","message":{"id":"s","model":"<synthetic>","usage":{"input_tokens":1}}}"#.into(),
            claude_line("m3", "r3", "2026-12-11T11:00:00Z", "claude-opus-5-5", 1000, 0, 2000, 0),
        ] {
            a.feed(f1, &l);
        }
        // Sessione ripresa: lo stesso messaggio copiato in un altro transcript non conta due volte.
        a.feed(f2, &claude_line("m1", "r1", "2026-12-10T10:00:00Z", "claude-sonnet-4-6", 1_000_000, 0, 0, 0));
        a.feed(f2, &claude_line("m4", "r4", "2026-12-11T11:30:00Z", "claude-haiku-4-5", 0, 1_000_000, 0, 0));
        a.feed(sub, &claude_line("m5", "r5", "2026-12-11T11:40:00Z", "claude-opus-5-5", 0, 0, 0, 1_000_000));
        let r = a.report(now);
        let p = &r.periods;
        assert_eq!((p.today.input, p.today.output, p.today.cache_read, p.today.cache_write), (1100, 1_000_500, 2000, 1_000_000));
        assert_eq!(p.week.input, 1_001_100);
        assert_eq!(p.month.total(), p.week.total());
        // oggi: opus (100×4 + 500×20 + 1000×4 + 2000×0,2 + 1M×4×1,25)/1e6 + haiku 1M×5/1e6
        let opus_today = (400.0 + 10_000.0 + 4000.0 + 400.0) / 1e6 + 5.0;
        assert!((p.today.cost - (opus_today + 5.0)).abs() < 1e-9, "{}", p.today.cost);
        assert!((p.week.cost - (opus_today + 5.0 + 3.0)).abs() < 1e-9);
        assert_eq!(p.models[0].0, "claude-opus-5-5");
        assert_eq!(p.models.len(), 3);
        // Sessioni attive: s1 (con il subagent) e s2, la più recente prima.
        assert_eq!(r.sessions.len(), 2);
        assert_eq!(r.sessions[0].name, "app");
        // s1 comprende anche il messaggio di ieri (sonnet, $3).
        assert!((r.sessions[0].cost - (opus_today + 3.0)).abs() < 1e-9);
        // Blocco di 5 h: dalle 10:00 alle 15:00, tutti i messaggi di oggi.
        let b = r.block.clone().unwrap();
        assert_eq!((b.start, b.end), (ts("2026-12-11T10:00:00Z"), ts("2026-12-11T15:00:00Z")));
        assert!((b.cost - p.today.cost).abs() < 1e-9);
        // Il report non cambia se lo si chiede due volte (i messaggi in sospeso non si contano due volte).
        assert_eq!(a.report(now), r);
    }

    #[test]
    fn blocks_follow_ccusage_rules() {
        let h = 3600;
        let mut ev = vec![(10 * h + 1800, 1, 1.0), (12 * h, 1, 1.0), (15 * h + 60, 1, 1.0), (16 * h, 1, 1.0)];
        let b = current_block(&mut ev, 16 * h + 10).unwrap();
        assert_eq!((b.start, b.end, b.tokens), (15 * h, 20 * h, 2));
        assert!(current_block(&mut ev, 21 * h).is_none());
        // Pausa di oltre 5 h: blocco nuovo anche se l'ora piena precedente non è finita.
        let mut ev = vec![(0, 1, 1.0), (6 * h, 1, 1.0)];
        assert_eq!(current_block(&mut ev, 6 * h + 1).unwrap().start, 6 * h);
    }

    #[test]
    fn codex_deltas_limits_and_sessions() {
        let now = ts("2026-01-02T12:00:00Z");
        let mut a = CodexAgg { tz: 0, start_day: range_start(local_day(now, 0)), ..Default::default() };
        let f = Path::new(r"C:\c\2026\01\02\rollout-2026-01-02T10-00-00-abc.jsonl");
        let tc = |t: &str, input: u64, cached: u64, output: u64, primary: f64| {
            format!(
                r#"{{"timestamp":"{t}","type":"event_msg","payload":{{"type":"token_count","info":{{"total_token_usage":{{"input_tokens":{input},"cached_input_tokens":{cached},"output_tokens":{output}}}}},"rate_limits":{{"primary":{{"used_percent":{primary},"window_minutes":300,"resets_in_seconds":3600}},"secondary":{{"used_percent":20.0,"window_minutes":10080,"resets_at":1767900000}}}}}}}}"#
            )
        };
        for l in [
            r#"{"timestamp":"2026-01-02T10:00:00Z","type":"session_meta","payload":{"id":"abc","cwd":"C:\\proj\\web"}}"#.to_string(),
            r#"{"timestamp":"2026-01-02T10:00:01Z","type":"turn_context","payload":{"model":"gpt-5-codex"}}"#.to_string(),
            r#"{"timestamp":"2026-01-02T10:00:02Z","type":"response_item","payload":{"type":"message","content":"lungo"}}"#.to_string(),
            tc("2026-01-02T10:01:00Z", 10_000, 4_000, 1_000, 10.0),
            tc("2026-01-02T10:01:01Z", 10_000, 4_000, 1_000, 10.0), // ripetuto: zero
            "{non json".to_string(),
            tc("2026-01-02T11:59:00Z", 30_000, 20_000, 3_000, 25.0),
        ] {
            a.feed(f, &l);
        }
        let r = a.report(now);
        let t = &r.periods.today;
        assert_eq!((t.input, t.cache_read, t.output), (10_000, 20_000, 3_000));
        let cost = (10_000.0 * 1.75 + 20_000.0 * 0.175 + 3_000.0 * 14.0) / 1e6;
        assert!((t.cost - cost).abs() < 1e-12);
        let (at, p, s) = r.limits.clone().unwrap();
        assert_eq!(at, ts("2026-01-02T11:59:00Z"));
        assert_eq!(p.unwrap().used_percent, 25.0);
        assert_eq!(s.unwrap().resets_at, Some(1767900000));
        assert_eq!(r.sessions.len(), 1);
        assert_eq!((r.sessions[0].name.as_str(), r.sessions[0].model.as_str()), ("web", "gpt-5-codex"));
        // Rollout ripreso con contatore ripartito: conta il nuovo totale.
        let f2 = Path::new(r"C:\c\2026\01\02\rollout-b.jsonl");
        a.feed(f2, &tc("2026-01-02T11:59:30Z", 500, 0, 50, 26.0));
        assert_eq!(a.report(now).periods.today.output, 3_050);
    }

    #[test]
    fn panel_rows_use_bridge_or_estimate() {
        let now = ts("2026-12-11T12:00:00Z");
        let periods = Periods { today: Bucket { input: 10, cost: 1.5, ..Default::default() }, ..Default::default() };
        let block = Block { start: now - 3600, end: now + 4 * 3600, tokens: 1000, cost: 17.5 };
        let claude = ClaudeReport { block: Some(block), periods: periods.clone(), ..Default::default() };
        let r = Report { claude: Some(claude.clone()), codex: None, tz: 0, ..Default::default() };
        let rows_est = rows(Some(&r), "max5", "", now);
        assert!(rows_est.contains(&Row::Bar { label: "Blocco 5 ore (stima)".into(), frac: 0.5, text: "~50% ($17,50 di ~$35,00) · reset tra 4h00 (alle 16:00)".into() }));
        assert!(rows_est.contains(&Row::Kv("Oggi".into(), "$1,50 · 10 token".into())));
        assert!(rows_est.contains(&Row::Note("Nessuna cartella ~/.codex/sessions".into())));
        // Con il bridge: limiti reali; quelli scaduti spariscono.
        let bridge = Bridge {
            at: now - 120,
            five_hour: Some(Limit { used_percent: 42.0, window_minutes: Some(300), resets_at: Some(now + 3600) }),
            seven_day: Some(Limit { used_percent: 90.0, window_minutes: Some(10_080), resets_at: Some(now - 1) }),
            spend: None,
        };
        let r = Report { claude: Some(ClaudeReport { bridge: Some(bridge), ..claude }), codex: None, tz: 0, ..Default::default() };
        let rows_b = rows(Some(&r), "max5", "", now);
        assert!(rows_b.contains(&Row::Bar { label: "Limite 5 ore".into(), frac: 0.42, text: "42% usato · reset tra 1h00 (alle 13:00)".into() }));
        assert!(!rows_b.iter().any(|r| matches!(r, Row::Bar { label, .. } if label == "Limite settimanale")));
        assert!(!rows_b.iter().any(|r| matches!(r, Row::Bar { label, .. } if label.contains("stima"))));
        assert_eq!(rows(None, "", "", now).len(), 1);
    }

    #[test]
    fn formats_clock_and_models() {
        let now = ts("2026-12-11T12:00:00Z"); // venerdì
        assert_eq!(fmt_clock(now + 3600, now, 3600), "alle 14:00");
        assert_eq!(fmt_clock(now + 3 * DAY, now, 0), "lun 14/12 12:00");
        assert_eq!(short_model("claude-haiku-4-5-20251001"), "haiku-4-5");
        assert_eq!(short_model("gpt-5-codex"), "gpt-5-codex");
        assert_eq!(session_of(Path::new(r"C:\p\proj\abc\subagents\agent-1.jsonl")), "abc");
        assert_eq!(session_of(Path::new(r"C:\p\proj\abc.jsonl")), "abc");
        let r = panel_rect(1000.0, 500.0, 2000.0);
        assert!(r.h <= 460.0 && r.w == PANEL_W);
    }

    #[test]
    fn copilot_costs_and_sessions() {
        let now = ts("2026-12-11T12:00:00Z");
        let mut a = CopilotAgg { tz: 0, start_day: range_start(local_day(now, 0)), ..Default::default() };
        let f1 = Path::new(r"C:\c\.copilot\session-state\s1\events.jsonl");
        let lines = [
            r#"{"type":"session.start","timestamp":"2026-12-11T10:00:00Z","data":{"sessionId":"s1","context":{"cwd":"C:\\proj\\copilot"}}}"#.to_string(),
            r#"{"type":"session.shutdown","timestamp":"2026-12-11T11:50:00Z","data":{"modelMetrics":{"claude-sonnet-4.5":{"requests":{"count":2,"cost":1},"usage":{"inputTokens":1000,"outputTokens":100,"cacheReadTokens":200,"cacheWriteTokens":50}}}}}"#.to_string(),
            // Lo stesso shutdown dopo la ripresa è cumulativo: conta la differenza.
            r#"{"type":"session.shutdown","timestamp":"2026-12-11T11:55:00Z","data":{"modelMetrics":{"claude-sonnet-4.5":{"requests":{"count":3,"cost":1.5},"usage":{"inputTokens":1500,"outputTokens":150,"cacheReadTokens":300,"cacheWriteTokens":50}}}}}"#.to_string(),
        ];
        for l in &lines {
            a.feed(f1, l);
        }
        let r = a.report(now);
        let t = &r.periods.today;
        assert_eq!((t.input, t.output, t.cache_read, t.cache_write), (1150, 150, 300, 50));
        let cost = ((750.0 * 3.0 + 100.0 * 15.0 + 200.0 * 0.3 + 50.0 * 3.75) + (400.0 * 3.0 + 50.0 * 15.0 + 100.0 * 0.3)) / 1e6;
        assert!((t.cost - cost).abs() < 1e-12, "{} != {cost}", t.cost);
        assert_eq!(r.sessions.len(), 1);
        assert_eq!((r.sessions[0].name.as_str(), r.sessions[0].model.as_str()), ("copilot", "claude-sonnet-4.5"));
        assert_eq!(r.sessions[0].tokens, 1650);

        // Formato nuovo: usage_record per chiamata; i shutdown dello stesso file non si sommano.
        let f2 = Path::new(r"C:\c\.copilot\session-state\s2\events.jsonl");
        for l in [
            r#"{"type":"session.start","timestamp":"2026-12-11T11:40:00Z","data":{"context":{"cwd":"C:\\proj\\altro"}}}"#.to_string(),
            r#"{"id":"u1","type":"session.usage_record","timestamp":"2026-12-11T11:50:00Z","data":{"usage":{"model":"gpt-4.1","inputTokens":1000,"outputTokens":100,"cacheReadTokens":0,"cacheWriteTokens":0}}}"#.to_string(),
            // Evento riletto/ripetuto: stesso id, non conta due volte.
            r#"{"id":"u1","type":"session.usage_record","timestamp":"2026-12-11T11:50:00Z","data":{"usage":{"model":"gpt-4.1","inputTokens":1000,"outputTokens":100,"cacheReadTokens":0,"cacheWriteTokens":0}}}"#.to_string(),
            r#"{"type":"session.shutdown","timestamp":"2026-12-11T11:55:00Z","data":{"modelMetrics":{"gpt-4.1":{"usage":{"inputTokens":99999,"outputTokens":99999}}}}}"#.to_string(),
        ] {
            a.feed(f2, &l);
        }
        let r = a.report(now);
        assert_eq!(r.periods.today.input, 1150 + 1000);
        assert_eq!(r.periods.today.output, 150 + 100);
        assert!((r.periods.today.cost - (cost + (1000.0 * 2.0 + 100.0 * 8.0) / 1e6)).abs() < 1e-12);
        assert_eq!(r.sessions.len(), 2);
    }

    #[cfg(feature = "sqlite")]
    #[test]
    fn opencode_reads_messages_and_active_sessions() {
        let root = std::env::temp_dir().join(format!("spritzer-usageopencode-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let db = root.join("opencode.db");
        let conn = rusqlite::Connection::open(&db).unwrap();
        conn.execute_batch(
            "CREATE TABLE message(id TEXT PRIMARY KEY, session_id TEXT, time_created INTEGER, data TEXT);
             CREATE TABLE session(id TEXT PRIMARY KEY, parent_id TEXT, time_archived INTEGER, directory TEXT, time_updated INTEGER, cost REAL, tokens_input INTEGER, tokens_output INTEGER, tokens_reasoning INTEGER, tokens_cache_read INTEGER, tokens_cache_write INTEGER, model TEXT);",
        )
        .unwrap();
        let now = ts("2026-12-11T12:00:00Z");
        let msg = |id: &str, ms: i64, model: &str, cost: f64, input: u64, output: u64, reasoning: u64, cr: u64, cw: u64| {
            let data = format!(
                r#"{{"role":"assistant","cost":{cost},"tokens":{{"input":{input},"output":{output},"reasoning":{reasoning},"cache":{{"read":{cr},"write":{cw}}}}},"modelID":"{model}","providerID":"deepseek"}}"#
            );
            conn.execute("INSERT INTO message VALUES (?1, 's1', ?2, ?3)", rusqlite::params![id, ms, data]).unwrap();
        };
        msg("m1", (now - DAY) * 1000, "deepseek-v4-pro", 2.0, 100, 10, 5, 20, 0);
        msg("m2", now * 1000, "deepseek-flash", 1.5, 200, 20, 3, 40, 10);
        conn.execute(
            "INSERT INTO message VALUES ('m3', 's1', ?1, ?2)",
            rusqlite::params![now * 1000, r#"{"role":"user","cost":0,"tokens":{"input":0,"output":0,"reasoning":0,"cache":{"read":0,"write":0}}}"#],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO session VALUES ('s1', NULL, NULL, 'C:/proj/app', ?1, 3.5, 300, 30, 8, 60, 10, ?2)",
            rusqlite::params![now * 1000, r#"{"id":"deepseek-flash","providerID":"deepseek"}"#],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO session VALUES ('s0', NULL, NULL, 'C:/proj/app', ?1, 99.0, 1, 1, 0, 0, 0, NULL)",
            rusqlite::params![(now - DAY) * 1000],
        )
        .unwrap();
        drop(conn);

        let r = opencode_activity(&db, 0, range_start(local_day(now, 0)), now).unwrap();
        assert_eq!((r.periods.today.input, r.periods.today.output, r.periods.today.cache_read, r.periods.today.cache_write), (200, 23, 40, 10));
        assert!((r.periods.today.cost - 1.5).abs() < 1e-9);
        assert!((r.periods.week.cost - 3.5).abs() < 1e-9);
        assert!((r.periods.month.cost - 3.5).abs() < 1e-9);
        assert_eq!(r.periods.models.len(), 2);
        assert_eq!(r.periods.models[0].0, "deepseek/deepseek-v4-pro");
        assert_eq!(r.sessions.len(), 1);
        assert_eq!((r.sessions[0].name.as_str(), r.sessions[0].model.as_str()), ("app", "deepseek/deepseek-flash"));
        assert_eq!(r.sessions[0].tokens, 408);
        assert!((r.sessions[0].cost - 3.5).abs() < 1e-9);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn panel_rows_include_opencode_and_copilot() {
        let now = ts("2026-12-11T12:00:00Z");
        let periods = Periods { today: Bucket { output: 10, cost: 1.25, ..Default::default() }, ..Default::default() };
        let r = Report {
            opencode: Some(ActivityReport { periods: periods.clone(), sessions: Vec::new() }),
            copilot: Some(ActivityReport { periods, sessions: Vec::new() }),
            tz: 0,
            ..Default::default()
        };
        let rows = rows(Some(&r), "", "", now);
        assert!(rows.contains(&Row::Header("opencode".into())));
        assert!(rows.contains(&Row::Header("GitHub Copilot".into())));
        assert!(rows.contains(&Row::Note("Costo registrato da opencode (database locale)".into())));
        assert!(rows.contains(&Row::Note("Costo stimato (prezzi API; Copilot addebita AI credit)".into())));
        assert_eq!(rows.iter().filter(|r| matches!(r, Row::Kv(k, v) if k == "Oggi" && v == "$1,25 · 10 token")).count(), 2);
    }
}
