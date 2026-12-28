//! Scheda della delega nella conversazione delegante (#262): nome dell'agente, motore, compito,
//! stato, durata, consumo, passi dal vivo e pulsanti «Apri» e «Ferma». A lavoro finito si richiude e
//! mostra il resoconto (in breve richiusa, per intero aperta).

use super::block::{Action, Builder, Fold, Look};
use super::steps;
use crate::boundary::system::usage::fmt_tokens;
use crate::boundary::ui::rich::{Deco, Paint};
use crate::entity::chat::delegation::{DelegateCard, DelegateStatus, DelegateStep, peer_groups};
use crate::entity::chat::items;
use crate::entity::chat::{StepStatus, visible};
use crate::entity::geom::Rect;
use crate::entity::i18n::{fill, tr};
use crate::entity::style::{FONT_SMALL, RADIUS_CONTROL, glyph};
use crate::entity::text::markdown;

const HEAD_H: f32 = 32.0;
const PREVIEW_H: f32 = 24.0;
const ROW_H: f32 = 24.0;
const BUTTON_H: f32 = 24.0;
const PAD: f32 = 12.0;

fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

fn status_glyph(status: DelegateStatus) -> (char, Paint) {
    match status {
        DelegateStatus::Running => (glyph::PLAY, Paint::Warn),
        DelegateStatus::WaitingPermission => (glyph::WARNING, Paint::Err),
        DelegateStatus::Finished => (glyph::CHECK_MARK, Paint::Ok),
        DelegateStatus::Interrupted => (glyph::STOP, Paint::Muted),
        DelegateStatus::Error | DelegateStatus::Rejected => (glyph::ERROR, Paint::Err),
    }
}

fn one_line(text: &str, max: usize) -> String {
    let line: String = text.lines().map(str::trim).filter(|l| !l.is_empty()).collect::<Vec<_>>().join(" ");
    let mut out: String = line.chars().take(max).collect();
    if line.chars().nth(max).is_some() {
        out.push('…');
    }
    out
}

fn status_text(card: &DelegateCard, now: u64) -> String {
    let mut parts = vec![tr(card.status.label()).to_string()];
    if card.started_at > 0 {
        parts.push(items::duration(card.duration_ms(now)));
    }
    if let Some(n) = card.tokens.filter(|n| *n > 0) {
        parts.push(fill("{} token", &[&fmt_tokens(n)]));
    }
    parts.join(" · ")
}

fn step_result(step: &DelegateStep) -> (String, Paint) {
    match step.status {
        StepStatus::Running => (tr("in corso").to_string(), Paint::Muted),
        StepStatus::Done => (step.summary.clone().unwrap_or_default(), Paint::Muted),
        StepStatus::Failed => (step.summary.clone().unwrap_or_else(|| tr("fallito").to_string()), Paint::Err),
        StepStatus::Denied => (tr("rifiutato").to_string(), Paint::Muted),
        StepStatus::Interrupted => (tr("interrotto").to_string(), Paint::Muted),
    }
}

/// Altezza stimata (senza la scala del testo) di una scheda mai impaginata.
pub fn guess(card: &DelegateCard) -> f32 {
    if card.opens() {
        HEAD_H + 58.0 + card.steps.len().min(6) as f32 * ROW_H
    } else {
        HEAD_H + PREVIEW_H
    }
}

/// Disegna la scheda nel blocco `first`.
pub fn card(b: &mut Builder, first: usize, card: &DelegateCard) {
    let w = b.cx.width;
    let head = b.z(HEAD_H);
    let open = b.cx.is_open(first, card.opens());
    b.block.open = open;
    let border = b.block.doc.decos.len();
    b.deco(Deco::Outline { x: 0.5, y: 0.5, w: w - 1.0, h: 0.0, c: Paint::Border, r: RADIUS_CONTROL });
    b.hot(Rect::new(1.0, 1.0, (w - 2.0).max(1.0), head - 1.0), Action::Toggle(Fold::Row(first), !open), Look::Fill);
    b.deco(Deco::Glyph {
        code: glyph::tree_arrow(open),
        x: b.z(10.0),
        y: 0.0,
        w: b.z(10.0),
        h: head,
        size: b.z(8.0),
        c: Paint::Muted,
    });
    let (code, paint) = status_glyph(card.status);
    b.deco(Deco::Glyph { code, x: b.z(24.0), y: 0.0, w: b.z(14.0), h: head, size: b.z(12.0), c: paint });

    let now = now_ms();
    let right = w - b.z(10.0);
    let from = b.block.doc.pieces.len();
    let status = status_text(card, now);
    let sw = b.label(&status, right, 0.0, head, b.z(260.0).min((w - b.z(70.0)).max(0.0)), true, Paint::Muted, " ");
    let mut after = b.block.doc.pieces.split_off(from);
    after.reverse();

    let x = b.z(42.0);
    let room = (right - x - sw - b.z(10.0)).max(0.0);
    if room > 0.0 {
        let agent = visible(&card.agent);
        let name_room = (room * 0.5).max(b.z(24.0)).min(room);
        let nw = b.strong(&agent, x, 0.0, head, name_room, false, Paint::Fg, " ");
        let detail_x = x + nw + b.z(6.0);
        let detail_room = (right - sw - b.z(10.0) - detail_x).max(0.0);
        if detail_room > b.z(30.0) {
            let task = one_line(&visible(&card.task), 60);
            let detail = if task.is_empty() { card.engine.name().to_string() } else { format!("{} · {task}", card.engine.name()) };
            b.label(&detail, detail_x, 0.0, head, detail_room, false, Paint::Muted, " ");
        }
    }
    b.block.doc.pieces.extend(after);
    b.y = head;

    if open {
        body(b, card);
    } else if !card.is_active() {
        preview(b, card);
    }
    if let Some((Deco::Outline { h, .. }, _)) = b.block.doc.decos.get_mut(border) {
        *h = (b.y - 1.0).max(head - 1.0);
    }
}

fn separator(b: &mut Builder) {
    let w = b.cx.width;
    b.deco(Deco::Fill { x: 1.0, y: b.y, w: w - 2.0, h: 1.0, c: Paint::Border, r: 0.0 });
    b.y += b.z(6.0);
}

fn body(b: &mut Builder, card: &DelegateCard) {
    separator(b);
    let x = b.z(PAD);
    let inner = (b.cx.width - 2.0 * x).max(1.0);
    let body = b.z(b.style.body);
    if card.is_active() {
        let task = visible(card.task.trim());
        if !task.is_empty() {
            b.y += b.para(&task, x, inner, body, false, Paint::Fg);
            b.y += b.z(4.0);
        }
        if card.status == DelegateStatus::WaitingPermission {
            b.y += b.para(tr("Aspetta un permesso dall'utente"), x, inner, body, false, Paint::Warn);
            b.y += b.z(4.0);
        }
        for step in &card.steps {
            step_row(b, x, inner, step);
        }
        if !card.steps.is_empty() {
            b.y += b.z(4.0);
        }
        conflicts(b, x, inner, card);
        actions(
            b,
            &[
                (tr("Apri").to_string(), Action::DelegateOpen(card.id.clone()), Paint::Accent),
                (tr("Ferma").to_string(), Action::DelegateStop(card.id.clone()), Paint::Err),
            ],
        );
    } else {
        conflicts(b, x, inner, card);
        if let Some(detail) = card.detail.as_deref().map(str::trim).filter(|d| !d.is_empty()) {
            let ink = if matches!(card.status, DelegateStatus::Error | DelegateStatus::Rejected) { Paint::Err } else { Paint::Muted };
            b.y += b.para(&visible(detail), x, inner, body, false, ink);
            b.y += b.z(4.0);
        }
        match card.report.as_deref().map(str::trim).filter(|r| !r.is_empty()) {
            Some(report) => b.markdown(&markdown::parse(&visible(report)), x, inner, Paint::Fg),
            None => {
                b.y += b.para(tr("Nessun resoconto"), x, inner, body, false, Paint::Muted);
            }
        }
        if !card.files.is_empty() {
            b.y += b.z(4.0);
            for f in &card.files {
                let text = format!("{} ({})", visible(&f.path), f.kind.label());
                b.y += b.para(&text, x, inner, b.z(FONT_SMALL), false, Paint::Muted);
            }
        }
        b.y += b.z(6.0);
        actions(b, &[(tr("Apri").to_string(), Action::DelegateOpen(card.id.clone()), Paint::Accent)]);
    }
    b.y += b.z(8.0);
}

/// Avvisi dei file modificati anche dal delegante (#263) o da un altro delegato (#287): nome e
/// link al diff, non bloccano nessuno.
fn conflicts(b: &mut Builder, x: f32, w: f32, card: &DelegateCard) {
    if !card.conflicts.is_empty() {
        let paths = card.conflicts.iter().map(String::as_str);
        conflict_list(b, x, w, tr("File modificato sia da te sia dal delegato:"), paths);
    }
    for (id, agent, paths) in peer_groups(&card.peer_conflicts) {
        let title = fill("File modificato anche da «{}» ({}):", &[&visible(agent), id]);
        conflict_list(b, x, w, &title, paths.into_iter());
    }
}

fn conflict_list<'a>(b: &mut Builder, x: f32, w: f32, title: &str, paths: impl Iterator<Item = &'a str>) {
    b.y += b.para(title, x, w, b.z(FONT_SMALL), false, Paint::Warn);
    for path in paths {
        let y = b.y;
        let h = b.z(ROW_H);
        let text = format!("{} · {}", visible(path), tr("Apri diff"));
        let width = b.label(&text, x, y, h, w, false, Paint::Warn, " ");
        if width > 0.0 {
            b.hot(Rect::new(x, y + b.z(2.0), width, h - b.z(4.0)), Action::Diff(path.to_string()), Look::Underline);
        }
        b.y += h;
    }
    b.y += b.z(4.0);
}

fn preview(b: &mut Builder, card: &DelegateCard) {
    let y = b.y;
    let h = b.z(PREVIEW_H);
    let x = b.z(PAD);
    let right = b.cx.width - b.z(PAD);
    let from = b.block.doc.pieces.len();
    let aw = b.label(tr("Apri"), right, y, h, b.z(60.0), true, Paint::Accent, " ");
    let mut after = b.block.doc.pieces.split_off(from);
    after.reverse();
    let report = card
        .report
        .as_deref()
        .map(str::trim)
        .filter(|r| !r.is_empty())
        .or_else(|| card.detail.as_deref().map(str::trim).filter(|d| !d.is_empty()));
    let text = match report {
        Some(r) => format!("{}: {}", tr("Resoconto"), one_line(&visible(r), 160)),
        None => tr("Nessun resoconto").to_string(),
    };
    let room = (right - aw - b.z(10.0) - x).max(0.0);
    b.label(&text, x, y, h, room, false, Paint::Muted, " ");
    b.block.doc.pieces.extend(after);
    if room > 0.0 {
        b.hot(Rect::new(right - aw, y + b.z(2.0), aw, h - b.z(4.0)), Action::DelegateOpen(card.id.clone()), Look::Underline);
    }
    b.y += h;
}

fn step_row(b: &mut Builder, x: f32, w: f32, step: &DelegateStep) {
    let y = b.y;
    let h = b.z(ROW_H);
    let icon = steps::icon(step.kind);
    b.deco(Deco::Glyph { code: icon, x, y, w: b.z(14.0), h, size: b.z(12.0), c: Paint::Muted });
    let tx = x + b.z(20.0);
    let right = x + w;
    let (result, ink) = step_result(step);
    let from = b.block.doc.pieces.len();
    let rw = if result.is_empty() {
        0.0
    } else {
        b.label(&result, right, y, h, b.z(140.0), true, ink, " ")
    };
    let mut after = b.block.doc.pieces.split_off(from);
    after.reverse();
    let title = if step.title.trim().is_empty() { "..." } else { step.title.trim() };
    let verb = tr(items::verb(step.kind, false));
    let text = format!("{verb} {}", one_line(&visible(title), 120));
    let room = (right - rw - b.z(8.0) - tx).max(0.0);
    if room > 0.0 {
        b.label(&text, tx, y, h, room, false, Paint::Fg, " ");
    }
    b.block.doc.pieces.extend(after);
    b.y += h;
}

pub(super) fn actions(b: &mut Builder, list: &[(String, Action, Paint)]) {
    let h = b.z(BUTTON_H);
    let pad = b.z(10.0);
    let gap = b.z(8.0);
    let mut x = b.z(PAD);
    for (label, action, ink) in list {
        let size = b.z(b.style.body);
        let tw = b.cx.r.ui_text_width_as(label, size, false);
        let bw = tw + 2.0 * pad;
        b.deco(Deco::Fill { x, y: b.y, w: bw, h, c: Paint::Pane, r: RADIUS_CONTROL });
        b.deco(Deco::Outline { x: x + 0.5, y: b.y + 0.5, w: bw - 1.0, h: h - 1.0, c: Paint::Border, r: RADIUS_CONTROL });
        b.hot(Rect::new(x, b.y, bw, h), action.clone(), Look::Underline);
        b.label(label, x + pad, b.y, h, tw + 1.0, false, *ink, " ");
        x += bw + gap;
    }
    b.y += h;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::boundary::platform::gfx::Renderer;
    use crate::entity::chat::delegation::PeerConflict;
    use crate::boundary::ui::chat::block::{self, Block, Ctx, Open};
    use crate::entity::chat::items::Items;
    use crate::entity::chat::{ChatEvent, Conversation};

    fn renderer() -> Renderer {
        Renderer::new(96.0, "Consolas", 11.0).unwrap()
    }

    fn card_of(card: DelegateCard) -> (Block, f32) {
        let r = renderer();
        let mut c = Conversation::default();
        c.apply(ChatEvent::Delegate { card }, 1);
        let mut items = Items::default();
        items.update(c.entries());
        let row = items.list()[0];
        let open = Open::default();
        let cx = Ctx { r: &r, entries: c.entries(), width: 620.0, zoom: 1.0, open: &open, media: None };
        block::build(&cx, &row, None)
    }

    fn texts(b: &Block) -> String {
        b.doc.pieces.iter().map(|p| p.text.as_str()).collect::<Vec<_>>().join("|")
    }

    #[test]
    fn la_scheda_mostra_agente_motore_compito_stato_e_azioni() {
        let start = now_ms().saturating_sub(42_000);
        let mut card = DelegateCard::new("d1", "documentatore", crate::entity::chat::Engine::Copilot, "Commenta orders.ts", start);
        card.tokens = Some(2_100);
        card.steps.push(DelegateStep {
            kind: crate::entity::chat::StepKind::Read,
            title: "orders.ts".into(),
            status: StepStatus::Done,
            summary: Some("64 righe".into()),
        });
        assert!(card.opens(), "mentre lavora è aperta");
        let (b, _h) = card_of(card);
        let t = texts(&b);
        assert!(t.contains("documentatore") && t.contains("GitHub Copilot") && t.contains("Commenta orders.ts"), "{t}");
        assert!(t.contains("al lavoro") && t.contains("42 s") && t.contains("2,1k token"), "{t}");
        assert!(t.contains("Letto orders.ts") && t.contains("Apri") && t.contains("Ferma"), "{t}");
        assert!(b.hots.iter().any(|h| h.action == Action::DelegateOpen("d1".into())));
        assert!(b.hots.iter().any(|h| h.action == Action::DelegateStop("d1".into())));
    }

    #[test]
    fn a_lavoro_finito_si_richiude_e_mostra_il_resoconto() {
        let mut card = DelegateCard::new("d1", "documentatore", crate::entity::chat::Engine::Copilot, "Commenta orders.ts", 1_000);
        card.finish(
            crate::entity::chat::delegation::DelegateOutcome::Finished,
            Some("Ho commentato createOrder e orderTotal.".into()),
            None,
            Vec::new(),
            59_000,
        );
        assert!(!card.opens(), "a lavoro finito è richiusa");
        let (b, _h) = card_of(card.clone());
        let t = texts(&b);
        assert!(t.contains("finito") && t.contains("58 s"), "{t}");
        assert!(t.contains("Resoconto") && t.contains("Ho commentato createOrder"), "{t}");
        assert!(b.hots.iter().any(|h| h.action == Action::DelegateOpen("d1".into())));
        assert!(!b.hots.iter().any(|h| matches!(h.action, Action::DelegateStop(_))));
        // Aperta mostra il resoconto intero.
        let r = renderer();
        let mut c = Conversation::default();
        c.apply(ChatEvent::Delegate { card }, 1);
        let mut items = Items::default();
        items.update(c.entries());
        let row = items.list()[0];
        let mut open = Open::default();
        open.set(Fold::Row(0), true);
        let cx = Ctx { r: &r, entries: c.entries(), width: 620.0, zoom: 1.0, open: &open, media: None };
        let (b2, _) = block::build(&cx, &row, None);
        let t2 = texts(&b2);
        assert!(t2.contains("Ho commentato createOrder e orderTotal."), "{t2}");
    }

    #[test]
    fn i_file_in_comune_con_un_altro_delegato_dicono_chi_e_aprono_il_diff() {
        let mut card = DelegateCard::new("d1", "revisore", crate::entity::chat::Engine::Codex, "Rivedi", now_ms());
        card.peer_conflicts.push(PeerConflict { path: "src/cart.ts".into(), id: "d2".into(), agent: "documentatore".into() });
        // Aperta dall'utente, qualunque sia lo stato in cui nasce.
        let r = renderer();
        let mut c = Conversation::default();
        c.apply(ChatEvent::Delegate { card }, 1);
        let mut items = Items::default();
        items.update(c.entries());
        let mut open = Open::default();
        open.set(Fold::Row(0), true);
        let cx = Ctx { r: &r, entries: c.entries(), width: 620.0, zoom: 1.0, open: &open, media: None };
        let (b, _) = block::build(&cx, &items.list()[0], None);
        let t = texts(&b);
        assert!(t.contains("modificato anche da «documentatore» (d2)") && t.contains("src/cart.ts · Apri diff"), "{t}");
        assert!(b.hots.iter().any(|h| h.action == Action::Diff("src/cart.ts".into())));
    }

    #[test]
    fn gli_esiti_e_gli_stati_hanno_etichette_diverse() {
        assert_eq!(DelegateStatus::Running.label(), "al lavoro");
        assert_eq!(DelegateStatus::WaitingPermission.label(), "chiede un permesso");
        assert_eq!(DelegateStatus::Finished.label(), "finito");
        assert_eq!(DelegateStatus::Interrupted.label(), "interrotto");
        assert_eq!(DelegateStatus::Error.label(), "errore");
        assert_eq!(DelegateStatus::Rejected.label(), "rifiutato");
        assert!(DelegateStatus::Running.active() && DelegateStatus::WaitingPermission.active());
        assert!(!DelegateStatus::Finished.active() && !DelegateStatus::Interrupted.active());
    }
}
