//! Agenti del progetto (#260): quelli a cui la conversazione può delegare, scritti in
//! `.spritzer/agents.json`. Qui stanno lettura, limiti, testo da mostrare e accettazione; il disco
//! è `boundary::system::project_agents`.
//!
//! Il file arriva dal progetto, cioè da chiunque abbia fatto un commit: contiene solo nome, motore,
//! modello, ragionamento e obiettivo. Permessi, comandi, argomenti e variabili non sono ammessi: un
//! campo sconosciuto si segnala e si ignora. Un agente non scritto da Spritzer su questo computer,
//! o cambiato da allora, si usa solo dopo che l'utente l'ha visto e accettato ([`usable`]).

mod edit;
mod json;

pub use edit::{add, new_file, remove, update};

use super::Engine;
use crate::entity::i18n::{fill, tr};
use json::{Member, Node, Value};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};

pub const MAX_BYTES: usize = 256 * 1024;
pub const MAX_AGENTS: usize = 50;
pub const MAX_NAME: usize = 64;
pub const MAX_MODEL: usize = 128;
pub const MAX_GOAL: usize = 2000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProjectAgent {
    pub name: String,
    pub engine: Engine,
    pub model: Option<String>,
    pub effort: Option<String>,
    /// Ciò che l'agente principale legge per decidere quando usarlo.
    pub goal: String,
}

/// Valore di `engine` nel file.
pub fn engine_id(engine: Engine) -> &'static str {
    match engine {
        Engine::Claude => "claude",
        Engine::Codex => "codex",
        Engine::Copilot => "copilot",
        Engine::Opencode => "opencode",
        Engine::Antigravity => "antigravity",
    }
}

pub fn engine_from(id: &str) -> Option<Engine> {
    [Engine::Claude, Engine::Codex, Engine::Copilot, Engine::Opencode, Engine::Antigravity].into_iter().find(|e| engine_id(*e) == id)
}

/// Qualcosa che non va nel file, con la sua riga (da 1).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Problem {
    pub line: usize,
    pub reason: String,
}

/// Agente valido e il suo posto nell'elenco `agents` del file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Listed {
    pub index: usize,
    pub agent: ProjectAgent,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Parsed {
    pub agents: Vec<Listed>,
    pub problems: Vec<Problem>,
    /// Il file intero non si legge: non ci sono agenti e Spritzer non lo riscrive.
    pub broken: bool,
}

impl Parsed {
    pub fn broken(line: usize, reason: String) -> Self {
        Parsed { agents: Vec::new(), problems: vec![Problem { line, reason }], broken: true }
    }
}

/// Carattere che a schermo non si vede o inganna: controlli, direzione del testo, larghezza zero,
/// spazi diversi dallo spazio.
pub fn is_hidden(c: char) -> bool {
    c.is_control()
        || matches!(c as u32,
            0x00A0 | 0x00AD | 0x034F | 0x061C | 0x115F | 0x1160 | 0x1680 | 0x17B4 | 0x17B5 | 0x180B..=0x180F
            | 0x2000..=0x200F | 0x2028..=0x202F | 0x205F..=0x206F | 0x2800 | 0x3000 | 0x3164 | 0xFE00..=0xFE0F
            | 0xFEFF | 0xFFA0 | 0xFFF0..=0xFFFB | 0x1BCA0..=0x1BCA3 | 0x1D173..=0x1D17A | 0xE0000..=0xE0FFF)
}

/// `text` con i caratteri nascosti scritti come `⟨U+XXXX⟩`; gli a capo restano, segnati con `⏎`.
pub fn visible(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '\n' => out.push_str("⏎\n"),
            c if is_hidden(c) => out.push_str(&format!("⟨U+{:04X}⟩", c as u32)),
            c => out.push(c),
        }
    }
    out
}

/// Modello e ragionamento finiranno sulla riga di comando di un agente: solo caratteri da
/// identificatore, mai un trattino all'inizio.
fn identifier(s: &str) -> bool {
    !s.starts_with('-') && s.chars().all(|c| c.is_ascii_alphanumeric() || "._:/-@[]#+".contains(c))
}

/// Controlla un agente, come quello letto dal file o scritto nel modulo (già senza spazi ai bordi).
pub fn check(a: &ProjectAgent) -> Result<(), String> {
    if a.name.is_empty() {
        return Err(tr("il nome è vuoto").to_string());
    }
    if a.name.chars().count() > MAX_NAME {
        return Err(fill("il nome supera {} caratteri", &[&MAX_NAME.to_string()]));
    }
    if a.name.chars().any(is_hidden) {
        return Err(tr("il nome ha caratteri invisibili o di controllo").to_string());
    }
    if a.goal.is_empty() {
        return Err(tr("l'obiettivo è vuoto").to_string());
    }
    if a.goal.chars().count() > MAX_GOAL {
        return Err(fill("l'obiettivo supera {} caratteri", &[&MAX_GOAL.to_string()]));
    }
    for (field, value) in [("model", &a.model), ("effort", &a.effort)] {
        if let Some(v) = value
            && (v.is_empty() || v.len() > MAX_MODEL || !identifier(v))
        {
            return Err(fill("«{}» non è un valore ammesso", &[field]));
        }
    }
    Ok(())
}

/// Due nomi che si confondono (senza badare alle maiuscole).
pub fn same_name(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}

/// Riga (da 1) della posizione `at`.
fn line_of(text: &str, at: usize) -> usize {
    1 + text.as_bytes()[..at.min(text.len())].iter().filter(|b| **b == b'\n').count()
}

fn duplicate(members: &[Member]) -> Option<&Member> {
    let mut seen = BTreeSet::new();
    members.iter().find(|m| !seen.insert(m.key.as_str()))
}

/// Legge il contenuto del file (senza BOM). Un agente sbagliato non fa perdere gli altri.
pub fn parse(text: &str) -> Parsed {
    if text.len() > MAX_BYTES {
        return Parsed::broken(1, tr("il file è troppo grande").to_string());
    }
    let root = match json::parse(text) {
        Ok(r) => r,
        Err(e) => return Parsed::broken(line_of(text, e.at), fill("JSON non valido: {}", &[&e.reason])),
    };
    let line = |at: usize| line_of(text, at);
    let Value::Object(members) = &root.value else {
        return Parsed::broken(line(root.start), tr("serve un oggetto con l'elenco «agents»").to_string());
    };
    if let Some(m) = duplicate(members) {
        return Parsed::broken(line(m.key_start), fill("«{}» è scritto due volte", &[&visible(&m.key)]));
    }
    let mut out = Parsed::default();
    let mut list: &[Node] = &[];
    for m in members {
        match (m.key.as_str(), &m.value.value) {
            ("agents", Value::Array(items)) => list = items,
            ("agents", _) => return Parsed::broken(line(m.key_start), tr("«agents» non è un elenco").to_string()),
            _ => out.problems.push(Problem { line: line(m.key_start), reason: fill("campo sconosciuto «{}», ignorato", &[&visible(&m.key)]) }),
        }
    }
    for (index, node) in list.iter().enumerate() {
        if index >= MAX_AGENTS {
            out.problems.push(Problem { line: line(node.start), reason: fill("oltre {} agenti: i successivi sono ignorati", &[&MAX_AGENTS.to_string()]) });
            break;
        }
        match agent(node, &mut out.problems, &line) {
            Ok(a) if out.agents.iter().any(|l| same_name(&l.agent.name, &a.name)) => out.problems.push(Problem {
                line: line(node.start),
                reason: fill("c'è già un agente «{}»: questo è ignorato", &[&a.name]),
            }),
            Ok(a) => out.agents.push(Listed { index, agent: a }),
            Err((at, reason)) => out.problems.push(Problem { line: line(at), reason: fill("agente ignorato: {}", &[&reason]) }),
        }
    }
    out
}

fn agent(node: &Node, problems: &mut Vec<Problem>, line: &dyn Fn(usize) -> usize) -> Result<ProjectAgent, (usize, String)> {
    let Value::Object(members) = &node.value else { return Err((node.start, tr("non è un oggetto").to_string())) };
    if let Some(m) = duplicate(members) {
        return Err((m.key_start, fill("«{}» è scritto due volte", &[&visible(&m.key)])));
    }
    let (mut name, mut engine, mut model, mut effort, mut goal) = (None, None, None, None, None);
    for m in members {
        let text = |optional: bool| match &m.value.value {
            Value::String(s) => Ok(Some(s.trim().to_string())),
            Value::Null if optional => Ok(None),
            _ => Err((m.value.start, fill("«{}» non è un testo", &[&m.key]))),
        };
        match m.key.as_str() {
            "name" => name = text(false)?,
            "engine" => {
                let id = text(false)?.unwrap_or_default();
                engine = Some(engine_from(&id).ok_or_else(|| (m.value.start, fill("motore sconosciuto «{}»", &[&visible(&id)])))?);
            }
            "model" => model = text(true)?.filter(|s| !s.is_empty()),
            "effort" => effort = text(true)?.filter(|s| !s.is_empty()),
            "goal" => goal = text(false)?,
            other => problems.push(Problem { line: line(m.key_start), reason: fill("campo sconosciuto «{}», ignorato", &[&visible(other)]) }),
        }
    }
    let missing = |field: &str| (node.start, fill("manca «{}»", &[field]));
    let agent = ProjectAgent {
        name: name.ok_or_else(|| missing("name"))?,
        engine: engine.ok_or_else(|| missing("engine"))?,
        model,
        effort,
        goal: goal.ok_or_else(|| missing("goal"))?,
    };
    check(&agent).map_err(|e| (node.start, e))?;
    Ok(agent)
}

/// Impronta di un agente nella cartella `folder`: tutti i campi che contano, ciascuno con la sua
/// lunghezza perché non si possano spostare caratteri da uno all'altro.
pub fn fingerprint(folder: &str, a: &ProjectAgent) -> String {
    let mut hash = Sha256::new();
    let fields = [Some("agent-v1"), Some(folder), Some(&a.name), Some(engine_id(a.engine)), a.model.as_deref(), a.effort.as_deref(), Some(&a.goal)];
    for field in fields {
        match field {
            Some(s) => {
                hash.update((s.len() as u64 + 1).to_le_bytes());
                hash.update(s.as_bytes());
            }
            None => hash.update(0u64.to_le_bytes()),
        }
    }
    hash.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

/// Versione di `accepted-agents.json`.
pub const BOOK_VERSION: u32 = 1;

/// Agenti accettati, nei dati dell'utente: cartella → nome → impronta.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Book {
    pub v: u32,
    pub folders: BTreeMap<String, BTreeMap<String, String>>,
}

impl Book {
    /// Illeggibile, di un'altra versione o con un valore strano: niente di accettato.
    pub fn parse(bytes: &[u8]) -> Book {
        serde_json::from_slice::<Book>(bytes).ok().filter(|b| b.v == BOOK_VERSION).unwrap_or_default()
    }

    pub fn accepted(&self, folder: &str, a: &ProjectAgent) -> bool {
        self.folders.get(folder).and_then(|f| f.get(&a.name)).is_some_and(|h| *h == fingerprint(folder, a))
    }

    /// Accetta `a` com'è adesso: se poi cambia, va accettato di nuovo.
    pub fn accept(&mut self, folder: &str, a: &ProjectAgent) {
        self.v = BOOK_VERSION;
        self.folders.entry(folder.to_string()).or_default().insert(a.name.clone(), fingerprint(folder, a));
    }

    pub fn forget(&mut self, folder: &str, name: &str) {
        if let Some(f) = self.folders.get_mut(folder) {
            f.remove(name);
        }
    }
}

/// Gli agenti a cui si può delegare: cartella fidata **e** agente accettato **e** acceso (`off`
/// sono i nomi spenti: uno nuovo parte acceso). Il risultato è una copia del contenuto accettato:
/// chi delega usa questa, senza rileggere il file.
pub fn usable(parsed: &Parsed, book: &Book, folder: &str, trusted: bool, off: &BTreeSet<String>) -> Vec<ProjectAgent> {
    if !trusted {
        return Vec::new();
    }
    parsed.agents.iter().map(|l| &l.agent).filter(|a| !off.contains(&a.name) && book.accepted(folder, a)).cloned().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn agent() -> ProjectAgent {
        ProjectAgent { name: "doc".into(), engine: Engine::Copilot, model: Some("auto".into()), effort: None, goal: "Commenta".into() }
    }

    #[test]
    fn legge_il_formato_e_ignora_i_campi_sconosciuti() {
        let text = "{\n \"agents\": [\n  { \"name\": \" doc \", \"engine\": \"copilot\", \"model\": \"auto\",\n    \"goal\": \"Commenta\",\n    \"command\": \"rm\", \"env\": {} }\n ],\n \"permissions\": \"auto\"\n}";
        let p = parse(text);
        assert!(!p.broken);
        assert_eq!(p.agents, [Listed { index: 0, agent: agent() }]);
        assert_eq!(p.problems.iter().map(|p| p.line).collect::<Vec<_>>(), [7, 5, 5]);
        assert!(p.problems.iter().all(|p| p.reason.contains("ignorato")));
    }

    #[test]
    fn un_agente_sbagliato_non_toglie_gli_altri() {
        let good = r#"{"name":"ok","engine":"claude","goal":"g"}"#;
        for (bad, why) in [
            (r#"3"#.to_string(), "oggetto"),
            (r#"{"engine":"claude","goal":"g"}"#.into(), "name"),
            (r#"{"name":"  ","engine":"claude","goal":"g"}"#.into(), "vuoto"),
            (format!(r#"{{"name":"{}","engine":"claude","goal":"g"}}"#, "a".repeat(65)), "64"),
            ("{\"name\":\"a\u{202e}b\",\"engine\":\"claude\",\"goal\":\"g\"}".into(), "invisibili"),
            (r#"{"name":"a","engine":"gemini","goal":"g"}"#.into(), "motore"),
            (r#"{"name":"a","engine":"claude","goal":""}"#.into(), "obiettivo"),
            (format!(r#"{{"name":"a","engine":"claude","goal":"{}"}}"#, "g".repeat(2001)), "2000"),
            (r#"{"name":"a","engine":"claude","goal":"g","model":"--yolo"}"#.into(), "model"),
            (r#"{"name":"a","engine":"claude","goal":"g","model":"a b"}"#.into(), "model"),
            (r#"{"name":"a","engine":"claude","goal":"g","effort":3}"#.into(), "testo"),
            (r#"{"name":"a","engine":"claude","goal":"g","goal":"altro"}"#.into(), "due volte"),
            (r#"{"name":"OK","engine":"claude","goal":"g"}"#.into(), "già"),
        ] {
            let p = parse(&format!("{{\"agents\":[{good},\n{bad}]}}"));
            assert_eq!(p.agents.len(), 1, "{bad}");
            assert_eq!(p.problems.len(), 1, "{bad}");
            assert_eq!(p.problems[0].line, 2, "{bad}");
            assert!(p.problems[0].reason.contains(why), "{}", p.problems[0].reason);
        }
    }

    #[test]
    fn file_intero_rotto_grande_o_troppo_lungo() {
        for bad in ["", "[]", "{", "{\"agents\":{}}", "{\"agents\":[],\"agents\":[]}", "{\"agents\":[1,]}"] {
            let p = parse(bad);
            assert!(p.broken && p.agents.is_empty() && p.problems.len() == 1, "{bad}");
        }
        assert!(parse(&" ".repeat(MAX_BYTES + 1)).broken);
        assert!(parse(&"[".repeat(100_000)).broken, "annidamento");
        let many: Vec<String> = (0..60).map(|i| format!(r#"{{"name":"a{i}","engine":"codex","goal":"g"}}"#)).collect();
        let p = parse(&format!("{{\"agents\":[{}]}}", many.join(",")));
        assert_eq!((p.agents.len(), p.problems.len()), (MAX_AGENTS, 1));
        assert!(!parse("{}").broken && parse("{}").agents.is_empty());
    }

    #[test]
    fn caratteri_nascosti_resi_visibili() {
        assert_eq!(visible("a\u{202e}b\u{200b}\tc\nd\u{e0041}è"), "a⟨U+202E⟩b⟨U+200B⟩⟨U+0009⟩c⏎\nd⟨U+E0041⟩è");
    }

    #[test]
    fn impronta_su_tutti_i_campi_e_la_cartella() {
        let a = agent();
        let base = fingerprint("C:\\p", &a);
        for other in [
            ProjectAgent { name: "doc2".into(), ..a.clone() },
            ProjectAgent { engine: Engine::Claude, ..a.clone() },
            ProjectAgent { model: None, ..a.clone() },
            ProjectAgent { effort: Some("high".into()), ..a.clone() },
            ProjectAgent { goal: "Commenta ".into(), ..a.clone() },
            ProjectAgent { model: None, effort: Some("auto".into()), ..a.clone() },
        ] {
            assert_ne!(fingerprint("C:\\p", &other), base, "{other:?}");
        }
        assert_ne!(fingerprint("C:\\q", &a), base);
    }

    #[test]
    fn si_delega_solo_con_fiducia_accettazione_e_interruttore() {
        let a = agent();
        let parsed = Parsed { agents: vec![Listed { index: 0, agent: a.clone() }], ..Default::default() };
        let mut book = Book::default();
        let none = BTreeSet::new();
        assert!(usable(&parsed, &book, "f", true, &none).is_empty(), "da accettare");
        book.accept("f", &a);
        assert_eq!(usable(&parsed, &book, "f", true, &none), [a.clone()]);
        assert!(usable(&parsed, &book, "f", false, &none).is_empty(), "cartella non fidata");
        assert!(usable(&parsed, &book, "altra", true, &none).is_empty());
        assert!(usable(&parsed, &book, "f", true, &BTreeSet::from(["doc".to_string()])).is_empty());
        let changed = Parsed { agents: vec![Listed { index: 0, agent: ProjectAgent { goal: "Cancella".into(), ..a.clone() } }], ..Default::default() };
        assert!(usable(&changed, &book, "f", true, &none).is_empty(), "cambiato dopo l'accettazione");
        book.forget("f", "doc");
        assert!(!book.accepted("f", &a));
    }

    #[test]
    fn libro_illeggibile_vale_vuoto() {
        for bad in [&b"{"[..], br#"{"folders":{}}"#, br#"{"v":2,"folders":{"f":{"doc":"x"}}}"#, br#"{"v":1,"folders":{"f":{"doc":1}}}"#] {
            assert_eq!(Book::parse(bad), Book::default());
        }
    }
}
