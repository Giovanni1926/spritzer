//! Tendine sotto il campo di una conversazione (#249): apertura dell'elenco, scelta e ultimo elenco
//! dichiarato da ogni agente.
//!
//! Le voci vengono da `entity::chat::options`, l'elenco a discesa è `boundary/ui/chat/picker.rs`
//! sopra il menu dell'app. Le scelte valgono dal messaggio dopo: ci pensa il motore.

use super::App;
use super::menus::MenuCtx;
use super::panes::PaneState;
use crate::boundary::system::chat_models;
use crate::boundary::ui::chat::picker::{self, Entry};
use crate::entity::chat::options::{self, Setting};
use crate::entity::chat::{AgentOptions, Conversation, Engine, PermissionMode};
use crate::entity::i18n::{tr, tr_str};
use crate::entity::layout::PaneId;

/// Valore di una voce dell'elenco.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Value {
    Mode(PermissionMode),
    /// «Consenti tutto»: lo fa Spritzer, quindi c'è con ogni agente.
    AllowAll,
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
            .map(|m| (entry(tr_str(options::mode_label(m)).to_string(), String::new(), m == conv.mode() && !conv.allow_all()), Value::Mode(m)))
            .chain([(entry(tr("Consenti tutto").to_string(), tr("finché resta aperta").to_string(), conv.allow_all()), Value::AllowAll)])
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

    pub(super) fn chat_show_options(&mut self, id: PaneId, setting: Setting, query: &str) {
        let Some(chat) = self.panes.get(&id).and_then(PaneState::chat) else { return };
        let start = chat.view.start.anchor(setting);
        let Some(anchor) = start.or_else(|| chat.view.options.rect(setting)) else { return };
        let (entries, values): (Vec<Entry>, Vec<Value>) =
            entries(&chat.conversation, self.chat_catalog.get(&chat.engine), setting).into_iter().unzip();
        let known = setting == Setting::Model && self.chat_catalog.contains_key(&chat.engine);
        let menu = picker::menu(&entries, "Cerca un modello", if known { "L'agente non dichiara modelli da scegliere" } else { "Elenco non ancora disponibile" });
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
        let allow_all = value == Value::AllowAll;
        self.chat_act(picked.pane, |c, now| match value {
            Value::Mode(m) if m != c.mode() || c.allow_all() => c.set_mode(m, now),
            Value::AllowAll => c.choose_allow_all(now),
            Value::Model(m) if c.model() != Some(m.as_str()) => c.set_model(&m, now),
            Value::Effort(e) if c.effort() != Some(e.as_str()) => c.set_effort(&e, now),
            _ => Default::default(),
        });
        if allow_all {
            // Una delega già aperta può avere permessi in attesa: ora passano da soli.
            self.delegate_sync();
        }
        self.chat_remember(picked.pane);
    }

    /// Ricorda gli elenchi di un agente, anche per il prossimo avvio.
    fn chat_learn(&mut self, engine: Engine, options: AgentOptions) {
        // Chi non dichiara modelli non cancella quelli già noti.
        let known = self.chat_catalog.get(&engine);
        if known == Some(&options) || (options.models.is_empty() && known.is_some()) {
            return;
        }
        self.chat_catalog.insert(engine, options);
        // Se non si salva, al prossimo avvio si richiedono.
        let _ = chat_models::save(chat_models::path().as_deref(), &self.chat_catalog);
    }

    /// Elenchi arrivati dalla lettura all'avvio.
    pub(super) fn chat_models_arrived(&mut self) {
        let answers = self.chat_models.take();
        for chat_models::Answer { engine, options, commands } in answers {
            self.chat_learn(engine, options);
            if !commands.is_empty() && self.chat_known_commands.get(&engine) != Some(&commands) {
                self.chat_known_commands.insert(engine, commands);
                let _ = chat_models::save(chat_models::commands_path().as_deref(), &self.chat_known_commands);
            }
            let same = |p: &PaneState| p.chat().is_some_and(|c| c.engine == engine && !c.is_delegate());
            let panes: Vec<PaneId> = self.panes.iter().filter(|(_, p)| same(p)).map(|(id, _)| *id).collect();
            for id in panes {
                self.chat_resolve_preset(id);
                self.chat_refresh_options(id);
            }
            self.relayout();
            self.invalidate();
        }
        // Una conversazione aperta durante la lettura non ha avviato il suo agente: se di quello non
        // si è saputo niente si prova da lì.
        if self.chat_models.finished() {
            self.chat_opened(self.tabs[self.active].layout.focus);
        }
    }

    /// L'agente del pane `id` ha dichiarato i suoi elenchi: si ricordano per le altre conversazioni
    /// e l'elenco aperto si ridisegna con quelli.
    pub(super) fn chat_options_declared(&mut self, id: PaneId) {
        let Some(chat) = self.panes.get(&id).and_then(PaneState::chat) else { return };
        let declared = chat.conversation.options();
        if !declared.models.is_empty() {
            let (engine, options) = (chat.engine, declared.clone());
            self.chat_learn(engine, options);
        }
        self.chat_resolve_preset(id);
        self.chat_refresh_options(id);
    }

    /// Ridisegna l'elenco aperto del pane `id` con ciò che si sa ora.
    fn chat_refresh_options(&mut self, id: PaneId) {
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
        assert_eq!(modes, [Value::Mode(PermissionMode::Ask), Value::Mode(PermissionMode::Plan), Value::AllowAll]);
        c.choose_allow_all(2);
        let current: Vec<bool> = entries(&c, Some(&cached), Setting::Mode).into_iter().map(|(e, _)| e.current).collect();
        assert_eq!(current, [false, false, true]);
    }

    #[test]
    fn senza_elenco_niente_modelli_e_le_modalita_comuni() {
        let c = Conversation::default();
        assert!(entries(&c, None, Setting::Model).is_empty() && entries(&c, None, Setting::Effort).is_empty());
        let modes = entries(&c, None, Setting::Mode);
        assert_eq!(modes.len(), 4);
        assert!(modes[0].0.current);
    }
}
