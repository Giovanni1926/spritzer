//! SmallMonk (#273): l'analista CLI in background scelto nelle impostazioni.
//!
//! Un solo [`Analyst`] per tutta l'app, creato al primo click sul monaco o alla prima richiesta e
//! spento alla chiusura. Le impostazioni (motore, modello, ragionamento) sono in `config.toml`;
//! cambiarle riavvia il processo. Ogni richiesta ha il suo id e chi l'ha fatta ne ritira l'esito
//! ([`App::smallmonk_ask`], [`App::smallmonk_result`]), quindi più finestre possono usare l'analista
//! insieme. Il risveglio è `Wake::Prose`.
//!
//! Per l'analisi della prosa (#274) bastano un [`CliJudge`] e tre chiamate: [`App::smallmonk_consult`]
//! dopo l'analisi, [`App::smallmonk_collect`] al risveglio, [`App::smallmonk_drop`] quando il testo
//! cambia.

use std::time::Instant;

use super::App;
use crate::boundary::system::programs;
use crate::boundary::system::smallmonk::Analyst;
use crate::entity::chat::options::Catalog;
use crate::entity::chat::Engine;
use crate::entity::config::Config;
use crate::entity::i18n::tr;
use crate::entity::prompt::prose::ask::{CliJudge, Next};
use crate::entity::smallmonk::{self, Settings, State};

/// Stato dell'analista nella finestra: l'oggetto del boundary, le ultime scelte mandate e gli
/// esiti pronti per chi li aspetta.
#[derive(Default)]
pub(super) struct SmallmonkState {
    analyst: Option<Analyst>,
    settings: Option<Settings>,
    results: Results,
}

/// Esiti delle richieste ancora attese: quelli delle richieste annullate si buttano.
#[derive(Default)]
struct Results(Vec<(u64, Option<Result<String, String>>)>);

impl Results {
    fn expect(&mut self, id: u64) {
        self.0.push((id, None));
    }

    fn forget(&mut self, id: u64) {
        self.0.retain(|(r, _)| *r != id);
    }

    fn put(&mut self, got: Vec<(u64, Result<String, String>)>) {
        for (id, result) in got {
            if let Some(slot) = self.0.iter_mut().find(|(r, _)| *r == id) {
                slot.1 = Some(result);
            }
        }
    }

    /// Ritira un esito, se è arrivato.
    fn take(&mut self, id: u64) -> Option<Result<String, String>> {
        let i = self.0.iter().position(|(r, result)| *r == id && result.is_some())?;
        self.0.swap_remove(i).1
    }
}

impl App {
    /// Crea l'analista al primo uso e lo allinea sempre alle impostazioni correnti.
    fn smallmonk_ensure(&mut self) -> &mut Analyst {
        let settings = self.config.smallmonk_settings();
        if self.smallmonk.analyst.is_none() {
            let waker = self.win.waker();
            self.smallmonk.analyst = Some(Analyst::new(waker, settings.clone()));
            self.smallmonk.settings = Some(settings);
        } else {
            self.smallmonk_configure();
        }
        self.smallmonk.analyst.as_mut().expect("SmallMonk creato")
    }

    /// Allinea l'analista alle impostazioni: se motore, modello, ragionamento o comando sono
    /// cambiati, il processo viene riavviato. Se l'analista non è mai partito non fa nulla.
    pub(super) fn smallmonk_align(&mut self) {
        if self.smallmonk_configure() {
            // Le risposte dell'agente di prima non valgono più.
            self.chat_prose_analyst_changed();
        }
    }

    /// Manda all'analista le impostazioni correnti; `true` se sono cambiate.
    fn smallmonk_configure(&mut self) -> bool {
        let settings = self.config.smallmonk_settings();
        if self.smallmonk.analyst.is_none() || self.smallmonk.settings.as_ref() == Some(&settings) {
            return false;
        }
        self.smallmonk.settings = Some(settings.clone());
        if let Some(analyst) = self.smallmonk.analyst.as_mut() {
            analyst.configure(settings);
        }
        true
    }

    /// Il processo parte al primo click sul monaco e resta pronto in background.
    pub(super) fn smallmonk_warm(&mut self) {
        self.smallmonk_ensure().warm();
    }

    /// Manda una richiesta testuale all'analista (risposta attesa in JSON). Restituisce l'id con
    /// cui ritirare l'esito da [`Self::smallmonk_result`].
    pub(super) fn smallmonk_ask(&mut self, text: impl Into<String>) -> u64 {
        let id = self.smallmonk_ensure().ask(text);
        self.smallmonk.results.expect(id);
        id
    }

    /// Ritira l'esito di una richiesta, se è arrivato: testo JSON o errore leggibile.
    pub(super) fn smallmonk_result(&mut self, id: u64) -> Option<Result<String, String>> {
        self.smallmonk_arrived();
        self.smallmonk.results.take(id)
    }

    /// Butta una richiesta che non serve più: il suo esito non arriva.
    pub(super) fn smallmonk_cancel(&mut self, id: u64) {
        self.smallmonk.results.forget(id);
        if let Some(analyst) = self.smallmonk.analyst.as_mut() {
            analyst.cancel(id);
        }
    }

    /// Finita un'analisi della prosa, manda all'analista le domande rimaste, in una richiesta sola,
    /// e butta quella in corso se non serve più. `hide` copre nelle frasi i valori segreti.
    pub(super) fn smallmonk_consult(&mut self, judge: &mut CliJudge, hide: &dyn Fn(&str) -> String) {
        match judge.next() {
            Next::Wait => {}
            Next::Cancel(id) => self.smallmonk_cancel(id),
            Next::Ask { questions, cancel } => {
                if let Some(id) = cancel {
                    self.smallmonk_cancel(id);
                }
                let id = self.smallmonk_ask(questions.request(hide));
                judge.sent(id, questions);
            }
        }
    }

    /// Porta al giudice la risposta che aspetta; `true` se l'analisi va rifatta.
    pub(super) fn smallmonk_collect(&mut self, judge: &mut CliJudge) -> bool {
        let Some(id) = judge.waiting() else { return false };
        self.smallmonk_result(id).is_some_and(|result| judge.arrived(id, result, Instant::now()))
    }

    /// Il testo cambia: butta la richiesta in corso; `true` se c'erano domande, che l'analisi dopo
    /// rifà.
    pub(super) fn smallmonk_drop(&mut self, judge: &mut CliJudge) -> bool {
        let (cancel, waiting) = judge.pause();
        if let Some(id) = cancel {
            self.smallmonk_cancel(id);
        }
        waiting
    }

    /// Risveglio `Wake::Prose`: raccoglie gli esiti dell'analista arrivati dal boundary.
    pub(super) fn smallmonk_arrived(&mut self) {
        let Some(analyst) = self.smallmonk.analyst.as_mut() else { return };
        let got = analyst.take_results();
        self.smallmonk.results.put(got);
    }

    /// Spegne l'analista e il suo processo (chiusura di Spritzer).
    pub(super) fn smallmonk_shutdown(&mut self) {
        if let Some(mut analyst) = self.smallmonk.analyst.take() {
            analyst.shutdown();
        }
    }

    /// Stato del processo dell'analista, se è già partito.
    #[allow(dead_code)]
    pub(super) fn smallmonk_state(&self) -> Option<State> {
        self.smallmonk.analyst.as_ref().map(Analyst::state)
    }
}

/// Motori che possono fare da analista fra quelli installati (rilevamento non ancora finito:
/// tutti, come nel launcher).
pub(super) fn installed_engines(det: Option<&programs::Detected>) -> Vec<Engine> {
    smallmonk::ENGINES.into_iter().filter(|engine| det.is_none_or(|det| det.of(*engine).ok())).collect()
}

/// Scelte del campo «Motore» delle impostazioni.
pub(super) fn engine_choices() -> Vec<(String, String)> {
    installed_engines(programs::detected()).into_iter().map(|engine| (engine.name().to_string(), engine.id().to_string())).collect()
}

/// Scelte del campo «Modello»: modelli dichiarati dall'agente (elenchi letti all'avvio in
/// `chat-models.json`).
pub(super) fn model_choices(catalog: &Catalog, engine: Engine) -> Vec<(String, String)> {
    catalog
        .get(&engine)
        .into_iter()
        .flat_map(|options| &options.models)
        .map(|model| {
            let label = if model.name.is_empty() { model.id.clone() } else { model.name.clone() };
            (label, model.id.clone())
        })
        .collect()
}

/// Scelte del campo «Ragionamento»: vuoto (predefinito dell'agente) più i livelli del modello.
pub(super) fn effort_choices(catalog: &Catalog, engine: Engine, model: &str) -> Vec<(String, String)> {
    let mut choices = vec![(tr("Predefinito").to_string(), String::new())];
    let Some(model) = catalog.get(&engine).and_then(|options| options.models.iter().find(|m| m.id == model)) else {
        return choices;
    };
    choices.extend(model.efforts.iter().map(|effort| {
        let label = if effort.name.is_empty() { effort.id.clone() } else { effort.name.clone() };
        (label, effort.id.clone())
    }));
    choices
}

/// Nome mostrato del modello scelto (vuoto = «Predefinito»).
pub(super) fn model_label(catalog: &Catalog, engine: Engine, model: &str) -> String {
    if model.trim().is_empty() {
        return tr("Predefinito").to_string();
    }
    catalog
        .get(&engine)
        .and_then(|options| options.models.iter().find(|m| m.id == model))
        .map(|m| if m.name.is_empty() { m.id.clone() } else { m.name.clone() })
        .unwrap_or_else(|| model.to_string())
}

/// Nome mostrato del livello di ragionamento scelto (vuoto = «Predefinito»).
pub(super) fn effort_label(catalog: &Catalog, engine: Engine, model: &str, effort: &str) -> String {
    if effort.trim().is_empty() {
        return tr("Predefinito").to_string();
    }
    catalog
        .get(&engine)
        .and_then(|options| options.models.iter().find(|m| m.id == model))
        .and_then(|m| m.efforts.iter().find(|e| e.id == effort))
        .map(|e| if e.name.is_empty() { e.id.clone() } else { e.name.clone() })
        .unwrap_or_else(|| effort.to_string())
}

/// Cambia motore e riporta modello e ragionamento ai predefiniti del nuovo motore (Haiku per
/// Claude Code, la scelta dell'agente per gli altri).
pub(super) fn set_engine(config: &mut Config, engine: Engine) {
    if config.smallmonk_engine_value() == engine {
        return;
    }
    config.smallmonk_engine = engine.id().to_string();
    config.smallmonk_model = Settings::default_model(engine).to_string();
    config.smallmonk_effort.clear();
}

/// Cambia modello; se il livello di ragionamento non esiste per il nuovo modello lo azzera.
pub(super) fn set_model(config: &mut Config, catalog: &Catalog, model: &str) {
    config.smallmonk_model = model.to_string();
    let engine = config.smallmonk_engine_value();
    if !effort_choices(catalog, engine, model).iter().any(|(_, id)| id == &config.smallmonk_effort) {
        config.smallmonk_effort.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::boundary::system::programs::{Detected, Found};
    use crate::entity::chat::{AgentOptions, EffortOption, ModelOption};
    use crate::entity::smallmonk::DEFAULT_MODEL;

    fn detected(claude: bool, codex: bool, opencode: bool, copilot: bool, antigravity: bool) -> Detected {
        let found = |ok| if ok { Found::InPath } else { Found::Missing };
        Detected {
            claude: found(claude),
            codex: found(codex),
            opencode: found(opencode),
            copilot: found(copilot),
            antigravity: found(antigravity),
            git_bash: None,
            wsl: Vec::new(),
        }
    }

    fn catalog() -> Catalog {
        let mut catalog = Catalog::default();
        catalog.insert(
            Engine::Claude,
            AgentOptions {
                models: vec![
                    ModelOption {
                        id: "haiku".into(),
                        name: "Haiku 5".into(),
                        efforts: vec![
                            EffortOption { id: "low".into(), name: "Basso".into() },
                            EffortOption { id: "high".into(), name: "Alto".into() },
                        ],
                        ..Default::default()
                    },
                    ModelOption { id: "sonnet".into(), ..Default::default() },
                ],
                ..Default::default()
            },
        );
        catalog
    }

    #[test]
    fn everyone_takes_only_its_own_result() {
        let mut r = Results::default();
        for id in 1..=3 {
            r.expect(id);
        }
        assert_eq!(r.take(1), None, "non è ancora arrivato");
        r.forget(2);
        r.put(vec![(3, Ok("tre".into())), (2, Ok("annullata".into())), (1, Err("no".into())), (9, Ok("mai chiesta".into()))]);
        assert_eq!((r.take(1), r.take(1)), (Some(Err("no".into())), None));
        assert_eq!((r.take(2), r.take(9), r.take(3)), (None, None, Some(Ok("tre".into()))));
        assert!(r.0.is_empty());
    }

    #[test]
    fn engine_choices_only_installed_and_all_until_detection() {
        assert_eq!(installed_engines(None), [Engine::Claude, Engine::Codex, Engine::Opencode, Engine::Copilot]);
        // Antigravity non si elenca anche se installato; da solo, l'analista non è disponibile.
        assert_eq!(installed_engines(Some(&detected(false, false, false, false, true))), Vec::new());
        assert_eq!(installed_engines(Some(&detected(false, true, false, false, true))), vec![Engine::Codex]);
        assert!(smallmonk::no_engine_reason(&[Engine::Antigravity]).is_some_and(|w| w.contains("Antigravity")));
        assert_eq!(smallmonk::no_engine_reason(&[Engine::Antigravity, Engine::Codex]), None);
        assert_eq!(smallmonk::no_engine_reason(&[]), None);
        let det = detected(true, false, true, false, false);
        assert_eq!(installed_engines(Some(&det)), vec![Engine::Claude, Engine::Opencode]);
        assert_eq!(installed_engines(Some(&detected(false, false, false, false, false))), Vec::new());
    }

    #[test]
    fn model_and_effort_choices_come_from_the_catalog() {
        let catalog = catalog();
        assert_eq!(
            model_choices(&catalog, Engine::Claude),
            vec![("Haiku 5".to_string(), "haiku".to_string()), ("sonnet".to_string(), "sonnet".to_string())]
        );
        assert_eq!(
            effort_choices(&catalog, Engine::Claude, "haiku"),
            vec![
                ("Predefinito".to_string(), String::new()),
                ("Basso".to_string(), "low".to_string()),
                ("Alto".to_string(), "high".to_string()),
            ]
        );
        assert_eq!(effort_choices(&catalog, Engine::Claude, "sonnet"), vec![("Predefinito".to_string(), String::new())]);
        assert!(model_choices(&catalog, Engine::Codex).is_empty());
        assert_eq!(model_label(&catalog, Engine::Claude, "haiku"), "Haiku 5");
        assert_eq!(model_label(&catalog, Engine::Claude, ""), "Predefinito");
        assert_eq!(model_label(&catalog, Engine::Claude, "sconosciuto"), "sconosciuto");
        assert_eq!(effort_label(&catalog, Engine::Claude, "haiku", "high"), "Alto");
        assert_eq!(effort_label(&catalog, Engine::Claude, "haiku", ""), "Predefinito");
    }

    #[test]
    fn changing_engine_resets_model_and_effort() {
        let catalog = catalog();
        let mut c = Config::default();
        assert_eq!((c.smallmonk_engine_value(), c.smallmonk_model.as_str()), (Engine::Claude, DEFAULT_MODEL));
        c.smallmonk_effort = "high".into();
        set_engine(&mut c, Engine::Claude);
        assert_eq!(c.smallmonk_effort, "high", "stesso motore: non tocca");
        set_engine(&mut c, Engine::Codex);
        assert_eq!((c.smallmonk_engine_value(), c.smallmonk_model.as_str(), c.smallmonk_effort.as_str()), (Engine::Codex, "", ""));
        set_engine(&mut c, Engine::Claude);
        assert_eq!((c.smallmonk_model.as_str(), c.smallmonk_effort.as_str()), (DEFAULT_MODEL, ""));
        // Cambiando modello si azzera solo il livello che il nuovo modello non ha.
        c.smallmonk_effort = "high".into();
        set_model(&mut c, &catalog, "haiku");
        assert_eq!(c.smallmonk_effort, "high");
        set_model(&mut c, &catalog, "sonnet");
        assert_eq!((c.smallmonk_model.as_str(), c.smallmonk_effort.as_str()), ("sonnet", ""));
    }
}
