//! Scheda di un subagente nel registro. Chiusa dice che cosa sta facendo adesso; allargata mostra le
//! prime righe del compito (intero nel pane), i passi man mano che arrivano e ciò che scrive. «Apri in un pane» lo segue accanto.

use super::block::{Action, Builder, Fold, Look};
use super::{delegate_card, steps};
use crate::boundary::ui::rich::{Deco, Paint};
use crate::entity::chat::items::{duration, verb};
use crate::entity::chat::task::TaskView;
use crate::entity::chat::{StepState, StepStatus, visible};
use crate::entity::geom::Rect;
use crate::entity::i18n::{fill, tr};
use crate::entity::style::{RADIUS_CONTROL, glyph};
use crate::entity::text::markdown;

const HEAD_H: f32 = 32.0;
const LINE_H: f32 = 22.0;
pub(super) const PAD: f32 = 12.0;

fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

/// Nome del subagente nell'intestazione.
pub(super) fn title(s: &StepState) -> String {
    let title = s.step.title.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or(tr("Subagente"));
    visible(title)
}

/// «al lavoro · 12 s · 5 passi».
pub(super) fn status(t: &TaskView) -> (String, Paint) {
    let (word, ink) = match t.step.status {
        _ if t.running() => ("al lavoro", Paint::Warn),
        StepStatus::Failed => ("fallito", Paint::Err),
        StepStatus::Denied => ("rifiutato", Paint::Muted),
        StepStatus::Interrupted => ("interrotto", Paint::Muted),
        StepStatus::Running | StepStatus::Done => ("finito", Paint::Muted),
    };
    let mut parts = vec![tr(word).to_string()];
    let ms = t.duration(now_ms());
    if ms >= 1000 {
        parts.push(duration(ms));
    }
    match t.steps.len() {
        0 => {}
        1 => parts.push(tr("1 passo").to_string()),
        n => parts.push(fill("{} passi", &[&n.to_string()])),
    }
    (parts.join(" · "), ink)
}

/// Cosa sta facendo adesso.
pub(super) fn activity(t: &TaskView) -> String {
    let Some(s) = t.last() else { return tr("Comincia a lavorare…").to_string() };
    let what = steps::names(s).into_iter().map(|(n, _)| n).collect::<Vec<_>>().join(", ");
    format!("{} {what}", verb(s.step.kind, false)).trim_end().to_string()
}

/// I pulsanti ci sono mentre lavora e quando la scheda è allargata.
pub(super) fn buttons(t: &TaskView, open: bool) -> Vec<&'static str> {
    if !open && !t.running() {
        return Vec::new();
    }
    vec![tr(if open { "Riduci" } else { "Allarga" }), tr("Apri in un pane")]
}

/// Disegna la scheda del subagente avviato dal blocco `first`.
pub fn card(b: &mut Builder, first: usize) {
    let Some(t) = TaskView::of(b.cx.entries, first) else { return };
    let (w, head) = (b.cx.width, b.z(HEAD_H));
    let open = b.cx.is_open(first, false);
    b.block.open = open;
    let border = b.block.doc.decos.len();
    b.deco(Deco::Outline { x: 0.5, y: 0.5, w: w - 1.0, h: 0.0, c: Paint::Border, r: RADIUS_CONTROL });
    b.hot(Rect::new(1.0, 1.0, (w - 2.0).max(1.0), head - 1.0), Action::Toggle(Fold::Row(first), !open), Look::Fill);
    b.deco(Deco::Glyph { code: glyph::tree_arrow(open), x: b.z(10.0), y: 0.0, w: b.z(10.0), h: head, size: b.z(8.0), c: Paint::Muted });
    b.deco(Deco::Glyph { code: glyph::PEOPLE, x: b.z(26.0), y: 0.0, w: b.z(14.0), h: head, size: b.z(13.0), c: Paint::Accent });
    let right = w - b.z(PAD);
    let x = b.z(48.0);
    let (said, ink) = status(&t);
    let mark = b.block.doc.pieces.len();
    let used = b.label(&said, right, 0.0, head, (right - x) * 0.5, true, ink, " ");
    let after = b.block.doc.pieces.split_off(mark);
    // Accanto al nome chi ci lavora: tipo di agente e modello.
    let room = (right - x - used - b.z(10.0)).max(0.0);
    let who = t.step.step.who();
    let name_room = if who.is_some() { (room * 0.55).max(b.z(24.0)).min(room) } else { room };
    let nw = b.strong(&title(t.step), x, 0.0, head, name_room, false, Paint::Fg, "\n");
    let who_x = x + nw + b.z(8.0);
    let who_room = (right - used - b.z(10.0) - who_x).max(0.0);
    if let Some(who) = who.filter(|_| who_room > b.z(30.0)) {
        b.label(&who, who_x, 0.0, head, who_room, false, Paint::Muted, " ");
    }
    b.block.doc.pieces.extend(after);
    b.y = head;

    let x = b.z(PAD);
    let inner = (w - 2.0 * x).max(1.0);
    if open {
        body(b, first, &t, x, inner);
    } else if t.running() {
        b.label(&activity(&t), x, b.y, b.z(LINE_H), inner, false, Paint::Muted, "\n");
        b.y += b.z(LINE_H + 4.0);
    }
    if let [size, pane] = buttons(&t, open)[..] {
        let list = [
            (size.to_string(), Action::Toggle(Fold::Row(first), !open), Paint::Fg),
            (pane.to_string(), Action::SubagentOpen(t.step.step.id.clone()), Paint::Accent),
        ];
        delegate_card::actions(b, &list);
        b.y += b.z(10.0);
    }
    if let Some((Deco::Outline { h, .. }, _)) = b.block.doc.decos.get_mut(border) {
        *h = (b.y - 1.0).max(0.0);
    }
}

fn body(b: &mut Builder, first: usize, t: &TaskView, x: f32, w: f32) {
    b.deco(Deco::Fill { x: 1.0, y: b.y, w: b.cx.width - 2.0, h: 1.0, c: Paint::Border, r: 0.0 });
    b.y += b.z(8.0);
    if let Some(task) = t.step.step.detail.as_deref().map(str::trim).filter(|d| !d.is_empty()) {
        let size = b.z(b.style.body);
        let opening = delegate_card::task_opening(b.cx.r, task, size, w);
        b.y += b.para(&opening, x, w, size, false, Paint::Muted) + b.z(6.0);
    }
    for (i, s, at) in &t.steps {
        steps::inner_row(b, first, *i, s, *at, x);
    }
    let said = t.step.output.trim();
    if !said.is_empty() {
        b.y += b.z(6.0);
        b.growing(t.running(), |b| b.markdown(&markdown::parse(said), x, w, Paint::Fg));
    }
    b.y += b.z(10.0);
}

#[cfg(test)]
mod tests {
    use super::super::block::{self, Block, Ctx, Open};
    use super::*;
    use crate::boundary::platform::gfx::Renderer;
    use crate::entity::chat::items::Items;
    use crate::entity::chat::{ChatEvent, Conversation, Step, StepKind};

    fn build(c: &Conversation, open: &Open) -> Block {
        let r = Renderer::new(96.0, "Consolas", 11.0).unwrap();
        let mut items = Items::default();
        items.update(c.entries());
        assert_eq!(items.list().len(), 1, "i passi del subagente stanno nella sua scheda");
        let cx = Ctx { r: &r, entries: c.entries(), width: 640.0, zoom: 1.0, open, media: None };
        block::build(&cx, &items.list()[0], None).0
    }

    fn text(b: &Block) -> String {
        b.doc.pieces.iter().map(|p| p.text.as_str()).collect::<Vec<_>>().join("|")
    }

    #[test]
    fn dice_quale_agente_e_quale_modello_lavorano() {
        let mut c = Conversation::default();
        let step = Step { id: "t".into(), kind: StepKind::Task, title: "Cerca".into(), agent: Some("Explore".into()), ..Default::default() };
        c.apply(ChatEvent::Step { step: step.clone() }, 1);
        assert!(text(&build(&c, &Open::default())).starts_with("Cerca|Explore|al lavoro"));
        c.apply(ChatEvent::StepModel { id: "t".into(), model: "claude-haiku-5-5".into() }, 2);
        // Il passo ripetuto senza modello non lo cancella.
        c.apply(ChatEvent::Step { step }, 3);
        let t = text(&build(&c, &Open::default()));
        assert!(t.starts_with("Cerca|Explore · claude-haiku-5-5|al lavoro"), "{t}");
        let copy = c.task_conversation("t", "Claude Code", None).unwrap();
        let from = match &copy.entries()[0].kind {
            crate::entity::chat::EntryKind::User(m) => m.from.clone(),
            _ => None,
        };
        assert_eq!(from.as_deref(), Some("Claude Code → Explore · claude-haiku-5-5"));
    }

    #[test]
    fn del_compito_si_vedono_le_prime_righe() {
        let mut c = Conversation::default();
        let task = (1..=20).map(|i| format!("Riga {i} del compito")).collect::<Vec<_>>().join("\n\n");
        c.apply(ChatEvent::Step { step: Step { id: "t".into(), kind: StepKind::Task, title: "Cerca".into(), detail: Some(task), ..Default::default() } }, 1);
        let mut open = Open::default();
        open.set(Fold::Row(0), true);
        let t = text(&build(&c, &open));
        assert!(t.contains("Riga 1 del compito\nRiga 2 del compito\nRiga 3 del compito…") && !t.contains("Riga 4"), "{t}");
        // Il pane del subagente ha il compito per intero.
        let copy = c.task_conversation("t", "Claude Code", None).unwrap();
        let crate::entity::chat::EntryKind::User(message) = &copy.entries()[0].kind else { panic!() };
        assert!(message.text.contains("Riga 20 del compito"));
    }

    #[test]
    fn it_grows_in_place_or_opens_in_a_pane() {
        let mut c = Conversation::default();
        let step = |id: &str, kind, title: &str, parent: Option<&str>| ChatEvent::Step {
            step: Step { id: id.into(), kind, title: title.into(), parent: parent.map(Into::into), detail: parent.is_none().then(|| "Il compito".into()), ..Default::default() },
        };
        c.apply(step("t", StepKind::Task, "Cerca i test", None), 1);
        c.apply(step("a", StepKind::Search, "fn main", Some("t")), 2);
        c.apply(ChatEvent::StepOutput { id: "t".into(), text: "Ho **trovato**".into(), replace: false }, 3);
        let b = build(&c, &Open::default());
        let t = text(&b);
        assert!(t.starts_with("Cerca i test|al lavoro") && t.contains("Cercato fn main"), "{t}");
        assert!(t.ends_with("Allarga|Apri in un pane") && !t.contains("compito"), "{t}");
        assert!(b.hots.iter().any(|h| h.action == Action::SubagentOpen("t".into())));
        assert!(b.hots.iter().any(|h| h.action == Action::Toggle(Fold::Row(0), true)));

        let mut open = Open::default();
        open.set(Fold::Row(0), true);
        let t = text(&build(&c, &open));
        assert!(t.contains("Il compito|Cercato|fn main|in corso|Ho trovato|Riduci|Apri in un pane"), "{t}");

        for id in ["a", "t"] {
            c.apply(ChatEvent::StepDone { id: id.into(), status: StepStatus::Done, summary: None, output: None, exit_code: None }, 4);
        }
        assert_eq!(text(&build(&c, &Open::default())), "Cerca i test|finito · 1 passo", "a lavoro finito resta una riga");
    }
}
