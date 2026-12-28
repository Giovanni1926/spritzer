//! Messaggio con i resoconti delle deleghe mandato da Spritzer al delegante (#289): una riga
//! («Resoconti di 3 deleghe») che aperta mostra il testo ricevuto dall'agente.

use super::block::{Action, Builder, Fold, Look};
use crate::boundary::ui::rich::{Deco, Paint};
use crate::entity::chat::{UserMessage, visible};
use crate::entity::geom::Rect;
use crate::entity::i18n::{fill, tr};
use crate::entity::style::{RADIUS_CONTROL, glyph};

pub const HEAD_H: f32 = 32.0;
const PAD: f32 = 12.0;

/// Titolo della riga.
pub(super) fn title(m: &UserMessage) -> String {
    if m.reports == 1 { tr("Resoconto di 1 delega").to_string() } else { fill("Resoconti di {} deleghe", &[&m.reports.to_string()]) }
}

/// Chi l'ha mandato: l'utente deve vedere che non l'ha scritto lui.
pub(super) fn sender(m: &UserMessage) -> String {
    m.from.as_deref().map_or(String::new(), |from| fill("Da {}", &[from]))
}

/// Testo che si vede a riga aperta.
pub(super) fn body(m: &UserMessage) -> String {
    visible(m.text.trim_end())
}

/// Disegna la riga del blocco `first`.
pub fn row(b: &mut Builder, first: usize, m: &UserMessage) {
    let (w, head) = (b.cx.width, b.z(HEAD_H));
    let open = b.cx.is_open(first, false);
    b.block.open = open;
    let border = b.block.doc.decos.len();
    b.deco(Deco::Outline { x: 0.5, y: 0.5, w: w - 1.0, h: 0.0, c: Paint::Border, r: RADIUS_CONTROL });
    b.hot(Rect::new(1.0, 1.0, (w - 2.0).max(1.0), head - 1.0), Action::Toggle(Fold::Row(first), !open), Look::Fill);
    b.deco(Deco::Glyph { code: glyph::tree_arrow(open), x: b.z(10.0), y: 0.0, w: b.z(10.0), h: head, size: b.z(8.0), c: Paint::Muted });
    b.deco(Deco::Glyph { code: glyph::PEOPLE, x: b.z(26.0), y: 0.0, w: b.z(14.0), h: head, size: b.z(13.0), c: Paint::Muted });
    let (x, right) = (b.z(48.0), w - b.z(PAD));
    // Nell'ordine di lettura chi l'ha mandato viene dopo il titolo.
    let mark = b.block.doc.pieces.len();
    let used = b.label(&sender(m), right, 0.0, head, (right - x) * 0.4, true, Paint::Muted, " ");
    let after = b.block.doc.pieces.split_off(mark);
    b.label(&title(m), x, 0.0, head, right - x - used - b.z(10.0), false, Paint::Fg, "\n");
    b.block.doc.pieces.extend(after);
    b.y = head;
    if open {
        b.deco(Deco::Fill { x: 1.0, y: b.y, w: w - 2.0, h: 1.0, c: Paint::Border, r: 0.0 });
        b.y += b.z(8.0);
        let x = b.z(PAD);
        b.y += b.para(&body(m), x, (w - 2.0 * x).max(1.0), b.z(b.style.body), false, Paint::Fg);
        b.y += b.z(10.0);
    }
    if let Some((Deco::Outline { h, .. }, _)) = b.block.doc.decos.get_mut(border) {
        *h = (b.y - 1.0).max(0.0);
    }
}

#[cfg(test)]
mod tests {
    use super::super::block::{self, Block, Ctx, Open};
    use super::*;
    use crate::boundary::platform::gfx::Renderer;
    use crate::entity::chat::items::Items;
    use crate::entity::chat::{Conversation, wake};

    fn build(m: &UserMessage, open: &Open) -> Block {
        let r = Renderer::new(96.0, "Consolas", 11.0).unwrap();
        let mut c = Conversation::default();
        c.send(m.clone(), 1);
        let mut items = Items::default();
        items.update(c.entries());
        let cx = Ctx { r: &r, entries: c.entries(), width: 640.0, zoom: 1.0, open, media: None };
        block::build(&cx, &items.list()[0], None).0
    }

    fn text(b: &Block) -> String {
        b.doc.pieces.iter().map(|p| p.text.as_str()).collect::<Vec<_>>().join("|")
    }

    #[test]
    fn i_resoconti_stanno_in_una_riga_che_si_apre() {
        let m = wake::message(&["Fatto uno.".into(), "Fatto due.".into(), "Fatto \u{202e}tre.".into()]);
        let b = build(&m, &Open::default());
        assert_eq!(text(&b), "Resoconti di 3 deleghe|Da Spritzer");
        assert!(b.hots.iter().any(|h| h.action == Action::Toggle(Fold::Row(0), true)));
        let mut open = Open::default();
        open.set(Fold::Row(0), true);
        let b = build(&m, &open);
        let t = text(&b);
        assert!(b.open && t.contains("Fatto uno.") && t.contains("Fatto ⟨U+202E⟩tre."), "{t}");
        assert!(b.hots.iter().any(|h| h.action == Action::Toggle(Fold::Row(0), false)));
        assert!(text(&build(&wake::message(&["x".into()]), &Open::default())).starts_with("Resoconto di 1 delega"));
        // Un messaggio dell'utente o un compito restano per intero.
        assert_eq!(text(&build(&UserMessage::text("ciao"), &Open::default())), "ciao");
    }
}
