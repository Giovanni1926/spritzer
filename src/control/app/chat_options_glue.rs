//! Tendine sotto il campo di una conversazione (#249): apertura dell'elenco, scelta e ultimo elenco
//! dichiarato da ogni agente.
//!
//! Le voci vengono da `entity::chat::options`, l'elenco a discesa è `boundary/ui/chat/picker.rs`
//! sopra il menu dell'app. Le scelte valgono dal messaggio dopo: ci pensa il motore.

use super::App;
use super::menus::MenuCtx;
use super::panes::PaneState;
use crate::boundary::ui::chat::picker::{self, Entry};
use crate::entity::chat::options::{self, Setting};
use crate::entity::chat::{AgentOptions, Conversation, PermissionMode};
use crate::entity::i18n::tr_str;
use crate::entity::layout::PaneId;

/// Valore di una voce dell'elenco.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Value {
    Mode(PermissionMode),
    Model(String),
    Effort(String),
}

/// Elenco aperto: di chi è e che cosa vale ogni voce.
pub(super) struct Picked {
    pane: PaneId,
    setting: Setting,
    values: Vec<Value>,
}

/// Voci di una tendina e il loro valore.
fn entries(conv: &Conversation, cached: Option<&AgentOptions>, setting: Setting) -> Vec<(Entry, Value)> {
    let declared = options::declared(conv, cached);
    let entry = |label: String, detail: String, current: bool| Entry { label, detail, current };
    match setting {
        Setting::Mode => options::modes(declared)
            .into_iter()
            .map(|m| (entry(tr_str(options::mode_label(m)).to_string(), String::new(), m == conv.mode()), Value::Mode(m)))
            .collect(),
        Setting::Model => declared
            .map(|o| o.models.as_slice())
            .unwrap_or_default()
            .iter()
            .map(|m| {
                let name = if m.name.is_empty() { m.id.clone() } else { m.name.clone() };
                let provider = m.provider.clone().unwrap_or_default();
                (entry(name, provider, conv.model() == Some(m.id.as_str())), Value::Model(m.id.clone()))
            })
            .collect(),
        Setting::Effort => {
            let Some(model) = options::model(conv, declared) else { return Vec::new() };
            let current = options::effort(conv, model).map(|e| e.id.as_str());
            model
                .efforts
                .iter()
                .map(|e| (entry(e.name.clone(), String::new(), current == Some(e.id.as_str())), Value::Effort(e.id.clone())))
                .collect()
        }
    }
}

impl App {
    /// Apre l'elenco di una tendina sopra di essa. Se l'agente non ha ancora detto i suoi elenchi
    /// lo si avvia: intanto si vede l'ultimo noto, che si aggiorna quando risponde.
    pub(super) fn chat_open_options(&mut self, id: PaneId, setting: Setting) {
        if self.panes.get(&id).and_then(PaneState::chat).is_some_and(|c| c.conversation.options().models.is_empty()) {
            self.chat_warm(id);
        }
        self.chat_show_options(id, setting, "");
    }

    fn chat_show_options(&mut self, id: PaneId, setting: Setting, query: &str) {
        let Some(chat) = self.panes.get(&id).and_then(PaneState::chat) else { return };
        let start = chat.view.start.anchor(setting);
        let Some(anchor) = start.or_else(|| chat.view.options.rect(setting)) else { return };
        let (entries, values): (Vec<Entry>, Vec<Value>) =
            entries(&chat.conversation, self.chat_catalog.get(&chat.engine), setting).into_iter().unzip();
        let menu = picker::menu(&entries, "Cerca un modello", "Elenco non ancora disponibile");
        let y = if start.is_some() { anchor.y + anchor.h } else { anchor.y };
        self.open_menu(menu, MenuCtx::ChatOption(Picked { pane: id, setting, values }), anchor.x, y);
        if let Some((open, _)) = self.menu.as_mut() {
            if start.is_none() {
                open.place_above(anchor);
            }
            if let Some(i) = entries.iter().position(|e| e.current) {
                open.highlight(i as u32 + 1);
            }
            open.set_query(query);
        }
    }

    /// Voce scelta nell'elenco (`id` = posizione più uno).
    pub(super) fn chat_option_chosen(&mut self, picked: Picked, id: u32) {
        let Some(value) = (id as usize).checked_sub(1).and_then(|i| picked.values.get(i)).cloned() else { return };
        if matches!(value, Value::Model(_) | Value::Effort(_)) {
            self.chat_drop_preset(picked.pane);
        }
        self.chat_act(picked.pane, |c, now| match value {
            Value::Mode(m) if m != c.mode() => c.set_mode(m, now),
            Value::Model(m) if c.model() != Some(m.as_str()) => c.set_model(&m, now),
            Value::Effort(e) if c.effort() != Some(e.as_str()) => c.set_effort(&e, now),
            _ => Default::default(),
        });
        self.chat_remember(picked.pane);
    }

    /// L'agente del pane `id` ha dichiarato i suoi elenchi: si ricordano per le altre conversazioni
    /// e l'elenco aperto si ridisegna con quelli.
    pub(super) fn chat_options_declared(&mut self, id: PaneId) {
        let Some(chat) = self.panes.get(&id).and_then(PaneState::chat) else { return };
        let declared = chat.conversation.options();
        if !declared.models.is_empty() {
            self.chat_catalog.insert(chat.engine, declared.clone());
        }
        self.chat_resolve_preset(id);
        let open = self.menu.as_ref().and_then(|(m, ctx)| match ctx {
            MenuCtx::ChatOption(p) if p.pane == id => Some((p.setting, m.query().to_string())),
            _ => None,
        });
        if let Some((setting, query)) = open {
            self.chat_show_options(id, setting, &query);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::chat::{ChatEvent, EffortOption, ModelOption};

    fn cached() -> AgentOptions {
        let effort = |i: &str| EffortOption { id: i.into(), name: i.to_uppercase() };
        AgentOptions {
            models: vec![
                ModelOption { id: "g".into(), name: "Grande".into(), provider: Some("Forn".into()), efforts: vec![effort("low"), effort("high")], ..Default::default() },
                ModelOption { id: "p".into(), ..Default::default() },
            ],
            modes: vec![PermissionMode::Ask, PermissionMode::Plan],
            ..Default::default()
        }
    }

    #[test]
    fn voci_dall_ultimo_elenco_noto() {
        let mut c = Conversation::default();
        c.apply(ChatEvent::Selected { model: Some("g".into()), effort: Some("high".into()), mode: None }, 1);
        let cached = cached();
        let models = entries(&c, Some(&cached), Setting::Model);
        assert_eq!((models[0].0.label.as_str(), models[0].0.detail.as_str(), models[0].0.current), ("Grande", "Forn", true));
        assert_eq!((models[1].0.label.as_str(), &models[1].1), ("p", &Value::Model("p".into())));
        let levels = entries(&c, Some(&cached), Setting::Effort);
        assert_eq!((levels.len(), levels[1].0.current), (2, true));
        let modes: Vec<Value> = entries(&c, Some(&cached), Setting::Mode).into_iter().map(|(_, v)| v).collect();
        assert_eq!(modes, [Value::Mode(PermissionMode::Ask), Value::Mode(PermissionMode::Plan)]);
    }

    #[test]
    fn senza_elenco_niente_modelli_e_le_modalita_comuni() {
        let c = Conversation::default();
        assert!(entries(&c, None, Setting::Model).is_empty() && entries(&c, None, Setting::Effort).is_empty());
        let modes = entries(&c, None, Setting::Mode);
        assert_eq!(modes.len(), 3);
        assert!(modes[0].0.current);
    }
}
