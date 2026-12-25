//! Il modello intero: tokenizer, encoder e teste. Le frasi arrivano già nella cornice del profilo.

use super::encoder::{Encoder, Scratch};
use super::unigram::Unigram;
use super::{Judgement, Quality, Scores};
use crate::entity::i18n::fill;

pub struct Model {
    tokenizer: Unigram,
    encoder: Encoder,
}

impl Model {
    /// Dal contenuto di `model.safetensors`, `config.json` e `tokenizer.json`. File rovinati,
    /// tensori mancanti o forme diverse da quelle dichiarate sono errori con il motivo.
    pub fn load(weights: Vec<u8>, config: &str, tokenizer: &str) -> Result<Self, String> {
        let mut tokenizer = Unigram::parse(tokenizer)?;
        let encoder = Encoder::load(weights, config)?;
        if tokenizer.vocab_len() > encoder.vocab() {
            return Err(fill("il tokenizer ha {} voci, i pesi {}", &[&tokenizer.vocab_len().to_string(), &encoder.vocab().to_string()]));
        }
        if encoder.max_tokens() < 8 {
            return Err(fill("config.json non valido ({})", &["max_position_embeddings"]));
        }
        tokenizer.limit(encoder.max_tokens());
        Ok(Self { tokenizer, encoder })
    }

    /// Confronto nei due versi di due frasi.
    pub fn compare(&self, a: &str, b: &str, scratch: &mut Scratch) -> Judgement {
        self.judge(&[&self.both_ways(a, b)], scratch).pop().unwrap_or_default()
    }

    /// Confronto di più coppie di [`Model::both_ways`]: tutte nel primo verso, poi nel secondo solo
    /// quelle in dubbio.
    pub fn judge(&self, pairs: &[&[Vec<u32>; 2]], scratch: &mut Scratch) -> Vec<Judgement> {
        let forward: Vec<_> = pairs.iter().map(|p| p[0].as_slice()).collect();
        let mut out: Vec<_> = self.scores(&forward, scratch).into_iter().map(|s| Judgement { forward: s, backward: s }).collect();
        let (doubts, backward): (Vec<_>, Vec<_>) = out.iter_mut().zip(pairs).filter(|(j, _)| j.forward.needs_other_way()).map(|(j, p)| (j, p[1].as_slice())).unzip();
        if !doubts.is_empty() {
            doubts.into_iter().zip(self.scores(&backward, scratch)).for_each(|(j, s)| j.backward = s);
        }
        out
    }

    /// Le due sequenze di un confronto: `a` → `b` e `b` → `a`, lunghe uguali.
    pub fn both_ways(&self, a: &str, b: &str) -> [Vec<u32>; 2] {
        [self.tokenizer.pair(a, b), self.tokenizer.pair(b, a)]
    }

    /// Probabilità di più sequenze insieme (vedi [`super::encoder`]): stessi numeri di una alla
    /// volta, in meno tempo.
    pub fn scores(&self, sequences: &[&[u32]], scratch: &mut Scratch) -> Vec<Scores> {
        self.encoder.scores(sequences, scratch)
    }

    /// `true` se il modello sa giudicare una frase sola ([`Model::quality`]).
    pub fn has_quality(&self) -> bool {
        self.encoder.has_quality()
    }

    /// Qualità di una frase sola; `None` se il modello non ha la seconda testa.
    pub fn quality(&self, text: &str, scratch: &mut Scratch) -> Option<Quality> {
        self.encoder.quality(&[self.tokenizer.single(text).as_slice()], scratch).pop()
    }
}

/// Mini modello per i test: 2 livelli, 8 valori per token, 9 voci di vocabolario. I pesi vengono da
/// una formula, la stessa dello script che ha calcolato i valori attesi con numpy.
#[cfg(test)]
pub mod mini {
    use crate::entity::nli::{safetensors, unigram};

    pub const CONFIG: &str = r#"{"hidden_size": 8, "num_hidden_layers": 2, "num_attention_heads": 2, "intermediate_size": 12,
        "vocab_size": 9, "max_position_embeddings": 16, "pad_token_id": 1, "layer_norm_eps": 1e-05, "hidden_act": "gelu",
        "id2label": {"0": "entailment", "1": "neutral", "2": "contradiction"}}"#;

    pub fn tokenizer() -> String {
        unigram::mini(&[("▁", -5.0), ("▁non", -1.0), ("▁usare", -1.0), ("▁zod", -1.0), (".", -1.0)], 256)
    }

    /// Tensori con la testa attuale o con le due del modello distillato.
    pub fn tensors(distilled: bool) -> Vec<(String, Vec<usize>, Vec<f32>)> {
        let mut out = Vec::new();
        let mut seed = 0;
        let mut add = |name: String, shape: &[usize], plus: f64| {
            seed += 1;
            let values = (0..shape.iter().product::<usize>()).map(|i| (((i * 37 + seed * 101) % 211) as f64 / 211.0 - 0.5 + plus) as f32);
            out.push((name, shape.to_vec(), values.collect()));
        };
        let prefix = if distilled { "encoder." } else { "roberta." };
        add(format!("{prefix}embeddings.word_embeddings.weight"), &[9, 8], 0.0);
        add(format!("{prefix}embeddings.position_embeddings.weight"), &[16, 8], 0.0);
        add(format!("{prefix}embeddings.token_type_embeddings.weight"), &[1, 8], 0.0);
        add(format!("{prefix}embeddings.LayerNorm.weight"), &[8], 1.0);
        add(format!("{prefix}embeddings.LayerNorm.bias"), &[8], 0.0);
        for i in 0..2 {
            for (part, rows, cols) in [
                ("attention.self.query", 8, 8),
                ("attention.self.key", 8, 8),
                ("attention.self.value", 8, 8),
                ("attention.output.dense", 8, 8),
                ("attention.output.LayerNorm", 8, 0),
                ("intermediate.dense", 12, 8),
                ("output.dense", 8, 12),
                ("output.LayerNorm", 8, 0),
            ] {
                let (shape, plus) = if cols == 0 { (vec![rows], 1.0) } else { (vec![rows, cols], 0.0) };
                add(format!("{prefix}encoder.layer.{i}.{part}.weight"), &shape, plus);
                add(format!("{prefix}encoder.layer.{i}.{part}.bias"), &[rows], 0.0);
            }
        }
        for (name, rows) in [("classifier.dense", 8), ("classifier.out_proj", 3), ("head_nli", 3), ("head_prompt", 3)] {
            add(format!("{name}.weight"), &[rows, 8], 0.0);
            add(format!("{name}.bias"), &[rows], 0.0);
        }
        out.retain(|(name, ..)| !name.starts_with(if distilled { "classifier." } else { "head_" }));
        out
    }

    pub fn weights(tensors: &[(String, Vec<usize>, Vec<f32>)]) -> Vec<u8> {
        let all: Vec<_> = tensors.iter().map(|(n, s, v)| (n.as_str(), s.as_slice(), v.clone())).collect();
        safetensors::build(&all)
    }

    /// Mini modello DeBERTa-v2 con i pesi a 4 bit: 2 livelli, 32 valori per token. Valori attesi
    /// calcolati dalla stessa formula con numpy.
    pub const DEBERTA: &str = r#"{"model_type": "deberta-v2", "hidden_size": 32, "num_hidden_layers": 2, "num_attention_heads": 2,
        "intermediate_size": 64, "vocab_size": 9, "max_position_embeddings": 512, "pad_token_id": 0, "layer_norm_eps": 1e-07, "hidden_act": "gelu",
        "position_buckets": 256, "max_relative_positions": -1, "pos_att_type": ["p2c", "c2p"], "share_att_key": true, "position_biased_input": false,
        "pooler_hidden_act": "gelu", "type_vocab_size": 0, "id2label": {"0": "entailment", "1": "neutral", "2": "contradiction"}}"#;

    pub fn deberta_tokenizer() -> String {
        unigram::mini_deberta(&[("▁", -5.0), ("▁non", -1.0), ("▁usare", -1.0), ("▁zod", -1.0), (".", -1.0)], 256)
    }

    /// Nome, tipo, forma e byte.
    pub type Typed = (String, &'static str, Vec<usize>, Vec<u8>);

    pub fn deberta_tensors() -> Vec<Typed> {
        let mut out: Vec<Typed> = Vec::new();
        let mut seed = 0;
        let mut add = |name: String, kind: &'static str, shape: &[usize]| {
            seed += 1;
            let raw = (0..shape.iter().product::<usize>()).map(|i| i * 37 + seed * 101);
            let float = |f: fn(f64) -> f64| raw.clone().flat_map(|r| (f((r % 211) as f64 / 211.0) as f32).to_le_bytes()).collect();
            let (dtype, bytes): (_, Vec<u8>) = match kind {
                "bits" => ("U8", raw.map(|r| (r % 251) as u8).collect()),
                "zero" => ("U8", raw.map(|r| (r % 16) as u8).collect()),
                "small" => ("I8", raw.map(|r| ((r % 255) as i32 - 127) as i8 as u8).collect()),
                "scale" => ("F32", float(|v| 0.002 + v * 0.01)),
                "gain" => ("F32", float(|v| v + 0.5)),
                _ => ("F32", float(|v| v - 0.5)),
            };
            out.push((name, dtype, shape.to_vec(), bytes));
        };
        // I valori a 32 bit stanno per primi: così restano allineati.
        for kind in ["F32", "bytes"] {
            let floats = kind == "F32";
            let mut packed = |name: String, inputs: usize, outputs: usize| match floats {
                true => {
                    add(format!("{name}.bias"), "plain", &[outputs]);
                    add(format!("{name}.scale"), "scale", &[outputs, inputs / 32]);
                }
                false => {
                    add(format!("{name}.weight"), "bits", &[outputs, inputs / 32, 16]);
                    add(format!("{name}.zero"), "zero", &[outputs, inputs / 32]);
                }
            };
            for i in 0..2 {
                let at = format!("encoder.layer.{i}.");
                for (part, inputs, outputs) in [("attention.self.query", 32, 32), ("attention.self.key", 32, 32), ("attention.self.value", 32, 32), ("attention.output.dense", 32, 32), ("intermediate.dense", 32, 64), ("output.dense", 64, 32)] {
                    packed(format!("{at}{part}"), inputs, outputs);
                }
            }
            for i in 0..2 {
                let at = format!("encoder.layer.{i}.");
                for part in ["pos_key", "pos_query"] {
                    match floats {
                        true => add(format!("{at}attention.self.{part}_scale"), "scale", &[2, 512]),
                        false => add(format!("{at}attention.self.{part}"), "small", &[2, 512, 16]),
                    }
                }
                if floats {
                    for part in ["attention.output.LayerNorm", "output.LayerNorm"] {
                        add(format!("{at}{part}.weight"), "gain", &[32]);
                        add(format!("{at}{part}.bias"), "plain", &[32]);
                    }
                }
            }
            if floats {
                add("embeddings.word_embeddings.scale".into(), "scale", &[9]);
                add("embeddings.LayerNorm.weight".into(), "gain", &[32]);
                add("embeddings.LayerNorm.bias".into(), "plain", &[32]);
                for (name, rows) in [("pooler.dense", 32), ("classifier", 3), ("head_prompt", 3)] {
                    add(format!("{name}.weight"), "plain", &[rows, 32]);
                    add(format!("{name}.bias"), "plain", &[rows]);
                }
            } else {
                add("embeddings.word_embeddings.weight".into(), "small", &[9, 32]);
            }
        }
        out
    }

    pub fn deberta_weights(tensors: &[Typed]) -> Vec<u8> {
        let all: Vec<_> = tensors.iter().map(|(n, t, s, b)| (n.as_str(), *t, s.as_slice(), b.clone())).collect();
        safetensors::build_typed(&all)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::nli::safetensors;

    fn load(distilled: bool) -> Model {
        Model::load(mini::weights(&mini::tensors(distilled)), mini::CONFIG, &mini::tokenizer()).unwrap()
    }

    fn close(got: &[f32], want: &[f32]) {
        for (g, w) in got.iter().zip(want) {
            assert!((g - w).abs() < 2e-5, "{got:?} {want:?}");
        }
    }

    #[test]
    fn current_head_matches_numpy() {
        let m = load(false);
        assert_eq!(m.tokenizer.pair("non", "usare zod"), [0, 5, 2, 2, 6, 7, 2]);
        let mut s = Scratch::default();
        let both: [&[u32]; 3] = [&[0, 5, 2, 2, 6, 7, 2], &[0, 6, 7, 2, 2, 5, 2], &[0, 8, 2]];
        let got = m.encoder.logits(&both, &mut s);
        close(&got[0], &[0.457_982, 0.379_084_9, 0.223_238_9]);
        close(&got[1], &[0.603_765_4, 0.319_086, 0.358_520_6]);
        close(&got[2], &[0.472_460_9, 0.515_271_5, -0.005_511_9]);
        // Una alla volta, nello stesso spazio di lavoro, viene lo stesso numero.
        for (ids, want) in both.iter().zip(&got) {
            close(&m.encoder.logits(&[*ids], &mut s)[0], want);
        }
        let j = m.compare("non", "usare zod", &mut s);
        let sum: f32 = [0.457_982f32, 0.379_084_9, 0.223_238_9].iter().map(|v| v.exp()).sum();
        close(&[j.forward.entailment, j.forward.contradiction], &[0.457_982f32.exp() / sum, 0.223_238_9f32.exp() / sum]);
        assert!(j.backward != j.forward);
        assert!(!m.has_quality() && m.quality("non", &mut s).is_none());
    }

    #[test]
    fn distilled_heads_match_numpy() {
        let m = load(true);
        let mut s = Scratch::default();
        let got = m.encoder.logits(&[&[0, 5, 2, 2, 6, 7, 2]], &mut s);
        close(&got[0], &[0.161_724, 0.115_660_7, 1.326_961_3]);
        assert!(m.has_quality());
        let q = m.encoder.quality(&[&[0, 8, 2]], &mut s)[0];
        close(&[q.specific_aspect, q.verifiable_condition, q.hedging], &[0.540_605_5, 0.156_758_5, 0.802_624_3]);
        assert!(m.quality("zod", &mut s).is_some());
        // Senza la seconda testa il modello si carica lo stesso.
        let mut tensors = mini::tensors(true);
        tensors.retain(|(n, ..)| !n.starts_with("head_prompt"));
        let m = Model::load(mini::weights(&tensors), mini::CONFIG, &mini::tokenizer()).unwrap();
        assert!(!m.has_quality());
    }

    #[test]
    fn deberta_matches_numpy() {
        let load = |config: &str, tensors: &[mini::Typed]| Model::load(mini::deberta_weights(tensors), config, &mini::deberta_tokenizer());
        let tensors = mini::deberta_tensors();
        let m = load(mini::DEBERTA, &tensors).unwrap();
        let pair = m.tokenizer.pair("non", "usare zod");
        assert_eq!(pair, [1, 5, 2, 6, 7, 2]);
        // Oltre le 128 distanze esatte.
        let long: Vec<u32> = [1].into_iter().chain((0..198).map(|i| 5 + i % 3)).chain([2]).collect();
        let mut s = Scratch::default();
        let got = m.encoder.logits(&[&pair, &long, &[1, 8, 2]], &mut s);
        close(&got[0], &[-2.657665, 3.553949, -1.395008]);
        close(&got[1], &[-2.629657, 3.493188, -1.369972]);
        close(&got[2], &[-2.669346, 3.540995, -1.396743]);
        close(&m.encoder.logits(&[&long], &mut s)[0], &got[1]);
        assert!(m.has_quality());
        let sigmoid = |v: f32| 1.0 / (1.0 + (-v).exp());
        let q = m.encoder.quality(&[&[1, 8, 2]], &mut s)[0];
        close(&[q.specific_aspect, q.verifiable_condition, q.hedging], &[-0.220273, -4.594151, 7.362597].map(sigmoid));
        assert!(m.compare(&"non usare ".repeat(200), &"zod ".repeat(500), &mut s).forward.neutral.is_finite());
        // La seconda testa è facoltativa, il resto no; le varianti non previste si rifiutano.
        let without = |name: &str| tensors.iter().filter(|(n, ..)| !n.starts_with(name)).cloned().collect::<Vec<_>>();
        assert!(!load(mini::DEBERTA, &without("head_prompt")).unwrap().has_quality());
        for missing in ["encoder.layer.1.attention.self.pos_key_scale", "encoder.layer.0.output.dense.zero", "embeddings.word_embeddings.scale", "pooler.dense.weight"] {
            assert!(load(mini::DEBERTA, &without(missing)).err().unwrap().contains(missing), "{missing}");
        }
        for (from, to) in [
            (r#""p2c", "c2p""#, r#""p2c""#),
            (r#""share_att_key": true"#, r#""share_att_key": false"#),
            (r#""position_buckets": 256"#, r#""position_buckets": -1"#),
            (r#""position_buckets": 256"#, r#""position_buckets": 128"#),
            (r#""max_relative_positions": -1"#, r#""max_relative_positions": 64"#),
            (r#""hidden_size": 32"#, r#""hidden_size": 16"#),
            (r#""pooler_hidden_act": "gelu""#, r#""pooler_hidden_act": "tanh""#),
            (r#""model_type": "deberta-v2""#, r#""model_type": "xlm-roberta""#),
        ] {
            let config = mini::DEBERTA.replace(from, to);
            assert_ne!(config, mini::DEBERTA);
            assert!(load(&config, &tensors).is_err(), "{to}");
        }
    }

    #[test]
    fn label_names_decide_the_order() {
        let swapped = mini::CONFIG.replace(r#""0": "entailment""#, r#""0": "CONTRADICTION""#).replace(r#""2": "contradiction""#, r#""2": "Entailment""#);
        let weights = || mini::weights(&mini::tensors(false));
        let (a, b) = (Model::load(weights(), mini::CONFIG, &mini::tokenizer()).unwrap(), Model::load(weights(), &swapped, &mini::tokenizer()).unwrap());
        let mut s = Scratch::default();
        let (a, b) = (a.compare("non", "zod", &mut s), b.compare("non", "zod", &mut s));
        assert_eq!((a.forward.entailment, a.forward.neutral), (b.forward.contradiction, b.forward.neutral));
    }

    #[test]
    fn long_and_empty_texts_stay_in_the_positions() {
        // 16 posizioni, le prime due riservate: 14 token al massimo.
        let m = load(false);
        let mut s = Scratch::default();
        let j = m.compare(&"non usare ".repeat(50), &"zod ".repeat(500), &mut s);
        assert!(j.forward.entailment.is_finite() && j.max_contradiction() > 0.0);
        assert!(m.compare("", "", &mut s).forward.neutral.is_finite());
        assert!(m.compare("日本語 🙂", "zod", &mut s).forward.neutral.is_finite());
    }

    #[test]
    fn broken_models_are_errors_with_a_reason() {
        let tokenizer = mini::tokenizer();
        let whole = mini::tensors(false);
        for missing in ["roberta.embeddings.word_embeddings.weight", "roberta.encoder.layer.1.output.dense.bias", "classifier.out_proj.weight"] {
            let mut tensors = whole.clone();
            tensors.retain(|(n, ..)| n != missing);
            let err = Model::load(mini::weights(&tensors), mini::CONFIG, &tokenizer).err().unwrap();
            assert!(err.contains(missing.trim_start_matches("roberta.")), "{err}");
        }
        let weights = mini::weights(&whole);
        for (from, to) in [
            (r#""hidden_size": 8"#, r#""hidden_size": 16"#),
            (r#""hidden_size": 8"#, r#""hidden_size": 0"#),
            (r#""num_attention_heads": 2"#, r#""num_attention_heads": 3"#),
            (r#""num_hidden_layers": 2"#, r#""num_hidden_layers": 3"#),
            (r#""intermediate_size": 12"#, r#""intermediate_size": 4294967296"#),
            (r#""gelu""#, r#""relu""#),
        ] {
            let config = mini::CONFIG.replace(from, to);
            assert_ne!(config, mini::CONFIG);
            assert!(Model::load(weights.clone(), &config, &tokenizer).is_err(), "{to}");
        }
        assert!(Model::load(weights.clone(), "", &tokenizer).is_err());
        assert!(Model::load(weights.clone(), mini::CONFIG, "").is_err());
        assert!(Model::load(weights[..weights.len() - 5].to_vec(), mini::CONFIG, &tokenizer).is_err());
        assert!(Model::load(safetensors::raw("{}", &[]), mini::CONFIG, &tokenizer).is_err());
        // Più voci nel tokenizer che righe nei pesi.
        let more = crate::entity::nli::unigram::mini(&[("▁a", -1.0), ("▁b", -1.0), ("▁c", -1.0), ("▁d", -1.0), ("▁e", -1.0), ("▁f", -1.0)], 256);
        assert!(Model::load(weights, mini::CONFIG, &more).is_err());
    }

    #[derive(serde::Deserialize)]
    struct Pair {
        a: String,
        b: String,
        ids: Vec<u32>,
        #[serde(default)]
        logits: Vec<f32>,
    }

    #[derive(serde::Deserialize)]
    struct Single {
        a: String,
        ids: Vec<u32>,
        /// Uscite prima della sigmoide.
        logits: Vec<f32>,
    }

    /// Confronto con ONNX Runtime sui pesi veri: token uguali e uscite entro un millesimo.
    ///
    /// `SPRITZER_NLI_DIR` è la cartella scritta da `scripts/convert-nli.py`; `SPRITZER_NLI_PAIRS`
    /// un altro file di coppie al posto di quello del repository. Da lanciare in release:
    /// `cargo test --release --lib -- nli::model --ignored --nocapture`
    #[test]
    #[ignore = "servono i pesi veri (SPRITZER_NLI_DIR)"]
    fn matches_onnx_runtime() {
        let dir = std::path::PathBuf::from(std::env::var("SPRITZER_NLI_DIR").expect("SPRITZER_NLI_DIR"));
        let read = |name: &str| std::fs::read_to_string(dir.join(name)).unwrap();
        // Frasi sole per la seconda testa, se la cartella le ha: `quality_parity_v6.json`.
        let single = std::fs::read_dir(&dir).unwrap().flatten().map(|e| e.path()).find(|p| p.file_name().is_some_and(|n| n.to_string_lossy().starts_with("quality_parity")));
        let single: Vec<Single> = single.map(|p| serde_json::from_str(&std::fs::read_to_string(p).unwrap()).unwrap()).unwrap_or_default();
        let started = std::time::Instant::now();
        let m = Model::load(std::fs::read(dir.join("model.safetensors")).unwrap(), &read("config.json"), &read("tokenizer.json")).unwrap();
        println!("caricamento {} ms", started.elapsed().as_millis());
        let pairs = std::env::var("SPRITZER_NLI_PAIRS").unwrap_or_else(|_| concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/prose/nli_parity.json").into());
        let pairs: Vec<Pair> = serde_json::from_str(&std::fs::read_to_string(pairs).unwrap()).unwrap();
        let mut s = Scratch::default();
        let (mut worst, mut wrong, mut cut, mut measured) = (0f32, 0, 0, 0);
        for p in &pairs {
            let mut ids = m.tokenizer.pair(&p.a, &p.b);
            if ids != p.ids && p.ids.last() != Some(&2) {
                // Riferimento tagliato da `transformers.js`, senza chiusura.
                ids = m.tokenizer.pair_cut(&p.a, &p.b);
                cut += 1;
            }
            if ids != p.ids {
                wrong += 1;
                println!("token diversi: {:?} | {:?}\n  qui  {ids:?}\n  onnx {:?}", p.a, p.b, p.ids);
            }
            if !p.logits.is_empty() {
                measured += 1;
                let got = m.encoder.logits(&[&p.ids], &mut s)[0];
                worst = got.iter().zip(&p.logits).fold(worst, |w, (g, l)| w.max((g - l).abs()));
            }
        }
        println!("{} coppie ({cut} con il taglio di transformers.js), token diversi {wrong}, uscite confrontate {measured}, scarto massimo {worst:e}", pairs.len());
        let mut worst_single = 0f32;
        for p in &single {
            wrong += (m.tokenizer.single(&p.a) != p.ids) as usize;
            let q = m.encoder.quality(&[&p.ids], &mut s)[0];
            let got = [q.specific_aspect, q.verifiable_condition, q.hedging];
            worst_single = got.iter().zip(&p.logits).fold(worst_single, |w, (g, l)| w.max((g - 1.0 / (1.0 + (-l).exp())).abs()));
        }
        println!("{} frasi sole, seconda testa: {}, scarto massimo {worst_single:e}", single.len(), m.has_quality());
        let pairs = &pairs[..pairs.len().min(60)];
        let tokens: usize = pairs.iter().map(|p| p.ids.len()).sum();
        for (name, size) in [("una alla volta", 1), ("due insieme", 2), ("otto insieme", 8)] {
            let batches: Vec<Vec<&[u32]>> = pairs.chunks(size).map(|c| c.iter().map(|p| p.ids.as_slice()).collect()).collect();
            let best = (0..3).map(|_| {
                let started = std::time::Instant::now();
                batches.iter().for_each(|b| drop(m.encoder.logits(b, &mut s)));
                started.elapsed().as_secs_f64() * 1000.0 / pairs.len() as f64
            });
            let best = best.fold(f64::MAX, f64::min);
            println!("{name}: {best:.2} ms per direzione ({} token in media)", tokens / pairs.len());
        }
        let started = std::time::Instant::now();
        pairs.iter().for_each(|p| drop(m.tokenizer.pair(&p.a, &p.b)));
        println!("tokenizer: {:.1} µs per coppia", started.elapsed().as_secs_f64() * 1e6 / pairs.len() as f64);
        assert_eq!(wrong, 0);
        assert!(worst < 1e-3 && worst_single < 1e-3);
    }
}
