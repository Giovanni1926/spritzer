//! Tokenizer Unigram (SentencePiece) letto da `tokenizer.json`: normalizzazione con la tabella del
//! modello, parole con `▁` davanti, poi la divisione in pezzi di punteggio più alto (Viterbi).
//! Dà gli stessi numeri della libreria `tokenizers` di Hugging Face.
//!
//! I segni speciali attorno alle frasi (`<s> a </s></s> b </s>`, `[CLS] a [SEP] b [SEP]`) vengono
//! da `post_processor`.
//!
//! Una differenza voluta: `</s>`, `<mask>` o `[SEP]` scritti nel testo restano testo. Lì sono HTML o
//! esempi di chi scrive, e come segni speciali romperebbero la coppia.

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde::Deserialize;
use serde_json::Value;

use crate::entity::i18n::fill;

/// Segno di inizio parola.
const WORD: char = '\u{2581}';
/// Quanto pesa in meno del peggiore un carattere sconosciuto (costante di SentencePiece).
const UNKNOWN_PENALTY: f64 = 10.0;
/// Lunghezza massima della sequenza se `tokenizer.json` non la dice.
const MAX_LENGTH: usize = 256;

#[derive(Deserialize)]
struct File {
    #[serde(default)]
    truncation: Option<Truncation>,
    #[serde(default)]
    added_tokens: Vec<Added>,
    #[serde(default)]
    normalizer: Value,
    #[serde(default)]
    pre_tokenizer: Value,
    #[serde(default)]
    post_processor: Value,
    model: ModelPart,
}

#[derive(Deserialize)]
struct Truncation {
    max_length: usize,
}

#[derive(Deserialize)]
struct Added {
    id: u32,
    content: String,
}

#[derive(Deserialize)]
struct ModelPart {
    #[serde(rename = "type")]
    kind: String,
    unk_id: u32,
    vocab: Vec<(String, f64)>,
}

/// Come si arriva a un punto della parola con il punteggio più alto.
#[derive(Clone, Copy)]
struct Step {
    id: u32,
    score: f64,
    from: usize,
}

pub struct Unigram {
    /// Pezzi in ordine di byte, uno dopo l'altro; `ends[i]` è la fine del pezzo `i`.
    pieces: Vec<u8>,
    ends: Vec<u32>,
    ids: Vec<u32>,
    scores: Vec<f64>,
    charsmap: Option<Charsmap>,
    vocab: usize,
    /// Segni prima, fra e dopo le frasi di una coppia.
    around_pair: [Vec<u32>; 3],
    /// Segni prima e dopo una frase sola.
    around_single: [Vec<u32>; 2],
    unk: u32,
    unk_score: f64,
    max_length: usize,
}

impl Unigram {
    pub fn parse(json: &str) -> Result<Self, String> {
        let bad = |why: &str| fill("tokenizer.json non valido ({})", &[why]);
        let file: File = serde_json::from_str(json).map_err(|e| bad(&e.to_string()))?;
        if file.model.kind != "Unigram" {
            return Err(bad(&file.model.kind));
        }
        if !uses_word_marks(&file.pre_tokenizer) {
            return Err(bad("pre_tokenizer"));
        }
        let charsmap = match find_charsmap(&file.normalizer).map_err(|kind| bad(&kind))? {
            Some(text) => Some(STANDARD.decode(text).ok().and_then(|b| Charsmap::parse(&b)).ok_or_else(|| bad("precompiled_charsmap"))?),
            None => None,
        };
        let vocab = file.model.vocab;
        let special = |name: &str| {
            let added = file.added_tokens.iter().find(|a| a.content == name).map(|a| a.id);
            added.or_else(|| vocab.iter().position(|(t, _)| t == name).map(|i| i as u32)).ok_or_else(|| bad(name))
        };
        let unk = file.model.unk_id;
        // Senza `post_processor` valgono i segni di XLM-RoBERTa.
        let (around_pair, around_single) = if file.post_processor.is_null() {
            let (bos, eos) = (special("<s>")?, special("</s>")?);
            ([vec![bos], vec![eos, eos], vec![eos]], [vec![bos], vec![eos]])
        } else {
            let read = |kind: &str, names: &[&str]| template(&file.post_processor, kind, names).ok_or_else(|| bad("post_processor"));
            let (pair, single) = (read("pair", &["A", "B"])?, read("single", &["A"])?);
            (pair.try_into().map_err(|_| bad("post_processor"))?, single.try_into().map_err(|_| bad("post_processor"))?)
        };
        let marks = around_pair.iter().chain(&around_single).flatten();
        if marks.chain([&unk]).any(|id| *id as usize >= vocab.len()) || vocab.iter().any(|(_, s)| !s.is_finite()) {
            return Err(bad("vocab"));
        }
        let unk_score = vocab.iter().map(|(_, s)| *s).fold(f64::INFINITY, f64::min) - UNKNOWN_PENALTY;
        let mut order: Vec<u32> = (0..vocab.len() as u32).collect();
        order.retain(|id| *id != unk && !vocab[*id as usize].0.is_empty() && !file.added_tokens.iter().any(|a| a.id == *id));
        order.sort_by(|a, b| vocab[*a as usize].0.as_bytes().cmp(vocab[*b as usize].0.as_bytes()));
        let mut pieces = Vec::with_capacity(vocab.iter().map(|(t, _)| t.len()).sum());
        let mut ends = Vec::with_capacity(order.len());
        for id in &order {
            pieces.extend_from_slice(vocab[*id as usize].0.as_bytes());
            ends.push(pieces.len() as u32);
        }
        Ok(Self {
            pieces,
            ends,
            scores: order.iter().map(|id| vocab[*id as usize].1).collect(),
            ids: order,
            charsmap,
            vocab: vocab.len(),
            around_pair,
            around_single,
            unk,
            unk_score,
            max_length: file.truncation.map_or(MAX_LENGTH, |t| t.max_length).max(8),
        })
    }

    /// Voci del vocabolario: gli id prodotti sono sempre sotto questo numero.
    pub fn vocab_len(&self) -> usize {
        self.vocab
    }

    /// Accorcia il limite di lunghezza a quello delle posizioni dell'encoder.
    pub fn limit(&mut self, positions: usize) {
        self.max_length = self.max_length.min(positions);
    }

    /// La frase fra i suoi segni speciali.
    pub fn single(&self, text: &str) -> Vec<u32> {
        let mut words = self.pieces_of(text);
        let [open, close] = &self.around_single;
        words.truncate(self.max_length.saturating_sub(open.len() + close.len()));
        [open, &words, close].into_iter().flatten().copied().collect()
    }

    /// Le due frasi con i segni speciali; se la sequenza è troppo lunga si accorcia per prima la frase più lunga.
    pub fn pair(&self, a: &str, b: &str) -> Vec<u32> {
        let (mut a, mut b) = (self.pieces_of(a), self.pieces_of(b));
        let reserved: usize = self.around_pair.iter().map(Vec::len).sum();
        let (keep_a, keep_b) = longest_first(a.len(), b.len(), self.max_length.saturating_sub(reserved));
        a.truncate(keep_a);
        b.truncate(keep_b);
        self.join(&a, &b)
    }

    fn join(&self, a: &[u32], b: &[u32]) -> Vec<u32> {
        let [open, middle, close] = &self.around_pair;
        [open.as_slice(), a, middle, b, close].concat()
    }

    /// La coppia tagliata in fondo come fa `transformers.js`, che non segue `longest_first`: oltre
    /// il limite perde la chiusura e, se la prima frase è lunga, tutta la seconda. Serve solo a
    /// confrontare i numeri con i suoi.
    #[cfg(test)]
    pub fn pair_cut(&self, a: &str, b: &str) -> Vec<u32> {
        let mut out = self.join(&self.pieces_of(a), &self.pieces_of(b));
        out.truncate(self.max_length);
        out
    }

    /// Pezzi del testo, senza segni speciali.
    fn pieces_of(&self, text: &str) -> Vec<u32> {
        let clean = match &self.charsmap {
            Some(map) => map.normalize(text),
            None => text.to_string(),
        };
        let mut out = Vec::new();
        let (mut word, mut steps) = (String::new(), Vec::new());
        for part in clean.split_whitespace() {
            word.clear();
            word.push(WORD);
            word.push_str(part);
            self.best_split(&word, &mut steps, &mut out);
        }
        out
    }

    /// Aggiunge a `out` la divisione migliore di `word`; più caratteri sconosciuti di fila danno un
    /// solo pezzo sconosciuto.
    fn best_split(&self, word: &str, steps: &mut Vec<Option<Step>>, out: &mut Vec<u32>) {
        let bytes = word.as_bytes();
        steps.clear();
        steps.resize(bytes.len() + 1, None);
        for (at, c) in word.char_indices() {
            let score = steps[at].map_or(0.0, |s| s.score);
            let mut single = false;
            let mut offer = |end: usize, id: u32, total: f64| {
                if steps[end].is_none_or(|s| total > s.score) {
                    steps[end] = Some(Step { id, score: total, from: at });
                }
            };
            self.each_prefix(&bytes[at..], |len, piece| {
                offer(at + len, self.ids[piece], score + self.scores[piece]);
                single |= len == c.len_utf8();
            });
            if !single {
                offer(at + c.len_utf8(), self.unk, score + self.unk_score);
            }
        }
        let first = out.len();
        let mut end = bytes.len();
        while let Some(step) = steps[end].filter(|_| end > 0) {
            if step.id != self.unk || out.len() == first || out.last() != Some(&self.unk) {
                out.push(step.id);
            }
            end = step.from;
        }
        out[first..].reverse();
    }

    fn piece(&self, i: usize) -> &[u8] {
        let from = if i == 0 { 0 } else { self.ends[i - 1] as usize };
        &self.pieces[from..self.ends[i] as usize]
    }

    /// Chiama `found(lunghezza, indice)` per ogni pezzo che è un prefisso di `text`, dal più corto.
    /// Byte dopo byte si stringe l'intervallo dei pezzi che cominciano allo stesso modo.
    fn each_prefix(&self, text: &[u8], mut found: impl FnMut(usize, usize)) {
        let (mut lo, mut hi) = (0, self.ends.len());
        for (depth, byte) in text.iter().enumerate() {
            let bound = |mut from: usize, mut to: usize, past: bool| {
                while from < to {
                    let mid = (from + to) / 2;
                    // I pezzi più corti di `depth` sono già esclusi: in `lo..hi` il byte c'è.
                    let b = self.piece(mid)[depth];
                    if b < *byte || (past && b == *byte) { from = mid + 1 } else { to = mid }
                }
                from
            };
            lo = bound(lo, hi, false);
            hi = bound(lo, hi, true);
            if lo == hi {
                return;
            }
            while lo < hi && self.piece(lo).len() == depth + 1 {
                found(depth + 1, lo);
                lo += 1;
            }
        }
    }
}

/// Quanti pezzi tenere delle due frasi: `longest_first` di Hugging Face.
fn longest_first(a: usize, b: usize, max: usize) -> (usize, usize) {
    if a + b <= max {
        return (a, b);
    }
    let short = a.min(b);
    let (short, long) = if short * 2 > max { (max / 2, max / 2 + max % 2) } else { (short, max - short) };
    if a > b { (long, short) } else { (short, long) }
}

/// Segni speciali di `TemplateProcessing` divisi dalle frasi `names`, che devono esserci tutte e in
/// ordine: prima della prima, fra una e l'altra, dopo l'ultima.
fn template(post: &Value, kind: &str, names: &[&str]) -> Option<Vec<Vec<u32>>> {
    let mut out = vec![Vec::new()];
    for part in post[kind].as_array()? {
        if let Some(name) = part["Sequence"]["id"].as_str() {
            if names.get(out.len() - 1) != Some(&name) {
                return None;
            }
            out.push(Vec::new());
        } else {
            let ids = post["special_tokens"][part["SpecialToken"]["id"].as_str()?]["ids"].as_array()?;
            for id in ids {
                out.last_mut()?.push(u32::try_from(id.as_u64()?).ok()?);
            }
        }
    }
    (out.len() == names.len() + 1).then_some(out)
}

/// `true` se le parole prendono `▁` davanti (`Metaspace`), da solo o in una sequenza.
fn uses_word_marks(pre: &Value) -> bool {
    match pre["type"].as_str() {
        Some("Metaspace") => pre["replacement"].as_str() == Some("\u{2581}") && pre["prepend_scheme"].as_str().unwrap_or("always") == "always",
        Some("Sequence") => pre["pretokenizers"].as_array().is_some_and(|all| all.iter().any(uses_word_marks)),
        _ => false,
    }
}

/// Tabella del normalizzatore, se c'è; `Err` con il nome di un passo che non si sa fare. Quelli
/// che riducono gli spazi non servono: le parole si dividono comunque a ogni spazio.
fn find_charsmap(normalizer: &Value) -> Result<Option<&str>, String> {
    match normalizer["type"].as_str() {
        None => Ok(None),
        Some("Precompiled") => Ok(normalizer["precompiled_charsmap"].as_str()),
        Some("Sequence") => {
            let mut found = None;
            for step in normalizer["normalizers"].as_array().into_iter().flatten() {
                found = found.or(find_charsmap(step)?);
            }
            Ok(found)
        }
        Some("Strip") => Ok(None),
        Some("Replace") if normalizer["content"].as_str() == Some(" ") => Ok(None),
        Some(other) => Err(other.to_string()),
    }
}

/// Tabella di normalizzazione di SentencePiece: un trie a doppio vettore dai byte del testo alla
/// posizione della forma normale, e le forme normali separate da uno zero.
struct Charsmap {
    trie: Vec<u32>,
    forms: String,
}

impl Charsmap {
    fn parse(bytes: &[u8]) -> Option<Self> {
        let (size, rest) = bytes.split_first_chunk::<4>()?;
        let size = u32::from_le_bytes(*size) as usize;
        if size == 0 || size % 4 != 0 || size > rest.len() {
            return None;
        }
        let trie = rest[..size].chunks_exact(4).map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect();
        Some(Self { trie, forms: String::from_utf8(rest[size..].to_vec()).ok()? })
    }

    /// Forma normale del prefisso più corto di `chunk` presente nella tabella.
    fn lookup(&self, chunk: &str) -> Option<&str> {
        let offset = |unit: u32| ((unit >> 10) << ((unit & (1 << 9)) >> 6)) as usize;
        let mut node = offset(*self.trie.first()?);
        for byte in chunk.bytes().take_while(|b| *b != 0) {
            node ^= byte as usize;
            let unit = *self.trie.get(node)?;
            if unit & ((1 << 31) | 0xFF) != byte as u32 {
                return None;
            }
            node ^= offset(unit);
            if (unit >> 8) & 1 == 1 {
                let at = (*self.trie.get(node)? & 0x7FFF_FFFF) as usize;
                return self.forms.get(at..)?.split('\0').next();
            }
        }
        None
    }

    fn normalize(&self, text: &str) -> String {
        let mut out = String::with_capacity(text.len());
        let mut rest = text;
        while let Some(first) = rest.chars().next() {
            let len = rest.char_indices().skip(1).find(|(_, c)| !joins_previous(*c)).map_or(rest.len(), |(i, _)| i);
            let (cluster, tail) = rest.split_at(len);
            rest = tail;
            // Una lettera con il suo accento si cerca intera, ma solo se è corta (come la libreria
            // originale); altrimenti un carattere alla volta.
            if len > first.len_utf8() && len < 6 {
                if let Some(form) = self.lookup(cluster) {
                    out.push_str(form);
                    continue;
                }
            }
            for (i, c) in cluster.char_indices() {
                match self.lookup(&cluster[i..i + c.len_utf8()]) {
                    Some(form) => out.push_str(form),
                    None => out.push(c),
                }
            }
        }
        out
    }
}

/// Segni che stanno sulla lettera prima (accenti combinati, varianti, unione delle emoji): basta
/// per italiano e inglese, senza le tabelle Unicode.
fn joins_previous(c: char) -> bool {
    matches!(c,
        '\u{300}'..='\u{36F}' | '\u{483}'..='\u{489}' | '\u{591}'..='\u{5BD}' | '\u{610}'..='\u{61A}'
        | '\u{64B}'..='\u{65F}' | '\u{670}' | '\u{1AB0}'..='\u{1AFF}' | '\u{1DC0}'..='\u{1DFF}' | '\u{200D}'
        | '\u{20D0}'..='\u{20FF}' | '\u{3099}' | '\u{309A}' | '\u{FE00}'..='\u{FE0F}' | '\u{FE20}'..='\u{FE2F}'
        | '\u{1F3FB}'..='\u{1F3FF}')
}

/// `tokenizer.json` minimo per i test: `(pezzo, punteggio)` dopo `<s> <pad> </s> <unk>`.
#[cfg(test)]
pub fn mini(pieces: &[(&str, f64)], max_length: usize) -> String {
    let mut vocab = vec![("<s>", 0.0), ("<pad>", 0.0), ("</s>", 0.0), ("<unk>", 0.0)];
    vocab.extend_from_slice(pieces);
    serde_json::json!({
        "truncation": {"max_length": max_length, "strategy": "LongestFirst"},
        "added_tokens": [{"id": 0, "content": "<s>"}, {"id": 1, "content": "<pad>"}, {"id": 2, "content": "</s>"}, {"id": 3, "content": "<unk>"}],
        "normalizer": null,
        "pre_tokenizer": {"type": "Sequence", "pretokenizers": [
            {"type": "WhitespaceSplit"},
            {"type": "Metaspace", "replacement": "\u{2581}", "prepend_scheme": "always", "split": true},
        ]},
        "model": {"type": "Unigram", "unk_id": 3, "vocab": vocab},
    })
    .to_string()
}

/// [`mini`] con i segni di DeBERTa-v2: `[PAD] [CLS] [SEP] [UNK]`, un solo `[SEP]` fra le frasi.
#[cfg(test)]
pub fn mini_deberta(pieces: &[(&str, f64)], max_length: usize) -> String {
    let old = mini(pieces, max_length);
    let mut json: Value = serde_json::from_str(&old.replace("\"<s>\"", "\"[PAD]\"").replace("\"<pad>\"", "\"[CLS]\"").replace("\"</s>\"", "\"[SEP]\"").replace("\"<unk>\"", "\"[UNK]\"")).unwrap();
    let mark = |id: &str| serde_json::json!({"SpecialToken": {"id": id, "type_id": 0}});
    let text = |id: &str| serde_json::json!({"Sequence": {"id": id, "type_id": 0}});
    json["post_processor"] = serde_json::json!({
        "type": "TemplateProcessing",
        "single": [mark("[CLS]"), text("A"), mark("[SEP]")],
        "pair": [mark("[CLS]"), text("A"), mark("[SEP]"), text("B"), mark("[SEP]")],
        "special_tokens": {"[CLS]": {"id": "[CLS]", "ids": [1], "tokens": ["[CLS]"]}, "[SEP]": {"id": "[SEP]", "ids": [2], "tokens": ["[SEP]"]}},
    });
    json.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Unigram {
        // 4 ▁, 5 ▁non, 6 ▁no, 7 n, 8 toccare, 9 tocca, 10 re, 11 ▁tocca, 12 .
        let pieces = [("▁", -4.0), ("▁non", -3.0), ("▁no", -2.0), ("n", -5.0), ("toccare", -4.0), ("tocca", -3.0), ("re", -2.0), ("▁tocca", -3.0), (".", -1.0)];
        Unigram::parse(&mini(&pieces, 12)).unwrap()
    }

    #[test]
    fn best_split_wins_on_the_total_score() {
        let t = sample();
        // «▁non» (-3) batte «▁no» + «n» (-7); «▁tocca» + «re» (-5) batte «▁» + «toccare» (-8).
        assert_eq!(t.pieces_of("non toccare."), [5, 11, 10, 12]);
        assert_eq!(t.pieces_of("  "), Vec::<u32>::new());
    }

    #[test]
    fn unknown_characters_in_a_row_are_one_piece() {
        let t = sample();
        assert_eq!(t.pieces_of("nonèà."), [5, 3, 12]);
        assert_eq!(t.pieces_of("è è"), [4, 3, 4, 3]);
        // Un segno speciale scritto nel testo resta testo.
        assert_eq!(t.pieces_of("</s>"), [4, 3]);
    }

    #[test]
    fn pair_layout_and_longest_first_truncation() {
        let t = sample();
        assert_eq!(t.pair("non", "tocca."), [0, 5, 2, 2, 11, 12, 2]);
        assert_eq!(t.single("non"), [0, 5, 2]);
        // 12 in tutto, 4 speciali: restano 8 pezzi.
        assert_eq!(t.pair("non non", &"tocca ".repeat(20)), [0, 5, 5, 2, 2, 11, 11, 11, 11, 11, 11, 2]);
        assert_eq!(t.single(&"non ".repeat(20)).len(), 12);
        for (a, b, max, want) in [(3, 4, 7, (3, 4)), (10, 2, 8, (6, 2)), (2, 10, 8, (2, 6)), (10, 10, 9, (4, 5)), (11, 10, 9, (5, 4)), (0, 9, 8, (0, 8))] {
            assert_eq!(longest_first(a, b, max), want, "{a} {b} {max}");
        }
    }

    #[test]
    fn marks_come_from_the_post_processor() {
        let pieces = [("▁", -4.0), ("▁non", -3.0), ("▁tocca", -3.0)];
        let good = mini_deberta(&pieces, 12);
        let t = Unigram::parse(&good).unwrap();
        assert_eq!(t.pair("non", "tocca"), [1, 5, 2, 6, 2]);
        assert_eq!(t.single("non"), [1, 5, 2]);
        // 12 in tutto, 3 speciali: restano 9 pezzi.
        assert_eq!(t.pair("non non", &"tocca ".repeat(20)), [1, 5, 5, 2, 6, 6, 6, 6, 6, 6, 6, 2]);
        // Scritti nel testo restano testo.
        assert_eq!(t.pieces_of("[SEP] [CLS]"), [4, 3, 4, 3]);
        for (from, to) in [("\"id\":\"B\"", "\"id\":\"A\""), ("\"ids\":[2]", "\"ids\":[99]"), ("\"pair\"", "\"altro\""), ("\"ids\":[1]", "\"ids\":[-1]")] {
            let bad = good.replace(from, to);
            assert_ne!(bad, good, "{from}");
            assert!(Unigram::parse(&bad).is_err(), "{to}");
        }
    }

    #[test]
    fn charsmap_replaces_and_composes() {
        // Trie a mano: «A» → «a», «e» + accento combinato → «è». La radice (0) ha scostamento 256.
        let unit = |label: u8, offset: u32, leaf: bool| (offset << 10) | ((leaf as u32) << 8) | label as u32;
        let mut trie = vec![0u32; 2048];
        trie[0] = 256 << 10;
        trie[256 ^ b'A' as usize] = unit(b'A', (256 ^ b'A' as u32) ^ 600, true);
        trie[600] = 1 << 31;
        trie[256 ^ b'e' as usize] = unit(b'e', (256 ^ b'e' as u32) ^ 768, false);
        trie[768 ^ 0xCC] = unit(0xCC, (768 ^ 0xCC) ^ 1024, false);
        trie[1024 ^ 0x80] = unit(0x80, (1024 ^ 0x80) ^ 1500, true);
        trie[1500] = (1 << 31) | 2;
        let mut bytes = ((trie.len() * 4) as u32).to_le_bytes().to_vec();
        bytes.extend(trie.iter().flat_map(|u| u.to_le_bytes()));
        bytes.extend("a\0è\0".as_bytes());
        let map = Charsmap::parse(&bytes).unwrap();
        assert_eq!(map.normalize("bAe e\u{300}!A"), "bae è!a");
        assert_eq!(map.normalize(""), "");
        assert!(Charsmap::parse(&bytes[..100]).is_none() && Charsmap::parse(&[]).is_none());
    }

    #[test]
    fn unsupported_or_broken_files_are_errors() {
        assert!(Unigram::parse("{}").is_err());
        assert!(Unigram::parse("non json").is_err());
        let good = mini(&[("▁a", -1.0)], 16);
        assert!(Unigram::parse(&good).is_ok());
        for (from, to) in [("Unigram", "BPE"), ("Metaspace", "ByteLevel"), ("\"normalizer\":null", "\"normalizer\":{\"type\":\"Lowercase\"}"), ("\"unk_id\":3", "\"unk_id\":300"),
            ("\"normalizer\":null", "\"normalizer\":{\"type\":\"Precompiled\",\"precompiled_charsmap\":\"AAA=\"}")] {
            let bad = good.replace(from, to);
            assert_ne!(bad, good, "{from}");
            assert!(Unigram::parse(&bad).is_err(), "{to}");
        }
    }
}
