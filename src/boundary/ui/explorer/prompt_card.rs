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
//!
//! Le note che citano un file (#197) hanno in fondo, fuori dallo scorrimento, il nome del file
//! (collegamento) e le righe di codice attorno all'occorrenza ([`Foot`]). Con più candidati
//! l'anteprima segue la riga sotto il mouse; le righe le legge il control su richiesta
//! ([`Explorer::take_prompt_preview_request`]).

use super::Explorer;
use crate::boundary::ui::rich::code_lines_from;
use super::prompt_view::{FileLink, NoteSeverity, PromptAnalysis, PromptNote, PromptOut, PromptView};
use crate::boundary::platform::gfx::{Draw, hex};
use crate::boundary::ui::header::CursorKind;
use crate::boundary::ui::tooltip::wrap;
use crate::boundary::ui::widgets::{self, Style};
use crate::entity::i18n::{fill, lang, tr};
use crate::entity::layout::Rect;
use crate::entity::prompt::lint::RuleId;
use crate::entity::prompt::preview::{CodeLines, CodeSpot, LINES};
use crate::entity::prompt::review::Family;
use crate::entity::style;
use crate::entity::text::syntax;
use crate::entity::theme::Theme;

const PAD: f32 = 12.0;
/// Rientro del testo rispetto al segno della gravità.
const INDENT: f32 = 14.0;
const LINE_H: f32 = 18.0;
const BTN_H: f32 = 28.0;
const BTN_ROW_H: f32 = 36.0;
const CHOICE_H: f32 = 32.0;
const RULE_H: f32 = 13.0;
/// Distanza dalla parola.
const GAP: f32 = 2.0;
/// Distanza minima dai bordi del documento.
const EDGE: f32 = 8.0;
const MIN_W: f32 = 200.0;
const MAX_W: f32 = 440.0;
/// Larghezza massima di una scheda con l'anteprima del codice.
const CODE_W: f32 = 580.0;
const CODE_PT: f32 = 9.0;
pub(super) const CODE_LH: f32 = 15.0;
pub(super) const CODE_PAD: f32 = 4.0;
/// Sotto questa altezza la scheda non si stringe più: piuttosto copre la parola.
const MIN_H: f32 = 72.0;

/// Pulsante della scheda; gli indici sono quelli delle note dell'analisi mostrata.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum CardHit {
    /// Pulsante della nota («Applica», «Usa»).
    Action(usize),
    /// Secondo pulsante della nota («Aggiungi al dizionario»).
    SecondaryAction(usize),
    /// «Usa» sul candidato `.1` della nota `.0`.
    Choice(usize, usize),
    /// Nome del file `.1` ([`PromptNote::files`]) della nota `.0`.
    Open(usize, usize),
    /// «Spegni regola» sulla nota del lint.
    Mute(usize),
}

/// Parola sottolineata sotto il punto e note che la riguardano.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Spot {
    pub(super) anchor: Rect,
    pub(super) notes: Vec<usize>,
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
    /// Forma proposta per una nota ortografica: la prima è in evidenza.
    Suggestion { hit: CardHit, label: String, w: f32, primary: bool },
    /// Candidato con «Usa» a destra; con un file l'etichetta, larga `link`, lo apre.
    Choice { hit: CardHit, label: String, button: String, w: f32, link: Option<f32> },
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

    /// Pulsanti e collegamenti a vista nel corpo `body` con il contenuto scorso di `scroll`.
    fn hits(&self, body: Rect, scroll: f32) -> Vec<(CardHit, Rect)> {
        self.rows
            .iter()
            .flat_map(|(y, h, row)| {
                let line = Rect::new(body.x, body.y + y - scroll, body.w, *h);
                [button_rect(row, line), link_rect(row, line)].into_iter().flatten()
            })
            .filter_map(|(hit, r)| Some((hit, clip_to(r, body)?)))
            .collect()
    }

    /// Righe dei candidati a vista: con il mouse sopra, l'anteprima è la loro.
    fn choice_rows(&self, body: Rect, scroll: f32) -> Vec<((usize, usize), Rect)> {
        self.rows
            .iter()
            .filter_map(|(y, h, row)| {
                let Row::Choice { hit: CardHit::Choice(i, k), .. } = row else { return None };
                Some(((*i, *k), clip_to(Rect::new(body.x, body.y + y - scroll, body.w, *h), body)?))
            })
            .collect()
    }
}

/// La parte di `r` dentro l'altezza di `body`.
fn clip_to(r: Rect, body: Rect) -> Option<Rect> {
    let (y0, y1) = (r.y.max(body.y), (r.y + r.h).min(body.y + body.h));
    (y1 > y0).then(|| Rect::new(r.x, y0, r.w, y1 - y0))
}

/// Etichetta cliccabile di un candidato con un file.
fn link_rect(row: &Row, r: Rect) -> Option<(CardHit, Rect)> {
    let Row::Choice { hit: CardHit::Choice(i, k), link: Some(w), .. } = row else { return None };
    Some((CardHit::Open(*i, *k), Rect::new(r.x + INDENT, r.y + (r.h - BTN_H) / 2.0, *w, BTN_H)))
}

/// File di cui la scheda mostra il nome e l'anteprima.
#[derive(Clone, Debug, PartialEq)]
struct Foot<'a> {
    hit: CardHit,
    link: &'a FileLink,
    /// Ci sono candidati: lo spazio del codice è fisso, così le righe non si spostano sotto il mouse.
    fixed: bool,
}

/// Il file della scheda per le note `ids`: quello del candidato sotto il mouse (`focus`), o il primo.
fn foot<'a>(notes: &'a [PromptNote], ids: &[usize], focus: Option<(usize, usize)>) -> Option<Foot<'a>> {
    let at = |i: usize, k: usize| Some((i, k, notes.get(i)?.files.get(k)?.as_ref()?));
    let (i, k, link) = focus
        .filter(|(i, _)| ids.contains(i))
        .and_then(|(i, k)| at(i, k))
        .or_else(|| ids.iter().find_map(|&i| (0..notes.get(i)?.files.len()).find_map(|k| at(i, k))))?;
    let fixed = ids.iter().filter_map(|&i| notes.get(i)).any(|n| !n.choices.is_empty() && n.files.iter().any(Option::is_some));
    Some(Foot { hit: CardHit::Open(i, k), link, fixed })
}

/// Righe di codice sotto il nome: `preview` è `None` finché non arriva e se il file non si mostra.
fn code_rows(foot: &Foot, preview: Option<&CodeLines>) -> usize {
    if foot.fixed { LINES } else { preview.map_or(0, |p| p.lines.len()) }
}

/// Altezza del nome e del codice, col filo sopra se la scheda ha altre righe.
fn foot_height(rows: usize, rule: bool) -> f32 {
    let code = if rows == 0 { 0.0 } else { rows as f32 * CODE_LH + 2.0 * CODE_PAD };
    (if rule { RULE_H } else { 0.0 }) + LINE_H + 2.0 + code
}

/// Pulsante della riga che occupa `r`.
fn button_rect(row: &Row, r: Rect) -> Option<(CardHit, Rect)> {
    let y = r.y + (r.h - BTN_H) / 2.0;
    match row {
        Row::Button { hit, w, .. } | Row::Suggestion { hit, w, .. } => {
            Some((*hit, Rect::new(r.x + INDENT, y, *w, BTN_H)))
        }
        Row::Choice { hit, w, .. } => Some((*hit, Rect::new(r.x + r.w - w, y, *w, BTN_H))),
        _ => None,
    }
}

/// Righe per le note `ids`, larghe al più `max_w`; `measure(testo, grassetto)` dà la larghezza.
fn compose(notes: &[PromptNote], ids: &[usize], mutable: &[usize], max_w: f32, measure: &dyn Fn(&str, bool) -> f32) -> Content {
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
        // Una menzione risolta ha solo il file, in fondo alla scheda.
        if n.title.is_empty() && n.message.is_empty() && n.action.is_none() && n.choices.is_empty() {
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
        // Il motivo della nota; per una svista di battitura non aggiunge niente, e una scheda che
        // copre due note della stessa famiglia lo dice una volta sola.
        if !is_spelling(n.family) && !n.message.is_empty() && !seen.iter().rev().skip(1).any(|s| s.family == n.family) {
            for line in wrap(&fill("Perché: {}", &[n.family.why(lang())]), text_w, &|s| measure(s, false)) {
                let w = measure(&line, false) + INDENT;
                c.push(LINE_H, w, Row::Text(line));
            }
        }
        if is_spelling(n.family) {
            for (k, label) in n.choices.iter().enumerate() {
                let w = button_w(label);
                c.push(
                    BTN_ROW_H,
                    INDENT + w,
                    Row::Suggestion { hit: CardHit::Choice(i, k), label: label.clone(), w, primary: k == 0 },
                );
            }
        } else if !n.choices.is_empty() {
            let button = tr("Usa").to_string();
            let w = button_w(&button);
            for (k, label) in n.choices.iter().enumerate() {
                let label = elide_start(label, (text_w - w - 10.0).max(20.0), &|s| measure(s, false));
                let label_w = measure(&label, false);
                let link = n.files.get(k).is_some_and(Option::is_some).then_some(label_w);
                let row_w = INDENT + label_w + 10.0 + w;
                c.push(CHOICE_H, row_w, Row::Choice { hit: CardHit::Choice(i, k), label, button: button.clone(), w, link });
            }
        }
        // Le note ortografiche hanno forme proposte + «Ignora»; per le altre note con candidati
        // il pulsante «Scegli»/«Usa» non si aggiunge (resta solo il pulsante dell'azione se non
        // ci sono candidati).
        if (is_spelling(n.family) || n.choices.is_empty())
            && let Some(label) = &n.action
        {
            let w = button_w(label);
            c.push(BTN_ROW_H, INDENT + w, Row::Button { hit: CardHit::Action(i), label: label.clone(), w });
        }
        if let Some(label) = &n.secondary_action {
            let w = button_w(label);
            c.push(BTN_ROW_H, INDENT + w, Row::Button { hit: CardHit::SecondaryAction(i), label: label.clone(), w });
        }
        if mutable.contains(&i) {
            let label = tr("Spegni regola").to_string();
            let w = button_w(&label);
            c.push(BTN_ROW_H, INDENT + w, Row::Button { hit: CardHit::Mute(i), label, w });
        }
    }
    c.w = c.w.min(max_w);
    c
}

/// Nota del gruppo «Ortografia»: le sue `choices` sono le forme proposte, non file candidati.
fn is_spelling(family: Family) -> bool {
    matches!(
        family,
        Family::ParolaSconosciuta | Family::DoppieMaiuscole | Family::SpazioPunteggiatura | Family::Apostrofo
    )
}

/// Accorcia dall'inizio: di un percorso contano la fine e la riga.
pub(super) fn elide_start(text: &str, max_w: f32, measure: &dyn Fn(&str) -> f32) -> String {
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
    /// Righe dei candidati dell'ultimo disegno e candidato sotto il mouse.
    choice_rows: Vec<((usize, usize), Rect)>,
    focus: Option<(usize, usize)>,
    /// Anteprime arrivate; `None` = file che non si mostra.
    previews: Vec<(CodeSpot, Option<CodeLines>)>,
}

impl Open {
    fn preview(&self, spot: &CodeSpot) -> Option<&CodeLines> {
        self.previews.iter().find(|(s, _)| s == spot)?.1.as_ref()
    }
}

/// Effetto di un movimento del mouse.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Moved {
    /// La scheda si è chiusa: serve ridisegnare.
    pub closed: bool,
    /// Il mouse è su un altro candidato: cambia l'anteprima.
    pub redraw: bool,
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
    /// Nota di cui aprire la scheda al prossimo disegno (navigazione da tastiera, #192).
    request: Option<usize>,
}

impl Card {
    fn show(&mut self, spot: Spot, at_x: f32) {
        self.pending = None;
        self.muted = None;
        if self.open.as_ref().is_some_and(|o| o.spot == spot) {
            return;
        }
        self.open = Some(Open {
            spot,
            at_x,
            rect: None,
            hits: Vec::new(),
            scroll: 0.0,
            max_scroll: 0.0,
            choice_rows: Vec::new(),
            focus: None,
            previews: Vec::new(),
        });
    }

    /// Chiude la scheda e chiede di aprire quella della nota `i` al prossimo disegno.
    pub(super) fn request(&mut self, i: usize) {
        self.open = None;
        self.pending = None;
        self.request = Some(i);
    }

    /// Apre la scheda chiesta, se la parola della sua nota è a vista.
    pub(super) fn open_requested(&mut self, words: &[(usize, Rect)]) {
        let Some(i) = self.request.take() else { return };
        let Some((_, r)) = words.iter().find(|(k, _)| *k == i) else { return };
        let (x, y) = (r.x + r.w / 2.0, r.y + r.h / 2.0);
        if let Some(spot) = spot_at(words, x, y) {
            self.show(spot, x);
        }
    }

    pub(super) fn contains(&self, x: f32, y: f32) -> bool {
        self.open.as_ref().and_then(|o| o.rect).is_some_and(|r| r.contains(x, y))
    }

    /// Riquadro della parola o frase su cui la scheda è aperta.
    pub(super) fn anchor(&self) -> Option<Rect> {
        self.open.as_ref().map(|o| o.spot.anchor)
    }

    /// Indici delle note della scheda aperta (#205: contorno `accent` sulla nota aperta).
    pub(super) fn open_indices(&self) -> &[usize] {
        self.open.as_ref().map_or(&[], |o| o.spot.notes.as_slice())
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
            let mut redraw = false;
            if let Some(o) = &mut self.open
                && let Some((at, _)) = o.choice_rows.iter().find(|(_, r)| r.contains(x, y))
            {
                redraw = o.focus.replace(*at) != Some(*at);
            }
            return Moved { redraw, ..Moved::default() };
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
        Moved { closed, redraw: false, arm }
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
                let (CardHit::Action(i) | CardHit::SecondaryAction(i) | CardHit::Choice(i, _) | CardHit::Open(i, _) | CardHit::Mute(i)) = h;
                match map.get(*i).copied().flatten() {
                    Some(n) => {
                        *i = n;
                        true
                    }
                    None => false,
                }
            });
            o.focus = o.focus.and_then(|(i, k)| Some((map.get(i).copied().flatten()?, k)));
            o.choice_rows.clear();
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

    /// Il file di cui la scheda aperta aspetta l'anteprima.
    fn preview_wanted(&self, notes: &[PromptNote]) -> Option<CodeSpot> {
        let o = self.open.as_ref()?;
        let spot = &foot(notes, &o.spot.notes, o.focus)?.link.spot;
        (!o.previews.iter().any(|(s, _)| s == spot)).then(|| spot.clone())
    }

    fn set_preview(&mut self, spot: &CodeSpot, lines: &Option<CodeLines>) {
        if let Some(o) = &mut self.open
            && !o.previews.iter().any(|(s, _)| s == spot)
        {
            o.previews.push((spot.clone(), lines.clone()));
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw(&mut self, d: &mut Draw, t: &Theme, et: &Theme, notes: &[PromptNote], mutable: &[usize], bounds: Rect, hover: Option<(f32, f32)>) {
        let Some(o) = &mut self.open else { return };
        let size = style::FONT_BODY;
        let foot = foot(notes, &o.spot.notes, o.focus);
        let preview = foot.as_ref().and_then(|f| o.preview(&f.link.spot)).cloned();
        let preview = preview.as_ref();
        let code = foot.as_ref().map_or(0, |f| code_rows(f, preview));
        let limit = if code > 0 { CODE_W } else { MAX_W };
        let max_w = (limit.min(bounds.w - 2.0 * EDGE) - 2.0 * PAD).max(20.0);
        let c = compose(notes, &o.spot.notes, mutable, max_w, &|s, bold| d.r.ui_text_width_as(s, size, bold));
        if c.rows.is_empty() && foot.is_none() {
            self.open = None;
            return;
        }
        let name = foot.as_ref().map(|f| elide_start(&f.link.label, max_w - INDENT, &|s| d.r.ui_text_width_as(s, size, false)));
        let name_w = name.as_deref().map_or(0.0, |n| d.r.ui_text_width_as(n, size, false));
        // Con il codice la scheda è larga il massimo: non cambia passando fra i candidati.
        let w = if code > 0 { max_w } else { c.w.max(name_w + INDENT).min(max_w) };
        let rule = !c.rows.is_empty();
        let below = if foot.is_some() { foot_height(code, rule) } else { 0.0 };
        let r = place(o.spot.anchor, o.at_x, ((w + 2.0 * PAD).max(MIN_W), c.h + below + 2.0 * PAD), bounds);
        let inner = Rect::new(r.x + PAD, r.y + PAD, (r.w - 2.0 * PAD).max(0.0), (r.h - 2.0 * PAD).max(0.0));
        // Se manca posto scorrono le righe, ma almeno un candidato resta a vista.
        let body = Rect::new(inner.x, inner.y, inner.w, (inner.h - below).max(c.h.min(CHOICE_H)).min(inner.h));
        o.rect = Some(r);
        o.max_scroll = (c.h - body.h).max(0.0);
        o.scroll = o.scroll.clamp(0.0, o.max_scroll);
        o.hits = c.hits(body, o.scroll);
        o.choice_rows = c.choice_rows(body, o.scroll);
        // Nome del file e codice, sotto le righe.
        let under = Rect::new(inner.x, body.y + body.h, inner.w, (inner.y + inner.h - body.y - body.h).max(0.0));
        let top = under.y + if rule { RULE_H } else { 0.0 };
        let name_rect = Rect::new(inner.x + INDENT, top, name_w.min((inner.w - INDENT).max(0.0)), LINE_H + 2.0);
        if let Some(f) = &foot
            && let Some(hit) = clip_to(name_rect, under)
        {
            o.hits.push((f.hit, hit));
        }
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
            let button_style = |d: &mut Draw, label: &str, style: Style| {
                if let Some((_, br)) = button_rect(row, line) {
                    let hov = hover.is_some_and(|(hx, hy)| body.contains(hx, hy) && br.contains(hx, hy));
                    widgets::draw_button(d, t, br, label, style, true, hov, false);
                }
            };
            match row {
                Row::Title { text, dot } => {
                    if let Some(s) = dot {
                        d.ellipse(line.x + 4.0, line.y + LINE_H / 2.0 + 1.0, 4.0, 4.0, hex(s.color(t)), None);
                    }
                    d.ui_text_as(text, tx, line.y, tw, LINE_H + 2.0, fg, size, true);
                }
                Row::Text(text) => d.ui_text_as(text, tx, line.y, tw, LINE_H + 2.0, hex(crate::entity::style::secondary(t)), size, false),
                Row::Button { label, .. } => button_style(d, label, Style::Normal),
                Row::Suggestion { label, primary, .. } => {
                    let style = if *primary { Style::Primary } else { Style::Normal };
                    button_style(d, label, style);
                }
                Row::Choice { label, button: b, link, .. } => {
                    let ty = style::center_y(line.y, line.h, LINE_H);
                    let color = if link.is_some() { hex(t.accent) } else { fg };
                    d.ui_text_as(label, tx, ty, tw, LINE_H + 2.0, color, size, false);
                    // Il candidato dell'anteprima.
                    if let (Some(f), Some((CardHit::Open(i, k), _))) = (&foot, link_rect(row, line))
                        && f.hit == CardHit::Open(i, k)
                        && f.fixed
                    {
                        d.fill(line.x + 2.0, line.y + 6.0, 3.0, line.h - 12.0, hex(t.accent));
                    }
                    button_style(d, b, Style::Normal);
                }
                Row::Rule => d.fill(line.x, line.y + RULE_H / 2.0, line.w, 1.0, hex(tones.border)),
            }
        }
        d.pop_clip();
        if let Some(name) = &name {
            d.push_clip(under.x, under.y, under.w, under.h);
            if rule {
                d.fill(under.x, under.y + RULE_H / 2.0, under.w, 1.0, hex(tones.border));
            }
            let over = hover.is_some_and(|(hx, hy)| name_rect.contains(hx, hy));
            d.ui_text_as(name, name_rect.x, name_rect.y, name_rect.w + 8.0, LINE_H + 2.0, hex(t.accent), size, false);
            if over {
                d.fill(name_rect.x, name_rect.y + LINE_H, name_rect.w, 1.0, hex(t.accent));
            }
            if code > 0 {
                let area = Rect::new(under.x, name_rect.y + LINE_H + 2.0, under.w, code as f32 * CODE_LH + 2.0 * CODE_PAD);
                d.fill_round(area.x, area.y, area.w, area.h, crate::entity::style::RADIUS_CONTROL, hex(tones.canvas));
                if let Some(p) = preview {
                    draw_code(d, t, et, area, p);
                }
            }
            d.pop_clip();
        }
        if o.max_scroll > 0.0 && body.h > 0.0 {
            let th = (body.h * body.h / c.h).max(18.0).min(body.h);
            let ty = body.y + (body.h - th) * o.scroll / o.max_scroll;
            crate::boundary::ui::widgets::thin_thumb(d, t, r.x + r.w - 2.0, ty, th);
        }
    }
}

/// Righe di codice con i colori dell'editor, la riga trovata in evidenza e senza il rientro comune.
pub(super) fn draw_code(d: &mut Draw, t: &Theme, et: &Theme, area: Rect, p: &CodeLines) {
    let (adv, _) = d.r.mono_metrics_pt(CODE_PT);
    let lines = code_lines_from(p.lang, &p.lines.join("\n"), p.state);
    let indent = p
        .lines
        .iter()
        .filter(|l| !l.trim().is_empty())
        .map(|l| l.chars().take_while(|c| c.is_whitespace()).map(|c| if c == '\t' { 4 } else { 1 }).sum::<usize>())
        .min()
        .unwrap_or(0);
    d.push_clip(area.x, area.y, area.w, area.h);
    for (k, runs) in lines.iter().enumerate() {
        let y = area.y + CODE_PAD + k as f32 * CODE_LH;
        if p.hit == Some(k) {
            d.fill(area.x, y, area.w, CODE_LH, hex(t.accent).with_alpha(0.22));
            d.fill(area.x, y, 2.0, CODE_LH, hex(t.accent));
        }
        let mut col = 0usize;
        for (s, tok) in runs {
            // Il rientro comune sono solo spazi: si saltano senza disegnarli.
            let skip = indent.saturating_sub(col).min(s.chars().take_while(|c| *c == ' ').count());
            let x = area.x + 8.0 + (col + skip).saturating_sub(indent) as f32 * adv;
            let rest = &s[skip..];
            let cols = s.chars().count();
            if !rest.trim().is_empty() && x < area.x + area.w {
                let (bold, italic) = syntax::style(*tok);
                let color = hex(syntax::palette_color(&et.syntax, t.fg, *tok));
                d.text_pt(rest, x, y, (cols + 2) as f32 * adv * 2.0, CODE_LH, color, CODE_PT, bold, italic);
            }
            col += cols;
        }
    }
    d.pop_clip();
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
    /// Parole che aprono la scheda sospesa: con «Revisione» a vista restano solo i riferimenti
    /// gia risolti (#197), che non stanno nel pannello.
    pub(super) fn card_words(&self) -> Vec<(usize, Rect)> {
        if self.review_visible {
            let panel = self.analysis.notes.len();
            self.note_words.iter().filter(|(i, _)| *i >= panel).copied().collect()
        } else {
            self.note_words.clone()
        }
    }

    pub(super) fn card_press_at(&mut self, x: f32, y: f32) {
        let words = self.card_words();
        self.card.press(&words, x, y);
    }

    pub(super) fn card_pointer_at(&mut self, x: f32, y: f32) -> Moved {
        let words = self.card_words();
        self.card.pointer(&words, x, y)
    }

    pub(super) fn card_due_at(&mut self) -> bool {
        let words = self.card_words();
        self.card.due(&words)
    }

    /// Una scheda sospesa di una nota del pannello sparisce quando «Revisione» torna a vista;
    /// i riferimenti risolti tengono la loro scheda.
    pub(super) fn hide_panel_card(&mut self) {
        if !self.review_visible {
            return;
        }
        let panel = self.analysis.notes.len();
        let ids = self.card.open_indices();
        if !ids.is_empty() && ids.iter().all(|&i| i < panel) {
            self.card.leave();
        }
    }

    /// Prima di sostituire le note con `new`: scheda e parole passano agli indici nuovi.
    pub(super) fn card_rebind(&mut self, new: &PromptAnalysis) {
        let map = note_map(&card_notes(&self.analysis), &card_notes(new));
        self.card.rebind(&map);
        let moved = |words: &[(usize, Rect)]| words.iter().filter_map(|(i, r)| Some((map.get(*i).copied().flatten()?, *r))).collect();
        self.note_words = moved(&self.note_words);
        self.other_words = moved(&self.other_words);
    }

    fn card_out(&self, x: f32, y: f32, hit: CardHit) -> PromptOut {
        match hit {
            CardHit::Action(i) => PromptOut::NoteAction(i, x, y),
            CardHit::SecondaryAction(i) => PromptOut::SpellAdd(self.note_word(i).unwrap_or_default()),
            CardHit::Choice(i, k) => PromptOut::NoteChoice(i, k),
            CardHit::Mute(i) => match card_notes(&self.analysis).get(i).and_then(|n| lint_rule(&self.analysis, n)) {
                Some(rule) => PromptOut::MuteRule(rule),
                None => PromptOut::NoteAction(usize::MAX, x, y),
            },
            CardHit::Open(i, k) => {
                let link = card_notes(&self.analysis).get(i).and_then(|n| n.files.get(k).cloned().flatten());
                PromptOut::OpenFile(link.map_or_else(|| CodeSpot { path: String::new(), line: None, col: 0, name: String::new() }, |l| l.spot))
            }
        }
    }
}

/// Regola del lint da cui viene la nota, se è del lint.
pub(super) fn lint_rule(a: &PromptAnalysis, note: &PromptNote) -> Option<RuleId> {
    a.rules.iter().find(|r| r.range == note.range && r.title == note.title).map(|r| r.rule)
}

/// Indici, fra le note della scheda, di quelle con «Spegni regola».
fn mutable_notes(a: &PromptAnalysis, notes: &[PromptNote]) -> Vec<usize> {
    (0..notes.len()).filter(|&i| lint_rule(a, &notes[i]).is_some()).collect()
}

/// Le note della scheda: quelle dell'elenco e poi le menzioni risolte.
fn card_notes(a: &PromptAnalysis) -> Vec<PromptNote> {
    [a.notes.as_slice(), a.mentions.as_slice()].concat()
}

// ---------- agganci dell'explorer ----------

impl Explorer {
    fn prompt_view_mut(&mut self) -> Option<&mut PromptView> {
        self.editor.as_mut()?.prompt.as_deref_mut()
    }

    /// Copia della nota `i` dell'analisi mostrata (per azioni e «Ripristina»).
    pub fn prompt_note(&mut self, i: usize) -> Option<PromptNote> {
        self.prompt_view_mut()?.analysis.notes.get(i).cloned()
    }

    /// Copia delle note dell'analisi mostrata.
    pub fn prompt_notes(&mut self) -> Vec<PromptNote> {
        self.prompt_view_mut().map(|p| p.analysis.notes.clone()).unwrap_or_default()
    }

    /// Regola del lint di una nota mostrata, per il menu «⋯» della nota.
    pub fn prompt_note_rule(&mut self, i: usize) -> Option<RuleId> {
        let p = self.prompt_view_mut()?;
        let note = p.analysis.notes.get(i)?;
        lint_rule(&p.analysis, note)
    }

    /// Ci sono note ancora aperte (per abilitare «Inserisci i consigli come checklist»).
    pub fn prompt_has_open_notes(&mut self) -> bool {
        self.prompt_view_mut().is_some_and(|p| p.analysis.remaining_checks() > 0)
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
            p.card_press_at(x, y);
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
            let closed = p.card.leave();
            let hover = p.clear_link_hover();
            return closed || hover;
        }
        let m = p.card_pointer_at(x, y);
        let hover = p.update_link_hover(x, y);
        let arm = m.arm;
        let changed = m.closed || m.redraw || hover;
        self.prompt_card_arm |= arm;
        changed
    }

    fn prompt_views_mut(&mut self) -> impl Iterator<Item = &mut PromptView> {
        let floats = self.floats.iter_mut().filter_map(|fl| fl.group.editor.as_mut()?.prompt.as_deref_mut());
        self.editor.as_mut().and_then(|e| e.prompt.as_deref_mut()).into_iter().chain(floats)
    }

    /// Il file di cui una scheda aperta aspetta l'anteprima, qui o in una finestra staccata.
    pub fn take_prompt_preview_request(&mut self) -> Option<CodeSpot> {
        self.prompt_views_mut().find_map(|p| {
            if p.card.open.is_some()
                && let Some(spot) = p.card.preview_wanted(&card_notes(&p.analysis))
            {
                return Some(spot);
            }
            p.review.preview_wanted(&p.analysis)
        })
    }

    /// Righe lette per `spot` (`None`: file che non si mostra), per le schede aperte.
    pub fn set_prompt_preview(&mut self, spot: &CodeSpot, lines: Option<CodeLines>) {
        for p in self.prompt_views_mut() {
            p.card.set_preview(spot, &lines);
            p.review.set_preview(spot, &lines);
        }
    }

    /// Chiude la scheda del documento a vista (mouse uscito, focus perso). `true` se era aperta.
    pub(super) fn prompt_card_leave(&mut self) -> bool {
        let Some(p) = self.prompt_view_mut() else { return false };
        let closed = p.card.leave();
        let hover = p.clear_link_hover();
        closed || hover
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
            any |= p.card_due_at();
        }
        for fl in &mut self.floats {
            if let Some(p) = fl.group.editor.as_mut().and_then(|e| e.prompt.as_deref_mut()) {
                any |= p.card_due_at();
            }
        }
        any
    }

    /// Disegna la scheda sopra il documento, sempre dentro la sua area.
    pub(super) fn draw_prompt_card(&mut self, d: &mut Draw, t: &Theme, et: &Theme) {
        let Some(bounds) = self.editor_rect() else { return };
        let hover = self.hover;
        if let Some(p) = self.prompt_view_mut()
            && p.card.open.is_some()
        {
            let mut notes = card_notes(&p.analysis);
            let mutable = mutable_notes(&p.analysis, &notes);
            p.quote_other(&mut notes);
            p.card.draw(d, t, et, &notes, &mutable, bounds, hover);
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
            files: Vec::new(),
            range: 0..3,
            title: title.into(),
            message: "motivo".into(),
            severity: NoteSeverity::Suggestion,
            family: crate::entity::prompt::review::Family::FileRiferimento,
            action: action.map(String::from),
            secondary_action: None,
            choices: choices.iter().map(|s| s.to_string()).collect(),
        }
    }

    fn word() -> Rect {
        Rect::new(100.0, 100.0, 60.0, 18.0)
    }

    /// Come dopo un disegno: riquadro e pulsanti della scheda aperta.
    fn lay(card: &mut Card, notes: &[PromptNote], bounds: Rect) -> Rect {
        let o = card.open.as_mut().expect("scheda aperta");
        let c = compose(notes, &o.spot.notes, &[], 400.0, &m);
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
        assert_eq!(c.pointer(&words, 110.0, 105.0), Moved { arm: true, ..Moved::default() });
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
        // Sopra il primo candidato ci sono titolo, testo e motivo della nota.
        assert!(c.wheel(r.x + 5.0, r.y + 5.0, -480));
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
        let c = compose(&notes, &[0, 1, 2, 3], &[], 400.0, &m);
        let titles: Vec<&str> = c.rows.iter().filter_map(|(_, _, r)| if let Row::Title { text, .. } = r { Some(text.as_str()) } else { None }).collect();
        assert_eq!(titles, ["Enfasi", "Vago", "Forse «x»"]);
        let hits: Vec<CardHit> = c.hits(Rect::new(0.0, 0.0, 400.0, c.h), 0.0).into_iter().map(|(h, _)| h).collect();
        assert_eq!(hits, [CardHit::Action(0), CardHit::Action(3)]);
    }

    #[test]
    fn the_card_says_why_once_for_notes_of_the_same_kind() {
        let texts = |notes: &[PromptNote]| -> String {
            let ids: Vec<usize> = (0..notes.len()).collect();
            let rows = compose(notes, &ids, &[], 400.0, &m).rows;
            rows.iter().filter_map(|(_, _, r)| if let Row::Text(t) = r { Some(t.as_str()) } else { None }).collect::<Vec<_>>().join(" ")
        };
        let why = fill("Perché: {}", &[Family::FileRiferimento.why(lang())]);
        let two = texts(&[note("Enfasi", None, &[]), note("Vago", None, &[])]);
        assert_eq!(two.matches(&why).count(), 1, "{two}");
        // Una svista di battitura si spiega da sé.
        let typo = PromptNote { family: Family::Apostrofo, ..note("Apostrofo", None, &[]) };
        assert_eq!(texts(&[typo]), "motivo");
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

    fn link(path: &str, line: u32) -> Option<FileLink> {
        let spot = CodeSpot { path: path.into(), line: Some(line), col: 0, name: "draw".into() };
        Some(FileLink { label: format!("{path}:{}", line + 1), spot })
    }

    fn choose() -> PromptNote {
        PromptNote { files: vec![link("a.rs", 0), link("b.rs", 1)], ..note("Scegli", Some("Scegli"), &["a.rs:1", "b.rs:2"]) }
    }

    #[test]
    fn the_preview_follows_the_row_under_the_mouse() {
        let words = [(0, word())];
        let notes = [choose()];
        let mut c = Card::default();
        c.press(&words, 110.0, 105.0);
        lay(&mut c, &notes, B);
        assert_eq!(c.preview_wanted(&notes).unwrap().path, "a.rs");
        let o = c.open.as_mut().unwrap();
        o.choice_rows = compose(&notes, &[0], &[], 400.0, &m).choice_rows(o.rect.unwrap(), 0.0);
        let second = o.choice_rows[1].1;
        assert!(c.pointer(&words, second.x + 2.0, second.y + 2.0).redraw);
        assert!(!c.pointer(&words, second.x + 3.0, second.y + 2.0).redraw);
        assert_eq!(c.preview_wanted(&notes).unwrap().path, "b.rs");
        // Arrivata (anche vuota) non si chiede più.
        let spot = c.preview_wanted(&notes).unwrap();
        c.set_preview(&spot, &None);
        assert!(c.preview_wanted(&notes).is_none());
    }

    #[test]
    fn candidates_and_mentions_open_their_file() {
        let notes = [choose()];
        let hits: Vec<CardHit> = compose(&notes, &[0], &[], 400.0, &m).hits(Rect::new(0.0, 0.0, 400.0, 500.0), 0.0).into_iter().map(|(h, _)| h).collect();
        assert_eq!(hits, [CardHit::Choice(0, 0), CardHit::Open(0, 0), CardHit::Choice(0, 1), CardHit::Open(0, 1)]);
        // Menzione risolta: nessuna riga, solo il file in fondo, con il codice a misura.
        let mention = PromptNote { message: String::new(), files: vec![link("git.rs", 206)], ..note("", None, &[]) };
        let notes = [mention];
        assert!(compose(&notes, &[0], &[], 400.0, &m).rows.is_empty());
        let f = foot(&notes, &[0], None).unwrap();
        assert_eq!((f.hit, f.fixed, code_rows(&f, None)), (CardHit::Open(0, 0), false, 0));
        assert!(foot(&[note("Enfasi", None, &[])], &[0], None).is_none());
        let n = [choose()];
        assert_eq!(code_rows(&foot(&n, &[0], None).unwrap(), None), LINES);
    }

    #[test]
    fn click_on_a_file_name_asks_to_open_it() {
        use crate::entity::console::ConsoleKind;
        let mut ex = Explorer::new(true, 0.45, crate::entity::theme::by_name("Dracula"));
        ex.open_console(ConsoleKind::Prompt);
        let v = ex.prompt_view_mut().unwrap();
        *v = view(Vec::new());
        v.analysis.mentions = vec![PromptNote { message: String::new(), files: vec![link("git.rs", 206)], ..note("", None, &[]) }];
        v.note_words = vec![(0, word())];
        v.card.press(&v.note_words, 110.0, 105.0);
        let spot = ex.take_prompt_preview_request().unwrap();
        assert_eq!(spot.path, "git.rs");
        ex.set_prompt_preview(&spot, None);
        assert!(ex.take_prompt_preview_request().is_none());
        let v = ex.prompt_view_mut().unwrap();
        let out = v.card_out(0.0, 0.0, CardHit::Open(0, 0));
        assert_eq!(out, PromptOut::OpenFile(spot));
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

    #[test]
    fn spelling_notes_show_proposed_forms_then_ignore_and_dictionary() {
        let mut n = note("Parola sconosciuta", Some("Ignora"), &["questa", "gesta"]);
        n.family = Family::ParolaSconosciuta;
        n.secondary_action = Some("Aggiungi al dizionario".into());
        let notes = [n];
        let c = compose(&notes, &[0], &[], 400.0, &m);
        let suggests: Vec<(&str, bool)> = c
            .rows
            .iter()
            .filter_map(|(_, _, r)| match r {
                Row::Suggestion { label, primary, .. } => Some((label.as_str(), *primary)),
                _ => None,
            })
            .collect();
        assert_eq!(suggests, [("questa", true), ("gesta", false)]);
        let hits: Vec<CardHit> = c
            .hits(Rect::new(0.0, 0.0, 400.0, c.h), 0.0)
            .into_iter()
            .map(|(h, _)| h)
            .collect();
        assert_eq!(
            hits,
            [
                CardHit::Choice(0, 0),
                CardHit::Choice(0, 1),
                CardHit::Action(0),
                CardHit::SecondaryAction(0)
            ]
        );
    }

    #[test]
    fn lint_notes_offer_to_turn_off_their_rule() {
        let n = note("Enfasi", Some("Applica"), &[]);
        let mut a = PromptAnalysis { notes: vec![note("Altro", None, &[]), n.clone()], ..PromptAnalysis::default() };
        a.rules.push(crate::boundary::ui::explorer::LintRef { range: n.range.clone(), title: "Enfasi", rule: RuleId::Enfasi });
        let notes = card_notes(&a);
        assert_eq!(mutable_notes(&a, &notes), [1]);
        let m = |s: &str, _: bool| s.len() as f32 * 7.0;
        let hits = |ids: &[usize]| -> Vec<CardHit> {
            compose(&notes, ids, &mutable_notes(&a, &notes), 400.0, &m)
                .hits(Rect::new(0.0, 0.0, 400.0, 500.0), 0.0)
                .into_iter()
                .map(|(h, _)| h)
                .collect()
        };
        assert_eq!(hits(&[1]), [CardHit::Action(1), CardHit::Mute(1)]);
        assert!(hits(&[0]).is_empty());
    }

    #[test]
    fn suspended_card_only_outside_review_but_mentions_always_keep_it() {
        // Scheda «Dopo» o «Libreria», vista temporanea o finestra stretta: la scheda sospesa c'è.
        let mut pv = view(vec![note("Enfasi", Some("Applica"), &[])]);
        pv.review_visible = false;
        pv.card_pointer_at(110.0, 105.0);
        assert!(pv.card_due_at());
        assert!(pv.card.open.is_some());
        let mut pv = view(vec![note("Enfasi", Some("Applica"), &[])]);
        pv.review_visible = false;
        pv.card_press_at(110.0, 105.0);
        assert!(pv.card.open.is_some());
        // Con «Revisione» a vista il mouse e il click su una parola del pannello non aprono la scheda.
        let mut pv = view(vec![note("Enfasi", Some("Applica"), &[])]);
        pv.review_visible = true;
        pv.card_pointer_at(110.0, 105.0);
        assert!(!pv.card_due_at());
        pv.card_press_at(110.0, 105.0);
        assert!(pv.card.open.is_none());
        // I riferimenti già risolti non sono nel pannello: tengono sempre la scheda col codice.
        let mention = PromptNote { message: String::new(), files: vec![link("git.rs", 206)], ..note("", None, &[]) };
        let mut pv = view(vec![note("Enfasi", Some("Applica"), &[])]);
        pv.analysis.mentions = vec![mention];
        pv.note_words.push((1, Rect::new(200.0, 100.0, 60.0, 18.0)));
        pv.review_visible = true;
        assert_eq!(pv.card_words().len(), 1);
        assert_eq!(pv.card_words()[0].0, 1);
        pv.card_press_at(210.0, 105.0);
        assert_eq!(pv.card.open_indices(), &[1usize][..]);
        pv.card_pointer_at(110.0, 105.0);
        assert!(!pv.card_due_at());
        // Passando a «Revisione» sparisce la scheda di una nota del pannello, resta quella del riferimento.
        let mut pv = view(vec![note("Enfasi", Some("Applica"), &[])]);
        pv.review_visible = false;
        pv.card_press_at(110.0, 105.0);
        assert!(pv.card.open.is_some());
        pv.review_visible = true;
        pv.hide_panel_card();
        assert!(pv.card.open.is_none());
        let mention = PromptNote { message: String::new(), files: vec![link("git.rs", 206)], ..note("", None, &[]) };
        let mut pv = view(vec![note("Enfasi", Some("Applica"), &[])]);
        pv.analysis.mentions = vec![mention];
        pv.note_words.push((1, Rect::new(200.0, 100.0, 60.0, 18.0)));
        pv.review_visible = true;
        pv.card_press_at(210.0, 105.0);
        pv.hide_panel_card();
        assert!(pv.card.open.is_some());
    }
}
