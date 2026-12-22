//! Scheda delle note sul testo della finestra del prompt (#196): passando il mouse su una parola
//! sottolineata del «Prima», dopo una pausa (`control/app/tooltip.rs`) o subito con un click, si
//! apre attaccata alla parola una scheda con titolo, motivo e pulsanti delle sue note.
//!
//! La parte pura (con i test) è divisa in tre: quali note stanno sotto il punto ([`spot_at`]),
//! cosa mostra la scheda ([`compose`]: una lista di righe, ognuna con la sua altezza e al più un
//! pulsante) e dove sta ([`place`]). [`Card`] decide apertura e chiusura. In fondo gli agganci
//! dell'[`Explorer`], con lo stesso schema di `sql_table_popup.rs`: la scheda sta sopra a tutto il
//! documento, quindi click, rotella, cursore e tooltip chiedono prima a lei.
//!
//! Per mostrare altro sotto il titolo basta una riga nuova in [`Row`] con altezza e disegno.

use super::Explorer;
use super::prompt_view::{NoteSeverity, PromptNote, PromptOut, PromptView};
use crate::boundary::platform::gfx::{Draw, hex};
use crate::boundary::ui::header::CursorKind;
use crate::boundary::ui::tooltip::wrap;
use crate::boundary::ui::widgets::{self, Style};
use crate::entity::i18n::tr;
use crate::entity::layout::Rect;
use crate::entity::style;
use crate::entity::theme::Theme;

const PAD: f32 = 12.0;
/// Rientro del testo rispetto al segno della gravità.
const INDENT: f32 = 14.0;
const LINE_H: f32 = 18.0;
const BTN_H: f32 = 26.0;
const BTN_ROW_H: f32 = 32.0;
const CHOICE_H: f32 = 30.0;
const RULE_H: f32 = 13.0;
/// Distanza dalla parola.
const GAP: f32 = 2.0;
/// Distanza minima dai bordi del documento.
const EDGE: f32 = 8.0;
const MIN_W: f32 = 200.0;
const MAX_W: f32 = 440.0;
/// Sotto questa altezza la scheda non si stringe più: piuttosto copre la parola.
const MIN_H: f32 = 72.0;

/// Pulsante della scheda; gli indici sono quelli delle note dell'analisi mostrata.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum CardHit {
    /// Pulsante della nota («Applica», «Usa»).
    Action(usize),
    /// «Usa» sul candidato `.1` della nota `.0`.
    Choice(usize, usize),
}

/// Parola sottolineata sotto il punto e note che la riguardano.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Spot {
    anchor: Rect,
    notes: Vec<usize>,
}

/// Note sotto il punto; la parola è il tratto più stretto, se una nota ne copre un'altra.
pub(super) fn spot_at(words: &[(usize, Rect)], x: f32, y: f32) -> Option<Spot> {
    let under = || words.iter().filter(|(_, r)| r.contains(x, y));
    let anchor = under().map(|(_, r)| *r).min_by(|a, b| a.w.total_cmp(&b.w))?;
    let mut notes: Vec<usize> = Vec::new();
    for (i, _) in under() {
        if !notes.contains(i) {
            notes.push(*i);
        }
    }
    Some(Spot { anchor, notes })
}

/// Riquadro della scheda di misura `size` per la parola `anchor`, dentro `b`: sotto, sopra se sotto
/// non ci sta, altrimenti dal lato con più posto e più bassa (il contenuto scorre). Con una parola
/// più larga della scheda si sta attorno al mouse (`at_x`).
pub(super) fn place(anchor: Rect, at_x: f32, size: (f32, f32), b: Rect) -> Rect {
    let w = size.0.min((b.w - 2.0 * EDGE).max(0.0));
    let left = if anchor.w > w { (at_x - w / 2.0).max(anchor.x).min(anchor.x + anchor.w - w) } else { anchor.x };
    let x = left.min(b.x + b.w - EDGE - w).max(b.x + EDGE);
    let (top, bottom) = (b.y + EDGE, b.y + b.h - EDGE);
    let under = anchor.y + anchor.h + GAP;
    let (below, above) = (bottom - under, anchor.y - GAP - top);
    let h = size.1;
    let (y, h) = if h <= below {
        (under, h)
    } else if h <= above {
        (anchor.y - GAP - h, h)
    } else if below.max(above) >= MIN_H {
        if below >= above { (under, below) } else { (top, above) }
    } else {
        let h = h.min((bottom - top).max(0.0));
        ((bottom - h).max(top), h)
    };
    Rect::new(x, y, w, h)
}

/// Fascia fra la parola e la scheda: attraversarla non chiude.
fn corridor(anchor: Rect, card: Rect) -> Option<Rect> {
    let (a1, c1) = (anchor.y + anchor.h, card.y + card.h);
    let (y0, y1) = if card.y >= a1 {
        (a1, card.y)
    } else if c1 <= anchor.y {
        (c1, anchor.y)
    } else {
        return None;
    };
    Some(Rect::new(card.x, y0, card.w, y1 - y0))
}

/// Contenuto di una riga della scheda.
#[derive(Clone, Debug, PartialEq)]
enum Row {
    Title { text: String, dot: Option<NoteSeverity> },
    Text(String),
    Button { hit: CardHit, label: String, w: f32 },
    /// Candidato con «Usa» a destra.
    Choice { hit: CardHit, label: String, button: String, w: f32 },
    /// Filo fra due note.
    Rule,
}

/// Righe della scheda, con posizione e altezza dall'inizio del contenuto.
#[derive(Clone, Debug, Default, PartialEq)]
struct Content {
    rows: Vec<(f32, f32, Row)>,
    w: f32,
    h: f32,
}

impl Content {
    fn push(&mut self, h: f32, w: f32, row: Row) {
        self.rows.push((self.h, h, row));
        self.h += h;
        self.w = self.w.max(w);
    }

    /// Pulsanti a vista nel corpo `body` con il contenuto scorso di `scroll`.
    fn hits(&self, body: Rect, scroll: f32) -> Vec<(CardHit, Rect)> {
        self.rows
            .iter()
            .filter_map(|(y, h, row)| {
                let (hit, r) = button_rect(row, Rect::new(body.x, body.y + y - scroll, body.w, *h))?;
                let (y0, y1) = (r.y.max(body.y), (r.y + r.h).min(body.y + body.h));
                (y1 > y0).then(|| (hit, Rect::new(r.x, y0, r.w, y1 - y0)))
            })
            .collect()
    }
}

/// Pulsante della riga che occupa `r`.
fn button_rect(row: &Row, r: Rect) -> Option<(CardHit, Rect)> {
    let y = r.y + (r.h - BTN_H) / 2.0;
    match row {
        Row::Button { hit, w, .. } => Some((*hit, Rect::new(r.x + INDENT, y, *w, BTN_H))),
        Row::Choice { hit, w, .. } => Some((*hit, Rect::new(r.x + r.w - w, y, *w, BTN_H))),
        _ => None,
    }
}

/// Righe per le note `ids`, larghe al più `max_w`; `measure(testo, grassetto)` dà la larghezza.
fn compose(notes: &[PromptNote], ids: &[usize], max_w: f32, measure: &dyn Fn(&str, bool) -> f32) -> Content {
    let mut c = Content::default();
    let text_w = (max_w - INDENT).max(20.0);
    let button_w = |label: &str| (measure(label, false) + 20.0).max(48.0);
    let mut seen: Vec<&PromptNote> = Vec::new();
    for &i in ids {
        let Some(n) = notes.get(i) else { continue };
        // Due note uguali senza pulsante si leggono una volta sola.
        if n.action.is_none() && seen.iter().any(|s| s.title == n.title && s.message == n.message) {
            continue;
        }
        if !seen.is_empty() {
            c.push(RULE_H, 0.0, Row::Rule);
        }
        seen.push(n);
        let mut dot = Some(n.severity);
        for (text, bold) in [(&n.title, true), (&n.message, false)] {
            if text.is_empty() {
                continue;
            }
            for line in wrap(text, text_w, &|s| measure(s, bold)) {
                let w = measure(&line, bold) + INDENT;
                // Il segno della gravità sta sulla prima riga, anche in una nota senza titolo.
                let row = if bold || dot.is_some() { Row::Title { text: line, dot: dot.take() } } else { Row::Text(line) };
                c.push(LINE_H, w, row);
            }
        }
        if !n.choices.is_empty() {
            let button = tr("Usa").to_string();
            let w = button_w(&button);
            for (k, label) in n.choices.iter().enumerate() {
                let label = elide_start(label, (text_w - w - 10.0).max(20.0), &|s| measure(s, false));
                let row_w = INDENT + measure(&label, false) + 10.0 + w;
                c.push(CHOICE_H, row_w, Row::Choice { hit: CardHit::Choice(i, k), label, button: button.clone(), w });
            }
        } else if let Some(label) = &n.action {
            let w = button_w(label);
            c.push(BTN_ROW_H, INDENT + w, Row::Button { hit: CardHit::Action(i), label: label.clone(), w });
        }
    }
    c.w = c.w.min(max_w);
    c
}

/// Accorcia dall'inizio: di un percorso contano la fine e la riga.
fn elide_start(text: &str, max_w: f32, measure: &dyn Fn(&str) -> f32) -> String {
    if measure(text) <= max_w {
        return text.to_string();
    }
    text.char_indices()
        .skip(1)
        .map(|(i, _)| format!("…{}", &text[i..]))
        .find(|s| measure(s) <= max_w)
        .unwrap_or_else(|| "…".to_string())
}

/// Scheda aperta.
#[derive(Debug)]
struct Open {
    spot: Spot,
    /// Mouse all'apertura.
    at_x: f32,
    /// Riquadro, pulsanti e scorrimento massimo dell'ultimo disegno.
    rect: Option<Rect>,
    hits: Vec<(CardHit, Rect)>,
    scroll: f32,
    max_scroll: f32,
}

/// Effetto di un movimento del mouse.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Moved {
    /// La scheda si è chiusa: serve ridisegnare.
    pub closed: bool,
    /// Il mouse è su una parola: (ri)parte l'attesa prima di aprire.
    pub arm: bool,
}

/// Click con la scheda: dentro è suo, fuori la chiude.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum CardClick {
    Outside,
    Inside(Option<CardHit>),
}

/// Apertura e chiusura della scheda.
#[derive(Default)]
pub(super) struct Card {
    open: Option<Open>,
    /// Parola sotto il mouse in attesa della pausa.
    pending: Option<Spot>,
    /// Parola su cui la scheda è stata chiusa di proposito: non si riapre finché il mouse non esce.
    muted: Option<Spot>,
    last: Option<(f32, f32)>,
}

impl Card {
    fn show(&mut self, spot: Spot, at_x: f32) {
        self.pending = None;
        self.muted = None;
        if self.open.as_ref().is_some_and(|o| o.spot == spot) {
            return;
        }
        self.open = Some(Open { spot, at_x, rect: None, hits: Vec::new(), scroll: 0.0, max_scroll: 0.0 });
    }

    pub(super) fn contains(&self, x: f32, y: f32) -> bool {
        self.open.as_ref().and_then(|o| o.rect).is_some_and(|r| r.contains(x, y))
    }

    fn hit_at(&self, x: f32, y: f32) -> Option<usize> {
        self.open.as_ref()?.hits.iter().position(|(_, r)| r.contains(x, y))
    }

    /// Movimento del mouse: la scheda resta sulla parola, su di sé e nella fascia fra le due.
    pub(super) fn pointer(&mut self, words: &[(usize, Rect)], x: f32, y: f32) -> Moved {
        let moved = self.last.replace((x, y)) != Some((x, y));
        let crossing = |o: &Open| o.rect.and_then(|r| corridor(o.spot.anchor, r)).is_some_and(|c| c.contains(x, y));
        if self.contains(x, y) || self.open.as_ref().is_some_and(crossing) {
            self.pending = None;
            return Moved::default();
        }
        let spot = spot_at(words, x, y);
        if self.muted != spot {
            self.muted = None;
        }
        let mut closed = false;
        if let Some(o) = &self.open {
            if spot.as_ref() == Some(&o.spot) {
                self.pending = None;
                return Moved::default();
            }
            // Dentro la stessa parola con altre note: la scheda resta finché non si apre la nuova.
            if !o.spot.anchor.contains(x, y) {
                self.open = None;
                closed = true;
            }
        }
        let next = spot.filter(|_| self.muted.is_none());
        let arm = next.is_some() && (moved || next != self.pending);
        self.pending = next;
        Moved { closed, arm }
    }

    /// Finita la pausa: apre la scheda se il mouse è ancora sulla parola. `true` = ridisegnare.
    pub(super) fn due(&mut self, words: &[(usize, Rect)]) -> bool {
        let (Some(spot), Some((x, y))) = (self.pending.take(), self.last) else { return false };
        if spot_at(words, x, y).as_ref() != Some(&spot) {
            return false;
        }
        self.show(spot, x);
        true
    }

    /// Click sul testo: sulla parola la scheda si apre subito.
    pub(super) fn press(&mut self, words: &[(usize, Rect)], x: f32, y: f32) {
        if let Some(spot) = spot_at(words, x, y) {
            self.last = Some((x, y));
            self.show(spot, x);
        }
    }

    pub(super) fn click(&mut self, x: f32, y: f32) -> CardClick {
        if !self.contains(x, y) {
            self.close();
            return CardClick::Outside;
        }
        let hit = self.hit_at(x, y).and_then(|k| Some(self.open.as_ref()?.hits.get(k)?.0));
        if hit.is_some() {
            self.close();
        }
        CardClick::Inside(hit)
    }

    /// Rotella: sulla scheda scorre il suo contenuto (true), altrove la chiude.
    pub(super) fn wheel(&mut self, x: f32, y: f32, delta: i32) -> bool {
        if !self.contains(x, y) {
            self.close();
            return false;
        }
        if let Some(o) = &mut self.open {
            o.scroll = (o.scroll - delta as f32 / 120.0 * 2.0 * CHOICE_H).clamp(0.0, o.max_scroll);
        }
        true
    }

    /// Chiusura voluta (tasto, rotella, click). `true` se era aperta.
    pub(super) fn close(&mut self) -> bool {
        let open = self.open.take();
        let was = open.is_some();
        if let Some(spot) = self.pending.take().or(open.map(|o| o.spot)) {
            self.muted = Some(spot);
        }
        was
    }

    /// Il mouse è uscito, o il documento non è più a vista. `true` se era aperta.
    pub(super) fn leave(&mut self) -> bool {
        std::mem::take(self).open.is_some()
    }

    /// Analisi nuova: `map` dà la nuova posizione di ogni nota. Se le note della scheda ci sono
    /// ancora tutte, resta aperta.
    fn rebind(&mut self, map: &[Option<usize>]) {
        let moved = |s: &Spot| -> Option<Spot> {
            let notes = s.notes.iter().map(|i| map.get(*i).copied().flatten()).collect::<Option<Vec<_>>>()?;
            Some(Spot { anchor: s.anchor, notes })
        };
        self.pending = self.pending.as_ref().and_then(moved);
        self.muted = self.muted.as_ref().and_then(moved);
        self.open = self.open.take().and_then(|mut o| {
            o.spot = moved(&o.spot)?;
            // I pulsanti disegnati portano gli indici di prima.
            o.hits.retain_mut(|(h, _)| {
                let (CardHit::Action(i) | CardHit::Choice(i, _)) = h;
                match map.get(*i).copied().flatten() {
                    Some(n) => {
                        *i = n;
                        true
                    }
                    None => false,
                }
            });
            Some(o)
        });
    }

    /// Parole ridisegnate: se la sua si è spostata o non è più a vista, la scheda si chiude.
    pub(super) fn follow(&mut self, words: &[(usize, Rect)]) {
        let Some(o) = &mut self.open else { return };
        let a = o.spot.anchor;
        let here = words
            .iter()
            .filter(|(i, r)| o.spot.notes.contains(i) && r.x == a.x && r.y == a.y)
            .map(|(_, r)| *r)
            .min_by(|p, q| p.w.total_cmp(&q.w));
        match here {
            Some(r) => o.spot.anchor = r,
            None => self.open = None,
        }
    }

    fn draw(&mut self, d: &mut Draw, t: &Theme, notes: &[PromptNote], bounds: Rect, hover: Option<(f32, f32)>) {
        let Some(o) = &mut self.open else { return };
        let size = style::FONT_BODY;
        let max_w = (MAX_W.min(bounds.w - 2.0 * EDGE) - 2.0 * PAD).max(20.0);
        let c = compose(notes, &o.spot.notes, max_w, &|s, bold| d.r.ui_text_width_as(s, size, bold));
        if c.rows.is_empty() {
            self.open = None;
            return;
        }
        let r = place(o.spot.anchor, o.at_x, ((c.w + 2.0 * PAD).max(MIN_W), c.h + 2.0 * PAD), bounds);
        let body = Rect::new(r.x + PAD, r.y + PAD, (r.w - 2.0 * PAD).max(0.0), (r.h - 2.0 * PAD).max(0.0));
        o.rect = Some(r);
        o.max_scroll = (c.h - body.h).max(0.0);
        o.scroll = o.scroll.clamp(0.0, o.max_scroll);
        o.hits = c.hits(body, o.scroll);
        widgets::surface(d, t, r, style::Surface::Popup);
        let tones = style::tones(t);
        let fg = hex(t.fg);
        d.push_clip(body.x, body.y, body.w, body.h);
        for (y, h, row) in &c.rows {
            let line = Rect::new(body.x, body.y + y - o.scroll, body.w, *h);
            if line.y + line.h <= body.y || line.y >= body.y + body.h {
                continue;
            }
            let (tx, tw) = (line.x + INDENT, (line.w - INDENT).max(0.0) + 8.0);
            let button = |d: &mut Draw, label: &str| {
                if let Some((_, br)) = button_rect(row, line) {
                    let hov = hover.is_some_and(|(hx, hy)| body.contains(hx, hy) && br.contains(hx, hy));
                    widgets::draw_button(d, t, br, label, Style::Normal, true, hov, false);
                }
            };
            match row {
                Row::Title { text, dot } => {
                    if let Some(s) = dot {
                        d.ellipse(line.x + 4.0, line.y + LINE_H / 2.0 + 1.0, 4.0, 4.0, hex(s.color(t)), None);
                    }
                    d.ui_text_as(text, tx, line.y, tw, LINE_H + 2.0, fg, size, true);
                }
                Row::Text(text) => d.ui_text_as(text, tx, line.y, tw, LINE_H + 2.0, hex(t.muted), size, false),
                Row::Button { label, .. } => button(d, label),
                Row::Choice { label, button: b, .. } => {
                    d.ui_text_as(label, tx, style::center_y(line.y, line.h, LINE_H), tw, LINE_H + 2.0, fg, size, false);
                    button(d, b);
                }
                Row::Rule => d.fill(line.x, line.y + RULE_H / 2.0, line.w, 1.0, hex(tones.border)),
            }
        }
        d.pop_clip();
        if o.max_scroll > 0.0 && body.h > 0.0 {
            let th = (body.h * body.h / c.h).max(18.0).min(body.h);
            let ty = body.y + (body.h - th) * o.scroll / o.max_scroll;
            d.fill_round(r.x + r.w - 7.0, ty, 4.0, th, 2.0, hex(tones.border_strong));
        }
    }
}

/// Dove finisce ogni nota di `old` in `new`: solo le note rimaste identiche.
fn note_map(old: &[PromptNote], new: &[PromptNote]) -> Vec<Option<usize>> {
    let mut used = vec![false; new.len()];
    old.iter()
        .map(|n| {
            let i = (0..new.len()).find(|&i| !used[i] && new[i] == *n)?;
            used[i] = true;
            Some(i)
        })
        .collect()
}

impl PromptView {
    /// Prima di sostituire le note con `new`: scheda e parole passano agli indici nuovi.
    pub(super) fn card_rebind(&mut self, new: &[PromptNote]) {
        let map = note_map(&self.analysis.notes, new);
        self.card.rebind(&map);
        self.note_words = self.note_words.iter().filter_map(|(i, r)| Some((map.get(*i).copied().flatten()?, *r))).collect();
    }

    fn card_out(&self, x: f32, y: f32, hit: CardHit) -> PromptOut {
        match hit {
            CardHit::Action(i) => PromptOut::NoteAction(i, x, y),
            CardHit::Choice(i, k) => PromptOut::NoteChoice(i, k),
        }
    }
}

// ---------- agganci dell'explorer ----------

impl Explorer {
    fn prompt_view_mut(&mut self) -> Option<&mut PromptView> {
        self.editor.as_mut()?.prompt.as_deref_mut()
    }

    fn prompt_card(&self) -> Option<&Card> {
        Some(&self.editor.as_ref()?.prompt.as_deref()?.card)
    }

    pub(super) fn prompt_card_over(&self, x: f32, y: f32) -> bool {
        self.prompt_card().is_some_and(|c| c.contains(x, y))
    }

    /// Click con la scheda aperta: dentro lo gestisce (true); fuori la chiude e il click prosegue.
    pub(super) fn prompt_card_click(&mut self, x: f32, y: f32) -> bool {
        let Some(p) = self.prompt_view_mut() else { return false };
        let CardClick::Inside(hit) = p.card.click(x, y) else { return false };
        let out = hit.map(|h| p.card_out(x, y, h));
        self.prompt_out.extend(out);
        self.focus = true;
        true
    }

    /// Click arrivato al testo del «Prima»: su una parola sottolineata apre subito la scheda.
    pub(super) fn prompt_card_press(&mut self, x: f32, y: f32) {
        if let Some(p) = self.prompt_view_mut() {
            p.card.press(&p.note_words, x, y);
        }
    }

    pub(super) fn prompt_card_wheel(&mut self, x: f32, y: f32, delta: i32) -> bool {
        self.prompt_view_mut().is_some_and(|p| p.card.wheel(x, y, delta))
    }

    /// Tasto: Esc chiude la scheda e si ferma lì; gli altri la chiudono e proseguono.
    pub(super) fn prompt_card_key(&mut self, vk: u16) -> Option<bool> {
        // I modificatori da soli (Ctrl, Shift, Alt, Win) non scrivono niente.
        if matches!(vk, 0x10 | 0x11 | 0x12 | 0x5B | 0x5C) {
            return None;
        }
        let closed = self.prompt_view_mut()?.card.close();
        (closed && vk == 0x1B).then_some(true)
    }

    pub(super) fn prompt_card_cursor(&self, x: f32, y: f32) -> Option<CursorKind> {
        let c = self.prompt_card().filter(|c| c.contains(x, y))?;
        Some(if c.hit_at(x, y).is_some() { CursorKind::Hand } else { CursorKind::Arrow })
    }

    pub(super) fn prompt_card_hover_key(&self, x: f32, y: f32) -> Option<u32> {
        let c = self.prompt_card().filter(|c| c.contains(x, y))?;
        Some(6_000_000 + c.hit_at(x, y).map_or(0, |k| k as u32 + 1))
    }

    /// Movimento del mouse senza trascinamenti. `true` = ridisegnare.
    pub(super) fn prompt_card_move(&mut self, x: f32, y: f32) -> bool {
        let mine = self.own(x, y) && !self.in_other(x, y);
        let Some(p) = self.prompt_view_mut() else { return false };
        if !mine {
            return p.card.leave();
        }
        let m = p.card.pointer(&p.note_words, x, y);
        self.prompt_card_arm |= m.arm;
        m.closed
    }

    /// Chiude la scheda del documento a vista (mouse uscito, focus perso). `true` se era aperta.
    pub(super) fn prompt_card_leave(&mut self) -> bool {
        self.prompt_view_mut().is_some_and(|p| p.card.leave())
    }

    /// Il mouse si è mosso su una parola sottolineata: l'`App` fa (ri)partire l'attesa.
    pub fn take_prompt_card_arm(&mut self) -> bool {
        std::mem::take(&mut self.prompt_card_arm)
    }

    /// Finita l'attesa: apre la scheda dov'è il mouse, qui o in una finestra staccata. Con `covered`
    /// (menu o pannello sopra il documento) nella finestra principale non si apre. `true` =
    /// ridisegnare.
    pub fn prompt_card_due(&mut self, covered: bool) -> bool {
        let mut any = false;
        if covered {
            self.prompt_card_leave();
        } else if let Some(p) = self.prompt_view_mut() {
            any |= p.card.due(&p.note_words);
        }
        for fl in &mut self.floats {
            if let Some(p) = fl.group.editor.as_mut().and_then(|e| e.prompt.as_deref_mut()) {
                any |= p.card.due(&p.note_words);
            }
        }
        any
    }

    /// Disegna la scheda sopra il documento, sempre dentro la sua area.
    pub(super) fn draw_prompt_card(&mut self, d: &mut Draw, t: &Theme) {
        let Some(bounds) = self.editor_rect() else { return };
        let hover = self.hover;
        if let Some(p) = self.prompt_view_mut() {
            p.card.draw(d, t, &p.analysis.notes, bounds, hover);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::prompt_view::PromptAnalysis;
    use super::*;

    const B: Rect = Rect { x: 0.0, y: 0.0, w: 800.0, h: 600.0 };

    /// Larghezza finta: 10 DIP per carattere.
    fn m(s: &str, _bold: bool) -> f32 {
        s.chars().count() as f32 * 10.0
    }

    fn note(title: &str, action: Option<&str>, choices: &[&str]) -> PromptNote {
        PromptNote {
            range: 0..3,
            title: title.into(),
            message: "motivo".into(),
            severity: NoteSeverity::Suggestion,
            action: action.map(String::from),
            choices: choices.iter().map(|s| s.to_string()).collect(),
        }
    }

    fn word() -> Rect {
        Rect::new(100.0, 100.0, 60.0, 18.0)
    }

    /// Come dopo un disegno: riquadro e pulsanti della scheda aperta.
    fn lay(card: &mut Card, notes: &[PromptNote], bounds: Rect) -> Rect {
        let o = card.open.as_mut().expect("scheda aperta");
        let c = compose(notes, &o.spot.notes, 400.0, &m);
        let r = place(o.spot.anchor, o.at_x, (c.w + 2.0 * PAD, c.h + 2.0 * PAD), bounds);
        let body = Rect::new(r.x + PAD, r.y + PAD, r.w - 2.0 * PAD, r.h - 2.0 * PAD);
        o.rect = Some(r);
        o.max_scroll = (c.h - body.h).max(0.0);
        o.hits = c.hits(body, o.scroll);
        r
    }

    fn center(card: &Card, hit: CardHit) -> (f32, f32) {
        let r = card.open.as_ref().unwrap().hits.iter().find(|(h, _)| *h == hit).expect("pulsante a vista").1;
        (r.x + r.w / 2.0, r.y + r.h / 2.0)
    }

    #[test]
    fn spot_collects_every_note_under_the_point() {
        let sentence = Rect::new(50.0, 100.0, 300.0, 18.0);
        let words = [(0, sentence), (1, word()), (2, word()), (3, Rect::new(400.0, 100.0, 40.0, 18.0))];
        let s = spot_at(&words, 120.0, 105.0).unwrap();
        assert_eq!(s, Spot { anchor: word(), notes: vec![0, 1, 2] });
        assert_eq!(spot_at(&words, 60.0, 105.0).unwrap(), Spot { anchor: sentence, notes: vec![0] });
        assert_eq!(spot_at(&words, 410.0, 105.0).unwrap().notes, [3]);
        assert!(spot_at(&words, 120.0, 130.0).is_none());
    }

    #[test]
    fn card_sits_below_then_above() {
        let r = place(word(), 120.0, (200.0, 90.0), B);
        assert_eq!((r.x, r.y, r.w, r.h), (100.0, 118.0 + GAP, 200.0, 90.0));
        let low = Rect::new(100.0, 570.0, 60.0, 18.0);
        let r = place(low, 120.0, (200.0, 90.0), B);
        assert_eq!(r.y + r.h, 570.0 - GAP);
    }

    #[test]
    fn card_stays_inside_at_the_edges() {
        let inside = |r: Rect, b: Rect| r.x >= b.x && r.y >= b.y && r.x + r.w <= b.x + b.w && r.y + r.h <= b.y + b.h;
        for (x, y) in [(0.0, 0.0), (780.0, 0.0), (0.0, 582.0), (780.0, 582.0)] {
            let r = place(Rect::new(x, y, 20.0, 18.0), x, (300.0, 120.0), B);
            assert!(inside(r, B), "{x} {y}: {r:?}");
        }
        // Documento che non parte da zero, più stretto della scheda.
        let b = Rect::new(200.0, 50.0, 150.0, 300.0);
        assert!(inside(place(Rect::new(300.0, 60.0, 40.0, 18.0), 310.0, (300.0, 120.0), b), b));
    }

    #[test]
    fn tall_card_shrinks_without_covering_the_word() {
        let w = Rect::new(100.0, 200.0, 60.0, 18.0);
        let r = place(w, 120.0, (200.0, 2000.0), B);
        assert_eq!((r.y, r.y + r.h), (218.0 + GAP, 600.0 - EDGE));
        let r = place(Rect::new(100.0, 400.0, 60.0, 18.0), 120.0, (200.0, 2000.0), B);
        assert_eq!((r.y, r.y + r.h), (EDGE, 400.0 - GAP));
    }

    #[test]
    fn wide_word_opens_around_the_mouse() {
        let r = place(Rect::new(100.0, 100.0, 600.0, 18.0), 500.0, (200.0, 90.0), B);
        assert_eq!(r.x, 400.0);
        let r = place(Rect::new(100.0, 100.0, 600.0, 18.0), 690.0, (200.0, 90.0), B);
        assert_eq!(r.x, 500.0);
    }

    #[test]
    fn opens_after_the_pause_and_only_on_the_word() {
        let words = [(0, word())];
        let mut c = Card::default();
        assert_eq!(c.pointer(&words, 10.0, 10.0), Moved::default());
        assert!(!c.due(&words));
        assert_eq!(c.pointer(&words, 110.0, 105.0), Moved { closed: false, arm: true });
        assert!(c.open.is_none());
        // Un movimento fa ripartire l'attesa, un evento senza spostamento no.
        assert!(c.pointer(&words, 112.0, 105.0).arm);
        assert!(!c.pointer(&words, 112.0, 105.0).arm);
        assert!(c.due(&words));
        assert!(c.open.is_some());
        // Uscito prima della fine della pausa: niente.
        let mut c = Card::default();
        c.pointer(&words, 110.0, 105.0);
        c.pointer(&words, 10.0, 10.0);
        assert!(!c.due(&words));
    }

    #[test]
    fn stays_open_from_the_word_to_the_card_and_closes_outside() {
        for (w, bounds) in [(word(), B), (Rect::new(100.0, 560.0, 60.0, 18.0), B)] {
            let words = [(0, w)];
            let notes = [note("Enfasi", Some("Applica"), &[])];
            let mut c = Card::default();
            c.press(&words, w.x + 5.0, w.y + 5.0);
            let r = lay(&mut c, &notes, bounds);
            let x = w.x + 20.0;
            let gap = if r.y > w.y { w.y + w.h + GAP / 2.0 } else { w.y - GAP / 2.0 };
            for y in [w.y + 9.0, gap, r.y + r.h / 2.0, gap, w.y + 9.0] {
                assert_eq!(c.pointer(&words, x, y), Moved::default());
                assert!(c.open.is_some(), "y {y}");
            }
            assert!(c.pointer(&words, r.x + r.w + 30.0, r.y + 5.0).closed);
            assert!(c.open.is_none());
        }
    }

    #[test]
    fn click_opens_at_once_and_a_click_elsewhere_closes() {
        let words = [(0, word())];
        let mut c = Card::default();
        c.press(&words, 10.0, 10.0);
        assert!(c.open.is_none());
        c.press(&words, 110.0, 105.0);
        lay(&mut c, &[note("Enfasi", None, &[])], B);
        assert_eq!(c.click(700.0, 500.0), CardClick::Outside);
        assert!(c.open.is_none());
    }

    #[test]
    fn closed_on_purpose_does_not_reopen_until_the_mouse_leaves() {
        let words = [(0, word())];
        let mut c = Card::default();
        c.press(&words, 110.0, 105.0);
        assert!(c.close());
        assert!(!c.pointer(&words, 111.0, 105.0).arm);
        assert!(!c.due(&words));
        c.pointer(&words, 10.0, 10.0);
        assert!(c.pointer(&words, 111.0, 105.0).arm);
    }

    #[test]
    fn wheel_scrolls_the_card_and_closes_it_elsewhere() {
        let words = [(0, word())];
        let many: Vec<String> = (0..30).map(|i| format!("a.rs:{i}")).collect();
        let many: Vec<&str> = many.iter().map(String::as_str).collect();
        let notes = [note("Scegli", Some("Scegli"), &many)];
        let mut c = Card::default();
        c.press(&words, 110.0, 105.0);
        let r = lay(&mut c, &notes, B);
        assert!(c.open.as_ref().unwrap().max_scroll > 0.0);
        assert!(c.wheel(r.x + 5.0, r.y + 5.0, -240));
        lay(&mut c, &notes, B);
        let o = c.open.as_ref().unwrap();
        assert!(o.scroll > 0.0);
        // Il primo candidato è uscito dalla vista: niente click fuori dal corpo.
        assert!(o.hits.iter().all(|(h, b)| *h != CardHit::Choice(0, 0) && b.y >= r.y + PAD && b.y + b.h <= r.y + r.h));
        assert!(!c.wheel(700.0, 20.0, -120));
        assert!(c.open.is_none());
    }

    #[test]
    fn same_word_notes_share_the_card_with_their_buttons() {
        let notes = [note("Enfasi", Some("Applica"), &[]), note("Vago", None, &[]), note("Vago", None, &[]), note("Forse «x»", Some("Usa"), &[])];
        let c = compose(&notes, &[0, 1, 2, 3], 400.0, &m);
        let titles: Vec<&str> = c.rows.iter().filter_map(|(_, _, r)| if let Row::Title { text, .. } = r { Some(text.as_str()) } else { None }).collect();
        assert_eq!(titles, ["Enfasi", "Vago", "Forse «x»"]);
        let hits: Vec<CardHit> = c.hits(Rect::new(0.0, 0.0, 400.0, c.h), 0.0).into_iter().map(|(h, _)| h).collect();
        assert_eq!(hits, [CardHit::Action(0), CardHit::Action(3)]);
    }

    #[test]
    fn use_on_a_candidate_picks_that_one() {
        let words = [(1, word())];
        let notes = [note("Enfasi", None, &[]), note("Scegli", Some("Scegli"), &["a.rs:1", "b.rs:2", "c.rs:3"])];
        for k in 0..3 {
            let mut c = Card::default();
            c.press(&words, 110.0, 105.0);
            lay(&mut c, &notes, B);
            let (x, y) = center(&c, CardHit::Choice(1, k));
            assert_eq!(c.click(x, y), CardClick::Inside(Some(CardHit::Choice(1, k))));
        }
    }

    #[test]
    fn long_paths_keep_the_file_and_the_line() {
        let f = |s: &str| m(s, false);
        assert_eq!(elide_start("src/a.rs:12", 200.0, &f), "src/a.rs:12");
        assert_eq!(elide_start("src/boundary/a.rs:12", 80.0, &f), "…a.rs:12");
        assert_eq!(elide_start("abc", 5.0, &f), "…");
    }

    fn view(notes: Vec<PromptNote>) -> PromptView {
        let mut v = PromptView::new();
        v.analysis.notes = notes;
        v.note_words = (0..v.analysis.notes.len()).map(|i| (i, word())).collect();
        v
    }

    #[test]
    fn same_notes_after_a_new_analysis_keep_the_card() {
        let n = note("Enfasi", Some("Applica"), &[]);
        let mut v = view(vec![n.clone()]);
        v.card.press(&v.note_words, 110.0, 105.0);
        lay(&mut v.card, &v.analysis.notes, B);
        // Una nota nuova prima della sua: l'indice cambia, la scheda resta con il pulsante giusto.
        let mut other = note("Verbo vago", None, &[]);
        other.range = 10..14;
        v.apply_analysis(PromptAnalysis { notes: vec![other.clone(), n], ..Default::default() }, 1);
        let (x, y) = center(&v.card, CardHit::Action(1));
        assert_eq!(v.card.pointer(&v.note_words, 110.0, 105.0), Moved::default());
        assert_eq!(v.card.click(x, y), CardClick::Inside(Some(CardHit::Action(1))));
        // La nota non c'è più: via anche la scheda.
        v.card.press(&v.note_words, 110.0, 105.0);
        assert!(v.card.open.is_some());
        v.apply_analysis(PromptAnalysis { notes: vec![other], ..Default::default() }, 2);
        assert!(v.card.open.is_none() && v.note_words.is_empty());
    }

    #[test]
    fn writing_or_moving_the_word_closes_the_card() {
        let mut v = view(vec![note("Enfasi", Some("Applica"), &[])]);
        v.sync_text("SUBITO");
        v.card.press(&v.note_words, 110.0, 105.0);
        v.sync_text("SUBITO");
        assert!(v.card.open.is_some());
        v.sync_text("SUBITO!");
        assert!(v.card.open.is_none());
        v.card.press(&v.note_words, 110.0, 105.0);
        v.card.follow(&[(0, word())]);
        assert!(v.card.open.is_some());
        v.card.follow(&[(0, Rect::new(100.0, 82.0, 60.0, 18.0))]);
        assert!(v.card.open.is_none());
    }

    #[test]
    fn card_buttons_win_over_the_covered_ones() {
        use crate::entity::console::ConsoleKind;
        let mut ex = Explorer::new(true, 0.45, crate::entity::theme::by_name("Dracula"));
        ex.open_console(ConsoleKind::Prompt);
        let v = ex.prompt_view_mut().expect("finestra del prompt");
        *v = view(vec![note("Scegli", Some("Scegli"), &["a.rs:1", "b.rs:2"])]);
        v.card.press(&v.note_words, 110.0, 105.0);
        let r = lay(&mut v.card, &v.analysis.notes, B);
        // Sotto tutta la scheda c'è il pulsante di una riduzione.
        v.cover_for_test(r);
        let (x, y) = center(&v.card, CardHit::Choice(0, 1));
        let blank = (r.x + 2.0, r.y + 2.0);
        assert!(ex.prompt_card_over(x, y));
        assert_eq!(ex.prompt_card_cursor(x, y), Some(CursorKind::Hand));
        assert_eq!(ex.prompt_card_cursor(blank.0, blank.1), Some(CursorKind::Arrow));
        // Sul fondo della scheda il click si ferma e la scheda resta.
        assert!(ex.click(blank.0, blank.1));
        assert!(ex.take_prompt_out().is_empty());
        assert!(ex.click(x, y));
        assert_eq!(ex.take_prompt_out(), [PromptOut::NoteChoice(0, 1)]);
        assert!(!ex.prompt_card_over(x, y));
    }

    #[test]
    fn escape_closes_the_card_and_other_keys_go_on() {
        use crate::entity::console::ConsoleKind;
        let mut ex = Explorer::new(true, 0.45, crate::entity::theme::by_name("Dracula"));
        ex.open_console(ConsoleKind::Prompt);
        let v = ex.prompt_view_mut().unwrap();
        *v = view(vec![note("Enfasi", None, &[])]);
        ex.prompt_card_press(110.0, 105.0);
        assert_eq!(ex.prompt_card_key(0x11), None);
        assert_eq!(ex.prompt_card_key(0x1B), Some(true));
        assert_eq!(ex.prompt_card_key(0x1B), None);
        ex.prompt_card_press(110.0, 105.0);
        assert_eq!(ex.prompt_card_key(0x41), None);
        assert!(ex.prompt_card().unwrap().open.is_none());
    }

    #[test]
    fn a_covered_document_does_not_open_the_card() {
        use crate::entity::console::ConsoleKind;
        let mut ex = Explorer::new(true, 0.45, crate::entity::theme::by_name("Dracula"));
        ex.open_console(ConsoleKind::Prompt);
        let v = ex.prompt_view_mut().unwrap();
        *v = view(vec![note("Enfasi", None, &[])]);
        v.card.pointer(&v.note_words, 110.0, 105.0);
        assert!(!ex.prompt_card_due(true));
        let v = ex.prompt_view_mut().unwrap();
        v.card.pointer(&v.note_words, 110.0, 105.0);
        assert!(ex.prompt_card_due(false));
    }
}
