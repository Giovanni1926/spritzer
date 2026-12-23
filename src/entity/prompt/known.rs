//! Blocchi del «Prima» di cui si conosce la provenienza (copiati dentro Spritzer, I-17): tipo e
//! attributi vengono da chi ha copiato, non dalla forma delle righe. Il resto del testo passa
//! dalla segmentazione (#134) come sempre.

use super::compress::secret;
use super::emit;
use super::secret::KnownSecrets;
use super::segment::{Block, BlockKind, Origin, segment};
use std::ops::Range;

/// Lunghezza massima di un attributo (comando, query, indirizzo).
const MAX_ATTRIBUTE_CHARS: usize = 200;

/// Tipo certo del blocco.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KnownKind {
    /// Uscita di un comando nel terminale.
    Log,
    /// Codice di un file: diventa il riferimento `file:riga-riga`.
    Code,
    /// Righe della griglia dei risultati SQL.
    Grid,
    /// Risposta di una richiesta `.http`.
    Json,
    /// Errore del browser di debug.
    Error,
}

/// Un blocco di provenienza nota: intervallo (byte) del testo, tipo e attributi.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Known {
    pub range: Range<usize>,
    pub kind: KnownKind,
    /// `file:riga-riga` del codice.
    pub reference: Option<String>,
    pub provenance: emit::Provenance,
}

impl Known {
    pub fn new(range: Range<usize>, kind: KnownKind, reference: Option<String>, provenance: emit::Provenance) -> Self {
        Known { range, kind, reference, provenance }
    }

    /// Il blocco spostato in `range` con attributi e riferimento pronti per il prompt: prima i
    /// segreti noti per valore, poi quelli riconosciuti dalla forma, e solo dopo il troncamento
    /// (che altrimenti lascerebbe un pezzo di valore non più riconoscibile).
    pub fn masked(&self, range: Range<usize>, secrets: &KnownSecrets) -> Known {
        let clean = |s: &mut String| {
            let masked = secret::compress(&secrets.obscure(s).text).text;
            *s = match masked.char_indices().nth(MAX_ATTRIBUTE_CHARS) {
                Some((at, _)) => format!("{}…", &masked[..at]),
                None => masked,
            };
        };
        let mut provenance = self.provenance.clone();
        provenance.command.iter_mut().for_each(clean);
        provenance.origin.iter_mut().for_each(clean);
        provenance.extra.iter_mut().for_each(|(_, v)| clean(v));
        let mut reference = self.reference.clone();
        reference.iter_mut().for_each(clean);
        Known { range, kind: self.kind, reference, provenance }
    }
}

/// Come [`segment`], ma ogni intervallo di `known` (ordinati, non sovrapposti, sul testo) è un
/// blocco a sé, con il suo indice; i blocchi coprono tutto il testo.
pub fn segment_known(text: &str, pasted: &[Range<usize>], known: &[Known]) -> Vec<(Block, Option<usize>)> {
    if known.is_empty() {
        return segment(text, pasted).into_iter().map(|b| (b, None)).collect();
    }
    let mut out = Vec::new();
    let mut pos = 0;
    for (i, k) in known.iter().enumerate() {
        gap(text, pasted, pos..k.range.start, &mut out);
        out.push((Block { range: k.range.clone(), origin: Origin::Pasted, kind: BlockKind::Prose }, Some(i)));
        pos = k.range.end;
    }
    gap(text, pasted, pos..text.len(), &mut out);
    out
}

/// Segmenta il tratto `at` fra due blocchi noti; le righe vuote che la segmentazione lascia
/// fuori restano come prosa, per non incollare fra loro i vicini.
fn gap(text: &str, pasted: &[Range<usize>], at: Range<usize>, out: &mut Vec<(Block, Option<usize>)>) {
    if at.is_empty() {
        return;
    }
    let inside: Vec<Range<usize>> = pasted
        .iter()
        .filter(|r| r.start < at.end && at.start < r.end)
        .map(|r| r.start.max(at.start) - at.start..r.end.min(at.end) - at.start)
        .collect();
    let filler = |range: Range<usize>| (Block { range, origin: Origin::Written, kind: BlockKind::Prose }, None);
    let mut pos = at.start;
    for mut b in segment(&text[at.clone()], &inside) {
        b.range = b.range.start + at.start..b.range.end + at.start;
        if b.range.start > pos {
            out.push(filler(pos..b.range.start));
        }
        pos = b.range.end;
        out.push((b, None));
    }
    if pos < at.end {
        out.push(filler(pos..at.end));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn known(range: Range<usize>) -> Known {
        Known::new(range, KnownKind::Log, None, emit::Provenance::default())
    }

    #[test]
    fn blocks_cover_the_text_with_known_ones_apart() {
        let text = "prima\n\nalfa\nbeta\n\ndopo";
        let at = text.find("alfa").unwrap()..text.find("beta").unwrap() + 4;
        let blocks = segment_known(text, std::slice::from_ref(&at), &[known(at.clone())]);
        let joined: String = blocks.iter().map(|(b, _)| b.text(text)).collect();
        assert_eq!(joined, text);
        assert_eq!(blocks.iter().filter(|(_, k)| k.is_some()).count(), 1);
        assert!(blocks.iter().any(|(b, k)| *k == Some(0) && b.range == at));
    }

    #[test]
    fn without_known_blocks_it_is_the_plain_segmentation() {
        let text = "ciao\n\nerror: test failed";
        let pasted = [6..text.len()];
        let plain: Vec<_> = segment(text, &pasted).into_iter().map(|b| (b, None)).collect();
        assert_eq!(segment_known(text, &pasted, &[]), plain);
    }

    #[test]
    fn attributes_are_masked_and_truncated() {
        let key = "sk-ant-api03-Zx9Qw7Er5Ty3Ui1Op8As6Df4Gh2Jk0Lz";
        let p = emit::Provenance {
            command: Some(format!("curl {key}")),
            extra: vec![("query", "x".repeat(400))],
            ..emit::Provenance::default()
        };
        let k = Known::new(0..1, KnownKind::Grid, None, p).masked(0..1, &KnownSecrets::new());
        assert!(!k.provenance.command.unwrap().contains(key));
        assert_eq!(k.provenance.extra[0].1.chars().count(), MAX_ATTRIBUTE_CHARS + 1);
    }
}
