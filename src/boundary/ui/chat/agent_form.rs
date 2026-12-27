//! Modulo per aggiungere o modificare un agente del progetto (#260): prende il posto della
//! schermata «Nuova conversazione». È il modulo comune (`boundary::ui::form`): qui i campi e i
//! valori, in `src/control/app/project_agents_glue.rs` liste e salvataggio.

use crate::boundary::platform::gfx::{Draw, Renderer};
use crate::boundary::ui::form::{self, Act, Button, Field, FormState, Item, Kind, Layout, Part, Style, Tone};
use crate::entity::chat::Engine;
use crate::entity::chat::project_agents::{ProjectAgent, engine_from, engine_id};
use crate::entity::geom::Rect;
use crate::entity::i18n::tr;
use crate::entity::style;
use crate::entity::theme::Theme;

pub const NAME: form::Id = 1;
pub const ENGINE: form::Id = 2;
pub const MODEL: form::Id = 3;
pub const EFFORT: form::Id = 4;
pub const GOAL: form::Id = 5;
const SAVE: form::Id = 10;
const CANCEL: form::Id = 11;
const ENGINES: [Engine; 5] = [Engine::Claude, Engine::Codex, Engine::Copilot, Engine::Opencode, Engine::Antigravity];

/// Valori scritti nel modulo.
#[derive(Clone, Debug, PartialEq)]
pub struct Values {
    pub name: String,
    pub engine: Engine,
    pub model: String,
    pub effort: String,
    pub goal: String,
    /// Ciò che l'agente aveva prima, se si sta modificando.
    was: Option<ProjectAgent>,
}

impl Values {
    pub fn new(was: Option<ProjectAgent>) -> Self {
        let a = was.as_ref();
        Values {
            name: a.map(|a| a.name.clone()).unwrap_or_default(),
            engine: a.map_or(Engine::Claude, |a| a.engine),
            model: a.and_then(|a| a.model.clone()).unwrap_or_default(),
            effort: a.and_then(|a| a.effort.clone()).unwrap_or_default(),
            goal: a.map(|a| a.goal.clone()).unwrap_or_default(),
            was,
        }
    }

    pub fn agent(&self) -> ProjectAgent {
        let some = |s: &str| Some(s.trim().to_string()).filter(|s| !s.is_empty());
        // Un obiettivo su più righe, scritto a mano, resta com'è se non è stato toccato.
        let goal = self.was.as_ref().map(|a| &a.goal).filter(|g| **g == self.goal);
        ProjectAgent {
            name: self.name.trim().to_string(),
            engine: self.engine,
            model: some(&self.model),
            effort: some(&self.effort),
            goal: goal.cloned().unwrap_or_else(|| self.goal.trim().to_string()),
        }
    }

    pub fn set(&mut self, id: form::Id, value: &str) {
        match id {
            NAME => self.name = value.to_string(),
            ENGINE => {
                if let Some(e) = engine_from(value).filter(|e| *e != self.engine) {
                    self.engine = e;
                    // Gli elenchi sono di un motore: le scelte dell'altro non valgono più.
                    self.model.clear();
                    self.effort.clear();
                }
            }
            MODEL => self.model = value.to_string(),
            EFFORT => self.effort = value.to_string(),
            GOAL => self.goal = value.to_string(),
            _ => {}
        }
    }

    fn items(&self, error: Option<&str>) -> Vec<Item> {
        let title = if self.was.is_some() { tr("Modifica agente") } else { tr("Aggiungi agente") };
        let mut items = vec![
            Item::Title { text: title.to_string(), sub: ".spritzer/agents.json".into(), swatch: None },
            Item::Field(Field::text(NAME, tr("Nome"), &self.name).placeholder("revisore")),
            Item::Field(Field::new(ENGINE, tr("Motore"), Kind::Choice, engine_id(self.engine)).display(self.engine.name())),
            Item::Field(Field::new(MODEL, tr("Modello"), Kind::Combo, &self.model).placeholder(tr("Predefinito"))),
            Item::Field(Field::new(EFFORT, tr("Ragionamento"), Kind::Combo, &self.effort).placeholder(tr("Predefinito"))),
            Item::Field(Field::text(GOAL, tr("Obiettivo"), &self.goal).placeholder(tr("Che cosa fa e quando passargli il lavoro"))),
        ];
        if let Some(error) = error {
            items.push(Item::Note { text: error.to_string(), tone: Tone::Err, copy: None });
        }
        items.push(Item::Buttons(vec![Button::new(SAVE, tr("Salva"), Style::Primary), Button::new(CANCEL, tr("Annulla"), Style::Normal)]));
        items
    }
}

/// Che cosa chiede il modulo dopo un tasto o un click.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    None,
    /// Il tasto scrive un carattere: deve arrivare il `WM_CHAR`.
    Char,
    /// Aprire l'elenco del campo.
    Drop(form::Id),
    Save,
    Close,
}

pub struct AgentForm {
    pub values: Values,
    /// Perché l'ultimo salvataggio è stato rifiutato.
    pub error: Option<String>,
    /// La tastiera è nel modulo (e non nel campo dei messaggi).
    pub active: bool,
    state: FormState,
    items: Vec<Item>,
    lay: Layout,
}

impl AgentForm {
    pub fn new(was: Option<ProjectAgent>) -> Self {
        let values = Values::new(was);
        let mut f = AgentForm { items: values.items(None), values, error: None, active: true, state: FormState::default(), lay: Layout::default() };
        f.state.focus_first(&f.items);
        f
    }

    fn rebuild(&mut self) {
        self.items = self.values.items(self.error.as_deref());
    }

    pub fn layout(&mut self, r: &Renderer, area: Rect) {
        self.rebuild();
        let measure = |s: &str| r.ui_text_width_as(s, style::FONT_BODY, false);
        self.lay = form::layout(&self.items, area, self.state.scroll, &measure);
        self.state.scroll = self.state.scroll.clamp(0.0, self.lay.max_scroll());
        self.state.prepare(&self.lay, &measure);
    }

    /// Zona di un campo, per aprirgli accanto l'elenco.
    pub fn field_rect(&self, id: form::Id) -> Option<Rect> {
        self.lay.rect(Part::Input(id))
    }

    fn after(&mut self, act: Act) -> Outcome {
        let out = match act {
            Act::None => Outcome::None,
            Act::Char => Outcome::Char,
            Act::Drop(id) => Outcome::Drop(id),
            Act::Cycle(ENGINE, by) => {
                let n = ENGINES.len() as i32;
                let i = ENGINES.iter().position(|e| *e == self.values.engine).unwrap_or(0) as i32;
                self.values.set(ENGINE, engine_id(ENGINES[(i + by).rem_euclid(n) as usize]));
                Outcome::None
            }
            Act::Cycle(..) => Outcome::None,
            Act::Button(SAVE) => Outcome::Save,
            Act::Button(_) | Act::Leave => Outcome::Close,
        };
        self.rebuild();
        out
    }

    pub fn key(&mut self, vk: u16, ctrl: bool, shift: bool, alt: bool) -> Outcome {
        let values = &mut self.values;
        let act = self.state.key(&self.items, vk, ctrl, shift, alt, &mut |id, v| {
            values.set(id, v);
            Ok(())
        });
        let out = self.after(act);
        self.state.reveal(&self.lay);
        out
    }

    pub fn click(&mut self, r: &Renderer, x: f32, y: f32, shift: bool) -> Outcome {
        self.active = true;
        let measure = |s: &str| r.ui_text_width_as(s, style::FONT_BODY, false);
        let values = &mut self.values;
        let act = self.state.click(&self.items, &self.lay, x, y, shift, false, &mut |id, v| {
            values.set(id, v);
            Ok(())
        }, &measure);
        self.state.mouse_up();
        self.after(act)
    }

    pub fn char(&mut self, c: char) -> bool {
        self.state.char(c)
    }

    /// Testo scritto o incollato nel campo in modifica, su una riga sola.
    pub fn insert(&mut self, text: &str) {
        for c in text.replace("\r\n", "\n").chars() {
            self.state.char(if matches!(c, '\n' | '\t') { ' ' } else { c });
        }
    }

    /// Valore scelto da un elenco.
    pub fn choose(&mut self, id: form::Id, value: &str) {
        self.values.set(id, value);
        self.state.edit = None;
        self.state.focus = Some(id);
        self.rebuild();
    }

    /// Prima di salvare: ciò che è ancora in modifica passa nei valori.
    pub fn commit(&mut self) {
        let values = &mut self.values;
        self.state.commit(&self.items, &mut |id, v| {
            values.set(id, v);
            Ok(())
        });
        self.rebuild();
    }

    pub fn wheel(&mut self, delta: i32) {
        self.state.wheel(&self.lay, delta);
    }

    pub fn draw(&self, d: &mut Draw, t: &Theme, focused: bool) {
        form::draw(d, t, &self.items, &self.state, &self.lay, focused && self.active);
    }
}

#[cfg(test)]
mod project_agents_tests {
    use super::*;

    #[test]
    fn valori_e_motore_cambiato() {
        let was = ProjectAgent { name: "a".into(), engine: Engine::Codex, model: Some("m".into()), effort: None, goal: "uno\ndue".into() };
        let mut v = Values::new(Some(was.clone()));
        assert_eq!(v.agent(), was, "l'obiettivo su più righe resta");
        v.set(ENGINE, "claude");
        v.set(GOAL, " altro ");
        assert_eq!(v.agent(), ProjectAgent { engine: Engine::Claude, model: None, goal: "altro".into(), ..was });
    }

    #[test]
    fn campi_facoltativi_vuoti_e_obiettivo_obbligatorio() {
        let mut v = Values::new(None);
        v.set(NAME, "  doc  ");
        v.set(MODEL, "   ");
        v.set(EFFORT, " high ");
        v.set(GOAL, "   ");
        let a = v.agent();
        assert_eq!((a.name.as_str(), a.model.as_deref(), a.effort.as_deref(), a.goal.as_str()), ("doc", None, Some("high"), ""));
        assert_eq!(crate::entity::chat::project_agents::check(&a), Err(tr("l'obiettivo è vuoto").to_string()));
        v.set(GOAL, "  scrive i commenti  ");
        assert_eq!(v.agent().goal, "scrive i commenti");
        let mut f = AgentForm::new(None);
        f.choose(EFFORT, "low");
        assert_eq!((f.values.effort.as_str(), f.state.edit.is_none()), ("low", true));
    }

    #[test]
    fn tastiera_dal_primo_campo_al_salvataggio() {
        let mut f = AgentForm::new(None);
        f.insert("doc");
        assert_eq!(f.key(0x09, false, false, false), Outcome::None);
        assert_eq!(f.values.name, "doc");
        assert_eq!(f.key(0x1B, false, false, false), Outcome::Close);
    }
}
