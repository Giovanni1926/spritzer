//! Impostazioni utente in `%APPDATA%\spritzer\config.toml` (modificabili anche a mano).

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::Duration;

use crate::entity::agent_env::AgentEnv;
use crate::entity::chat::Engine;
use crate::entity::sandbox::SandboxConfig;
use crate::entity::smallmonk::{self, DEFAULT_ENGINE, DEFAULT_MODEL};
use crate::entity::sql::SqlConfig;
use crate::entity::ssh::SshConfig;
use crate::entity::text::encoding::Encoding;

/// Frazione predefinita della larghezza (pane + pannello) data all'editor.
pub const DEFAULT_EDITOR_FRAC: f32 = 0.45;
/// Larghezza predefinita della colonna di sinistra (DIP).
pub const DEFAULT_SIDEBAR_W: f32 = 230.0;
/// Righe minime per proporre la finestra del prompt su un incolla lungo (predefinita).
pub const DEFAULT_PASTE_PROPOSAL_LINES: usize = 20;
/// Numero massimo di agenti paralleli proposto dalla divisione del lavoro (#168, I-34).
pub const DEFAULT_MAX_PARALLEL_AGENTS: usize = 4;
/// Contesto minimo (token) perché la finestra del prompt suggerisca una sessione nuova.
pub const DEFAULT_PROMPT_NEW_SESSION_TOKENS: u64 = 100_000;
/// Soglia predefinita sotto la quale il materiale incollato non perde dati (#214).
pub const DEFAULT_PROMPT_REDUCE_MIN_TOKENS: u64 = 1_000;
/// Allegati massimi predefiniti nella finestra del prompt.
pub const DEFAULT_PROMPT_MAX_ATTACHMENTS: usize = 10;
/// Tetto degli allegati impostabile dalla finestra del prompt.
pub const PROMPT_MAX_ATTACHMENTS_LIMIT: usize = 50;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    /// Tema dell'app (vedi `theme.rs`); un nome sconosciuto ripiega sul predefinito.
    pub theme: String,
    /// Tema del terminale: vuoto = segue `theme`; un nome sconosciuto si scarta come vuoto.
    #[serde(default, deserialize_with = "deserialize_optional_theme")]
    pub terminal_theme: String,
    /// Tema dell'editor: vuoto = segue `theme`; un nome sconosciuto si scarta come vuoto.
    #[serde(default, deserialize_with = "deserialize_optional_theme")]
    pub editor_theme: String,
    /// Tema delle conversazioni: vuoto = segue `theme`; un nome sconosciuto si scarta come vuoto.
    #[serde(default, deserialize_with = "deserialize_optional_theme")]
    pub chat_theme: String,
    /// Lingua dell'interfaccia: `it` (predefinita) o `en` (vedi src/entity/i18n.rs).
    #[serde(default = "default_language")]
    pub language: String,
    /// Controllo ortografico e grammaticale nella finestra del prompt
    /// (src/entity/prompt/spell.rs); di default attivo.
    #[serde(default = "yes")]
    pub spell_check: bool,
    /// Parole aggiunte al dizionario del controllo ortografico (in minuscolo); assente dal
    /// file se vuoto.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub spell_dictionary: Vec<String>,
    pub font_family: String,
    /// Testo dei terminali, in punti.
    pub font_size: f32,
    /// Testo delle conversazioni, in punti; 0 = come i terminali.
    pub chat_font_size: f32,
    /// Testo di editor, anteprima e visualizzatori dell'explorer: fattore sul testo dei
    /// terminali (1.0 = uguale; è lo zoom del file di Ctrl+= / Ctrl+-).
    pub editor_zoom: f32,
    /// Codifica dei file senza BOM che non sono UTF-8 valido (nome da `Encoding::name`,
    /// es. `windows-1252`); un nome sconosciuto ripiega su Windows-1252.
    pub editor_encoding: String,
    /// Grandezza delle icone dell'interfaccia (1.0 = normale).
    pub icon_scale: f32,
    /// Grandezza del testo di albero dei file, git, colonna agenti e sessioni (1.0 = normale).
    pub explorer_text_scale: f32,
    /// Suono quando un agente finisce (`done`): id da `sound::CHOICES` o percorso di un .wav.
    pub sound_done: String,
    /// Suono quando un agente attende il tuo input (`blocked`).
    pub sound_blocked: String,
    /// Suona solo se l'agente non è il pane che stai guardando (o la finestra non è in primo piano).
    pub sound_only_unfocused: bool,
    pub scrollback: usize,
    /// Cosa invia `Shift+Invio` nel terminale ([`ShiftEnter`]). Assente dal file se `auto`.
    #[serde(default, skip_serializing_if = "ShiftEnter::is_default")]
    pub shift_enter: ShiftEnter,
    /// Proposta di aprire nella finestra del prompt un incolla lungo in un pane agente (#139).
    #[serde(default = "yes")]
    pub paste_proposal: bool,
    /// Righe minime di un incolla in un pane agente perché scatti la proposta (#139).
    #[serde(default = "default_paste_proposal_lines")]
    pub paste_proposal_lines: usize,
    /// Mostra nella finestra del prompt quanto manca alla scadenza della cache (#145).
    #[serde(default = "yes")]
    pub prompt_cache_timer: bool,
    /// Contesto minimo (token) perché la finestra del prompt suggerisca una sessione nuova
    /// (#144). Predefinito 100.000.
    #[serde(default = "default_prompt_new_session_tokens")]
    pub prompt_new_session_tokens: u64,
    /// Fino a quanti token (per blocco, dopo la compattazione) log, JSON e griglie incollati nella
    /// finestra del prompt restano interi (#214). Predefinito 1.000; 0 riduce sempre.
    #[serde(default = "default_prompt_reduce_min_tokens")]
    pub prompt_reduce_min_tokens: u64,
    /// Allegati massimi ammessi nella finestra del prompt (#182). Predefinito 10.
    #[serde(default = "default_prompt_max_attachments")]
    pub prompt_max_attachments: usize,
    /// Controllo ortografico nel pannello della finestra del prompt (#191); di default attivo.
    #[serde(default = "yes")]
    pub prompt_spell_check: bool,
    /// Template del Prompt Cleaner richiamati per nome nel «Prima» (#225); di default attivi.
    /// Assente dal file quando acceso (valore predefinito).
    #[serde(default = "yes", skip_serializing_if = "is_yes")]
    pub prompt_templates: bool,
    /// Analisi della prosa del Prompt Cleaner (contrasti fra frasi, pronomi senza riferimento,
    /// ripetizioni); di default spenta e assente dal file.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub prompt_prose: bool,
    /// Cartella di un modello locale da provare per l'analisi della prosa (solo da file).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub prompt_nli_dir: String,
    /// Motore CLI dell'analista di SmallMonk (#273): `claude` (predefinito), `codex`, `opencode`,
    /// `copilot` o `antigravity`; un nome sconosciuto ripiega su Claude Code.
    #[serde(default = "default_smallmonk_engine")]
    pub smallmonk_engine: String,
    /// Modello dell'analista di SmallMonk (predefinito `haiku`); vuoto = quello dell'agente.
    #[serde(default = "default_smallmonk_model")]
    pub smallmonk_model: String,
    /// Livello di ragionamento dell'analista; vuoto = quello predefinito dell'agente.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub smallmonk_effort: String,
    /// Il «Dopo» della finestra del prompt affiancato come terza colonna (#207). Vale da 1200
    /// DIP; sotto quella larghezza torna una scheda senza perdere la scelta.
    #[serde(default)]
    pub prompt_after_pinned: bool,
    /// Barra del consumo (Claude Code / Codex) sopra la barra di stato.
    #[serde(default = "yes")]
    pub usage_bar: bool,
    /// Controllo periodico di una nuova versione di spritzer (src/boundary/system/update.rs).
    #[serde(default = "yes")]
    pub update_check: bool,
    /// Suggerimenti una tantum (src/entity/onboarding.rs).
    #[serde(default = "yes")]
    pub hints: bool,
    /// Id dei suggerimenti già visti (src/entity/onboarding.rs); assente dal file se vuoto.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hints_seen: Vec<String>,
    /// Riga di comando della shell. Vuota = `pwsh.exe` se è nel PATH, altrimenti `powershell.exe`.
    pub shell_command: String,
    /// Marcature OSC 133 nelle shell avviate (comando, output e codice di uscita). Vale per le
    /// shell nuove; si spegne dalle impostazioni.
    #[serde(default = "yes")]
    pub shell_integration: bool,
    /// Comando per le shell "Claude Code" (riga eseguita con cmd /c: vanno bene gli shim npm).
    pub claude_command: String,
    /// Comando per le shell "Codex".
    pub codex_command: String,
    /// Comando per le shell "opencode".
    pub opencode_command: String,
    /// Comando per le shell "GitHub Copilot".
    pub copilot_command: String,
    /// Comando per le shell "Antigravity" (CLI `agy`).
    pub antigravity_command: String,
    /// Pannello explorer (file della cartella del pane attivo) visibile a destra.
    pub explorer: bool,
    /// Larghezza dell'editor di file accanto all'explorer, come frazione dello spazio di pane + pannello.
    pub editor_width: f32,
    /// Larghezza del pannello del browser di debug (a destra nella finestra), come frazione
    /// della larghezza disponibile accanto alla sidebar.
    pub browser_width: f32,
    /// Larghezza della colonna di sinistra (workspace + albero dei file) espansa, in DIP;
    /// si cambia trascinandone il bordo destro (limiti in `control::workspace::clamp_left_w`).
    pub sidebar_width: f32,
    /// Terminali affiancati al massimo nella pagina di un workspace (quelli disegnati): quelli in
    /// più restano come tab nella barra in alto. Vale anche un minimo di spazio per terminale,
    /// vedi `App::place_new_pane`.
    pub max_panes: usize,
    /// Numero massimo di agenti paralleli usato per dividere richieste indipendenti in
    /// workspace su worktree (#168, I-34); almeno 1.
    #[serde(default = "default_max_parallel_agents")]
    pub max_parallel_agents: usize,
    /// Smistamento dei link cliccabili: `auto` (localhost/loopback → browser interno, il resto
    /// nel browser di sistema), `internal` (tutto nel browser interno), `external` (tutto nel
    /// browser di sistema).
    pub link_routing: String,
    /// Velocità dell'indicizzazione (#234): `gentle` (predefinita: pochi lettori, piccole pause
    /// e I/O a priorità bassa, per non bloccare Esplora risorse), `normal` (intermedia), `fast`
    /// (come prima: tutti i lettori). Un valore sconosciuto ripiega su `gentle`.
    #[serde(default, deserialize_with = "deserialize_index_speed")]
    pub index_speed: IndexSpeed,
    /// Piano Claude (id da `usage::CLAUDE_PLANS`, vuoto = Automatico: si usa quello rilevato).
    #[serde(default)]
    pub claude_plan: String,
    /// Piano Claude rilevato da `claude_plan::detect` (non salvato).
    #[serde(skip)]
    pub claude_plan_detected: Option<String>,
    /// Piano Codex (id da `usage::CODEX_PLANS`, vuoto = non impostato).
    #[serde(default)]
    pub codex_plan: String,
    /// `statusLine` di Claude Code che c'era prima del collegamento a spritzer (JSON), da
    /// eseguire a valle del bridge e da ripristinare allo scollegamento. Vuoto = nessuna.
    #[serde(default)]
    pub claude_statusline_prev: String,
    /// Linux sandbox (`[sandbox]`, vedi src/entity/sandbox.rs). Tabella: dopo i valori semplici.
    #[serde(default)]
    pub sandbox: SandboxConfig,
    /// Tasti personalizzati (`[keys]`, vedi src/entity/keymap.rs). Assente dal file finché non c'è nulla.
    /// Tabella: sta dopo i valori semplici e prima di `templates`.
    #[serde(default, skip_serializing_if = "KeysConfig::is_empty")]
    pub keys: KeysConfig,
    /// Connessioni SSH (`[ssh]` e `[[ssh.connections]]`, vedi src/entity/ssh.rs). Assente dal
    /// file finché resta com'è di default. Tabella: dopo `keys`, prima di `templates`.
    #[serde(default, skip_serializing_if = "SshConfig::is_default")]
    pub ssh: SshConfig,
    /// Connessioni SQL e limiti delle query (`[sql]` e `[[sql.connections]]`, vedi
    /// src/entity/sql.rs). Assente dal file finché resta com'è di default.
    #[serde(default, skip_serializing_if = "SqlConfig::is_default")]
    pub sql: SqlConfig,
    /// Variabili d'ambiente solo per gli agenti (`[agent_env]`, vedi src/entity/agent_env.rs). I
    /// segreti vi stanno cifrati: `load`/`save` li decifrano/cifrano con la cifratura registrata.
    #[serde(default, skip_serializing_if = "AgentEnv::is_default")]
    pub agent_env: AgentEnv,
    /// Template agenti per il launcher (`Ctrl+B Spazio`): sezioni `[[templates]]` con `name`,
    /// `command` (eseguito con cmd /c) e `cwd` facoltativa. Ultimo campo: in TOML le tabelle
    /// vanno dopo i valori semplici.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub templates: Vec<Template>,
}

/// Velocità dell'indicizzazione (`index_speed` in `config.toml`): quanti lettori in parallelo,
/// pausa fra i file, priorità di I/O e adattamento quando le letture rallentano.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum IndexSpeed {
    /// Come prima: fino a 8 lettori, CPU bassa, nessuna pausa e I/O normale.
    Fast,
    /// Intermedia: fino a 4 lettori, pausa minima e I/O bassa.
    Normal,
    /// Predefinita: fino a 2 lettori, pause piccole ma più lunghe quando le letture rallentano,
    /// I/O molto bassa e CPU bassa: lascia reattivi Esplora risorse e la barra di Start.
    #[default]
    Gentle,
}

impl IndexSpeed {
    /// Ordine delle scelte nelle impostazioni (dalla più gentile alla più veloce).
    pub const ALL: [IndexSpeed; 3] = [IndexSpeed::Gentle, IndexSpeed::Normal, IndexSpeed::Fast];

    pub fn id(self) -> &'static str {
        match self {
            IndexSpeed::Fast => "fast",
            IndexSpeed::Normal => "normal",
            IndexSpeed::Gentle => "gentle",
        }
    }

    /// Legge il valore di `config.toml` (senza badare a maiuscole e spazi); `None` se sconosciuto.
    pub fn from_id(s: &str) -> Option<IndexSpeed> {
        match s.trim().to_ascii_lowercase().as_str() {
            "fast" => Some(IndexSpeed::Fast),
            "normal" => Some(IndexSpeed::Normal),
            "gentle" => Some(IndexSpeed::Gentle),
            _ => None,
        }
    }

    /// Lettori paralleli della prima indicizzazione: `fast` come sempre (4-8 secondo i core),
    /// `normal` al più 4, `gentle` al più 2.
    pub fn builder_workers(self, cores: usize) -> usize {
        let cores = cores.max(1);
        match self {
            IndexSpeed::Fast => cores.clamp(4, 8),
            IndexSpeed::Normal => cores.min(4),
            IndexSpeed::Gentle => cores.min(2),
        }
    }

    /// Lettori paralleli delle ricerche su disco: `fast` come sempre (1-8), `normal` al più 4,
    /// `gentle` al più 2.
    pub fn search_workers(self, cores: usize) -> usize {
        let cores = cores.max(1);
        match self {
            IndexSpeed::Fast => cores.clamp(1, 8),
            IndexSpeed::Normal => cores.min(4),
            IndexSpeed::Gentle => cores.min(2),
        }
    }

    /// Pausa base fra un file e l'altro nei lettori della costruzione.
    pub fn file_pause(self) -> Duration {
        match self {
            IndexSpeed::Fast => Duration::ZERO,
            IndexSpeed::Normal => Duration::from_millis(1),
            IndexSpeed::Gentle => Duration::from_millis(5),
        }
    }

    /// Pausa massima raggiungibile dall'adattamento quando le letture rallentano.
    pub fn max_file_pause(self) -> Duration {
        match self {
            IndexSpeed::Fast => Duration::ZERO,
            IndexSpeed::Normal => Duration::from_millis(1),
            IndexSpeed::Gentle => Duration::from_millis(25),
        }
    }

    /// Di quanto cresce (o cala) la pausa a ogni lettura rispettivamente lenta o veloce.
    pub fn pause_step(self) -> Duration {
        match self {
            IndexSpeed::Gentle => Duration::from_millis(5),
            IndexSpeed::Fast | IndexSpeed::Normal => Duration::ZERO,
        }
    }

    /// Vero se le letture vanno adattate quando rallentano (solo `gentle`).
    pub fn adapts(self) -> bool {
        self.max_file_pause() > self.file_pause()
    }
}

/// Un valore sconosciuto di `index_speed` non butta via il resto del file: torna `gentle`.
fn deserialize_index_speed<'de, D>(deserializer: D) -> Result<IndexSpeed, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let raw = String::deserialize(deserializer)?;
    Ok(IndexSpeed::from_id(&raw).unwrap_or_default())
}

/// Scelta di cosa invia `Shift+Invio` nel terminale (opzione `shift_enter`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ShiftEnter {
    /// Con il protocollo tastiera kitty attivo nel pane: Invio con SHIFT (`CSI 13;2u`);
    /// altrimenti `ESC CR`.
    #[default]
    Auto,
    /// Sempre `ESC CR`.
    EscCr,
    /// Sempre `LF`.
    Lf,
    /// Sempre `CR`, come Invio.
    Cr,
}

/// Sequenza da inviare per `Shift+Invio`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShiftEnterSeq {
    /// Va codificato dall'encoder dei tasti (Invio con SHIFT, protocollo kitty).
    Encode,
    /// Byte da inviare così come sono.
    Bytes(&'static [u8]),
}

impl ShiftEnter {
    pub fn is_default(&self) -> bool {
        *self == ShiftEnter::Auto
    }

    /// Sequenza per `Shift+Invio`; `kitty` dice se il programma nel pane ha attivato il
    /// protocollo tastiera kitty.
    pub fn sequence(self, kitty: bool) -> ShiftEnterSeq {
        match self {
            ShiftEnter::Auto if kitty => ShiftEnterSeq::Encode,
            ShiftEnter::Auto | ShiftEnter::EscCr => ShiftEnterSeq::Bytes(b"\x1b\r"),
            ShiftEnter::Lf => ShiftEnterSeq::Bytes(b"\n"),
            ShiftEnter::Cr => ShiftEnterSeq::Bytes(b"\r"),
        }
    }
}

/// Sezione `[keys]`: override dei tasti di default (src/entity/keymap.rs). Le chiavi sono stringhe
/// di tasti (`"%"`, `"Alt+Up"`), i valori nomi di azione (`"split-vertical"`) o `"none"`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct KeysConfig {
    /// Accordo del prefix (default `Ctrl+B`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub prefix: Option<String>,
    /// Tasti dopo il prefix.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub prefix_bindings: BTreeMap<String, String>,
    /// Scorciatoie dirette (senza prefix).
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub bindings: BTreeMap<String, String>,
}

impl KeysConfig {
    pub fn is_empty(&self) -> bool {
        self.prefix.is_none() && self.prefix_bindings.is_empty() && self.bindings.is_empty()
    }
}

/// Template del launcher: un comando da avviare in una nuova shell.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Template {
    pub name: String,
    /// Riga di comando (es. `claude "/review"`, `npm run dev`).
    pub command: String,
    /// Cartella di avvio: vuota = cartella del workspace; `~` = home; relativa = dentro il workspace.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub cwd: String,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            theme: "Catppuccin Mocha".into(),
            terminal_theme: String::new(),
            editor_theme: String::new(),
            chat_theme: String::new(),
            language: default_language(),
            spell_check: true,
            spell_dictionary: Vec::new(),
            font_family: "Cascadia Mono".into(),
            font_size: 11.0,
            chat_font_size: 0.0,
            editor_zoom: 1.0,
            editor_encoding: "windows-1252".into(),
            icon_scale: 1.0,
            explorer_text_scale: 1.0,
            sound_done: "spritzer:drop".into(),
            sound_blocked: "spritzer:bell".into(),
            sound_only_unfocused: false,
            scrollback: 5000,
            shift_enter: ShiftEnter::Auto,
            paste_proposal: true,
            paste_proposal_lines: DEFAULT_PASTE_PROPOSAL_LINES,
            prompt_cache_timer: true,
            prompt_new_session_tokens: DEFAULT_PROMPT_NEW_SESSION_TOKENS,
            prompt_reduce_min_tokens: DEFAULT_PROMPT_REDUCE_MIN_TOKENS,
            prompt_max_attachments: DEFAULT_PROMPT_MAX_ATTACHMENTS,
            prompt_spell_check: true,
            prompt_templates: true,
            prompt_prose: false,
            prompt_nli_dir: String::new(),
            smallmonk_engine: default_smallmonk_engine(),
            smallmonk_model: default_smallmonk_model(),
            smallmonk_effort: String::new(),
            prompt_after_pinned: false,
            usage_bar: true,
            update_check: true,
            hints: true,
            hints_seen: Vec::new(),
            shell_command: String::new(),
            shell_integration: true,
            claude_command: "claude".into(),
            codex_command: "codex".into(),
            opencode_command: "opencode".into(),
            copilot_command: "copilot".into(),
            antigravity_command: "agy".into(),
            explorer: true,
            editor_width: DEFAULT_EDITOR_FRAC,
            browser_width: 0.5,
            sidebar_width: DEFAULT_SIDEBAR_W,
            max_panes: 8,
            max_parallel_agents: DEFAULT_MAX_PARALLEL_AGENTS,
            link_routing: "auto".into(),
            index_speed: IndexSpeed::Gentle,
            claude_plan: String::new(),
            claude_plan_detected: None,
            codex_plan: String::new(),
            claude_statusline_prev: String::new(),
            sandbox: SandboxConfig::default(),
            keys: KeysConfig::default(),
            ssh: SshConfig::default(),
            sql: SqlConfig::default(),
            agent_env: AgentEnv::default(),
            templates: Vec::new(),
        }
    }
}

fn yes() -> bool {
    true
}

fn is_yes(v: &bool) -> bool {
    *v
}

fn default_language() -> String {
    "it".into()
}

fn default_smallmonk_engine() -> String {
    DEFAULT_ENGINE.id().to_string()
}

fn default_smallmonk_model() -> String {
    DEFAULT_MODEL.to_string()
}

fn default_prompt_new_session_tokens() -> u64 {
    DEFAULT_PROMPT_NEW_SESSION_TOKENS
}

fn default_prompt_reduce_min_tokens() -> u64 {
    DEFAULT_PROMPT_REDUCE_MIN_TOKENS
}

fn default_max_parallel_agents() -> usize {
    DEFAULT_MAX_PARALLEL_AGENTS
}

fn default_paste_proposal_lines() -> usize {
    DEFAULT_PASTE_PROPOSAL_LINES
}

fn default_prompt_max_attachments() -> usize {
    DEFAULT_PROMPT_MAX_ATTACHMENTS
}

/// Nome di tema opzionale: un nome sconosciuto (o rimosso) equivale a vuoto,
/// cioè il tema segue quello dell'app.
fn deserialize_optional_theme<'de, D>(deserializer: D) -> Result<String, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let name = String::deserialize(deserializer)?;
    Ok(if crate::entity::theme::find(&name).is_some() { name } else { String::new() })
}

pub fn path() -> Option<PathBuf> {
    let base = std::env::var_os("APPDATA")?;
    Some(PathBuf::from(base).join("spritzer").join("config.toml"))
}

/// Numero di righe di un testo incollato (un a capo finale non aggiunge una riga).
pub fn paste_line_count(text: &str) -> usize {
    text.lines().count()
}

impl Config {
    /// Vero se un incolla in `is_agent` deve chiedere prima di inviarlo: proposta attiva,
    /// pane agente e almeno `paste_proposal_lines` righe (minimo 1).
    pub fn proposes_paste(&self, is_agent: bool, text: &str) -> bool {
        is_agent
            && self.paste_proposal
            && paste_line_count(text) >= self.paste_proposal_lines.max(1)
    }

    /// «Mostra di nuovo i suggerimenti»: svuota l'elenco dei suggerimenti già visti.
    pub fn reset_hints_seen(&mut self) {
        self.hints_seen.clear();
    }

    /// Limite effettivo di agenti paralleli per la divisione del lavoro (almeno 1).
    pub fn parallel_agent_limit(&self) -> usize {
        self.max_parallel_agents.max(1)
    }

    /// Soglia effettiva per il suggerimento di una sessione nuova (minimo 1 token).
    pub fn effective_prompt_new_session_tokens(&self) -> u64 {
        self.prompt_new_session_tokens.max(1)
    }

    /// Imposta la soglia di contesto per la sessione nuova; true se è cambiato qualcosa.
    pub fn set_prompt_new_session_tokens(&mut self, tokens: u64) -> bool {
        let tokens = tokens.max(1);
        let changed = self.prompt_new_session_tokens != tokens;
        self.prompt_new_session_tokens = tokens;
        changed
    }

    /// Imposta la soglia minima delle riduzioni; true se è cambiato qualcosa.
    pub fn set_prompt_reduce_min_tokens(&mut self, tokens: u64) -> bool {
        let changed = self.prompt_reduce_min_tokens != tokens;
        self.prompt_reduce_min_tokens = tokens;
        changed
    }

    /// Imposta la velocità dell'indicizzazione (`index_speed`); true se è cambiato qualcosa.
    pub fn set_index_speed(&mut self, speed: IndexSpeed) -> bool {
        let changed = self.index_speed != speed;
        self.index_speed = speed;
        changed
    }

    /// Interruttore del timer della cache nella finestra del prompt; true se cambiato.
    pub fn set_prompt_cache_timer(&mut self, on: bool) -> bool {
        let changed = self.prompt_cache_timer != on;
        self.prompt_cache_timer = on;
        changed
    }

    /// Interruttore della proposta all'incolla lungo; true se cambiato.
    pub fn set_paste_proposal(&mut self, on: bool) -> bool {
        let changed = self.paste_proposal != on;
        self.paste_proposal = on;
        changed
    }

    /// Righe minime effettive per la proposta all'incolla lungo (minimo 1).
    pub fn effective_paste_proposal_lines(&self) -> usize {
        self.paste_proposal_lines.max(1)
    }

    /// Imposta le righe minime della proposta all'incolla lungo; true se cambiato.
    pub fn set_paste_proposal_lines(&mut self, lines: usize) -> bool {
        let lines = lines.max(1);
        let changed = self.paste_proposal_lines != lines;
        self.paste_proposal_lines = lines;
        changed
    }

    /// Allegati massimi effettivi della finestra del prompt (fra 1 e il tetto).
    pub fn effective_prompt_max_attachments(&self) -> usize {
        self.prompt_max_attachments.clamp(1, PROMPT_MAX_ATTACHMENTS_LIMIT)
    }

    /// Imposta gli allegati massimi della finestra del prompt, riportandoli nell'intervallo
    /// ammesso; true se cambiato.
    pub fn set_prompt_max_attachments(&mut self, max: usize) -> bool {
        let max = max.clamp(1, PROMPT_MAX_ATTACHMENTS_LIMIT);
        let changed = self.prompt_max_attachments != max;
        self.prompt_max_attachments = max;
        changed
    }

    /// Imposta il numero massimo di agenti paralleli della divisione del lavoro
    /// (`max_parallel_agents`), almeno 1; true se cambiato.
    pub fn set_max_parallel_agents(&mut self, max: usize) -> bool {
        let max = max.max(1);
        let changed = self.max_parallel_agents != max;
        self.max_parallel_agents = max;
        changed
    }

    /// Interruttore del controllo ortografico della finestra del prompt (aggiorna anche la
    /// chiave `spell_check` del controllo ortografico di `prompt::spell`); true se cambiato.
    pub fn set_prompt_spell_check(&mut self, on: bool) -> bool {
        let changed = self.prompt_spell_check != on || self.spell_check != on;
        self.prompt_spell_check = on;
        self.spell_check = on;
        changed
    }

    /// Interruttore dei template del Prompt Cleaner nel «Prima» (`prompt_templates`); true se
    /// cambiato.
    pub fn set_prompt_templates(&mut self, on: bool) -> bool {
        let changed = self.prompt_templates != on;
        self.prompt_templates = on;
        changed
    }

    /// Interruttore dell'analisi della prosa (`prompt_prose`); true se cambiato.
    pub fn set_prompt_prose(&mut self, on: bool) -> bool {
        let changed = self.prompt_prose != on;
        self.prompt_prose = on;
        changed
    }

    /// Scelta di affiancare il «Dopo» come terza colonna (`prompt_after_pinned`); true se
    /// cambiata.
    pub fn set_prompt_after_pinned(&mut self, on: bool) -> bool {
        let changed = self.prompt_after_pinned != on;
        self.prompt_after_pinned = on;
        changed
    }

    /// «Ripristina predefiniti» delle sole impostazioni della finestra del prompt in
    /// `config.toml`: soglie, timer della cache, proposta all'incolla, allegati, ortografia,
    /// template del Prompt Cleaner, analisi della prosa (non la cartella del modello locale) e
    /// agenti paralleli della divisione del lavoro. Gli altri
    /// valori (tema, lingua, shell, dizionario personale, …) restano. true se è cambiato
    /// qualcosa.
    pub fn reset_prompt_defaults(&mut self) -> bool {
        let d = Self::default();
        let changed = self.paste_proposal != d.paste_proposal
            || self.paste_proposal_lines != d.paste_proposal_lines
            || self.prompt_cache_timer != d.prompt_cache_timer
            || self.prompt_new_session_tokens != d.prompt_new_session_tokens
            || self.prompt_reduce_min_tokens != d.prompt_reduce_min_tokens
            || self.prompt_max_attachments != d.prompt_max_attachments
            || self.max_parallel_agents != d.max_parallel_agents
            || self.prompt_spell_check != d.prompt_spell_check
            || self.prompt_templates != d.prompt_templates
            || self.prompt_prose != d.prompt_prose
            || self.prompt_after_pinned != d.prompt_after_pinned
            || self.spell_check != d.spell_check;
        self.paste_proposal = d.paste_proposal;
        self.paste_proposal_lines = d.paste_proposal_lines;
        self.prompt_cache_timer = d.prompt_cache_timer;
        self.prompt_new_session_tokens = d.prompt_new_session_tokens;
        self.prompt_reduce_min_tokens = d.prompt_reduce_min_tokens;
        self.prompt_max_attachments = d.prompt_max_attachments;
        self.max_parallel_agents = d.max_parallel_agents;
        self.prompt_spell_check = d.prompt_spell_check;
        self.prompt_templates = d.prompt_templates;
        self.prompt_prose = d.prompt_prose;
        self.prompt_after_pinned = d.prompt_after_pinned;
        self.spell_check = d.spell_check;
        changed
    }

    /// Fotografia effettiva delle impostazioni della finestra del prompt (config + workspace).
    pub fn prompt_window_settings(
        &self,
        workspace: &crate::entity::workspace_settings::WorkspaceSettings,
    ) -> crate::entity::workspace_settings::PromptWindowSettings {
        crate::entity::workspace_settings::PromptWindowSettings::from_parts(self, workspace)
    }

    /// «Ripristina predefiniti» del pannello della finestra del prompt: riporta ai predefiniti sia
    /// le chiavi in `config.toml` sia quelle del workspace in `layout.json`. true se è cambiato
    /// qualcosa.
    pub fn reset_prompt_window_defaults(
        &mut self,
        workspace: &mut crate::entity::workspace_settings::WorkspaceSettings,
    ) -> bool {
        let config_changed = self.reset_prompt_defaults();
        let workspace_changed = workspace.reset_prompt_defaults();
        config_changed || workspace_changed
    }

    /// Il motore scritto in `smallmonk_engine`, se può fare da analista.
    fn smallmonk_choice(&self) -> Option<Engine> {
        Engine::from_id(self.smallmonk_engine.trim()).filter(|e| smallmonk::can_analyze(*e))
    }

    /// Motore dell'analista di SmallMonk: un nome sconosciuto, vuoto o di un motore che non può
    /// farlo ripiega su Claude Code.
    pub fn smallmonk_engine_value(&self) -> Engine {
        self.smallmonk_choice().unwrap_or(DEFAULT_ENGINE)
    }

    /// Un motore non valido torna al predefinito con il suo modello e ragionamento.
    fn normalize_smallmonk(&mut self) {
        if self.smallmonk_choice().is_none() {
            self.smallmonk_engine = default_smallmonk_engine();
            self.smallmonk_model = default_smallmonk_model();
            self.smallmonk_effort.clear();
        }
    }

    /// Impostazioni dell'analista di SmallMonk, con la riga di comando configurata per il motore.
    pub fn smallmonk_settings(&self) -> smallmonk::Settings {
        let engine = self.smallmonk_engine_value();
        let command = match engine {
            Engine::Claude => &self.claude_command,
            Engine::Codex => &self.codex_command,
            Engine::Copilot => &self.copilot_command,
            Engine::Opencode => &self.opencode_command,
            Engine::Antigravity => &self.antigravity_command,
        };
        smallmonk::Settings {
            engine,
            command: command.trim().to_string(),
            model: self.smallmonk_model.trim().to_string(),
            effort: self.smallmonk_effort.trim().to_string(),
        }
    }

    /// Piano Claude in uso: la scelta manuale se non vuota, altrimenti quello rilevato, altrimenti "".
    pub fn claude_plan_effective(&self) -> &str {
        if !self.claude_plan.is_empty() {
            &self.claude_plan
        } else {
            self.claude_plan_detected.as_deref().unwrap_or("")
        }
    }

    /// Codifica predefinita dell'editor: `editor_encoding`, o Windows-1252 se sconosciuta.
    pub fn editor_encoding(&self) -> Encoding {
        Encoding::from_name(&self.editor_encoding).unwrap_or_else(Encoding::fallback_default)
    }

    pub fn load() -> Self {
        let Some(p) = path() else { return Self::default() };
        match std::fs::read_to_string(&p) {
            Ok(s) => {
                let mut c: Self = toml::from_str(&s).unwrap_or_default();
                crate::entity::agent_env::unseal_registered(&mut c.agent_env);
                c.sql.migrate_engines();
                c.normalize_smallmonk();
                c
            }
            Err(_) => Self::default(),
        }
    }

    pub fn save(&self) -> std::io::Result<()> {
        let Some(p) = path() else { return Ok(()) };
        if let Some(dir) = p.parent() {
            std::fs::create_dir_all(dir)?;
        }
        // I segreti delle variabili degli agenti vanno su disco solo cifrati.
        let mut sealed;
        let cfg = if self.agent_env.is_default() {
            self
        } else {
            sealed = self.clone();
            crate::entity::agent_env::seal_registered(&mut sealed.agent_env);
            &sealed
        };
        let text = toml::to_string_pretty(cfg).map_err(std::io::Error::other)?;
        // Scrittura atomica: file temporaneo + rename.
        let tmp = p.with_extension("toml.tmp");
        std::fs::write(&tmp, text)?;
        std::fs::rename(tmp, p)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::ssh::SshConnection;

    /// Valori predefiniti per chi parte senza configurare: l'app funziona subito (explorer visibile,
    /// shell e agenti trovati per nome nel PATH, aiuti e controllo aggiornamenti attivi, nessuna
    /// sezione opzionale scritta nel file).
    #[test]
    fn defaults_work_without_configuring() {
        let c = Config::default();
        assert!(c.explorer && c.usage_bar && c.hints && c.update_check && c.shell_integration);
        assert!(c.shell_command.is_empty(), "vuota = pwsh o powershell trovati da soli");
        assert_eq!((c.claude_command.as_str(), c.codex_command.as_str()), ("claude", "codex"));
        assert_eq!((c.opencode_command.as_str(), c.copilot_command.as_str()), ("opencode", "copilot"));
        assert_eq!(c.antigravity_command, "agy");
        assert_eq!(c.link_routing, "auto");
        assert_eq!(c.editor_encoding().name(), "windows-1252");
        assert!(c.max_panes >= 4 && c.scrollback >= 1000);
        assert!(c.hints_seen.is_empty() && c.templates.is_empty() && c.keys.is_empty());
        // Un config.toml vuoto dà gli stessi valori.
        let empty: Config = toml::from_str("").unwrap_or_default();
        assert_eq!(empty.explorer, c.explorer);
        assert_eq!(empty.language, c.language);
    }

    #[test]
    fn ssh_section_roundtrip_with_templates_after() {
        assert!(!toml::to_string_pretty(&Config::default()).unwrap().contains("ssh"));
        let mut c = Config::default();
        c.ssh.keepalive = 30;
        c.ssh.connections.push(SshConnection { name: "web".into(), host: "web.example.com".into(), group: "Lavoro".into(), port: 2222, ..Default::default() });
        c.ssh.connections.push(SshConnection { name: "db".into(), user: "mario".into(), ..Default::default() });
        c.templates.push(Template { name: "A".into(), command: "a".into(), cwd: String::new() });
        let s = toml::to_string_pretty(&c).unwrap();
        assert!(s.contains("[ssh]") && s.contains("[[ssh.connections]]"));
        assert!(s.find("[[ssh.connections]]") < s.find("[[templates]]"));
        assert_eq!(toml::from_str::<Config>(&s).unwrap(), c);
        // Scritto a mano: campi mancanti ai valori predefiniti.
        let parsed: Config = toml::from_str("[[ssh.connections]]\nname = \"x\"\nhost = \"h\"\n").unwrap();
        assert!(parsed.ssh.import_ssh_config);
        assert_eq!(parsed.ssh.connections[0].port, 0);
        assert_eq!(parsed.ssh.connections[0].destination(), "h");
    }

    #[test]
    fn sql_section_roundtrip() {
        use crate::entity::sql::{Auth, SqlConnection};
        assert!(!toml::to_string_pretty(&Config::default()).unwrap().contains("[sql"));
        let mut c = Config::default();
        c.sql.connections.push(SqlConnection {
            name: "vendite".into(),
            driver: "ODBC Driver 18 for SQL Server".into(),
            server: "db.lan".into(),
            auth: Auth::Integrated,
            ..Default::default()
        });
        c.templates.push(Template { name: "A".into(), command: "a".into(), cwd: String::new() });
        let s = toml::to_string_pretty(&c).unwrap();
        assert!(s.contains("[[sql.connections]]") && s.find("[[sql.connections]]") < s.find("[[templates]]"));
        assert_eq!(toml::from_str::<Config>(&s).unwrap(), c);
    }

    #[test]
    fn roundtrip_and_defaults_for_missing_keys() {
        let c = Config { theme: "Dracula".into(), font_size: 13.0, ..Default::default() };
        let s = toml::to_string_pretty(&c).unwrap();
        assert_eq!(toml::from_str::<Config>(&s).unwrap(), c);
        let mut with_sandbox = c.clone();
        with_sandbox.sandbox.cpus = 4;
        with_sandbox.templates.push(Template { name: "A".into(), command: "a".into(), cwd: String::new() });
        let s = toml::to_string_pretty(&with_sandbox).unwrap();
        assert!(s.contains("[sandbox]"));
        assert_eq!(toml::from_str::<Config>(&s).unwrap(), with_sandbox);
        let partial: Config = toml::from_str("font_size = 14.0").unwrap();
        assert_eq!(partial.font_size, 14.0);
        assert_eq!(partial.theme, Config::default().theme);
        // File di prima delle grandezze di editor e icone: aspetto invariato.
        assert_eq!((partial.editor_zoom, partial.icon_scale, partial.explorer_text_scale), (1.0, 1.0, 1.0));
        // File senza `sidebar_width`: colonna di sinistra alla larghezza di sempre.
        assert_eq!(partial.sidebar_width, DEFAULT_SIDEBAR_W);
        let wide = Config { sidebar_width: 340.0, ..Default::default() };
        assert_eq!(toml::from_str::<Config>(&toml::to_string_pretty(&wide).unwrap()).unwrap().sidebar_width, 340.0);
        let sized = Config { editor_zoom: 1.3, icon_scale: 1.2, explorer_text_scale: 1.4, ..Default::default() };
        assert_eq!(toml::from_str::<Config>(&toml::to_string_pretty(&sized).unwrap()).unwrap(), sized);
    }

    #[test]
    fn templates_roundtrip_and_absent_by_default() {
        assert!(!toml::to_string_pretty(&Config::default()).unwrap().contains("templates"));
        let c = Config {
            templates: vec![
                Template { name: "Review".into(), command: "claude \"/review\"".into(), cwd: String::new() },
                Template { name: "Dev".into(), command: "npm run dev".into(), cwd: "web".into() },
            ],
            ..Default::default()
        };
        let s = toml::to_string_pretty(&c).unwrap();
        assert_eq!(toml::from_str::<Config>(&s).unwrap(), c);
        let parsed: Config = toml::from_str("font_size = 12.0\n[[templates]]\nname = \"A\"\ncommand = \"codex\"\n").unwrap();
        assert_eq!(parsed.templates, vec![Template { name: "A".into(), command: "codex".into(), cwd: String::new() }]);
    }

    #[test]
    fn explorer_visibile_di_default_e_false_rispettato() {
        // Nessun config.toml (o chiave `explorer` assente): il pannello è visibile al primo avvio.
        assert!(toml::from_str::<Config>("").unwrap().explorer);
        assert!(Config::default().explorer);
        // Chi ha `explorer = false` nel file lo tiene: nessuna migrazione.
        let parsed: Config = toml::from_str("explorer = false").unwrap();
        assert!(!parsed.explorer);
    }

    #[test]
    fn editor_encoding_default_sconosciuta_e_toml() {
        let c = Config::default();
        assert_eq!(c.editor_encoding, "windows-1252");
        assert_eq!(c.editor_encoding(), Encoding::fallback_default());
        let ignota = Config { editor_encoding: "klingon".into(), ..Default::default() };
        assert_eq!(ignota.editor_encoding(), Encoding::fallback_default());
        let letta: Config = toml::from_str("editor_encoding = \"utf-8\"\n").unwrap();
        assert_eq!(letta.editor_encoding(), Encoding::Utf8);
        let senza: Config = toml::from_str("font_size = 12.0").unwrap();
        assert_eq!(senza.editor_encoding(), Encoding::fallback_default());
    }

    fn parsed_seen() -> Config {
        toml::from_str("hints_seen = [\"first-agent\", \"env-restart\"]\n").unwrap()
    }

    #[test]
    fn hints_roundtrip_and_absent_by_default() {
        // Di default i suggerimenti sono attivi e nessuno è visto.
        assert!(Config::default().hints);
        assert!(Config::default().hints_seen.is_empty());
        assert!(toml::from_str::<Config>("").unwrap().hints);
        assert!(toml::from_str::<Config>("").unwrap().hints_seen.is_empty());
        // L'elenco dei visti non compare nel file finché è vuoto.
        let s = toml::to_string_pretty(&Config::default()).unwrap();
        assert!(!s.contains("hints_seen"));
        assert!(s.contains("hints = true"));
        // Spento rispettato.
        let off: Config = toml::from_str("hints = false\n").unwrap();
        assert!(!off.hints);
        // Roundtrip con id dei suggerimenti salvati.
        let mut c = Config::default();
        c.hints_seen.push("first-agent".into());
        c.hints_seen.push("first-split".into());
        let s = toml::to_string_pretty(&c).unwrap();
        assert!(s.contains("hints_seen"));
        assert_eq!(toml::from_str::<Config>(&s).unwrap(), c);
        // Reset: l'elenco torna vuoto e sparisce dal file; l'interruttore resta com'e'.
        let mut r = parsed_seen();
        r.hints = false;
        r.reset_hints_seen();
        assert!(r.hints_seen.is_empty() && !r.hints);
        let s = toml::to_string_pretty(&r).unwrap();
        assert!(!s.contains("hints_seen") && s.contains("hints = false"));
        assert_eq!(toml::from_str::<Config>(&s).unwrap(), r);
        let parsed: Config = toml::from_str("hints = false\nhints_seen = [\"env-restart\"]\n").unwrap();
        assert!(!parsed.hints);
        assert!(parsed.hints_seen.contains(&"env-restart".to_string()));
    }

    #[test]
    fn temi_di_terminale_e_editor_roundtrip_ed_eredita() {
        // Di default vuoti: seguono il tema dell'app, scritti come chiavi vuote nel file.
        let c = Config::default();
        assert!(c.terminal_theme.is_empty() && c.editor_theme.is_empty());
        let s = toml::to_string_pretty(&c).unwrap();
        assert!(s.contains("terminal_theme = \"\""));
        assert!(s.contains("editor_theme = \"\""));
        // Nomi validi: scritti com'erano e riletti uguali.
        let custom = Config {
            theme: "Dracula".into(),
            terminal_theme: "Nord".into(),
            editor_theme: "GitHub Light".into(),
            ..Default::default()
        };
        let s = toml::to_string_pretty(&custom).unwrap();
        assert!(s.contains("theme = \"Dracula\""));
        assert!(s.contains("terminal_theme = \"Nord\""));
        assert!(s.contains("editor_theme = \"GitHub Light\""));
        assert_eq!(toml::from_str::<Config>(&s).unwrap(), custom);
        // File esistenti senza le chiavi nuove: tutto come prima (vuote = seguono l'app).
        let old: Config = toml::from_str("theme = \"Darcula\"\nfont_size = 12.0\n").unwrap();
        assert_eq!(old.theme, "Darcula");
        assert!(old.terminal_theme.is_empty() && old.editor_theme.is_empty());
        // Nome sconosciuto o rimosso alla lettura equivale a vuoto.
        let unknown: Config = toml::from_str(
            "theme = \"Dracula\"\nterminal_theme = \"Tema Rimosso\"\neditor_theme = \"klingon\"\n",
        )
        .unwrap();
        assert_eq!(unknown.theme, "Dracula");
        assert!(unknown.terminal_theme.is_empty() && unknown.editor_theme.is_empty());
        let resolved = crate::entity::theme::resolve_themes(&unknown);
        assert_eq!(resolved.terminal.name, "Dracula");
        assert_eq!(resolved.editor.name, "Dracula");
        // Esplicitamente vuote restano vuote (seguono l'app).
        let empty: Config = toml::from_str("terminal_theme = \"\"\neditor_theme = \"\"\n").unwrap();
        assert!(empty.terminal_theme.is_empty() && empty.editor_theme.is_empty());
        // Un nome valido con maiuscole diverse si conserva com'era.
        let cased: Config = toml::from_str("terminal_theme = \"nord\"\n").unwrap();
        assert_eq!(cased.terminal_theme, "nord");
        assert_eq!(
            crate::entity::theme::resolve_themes(&cased).terminal.name,
            "Nord"
        );
    }

    #[test]
    fn soglia_sessione_nuova_in_config() {
        let c = Config::default();
        assert_eq!(c.prompt_new_session_tokens, 100_000);
        // Assente dal file: valore predefinito.
        assert_eq!(toml::from_str::<Config>("").unwrap().prompt_new_session_tokens, 100_000);
        // Scritta a mano: rispettata e conservata nel roundtrip.
        let parsed: Config = toml::from_str("prompt_new_session_tokens = 60000\n").unwrap();
        assert_eq!(parsed.prompt_new_session_tokens, 60_000);
        let s = toml::to_string_pretty(&parsed).unwrap();
        assert!(s.contains("prompt_new_session_tokens = 60000"));
        assert_eq!(toml::from_str::<Config>(&s).unwrap().prompt_new_session_tokens, 60_000);
    }

    #[test]
    fn shift_enter_sequenze_e_config() {
        assert_eq!(ShiftEnter::Auto.sequence(true), ShiftEnterSeq::Encode);
        assert_eq!(ShiftEnter::Auto.sequence(false), ShiftEnterSeq::Bytes(b"\x1b\r"));
        assert_eq!(ShiftEnter::EscCr.sequence(true), ShiftEnterSeq::Bytes(b"\x1b\r"));
        assert_eq!(ShiftEnter::Lf.sequence(true), ShiftEnterSeq::Bytes(b"\n"));
        assert_eq!(ShiftEnter::Cr.sequence(false), ShiftEnterSeq::Bytes(b"\r"));
        let c: Config = toml::from_str("shift_enter = \"esc-cr\"\n").unwrap();
        assert_eq!(c.shift_enter, ShiftEnter::EscCr);
        assert!(!toml::to_string(&Config::default()).unwrap().contains("shift_enter"));
        let s = toml::to_string(&c).unwrap();
        assert_eq!(toml::from_str::<Config>(&s).unwrap(), c);
    }

    #[test]
    fn paste_proposal_threshold_and_toggle() {
        let c = Config::default();
        assert!(c.paste_proposal);
        assert_eq!(c.paste_proposal_lines, DEFAULT_PASTE_PROPOSAL_LINES);
        let lines = |n: usize| vec!["riga"; n].join("\n");
        // Soglia predefinita: 19 righe no, 20 sì, solo nei pane agente.
        assert!(!c.proposes_paste(true, &lines(19)));
        assert!(c.proposes_paste(true, &lines(20)));
        assert!(c.proposes_paste(true, &lines(200)));
        assert!(!c.proposes_paste(false, &lines(200)));
        // Proposta spenta.
        let off: Config = toml::from_str("paste_proposal = false\n").unwrap();
        assert!(!off.paste_proposal);
        assert!(!off.proposes_paste(true, &lines(20)));
        // Soglia personalizzata e minore di 1 = ogni incolla non vuoto.
        let custom: Config = toml::from_str("paste_proposal_lines = 5\n").unwrap();
        assert!(custom.proposes_paste(true, &lines(5)));
        assert!(!custom.proposes_paste(true, &lines(4)));
        let zero: Config = toml::from_str("paste_proposal_lines = 0\n").unwrap();
        assert!(zero.proposes_paste(true, "una riga"));
        assert!(!zero.proposes_paste(true, ""));
        // CRLF e a capo finale non contano righe in più.
        assert_eq!(paste_line_count("a\r\nb\r\n"), 2);
        assert!(!c.proposes_paste(true, &"a\r\n".repeat(19)));
        assert!(c.proposes_paste(true, &"a\r\n".repeat(20)));
        // Roundtrip nel file.
        let s = toml::to_string_pretty(&Config::default()).unwrap();
        assert!(s.contains("paste_proposal = true"));
        assert!(s.contains("paste_proposal_lines = 20"));
        assert_eq!(toml::from_str::<Config>(&s).unwrap(), Config::default());
    }

    #[test]
    fn max_parallel_agents_default_roundtrip_e_limite() {
        assert_eq!(DEFAULT_MAX_PARALLEL_AGENTS, 4);
        assert_eq!(Config::default().max_parallel_agents, 4);
        // File esistenti senza la chiave: si parte da 4.
        let old: Config = toml::from_str("font_size = 12.0\n").unwrap();
        assert_eq!(old.max_parallel_agents, 4);
        assert_eq!(old.parallel_agent_limit(), 4);
        // Valore scelto: scritto e riletto uguale.
        let custom: Config = toml::from_str("max_parallel_agents = 2\n").unwrap();
        assert_eq!(custom.max_parallel_agents, 2);
        assert_eq!(custom.parallel_agent_limit(), 2);
        let s = toml::to_string_pretty(&custom).unwrap();
        assert!(s.contains("max_parallel_agents = 2"));
        assert_eq!(toml::from_str::<Config>(&s).unwrap(), custom);
        // Zero o valori assurdi non azzerano la divisione: resta almeno un agente.
        let zero: Config = toml::from_str("max_parallel_agents = 0\n").unwrap();
        assert_eq!(zero.parallel_agent_limit(), 1);
    }

    #[test]
    fn index_speed_default_roundtrip_and_profiles() {
        // Predefinita gentile, anche senza la chiave nel file.
        assert_eq!(IndexSpeed::default(), IndexSpeed::Gentle);
        assert_eq!(Config::default().index_speed, IndexSpeed::Gentle);
        assert_eq!(toml::from_str::<Config>("").unwrap().index_speed, IndexSpeed::Gentle);
        assert_eq!(IndexSpeed::from_id(" gentle "), Some(IndexSpeed::Gentle));
        assert_eq!(IndexSpeed::from_id("NORMAL"), Some(IndexSpeed::Normal));
        assert_eq!(IndexSpeed::from_id("fast"), Some(IndexSpeed::Fast));
        assert_eq!(IndexSpeed::from_id("turbo"), None);
        // Scritta a mano: rispettata e conservata; un valore sconosciuto non perde il resto.
        let fast: Config = toml::from_str("index_speed = \"fast\"\nfont_size = 14.0\n").unwrap();
        assert_eq!((fast.index_speed, fast.font_size), (IndexSpeed::Fast, 14.0));
        let s = toml::to_string_pretty(&fast).unwrap();
        assert!(s.contains("index_speed = \"fast\""), "{s}");
        assert_eq!(toml::from_str::<Config>(&s).unwrap().index_speed, IndexSpeed::Fast);
        let unknown: Config = toml::from_str("index_speed = \"turbo\"\nfont_size = 14.0\n").unwrap();
        assert_eq!(unknown.index_speed, IndexSpeed::Gentle);
        assert_eq!(unknown.font_size, 14.0);
        // Il setter dice se è cambiato qualcosa.
        let mut c = Config::default();
        assert!(!c.set_index_speed(IndexSpeed::Gentle));
        assert!(c.set_index_speed(IndexSpeed::Normal));
        assert!(!c.set_index_speed(IndexSpeed::Normal));
        // Profili: lettori (fast come prima), pause (gentile più lunga e adattiva), I/O.
        assert_eq!(IndexSpeed::Gentle.builder_workers(16), 2);
        assert_eq!(IndexSpeed::Normal.builder_workers(16), 4);
        assert_eq!(IndexSpeed::Fast.builder_workers(16), 8);
        assert_eq!(IndexSpeed::Fast.builder_workers(1), 4);
        assert_eq!(IndexSpeed::Gentle.search_workers(16), 2);
        assert_eq!(IndexSpeed::Normal.search_workers(16), 4);
        assert_eq!(IndexSpeed::Fast.search_workers(16), 8);
        assert_eq!(IndexSpeed::Fast.file_pause(), Duration::ZERO);
        assert!(IndexSpeed::Normal.file_pause() < IndexSpeed::Gentle.file_pause());
        assert!(IndexSpeed::Gentle.adapts());
        assert!(!IndexSpeed::Normal.adapts() && !IndexSpeed::Fast.adapts());
        assert_eq!(IndexSpeed::Gentle.max_file_pause(), Duration::from_millis(25));
        assert_eq!(IndexSpeed::Gentle.pause_step(), Duration::from_millis(5));
        assert_eq!(
            IndexSpeed::ALL.iter().map(|s| s.id()).collect::<Vec<_>>(),
            ["gentle", "normal", "fast"]
        );
    }

    #[test]
    fn prompt_window_defaults_and_toml_roundtrip() {
        let c = Config::default();
        assert!(c.paste_proposal);
        assert_eq!(c.paste_proposal_lines, DEFAULT_PASTE_PROPOSAL_LINES);
        assert!(c.prompt_cache_timer);
        assert_eq!(c.prompt_new_session_tokens, DEFAULT_PROMPT_NEW_SESSION_TOKENS);
        assert_eq!(c.prompt_max_attachments, DEFAULT_PROMPT_MAX_ATTACHMENTS);
        assert!(c.prompt_spell_check);
        assert!(c.prompt_templates);
        assert!(c.spell_check);
        assert!(c.spell_dictionary.is_empty());
        assert_eq!(c.max_parallel_agents, DEFAULT_MAX_PARALLEL_AGENTS);
        assert_eq!(c.effective_prompt_new_session_tokens(), 100_000);
        assert_eq!(c.effective_paste_proposal_lines(), 20);
        assert_eq!(c.effective_prompt_max_attachments(), 10);
        // Un config.toml senza queste chiavi (configurazioni esistenti) usa le predefinite.
        let empty: Config = toml::from_str("theme = \"Dracula\"\n").unwrap();
        assert_eq!(empty.theme, "Dracula");
        assert!(empty.paste_proposal && empty.prompt_cache_timer && empty.prompt_spell_check);
        assert!(empty.prompt_templates);
        assert!(empty.spell_check);
        assert_eq!(empty.paste_proposal_lines, 20);
        assert_eq!(empty.prompt_new_session_tokens, 100_000);
        assert_eq!(empty.prompt_max_attachments, 10);
        // Scritte a mano nel file e rilette nel roundtrip.
        let custom: Config = toml::from_str(
            "paste_proposal = false\npaste_proposal_lines = 5\nprompt_cache_timer = false\n\
             prompt_new_session_tokens = 60000\nprompt_max_attachments = 4\nprompt_spell_check = false\n\
             spell_check = false\nspell_dictionary = [\"spritzer\"]\nmax_parallel_agents = 3\n",
        )
        .unwrap();
        assert!(!custom.paste_proposal && !custom.prompt_cache_timer && !custom.prompt_spell_check);
        assert!(!custom.spell_check);
        assert_eq!(custom.spell_dictionary, vec!["spritzer".to_string()]);
        assert_eq!(custom.max_parallel_agents, 3);
        assert_eq!(custom.paste_proposal_lines, 5);
        assert_eq!(custom.prompt_new_session_tokens, 60_000);
        assert_eq!(custom.prompt_max_attachments, 4);
        let s = toml::to_string_pretty(&custom).unwrap();
        for key in [
            "paste_proposal = false",
            "paste_proposal_lines = 5",
            "prompt_cache_timer = false",
            "prompt_new_session_tokens = 60000",
            "prompt_max_attachments = 4",
            "prompt_spell_check = false",
            "spell_check = false",
            "spell_dictionary = [\"spritzer\"]",
            "max_parallel_agents = 3",
        ] {
            assert!(s.contains(key), "manca {key} in {s}");
        }
        assert_eq!(toml::from_str::<Config>(&s).unwrap(), custom);
    }

    #[test]
    fn prompt_reduce_min_tokens_default_roundtrip_and_reset() {
        assert_eq!(Config::default().prompt_reduce_min_tokens, 1_000);
        assert_eq!(toml::from_str::<Config>("").unwrap().prompt_reduce_min_tokens, 1_000);
        let parsed: Config = toml::from_str("prompt_reduce_min_tokens = 250\n").unwrap();
        assert_eq!(parsed.prompt_reduce_min_tokens, 250);
        assert!(toml::to_string_pretty(&parsed).unwrap().contains("prompt_reduce_min_tokens = 250"));
        let mut c = Config::default();
        assert!(!c.set_prompt_reduce_min_tokens(1_000));
        assert!(c.set_prompt_reduce_min_tokens(0));
        assert_eq!(c.prompt_reduce_min_tokens, 0);
        assert!(c.reset_prompt_defaults());
        assert_eq!(c.prompt_reduce_min_tokens, 1_000);
    }

    #[test]
    fn prompt_templates_defaults_read_write_and_reset() {
        // Acceso di default; assente dal file: acceso e non scritto nel file di default.
        let c = Config::default();
        assert!(c.prompt_templates);
        let default_toml = toml::to_string_pretty(&c).unwrap();
        assert!(!default_toml.contains("prompt_templates"), "{default_toml}");
        let empty: Config = toml::from_str("").unwrap();
        assert!(empty.prompt_templates);
        let missing: Config = toml::from_str("theme = \"Dracula\"\n").unwrap();
        assert!(missing.prompt_templates);
        // Scritto a mano e riletto; il roundtrip lo conserva spento.
        let parsed: Config = toml::from_str("prompt_templates = false\n").unwrap();
        assert!(!parsed.prompt_templates);
        let s = toml::to_string_pretty(&parsed).unwrap();
        assert!(s.contains("prompt_templates = false"), "{s}");
        assert!(!toml::from_str::<Config>(&s).unwrap().prompt_templates);
        // Il metodo riporta se è cambiato qualcosa.
        let mut c = Config::default();
        assert!(!c.set_prompt_templates(true));
        assert!(c.set_prompt_templates(false));
        assert!(!c.set_prompt_templates(false));
        assert!(!c.prompt_templates);
        let saved = toml::to_string_pretty(&c).unwrap();
        assert!(saved.contains("prompt_templates = false"), "{saved}");
        assert!(!toml::from_str::<Config>(&saved).unwrap().prompt_templates);
        // Ripristino predefiniti: torna acceso.
        assert!(c.reset_prompt_defaults());
        assert!(c.prompt_templates);
        assert!(!c.reset_prompt_defaults());
    }

    #[test]
    fn prompt_prose_defaults_read_write_and_reset() {
        // Spenta di default; assente dal file: spenta e non scritta nel file di default.
        let c = Config::default();
        assert!(!c.prompt_prose && c.prompt_nli_dir.is_empty());
        let default_toml = toml::to_string_pretty(&c).unwrap();
        assert!(!default_toml.contains("prompt_prose"), "{default_toml}");
        assert!(!default_toml.contains("prompt_nli_dir"), "{default_toml}");
        let empty: Config = toml::from_str("").unwrap();
        assert!(!empty.prompt_prose && empty.prompt_nli_dir.is_empty());
        // Scritte a mano e rilette; il roundtrip le conserva.
        let parsed: Config = toml::from_str("prompt_prose = true\nprompt_nli_dir = 'C:\\modelli\\nli'\n").unwrap();
        assert!(parsed.prompt_prose);
        assert_eq!(parsed.prompt_nli_dir, "C:\\modelli\\nli");
        let s = toml::to_string_pretty(&parsed).unwrap();
        assert_eq!(toml::from_str::<Config>(&s).unwrap(), parsed);
        let mut c = parsed;
        assert!(!c.set_prompt_prose(true));
        assert!(c.set_prompt_prose(false));
        assert!(c.set_prompt_prose(true));
        // Ripristino predefiniti: torna spenta, la cartella del modello locale resta.
        assert!(c.reset_prompt_defaults());
        assert!(!c.prompt_prose);
        assert_eq!(c.prompt_nli_dir, "C:\\modelli\\nli");
        assert!(!c.reset_prompt_defaults());
    }

    #[test]
    fn smallmonk_defaults_roundtrip_and_command() {
        let c = Config::default();
        assert_eq!(c.smallmonk_engine, "claude");
        assert_eq!(c.smallmonk_model, "haiku");
        assert_eq!(c.smallmonk_effort, "");
        assert_eq!(c.smallmonk_engine_value(), Engine::Claude);
        let s = c.smallmonk_settings();
        assert_eq!((s.engine, s.model.as_str(), s.effort.as_str()), (Engine::Claude, "haiku", ""));
        assert_eq!(s.command, c.claude_command);
        // Un config.toml senza le chiavi nuove parte da Claude Code con Haiku.
        let old: Config = toml::from_str("font_size = 12.0\n").unwrap();
        assert_eq!(old.smallmonk_engine, "claude");
        assert_eq!(old.smallmonk_model, "haiku");
        assert_eq!(old.smallmonk_effort, "");
        // Scritte a mano e rilette nel roundtrip; un motore sconosciuto ripiega su Claude Code.
        let custom: Config = toml::from_str(
            "smallmonk_engine = \"codex\"\nsmallmonk_model = \"gpt-5.5\"\nsmallmonk_effort = \"high\"\ncodex_command = \"codex --full-auto\"\n",
        )
        .unwrap();
        assert_eq!(custom.smallmonk_engine_value(), Engine::Codex);
        let s = custom.smallmonk_settings();
        assert_eq!((s.engine, s.model.as_str(), s.effort.as_str()), (Engine::Codex, "gpt-5.5", "high"));
        assert_eq!(s.command, "codex --full-auto");
        let text = toml::to_string_pretty(&custom).unwrap();
        assert!(text.contains("smallmonk_engine = \"codex\""));
        assert_eq!(toml::from_str::<Config>(&text).unwrap(), custom);
        let unknown: Config = toml::from_str("smallmonk_engine = \"gemini\"\n").unwrap();
        assert_eq!(unknown.smallmonk_engine_value(), Engine::Claude);
        // L'effort vuoto non compare nel file.
        assert!(!toml::to_string_pretty(&Config::default()).unwrap().contains("smallmonk_effort"));
    }

    #[test]
    fn smallmonk_antigravity_in_an_old_config_goes_back_to_the_default() {
        let mut old: Config = toml::from_str(
            "smallmonk_engine = \"antigravity\"\nsmallmonk_model = \"gemini-4-neon\"\nsmallmonk_effort = \"high\"\n",
        )
        .unwrap();
        assert_eq!(old.smallmonk_engine_value(), Engine::Claude, "Antigravity non parte mai");
        old.normalize_smallmonk();
        let s = old.smallmonk_settings();
        assert_eq!((s.engine, s.model.as_str(), s.effort.as_str()), (Engine::Claude, "haiku", ""));
        // Un motore valido resta com'è.
        let mut codex: Config = toml::from_str("smallmonk_engine = \"codex\"\nsmallmonk_model = \"m\"\n").unwrap();
        codex.normalize_smallmonk();
        assert_eq!((codex.smallmonk_engine_value(), codex.smallmonk_model.as_str()), (Engine::Codex, "m"));
    }

    #[test]
    fn prompt_after_pinned_is_saved_and_read_back() {
        let c = Config::default();
        assert!(!c.prompt_after_pinned);
        // Assente dal file: spento; scritto a mano: rispettato e conservato.
        assert!(!toml::from_str::<Config>("").unwrap().prompt_after_pinned);
        let parsed: Config = toml::from_str("prompt_after_pinned = true\n").unwrap();
        assert!(parsed.prompt_after_pinned);
        let s = toml::to_string_pretty(&parsed).unwrap();
        assert!(s.contains("prompt_after_pinned = true"), "{s}");
        assert!(toml::from_str::<Config>(&s).unwrap().prompt_after_pinned);
        // Il metodo riporta se è cambiato qualcosa.
        let mut c = Config::default();
        assert!(c.set_prompt_after_pinned(true));
        assert!(!c.set_prompt_after_pinned(true));
        assert!(c.set_prompt_after_pinned(false));
        assert!(!c.prompt_after_pinned);
        // Ripristino predefiniti: torna spento.
        assert!(c.set_prompt_after_pinned(true));
        assert!(c.reset_prompt_defaults());
        assert!(!c.prompt_after_pinned);
    }

    #[test]
    fn prompt_window_setters_clamp_and_report_changes() {
        let mut c = Config::default();
        assert!(!c.set_prompt_new_session_tokens(100_000));
        assert!(c.set_prompt_new_session_tokens(60_000));
        assert_eq!(c.effective_prompt_new_session_tokens(), 60_000);
        // Sotto il minimo (1 token): 0 diventa 1; un file con 0 si legge come 1 effettivo.
        assert!(c.set_prompt_new_session_tokens(0));
        assert_eq!(c.prompt_new_session_tokens, 1);
        assert!(!c.set_prompt_new_session_tokens(0));
        let zero: Config = toml::from_str("prompt_new_session_tokens = 0\npaste_proposal_lines = 0\nprompt_max_attachments = 0\n").unwrap();
        assert_eq!(zero.effective_prompt_new_session_tokens(), 1);
        assert_eq!(zero.effective_paste_proposal_lines(), 1);
        assert_eq!(zero.effective_prompt_max_attachments(), 1);
        // Righe della proposta: minimo 1.
        assert!(!c.set_paste_proposal_lines(20));
        assert!(c.set_paste_proposal_lines(8));
        assert!(!c.set_paste_proposal_lines(8));
        assert!(c.set_paste_proposal_lines(0));
        assert_eq!(c.effective_paste_proposal_lines(), 1);
        // Allegati: fra 1 e il tetto.
        assert!(!c.set_prompt_max_attachments(10));
        assert!(c.set_prompt_max_attachments(25));
        assert_eq!(c.prompt_max_attachments, 25);
        assert!(c.set_prompt_max_attachments(usize::MAX));
        assert_eq!(c.prompt_max_attachments, PROMPT_MAX_ATTACHMENTS_LIMIT);
        assert!(c.set_prompt_max_attachments(0));
        assert_eq!(c.effective_prompt_max_attachments(), 1);
        // Interruttori: cambiamento solo se il valore cambia davvero.
        assert!(c.set_prompt_cache_timer(false));
        assert!(!c.set_prompt_cache_timer(false));
        assert!(c.set_paste_proposal(false));
        assert!(!c.set_paste_proposal(false));
        assert!(c.set_prompt_spell_check(false));
        assert!(!c.set_prompt_spell_check(false));
        assert!(!c.prompt_spell_check && !c.spell_check);
        assert!(c.set_prompt_spell_check(true));
        assert!(c.prompt_spell_check && c.spell_check);
        // Il file con un valore fuori intervallo si riporta nell'intervallo effettivo.
        let huge: Config = toml::from_str("prompt_max_attachments = 999\n").unwrap();
        assert_eq!(huge.effective_prompt_max_attachments(), PROMPT_MAX_ATTACHMENTS_LIMIT);
        assert_eq!(huge.prompt_max_attachments, 999, "il file letto non si modifica da solo");
        // Agenti paralleli della divisione del lavoro: minimo 1.
        assert!(!c.set_max_parallel_agents(DEFAULT_MAX_PARALLEL_AGENTS));
        assert!(c.set_max_parallel_agents(2));
        assert_eq!(c.parallel_agent_limit(), 2);
        assert!(!c.set_max_parallel_agents(2));
        assert!(c.set_max_parallel_agents(0));
        assert_eq!(c.max_parallel_agents, 1);
        assert_eq!(c.parallel_agent_limit(), 1);
    }

    #[test]
    fn prompt_preview_follows_changes_and_reset_defaults() {
        use crate::entity::workspace_settings::{PromptWindowSettings, WorkspaceSettings};
        let mut c = Config {
            theme: "Dracula".into(),
            language: "en".into(),
            spell_dictionary: vec!["spritzer".into()],
            ..Default::default()
        };
        let mut ws = WorkspaceSettings::default();
        let initial = PromptWindowSettings::from_parts(&c, &ws);
        assert_eq!(initial.new_session_tokens, 100_000);
        assert_eq!(initial.paste_proposal_lines, 20);
        assert_eq!(initial.max_attachments, 10);
        assert_eq!(initial.max_parallel_agents, 4);
        assert!(initial.cache_timer && initial.paste_proposal && initial.spell_check && initial.templates);
        assert_eq!((initial.max_cost_prompt, initial.max_cost_session), (None, None));
        assert!(initial.lint_rule_enabled("verbi_vaghi"));
        // Cambiamenti a config e workspace si riflettono subito nella fotografia da cui
        // l'anteprima si ricalcola.
        assert!(c.set_prompt_new_session_tokens(40_000));
        assert!(c.set_prompt_cache_timer(false));
        assert!(c.set_paste_proposal_lines(30));
        assert!(c.set_prompt_max_attachments(3));
        assert!(c.set_max_parallel_agents(2));
        assert!(c.set_prompt_spell_check(false));
        assert!(c.set_prompt_templates(false));
        assert!(ws.set_prompt_lint_rule_disabled("verbi_vaghi", true));
        assert!(ws.set_prompt_max_cost_prompt(Some(0.75)));
        assert!(ws.set_prompt_max_cost_session(Some(5.0)));
        assert!(ws.set_prompt_spell_word_ignored("Sccache", true));
        let after = c.prompt_window_settings(&ws);
        assert_eq!(after.new_session_tokens, 40_000);
        assert!(!after.cache_timer && !after.spell_check && !after.templates);
        assert_eq!(after.paste_proposal_lines, 30);
        assert_eq!(after.max_attachments, 3);
        assert_eq!(after.max_parallel_agents, 2);
        assert!(!after.lint_rule_enabled("verbi_vaghi"));
        assert!(after.lint_rule_enabled("enfasi"));
        assert_eq!(after.max_cost_prompt, Some(0.75));
        assert_eq!(after.max_cost_session, Some(5.0));
        assert!(after.spell_word_ignored("sccache"));
        assert!(!after.spell_word_ignored("cargo"));
        assert_ne!(after, initial);
        assert_eq!(after, PromptWindowSettings::from_parts(&c, &ws));
        // «Ripristina predefiniti»: config e workspace tornano ai valori di partenza, il resto
        // (tema, lingua, dizionario personale, codifica) resta.
        ws.encoding = Some("utf-16le".into());
        assert!(c.reset_prompt_window_defaults(&mut ws));
        assert!(!c.reset_prompt_window_defaults(&mut ws));
        assert_eq!(PromptWindowSettings::from_parts(&c, &ws), initial);
        assert_eq!((c.theme.as_str(), c.language.as_str()), ("Dracula", "en"));
        assert_eq!(c.spell_dictionary, vec!["spritzer".to_string()]);
        assert_eq!(ws.encoding.as_deref(), Some("utf-16le"));
        // Solo config: reset non tocca workspace; solo workspace: reset non tocca config.
        assert!(ws.set_prompt_spell_word_ignored("x", true));
        assert!(c.set_prompt_spell_check(false));
        assert!(c.reset_prompt_defaults());
        assert!(!c.reset_prompt_defaults());
        assert!(c.prompt_spell_check && c.spell_check && c.prompt_templates);
        assert!(ws.prompt_spell_word_ignored("x"), "config non tocca il workspace");
        assert!(ws.reset_prompt_defaults());
        assert!(!ws.prompt_spell_word_ignored("x"));
        assert_eq!(ws.encoding.as_deref(), Some("utf-16le"));
    }
}
