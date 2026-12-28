//! Barra delle azioni della finestra del prompt (#204): il selettore della destinazione (logo,
//! nome, stato e, se il terminale non è a vista, la piantina dei pane), «Invia» o «Metti in coda», l'etichetta «N da decidere» o «Pronto», i pulsanti diretti (Copia, Dividi in
//! passi, Scarta bozza oppure Salva e Chiudi file) e il menu «⋯» con le azioni che non stanno
//! come pulsanti e quelle fisse (Incolla senza inviare, Inserisci i consigli come checklist,
//! Confronta destinazioni, Statistiche). A destra i token prima e dopo, il risparmio e il costo.

use super::layout::Tab;
use super::{Hit, PromptOut, PromptView, format_count};
use crate::boundary::platform::gfx::{Draw, hex};
use crate::boundary::ui::icons::Icon;
use crate::boundary::ui::widgets::{self, Style};
use crate::entity::i18n::{fill, lang, tr};
use crate::entity::layout::Rect;
use crate::entity::prompt::aim::{MAP_H, MAP_W, PaneMap};
use crate::entity::style::glyph::{self, Size, Zone};
use crate::entity::style::{self, tones};
use crate::entity::geom::Color;
use crate::entity::theme::{Theme, state_color};

const PAD: f32 = 12.0;
const GAP: f32 = 8.0;
const SEND_GAP: f32 = 4.0;
/// Rientri e misure del selettore della destinazione.
const PICK_PAD: f32 = 9.0;
const PICK_GAP: f32 = 7.0;
const PICK_ICON: f32 = 16.0;
const PICK_DOT: f32 = 8.0;
const PICK_CHEVRON: f32 = 12.0;
/// Larghezza massima del nome; oltre si taglia.
const PICK_NAME_MAX: f32 = 170.0;
const PICK_MIN: f32 = 28.0;
const MORE_W: f32 = 28.0;
const BTN_H: f32 = 28.0;
const PILL_H: f32 = 24.0;
const INFO_GAP: f32 = 4.0;
const INFO_COST_GAP: f32 = 6.0;

/// Come si mostra la destinazione nel selettore.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TargetLook {
    /// Logo dell'agente, se noto.
    pub icon: Option<Icon>,
    /// Stato dell'agente (`working`, `blocked`, …).
    pub state: Option<String>,
    /// Posizione del pane, quando il terminale non si vede accanto alla finestra del prompt.
    pub map: Option<PaneMap>,
    /// C'è almeno un agente da scegliere.
    pub has_agents: bool,
}

impl TargetLook {
    /// L'agente sta lavorando: l'invio finisce in coda.
    pub fn working(&self) -> bool {
        self.state.as_deref() == Some("working")
    }
}

/// Azioni della barra e del menu «⋯» (pulsanti diretti che non stanno e voci fisse).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HeaderAction {
    /// «Dividi in passi»: apre il piano a micro-prompt (#187).
    SplitSteps,
    /// «Libreria»: porta alla scheda dei prompt salvati (compatibilità del menu).
    Library,
    /// «Statistiche»: apre o chiude la vista temporanea dello storico.
    Stats,
    /// «Copia» il «Dopo».
    Copy,
    /// «Cattura» una regione dello schermo come allegato (#183).
    Capture,
    /// «Scarta bozza».
    DiscardDraft,
    /// «Salva» del file collegato.
    SaveFile,
    /// «Chiudi file».
    CloseFile,
    /// «Incolla senza inviare».
    PasteWithoutSend,
    /// «Inserisci i consigli come checklist».
    InsertChecklist,
    /// «Confronta destinazioni».
    CompareDestinations,
}

impl HeaderAction {
    /// Voci che stanno sempre nel menu «⋯», dopo gli eventuali pulsanti che non ci sono stati.
    pub const FIXED_MENU: [HeaderAction; 4] = [
        HeaderAction::PasteWithoutSend,
        HeaderAction::InsertChecklist,
        HeaderAction::CompareDestinations,
        HeaderAction::Stats,
    ];
    /// Tutte le azioni, per gli id del menu.
    pub const ALL: [HeaderAction; 11] = [
        HeaderAction::SplitSteps,
        HeaderAction::Library,
        HeaderAction::Stats,
        HeaderAction::Copy,
        HeaderAction::Capture,
        HeaderAction::DiscardDraft,
        HeaderAction::SaveFile,
        HeaderAction::CloseFile,
        HeaderAction::PasteWithoutSend,
        HeaderAction::InsertChecklist,
        HeaderAction::CompareDestinations,
    ];

    /// Chiave di traduzione dell'etichetta del pulsante e della voce di menu.
    pub fn label(self) -> &'static str {
        match self {
            HeaderAction::SplitSteps => "Dividi in passi",
            HeaderAction::Library => "Libreria",
            HeaderAction::Stats => "Statistiche",
            HeaderAction::Copy => "Copia",
            HeaderAction::Capture => "Cattura",
            HeaderAction::DiscardDraft => "Scarta bozza",
            HeaderAction::SaveFile => "Salva",
            HeaderAction::CloseFile => "Chiudi file",
            HeaderAction::PasteWithoutSend => "Incolla senza inviare",
            HeaderAction::InsertChecklist => "Inserisci i consigli come checklist",
            HeaderAction::CompareDestinations => "Confronta destinazioni",
        }
    }

    /// Id della voce nel menu «⋯».
    pub fn menu_id(self) -> u32 {
        match self {
            HeaderAction::SplitSteps => 1,
            HeaderAction::Library => 2,
            HeaderAction::Stats => 3,
            HeaderAction::Copy => 4,
            HeaderAction::Capture => 11,
            HeaderAction::DiscardDraft => 5,
            HeaderAction::SaveFile => 6,
            HeaderAction::CloseFile => 7,
            HeaderAction::PasteWithoutSend => 8,
            HeaderAction::InsertChecklist => 9,
            HeaderAction::CompareDestinations => 10,
        }
    }

    /// Azione corrispondente a un id del menu «⋯».
    pub fn from_menu_id(id: u32) -> Option<Self> {
        Self::ALL.into_iter().find(|a| a.menu_id() == id)
    }

    /// Sta nella parte fissa del menu «⋯» (non è un pulsante che scorre dentro il menu).
    pub fn is_fixed_menu(self) -> bool {
        Self::FIXED_MENU.contains(&self)
    }
}

/// Pulsante diretto della barra delle azioni, nell'ordine visivo.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum BarButton {
    Capture,
    Copy,
    SplitSteps,
    SaveFile,
    CloseFile,
    DiscardDraft,
}

impl BarButton {
    pub(super) fn label(self) -> &'static str {
        match self {
            BarButton::Capture => "Cattura",
            BarButton::Copy => "Copia",
            BarButton::SplitSteps => "Dividi in passi",
            BarButton::SaveFile => "Salva",
            BarButton::CloseFile => "Chiudi file",
            BarButton::DiscardDraft => "Scarta bozza",
        }
    }

    pub(super) fn action(self) -> HeaderAction {
        match self {
            BarButton::Capture => HeaderAction::Capture,
            BarButton::Copy => HeaderAction::Copy,
            BarButton::SplitSteps => HeaderAction::SplitSteps,
            BarButton::SaveFile => HeaderAction::SaveFile,
            BarButton::CloseFile => HeaderAction::CloseFile,
            BarButton::DiscardDraft => HeaderAction::DiscardDraft,
        }
    }

    pub(super) fn hit(self) -> Hit {
        match self {
            BarButton::Capture => Hit::Capture,
            BarButton::Copy => Hit::Copy,
            BarButton::SplitSteps => Hit::SplitSteps,
            BarButton::SaveFile => Hit::SaveFile,
            BarButton::CloseFile => Hit::CloseFile,
            BarButton::DiscardDraft => Hit::Discard,
        }
    }

    pub(super) fn enabled(self, after_empty: bool, text_empty: bool, file_dirty: bool) -> bool {
        match self {
            BarButton::Capture => true,
            BarButton::Copy => !after_empty,
            BarButton::SplitSteps => true,
            BarButton::SaveFile => file_dirty,
            BarButton::CloseFile => true,
            BarButton::DiscardDraft => !text_empty,
        }
    }
}

/// Pulsanti diretti: con un file collegato «Salva» e «Chiudi file» prendono il posto di «Scarta
/// bozza».
pub(super) fn bar_buttons(file_linked: bool) -> Vec<BarButton> {
    let mut buttons = vec![BarButton::Capture, BarButton::Copy, BarButton::SplitSteps];
    if file_linked {
        buttons.extend([BarButton::SaveFile, BarButton::CloseFile]);
    } else {
        buttons.push(BarButton::DiscardDraft);
    }
    buttons
}

/// Rettangoli della barra delle azioni, calcolati senza disegnare.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct ActionsLayout {
    pub pick: Rect,
    pub send: Rect,
    pub status: Option<Rect>,
    pub buttons: Vec<(BarButton, Rect)>,
    pub more: Rect,
    /// Pulsanti che non stanno e passano nel menu «⋯», dall'ultimo.
    pub overflow: Vec<BarButton>,
    /// Zona a destra di token, risparmio e costo (`None` se non c'è posto).
    pub info: Option<Rect>,
}

/// Dispone la barra in `r`. `info_w` è (larghezza con il costo, larghezza senza il costo): a
/// destra si tiene tutto quello che ci sta, poi solo token e risparmio. I pulsanti che non ci
/// stanno finiscono in `overflow`.
pub(super) fn layout(
    r: Rect,
    pick_w: f32,
    send_w: f32,
    status_w: f32,
    buttons: &[(BarButton, f32)],
    info_w: (f32, f32),
) -> ActionsLayout {
    let left = r.x + PAD;
    let right = r.x + r.w - PAD;
    let y_btn = r.y + ((r.h - BTN_H) / 2.0).max(0.0);
    let y_pill = r.y + ((r.h - PILL_H) / 2.0).max(0.0);
    // In una finestra stretta cede il selettore: «Invia» e «⋯» restano.
    let pick_room = right - left - SEND_GAP - send_w - GAP - MORE_W;
    let pick = Rect::new(left, y_btn, pick_w.min(pick_room).max(PICK_MIN), BTN_H);
    let send = Rect::new(pick.x + pick.w + SEND_GAP, y_btn, send_w, BTN_H);
    let mut x = send.x + send.w;
    let status = if status_w > 0.0 && x + GAP + status_w + GAP + MORE_W <= right {
        let sr = Rect::new(x + GAP, y_pill, status_w, PILL_H);
        x = sr.x + sr.w;
        Some(sr)
    } else {
        None
    };
    let tail = (right - x).max(0.0);
    let room_for_info = |iw: f32| iw > 0.0 && iw + GAP + MORE_W <= tail;
    let info_w_used = if room_for_info(info_w.0) {
        info_w.0
    } else if room_for_info(info_w.1) {
        info_w.1
    } else {
        0.0
    };
    let info = (info_w_used > 0.0).then(|| Rect::new(right - info_w_used, r.y, info_w_used, r.h));
    let buttons_limit = right - info_w_used - (if info_w_used > 0.0 { GAP } else { 0.0 }) - MORE_W - GAP;
    let mut placed = Vec::new();
    let mut overflow = Vec::new();
    let mut fits = true;
    for &(b, w) in buttons {
        if fits && x + GAP + w <= buttons_limit {
            let br = Rect::new(x + GAP, y_btn, w, BTN_H);
            placed.push((b, br));
            x = br.x + br.w;
        } else {
            fits = false;
            overflow.push(b);
        }
    }
    let more_x = (x + GAP).max(left).min((right - MORE_W).max(left));
    let more = Rect::new(more_x, y_btn, MORE_W, BTN_H);
    ActionsLayout { pick, send, status, buttons: placed, more, overflow, info }
}

/// Larghezza di un pulsante con la sua etichetta.
fn button_width(d: &Draw, label: &str) -> f32 {
    (d.r.ui_text_width(label) + 24.0).max(48.0)
}

/// Larghezza della pillola «N da decidere» / «Pronto».
fn pill_width(d: &Draw, label: &str) -> f32 {
    d.r.ui_text_width_sized(label, style::FONT_BODY, false) + 34.0
}

struct InfoParts {
    tokens: String,
    saving: Option<String>,
    cost: Option<String>,
    tokens_w: f32,
    saving_w: f32,
    cost_w: f32,
    full_w: f32,
    compact_w: f32,
}

fn info_parts(pv: &PromptView, d: &Draw) -> InfoParts {
    let before = pv.analysis.tokens_before;
    let after = pv.analysis.tokens_after;
    let tokens = fill(
        "{} token",
        &[&format!("{} → {}", format_count(before, lang()), format_count(after, lang()))],
    );
    let saving = pv.analysis.saving_pct().map(|p| format!("−{p}%"));
    let cost = pv.analysis.cost.clone();
    let tokens_w = d.r.ui_text_width_sized(&tokens, style::FONT_BODY, false);
    let saving_w = saving.as_deref().map_or(0.0, |s| d.r.ui_text_width_sized(s, style::FONT_BODY, true));
    let cost_w = cost.as_deref().map_or(0.0, |s| d.r.ui_text_width_sized(s, style::FONT_BODY, false));
    let compact_w = tokens_w + if saving.is_some() { INFO_GAP + saving_w } else { 0.0 };
    let full_w = compact_w + if cost.is_some() { INFO_COST_GAP + cost_w } else { 0.0 };
    InfoParts { tokens, saving, cost, tokens_w, saving_w, cost_w, full_w, compact_w }
}

/// Testo del pulsante: dice cosa succede premendolo.
fn send_label(pv: &PromptView) -> &'static str {
    if pv.multi.chosen().is_none() && pv.can_send && pv.look.working() { tr("Metti in coda") } else { tr("Invia") }
}

/// Nome mostrato nel selettore.
fn pick_name(pv: &PromptView) -> String {
    match (pv.multi.chosen(), &pv.destination) {
        (Some(n), _) => fill("{} destinazioni", &[&n.to_string()]),
        (None, Some(name)) => name.clone(),
        (None, None) if pv.look.has_agents => tr("Scegli un agente").to_string(),
        (None, None) => tr("Nessun agente aperto").to_string(),
    }
}

/// Parti del selettore con le loro larghezze.
struct Pick {
    name: String,
    name_w: f32,
    /// Stato dell'agente, con il pallino (non con più destinazioni o senza agente).
    state: Option<(String, f32)>,
    icon: Option<Icon>,
    map: Option<PaneMap>,
}

impl Pick {
    fn new(pv: &PromptView, d: &Draw) -> Self {
        let name = pick_name(pv);
        let name_w = d.r.ui_text_width_sized(&name, style::FONT_BODY, false).min(PICK_NAME_MAX);
        let one = pv.multi.chosen().is_none() && pv.destination.is_some();
        let state = one.then(|| {
            let s = tr(style::state_label(pv.look.state.as_deref()).unwrap_or("pronto")).to_string();
            let w = d.r.ui_text_width_sized(&s, style::FONT_BODY, false);
            (s, w)
        });
        let look = one.then_some(&pv.look);
        Self { name, name_w, state, icon: look.and_then(|l| l.icon.clone()), map: look.and_then(|l| l.map.clone()) }
    }

    fn width(&self) -> f32 {
        let icon = if self.icon.is_some() { PICK_ICON + PICK_GAP } else { 0.0 };
        let map = if self.map.is_some() { MAP_W + PICK_GAP } else { 0.0 };
        let state = self.state.as_ref().map_or(0.0, |(_, w)| PICK_GAP + PICK_DOT + PICK_GAP + w);
        2.0 * PICK_PAD + map + icon + self.name_w + state + PICK_GAP + PICK_CHEVRON
    }

    fn draw(&self, d: &mut Draw, t: &Theme, r: Rect, hover: bool, dot: Color) {
        let o = tones(t);
        d.fill_round(r.x, r.y, r.w, r.h, style::RADIUS_CONTROL, hex(o.raised));
        d.fill_hover(hover, r.x, r.y, r.w, r.h, style::RADIUS_CONTROL, hex(o.hover_raised));
        d.outline_round(r.x, r.y, r.w, r.h, style::RADIUS_CONTROL, hex(o.border_strong), 1.0);
        // La freccia del menu resta sempre a destra; il resto si taglia prima.
        let chev = Rect::new(r.x + r.w - PICK_PAD - PICK_CHEVRON, r.y, PICK_CHEVRON, r.h);
        widgets::icon(d, glyph::CHEVRON_DOWN, chev, Size::Header, hex(if hover { t.fg } else { t.muted }));
        d.push_clip(r.x, r.y, (chev.x - 2.0 - r.x).max(0.0), r.h);
        let ty = style::center_y(r.y, r.h, 18.0);
        let mut x = r.x + PICK_PAD;
        if let Some(map) = &self.map {
            let y = r.y + (r.h - MAP_H) / 2.0;
            for (i, p) in map.rects.iter().enumerate() {
                if i == map.chosen {
                    d.fill(x + p.x, y + p.y, p.w, p.h, hex(t.accent));
                } else {
                    d.outline(x + p.x, y + p.y, p.w, p.h, hex(t.muted), 1.0);
                }
            }
            x += MAP_W + PICK_GAP;
        }
        if let Some(icon) = &self.icon {
            icon.draw(d, t, x, r.y + (r.h - PICK_ICON) / 2.0, PICK_ICON, 1.0);
            x += PICK_ICON + PICK_GAP;
        }
        let fg = hex(if self.state.is_some() { t.fg } else { crate::entity::style::secondary(t) });
        d.push_clip(x, r.y, self.name_w + 1.0, r.h);
        d.ui_text_sized(&self.name, x, ty, 600.0, 20.0, fg, style::FONT_BODY, false);
        d.pop_clip();
        x += self.name_w + PICK_GAP;
        if let Some((label, w)) = &self.state {
            d.ellipse(x + PICK_DOT / 2.0, r.cy(), PICK_DOT / 2.0, PICK_DOT / 2.0, dot, None);
            x += PICK_DOT + PICK_GAP;
            d.ui_text_sized(label, x, ty, w + 4.0, 16.0, hex(crate::entity::style::secondary(t)), style::FONT_BODY, false);
        }
        d.pop_clip();
    }
}

impl PromptView {
    /// Testo della pillola di stato: «N da decidere» o «Pronto».
    pub(super) fn status_label(&self) -> String {
        let n = self.analysis.decide_count();
        if n > 0 { fill("{} da decidere", &[&n.to_string()]) } else { tr("Pronto").to_string() }
    }

    /// Menu «⋯»: i pulsanti che non sono stati nella barra e le voci fisse.
    pub(super) fn menu_entries(&self) -> Vec<HeaderAction> {
        let mut entries = self.menu_overflow.clone();
        for a in HeaderAction::FIXED_MENU {
            if !entries.contains(&a) {
                entries.push(a);
            }
        }
        entries
    }

    /// Disegna la barra delle azioni in `r` e registra le zone cliccabili.
    pub(super) fn draw_actions(&mut self, d: &mut Draw, t: &Theme, r: Rect, hover: Option<(f32, f32)>) {
        self.menu_overflow.clear();
        let o = tones(t);
        d.fill(r.x, r.y, r.w, r.h, hex(o.chrome));
        if r.w <= 0.0 || r.h <= 0.0 {
            return;
        }
        let label = send_label(self);
        let send_w = button_width(d, label);
        let pick = Pick::new(self, d);
        let status = self.status_label();
        let status_w = pill_width(d, &status);
        let file = self.file.as_ref();
        let specs: Vec<(BarButton, f32)> = bar_buttons(file.is_some())
            .into_iter()
            .map(|b| (b, button_width(d, tr(b.label()))))
            .collect();
        let info = info_parts(self, d);
        let lay = layout(r, pick.width(), send_w, status_w, &specs, (info.full_w, info.compact_w));
        let sendable = self.sendable();
        let send_hov = hover.is_some_and(|(x, y)| lay.send.contains(x, y));
        let queued = sendable && self.multi.chosen().is_none() && self.look.working();
        widgets::draw_button(d, t, lay.send, label, if queued { Style::Queue } else { Style::Primary }, sendable, send_hov, false);
        if sendable {
            self.hits.push((Hit::Send, lay.send));
            self.send_aim = send_hov.then_some(lay.send);
        }
        let pick_hov = hover.is_some_and(|(x, y)| lay.pick.contains(x, y));
        let dot = state_color(t, self.look.state.as_deref()).unwrap_or(hex(t.ok));
        pick.draw(d, t, lay.pick, pick_hov, dot);
        self.hits.push((Hit::Destination, lay.pick));
        if let Some(sr) = lay.status {
            self.draw_status_pill(d, t, sr, &status, self.analysis.decide_count() > 0, hover);
            self.hits.push((Hit::Status, sr));
        }
        let after_empty = self.analysis.after.is_empty();
        let text_empty = self.last_text.trim().is_empty();
        let file_dirty = self.file.as_ref().is_some_and(|f| f.dirty);
        for (button, br) in &lay.buttons {
            let enabled = button.enabled(after_empty, text_empty, file_dirty);
            let hov = hover.is_some_and(|(x, y)| br.contains(x, y));
            widgets::draw_button(d, t, *br, tr(button.label()), Style::Normal, enabled, hov, false);
            if enabled {
                self.hits.push((button.hit(), *br));
            }
        }
        let more_hov = hover.is_some_and(|(x, y)| lay.more.contains(x, y));
        widgets::icon_button(
            d,
            t,
            lay.more,
            glyph::MORE,
            Size::Header,
            Zone::Chrome,
            more_hov,
            hex(if more_hov { t.fg } else { t.muted }),
        );
        self.hits.push((Hit::ActionMenu, lay.more));
        self.menu_overflow = lay.overflow.iter().map(|b| b.action()).collect();
        if let Some(ir) = lay.info {
            self.draw_info(d, t, ir, &info);
        }
    }

    fn draw_status_pill(&self, d: &mut Draw, t: &Theme, r: Rect, label: &str, decide: bool, hover: Option<(f32, f32)>) {
        let color = if decide { t.warn } else { t.ok };
        let alpha = if decide { 0.17 } else { 0.15 };
        let hov = hover.is_some_and(|(x, y)| r.contains(x, y));
        d.fill_round(r.x, r.y, r.w, r.h, r.h / 2.0, hex(color).with_alpha(alpha));
        if hov {
            d.outline_round(r.x, r.y, r.w, r.h, r.h / 2.0, hex(color).with_alpha(0.5), 1.0);
        }
        let icon = if decide { glyph::WARNING } else { glyph::CHECK_MARK };
        widgets::icon(d, icon, Rect::new(r.x + 7.0, r.y, 12.0, r.h), Size::Header, hex(color));
        let ty = style::center_y(r.y, r.h, 18.0);
        d.push_clip(r.x + 24.0, r.y, (r.w - 28.0).max(0.0), r.h);
        d.ui_text_sized(label, r.x + 24.0, ty, (r.w - 28.0).max(0.0), 16.0, hex(t.fg), style::FONT_BODY, false);
        d.pop_clip();
    }

    fn draw_info(&self, d: &mut Draw, t: &Theme, r: Rect, info: &InfoParts) {
        let ty = style::center_y(r.y, r.h, 18.0);
        d.push_clip(r.x, r.y, r.w, r.h);
        let mut x = r.x;
        d.ui_text_sized(&info.tokens, x, ty, info.tokens_w + 4.0, 16.0, hex(crate::entity::style::secondary(t)), style::FONT_BODY, false);
        x += info.tokens_w;
        if let Some(saving) = &info.saving
            && x + INFO_GAP + info.saving_w <= r.x + r.w + 0.5
        {
            x += INFO_GAP;
            d.ui_text_sized(saving, x, ty, info.saving_w + 4.0, 16.0, hex(t.ok), style::FONT_BODY, true);
            x += info.saving_w;
        }
        if let Some(cost) = &info.cost
            && x + INFO_COST_GAP + info.cost_w <= r.x + r.w + 0.5
        {
            x += INFO_COST_GAP;
            d.ui_text_sized(cost, x, ty, info.cost_w + 4.0, 16.0, hex(crate::entity::style::secondary(t)), style::FONT_BODY, false);
        }
        d.pop_clip();
    }
}

/// Scheda della pillola di stato cliccata: porta alla prima cosa da decidere (anche da una
/// vista temporanea) e apre la scheda Revisione.
impl PromptView {
    pub(super) fn go_first_decide(&mut self, outs: &mut Vec<PromptOut>) {
        self.sync_temporary();
        if self.temp_open() {
            self.close_temporary_views(outs);
            self.temp_return = None;
        }
        self.select_tab(Tab::Revisione, outs);
        if let Some(i) = self.analysis.first_decide() {
            self.reveal_note(i);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::layout::ACTIONS_H;
    use super::*;

    fn rect(w: f32) -> Rect {
        Rect::new(0.0, 600.0, w, ACTIONS_H)
    }

    #[test]
    fn buttons_replace_discard_with_save_and_close_when_a_file_is_linked() {
        assert_eq!(
            bar_buttons(false),
            [BarButton::Capture, BarButton::Copy, BarButton::SplitSteps, BarButton::DiscardDraft]
        );
        assert_eq!(
            bar_buttons(true),
            [BarButton::Capture, BarButton::Copy, BarButton::SplitSteps, BarButton::SaveFile, BarButton::CloseFile]
        );
    }

    #[test]
    fn wide_bar_shows_every_button_and_the_full_info() {
        let specs = [(BarButton::Copy, 64.0), (BarButton::SplitSteps, 110.0), (BarButton::DiscardDraft, 104.0)];
        let lay = layout(rect(1300.0), 122.0, 56.0, 110.0, &specs, (300.0, 170.0));
        assert_eq!(lay.buttons.len(), 3);
        assert!(lay.overflow.is_empty());
        assert!(lay.status.is_some());
        let info = lay.info.expect("token e costo");
        assert_eq!(info.w, 300.0);
        assert!(lay.more.x + lay.more.w < info.x);
        // I pulsanti non si sovrappongono e stanno fra la pillola e ⋯.
        let mut last = lay.status.unwrap().x + lay.status.unwrap().w;
        for (_, br) in &lay.buttons {
            assert!(br.x >= last, "{br:?}");
            last = br.x + br.w;
        }
        assert!(lay.more.x >= last);
    }

    #[test]
    fn narrow_bar_puts_the_last_buttons_in_the_more_menu_and_keeps_the_rest() {
        let specs = [(BarButton::Copy, 64.0), (BarButton::SplitSteps, 110.0), (BarButton::DiscardDraft, 104.0)];
        let lay = layout(rect(719.0), 122.0, 56.0, 110.0, &specs, (240.0, 140.0));
        assert!(lay.buttons.iter().any(|(b, _)| *b == BarButton::Copy), "Copia resta nella barra");
        assert_eq!(lay.overflow.first(), Some(&BarButton::SplitSteps));
        assert!(lay.overflow.contains(&BarButton::DiscardDraft));
        assert!(lay.more.w > 0.0, "il menu ⋯ resta raggiungibile");
        assert!(lay.info.is_some());
        // Larghezza ancora minore: i pulsanti cedono il posto e l'informazione si accorcia.
        let lay = layout(rect(420.0), 122.0, 56.0, 110.0, &specs, (300.0, 170.0));
        assert!(lay.buttons.is_empty());
        assert_eq!(lay.overflow.len(), 3);
        assert!(lay.more.w > 0.0);
        assert_eq!(lay.status.map(|r| r.w), Some(110.0));
    }

    #[test]
    fn very_narrow_bar_gives_up_the_cost_then_the_pill_and_keeps_more() {
        let specs = [(BarButton::Copy, 64.0)];
        let lay = layout(rect(650.0), 122.0, 56.0, 110.0, &specs, (400.0, 160.0));
        assert!(lay.info.is_some());
        assert_eq!(lay.info.unwrap().w, 160.0, "resta token e risparmio, senza costo");
        let lay = layout(rect(700.0), 122.0, 56.0, 110.0, &specs, (250.0, 120.0));
        assert_eq!(lay.info.unwrap().w, 250.0);
        // A 420 il costo non c'è ma token e risparmio possono restare; a 360 nemmeno quelli.
        let lay = layout(rect(360.0), 122.0, 56.0, 110.0, &specs, (250.0, 200.0));
        assert!(lay.info.is_none());
        assert!(lay.more.w > 0.0);
        // Sotto la soglia anche la pillola di stato si toglie; restano Invio e ⋯.
        let narrow = layout(Rect::new(0.0, 600.0, 300.0, ACTIONS_H), 122.0, 56.0, 110.0, &specs, (250.0, 200.0));
        assert!(narrow.status.is_none());
        assert!(narrow.more.w > 0.0);
        assert!(narrow.send.w > 0.0 && narrow.pick.w > 0.0);
    }

    #[test]
    fn menu_actions_have_unique_ids_and_map_back() {
        let mut ids: Vec<u32> = HeaderAction::ALL.iter().map(|a| a.menu_id()).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), HeaderAction::ALL.len());
        for a in HeaderAction::ALL {
            assert_eq!(HeaderAction::from_menu_id(a.menu_id()), Some(a));
            assert!(!tr(a.label()).is_empty());
        }
        assert_eq!(HeaderAction::from_menu_id(999), None);
        for a in HeaderAction::FIXED_MENU {
            assert!(a.is_fixed_menu());
        }
        assert!(!HeaderAction::Copy.is_fixed_menu());
    }
}
