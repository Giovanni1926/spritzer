//! Con che cosa parte una conversazione nuova (#253): agente, modello, livello e modalità
//! dell'ultima chat del workspace. Un modello che l'agente non offre più non si usa in silenzio.

use super::{AgentOptions, Engine, PermissionMode};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;

/// Scelte dell'ultima conversazione usata in un workspace, salvate in `layout.json`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LastChat {
    pub engine: Engine,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    #[serde(default)]
    pub mode: PermissionMode,
}

/// Un valore scritto da una versione più nuova (agente o modalità sconosciuti) si ignora: non deve
/// far perdere il layout.
pub fn lenient<'de, D: Deserializer<'de>>(d: D) -> Result<Option<LastChat>, D::Error> {
    Ok(serde_json::from_value(Value::deserialize(d)?).ok())
}

/// Il modello dell'ultima chat rispetto all'elenco dell'agente.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModelCheck {
    /// L'elenco non è ancora arrivato.
    Waiting,
    Available,
    /// L'agente non lo offre più: non si usa e lo si dice.
    Gone,
}

pub fn check_model(model: &str, declared: Option<&AgentOptions>) -> ModelCheck {
    match declared.map(|o| o.models.as_slice()).filter(|m| !m.is_empty()) {
        None => ModelCheck::Waiting,
        Some(models) if models.iter().any(|m| m.id == model) => ModelCheck::Available,
        Some(_) => ModelCheck::Gone,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::chat::ModelOption;

    #[derive(Deserialize)]
    struct Holder {
        #[serde(default, deserialize_with = "lenient")]
        last: Option<LastChat>,
    }

    #[test]
    fn modello_che_c_e_o_non_c_e_piu() {
        let declared = AgentOptions { models: vec![ModelOption { id: "a".into(), ..Default::default() }], ..Default::default() };
        assert_eq!(check_model("a", None), ModelCheck::Waiting);
        assert_eq!(check_model("a", Some(&AgentOptions::default())), ModelCheck::Waiting);
        assert_eq!(check_model("a", Some(&declared)), ModelCheck::Available);
        assert_eq!(check_model("vecchio", Some(&declared)), ModelCheck::Gone);
    }

    #[test]
    fn andata_e_ritorno_e_valori_sconosciuti() {
        let last = LastChat { engine: Engine::Claude, model: Some("opus".into()), effort: None, mode: PermissionMode::Plan };
        let json = serde_json::to_string(&serde_json::json!({ "last": last })).unwrap();
        assert_eq!(serde_json::from_str::<Holder>(&json).unwrap().last, Some(last));
        for bad in [r#"{"last":{"engine":"futuro"}}"#, r#"{"last":3}"#, r#"{}"#] {
            assert_eq!(serde_json::from_str::<Holder>(bad).unwrap().last, None, "{bad}");
        }
    }
}
