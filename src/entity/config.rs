//! Impostazioni utente in `%APPDATA%\spritzer\config.toml` (modificabili anche a mano).

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;

use crate::entity::agent_env::AgentEnv;
use crate::entity::sandbox::SandboxConfig;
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
    pub paste_proposal_lines: usize,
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
    /// Soglia di contesto (token) oltre la quale la finestra del prompt suggerisce una sessione
    /// nuova se il prompt non tocca i file della sessione di destinazione (vedi
    /// `src/entity/prompt/session.rs`); predefinita 100.000.
    #[serde(default = "default_prompt_new_session_tokens")]
    pub prompt_new_session_tokens: u64,
    /// Template agenti per il launcher (`Ctrl+B Spazio`): sezioni `[[templates]]` con `name`,
    /// `command` (eseguito con cmd /c) e `cwd` facoltativa. Ultimo campo: in TOML le tabelle
    /// vanno dopo i valori semplici.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub templates: Vec<Template>,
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
            language: default_language(),
            spell_check: true,
            spell_dictionary: Vec::new(),
            font_family: "Cascadia Mono".into(),
            font_size: 11.0,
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
            explorer: true,
            editor_width: DEFAULT_EDITOR_FRAC,
            browser_width: 0.5,
            sidebar_width: DEFAULT_SIDEBAR_W,
            max_panes: 8,
            max_parallel_agents: DEFAULT_MAX_PARALLEL_AGENTS,
            link_routing: "auto".into(),
            claude_plan: String::new(),
            claude_plan_detected: None,
            codex_plan: String::new(),
            claude_statusline_prev: String::new(),
            sandbox: SandboxConfig::default(),
            keys: KeysConfig::default(),
            ssh: SshConfig::default(),
            sql: SqlConfig::default(),
            agent_env: AgentEnv::default(),
            prompt_new_session_tokens: default_prompt_new_session_tokens(),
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

fn default_prompt_new_session_tokens() -> u64 {
    crate::entity::prompt::session::DEFAULT_NEW_SESSION_TOKENS
}

fn default_max_parallel_agents() -> usize {
    DEFAULT_MAX_PARALLEL_AGENTS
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
}
