//! Riduzione di JSON alla forma (#216): gli elementi di un array lungo si raggruppano per forma
//! (nomi e tipi dei campi, anche annidati) e di ogni forma restano il primo elemento, il numero
//! degli elementi e, per i campi semplici con pochi valori, i conteggi.
//!
//! Chiavi, stringhe e numeri si ricopiano come sono scritti nell'originale, senza
//! riserializzarli: ordine, escape e numeri fuori dalla precisione di `f64` non cambiano. I campi
//! aggiunti cominciano con «…» e stanno in oggetti a parte, mai insieme a quelli dei dati.

use super::{Change, Compressed, Kind};
use serde_json::Value;
use std::cmp::Ordering;

/// Un array con oggetti o array, se più lungo di così, si raggruppa per forma.
pub const MAX_ARRAY_ELEMENTS: usize = 3;
/// Una lista di valori semplici resta intera fino a questa lunghezza.
pub const MAX_SCALAR_ELEMENTS: usize = 20;
/// Valori tenuti in testa a una lista lunga di valori semplici.
const SCALAR_HEAD: usize = 3;
/// Valori diversi oltre i quali di un campo non si riportano i conteggi.
const MAX_DISTINCT: usize = 5;
/// Forme riportate per array; le altre si contano soltanto.
const MAX_SHAPES: usize = 10;

/// Riduce il JSON; se non è JSON valido, non c'è nulla da ridurre o il risultato non pesa meno
/// dell'originale compattato lo lascia com'era.
pub fn compress(text: &str) -> Compressed {
    let trimmed = text.trim();
    // La convalida (con il limite di annidamento di serde_json) permette al lettore di fidarsi.
    if serde_json::from_str::<Value>(trimmed).is_err() {
        return Compressed::unchanged(text);
    }
    let root = Node::parse(trimmed, &mut 0);
    // Ogni array si raggruppa solo se così si accorcia: se nessuno lo fa, non è cambiato nulla.
    let mut changed = false;
    let out = reduce(&root, &mut changed);
    if !changed {
        return Compressed::unchanged(text);
    }
    Compressed {
        text: out.clone(),
        changes: vec![Change { kind: Kind::Json, before: text.to_string(), after: out, nth: 0 }],
    }
}

/// JSON già convalidato, con chiavi e valori semplici come fette dell'originale.
enum Node<'a> {
    Scalar(&'a str),
    Array(Vec<Node<'a>>),
    Object(Vec<(&'a str, Node<'a>)>),
}

impl<'a> Node<'a> {
    fn parse(text: &'a str, at: &mut usize) -> Node<'a> {
        skip_space(text, at);
        match text.as_bytes().get(*at) {
            Some(b'[') => {
                *at += 1;
                let mut items = Vec::new();
                while !closes(text, at, b']') {
                    items.push(Node::parse(text, at));
                }
                Node::Array(items)
            }
            Some(b'{') => {
                *at += 1;
                let mut fields = Vec::new();
                while !closes(text, at, b'}') {
                    let key = token(text, at);
                    skip_space(text, at);
                    *at += 1; // due punti
                    fields.push((key, Node::parse(text, at)));
                }
                Node::Object(fields)
            }
            _ => Node::Scalar(token(text, at)),
        }
    }

    /// Nomi e tipi, anche annidati; l'ordine dei campi e il numero degli elementi non contano.
    fn shape(&self) -> String {
        match self {
            Node::Scalar(raw) => match raw.as_bytes().first() {
                Some(b'"') => "s",
                Some(b't' | b'f') => "b",
                Some(b'n') => "0",
                _ => "n",
            }
            .to_string(),
            Node::Array(items) => {
                let mut shapes: Vec<String> = items.iter().map(Node::shape).collect();
                shapes.sort_unstable();
                shapes.dedup();
                format!("[{}]", shapes.join(","))
            }
            Node::Object(fields) => {
                let mut shapes: Vec<String> = fields.iter().map(|(k, v)| format!("{k}:{}", v.shape())).collect();
                shapes.sort_unstable();
                format!("{{{}}}", shapes.join(","))
            }
        }
    }
}

fn skip_space(text: &str, at: &mut usize) {
    while text.as_bytes().get(*at).is_some_and(|b| matches!(b, b' ' | b'\t' | b'\n' | b'\r')) {
        *at += 1;
    }
}

/// Salta l'eventuale virgola; vero se il contenitore finisce qui (e consuma la parentesi).
fn closes(text: &str, at: &mut usize, end: u8) -> bool {
    skip_space(text, at);
    if text.as_bytes().get(*at) == Some(&b',') {
        *at += 1;
        skip_space(text, at);
    }
    let found = text.as_bytes().get(*at).is_none_or(|&b| b == end);
    if found {
        *at += 1;
    }
    found
}

/// Stringa (virgolette comprese), numero, `true`, `false` o `null` a partire da `at`.
fn token<'a>(text: &'a str, at: &mut usize) -> &'a str {
    skip_space(text, at);
    let bytes = text.as_bytes();
    let start = *at;
    if bytes.get(start) == Some(&b'"') {
        let mut i = start + 1;
        while i < bytes.len() && bytes[i] != b'"' {
            i += if bytes[i] == b'\\' { 2 } else { 1 };
        }
        *at = i + 1;
    } else {
        let mut i = start;
        while i < bytes.len() && !matches!(bytes[i], b',' | b']' | b'}' | b' ' | b'\t' | b'\n' | b'\r') {
            i += 1;
        }
        *at = i;
    }
    &text[start..*at]
}

fn reduce(node: &Node, changed: &mut bool) -> String {
    match node {
        Node::Scalar(raw) => (*raw).to_string(),
        Node::Object(fields) => {
            let fields: Vec<String> = fields.iter().map(|(k, v)| format!("{k}:{}", reduce(v, changed))).collect();
            format!("{{{}}}", fields.join(","))
        }
        Node::Array(items) => reduce_array(items, changed),
    }
}

fn array(parts: &[String]) -> String {
    format!("[{}]", parts.join(","))
}

fn reduce_array(items: &[Node], changed: &mut bool) -> String {
    let scalars: Option<Vec<&str>> = items
        .iter()
        .map(|item| match item {
            Node::Scalar(raw) => Some(*raw),
            _ => None,
        })
        .collect();
    if let Some(values) = scalars {
        return reduce_scalars(&values, changed);
    }
    if items.len() <= MAX_ARRAY_ELEMENTS {
        let parts: Vec<String> = items.iter().map(|item| reduce(item, changed)).collect();
        return array(&parts);
    }
    let grouped = group(items);
    // Gli array dentro gli esempi contano solo se il raggruppamento viene tenuto.
    let mut inner = false;
    let reduced = grouped_array(items.len(), &grouped, &mut inner);
    let mut whole_changed = false;
    let parts: Vec<String> = items.iter().map(|item| reduce(item, &mut whole_changed)).collect();
    let whole = array(&parts);
    // Senza nulla da raggruppare, o se pesa di più, restano gli elementi.
    if grouped.len() < items.len() && reduced.chars().count() < whole.chars().count() {
        *changed = true;
        reduced
    } else {
        *changed |= whole_changed;
        whole
    }
}

/// Lista di valori semplici: intera se breve, altrimenti i primi e il conteggio.
fn reduce_scalars(values: &[&str], changed: &mut bool) -> String {
    let whole = || format!("[{}]", values.join(","));
    if values.len() <= MAX_SCALAR_ELEMENTS {
        return whole();
    }
    let mut note = format!("…+{} valori omessi ({} in tutto", values.len() - SCALAR_HEAD, values.len());
    let numeric = values.iter().all(|v| v.starts_with(|c: char| c == '-' || c.is_ascii_digit()));
    if numeric
        && let Some(min) = values.iter().min_by(|a, b| number_order(a, b))
        && let Some(max) = values.iter().max_by(|a, b| number_order(a, b))
    {
        note.push_str(&format!(", minimo {min}, massimo {max}"));
    }
    let out = format!("[{},\"{note})\"]", values[..SCALAR_HEAD].join(","));
    if out.chars().count() >= whole().chars().count() {
        return whole();
    }
    *changed = true;
    out
}

fn number_order(a: &str, b: &str) -> Ordering {
    match (a.parse::<i128>(), b.parse::<i128>()) {
        (Ok(a), Ok(b)) => a.cmp(&b),
        _ => a.parse::<f64>().unwrap_or(0.0).total_cmp(&b.parse::<f64>().unwrap_or(0.0)),
    }
}

/// Elementi per forma, nell'ordine in cui le forme compaiono.
fn group<'n, 'a>(items: &'n [Node<'a>]) -> Vec<Vec<&'n Node<'a>>> {
    let mut at = std::collections::HashMap::new();
    let mut groups: Vec<Vec<&Node>> = Vec::new();
    for item in items {
        let index = *at.entry(item.shape()).or_insert(groups.len());
        if index == groups.len() {
            groups.push(Vec::new());
        }
        groups[index].push(item);
    }
    groups
}

/// Una voce per forma; oltre [`MAX_SHAPES`] le più frequenti e il numero delle altre.
fn grouped_array(total: usize, groups: &[Vec<&Node>], changed: &mut bool) -> String {
    let mut kept: Vec<usize> = (0..groups.len()).collect();
    // Ordinamento stabile: a parità di frequenza vale la comparsa.
    kept.sort_by_key(|&i| std::cmp::Reverse(groups[i].len()));
    kept.truncate(MAX_SHAPES);
    kept.sort_unstable();
    let mut parts: Vec<String> = kept
        .iter()
        .map(|&i| {
            let members = &groups[i];
            let count = if groups.len() == 1 {
                format!("{total} della stessa forma")
            } else {
                format!("{} di {total}", members.len())
            };
            let mut entry = format!("{{\"…elementi\":\"{count}\",\"…esempio\":{}", reduce(members[0], changed));
            let counts = value_counts(members);
            if !counts.is_empty() {
                entry.push_str(&format!(",\"…conteggi\":{{{}}}", counts.join(",")));
            }
            entry.push('}');
            entry
        })
        .collect();
    if groups.len() > kept.len() {
        let shown: usize = kept.iter().map(|&i| groups[i].len()).sum();
        parts.push(format!(
            "\"…altre {} forme omesse ({} elementi di {total})\"",
            groups.len() - kept.len(),
            total - shown
        ));
    }
    array(&parts)
}

/// Valori semplici di un elemento, con il percorso dei campi (chiavi senza virgolette).
fn leaves<'a>(node: &Node<'a>, path: &mut Vec<&'a str>, out: &mut Vec<(String, &'a str)>) {
    match node {
        Node::Scalar(raw) => out.push((path.join("."), raw)),
        Node::Object(fields) => {
            for (key, value) in fields {
                path.push(&key[1..key.len() - 1]);
                leaves(value, path, out);
                path.pop();
            }
        }
        Node::Array(_) => {}
    }
}

/// Campi con pochi valori diversi (e meno degli elementi): `"stato":"ok ×3, errore ×1"`.
fn value_counts(members: &[&Node]) -> Vec<String> {
    type Values<'a> = Vec<(&'a str, usize)>;
    let mut at = std::collections::HashMap::new();
    // `None`: il campo ha troppi valori diversi.
    let mut fields: Vec<(String, Option<Values>)> = Vec::new();
    for member in members {
        let mut found = Vec::new();
        leaves(member, &mut Vec::new(), &mut found);
        for (path, raw) in found {
            let index = *at.entry(path.clone()).or_insert(fields.len());
            if index == fields.len() {
                fields.push((path, Some(Vec::new())));
            }
            let slot = &mut fields[index].1;
            let Some(values) = slot else { continue };
            if let Some((_, n)) = values.iter_mut().find(|(v, _)| *v == raw) {
                *n += 1;
            } else if values.len() < MAX_DISTINCT {
                values.push((raw, 1));
            } else {
                *slot = None;
            }
        }
    }
    fields
        .into_iter()
        .filter_map(|(path, values)| {
            let values = values.filter(|v| v.len() < members.len())?;
            let list: Vec<String> = values
                .iter()
                .map(|(raw, n)| {
                    // Il contenuto di una stringa è già scritto con gli escape di JSON.
                    let shown = match raw.strip_prefix('"').and_then(|s| s.strip_suffix('"')) {
                        Some("") => "\\\"\\\"",
                        Some(content) => content,
                        None => raw,
                    };
                    format!("{shown} ×{n}")
                })
                .collect();
            let name = if path.is_empty() { "…valore" } else { &path };
            Some(format!("\"{name}\":\"{}\"", list.join(", ")))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn reduced(input: &str) -> Value {
        let c = compress(input);
        assert!(c.changed(), "{input}");
        assert_eq!(c.changes.len(), 1);
        assert_eq!(c.changes[0].kind, Kind::Json);
        assert_eq!(c.undo_all().as_deref(), Some(input));
        serde_json::from_str(&c.text).expect("output JSON valido")
    }

    fn orders(extra: &str) -> String {
        let mut items: Vec<String> = (0..50)
            .map(|i| format!(r#"{{"id":{i},"stato":"ok","cliente":{{"paese":"IT"}}}}"#))
            .collect();
        items.insert(20, extra.to_string());
        format!("[{}]", items.join(","))
    }

    #[test]
    fn order_with_an_extra_field_is_a_shape_of_its_own() {
        let out = reduced(&orders(r#"{"id":99,"stato":"errore","motivo":"timeout","cliente":{"paese":"IT"}}"#));
        let groups = out.as_array().unwrap();
        assert_eq!(groups.len(), 2);
        assert_eq!(groups[0]["…elementi"], "50 di 51");
        assert_eq!(groups[0]["…esempio"], json!({"id":0,"stato":"ok","cliente":{"paese":"IT"}}));
        assert_eq!(groups[0]["…conteggi"], json!({"stato":"ok ×50","cliente.paese":"IT ×50"}));
        assert_eq!(groups[1]["…elementi"], "1 di 51");
        assert_eq!(groups[1]["…esempio"]["motivo"], "timeout");
        assert!(groups[1].get("…conteggi").is_none());
        assert!(!out.to_string().contains("della stessa forma"));
    }

    #[test]
    fn error_with_the_same_fields_shows_up_in_the_counts() {
        let out = reduced(&orders(r#"{"id":99,"stato":"errore","cliente":{"paese":"IT"}}"#));
        assert_eq!(out[0]["…elementi"], "51 della stessa forma");
        assert_eq!(out[0]["…conteggi"]["stato"], "ok ×50, errore ×1");
        // Gli id sono tutti diversi: nessun conteggio.
        assert!(out[0]["…conteggi"].get("id").is_none());
    }

    #[test]
    fn five_distinct_values_are_counted_and_six_are_not() {
        let items: Vec<String> = (0..60).map(|i| format!(r#"{{"a":{},"b":{}}}"#, i % 5, i % 6)).collect();
        let out = reduced(&format!("[{}]", items.join(",")));
        assert_eq!(out[0]["…conteggi"], json!({"a":"0 ×12, 1 ×12, 2 ×12, 3 ×12, 4 ×12"}));
    }

    #[test]
    fn short_scalar_lists_stay_whole() {
        for input in [
            r#"["serde","regex","tokio","windows"]"#.to_string(),
            format!("[{}]", (0..20).map(|i| i.to_string()).collect::<Vec<_>>().join(",")),
            r#"["--port",8080,{"tls":true},null]"#.to_string(),
            r#"{"id":134,"blocchi":[{"tipo":"prosa"},{"tipo":"log"}]}"#.to_string(),
        ] {
            assert_eq!(compress(&input), Compressed::unchanged(&input));
        }
    }

    #[test]
    fn long_scalar_lists_keep_head_count_and_range() {
        let numbers: Vec<String> = (1..=40).rev().map(|i| i.to_string()).collect();
        let out = reduced(&format!("[{}]", numbers.join(",")));
        assert_eq!(out, json!([40, 39, 38, "…+37 valori omessi (40 in tutto, minimo 1, massimo 40)"]));
        let names: Vec<String> = (0..30).map(|i| format!("\"voce-{i}\"")).collect();
        let out = reduced(&format!("[{}]", names.join(",")));
        assert_eq!(out, json!(["voce-0", "voce-1", "voce-2", "…+27 valori omessi (30 in tutto)"]));
    }

    #[test]
    fn mixed_elements_are_never_called_of_one_shape() {
        let mut items = vec![r#""--port""#, "8080", r#"{"tls":true}"#, "null"];
        items.extend([r#"{"tls":false}"#; 40]);
        let out = reduced(&format!("[{}]", items.join(",")));
        assert_eq!(out.as_array().unwrap().len(), 4);
        assert_eq!(out[2]["…elementi"], "41 di 44");
        assert_eq!(out[2]["…conteggi"]["tls"], "true ×1, false ×40");
        assert!(!out.to_string().contains("della stessa forma"));
    }

    #[test]
    fn only_the_ten_most_frequent_shapes_are_listed() {
        let mut items = Vec::new();
        for shape in 0..13 {
            // Le ultime tre forme compaiono una volta sola.
            let n = if shape < 10 { 5 } else { 1 };
            items.extend((0..n).map(|i| format!(r#"{{"campo{shape}":{i}}}"#)));
        }
        let out = reduced(&format!("[{}]", items.join(",")));
        let groups = out.as_array().unwrap();
        assert_eq!(groups.len(), 11);
        assert_eq!(groups[10], "…altre 3 forme omesse (3 elementi di 53)");
    }

    #[test]
    fn values_are_copied_as_written() {
        let item = r#"{"z":12345678901234567890123,"f":1.50,"e":1E3,"s":"a\"b\u00e8","a":-0}"#;
        let input = format!("[\n  {}\n]", [item; 10].join(",\n  "));
        let c = compress(&input);
        assert!(c.text.contains(&format!("\"…esempio\":{item}")), "{}", c.text);
        assert!(c.text.contains(r#""s":"a\"b\u00e8 ×10""#), "{}", c.text);
        assert!(c.text.contains(r#""z":"12345678901234567890123 ×10""#), "{}", c.text);
        assert_eq!(c.undo_all().as_deref(), Some(input.as_str()));
    }

    #[test]
    fn nested_arrays_are_reduced_too() {
        let long: Vec<String> = (0..40).map(|i| i.to_string()).collect();
        let input = format!(r#"{{"righe":[{{"campi":[{}]}},{{"campi":[7,8]}}]}}"#, long.join(","));
        let out = reduced(&input);
        assert_eq!(out["righe"].as_array().unwrap().len(), 2);
        assert_eq!(out["righe"][0]["campi"][3], "…+37 valori omessi (40 in tutto, minimo 0, massimo 39)");
    }

    #[test]
    fn output_is_never_heavier_than_the_compact_original() {
        // Quattro oggetti minuscoli: le voci per forma peserebbero di più.
        let input = r#"[{"a":1},{"a":2},{"a":3},{"a":4}]"#;
        assert_eq!(compress(input), Compressed::unchanged(input));
    }

    #[test]
    fn invalid_json_is_unchanged() {
        for input in ["{ non valido", "", "[1,2,"] {
            assert_eq!(compress(input), Compressed::unchanged(input));
        }
    }
}
