//! Cosa si copia con il pulsante «Copia» (#246): la risposta intera come Markdown, un blocco di
//! codice senza i recinti. I riquadri e il sorgente li segna l'impaginazione
//! ([`Doc::codes`]): tab e caratteri restano quelli scritti dall'agente.

use crate::boundary::ui::rich::Doc;
use crate::entity::chat::EntryKind;
use crate::entity::geom::Rect;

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
    let mut out = match kind {
        EntryKind::Text { text, .. } => vec![CopyBox { rect: Rect::new(0.0, 0.0, w, h), text: text.trim().to_string(), reply: true }],
        EntryKind::Plan { .. } => Vec::new(),
        _ => return Vec::new(),
    };
    out.extend(doc.codes.iter().map(|(rect, text)| CopyBox { rect: *rect, text: text.clone(), reply: false }));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::boundary::platform::gfx::Renderer;
    use crate::boundary::ui::rich::{Paint, Place, Style};
    use crate::entity::text::markdown;
    use std::path::Path;

    #[test]
    fn code_blocks_are_found_without_fences() {
        let md = "a\n\n```rust\nfn f() {}\n\tx\n```\n\n- elenco\n\n  ```\n  dentro\n  ```\n\n> ```\n> citato\n> ```\n\n<details><summary>chiusa</summary>\n\n```\nnascosto\n```\n</details>\n\n```\nultimo\n```\n";
        let r = Renderer::new(96.0, "Consolas", 11.0).unwrap();
        let mut doc = Doc::new(&r, 9.0);
        let at = Place { x: 0.0, y: 0.0, w: 600.0, zoom: 1.0, ink: Paint::Fg, base: Path::new(""), open: &[false], scroll: &[], hold: usize::MAX };
        let h = doc.markdown(&r, &markdown::parse(md), &Style::drawn(true), at);
        let kind = EntryKind::Text { item: "m".into(), text: md.into(), done: true };
        let out = boxes(&doc, &kind, 600.0, h);
        let texts: Vec<&str> = out.iter().filter(|c| !c.reply).map(|c| c.text.trim_end()).collect();
        assert_eq!(texts, ["fn f() {}\n\tx", "dentro", "citato", "ultimo"], "ciò che è chiuso non ha pulsante");
        assert!(out[0].reply && out[1..].iter().all(|c| c.rect.w > 0.0 && c.rect.h > 0.0));
    }
}
