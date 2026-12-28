//! Conversazione con un agente dentro un pane (#243): disposizione delle sue parti e disegno.
//!
//! Il pane si divide in fasce, calcolate solo da [`parts`]: il registro dei messaggi ([`log`], con
//! i blocchi in [`block`]), gli agenti richiamati ([`agents`]), le cose da fare (`todos`), la riga di stato ([`status`]), i messaggi in coda
//! ([`queue`]), la scheda di ciò che l'agente chiede ([`cards`]) e il campo per scrivere
//! ([`composer`]). Ogni parte tiene il proprio stato di vista e non conosce l'altra: si parlano
//! attraverso il modello ([`Conversation`]) e chi le possiede (`src/control/app/chat_glue.rs`). Il
//! mouse nella parte bassa è in [`input`].
//!
//! A ogni frame prima si dispone ([`View::layout`], che misura il testo con il `Renderer`), poi si
//! disegna ([`View::draw`], che non cambia nulla). Rotella, tasti e finestra dell'IME usano le
//! misure dell'ultima disposizione.

pub mod agent_form;
pub mod agents;
pub mod attach;
pub mod block;
pub mod cards;
pub mod composer;
mod copy;
mod delegate_card;
mod file_card;
pub mod input;
pub mod log;
pub mod new_chat;
pub mod options_bar;
pub mod picker;
pub mod popup;
mod plain;
pub mod queue;
mod spritz;
mod status;
mod steps;
mod subagent_card;
mod todos;
mod track;
pub mod usage;

use crate::boundary::platform::gfx::{Draw, Renderer};
use crate::entity::chat::options::Catalog;
use crate::entity::chat::{Conversation, Engine};
use crate::entity::geom::Rect;
use crate::entity::theme::Theme;

/// Larghezza massima della colonna di testo: righe più lunghe si leggono male.
pub const COLUMN_W: f32 = 700.0;
/// Margine ai lati della colonna.
pub const SIDE_PAD: f32 = 20.0;
/// Riga di stato sopra il campo.
pub const STATUS_H: f32 = 28.0;
/// Spazio sotto il campo.
pub const BOTTOM_PAD: f32 = 12.0;
/// Il campo occupa al massimo questa parte del pane.
const COMPOSER_MAX: f32 = 1.0 / 3.0;
/// Sotto questa altezza del pane il campo resta senza la riga degli strumenti.
const TOOLS_FROM: f32 = 200.0;
/// Sotto questa altezza del registro la riga di stato sparisce: prima si legge, poi si decora.
const LOG_MIN_H: f32 = 60.0;
/// Font dell'interfaccia (nome della famiglia per `Renderer::text_layout`).
const UI_FONT: &str = "Segoe UI";

/// Fasce del pane, dall'alto in basso.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Parts {
    /// Registro dei messaggi: largo quanto il pane, così la rotella e la barra valgono ovunque.
    pub log: Rect,
    /// Agenti richiamati (altezza 0 se non ce ne sono o non ci stanno).
    pub agents: Rect,
    /// Cose da fare dell'agente (altezza 0 se non ce ne sono o non ci stanno).
    pub todos: Rect,
    /// Riga di stato (altezza 0 se il pane è troppo basso).
    pub status: Rect,
    /// Messaggi in coda (altezza 0 se non ce ne sono o non ci stanno).
    pub queue: Rect,
    /// Scheda di ciò che l'agente chiede, con lo spazio sotto (altezza 0 se non chiede niente o se non
    /// ci sta).
    pub card: Rect,
    /// Campo per scrivere, riga degli strumenti compresa.
    pub composer: Rect,
    /// Riga degli strumenti in fondo al campo (altezza 0 se il pane è troppo basso).
    pub tools: Rect,
}

/// Altezze che le fasce vorrebbero.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Wanted {
    /// Campo, senza la riga degli strumenti.
    pub composer: f32,
    pub queue: f32,
    /// Scheda: intera e minima.
    pub card: (f32, f32),
    pub todos: f32,
    pub agents: f32,
}

/// Colonna di testo dentro `area`: centrata, larga al più [`COLUMN_W`].
pub fn column(area: Rect) -> Rect {
    let pad = SIDE_PAD.min(area.w * 0.05);
    let w = (area.w - 2.0 * pad).clamp(0.0, COLUMN_W);
    Rect::new(area.x + (area.w - w) / 2.0, area.y, w, area.h)
}

/// Divide il corpo del pane secondo le altezze volute. Tutte le misure restano dentro `body`, anche
/// in un pane minuscolo.
pub fn parts(body: Rect, wanted: Wanted) -> Parts {
    let col = column(body);
    let bottom = BOTTOM_PAD.min(body.h * 0.1);
    let room = (body.h - bottom).max(0.0);
    let tools = if body.h >= TOOLS_FROM { composer::TOOLS_H } else { 0.0 };
    let min = composer::MIN_H + tools;
    let limit = (body.h * COMPOSER_MAX).max(min).min(room);
    let field = (wanted.composer + tools).max(min).min(limit);
    let above = room - field;
    // L'agente è fermo finché l'utente non risponde: la scheda viene prima di tutto il resto, e prende
    // il posto della riga di stato.
    let card = cards::height(above, wanted.card);
    let status = if card == 0.0 && above >= STATUS_H + LOG_MIN_H { STATUS_H } else { 0.0 };
    // La coda prende solo righe intere e lascia al registro il suo minimo.
    let spare = (above - card - status - LOG_MIN_H).max(0.0);
    let queue = (wanted.queue.min(spare) / queue::STEP).floor() * queue::STEP;
    // Poi le cose da fare e gli agenti, anche loro a righe intere: un elenco aperto delle prime non
    // toglie ai secondi la loro riga.
    let rows = |h: f32, room: f32| (h.min(room) / steps::ROW_H).floor().max(0.0) * steps::ROW_H;
    let todos = rows(wanted.todos, spare - queue - wanted.agents.min(steps::ROW_H));
    let agents = rows(wanted.agents, spare - queue - todos);
    let log_h = above - card - status - queue - todos - agents;
    Parts {
        log: Rect::new(body.x, body.y, body.w, log_h),
        agents: Rect::new(col.x, body.y + log_h, col.w, agents),
        todos: Rect::new(col.x, body.y + log_h + agents, col.w, todos),
        status: Rect::new(col.x, body.y + log_h + agents + todos, col.w, status),
        queue: Rect::new(col.x, body.y + log_h + agents + todos + status, col.w, queue),
        card: Rect::new(col.x, body.y + above - card, col.w, card),
        composer: Rect::new(col.x, body.y + above, col.w, field),
        tools: Rect::new(col.x, body.y + above + field - tools, col.w, tools),
    }
}

/// Fasce di una conversazione che si legge soltanto: registro e riga di stato.
fn reading(body: Rect) -> Parts {
    let col = column(body);
    let status = if body.h >= STATUS_H + LOG_MIN_H { STATUS_H } else { 0.0 };
    let end = body.y + body.h - status;
    let none = Rect::new(col.x, body.y + body.h, col.w, 0.0);
    Parts { log: Rect::new(body.x, body.y, body.w, body.h - status), status: Rect::new(col.x, end, col.w, status), agents: none, todos: none, queue: none, card: none, composer: none, tools: none }
}

/// Millisecondi Unix, il tempo degli eventi.
fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

/// Stato di vista di una conversazione aperta in un pane.
#[derive(Default)]
pub struct View {
    pub log: log::Log,
    pub composer: composer::Composer,
    pub cards: cards::Cards,
    /// Menu `/` e `@` (#248).
    pub menu: popup::Menu,
    queue: queue::QueueView,
    pub options: options_bar::OptionsBar,
    /// Schermata «Nuova conversazione», al posto del registro finché non ci sono messaggi.
    pub start: new_chat::NewChat,
    todos: todos::TodoView,
    pub agents: agents::AgentsView,
    /// Un menu dell'app, una finestra o la ricerca prendono i tasti: non sono della scheda. Lo dice
    /// chi dispone (`src/control/app/chat_cards_glue.rs`).
    pub covered: bool,
    /// Si legge soltanto: niente campo per scrivere.
    pub read_only: bool,
    parts: Parts,
    /// Parte sotto il mouse, da evidenziare.
    hover: Option<input::Part>,
}

impl View {
    /// Dispone la conversazione nel corpo `body` del pane. `composing` è il testo in composizione
    /// dall'IME, se la tastiera è qui.
    pub fn layout(&mut self, r: &Renderer, body: Rect, conv: &Conversation, composing: Option<composer::Composing>) {
        let width = column(body).w;
        let zoom = self.log.scene.zoom(r);
        let typing = !self.composer.is_empty() || self.composer.editing().is_some() || composing.is_some();
        self.agents.update(conv);
        let wanted = Wanted {
            composer: self.composer.layout(r, width, zoom, composing),
            queue: queue::wanted(conv.queue().len()),
            card: self.cards.layout(r, width, zoom, conv),
            todos: self.todos.wanted(conv),
            agents: self.agents.wanted(),
        };
        self.parts = if self.read_only { reading(body) } else { parts(body, wanted) };
        self.composer.attached.warn = crate::entity::chat::commands::accepts_images(conv.options(), conv.model()) == Some(false);
        self.composer.place(self.parts.composer, self.parts.tools.h);
        let x = self.composer.caret().map_or(self.parts.composer.x, |c| c.x);
        self.menu.layout(body, self.parts.composer, x);
        self.queue.layout(r, self.parts.queue, conv);
        self.cards.place(self.parts.card, typing, self.keys_covered(), std::time::Instant::now());
        self.todos.layout(self.parts.todos, conv);
        self.agents.layout(r, self.parts.agents);
        // La domanda di fiducia sotto i messaggi toglie spazio al registro.
        self.parts.log = self.start.layout(r, self.parts.log);
        self.log.layout(r, self.parts.log, conv);
    }

    /// Tendine sotto il campo, dopo [`Self::layout`]: fra la matita e il pulsante. Sono le prime a
    /// cedere quando lo spazio manca.
    pub fn layout_options(&mut self, r: &Renderer, conv: &Conversation, engine: Engine, catalog: &Catalog) {
        let tools = self.parts.tools;
        let right = composer::button_rect(tools).x - composer::BUTTON_PAD;
        let pencil = composer::cleaner_rect(tools);
        let left = pencil.x + pencil.w + composer::BUTTON_PAD;
        self.options.layout(r, left, right, tools, conv, engine, catalog);
    }

    /// Fasce dell'ultima disposizione.
    pub fn parts(&self) -> Parts {
        self.parts
    }

    /// `Invio`, `Esc` e `Tab` sono del registro: c'è un punto scelto lì e il campo è vuoto.
    pub fn log_has_keys(&self) -> bool {
        self.log.has_focus() && !self.composer.has_content() && self.composer.editing().is_none()
    }

    /// Apre o chiude l'elenco delle cose da fare; `false` se la riga non c'è.
    pub fn toggle_todos(&mut self, conv: &Conversation) -> bool {
        self.todos.toggle(conv)
    }

    /// Chiude l'elenco delle cose da fare; `false` se era già chiuso.
    pub fn close_todos(&mut self) -> bool {
        self.todos.close()
    }

    /// Apre o chiude l'elenco degli agenti richiamati; `false` se la riga non c'è.
    pub fn toggle_agents(&mut self) -> bool {
        self.agents.toggle()
    }

    /// Chiude l'elenco degli agenti; `false` se era già chiuso.
    pub fn close_agents(&mut self) -> bool {
        self.agents.close()
    }

    /// Id della voce in posizione `i` dell'elenco disposto.
    pub fn agent_id(&self, i: usize) -> Option<crate::entity::chat::agents::AgentId> {
        self.agents.id(i)
    }

    pub fn draw(&self, d: &mut Draw, t: &Theme, engine: Engine, conv: &Conversation, focused: bool) {
        let p = &self.parts;
        if !self.start.full() {
            self.log.draw(d, t, p.log, engine, focused);
        }
        self.start.draw(d, t, focused);
        let over = match self.hover {
            Some(input::Part::Agents(part)) => Some(part),
            _ => None,
        };
        self.agents.draw(d, t, over, now_ms());
        self.todos.draw(d, t, conv, self.hover == Some(input::Part::Todos));
        status::draw(d, t, p.status, conv, self.composer.has_content(), now_ms());
        let hover = match self.hover {
            Some(input::Part::Queue(i, part)) => Some((i, part)),
            _ => None,
        };
        self.queue.draw(d, t, conv, hover);
        if self.read_only {
            return;
        }
        let act = match self.hover {
            Some(input::Part::Card(act)) => Some(act),
            _ => None,
        };
        self.cards.draw(d, t, conv, engine.name(), act);
        let option = match self.hover {
            Some(input::Part::Option(s)) => Some(s),
            _ => None,
        };
        self.composer.draw(d, t, p.composer, engine, conv, focused && !self.log_has_keys() && !self.start.form_active());
        self.options.draw(d, t, option);
        if self.composer.strip_h() > 0.0 {
            let over = match self.hover {
                Some(input::Part::Unattach(i)) => Some(i),
                _ => None,
            };
            self.composer.attached.draw(d, t, p.composer, over);
        }
        if p.tools.h > 0.0 {
            let over = matches!(self.hover, Some(input::Part::Button(_)));
            self.composer.draw_button(d, t, composer::button_rect(p.tools), conv, over);
            attach::draw_attach(d, t, attach::attach_rect(p.tools), self.hover == Some(input::Part::Attach));
            let over = self.hover == Some(input::Part::Cleaner);
            self.composer.draw_cleaner(d, t, composer::cleaner_rect(p.tools), over);
        }
        // Il menu sta sopra tutto il resto: si disegna per ultimo.
        if focused {
            let over = match self.hover {
                Some(input::Part::Menu(hit)) => Some(hit),
                _ => None,
            };
            self.menu.draw(d, t, over);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn inside(body: Rect, r: Rect) -> bool {
        let e = 0.01;
        r.w >= 0.0 && r.h >= 0.0 && r.x >= body.x - e && r.y >= body.y - e && r.x + r.w <= body.x + body.w + e && r.y + r.h <= body.y + body.h + e
    }

    fn wanted(composer: f32, queued: usize) -> Wanted {
        Wanted { composer, queue: queue::wanted(queued), ..Wanted::default() }
    }

    /// Graffetta, matita, tendine e pulsante, nell'ordine e senza sovrapporsi a ogni larghezza.
    #[test]
    fn la_riga_degli_strumenti_non_si_sovrappone() {
        use crate::entity::chat::options::Setting;
        let r = Renderer::new(96.0, "Consolas", 11.0).unwrap();
        let conv = Conversation::default();
        for w in [900.0, 420.0, 300.0, 220.0, 160.0, 90.0, 50.0, 20.0] {
            let mut v = View::default();
            v.layout(&r, Rect::new(0.0, 0.0, w, 600.0), &conv, None);
            v.layout_options(&r, &conv, Engine::Claude, &Catalog::default());
            let tools = v.parts().tools;
            let mut row = vec![attach::attach_rect(tools), composer::cleaner_rect(tools)];
            row.extend([Setting::Mode, Setting::Model, Setting::Effort].into_iter().filter_map(|s| v.options.rect(s)));
            row.push(composer::button_rect(tools));
            for pair in row.windows(2) {
                assert!(pair[0].x + pair[0].w <= pair[1].x + 0.01, "{w}: {row:?}");
            }
            if w >= 900.0 {
                assert!(row.len() >= 5 && row[0].w > 0.0 && row[1].w > 0.0, "{row:?}");
            }
        }
    }

    #[test]
    fn colonna_centrata_e_fasce_in_ordine() {
        let body = Rect::new(100.0, 50.0, 1100.0, 800.0);
        let p = parts(body, Wanted::default());
        assert_eq!((p.composer.x, p.composer.w), (300.0, COLUMN_W));
        assert_eq!((p.log.x, p.log.w), (100.0, 1100.0), "la rotella vale su tutto il pane");
        assert_eq!((p.composer.h, p.status.h, p.queue.h), (composer::MIN_H + composer::TOOLS_H, STATUS_H, 0.0));
        assert_eq!(p.log.y + p.log.h, p.status.y);
        assert_eq!(p.status.y + p.status.h, p.composer.y);
        assert_eq!(p.composer.y + p.composer.h, 850.0 - BOTTOM_PAD);
    }

    #[test]
    fn il_campo_cresce_fino_a_un_terzo() {
        let body = Rect::new(0.0, 0.0, 600.0, 600.0);
        assert_eq!(parts(body, wanted(120.0, 0)).composer.h, 120.0 + composer::TOOLS_H);
        assert_eq!(parts(body, wanted(5000.0, 0)).composer.h, 200.0);
    }

    #[test]
    fn la_coda_sta_fra_stato_e_campo() {
        let body = Rect::new(0.0, 0.0, 600.0, 600.0);
        let p = parts(body, wanted(0.0, 2));
        assert_eq!(p.queue.h, 2.0 * queue::STEP);
        assert_eq!((p.queue.y, p.composer.y), (p.status.y + p.status.h, p.queue.y + p.queue.h));
        assert_eq!(p.log.y + p.log.h, p.status.y);
        // In un pane basso ci stanno meno righe, sempre intere, e il registro resta leggibile.
        let p = parts(Rect::new(0.0, 0.0, 600.0, 210.0), wanted(0.0, 4));
        assert_eq!(p.queue.h, queue::STEP);
        assert!(p.log.h >= LOG_MIN_H);
        assert_eq!(parts(Rect::new(0.0, 0.0, 600.0, 160.0), wanted(0.0, 4)).tools.h, 0.0);
    }

    #[test]
    fn la_scheda_viene_prima_di_stato_e_coda() {
        let body = Rect::new(0.0, 0.0, 600.0, 600.0);
        let with = |full, min, queued| Wanted { card: (full, min), ..wanted(0.0, queued) };
        let p = parts(body, with(200.0, 150.0, 2));
        assert_eq!((p.card.h, p.status.h, p.queue.h), (200.0, 0.0, 2.0 * queue::STEP));
        assert_eq!((p.queue.y, p.card.y), (p.log.y + p.log.h, p.queue.y + p.queue.h));
        assert_eq!(p.card.y + p.card.h, p.composer.y);
        // Lunga: scorre e lascia vedere un po' di registro.
        let p = parts(body, with(5000.0, 150.0, 2));
        assert!(p.card.h > 350.0 && p.log.h >= LOG_MIN_H, "{p:?}");
        // Senza posto per il minimo non compare: torna la riga di stato.
        let p = parts(Rect::new(0.0, 0.0, 600.0, 210.0), with(300.0, 180.0, 0));
        assert_eq!((p.card.h, p.status.h), (0.0, STATUS_H));
        let p = parts(Rect::new(0.0, 0.0, 600.0, 260.0), with(300.0, 170.0, 3));
        assert!(p.card.h >= 170.0 && p.log.h >= 0.0 && p.queue.h == 0.0, "{p:?}");
    }

    #[test]
    fn le_cose_da_fare_stanno_sopra_lo_stato() {
        let body = Rect::new(0.0, 0.0, 600.0, 600.0);
        let p = parts(body, Wanted { todos: 3.0 * steps::ROW_H, ..Wanted::default() });
        assert_eq!(p.todos.h, 3.0 * steps::ROW_H);
        assert_eq!((p.log.y + p.log.h, p.todos.y + p.todos.h), (p.todos.y, p.status.y));
        // In un pane basso solo righe intere, e il registro resta leggibile.
        let body = Rect::new(0.0, 0.0, 600.0, 210.0);
        let p = parts(body, Wanted { todos: 9.0 * steps::ROW_H, ..Wanted::default() });
        assert_eq!(p.todos.h % steps::ROW_H, 0.0);
        assert!(p.log.h >= LOG_MIN_H && inside(body, p.todos));
    }

    #[test]
    fn gli_agenti_stanno_sopra_le_cose_da_fare() {
        let body = Rect::new(0.0, 0.0, 600.0, 600.0);
        let p = parts(body, Wanted { todos: steps::ROW_H, agents: 3.0 * steps::ROW_H, ..Wanted::default() });
        assert_eq!((p.agents.h, p.todos.h), (3.0 * steps::ROW_H, steps::ROW_H));
        assert_eq!((p.log.y + p.log.h, p.agents.y + p.agents.h, p.todos.y + p.todos.h), (p.agents.y, p.todos.y, p.status.y));
        // In un pane basso un elenco lungo di cose da fare lascia agli agenti la loro riga.
        let body = Rect::new(0.0, 0.0, 600.0, 300.0);
        let p = parts(body, Wanted { todos: 9.0 * steps::ROW_H, agents: steps::ROW_H, ..Wanted::default() });
        assert_eq!(p.agents.h, steps::ROW_H);
        assert!(p.log.h >= LOG_MIN_H && inside(body, p.agents));
    }

    #[test]
    fn un_pane_minuscolo_non_esce_dai_bordi() {
        for (w, h) in [(0.0, 0.0), (10.0, 8.0), (40.0, 30.0), (120.0, 90.0), (300.0, 140.0)] {
            let body = Rect::new(7.0, 9.0, w, h);
            let p = parts(body, Wanted { todos: 90.0, agents: 90.0, ..wanted(400.0, 3) });
            assert!(inside(body, p.agents) && inside(body, p.todos) && inside(body, p.log) && inside(body, p.status) && inside(body, p.queue) && inside(body, p.composer) && inside(body, p.tools), "{w}x{h}: {p:?}");
        }
        assert_eq!(parts(Rect::new(0.0, 0.0, 300.0, 90.0), Wanted::default()).status.h, 0.0);
    }
}
