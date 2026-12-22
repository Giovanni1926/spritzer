//! Riduzione di JSON alla forma: per gli array lunghi tiene un elemento d'esempio e il numero
//! degli altri elementi della stessa forma, ricorsivamente nei campi annidati.

use super::{Change, Compressed, Kind};
use serde_json::Value;

/// Un array più lungo di così viene ridotto al primo elemento più il conteggio.
pub const MAX_ARRAY_ELEMENTS: usize = 3;

/// Riduce il JSON; se non è JSON valido o non c'è nulla da ridurre lo lascia com'era.
pub fn compress(text: &str) -> Compressed {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Compressed::unchanged(text);
    }
    let Ok(value) = serde_json::from_str::<Value>(trimmed) else {
        return Compressed::unchanged(text);
    };
    let mut changed = false;
    let reduced = reduce_value(value, &mut changed);
    if !changed {
        return Compressed::unchanged(text);
    }
    let Ok(out) = serde_json::to_string_pretty(&reduced) else {
        return Compressed::unchanged(text);
    };
    if out == text {
        return Compressed::unchanged(text);
    }
    Compressed {
        text: out.clone(),
        changes: vec![Change { kind: Kind::Json, before: text.to_string(), after: out, nth: 0 }],
    }
}

fn reduce_value(value: Value, changed: &mut bool) -> Value {
    match value {
        Value::Array(items) => {
            let len = items.len();
            if len > MAX_ARRAY_ELEMENTS {
                let mut iter = items.into_iter();
                let first = iter.next().map(|v| reduce_value(v, changed)).unwrap_or(Value::Null);
                let rest = len - 1;
                *changed = true;
                let marker = format!(
                    "...+{rest} elementi della stessa forma (su {len})"
                );
                Value::Array(vec![first, Value::String(marker)])
            } else {
                Value::Array(items.into_iter().map(|v| reduce_value(v, changed)).collect())
            }
        }
        Value::Object(map) => {
            let mut out = serde_json::Map::new();
            for (k, v) in map {
                out.insert(k, reduce_value(v, changed));
            }
            Value::Object(out)
        }
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn response_with_200_objects() -> String {
        let items: Vec<Value> = (0..200)
            .map(|i| {
                serde_json::json!({
                    "id": i,
                    "titolo": format!("voce {i}"),
                    "attivo": i % 2 == 0,
                    "tags": ["a", "b"]
                })
            })
            .collect();
        serde_json::to_string(&serde_json::json!({"totale": 200, "elementi": items})).unwrap()
    }

    #[test]
    fn array_of_200_objects_becomes_example_and_count() {
        let input = response_with_200_objects();
        let c = compress(&input);
        assert!(c.changed());
        assert_eq!(c.changes.len(), 1);
        assert_eq!(c.changes[0].kind, Kind::Json);
        let out: Value = serde_json::from_str(&c.text).expect("output JSON valido");
        let arr = out["elementi"].as_array().expect("array");
        assert_eq!(arr.len(), 2);
        let example = arr[0].as_object().expect("oggetto d'esempio");
        assert!(example.contains_key("id"));
        assert!(example.contains_key("titolo"));
        assert!(example.contains_key("attivo"));
        assert!(example.contains_key("tags"));
        let marker = arr[1].as_str().expect("marcatore");
        assert!(marker.contains("199"));
        assert!(marker.contains("200"));
        assert_eq!(out["totale"], serde_json::json!(200));
        // Il JSON ridotto pesa molto meno dell'originale.
        assert!(c.text.len() * 5 < input.len());
        assert_eq!(c.undo_all().as_deref(), Some(input.as_str()));
    }

    #[test]
    fn nested_arrays_are_reduced_too() {
        let input = r#"{"righe":[{"campi":[1,2,3,4,5,6]},{"campi":[7,8]}]}"#;
        let c = compress(input);
        let out: Value = serde_json::from_str(&c.text).unwrap();
        let righe = out["righe"].as_array().unwrap();
        assert_eq!(righe.len(), 2);
        let campi = righe[0]["campi"].as_array().unwrap();
        assert_eq!(campi.len(), 2);
        assert_eq!(campi[0], serde_json::json!(1));
        assert!(campi[1].as_str().unwrap().contains("5"));
        assert_eq!(c.undo_all().as_deref(), Some(input));
    }

    #[test]
    fn small_json_is_unchanged() {
        let input = r#"{"id":134,"blocchi":[{"tipo":"prosa"},{"tipo":"log"}]}"#;
        assert_eq!(compress(input), Compressed::unchanged(input));
    }

    #[test]
    fn invalid_json_is_unchanged() {
        let input = "{ non valido";
        assert_eq!(compress(input), Compressed::unchanged(input));
    }

    #[test]
    fn top_level_array_of_200_objects() {
        let items: Vec<Value> = (0..200)
            .map(|i| serde_json::json!({"id": i, "nome": "x"}))
            .collect();
        let input = serde_json::to_string(&items).unwrap();
        let c = compress(&input);
        let out: Value = serde_json::from_str(&c.text).unwrap();
        let arr = out.as_array().unwrap();
        assert_eq!(arr.len(), 2);
        assert_eq!(arr[0], serde_json::json!({"id": 0, "nome": "x"}));
        assert!(arr[1].as_str().unwrap().contains("199"));
        assert_eq!(c.undo_all().as_deref(), Some(input.as_str()));
    }

    #[test]
    fn preserves_key_order() {
        let input = r#"{"b":[1,2,3,4],"a":1}"#;
        let c = compress(input);
        let pos_b = c.text.find("\"b\"").unwrap();
        let pos_a = c.text.find("\"a\"").unwrap();
        assert!(pos_b < pos_a);
    }
}
