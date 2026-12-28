//! Un blocco del registro: testo impaginato ([`Doc`]) e punti che si possono cliccare o
//! raggiungere con la tastiera ([`Hot`]).
//!
//! [`build`] sceglie come mostrare una riga ([`Item`]): i messaggi sono qui, i passi in
//! `steps.rs`, le modifiche ai file in `file_card.rs`. Le coordinate partono dall'angolo in alto a
//! sinistra del blocco. Tutto il testo leggibile sta in `Doc::pieces`: ricerca, selezione e copia
//! lavorano su quello.

use super::{file_card, reports_row, steps, subagent_card};
use crate::boundary::platform::gfx::Renderer;
use crate::boundary::system::md_assets::Request;
use crate::boundary::ui::rich::{Body, Deco, Doc, Paint, Piece, Place, Style, UI_FONT, details_open};
use crate::entity::chat::items::Item;
use crate::entity::chat::{Answer, Attachment, ChatError, Entry, EntryKind, ErrorKind, Reply, StepKind, TurnEnd, UserMessage};
use crate::entity::geom::Rect;
use crate::entity::i18n::{fill, tr, tr_str};
use crate::entity::style::{RADIUS_CONTROL, RADIUS_POPUP};
use crate::entity::text::buffer::char_cols;
use crate::entity::text::markdown::{self, Block as MdBlock, Inline, Node};
use crate::entity::text::syntax::Tok;
use std::collections::{HashMap, HashSet};
use std::path::Path;

/// Riquadro del messaggio dell'utente.
const BOX_X: f32 = 12.0;
const BOX_Y: f32 = 8.0;
/// Corpo del testo piccolo sopra o sotto un messaggio.
const SMALL: f32 = 11.0;

/// Qualcosa che si apre e si chiude nella riga che comincia dal blocco indicato per primo.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Fold {
    /// La riga.
    Row(usize),
    /// Un passo dentro una riga di passi: numero del suo blocco nella conversazione.
    Step(usize, usize),
    /// Una sezione `<details>` del testo, contando dall'alto.
    Section(usize, usize),
}

impl Fold {
    /// La riga in cui sta.
    pub fn row(self) -> usize {
        match self {
            Fold::Row(first) | Fold::Step(first, _) | Fold::Section(first, _) => first,
        }
    }
}

/// Cosa è aperto: le scelte dell'utente, e le righe che la ricerca apre per intero.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Open {
    chosen: HashMap<Fold, bool>,
    whole: HashSet<usize>,
}

impl Open {
    /// `default` è com'è se l'utente non ha detto niente.
    pub fn is(&self, fold: Fold, default: bool) -> bool {
        self.whole.contains(&fold.row()) || self.chosen.get(&fold).copied().unwrap_or(default)
    }

    pub fn set(&mut self, fold: Fold, open: bool) {
        self.chosen.insert(fold, open);
    }

    /// Le stesse scelte con le righe `whole` aperte per intero.
    pub fn with_whole(&self, whole: HashSet<usize>) -> Self {
        Self { chosen: self.chosen.clone(), whole }
    }
}

/// Dove si cercano le immagini e di che colore sono i diagrammi.
#[derive(Clone, Copy, Debug)]
pub struct Media<'a> {
    /// Cartella di lavoro dell'agente.
    pub base: &'a Path,
    pub dark: bool,
}

/// Quali sezioni `<details>` di `nodes` sono aperte; `from` = quante ce ne sono prima nella riga.
pub(super) fn sections(nodes: &[Node], first: usize, from: usize, open: &Open) -> Vec<bool> {
    let mut all = Vec::new();
    details_open(nodes, &mut all);
    all.iter().enumerate().map(|(i, default)| open.is(Fold::Section(first, from + i), *default)).collect()
}

/// Riga del sorgente da cui non si disegnano diagrammi: l'ultimo blocco di un testo che arriva.
pub(super) fn hold(nodes: &[Node], growing: bool) -> usize {
    nodes.last().filter(|_| growing).map_or(usize::MAX, |n| n.line)
}

/// Cosa succede premendo un punto del registro.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    /// Apre (`true`) o chiude una riga, un passo o una sezione.
    Toggle(Fold, bool),
    /// Guarda un'immagine o un diagramma nel visore; il nome è quello della scheda.
    Picture(Request, String),
    /// Apre un file nell'editor, alla riga indicata (da 1).
    File { path: String, line: Option<u32> },
    /// Vista diff di un file.
    Diff(String),
    Link(String),
    /// Conversazione nuova al posto di una che l'agente non può più riprendere.
    NewChat,
    /// «Vai in fondo».
    End,
    /// Pulsante «Copia»: il testo da mettere negli appunti.
    Copy(String),
    /// «Apri» la conversazione del delegato in un pane accanto (#262).
    DelegateOpen(String),
    /// «Ferma» la delega in corso (#262).
    DelegateStop(String),
    /// Segue in un pane accanto il subagente avviato dal passo con questo id.
    SubagentOpen(String),
}

/// Come si mostra un punto sotto il mouse.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Look {
    /// Fondo della riga.
    Fill,
    /// Testo sottolineato.
    Underline,
    /// Link: già sottolineato, cambia solo il cursore.
    Link,
}

pub struct Hot {
    /// Rettangoli del punto (un link può andare a capo), senza lo scorrimento di `region`.
    pub rects: Vec<Rect>,
    /// Riquadro a scorrimento orizzontale che lo contiene.
    pub region: Option<usize>,
    pub action: Action,
    pub look: Look,
}

#[derive(Default)]
pub struct Block {
    pub doc: Doc,
    /// In ordine di lettura; se si sovrappongono vince l'ultimo.
    pub hots: Vec<Hot>,
    /// La riga mostra il suo dettaglio.
    pub open: bool,
    /// Riquadri con il pulsante «Copia» (risposte e blocchi di codice).
    pub copies: Vec<super::copy::CopyBox>,
}

impl Block {
    /// Punto sotto (`x`, `y`).
    pub fn hot_at(&self, x: f32, y: f32) -> Option<usize> {
        self.hots.iter().rposition(|h| self.hot_rects(h).any(|r| r.contains(x, y)) && h.region.and_then(|g| self.doc.regions.get(g)).is_none_or(|g| x >= g.x && x < g.x + g.w))
    }

    /// Rettangoli di un punto dove si vedono adesso.
    pub fn hot_rects<'a>(&'a self, h: &'a Hot) -> impl Iterator<Item = Rect> + 'a {
        let dx = self.doc.rscroll(h.region);
        h.rects.iter().map(move |r| Rect { x: r.x - dx, ..*r })
    }

    /// Dove sta il cursore della scrittura in corso: subito dopo l'ultimo carattere.
    pub fn caret(&self) -> Option<Rect> {
        let p = self.doc.pieces.iter().rfind(|p| !p.text.is_empty())?;
        let len = crate::entity::text::md_view::utf16_len(&p.text);
        let &(x, y, w, h) = self.doc.piece_rects(p, len - 1, len).last()?;
        Some(Rect::new(x + w, y, 7.0, h))
    }
}

/// Ciò che serve per impaginare.
pub struct Ctx<'a> {
    pub r: &'a Renderer,
    pub entries: &'a [Entry],
    /// Larghezza della colonna.
    pub width: f32,
    /// Grandezza del testo rispetto a quella predefinita.
    pub zoom: f32,
    /// Righe, passi e sezioni aperti o chiusi; gli altri seguono la regola del loro genere.
    pub open: &'a Open,
    /// `None` = solo testo, tutto in vista e senza niente da premere (ciò che l'utente approva).
    pub media: Option<Media<'a>>,
}

impl Ctx<'_> {
    pub fn is_open(&self, first: usize, default: bool) -> bool {
        self.open.is(Fold::Row(first), default)
    }
}

/// Costruzione di un blocco dall'alto in basso.
pub struct Builder<'a> {
    pub cx: &'a Ctx<'a>,
    pub block: Block,
    /// Fin dove si è arrivati.
    pub y: f32,
    /// Scorrimento orizzontale dei riquadri nel blocco di prima.
    scroll: Vec<f32>,
    pub style: Style,
    /// Riga che si sta costruendo e sezioni `<details>` incontrate finora.
    first: usize,
    sections: usize,
    /// Il testo sta ancora arrivando.
    growing: bool,
}

impl<'a> Builder<'a> {
    pub(super) fn new(cx: &'a Ctx<'a>, old: Option<&Block>) -> Self {
        let style = cx.media.map_or_else(Style::message, |m| Style::drawn(m.dark));
        let scroll = old.map_or(Vec::new(), |b| b.doc.regions.iter().map(|g| g.scroll).collect());
        let block = Block { doc: Doc::new(cx.r, style.code_pt * cx.zoom), ..Block::default() };
        Self { cx, block, y: 0.0, scroll, style, first: 0, sections: 0, growing: false }
    }

    pub(super) fn finish(mut self) -> (Block, f32) {
        self.block.doc.height = self.y;
        (self.block, self.y)
    }

    pub fn z(&self, v: f32) -> f32 {
        v * self.cx.zoom
    }

    pub fn deco(&mut self, d: Deco) {
        self.block.doc.decos.push((d, None));
    }

    /// Scorrimento che il riquadro `i` aveva prima.
    pub fn old_scroll(&self, i: usize) -> f32 {
        self.scroll.get(i).copied().unwrap_or(0.0)
    }

    pub fn hot(&mut self, r: Rect, action: Action, look: Look) {
        self.block.hots.push(Hot { rects: vec![r], region: None, action, look });
    }

    /// Paragrafo semplice nel font dell'interfaccia, a capo dentro `w`; restituisce l'altezza.
    pub fn para(&mut self, text: &str, x: f32, w: f32, size: f32, bold: bool, ink: Paint) -> f32 {
        let line = size * self.style.line;
        let Some((layout, _)) = self.cx.r.text_layout(text, UI_FONT, size, bold, w.max(1.0), true, &[]) else { return line };
        let h = layout.line_spacing(line);
        self.piece(text.to_string(), Body::Text(layout), Rect::new(x, self.y, w, h), ink, "\n");
        h
    }

    /// Testo su una riga alta `h` da `y`, accorciato con «…» se supera `max_w`. Con `right` finisce
    /// in `x` invece di cominciarci. Restituisce la larghezza.
    #[allow(clippy::too_many_arguments)]
    pub fn label(&mut self, text: &str, x: f32, y: f32, h: f32, max_w: f32, right: bool, ink: Paint, join: &'static str) -> f32 {
        self.label_as(text, x, y, h, max_w, right, false, ink, join)
    }

    /// Come [`Self::label`], in grassetto.
    #[allow(clippy::too_many_arguments)]
    pub fn strong(&mut self, text: &str, x: f32, y: f32, h: f32, max_w: f32, right: bool, ink: Paint, join: &'static str) -> f32 {
        self.label_as(text, x, y, h, max_w, right, true, ink, join)
    }

    #[allow(clippy::too_many_arguments)]
    fn label_as(&mut self, text: &str, x: f32, y: f32, h: f32, max_w: f32, right: bool, bold: bool, ink: Paint, join: &'static str) -> f32 {
        let size = self.z(self.style.body);
        let Some((text, layout, w)) = fit_as(self.cx.r, text, size, bold, max_w) else { return 0.0 };
        let line = size * self.style.line;
        let lh = layout.line_spacing(line);
        let x = if right { x - w } else { x };
        self.piece(text, Body::Text(layout), Rect::new(x, y + (h - lh) / 2.0, w, lh), ink, join);
        w
    }

    /// Testo a passo fisso su una riga, accorciato a `max_w`. Restituisce la larghezza.
    pub fn mono(&mut self, text: &str, x: f32, y: f32, h: f32, max_w: f32, ink: Paint, join: &'static str) -> f32 {
        let adv = self.block.doc.code_adv;
        let text = cut_cols(text, (max_w / adv).max(0.0) as usize);
        let w = cols(&text) as f32 * adv;
        if !text.is_empty() {
            self.piece(text.clone(), Body::Mono(vec![(text, Tok::Text)]), Rect::new(x, y, w, h), ink, join);
        }
        w
    }

    pub fn piece(&mut self, text: String, body: Body, at: Rect, ink: Paint, join: &'static str) {
        self.block.doc.pieces.push(Piece { text, body, x: at.x, y: at.y, w: at.w, h: at.h, ink, join, region: None, code: Vec::new(), links: Vec::new(), toggle: None });
    }

    /// Costruisce con `f` un testo che forse sta ancora arrivando.
    pub(super) fn growing(&mut self, growing: bool, f: impl FnOnce(&mut Self)) {
        let before = std::mem::replace(&mut self.growing, growing);
        f(self);
        self.growing = before;
    }

    /// Markdown a partire da `self.y`, che avanza.
    pub fn markdown(&mut self, nodes: &[Node], x: f32, w: f32, ink: Paint) {
        let (from, mark) = (self.sections, self.block.doc.pieces.len());
        let open = if self.cx.media.is_some() { sections(nodes, self.first, from, self.cx.open) } else { Vec::new() };
        let base = self.cx.media.map_or(Path::new(""), |m| m.base);
        let hold = hold(nodes, self.growing);
        let at = Place { x, y: self.y, w: w.max(1.0), zoom: self.cx.zoom, ink, base, open: &open, scroll: &self.scroll, hold };
        self.y = self.block.doc.markdown(self.cx.r, nodes, &self.style, at);
        self.sections += open.len();
        // Il titolo di una sezione la apre e la chiude, freccia compresa.
        let arrow = self.z(18.0);
        let titles: Vec<(Rect, usize)> =
            self.block.doc.pieces[mark..].iter().filter_map(|p| p.toggle.map(|i| (Rect::new(p.x - arrow, p.y, p.w + arrow, p.h), i))).collect();
        for (r, i) in titles {
            self.hot(r, Action::Toggle(Fold::Section(self.first, from + i), !open[i]), Look::Fill);
        }
    }

    /// Riquadro con testo a passo fisso che va a capo (uscita di un comando, parametri); `self.y`
    /// avanza.
    pub fn output(&mut self, text: &str, x: f32, w: f32, ink: Paint) {
        let (px, py) = (self.z(10.0), self.z(6.0));
        let size = self.style.code_pt * self.cx.zoom * 96.0 / 72.0;
        let inner = (w - 2.0 * px).max(1.0);
        let Some((layout, _)) = self.cx.r.text_layout(text, "", size, false, inner, true, &[]) else { return };
        let h = layout.line_spacing(self.z(17.0));
        self.deco(Deco::Fill { x, y: self.y, w, h: h + 2.0 * py, c: Paint::Hover, r: RADIUS_CONTROL });
        self.piece(text.to_string(), Body::Text(layout), Rect::new(x + px, self.y + py, inner, h), ink, "\n");
        self.y += h + 2.0 * py;
    }

    /// Link e immagini diventano punti da premere come gli altri.
    fn links(&mut self) {
        let doc = &self.block.doc;
        let mut found = Vec::new();
        for p in doc.pics().filter(|p| p.img.is_some()) {
            let action = match &p.link {
                Some(link) => Action::Link(link.clone()),
                None => Action::Picture(p.req.clone(), p.alt.clone()),
            };
            found.push(Hot { rects: vec![Rect::new(p.x, p.y, p.w, p.h)], region: None, action, look: Look::Link });
        }
        for p in &doc.pieces {
            for (s, n, link) in &p.links {
                let dx = doc.rscroll(p.region);
                let rects: Vec<Rect> = doc.piece_rects(p, *s, s + n).into_iter().map(|(x, y, w, h)| Rect::new(x + dx, y, w, h)).collect();
                if !rects.is_empty() {
                    found.push(Hot { rects, region: p.region, action: Action::Link(link.clone()), look: Look::Link });
                }
            }
        }
        self.block.hots.extend(found);
    }
}

/// Impagina la riga `item`; `old` è il blocco che mostrava prima.
pub fn build(cx: &Ctx, item: &Item, old: Option<Block>) -> (Block, f32) {
    let mut b = Builder::new(cx, old.as_ref());
    let entries = &cx.entries[item.first..item.end];
    b.first = item.first;
    b.growing = matches!(entries[0].kind, EntryKind::Text { done: false, .. });
    match &entries[0].kind {
        EntryKind::User(m) if m.reports > 0 => reports_row::row(&mut b, item.first, m),
        EntryKind::User(m) => user(&mut b, m),
        EntryKind::Text { text, .. } => b.markdown(&markdown::parse(text.trim()), 0.0, cx.width, Paint::Fg),
        EntryKind::Thinking { text, ended, .. } => {
            let ms = ended.unwrap_or(entries[0].at).saturating_sub(entries[0].at);
            steps::thinking(&mut b, item.first, text, ms);
        }
        EntryKind::Step(s) if s.step.kind == StepKind::Task => subagent_card::card(&mut b, item.first),
        EntryKind::Step(_) => steps::group(&mut b, item.first, entries),
        EntryKind::File(f) => file_card::card(&mut b, item.first, f),
        EntryKind::Plan { request, reply } => plan(&mut b, &request.text, reply.as_ref()),
        EntryKind::Question { request, reply } => {
            let answers = match reply {
                Some(Reply::Answers { answers }) => answers.as_slice(),
                _ => &[],
            };
            for (i, q) in request.questions.iter().enumerate() {
                if i > 0 {
                    b.y += b.z(8.0);
                }
                question(&mut b, &q.text, answers.get(i));
            }
            if let Some(Reply::Deny { message }) = reply {
                denied(&mut b, tr("Senza risposta"), message.as_deref());
            }
        }
        EntryKind::Error(e) => error(&mut b, e),
        EntryKind::Stopped(end) => {
            let text = tr(if *end == TurnEnd::Interrupted { "Interrotto" } else { "Non completato" });
            b.y += b.para(text, 0.0, cx.width, b.z(b.style.body), false, Paint::Muted);
        }
        EntryKind::Delegate(card) => super::delegate_card::card(&mut b, item.first, card),
    }
    b.links();
    let (mut block, h) = b.finish();
    block.copies = super::copy::boxes(&block.doc, &entries[0].kind, cx.width, h);
    (block, h)
}

/// Altezza presunta di una riga mai impaginata.
pub fn guess(entries: &[Entry], item: &Item, width: f32, zoom: f32) -> f32 {
    let lines = |t: &str| {
        let per_line = (width / (6.3 * zoom)).max(8.0);
        t.lines().map(|l| (l.len() as f32 / per_line).ceil().max(1.0)).sum::<f32>()
    };
    let h = match &entries[item.first].kind {
        EntryKind::User(m) if m.reports > 0 => reports_row::HEAD_H,
        EntryKind::User(m) => lines(&m.text) * 20.0 + 2.0 * BOX_Y,
        EntryKind::Text { text, .. } => lines(text) * 20.0,
        EntryKind::Plan { request, .. } => lines(&request.text) * 20.0 + 40.0,
        EntryKind::File(f) => file_card::guess(f),
        EntryKind::Question { request, .. } => request.questions.len() as f32 * 48.0,
        EntryKind::Step(_) | EntryKind::Thinking { .. } => steps::ROW_H,
        EntryKind::Error(_) | EntryKind::Stopped(_) => 20.0,
        EntryKind::Delegate(card) => super::delegate_card::guess(card),
    };
    h * zoom
}

fn user(b: &mut Builder, m: &UserMessage) {
    let (x, w, body, small) = (b.z(BOX_X), b.cx.width, b.z(b.style.body), b.z(SMALL));
    let inner = w - 2.0 * x;
    b.y = b.z(BOX_Y);
    // Il fondo va sotto al testo: la sua altezza si sa alla fine.
    let at = b.block.doc.decos.len();
    b.deco(Deco::Fill { x: 0.0, y: 0.0, w, h: 0.0, c: Paint::Hover, r: RADIUS_POPUP });
    if let Some(from) = &m.from {
        b.y += b.para(&fill("Compito da {}", &[from]), x, inner, small, false, Paint::Muted);
    }
    let text = m.text.trim_end();
    if !text.is_empty() {
        b.y += b.para(text, x, inner, body, false, Paint::Fg);
    }
    if !m.attachments.is_empty() {
        b.y += b.para(&attachments(&m.attachments), x, inner, small, false, Paint::Muted);
    }
    b.y += b.z(BOX_Y);
    if let Some((Deco::Fill { h, .. }, _)) = b.block.doc.decos.get_mut(at) {
        *h = b.y;
    }
}

fn plan(b: &mut Builder, text: &str, reply: Option<&Reply>) {
    let (pad, w, body) = (b.z(12.0), b.cx.width, b.z(b.style.body));
    let at = b.block.doc.decos.len();
    b.deco(Deco::Outline { x: 0.5, y: 0.5, w: w - 1.0, h: 0.0, c: Paint::Border, r: RADIUS_POPUP });
    b.y = pad;
    b.y += b.para(tr("Piano"), pad, w - 2.0 * pad, body, true, Paint::Muted) + b.z(4.0);
    b.markdown(&markdown::parse(text.trim()), pad, w - 2.0 * pad, Paint::Fg);
    b.y += pad;
    if let Some((Deco::Outline { h, .. }, _)) = b.block.doc.decos.get_mut(at) {
        *h = b.y - 1.0;
    }
    match reply {
        Some(Reply::Approve { .. }) => {
            b.y += b.z(6.0);
            b.y += b.para(tr("Piano approvato"), 0.0, w, body, false, Paint::Ok);
        }
        Some(Reply::Deny { message }) => {
            b.y += b.z(6.0);
            denied(b, tr("Piano da rivedere"), message.as_deref());
        }
        _ => {}
    }
}

fn question(b: &mut Builder, text: &str, answer: Option<&Answer>) {
    let (w, body) = (b.cx.width, b.z(b.style.body));
    b.y += b.para(text.trim(), 0.0, w, body, true, Paint::Fg);
    if let Some(a) = answer {
        let said: Vec<&str> = a.choices.iter().map(String::as_str).chain(a.text.as_deref()).filter(|t| !t.trim().is_empty()).collect();
        // Le parole dell'utente non sono Markdown: si mostrano come le ha scritte.
        let nodes = [Node { line: 0, block: MdBlock::Quote(vec![Node { line: 0, block: MdBlock::Paragraph(vec![Inline { text: said.join(", "), ..Inline::default() }]) }]) }];
        b.y += b.z(4.0);
        b.markdown(&nodes, 0.0, w, Paint::Fg);
    }
}

fn denied(b: &mut Builder, what: &str, message: Option<&str>) {
    let text = message.map(str::trim).filter(|m| !m.is_empty()).map_or(what.to_string(), |m| format!("{what}: {m}"));
    b.y += b.para(&text, 0.0, b.cx.width, b.z(b.style.body), false, Paint::Muted);
}

fn error(b: &mut Builder, e: &ChatError) {
    let w = b.cx.width;
    b.y += b.para(tr_str(&e.message), 0.0, w, b.z(b.style.body), false, Paint::Err);
    if let Some(d) = e.detail.as_deref().map(str::trim).filter(|d| !d.is_empty()) {
        b.y += b.z(6.0);
        steps::terminal(b, d, 0.0, w, Paint::Muted);
    }
    if e.kind == ErrorKind::SessionLost {
        b.y += b.z(6.0);
        let h = b.z(20.0);
        let lw = b.label(tr("Continua in una chat nuova"), 0.0, b.y, h, w, false, Paint::Accent, "\n");
        b.hot(Rect::new(0.0, b.y, lw, h), Action::NewChat, Look::Underline);
        b.y += h;
    }
}

// ---------- testo su una riga ----------

/// Allegati di un messaggio per nome. Di una conversazione riaperta il file può non esserci più;
/// quelli letti dalla cronologia dell'agente hanno solo un nome.
fn attachments(list: &[Attachment]) -> String {
    let name = |a: &Attachment| {
        let path = Path::new(&a.path);
        let name = file_name(&a.path);
        if path.is_absolute() && !path.exists() { fill("{} (non c'è più)", &[name]) } else { name.to_string() }
    };
    fill("Allegati: {}", &[&list.iter().map(name).collect::<Vec<_>>().join(", ")])
}

pub fn file_name(path: &str) -> &str {
    path.trim_end_matches(['/', '\\']).rsplit(['/', '\\']).next().unwrap_or(path)
}

pub fn cols(text: &str) -> usize {
    text.chars().map(char_cols).sum()
}

/// `text` in al massimo `max` colonne, con «…» se ne manca una parte.
pub fn cut_cols(text: &str, max: usize) -> String {
    if cols(text) <= max {
        return text.to_string();
    }
    let mut left = max.saturating_sub(1);
    let mut out = String::new();
    for c in text.chars() {
        let w = char_cols(c);
        if w > left {
            break;
        }
        left -= w;
        out.push(c);
    }
    if max > 0 {
        out.push('…');
    }
    out
}

/// Testo dell'interfaccia su una riga, accorciato finché sta in `max_w`: testo, layout e larghezza.
#[cfg(test)]
fn fit(r: &Renderer, text: &str, size: f32, max_w: f32) -> Option<(String, crate::boundary::platform::gfx::TextLayout, f32)> {
    fit_as(r, text, size, false, max_w)
}

fn fit_as(
    r: &Renderer,
    text: &str,
    size: f32,
    bold: bool,
    max_w: f32,
) -> Option<(String, crate::boundary::platform::gfx::TextLayout, f32)> {
    let mut text = text.to_string();
    loop {
        if text.is_empty() || max_w <= 0.0 {
            return None;
        }
        let (layout, _) = r.text_layout(&text, UI_FONT, size, bold, 100_000.0, false, &[])?;
        let (_, w) = layout.widths();
        if w <= max_w {
            return Some((text, layout, w));
        }
        let have = text.trim_end_matches('…').chars().count();
        let keep = ((have as f32 * max_w / w) as usize).min(have.saturating_sub(1));
        text = text.chars().take(keep).collect::<String>().trim_end().to_string();
        if !text.is_empty() {
            text.push('…');
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_and_cuts() {
        assert_eq!(["src/cart.ts", "a\\b\\c.rs", "solo", "dir/"].map(file_name), ["cart.ts", "c.rs", "solo", "dir"]);
        assert_eq!(cut_cols("npm test", 8), "npm test");
        assert_eq!(cut_cols("npm test", 5), "npm …");
        assert_eq!(cut_cols("界界界", 5), "界界…", "caratteri larghi due colonne");
        assert_eq!((cut_cols("abc", 1), cut_cols("abc", 0)), ("…".into(), String::new()));
    }

    #[test]
    fn long_labels_end_with_an_ellipsis() {
        let r = Renderer::new(96.0, "Consolas", 11.0).unwrap();
        let (text, _, w) = fit(&r, "Un riassunto piuttosto lungo", 13.0, 80.0).unwrap();
        assert!(text.ends_with('…') && text.starts_with("Un ") && w <= 80.0, "{text} {w}");
        assert!(fit(&r, "x", 13.0, 0.0).is_none());
        assert!(fit(&r, "lungo", 13.0, 2.0).is_none(), "non ci sta neanche una lettera");
    }
}
