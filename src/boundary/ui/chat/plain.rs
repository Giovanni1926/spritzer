//! Testo di una riga del registro senza impaginarla (#246): gli stessi pezzi, nello stesso ordine,
//! che `block.rs` mette nel documento. Ricerca, selezione e copia lo usano anche per le righe mai
//! disegnate, così il registro resta virtualizzato. La corrispondenza è provata da un test: chi
//! cambia cosa mostra un blocco deve cambiare anche questo file.

use super::block::{self, Fold, Media, Open, cols, cut_cols, file_name};
use super::{delegate_card, file_card, reports_row, steps, subagent_card};
use crate::boundary::platform::gfx::Renderer;
use crate::boundary::system::md_assets::{self, Request, State as Asset};
use crate::boundary::ui::rich::{Style, code_lines, details_open, flatten};
use crate::entity::chat::items::{Item, clean_output, duration, result, step_result, tail_lines};
use crate::entity::chat::{ChangeKind, Entry, EntryKind, FileChange, Reply, StepKind, StepState, TurnEnd};
use crate::entity::chat::task::TaskView;
use crate::entity::i18n::{fill, tr, tr_str};
use crate::entity::text::markdown::{self, Block as MdBlock, Img, Inline, Node};
use crate::entity::text::syntax::Lang;

/// Un pezzo di testo e il separatore che lo precede quando si copia.
#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    pub text: String,
    pub join: &'static str,
}

/// Misure del blocco, per ciò che dipende dalla larghezza.
pub struct Measure<'a> {
    pub r: &'a Renderer,
    pub width: f32,
    pub zoom: f32,
    pub media: Option<Media<'a>>,
}

/// Nella riga c'è qualcosa che può essere chiuso: per cercarci dentro va guardata anche aperta.
pub fn folds(entries: &[Entry], item: &Item) -> bool {
    let row = &entries[item.first..item.end];
    match &row[0].kind {
        EntryKind::Thinking { text, .. } => !text.trim().is_empty(),
        EntryKind::Step(head) => row.len() > 1 || head.step.kind == StepKind::Task || steps::has_detail(head),
        EntryKind::File(f) => file_card::lines(f) > 0,
        EntryKind::Delegate(_) => true,
        EntryKind::User(u) => u.reports > 0,
        EntryKind::Text { text, .. } => text.contains("<details"),
        EntryKind::Plan { request, .. } => request.text.contains("<details"),
        _ => false,
    }
}

/// Pezzi della riga `item`, con aperto ciò che dice `open`.
pub fn parts(m: &Measure, entries: &[Entry], item: &Item, open: &Open) -> Vec<Part> {
    let row_open = |default| open.is(Fold::Row(item.first), default);
    let mut out = Vec::new();
    let row = &entries[item.first..item.end];
    match &row[0].kind {
        EntryKind::User(u) if u.reports > 0 => {
            push(&mut out, reports_row::title(u), "\n");
            push(&mut out, reports_row::sender(u), " ");
            if row_open(false) {
                push(&mut out, reports_row::body(u), "\n");
            }
        }
        EntryKind::User(u) => {
            if let Some(from) = &u.from {
                push(&mut out, fill("Compito da {}", &[from]), "\n");
            }
            if !u.text.trim_end().is_empty() {
                push(&mut out, u.text.trim_end().to_string(), "\n");
            }
            if !u.attachments.is_empty() {
                let names: Vec<&str> = u.attachments.iter().map(|a| file_name(&a.path)).collect();
                push(&mut out, fill("Allegati: {}", &[&names.join(", ")]), "\n");
            }
        }
        EntryKind::Text { text, done, .. } => markdown_parts(m, item, text.trim(), !*done, open, &mut out),
        EntryKind::Thinking { text, ended, .. } => {
            let ms = ended.unwrap_or(row[0].at).saturating_sub(row[0].at);
            thought(m, item, Fold::Row(item.first), text, ms, open, &mut out);
        }
        EntryKind::Step(s) if s.step.kind == StepKind::Task => task(m, entries, item, open, &mut out),
        EntryKind::Step(_) => group(m, item, row, open, &mut out),
        EntryKind::File(f) => card(m, f, file_card::lines(f) > 0 && row_open(false), &mut out),
        EntryKind::Plan { request, reply } => {
            push(&mut out, tr("Piano").to_string(), "\n");
            markdown_parts(m, item, request.text.trim(), false, open, &mut out);
            match reply {
                Some(Reply::Approve { .. }) => push(&mut out, tr("Piano approvato").to_string(), "\n"),
                Some(Reply::Deny { message }) => push(&mut out, denied(tr("Piano da rivedere"), message.as_deref()), "\n"),
                _ => {}
            }
        }
        EntryKind::Question { request, reply } => {
            let answers = match reply {
                Some(Reply::Answers { answers }) => answers.as_slice(),
                _ => &[],
            };
            for (i, q) in request.questions.iter().enumerate() {
                push(&mut out, q.text.trim().to_string(), "\n");
                if let Some(a) = answers.get(i) {
                    let said: Vec<&str> = a.choices.iter().map(String::as_str).chain(a.text.as_deref()).filter(|t| !t.trim().is_empty()).collect();
                    if !said.is_empty() {
                        push(&mut out, said.join(", "), "\n");
                    }
                }
            }
            if let Some(Reply::Deny { message }) = reply {
                push(&mut out, denied(tr("Senza risposta"), message.as_deref()), "\n");
            }
        }
        EntryKind::Error(e) => {
            push(&mut out, tr_str(&e.message).to_string(), "\n");
            if let Some(d) = e.detail.as_deref().map(str::trim).filter(|d| !d.is_empty()) {
                terminal(d, &mut out);
            }
        }
        EntryKind::Stopped(end) => {
            let text = tr(if *end == TurnEnd::Interrupted { "Interrotto" } else { "Non completato" });
            push(&mut out, text.to_string(), "\n");
        }
        // Cosa mostra la scheda dipende da larghezza e scelte: i pezzi sono quelli del suo blocco.
        EntryKind::Delegate(_) => {
            let cx = block::Ctx { r: m.r, entries, width: m.width, zoom: m.zoom, open, media: m.media };
            let (built, _) = block::build(&cx, item, None);
            out.extend(built.doc.pieces.into_iter().map(|p| Part { text: p.text, join: p.join }));
        }
    }
    out
}

fn push(out: &mut Vec<Part>, text: String, join: &'static str) {
    out.push(Part { text, join });
}

fn denied(what: &str, message: Option<&str>) -> String {
    message.map(str::trim).filter(|m| !m.is_empty()).map_or(what.to_string(), |m| format!("{what}: {m}"))
}

fn terminal(text: &str, out: &mut Vec<Part>) {
    let (text, _) = tail_lines(text, steps::MAX_LINES, steps::MAX_BYTES);
    let text = clean_output(text);
    let text = text.trim_matches('\n').trim_end();
    if !text.is_empty() {
        push(out, text.to_string(), "\n");
    }
}

/// Il nome nella riga è accorciato? Allora il comando intero si vede sotto (`steps::row`). `x` è dove
/// comincia il testo dopo l'icona.
fn is_cut(m: &Measure, x: f32, verb: &str, names: &str, said: &str) -> bool {
    let z = m.zoom;
    let style = Style::message();
    let adv = m.r.mono_metrics_pt(style.code_pt * z).0.max(1.0);
    let ui = |t: &str| if t.is_empty() { 0.0 } else { m.r.ui_text_width_sized(t, style.body * z, false) };
    let x = x + ui(verb) + 8.0 * z;
    let right = m.width - 22.0 * z;
    let used = ui(said).min((right - x) * 0.45).max(0.0);
    let max_w = right - x - if used > 0.0 { used + 12.0 * z } else { 0.0 };
    cols(&cut_cols(names, (max_w / adv).max(0.0) as usize)) < cols(names)
}

/// Riga di uno o più passi; restituisce i nomi uniti.
fn step_row(h: &steps::Head, said: &str, out: &mut Vec<Part>) -> String {
    let names = h.names.iter().map(|(n, _)| n.as_str()).collect::<Vec<_>>().join(", ");
    push(out, h.verb.clone(), "\n");
    if !names.is_empty() {
        push(out, names.clone(), " ");
    }
    if !said.is_empty() {
        push(out, said.to_string(), " ");
    }
    names
}

/// Ragionamento finito (`steps::thought`).
fn thought(m: &Measure, item: &Item, fold: Fold, text: &str, ms: u64, open: &Open, out: &mut Vec<Part>) {
    push(out, tr("Ragionamento").to_string(), "\n");
    if ms >= 1000 {
        push(out, duration(ms), " ");
    }
    if open.is(fold, false) && !text.trim().is_empty() {
        markdown_parts(m, item, text.trim(), false, open, out);
    }
}

fn group(m: &Measure, item: &Item, row: &[Entry], open: &Open, out: &mut Vec<Part>) {
    let first = item.first;
    let all: Vec<(&StepState, u64)> = steps::steps_of(row).map(|(_, s, at)| (s, at)).collect();
    let Some(&(one, _)) = all.first() else { return };
    let many = steps::parts_of(row).count() > 1;
    let head = steps::head(&all);
    let said = result(&all).0;
    let names = step_row(&head, &said, out);
    if !(many || steps::has_detail(one)) || !open.is(Fold::Row(first), false) {
        return;
    }
    let indent = steps::INDENT * m.zoom;
    let x = if one.step.parent.is_some() { indent } else { 0.0 } + indent;
    if !many {
        one.step.files.iter().for_each(|f| push(out, steps::located(f), "\n"));
        return detail(one, is_cut(m, x, &head.verb, &names, &said), out);
    }
    for (i, part) in steps::parts_of(row) {
        let fold = Fold::Step(first, first + i);
        match part {
            steps::Part::Step(s, at) => inner(m, fold, s, at, x, open, out),
            steps::Part::Thought(text, ms) => thought(m, item, fold, text, ms, open, out),
        }
    }
}

/// Un passo dentro una riga aperta che comincia da `x` (`steps::inner_row`).
fn inner(m: &Measure, fold: Fold, s: &StepState, at: u64, x: f32, open: &Open, out: &mut Vec<Part>) {
    let head = steps::inner(s);
    let said = step_result(s, at).0;
    let names = step_row(&head, &said, out);
    if steps::has_more(s) && open.is(fold, false) {
        detail(s, is_cut(m, x + steps::INDENT * m.zoom, &head.verb, &names, &said), out);
    }
}

/// Scheda di un subagente (`subagent_card.rs`).
fn task(m: &Measure, entries: &[Entry], item: &Item, open: &Open, out: &mut Vec<Part>) {
    let Some(t) = TaskView::of(entries, item.first) else { return };
    let shown = open.is(Fold::Row(item.first), false);
    push(out, subagent_card::title(t.step), "\n");
    if let Some(who) = t.step.step.who() {
        push(out, who, " ");
    }
    push(out, subagent_card::status(&t).0, " ");
    if shown {
        if let Some(d) = t.step.step.detail.as_deref().map(str::trim).filter(|d| !d.is_empty()) {
            let z = m.zoom;
            let room = (m.width - 2.0 * subagent_card::PAD * z).max(1.0);
            push(out, delegate_card::task_opening(m.r, d, Style::message().body * z, room), "\n");
        }
        for (i, s, at) in &t.steps {
            inner(m, Fold::Step(item.first, *i), s, *at, subagent_card::PAD * m.zoom, open, out);
        }
        let said = t.step.output.trim();
        if !said.is_empty() {
            markdown_parts(m, item, said, t.running(), open, out);
        }
    } else if t.running() {
        push(out, subagent_card::activity(&t), "\n");
    }
    subagent_card::buttons(&t, shown).into_iter().for_each(|b| push(out, b.to_string(), " "));
}

fn detail(s: &StepState, cut: bool, out: &mut Vec<Part>) {
    let title = s.step.title.trim();
    if s.step.files.is_empty() && (cut || title.contains('\n')) && !title.is_empty() {
        terminal(title, out);
    }
    if let Some(d) = s.step.detail.as_deref().map(str::trim).filter(|d| !d.is_empty()) {
        if s.step.kind == StepKind::Tool {
            terminal(d, out);
        } else {
            push(out, d.to_string(), "\n");
        }
    }
    if !s.output.trim().is_empty() {
        let (_, long) = tail_lines(&s.output, steps::MAX_LINES, steps::MAX_BYTES);
        if long || s.truncated {
            push(out, tr("Solo le ultime righe").to_string(), "\n");
        }
        terminal(&s.output, out);
    }
}

fn card(m: &Measure, f: &FileChange, open: bool, out: &mut Vec<Part>) {
    let z = m.zoom;
    push(out, file_card::title(f).0, "\n");
    let (added, removed) = f.diff.counts();
    if m.width > 400.0 * z {
        push(out, tr("Apri diff").to_string(), " ");
    }
    let kind = match f.kind {
        ChangeKind::Add => tr("nuovo"),
        ChangeKind::Delete => tr("eliminato"),
        ChangeKind::Modify | ChangeKind::Rename(_) => "",
    };
    if !kind.is_empty() && m.width > 300.0 * z {
        push(out, kind.to_string(), " ");
    }
    for (n, sign) in [(added, '+'), (removed, '−')] {
        if n > 0 {
            push(out, format!("{sign}{n}"), " ");
        }
    }
    if !open {
        return;
    }
    for l in f.diff.hunks.iter().flat_map(|h| &h.lines).take(file_card::MAX_LINES) {
        push(out, cut_cols(&file_card::expand_tabs(&l.text), file_card::MAX_COLS), "\n");
    }
    let more = file_card::lines(f).saturating_sub(file_card::MAX_LINES);
    if more > 0 {
        push(out, fill("altre righe: {}", &[&more.to_string()]), "\n");
    }
}

/// Pezzi di un testo Markdown, come li impagina `rich::markdown` per i messaggi.
struct Md<'a> {
    media: Option<Media<'a>>,
    hold: usize,
    sections: Vec<bool>,
    next: usize,
}

/// `item` è la riga che contiene il testo; `growing` = sta ancora arrivando.
fn markdown_parts(m: &Measure, item: &Item, text: &str, growing: bool, open: &Open, out: &mut Vec<Part>) {
    let nodes = markdown::parse(text);
    let mut md = Md { media: m.media, hold: block::hold(&nodes, growing), sections: block::sections(&nodes, item.first, 0, open), next: 0 };
    md.parts(&nodes, out);
}

impl Md<'_> {
    fn parts(&mut self, nodes: &[Node], out: &mut Vec<Part>) {
        let inline = |inl: &[Inline], out: &mut Vec<Part>| {
            let text = flatten(inl).0;
            if !text.is_empty() {
                push(out, text, "\n");
            }
        };
        for n in nodes {
            match &n.block {
                MdBlock::Heading { content, .. } => inline(content, out),
                MdBlock::Paragraph(inl) => inline(inl, out),
                MdBlock::List { items, .. } => items.iter().for_each(|i| self.parts(&i.body, out)),
                MdBlock::Code { lang, text } => {
                    if lang.eq_ignore_ascii_case("mermaid") && !text.trim().is_empty() && md_assets::MERMAID && n.line < self.hold && let Some(media) = self.media {
                        // Il disegno non ha testo; se non è riuscito si vedono il motivo e il sorgente.
                        let Some(Asset::Failed(e)) = md_assets::peek(&Request::Mermaid { code: text.clone(), dark: media.dark }) else { continue };
                        push(out, fill("Diagramma non disegnabile: {}", &[&e]), "\n");
                    }
                    for runs in code_lines(Lang::from_name(lang), text) {
                        push(out, runs.iter().map(|(s, _)| s.as_str()).collect(), "\n");
                    }
                }
                MdBlock::Quote(inner) | MdBlock::Alert { body: inner, .. } => self.parts(inner, out),
                MdBlock::Rule => {}
                MdBlock::Table(t) => {
                    if t.align.is_empty() {
                        continue;
                    }
                    for row in std::iter::once(&t.head).chain(&t.rows) {
                        for c in 0..t.align.len() {
                            let text = flatten(row.get(c).map(Vec::as_slice).unwrap_or(&[])).0;
                            push(out, text, if c == 0 { "\n" } else { "\t" });
                        }
                    }
                }
                MdBlock::Images { items, .. } => {
                    let drawn = |i: &Img| self.media.filter(|_| n.line < self.hold).and_then(|m| md_assets::on_disk(&i.src, m.base)).is_some_and(|r| !matches!(md_assets::peek(&r), Some(Asset::Failed(_))));
                    let text = items.iter().filter(|i| !drawn(i)).map(|i| if i.alt.is_empty() { i.src.as_str() } else { i.alt.as_str() }).collect::<Vec<_>>().join(" ");
                    if !text.is_empty() {
                        push(out, text, "\n");
                    }
                }
                MdBlock::Details { summary, body, .. } => {
                    if summary.is_empty() {
                        push(out, tr("Dettagli").to_string(), "\n");
                    } else {
                        inline(summary, out);
                    }
                    let open = self.media.is_none() || self.sections.get(self.next).copied().unwrap_or(true);
                    self.next += 1;
                    if open {
                        self.parts(body, out);
                    } else {
                        // Le sezioni dentro una chiusa contano lo stesso.
                        let mut inside = Vec::new();
                        details_open(body, &mut inside);
                        self.next += inside.len();
                    }
                }
                MdBlock::Footnotes(notes) => notes.iter().for_each(|f| self.parts(&f.body, out)),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::block::Ctx;
    use super::*;
    use crate::entity::chat::items::Items;
    use crate::entity::chat::{Conversation, Recorded};
    use std::collections::HashSet;
    use std::path::Path;

    fn conversation(file: &str) -> Conversation {
        let mut c = Conversation::default();
        for l in file.lines().filter(|l| !l.trim().is_empty()) {
            let r: Recorded = serde_json::from_str(l).unwrap();
            c.apply(r.event, r.at);
        }
        c
    }

    /// Ogni riga, com'è nata, aperta e chiusa: gli stessi pezzi del blocco impaginato, con gli stessi
    /// separatori. A schermo un nome può essere accorciato con «…».
    fn same_as_the_blocks(c: &Conversation, width: f32) {
        let r = Renderer::new(96.0, "Consolas", 11.0).unwrap();
        let entries = c.entries();
        let mut items = Items::default();
        items.update(entries);
        let media = Some(Media { base: Path::new(""), dark: true });
        let m = Measure { r: &r, width, zoom: 1.0, media };
        for item in items.list() {
            let mut closed = Open::default();
            closed.set(Fold::Row(item.first), false);
            // La riga aperta con i passi ancora chiusi, e aperta per intero.
            let mut row = Open::default();
            row.set(Fold::Row(item.first), true);
            let whole = Open::default().with_whole(HashSet::from([item.first]));
            let untouched = Open::default();
            for (open, how) in [(&untouched, "com'è"), (&closed, "no"), (&row, "sì"), (&whole, "tutta")] {
                let cx = Ctx { r: &r, entries, width, zoom: 1.0, open, media };
                let (built, _) = block::build(&cx, item, None);
                let model = parts(&m, entries, item, open);
                let shown: Vec<_> = built.doc.pieces.iter().map(|p| (p.text.as_str(), p.join)).collect();
                assert_eq!(shown.len(), model.len(), "riga {} aperta {how}: {shown:?} / {model:?}", item.first);
                for ((text, join), part) in shown.into_iter().zip(&model) {
                    let cut = text.strip_suffix('…').is_some_and(|t| part.text.starts_with(t));
                    assert!(text == part.text || cut, "riga {}: {text:?} / {:?}", item.first, part.text);
                    assert_eq!(join, part.join, "riga {}: {text:?}", item.first);
                }
            }
        }
    }

    #[test]
    fn a_delegation_card_reads_as_it_shows() {
        use crate::entity::chat::delegation::{DelegateCard, DelegateStep};
        use crate::entity::chat::{ChatEvent, Engine, StepStatus};
        let mut card = DelegateCard::new("d1", "documentatore", Engine::Copilot, "Commenta", 0);
        card.steps = (1..=25)
            .map(|i| DelegateStep { kind: StepKind::Read, title: format!("passo{i}"), status: StepStatus::Done, summary: None })
            .collect();
        let mut c = Conversation::default();
        c.apply(ChatEvent::Delegate { card }, 1);
        same_as_the_blocks(&c, 360.0);
    }

    #[test]
    fn the_text_of_a_row_is_the_one_of_its_block() {
        for file in [
            include_str!("../../../../tests/fixtures/chat/turno.jsonl"),
            include_str!("../../../../tests/fixtures/chat/domande.jsonl"),
        ] {
            let c = conversation(file);
            for width in [700.0, 360.0] {
                same_as_the_blocks(&c, width);
            }
        }
    }

    /// I resoconti mandati da Spritzer (#289): la ricerca li trova anche a riga chiusa.
    #[test]
    fn the_reports_row_matches_its_block() {
        let mut c = Conversation::default();
        c.send(crate::entity::chat::wake::message(&["Fatto uno.".into(), "Fatto due.".into()]), 1);
        same_as_the_blocks(&c, 700.0);
        let mut items = Items::default();
        items.update(c.entries());
        assert!(folds(c.entries(), &items.list()[0]));
    }

    #[test]
    fn markdown_keeps_the_order_of_the_layout() {
        let text = "# Titolo\n\n> citazione\n\n- uno\n- due\n\n| a | b |\n|---|---|\n| 1 |   |\n\n```rust\n\tfn f() {}\n\n```\n\n<details><summary>S</summary>\n\ndentro\n\n<details open><summary>T</summary>\n\npiù dentro\n</details>\n</details>\n\n<details open><summary>U</summary>\n\naperta\n</details>\n\n![alt](x.png)\n\n![due](https://example.com/y.png)\n";
        let mut c = Conversation::default();
        c.apply(crate::entity::chat::ChatEvent::Text { item: "m".into(), text: text.into() }, 1);
        same_as_the_blocks(&c, 700.0);
    }
}
