//! Encoder XLM-RoBERTa e DeBERTa-v2 con le teste di classificazione. Architettura e dimensioni
//! vengono da `config.json`, il tipo di testa di XLM-RoBERTa dai tensori presenti.
//!
//! I livelli sono gli stessi. DeBERTa-v2 non ha posizioni assolute: ogni attenzione somma ai
//! punteggi due tabelle di distanze fra i token. I suoi pesi densi sono a 4 bit ([`packed`]).
//!
//! Più sequenze si calcolano insieme mettendo i loro token uno dopo l'altro, senza riempitivi: le
//! parti dense lavorano su tutte le righe, l'attenzione su una sequenza alla volta. Il risultato è
//! lo stesso di una sequenza sola, ma i pesi passano dalla memoria una volta.

mod math;
mod packed;

use std::collections::HashMap;
use std::ops::Range;

use serde::Deserialize;

use math::View;

use packed::{BYTES, GROUP, Packed};

use super::safetensors::Tensors;
use super::{Quality, Scores};
use crate::entity::i18n::{fill, tr_str};

#[derive(Deserialize)]
struct Config {
    #[serde(default)]
    model_type: String,
    hidden_size: usize,
    num_hidden_layers: usize,
    num_attention_heads: usize,
    intermediate_size: usize,
    vocab_size: usize,
    max_position_embeddings: usize,
    #[serde(default = "default_pad")]
    pad_token_id: usize,
    #[serde(default = "default_eps")]
    layer_norm_eps: f32,
    #[serde(default = "default_act")]
    hidden_act: String,
    #[serde(default)]
    position_embedding_type: Option<String>,
    #[serde(default)]
    id2label: HashMap<String, String>,
    /// Solo DeBERTa-v2: scalini delle distanze in ogni verso.
    #[serde(default)]
    position_buckets: i64,
    #[serde(default = "default_far")]
    max_relative_positions: i64,
    #[serde(default)]
    pos_att_type: Vec<String>,
    #[serde(default)]
    share_att_key: bool,
    #[serde(default)]
    position_biased_input: bool,
    #[serde(default = "default_act")]
    pooler_hidden_act: String,
}

fn default_far() -> i64 {
    -1
}

fn default_pad() -> usize {
    1
}

fn default_eps() -> f32 {
    1e-5
}

fn default_act() -> String {
    "gelu".into()
}

impl Config {
    fn parse(json: &str) -> Result<Self, String> {
        let bad = |why: &str| fill("config.json non valido ({})", &[tr_str(why)]);
        let c: Config = serde_json::from_str(json).map_err(|e| bad(&e.to_string()))?;
        if c.hidden_act != "gelu" {
            return Err(bad(&c.hidden_act));
        }
        if c.position_embedding_type.as_deref().is_some_and(|t| t != "absolute") {
            return Err(bad("position_embedding_type"));
        }
        let sizes = [c.hidden_size, c.num_hidden_layers, c.num_attention_heads, c.intermediate_size, c.vocab_size, c.max_position_embeddings];
        // Il tetto evita prodotti che traboccano; le forme vere le controllano i pesi.
        if sizes.iter().any(|n| *n == 0 || *n > 1 << 24) || c.hidden_size % c.num_attention_heads != 0 || c.pad_token_id >= c.max_position_embeddings {
            return Err(bad("dimensioni"));
        }
        if c.is_deberta() {
            c.check_deberta().map_err(bad)?;
        }
        Ok(c)
    }

    fn is_deberta(&self) -> bool {
        self.model_type == "deberta-v2"
    }

    /// Le varianti di DeBERTa-v2 che il calcolo non prevede si rifiutano, invece di dare numeri
    /// sbagliati.
    fn check_deberta(&self) -> Result<(), &'static str> {
        let both = ["p2c", "c2p"].iter().all(|t| self.pos_att_type.iter().any(|p| p == t));
        if !both || !self.share_att_key || self.position_biased_input {
            return Err("pos_att_type");
        }
        if self.pooler_hidden_act != "gelu" {
            return Err("pooler_hidden_act");
        }
        let far = self.max_position_embeddings as i64;
        if ![-1, far].contains(&self.max_relative_positions) || self.position_buckets < 4 || self.position_buckets / 2 >= far - 1 {
            return Err("position_buckets");
        }
        if self.hidden_size % GROUP != 0 || self.intermediate_size % GROUP != 0 {
            return Err("dimensioni");
        }
        Ok(())
    }

    /// Posto di implicazione, neutro e contraddizione fra le uscite; senza nomi, in quest'ordine.
    fn labels(&self) -> [usize; 3] {
        let find = |part: &str| self.id2label.iter().find(|(_, v)| v.to_lowercase().contains(part)).and_then(|(k, _)| k.parse::<usize>().ok()).filter(|i| *i < 3);
        match (find("entail"), find("neutral"), find("contradict")) {
            (Some(e), Some(n), Some(c)) if e != n && n != c && e != c => [e, n, c],
            _ => [0, 1, 2],
        }
    }
}

enum Weight {
    /// Ingressi × uscite, per righe, a 32 bit.
    Full(Range<usize>),
    /// Uscite × ingressi, a 4 bit: byte, scale e zeri.
    Packed { weight: Range<usize>, scale: Range<usize>, zero: Range<usize> },
}

/// Matrice con i suoi termini noti.
struct Dense {
    weight: Weight,
    bias: Range<usize>,
    inputs: usize,
    outputs: usize,
}

struct Norm {
    gain: Range<usize>,
    bias: Range<usize>,
}

/// Tabella a 8 bit con una scala per riga.
struct Table {
    rows: Range<usize>,
    scale: Range<usize>,
}

enum Words {
    Full(Range<usize>),
    Small(Table),
}

/// Distanze fra token di DeBERTa-v2: una riga per testa e scalino.
struct Distances {
    key: Table,
    query: Table,
}

struct Layer {
    query: Dense,
    key: Dense,
    value: Dense,
    distances: Option<Distances>,
    attention: Dense,
    attention_norm: Norm,
    widen: Dense,
    narrow: Dense,
    output_norm: Norm,
}

enum Head {
    /// Densa, tangente iperbolica e proiezione (`classifier.*`).
    Tanh { dense: Dense, project: Dense },
    /// Lineari dirette del modello distillato: coppie e, se c'è, qualità di una frase sola.
    Linear { nli: Dense, prompt: Option<Dense> },
    /// DeBERTa-v2: densa, GELU e proiezione, con la stessa seconda testa facoltativa.
    Gelu { dense: Dense, project: Dense, prompt: Option<Dense> },
}

/// Vettori di lavoro riusati da un calcolo all'altro.
#[derive(Default)]
pub struct Scratch {
    x: Vec<f32>,
    query: Vec<f32>,
    key: Vec<f32>,
    value: Vec<f32>,
    mixed: Vec<f32>,
    out: Vec<f32>,
    wide: Vec<f32>,
    attention: Vec<f32>,
    /// Pesi a 4 bit aperti.
    open: Vec<f32>,
    /// Righe delle distanze di una testa e punteggi di ogni token con ogni distanza.
    table: Vec<f32>,
    near: Vec<f32>,
}

pub struct Encoder {
    tensors: Tensors,
    config: Config,
    labels: [usize; 3],
    words: Words,
    /// Posizioni assolute, solo in XLM-RoBERTa.
    positions: Option<Range<usize>>,
    /// Vettore del tipo di token (uno solo), se il modello ce l'ha.
    kind: Option<Range<usize>>,
    norm: Norm,
    layers: Vec<Layer>,
    head: Head,
}

/// Legge i tensori per nome; i pesi densi girano da uscite × ingressi (come sono nel file) a
/// ingressi × uscite, il verso in cui il prodotto li percorre in fila.
struct Reader {
    tensors: Tensors,
}

impl Reader {
    fn dense(&mut self, name: &str, inputs: usize, outputs: usize) -> Result<Dense, String> {
        let weight = self.tensors.range(&format!("{name}.weight"), &[outputs, inputs])?;
        let bias = self.tensors.range(&format!("{name}.bias"), &[outputs])?;
        self.tensors.transpose(&weight, outputs, inputs);
        Ok(Dense { weight: Weight::Full(weight), bias, inputs, outputs })
    }

    fn packed(&self, name: &str, inputs: usize, outputs: usize) -> Result<Dense, String> {
        let groups = inputs / GROUP;
        let weight = Weight::Packed {
            weight: self.tensors.byte_range(&format!("{name}.weight"), &[outputs, groups, BYTES])?,
            scale: self.tensors.range(&format!("{name}.scale"), &[outputs, groups])?,
            zero: self.tensors.byte_range(&format!("{name}.zero"), &[outputs, groups])?,
        };
        Ok(Dense { weight, bias: self.tensors.range(&format!("{name}.bias"), &[outputs])?, inputs, outputs })
    }

    fn table(&self, rows: &str, scale: &str, shape: &[usize]) -> Result<Table, String> {
        Ok(Table { rows: self.tensors.signed_range(rows, shape)?, scale: self.tensors.range(scale, &shape[..shape.len() - 1])? })
    }

    /// Seconda testa, se c'è.
    fn prompt(&mut self, h: usize) -> Result<Option<Dense>, String> {
        self.tensors.has("head_prompt.weight").then(|| self.dense("head_prompt", h, 3)).transpose()
    }

    fn norm(&self, name: &str, width: usize) -> Result<Norm, String> {
        Ok(Norm { gain: self.tensors.range(&format!("{name}.weight"), &[width])?, bias: self.tensors.range(&format!("{name}.bias"), &[width])? })
    }
}

impl Encoder {
    pub fn load(weights: Vec<u8>, config: &str) -> Result<Self, String> {
        const WORDS: &str = "embeddings.word_embeddings.weight";
        let config = Config::parse(config)?;
        let mut r = Reader { tensors: Tensors::parse(weights)? };
        // `roberta.`, `encoder.` o niente, secondo chi ha salvato il modello.
        let prefix = r.tensors.names().find_map(|n| n.strip_suffix(WORDS)).unwrap_or_default().to_string();
        let (h, ffn, deberta) = (config.hidden_size, config.intermediate_size, config.is_deberta());
        let shape = [config.vocab_size, h];
        let words = match deberta {
            true => Words::Small(r.table(&format!("{prefix}{WORDS}"), &format!("{prefix}embeddings.word_embeddings.scale"), &shape)?),
            false => Words::Full(r.tensors.range(&format!("{prefix}{WORDS}"), &shape)?),
        };
        let positions = match deberta {
            true => None,
            false => Some(r.tensors.range(&format!("{prefix}embeddings.position_embeddings.weight"), &[config.max_position_embeddings, h])?),
        };
        let kind = format!("{prefix}embeddings.token_type_embeddings.weight");
        let kind = if r.tensors.has(&kind) { Some(r.tensors.range(&kind, &[1, h])?) } else { None };
        let norm = r.norm(&format!("{prefix}embeddings.LayerNorm"), h)?;
        let mut layers = Vec::new();
        for i in 0..config.num_hidden_layers {
            let at = format!("{prefix}encoder.layer.{i}.");
            let distances = |part: &str| {
                let name = format!("{at}attention.self.{part}");
                let heads = config.num_attention_heads;
                r.table(&name, &format!("{name}_scale"), &[heads, 2 * config.position_buckets as usize, h / heads])
            };
            let distances = if deberta { Some(Distances { key: distances("pos_key")?, query: distances("pos_query")? }) } else { None };
            let mut dense = |part: &str, inputs, outputs| {
                let name = format!("{at}{part}");
                if deberta { r.packed(&name, inputs, outputs) } else { r.dense(&name, inputs, outputs) }
            };
            layers.push(Layer {
                query: dense("attention.self.query", h, h)?,
                key: dense("attention.self.key", h, h)?,
                value: dense("attention.self.value", h, h)?,
                distances,
                attention: dense("attention.output.dense", h, h)?,
                widen: dense("intermediate.dense", h, ffn)?,
                narrow: dense("output.dense", ffn, h)?,
                attention_norm: r.norm(&format!("{at}attention.output.LayerNorm"), h)?,
                output_norm: r.norm(&format!("{at}output.LayerNorm"), h)?,
            });
        }
        let head = if deberta {
            Head::Gelu { dense: r.dense("pooler.dense", h, h)?, project: r.dense("classifier", h, 3)?, prompt: r.prompt(h)? }
        } else if r.tensors.has("head_nli.weight") {
            Head::Linear { nli: r.dense("head_nli", h, 3)?, prompt: r.prompt(h)? }
        } else {
            Head::Tanh { dense: r.dense("classifier.dense", h, h)?, project: r.dense("classifier.out_proj", h, 3)? }
        };
        let labels = config.labels();
        Ok(Self { tensors: r.tensors, config, labels, words, positions, kind, norm, layers, head })
    }

    /// Voci del vocabolario dei pesi.
    pub fn vocab(&self) -> usize {
        self.config.vocab_size
    }

    /// Token al massimo in una sequenza. In XLM-RoBERTa le posizioni cominciano dopo quella del
    /// riempitivo.
    pub fn max_tokens(&self) -> usize {
        self.config.max_position_embeddings - self.positions.as_ref().map_or(0, |_| self.config.pad_token_id + 1)
    }

    /// `true` se c'è la testa che giudica una frase sola.
    pub fn has_quality(&self) -> bool {
        self.prompt().is_some()
    }

    fn prompt(&self) -> Option<&Dense> {
        match &self.head {
            Head::Linear { prompt, .. } | Head::Gelu { prompt, .. } => prompt.as_ref(),
            Head::Tanh { .. } => None,
        }
    }

    /// Uscite grezze della testa delle coppie, una terna per sequenza.
    pub fn logits(&self, sequences: &[&[u32]], s: &mut Scratch) -> Vec<[f32; 3]> {
        self.run(sequences, s);
        let head = |first: &[f32]| match &self.head {
            Head::Tanh { dense, project } => {
                let mut mid = self.apply(dense, first);
                mid.iter_mut().for_each(|v| *v = v.tanh());
                self.apply(project, &mid)
            }
            Head::Linear { nli, .. } => self.apply(nli, first),
            Head::Gelu { dense, project, .. } => {
                let mut mid = self.apply(dense, first);
                math::gelu(&mut mid);
                self.apply(project, &mid)
            }
        };
        self.first_rows(sequences, s).map(|first| triple(&head(first))).collect()
    }

    /// Probabilità di implicazione, neutro e contraddizione di ogni coppia già divisa in token.
    pub fn scores(&self, sequences: &[&[u32]], s: &mut Scratch) -> Vec<Scores> {
        let probabilities = |mut l: [f32; 3]| {
            math::softmax(&mut l, 3);
            let [entailment, neutral, contradiction] = self.labels.map(|i| l[i]);
            Scores { entailment, neutral, contradiction }
        };
        self.logits(sequences, s).into_iter().map(probabilities).collect()
    }

    /// Qualità di ogni frase sola; vuoto se il modello non ha la seconda testa.
    pub fn quality(&self, sequences: &[&[u32]], s: &mut Scratch) -> Vec<Quality> {
        let Some(prompt) = self.prompt() else { return Vec::new() };
        self.run(sequences, s);
        let sigmoid = |v: f32| 1.0 / (1.0 + (-v).exp());
        self.first_rows(sequences, s)
            .map(|first| {
                let [specific_aspect, verifiable_condition, hedging] = triple(&self.apply(prompt, first)).map(sigmoid);
                Quality { specific_aspect, verifiable_condition, hedging }
            })
            .collect()
    }

    /// Riga del primo token di ogni sequenza dopo l'ultimo livello.
    fn first_rows<'a>(&self, sequences: &'a [&'a [u32]], s: &'a Scratch) -> impl Iterator<Item = &'a [f32]> {
        let h = self.config.hidden_size;
        spans(sequences).map(move |at| &s.x[at.start * h..][..h])
    }

    /// Una densa su una riga sola.
    fn apply(&self, d: &Dense, row: &[f32]) -> Vec<f32> {
        let mut out = Vec::new();
        self.dense(d, 1, row, &mut out, &mut Vec::new());
        out
    }

    fn dense(&self, d: &Dense, rows: usize, x: &[f32], out: &mut Vec<f32>, open: &mut Vec<f32>) {
        let values = self.tensors.values();
        out.clear();
        for _ in 0..rows {
            out.extend_from_slice(&values[d.bias.clone()]);
        }
        match &d.weight {
            Weight::Full(weight) => math::product_added(rows, d.inputs, d.outputs, x, &values[weight.clone()], out),
            Weight::Packed { weight, scale, zero } => {
                let bytes = self.tensors.bytes();
                let packed = Packed { weight: &bytes[weight.clone()], scale: &values[scale.clone()], zero: &bytes[zero.clone()] };
                packed::product_added(packed, rows, d.inputs, d.outputs, x, out, open);
            }
        }
    }

    fn add_and_norm(&self, x: &mut [f32], add: &[f32], norm: &Norm) {
        let values = self.tensors.values();
        math::add_and_norm(x, add, &values[norm.gain.clone()], &values[norm.bias.clone()], self.config.layer_norm_eps);
    }

    /// Calcola tutti i livelli: alla fine `s.x` ha una riga per token.
    fn run(&self, sequences: &[&[u32]], s: &mut Scratch) {
        let rows: usize = sequences.iter().map(|t| t.len()).sum();
        self.embed(sequences, s);
        for layer in &self.layers {
            self.dense(&layer.query, rows, &s.x, &mut s.query, &mut s.open);
            self.dense(&layer.key, rows, &s.x, &mut s.key, &mut s.open);
            self.dense(&layer.value, rows, &s.x, &mut s.value, &mut s.open);
            self.attend(layer, sequences, s);
            self.dense(&layer.attention, rows, &s.mixed, &mut s.out, &mut s.open);
            self.add_and_norm(&mut s.x, &s.out, &layer.attention_norm);
            self.dense(&layer.widen, rows, &s.x, &mut s.wide, &mut s.open);
            math::gelu(&mut s.wide);
            self.dense(&layer.narrow, rows, &s.wide, &mut s.out, &mut s.open);
            self.add_and_norm(&mut s.x, &s.out, &layer.output_norm);
        }
    }

    fn embed(&self, sequences: &[&[u32]], s: &mut Scratch) {
        let (values, h) = (self.tensors.values(), self.config.hidden_size);
        let row = |table: &Range<usize>, i: usize| &values[table.start + i * h..][..h];
        s.x.clear();
        s.out.clear();
        for tokens in sequences {
            for (i, id) in tokens.iter().enumerate() {
                match &self.words {
                    Words::Full(words) => s.x.extend_from_slice(row(words, *id as usize)),
                    Words::Small(words) => s.x.extend(self.table_row(words, *id as usize, h)),
                }
                if let Some(positions) = &self.positions {
                    s.out.extend_from_slice(row(positions, self.config.pad_token_id + 1 + i));
                }
            }
        }
        if let Some(kind) = &self.kind {
            for line in s.x.chunks_exact_mut(h) {
                line.iter_mut().zip(&values[kind.clone()]).for_each(|(v, k)| *v += k);
            }
        }
        s.out.resize(s.x.len(), 0.0);
        self.add_and_norm(&mut s.x, &s.out, &self.norm);
    }

    /// Riga `i` di una tabella a 8 bit.
    fn table_row(&self, table: &Table, i: usize, width: usize) -> impl Iterator<Item = f32> {
        let scale = self.tensors.values()[table.scale.clone()][i];
        self.tensors.signed()[table.rows.start + i * width..][..width].iter().map(move |v| *v as f32 * scale)
    }

    /// Attenzione a più teste dentro ogni sequenza: da domande, chiavi e valori a `s.mixed`.
    fn attend(&self, layer: &Layer, sequences: &[&[u32]], s: &mut Scratch) {
        let (h, heads) = (self.config.hidden_size, self.config.num_attention_heads);
        let width = h / heads;
        // Con le distanze i punteggi sono la somma di tre prodotti.
        let terms = if layer.distances.is_some() { 3 } else { 1 };
        let scale = 1.0 / ((terms * width) as f32).sqrt();
        s.mixed.resize(s.value.len(), 0.0);
        for at in spans(sequences) {
            let n = at.len();
            s.attention.resize(n * n, 0.0);
            for head in 0..heads {
                let from = at.start * h + head * width;
                math::product(n, width, n, scale, View::Rows(&s.query[from..], h), View::Columns(&s.key[from..], h), &mut s.attention, n);
                if let Some(distances) = &layer.distances {
                    self.add_distances(distances, head, from, n, scale, s);
                }
                math::softmax(&mut s.attention, n);
                math::product(n, n, width, 1.0, View::Rows(&s.attention, n), View::Rows(&s.value[from..], h), &mut s.mixed[from..], h);
            }
        }
    }
}

impl Encoder {
    /// Somma a `s.attention` quanto conta la distanza fra i token: la domanda di `i` con la chiave
    /// della distanza `i - j` e la chiave di `j` con la domanda della stessa distanza.
    fn add_distances(&self, d: &Distances, head: usize, from: usize, n: usize, scale: f32, s: &mut Scratch) {
        let h = self.config.hidden_size;
        let width = h / self.config.num_attention_heads;
        let center = self.config.position_buckets as usize;
        // Le distanze possibili, da 1 - n a n - 1.
        let count = 2 * n - 1;
        s.near.resize(n * count, 0.0);
        for (table, by_row) in [(&d.key, true), (&d.query, false)] {
            s.table.clear();
            for distance in 1 - n as isize..n as isize {
                let step = distance_step(distance, center / 2, self.config.max_position_embeddings);
                s.table.extend(self.table_row(table, head * 2 * center + center.saturating_add_signed(step), width));
            }
            let source = if by_row { &s.query } else { &s.key };
            math::product(n, width, count, scale, View::Rows(&source[from..], h), View::Columns(&s.table, width), &mut s.near, count);
            for (i, line) in s.attention.chunks_exact_mut(n).enumerate() {
                for (j, v) in line.iter_mut().enumerate() {
                    *v += s.near[if by_row { i } else { j } * count + n - 1 + i - j];
                }
            }
        }
    }
}

/// Scalino di una distanza: esatta fino a `exact`, poi sempre più larga fino a `positions`.
fn distance_step(distance: isize, exact: usize, positions: usize) -> isize {
    let far = distance.unsigned_abs();
    if far <= exact {
        return distance;
    }
    let ratio = (far as f64 / exact as f64).ln() / ((positions - 1) as f64 / exact as f64).ln();
    // Oltre la distanza prevista si resta sull'ultimo scalino, che ha ancora una riga.
    (exact + (ratio * (exact - 1) as f64).ceil() as usize).min(2 * exact - 1) as isize * distance.signum()
}

fn triple(v: &[f32]) -> [f32; 3] {
    [v[0], v[1], v[2]]
}

/// Righe di ogni sequenza quando i token stanno uno dopo l'altro.
fn spans(sequences: &[&[u32]]) -> impl Iterator<Item = Range<usize>> {
    let mut from = 0;
    sequences.iter().map(move |t| {
        let at = from..from + t.len();
        from = at.end;
        at
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Valori di `step` in `riferimento.py` (128 distanze esatte, 512 posizioni).
    #[test]
    fn far_distances_share_a_step() {
        for (distance, want) in [(0, 0), (1, 1), (128, 128), (129, 129), (130, 130), (200, 169), (255, 192), (400, 233), (510, 255), (511, 255)] {
            assert_eq!(distance_step(distance, 128, 512), want, "{distance}");
            assert_eq!(distance_step(-distance, 128, 512), -want, "-{distance}");
        }
        assert_eq!(distance_step(100_000, 128, 512), 255);
    }
}
