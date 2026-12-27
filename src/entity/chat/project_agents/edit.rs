//! Riscrittura di `agents.json` toccando solo ciò che cambia: formattazione, campi sconosciuti e
//! agenti non modificati restano com'erano.

use super::json::{self, Member, Node, Value};
use super::{ProjectAgent, engine_id};

const STEP: &str = "  ";

fn quoted(s: &str) -> String {
    serde_json::to_string(s).unwrap_or_default()
}

fn newline(text: &str) -> &'static str {
    if text.contains("\r\n") { "\r\n" } else { "\n" }
}

/// Spazi all'inizio della riga di `at`.
fn indent(text: &str, at: usize) -> &str {
    let start = text[..at].rfind('\n').map_or(0, |i| i + 1);
    let line = &text[start..];
    &line[..line.len() - line.trim_start_matches([' ', '\t']).len()]
}

fn fields(a: &ProjectAgent) -> [(&'static str, Option<String>); 5] {
    [
        ("name", Some(a.name.clone())),
        ("engine", Some(engine_id(a.engine).to_string())),
        ("model", a.model.clone()),
        ("effort", a.effort.clone()),
        ("goal", Some(a.goal.clone())),
    ]
}

/// L'agente come oggetto JSON: su una riga, o su più righe rientrate di `pad`.
fn object(a: &ProjectAgent, one_line: bool, pad: &str, nl: &str) -> String {
    let members: Vec<String> = fields(a).into_iter().filter_map(|(k, v)| v.map(|v| format!("\"{k}\": {}", quoted(&v)))).collect();
    if one_line {
        format!("{{ {} }}", members.join(", "))
    } else {
        let inner = format!("{pad}{STEP}");
        format!("{{{nl}{inner}{}{nl}{pad}}}", members.join(&format!(",{nl}{inner}")))
    }
}

/// File nuovo con il solo agente `a`.
pub fn new_file(a: &ProjectAgent) -> String {
    format!("{{\n  \"agents\": [\n    {}\n  ]\n}}\n", object(a, false, "    ", "\n"))
}

fn root(text: &str) -> Option<Node> {
    json::parse(text).ok()
}

fn members(node: &Node) -> Option<&[Member]> {
    match &node.value {
        Value::Object(m) => Some(m),
        _ => None,
    }
}

fn agents(root: &Node) -> Option<&Member> {
    members(root)?.iter().find(|m| m.key == "agents")
}

fn items(node: &Node) -> Option<&[Node]> {
    match &node.value {
        Value::Array(i) => Some(i),
        _ => None,
    }
}

fn splice(text: &str, start: usize, end: usize, with: &str) -> String {
    format!("{}{with}{}", &text[..start], &text[end..])
}

/// Aggiunge `"key": value` a un oggetto, con gli stessi spazi dell'ultimo campo.
fn insert_member(text: &str, obj: &Node, key: &str, value: &str) -> Option<String> {
    let list = members(obj)?;
    let entry = format!("\"{key}\": {value}");
    Some(match list.last() {
        None => splice(text, obj.start, obj.end, &format!("{{ {entry} }}")),
        Some(last) => {
            let before = if list.len() > 1 { list[list.len() - 2].value.end } else { obj.start + 1 };
            let gap = text[before..last.key_start].trim_start().trim_start_matches(',');
            let gap = if list.len() > 1 || !gap.is_empty() { gap } else { " " };
            splice(text, last.value.end, last.value.end, &format!(",{gap}{entry}"))
        }
    })
}

/// Aggiunge un agente in fondo all'elenco; `None` se il file non si può modificare.
pub fn add(text: &str, a: &ProjectAgent) -> Option<String> {
    let root = root(text)?;
    let nl = newline(text);
    let Some(list) = agents(&root) else {
        let pad = format!("{STEP}{STEP}");
        let value = format!("[{nl}{pad}{}{nl}{STEP}]", object(a, false, &pad, nl));
        return insert_member(text, &root, "agents", &value);
    };
    let elements = items(&list.value)?;
    Some(match elements.last() {
        None => {
            let pad = indent(text, list.key_start);
            let inner = format!("{pad}{STEP}");
            splice(text, list.value.start, list.value.end, &format!("[{nl}{inner}{}{nl}{pad}]", object(a, false, &inner, nl)))
        }
        Some(last) => {
            let one_line = !text[last.start..last.end].contains('\n');
            let own_line = text[..last.start].rfind('\n').is_some_and(|i| text[i + 1..last.start].trim().is_empty());
            let pad = indent(text, last.start);
            let sep = if own_line { format!(",{nl}{pad}") } else { ", ".to_string() };
            splice(text, last.end, last.end, &format!("{sep}{}", object(a, one_line, pad, nl)))
        }
    })
}

/// Toglie l'elemento `i` di una lista separata da virgole che occupa `outer`.
fn cut(text: &str, outer: (usize, usize), spans: &[(usize, usize)], i: usize) -> String {
    match (spans.len(), i) {
        (1, _) => splice(text, outer.0 + 1, outer.1 - 1, ""),
        (_, 0) => splice(text, spans[0].0, spans[1].0, ""),
        _ => splice(text, spans[i - 1].1, spans[i].1, ""),
    }
}

/// Toglie l'agente al posto `index`.
pub fn remove(text: &str, index: usize) -> Option<String> {
    let root = root(text)?;
    let list = &agents(&root)?.value;
    let spans: Vec<_> = items(list)?.iter().map(|n| (n.start, n.end)).collect();
    (index < spans.len()).then(|| cut(text, (list.start, list.end), &spans, index))
}

/// Cambia nell'agente al posto `index` i soli campi diversi fra `old` e `new`.
pub fn update(text: &str, index: usize, old: &ProjectAgent, new: &ProjectAgent) -> Option<String> {
    let mut out = text.to_string();
    for ((key, was), (_, now)) in fields(old).into_iter().zip(fields(new)) {
        if was == now {
            continue;
        }
        let root = root(&out)?;
        let obj = items(&agents(&root)?.value)?.get(index)?;
        let list = members(obj)?;
        let found = list.iter().position(|m| m.key == key);
        out = match (found, now) {
            (Some(i), Some(v)) => splice(&out, list[i].value.start, list[i].value.end, &quoted(&v)),
            (Some(i), None) => {
                let spans: Vec<_> = list.iter().map(|m| (m.key_start, m.value.end)).collect();
                cut(&out, (obj.start, obj.end), &spans, i)
            }
            (None, Some(v)) => insert_member(&out, obj, key, &quoted(&v))?,
            (None, None) => out,
        };
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::super::parse;
    use super::*;
    use crate::entity::chat::Engine;

    fn agent(name: &str) -> ProjectAgent {
        ProjectAgent { name: name.into(), engine: Engine::Codex, model: None, effort: None, goal: "g \"x\"".into() }
    }

    fn names(text: &str) -> Vec<String> {
        let p = parse(text);
        assert!(!p.broken, "{text}");
        p.agents.into_iter().map(|l| l.agent.name).collect()
    }

    const FILE: &str = "{\r\n    \"nota\": 1,\r\n    \"agents\": [\r\n        { \"name\": \"a\", \"engine\": \"claude\",   \"goal\": \"g\", \"extra\": [1] },\r\n        { \"name\": \"b\", \"engine\": \"codex\", \"model\": \"m\", \"goal\": \"g\" }\r\n    ]\r\n}\r\n";

    #[test]
    fn aggiunge_senza_toccare_il_resto() {
        let out = add(FILE, &agent("c")).unwrap();
        assert!(out.starts_with(&FILE[..FILE.find("\r\n    ]").unwrap()]), "{out}");
        assert!(out.contains(",\r\n        { \"name\": \"c\", \"engine\": \"codex\", \"goal\": \"g \\\"x\\\"\" }\r\n    ]"), "{out}");
        assert_eq!(names(&out), ["a", "b", "c"]);
        for empty in ["{}", "{ \"agents\": [] }", "{\n  \"altro\": true\n}"] {
            assert_eq!(names(&add(empty, &agent("c")).unwrap()), ["c"]);
        }
        assert_eq!(names(&new_file(&agent("c"))), ["c"]);
        assert_eq!(add("{ rotto", &agent("c")), None);
    }

    #[test]
    fn modifica_solo_i_campi_cambiati() {
        let old = parse(FILE).agents[0].agent.clone();
        let new = ProjectAgent { goal: "nuovo".into(), effort: Some("high".into()), ..old.clone() };
        let out = update(FILE, 0, &old, &new).unwrap();
        assert_eq!(out, FILE.replacen("\"goal\": \"g\", \"extra\": [1]", "\"goal\": \"nuovo\", \"extra\": [1], \"effort\": \"high\"", 1));
        assert_eq!(update(&out, 0, &new, &old).unwrap(), FILE);
        assert_eq!(update(FILE, 0, &old, &old).unwrap(), FILE);
    }

    #[test]
    fn elimina_un_agente() {
        assert_eq!(names(&remove(FILE, 0).unwrap()), ["b"]);
        let out = remove(FILE, 1).unwrap();
        assert_eq!(names(&out), ["a"]);
        assert!(out.contains("\"extra\": [1] }\r\n    ]"), "{out}");
        assert!(remove(&out, 0).unwrap().contains("\"agents\": []"));
        assert_eq!(remove(FILE, 2), None);
    }
}
