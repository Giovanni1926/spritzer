//! Campo per scrivere all'agente: testo a più righe con cursore, selezione e annulla/ripeti, più la
//! riga degli strumenti con il pulsante che manda o interrompe.
//!
//! Il testo sta in un [`Buffer`], lo stesso dell'editor. Qui è in un font proporzionale e va a capo
//! con DirectWrite, quindi righe di schermo, frecce su e giù e click si misurano sul layout.
//! I tasti li smista `src/control/app/chat_input_glue.rs`, il mouse arriva da [`super::input`].
//!
//! Punti di innesto:
//! - menu `/` e `@` (#248): [`Composer::before_cursor`] dice che cosa si sta scrivendo,
//!   [`Composer::replace_before`] mette la voce scelta, [`Composer::caret`] è dove aprire il menu;
//! - graffetta (#248), tendine (#249) e SmallMonk (#270): la riga degli strumenti a sinistra di
//!   [`button_rect`]; ciò che si aggiunge lì è una voce in più di [`super::input::Part`];
//! - segni sul testo per SmallMonk (#270): [`Composer::set_marks`] e [`Composer::clear_marks`],
//!   con [`TextMark`] in unità UTF-16; seguono le modifiche e vanno a capo col testo;
//! - sostituzione dell'intero testo in un solo passo di annulla: [`Composer::set_text`].

use super::UI_FONT;
use super::attach::{Attached, STRIP_H, attach_rect};
use crate::boundary::platform::gfx::{Draw, Renderer, TextLayout, TextRun, hex, range_rects};
use crate::boundary::ui::blink;
use crate::boundary::ui::scrollbar::{self, Bar};
use crate::control::app::copy_provenance::{self as provenance, Origin};
use crate::entity::chat::monk::{MarkStyle, TextMark, remap_marks};
use crate::entity::chat::pasted::Pasted;
use crate::entity::chat::{Conversation, Engine};
use crate::entity::geom::Rect;
use crate::entity::i18n::{fill, tr};
use crate::entity::prompt::known::Known;
use crate::entity::style::{ICON_M, MarkTone, SHADOW_POPUP, glyph, shadow_rects, tones};
use crate::entity::text::buffer::{Buffer, Kind, Pos};
use crate::entity::theme::{Theme, mix};
use std::collections::HashMap;
use std::ops::Range;
use std::path::Path;

const FONT: f32 = 13.0;
const PAD_X: f32 = 16.0;
const PAD_TOP: f32 = 14.0;
const PAD_BOTTOM: f32 = 10.0;
/// Angoli del campo: morbidi, è l'unica superficie dove si scrive.
const RADIUS: f32 = 14.0;
/// Altezza di una riga di testo: serve solo a sapere quanto è alto il campo vuoto.
const LINE_H: f32 = 18.0;
/// Pulsante in fondo alla riga degli strumenti e suo margine da destra e dal basso.
const BUTTON_W: f32 = 28.0;
pub(super) const BUTTON_H: f32 = 28.0;
pub(super) const BUTTON_PAD: f32 = 8.0;
/// Pulsanti con la sola icona a sinistra nella riga degli strumenti.
const ICON_BUTTON_W: f32 = 28.0;
/// Riga degli strumenti sotto il testo.
pub const TOOLS_H: f32 = BUTTON_H + BUTTON_PAD;
/// Altezza del campo con una riga sola, senza la riga degli strumenti.
pub const MIN_H: f32 = LINE_H + PAD_TOP + PAD_BOTTOM;
const BAR_W: f32 = 8.0;

/// Segnaposto dopo il testo: dà una posizione al cursore anche dopo un a capo finale.
const TAIL: char = '\u{200b}';

/// Testo in composizione dall'IME, disegnato dove sta il cursore.
#[derive(Clone, Copy, Debug, Default)]
pub struct Composing<'a> {
    pub text: &'a str,
    /// Cursore dell'IME, in caratteri.
    pub caret: usize,
}

/// Spostamento del cursore.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Move {
    Left,
    Right,
    WordLeft,
    WordRight,
    Up,
    Down,
    LineStart,
    LineEnd,
    Start,
    End,
}

/// Che cosa fa il pulsante del campo.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    Send,
    Stop,
    /// Salva il messaggio in coda che si sta riscrivendo.
    Save,
}

/// Testo impaginato. Offset in unità UTF-16, quelle di DirectWrite.
struct Laid {
    version: u64,
    width: f32,
    zoom: f32,
    /// Testo dell'IME e punto in cui è inserito.
    composing: String,
    at: u32,
    /// Lunghezza del testo del campo in unità UTF-16, senza segnaposto finale.
    text_len: u32,
    text: TextLayout,
    h: f32,
}

impl Laid {
    /// Riga di schermo e posizione del cursore a `offset`: x, y, altezza.
    fn caret(&self, offset: u32) -> (f32, f32, f32) {
        range_rects(&self.text, offset, 1).first().map_or((0.0, 0.0, LINE_H), |&(x, y, _, h)| (x, y, h))
    }
}

/// Messaggio in coda che si sta riscrivendo nel campo, con ciò che c'era prima.
struct Editing {
    id: String,
    stash: Buffer,
    /// Tratti incollati del testo messo da parte, con la loro storia di annulla (#271).
    pasted: Pasted,
    pasted_history: HashMap<u64, Pasted>,
}

/// Messaggio già mandato richiamato con le frecce: quanti passi indietro, e la versione del testo
/// (se è cambiata l'utente lo sta modificando e le frecce tornano a muovere il cursore).
#[derive(Clone, Copy)]
struct Recall {
    back: usize,
    version: u64,
}

pub struct Composer {
    /// Immagini che partono con il messaggio (#248).
    pub attached: Attached,
    buf: Buffer,
    editing: Option<Editing>,
    recall: Option<Recall>,
    /// Ascissa da mantenere spostandosi su e giù.
    goal: Option<f32>,
    laid: Option<Laid>,
    /// Cursore dell'IME dentro la composizione (unità UTF-16).
    ime_caret: u32,
    /// Area del testo nella finestra, dell'ultima disposizione.
    area: Rect,
    /// Ingrandimento del testo.
    zoom: f32,
    scroll: f32,
    max_scroll: f32,
    /// Alla prossima disposizione il cursore va portato in vista.
    reveal: bool,
    /// Selezione con il mouse in corso.
    pub(super) dragging: bool,
    /// Segni sul testo di SmallMonk (#270), in unità UTF-16 del testo del campo.
    marks: Vec<TextMark>,
    /// Tratti incollati nel campo (#271), in byte del testo.
    pasted: Pasted,
    /// Tratti incollati per id del passo di annulla: annulla e ripeti li riportano come erano.
    pasted_history: HashMap<u64, Pasted>,
    /// Copie di Spritzer incollate qui, con la loro origine (#271).
    copies: Vec<(String, Origin)>,
    /// Onde dell'ortografia (#277), in unità UTF-16 del testo del campo: stanno a parte dai segni
    /// di SmallMonk perché convivono con quelli anche a riquadro chiuso.
    spell_marks: Vec<TextMark>,
    /// Cambia quando le onde si buttano senza che il testo cambi per forza (testo sostituito,
    /// altro messaggio nel campo): chi le calcola deve rifarlo.
    spell_epoch: u64,
}

impl Default for Composer {
    fn default() -> Self {
        Self {
            attached: Attached::default(),
            buf: Buffer::new(""),
            editing: None,
            recall: None,
            goal: None,
            laid: None,
            ime_caret: 0,
            area: Rect::default(),
            zoom: 1.0,
            scroll: 0.0,
            max_scroll: 0.0,
            reveal: true,
            dragging: false,
            marks: Vec::new(),
            pasted: Pasted::default(),
            pasted_history: HashMap::new(),
            copies: Vec::new(),
            spell_marks: Vec::new(),
            spell_epoch: 0,
        }
    }
}

fn units(s: &str) -> u32 {
    s.encode_utf16().count() as u32
}

/// Offset UTF-16 di `p` nel testo con le righe unite da `\n`.
fn offset_of(lines: &[String], p: Pos) -> u32 {
    lines[..p.line].iter().map(|l| units(l) + 1).sum::<u32>() + units(&lines[p.line][..p.col])
}

/// Posizione dell'offset UTF-16 (dentro una coppia surrogata vale il carattere intero).
fn pos_of(lines: &[String], offset: u32) -> Pos {
    let mut left = offset;
    for (i, l) in lines.iter().enumerate() {
        let n = units(l);
        if left <= n {
            let mut seen = 0;
            let col = l.char_indices().find(|(_, c)| {
                let here = seen >= left;
                seen += c.len_utf16() as u32;
                here
            });
            return Pos::new(i, col.map_or(l.len(), |(b, _)| b));
        }
        left -= n + 1;
    }
    let last = lines.len() - 1;
    Pos::new(last, lines[last].len())
}

/// Offset UTF-16 del confine di byte `byte` in `text`; `None` se non è un confine valido.
fn utf16_at_byte(text: &str, byte: usize) -> Option<u32> {
    (byte <= text.len() && text.is_char_boundary(byte)).then(|| text[..byte].encode_utf16().count() as u32)
}

/// Testo scritto o incollato: a capo uniformati, senza caratteri di controllo.
fn clean(text: &str) -> String {
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    text.chars().filter(|c| !c.is_control() || matches!(c, '\n' | '\t')).collect()
}

impl Composer {
    // ---------- testo ----------

    pub fn text(&self) -> String {
        self.buf.text()
    }

    /// Non c'è niente: né testo, neanche spazi, né allegati.
    pub fn is_empty(&self) -> bool {
        self.no_text() && self.attached.is_empty()
    }

    fn no_text(&self) -> bool {
        self.buf.lines.iter().all(String::is_empty)
    }

    /// C'è qualcosa da mandare.
    pub fn has_text(&self) -> bool {
        self.buf.lines.iter().any(|l| !l.trim().is_empty())
    }

    /// Sostituisce tutto il testo in un solo passo di annulla (`Ctrl+Z` lo riporta com'era); il
    /// cursore va in fondo e i segni sul testo si tolgono. I tratti incollati si azzerano (un
    /// annulla li riporta com'erano con il testo).
    pub fn set_text(&mut self, text: &str) {
        self.buf.select_all();
        self.buf.insert(&clean(text), Kind::Other);
        self.marks.clear();
        self.pasted.clear();
        self.remember_pasted();
        self.drop_spell_marks();
        self.changed();
    }

    /// Come [`Self::set_text`], con i tratti `pasted` (byte di `text`) che contano ancora come
    /// incollati. Se `text` ha caratteri che il campo toglie i tratti non valgono.
    pub fn set_text_pasted(&mut self, text: &str, pasted: &[Range<usize>]) {
        self.set_text(text);
        if self.buf.text() == text {
            pasted.iter().for_each(|r| self.pasted.add(r.clone()));
            self.remember_pasted();
        }
    }

    /// Scrive `text` al byte `at` in un solo passo di annulla, lasciando il cursore dov'era. `false`
    /// se il punto non è valido.
    pub fn insert_beside(&mut self, at: usize, text: &str) -> bool {
        let cursor = self.cursor_byte();
        if !self.replace_bytes(at..at, text) {
            return false;
        }
        self.go_to_byte(if cursor < at { cursor } else { cursor + clean(text).len() });
        true
    }

    /// Segni sul testo del campo (SmallMonk, #270): intervalli in unità UTF-16 del testo attuale.
    pub fn marks(&self) -> &[TextMark] {
        &self.marks
    }

    pub fn set_marks(&mut self, marks: Vec<TextMark>) {
        self.marks = marks;
    }

    pub fn clear_marks(&mut self) {
        self.marks.clear();
    }

    /// Tratti incollati nel campo (#271): intervalli in byte del testo attuale. Serve a «Pulisci»
    /// per ridurre solo il materiale incollato.
    pub fn pasted(&self) -> &[Range<usize>] {
        self.pasted.spans()
    }

    /// Copie di Spritzer incollate nel campo (testo e origine), dalla più vecchia alla più
    /// recente (#271).
    pub fn pasted_copies(&self) -> &[(String, Origin)] {
        &self.copies
    }

    /// Tratti incollati con la provenienza risolta:
    /// copia identica a meno dei fine riga, su righe intere, ultime copie ricordate. `root` rende
    /// relativi i percorsi dei file copiati dall'editor.
    pub fn pasted_blocks(&self, root: &Path) -> Vec<Known> {
        provenance::known_blocks(&self.text(), self.pasted.spans(), &self.copies, root)
    }

    /// Ricorda lo stato dei tratti incollati per il passo di annulla in cima allo storico.
    fn remember_pasted(&mut self) {
        self.pasted_history.insert(self.buf.edit_id(), self.pasted.clone());
    }

    /// Onde dell'ortografia (#277), in unità UTF-16 del testo attuale.
    pub fn spell_marks(&self) -> &[TextMark] {
        &self.spell_marks
    }

    pub fn set_spell_marks(&mut self, marks: Vec<TextMark>) {
        self.spell_marks = marks;
    }

    /// Quante volte le onde sono state buttate da una sostituzione del testo.
    pub fn spell_epoch(&self) -> u64 {
        self.spell_epoch
    }

    fn drop_spell_marks(&mut self) {
        self.spell_marks.clear();
        self.spell_epoch += 1;
    }

    /// Sostituisce il tratto di byte `range` con `text` in un solo passo di annulla. `false` se
    /// il tratto non è valido o il testo non cambia.
    pub fn replace_bytes(&mut self, range: std::ops::Range<usize>, text: &str) -> bool {
        let old = self.buf.text();
        let (Some(start), Some(end)) = (utf16_at_byte(&old, range.start), utf16_at_byte(&old, range.end)) else {
            return false;
        };
        if start >= end && text.is_empty() {
            return false;
        }
        let text = clean(text);
        if old.get(range.clone()) == Some(text.as_str()) {
            return false;
        }
        let from = pos_of(&self.buf.lines, start);
        let to = pos_of(&self.buf.lines, end);
        self.buf.edit(from, to, &text, Kind::Other);
        self.after_text(&old);
        true
    }

    /// Porta il cursore all'inizio del tratto che comincia al byte `at`, in vista e senza selezione.
    pub fn go_to_byte(&mut self, at: usize) {
        let Some(at) = utf16_at_byte(&self.buf.text(), at) else { return };
        self.buf.move_to(pos_of(&self.buf.lines, at), false);
        self.changed();
    }

    /// Offset UTF-16 del testo sotto il punto (DIP della finestra).
    pub fn offset_at(&self, x: f32, y: f32) -> Option<u32> {
        self.laid.as_ref()?;
        Some(offset_of(&self.buf.lines, self.pos_at(x, y)))
    }

    /// Zona del tratto di byte `range` nella finestra, dell'ultima disposizione.
    pub fn range_rect_bytes(&self, range: std::ops::Range<usize>) -> Option<Rect> {
        let text = self.text();
        let start = utf16_at_byte(&text, range.start)?;
        let end = utf16_at_byte(&text, range.end)?;
        if start >= end {
            return None;
        }
        let laid = self.laid.as_ref()?;
        let mut out: Option<Rect> = None;
        for (x, y, w, h) in range_rects(&laid.text, start, end - start) {
            let r = Rect::new(self.area.x + x, self.area.y - self.scroll + y, w, h);
            out = Some(match out {
                Some(prev) => {
                    let x0 = prev.x.min(r.x);
                    let y0 = prev.y.min(r.y);
                    let x1 = (prev.x + prev.w).max(r.x + r.w);
                    let y1 = (prev.y + prev.h).max(r.y + r.h);
                    Rect::new(x0, y0, x1 - x0, y1 - y0)
                }
                None => r,
            });
        }
        out
    }

    /// Dopo una modifica del testo: i segni e i tratti incollati seguono il testo; chi ha messo i
    /// segni li aggiorna.
    fn after_text(&mut self, old: &str) {
        let new = self.buf.text();
        remap_marks(&mut self.marks, old, &new);
        remap_marks(&mut self.spell_marks, old, &new);
        self.pasted.remap(old, &new);
        self.remember_pasted();
        self.changed();
    }

    /// Inserisce al cursore, al posto della selezione.
    pub fn insert(&mut self, text: &str) {
        let text = clean(text);
        if text.is_empty() {
            return;
        }
        let old = self.buf.text();
        // I caratteri battuti di fila si annullano insieme; un testo incollato da solo.
        let kind = if text.chars().nth(1).is_none() && text != "\n" { Kind::Type } else { Kind::Other };
        self.buf.insert(&text, kind);
        self.after_text(&old);
    }

    /// Inserisce al cursore, al posto della selezione, testo incollato (`Ctrl+V`, `Maiusc+Ins`,
    /// tasto destro): il tratto resta segnato come incollato e, se il testo coincide con una copia
    /// fatta dentro Spritzer, se ne ricorda la provenienza (#271).
    pub fn insert_pasted(&mut self, text: &str) {
        let text = clean(text);
        if text.is_empty() {
            return;
        }
        let copy = provenance::lookup_pasted(&text);
        let old = self.buf.text();
        let at = self.sel_start_byte();
        self.buf.insert(&text, Kind::Other);
        let new = self.buf.text();
        remap_marks(&mut self.marks, &old, &new);
        remap_marks(&mut self.spell_marks, &old, &new);
        self.pasted.remap(&old, &new);
        let end = (at + text.len()).min(new.len());
        self.pasted.add(at..end);
        if let Some((copy_text, origin)) = copy {
            provenance::remember_copy(&mut self.copies, copy_text, origin);
        }
        self.remember_pasted();
        self.changed();
    }

    /// Byte dell'inizio della selezione (o del cursore) nel testo del campo.
    fn sel_start_byte(&self) -> usize {
        self.byte_of(self.buf.sel().0)
    }

    fn cursor_byte(&self) -> usize {
        self.byte_of(self.buf.cursor)
    }

    fn byte_of(&self, p: Pos) -> usize {
        self.buf.lines[..p.line].iter().map(|l| l.len() + 1).sum::<usize>() + p.col
    }

    pub fn newline(&mut self) {
        let old = self.buf.text();
        self.buf.newline();
        self.after_text(&old);
    }

    pub fn backspace(&mut self, word: bool) {
        let old = self.buf.text();
        self.buf.backspace(word);
        self.after_text(&old);
    }

    pub fn delete(&mut self, word: bool) {
        let old = self.buf.text();
        self.buf.delete(word);
        self.after_text(&old);
    }

    /// Passo di annulla in cima allo storico.
    pub fn step_id(&self) -> u64 {
        self.buf.edit_id()
    }

    /// Il passo `id` di [`Self::step_id`] non è stato annullato.
    pub fn has_step(&self, id: u64) -> bool {
        self.buf.has_step(id)
    }

    pub fn undo(&mut self) {
        let old = self.buf.text();
        if self.buf.undo() {
            let new = self.buf.text();
            remap_marks(&mut self.marks, &old, &new);
            remap_marks(&mut self.spell_marks, &old, &new);
            self.pasted = self.pasted_history.get(&self.buf.edit_id()).cloned().unwrap_or_default();
            self.changed();
        }
    }

    pub fn redo(&mut self) {
        let old = self.buf.text();
        if self.buf.redo() {
            let new = self.buf.text();
            remap_marks(&mut self.marks, &old, &new);
            remap_marks(&mut self.spell_marks, &old, &new);
            self.pasted = self.pasted_history.get(&self.buf.edit_id()).cloned().unwrap_or_default();
            self.changed();
        }
    }

    /// C'è qualcosa da mandare: testo o allegati.
    pub fn has_content(&self) -> bool {
        self.has_text() || !self.attached.is_empty()
    }

    /// Altezza delle miniature in cima al campo; mentre si riscrive un messaggio in coda, che tiene
    /// i suoi allegati, non si vedono.
    pub(super) fn strip_h(&self) -> f32 {
        if self.attached.is_empty() || self.editing.is_some() { 0.0 } else { STRIP_H }
    }

    /// Il cursore è sulla prima riga.
    pub fn on_first_line(&self) -> bool {
        self.buf.cursor.line == 0
    }

    /// Riga del testo fino al cursore.
    pub fn before_cursor(&self) -> &str {
        let p = self.buf.cursor;
        &self.buf.lines[p.line][..p.col]
    }

    /// Mette `text` al posto degli ultimi `len` byte prima del cursore, sulla stessa riga.
    pub fn replace_before(&mut self, len: usize, text: &str) {
        let old = self.buf.text();
        let to = self.buf.cursor;
        let from = self.buf.clamp(Pos::new(to.line, to.col.saturating_sub(len)));
        self.buf.edit(from, to, &clean(text), Kind::Other);
        self.after_text(&old);
    }

    /// Prende il messaggio da mandare e svuota il campo (`Ctrl+Z` lo riporta); `None`, e il campo
    /// resta com'è, se non c'è niente da mandare.
    pub fn take(&mut self) -> Option<String> {
        if !self.has_text() {
            return None;
        }
        let text = self.text().trim_end().to_string();
        self.set_text("");
        Some(text)
    }

    fn changed(&mut self) {
        self.goal = None;
        self.reveal = true;
    }

    // ---------- selezione ----------

    /// Testo selezionato, se c'è.
    pub fn selected(&self) -> Option<String> {
        self.buf.has_sel().then(|| self.buf.selected_text())
    }

    pub fn select_all(&mut self) {
        self.buf.select_all();
        self.goal = None;
    }

    /// Toglie la selezione lasciando il cursore dov'è; `false` se non c'era.
    pub fn deselect(&mut self) -> bool {
        let had = self.buf.has_sel();
        self.buf.anchor = self.buf.cursor;
        had
    }

    /// Toglie dal testo la selezione e la restituisce.
    pub fn cut(&mut self) -> Option<String> {
        let text = self.selected()?;
        let old = self.buf.text();
        self.buf.insert("", Kind::Other);
        self.after_text(&old);
        Some(text)
    }

    // ---------- messaggi in coda e già mandati ----------

    /// Id del messaggio in coda che si sta riscrivendo.
    pub fn editing(&self) -> Option<&str> {
        self.editing.as_ref().map(|e| e.id.as_str())
    }

    /// Porta nel campo un messaggio in coda; quello che c'era torna con [`Self::end_edit`].
    pub fn start_edit(&mut self, id: &str, text: &str) {
        let mut buf = Buffer::new(&clean(text));
        buf.select_all();
        buf.anchor = buf.cursor;
        let now = std::mem::replace(&mut self.buf, buf);
        // Da un messaggio all'altro: sotto resta il testo dell'utente, non quello di prima.
        let (stash, pasted, pasted_history) = match self.editing.take() {
            Some(e) => (e.stash, e.pasted, e.pasted_history),
            None => (now, std::mem::take(&mut self.pasted), std::mem::take(&mut self.pasted_history)),
        };
        self.editing = Some(Editing { id: id.to_string(), stash, pasted, pasted_history });
        self.swapped();
    }

    /// Smette di riscrivere il messaggio in coda e rimette il testo di prima. Restituisce id e testo
    /// scritto: tenerlo o buttarlo lo decide chi chiama.
    pub fn end_edit(&mut self) -> Option<(String, String)> {
        let e = self.editing.take()?;
        let text = std::mem::replace(&mut self.buf, e.stash).text();
        self.swapped();
        self.pasted = e.pasted;
        self.pasted_history = e.pasted_history;
        Some((e.id, text.trim_end().to_string()))
    }

    /// Testo proprio del campo, anche mentre ci si riscrive un messaggio in coda.
    pub fn own_text(&self) -> String {
        self.editing.as_ref().map_or_else(|| self.text(), |e| e.stash.text())
    }

    /// Il testo è un altro `Buffer`: la versione non basta più a riconoscere il layout.
    fn swapped(&mut self) {
        self.laid = None;
        self.recall = None;
        self.scroll = 0.0;
        self.marks.clear();
        self.pasted.clear();
        self.pasted_history.clear();
        self.drop_spell_marks();
        self.changed();
    }

    /// Passo fra i messaggi già mandati (`sent`, dal più vecchio). Comincia solo a campo vuoto e
    /// continua finché il testo richiamato non si modifica.
    fn step(&mut self, sent: &[&str], older: bool) -> bool {
        let now = self.recall.filter(|r| r.version == self.buf.version).map(|r| r.back);
        let back = match (now, older) {
            (None, true) if self.no_text() && self.editing.is_none() => 1,
            (Some(b), true) => b + 1,
            (Some(b), false) => b - 1,
            _ => return false,
        };
        if back > sent.len() {
            return false;
        }
        self.set_text(if back == 0 { "" } else { sent[sent.len() - back] });
        self.recall = (back > 0).then_some(Recall { back, version: self.buf.version });
        true
    }

    // ---------- cursore ----------

    /// Sposta il cursore. Senza `select`, su dalla prima riga e giù dall'ultima scorrono i messaggi
    /// già mandati (`sent`).
    pub fn go(&mut self, m: Move, select: bool, sent: &[&str]) {
        let b = &self.buf;
        let cur = b.cursor;
        let (a, z) = b.sel();
        let jump = b.has_sel() && !select;
        let to = match m {
            Move::Left if jump => a,
            Move::Right if jump => z,
            Move::Left => b.left(cur),
            Move::Right => b.right(cur),
            Move::WordLeft => b.word_left(cur),
            Move::WordRight => b.word_right(cur),
            Move::Start => Pos::default(),
            Move::End => self.last(),
            Move::LineStart => self.line_edge(false),
            Move::LineEnd => self.line_edge(true),
            Move::Up | Move::Down => {
                let up = m == Move::Up;
                match self.vertical(up) {
                    Some(p) => {
                        self.buf.move_to(p, select);
                        self.reveal = true;
                    }
                    None if !select && self.step(sent, up) => {}
                    None => {
                        let p = if up { Pos::default() } else { self.last() };
                        self.buf.move_to(p, select);
                        self.changed();
                    }
                }
                return;
            }
        };
        self.buf.move_to(to, select);
        self.changed();
    }

    fn last(&self) -> Pos {
        let line = self.buf.lines.len() - 1;
        Pos::new(line, self.buf.lines[line].len())
    }

    /// Posizione sulla riga di schermo sopra o sotto; `None` se non c'è.
    fn vertical(&mut self, up: bool) -> Option<Pos> {
        let cur = self.buf.cursor;
        let Some(l) = self.laid.as_ref().filter(|l| l.version == self.buf.version) else {
            // Non ancora impaginato: righe del testo.
            let edge = if up { cur.line == 0 } else { cur.line + 1 == self.buf.lines.len() };
            return (!edge).then(|| self.buf.vertical(cur, if up { -1 } else { 1 }));
        };
        let (x, y, h) = l.caret(offset_of(&self.buf.lines, cur));
        let to = if up { y - h / 2.0 } else { y + h * 1.5 };
        if to < 0.0 || to > l.h {
            return None;
        }
        let x = *self.goal.get_or_insert(x);
        Some(self.pos_on_row(x, to))
    }

    /// Inizio o fine della riga di schermo del cursore.
    fn line_edge(&self, end: bool) -> Pos {
        let cur = self.buf.cursor;
        let Some(l) = self.laid.as_ref().filter(|l| l.version == self.buf.version) else {
            return if end { self.buf.end(cur) } else { Pos::new(cur.line, 0) };
        };
        let (_, y, h) = l.caret(offset_of(&self.buf.lines, cur));
        self.pos_on_row(if end { f32::MAX / 4.0 } else { -1.0 }, y + h / 2.0)
    }

    /// Posizione più vicina a `x` sulla riga di schermo che contiene `y` (coordinate del testo).
    /// La fine di una riga andata a capo da sola è anche l'inizio di quella dopo, dove si vedrebbe il
    /// cursore: si resta un carattere prima.
    fn pos_on_row(&self, x: f32, y: f32) -> Pos {
        let Some(l) = &self.laid else { return self.buf.cursor };
        let y = y.clamp(0.0, (l.h - 1.0).max(0.0));
        let mut off = l.text.hit(x, y);
        if !l.composing.is_empty() && off > l.at {
            off = l.at.max(off.saturating_sub(units(&l.composing)));
        }
        let p = pos_of(&self.buf.lines, off);
        if l.composing.is_empty() && p.col > 0 && l.caret(offset_of(&self.buf.lines, p)).1 > y { self.buf.left(p) } else { p }
    }

    // ---------- mouse ----------

    /// Posizione del testo sotto il punto (DIP della finestra).
    fn pos_at(&self, x: f32, y: f32) -> Pos {
        self.pos_on_row(x - self.area.x, y - self.area.y + self.scroll)
    }

    /// Tasto premuto sul testo: `clicks` di fila (2 = parola, 3 = riga), `extend` allunga la selezione.
    pub(super) fn press(&mut self, x: f32, y: f32, clicks: u32, extend: bool) {
        let p = self.pos_at(x, y);
        match clicks {
            2 => self.buf.select_word(p),
            n if n > 2 => {
                self.buf.move_to(Pos::new(p.line, 0), false);
                self.buf.move_to(Pos::new(p.line, self.buf.lines[p.line].len()), true);
            }
            _ => self.buf.move_to(p, extend),
        }
        self.dragging = clicks < 2;
        self.changed();
    }

    /// Trascinamento; `true` se il mouse è oltre il bordo e il testo deve continuare a scorrere.
    pub(super) fn drag(&mut self, x: f32, y: f32) -> bool {
        let p = self.pos_at(x, y);
        self.buf.move_to(p, true);
        self.changed();
        self.max_scroll > 0.0 && (y < self.area.y || y > self.area.y + self.area.h)
    }

    /// Rotella; `false` se non c'è niente da scorrere.
    pub(super) fn wheel(&mut self, dy: f32) -> bool {
        self.scroll = (self.scroll + dy).clamp(0.0, self.max_scroll);
        self.max_scroll > 0.0
    }

    // ---------- disposizione ----------

    /// Impagina il testo, se è cambiato, per un campo largo `width`; restituisce l'altezza che
    /// servirebbe al campo, senza la riga degli strumenti.
    pub fn layout(&mut self, r: &Renderer, width: f32, zoom: f32, composing: Option<Composing>) -> f32 {
        self.zoom = zoom;
        let c = composing.unwrap_or_default();
        self.ime_caret = c.text.chars().take(c.caret).map(|c| c.len_utf16() as u32).sum();
        let at = if c.text.is_empty() { 0 } else { offset_of(&self.buf.lines, self.buf.cursor) };
        let width = (width - 2.0 * PAD_X).max(1.0);
        let same = |l: &Laid| l.version == self.buf.version && l.width == width && l.zoom == zoom && l.composing == c.text && l.at == at;
        if !self.laid.as_ref().is_some_and(same) {
            let mut shown = self.text();
            if !c.text.is_empty() {
                let p = self.buf.cursor;
                let byte = self.buf.lines[..p.line].iter().map(|l| l.len() + 1).sum::<usize>() + p.col;
                shown.insert_str(byte, c.text);
                self.reveal = true;
            }
            let text_len = units(&shown);
            shown.push(TAIL);
            let run = TextRun { start: at, len: units(c.text), underline: true, ..TextRun::default() };
            let runs = if run.len > 0 { std::slice::from_ref(&run) } else { &[] };
            self.laid = r
                .text_layout(&shown, UI_FONT, FONT * zoom, false, width, true, runs)
                .map(|(text, h)| Laid { version: self.buf.version, width, zoom, composing: c.text.to_string(), at, text_len, text, h });
        }
        self.laid.as_ref().map_or(MIN_H, |l| (l.h + PAD_TOP + PAD_BOTTOM).max(MIN_H)) + self.strip_h()
    }

    /// Reimpagina con la larghezza di prima: serve quando arrivano più tasti fra un disegno e l'altro.
    pub fn sync(&mut self, r: &Renderer) {
        if let Some((w, zoom)) = self.laid.as_ref().filter(|l| l.composing.is_empty()).map(|l| (l.width, l.zoom)) {
            self.layout(r, w + 2.0 * PAD_X, zoom, None);
        }
    }

    /// Il campo è in `field`, con `top` occupato in cima (la riga di SmallMonk) e `bottom` in fondo
    /// (riga degli strumenti e area di riepilogo): sistema lo scorrimento.
    pub(super) fn place(&mut self, field: Rect, top: f32, bottom: f32) {
        let strip = self.strip_h();
        self.area = Rect::new(
            field.x + PAD_X,
            field.y + top + PAD_TOP + strip,
            (field.w - 2.0 * PAD_X).max(0.0),
            (field.h - top - bottom - strip - PAD_TOP - PAD_BOTTOM).max(0.0),
        );
        self.max_scroll = self.laid.as_ref().map_or(0.0, |l| (l.h - self.area.h).max(0.0));
        if std::mem::take(&mut self.reveal) {
            let (_, y, h) = self.caret_in_text();
            self.scroll = self.scroll.min(y).max(y + h - self.area.h);
        }
        self.scroll = self.scroll.clamp(0.0, self.max_scroll);
    }

    /// Cursore relativo all'inizio del testo: x, y, altezza.
    fn caret_in_text(&self) -> (f32, f32, f32) {
        let ime = if self.laid.as_ref().is_some_and(|l| !l.composing.is_empty()) { self.ime_caret } else { 0 };
        self.laid.as_ref().map_or((0.0, 0.0, LINE_H), |l| l.caret(offset_of(&self.buf.lines, self.buf.cursor) + ime))
    }

    /// Cursore nella finestra (DIP): lì sotto va la finestra dei candidati dell'IME.
    pub fn caret(&self) -> Option<Rect> {
        self.laid.as_ref()?;
        let (x, y, h) = self.caret_in_text();
        Some(Rect::new(self.area.x + x, self.area.y + y - self.scroll, 1.0, h))
    }

    // ---------- disegno ----------

    /// Pulsante adatto al momento, e se si può premere.
    pub fn button(&self, conv: &Conversation) -> (Button, bool) {
        if self.editing.is_some() {
            (Button::Save, true)
        } else if self.has_content() {
            (Button::Send, true)
        } else if conv.turn_started().is_some() {
            (Button::Stop, !conv.is_interrupting())
        } else {
            (Button::Send, !conv.queue().is_empty())
        }
    }

    fn placeholder(&self, engine: Engine, conv: &Conversation) -> String {
        if self.editing.is_some() {
            tr("Vuoto: il messaggio si toglie dalla coda").to_string()
        } else if let Some(p) = conv.pending().first() {
            super::cards::placeholder(p).to_string()
        } else if conv.turn_started().is_some() {
            tr("Scrivi ancora: parte quando ha finito").to_string()
        } else {
            fill("Scrivi a {}", &[engine.name()])
        }
    }

    pub(super) fn draw(&self, d: &mut Draw, t: &Theme, field: Rect, engine: Engine, conv: &Conversation, focused: bool) {
        if field.h <= 0.0 {
            return;
        }
        let o = tones(t);
        // Staccato dal registro: ombra leggera e fondo rialzato. Con la tastiera qui il bordo prende
        // l'accento, con un alone.
        for s in shadow_rects(field, RADIUS, &SHADOW_POPUP, o.shadow_k * 0.5) {
            d.fill_round(s.rect.x, s.rect.y, s.rect.w, s.rect.h, s.radius, hex(o.shadow).with_alpha(s.alpha));
        }
        if focused {
            d.outline_round(field.x - 1.5, field.y - 1.5, field.w + 3.0, field.h + 3.0, RADIUS + 1.5, hex(t.accent).with_alpha(0.18), 3.0);
        }
        d.fill_round(field.x, field.y, field.w, field.h, RADIUS, hex(o.raised));
        let edge = if focused { hex(mix(o.border_strong, t.accent, 0.7)) } else { hex(o.border_strong) };
        d.outline_round(field.x, field.y, field.w, field.h, RADIUS, edge, 1.0);
        let a = self.area;
        // Un filo più largo del testo: il cursore a inizio e fine riga non si taglia.
        d.push_clip(a.x - 2.0, a.y, a.w + 4.0, a.h);
        if let Some(l) = &self.laid {
            let y = a.y - self.scroll;
            if self.buf.has_sel() && l.composing.is_empty() {
                let (s, e) = self.buf.sel();
                let (s, e) = (offset_of(&self.buf.lines, s), offset_of(&self.buf.lines, e));
                for (rx, ry, rw, rh) in range_rects(&l.text, s, e - s) {
                    d.fill(a.x + rx, y + ry, rw.max(3.0), rh, hex(t.accent).with_alpha(0.3));
                }
            }
            if self.no_text() && l.composing.is_empty() {
                d.ui_text_sized(&self.placeholder(engine, conv), a.x, y, a.w, l.h, hex(crate::entity::style::secondary(t)), FONT * self.zoom, false);
            } else {
                d.layout(&l.text, a.x, y, hex(t.fg));
            }
            if l.composing.is_empty() {
                self.draw_marks(d, t, l, a, y);
            }
        }
        if focused
            && blink::show(true)
            && let Some(c) = self.caret()
        {
            d.fill(c.x, c.y, 1.5, c.h, hex(t.accent));
        }
        d.pop_clip();
        let track = Rect::new(field.x + field.w - BAR_W - 1.0, a.y, BAR_W, a.h);
        if let Some(bar) = scrollbar::Bar::new(true, track, a.h, self.max_scroll, self.scroll) {
            Bar::draw(&bar, d, t, None);
        }
    }

    /// Segni sul testo (onda, riga piena, puntini, contorno): seguono il testo impaginato e vanno a
    /// capo con lui, perché le zone vengono da `range_rects` sul layout DirectWrite.
    fn draw_marks(&self, d: &mut Draw, t: &Theme, l: &Laid, a: Rect, y: f32) {
        if self.marks.is_empty() && self.spell_marks.is_empty() {
            return;
        }
        let tone = MarkTone::of(t);
        for m in self.marks.iter().chain(self.spell_marks.iter()) {
            let s = m.start.min(l.text_len);
            let e = m.end.min(l.text_len);
            if s >= e {
                continue;
            }
            let color = m.color.unwrap_or(match m.style {
                MarkStyle::Wave => tone.spelling,
                MarkStyle::Line => tone.decide,
                MarkStyle::Dots => tone.advice,
                MarkStyle::Outline => tone.outline,
            });
            for (rx, ry, rw, rh) in range_rects(&l.text, s, e - s) {
                if rw <= 0.0 || rh <= 0.0 {
                    continue;
                }
                let (x, top) = (a.x + rx, y + ry);
                match m.style {
                    MarkStyle::Wave => draw_wavy(d, x, top + rh - 2.0, rw, color),
                    MarkStyle::Line => d.fill(x, top + rh - 2.0, rw, 2.0, hex(color)),
                    MarkStyle::Dots => draw_dotted(d, x, top + rh - 2.5, rw, 1.5, 2.0, 2.0, color),
                    MarkStyle::Outline => {
                        d.outline_round(x - 1.5, top + 1.0, rw + 3.0, (rh - 2.0).max(4.0), 3.0, hex(color), 1.0);
                    }
                }
            }
        }
    }

    /// Pulsante «manda», «interrompi» o «salva» nella riga degli strumenti.
    pub(super) fn draw_button(&self, d: &mut Draw, t: &Theme, r: Rect, conv: &Conversation, hover: bool) {
        let o = tones(t);
        let (button, enabled) = self.button(conv);
        let (bg, fg) = match button {
            _ if !enabled => (o.selected, o.disabled),
            Button::Stop => (o.selected, t.fg),
            Button::Send | Button::Save => (t.accent, o.on_accent),
        };
        d.fill_round(r.x, r.y, r.w, r.h, r.h / 2.0, hex(bg));
        if enabled && hover {
            d.fill_round(r.x, r.y, r.w, r.h, r.h / 2.0, hex(fg).with_alpha(0.12));
        }
        let icon = match button {
            Button::Send => glyph::UP,
            Button::Stop => glyph::STOP,
            Button::Save => glyph::CHECK_MARK,
        };
        d.glyph(icon, r.x, r.y, r.w, r.h, ICON_M, hex(fg));
    }
}

/// Zona del monaco di SmallMonk nella riga degli strumenti: a destra della graffetta. Vuota se la
/// riga non c'è o è troppo stretta.
pub(super) fn monk_rect(tools: Rect) -> Rect {
    let attach = attach_rect(tools);
    let x = attach.x + attach.w;
    let w = ICON_BUTTON_W.min((button_rect(tools).x - x).max(0.0));
    Rect::new(x, tools.y, w, BUTTON_H.min(tools.h))
}

/// Onda sotto il testo (ortografia).
fn draw_wavy(d: &mut Draw, x: f32, y: f32, w: f32, color: u32) {
    const STEP: f32 = 3.0;
    const AMP: f32 = 1.2;
    let n = ((w / STEP).ceil() as usize).max(2);
    let pts: Vec<(f32, f32)> = (0..=n)
        .map(|k| {
            let px = x + (k as f32 * STEP).min(w);
            let py = if k % 2 == 0 { y - AMP } else { y + AMP };
            (px, py)
        })
        .collect();
    d.polyline(&pts, hex(color), Some(1.0));
}

/// Puntini sotto il testo (consiglio).
fn draw_dotted(d: &mut Draw, x: f32, y: f32, w: f32, thick: f32, dot: f32, gap: f32, color: u32) {
    let period = dot + gap;
    let mut at = 0.0;
    while at < w {
        let seg = dot.min(w - at).max(1.0);
        d.fill(x + at, y, seg, thick, hex(color));
        at += period;
    }
}

/// Zona del pulsante nella riga degli strumenti `tools`; vuota se la riga non c'è.
pub(super) fn button_rect(tools: Rect) -> Rect {
    let (w, h) = (BUTTON_W.min((tools.w - 2.0 * BUTTON_PAD).max(0.0)), BUTTON_H.min(tools.h));
    Rect::new(tools.x + tools.w - BUTTON_PAD - w, tools.y, w, h)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn le_onde_seguono_incolla_annulla_e_ripeti() {
        let mut c = Composer::default();
        c.insert("caza");
        c.set_spell_marks(vec![TextMark::new(0, 4, MarkStyle::Wave)]);
        c.go(Move::Start, false, &[]);
        c.insert_pasted("log\n");
        assert_eq!((c.spell_marks()[0].start, c.spell_marks()[0].end), (4, 8));
        c.undo();
        assert_eq!((c.spell_marks()[0].start, c.spell_marks()[0].end), (0, 4));
        c.redo();
        assert_eq!((c.spell_marks()[0].start, c.spell_marks()[0].end), (4, 8));
        let epoch = c.spell_epoch();
        c.set_text("log\ncaza");
        assert!(c.spell_marks().is_empty() && c.spell_epoch() != epoch, "le onde vanno ricalcolate");
    }

    #[test]
    fn riscrivere_un_messaggio_in_coda_non_perde_i_tratti_incollati() {
        let mut c = Composer::default();
        c.insert_pasted("log lungo");
        c.start_edit("a", "in coda");
        assert!(c.pasted().is_empty());
        c.start_edit("b", "altro in coda");
        c.end_edit();
        assert_eq!(c.pasted(), std::slice::from_ref(&(0..9)));
        c.insert("!");
        c.undo();
        assert_eq!(c.pasted(), std::slice::from_ref(&(0..9)));
    }

    #[test]
    fn attachments_count_as_content() {
        let mut c = Composer::default();
        assert!(c.is_empty() && !c.has_content());
        c.attached.add(crate::entity::chat::Attachment { path: "C:\\non-esiste\\a.png".into(), mime: "image/png".into() });
        assert!(!c.is_empty() && c.has_content() && !c.has_text());
        assert_eq!(c.take(), None);
        assert_eq!(c.attached.len(), 1);
        c.go(Move::Up, false, &["prima"]);
        assert_eq!(c.text(), "prima", "le frecce richiamano i messaggi anche con un allegato");
    }
    use crate::entity::chat::UserMessage;

    fn typed(text: &str) -> Composer {
        let mut c = Composer::default();
        text.chars().for_each(|ch| c.insert(&ch.to_string()));
        c
    }

    #[test]
    fn scrittura_e_invio() {
        let mut c = Composer::default();
        assert_eq!(c.take(), None);
        c.insert("ciao\r\na tutti\u{7}");
        assert_eq!(c.text(), "ciao\na tutti");
        c.backspace(false);
        c.insert("è😀");
        c.backspace(false);
        assert_eq!(c.text(), "ciao\na tuttè");
        c.newline();
        assert_eq!(c.take().as_deref(), Some("ciao\na tuttè"));
        assert!(c.is_empty());
        c.undo();
        assert_eq!(c.text(), "ciao\na tuttè\n", "l'invio si annulla");
    }

    #[test]
    fn solo_spazi_non_e_un_messaggio() {
        let mut c = Composer::default();
        c.insert(" \n ");
        assert_eq!(c.take(), None);
        assert_eq!(c.text(), " \n ", "il campo resta com'è");
    }

    #[test]
    fn cursore_selezione_e_annulla() {
        let mut c = typed("uno due");
        c.go(Move::WordLeft, true, &[]);
        assert_eq!(c.selected().as_deref(), Some("due"));
        c.insert("tre");
        assert_eq!(c.text(), "uno tre", "si scrive al posto della selezione");
        c.go(Move::Start, false, &[]);
        c.insert("X");
        c.delete(true);
        assert_eq!(c.text(), "Xtre");
        c.undo();
        c.undo();
        c.undo();
        assert_eq!(c.text(), "uno due");
        c.redo();
        assert_eq!(c.text(), "uno tre");
        c.select_all();
        assert_eq!(c.cut().as_deref(), Some("uno tre"));
        assert_eq!(c.cut(), None);
        assert!(c.is_empty());
    }

    #[test]
    fn frecce_nei_messaggi_mandati() {
        let sent = ["primo", "secondo\nsu due righe"];
        let mut c = Composer::default();
        c.go(Move::Down, false, &sent);
        assert_eq!(c.text(), "");
        c.go(Move::Up, false, &sent);
        assert_eq!(c.text(), sent[1]);
        c.go(Move::Up, false, &sent);
        assert_eq!(c.text(), sent[1], "prima si sale nel testo");
        c.go(Move::Up, false, &sent);
        assert_eq!(c.text(), "primo");
        c.go(Move::Up, false, &sent);
        assert_eq!(c.text(), "primo", "non ce ne sono altri");
        c.go(Move::Down, false, &sent);
        assert_eq!(c.text(), sent[1]);
        c.go(Move::Down, false, &sent);
        assert_eq!(c.text(), "", "dopo l'ultimo il campo torna vuoto");
        // Con un testo proprio, o uno richiamato e poi cambiato, le frecce muovono solo il cursore.
        let mut c = typed("mio");
        c.go(Move::Up, false, &sent);
        assert_eq!((c.text().as_str(), c.before_cursor()), ("mio", ""));
        let mut c = Composer::default();
        c.go(Move::Up, false, &["primo"]);
        c.insert("!");
        c.go(Move::Up, false, &sent);
        assert_eq!(c.text(), "primo!");
    }

    #[test]
    fn modificare_un_messaggio_in_coda_non_perde_il_testo() {
        let mut c = typed("bozza");
        c.start_edit("u2", "in coda");
        assert_eq!((c.editing(), c.text().as_str(), c.own_text().as_str()), (Some("u2"), "in coda", "bozza"));
        c.insert("!");
        c.start_edit("u3", "altro");
        assert_eq!(c.own_text(), "bozza");
        c.insert("?\n");
        assert_eq!(c.end_edit(), Some(("u3".into(), "altro?".into())));
        assert_eq!((c.editing(), c.text().as_str()), (None, "bozza"));
        assert_eq!(c.end_edit(), None);
        c.insert("!");
        assert_eq!(c.text(), "bozza!", "anche il cursore torna dov'era");
    }

    #[test]
    fn pulsante_secondo_il_momento() {
        let mut conv = Conversation::default();
        let mut c = Composer::default();
        assert_eq!(c.button(&conv), (Button::Send, false));
        c.insert("ciao");
        assert_eq!(c.button(&conv), (Button::Send, true));
        conv.send(UserMessage::text(c.take().unwrap()), 1);
        assert_eq!(c.button(&conv), (Button::Stop, true));
        c.insert("ancora");
        assert_eq!(c.button(&conv), (Button::Send, true), "va in coda");
        c.take();
        conv.interrupt();
        assert_eq!(c.button(&conv), (Button::Stop, false));
        c.start_edit("u2", "x");
        assert_eq!(c.button(&conv), (Button::Save, true));
    }

    #[test]
    fn sostituire_prima_del_cursore() {
        let mut c = typed("vedi @car e poi");
        for _ in 0..6 {
            c.go(Move::Left, false, &[]);
        }
        assert_eq!(c.before_cursor(), "vedi @car");
        c.replace_before(4, "@src/cart.ts");
        assert_eq!(c.text(), "vedi @src/cart.ts e poi");
        assert_eq!(c.before_cursor(), "vedi @src/cart.ts");
    }

    #[test]
    fn offset_utf16() {
        let lines: Vec<String> = ["a😀è".into(), String::new(), "日本".into()].into();
        for p in [Pos::new(0, 0), Pos::new(0, 5), Pos::new(0, 7), Pos::new(1, 0), Pos::new(2, 3), Pos::new(2, 6)] {
            assert_eq!(pos_of(&lines, offset_of(&lines, p)), p);
        }
        assert_eq!(offset_of(&lines, Pos::new(2, 0)), 6);
        assert_eq!(pos_of(&lines, 2), Pos::new(0, 5), "non si spezza una coppia surrogata");
        assert_eq!(pos_of(&lines, 99), Pos::new(2, 6));
    }

    /// Righe andate a capo da sole: frecce, inizio e fine riga e click seguono lo schermo.
    #[test]
    fn righe_di_schermo() {
        let r = Renderer::new(96.0, "Consolas", 11.0).unwrap();
        let mut c = typed("parole che non stanno tutte su una riga sola del campo");
        let h = c.layout(&r, 150.0, 1.0, None);
        assert!(h > MIN_H + 20.0, "va a capo: {h}");
        let field = Rect::new(10.0, 20.0, 150.0, 60.0);
        c.place(field, 0.0, 0.0);
        assert!(c.max_scroll > 0.0 && c.scroll == c.max_scroll, "si vede il cursore, in fondo");
        c.go(Move::LineStart, false, &[]);
        let start = c.before_cursor().len();
        assert!(start > 0, "inizio della riga di schermo, non del testo");
        c.go(Move::Up, false, &[]);
        assert!(c.before_cursor().len() < start);
        let y = c.caret_in_text().1;
        c.go(Move::LineEnd, false, &[]);
        assert_eq!(c.caret_in_text().1, y, "la fine resta sulla stessa riga");
        // Da una colonna lontana si risale comunque di una riga alla volta fino in cima.
        c.go(Move::End, false, &[]);
        let mut rows = 0;
        while c.caret_in_text().1 > 1.0 {
            let y = c.caret_in_text().1;
            c.go(Move::Up, false, &[]);
            assert!(c.caret_in_text().1 < y);
            rows += 1;
        }
        assert!(rows >= 2);
        c.place(field, 0.0, 0.0);
        assert_eq!(c.scroll, 0.0);
        c.press(11.0, 31.0, 1, false);
        assert_eq!(c.before_cursor(), "");
        assert!(c.drag(500.0, 500.0), "oltre il bordo continua a scorrere");
        assert_eq!(c.selected(), Some(c.text()));
        c.press(25.0, 35.0, 2, false);
        assert_eq!(c.selected().as_deref(), Some("parole"));
    }

    #[test]
    fn composizione_dell_ime_al_cursore() {
        let r = Renderer::new(96.0, "Consolas", 11.0).unwrap();
        let mut c = typed("ab");
        c.go(Move::Left, false, &[]);
        c.layout(&r, 300.0, 1.0, None);
        let x = c.caret_in_text().0;
        c.layout(&r, 300.0, 1.0, Some(Composing { text: "にほ", caret: 2 }));
        assert_eq!(c.text(), "ab", "finché non è confermato non è testo");
        assert!(c.caret_in_text().0 > x + 10.0);
        c.insert("日");
        c.layout(&r, 300.0, 1.0, None);
        assert_eq!(c.text(), "a日b");
    }

    #[test]
    fn sostituire_il_testo_e_un_solo_passo_di_annulla() {
        let mut c = typed("prima bozza");
        c.insert("\ncon riga");
        c.set_marks(vec![TextMark::new(0, 5, MarkStyle::Wave)]);
        c.set_text("pulito\ntutto");
        assert_eq!(c.text(), "pulito\ntutto");
        assert!(c.marks().is_empty(), "il testo nuovo non si porta i segni del vecchio");
        c.undo();
        assert_eq!(c.text(), "prima bozza\ncon riga", "un solo Ctrl+Z riporta tutto il testo di prima");
        c.redo();
        assert_eq!(c.text(), "pulito\ntutto");
    }

    #[test]
    fn andare_a_una_frase_sposta_il_cursore_senza_selezionare() {
        let mut c = typed("È già qui.");
        c.insert("\nInstalla zod");
        c.select_all();
        c.go_to_byte("È già qui.\n".len());
        assert_eq!((c.before_cursor(), c.selected()), ("", None));
        c.insert("X");
        assert_eq!(c.text(), "È già qui.\nXInstalla zod");
        // Fuori dal testo, o a metà di un carattere, resta dov'era.
        c.go_to_byte(1);
        c.go_to_byte(900);
        assert_eq!(c.before_cursor(), "X");
    }

    #[test]
    fn scrivere_accanto_a_un_nome_lascia_il_cursore_dov_era() {
        let mut c = typed("È keys.rs qui");
        assert!(c.insert_beside("È keys.rs".len(), " (`a`)"));
        assert_eq!((c.text().as_str(), c.before_cursor()), ("È keys.rs (`a`) qui", "È keys.rs (`a`) qui"));
        c.undo();
        assert_eq!(c.text(), "È keys.rs qui", "un passo solo");
        c.go(Move::Start, false, &[]);
        assert!(c.insert_beside("È keys.rs".len(), " (`a`)"));
        assert_eq!(c.before_cursor(), "");
        assert!(!c.insert_beside(1, "x") && !c.insert_beside(900, "x"));
    }

    #[test]
    fn il_testo_sostituito_puo_tenere_i_tratti_incollati() {
        let mut c = typed("prima");
        c.set_text_pasted("uno\npagina", &[4..10]);
        assert_eq!(c.pasted(), &[4..10]);
        c.undo();
        assert_eq!((c.text().as_str(), c.pasted().len()), ("prima", 0));
        c.redo();
        assert_eq!(c.pasted(), &[4..10]);
        c.set_text_pasted("a\rb", &[0..3]);
        assert!(c.pasted().is_empty(), "il campo ha cambiato il testo");
    }

    #[test]
    fn i_segni_seguono_le_modifiche_e_vanno_a_capo() {
        let r = Renderer::new(96.0, "Consolas", 11.0).unwrap();
        let mut c = typed("uno due tre");
        c.set_marks(vec![TextMark::new(8, 11, MarkStyle::Wave)]);
        c.go(Move::Start, false, &[]);
        c.insert("X ");
        assert_eq!((c.marks()[0].start, c.marks()[0].end), (10, 13), "inserire prima sposta il segno");
        c.go(Move::End, false, &[]);
        c.insert("!");
        assert_eq!((c.marks()[0].start, c.marks()[0].end), (10, 13), "inserire dopo non lo tocca");
        // Un segno che attraversa più righe di schermo si divide su quelle righe.
        let mut c = typed("parole che non stanno tutte su una riga sola del campo");
        let len = c.text().encode_utf16().count() as u32;
        c.set_marks(vec![TextMark::new(0, len, MarkStyle::Outline)]);
        c.layout(&r, 150.0, 1.0, None);
        let l = c.laid.as_ref().unwrap();
        let mut rows: Vec<i32> = range_rects(&l.text, 0, l.text_len).iter().map(|(_, y, _, _)| y.round() as i32).collect();
        rows.sort_unstable();
        rows.dedup();
        assert!(rows.len() >= 2, "il segno segue l'a capo del testo: {rows:?}");
    }

    #[test]
    fn i_tratti_incollati_seguono_modifiche_annulla_e_ripeti() {
        let mut c = Composer::default();
        c.insert_pasted("riga uno\nriga due");
        assert_eq!(c.pasted(), &[0..17]);
        // Scrivere prima sposta il tratto, annullare lo riporta.
        c.go(Move::Start, false, &[]);
        c.insert("X");
        assert_eq!(c.pasted(), &[1..18]);
        c.undo();
        assert_eq!(c.pasted(), &[0..17]);
        c.redo();
        assert_eq!(c.pasted(), &[1..18]);
        // Scrivere dopo non lo tocca.
        c.go(Move::End, false, &[]);
        c.insert("!");
        assert_eq!(c.pasted(), &[1..18]);
        // Riscrivere dentro il tratto: smette di contare come incollato; annullare lo riporta.
        c.go(Move::Start, false, &[]);
        c.go(Move::Right, false, &[]);
        c.go(Move::Right, false, &[]);
        c.insert("Z");
        assert!(c.pasted().is_empty());
        c.undo();
        assert_eq!(c.pasted(), &[1..18]);
    }

    #[test]
    fn annullare_e_ripetere_un_incolla_ne_riporta_il_tratto() {
        let mut c = Composer::default();
        c.insert_pasted("log\ndi prova");
        assert_eq!(c.pasted(), &[0..12]);
        c.undo();
        assert_eq!(c.text(), "");
        assert!(c.pasted().is_empty());
        c.redo();
        assert_eq!(c.text(), "log\ndi prova");
        assert_eq!(c.pasted(), &[0..12]);
        // Sostituire tutto il testo azzera i tratti; annullare li riporta.
        c.set_text("tutto scritto a mano");
        assert!(c.pasted().is_empty());
        c.undo();
        assert_eq!(c.pasted(), &[0..12]);
    }

    #[test]
    fn la_bozza_ripristinata_conta_come_scritta_a_mano() {
        let mut c = Composer::default();
        c.insert_pasted("incollato");
        let draft = c.text();
        let mut restored = Composer::default();
        restored.insert(&draft);
        assert_eq!(restored.text(), draft);
        assert!(restored.pasted().is_empty());
    }

    #[test]
    fn i_tratti_incollati_hanno_la_provenienza_delle_copie_di_spritzer() {
        use crate::entity::prompt::known::KnownKind;
        let mut c = Composer::default();
        let origin = Origin::Editor { path: "C:\\ws\\src\\a.rs".into(), start_line: 10, end_line: 12 };
        provenance::remember_copy(&mut c.copies, "fn a() {}\nfn b() {}".into(), origin.clone());
        c.insert_pasted("fn a() {}\r\nfn b() {}");
        let got = c.pasted_blocks(Path::new("C:\\ws"));
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].kind, KnownKind::Code);
        assert_eq!(got[0].reference.as_deref(), Some("src/a.rs:10-12"));
        assert_eq!(got[0].range, 0..19);
        // Su riga a metà la copia non è più una provenienza nota (righe intere).
        let mut inline = Composer::default();
        provenance::remember_copy(&mut inline.copies, "fn a() {}".into(), Origin::Terminal {
            pane: "pwsh".into(),
            command: Some("cargo test".into()),
            exit_code: Some(0),
        });
        inline.insert("vedi ");
        inline.insert_pasted("fn a() {}");
        assert_eq!(inline.pasted(), &[5..14]);
        assert!(inline.pasted_blocks(Path::new("C:\\ws")).is_empty());
        // Testo cambiato: non coincide più con la copia.
        let mut changed = Composer::default();
        provenance::remember_copy(&mut changed.copies, "fn a() {}".into(), origin.clone());
        changed.insert_pasted("fn a() {}!");
        assert!(changed.pasted_blocks(Path::new("C:\\ws")).is_empty());
    }

    #[test]
    fn onde_ortografia_separate_dai_segni_del_monaco_e_rimappate() {
        let mut c = typed("ciao carello");
        c.set_marks(vec![TextMark::new(0, 4, MarkStyle::Outline)]);
        c.set_spell_marks(vec![TextMark::new(5, 12, MarkStyle::Wave)]);
        c.go(Move::Start, false, &[]);
        c.insert("X ");
        assert_eq!((c.marks()[0].start, c.marks()[0].end), (2, 6));
        assert_eq!((c.spell_marks()[0].start, c.spell_marks()[0].end), (7, 14));
        c.clear_marks();
        assert!(c.marks().is_empty());
        assert_eq!((c.spell_marks()[0].start, c.spell_marks()[0].end), (7, 14), "togliere i segni del monaco non tocca l'ortografia");
        c.set_text("nuovo");
        assert!(c.marks().is_empty() && c.spell_marks().is_empty());
    }

    #[test]
    fn sostituire_un_tratto_di_byte_e_un_solo_annulla() {
        let mut c = typed("Città: carello e caza");
        c.insert("\nriga");
        assert!(c.replace_bytes(8..15, "carrello"));
        assert_eq!(c.text(), "Città: carrello e caza\nriga");
        assert!(!c.replace_bytes(8..16, "carrello"), "stesso testo: niente passo");
        c.undo();
        assert_eq!(c.text(), "Città: carello e caza\nriga", "un Ctrl+Z riporta com'era");
        c.redo();
        assert_eq!(c.text(), "Città: carrello e caza\nriga");
        assert!(!c.replace_bytes(5..6, "x"), "confine UTF-8 non valido");
    }

    #[test]
    fn offset_e_rettangolo_del_tratto() {
        let r = Renderer::new(96.0, "Consolas", 11.0).unwrap();
        let mut c = typed("Città carello");
        c.layout(&r, 400.0, 1.0, None);
        c.place(Rect::new(10.0, 20.0, 400.0, 100.0), 0.0, 0.0);
        let rect = c.range_rect_bytes(7..14).expect("zona della parola");
        assert!(rect.w > 0.0 && rect.h > 0.0);
        assert!(c.offset_at(rect.x + 1.0, rect.y + 1.0).is_some_and(|o| (6..13).contains(&o)));
        assert!(c.range_rect_bytes(4..5).is_none(), "fine dentro una lettera accentata");
    }
}
