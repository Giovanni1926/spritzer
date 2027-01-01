//! Scheda sopra il campo quando l'agente aspetta l'utente: un permesso, una domanda o un piano da
//! approvare. Se le richieste sono più d'una si vede la prima, con il conteggio.
//!
//! La scheda mostra per intero ciò che si sta decidendo: se non ci sta il testo scorre, i pulsanti
//! restano fermi. Il testo dell'agente passa da [`visible`], così niente resta nascosto. Le risposte
//! valgono solo per ciò che si vedeva quando sono state date ([`Cards::press`]), dopo il primo mezzo
//! secondo ([`Guard`]) e, con la tastiera, solo a campo vuoto.
//!
//! Mouse e tasti li smista `src/control/app/chat_cards_glue.rs`, che manda la [`Decision`] alla
//! conversazione. Per le richieste di un delegato (#263) `asker` di [`Cards::draw`] è chi chiede.

use super::block::{Block, Builder, Ctx, Open, cols};
use super::{View, file_card, queue};
use crate::boundary::platform::gfx::{Draw, Renderer, hex};
use crate::boundary::ui::rich::{Body as PieceBody, Deco, Paint};
use crate::boundary::ui::scrollbar::{self, Bar};
use crate::boundary::ui::widgets::{Style, draw_button};
use crate::entity::chat::{Answer, Answering, Conversation, FileChange, Guard, Pending, PermissionKind, PermissionMode, PermissionRequest, Reply, Rule, visible};
use crate::entity::geom::Rect;
use crate::entity::i18n::{Lang, fill, lang, tr};
use crate::entity::style::{FONT_BODY, FONT_SMALL, RADIUS_CONTROL, RADIUS_POPUP, center_y, tones};
use crate::entity::text::markdown::{self, Block as MdBlock, Inline, Node};
use crate::entity::theme::Theme;
use std::time::Instant;

const PAD: f32 = 12.0;
/// Riga del titolo, spazio sotto compreso.
const HEAD_H: f32 = 28.0;
const TITLE_FONT: f32 = 13.0;
/// Spazio fra la scheda e il campo.
const GAP: f32 = 8.0;
const BUTTON_H: f32 = 28.0;
const BUTTON_GAP: f32 = 8.0;
const BUTTON_PAD: f32 = 12.0;
/// Spazio sopra i pulsanti.
const ABOVE_BUTTONS: f32 = 12.0;
/// Avviso che il testo continua.
const MORE_H: f32 = 20.0;
/// Testo che si deve vedere almeno: sotto, la scheda non compare e non accetta risposte.
const MIN_BODY: f32 = 60.0;
const BAR_W: f32 = 8.0;
/// Regola più lunga scritta sul pulsante, in caratteri: oltre è solo nel testo della scheda.
const MAX_LABEL: usize = 40;

/// Ciò che si può premere in una scheda.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Act {
    Allow,
    Always,
    /// Consente questa richiesta e tutte le successive di permesso della conversazione.
    AllowAll,
    /// Rifiuta il permesso, non rispondere, continua a pianificare.
    Deny,
    /// Approva il piano e accetta le modifiche ai file.
    ApproveEdits,
    /// Approva il piano e chiedi ogni volta.
    ApproveAsking,
    /// Opzione della domanda, per posizione.
    Pick(usize),
    /// Conferma la domanda e passa oltre.
    Next,
    Back,
}

/// Come è arrivata la risposta.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum By {
    Key,
    Mouse,
    /// Testo scritto nel campo.
    Words,
}

/// Risposta da dare alla conversazione.
#[derive(Clone, Debug, PartialEq)]
pub struct Decision {
    pub id: String,
    pub reply: Reply,
    pub always: Option<Rule>,
}

/// Esito di un tasto, di un click o di un testo.
#[derive(Clone, Debug, PartialEq)]
pub enum Taken {
    /// La scheda non lo vuole.
    No,
    /// Usato: la scheda aspetta ancora (altra domanda, opzione messa o tolta).
    Kept,
    Decided(Decision),
}

struct Button {
    act: Act,
    label: String,
    /// Tasto, com'è scritto sul pulsante.
    key: &'static str,
    enabled: bool,
    primary: bool,
    /// Rispetto all'inizio dei pulsanti.
    at: Rect,
}

/// Da cosa dipende l'impaginazione, oltre che dalla richiesta.
#[derive(Clone, Debug, PartialEq)]
struct Key {
    width: f32,
    zoom: f32,
    family: String,
    lang: Lang,
    /// Cresce quando cambiano domanda o scelte.
    rev: u32,
}

/// Testo della scheda.
#[derive(Default)]
struct Body {
    /// Blocchi con la loro ordinata.
    blocks: Vec<(f32, Block)>,
    h: f32,
    /// Opzioni della domanda.
    options: Vec<Rect>,
}

#[derive(Default)]
pub struct Cards {
    shown: Option<Pending>,
    /// Eventi della conversazione già guardati.
    changes: Option<u64>,
    guard: Guard,
    answering: Option<Answering>,
    rule: Option<Rule>,
    /// La richiesta mostrata viene da un delegato (#263): «Consenti sempre» vale solo per lui.
    delegated: bool,
    /// L'agente ha una modalità che accetta le modifiche.
    can_accept_edits: bool,
    key: Option<Key>,
    rev: u32,
    body: Body,
    buttons: Vec<Button>,
    buttons_h: f32,
    /// Riquadro della scheda e parte in cui scorre il testo.
    area: Rect,
    view: Rect,
    scroll: f32,
    /// Nel campo c'è del testo: i tasti sono suoi.
    typing: bool,
}

/// Segnaposto del campo finché aspetta una risposta.
pub(super) fn placeholder(p: &Pending) -> &'static str {
    tr(match p {
        Pending::Permission(_) => "Oppure scrivi che cosa fare invece",
        Pending::Question(_) => "Oppure rispondi con parole tue",
        Pending::Plan(_) => "Oppure scrivi che cosa cambiare",
    })
}

fn title(p: &Pending, asker: &str) -> String {
    let asker = p.asker().unwrap_or(asker);
    let text = match p {
        Pending::Permission(r) => match &r.what {
            PermissionKind::Command { .. } => "{} vuole eseguire un comando",
            PermissionKind::Edit { changes, files } if changes.len() + files.len() > 1 => "{} vuole modificare dei file",
            PermissionKind::Edit { .. } => "{} vuole modificare un file",
            PermissionKind::Fetch { .. } => "{} vuole scaricare una pagina",
            PermissionKind::Tool { .. } => "{} vuole usare uno strumento",
            PermissionKind::Other { .. } => "{} chiede un permesso",
        },
        Pending::Question(_) => "{} ha una domanda",
        Pending::Plan(_) => "{} propone un piano",
    };
    fill(text, &[asker])
}

/// Cosa si ricorda con «Consenti sempre», per esteso; per la scheda di un delegato la regola vale
/// solo fino a fine delega (#263).
fn scope_for(rule: &Rule, delegated: bool) -> String {
    let label = visible(&rule.label());
    // Frasi intere: ognuna è una chiave del dizionario.
    let text = match (rule, delegated) {
        (Rule::Command { prefix: true, .. }, false) => "«Consenti sempre» vale in questa conversazione per «{}», anche con altri argomenti, nella cartella {}",
        (Rule::Command { prefix: true, .. }, true) => "«Consenti sempre» vale per questo delegato fino alla fine della delega per «{}», anche con altri argomenti, nella cartella {}",
        (Rule::Command { .. }, false) => "«Consenti sempre» vale in questa conversazione per «{}», scritto esattamente così, nella cartella {}",
        (Rule::Command { .. }, true) => "«Consenti sempre» vale per questo delegato fino alla fine della delega per «{}», scritto esattamente così, nella cartella {}",
        (Rule::Edit { .. }, false) => "«Consenti sempre» vale in questa conversazione per le modifiche a {}",
        (Rule::Edit { .. }, true) => "«Consenti sempre» vale per questo delegato fino alla fine della delega per le modifiche a {}",
        (Rule::Host { .. }, false) => "«Consenti sempre» vale in questa conversazione per tutte le pagine di {}",
        (Rule::Host { .. }, true) => "«Consenti sempre» vale per questo delegato fino alla fine della delega per tutte le pagine di {}",
        (Rule::Tool { .. }, false) => "«Consenti sempre» vale in questa conversazione per lo strumento {}, con qualsiasi parametro",
        (Rule::Tool { .. }, true) => "«Consenti sempre» vale per questo delegato fino alla fine della delega per lo strumento {}, con qualsiasi parametro",
    };
    match rule {
        Rule::Command { cwd, .. } => fill(text, &[&label, &visible(cwd.as_deref().unwrap_or("?"))]),
        _ => fill(text, &[&label]),
    }
}

/// Altezza da dare alla scheda in uno spazio alto `room`: intera se ci sta, a costo di togliere il
/// registro; se è più lunga il suo testo scorre e un quarto resta al registro. 0 se non ci sta neanche
/// il minimo.
pub(super) fn height(room: f32, (full, min): (f32, f32)) -> f32 {
    if full <= 0.0 || min > room {
        0.0
    } else if full <= room {
        full
    } else {
        (room * 0.75).max(min)
    }
}

impl Cards {
    // ---------- disposizione ----------

    /// Prepara la scheda della prima richiesta in attesa per una colonna larga `width`. Restituisce
    /// l'altezza che vorrebbe e quella minima; 0 se non aspetta nessuno.
    pub(super) fn layout(&mut self, r: &Renderer, width: f32, zoom: f32, conv: &Conversation) -> (f32, f32) {
        let Some(first) = conv.pending().first() else {
            if self.shown.is_some() {
                *self = Self::default();
            }
            return (0.0, 0.0);
        };
        if self.changes != Some(conv.changes()) {
            if self.shown.as_ref() != Some(first) {
                self.show(first);
            }
            self.changes = Some(conv.changes());
            let modes = &conv.options().modes;
            let can = modes.is_empty() || modes.contains(&PermissionMode::AcceptEdits);
            if can != self.can_accept_edits {
                self.can_accept_edits = can;
                self.key = None;
            }
        }
        let key = Key { width, zoom, family: r.font_family().to_string(), lang: lang(), rev: self.rev };
        if self.key.as_ref() != Some(&key) {
            self.key = Some(key);
            let inner = (width - 2.0 * PAD).max(1.0);
            self.body = self.build(r, inner, zoom);
            self.place_buttons(r, inner);
        }
        let rest = PAD + HEAD_H + ABOVE_BUTTONS + self.buttons_h + PAD + GAP;
        let min = if self.body.h > MIN_BODY { MIN_BODY + MORE_H } else { self.body.h };
        (rest + self.body.h, rest + min)
    }

    /// Un'altra richiesta, o la stessa con un contenuto diverso: si ricomincia da capo.
    fn show(&mut self, p: &Pending) {
        self.answering = match p {
            Pending::Question(q) => Some(Answering::new(q)),
            _ => None,
        };
        self.rule = match p {
            Pending::Permission(r) => Rule::for_request(r),
            _ => None,
        };
        self.delegated = p.asker().is_some();
        self.shown = Some(p.clone());
        self.renew();
    }

    /// Ciò che si vede è cambiato: vale di nuovo il primo mezzo secondo.
    fn renew(&mut self) {
        self.guard.rearm();
        self.scroll = 0.0;
        self.rev += 1;
    }

    /// La scheda sta in `area` (alta 0 se non c'è posto), con lo spazio sotto compreso.
    /// `typing` = nel campo c'è qualcosa, `covered` = i tasti sono di un menu o di una ricerca.
    pub(super) fn place(&mut self, area: Rect, typing: bool, covered: bool, now: Instant) {
        self.typing = typing || covered;
        self.area = Rect { h: (area.h - GAP).max(0.0), ..area };
        if self.area.h <= 0.0 {
            self.view = Rect::default();
            self.guard.rearm();
            return;
        }
        let a = self.area;
        let top = a.y + PAD + HEAD_H;
        let mut h = (a.y + a.h - PAD - self.buttons_h - ABOVE_BUTTONS - top).max(0.0);
        if self.body.h > h + 0.5 {
            h = (h - MORE_H).max(0.0);
        }
        self.view = Rect::new(a.x + PAD, top, a.w - 2.0 * PAD, h);
        self.scroll = self.scroll.clamp(0.0, self.max_scroll());
        self.guard.seen(typing, covered, now);
    }

    /// Un menu, un elenco o una ricerca prende i tasti.
    pub fn hold(&mut self) {
        self.guard.hold();
    }

    /// Il pane non si vede, o la finestra ha appena ripreso la tastiera: il mezzo secondo riparte
    /// quando la scheda si rivede.
    pub fn rearm(&mut self) {
        self.guard.rearm();
    }

    fn build(&self, r: &Renderer, width: f32, zoom: f32) -> Body {
        // Ciò che si approva si legge per intero: niente diagrammi né sezioni chiuse.
        let open = Open::default();
        let cx = Ctx { r, entries: &[], width, zoom, open: &open, media: None };
        let mut body = Body::default();
        match &self.shown {
            Some(Pending::Permission(p)) => permission(&cx, &mut body, p, self.rule.as_ref(), self.delegated),
            Some(Pending::Plan(p)) => body.add(&cx, |b| plan(b, &p.text)),
            Some(Pending::Question(_)) => {
                if let Some(a) = &self.answering {
                    let mut options = Vec::new();
                    body.add(&cx, |b| options = question(b, a));
                    body.options = options;
                }
            }
            None => {}
        }
        body
    }

    fn place_buttons(&mut self, r: &Renderer, width: f32) {
        let mut buttons: Vec<Button> = Vec::new();
        let mut add = |act: Act, label: String, key: &'static str, enabled: bool| {
            let primary = buttons.is_empty() && act != Act::Deny && act != Act::Back;
            buttons.push(Button { act, label, key, enabled, primary, at: Rect::default() });
        };
        match &self.shown {
            Some(Pending::Permission(_)) => {
                add(Act::Allow, tr("Consenti").into(), "1", true);
                if let Some(rule) = &self.rule {
                    let label = visible(&rule.label());
                    let short = label.chars().count() <= MAX_LABEL;
                    add(Act::Always, if short { fill("Consenti sempre «{}»", &[&label]) } else { tr("Consenti sempre").into() }, "2", true);
                }
                add(Act::AllowAll, tr("Consenti tutto").into(), "3", true);
                add(Act::Deny, tr("Rifiuta").into(), "Esc", true);
            }
            Some(Pending::Plan(_)) => {
                if self.can_accept_edits {
                    add(Act::ApproveEdits, tr("Approva e accetta le modifiche").into(), "1", true);
                    add(Act::ApproveAsking, tr("Approva e chiedi sempre").into(), "2", true);
                } else {
                    add(Act::ApproveAsking, tr("Approva").into(), "1", true);
                }
                add(Act::Deny, tr("Continua a pianificare").into(), "Esc", true);
            }
            Some(Pending::Question(_)) => {
                if let Some(a) = &self.answering {
                    let (at, count) = a.progress();
                    // A scelta singola l'opzione risponde da sé: «Avanti» serve solo se ci si è tornati.
                    if a.question().is_none_or(|q| q.multi) || a.is_answered() {
                        let last = at + 1 >= count;
                        add(Act::Next, tr(if last { "Rispondi" } else { "Prossima domanda" }).into(), "Invio", a.is_answered());
                    }
                    if at > 0 {
                        add(Act::Back, tr("Indietro").into(), "", true);
                    }
                }
                add(Act::Deny, tr("Non rispondere").into(), "Esc", true);
            }
            None => {}
        }
        // Da sinistra, a capo quando non ci stanno.
        let (mut x, mut y) = (0.0, 0.0);
        for b in &mut buttons {
            let key = if b.key.is_empty() { 0.0 } else { r.ui_text_width_as(tr(b.key), FONT_SMALL, false) + BUTTON_PAD };
            let w = (r.ui_text_width_as(&b.label, FONT_BODY, b.primary) + key + 2.0 * BUTTON_PAD).min(width);
            if x > 0.0 && x + w > width {
                (x, y) = (0.0, y + BUTTON_H + BUTTON_GAP);
            }
            b.at = Rect::new(x, y, w, BUTTON_H);
            x += w + BUTTON_GAP;
        }
        self.buttons_h = y + BUTTON_H;
        self.buttons = buttons;
    }

    fn button_rect(&self, b: &Button) -> Rect {
        let a = self.area;
        Rect::new(a.x + PAD + b.at.x, a.y + a.h - PAD - self.buttons_h + b.at.y, b.at.w, b.at.h)
    }

    fn option_rect(&self, r: Rect) -> Rect {
        Rect::new(self.view.x + r.x, self.view.y + r.y - self.scroll, r.w, r.h)
    }

    // ---------- risposte ----------

    pub fn is_visible(&self) -> bool {
        self.area.h > 0.0
    }

    /// Ciò che si vede è ancora la prima richiesta in attesa, e si vede da abbastanza.
    fn accepts(&self, conv: &Conversation, by: By, now: Instant) -> bool {
        let same = self.shown.is_some() && self.shown.as_ref() == conv.pending().first();
        let time = match by {
            By::Key => !self.typing && self.guard.takes_keys(now),
            By::Mouse => self.guard.is_open(now),
            By::Words => self.guard.takes_words(now),
        };
        self.is_visible() && same && time
    }

    /// Che cosa fa la cifra `c`, se c'è qualcosa con quel numero.
    pub fn digit(&self, c: char) -> Option<Act> {
        let n = c.to_digit(10).filter(|n| *n > 0)? as usize;
        if self.answering.is_some() {
            return (n <= self.body.options.len()).then_some(Act::Pick(n - 1));
        }
        self.buttons.iter().find(|b| b.key.parse() == Ok(n)).map(|b| b.act)
    }

    /// Preme `act`. Non succede niente se la scheda non accetta ancora risposte, se intanto la
    /// richiesta è cambiata o se quel pulsante non c'è.
    pub fn press(&mut self, act: Act, by: By, conv: &Conversation, now: Instant) -> Taken {
        let exists = match act {
            Act::Pick(i) => i < self.body.options.len(),
            _ => self.buttons.iter().any(|b| b.act == act && b.enabled),
        };
        if !exists || !self.accepts(conv, by, now) {
            return Taken::No;
        }
        let answers = match act {
            Act::Allow => return self.decide(Reply::Allow, None),
            Act::Always => return self.decide(Reply::Allow, self.rule.clone()),
            Act::AllowAll => return self.decide(Reply::AllowAll, None),
            Act::Deny => return self.decide(Reply::Deny { message: None }, None),
            Act::ApproveEdits => return self.decide(Reply::Approve { mode: PermissionMode::AcceptEdits }, None),
            Act::ApproveAsking => return self.decide(Reply::Approve { mode: PermissionMode::Ask }, None),
            Act::Pick(i) => self.answer(|a| a.pick(i)),
            Act::Next => self.answer(Answering::next),
            Act::Back => self.answer(|a| {
                a.back();
                None
            }),
        };
        self.answered(answers)
    }

    /// Testo scritto nel campo e mandato: risponde alla domanda, altrimenti rifiuta e dice che cosa
    /// fare invece.
    pub fn say(&mut self, words: &str, conv: &Conversation, now: Instant) -> Taken {
        if words.trim().is_empty() || !self.accepts(conv, By::Words, now) {
            return Taken::No;
        }
        if self.answering.as_ref().is_some_and(|a| a.question().is_some()) {
            let answers = self.answer(|a| a.say(words));
            return self.answered(answers);
        }
        self.decide(Reply::Deny { message: Some(words.trim().to_string()) }, None)
    }

    fn decide(&self, reply: Reply, always: Option<Rule>) -> Taken {
        let Some(id) = self.shown.as_ref().map(|p| p.id().to_string()) else { return Taken::No };
        Taken::Decided(Decision { id, reply, always })
    }

    fn answer(&mut self, f: impl FnOnce(&mut Answering) -> Option<Vec<Answer>>) -> Option<Vec<Answer>> {
        let a = self.answering.as_mut()?;
        let before = a.progress();
        let answers = f(a);
        if a.progress() != before {
            // Una domanda nuova al posto di quella di prima, come una scheda nuova.
            self.renew();
        } else {
            self.rev += 1;
        }
        answers
    }

    fn answered(&self, answers: Option<Vec<Answer>>) -> Taken {
        answers.map_or(Taken::Kept, |answers| self.decide(Reply::Answers { answers }, None))
    }

    // ---------- mouse e scorrimento ----------

    /// Pulsante od opzione sotto il punto, con la sua zona.
    pub(super) fn act_at(&self, x: f32, y: f32) -> Option<(Act, Rect)> {
        if !self.is_visible() {
            return None;
        }
        let button = self.buttons.iter().filter(|b| b.enabled).map(|b| (b.act, self.button_rect(b))).find(|(_, r)| r.contains(x, y));
        if button.is_some() || !self.view.contains(x, y) {
            return button;
        }
        self.body.options.iter().map(|r| self.option_rect(*r)).enumerate().find(|(_, r)| r.contains(x, y)).map(|(i, r)| (Act::Pick(i), r))
    }

    /// Spiegazione di un pulsante.
    pub fn tip(&self, act: Act) -> Option<String> {
        match act {
            Act::Always => self.rule.as_ref().map(|r| scope_for(r, self.delegated)),
            Act::AllowAll => Some(
                tr("«Consenti tutto» vale per tutte le richieste di permesso di questa conversazione, finché resta aperta; domande e piani restano da rispondere")
                    .to_string(),
            ),
            _ => None,
        }
    }

    fn max_scroll(&self) -> f32 {
        (self.body.h - self.view.h).max(0.0)
    }

    /// Scorre il testo; `false` se ci sta tutto.
    pub(super) fn scroll_by(&mut self, dy: f32) -> bool {
        let max = self.max_scroll();
        self.scroll = (self.scroll + dy).clamp(0.0, max);
        self.is_visible() && max > 0.0
    }

    /// Una pagina in su o in giù; `false` se ci sta tutto.
    pub fn scroll_page(&mut self, up: bool) -> bool {
        let step = self.view.h * 0.9;
        self.scroll_by(if up { -step } else { step })
    }

    /// Scorre di lato il diff o il codice sotto il punto; `true` se il punto è sulla scheda.
    pub fn scroll_side(&mut self, x: f32, y: f32, dx: f32) -> bool {
        if !self.is_visible() || !self.area.contains(x, y) {
            return false;
        }
        let (bx, by) = (x - self.view.x, y - self.view.y + self.scroll);
        for (top, b) in &mut self.body.blocks {
            if let Some(g) = b.doc.region_at(bx, by - *top).and_then(|i| b.doc.regions.get_mut(i)) {
                g.scroll = (g.scroll + dx).clamp(0.0, g.max_scroll());
            }
        }
        true
    }

    // ---------- disegno ----------

    /// A destra del titolo: quante richieste aspettano e a che domanda si è.
    fn counts(&self, conv: &Conversation) -> String {
        let mut out = Vec::new();
        if let Some((at, n @ 2..)) = self.answering.as_ref().map(Answering::progress) {
            out.push(fill("Domanda {} di {}", &[&(at + 1).to_string(), &n.to_string()]));
        }
        if let n @ 2.. = conv.pending().len() {
            out.push(fill("Richiesta 1 di {}", &[&n.to_string()]));
        }
        out.join(" · ")
    }

    /// `asker` è chi chiede.
    pub(super) fn draw(&self, d: &mut Draw, t: &Theme, conv: &Conversation, asker: &str, hover: Option<Act>) {
        let (Some(p), true) = (&self.shown, self.is_visible()) else { return };
        let (a, v, o) = (self.area, self.view, tones(t));
        d.fill_round(a.x, a.y, a.w, a.h, RADIUS_POPUP, hex(o.raised));
        d.outline_round(a.x + 0.5, a.y + 0.5, a.w - 1.0, a.h - 1.0, RADIUS_POPUP, hex(t.accent), 1.0);

        let counts = self.counts(conv);
        let cw = if counts.is_empty() { 0.0 } else { d.r.ui_text_width_as(&counts, FONT_SMALL, false) };
        d.push_clip(v.x, a.y, v.w, a.h);
        d.text_as(&counts, v.x + v.w - cw, a.y + PAD + 2.0, cw + 2.0, 16.0, hex(crate::entity::style::secondary(t)), FONT_SMALL, false);
        let room = (v.w - cw - BUTTON_GAP).max(0.0);
        let name = queue::shorten(&title(p, asker), room, |s| d.r.ui_text_width_as(s, TITLE_FONT, true));
        d.text_as(&name, v.x, a.y + PAD, room + 2.0, 18.0, hex(t.fg), TITLE_FONT, true);
        d.pop_clip();

        d.push_clip(v.x, v.y, v.w, v.h);
        for (top, b) in &self.body.blocks {
            let y = v.y + top - self.scroll;
            let from = v.y - y;
            let mut paper = b.doc.paper(v.x, y, from, from + v.h);
            paper.under(d, t);
            paper.text(d, t, t);
            paper.bars(d, t, None);
        }
        if let Some(Act::Pick(i)) = hover
            && let Some(r) = self.body.options.get(i).map(|r| self.option_rect(*r))
        {
            d.fill_round(r.x, r.y, r.w, r.h, RADIUS_CONTROL, hex(t.fg).with_alpha(0.06));
        }
        d.pop_clip();
        let max = self.max_scroll();
        let track = Rect::new(v.x + v.w + 2.0, v.y, BAR_W, v.h);
        if let Some(bar) = scrollbar::Bar::new(true, track, v.h, max, self.scroll) {
            Bar::draw(&bar, d, t, None);
        }
        if max > 0.0 && self.scroll < max - 1.0 {
            d.ui_text_as("Il testo continua: scorri per leggerlo tutto", v.x, v.y + v.h + 3.0, v.w, 16.0, hex(t.warn), FONT_SMALL, false);
        }
        for b in &self.buttons {
            self.draw_button(d, t, b, hover == Some(b.act));
        }
    }

    fn draw_button(&self, d: &mut Draw, t: &Theme, b: &Button, hover: bool) {
        let r = self.button_rect(b);
        let o = tones(t);
        draw_button(d, t, r, "", if b.primary { Style::Primary } else { Style::Normal }, b.enabled, hover, false);
        let ink = match b.primary {
            _ if !b.enabled => o.disabled,
            true => o.on_accent,
            false => t.fg,
        };
        // Con del testo nel campo il tasto non vale: non si mostra.
        let key = if self.typing { "" } else { tr(b.key) };
        let kw = if b.key.is_empty() { 0.0 } else { d.r.ui_text_width_as(tr(b.key), FONT_SMALL, false) };
        let room = r.w - 2.0 * BUTTON_PAD - if kw > 0.0 { kw + BUTTON_PAD } else { 0.0 };
        let label = queue::shorten(&b.label, room + 0.5, |s| d.r.ui_text_width_as(s, FONT_BODY, b.primary));
        d.text_as(&label, r.x + BUTTON_PAD, center_y(r.y, r.h, 18.0), room + 4.0, 20.0, hex(ink), FONT_BODY, b.primary);
        d.text_as(key, r.x + r.w - BUTTON_PAD - kw, center_y(r.y, r.h, 16.0), kw + 2.0, 18.0, hex(ink).with_alpha(0.7), FONT_SMALL, false);
    }
}

impl View {
    /// Prima della scheda i tasti sono di qualcun altro: un menu dell'app, la ricerca (`covered`), il
    /// menu `/` e `@`.
    pub fn keys_covered(&self) -> bool {
        self.covered || self.menu.takes_keys()
    }

    /// Nel campo non c'è niente: un tasto da solo può essere per la scheda.
    fn field_is_free(&self) -> bool {
        self.composer.is_empty() && self.composer.editing().is_none()
    }

    /// Tasto per la scheda. Guarda il campo e i menu com'è adesso, non com'erano all'ultimo disegno.
    pub fn card_key(&mut self, act: Act, conv: &Conversation, now: Instant) -> Taken {
        if self.keys_covered() || !self.field_is_free() {
            self.cards.hold();
            return Taken::No;
        }
        self.cards.press(act, By::Key, conv, now)
    }

    /// `Invio` con del testo nel campo: se la scheda lo prende come risposta il testo lascia il
    /// campo. Una risposta non porta immagini: gli allegati restano lì per il prossimo messaggio. Un
    /// comando dell'agente (`/review`) non è una risposta e segue la strada di sempre.
    pub fn card_say(&mut self, conv: &Conversation, now: Instant) -> Taken {
        let words = self.composer.text();
        if self.keys_covered() || self.composer.editing().is_some() || is_command(&words, conv) {
            return Taken::No;
        }
        let taken = self.cards.say(&words, conv, now);
        if taken != Taken::No {
            self.composer.take();
        }
        taken
    }
}

fn is_command(text: &str, conv: &Conversation) -> bool {
    let name = text.trim_start().strip_prefix('/').and_then(|t| t.split_whitespace().next());
    name.is_some_and(|n| conv.slash_commands().iter().any(|c| c.name == n))
}

// ---------- testo delle schede ----------

impl Body {
    fn add(&mut self, cx: &Ctx, f: impl FnOnce(&mut Builder)) {
        let mut b = Builder::new(cx, None);
        f(&mut b);
        let (block, h) = b.finish();
        if h > 0.0 {
            let y = if self.blocks.is_empty() { 0.0 } else { self.h + 8.0 * cx.zoom };
            self.blocks.push((y, block));
            self.h = y + h;
        }
    }

    fn note(&mut self, cx: &Ctx, text: &str, ink: Paint) {
        self.add(cx, |b| b.y += b.para(text, 0.0, b.cx.width, b.z(b.style.body), false, ink));
    }
}

/// Riquadro a passo fisso che va a capo, com'è scritto.
fn code(b: &mut Builder, text: &str) {
    let (w, px, py) = (b.cx.width, b.z(10.0), b.z(8.0));
    let size = b.z(b.style.body);
    let text = visible(text);
    let inner = (w - 2.0 * px).max(1.0);
    let Some((layout, _)) = b.cx.r.text_layout(&text, "", size, false, inner, true, &[]) else { return };
    let h = layout.line_spacing(b.z(18.0));
    b.deco(Deco::Fill { x: 0.0, y: b.y, w, h: h + 2.0 * py, c: Paint::Pane, r: RADIUS_CONTROL });
    b.piece(text, PieceBody::Text(layout), Rect::new(px, b.y + py, inner, h), Paint::Fg, "\n");
    b.y += h + 2.0 * py;
}

fn permission(cx: &Ctx, body: &mut Body, p: &PermissionRequest, rule: Option<&Rule>, delegated: bool) {
    match &p.what {
        PermissionKind::Command { command } => body.add(cx, |b| code(b, command)),
        PermissionKind::Edit { changes, files } => {
            for f in changes {
                change(cx, body, f);
            }
            let others: Vec<&str> = files.iter().map(|f| f.path.as_str()).filter(|p| !changes.iter().any(|c| c.path == *p)).collect();
            if !others.is_empty() {
                body.add(cx, |b| code(b, &others.join("\n")));
                body.note(cx, tr("L'agente non ha detto che cosa cambia in questi file"), Paint::Err);
            }
        }
        PermissionKind::Fetch { url } => body.add(cx, |b| code(b, url)),
        PermissionKind::Tool { name, input } => body.add(cx, |b| code(b, format!("{name}\n{input}").trim_end())),
        PermissionKind::Other { title, detail } => body.add(cx, |b| code(b, format!("{title}\n{detail}").trim())),
    }
    if let Some(reason) = p.reason.as_deref().filter(|r| !r.trim().is_empty()) {
        body.note(cx, &visible(reason.trim()), Paint::Muted);
    }
    match &p.cwd {
        Some(cwd) => body.note(cx, &fill("Cartella: {}", &[&visible(cwd)]), Paint::Muted),
        None => body.note(cx, tr("Cartella non indicata dall'agente"), Paint::Muted),
    }
    if let Some(rule) = rule {
        body.note(cx, &scope_for(rule, delegated), Paint::Muted);
    }
}

/// Modifica proposta, con le differenze per intero.
fn change(cx: &Ctx, body: &mut Body, f: &FileChange) {
    let f = legible(f);
    let name = file_card::title(&f).0;
    body.add(cx, |b| {
        // Il titolo del riquadro si accorcia: un percorso lungo si scrive anche per esteso.
        if cols(&name) as f32 * b.block.doc.code_adv > b.cx.width * 0.5 {
            code(b, &name);
        }
    });
    body.add(cx, |b| file_card::proposal(b, &f));
    if f.diff.hunks.iter().all(|h| h.lines.is_empty()) {
        body.note(cx, tr("Nessuna riga da mostrare"), Paint::Muted);
    } else if file_card::is_cut(&f) {
        body.note(cx, tr("La modifica è troppo lunga: qui non si vede tutta"), Paint::Err);
    }
}

/// La stessa modifica, con i caratteri nascosti scritti per esteso.
fn legible(f: &FileChange) -> FileChange {
    use crate::entity::chat::ChangeKind;
    let mut f = f.clone();
    f.path = visible(&f.path);
    if let ChangeKind::Rename(to) = &mut f.kind {
        *to = visible(to);
    }
    for l in f.diff.hunks.iter_mut().flat_map(|h| &mut h.lines) {
        l.text = visible(&l.text);
    }
    f
}

fn plan(b: &mut Builder, text: &str) {
    let text = visible(text.trim());
    if text.is_empty() {
        b.y += b.para(tr("Il piano è vuoto"), 0.0, b.cx.width, b.z(b.style.body), false, Paint::Err);
        return;
    }
    match whole_markdown(&text) {
        Some(nodes) => b.markdown(&nodes, 0.0, b.cx.width, Paint::Fg),
        None => code(b, &text),
    }
}

/// Il piano in Markdown, con la destinazione dei link scritta accanto. `None` se impaginato non si
/// leggerebbe tutto (commenti e tag HTML, titoli dei link, celle in più, note…): allora si mostra
/// com'è scritto.
fn whole_markdown(text: &str) -> Option<Vec<Node>> {
    let mut nodes = markdown::parse(text);
    spell_links(&mut nodes);
    let mut read = String::new();
    readable(&nodes, &mut read);
    let words = |t: &str| t.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect::<String>();
    (words(&read) == words(text)).then_some(nodes)
}

/// Ciò che si legge dei blocchi, nell'ordine in cui è scritto.
fn readable(nodes: &[Node], out: &mut String) {
    let push = |content: &[Inline], out: &mut String| content.iter().for_each(|i| out.push_str(&i.text));
    for n in nodes {
        match &n.block {
            MdBlock::Heading { content, .. } | MdBlock::Paragraph(content) => push(content, out),
            MdBlock::List { start, items } => {
                for (i, item) in items.iter().enumerate() {
                    if let Some(first) = start {
                        out.push_str(&(u64::from(*first) + i as u64).to_string());
                    }
                    if item.task == Some(true) {
                        out.push('x');
                    }
                    readable(&item.body, out);
                }
            }
            // Il linguaggio non si vede, ma se è una parola sola non dice niente.
            MdBlock::Code { lang, text } => {
                if lang.len() <= 16 && !lang.contains(char::is_whitespace) {
                    out.push_str(lang);
                }
                out.push_str(text);
            }
            MdBlock::Quote(body) => readable(body, out),
            MdBlock::Table(t) => t.head.iter().chain(t.rows.iter().flatten()).for_each(|c| push(c, out)),
            // Immagini, note e parti richiudibili mancano apposta: il confronto fallisce.
            MdBlock::Alert { .. } | MdBlock::Details { .. } | MdBlock::Footnotes(_) | MdBlock::Images { .. } | MdBlock::Rule => {}
        }
    }
}

/// Scrive accanto a ogni link dove porta, se il testo non lo dice già.
fn spell_links(nodes: &mut [Node]) {
    fn inline(content: &mut Vec<Inline>) {
        // Testo del link fin qui: può essere in più tratti (`[**a** b](c)`).
        let mut label = String::new();
        let mut parts = std::mem::take(content).into_iter().peekable();
        while let Some(mut part) = parts.next() {
            // Un'entità può valere un carattere che non si vede.
            part.text = visible(&part.text);
            label.push_str(&part.text);
            let ends = parts.peek().is_none_or(|n| n.link != part.link);
            let to = part.link.clone().filter(|l| ends && *l != label);
            if ends {
                label.clear();
            }
            content.push(part);
            content.extend(to.map(|l| Inline { text: format!(" ({l})"), ..Inline::default() }));
        }
    }
    for n in nodes {
        match &mut n.block {
            MdBlock::Heading { content, .. } | MdBlock::Paragraph(content) => inline(content),
            MdBlock::List { items, .. } => items.iter_mut().for_each(|i| spell_links(&mut i.body)),
            MdBlock::Quote(body) | MdBlock::Alert { body, .. } => spell_links(body),
            MdBlock::Table(t) => t.head.iter_mut().chain(t.rows.iter_mut().flatten()).for_each(inline),
            MdBlock::Details { summary, body, .. } => {
                inline(summary);
                spell_links(body);
            }
            MdBlock::Footnotes(notes) => notes.iter_mut().for_each(|f| spell_links(&mut f.body)),
            MdBlock::Code { .. } | MdBlock::Rule | MdBlock::Images { .. } => {}
        }
    }
}

/// Domanda e opzioni; restituisce le zone delle opzioni.
fn question(b: &mut Builder, a: &Answering) -> Vec<Rect> {
    let Some(q) = a.question() else { return Vec::new() };
    let (w, body) = (b.cx.width, b.z(b.style.body));
    let header = visible(q.header.trim());
    if !header.is_empty() {
        b.y += b.para(&header, 0.0, w, b.z(FONT_SMALL), false, Paint::Muted) + b.z(2.0);
    }
    b.y += b.para(&visible(q.text.trim()), 0.0, w, body, true, Paint::Fg);
    if q.multi {
        b.y += b.para(tr("Si possono scegliere più risposte"), 0.0, w, b.z(FONT_SMALL), false, Paint::Muted);
    }
    b.y += b.z(8.0);
    let (pad, side) = (b.z(6.0), b.z(14.0));
    let mut zones = Vec::new();
    for (i, o) in q.options.iter().enumerate() {
        let top = b.y;
        let picked = a.is_picked(i);
        let frame = b.block.doc.decos.len();
        b.deco(Deco::Fill { x: 0.0, y: top, w, h: 0.0, c: Paint::Pane, r: RADIUS_CONTROL });
        b.deco(Deco::Outline { x: 0.5, y: top + 0.5, w: w - 1.0, h: 0.0, c: if picked { Paint::Accent } else { Paint::Border }, r: RADIUS_CONTROL });
        b.y += pad;
        let mut x = b.z(10.0);
        // Dalla decima in poi si sceglie solo con il mouse.
        if i < 9 {
            b.para(&(i + 1).to_string(), x, side, body, false, Paint::Muted);
        }
        x += b.z(18.0);
        if q.multi {
            b.deco(Deco::Check { x, y: b.y + b.z(3.0), s: side, done: picked });
            x += side + b.z(8.0);
        }
        let room = w - x - b.z(10.0);
        b.y += b.para(&visible(o.label.trim()), x, room, body, picked, Paint::Fg);
        let description = visible(o.description.trim());
        if !description.is_empty() {
            b.y += b.para(&description, x, room, b.z(FONT_BODY), false, Paint::Muted);
        }
        b.y += pad;
        let h = b.y - top;
        for (deco, _) in &mut b.block.doc.decos[frame..frame + 2] {
            match deco {
                Deco::Fill { h: dh, .. } => *dh = h,
                Deco::Outline { h: dh, .. } => *dh = h - 1.0,
                _ => {}
            }
        }
        zones.push(Rect::new(0.0, top, w, h));
        b.y += b.z(6.0);
    }
    if let Some(words) = a.words() {
        b.y += b.para(&fill("Hai scritto: {}", &[words]), 0.0, w, body, false, Paint::Fg);
    }
    zones
}

#[cfg(test)]
#[path = "cards_tests.rs"]
mod tests;
