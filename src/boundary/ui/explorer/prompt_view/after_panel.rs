//! Scheda «Dopo» del Prompt Cleaner (#207): in cima le modifiche fatte da Spritzer, una per
//! riga con il risparmio e «Annulla» (in grigio con «Rifai» quando annullate; i segreti oscurati
//! hanno un lucchetto e nessun pulsante), sotto il testo che riceve l'agente in sola lettura,
//! con riga verticale e nome sui blocchi ridotti. Il click su una modifica porta al suo blocco.
//! La disposizione è pura e testabile senza disegnare.

use super::layout::clip_areas;
use super::{Hit, PAD, PromptTransform, PromptView, FIXED_TRANSFORM, byte_line_col, line_starts};
use crate::boundary::platform::gfx::{Draw, hex};
use crate::boundary::ui::widgets::{self, Style};
use crate::entity::i18n::tr;
use crate::entity::layout::Rect;
use crate::entity::style::glyph::{self, Size};
use crate::entity::style::tones;
use crate::entity::theme::Theme;
use std::ops::Range;

/// Altezza di una riga delle modifiche.
const ROW_H: f32 = 32.0;
/// Altezza dei pulsanti «Annulla»/«Rifai».
const BTN_H: f32 = 28.0;
/// Altezza massima della lista delle modifiche, in quota del contenuto della scheda.
const MODS_MAX_FRAC: f32 = 0.45;

/// Azione disponibile sulla riga di una modifica.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ModAction {
    /// Riduzione attiva: si annulla.
    Undo,
    /// Riduzione annullata: si rifà.
    Redo,
    /// Segreti oscurati: lucchetto, nessun pulsante.
    Fixed,
}

/// Azione della modifica: i segreti non hanno pulsante, le altre alternano «Annulla»/«Rifai».
pub(super) fn mod_action(trn: &PromptTransform) -> ModAction {
    if trn.id == FIXED_TRANSFORM {
        ModAction::Fixed
    } else if trn.undone {
        ModAction::Redo
    } else {
        ModAction::Undo
    }
}

/// Etichetta del pulsante della modifica, `None` se non ce n'è (segreti oscurati).
pub(super) fn mod_button_label(action: ModAction) -> Option<&'static str> {
    match action {
        ModAction::Undo => Some("Annulla"),
        ModAction::Redo => Some("Rifai"),
        ModAction::Fixed => None,
    }
}

/// Divisone il contenuto sotto la fascia del «Dopo»: in cima la lista delle modifiche (una riga
/// per voce, fino al 45% dell'altezza), sotto l'editor in sola lettura.
pub(super) fn sections(area: Rect, rows: usize) -> (Rect, Rect) {
    let area_h = area.h.max(0.0);
    let list_h = if rows == 0 {
        0.0
    } else {
        ((rows as f32 * ROW_H + 8.0).min(area_h * MODS_MAX_FRAC)).max(0.0)
    };
    let mods = Rect::new(area.x, area.y, area.w, list_h);
    let editor = Rect::new(area.x, area.y + list_h, area.w, (area_h - list_h).max(0.0));
    (mods, editor)
}

/// Etichetta mostrata sul blocco ridotto: nome della modifica e risparmio (se c'è e la modifica
/// è attiva). Le modifiche annullate non segnano più il blocco.
pub(super) fn block_caption(trn: &PromptTransform) -> Option<String> {
    if trn.id == FIXED_TRANSFORM || trn.undone {
        return None;
    }
    Some(match trn.saving_pct {
        Some(p) if p != 0 => format!("{} −{}%", trn.label, p.abs()),
        _ => trn.label.clone(),
    })
}

/// Righe e didascalie dei blocchi ridotti nel «Dopo» per l'editor (riga verticale e nome).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct BlockDecor {
    pub lines: Vec<usize>,
    pub captions: Vec<(usize, String)>,
}

pub(super) fn block_decor(transforms: &[PromptTransform], after_text: &str) -> BlockDecor {
    let mut decor = BlockDecor::default();
    if after_text.is_empty() {
        return decor;
    }
    let starts = line_starts(after_text);
    let line_count = after_text.split('\n').count().max(1);
    for trn in transforms {
        let Some(caption) = block_caption(trn) else { continue };
        let Some(range) = &trn.block else { continue };
        let len = after_text.len();
        let rs = range.start.min(len);
        let re = range.end.min(len);
        if rs >= re {
            continue;
        }
        let (l0, _) = byte_line_col(&starts, after_text, rs);
        let (l1, _) = byte_line_col(&starts, after_text, re.saturating_sub(1).max(rs));
        let l0 = l0.min(line_count - 1);
        let l1 = l1.min(line_count - 1).max(l0);
        for line in l0..=l1 {
            if !decor.lines.contains(&line) {
                decor.lines.push(line);
            }
        }
        if !decor.captions.iter().any(|(line, _)| *line == l0) {
            decor.captions.push((l0, caption));
        }
    }
    decor.lines.sort_unstable();
    decor.captions.sort_by_key(|(line, _)| *line);
    decor
}

/// Porta il «Dopo» al blocco `range` (byte nel testo dell'editor).
pub(super) fn reveal_block(pv: &mut PromptView, range: &Range<usize>) {
    let text = pv.after.buf.text();
    if text.is_empty() {
        return;
    }
    let at = range.start.min(text.len());
    let starts = line_starts(&text);
    let line = starts.partition_point(|&s| s <= at).saturating_sub(1);
    pv.after.scroll_to_line(line);
}

/// Disegna la scheda «Dopo» (o la terza colonna affiancata): fascia con «Affianca»/«Sgancia»,
/// modifiche e testo in sola lettura. Restituisce l'area dell'editor (per rotella e barre).
#[allow(clippy::too_many_arguments)]
pub(super) fn draw(
    pv: &mut PromptView,
    d: &mut Draw,
    t: &Theme,
    et: &Theme,
    area: Rect,
    can_pin: bool,
    pinned: bool,
    hover: Option<(f32, f32)>,
    zoom: f32,
) -> Rect {
    let first_hit = pv.hits.len();
    let (content, pin_btn) = super::tabs::draw_after_head(d, t, area, can_pin, pinned, hover);
    if let Some(br) = pin_btn {
        pv.hits.push((Hit::AfterPin, br));
    }
    let rows = pv.analysis.transforms.len();
    let (mods, editor) = sections(content, rows);
    if mods.h > 0.0 && mods.w > 0.0 {
        draw_mods(pv, d, t, mods, hover);
    }
    let after_text = pv.after.buf.text();
    let decor = block_decor(&pv.analysis.transforms, &after_text);
    pv.after.set_prompt_decor(Vec::new(), false, decor.lines, decor.captions);
    if editor.w > 0.0 && editor.h > 0.0 {
        pv.after.draw_area(d, editor, t, et, false, hover, zoom);
    }
    clip_areas(&mut pv.hits, first_hit, area);
    editor
}

fn draw_mods(pv: &mut PromptView, d: &mut Draw, t: &Theme, r: Rect, hover: Option<(f32, f32)>) {
    let o = tones(t);
    d.push_clip(r.x, r.y, r.w, r.h);
    let mut y = r.y + 4.0;
    for trn in &pv.analysis.transforms {
        if y + ROW_H > r.y + r.h + 0.5 {
            break;
        }
        let rr = Rect::new(r.x + PAD, y, (r.w - 2.0 * PAD).max(0.0), ROW_H);
        let action = mod_action(trn);
        let hov_row = hover.is_some_and(|(x, y2)| rr.contains(x, y2));
        if hov_row && action != ModAction::Fixed {
            d.fill_round(rr.x - 4.0, y + 1.0, rr.w + 8.0, ROW_H - 2.0, crate::entity::style::RADIUS_CONTROL, hex(o.hover_raised));
        }
        let icon_rect = Rect::new(rr.x, y, 18.0, ROW_H);
        match action {
            ModAction::Fixed => widgets::icon(d, glyph::LOCK, icon_rect, Size::Header, hex(t.muted)),
            ModAction::Undo => widgets::icon(d, glyph::CHECK_MARK, icon_rect, Size::Header, hex(t.ok)),
            ModAction::Redo => widgets::icon(d, glyph::INFO, icon_rect, Size::Header, hex(t.muted)),
        }
        let mut right = rr.x + rr.w;
        if let Some(label) = mod_button_label(action) {
            let bw = (d.r.ui_text_width(label) + 20.0).max(48.0);
            let br = Rect::new(right - bw, y + (ROW_H - BTN_H) / 2.0, bw, BTN_H.min(ROW_H));
            let hov = hover.is_some_and(|(x, y2)| br.contains(x, y2));
            widgets::draw_button(d, t, br, tr(label), Style::Normal, true, hov, false);
            pv.hits.push((Hit::Transform(trn.id), br));
            right = br.x - 8.0;
        }
        let saving = trn
            .saving_pct
            .filter(|p| *p != 0 && !trn.undone)
            .map(|p| format!("−{}%", p.abs()));
        if let Some(saving) = &saving {
            let sw = d.r.ui_text_width(saving);
            let sx = (right - sw).max(rr.x + 82.0);
            d.ui_text(saving, sx, crate::entity::style::center_y(y, ROW_H, 18.0), sw + 4.0, 20.0, hex(t.ok));
            right = sx - 6.0;
        }
        let text_x = rr.x + 22.0;
        let text_w = (right - text_x - 4.0).max(0.0);
        if text_w > 0.0 {
            let fg = if trn.undone { crate::entity::style::secondary(t) } else { t.fg };
            d.push_clip(text_x, y, text_w, ROW_H);
            d.ui_text(&trn.label, text_x, crate::entity::style::center_y(y, ROW_H, 18.0), text_w + 4.0, 20.0, hex(fg));
            d.pop_clip();
            if trn.block.is_some() {
                pv.hits
                    .push((Hit::TransformBlock(trn.id), Rect::new(rr.x, y, (right - rr.x).max(0.0), ROW_H)));
            }
        }
        y += ROW_H;
    }
    d.pop_clip();
    d.fill(r.x + PAD, r.y + r.h - 1.0, (r.w - 2.0 * PAD).max(0.0), 1.0, hex(o.border));
}

#[cfg(test)]
impl PromptView {
    /// Porta il testo al blocco indicato (per i test).
    pub(super) fn reveal_after_range(&mut self, range: &Range<usize>) {
        reveal_block(self, range);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::boundary::ui::explorer::prompt_view::PromptAnalysis;
    use crate::entity::layout::Rect;

    fn transform(id: usize, label: &str, saving: Option<i32>, undone: bool, block: Option<Range<usize>>) -> PromptTransform {
        PromptTransform {
            id,
            label: label.into(),
            saving_pct: saving,
            undone,
            block,
        }
    }

    #[test]
    fn undo_redo_and_fixed_secrets_choose_the_right_button() {
        let active = transform(1, "log raggruppato", Some(-87), false, None);
        let undone = transform(1, "log raggruppato", Some(-87), true, None);
        let secret = transform(FIXED_TRANSFORM, "segreti noti oscurati: DB_PASSWORD", None, false, None);
        assert_eq!(mod_action(&active), ModAction::Undo);
        assert_eq!(mod_action(&undone), ModAction::Redo);
        assert_eq!(mod_action(&secret), ModAction::Fixed);
        assert_eq!(mod_button_label(ModAction::Undo), Some("Annulla"));
        assert_eq!(mod_button_label(ModAction::Redo), Some("Rifai"));
        assert_eq!(mod_button_label(ModAction::Fixed), None, "i segreti non hanno pulsante");
    }

    #[test]
    fn modifications_sit_above_the_editor_and_leave_it_room() {
        let area = Rect::new(0.0, 34.0, 400.0, 500.0);
        let (mods, editor) = sections(area, 0);
        assert_eq!(mods.h, 0.0);
        assert_eq!(editor, area);
        let (mods, editor) = sections(area, 2);
        assert!(mods.h >= 2.0 * ROW_H);
        assert_eq!(editor.y, mods.y + mods.h);
        assert_eq!(editor.h, area.h - mods.h);
        // Tante modifiche non si mangiano tutto l'editor: la lista si ferma al 45%.
        let (mods, editor) = sections(area, 100);
        assert!((mods.h - area.h * MODS_MAX_FRAC).abs() < 0.5, "{}", mods.h);
        assert!(editor.h > area.h * 0.5);
    }

    #[test]
    fn reduced_blocks_get_a_vertical_line_and_their_name_with_the_saving() {
        let after = "prima riga\n<log>\nrighe ridotte\n</log>\n\nUltima riga";
        let start = after.find("<log>").unwrap();
        let end = after.find("</log>").unwrap() + "</log>".len();
        let active = transform(1, "log raggruppato", Some(-87), false, Some(start..end));
        let undone = transform(2, "griglia ridotta", Some(-70), true, Some(0..11));
        let secret = transform(FIXED_TRANSFORM, "segreti noti oscurati: DB_PASSWORD", None, false, Some(start..end));
        let decor = block_decor(&[active.clone(), undone.clone(), secret.clone()], after);
        assert_eq!(decor.lines, vec![1, 2, 3], "solo il blocco attivo segna le righe");
        assert_eq!(decor.captions, vec![(1, "log raggruppato −87%".to_string())]);
        assert!(block_caption(&undone).is_none(), "una modifica annullata non segna più il blocco");
        assert!(block_caption(&secret).is_none(), "i segreti hanno il lucchetto, non il nome sul blocco");
    }

    #[test]
    fn clicking_a_modification_scrolls_the_after_to_its_block() {
        let text = vec!["riga"; 100].join("\n");
        let mut pv = PromptView::new();
        pv.after.geo.text = Rect::new(0.0, 0.0, 380.0, 200.0);
        pv.after.geo.gutter = 60.0;
        pv.after.geo.line_h = 20.0;
        pv.after.geo.cw = 10.0;
        pv.apply_analysis(PromptAnalysis { after: text.clone(), ..Default::default() }, 1);
        // Riga 80: offset all'inizio dell'ottantesima riga.
        let start = text.match_indices('\n').nth(79).map_or(text.len(), |(i, _)| i + 1);
        pv.reveal_after_range(&(start..text.len()));
        assert!(pv.after.scroll_y > 0.0, "il click porta il blocco in vista");
        // Nuova analisi con il blocco spostato più in basso: la posizione aggiornata scorre di nuovo.
        let before = pv.after.scroll_y;
        let text2 = format!("{text}\n{text}");
        let start2 = text2.len() / 2 + text.len() / 2;
        pv.apply_analysis(PromptAnalysis { after: text2.clone(), ..Default::default() }, 2);
        pv.reveal_after_range(&(start2..text2.len()));
        assert!(pv.after.scroll_y >= before, "{} >= {}", pv.after.scroll_y, before);
    }
}
