//! Scheda della delega nella conversazione delegante (#262): nome dell'agente, motore, compito,
//! stato, durata, consumo e pulsanti «Apri» e «Ferma». Nasce chiusa: al lavoro dice che cosa sta
//! facendo, a lavoro finito il resoconto in breve; aperta mostra le ultime righe dei passi o il
//! resoconto per intero.

use super::block::{Action, Builder, Fold, Look};
use super::steps;
use crate::boundary::platform::gfx::Renderer;
use crate::boundary::system::usage::fmt_tokens;
use crate::boundary::ui::rich::{Deco, Paint, UI_FONT};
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
/// Riga di ciò che il delegato sta facendo, a scheda chiusa.
const LINE_H: f32 = 22.0;
/// Righe visive dei passi mostrate a scheda aperta.
const STEP_LINES: usize = 10;
const BUTTON_H: f32 = 24.0;
/// Righe visive del compito mostrate in una scheda aperta: il resto si legge nel pane.
const TASK_LINES: usize = 3;
/// Caratteri di una riga del compito che si misurano: un compito può essere una riga lunghissima.
const TASK_CHARS: usize = 800;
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
    if card.is_active() {
        HEAD_H + LINE_H + 4.0 + BUTTON_H + 8.0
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
            let mut detail = card.engine.name().to_string();
            for part in [card.model.as_deref().map(visible), Some(task)].into_iter().flatten().filter(|p| !p.is_empty()) {
                detail.push_str(" · ");
                detail.push_str(&part);
            }
            b.label(&detail, detail_x, 0.0, head, detail_room, false, Paint::Muted, " ");
        }
    }
    b.block.doc.pieces.extend(after);
    b.y = head;

    if open {
        body(b, card);
    } else if card.is_active() {
        working(b, card);
    } else {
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

/// Scheda chiusa di chi lavora: che cosa sta facendo adesso e i pulsanti.
fn working(b: &mut Builder, card: &DelegateCard) {
    let x = b.z(PAD);
    let inner = (b.cx.width - 2.0 * x).max(1.0);
    let (text, ink) = activity(card);
    let h = b.z(LINE_H);
    b.label(&text, x, b.y, h, inner, false, ink, "\n");
    b.y += h + b.z(4.0);
    running_actions(b, card);
    b.y += b.z(8.0);
}

fn activity(card: &DelegateCard) -> (String, Paint) {
    if card.status == DelegateStatus::WaitingPermission {
        return (tr("Aspetta un permesso dall'utente").to_string(), Paint::Warn);
    }
    let text = match card.steps.last() {
        Some(step) => step_text(step),
        None => tr("Comincia a lavorare…").to_string(),
    };
    (text, Paint::Muted)
}

fn running_actions(b: &mut Builder, card: &DelegateCard) {
    actions(
        b,
        &[
            (tr("Apri").to_string(), Action::DelegateOpen(card.id.clone()), Paint::Accent),
            (tr("Ferma").to_string(), Action::DelegateStop(card.id.clone()), Paint::Err),
        ],
    );
}

fn body(b: &mut Builder, card: &DelegateCard) {
    separator(b);
    let x = b.z(PAD);
    let inner = (b.cx.width - 2.0 * x).max(1.0);
    let body = b.z(b.style.body);
    if card.is_active() {
        let task = task_opening(b.cx.r, &card.task, body, inner);
        if !task.is_empty() {
            b.y += b.para(&task, x, inner, body, false, Paint::Fg);
            b.y += b.z(4.0);
        }
        if card.status == DelegateStatus::WaitingPermission {
            b.y += b.para(tr("Aspetta un permesso dall'utente"), x, inner, body, false, Paint::Warn);
            b.y += b.z(4.0);
        }
        last_steps(b, x, inner, card);
        if !card.steps.is_empty() {
            b.y += b.z(4.0);
        }
        conflicts(b, x, inner, card);
        running_actions(b, card);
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

fn step_text(step: &DelegateStep) -> String {
    let title = if step.title.trim().is_empty() { "..." } else { step.title.trim() };
    format!("{} {}", tr(items::verb(step.kind, false)), one_line(&visible(title), 120))
}

/// Una riga visiva di un passo.
struct StepLine<'a> {
    step: &'a DelegateStep,
    /// La prima riga del passo: ha l'icona e l'esito.
    first: bool,
    text: String,
    join: &'static str,
}

/// `text` mandato a capo dentro `room`, fra le parole (o dentro una parola che non ci sta da sola);
/// con ogni riga il separatore che la unisce alla precedente quando si copia.
fn wrap(r: &Renderer, text: &str, size: f32, room: f32) -> Vec<(String, &'static str)> {
    let fits = |s: &str| r.text_layout(s, UI_FONT, size, false, 100_000.0, false, &[]).is_none_or(|(l, _)| l.widths().1 <= room);
    if fits(text) {
        return vec![(text.to_string(), "\n")];
    }
    let mut out = Vec::new();
    let mut line = String::new();
    let mut join = "\n";
    for word in text.split(' ') {
        let longer = if line.is_empty() { word.to_string() } else { format!("{line} {word}") };
        if fits(&longer) {
            line = longer;
            continue;
        }
        if !line.is_empty() {
            out.push((std::mem::take(&mut line), join));
            join = " ";
        }
        let mut rest: Vec<char> = word.chars().collect();
        while rest.len() > 1 && !fits(&rest.iter().collect::<String>()) {
            // Il prefisso più lungo che ci sta, almeno un carattere.
            let (mut low, mut high) = (1, rest.len() - 1);
            while low < high {
                let mid = (low + high).div_ceil(2);
                if fits(&rest[..mid].iter().collect::<String>()) {
                    low = mid;
                } else {
                    high = mid - 1;
                }
            }
            out.push((rest.drain(..low).collect(), join));
            join = "";
        }
        line = rest.into_iter().collect();
    }
    if !line.is_empty() {
        out.push((line, join));
    }
    out
}

/// Le prime [`TASK_LINES`] righe visive del compito dato a un agente, con «…» se continua.
pub(super) fn task_opening(r: &Renderer, task: &str, size: f32, room: f32) -> String {
    let room = room - r.ui_text_width_sized("…", size, false);
    let mut source = task.lines().map(str::trim).filter(|l| !l.is_empty());
    let (mut lines, mut cut) = (Vec::new(), false);
    while lines.len() < TASK_LINES {
        let Some(line) = source.next() else { break };
        let head: String = line.chars().take(TASK_CHARS).collect();
        cut |= head.len() < line.len();
        lines.extend(wrap(r, &visible(&head), size, room).into_iter().map(|(text, _)| text));
    }
    cut |= lines.len() > TASK_LINES || source.next().is_some();
    lines.truncate(TASK_LINES);
    let mut out = lines.join("\n");
    if cut {
        out.push('…');
    }
    out
}

/// Le ultime [`STEP_LINES`] righe visive dei passi e, sopra, quante ne restano fuori.
fn last_steps(b: &mut Builder, x: f32, w: f32, card: &DelegateCard) {
    let size = b.z(b.style.body);
    let mut lines = Vec::new();
    for step in &card.steps {
        let (result, _) = step_result(step);
        // Il posto dell'esito resta libero su tutte le righe del passo.
        let used = match b.cx.r.text_layout(&result, UI_FONT, size, false, 100_000.0, false, &[]) {
            Some((l, _)) if !result.is_empty() => l.widths().1.min(b.z(140.0)) + b.z(8.0),
            _ => 0.0,
        };
        let room = (w - b.z(20.0) - used).max(b.z(30.0));
        for (i, (text, join)) in wrap(b.cx.r, &step_text(step), size, room).into_iter().enumerate() {
            lines.push(StepLine { step, first: i == 0, text, join });
        }
    }
    let hidden = lines.len().saturating_sub(STEP_LINES);
    if hidden > 0 {
        earlier(b, x, w, hidden, &card.id);
        if let Some(line) = lines.get_mut(hidden) {
            line.join = "\n";
        }
    }
    for line in &lines[hidden..] {
        step_line(b, x, w, line);
    }
}

/// «… N righe prima · Apri».
fn earlier(b: &mut Builder, x: f32, w: f32, hidden: usize, id: &str) {
    let (y, h) = (b.y, b.z(ROW_H));
    let text = if hidden == 1 { tr("… 1 riga prima ·").to_string() } else { fill("… {} righe prima ·", &[&hidden.to_string()]) };
    let used = b.label(&text, x, y, h, w, false, Paint::Muted, "\n") + b.z(6.0);
    let aw = b.label(tr("Apri"), x + used, y, h, w - used, false, Paint::Accent, " ");
    if aw > 0.0 {
        b.hot(Rect::new(x + used, y + b.z(2.0), aw, h - b.z(4.0)), Action::DelegateOpen(id.to_string()), Look::Underline);
    }
    b.y += h;
}

fn step_line(b: &mut Builder, x: f32, w: f32, line: &StepLine) {
    let y = b.y;
    let h = b.z(ROW_H);
    let tx = x + b.z(20.0);
    let right = x + w;
    let from = b.block.doc.pieces.len();
    let mut rw = 0.0;
    if line.first {
        let icon = steps::icon(line.step.kind);
        b.deco(Deco::Glyph { code: icon, x, y, w: b.z(14.0), h, size: b.z(12.0), c: Paint::Muted });
        let (result, ink) = step_result(line.step);
        if !result.is_empty() {
            rw = b.label(&result, right, y, h, b.z(140.0), true, ink, " ");
        }
    }
    let mut after = b.block.doc.pieces.split_off(from);
    after.reverse();
    let room = if rw > 0.0 { right - rw - b.z(8.0) - tx } else { right - tx };
    if room > 0.0 {
        b.label(&line.text, tx, y, h, room, false, Paint::Fg, line.join);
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
        assert!(!card.opens(), "nasce chiusa anche mentre lavora");
        let (b, _h) = card_of(card);
        assert!(!b.open);
        let t = texts(&b);
        assert!(t.contains("documentatore") && t.contains("GitHub Copilot") && t.contains("Commenta orders.ts"), "{t}");
        assert!(t.contains("al lavoro") && t.contains("42 s") && t.contains("2,1k token"), "{t}");
        assert!(t.contains("Letto orders.ts") && t.contains("Apri") && t.contains("Ferma"), "{t}");
        assert!(b.hots.iter().any(|h| h.action == Action::DelegateOpen("d1".into())));
        assert!(b.hots.iter().any(|h| h.action == Action::DelegateStop("d1".into())));
    }

    fn read(title: &str) -> DelegateStep {
        DelegateStep { kind: crate::entity::chat::StepKind::Read, title: title.into(), status: StepStatus::Done, summary: None }
    }

    fn working_card(steps: Vec<DelegateStep>) -> DelegateCard {
        let mut card = DelegateCard::new("d1", "documentatore", crate::entity::chat::Engine::Copilot, "Commenta", 0);
        card.steps = steps;
        card
    }

    /// La scheda con la scelta dell'utente `open`.
    fn chosen(card: DelegateCard, width: f32, open: bool) -> Block {
        let r = renderer();
        let mut c = Conversation::default();
        c.apply(ChatEvent::Delegate { card }, 1);
        let mut items = Items::default();
        items.update(c.entries());
        let mut choice = Open::default();
        choice.set(Fold::Row(0), open);
        let cx = Ctx { r: &r, entries: c.entries(), width, zoom: 1.0, open: &choice, media: None };
        block::build(&cx, &items.list()[0], None).0
    }

    #[test]
    fn chiusa_al_lavoro_dice_che_cosa_fa_con_i_pulsanti() {
        let card = working_card(vec![read("a.rs"), read("b.rs")]);
        let (b, _h) = card_of(card.clone());
        let t = texts(&b);
        assert!(t.ends_with("Letto b.rs|Apri|Ferma") && !t.contains("a.rs"), "{t}");
        let (b, _h) = card_of(working_card(Vec::new()));
        assert!(texts(&b).contains("Comincia a lavorare…|Apri|Ferma"), "{}", texts(&b));
        let mut waiting = card;
        waiting.status = DelegateStatus::WaitingPermission;
        let (b, _h) = card_of(waiting);
        let t = texts(&b);
        assert!(t.contains("Aspetta un permesso dall'utente|Apri|Ferma") && !t.contains("b.rs"), "{t}");
    }

    #[test]
    fn aperta_mostra_solo_le_ultime_dieci_righe() {
        let card = working_card((1..=25).map(|i| read(&format!("passo{i}"))).collect());
        let b = chosen(card, 620.0, true);
        let t = texts(&b);
        assert!(t.contains("… 15 righe prima ·|Apri|Letto passo16|"), "{t}");
        assert!(t.contains("Letto passo25|Apri|Ferma") && !t.contains("passo15"), "{t}");
        assert_eq!(b.doc.pieces.iter().filter(|p| p.text.starts_with("Letto ")).count(), 10);
        let opens = b.hots.iter().filter(|h| h.action == Action::DelegateOpen("d1".into())).count();
        assert_eq!(opens, 2, "il rimando e il pulsante");
    }

    #[test]
    fn aperta_con_poche_righe_non_rimanda() {
        let card = working_card((1..=10).map(|i| read(&format!("passo{i}"))).collect());
        let t = texts(&chosen(card, 620.0, true));
        assert!(t.contains("passo1|") && t.contains("passo10") && !t.contains("prima"), "{t}");
    }

    #[test]
    fn un_passo_che_va_a_capo_conta_per_righe_visive() {
        let long = format!("INIZIO {}FINE", "parola ".repeat(12));
        let mut steps = vec![read(&long)];
        steps.extend((1..=9).map(|i| read(&format!("passo{i}"))));
        let b = chosen(working_card(steps), 360.0, true);
        let t = texts(&b);
        // Del passo lungo resta solo la coda: nove passi brevi e la sua ultima riga.
        assert!(t.contains("righe prima") || t.contains("1 riga prima"), "{t}");
        assert!(t.contains("FINE") && !t.contains("INIZIO"), "{t}");
        assert!(t.contains("passo1|") && t.contains("passo9"), "{t}");
        // Da solo va a capo senza tagli.
        let b = chosen(working_card(vec![read(&long)]), 360.0, true);
        let rows: Vec<_> = b.doc.pieces.iter().filter(|p| p.text.contains("parola")).collect();
        assert!(rows.len() > 1 && rows.windows(2).all(|r| r[1].y > r[0].y), "{}", texts(&b));
        let whole = rows.iter().map(|p| format!("{}{}", if p.join == " " { " " } else { "" }, p.text)).collect::<String>();
        assert_eq!(whole, format!("Letto {long}"));
    }

    #[test]
    fn una_parola_piu_larga_della_riga_si_spezza() {
        let r = renderer();
        let word = "x".repeat(200);
        let lines = wrap(&r, &word, 13.0, 100.0);
        assert!(lines.len() > 1 && lines.iter().skip(1).all(|(_, join)| join.is_empty()));
        assert_eq!(lines.into_iter().map(|(t, _)| t).collect::<String>(), word);
    }

    #[test]
    fn aperta_a_mano_resta_aperta_alla_fine() {
        let mut card = working_card(vec![read("a.rs")]);
        assert!(chosen(card.clone(), 620.0, true).open);
        card.finish(crate::entity::chat::delegation::DelegateOutcome::Finished, Some("Tutto fatto.".into()), None, Vec::new(), 1);
        let b = chosen(card, 620.0, true);
        assert!(b.open && texts(&b).contains("Tutto fatto."), "{}", texts(&b));
    }

    #[test]
    fn la_stima_segue_la_scheda_chiusa() {
        let mut card = working_card((1..=25).map(|i| read(&format!("passo{i}"))).collect());
        let (_, h) = card_of(card.clone());
        assert!((guess(&card) - h).abs() <= 2.0, "{} / {h}", guess(&card));
        card.finish(crate::entity::chat::delegation::DelegateOutcome::Finished, None, None, Vec::new(), 1);
        let (_, h) = card_of(card.clone());
        assert!((guess(&card) - h).abs() <= 2.0, "{} / {h}", guess(&card));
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
