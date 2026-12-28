//! Parte «Agenti del progetto» (#260) della schermata «Nuova conversazione»: elenco con
//! interruttore, contenuto da accettare, errori del file e «Aggiungi agente».

use super::{Color, Column, GAP, Item, Kind, PAD, SECTION_GAP, SMALL, SWITCH_W, BODY, Target};
use crate::boundary::ui::widgets::Style;
use crate::entity::geom::Rect;
use crate::entity::i18n::tr;

/// Un agente del file, con i testi già resi visibili.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Row {
    pub name: String,
    pub engine: String,
    pub model: String,
    pub effort: String,
    pub goal: String,
    /// Scritto qui o accettato, e non cambiato da allora.
    pub accepted: bool,
    pub on: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Panel {
    pub rows: Vec<Row>,
    /// «riga N: motivo».
    pub problems: Vec<String>,
    /// Il file intero non si legge: non si scrive.
    pub broken: bool,
}

/// Punto da premere in questa parte; il numero è la posizione nell'elenco.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProjectTarget {
    Toggle(usize),
    Accept(usize),
    Edit(usize),
    Delete(usize),
    Add,
    /// Il modulo, che occupa tutta la schermata.
    Form,
}

const HEAD_H: f32 = 32.0;
/// Obiettivo e pulsanti stanno sotto il nome, non sotto l'interruttore.
const NAME_X: f32 = GAP + SWITCH_W + PAD;

impl Column<'_> {
    fn action(&self, label: &str, style: Style, target: ProjectTarget) -> (Target, Kind, f32) {
        self.button(label, style, Target::Project(target))
    }

    pub(super) fn project(&mut self, panel: &Panel) {
        self.heading(tr("Può delegare agli agenti del progetto (.spritzer/agents.json)"));
        if panel.rows.is_empty() && panel.problems.is_empty() {
            self.text(tr("Nessun agente definito: la conversazione non delega."), SMALL, false, Color::Muted, 0.0);
            self.y += GAP;
        }
        for (i, row) in panel.rows.iter().enumerate() {
            if row.accepted {
                self.accepted(i, row);
            } else {
                self.to_accept(i, row);
            }
            self.y += GAP;
        }
        for problem in &panel.problems {
            self.text(problem, SMALL, false, Color::Warn, 0.0);
            self.y += 4.0;
        }
        if !panel.broken {
            let add = self.action(tr("Aggiungi agente"), Style::Normal, ProjectTarget::Add);
            self.inline(0.0, vec![add]);
        }
    }

    fn accepted(&mut self, i: usize, row: &Row) {
        let detail = [row.engine.as_str(), &row.model, &row.effort].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · ");
        let kind = Kind::Switch { name: row.name.clone(), detail, on: row.on };
        self.row(HEAD_H, Some(Target::Project(ProjectTarget::Toggle(i))), kind);
        self.text(&row.goal, SMALL, false, Color::Muted, NAME_X);
        self.y += GAP;
        let buttons = vec![
            self.action(tr("Modifica"), Style::Normal, ProjectTarget::Edit(i)),
            self.action(tr("Elimina"), Style::Normal, ProjectTarget::Delete(i)),
        ];
        self.inline(NAME_X, buttons);
        self.y += SECTION_GAP / 2.0;
    }

    fn to_accept(&mut self, i: usize, row: &Row) {
        let (top, at) = (self.y, self.items.len());
        self.y += PAD;
        self.text(tr("Agente da accettare: nuovo o cambiato rispetto a ciò che hai accettato su questo computer"), BODY, true, Color::Fg, PAD);
        self.y += GAP;
        let default = tr("Predefinito");
        let or = |s: &str| if s.is_empty() { default.to_string() } else { s.to_string() };
        for (label, value) in [
            (tr("Nome"), row.name.clone()),
            (tr("Motore"), row.engine.clone()),
            (tr("Modello"), or(&row.model)),
            (tr("Ragionamento"), or(&row.effort)),
            (tr("Obiettivo"), row.goal.clone()),
        ] {
            self.text(&format!("{label}: {value}"), SMALL, false, Color::Fg, PAD);
            self.y += 2.0;
        }
        self.y += GAP;
        let buttons = vec![
            self.action(tr("Accetta"), Style::Primary, ProjectTarget::Accept(i)),
            self.action(tr("Elimina"), Style::Normal, ProjectTarget::Delete(i)),
        ];
        self.inline(PAD, buttons);
        self.y += PAD;
        let rect = Rect::new(self.x, top, self.w, self.y - top);
        self.items.insert(at, Item { rect, target: None, kind: Kind::Box });
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Data, NewChat, Trust};
    use super::*;
    use crate::boundary::platform::gfx::Renderer;

    #[test]
    fn solo_gli_accettati_hanno_interruttore_e_modifica() {
        let row = |accepted| Row { name: "a".into(), engine: "Codex".into(), goal: "g".into(), accepted, on: true, ..Default::default() };
        let panel = Panel { rows: vec![row(true), row(false)], problems: vec!["riga 1: x".into()], broken: false };
        let r = Renderer::new(96.0, "Consolas", 11.0).unwrap();
        let mut v = NewChat::default();
        let mut data = Data { trust: Trust::Yes, project: panel, ..Default::default() };
        let targets = |v: &NewChat| v.items.iter().filter_map(|i| match i.target { Some(Target::Project(p)) => Some(p), _ => None }).collect::<Vec<_>>();
        v.set(Some(data.clone()));
        v.layout(&r, Rect::new(0.0, 0.0, 700.0, 900.0));
        use ProjectTarget::*;
        assert_eq!(targets(&v), [Toggle(0), Edit(0), Delete(0), Accept(1), Delete(1), Add]);
        data.project.broken = true;
        v.set(Some(data.clone()));
        v.layout(&r, Rect::new(0.0, 0.0, 700.0, 900.0));
        assert!(!targets(&v).contains(&Add));
        data.trust = Trust::No;
        v.set(Some(data));
        v.layout(&r, Rect::new(0.0, 0.0, 700.0, 900.0));
        assert!(targets(&v).is_empty(), "senza fiducia non compaiono");
    }
}
