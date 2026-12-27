//! Testo di una riga del registro senza impaginarla (#246): gli stessi pezzi, nello stesso ordine,
//! che `block.rs` mette nel documento. Ricerca, selezione e copia lo usano anche per le righe mai
//! disegnate, così il registro resta virtualizzato. La corrispondenza è provata da un test: chi
//! cambia cosa mostra un blocco deve cambiare anche questo file.

use super::block::{cols, cut_cols, file_name};
use super::{file_card, steps};
use crate::boundary::platform::gfx::Renderer;
use crate::boundary::ui::rich::{Style, code_lines, flatten};
use crate::entity::chat::items::{Item, clean_output, duration, result, step_result, tail_lines, verb};
use crate::entity::chat::{ChangeKind, Entry, EntryKind, FileChange, Reply, StepKind, StepState, TurnEnd};
use crate::entity::i18n::{fill, tr, tr_str};
use crate::entity::text::markdown::{self, Block as MdBlock, Inline, Node};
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
}

/// La riga si apre e chiude, e com'è se l'utente non dice niente.
pub fn openable(entries: &[Entry], item: &Item) -> Option<bool> {
    let row = &entries[item.first..item.end];
    match &row[0].kind {
        EntryKind::Thinking { text, .. } => (!text.trim().is_empty()).then_some(false),
        EntryKind::Step(head) => (row.len() > 1 || steps::has_detail(head)).then_some(false),
        EntryKind::File(f) => (file_card::lines(f) > 0).then(|| file_card::opens(f)),
        EntryKind::Delegate(card) => Some(card.opens()),
        _ => None,
    }
}

/// Pezzi della riga `item`, aperta o no.
pub fn parts(m: &Measure, entries: &[Entry], item: &Item, open: bool) -> Vec<Part> {
    let mut out = Vec::new();
    let row = &entries[item.first..item.end];
    match &row[0].kind {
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
        EntryKind::Text { text, .. } => markdown_parts(&markdown::parse(text.trim()), &mut out),
        EntryKind::Thinking { text, ended, .. } => {
            let ms = ended.unwrap_or(row[0].at).saturating_sub(row[0].at);
            push(&mut out, tr("Ragionamento").to_string(), "\n");
            if ms >= 1000 {
                push(&mut out, duration(ms), " ");
            }
            if open && !text.trim().is_empty() {
                markdown_parts(&markdown::parse(text.trim()), &mut out);
            }
        }
        EntryKind::Step(_) => group(m, row, open, &mut out),
        EntryKind::File(f) => card(m, f, open && file_card::lines(f) > 0, &mut out),
        EntryKind::Plan { request, reply } => {
            push(&mut out, tr("Piano").to_string(), "\n");
            markdown_parts(&markdown::parse(request.text.trim()), &mut out);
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
        EntryKind::Delegate(card) => {
            push(&mut out, format!("{} · {}", card.agent, card.engine.name()), "\n");
            push(&mut out, tr(card.status.label()).to_string(), " ");
            if !card.task.trim().is_empty() {
                push(&mut out, card.task.trim().to_string(), "\n");
            }
            if open && card.is_active() {
                for step in &card.steps {
                    push(&mut out, format!("{} {}", tr(verb(step.kind, false)), step.title), "\n");
                }
                if !card.conflicts.is_empty() {
                    push(&mut out, tr("File modificato sia da te sia dal delegato:").to_string(), "\n");
                    for path in &card.conflicts {
                        push(&mut out, format!("{} · {}", path, tr("Apri diff")), "\n");
                    }
                }
            }
            if let Some(report) = card.report.as_deref().map(str::trim).filter(|r| !r.is_empty()) {
                if open || !card.is_active() {
                    markdown_parts(&markdown::parse(report), &mut out);
                }
            }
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

fn group(m: &Measure, row: &[Entry], open: bool, out: &mut Vec<Part>) {
    let all_steps: Vec<(&StepState, u64)> = row
        .iter()
        .filter_map(|e| match &e.kind {
            EntryKind::Step(s) => Some((s, e.at)),
            _ => None,
        })
        .collect();
    let Some(&(head, _)) = all_steps.first() else { return };
    let many = all_steps.len() > 1;
    let mut all = Vec::new();
    for n in all_steps.iter().flat_map(|(s, _)| steps::names(s)) {
        if !all.contains(&n) {
            all.push(n);
        }
    }
    let verb = verb(head.step.kind, all.len() > 1);
    let joined = all.iter().map(|(n, _)| n.as_str()).collect::<Vec<_>>().join(", ");
    let said = result(&all_steps).0;
    push(out, verb.to_string(), "\n");
    if !joined.is_empty() {
        push(out, joined.clone(), " ");
    }
    if !said.is_empty() {
        push(out, said.clone(), " ");
    }
    if !open || !(many || steps::has_detail(head)) {
        return;
    }
    // Il nome nella riga è accorciato? Allora il comando intero si vede sotto (`steps::row`).
    let z = m.zoom;
    let style = Style::message();
    let adv = m.r.mono_metrics_pt(style.code_pt * z).0.max(1.0);
    let ui = |t: &str| if t.is_empty() { 0.0 } else { m.r.ui_text_width_sized(t, style.body * z, false) };
    let indent = steps::INDENT * z;
    let x = if head.step.parent.is_some() { indent } else { 0.0 } + indent;
    let x = x + ui(verb) + 8.0 * z;
    let right = m.width - 22.0 * z;
    let used = ui(&said).min((right - x) * 0.45).max(0.0);
    let max_w = right - x - if used > 0.0 { used + 12.0 * z } else { 0.0 };
    let shown = cols(&cut_cols(&joined, (max_w / adv).max(0.0) as usize));
    let cut = shown < cols(&joined);
    for (s, at) in &all_steps {
        if many {
            let mut names = steps::names(s);
            for (n, f) in names.iter_mut().zip(&s.step.files) {
                n.0 = steps::located(f);
            }
            let joined = names.iter().map(|(n, _)| n.as_str()).collect::<Vec<_>>().join(", ");
            if !joined.is_empty() {
                push(out, joined, "\n");
            }
            let said = step_result(s, *at).0;
            if !said.is_empty() {
                push(out, said, " ");
            }
        } else {
            s.step.files.iter().for_each(|f| push(out, steps::located(f), "\n"));
        }
        detail(s, cut, out);
    }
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
fn markdown_parts(nodes: &[Node], out: &mut Vec<Part>) {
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
            MdBlock::List { items, .. } => items.iter().for_each(|i| markdown_parts(&i.body, out)),
            MdBlock::Code { lang, text } => {
                for runs in code_lines(Lang::from_name(lang), text) {
                    push(out, runs.iter().map(|(s, _)| s.as_str()).collect(), "\n");
                }
            }
            MdBlock::Quote(inner) | MdBlock::Alert { body: inner, .. } => markdown_parts(inner, out),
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
                let text = items.iter().map(|i| if i.alt.is_empty() { i.src.as_str() } else { i.alt.as_str() }).collect::<Vec<_>>().join(" ");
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
                markdown_parts(body, out);
            }
            MdBlock::Footnotes(notes) => notes.iter().for_each(|f| markdown_parts(&f.body, out)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::block::{self, Ctx};
    use super::*;
    use crate::entity::chat::items::Items;
    use crate::entity::chat::{Conversation, Recorded};
    use std::collections::HashMap;

    fn conversation(file: &str) -> Conversation {
        let mut c = Conversation::default();
        for l in file.lines().filter(|l| !l.trim().is_empty()) {
            let r: Recorded = serde_json::from_str(l).unwrap();
            c.apply(r.event, r.at);
        }
        c
    }

    /// Ogni riga, aperta e chiusa: gli stessi pezzi del blocco impaginato, con gli stessi
    /// separatori. A schermo un nome può essere accorciato con «…».
    fn same_as_the_blocks(c: &Conversation, width: f32) {
        let r = Renderer::new(96.0, "Consolas", 11.0).unwrap();
        let entries = c.entries();
        let mut items = Items::default();
        items.update(entries);
        let m = Measure { r: &r, width, zoom: 1.0 };
        for item in items.list() {
            for open in [false, true] {
                if open && openable(entries, item).is_none() {
                    continue;
                }
                let chosen: HashMap<usize, bool> = openable(entries, item).map(|_| (item.first, open)).into_iter().collect();
                let cx = Ctx { r: &r, entries, width, zoom: 1.0, open: &chosen };
                let (built, _) = block::build(&cx, item, None);
                let model = parts(&m, entries, item, open);
                let shown: Vec<_> = built.doc.pieces.iter().map(|p| (p.text.as_str(), p.join)).collect();
                assert_eq!(shown.len(), model.len(), "riga {} aperta {open}: {shown:?} / {model:?}", item.first);
                for ((text, join), part) in shown.into_iter().zip(&model) {
                    let cut = text.strip_suffix('…').is_some_and(|t| part.text.starts_with(t));
                    assert!(text == part.text || cut, "riga {}: {text:?} / {:?}", item.first, part.text);
                    assert_eq!(join, part.join, "riga {}: {text:?}", item.first);
                }
            }
        }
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

    #[test]
    fn markdown_keeps_the_order_of_the_layout() {
        let text = "# Titolo\n\n> citazione\n\n- uno\n- due\n\n| a | b |\n|---|---|\n| 1 |   |\n\n```rust\n\tfn f() {}\n\n```\n\n<details><summary>S</summary>\n\ndentro\n</details>\n\n![alt](x.png)\n";
        let mut c = Conversation::default();
        c.apply(crate::entity::chat::ChatEvent::Text { item: "m".into(), text: text.into() }, 1);
        same_as_the_blocks(&c, 700.0);
    }
}
