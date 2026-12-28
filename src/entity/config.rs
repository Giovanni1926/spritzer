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
/// Soglia predefinita sotto la quale il materiale incollato non perde dati (#214).
pub const DEFAULT_PROMPT_REDUCE_MIN_TOKENS: u64 = 1_000;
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
    /// Controllo ortografico e grammaticale nel campo delle conversazioni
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
    /// Fino a quanti token (per blocco, dopo la compattazione) log, JSON e griglie restano interi con
    /// «Pulisci» (#214). Predefinito 1.000; 0 riduce sempre.
    #[serde(default = "default_prompt_reduce_min_tokens")]
    pub prompt_reduce_min_tokens: u64,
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
            prompt_reduce_min_tokens: DEFAULT_PROMPT_REDUCE_MIN_TOKENS,
            smallmonk_engine: default_smallmonk_engine(),
            smallmonk_model: default_smallmonk_model(),
            smallmonk_effort: String::new(),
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

fn default_language() -> String {
    "it".into()
}

fn default_smallmonk_engine() -> String {
    DEFAULT_ENGINE.id().to_string()
}

fn default_smallmonk_model() -> String {
    DEFAULT_MODEL.to_string()
}

fn default_prompt_reduce_min_tokens() -> u64 {
    DEFAULT_PROMPT_REDUCE_MIN_TOKENS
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

impl Config {
    /// «Mostra di nuovo i suggerimenti»: svuota l'elenco dei suggerimenti già visti.
    pub fn reset_hints_seen(&mut self) {
        self.hints_seen.clear();
    }

    /// Imposta la velocità dell'indicizzazione (`index_speed`); true se è cambiato qualcosa.
    pub fn set_index_speed(&mut self, speed: IndexSpeed) -> bool {
        let changed = self.index_speed != speed;
        self.index_speed = speed;
        changed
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
    fn prompt_reduce_min_tokens_default_and_roundtrip() {
        assert_eq!(Config::default().prompt_reduce_min_tokens, 1_000);
        assert_eq!(toml::from_str::<Config>("").unwrap().prompt_reduce_min_tokens, 1_000);
        let parsed: Config = toml::from_str("prompt_reduce_min_tokens = 250\n").unwrap();
        assert_eq!(parsed.prompt_reduce_min_tokens, 250);
        assert!(toml::to_string_pretty(&parsed).unwrap().contains("prompt_reduce_min_tokens = 250"));
    }

    /// Le chiavi della finestra Prompt Cleaner (e del modello locale che usava) restano nei
    /// `config.toml` di chi l'aveva: si leggono senza errori, non cambiano niente e non si riscrivono.
    #[test]
    fn keys_of_the_removed_prompt_window_are_ignored() {
        const OLD: [&str; 12] = [
            "paste_proposal = false",
            "paste_proposal_lines = 5",
            "prompt_cache_timer = false",
            "prompt_new_session_tokens = 60000",
            "prompt_max_attachments = 4",
            "prompt_spell_check = false",
            "prompt_templates = false",
            "prompt_prose = true",
            "prompt_after_pinned = true",
            "max_parallel_agents = 3",
            "prompt_window_keys = \"qualsiasi\"",
            "prompt_nli_dir = 'C:\\modelli\\nli'",
        ];
        let kept = "font_size = 14.0\nspell_check = true\nprompt_reduce_min_tokens = 250\nspell_dictionary = [\"spritzer\"]\n";
        let old: Config = toml::from_str(&format!("{}\n{kept}", OLD.join("\n"))).unwrap();
        assert_eq!(old, toml::from_str(kept).unwrap());
        assert_eq!((old.font_size, old.spell_check, old.prompt_reduce_min_tokens), (14.0, true, 250));
        let written = toml::to_string_pretty(&old).unwrap();
        for line in OLD {
            let key = line.split(' ').next().unwrap();
            assert!(!written.contains(key), "{key} riscritta: {written}");
        }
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
}
