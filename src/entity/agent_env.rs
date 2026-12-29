//! Variabili d'ambiente globali passate solo ai pannelli degli agenti (Claude, Codex, opencode,
//! Copilot, Antigravity), non alle shell semplici né alla sandbox Linux. Sezione `[agent_env]` di config.toml.
//!
//! - Variabili comuni (`vars`) e profili con nome (`profiles`, `active`): quelle del profilo
//!   attivo vincono sulle comuni.
//! - [`AgentEnv::resolve`] calcola l'ambiente da aggiungere per un agente; [`AgentEnv::fingerprint`]
//!   ne dà un'impronta, per riconoscere i pannelli partiti con valori vecchi.
//! - Riga stile IntelliJ (`A=1;B=2`): [`parse_line`], [`to_line`]; file `.env`: [`parse_dotenv`].
//! - I valori segreti stanno nel file solo cifrati (`sealed`, base64 di un blob DPAPI): l'entity non
//!   sa cifrare, quindi un livello sotto registra le funzioni con [`register_cipher`]; `Config::load`
//!   e `Config::save` le usano da sole ([`unseal_all`]/[`seal_all`]).

use serde::ser::SerializeStruct;
use serde::{Deserialize, Serialize, Serializer};
use std::sync::OnceLock;

/// A quali agenti va una variabile. Per [`AgentEnv::resolve`] l'agente è un `Target` diverso da `All`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Target {
    #[default]
    All,
    Claude,
    Codex,
    OpenCode,
    Copilot,
    Antigravity,
}

impl Target {
    /// Agente di una conversazione con il motore `engine`.
    pub fn of_engine(engine: crate::entity::chat::Engine) -> Target {
        use crate::entity::chat::Engine;
        match engine {
            Engine::Claude => Target::Claude,
            Engine::Codex => Target::Codex,
            Engine::Opencode => Target::OpenCode,
            Engine::Copilot => Target::Copilot,
            Engine::Antigravity => Target::Antigravity,
        }
    }

    pub const AGENTS: [Target; 5] = [Target::Claude, Target::Codex, Target::OpenCode, Target::Copilot, Target::Antigravity];

    /// Vero se una variabile con questo bersaglio vale per `agent`.
    pub fn matches(self, agent: Target) -> bool {
        self == Target::All || self == agent
    }

    fn overlaps(self, other: Target) -> bool {
        self == Target::All || other == Target::All || self == other
    }

    /// Agente dal nome dell'app di un pane (`Program::app`, OSC 7501): `claude-code`, `codex`…
    pub fn from_app(app: &str) -> Option<Target> {
        match app {
            "claude-code" | "claude" => Some(Target::Claude),
            "codex" => Some(Target::Codex),
            "opencode" => Some(Target::OpenCode),
            "copilot" => Some(Target::Copilot),
            "antigravity" | "agy" | "antigravity-cli" => Some(Target::Antigravity),
            _ => None,
        }
    }

    /// Nome dell'agente nei comandi di ripresa (`Program::Resume`): `claude`, `codex`…
    pub fn agent_key(self) -> &'static str {
        match self {
            Target::All | Target::Claude => "claude",
            Target::Codex => "codex",
            Target::OpenCode => "opencode",
            Target::Copilot => "copilot",
            Target::Antigravity => "antigravity",
        }
    }

    /// Etichetta nella colonna AGENTE (`Tutti` va tradotto dal chiamante).
    pub fn label(self) -> &'static str {
        match self {
            Target::All => "Tutti",
            Target::Claude => "Claude",
            Target::Codex => "Codex",
            Target::OpenCode => "opencode",
            Target::Copilot => "Copilot",
            Target::Antigravity => "Antigravity",
        }
    }

    /// Bersaglio seguente (clic sulla cella): Tutti → Claude → Codex → opencode → Copilot →
    /// Antigravity → Tutti.
    pub fn next(self) -> Target {
        match self {
            Target::All => Target::Claude,
            Target::Claude => Target::Codex,
            Target::Codex => Target::OpenCode,
            Target::OpenCode => Target::Copilot,
            Target::Copilot => Target::Antigravity,
            Target::Antigravity => Target::All,
        }
    }
}

/// Un pane partito con l'impronta `started` (agente e impronta) è da riavviare se l'impronta
/// attuale per quell'agente è diversa. Senza impronta (shell, sandbox) mai.
pub fn outdated(started: Option<(Target, u64)>, current: impl Fn(Target) -> u64) -> bool {
    started.is_some_and(|(t, fp)| current(t) != fp)
}

fn yes() -> bool {
    true
}

/// Una variabile d'ambiente.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct EnvVar {
    pub name: String,
    /// Valore in chiaro. Per i segreti sta solo in memoria: nel file non viene mai scritto.
    pub value: String,
    pub target: Target,
    /// Valore segreto: cifrato nel file, nascosto nell'interfaccia, escluso da [`to_line`].
    pub secret: bool,
    #[serde(default = "yes")]
    pub enabled: bool,
    /// Valore cifrato (base64 del blob DPAPI) com'è nel file; solo per i segreti.
    pub sealed: Option<String>,
    /// Non decifrabile (altro utente o altra macchina): resta in elenco ma disattivata. Non salvato.
    #[serde(skip)]
    pub broken: bool,
}

impl EnvVar {
    pub fn new(name: &str, value: &str) -> Self {
        Self { name: name.into(), value: value.into(), enabled: true, ..Self::default() }
    }
}

impl Serialize for EnvVar {
    /// Un segreto non scrive mai `value`, qualunque sia il chiamante.
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let mut st = s.serialize_struct("EnvVar", 6)?;
        st.serialize_field("name", &self.name)?;
        if !self.secret {
            st.serialize_field("value", &self.value)?;
        }
        if self.target != Target::All {
            st.serialize_field("target", &self.target)?;
        }
        if self.secret {
            st.serialize_field("secret", &true)?;
        }
        if !self.enabled {
            st.serialize_field("enabled", &false)?;
        }
        if self.secret && let Some(x) = &self.sealed {
            st.serialize_field("sealed", x)?;
        }
        st.end()
    }
}

/// Profilo con nome: un insieme di variabili che si attiva al posto di un altro.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Profile {
    pub name: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub vars: Vec<EnvVar>,
}

/// Sezione `[agent_env]`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AgentEnv {
    /// Profilo attivo (nome in `profiles`); `None` = solo le variabili comuni.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub active: Option<String>,
    /// Variabili comuni a tutti i profili (`[[agent_env.vars]]`).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub vars: Vec<EnvVar>,
    /// Profili (`[[agent_env.profiles]]`).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub profiles: Vec<Profile>,
}

fn same_name(a: &str, b: &str) -> bool {
    a.eq_ignore_ascii_case(b)
}

/// Espande `${NOME}`: prima fra le variabili già risolte, poi nel sistema; ignota → vuota.
/// Un `${` senza chiusura resta com'è.
fn expand(value: &str, lookup: &dyn Fn(&str) -> Option<String>) -> String {
    let mut out = String::with_capacity(value.len());
    let mut rest = value;
    while let Some(i) = rest.find("${") {
        let Some(j) = rest[i + 2..].find('}') else { break };
        out.push_str(&rest[..i]);
        out.push_str(&lookup(&rest[i + 2..i + 2 + j]).unwrap_or_default());
        rest = &rest[i + 3 + j..];
    }
    out.push_str(rest);
    out
}

/// Prima riga (tag) del blocco che presenta le variabili al modello: chi rilegge un transcript lo
/// riconosce e non lo mostra come parole dell'utente.
pub const CONTEXT_TAG: &str = "<spritzer-env>";

/// Variabile d'ambiente del processo (per `resolve`).
pub fn process_env(name: &str) -> Option<String> {
    std::env::var_os(name).map(|v| v.to_string_lossy().into_owned())
}

impl AgentEnv {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    pub fn profile(&self, name: &str) -> Option<&Profile> {
        self.profiles.iter().find(|p| p.name == name)
    }

    pub fn active_profile(&self) -> Option<&Profile> {
        self.active.as_deref().and_then(|n| self.profile(n))
    }

    pub fn active_profile_mut(&mut self) -> Option<&mut Profile> {
        let name = self.active.clone()?;
        self.profiles.iter_mut().find(|p| p.name == name)
    }

    /// Variabili in uso (comuni e del profilo attivo, attive e con nome, contate una volta per nome).
    pub fn active_count(&self) -> usize {
        let mut names: Vec<&str> = Vec::new();
        let layers = std::iter::once(&self.vars).chain(self.active_profile().map(|p| &p.vars));
        for v in layers.flatten().filter(|v| v.enabled && !v.broken && !v.name.is_empty()) {
            if !names.iter().any(|n| same_name(n, &v.name)) {
                names.push(&v.name);
            }
        }
        names.len()
    }

    /// Testo del pulsante della barra delle tab: `$env`, `$env 3` (variabili in uso) o
    /// `$env dev` (profilo attivo, accorciato).
    pub fn button_label(&self) -> String {
        if let Some(p) = self.active_profile() {
            let name: String = if p.name.chars().count() > 12 { format!("{}…", p.name.chars().take(11).collect::<String>()) } else { p.name.clone() };
            return format!("$env {name}");
        }
        match self.active_count() {
            0 => "$env".into(),
            n => format!("$env {n}"),
        }
    }

    /// Nome libero per un nuovo profilo (`profilo`, `profilo 2`…).
    pub fn free_profile_name(&self, base: &str) -> String {
        (1..).map(|i| if i == 1 { base.to_string() } else { format!("{base} {i}") }).find(|n| self.profile(n).is_none()).unwrap_or_default()
    }

    /// Ciò che una conversazione con `agent` deve sapere delle sue variabili: i nomi, e i valori di
    /// quelle non segrete (un segreto resta solo nell'ambiente del processo). `None` senza variabili.
    pub fn context_for(&self, agent: Target, lookup: &dyn Fn(&str) -> Option<String>) -> Option<String> {
        let secret: Vec<&str> = self.picked_for(agent).iter().filter(|v| v.secret).map(|v| v.name.as_str()).collect();
        let lines: Vec<String> = self
            .resolve(agent, lookup)
            .into_iter()
            .map(|(name, value)| {
                if secret.iter().any(|s| same_name(s, &name)) {
                    format!("{name} (secret: value only in the environment, never print it)")
                } else {
                    format!("{name}={value}")
                }
            })
            .collect();
        if lines.is_empty() {
            return None;
        }
        Some(format!(
            "{CONTEXT_TAG}\nEnvironment variables the user set for this conversation. The commands you run inherit them.\n{}\n</spritzer-env>",
            lines.join("\n")
        ))
    }

    /// Variabili che vincono per `agent` (attive, decifrate, col bersaglio giusto, il profilo
    /// attivo sulle comuni), in ordine.
    fn picked_for(&self, agent: Target) -> Vec<&EnvVar> {
        let mut picked: Vec<&EnvVar> = Vec::new();
        let layers = std::iter::once(&self.vars).chain(self.active_profile().map(|p| &p.vars));
        for v in layers.flatten() {
            if !v.enabled || v.broken || !v.target.matches(agent) || v.name.is_empty() {
                continue;
            }
            match picked.iter().position(|p| same_name(&p.name, &v.name)) {
                Some(i) => picked[i] = v,
                None => picked.push(v),
            }
        }
        picked
    }

    /// Variabili `(nome, valore)` da aggiungere all'ambiente di `agent`, in ordine: solo quelle
    /// attive, decifrate e con bersaglio giusto; il profilo attivo vince sulle comuni; i valori di
    /// spritzer vincono su quelli di sistema. `system_env` cerca una variabile di sistema (es.
    /// [`process_env`]). I nomi si confrontano senza badare alle maiuscole.
    pub fn resolve(&self, agent: Target, system_env: &dyn Fn(&str) -> Option<String>) -> Vec<(String, String)> {
        let mut out: Vec<(String, String)> = Vec::new();
        for v in self.picked_for(agent) {
            let value = expand(&v.value, &|n| {
                out.iter().find(|(k, _)| same_name(k, n)).map(|(_, x)| x.clone()).or_else(|| system_env(n))
            });
            out.push((v.name.clone(), value));
        }
        out
    }

    /// Valori dei segreti noti (`secret`, attivi, non rotti, non vuoti) con il nome della variabile
    /// come etichetta: si considerano le variabili in uso per tutti gli agenti (profilo attivo
    /// compreso, `${}` espanso) e si tolgono i duplicati per nome/valore. Da passare
    /// all'oscuramento (`entity::prompt::secret`); i valori restano solo in memoria.
    pub fn secret_values(&self) -> Vec<(String, String)> {
        let mut out: Vec<(String, String)> = Vec::new();
        for agent in Target::AGENTS {
            let mut resolved: Vec<(String, String)> = Vec::new();
            for v in self.picked_for(agent) {
                let value = expand(&v.value, &|n| {
                    resolved.iter().find(|(k, _)| same_name(k, n)).map(|(_, x)| x.clone()).or_else(|| process_env(n))
                });
                if v.secret && !value.is_empty() && !out.iter().any(|(k, x)| same_name(k, &v.name) && *x == value) {
                    out.push((v.name.clone(), value.clone()));
                }
                resolved.push((v.name.clone(), value));
            }
        }
        out
    }

    /// Impronta (FNV-1a a 64 bit, stabile) dell'ambiente risolto per `agent`.
    pub fn fingerprint(&self, agent: Target, system_env: &dyn Fn(&str) -> Option<String>) -> u64 {
        fingerprint_of(&self.resolve(agent, system_env))
    }

    fn all_vars_mut(&mut self) -> impl Iterator<Item = &mut EnvVar> {
        self.vars.iter_mut().chain(self.profiles.iter_mut().flat_map(|p| p.vars.iter_mut()))
    }
}

/// Impronta di un ambiente già risolto (nomi senza badare alle maiuscole, indipendente dall'ordine).
pub fn fingerprint_of(resolved: &[(String, String)]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    let mut eat = |bytes: &[u8]| {
        for b in bytes {
            h ^= *b as u64;
            h = h.wrapping_mul(0x0000_0100_0000_01b3);
        }
        h ^= 0xff; // separatore
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    };
    // L'ordine non conta: l'insieme risolto è lo stesso (le `${}` sono già espanse).
    let mut sorted: Vec<(String, &String)> = resolved.iter().map(|(k, v)| (k.to_ascii_uppercase(), v)).collect();
    sorted.sort();
    for (k, v) in sorted {
        eat(k.as_bytes());
        eat(v.as_bytes());
    }
    h
}

// ---------------------------------------------------------------------------------------------
// Validazione

/// Nome valido: non vuoto, senza `=` né NUL.
pub fn valid_name(name: &str) -> bool {
    !name.is_empty() && !name.contains('=') && !name.contains('\0')
}

/// Nomi (senza badare alle maiuscole) presenti più volte con bersagli che si sovrappongono:
/// ne vincerebbe solo una. Ogni nome è riportato una volta, come scritto la prima volta.
pub fn duplicates(vars: &[EnvVar]) -> Vec<String> {
    let mut dups: Vec<String> = Vec::new();
    for (i, a) in vars.iter().enumerate() {
        let twice = vars[i + 1..].iter().any(|b| same_name(&a.name, &b.name) && a.target.overlaps(b.target));
        if twice && !dups.iter().any(|d| same_name(d, &a.name)) {
            dups.push(a.name.clone());
        }
    }
    dups
}

// ---------------------------------------------------------------------------------------------
// Riga stile IntelliJ e file .env

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ErrorKind {
    /// Manca il `=`.
    NoEquals,
    /// Nome vuoto.
    EmptyName,
    /// Nome con caratteri non ammessi.
    InvalidName,
    /// Virgolette non chiuse (solo `.env`).
    Unterminated,
}

/// Elemento scartato: `pos` è il numero (da 1) dell'elemento della riga o della riga del file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParseError {
    pub pos: usize,
    pub text: String,
    pub kind: ErrorKind,
}

fn check_name(name: &str) -> Option<ErrorKind> {
    if name.is_empty() {
        Some(ErrorKind::EmptyName)
    } else if !valid_name(name) {
        Some(ErrorKind::InvalidName)
    } else {
        None
    }
}

type Parsed = (Vec<(String, String)>, Vec<ParseError>);

/// Legge `NOME=valore;ALTRO=valore`: `;` separa, il primo `=` divide nome e valore (altri `=`
/// restano nel valore), `\;` e `\\` sono `;` e `\` letterali (un `\` altrove resta com'è, così i
/// percorsi Windows non vanno raddoppiati). Spazi attorno ai nomi tolti; elementi vuoti ignorati.
pub fn parse_line(line: &str) -> Parsed {
    let mut items: Vec<String> = vec![String::new()];
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\\' if matches!(chars.peek(), Some(';') | Some('\\')) => items.last_mut().unwrap().push(chars.next().unwrap()),
            ';' => items.push(String::new()),
            _ => items.last_mut().unwrap().push(c),
        }
    }
    let (mut ok, mut errs) = (Vec::new(), Vec::new());
    for (i, item) in items.iter().enumerate() {
        if item.trim().is_empty() {
            continue;
        }
        let Some((n, v)) = item.split_once('=') else {
            errs.push(ParseError { pos: i + 1, text: item.trim().into(), kind: ErrorKind::NoEquals });
            continue;
        };
        let n = n.trim();
        match check_name(n) {
            Some(kind) => errs.push(ParseError { pos: i + 1, text: item.trim().into(), kind }),
            None => ok.push((n.to_string(), v.to_string())),
        }
    }
    (ok, errs)
}

/// Inverso di [`parse_line`]: le variabili non segrete, separate da `;` (ordine dell'elenco).
pub fn to_line(vars: &[EnvVar]) -> String {
    let esc = |s: &str| s.replace('\\', "\\\\").replace(';', "\\;");
    vars.iter().filter(|v| !v.secret).map(|v| format!("{}={}", v.name, esc(&v.value))).collect::<Vec<_>>().join(";")
}

/// Legge un file `.env`: `NOME=valore`, `export NOME=valore`, commenti `#`, righe vuote, valori fra
/// apici singoli (letterali) o doppi (con `\n`, `\t`, `\r`, `\"`, `\\`); senza apici, un ` #` inizia un commento.
pub fn parse_dotenv(text: &str) -> Parsed {
    let (mut ok, mut errs) = (Vec::new(), Vec::new());
    let text = text.strip_prefix('\u{feff}').unwrap_or(text); // BOM
    for (i, raw) in text.lines().enumerate() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let line = line.strip_prefix("export ").map(str::trim_start).unwrap_or(line);
        let pos = i + 1;
        let Some((n, v)) = line.split_once('=') else {
            errs.push(ParseError { pos, text: line.into(), kind: ErrorKind::NoEquals });
            continue;
        };
        let n = n.trim();
        if let Some(kind) = check_name(n) {
            errs.push(ParseError { pos, text: line.into(), kind });
            continue;
        }
        let v = v.trim();
        let value = if let Some(body) = v.strip_prefix('"') {
            let mut s = String::new();
            let mut closed = false;
            let mut it = body.chars();
            while let Some(c) = it.next() {
                match c {
                    '"' => {
                        closed = true;
                        break;
                    }
                    '\\' => match it.next() {
                        Some('n') => s.push('\n'),
                        Some('t') => s.push('\t'),
                        Some('r') => s.push('\r'),
                        Some('"') => s.push('"'),
                        Some('\\') => s.push('\\'),
                        Some(o) => {
                            s.push('\\');
                            s.push(o);
                        }
                        None => s.push('\\'),
                    },
                    _ => s.push(c),
                }
            }
            if !closed {
                errs.push(ParseError { pos, text: line.into(), kind: ErrorKind::Unterminated });
                continue;
            }
            s
        } else if let Some(body) = v.strip_prefix('\'') {
            match body.find('\'') {
                Some(j) => body[..j].to_string(),
                None => {
                    errs.push(ParseError { pos, text: line.into(), kind: ErrorKind::Unterminated });
                    continue;
                }
            }
        } else {
            let cut = v.match_indices('#').find(|(j, _)| *j == 0 || v[..*j].ends_with(char::is_whitespace)).map(|(j, _)| j);
            v[..cut.unwrap_or(v.len())].trim_end().to_string()
        };
        ok.push((n.to_string(), value));
    }
    (ok, errs)
}

/// Aggiunge o aggiorna per nome (senza badare alle maiuscole): una variabile esistente cambia solo
/// il valore (e torna non rotta); le nuove sono attive, per tutti gli agenti. Ritorna `(aggiunte, aggiornate)`.
pub fn merge_by_name(list: &mut Vec<EnvVar>, items: &[(String, String)]) -> (usize, usize) {
    let (mut added, mut updated) = (0, 0);
    for (n, v) in items {
        match list.iter_mut().find(|e| same_name(&e.name, n)) {
            Some(e) => {
                e.value = v.clone();
                e.broken = false;
                updated += 1;
            }
            None => {
                list.push(EnvVar::new(n, v));
                added += 1;
            }
        }
    }
    (added, updated)
}

// ---------------------------------------------------------------------------------------------
// Segreti

type CipherFn = fn(&str) -> Option<String>;

struct Cipher {
    seal: CipherFn,
    unseal: CipherFn,
}

static CIPHER: OnceLock<Cipher> = OnceLock::new();

/// Registra come cifrare (`seal`: chiaro → testo cifrato) e decifrare (`unseal`) i segreti. Va
/// chiamata prima di `Config::load` (la fa `control::app::run`, con DPAPI di `platform::dpapi`).
pub fn register_cipher(seal: CipherFn, unseal: CipherFn) {
    let _ = CIPHER.set(Cipher { seal, unseal });
}

/// Cifra i segreti: `sealed` = `seal(value)` se c'è un valore; se `seal` fallisce, `sealed` resta
/// com'era. Un segreto svuotato (non rotto) perde il vecchio `sealed`, che altrimenti riporterebbe
/// in vita il valore cancellato; uno rotto lo conserva (il blob è ancora di qualcun altro).
pub fn seal_all(env: &mut AgentEnv, seal: &dyn Fn(&str) -> Option<String>) {
    for v in env.all_vars_mut().filter(|v| v.secret && !v.broken) {
        if v.value.is_empty() {
            v.sealed = None;
        } else if let Some(x) = seal(&v.value) {
            v.sealed = Some(x);
        }
    }
}

/// Decifra i segreti in `value`. Se non riesce (altro utente o macchina) la variabile resta in
/// elenco ma disattivata e `broken`. Un segreto senza `sealed` e senza valore resta com'è.
pub fn unseal_all(env: &mut AgentEnv, unseal: &dyn Fn(&str) -> Option<String>) {
    for v in env.all_vars_mut().filter(|v| v.secret) {
        let Some(s) = &v.sealed else { continue };
        match unseal(s) {
            Some(plain) => {
                v.value = plain;
                v.broken = false;
            }
            None => {
                v.value.clear();
                v.broken = true;
                v.enabled = false;
            }
        }
    }
}

/// [`seal_all`] con la cifratura registrata; senza, i `sealed` esistenti restano.
pub fn seal_registered(env: &mut AgentEnv) {
    if let Some(c) = CIPHER.get() {
        seal_all(env, &c.seal);
    }
}

/// [`unseal_all`] con la cifratura registrata; senza, i segreti risultano rotti.
pub fn unseal_registered(env: &mut AgentEnv) {
    unseal_all(env, &|s| CIPHER.get().and_then(|c| (c.unseal)(s)));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sys(n: &str) -> Option<String> {
        match n.to_ascii_uppercase().as_str() {
            "PATH" => Some("C:\\win".into()),
            "HOME" => Some("h".into()),
            _ => None,
        }
    }

    fn var(n: &str, v: &str, t: Target) -> EnvVar {
        EnvVar { target: t, ..EnvVar::new(n, v) }
    }

    #[test]
    fn context_lists_names_and_hides_secrets() {
        let env = AgentEnv {
            vars: vec![EnvVar::new("API_URL", "https://x"), EnvVar { secret: true, ..EnvVar::new("TOKEN", "pw123") }, EnvVar { target: Target::Codex, ..EnvVar::new("ONLY_CODEX", "1") }],
            ..AgentEnv::default()
        };
        let text = env.context_for(Target::Claude, &|_| None).unwrap();
        assert!(text.starts_with(CONTEXT_TAG) && text.contains("API_URL=https://x") && text.contains("TOKEN (secret"), "{text}");
        assert!(!text.contains("pw123") && !text.contains("ONLY_CODEX"), "{text}");
        assert_eq!(AgentEnv::default().context_for(Target::Claude, &|_| None), None);
    }

    #[test]
    fn resolve_targets_profiles_and_expansion() {
        let mut e = AgentEnv::default();
        e.vars = vec![
            var("A", "common", Target::All),
            var("Path", "C:\\tools;${PATH}", Target::Claude),
            var("ONLY_CODEX", "x", Target::Codex),
            EnvVar { enabled: false, ..var("OFF", "x", Target::All) },
            var("U", "[${NOPE}]", Target::All),
        ];
        e.profiles = vec![Profile { name: "work".into(), vars: vec![var("a", "prof", Target::All), var("B", "${A}-b", Target::All)] }];
        let r = e.resolve(Target::Claude, &sys);
        assert_eq!(
            r,
            vec![("A".to_string(), "common".to_string()), ("Path".into(), "C:\\tools;C:\\win".into()), ("U".into(), "[]".into())]
        );
        e.active = Some("work".into());
        let r = e.resolve(Target::Claude, &sys);
        assert_eq!(
            r,
            vec![
                ("a".to_string(), "prof".to_string()),
                ("Path".into(), "C:\\tools;C:\\win".into()),
                ("U".into(), "[]".into()),
                ("B".into(), "prof-b".into()),
            ]
        );
        assert_eq!(e.resolve(Target::Codex, &sys).iter().map(|(k, _)| k.as_str()).collect::<Vec<_>>(), ["a", "ONLY_CODEX", "U", "B"]);
    }

    #[test]
    fn fingerprint_changes_with_values_only() {
        let mut e = AgentEnv::default();
        e.vars = vec![var("A", "1", Target::Claude)];
        let f = e.fingerprint(Target::Claude, &sys);
        assert_eq!(f, e.fingerprint(Target::Claude, &sys));
        assert_ne!(f, e.fingerprint(Target::Codex, &sys));
        e.vars[0].value = "2".into();
        assert_ne!(f, e.fingerprint(Target::Claude, &sys));
        assert_eq!(fingerprint_of(&[("a".into(), "1".into())]), fingerprint_of(&[("A".into(), "1".into())]));
    }

    #[test]
    fn validation() {
        assert!(valid_name("A_1"));
        assert!(!valid_name("") && !valid_name("A=B") && !valid_name("A\0"));
        let v = vec![var("x", "1", Target::All), var("X", "2", Target::Claude), var("y", "1", Target::Codex), var("Y", "1", Target::Claude)];
        assert_eq!(duplicates(&v), ["x"]);
    }

    #[test]
    fn line_parse_and_roundtrip() {
        let (ok, errs) = parse_line(" A = 1 ; B=x=y;C=a\\;b;D=C:\\tools\\\\;;E;=v;F=");
        assert_eq!(
            ok,
            vec![
                ("A".to_string(), " 1 ".to_string()),
                ("B".into(), "x=y".into()),
                ("C".into(), "a;b".into()),
                ("D".into(), "C:\\tools\\".into()),
                ("F".into(), "".into()),
            ]
        );
        assert_eq!(errs.iter().map(|e| (e.pos, e.kind)).collect::<Vec<_>>(), [(6, ErrorKind::NoEquals), (7, ErrorKind::EmptyName)]);
        let vars = vec![EnvVar::new("P", "C:\\a\\;b;c=d"), EnvVar { secret: true, ..EnvVar::new("S", "pw") }, EnvVar::new("Q", "")];
        let line = to_line(&vars);
        assert!(!line.contains("pw") && !line.contains("S="));
        let (back, errs) = parse_line(&line);
        assert!(errs.is_empty());
        assert_eq!(back, vec![("P".to_string(), "C:\\a\\;b;c=d".to_string()), ("Q".into(), "".into())]);
    }

    #[test]
    fn dotenv() {
        let text = "# c\n\nA=1\nexport B = two words # note\nC=\"l1\\nl2 \\\"q\\\" # no\"\nD='a\\nb' tail\nE=x#y\nBAD\n=v\nF=\"open\n";
        let (ok, errs) = parse_dotenv(text);
        assert_eq!(
            ok,
            vec![
                ("A".to_string(), "1".to_string()),
                ("B".into(), "two words".into()),
                ("C".into(), "l1\nl2 \"q\" # no".into()),
                ("D".into(), "a\\nb".into()),
                ("E".into(), "x#y".into()),
            ]
        );
        assert_eq!(
            errs.iter().map(|e| (e.pos, e.kind)).collect::<Vec<_>>(),
            [(8, ErrorKind::NoEquals), (9, ErrorKind::EmptyName), (10, ErrorKind::Unterminated)]
        );
    }

    #[test]
    fn merge_adds_or_updates() {
        let mut l = vec![EnvVar { target: Target::Codex, enabled: false, ..EnvVar::new("A", "old") }];
        let r = merge_by_name(&mut l, &[("a".into(), "new".into()), ("B".into(), "b".into())]);
        assert_eq!(r, (1, 1));
        assert_eq!((l[0].value.as_str(), l[0].target, l[0].enabled), ("new", Target::Codex, false));
        assert_eq!((l[1].name.as_str(), l[1].enabled), ("B", true));
    }

    fn fake_seal(s: &str) -> Option<String> {
        Some(format!("enc:{}", s.chars().rev().collect::<String>()))
    }
    fn fake_unseal(s: &str) -> Option<String> {
        s.strip_prefix("enc:").map(|x| x.chars().rev().collect())
    }

    #[test]
    fn secrets_never_serialized_in_clear_and_break_when_unreadable() {
        let mut e = AgentEnv::default();
        e.vars = vec![EnvVar { secret: true, ..var("KEY", "hunter2", Target::Claude) }, var("PLAIN", "v", Target::All)];
        seal_all(&mut e, &fake_seal);
        let text = toml::to_string_pretty(&e).unwrap();
        assert!(!text.contains("hunter2") && text.contains("enc:2retnuh") && text.contains("v"));
        let mut back: AgentEnv = toml::from_str(&text).unwrap();
        assert_eq!(back.vars[0].value, "");
        unseal_all(&mut back, &fake_unseal);
        assert_eq!(back, e);
        // Altro utente: non decifrabile.
        let mut other: AgentEnv = toml::from_str(&text.replace("enc:", "xx:")).unwrap();
        unseal_all(&mut other, &fake_unseal);
        assert!(other.vars[0].broken && !other.vars[0].enabled);
        assert!(other.resolve(Target::Claude, &sys).iter().all(|(k, _)| k != "KEY"));
        // E se si salva così, il blob originale resta.
        seal_all(&mut other, &fake_seal);
        assert!(toml::to_string_pretty(&other).unwrap().contains("xx:2retnuh"));
    }

    #[test]
    fn targets_labels_and_outdated() {
        assert_eq!(Target::from_app("claude-code"), Some(Target::Claude));
        assert_eq!(Target::from_app("opencode"), Some(Target::OpenCode));
        assert_eq!(Target::from_app("pwsh"), None);
        assert_eq!(Target::from_app("antigravity"), Some(Target::Antigravity));
        assert_eq!(Target::from_app("agy"), Some(Target::Antigravity));
        assert_eq!((Target::Antigravity.agent_key(), Target::Antigravity.label()), ("antigravity", "Antigravity"));
        assert!(Target::AGENTS.contains(&Target::Antigravity));
        assert_eq!((Target::Copilot.next(), Target::Antigravity.next()), (Target::Antigravity, Target::All));
        let mut t = Target::All;
        for _ in 0..6 {
            t = t.next();
        }
        assert_eq!(t, Target::All);
        assert_eq!(Target::Codex.agent_key(), "codex");
        let cur = |t: Target| if t == Target::Claude { 7 } else { 1 };
        assert!(!outdated(None, cur));
        assert!(!outdated(Some((Target::Claude, 7)), cur));
        assert!(outdated(Some((Target::Claude, 1)), cur));
        assert!(!outdated(Some((Target::Codex, 1)), cur));
    }

    #[test]
    fn button_label_and_counts() {
        let mut e = AgentEnv::default();
        assert_eq!(e.button_label(), "$env");
        e.vars = vec![var("A", "1", Target::All), var("a", "2", Target::Claude), EnvVar { enabled: false, ..var("B", "x", Target::All) }];
        assert_eq!(e.button_label(), "$env 1");
        e.profiles = vec![Profile { name: "sviluppo-lungo-nome".into(), vars: vec![var("C", "3", Target::All)] }];
        e.active = Some("sviluppo-lungo-nome".into());
        assert_eq!(e.active_count(), 2);
        assert_eq!(e.button_label(), "$env sviluppo-lu…");
        assert_eq!(e.free_profile_name("profilo"), "profilo");
        e.profiles.push(Profile { name: "profilo".into(), vars: vec![] });
        assert_eq!(e.free_profile_name("profilo"), "profilo 2");
        e.active_profile_mut().unwrap().vars.clear();
        assert_eq!(e.active_count(), 1);
    }

    #[test]
    fn expansion_edge_cases() {
        let mut e = AgentEnv::default();
        e.vars = vec![
            var("PATH", "C:\\x;${PATH}", Target::All),
            var("U", "a${NOPE}b", Target::All),
            var("OPEN", "x${PATH", Target::All),
            var("CI", "${path}|${Path}", Target::All),
            var("EMPTY", "${}", Target::All),
            var("TWO", "${HOME}${HOME}", Target::All),
        ];
        let r: std::collections::HashMap<_, _> = e.resolve(Target::Claude, &sys).into_iter().collect();
        assert_eq!(r["PATH"], "C:\\x;C:\\win");
        assert_eq!(r["U"], "ab");
        assert_eq!(r["OPEN"], "x${PATH");
        assert_eq!(r["CI"], "C:\\x;C:\\win|C:\\x;C:\\win");
        assert_eq!(r["EMPTY"], "");
        assert_eq!(r["TWO"], "hh");
    }

    #[test]
    fn resolve_filters() {
        let mut e = AgentEnv::default();
        e.vars = vec![
            var("A", "common", Target::All),
            EnvVar { broken: true, ..var("BRK", "x", Target::All) },
            var("", "noname", Target::All),
            var("CL", "1", Target::Claude),
        ];
        e.profiles = vec![Profile { name: "p".into(), vars: vec![EnvVar { enabled: false, ..var("A", "prof", Target::All) }, var("a", "cx", Target::Codex)] }];
        e.active = Some("p".into());
        // Una variabile disattivata del profilo non scavalca la comune.
        assert_eq!(e.resolve(Target::Claude, &sys), vec![("A".to_string(), "common".to_string()), ("CL".into(), "1".into())]);
        assert_eq!(e.resolve(Target::Codex, &sys), vec![("a".to_string(), "cx".to_string())]);
        // Profilo attivo inesistente: solo le comuni.
        e.active = Some("nope".into());
        assert_eq!(e.resolve(Target::Copilot, &sys), vec![("A".to_string(), "common".to_string())]);
    }

    #[test]
    fn fingerprint_order_independent() {
        let a = [("A".to_string(), "1".to_string()), ("B".into(), "2".into())];
        let b = [("b".to_string(), "2".to_string()), ("a".into(), "1".into())];
        assert_eq!(fingerprint_of(&a), fingerprint_of(&b));
        assert_ne!(fingerprint_of(&a), fingerprint_of(&[("A".to_string(), "12".to_string())]));
        let x = [("A".to_string(), "1".to_string()), ("B".into(), "".into())];
        let y = [("A".to_string(), "".to_string()), ("B".into(), "1".into())];
        assert_ne!(fingerprint_of(&x), fingerprint_of(&y));
    }

    #[test]
    fn dotenv_bom_crlf() {
        let (ok, errs) = parse_dotenv("\u{feff}A=1\r\n# c\r\n\r\nexport   B=\"x\"\r\nC='y'\r\n  D = 4  \r\nF=\"a\\\\b\"\r\n");
        assert!(errs.is_empty(), "{errs:?}");
        assert_eq!(
            ok,
            vec![
                ("A".to_string(), "1".to_string()),
                ("B".into(), "x".into()),
                ("C".into(), "y".into()),
                ("D".into(), "4".into()),
                ("F".into(), "a\\b".into()),
            ]
        );
        let (ok, errs) = parse_dotenv("EMPTY=\nQ=\"\"\nR=# solo commento\nexport\nBAD NAME=1\n");
        assert_eq!(ok, vec![("EMPTY".to_string(), "".to_string()), ("Q".into(), "".into()), ("R".into(), "".into()), ("BAD NAME".into(), "1".into())]);
        assert_eq!(errs.iter().map(|e| e.kind).collect::<Vec<_>>(), [ErrorKind::NoEquals]);
    }

    #[test]
    fn line_roundtrip_hard_values() {
        let vals = ["C:\\Program Files\\x\\", "a\\;b", "\\\\", ";", "=", "a=b=c", "", "\\", "x;\\;y"];
        let vars: Vec<EnvVar> = vals.iter().enumerate().map(|(i, v)| EnvVar::new(&format!("V{i}"), v)).collect();
        let (back, errs) = parse_line(&to_line(&vars));
        assert!(errs.is_empty());
        assert_eq!(back.iter().map(|(_, v)| v.as_str()).collect::<Vec<_>>(), vals);
        // Percorso Windows semplice letto senza raddoppiare.
        assert_eq!(parse_line("P=C:\\a\\b;Q=1").0, vec![("P".to_string(), "C:\\a\\b".to_string()), ("Q".into(), "1".into())]);
        let (ok, errs) = parse_line("A\0B=1;N=A=B");
        assert_eq!((ok.len(), errs[0].kind), (1, ErrorKind::InvalidName));
    }

    #[test]
    fn secret_toml_and_sealing_edge_cases() {
        let mut e = AgentEnv::default();
        e.vars = vec![EnvVar { secret: true, ..var("S", "pw1", Target::All) }];
        e.profiles = vec![Profile { name: "p".into(), vars: vec![EnvVar { secret: true, ..var("T", "pw2\"quoted\"", Target::Codex) }] }];
        // Anche senza sealing il chiaro non esce mai.
        let t = toml::to_string_pretty(&e).unwrap();
        assert!(!t.contains("pw1") && !t.contains("pw2"));
        seal_all(&mut e, &fake_seal);
        let t = toml::to_string_pretty(&e).unwrap();
        assert!(!t.contains("pw1") && !t.contains("pw2") && t.contains("sealed"));
        let mut back: AgentEnv = toml::from_str(&t).unwrap();
        unseal_all(&mut back, &fake_unseal);
        assert_eq!(back, e);
        // Un seal che fallisce lascia il blob.
        let sealed = e.profiles[0].vars[0].sealed.clone();
        e.profiles[0].vars[0].value = "new".into();
        seal_all(&mut e, &|_| None);
        assert_eq!(e.profiles[0].vars[0].sealed, sealed);
        // Non segreto: sealed mai scritto.
        let v = EnvVar { sealed: Some("zzz".into()), ..EnvVar::new("N", "1") };
        assert!(!toml::to_string(&v).unwrap().contains("zzz"));
        // Rotto nel profilo: resta rotto, disattivato, col blob; target ed enabled sopravvivono al giro.
        let mut o: AgentEnv = toml::from_str(&t.replace("enc:", "bad:")).unwrap();
        unseal_all(&mut o, &fake_unseal);
        assert!(o.profiles[0].vars[0].broken && !o.profiles[0].vars[0].enabled && o.profiles[0].vars[0].value.is_empty());
        seal_all(&mut o, &fake_seal);
        assert!(o.profiles[0].vars[0].sealed.as_deref().unwrap().starts_with("bad:"));
        let o2: AgentEnv = toml::from_str(&toml::to_string(&o).unwrap()).unwrap();
        assert!(!o2.profiles[0].vars[0].enabled && o2.profiles[0].vars[0].target == Target::Codex);
        // Segreto svuotato: il vecchio blob non lo riporta in vita.
        e.vars[0].value.clear();
        seal_all(&mut e, &fake_seal);
        assert_eq!(e.vars[0].sealed, None);
    }

    #[test]
    fn merge_secret_and_broken() {
        let mut l = vec![EnvVar { broken: true, secret: true, ..EnvVar::new("K", "") }];
        assert_eq!(merge_by_name(&mut l, &[("k".into(), "v".into()), ("k".into(), "w".into())]), (0, 2));
        assert_eq!((l[0].value.as_str(), l[0].broken), ("w", false));
    }

    #[test]
    fn secret_values_only_effective_enabled_secrets() {
        let mut e = AgentEnv::default();
        e.vars = vec![
            EnvVar { secret: true, ..var("DB_PASSWORD", "estate2024", Target::All) },
            EnvVar { enabled: false, secret: true, ..var("DISABLED_SECRET", "dis", Target::All) },
            EnvVar { broken: true, secret: true, ..var("BROKEN_SECRET", "brk", Target::All) },
            EnvVar { secret: false, ..var("PLAIN", "plain", Target::All) },
            EnvVar { secret: true, ..var("EMPTY_SECRET", "", Target::All) },
        ];
        e.profiles = vec![Profile {
            name: "dev".into(),
            vars: vec![
                EnvVar { secret: true, ..var("db_password", "profilo123", Target::All) },
                EnvVar { secret: true, ..var("TOKEN", "abc${DB_PASSWORD}", Target::Codex) },
                EnvVar { secret: true, ..var("PROFILE_ONLY", "", Target::All) },
            ],
        }];
        e.active = Some("dev".into());
        let vals = e.secret_values();
        assert!(vals.contains(&("db_password".into(), "profilo123".into())));
        assert!(vals.contains(&("TOKEN".into(), "abcprofilo123".into())));
        assert!(!vals.iter().any(|(n, v)| n.eq_ignore_ascii_case("DB_PASSWORD") && v == "estate2024"));
        assert!(!vals.iter().any(|(n, _)| {
            ["PLAIN", "DISABLED_SECRET", "BROKEN_SECRET", "EMPTY_SECRET", "PROFILE_ONLY"].contains(&n.as_str())
        }));
        assert_eq!(vals.iter().filter(|(n, _)| n == "db_password").count(), 1);
    }

    #[test]
    fn antigravity_targets_in_toml() {
        let e: AgentEnv = toml::from_str("[[vars]]\nname = \"K\"\nvalue = \"1\"\ntarget = \"antigravity\"\n").unwrap();
        assert_eq!(e.vars[0].target, Target::Antigravity);
        assert_eq!(e.resolve(Target::Antigravity, &sys), vec![("K".to_string(), "1".to_string())]);
        assert!(e.resolve(Target::Claude, &sys).is_empty());
    }

    #[test]
    fn old_config_without_section_loads() {
        let c: AgentEnv = toml::from_str("").unwrap();
        assert!(c.is_default());
        assert!(!toml::to_string_pretty(&c).unwrap().contains("vars"));
    }
}
