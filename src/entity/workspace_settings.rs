//! Impostazioni proprie di un workspace, salvate nel `layout.json` di Spritzer insieme alla tab
//! (niente file nella cartella del progetto). I campi vuoti non si scrivono, e un `layout.json`
//! senza impostazioni si legge con i valori predefiniti.

use crate::entity::config::Config;
use crate::entity::nli::ModelState;
use crate::entity::prompt::budget::BudgetLimits;
use crate::entity::prompt::notes_checklist::NoteKey;
use crate::entity::text::encoding::Encoding;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WorkspaceSettings {
    /// Codifica predefinita dei file (nome di [`Encoding::name`]); `None` = quella globale.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub encoding: Option<String>,
    /// Codifica scelta per singoli file: percorso relativo alla cartella del workspace (assoluto
    /// se fuori) → nome della codifica.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub file_encodings: BTreeMap<String, String>,
    /// Regole del lint del prompt spente in questo workspace: identificatori stabili delle regole
    /// (`entity::prompt::lint::RuleId::id`). Si riaccendono dalle impostazioni del workspace.
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub prompt_lint_disabled: BTreeSet<String>,
    /// Limiti di costo per prompt e per sessione (nella moneta dell'agente); vuoti = nessun
    /// limite.
    #[serde(default, skip_serializing_if = "BudgetLimits::is_empty")]
    pub budget: BudgetLimits,
    /// Parole ignorate dal controllo ortografico di questo workspace (in minuscolo).
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub spell_ignored: BTreeSet<String>,
    /// Note del lint del prompt segnate come fatte/ignorate in questo workspace (#190): chiave
    /// normalizzata (regola ed estratto) di ciascuna nota.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub prompt_notes_ignored: BTreeSet<NoteKey>,
    /// Scelte dell'ultima conversazione del workspace, con cui partono quelle nuove (#253).
    #[serde(skip_serializing_if = "Option::is_none", deserialize_with = "crate::entity::chat::start::lenient")]
    pub last_chat: Option<crate::entity::chat::start::LastChat>,
    /// Agenti del progetto spenti nell'ultima conversazione (#260); quelli nuovi partono accesi.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub agents_off: BTreeSet<String>,
}

impl WorkspaceSettings {
    /// Nessuna impostazione propria.
    pub fn is_empty(&self) -> bool {
        self.encoding.is_none()
            && self.file_encodings.is_empty()
            && self.prompt_lint_disabled.is_empty()
            && self.budget.is_empty()
            && self.spell_ignored.is_empty()
            && self.prompt_notes_ignored.is_empty()
            && self.last_chat.is_none()
            && self.agents_off.is_empty()
    }

    /// La regola del lint del prompt è spenta in questo workspace.
    pub fn prompt_lint_rule_disabled(&self, id: &str) -> bool {
        self.prompt_lint_disabled.contains(id)
    }

    /// Spegne (`true`) o riaccende (`false`) la regola del lint del prompt `id`; true se è
    /// cambiato qualcosa. Un id vuoto non fa nulla.
    pub fn set_prompt_lint_rule_disabled(&mut self, id: &str, disabled: bool) -> bool {
        if id.is_empty() {
            return false;
        }
        if disabled {
            self.prompt_lint_disabled.insert(id.to_string())
        } else {
            self.prompt_lint_disabled.remove(id)
        }
    }

    /// Limite di costo per prompt, se impostato a un valore finito e non negativo.
    pub fn prompt_max_cost_prompt(&self) -> Option<f64> {
        self.budget.prompt_limit()
    }

    /// Imposta (`Some`) o toglie (`None`) il limite di costo per prompt; un valore non finito o
    /// negativo toglie il limite. true se è cambiato qualcosa.
    pub fn set_prompt_max_cost_prompt(&mut self, limit: Option<f64>) -> bool {
        let limit = valid_cost(limit);
        let changed = self.budget.max_prompt != limit;
        self.budget.max_prompt = limit;
        changed
    }

    /// Limite di costo per sessione, se impostato a un valore finito e non negativo.
    pub fn prompt_max_cost_session(&self) -> Option<f64> {
        self.budget.session_limit()
    }

    /// Imposta (`Some`) o toglie (`None`) il limite di costo per sessione; un valore non finito o
    /// negativo toglie il limite. true se è cambiato qualcosa.
    pub fn set_prompt_max_cost_session(&mut self, limit: Option<f64>) -> bool {
        let limit = valid_cost(limit);
        let changed = self.budget.max_session != limit;
        self.budget.max_session = limit;
        changed
    }

    /// La parola è ignorata dal controllo ortografico in questo workspace.
    pub fn prompt_spell_word_ignored(&self, word: &str) -> bool {
        let key = spell_key(word);
        !key.is_empty() && self.spell_ignored.contains(&key)
    }

    /// Ignora (`true`) o smette di ignorare (`false`) `word` nel controllo ortografico di questo
    /// workspace; true se è cambiato qualcosa. La parola si normalizza in minuscolo, senza spazi
    /// ai lati; una parola vuota non si aggiunge.
    pub fn set_prompt_spell_word_ignored(&mut self, word: &str, ignored: bool) -> bool {
        let key = spell_key(word);
        if key.is_empty() {
            return false;
        }
        if ignored {
            self.spell_ignored.insert(key)
        } else {
            self.spell_ignored.remove(&key)
        }
    }

    /// La nota del lint `key` è segnata come fatta/ignorata in questo workspace.
    pub fn prompt_note_ignored(&self, key: &NoteKey) -> bool {
        self.prompt_notes_ignored.contains(key)
    }

    /// Segna (`true`) o toglie (`false`) la nota del lint `key` fra quelle fatte/ignorate in questo
    /// workspace; true se è cambiato qualcosa.
    pub fn set_prompt_note_ignored(&mut self, key: NoteKey, ignored: bool) -> bool {
        if ignored {
            self.prompt_notes_ignored.insert(key)
        } else {
            self.prompt_notes_ignored.remove(&key)
        }
    }

    /// «Ripristina predefiniti» per le impostazioni della finestra del prompt: riaccende tutte le
    /// regole del lint, toglie i limiti di costo, dimentica le parole ignorate e le note segnate
    /// fatte/ignorate. Codifica e codifiche per file del workspace restano. true se è cambiato
    /// qualcosa.
    pub fn reset_prompt_defaults(&mut self) -> bool {
        let changed = !self.prompt_lint_disabled.is_empty()
            || !self.budget.is_empty()
            || !self.spell_ignored.is_empty()
            || !self.prompt_notes_ignored.is_empty();
        self.prompt_lint_disabled.clear();
        self.budget = BudgetLimits::default();
        self.spell_ignored.clear();
        self.prompt_notes_ignored.clear();
        changed
    }

    /// Codifica predefinita del workspace, se impostata e conosciuta.
    pub fn default_encoding(&self) -> Option<Encoding> {
        self.encoding.as_deref().and_then(Encoding::from_name)
    }

    /// Codifica predefinita effettiva: quella del workspace, altrimenti `global`.
    pub fn effective_encoding(&self, global: Encoding) -> Encoding {
        self.default_encoding().unwrap_or(global)
    }

    /// Ricorda (`Some`) o dimentica (`None`) la codifica del file `path` (assoluto) nel workspace
    /// con cartella `root`. true se è cambiato qualcosa.
    pub fn set_file_encoding(&mut self, root: &str, path: &str, enc: Option<Encoding>) -> bool {
        let key = file_key(root, path);
        match enc {
            Some(e) => self.file_encodings.insert(key, e.name().to_string()).as_deref() != Some(e.name()),
            None => self.file_encodings.remove(&key).is_some(),
        }
    }

    /// Codifiche ricordate per file, con chiave il percorso assoluto normalizzato
    /// ([`norm_path`]); le codifiche sconosciute si saltano.
    pub fn file_encodings_abs(&self, root: &str) -> HashMap<String, Encoding> {
        self.file_encodings
            .iter()
            .filter_map(|(k, v)| {
                let enc = Encoding::from_name(v)?;
                let abs = if is_absolute(k) { k.clone() } else { format!("{}/{k}", root.trim_end_matches(['/', '\\'])) };
                Some((norm_path(&abs), enc))
            })
            .collect()
    }
}

/// Un limite di costo vale solo se è un numero finito e non negativo; tutto il resto equivale a
/// nessun limite.
fn valid_cost(limit: Option<f64>) -> Option<f64> {
    limit.filter(|v| v.is_finite() && *v >= 0.0)
}

/// Chiave confrontabile di una parola ignorata dal controllo ortografico.
fn spell_key(word: &str) -> String {
    word.trim().to_lowercase()
}

/// Impostazioni effettive della finestra del prompt: unisce le chiavi di `config.toml` (soglie
/// globali e interruttori) con quelle del workspace in `layout.json` (regole del lint spente,
/// limiti di costo, parole ignorate). È la fotografia da cui la finestra ricalcola subito
/// l'anteprima: dopo ogni modifica si rilegge con [`PromptWindowSettings::from_parts`].
#[derive(Clone, Debug, PartialEq)]
pub struct PromptWindowSettings {
    /// Contesto minimo (token) per suggerire una sessione nuova (`prompt_new_session_tokens`).
    pub new_session_tokens: u64,
    /// Soglia sotto la quale il materiale incollato resta intero (`prompt_reduce_min_tokens`).
    pub reduce_min_tokens: u64,
    /// Mostra il tempo mancante alla scadenza della cache (`prompt_cache_timer`).
    pub cache_timer: bool,
    /// Proponi la finestra all'incolla lungo in un pane agente (`paste_proposal`).
    pub paste_proposal: bool,
    /// Righe minime dell'incolla perché scatti la proposta (`paste_proposal_lines`).
    pub paste_proposal_lines: usize,
    /// Allegati massimi ammessi nella finestra (`prompt_max_attachments`).
    pub max_attachments: usize,
    /// Numero massimo di agenti paralleli della divisione del lavoro (`max_parallel_agents`).
    pub max_parallel_agents: usize,
    /// Controllo ortografico attivo nel campo «Prima» (`prompt_spell_check` e `spell_check`).
    pub spell_check: bool,
    /// Template del Prompt Cleaner attivi nel campo «Prima» (`prompt_templates`).
    pub templates: bool,
    /// Analisi della prosa accesa (`prompt_prose`).
    pub prose: bool,
    /// Dove si trova il modello dell'analisi della prosa: lo riempie il control (`from_parts`
    /// non lo conosce e lascia `Absent`).
    pub prose_model: ModelState,
    /// Regole del lint del prompt spente in questo workspace.
    pub lint_disabled: BTreeSet<String>,
    /// Limite di costo per prompt in questo workspace (`None` = nessun limite).
    pub max_cost_prompt: Option<f64>,
    /// Limite di costo per sessione in questo workspace (`None` = nessun limite).
    pub max_cost_session: Option<f64>,
    /// Parole ignorate dal controllo ortografico in questo workspace.
    pub spell_ignored: BTreeSet<String>,
}

impl PromptWindowSettings {
    /// Fotografia effettiva delle impostazioni della finestra del prompt, con i valori fuori
    /// intervallo riportati ai limiti usati dagli stessi metodi di modifica.
    pub fn from_parts(config: &Config, workspace: &WorkspaceSettings) -> Self {
        Self {
            new_session_tokens: config.effective_prompt_new_session_tokens(),
            reduce_min_tokens: config.prompt_reduce_min_tokens,
            cache_timer: config.prompt_cache_timer,
            paste_proposal: config.paste_proposal,
            paste_proposal_lines: config.effective_paste_proposal_lines(),
            max_attachments: config.effective_prompt_max_attachments(),
            max_parallel_agents: config.parallel_agent_limit(),
            spell_check: config.prompt_spell_check && config.spell_check,
            templates: config.prompt_templates,
            prose: config.prompt_prose,
            prose_model: ModelState::Absent,
            lint_disabled: workspace.prompt_lint_disabled.clone(),
            max_cost_prompt: workspace.budget.prompt_limit(),
            max_cost_session: workspace.budget.session_limit(),
            spell_ignored: workspace.spell_ignored.clone(),
        }
    }

    /// La regola del lint `id` è attiva in questo workspace.
    pub fn lint_rule_enabled(&self, id: &str) -> bool {
        !self.lint_disabled.contains(id)
    }

    /// La parola è ignorata dal controllo ortografico in questo workspace.
    pub fn spell_word_ignored(&self, word: &str) -> bool {
        let key = spell_key(word);
        !key.is_empty() && self.spell_ignored.contains(&key)
    }
}

/// Percorso confrontabile: `/` come separatore, minuscole (file system Windows), senza `/` finale.
pub fn norm_path(p: &str) -> String {
    p.replace('\\', "/").trim_end_matches('/').to_lowercase()
}

fn is_absolute(p: &str) -> bool {
    let b = p.as_bytes();
    p.starts_with('/') || p.starts_with('\\') || (b.len() >= 2 && b[1] == b':')
}

/// Chiave di `file_encodings`: percorso relativo a `root` con `/` se `path` è dentro, altrimenti
/// il percorso assoluto (con `/`).
pub fn file_key(root: &str, path: &str) -> String {
    let p = path.replace('\\', "/");
    let r = root.replace('\\', "/");
    let r = r.trim_end_matches('/');
    if !r.is_empty()
        && p.len() > r.len() + 1
        && p.is_char_boundary(r.len())
        && p[..r.len()].eq_ignore_ascii_case(r)
        && p.as_bytes()[r.len()] == b'/'
    {
        return p[r.len() + 1..].to_string();
    }
    p
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_serializes_to_empty_object_and_back() {
        let s = WorkspaceSettings::default();
        assert!(s.is_empty());
        assert_eq!(serde_json::to_string(&s).unwrap(), "{}");
        assert_eq!(serde_json::from_str::<WorkspaceSettings>("{}").unwrap(), s);
    }

    #[test]
    fn agenti_spenti_ricordati_per_workspace() {
        let mut s = WorkspaceSettings::default();
        assert!(s.is_empty());
        s.agents_off.insert("documentatore".to_string());
        assert!(!s.is_empty());
        let json = serde_json::to_string(&s).unwrap();
        assert_eq!(json, r#"{"agents_off":["documentatore"]}"#);
        let back: WorkspaceSettings = serde_json::from_str(&json).unwrap();
        assert_eq!(back.agents_off, BTreeSet::from(["documentatore".to_string()]));
        let old: WorkspaceSettings = serde_json::from_str("{}").unwrap();
        assert!(old.agents_off.is_empty(), "un layout.json senza il campo parte con tutti accesi");
        assert_eq!(serde_json::to_string(&old).unwrap(), "{}");
    }

    #[test]
    fn round_trip() {
        let enc = Encoding::all()[1];
        let s = WorkspaceSettings {
            encoding: Some(enc.name().to_string()),
            file_encodings: BTreeMap::from([("src/a.txt".to_string(), "windows-1252".to_string())]),
            ..WorkspaceSettings::default()
        };
        let back: WorkspaceSettings = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
        assert_eq!(back, s);
        assert_eq!(back.default_encoding(), Some(enc));
    }

    #[test]
    fn prompt_lint_rules_turn_off_and_on_per_workspace() {
        let mut s = WorkspaceSettings::default();
        assert!(s.is_empty());
        assert!(!s.prompt_lint_rule_disabled("verbi_vaghi"));
        assert!(s.set_prompt_lint_rule_disabled("verbi_vaghi", true));
        assert!(!s.set_prompt_lint_rule_disabled("verbi_vaghi", true));
        assert!(s.prompt_lint_rule_disabled("verbi_vaghi"));
        assert!(!s.is_empty());
        // Un id vuoto non entra né compare.
        assert!(!s.set_prompt_lint_rule_disabled("", true));
        assert!(!s.set_prompt_lint_rule_disabled("", false));
        assert_eq!(s.prompt_lint_disabled, BTreeSet::from(["verbi_vaghi".to_string()]));
        let json = serde_json::to_string(&s).unwrap();
        assert!(json.contains("\"prompt_lint_disabled\":[\"verbi_vaghi\"]"), "{json}");
        let back: WorkspaceSettings = serde_json::from_str(&json).unwrap();
        assert_eq!(back, s);
        // Un altro workspace non ha la regola spenta.
        assert!(!WorkspaceSettings::default().prompt_lint_rule_disabled("verbi_vaghi"));
        // Un layout.json senza il campo si legge con l'insieme vuoto.
        let old: WorkspaceSettings = serde_json::from_str("{\"encoding\":\"utf-16le\"}").unwrap();
        assert!(old.prompt_lint_disabled.is_empty());
        assert!(s.set_prompt_lint_rule_disabled("verbi_vaghi", false));
        assert!(!s.set_prompt_lint_rule_disabled("verbi_vaghi", false));
        assert!(s.is_empty());
    }

    #[test]
    fn budget_is_persisted_in_layout_and_empty_is_omitted() {
        let mut s = WorkspaceSettings {
            budget: BudgetLimits { max_prompt: Some(0.5), max_session: None },
            ..Default::default()
        };
        let json = serde_json::to_string(&s).unwrap();
        assert_eq!(json, r#"{"budget":{"max_prompt":0.5}}"#);
        assert!(!s.is_empty());
        let back: WorkspaceSettings = serde_json::from_str(&json).unwrap();
        assert_eq!(back, s);
        s.budget.max_session = Some(5.0);
        let json = serde_json::to_string(&s).unwrap();
        let back: WorkspaceSettings = serde_json::from_str(&json).unwrap();
        assert_eq!(back.budget.max_session, Some(5.0));
        s.budget = Default::default();
        assert!(s.is_empty());
        assert_eq!(serde_json::to_string(&s).unwrap(), "{}");
    }

    #[test]
    fn prompt_cost_limits_validate_and_reset() {
        let mut s = WorkspaceSettings::default();
        assert_eq!(s.prompt_max_cost_prompt(), None);
        assert_eq!(s.prompt_max_cost_session(), None);
        assert!(s.set_prompt_max_cost_prompt(Some(0.5)));
        assert!(!s.set_prompt_max_cost_prompt(Some(0.5)));
        assert_eq!(s.budget.max_prompt, Some(0.5));
        assert!(s.set_prompt_max_cost_session(Some(120.0)));
        assert_eq!(s.prompt_max_cost_session(), Some(120.0));
        // Valori negativi, infiniti o NaN tolgono il limite; zero resta un limite valido.
        for bad in [Some(-1.0), Some(f64::INFINITY), Some(f64::NAN), None] {
            let mut t = s.clone();
            assert!(t.set_prompt_max_cost_prompt(bad));
            assert_eq!(t.budget.max_prompt, None, "{bad:?}");
            assert_eq!(t.prompt_max_cost_prompt(), None);
            assert!(!t.set_prompt_max_cost_prompt(bad));
        }
        let mut zero = s.clone();
        assert!(zero.set_prompt_max_cost_prompt(Some(0.0)));
        assert_eq!(zero.budget.max_prompt, Some(0.0));
        assert_eq!(zero.prompt_max_cost_prompt(), Some(0.0));
        // Scritto a mano nel layout.json con un valore non valido: nessun limite.
        let negative: WorkspaceSettings = serde_json::from_str("{\"budget\":{\"max_session\":-3}}").unwrap();
        assert_eq!(negative.prompt_max_cost_session(), None);
        assert!(!negative.is_empty());
        // Roundtrip JSON con tutti i campi della finestra del prompt.
        let json = serde_json::to_string(&s).unwrap();
        assert!(json.contains("\"budget\":{\"max_prompt\":0.5,\"max_session\":120.0}"), "{json}");
        let back: WorkspaceSettings = serde_json::from_str(&json).unwrap();
        assert_eq!(back, s);
        // Un layout.json vecchio senza chiavi: nessun limite e si può riscrivere vuoto.
        let old: WorkspaceSettings = serde_json::from_str("{}").unwrap();
        assert!(old.is_empty());
        assert_eq!(serde_json::to_string(&old).unwrap(), "{}");
    }

    #[test]
    fn prompt_spell_words_ignored_and_reset_keeps_encoding() {
        let mut s = WorkspaceSettings::default();
        assert!(!s.prompt_spell_word_ignored("Cargo"));
        assert!(s.set_prompt_spell_word_ignored("  Cargo ", true));
        assert!(s.prompt_spell_word_ignored("cargo"));
        assert!(!s.set_prompt_spell_word_ignored("CARGO", true));
        assert!(!s.set_prompt_spell_word_ignored("   ", true));
        assert!(s.set_prompt_spell_word_ignored("cargo", false));
        assert!(s.spell_ignored.is_empty());
        assert!(s.set_prompt_spell_word_ignored("sccache", true));
        assert_eq!(s.spell_ignored, BTreeSet::from(["sccache".to_string()]));
        // Reset predefiniti: toglie le impostazioni del prompt ma tiene codifica e regole ecc.
        s.encoding = Some("utf-16le".into());
        s.file_encodings.insert("a.txt".into(), "utf-8".into());
        s.set_prompt_lint_rule_disabled("enfasi", true);
        s.set_prompt_max_cost_prompt(Some(2.0));
        s.set_prompt_max_cost_session(Some(10.0));
        s.set_prompt_note_ignored(NoteKey::new("enfasi", "SUBITO"), true);
        assert!(s.reset_prompt_defaults());
        assert!(!s.reset_prompt_defaults());
        assert!(s.prompt_lint_disabled.is_empty());
        assert!(s.spell_ignored.is_empty());
        assert!(s.prompt_notes_ignored.is_empty());
        assert_eq!(s.budget, BudgetLimits::default());
        assert_eq!(s.prompt_max_cost_prompt(), None);
        assert_eq!(s.prompt_max_cost_session(), None);
        assert_eq!(s.encoding.as_deref(), Some("utf-16le"));
        assert_eq!(s.file_encodings.len(), 1);
        assert!(!s.is_empty());
    }

    #[test]
    fn prompt_notes_ignored_persist_per_workspace_and_by_equivalent_key() {
        let key = NoteKey::new("verbi_vaghi", "  Sistema   il bug ");
        let same = NoteKey::new("VERBI_VAGHI", "sistema il bug");
        let mut s = WorkspaceSettings::default();
        assert!(!s.prompt_note_ignored(&key));
        assert!(s.set_prompt_note_ignored(key.clone(), true));
        assert!(!s.set_prompt_note_ignored(key.clone(), true));
        assert!(s.prompt_note_ignored(&same));
        assert!(!s.is_empty());
        let json = serde_json::to_string(&s).unwrap();
        assert!(json.contains("prompt_notes_ignored"), "{json}");
        let back: WorkspaceSettings = serde_json::from_str(&json).unwrap();
        assert!(back.prompt_note_ignored(&same));
        // Un altro workspace non ha la nota ignorata.
        assert!(!WorkspaceSettings::default().prompt_note_ignored(&key));
        // Togliere la spunta dimentica la nota e lascia il workspace vuoto.
        assert!(s.set_prompt_note_ignored(same, false));
        assert!(!s.set_prompt_note_ignored(key.clone(), false));
        assert!(s.is_empty());
        assert_eq!(serde_json::to_string(&s).unwrap(), "{}");
    }

    #[test]
    fn effective_encoding_falls_back_to_global() {
        let global = Encoding::fallback_default();
        let other = *Encoding::all().iter().find(|e| **e != global).unwrap();
        let mut s = WorkspaceSettings::default();
        assert_eq!(s.effective_encoding(global), global);
        s.encoding = Some("sconosciuta".into());
        assert_eq!(s.effective_encoding(global), global);
        s.encoding = Some(other.name().into());
        assert_eq!(s.effective_encoding(global), other);
    }

    #[test]
    fn file_keys_relative_inside_absolute_outside() {
        assert_eq!(file_key("C:\\ws\\prog", "C:\\ws\\prog\\src\\a.txt"), "src/a.txt");
        assert_eq!(file_key("c:/WS/prog/", "C:\\ws\\prog\\b.txt"), "b.txt");
        assert_eq!(file_key("C:\\ws\\prog", "C:\\ws\\progetto\\b.txt"), "C:/ws/progetto/b.txt");
        assert_eq!(file_key("C:\\ws\\prog", "D:\\x.txt"), "D:/x.txt");
    }

    #[test]
    fn set_file_encoding_adds_and_removes() {
        let w = Encoding::fallback_default();
        let mut s = WorkspaceSettings::default();
        assert!(s.set_file_encoding("C:\\ws", "C:\\ws\\a.txt", Some(w)));
        assert!(!s.set_file_encoding("C:\\ws", "C:\\ws\\a.txt", Some(w)));
        assert!(s.set_file_encoding("C:\\ws", "D:\\b.txt", Some(Encoding::Utf16Le)));
        assert_eq!(s.file_encodings.get("a.txt").map(String::as_str), Some(w.name()));
        let abs = s.file_encodings_abs("C:\\ws");
        assert_eq!(abs.get(&norm_path("C:\\WS\\A.txt")), Some(&w));
        assert_eq!(abs.get(&norm_path("d:/b.txt")), Some(&Encoding::Utf16Le));
        assert!(s.set_file_encoding("C:\\ws", "C:\\ws\\a.txt", None));
        assert!(!s.set_file_encoding("C:\\ws", "C:\\ws\\a.txt", None));
        assert_eq!(s.file_encodings.len(), 1);
    }
}
