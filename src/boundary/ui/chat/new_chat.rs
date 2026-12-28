//! Schermata «Nuova conversazione» (#253), al posto del registro finché non c'è nessun messaggio:
//! scelta dell'agente, fiducia nella cartella, modello e ragionamento iniziali, ultime
//! conversazioni. Mockup: stato «Nuova» di `docs/studi/estetica/chat-agenti.html`.
//!
//! La vista riceve i dati già pronti ([`Data`]) e dice che cosa è stato premuto ([`Target`]): le
//! azioni sono in `src/control/app/new_chat_glue.rs`. Si scorre con la rotella; `Tab` e
//! `Shift+Tab` passano da un punto all'altro e `Invio` lo preme.

mod project_agents;

pub use project_agents::{Panel, ProjectTarget, Row};

use super::agent_form::AgentForm;
use super::column;
use crate::boundary::platform::gfx::{Draw, Renderer, TextLayout, hex};
use crate::boundary::ui::icons::Icon;
use crate::boundary::ui::widgets::{self, Style};
use crate::entity::chat::Engine;
use crate::entity::chat::options::Setting;
use crate::entity::geom::Rect;
use crate::entity::i18n::{fill, tr};
use crate::entity::style::{self, RADIUS_CONTROL, glyph, tones};
use crate::entity::theme::Theme;

const UI_FONT: &str = "Segoe UI";
const TITLE: f32 = 18.0;
const BODY: f32 = 13.0;
const SMALL: f32 = 12.0;
const ROW_H: f32 = 36.0;
const RECENT_H: f32 = 32.0;
const BUTTON_H: f32 = 28.0;
const GAP: f32 = 8.0;
const SECTION_GAP: f32 = 24.0;
const TOP: f32 = 24.0;
const WHEEL: f32 = 48.0;
const PAD: f32 = 12.0;
/// Interruttore di un agente del progetto; nome, obiettivo e pulsanti cominciano dopo.
const SWITCH_W: f32 = 32.0;

/// L'agente è installato su questo computer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Installed {
    /// Il rilevamento non è ancora finito.
    #[default]
    Checking,
    Yes,
    No,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Agent {
    pub engine: Engine,
    pub selected: bool,
    pub installed: Installed,
}

/// Fiducia nella cartella.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Trust {
    #[default]
    Unasked,
    Yes,
    No,
    /// Il percorso non si può controllare: nessun agente può partire qui.
    Unverifiable,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Recent {
    pub title: String,
    pub age: String,
}

/// Ciò che la schermata mostra.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Data {
    /// Solo la domanda di fiducia, sotto i messaggi di una conversazione già cominciata.
    pub banner: bool,
    /// Nome della cartella, per il titolo.
    pub folder: String,
    pub path: String,
    pub agents: Vec<Agent>,
    pub trust: Trust,
    /// Nome del modello iniziale.
    pub model: String,
    /// Nome del livello di ragionamento; `None` se il modello non ne ha.
    pub effort: Option<String>,
    /// Avviso sul modello dell'ultima chat.
    pub notice: Option<String>,
    pub recent: Vec<Recent>,
    /// Agenti del progetto (#260), solo in una cartella fidata.
    pub project: Panel,
}

/// Punto da premere.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    Agent(Engine),
    Trust(bool),
    Setting(Setting),
    Recent(usize),
    Project(ProjectTarget),
}

enum Kind {
    Text { layout: TextLayout, color: Color },
    Label { text: String, size: f32, semibold: bool, color: Color },
    Box,
    Button { label: String, style: Style },
    Dropdown { label: String },
    Agent { engine: Engine, selected: bool, installed: Installed },
    Recent { title: String, age: String },
    /// Intestazione di un agente del progetto, con il suo interruttore.
    Switch { name: String, detail: String, on: bool },
}

/// Colore del tema, risolto al disegno.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Color {
    Fg,
    Muted,
    Warn,
}

struct Item {
    /// Zona relativa all'inizio del contenuto (in alto a sinistra del pane).
    rect: Rect,
    target: Option<Target>,
    kind: Kind,
}

/// Vista della schermata in un pane.
#[derive(Default)]
pub struct NewChat {
    data: Option<Data>,
    items: Vec<Item>,
    area: Rect,
    scroll: f32,
    max_scroll: f32,
    focus: Option<Target>,
    hover: Option<Target>,
    /// Tendina premuta qui: l'elenco si apre accanto a lei e non a quella sotto il campo.
    anchor: Option<Setting>,
    /// Modulo di un agente del progetto, al posto della schermata.
    pub form: Option<Box<AgentForm>>,
}

/// Disposizione in costruzione.
struct Column<'a> {
    r: &'a Renderer,
    x: f32,
    w: f32,
    y: f32,
    items: Vec<Item>,
}

impl Column<'_> {
    fn push(&mut self, rect: Rect, target: Option<Target>, kind: Kind) {
        self.items.push(Item { rect, target, kind });
    }

    /// Paragrafo che va a capo, rientrato di `indent`.
    fn text(&mut self, text: &str, size: f32, bold: bool, color: Color, indent: f32) {
        let w = (self.w - 2.0 * indent).max(1.0);
        if let Some((layout, h)) = self.r.text_layout(text, UI_FONT, size, bold, w, true, &[]) {
            self.push(Rect::new(self.x + indent, self.y, w, h), None, Kind::Text { layout, color });
            self.y += h;
        }
    }

    /// Riga a tutta larghezza.
    fn row(&mut self, h: f32, target: Option<Target>, kind: Kind) {
        self.push(Rect::new(self.x, self.y, self.w, h), target, kind);
        self.y += h;
    }

    fn heading(&mut self, text: &str) {
        self.y += SECTION_GAP;
        self.row(18.0, None, Kind::Label { text: text.to_string(), size: SMALL, semibold: true, color: Color::Muted });
        self.y += 4.0;
    }

    /// Pulsanti o tendine in fila, a capo se non ci stanno.
    fn inline(&mut self, indent: f32, list: Vec<(Target, Kind, f32)>) {
        let (start, end) = (self.x + indent, self.x + self.w - indent);
        let mut x = start;
        for (target, kind, natural) in list {
            let w = natural.min(end - start).max(0.0);
            if x > start && x + w > end {
                x = start;
                self.y += BUTTON_H + GAP;
            }
            self.push(Rect::new(x, self.y, w, BUTTON_H), Some(target), kind);
            x += w + GAP;
        }
        self.y += BUTTON_H;
    }

    fn button(&self, label: &str, style: Style, target: Target) -> (Target, Kind, f32) {
        let w = self.r.ui_text_width_as(label, style::FONT_BODY, true) + 28.0;
        (target, Kind::Button { label: label.to_string(), style }, w)
    }

    fn dropdown(&self, label: String, setting: Setting) -> (Target, Kind, f32) {
        let w = self.r.ui_text_width_as(&label, SMALL, false) + 2.0 * PAD + style::CHEVRON_SIZE + 6.0;
        (Target::Setting(setting), Kind::Dropdown { label }, w)
    }

    fn trust(&mut self, trust: Trust, path: &str, gap: f32) {
        if trust == Trust::Yes {
            return;
        }
        self.y += gap;
        let (top, at) = (self.y, self.items.len());
        self.y += PAD;
        let title = match trust {
            Trust::Unasked => tr("Ti fidi di questa cartella?"),
            Trust::No => tr("Hai scelto di non fidarti di questa cartella"),
            _ => tr("Non riesco a verificare questa cartella"),
        };
        self.text(title, BODY, true, Color::Fg, PAD);
        self.y += 4.0;
        self.text(path, SMALL, false, Color::Muted, PAD);
        self.y += GAP;
        let why = match trust {
            Trust::Unverifiable => tr("Il percorso non esiste o non si può controllare: qui nessun agente può partire."),
            _ => tr("Gli agenti avviati da Spritzer non fanno la loro domanda di fiducia. Se dici di sì, il progetto può far eseguire comandi sul tuo computer: gli hook (partono da soli, per esempio a ogni messaggio) e i server MCP (programmi che danno altri strumenti all'agente), scritti nei file di questa cartella e di quelle che la contengono. Rispondi di sì solo se sai da dove viene il progetto. La risposta vale solo per questa cartella."),
        };
        self.text(why, SMALL, false, Color::Fg, PAD);
        if trust != Trust::Unverifiable {
            self.y += PAD;
            let mut buttons = vec![self.button(tr("Sì, mi fido"), Style::Primary, Target::Trust(true))];
            if trust == Trust::Unasked {
                buttons.push(self.button(tr("No"), Style::Normal, Target::Trust(false)));
            }
            self.inline(PAD, buttons);
        }
        self.y += PAD;
        let rect = Rect::new(self.x, top, self.w, self.y - top);
        self.items.insert(at, Item { rect, target: None, kind: Kind::Box });
    }
}

/// Comando per installare l'agente, se si conosce.
fn install_command(engine: Engine) -> Option<&'static str> {
    match engine {
        Engine::Claude => Some(tr("Per installare Claude Code, in PowerShell: irm https://claude.ai/install.ps1 | iex — poi riavvia Spritzer.")),
        Engine::Codex => Some(tr("Per installare Codex, in PowerShell: npm install -g @openai/codex — poi riavvia Spritzer.")),
        Engine::Copilot => Some(tr("Per installare GitHub Copilot, in PowerShell: npm install -g @github/copilot — poi riavvia Spritzer.")),
        Engine::Opencode => Some(tr("Per installare opencode, in PowerShell: npm install -g @opencode/cli — poi riavvia Spritzer.")),
        _ => None,
    }
}

/// Avviso di installazione per l'agente scelto, se non c'è.
fn install_hint(data: &Data) -> Option<&'static str> {
    let agent = data.agents.iter().find(|a| a.selected && a.installed == Installed::No)?;
    install_command(agent.engine)
}

/// Dispone il contenuto in una colonna larga `w` che comincia a `x`; restituisce l'altezza.
fn build(r: &Renderer, x: f32, w: f32, data: &Data) -> (Vec<Item>, f32) {
    let mut c = Column { r, x, w, y: TOP, items: Vec::new() };
    if data.banner {
        c.y = 0.0;
        c.trust(data.trust, &data.path, GAP);
        let height = c.y + GAP;
        return (c.items, height);
    }
    c.text(&fill("Con chi vuoi parlare in {}?", &[&data.folder]), TITLE, true, Color::Fg, 0.0);
    c.y += PAD;
    for a in &data.agents {
        let kind = Kind::Agent { engine: a.engine, selected: a.selected, installed: a.installed };
        c.row(ROW_H, Some(Target::Agent(a.engine)), kind);
        c.y += 4.0;
    }
    if let Some(hint) = install_hint(data) {
        c.y += 4.0;
        c.text(hint, SMALL, false, Color::Warn, 0.0);
    }
    c.trust(data.trust, &data.path, SECTION_GAP);
    if let Some(notice) = &data.notice {
        c.y += PAD;
        c.text(notice, SMALL, false, Color::Warn, 0.0);
    }
    if data.trust == Trust::Yes {
        c.heading(tr("Modello iniziale"));
        let mut list = vec![c.dropdown(data.model.clone(), Setting::Model)];
        if let Some(effort) = &data.effort {
            list.push(c.dropdown(effort.clone(), Setting::Effort));
        }
        c.inline(0.0, list);
        c.project(&data.project);
    }
    if !data.recent.is_empty() {
        c.heading(tr("Ultime conversazioni"));
        for (i, s) in data.recent.iter().enumerate() {
            c.row(RECENT_H, Some(Target::Recent(i)), Kind::Recent { title: s.title.clone(), age: s.age.clone() });
        }
    }
    let height = c.y + PAD;
    (c.items, height)
}

impl NewChat {
    /// La schermata è a vista (ha i dati): prende il posto del registro.
    pub fn shown(&self) -> bool {
        self.data.is_some()
    }

    /// Dati da mostrare; `None` la nasconde.
    pub fn set(&mut self, data: Option<Data>) {
        if data.is_none() {
            *self = Self::default();
        }
        self.data = data;
    }

    /// La schermata intera è a vista: il registro non si disegna.
    pub fn full(&self) -> bool {
        self.data.as_ref().is_some_and(|d| !d.banner)
    }

    /// Dispone la schermata in `log` (la fascia del registro) e restituisce ciò che resta al
    /// registro: la domanda sotto i messaggi ne prende il fondo.
    pub fn layout(&mut self, r: &Renderer, log: Rect) -> Rect {
        self.area = log;
        let Some(data) = &self.data else { return log };
        if let Some(form) = &mut self.form {
            form.layout(r, log);
            return log;
        }
        let banner = data.banner;
        let col = column(log);
        let (items, height) = build(r, col.x - log.x, col.w, data);
        self.items = items;
        let mut rest = log;
        if banner {
            let h = height.min(log.h);
            self.area = Rect::new(log.x, log.y + log.h - h, log.w, h);
            rest.h = log.h - h;
        }
        let area = self.area;
        self.max_scroll = (height - area.h).max(0.0);
        self.scroll = self.scroll.clamp(0.0, self.max_scroll);
        if self.focus.is_some_and(|f| !self.items.iter().any(|i| i.target == Some(f))) {
            self.focus = None;
        }
        rest
    }

    fn screen(&self, r: Rect) -> Rect {
        Rect::new(self.area.x + r.x, self.area.y + r.y - self.scroll, r.w, r.h)
    }

    /// Punto da premere sotto il mouse, con la sua zona.
    pub fn at(&self, x: f32, y: f32) -> Option<(Target, Rect)> {
        if !self.shown() || !self.area.contains(x, y) {
            return None;
        }
        if self.form.is_some() {
            return Some((Target::Project(ProjectTarget::Form), self.area));
        }
        self.items.iter().filter_map(|i| i.target.map(|t| (t, self.screen(i.rect)))).find(|(_, r)| r.contains(x, y))
    }

    /// Rotella; `true` se è cambiato qualcosa.
    pub fn scroll_by(&mut self, delta: i32) -> bool {
        if let Some(form) = &mut self.form {
            form.wheel(delta);
            return true;
        }
        let to = (self.scroll - delta as f32 / 120.0 * WHEEL).clamp(0.0, self.max_scroll);
        std::mem::replace(&mut self.scroll, to) != to
    }

    pub fn contains(&self, x: f32, y: f32) -> bool {
        self.shown() && self.area.contains(x, y)
    }

    /// Il modulo di un agente è aperto e ha la tastiera.
    pub fn form_active(&self) -> bool {
        self.form.as_ref().is_some_and(|f| f.active)
    }

    pub fn set_hover(&mut self, hover: Option<Target>) {
        self.hover = hover;
    }

    pub fn focus(&self) -> Option<Target> {
        self.focus
    }

    /// `Tab`: il punto dopo (o prima), in giro; la schermata scorre fino a mostrarlo.
    pub fn step_focus(&mut self, back: bool) {
        let targets: Vec<(Target, Rect)> = self.items.iter().filter_map(|i| Some((i.target?, i.rect))).collect();
        let n = targets.len();
        if n == 0 {
            return;
        }
        let now = self.focus.and_then(|f| targets.iter().position(|(t, _)| *t == f));
        let next = match now {
            Some(i) => (i + if back { n - 1 } else { 1 }) % n,
            None if back => n - 1,
            None => 0,
        };
        let (target, r) = targets[next];
        self.focus = Some(target);
        self.scroll = self.scroll.min(r.y - GAP).max(r.y + r.h + GAP - self.area.h).clamp(0.0, self.max_scroll);
    }

    /// Toglie il punto scelto con la tastiera; `true` se c'era.
    pub fn blur(&mut self) -> bool {
        self.focus.take().is_some()
    }

    /// La tendina `setting` è stata premuta qui (`true`) o sotto il campo.
    pub fn set_anchor(&mut self, setting: Option<Setting>) {
        self.anchor = setting;
    }

    /// Zona della tendina premuta qui, se è `setting`.
    pub fn anchor(&self, setting: Setting) -> Option<Rect> {
        if self.anchor != Some(setting) {
            return None;
        }
        self.items.iter().find(|i| i.target == Some(Target::Setting(setting))).map(|i| self.screen(i.rect))
    }

    pub fn draw(&self, d: &mut Draw, t: &Theme, focused: bool) {
        if !self.shown() {
            return;
        }
        let o = tones(t);
        let color = |c: Color| hex(match c {
            Color::Fg => t.fg,
            Color::Muted => crate::entity::style::secondary(t),
            Color::Warn => t.warn,
        });
        let a = self.area;
        if let Some(form) = &self.form {
            form.draw(d, t, focused);
            return;
        }
        d.push_clip(a.x, a.y, a.w, a.h);
        for item in &self.items {
            let r = self.screen(item.rect);
            if r.y + r.h < a.y || r.y > a.y + a.h {
                continue;
            }
            let hover = item.target.is_some() && self.hover == item.target;
            let ring = focused && item.target.is_some() && self.focus == item.target;
            match &item.kind {
                Kind::Text { layout, color: c } => d.layout(layout, r.x, r.y, color(*c)),
                Kind::Label { text, size, semibold, color: c } => d.ui_text_sized(text, r.x, r.y, r.w, r.h, color(*c), *size, *semibold),
                Kind::Box => {
                    d.fill_round(r.x, r.y, r.w, r.h, RADIUS_CONTROL, hex(o.pane));
                    d.outline_round(r.x, r.y, r.w, r.h, RADIUS_CONTROL, hex(o.border_strong), 1.0);
                }
                Kind::Button { label, style } => widgets::draw_button(d, t, r, label, *style, true, hover, ring),
                Kind::Dropdown { label } => {
                    widgets::field_box(d, t, r, widgets::FieldLook { focused: ring, hover, error: false });
                    d.ui_text_sized(label, r.x + PAD, r.y, (r.w - 2.0 * PAD - style::CHEVRON_SIZE).max(0.0), r.h, hex(t.fg), SMALL, false);
                    d.glyph(glyph::CHEVRON_DOWN, r.x + r.w - PAD - style::CHEVRON_SIZE, r.y, style::CHEVRON_SIZE, r.h, style::CHEVRON_SIZE, hex(t.muted));
                }
                Kind::Agent { engine, selected, installed } => {
                    if hover {
                        d.fill_round(r.x, r.y, r.w, r.h, RADIUS_CONTROL, hex(o.hover_pane));
                    }
                    let border = if *selected || ring { t.accent } else { o.border_strong };
                    d.outline_round(r.x, r.y, r.w, r.h, RADIUS_CONTROL, hex(border), if ring { 2.0 } else { 1.0 });
                    let (cx, cy) = (r.x + PAD + 6.0, r.y + r.h / 2.0);
                    d.ellipse(cx, cy, 6.0, 6.0, hex(border), Some(1.0));
                    if *selected {
                        d.ellipse(cx, cy, 3.0, 3.0, hex(t.accent), None);
                    }
                    icon(*engine).draw(d, t, r.x + PAD + 22.0, r.y + (r.h - 18.0) / 2.0, 18.0, 1.0);
                    let name_x = r.x + PAD + 48.0;
                    d.ui_text_sized(engine.name(), name_x, r.y, (r.w - 48.0 - 2.0 * PAD).max(0.0), r.h, hex(t.fg), BODY, true);
                    let (status, c) = match installed {
                        Installed::Checking => ("", Color::Muted),
                        Installed::Yes => (tr("installato"), Color::Muted),
                        Installed::No => (tr("non installato"), Color::Warn),
                    };
                    let w = d.r.ui_text_width_as(status, SMALL, false);
                    if r.w > w + 200.0 {
                        d.ui_text_sized(status, r.x + r.w - PAD - w, r.y, w + 2.0, r.h, color(c), SMALL, false);
                    }
                }
                Kind::Switch { name, detail, on } => {
                    if hover || ring {
                        d.fill_round(r.x, r.y, r.w, r.h, RADIUS_CONTROL, hex(o.hover_pane));
                    }
                    if ring {
                        d.outline_round(r.x, r.y, r.w, r.h, RADIUS_CONTROL, hex(t.accent), 1.0);
                    }
                    let (w, h) = (SWITCH_W, 18.0);
                    let (x, y) = (r.x + GAP, r.y + (r.h - h) / 2.0);
                    let color = if *on { t.accent } else { o.border_strong };
                    d.outline_round(x, y, w, h, h / 2.0, hex(color), 1.0);
                    if *on {
                        d.fill_round(x, y, w, h, h / 2.0, hex(t.accent));
                    }
                    let knob = if *on { x + w - h / 2.0 } else { x + h / 2.0 };
                    d.ellipse(knob, y + h / 2.0, 6.0, 6.0, hex(if *on { t.bg } else { o.border_strong }), None);
                    let name_x = x + w + PAD;
                    let name_w = d.r.ui_text_width_as(name, BODY, true) + 2.0;
                    d.ui_text_sized(name, name_x, r.y, name_w, r.h, hex(t.fg), BODY, true);
                    let detail_x = name_x + name_w + GAP;
                    d.ui_text_sized(detail, detail_x, r.y, (r.x + r.w - detail_x).max(0.0), r.h, hex(crate::entity::style::secondary(t)), SMALL, false);
                }
                Kind::Recent { title, age } => {
                    if hover || ring {
                        d.fill_round(r.x, r.y, r.w, r.h, RADIUS_CONTROL, hex(o.hover_pane));
                    }
                    if ring {
                        d.outline_round(r.x, r.y, r.w, r.h, RADIUS_CONTROL, hex(t.accent), 1.0);
                    }
                    let w = d.r.ui_text_width_as(age, SMALL, false);
                    let title_w = (r.w - w - 3.0 * GAP).max(0.0);
                    d.push_clip(r.x + GAP, r.y.max(a.y), title_w, r.h);
                    d.ui_text_sized(title, r.x + GAP, r.y, title_w + 400.0, r.h, hex(t.fg), BODY, false);
                    d.pop_clip();
                    d.ui_text_sized(age, r.x + r.w - GAP - w, r.y, w + 2.0, r.h, hex(crate::entity::style::secondary(t)), SMALL, false);
                }
            }
        }
        d.pop_clip();
    }
}

fn icon(engine: Engine) -> Icon {
    match engine {
        Engine::Claude => Icon::Claude,
        Engine::Codex => Icon::Codex,
        Engine::Copilot => Icon::Copilot,
        Engine::Opencode => Icon::OpenCode,
        Engine::Antigravity => Icon::Antigravity,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn data(trust: Trust) -> Data {
        Data {
            banner: false,
            folder: "acme".into(),
            path: r"W:\acme".into(),
            agents: vec![Agent { engine: Engine::Claude, selected: true, installed: Installed::Yes }],
            trust,
            model: "Grande".into(),
            effort: Some("high".into()),
            notice: None,
            recent: vec![Recent { title: "Carrello".into(), age: "5 min".into() }],
            project: Panel::default(),
        }
    }

    fn view(trust: Trust, area: Rect) -> NewChat {
        let r = Renderer::new(96.0, "Consolas", 11.0).unwrap();
        let mut v = NewChat::default();
        v.set(Some(data(trust)));
        v.layout(&r, area);
        v
    }

    fn targets(v: &NewChat) -> Vec<Target> {
        v.items.iter().filter_map(|i| i.target).collect()
    }

    #[test]
    fn punti_secondo_la_fiducia() {
        let area = Rect::new(0.0, 0.0, 740.0, 900.0);
        let agent = Target::Agent(Engine::Claude);
        assert_eq!(targets(&view(Trust::Unasked, area)), [agent, Target::Trust(true), Target::Trust(false), Target::Recent(0)]);
        assert_eq!(targets(&view(Trust::No, area)), [agent, Target::Trust(true), Target::Recent(0)], "si può cambiare idea");
        assert_eq!(
            targets(&view(Trust::Yes, area)),
            [agent, Target::Setting(Setting::Model), Target::Setting(Setting::Effort), Target::Project(ProjectTarget::Add), Target::Recent(0)]
        );
        assert_eq!(targets(&view(Trust::Unverifiable, area)), [agent, Target::Recent(0)]);
    }

    #[test]
    fn ogni_agente_ha_il_suo_comando_di_installazione() {
        let claude = install_command(Engine::Claude).unwrap();
        assert!(claude.contains("claude.ai/install.ps1"), "{claude}");
        let codex = install_command(Engine::Codex).unwrap();
        assert!(codex.contains("npm install -g @openai/codex"), "{codex}");
        let opencode = install_command(Engine::Opencode).unwrap();
        assert!(opencode.contains("npm install -g @opencode/cli"), "{opencode}");
        let copilot = install_command(Engine::Copilot).unwrap();
        assert!(copilot.contains("npm install -g @github/copilot"), "{copilot}");
        assert_eq!(install_command(Engine::Antigravity), None);
        assert_eq!(icon(Engine::Antigravity), Icon::Antigravity);
        assert_eq!(icon(Engine::Opencode), Icon::OpenCode);
        let mut d = data(Trust::Yes);
        d.agents = vec![
            Agent { engine: Engine::Claude, selected: false, installed: Installed::Yes },
            Agent { engine: Engine::Codex, selected: true, installed: Installed::No },
        ];
        assert_eq!(install_hint(&d), Some(codex));
        d.agents[1].installed = Installed::Yes;
        assert_eq!(install_hint(&d), None);
        d.agents[1] = Agent { engine: Engine::Codex, selected: false, installed: Installed::No };
        assert_eq!(install_hint(&d), None, "solo l'agente scelto mostra l'avviso");
    }

    #[test]
    fn la_domanda_sotto_i_messaggi_lascia_il_resto_al_registro() {
        let r = Renderer::new(96.0, "Consolas", 11.0).unwrap();
        let log = Rect::new(0.0, 0.0, 740.0, 900.0);
        let mut v = NewChat::default();
        v.set(Some(Data { banner: true, ..data(Trust::Unasked) }));
        let rest = v.layout(&r, log);
        assert!(!v.full() && v.shown());
        assert!(rest.h > 0.0 && rest.h < log.h && v.area.y == rest.y + rest.h && v.area.h == log.h - rest.h);
        assert_eq!(targets(&v), [Target::Trust(true), Target::Trust(false)]);
        v.set(None);
        assert_eq!(v.layout(&r, log), log);
    }

    #[test]
    fn mouse_tastiera_e_scorrimento() {
        let mut v = view(Trust::Unasked, Rect::new(10.0, 20.0, 500.0, 120.0));
        let (target, r) = v.items.iter().find_map(|i| i.target.map(|t| (t, v.screen(i.rect)))).unwrap();
        assert_eq!(v.at(r.x + 2.0, r.y + 2.0).map(|(t, _)| t), Some(target));
        assert_eq!(v.at(r.x + 2.0, 5000.0), None, "fuori dalla fascia");
        assert!(v.max_scroll > 0.0 && v.scroll_by(-120) && !v.scroll_by(0));
        assert_eq!(v.focus(), None, "nessun punto scelto in partenza: Invio non risponde da solo");
        v.step_focus(true);
        assert_eq!(v.focus(), Some(Target::Recent(0)));
        v.step_focus(false);
        assert_eq!(v.focus(), Some(Target::Agent(Engine::Claude)));
        assert!(v.blur() && !v.blur());
        v.set(None);
        assert!(!v.shown() && v.at(r.x + 2.0, r.y + 2.0).is_none());
    }
}
