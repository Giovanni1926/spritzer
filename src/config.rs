//! Impostazioni utente in `%APPDATA%\spritzer\config.toml` (modificabili anche a mano).

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub theme: String,
    pub font_family: String,
    pub font_size: f32,
    /// Suono quando un agente finisce (`done`): id da `sound::CHOICES` o percorso di un .wav.
    pub sound_done: String,
    /// Suono quando un agente attende il tuo input (`blocked`).
    pub sound_blocked: String,
    /// Suona solo se l'agente non è il pane che stai guardando (o la finestra non è in primo piano).
    pub sound_only_unfocused: bool,
    pub scrollback: usize,
    /// Barra del consumo (Claude Code / Codex) sopra la barra di stato.
    #[serde(default = "yes")]
    pub usage_bar: bool,
    /// Riga di comando della shell. Vuota = `pwsh.exe` se è nel PATH, altrimenti `powershell.exe`.
    pub shell_command: String,
    /// Comando per le shell "Claude Code" (riga eseguita con cmd /c: vanno bene gli shim npm).
    pub claude_command: String,
    /// Comando per le shell "Codex".
    pub codex_command: String,
    /// Pannello explorer (file della cartella del pane attivo) visibile a destra.
    pub explorer: bool,
    /// Larghezza dell'editor di file accanto all'explorer, come frazione dello spazio di pane + pannello.
    pub editor_width: f32,
    /// Piano Claude (id da `usage::CLAUDE_PLANS`, vuoto = non impostato).
    #[serde(default)]
    pub claude_plan: String,
    /// Piano Codex (id da `usage::CODEX_PLANS`, vuoto = non impostato).
    #[serde(default)]
    pub codex_plan: String,
    /// `statusLine` di Claude Code che c'era prima del collegamento a spritzer (JSON), da
    /// eseguire a valle del bridge e da ripristinare allo scollegamento. Vuoto = nessuna.
    #[serde(default)]
    pub claude_statusline_prev: String,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            theme: "Catppuccin Mocha".into(),
            font_family: "Cascadia Mono".into(),
            font_size: 11.0,
            sound_done: "spritzer:drop".into(),
            sound_blocked: "spritzer:bell".into(),
            sound_only_unfocused: false,
            scrollback: 5000,
            usage_bar: true,
            shell_command: String::new(),
            claude_command: "claude".into(),
            codex_command: "codex".into(),
            explorer: false,
            editor_width: crate::explorer::DEFAULT_EDITOR_FRAC,
            claude_plan: String::new(),
            codex_plan: String::new(),
            claude_statusline_prev: String::new(),
        }
    }
}

fn yes() -> bool {
    true
}

pub fn path() -> Option<PathBuf> {
    let base = std::env::var_os("APPDATA")?;
    Some(PathBuf::from(base).join("spritzer").join("config.toml"))
}

impl Config {
    pub fn load() -> Self {
        let Some(p) = path() else { return Self::default() };
        match std::fs::read_to_string(&p) {
            Ok(s) => toml::from_str(&s).unwrap_or_default(),
            Err(_) => Self::default(),
        }
    }

    pub fn save(&self) -> std::io::Result<()> {
        let Some(p) = path() else { return Ok(()) };
        if let Some(dir) = p.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let text = toml::to_string_pretty(self).map_err(std::io::Error::other)?;
        // Scrittura atomica: file temporaneo + rename.
        let tmp = p.with_extension("toml.tmp");
        std::fs::write(&tmp, text)?;
        std::fs::rename(tmp, p)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_and_defaults_for_missing_keys() {
        let c = Config { theme: "Dracula".into(), font_size: 13.0, ..Default::default() };
        let s = toml::to_string_pretty(&c).unwrap();
        assert_eq!(toml::from_str::<Config>(&s).unwrap(), c);
        let partial: Config = toml::from_str("font_size = 14.0").unwrap();
        assert_eq!(partial.font_size, 14.0);
        assert_eq!(partial.theme, Config::default().theme);
    }
}
