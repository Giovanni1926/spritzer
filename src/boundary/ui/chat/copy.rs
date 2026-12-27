//! Cosa si copia con il pulsante «Copia» (#246): la risposta intera come Markdown, un blocco di
//! codice senza i recinti. I riquadri si ricavano dal blocco già impaginato; il testo dalla
//! conversazione, così tab e caratteri restano quelli scritti dall'agente.

use crate::boundary::ui::rich::{Deco, Doc, Paint};
use crate::entity::chat::EntryKind;
use crate::entity::geom::Rect;
use crate::entity::style::RADIUS_CONTROL;
use crate::entity::text::markdown::{self, Block as MdBlock, Node};

/// Riquadro che mostra il pulsante «Copia» quando il mouse ci passa sopra.
#[derive(Clone, Debug, PartialEq)]
pub struct CopyBox {
    /// Coordinate del blocco.
    pub rect: Rect,
    /// Ciò che finisce negli appunti.
    pub text: String,
    /// Risposta intera (il pulsante sta sul bordo alto), non un blocco di codice.
    pub reply: bool,
}

/// Riquadri di una riga del registro alta `h` e larga `w`, con il blocco impaginato in `doc`. La
/// risposta per prima: chi cerca il riquadro sotto il mouse prende l'ultimo che lo contiene.
pub fn boxes(doc: &Doc, kind: &EntryKind, w: f32, h: f32) -> Vec<CopyBox> {
    let (source, mut out) = match kind {
        EntryKind::Text { text, .. } => (text.trim(), vec![CopyBox { rect: Rect::new(0.0, 0.0, w, h), text: text.trim().to_string(), reply: true }]),
        EntryKind::Plan { request, .. } => (request.text.trim(), Vec::new()),
        _ => return Vec::new(),
    };
    // I fondi dei blocchi di codice di un messaggio, nell'ordine dei blocchi nel testo.
    let fills = doc.decos.iter().filter_map(|(d, _)| match d {
        Deco::Fill { x, y, w, h, c: Paint::Hover, r } if *r == RADIUS_CONTROL => Some(Rect::new(*x, *y, *w, *h)),
        _ => None,
    });
    let fills: Vec<Rect> = fills.collect();
    // Il testo si rilegge solo se c'è del codice: succede a ogni frammento che arriva.
    if !fills.is_empty() {
        let mut codes = Vec::new();
        code_texts(&markdown::parse(source), &mut codes);
        out.extend(fills.into_iter().zip(codes).map(|(rect, text)| CopyBox { rect, text, reply: false }));
    }
    out
}

/// Testi dei blocchi di codice, nell'ordine dell'impaginazione.
pub fn code_texts(nodes: &[Node], out: &mut Vec<String>) {
    for n in nodes {
        match &n.block {
            MdBlock::Code { text, .. } => out.push(text.clone()),
            MdBlock::Quote(b) | MdBlock::Alert { body: b, .. } | MdBlock::Details { body: b, .. } => code_texts(b, out),
            MdBlock::List { items, .. } => items.iter().for_each(|i| code_texts(&i.body, out)),
            MdBlock::Footnotes(notes) => notes.iter().for_each(|f| code_texts(&f.body, out)),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn code_blocks_are_found_without_fences() {
        let md = "a\n\n```rust\nfn f() {}\n\tx\n```\n\n- elenco\n\n  ```\n  dentro\n  ```\n\n> ```\n> citato\n> ```\n";
        let mut out = Vec::new();
        code_texts(&markdown::parse(md), &mut out);
        assert_eq!(out.len(), 3, "{out:?}");
        assert_eq!(out[0].trim_end(), "fn f() {}\n\tx");
        assert_eq!(out[1].trim_end(), "dentro");
        assert_eq!(out[2].trim_end(), "citato");
    }
}
