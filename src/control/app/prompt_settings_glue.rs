//! Finestra del prompt: pannello impostazioni dedicato (#191). Il pannello sta in
//! `boundary/ui/explorer/prompt_settings.rs`; qui si applicano le modifiche ai due posti
//! giusti (`config.toml` per le soglie globali, `layout.json` del workspace per lint, costi e
//! parole ignorate), si salvano e si fa ricalcolare subito l'anteprima.
//!
//! «Ripristina predefiniti» rimette le sole impostazioni della finestra del prompt, senza
//! toccare il resto di `config.toml` né tema, lingua e codifica del workspace.

use super::App;
use super::prompt_prose_glue::{ProseChoice, needs_confirm};
use crate::boundary::ui::explorer::{ProseAction, PromptSetting, SettingsOp};
use crate::entity::config::Config;
use crate::entity::i18n::fill;
use crate::entity::nli::ModelState;
use crate::entity::workspace_settings::{PromptWindowSettings, WorkspaceSettings};

fn parse_cost(value: &str) -> Option<Option<f64>> {
    let t = value.trim();
    if t.is_empty() {
        return Some(None);
    }
    let v = t.replace(',', ".").parse::<f64>().ok()?;
    (v.is_finite() && v >= 0.0).then_some(Some(v))
}

/// Applica una singola impostazione a `config` (chiavi globali) o `workspace` (chiavi del
/// workspace). Restituisce `(config_changed, workspace_changed)`; un valore non valido non
/// cambia niente.
pub(super) fn apply_prompt_setting(
    config: &mut Config,
    workspace: &mut WorkspaceSettings,
    key: &PromptSetting,
    value: &str,
) -> (bool, bool) {
    match key {
        PromptSetting::NewSessionTokens => match value.trim().parse::<u64>() {
            Ok(n) => (config.set_prompt_new_session_tokens(n), false),
            Err(_) => (false, false),
        },
        PromptSetting::ReduceMinTokens => match value.trim().parse::<u64>() {
            Ok(n) => (config.set_prompt_reduce_min_tokens(n), false),
            Err(_) => (false, false),
        },
        PromptSetting::CacheTimer => (config.set_prompt_cache_timer(value == "1"), false),
        PromptSetting::PasteProposal => (config.set_paste_proposal(value == "1"), false),
        PromptSetting::PasteProposalLines => match value.trim().parse::<usize>() {
            Ok(n) => (config.set_paste_proposal_lines(n), false),
            Err(_) => (false, false),
        },
        PromptSetting::MaxAttachments => match value.trim().parse::<usize>() {
            Ok(n) => (config.set_prompt_max_attachments(n), false),
            Err(_) => (false, false),
        },
        PromptSetting::MaxParallelAgents => match value.trim().parse::<usize>() {
            Ok(n) => (config.set_max_parallel_agents(n), false),
            Err(_) => (false, false),
        },
        PromptSetting::SpellCheck => (config.set_prompt_spell_check(value == "1"), false),
        PromptSetting::Templates => (config.set_prompt_templates(value == "1"), false),
        PromptSetting::Prose => (config.set_prompt_prose(value == "1"), false),
        PromptSetting::ProseModel => (false, false),
        PromptSetting::LintRule(rule) => {
            (false, workspace.set_prompt_lint_rule_disabled(rule.id(), value != "1"))
        }
        PromptSetting::MaxCostPrompt => match parse_cost(value) {
            Some(v) => (false, workspace.set_prompt_max_cost_prompt(v)),
            None => (false, false),
        },
        PromptSetting::MaxCostSession => match parse_cost(value) {
            Some(v) => (false, workspace.set_prompt_max_cost_session(v)),
            None => (false, false),
        },
        PromptSetting::SpellIgnored(word) => {
            (false, workspace.set_prompt_spell_word_ignored(word, value == "1"))
        }
    }
}

/// «Ripristina predefiniti» delle impostazioni della finestra del prompt in `config.toml` e
/// `layout.json` del workspace: `(config_changed, workspace_changed)`.
pub(super) fn reset_prompt_settings(config: &mut Config, workspace: &mut WorkspaceSettings) -> (bool, bool) {
    (config.reset_prompt_defaults(), workspace.reset_prompt_defaults())
}

impl App {
    /// Allinea la vista alla fotografia effettiva delle impostazioni della finestra (config +
    /// workspace); true se è cambiato qualcosa.
    pub(super) fn prompt_settings_sync(&mut self) -> bool {
        let default = WorkspaceSettings::default();
        let ws = self.tabs.get(self.active).map(|t| &t.settings).unwrap_or(&default);
        let mut snapshot: PromptWindowSettings = self.config.prompt_window_settings(ws);
        snapshot.prose_model = self.prompt_prose_model_state();
        self.explorer.set_prompt_settings(snapshot)
    }

    /// Operazione chiesta dal pannello impostazioni della finestra del prompt.
    pub(super) fn prompt_settings_op(&mut self, op: SettingsOp) {
        match op {
            SettingsOp::Open | SettingsOp::Close => {
                self.prompt_settings_sync();
            }
            SettingsOp::Set(key, value) => {
                // Alla prima accensione, senza modello, si chiede conferma del download.
                let mut download = false;
                if needs_confirm(&key, &value, &self.prompt_prose_model_state()) {
                    match self.prompt_prose_ask() {
                        ProseChoice::Download => download = true,
                        ProseChoice::RulesOnly => {}
                        ProseChoice::Cancel => return,
                    }
                }
                let Some(tab) = self.tabs.get_mut(self.active) else { return };
                let (config_changed, ws_changed) =
                    apply_prompt_setting(&mut self.config, &mut tab.settings, &key, &value);
                self.prompt_settings_saved(config_changed, ws_changed);
                if download {
                    self.prompt_prose_download();
                }
            }
            SettingsOp::Prose(action) => match action {
                ProseAction::Download => self.prompt_prose_download(),
                ProseAction::Cancel => self.prompt_prose_cancel(),
                ProseAction::Delete => self.prompt_prose_delete(),
            },
            SettingsOp::Reset => {
                let Some(tab) = self.tabs.get_mut(self.active) else { return };
                let (config_changed, ws_changed) = reset_prompt_settings(&mut self.config, &mut tab.settings);
                self.prompt_settings_saved(config_changed, ws_changed);
            }
        }
        self.invalidate();
        self.dock_invalidate();
    }

    /// Dopo una modifica dal pannello: salva dove serve, aggiorna l'anteprima e il pannello.
    fn prompt_settings_saved(&mut self, config_changed: bool, ws_changed: bool) {
        if config_changed
            && let Err(e) = self.config.save()
        {
            self.status_msg = fill("salvataggio impostazioni: {}", &[&e.to_string()]);
        }
        if ws_changed {
            self.save();
        }
        if config_changed || ws_changed {
            // A funzione spenta non resta un download in corso.
            if !self.config.prompt_prose
                && matches!(self.prompt_prose_model_state(), ModelState::Downloading { .. })
            {
                self.prompt_prose_cancel();
            }
            let max = self.config.effective_prompt_max_attachments();
            self.prompt.attach.list.set_limit(max);
            self.prompt_analyze_now();
            self.prompt_cache_refresh(true);
            self.prompt_settings_sync();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::prompt::lint::RuleId;

    #[test]
    fn every_setting_writes_the_right_key_and_reset_restores_it() {
        let config = Config::default();
        let workspace = WorkspaceSettings::default();
        let mut c = config.clone();
        let mut w = workspace;
        w.encoding = Some("utf-16le".into());

        let set = |c: &mut Config, w: &mut WorkspaceSettings, k: PromptSetting, v: &str| apply_prompt_setting(c, w, &k, v);

        assert_eq!(set(&mut c, &mut w, PromptSetting::NewSessionTokens, "42000"), (true, false));
        assert_eq!(c.prompt_new_session_tokens, 42_000);
        assert_eq!(set(&mut c, &mut w, PromptSetting::ReduceMinTokens, "250"), (true, false));
        assert_eq!(c.prompt_reduce_min_tokens, 250);
        assert_eq!(set(&mut c, &mut w, PromptSetting::ReduceMinTokens, "x"), (false, false));
        assert_eq!(set(&mut c, &mut w, PromptSetting::CacheTimer, "0"), (true, false));
        assert!(!c.prompt_cache_timer);
        assert_eq!(set(&mut c, &mut w, PromptSetting::PasteProposal, "0"), (true, false));
        assert!(!c.paste_proposal);
        assert_eq!(set(&mut c, &mut w, PromptSetting::PasteProposalLines, "8"), (true, false));
        assert_eq!(c.paste_proposal_lines, 8);
        assert_eq!(set(&mut c, &mut w, PromptSetting::MaxAttachments, "25"), (true, false));
        assert_eq!(c.prompt_max_attachments, 25);
        assert_eq!(set(&mut c, &mut w, PromptSetting::MaxParallelAgents, "3"), (true, false));
        assert_eq!(c.max_parallel_agents, 3);
        assert_eq!(c.parallel_agent_limit(), 3);
        assert_eq!(set(&mut c, &mut w, PromptSetting::MaxParallelAgents, "0"), (true, false));
        assert_eq!(c.max_parallel_agents, 1);
        assert_eq!(set(&mut c, &mut w, PromptSetting::MaxParallelAgents, "4"), (true, false));
        assert_eq!(c.max_parallel_agents, 4);
        assert_eq!(set(&mut c, &mut w, PromptSetting::SpellCheck, "0"), (true, false));
        assert!(!c.prompt_spell_check && !c.spell_check);
        assert_eq!(set(&mut c, &mut w, PromptSetting::Templates, "0"), (true, false));
        assert!(!c.prompt_templates);
        assert_eq!(set(&mut c, &mut w, PromptSetting::Templates, "0"), (false, false));
        assert_eq!(set(&mut c, &mut w, PromptSetting::Prose, "1"), (true, false));
        assert!(c.prompt_prose);
        assert_eq!(set(&mut c, &mut w, PromptSetting::Prose, "1"), (false, false));
        assert_eq!(set(&mut c, &mut w, PromptSetting::ProseModel, "1"), (false, false));
        assert_eq!(set(&mut c, &mut w, PromptSetting::MaxAttachments, "999"), (true, false));
        assert_eq!(c.effective_prompt_max_attachments(), 50);

        assert_eq!(set(&mut c, &mut w, PromptSetting::LintRule(RuleId::VerbiVaghi), "0"), (false, true));
        assert!(w.prompt_lint_rule_disabled("verbi_vaghi"));
        assert_eq!(set(&mut c, &mut w, PromptSetting::MaxCostPrompt, "0,75"), (false, true));
        assert_eq!(w.prompt_max_cost_prompt(), Some(0.75));
        assert_eq!(set(&mut c, &mut w, PromptSetting::MaxCostSession, "5"), (false, true));
        assert_eq!(w.prompt_max_cost_session(), Some(5.0));
        assert_eq!(set(&mut c, &mut w, PromptSetting::SpellIgnored("Sccache".into()), "1"), (false, true));
        assert!(w.prompt_spell_word_ignored("sccache"));

        // I valori stanno nelle chiavi giuste: config.toml e layout.json li rileggono uguali.
        let toml = toml::to_string_pretty(&c).unwrap();
        for key in [
            "prompt_new_session_tokens = 42000",
            "prompt_reduce_min_tokens = 250",
            "prompt_cache_timer = false",
            "paste_proposal = false",
            "paste_proposal_lines = 8",
            "prompt_max_attachments = 50",
            "max_parallel_agents = 4",
            "prompt_spell_check = false",
            "prompt_templates = false",
            "prompt_prose = true",
            "spell_check = false",
        ] {
            assert!(toml.contains(key), "manca {key} in {toml}");
        }
        assert_eq!(toml::from_str::<Config>(&toml).unwrap(), c);
        let json = serde_json::to_string(&w).unwrap();
        for key in [
            "\"prompt_lint_disabled\":[\"verbi_vaghi\"]",
            "\"budget\":{\"max_prompt\":0.75,\"max_session\":5.0}",
            "\"spell_ignored\":[\"sccache\"]",
            "\"encoding\":\"utf-16le\"",
        ] {
            assert!(json.contains(key), "manca {key} in {json}");
        }
        assert_eq!(serde_json::from_str::<WorkspaceSettings>(&json).unwrap(), w);

        // Un valore non valido non cambia niente.
        assert_eq!(set(&mut c, &mut w, PromptSetting::NewSessionTokens, "x"), (false, false));
        assert_eq!(set(&mut c, &mut w, PromptSetting::MaxParallelAgents, "x"), (false, false));
        assert_eq!(set(&mut c, &mut w, PromptSetting::MaxCostSession, "-2"), (false, false));
        assert_eq!(c.prompt_new_session_tokens, 42_000);
        assert_eq!(set(&mut c, &mut w, PromptSetting::MaxParallelAgents, "5"), (true, false));
        assert_eq!(c.max_parallel_agents, 5);

        // «Ripristina predefiniti»: soglie e workspace tornano ai valori iniziali, la codifica e il
        // resto di config.toml restano.
        c.theme = "Dracula".into();
        let (cc, wc) = reset_prompt_settings(&mut c, &mut w);
        assert!(cc && wc);
        assert_eq!(c.prompt_new_session_tokens, config.prompt_new_session_tokens);
        assert!(c.prompt_cache_timer && c.paste_proposal && c.prompt_spell_check && c.spell_check);
        assert!(c.prompt_templates);
        assert!(!c.prompt_prose);
        assert_eq!(c.paste_proposal_lines, config.paste_proposal_lines);
        assert_eq!(c.prompt_reduce_min_tokens, config.prompt_reduce_min_tokens);
        assert_eq!(c.prompt_max_attachments, config.prompt_max_attachments);
        assert_eq!(c.max_parallel_agents, config.max_parallel_agents);
        assert_eq!(c.theme, "Dracula");
        assert!(w.prompt_lint_disabled.is_empty() && w.spell_ignored.is_empty());
        assert_eq!(w.prompt_max_cost_prompt(), None);
        assert_eq!(w.prompt_max_cost_session(), None);
        assert_eq!(w.encoding.as_deref(), Some("utf-16le"));
        assert_eq!(reset_prompt_settings(&mut c, &mut w), (false, false));
    }
}
