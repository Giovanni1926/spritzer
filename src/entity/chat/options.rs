//! Scelte sotto il campo di una conversazione (#249): modello, livello di ragionamento e permessi,
//! ricavati da ciò che l'agente dichiara. Nessun nome di modello è scritto qui.

use super::{AgentOptions, Conversation, EffortOption, Engine, ModelOption, PermissionMode};
use crate::entity::i18n::{tr, tr_str};
use std::collections::HashMap;

/// Ultimo elenco dichiarato da ogni agente, per aprire subito le tendine di una conversazione che
/// non l'ha ancora ricevuto. Vive quanto l'app.
pub type Catalog = HashMap<Engine, AgentOptions>;

/// Tendina sotto il campo.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Setting {
    Mode,
    Model,
    Effort,
}

/// Nome di una modalità, uguale per tutti i motori.
pub fn mode_label(mode: PermissionMode) -> &'static str {
    match mode {
        PermissionMode::Ask => "Chiede sempre",
        PermissionMode::AcceptEdits => "Accetta le modifiche",
        PermissionMode::Plan => "Pianifica",
        PermissionMode::Auto => "Automatica",
    }
}

/// Permessi in uso, come li dice la tendina.
pub fn permission_label(conv: &Conversation) -> String {
    let mode = tr_str(mode_label(conv.mode()));
    match (conv.allow_all(), conv.mode()) {
        (false, _) => mode.to_string(),
        // Acceso dalla scheda di una richiesta mentre pianifica.
        (true, PermissionMode::Plan) => format!("{mode} · {}", tr("Consenti tutto")),
        (true, _) => tr("Consenti tutto").to_string(),
    }
}

/// Ciò che dichiara l'agente di questa conversazione, altrimenti l'ultimo elenco noto.
pub fn declared<'a>(conv: &'a Conversation, cached: Option<&'a AgentOptions>) -> Option<&'a AgentOptions> {
    let own = conv.options();
    if own.models.is_empty() { cached.or(Some(own).filter(|o| !o.modes.is_empty())) } else { Some(own) }
}

/// Modalità da offrire, sempre nello stesso ordine: quelle dichiarate, o le tre comuni finché
/// l'agente non ha parlato. «Automatica» solo se la dichiara; una senza controlli non ha un nome
/// qui e non compare.
pub fn modes(options: Option<&AgentOptions>) -> Vec<PermissionMode> {
    use PermissionMode::*;
    let declared = options.map(|o| o.modes.as_slice()).unwrap_or_default();
    let all = [Ask, AcceptEdits, Plan, Auto];
    let found: Vec<_> = all.into_iter().filter(|m| declared.contains(m)).collect();
    if found.is_empty() { vec![Ask, AcceptEdits, Plan] } else { found }
}

/// Modello in uso, se è fra quelli dichiarati.
pub fn model<'a>(conv: &Conversation, options: Option<&'a AgentOptions>) -> Option<&'a ModelOption> {
    let id = conv.model()?;
    options?.models.iter().find(|m| m.id == id)
}

/// Livello in uso per `model`: quello scelto se il modello lo ha, altrimenti il suo predefinito.
pub fn effort<'a>(conv: &Conversation, model: &'a ModelOption) -> Option<&'a EffortOption> {
    let find = |id: &str| model.efforts.iter().find(|e| e.id == id);
    conv.effort().and_then(find).or_else(|| model.default_effort.as_deref().and_then(find))
}

/// Livello con cui avviare l'agente: nessuno se il modello scelto si sa che non lo ha.
pub fn start_effort(conv: &Conversation) -> Option<String> {
    let wanted = conv.effort()?;
    let lacks = model(conv, Some(conv.options())).is_some_and(|m| !m.efforts.iter().any(|e| e.id == wanted));
    (!lacks).then(|| wanted.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::chat::ChatEvent;

    fn levels(ids: &[&str]) -> Vec<EffortOption> {
        ids.iter().map(|i| EffortOption { id: i.to_string(), name: i.to_string() }).collect()
    }

    fn declared_options() -> AgentOptions {
        AgentOptions {
            models: vec![
                ModelOption { id: "a".into(), efforts: levels(&["low", "high"]), default_effort: Some("low".into()), ..Default::default() },
                ModelOption { id: "b".into(), ..Default::default() },
            ],
            modes: vec![PermissionMode::Plan, PermissionMode::Ask, PermissionMode::Auto],
            ..Default::default()
        }
    }

    fn conv(events: impl IntoIterator<Item = ChatEvent>) -> Conversation {
        let mut c = Conversation::default();
        events.into_iter().for_each(|e| {
            c.apply(e, 1);
        });
        c
    }

    #[test]
    fn elenco_proprio_o_ultimo_noto() {
        let cached = declared_options();
        let c = Conversation::default();
        assert_eq!(declared(&c, None), None);
        assert_eq!(declared(&c, Some(&cached)), Some(&cached));
        let mine = AgentOptions { models: vec![ModelOption { id: "z".into(), ..Default::default() }], ..Default::default() };
        let c = conv([ChatEvent::Options { options: mine.clone() }]);
        assert_eq!(declared(&c, Some(&cached)), Some(&mine));
    }

    #[test]
    fn modalita_solo_dichiarate_in_ordine() {
        use PermissionMode::*;
        assert_eq!(modes(None), [Ask, AcceptEdits, Plan]);
        assert_eq!(modes(Some(&AgentOptions::default())), [Ask, AcceptEdits, Plan]);
        assert_eq!(modes(Some(&declared_options())), [Ask, Plan, Auto]);
    }

    #[test]
    fn livelli_del_modello_scelto() {
        let options = declared_options();
        let selected = |m: &str, e: Option<&str>| {
            conv([
                ChatEvent::Options { options: options.clone() },
                ChatEvent::Selected { model: Some(m.into()), effort: e.map(Into::into), mode: None },
            ])
        };
        let c = selected("a", None);
        let a = model(&c, Some(&options)).unwrap();
        assert_eq!(effort(&c, a).map(|e| e.id.as_str()), Some("low"));
        assert_eq!(start_effort(&c), None);
        let c = selected("a", Some("high"));
        assert_eq!(effort(&c, a).map(|e| e.id.as_str()), Some("high"));
        assert_eq!(start_effort(&c).as_deref(), Some("high"));
        let c = selected("b", Some("high"));
        let b = model(&c, Some(&options)).unwrap();
        assert!(b.efforts.is_empty() && effort(&c, b).is_none());
        assert_eq!(start_effort(&c), None, "il modello non ha livelli");
        let c = selected("ignoto", Some("max"));
        assert_eq!(model(&c, Some(&options)), None);
        assert_eq!(start_effort(&c).as_deref(), Some("max"));
    }
}
