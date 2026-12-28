//! Pannello «Piano a passi» nella finestra del prompt (#187): anteprima modificabile e
//! riordinabile dei micro-prompt, conferma prima del primo invio, stato dell'attesa con
//! «Continua» dopo il timeout ed esito. Prende il posto del «Dopo», come la «Libreria».
//!
//! Il contenuto ([`MicroShown`]) lo prepara il control (`src/control/app/prompt_microplan_glue.rs`),
//! a cui tornano le azioni; il modello del piano sta in `entity::prompt::microplan`.

use super::editor::{Editor, KeyOut, TextDrag};
use super::prompt_view::PromptOut;
use super::Explorer;
use crate::boundary::platform::gfx::{Draw, hex};
use crate::boundary::ui::widgets::{self, Style};
use crate::entity::i18n::{fill, tr};
use crate::entity::layout::Rect;
use crate::entity::style::glyph::{self, Size, Zone};
use crate::entity::style::{self, tones};
use crate::entity::text::syntax::Lang as SyntaxLang;
use crate::entity::theme::Theme;

const PAD: f32 = 12.0;
const HEAD_H: f32 = 32.0;
const ROW_H: f32 = 32.0;
const BTN_H: f32 = 24.0;
const ICON_W: f32 = 24.0;
const GAP: f32 = 4.0;
const LABEL_H: f32 = 18.0;
const CONTEXT_H: f32 = 42.0;

const VK_ESCAPE: u16 = 0x1B;
const VK_RETURN: u16 = 0x0D;
const VK_S: u16 = 0x53;

/// Azione chiesta dal pannello al control.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MicroAction {
    /// «Dividi in passi»: riconosce l'elenco numerato del «Dopo» e apre l'anteprima.
    Split,
    /// «Avvia…»: chiede conferma prima del primo passo.
    AskConfirm,
    /// «Indietro»: rinuncia alla conferma e torna all'anteprima.
    Decline,
    /// «Conferma e invia»: invia il primo passo.
    Confirm,
    /// Modifica del testo del passo `index`.
    EditStep { index: usize, text: String },
    /// Modifica del contesto comune.
    EditContext(String),
    MoveUp(usize),
    MoveDown(usize),
    /// «Continua» dopo il timeout.
    Continue,
    /// Annulla il piano.
    Cancel,
    /// Chiude il pannello e dimentica il piano concluso.
    Close,
}

/// Fase mostrata dal pannello (specchio di `entity::prompt::microplan::Phase`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MicroPhase {
    Preview,
    Confirm,
    Waiting { step: usize },
    TimedOut { step: usize },
    Done,
    Cancelled,
    Failed { step: Option<usize>, message: String },
}

/// Dati del piano che la vista mostra.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MicroShown {
    pub phase: MicroPhase,
    pub context: String,
    pub steps: Vec<String>,
    /// Nome del pane di destinazione (per anteprima e conferma; fissata durante l'invio).
    pub destination: Option<String>,
    pub completed: usize,
    pub timeout_secs: u64,
}

/// Elemento cliccabile del pannello.
#[derive(Clone, Debug, PartialEq, Eq)]
enum MicroHit {
    Up(usize),
    Down(usize),
    Edit(usize),
    EditContext,
    SaveEdit,
    CancelEdit,
    AskConfirm,
    Decline,
    Confirm,
    Continue,
    Cancel,
    Close,
}

#[derive(Clone, Debug)]
struct Control {
    hit: MicroHit,
    rect: Rect,
    enabled: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum EditTarget {
    Step(usize),
    Context,
}

enum Mode {
    List,
    Edit { target: EditTarget, editor: Box<Editor>, error: Option<String> },
}

impl Default for Mode {
    fn default() -> Self {
        Mode::List
    }
}

/// Stato del pannello nella vista della finestra del prompt.
#[derive(Default)]
pub(super) struct MicroPlanView {
    shown: Option<MicroShown>,
    mode: Mode,
    /// I tasti vanno al campo in modifica (solo in [`Mode::Edit`]).
    focus: bool,
    rect: Rect,
    /// «×» della vista temporanea, in cima a destra.
    close: Rect,
    /// Area dell'elenco dei passi (per il ritaglio del disegno).
    list_area: Rect,
    /// Righe visibili dell'elenco: indice del passo e rettangolo.
    list: Vec<(usize, Rect)>,
    scroll: f32,
    max_scroll: f32,
    controls: Vec<Control>,
    /// Area del testo in modifica.
    text_rect: Rect,
    dragging: bool,
    caret: Option<(f32, f32, f32)>,
}

impl MicroPlanView {
    pub(super) fn is_open(&self) -> bool {
        self.shown.is_some()
    }

    pub(super) fn has_focus(&self) -> bool {
        self.is_open() && self.focus && matches!(self.mode, Mode::Edit { .. })
    }

    pub(super) fn contains(&self, x: f32, y: f32) -> bool {
        self.is_open() && self.rect.contains(x, y)
    }

    pub(super) fn caret_point(&self) -> Option<(f32, f32, f32)> {
        self.has_focus().then_some(self.caret).flatten()
    }

    /// Fuoco secondo il punto cliccato.
    pub(super) fn click_at(&mut self, x: f32, y: f32) {
        self.focus = self.contains(x, y);
    }

    /// Piano da mostrare; true se è cambiato (serve ridisegnare).
    pub(super) fn set(&mut self, shown: Option<MicroShown>) -> bool {
        if self.shown == shown {
            return false;
        }
        let phase_changed = self.shown.as_ref().map(|s| &s.phase) != shown.as_ref().map(|s| &s.phase);
        let preview = shown.as_ref().is_some_and(|s| s.phase == MicroPhase::Preview);
        if shown.is_none() || !preview {
            self.mode = Mode::List;
            self.focus = false;
        }
        if phase_changed {
            self.scroll = 0.0;
            self.list.clear();
            self.controls.clear();
        }
        self.shown = shown;
        true
    }

    fn begin_edit(&mut self, target: EditTarget) {
        let Some(shown) = &self.shown else { return };
        let text = match target {
            EditTarget::Step(i) => match shown.steps.get(i) {
                Some(t) => t.clone(),
                None => return,
            },
            EditTarget::Context => shown.context.clone(),
        };
        let editor = Box::new(Editor::scratch(&text, SyntaxLang::Plain, false));
        self.mode = Mode::Edit { target, editor, error: None };
        self.focus = true;
        self.caret = None;
    }

    fn save_edit(&mut self) -> Option<PromptOut> {
        let Mode::Edit { target, editor, error } = &mut self.mode else { return None };
        let text = editor.buf.text();
        if matches!(target, EditTarget::Step(_)) && text.trim().is_empty() {
            *error = Some(tr("Il testo del passo è vuoto.").to_string());
            return None;
        }
        let target = *target;
        self.mode = Mode::List;
        let action = match target {
            EditTarget::Step(index) => MicroAction::EditStep { index, text },
            EditTarget::Context => MicroAction::EditContext(text),
        };
        Some(PromptOut::Microplan(action))
    }

    fn hit(&mut self, hit: MicroHit) -> Option<PromptOut> {
        let action = match hit {
            MicroHit::Edit(i) => {
                self.begin_edit(EditTarget::Step(i));
                return None;
            }
            MicroHit::EditContext => {
                self.begin_edit(EditTarget::Context);
                return None;
            }
            MicroHit::SaveEdit => return self.save_edit(),
            MicroHit::CancelEdit => {
                self.mode = Mode::List;
                return None;
            }
            MicroHit::AskConfirm => MicroAction::AskConfirm,
            MicroHit::Decline => MicroAction::Decline,
            MicroHit::Confirm => MicroAction::Confirm,
            MicroHit::Continue => MicroAction::Continue,
            MicroHit::Cancel => MicroAction::Cancel,
            MicroHit::Close => MicroAction::Close,
            MicroHit::Up(i) => MicroAction::MoveUp(i),
            MicroHit::Down(i) => MicroAction::MoveDown(i),
        };
        Some(PromptOut::Microplan(action))
    }

    /// Tasto con il fuoco sul pannello in modifica. `None`: non è suo (scorciatoie dell'app e
    /// dell'editor del «Prima»).
    pub(super) fn key(&mut self, vk: u16, ctrl: bool, shift: bool, alt: bool) -> Option<(KeyOut, Vec<PromptOut>)> {
        if !self.has_focus() {
            return None;
        }
        // AltGr (= Ctrl+Alt) produce caratteri.
        if ctrl && alt {
            return Some((KeyOut::Char, Vec::new()));
        }
        // Prefix, chiusura della tab e zoom restano dell'app.
        if alt || (ctrl && matches!(vk, 0x42 | 0x57 | 0xBC | 0xBB | 0xBD | 0x30)) {
            return None;
        }
        if vk == VK_ESCAPE {
            self.mode = Mode::List;
            return Some((KeyOut::Done, Vec::new()));
        }
        if ctrl && (vk == VK_RETURN || vk == VK_S) {
            let op = self.save_edit();
            return Some((KeyOut::Done, op.into_iter().collect()));
        }
        let out = match &mut self.mode {
            Mode::Edit { editor, error, .. } => {
                *error = None;
                match editor.key(vk, ctrl, shift, false) {
                    KeyOut::Char => KeyOut::Char,
                    _ => KeyOut::Done,
                }
            }
            Mode::List => KeyOut::Done,
        };
        Some((out, Vec::new()))
    }

    /// Carattere scritto con il fuoco sul campo in modifica; false se non è suo.
    pub(super) fn char_unit(&mut self, unit: u16) -> bool {
        if !self.has_focus() {
            return false;
        }
        if let Mode::Edit { editor, error, .. } = &mut self.mode {
            *error = None;
            editor.char_unit(unit);
            return true;
        }
        false
    }

    /// Pressione sul testo in modifica: selezione o barra di scorrimento.
    pub(super) fn text_press(&mut self, x: f32, y: f32) -> Option<TextDrag> {
        if !self.text_rect.contains(x, y) {
            return None;
        }
        let Mode::Edit { editor, error, .. } = &mut self.mode else { return None };
        *error = None;
        let drag = editor.text_mouse_down(x, y, false);
        self.dragging = drag.is_some();
        drag
    }

    /// Trascinamento iniziato da [`MicroPlanView::text_press`]; false se è di qualcun altro.
    pub(super) fn drag(&mut self, drag: TextDrag, x: f32, y: f32) -> bool {
        if !self.dragging || !self.is_open() {
            return false;
        }
        if let Mode::Edit { editor, .. } = &mut self.mode {
            editor.text_mouse_drag(drag, x, y);
        }
        true
    }

    /// Rotella sul pannello; false se il punto è altrove.
    pub(super) fn wheel(&mut self, x: f32, y: f32, delta: i32, horizontal: bool) -> bool {
        if !self.contains(x, y) {
            return false;
        }
        if self.text_rect.contains(x, y)
            && let Mode::Edit { editor, .. } = &mut self.mode
        {
            editor.wheel(x, y, delta, horizontal);
        } else {
            self.scroll = (self.scroll - delta as f32 / 120.0 * ROW_H).clamp(0.0, self.max_scroll);
        }
        true
    }

    /// Click nel pannello. `None` se il punto è altrove o se è nel testo in modifica (lo prende
    /// [`MicroPlanView::text_press`]); `Some` consuma il click della finestra.
    pub(super) fn click(&mut self, x: f32, y: f32) -> Option<Vec<PromptOut>> {
        // Fuori dal riquadro non risponde niente, neanche un pulsante che non ci sta per intero.
        if !self.contains(x, y) {
            return None;
        }
        if self.close.w > 0.0 && self.close.contains(x, y) {
            return Some(vec![PromptOut::Microplan(MicroAction::Close)]);
        }
        if let Some(c) = self.controls.iter().rev().find(|c| c.enabled && c.rect.contains(x, y)).cloned() {
            return Some(self.hit(c.hit).into_iter().collect());
        }
        if matches!(self.mode, Mode::Edit { .. }) && self.text_rect.contains(x, y) {
            return None;
        }
        Some(Vec::new())
    }

    /// Chiave del controllo sotto il punto, distinta da quelle degli altri pulsanti della finestra.
    pub(super) fn hover_key(&self, x: f32, y: f32) -> Option<u32> {
        if !self.contains(x, y) {
            return None;
        }
        if self.close.w > 0.0 && self.close.contains(x, y) {
            return Some(7_900);
        }
        self.controls.iter().enumerate().rev().find(|(_, c)| c.enabled && c.rect.contains(x, y)).map(|(i, _)| 7_000 + i as u32)
    }

    /// Descrizione del controllo sotto il punto.
    pub(super) fn tooltip_at(&self, x: f32, y: f32) -> Option<(Rect, String)> {
        if !self.contains(x, y) {
            return None;
        }
        if self.close.w > 0.0 && self.close.contains(x, y) {
            return Some((self.close, tr("Chiudi il pannello del piano a passi").to_string()));
        }
        let c = self.controls.iter().rev().find(|c| c.enabled && c.rect.contains(x, y))?;
        let text = match c.hit {
            MicroHit::Up(_) => tr("Sposta su"),
            MicroHit::Down(_) => tr("Sposta giù"),
            MicroHit::Edit(_) => tr("Modifica il testo del passo"),
            MicroHit::EditContext => tr("Modifica il contesto comune"),
            MicroHit::AskConfirm => tr("Chiedi conferma prima di inviare il primo passo"),
            MicroHit::Decline => tr("Torna all'anteprima"),
            MicroHit::Confirm => tr("Invia il primo passo e aspetta la fine del turno"),
            MicroHit::Continue => tr("Considera finito il passo scaduto e invia il successivo"),
            MicroHit::Cancel => tr("Annulla il piano a passi"),
            MicroHit::Close => tr("Chiudi il pannello del piano a passi"),
            MicroHit::SaveEdit => tr("Salva la modifica"),
            MicroHit::CancelEdit => tr("Annulla la modifica"),
        };
        Some((c.rect, text.to_string()))
    }

    fn arrange_footer(&mut self, y: f32, measure: &dyn Fn(&str) -> f32, specs: &[(MicroHit, &'static str, bool)]) {
        let mut x = self.rect.x + self.rect.w - PAD;
        for (hit, label, enabled) in specs {
            let w = (measure(tr(label)) + 24.0).max(48.0);
            x -= w;
            if x < self.rect.x + PAD - 1.0 {
                break;
            }
            self.controls.push(Control { hit: hit.clone(), rect: Rect::new(x, y, w, BTN_H), enabled: *enabled });
            x -= GAP;
        }
    }

    /// Dispone i controlli dentro `r`; `measure` dà la larghezza del testo (per i test senza
    /// disegno).
    fn arrange(&mut self, r: Rect, measure: &dyn Fn(&str) -> f32) {
        self.rect = r;
        self.close = Rect::default();
        self.controls.clear();
        self.list.clear();
        self.list_area = Rect::default();
        self.text_rect = Rect::default();
        let Some(shown) = self.shown.clone() else { return };
        if r.w <= 0.0 || r.h <= 0.0 {
            return;
        }
        self.close = Rect::new(r.x + r.w - PAD - 22.0, r.y + 2.0, 22.0, HEAD_H - 4.0);
        let x = r.x + PAD;
        let w = (r.w - 2.0 * PAD).max(0.0);
        let footer_y = r.y + r.h - PAD - BTN_H;
        let y = r.y + HEAD_H + GAP;
        let body_bottom = (footer_y - GAP).max(y);
        if matches!(self.mode, Mode::Edit { .. }) {
            let error_h = if matches!(&self.mode, Mode::Edit { error: Some(_), .. }) { LABEL_H } else { 0.0 };
            self.text_rect = Rect::new(x, y, w, (body_bottom - y - error_h).max(0.0));
            self.arrange_footer(footer_y, measure, &[(MicroHit::SaveEdit, "Salva", true), (MicroHit::CancelEdit, "Annulla", true)]);
            return;
        }
        let buttons: Vec<(MicroHit, &'static str, bool)> = match &shown.phase {
            MicroPhase::Preview => {
                let edit_l = tr("Modifica");
                let edit_w = (measure(edit_l) + 16.0).max(48.0);
                let ctx = Rect::new(x, y, w, CONTEXT_H);
                let br = Rect::new((ctx.x + ctx.w - edit_w).max(ctx.x), ctx.y + (CONTEXT_H - BTN_H).min(4.0), edit_w, BTN_H);
                self.controls.push(Control { hit: MicroHit::EditContext, rect: br, enabled: true });
                let list_y = y + CONTEXT_H + GAP;
                let list_area = Rect::new(x, list_y, w, (body_bottom - list_y).max(0.0));
                self.list_area = list_area;
                self.max_scroll = (shown.steps.len() as f32 * ROW_H - list_area.h).max(0.0);
                self.scroll = self.scroll.clamp(0.0, self.max_scroll);
                let offset = (self.scroll / ROW_H).round() * ROW_H;
                let right = list_area.x + list_area.w;
                let last = shown.steps.len().saturating_sub(1);
                for i in 0..shown.steps.len() {
                    let ry = list_area.y + i as f32 * ROW_H - offset;
                    if ry < list_area.y - 0.5 || ry + ROW_H > list_area.y + list_area.h + 0.5 {
                        continue;
                    }
                    self.list.push((i, Rect::new(list_area.x, ry, list_area.w, ROW_H)));
                    let by = ry + (ROW_H - BTN_H) / 2.0;
                    let mut bx = right;
                    bx -= edit_w;
                    self.controls.push(Control { hit: MicroHit::Edit(i), rect: Rect::new(bx, by, edit_w, BTN_H), enabled: true });
                    bx -= GAP + ICON_W;
                    self.controls.push(Control { hit: MicroHit::Down(i), rect: Rect::new(bx, by, ICON_W, BTN_H), enabled: i < last });
                    bx -= GAP + ICON_W;
                    self.controls.push(Control { hit: MicroHit::Up(i), rect: Rect::new(bx, by, ICON_W, BTN_H), enabled: i > 0 });
                }
                vec![(MicroHit::AskConfirm, "Avvia…", true), (MicroHit::Cancel, "Annulla", true)]
            }
            MicroPhase::Confirm => vec![
                (MicroHit::Confirm, "Conferma e invia", shown.destination.is_some()),
                (MicroHit::Decline, "Indietro", true),
                (MicroHit::Cancel, "Annulla", true),
            ],
            MicroPhase::Waiting { .. } => vec![(MicroHit::Cancel, "Annulla", true)],
            MicroPhase::TimedOut { .. } => vec![(MicroHit::Continue, "Continua", true), (MicroHit::Cancel, "Annulla", true)],
            MicroPhase::Done | MicroPhase::Cancelled | MicroPhase::Failed { .. } => vec![(MicroHit::Close, "Chiudi", true)],
        };
        self.arrange_footer(footer_y, measure, &buttons);
    }

    /// Disegna il pannello in `r` (metà destra della finestra).
    pub(super) fn draw(
        &mut self,
        d: &mut Draw,
        t: &Theme,
        et: &Theme,
        r: Rect,
        hover: Option<(f32, f32)>,
        zoom: f32,
    ) {
        self.caret = None;
        if !self.is_open() || r.w <= 0.0 || r.h <= 0.0 {
            self.rect = Rect::default();
            self.controls.clear();
            self.list.clear();
            return;
        }
        let measure = |s: &str| d.r.ui_text_width(s);
        self.arrange(r, &measure);
        let Some(shown) = self.shown.clone() else { return };
        let o = tones(t);
        d.push_clip(r.x, r.y, r.w, r.h);
        d.fill(r.x, r.y, r.w, r.h, hex(t.bg));
        d.fill(r.x, r.y, r.w, HEAD_H, hex(o.chrome));
        let title = self.title(&shown);
        d.push_clip(r.x, r.y, (r.w - 2.0 * PAD - 24.0).max(0.0), HEAD_H);
        d.ui_text_sized(&title, r.x + PAD, style::center_y(r.y, HEAD_H, 18.0), r.w, 16.0, hex(t.fg), style::FONT_SMALL, true);
        d.pop_clip();
        let close_hov = hover.is_some_and(|(x, y)| self.close.contains(x, y));
        widgets::close_glyph(d, t, self.close, Zone::Chrome, close_hov);
        let mut caret = None;
        if matches!(self.mode, Mode::Edit { .. }) {
            let area = self.text_rect;
            let error = match &self.mode {
                Mode::Edit { error, .. } => error.clone(),
                Mode::List => None,
            };
            if let Mode::Edit { editor, .. } = &mut self.mode {
                if area.w > 0.0 && area.h > 0.0 {
                    editor.draw_area(d, area, t, et, self.focus, hover, zoom);
                    d.outline_round(area.x, area.y, area.w, area.h, crate::entity::style::RADIUS_CONTROL, hex(if self.focus { t.accent } else { o.border_strong }), 1.0);
                    if self.focus {
                        caret = editor.text_caret();
                    }
                }
            }
            if let Some(e) = error {
                let x = r.x + PAD;
                let y = area.y + area.h + 2.0;
                d.push_clip(x, y, (r.w - 2.0 * PAD).max(0.0), LABEL_H);
                d.ui_text(&e, x, y, r.w, 18.0, hex(t.err));
                d.pop_clip();
            }
        } else {
            self.draw_body(d, t, &shown);
        }
        self.caret = caret;
        for c in self.controls.clone() {
            let hov = c.enabled && hover.is_some_and(|(x, y)| c.rect.contains(x, y));
            match &c.hit {
                MicroHit::Up(_) | MicroHit::Down(_) => {
                    let icon = if matches!(c.hit, MicroHit::Up(_)) { glyph::UP } else { glyph::DOWN };
                    let color = if !c.enabled {
                        hex(t.muted).with_alpha(0.4)
                    } else if hov {
                        hex(t.fg)
                    } else {
                        hex(t.muted)
                    };
                    widgets::icon_button(d, t, c.rect, icon, Size::Column, Zone::Chrome, hov, color);
                }
                _ => {
                    let label = control_label(&c.hit);
                    let st = if matches!(
                        c.hit,
                        MicroHit::AskConfirm | MicroHit::Confirm | MicroHit::Continue | MicroHit::SaveEdit
                    ) {
                        Style::Primary
                    } else {
                        Style::Normal
                    };
                    widgets::draw_button(d, t, c.rect, tr(label), st, c.enabled, hov, false);
                }
            }
        }
        d.pop_clip();
    }

    fn title(&self, shown: &MicroShown) -> String {
        if let Mode::Edit { target, .. } = &self.mode {
            return match target {
                EditTarget::Step(i) => fill("Modifica passo {}", &[&(i + 1).to_string()]),
                EditTarget::Context => tr("Modifica contesto").to_string(),
            };
        }
        match &shown.phase {
            MicroPhase::Preview => fill("Piano a passi ({})", &[&shown.steps.len().to_string()]),
            MicroPhase::Confirm => tr("Conferma il piano a passi").to_string(),
            MicroPhase::Waiting { step } | MicroPhase::TimedOut { step } => {
                fill("Piano a passi: passo {} di {}", &[&(step + 1).to_string(), &shown.steps.len().to_string()])
            }
            MicroPhase::Done => tr("Piano a passi completato").to_string(),
            MicroPhase::Cancelled => tr("Piano a passi annullato").to_string(),
            MicroPhase::Failed { step, .. } => match step {
                Some(s) => fill("Piano a passi: errore al passo {}", &[&(s + 1).to_string()]),
                None => tr("Piano a passi: errore").to_string(),
            },
        }
    }

    fn draw_body(&mut self, d: &mut Draw, t: &Theme, shown: &MicroShown) {
        let r = self.rect;
        let x = r.x + PAD;
        let w = (r.w - 2.0 * PAD).max(0.0);
        let mut y = r.y + HEAD_H + GAP;
        match &shown.phase {
            MicroPhase::Preview => {
                let edit_w = (d.r.ui_text_width(tr("Modifica")) + 16.0).max(48.0);
                let ctx = Rect::new(x, y, w, CONTEXT_H);
                d.fill_round(ctx.x, ctx.y, ctx.w, ctx.h, crate::entity::style::RADIUS_CONTROL, hex(tones(t).hover_pane));
                let text_w = (ctx.w - edit_w - 12.0).max(0.0);
                d.push_clip(ctx.x + 6.0, ctx.y, text_w, ctx.h);
                d.ui_text_sized(tr("Contesto comune"), ctx.x + 6.0, ctx.y + 4.0, text_w, 18.0, hex(crate::entity::style::secondary(t)), style::FONT_SMALL, false);
                let empty = shown.context.is_empty();
                let preview = if empty { tr("Nessun contesto comune").to_string() } else { preview_line(&shown.context, 160) };
                d.ui_text(&preview, ctx.x + 6.0, ctx.y + 21.0, text_w + 8.0, 18.0, hex(if empty { crate::entity::style::secondary(t) } else { t.fg }));
                d.pop_clip();
                let area = self.list_area;
                d.push_clip(area.x, area.y, area.w, area.h);
                let reserved = (d.r.ui_text_width(tr("Modifica")) + 16.0).max(48.0) + 2.0 * (ICON_W + GAP) + GAP;
                for (i, rr) in &self.list {
                    let text = shown.steps.get(*i).map(String::as_str).unwrap_or("");
                    let label = format!("{}. {}", i + 1, preview_line(text, 120));
                    let tw = (rr.w - reserved - 8.0).max(0.0);
                    d.push_clip(rr.x, rr.y, tw, rr.h);
                    d.ui_text(&label, rr.x + 4.0, style::center_y(rr.y, rr.h, 18.0), tw + 8.0, 18.0, hex(t.fg));
                    d.pop_clip();
                }
                d.pop_clip();
            }
            MicroPhase::Confirm => {
                let text = match &shown.destination {
                    Some(name) => fill(
                        "Verranno inviati {} passi a «{}» uno alla volta, aspettando la fine del turno dell'agente dopo ognuno. Ogni passo reinvia il contesto comune.",
                        &[&shown.steps.len().to_string(), name],
                    ),
                    None => tr("Nessuna destinazione: scegli un agente nella barra in alto.").to_string(),
                };
                let color = if shown.destination.is_some() { t.fg } else { t.warn };
                let used = wrapped(d, &text, x, y, w, color);
                y += used + 4.0;
                if let Some(name) = &shown.destination {
                    let used = wrapped(d, &fill("Destinazione: «{}».", &[name]), x, y, w, crate::entity::style::secondary(t));
                    y += used + 2.0;
                }
                let _ = wrapped(
                    d,
                    &fill("Tempo massimo per passo: {} s.", &[&shown.timeout_secs.to_string()]),
                    x,
                    y,
                    w,
                    crate::entity::style::secondary(t),
                );
            }
            MicroPhase::Waiting { step } => {
                let name = shown.destination.as_deref().unwrap_or("?");
                let head = fill(
                    "Passo {} di {} inviato a «{}».",
                    &[&(step + 1).to_string(), &shown.steps.len().to_string(), name],
                );
                y += wrapped(d, &head, x, y, w, t.fg) + 2.0;
                if let Some(text) = shown.steps.get(*step) {
                    y += wrapped(d, &format!("«{}»", preview_line(text, 200)), x, y, w, crate::entity::style::secondary(t)) + 2.0;
                }
                y += wrapped(d, tr("Attendo la fine del turno dell'agente…"), x, y, w, t.fg) + 2.0;
                let _ = wrapped(
                    d,
                    &fill("Tempo massimo per passo: {} s.", &[&shown.timeout_secs.to_string()]),
                    x,
                    y,
                    w,
                    crate::entity::style::secondary(t),
                );
            }
            MicroPhase::TimedOut { step } => {
                let head = fill(
                    "Il passo {} di {} ha superato il tempo massimo ({} s).",
                    &[&(step + 1).to_string(), &shown.steps.len().to_string(), &shown.timeout_secs.to_string()],
                );
                y += wrapped(d, &head, x, y, w, t.warn) + 2.0;
                let _ = wrapped(
                    d,
                    tr("Premi «Continua» per inviare il passo successivo o «Annulla» per fermare il piano."),
                    x,
                    y,
                    w,
                    crate::entity::style::secondary(t),
                );
            }
            MicroPhase::Done => {
                let _ = wrapped(d, &fill("Piano completato: {} passi inviati.", &[&shown.completed.to_string()]), x, y, w, t.fg);
            }
            MicroPhase::Cancelled => {
                let _ = wrapped(
                    d,
                    &fill(
                        "Piano annullato: {} di {} passi completati.",
                        &[&shown.completed.to_string(), &shown.steps.len().to_string()],
                    ),
                    x,
                    y,
                    w,
                    crate::entity::style::secondary(t),
                );
            }
            MicroPhase::Failed { step, message } => {
                let text = match step {
                    Some(s) => fill(
                        "Errore al passo {} di {}: {}",
                        &[&(s + 1).to_string(), &shown.steps.len().to_string(), message],
                    ),
                    None => fill("Errore: {}", &[message]),
                };
                let _ = wrapped(d, &text, x, y, w, t.warn);
            }
        }
    }
}

fn control_label(hit: &MicroHit) -> &'static str {
    match hit {
        MicroHit::Edit(_) | MicroHit::EditContext => "Modifica",
        MicroHit::SaveEdit => "Salva",
        MicroHit::CancelEdit | MicroHit::Cancel => "Annulla",
        MicroHit::AskConfirm => "Avvia…",
        MicroHit::Decline => "Indietro",
        MicroHit::Confirm => "Conferma e invia",
        MicroHit::Continue => "Continua",
        MicroHit::Close => "Chiudi",
        MicroHit::Up(_) | MicroHit::Down(_) => "",
    }
}

/// Prima riga non vuota del testo, accorciata a `max` caratteri.
fn preview_line(text: &str, max: usize) -> String {
    let line = text.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("");
    match line.char_indices().nth(max) {
        Some((i, _)) => format!("{}…", line[..i].trim_end()),
        None => line.to_string(),
    }
}

/// Messaggio su più righe, andando a capo fra le parole; restituisce l'altezza usata.
fn wrapped(d: &mut Draw, text: &str, x: f32, y: f32, w: f32, color: u32) -> f32 {
    let mut lines: Vec<String> = Vec::new();
    for word in text.split_whitespace() {
        match lines.last_mut() {
            Some(l) if d.r.ui_text_width(&format!("{l} {word}")) <= w => {
                l.push(' ');
                l.push_str(word);
            }
            _ => lines.push(word.to_string()),
        }
    }
    d.push_clip(x, y, w, lines.len() as f32 * LABEL_H);
    for (n, line) in lines.iter().enumerate() {
        d.ui_text(line, x, y + n as f32 * LABEL_H, w + 8.0, 18.0, hex(color));
    }
    d.pop_clip();
    lines.len() as f32 * LABEL_H + 4.0
}

impl Editor {
    pub(super) fn prompt_microplan_key(&mut self, vk: u16, ctrl: bool, shift: bool, alt: bool) -> Option<(KeyOut, Vec<PromptOut>)> {
        self.prompt.as_deref_mut()?.microplan.key(vk, ctrl, shift, alt)
    }

    pub(super) fn prompt_microplan_char(&mut self, unit: u16) -> bool {
        self.prompt.as_deref_mut().is_some_and(|p| p.microplan.char_unit(unit))
    }
}

impl Explorer {
    /// Piano a passi da mostrare nella finestra del prompt; true se qualche vista è cambiata.
    pub fn set_prompt_microplan(&mut self, shown: Option<MicroShown>) -> bool {
        let mut changed = false;
        self.each_prompt_editor_mut(|e| {
            if let Some(p) = e.prompt.as_deref_mut() {
                changed |= p.microplan.set(shown.clone());
            }
        });
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shown(phase: MicroPhase) -> MicroShown {
        MicroShown {
            phase,
            context: "ctx".into(),
            steps: vec!["uno".into(), "due".into(), "tre".into()],
            destination: Some("Claude".into()),
            completed: 0,
            timeout_secs: 90,
        }
    }

    fn panel(phase: MicroPhase) -> MicroPlanView {
        let mut v = MicroPlanView::default();
        assert!(v.set(Some(shown(phase))));
        let w = |s: &str| s.len() as f32 * 8.0;
        v.arrange(Rect::new(0.0, 0.0, 500.0, 600.0), &w);
        v
    }

    fn act(o: MicroAction) -> Option<PromptOut> {
        Some(PromptOut::Microplan(o))
    }

    #[test]
    fn preview_buttons_edit_and_reorder() {
        let mut v = panel(MicroPhase::Preview);
        assert_eq!(v.hit(MicroHit::AskConfirm), act(MicroAction::AskConfirm));
        assert_eq!(v.hit(MicroHit::Cancel), act(MicroAction::Cancel));
        assert_eq!(v.hit(MicroHit::Up(1)), act(MicroAction::MoveUp(1)));
        assert_eq!(v.hit(MicroHit::Down(1)), act(MicroAction::MoveDown(1)));
        assert_eq!(v.hit(MicroHit::Edit(1)), None);
        assert!(v.has_focus(), "la modifica prende i tasti");
        for ch in "x".encode_utf16() {
            assert!(v.char_unit(ch));
        }
        let (out, ops) = v.key(VK_RETURN, true, false, false).expect("Ctrl+Invio salva");
        assert_eq!(out, KeyOut::Done);
        assert_eq!(ops, vec![PromptOut::Microplan(MicroAction::EditStep { index: 1, text: "xdue".into() })]);
        assert!(!v.has_focus(), "tornato all'elenco");
    }

    #[test]
    fn empty_step_is_refused_and_context_can_be_empty() {
        let mut v = panel(MicroPhase::Preview);
        v.hit(MicroHit::Edit(0));
        if let Mode::Edit { editor, .. } = &mut v.mode {
            editor.buf.set_text("   \n ");
        }
        assert_eq!(v.save_edit(), None);
        assert!(matches!(&v.mode, Mode::Edit { error: Some(e), .. } if e.contains("vuoto")));
        v.hit(MicroHit::EditContext);
        if let Mode::Edit { editor, .. } = &mut v.mode {
            editor.buf.set_text("  nuovo contesto  ");
        }
        assert_eq!(v.save_edit(), act(MicroAction::EditContext("  nuovo contesto  ".into())));
        assert!(!matches!(v.mode, Mode::Edit { .. }));
    }

    #[test]
    fn escape_cancels_edit_and_outside_edit_keys_are_not_captured() {
        let mut v = panel(MicroPhase::Preview);
        assert!(v.key(VK_ESCAPE, false, false, false).is_none());
        assert!(!v.char_unit(u16::from(b'a')));
        v.hit(MicroHit::Edit(0));
        let (out, ops) = v.key(VK_ESCAPE, false, false, false).expect("Esc del campo");
        assert_eq!((out, ops), (KeyOut::Done, Vec::new()));
        assert!(!matches!(v.mode, Mode::Edit { .. }));
    }

    #[test]
    fn confirm_wait_timeout_and_terminal_actions() {
        let mut v = panel(MicroPhase::Confirm);
        assert_eq!(v.hit(MicroHit::Confirm), act(MicroAction::Confirm));
        assert_eq!(v.hit(MicroHit::Decline), act(MicroAction::Decline));
        assert_eq!(v.hit(MicroHit::Cancel), act(MicroAction::Cancel));

        // Senza destinazione «Conferma e invia» è spento.
        let mut no_dest = shown(MicroPhase::Confirm);
        no_dest.destination = None;
        let mut v = MicroPlanView::default();
        v.set(Some(no_dest));
        let w = |s: &str| s.len() as f32 * 8.0;
        v.arrange(Rect::new(0.0, 0.0, 500.0, 600.0), &w);
        let confirm = v.controls.iter().find(|c| c.hit == MicroHit::Confirm).expect("pulsante");
        assert!(!confirm.enabled);
        let (x, y) = (confirm.rect.x + 1.0, confirm.rect.y + 1.0);
        assert_eq!(v.click(x, y), Some(Vec::new()));

        let mut v = panel(MicroPhase::Waiting { step: 1 });
        assert_eq!(v.hit(MicroHit::Cancel), act(MicroAction::Cancel));
        let mut v = panel(MicroPhase::TimedOut { step: 1 });
        assert_eq!(v.hit(MicroHit::Continue), act(MicroAction::Continue));
        assert_eq!(v.hit(MicroHit::Cancel), act(MicroAction::Cancel));
        for phase in [
            MicroPhase::Done,
            MicroPhase::Cancelled,
            MicroPhase::Failed { step: Some(1), message: "errore".into() },
        ] {
            let mut v = panel(phase);
            assert_eq!(v.hit(MicroHit::Close), act(MicroAction::Close));
        }
    }

    #[test]
    fn click_on_a_control_emits_its_action_and_click_inside_panel_is_consumed() {
        let mut v = panel(MicroPhase::Preview);
        let c = v.controls.iter().find(|c| c.hit == MicroHit::AskConfirm).cloned().expect("Avvia");
        let (x, y) = (c.rect.x + c.rect.w / 2.0, c.rect.y + c.rect.h / 2.0);
        assert_eq!(v.click(x, y), Some(vec![PromptOut::Microplan(MicroAction::AskConfirm)]));
        // Click su una riga del passo (fuori dai pulsanti): consumato senza azioni.
        let (_, rr) = v.list[0];
        assert_eq!(v.click(rr.x + 2.0, rr.y + rr.h / 2.0), Some(Vec::new()));
        assert_eq!(v.click(900.0, 900.0), None);
    }

    #[test]
    fn controls_outside_the_panel_do_not_answer() {
        let mut v = MicroPlanView::default();
        v.set(Some(shown(MicroPhase::Preview)));
        // Riquadro troppo basso: «Modifica» del contesto finisce oltre il bordo in basso.
        let r = Rect::new(0.0, 0.0, 400.0, HEAD_H + GAP + 14.0);
        v.arrange(r, &|s| s.len() as f32 * 7.0);
        let out = v.controls.iter().map(|c| c.rect).find(|c| c.y + c.h > r.h).expect("un pulsante oltre il bordo");
        let (x, y) = (out.x + 2.0, r.h + 1.0);
        assert!(out.contains(x, y));
        assert!(v.click(x, y).is_none() && v.hover_key(x, y).is_none() && v.tooltip_at(x, y).is_none());
    }

    #[test]
    fn phase_change_leaves_edit_mode_and_scroll_keeps_rows_visible() {
        let mut v = panel(MicroPhase::Preview);
        v.hit(MicroHit::Edit(0));
        assert!(v.set(Some(shown(MicroPhase::Waiting { step: 0 }))));
        assert!(!v.has_focus());
        assert!(!matches!(v.mode, Mode::Edit { .. }));

        let mut many = shown(MicroPhase::Preview);
        many.steps = (1..=30).map(|i| format!("passo {i}")).collect();
        let mut v = MicroPlanView::default();
        v.set(Some(many));
        let w = |s: &str| s.len() as f32 * 8.0;
        v.arrange(Rect::new(0.0, 0.0, 500.0, 600.0), &w);
        assert!(v.list.len() < 30);
        let first = v.list[0].0;
        assert!(v.wheel(20.0, 300.0, -1200, false));
        v.arrange(Rect::new(0.0, 0.0, 500.0, 600.0), &w);
        assert!(v.list.last().is_some_and(|(i, _)| *i > first));
    }
}
