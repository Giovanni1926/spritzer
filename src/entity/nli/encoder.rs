//! Encoder XLM-RoBERTa e teste di classificazione. Le dimensioni vengono da `config.json`, il tipo
//! di testa dai tensori presenti.
//!
//! Più sequenze si calcolano insieme mettendo i loro token uno dopo l'altro, senza riempitivi: le
//! parti dense lavorano su tutte le righe, l'attenzione su una sequenza alla volta. Il risultato è
//! lo stesso di una sequenza sola, ma i pesi passano dalla memoria una volta.

mod math;

use std::collections::HashMap;
use std::ops::Range;

use serde::Deserialize;

use math::View;

use super::safetensors::Tensors;
use super::{Quality, Scores};
use crate::entity::i18n::{fill, tr_str};

#[derive(Deserialize)]
struct Config {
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
        Ok(c)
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

/// Matrice (ingressi × uscite, per righe) con i suoi termini noti.
struct Dense {
    weight: Range<usize>,
    bias: Range<usize>,
    inputs: usize,
    outputs: usize,
}

struct Norm {
    gain: Range<usize>,
    bias: Range<usize>,
}

struct Layer {
    query: Dense,
    key: Dense,
    value: Dense,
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
}

pub struct Encoder {
    tensors: Tensors,
    config: Config,
    labels: [usize; 3],
    words: Range<usize>,
    positions: Range<usize>,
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
        Ok(Dense { weight, bias, inputs, outputs })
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
        let (h, ffn) = (config.hidden_size, config.intermediate_size);
        let words = r.tensors.range(&format!("{prefix}{WORDS}"), &[config.vocab_size, h])?;
        let positions = r.tensors.range(&format!("{prefix}embeddings.position_embeddings.weight"), &[config.max_position_embeddings, h])?;
        let kind = format!("{prefix}embeddings.token_type_embeddings.weight");
        let kind = if r.tensors.has(&kind) { Some(r.tensors.range(&kind, &[1, h])?) } else { None };
        let norm = r.norm(&format!("{prefix}embeddings.LayerNorm"), h)?;
        let mut layers = Vec::new();
        for i in 0..config.num_hidden_layers {
            let at = format!("{prefix}encoder.layer.{i}.");
            layers.push(Layer {
                query: r.dense(&format!("{at}attention.self.query"), h, h)?,
                key: r.dense(&format!("{at}attention.self.key"), h, h)?,
                value: r.dense(&format!("{at}attention.self.value"), h, h)?,
                attention: r.dense(&format!("{at}attention.output.dense"), h, h)?,
                attention_norm: r.norm(&format!("{at}attention.output.LayerNorm"), h)?,
                widen: r.dense(&format!("{at}intermediate.dense"), h, ffn)?,
                narrow: r.dense(&format!("{at}output.dense"), ffn, h)?,
                output_norm: r.norm(&format!("{at}output.LayerNorm"), h)?,
            });
        }
        let head = if r.tensors.has("head_nli.weight") {
            let prompt = if r.tensors.has("head_prompt.weight") { Some(r.dense("head_prompt", h, 3)?) } else { None };
            Head::Linear { nli: r.dense("head_nli", h, 3)?, prompt }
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

    /// Token al massimo in una sequenza: le posizioni cominciano dopo quella del riempitivo.
    pub fn max_tokens(&self) -> usize {
        self.config.max_position_embeddings - self.config.pad_token_id - 1
    }

    /// `true` se c'è la testa che giudica una frase sola.
    pub fn has_quality(&self) -> bool {
        matches!(self.head, Head::Linear { prompt: Some(_), .. })
    }

    /// Uscite grezze della testa delle coppie, una terna per sequenza.
    pub fn logits(&self, sequences: &[Vec<u32>], s: &mut Scratch) -> Vec<[f32; 3]> {
        self.run(sequences, s);
        let head = |first: &[f32]| match &self.head {
            Head::Tanh { dense, project } => {
                let mut mid = self.apply(dense, first);
                mid.iter_mut().for_each(|v| *v = v.tanh());
                self.apply(project, &mid)
            }
            Head::Linear { nli, .. } => self.apply(nli, first),
        };
        self.first_rows(sequences, s).map(|first| triple(&head(first))).collect()
    }

    /// Probabilità di implicazione, neutro e contraddizione di ogni coppia già divisa in token.
    pub fn scores(&self, sequences: &[Vec<u32>], s: &mut Scratch) -> Vec<Scores> {
        let probabilities = |mut l: [f32; 3]| {
            math::softmax(&mut l, 3);
            let [entailment, neutral, contradiction] = self.labels.map(|i| l[i]);
            Scores { entailment, neutral, contradiction }
        };
        self.logits(sequences, s).into_iter().map(probabilities).collect()
    }

    /// Qualità di ogni frase sola; vuoto se il modello non ha la seconda testa.
    pub fn quality(&self, sequences: &[Vec<u32>], s: &mut Scratch) -> Vec<Quality> {
        let Head::Linear { prompt: Some(prompt), .. } = &self.head else { return Vec::new() };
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
    fn first_rows<'a>(&self, sequences: &'a [Vec<u32>], s: &'a Scratch) -> impl Iterator<Item = &'a [f32]> {
        let h = self.config.hidden_size;
        spans(sequences).map(move |at| &s.x[at.start * h..][..h])
    }

    /// Una densa su una riga sola.
    fn apply(&self, d: &Dense, row: &[f32]) -> Vec<f32> {
        let mut out = Vec::new();
        self.dense(d, 1, row, &mut out);
        out
    }

    fn dense(&self, d: &Dense, rows: usize, x: &[f32], out: &mut Vec<f32>) {
        let values = self.tensors.values();
        out.clear();
        for _ in 0..rows {
            out.extend_from_slice(&values[d.bias.clone()]);
        }
        math::product_added(rows, d.inputs, d.outputs, x, &values[d.weight.clone()], out);
    }

    fn add_and_norm(&self, x: &mut [f32], add: &[f32], norm: &Norm) {
        let values = self.tensors.values();
        math::add_and_norm(x, add, &values[norm.gain.clone()], &values[norm.bias.clone()], self.config.layer_norm_eps);
    }

    /// Calcola tutti i livelli: alla fine `s.x` ha una riga per token.
    fn run(&self, sequences: &[Vec<u32>], s: &mut Scratch) {
        let rows: usize = sequences.iter().map(Vec::len).sum();
        self.embed(sequences, s);
        for layer in &self.layers {
            self.dense(&layer.query, rows, &s.x, &mut s.query);
            self.dense(&layer.key, rows, &s.x, &mut s.key);
            self.dense(&layer.value, rows, &s.x, &mut s.value);
            self.attend(sequences, s);
            self.dense(&layer.attention, rows, &s.mixed, &mut s.out);
            self.add_and_norm(&mut s.x, &s.out, &layer.attention_norm);
            self.dense(&layer.widen, rows, &s.x, &mut s.wide);
            math::gelu(&mut s.wide);
            self.dense(&layer.narrow, rows, &s.wide, &mut s.out);
            self.add_and_norm(&mut s.x, &s.out, &layer.output_norm);
        }
    }

    fn embed(&self, sequences: &[Vec<u32>], s: &mut Scratch) {
        let (values, h) = (self.tensors.values(), self.config.hidden_size);
        let row = |table: &Range<usize>, i: usize| &values[table.start + i * h..][..h];
        s.x.clear();
        s.out.clear();
        for tokens in sequences {
            for (i, id) in tokens.iter().enumerate() {
                s.x.extend_from_slice(row(&self.words, *id as usize));
                s.out.extend_from_slice(row(&self.positions, self.config.pad_token_id + 1 + i));
            }
        }
        if let Some(kind) = &self.kind {
            for line in s.x.chunks_exact_mut(h) {
                line.iter_mut().zip(&values[kind.clone()]).for_each(|(v, k)| *v += k);
            }
        }
        self.add_and_norm(&mut s.x, &s.out, &self.norm);
    }

    /// Attenzione a più teste dentro ogni sequenza: da domande, chiavi e valori a `s.mixed`.
    fn attend(&self, sequences: &[Vec<u32>], s: &mut Scratch) {
        let (h, heads) = (self.config.hidden_size, self.config.num_attention_heads);
        let width = h / heads;
        let scale = 1.0 / (width as f32).sqrt();
        s.mixed.resize(s.value.len(), 0.0);
        for at in spans(sequences) {
            let n = at.len();
            s.attention.resize(n * n, 0.0);
            for head in 0..heads {
                let from = at.start * h + head * width;
                math::product(n, width, n, scale, View::Rows(&s.query[from..], h), View::Columns(&s.key[from..], h), &mut s.attention, n);
                math::softmax(&mut s.attention, n);
                math::product(n, n, width, 1.0, View::Rows(&s.attention, n), View::Rows(&s.value[from..], h), &mut s.mixed[from..], h);
            }
        }
    }
}

fn triple(v: &[f32]) -> [f32; 3] {
    [v[0], v[1], v[2]]
}

/// Righe di ogni sequenza quando i token stanno uno dopo l'altro.
fn spans(sequences: &[Vec<u32>]) -> impl Iterator<Item = Range<usize>> {
    let mut from = 0;
    sequences.iter().map(move |t| {
        let at = from..from + t.len();
        from = at.end;
        at
    })
}
