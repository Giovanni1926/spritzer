//! Lettura dei pesi in formato safetensors: 8 byte con la lunghezza dell'intestazione, JSON con
//! tipo, forma e posizione di ogni tensore, poi i valori. Si legge solo `F32`, l'unico formato
//! scritto da `scripts/convert-nli.py`.
//!
//! I valori restano nel buffer ricevuto, senza una seconda copia in memoria.

use std::collections::HashMap;
use std::ops::Range;

use serde_json::Value;

use crate::entity::i18n::{fill, tr_str};

/// Tensore: dove stanno i suoi valori in [`Tensors::values`].
struct Tensor {
    dtype: String,
    shape: Vec<usize>,
    range: Range<usize>,
}

pub struct Tensors {
    bytes: Vec<u8>,
    /// Primo byte dei valori in `bytes`, allineato a 4.
    base: usize,
    index: HashMap<String, Tensor>,
}

fn broken(why: &str) -> String {
    fill("file dei pesi non valido ({})", &[tr_str(why)])
}

impl Tensors {
    pub fn parse(mut bytes: Vec<u8>) -> Result<Self, String> {
        let head = bytes.first_chunk::<8>().ok_or_else(|| broken("troppo corto"))?;
        let head_len = usize::try_from(u64::from_le_bytes(*head)).ok();
        let start = head_len.and_then(|n| n.checked_add(8)).filter(|end| *end <= bytes.len()).ok_or_else(|| broken("intestazione tronca"))?;
        let header: Value = serde_json::from_slice(&bytes[8..start]).map_err(|_| broken("intestazione illeggibile"))?;
        let header = header.as_object().ok_or_else(|| broken("intestazione illeggibile"))?;
        let data_len = bytes.len() - start;
        let mut index = HashMap::with_capacity(header.len());
        for (name, info) in header {
            if name != "__metadata__" {
                let tensor = read_info(info, data_len).ok_or_else(|| broken(name))?;
                index.insert(name.clone(), tensor);
            }
        }
        // I valori si leggono come `f32`: se non cadono su un multiplo di 4 si spostano indietro,
        // sopra la coda dell'intestazione che non serve più.
        let off = (bytes.as_ptr() as usize + start) % 4;
        let base = start - off;
        if off != 0 {
            bytes.copy_within(start.., base);
        }
        Ok(Self { bytes, base, index })
    }

    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.index.keys().map(String::as_str)
    }

    pub fn has(&self, name: &str) -> bool {
        self.index.contains_key(name)
    }

    /// Intervallo in [`Tensors::values`] di un tensore con la forma attesa.
    pub fn range(&self, name: &str, shape: &[usize]) -> Result<Range<usize>, String> {
        let t = self.index.get(name).ok_or_else(|| fill("nei pesi manca {}", &[name]))?;
        if t.dtype != "F32" {
            return Err(fill("nei pesi {} è {}, serve F32", &[name, &t.dtype]));
        }
        if t.shape != shape {
            return Err(fill("nei pesi {} ha forma {}, serve {}", &[name, &format!("{:?}", t.shape), &format!("{shape:?}")]));
        }
        Ok(t.range.clone())
    }

    /// Tutti i valori del file.
    pub fn values(&self) -> &[f32] {
        let data = &self.bytes[self.base..];
        // SAFETY: ogni sequenza di 4 byte è un `f32` valido; `align_to` pensa all'allineamento.
        let (head, values, _) = unsafe { data.align_to::<f32>() };
        debug_assert!(head.is_empty());
        values
    }

    /// Scambia righe e colonne di una matrice, sul posto (con l'appoggio di una sola copia).
    pub fn transpose(&mut self, range: &Range<usize>, rows: usize, cols: usize) {
        debug_assert_eq!(range.len(), rows * cols);
        let data = &mut self.bytes[self.base..];
        // SAFETY: come in `values`.
        let (_, values, _) = unsafe { data.align_to_mut::<f32>() };
        let to = &mut values[range.clone()];
        let from = to.to_vec();
        // A blocchi: le righe d'arrivo sono lontane fra loro.
        const BLOCK: usize = 16;
        for r0 in (0..rows).step_by(BLOCK) {
            for c0 in (0..cols).step_by(BLOCK) {
                for r in r0..(r0 + BLOCK).min(rows) {
                    for c in c0..(c0 + BLOCK).min(cols) {
                        to[c * rows + r] = from[r * cols + c];
                    }
                }
            }
        }
    }
}

/// Descrizione di un tensore, se è coerente con i byte che ci sono.
fn read_info(info: &Value, data_len: usize) -> Option<Tensor> {
    let number = |v: &Value| v.as_u64().and_then(|n| usize::try_from(n).ok());
    let dtype = info.get("dtype")?.as_str()?.to_string();
    let shape = info.get("shape")?.as_array()?.iter().map(number).collect::<Option<Vec<usize>>>()?;
    let [from, to] = info.get("data_offsets")?.as_array()?.as_slice() else { return None };
    let (from, to) = (number(from)?, number(to)?);
    if from > to || to > data_len {
        return None;
    }
    if dtype == "F32" {
        let size = shape.iter().try_fold(4usize, |n, d| n.checked_mul(*d))?;
        if size != to - from || from % 4 != 0 {
            return None;
        }
    }
    Some(Tensor { dtype, shape, range: from / 4..to / 4 })
}

/// File safetensors costruito a mano, per i test.
#[cfg(test)]
pub fn build(tensors: &[(&str, &[usize], Vec<f32>)]) -> Vec<u8> {
    let (mut header, mut data) = (serde_json::Map::new(), Vec::new());
    for (name, shape, values) in tensors {
        assert_eq!(shape.iter().product::<usize>(), values.len(), "{name}");
        let from = data.len();
        data.extend(values.iter().flat_map(|v| v.to_le_bytes()));
        header.insert(name.to_string(), serde_json::json!({"dtype": "F32", "shape": shape, "data_offsets": [from, data.len()]}));
    }
    raw(&Value::Object(header).to_string(), &data)
}

#[cfg(test)]
pub fn raw(header: &str, data: &[u8]) -> Vec<u8> {
    let mut out = (header.len() as u64).to_le_bytes().to_vec();
    out.extend_from_slice(header.as_bytes());
    out.extend_from_slice(data);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_values_at_any_header_length() {
        for pad in 0..4 {
            let header = format!(
                r#"{{"__metadata__":{{"format":"pt"}},"a":{{"dtype":"F32","shape":[2,3],"data_offsets":[4,28]}},"b":{{"dtype":"F32","shape":[1],"data_offsets":[0,4]}}}}{}"#,
                " ".repeat(pad)
            );
            let data: Vec<u8> = [9.0f32, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0].iter().flat_map(|v| v.to_le_bytes()).collect();
            let mut t = Tensors::parse(raw(&header, &data)).unwrap();
            let a = t.range("a", &[2, 3]).unwrap();
            assert_eq!(&t.values()[a.clone()], [1.0, 2.0, 3.0, 4.0, 5.0, 6.0]);
            t.transpose(&a, 2, 3);
            assert_eq!(&t.values()[a], [1.0, 4.0, 2.0, 5.0, 3.0, 6.0]);
            assert_eq!(&t.values()[t.range("b", &[1]).unwrap()], [9.0]);
            assert_eq!(t.names().count(), 2);
        }
    }

    #[test]
    fn missing_wrong_shape_and_wrong_type_say_which_tensor() {
        let header = r#"{"a":{"dtype":"F32","shape":[2],"data_offsets":[0,8]},"h":{"dtype":"F16","shape":[2],"data_offsets":[8,12]}}"#;
        let t = Tensors::parse(raw(header, &[0; 12])).unwrap();
        assert!(t.range("z", &[2]).unwrap_err().contains('z'));
        assert!(t.range("a", &[3]).unwrap_err().contains("[2]"));
        assert!(t.range("h", &[2]).unwrap_err().contains("F16"));
        assert!(t.has("h") && !t.has("z"));
    }

    #[test]
    fn broken_files_are_errors() {
        let ok = r#"{"a":{"dtype":"F32","shape":[2],"data_offsets":[0,8]}}"#;
        assert!(Tensors::parse(raw(ok, &[0; 8])).is_ok());
        let cases: Vec<(&str, Vec<u8>)> = vec![
            ("vuoto", Vec::new()),
            ("corto", vec![1, 2, 3]),
            ("intestazione più lunga del file", 99u64.to_le_bytes().to_vec()),
            ("lunghezza assurda", u64::MAX.to_le_bytes().to_vec()),
            ("non JSON", raw("{", &[])),
            ("non un oggetto", raw("[1]", &[])),
            ("valori tronchi", raw(ok, &[0; 7])),
            ("forma e byte diversi", raw(r#"{"a":{"dtype":"F32","shape":[3],"data_offsets":[0,8]}}"#, &[0; 8])),
            ("forma che trabocca", raw(r#"{"a":{"dtype":"F32","shape":[9223372036854775807,4],"data_offsets":[0,8]}}"#, &[0; 8])),
            ("intervallo al contrario", raw(r#"{"a":{"dtype":"F32","shape":[0],"data_offsets":[8,0]}}"#, &[0; 8])),
            ("fuori allineamento", raw(r#"{"a":{"dtype":"F32","shape":[1],"data_offsets":[1,5]}}"#, &[0; 8])),
            ("senza posizione", raw(r#"{"a":{"dtype":"F32","shape":[1]}}"#, &[0; 8])),
            ("numero negativo", raw(r#"{"a":{"dtype":"F32","shape":[-1],"data_offsets":[0,8]}}"#, &[0; 8])),
        ];
        for (what, bytes) in cases {
            assert!(Tensors::parse(bytes).is_err(), "{what}");
        }
    }
}
