//! Lavoro di un subagente dentro una conversazione: i passi che ha fatto, come sta andando e la
//! stessa cosa vista come una conversazione a sé, per il pane che la mostra.

use super::*;

/// Un subagente: il passo che l'ha avviato e quelli che ha fatto lui, anche tramite altri subagenti.
pub struct TaskView<'a> {
    pub step: &'a StepState,
    /// Inizio, in millisecondi Unix.
    pub at: u64,
    /// Posto nella conversazione, passo, inizio.
    pub steps: Vec<(usize, &'a StepState, u64)>,
}

impl<'a> TaskView<'a> {
    /// Il subagente avviato dal blocco `index`. `None` se il blocco non è di un subagente.
    pub fn of(entries: &'a [Entry], index: usize) -> Option<Self> {
        let Entry { at, kind: EntryKind::Step(step), .. } = entries.get(index)? else { return None };
        if step.step.kind != StepKind::Task {
            return None;
        }
        let mut family = vec![step.step.id.as_str()];
        let mut steps = Vec::new();
        for (i, e) in entries.iter().enumerate().skip(index + 1) {
            if let EntryKind::Step(s) = &e.kind
                && s.step.parent.as_deref().is_some_and(|p| family.contains(&p))
            {
                if s.step.kind == StepKind::Task {
                    family.push(&s.step.id);
                }
                steps.push((i, s, e.at));
            }
        }
        Some(Self { step, at: *at, steps })
    }

    /// Lavora ancora. Un subagente in secondo piano risponde subito e poi continua: contano anche i
    /// suoi passi.
    pub fn running(&self) -> bool {
        self.step.status == StepStatus::Running || self.steps.iter().any(|(_, s, _)| s.status == StepStatus::Running)
    }

    /// Durata fino a `now`, o alla fine se ha finito.
    pub fn duration(&self, now: u64) -> u64 {
        let ends = self.steps.iter().map(|(_, s, _)| s.ended).chain([self.step.ended]).flatten().max();
        ends.filter(|_| !self.running()).unwrap_or(now).saturating_sub(self.at)
    }

    /// Ultimo passo cominciato.
    pub fn last(&self) -> Option<&'a StepState> {
        self.steps.last().map(|(_, s, _)| *s)
    }
}

impl Conversation {
    /// Il subagente `id` visto come una conversazione: il compito che gli ha dato `from`, i suoi
    /// passi, ciò che ha scritto. `None` se non c'è, o se dall'ultima volta (`seen`, il
    /// [`Conversation::changes`] di quella copia) non è cambiato.
    pub fn task_conversation(&self, id: &str, from: &str, seen: Option<u64>) -> Option<Conversation> {
        let index = self.entries().iter().position(|e| matches!(&e.kind, EntryKind::Step(s) if s.step.id == id))?;
        let view = TaskView::of(self.entries(), index)?;
        let revs = view.steps.iter().map(|(i, ..)| *i).chain([index]).map(|i| u64::from(self.entries()[i].rev) + 1);
        // Il conto cresce a ogni modifica di uno dei suoi blocchi e a ogni blocco nuovo.
        let changes = revs.sum();
        if seen == Some(changes) {
            return None;
        }
        let running = view.running();
        let task = &view.step.step;
        let text = task.detail.clone().filter(|d| !d.trim().is_empty()).unwrap_or_else(|| task.title.clone());
        let from = task.who().map_or_else(|| from.to_string(), |who| format!("{from} → {who}"));
        let user = UserMessage { from: Some(from), ..UserMessage::text(text) };
        let rev = self.entries()[index].rev;
        let mut entries = vec![Entry { at: view.at, rev: 0, kind: EntryKind::User(user) }];
        for (i, s, at) in &view.steps {
            let mut s = (*s).clone();
            s.step.parent = s.step.parent.filter(|p| p != id);
            entries.push(Entry { at: *at, rev: self.entries()[*i].rev, kind: EntryKind::Step(s) });
        }
        if !view.step.output.trim().is_empty() {
            let kind = EntryKind::Text { item: task.id.clone(), text: view.step.output.clone(), done: !running };
            // Il testo cambia posto a ogni passo nuovo: il suo conto non si confonde con quello di un
            // passo che prima stava lì.
            entries.push(Entry { at: view.at, rev: rev | 1 << 31, kind });
        }
        let end = match view.step.status {
            StepStatus::Failed => TurnEnd::Failed,
            StepStatus::Denied | StepStatus::Interrupted => TurnEnd::Interrupted,
            StepStatus::Running | StepStatus::Done => TurnEnd::Completed,
        };
        Some(Conversation::reading(entries, changes, task.title.clone(), view.at, (!running).then_some(end)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn step(id: &str, kind: StepKind, parent: Option<&str>) -> ChatEvent {
        ChatEvent::Step { step: Step { id: id.into(), kind, title: id.into(), parent: parent.map(Into::into), ..Default::default() } }
    }

    fn done(id: &str) -> ChatEvent {
        ChatEvent::StepDone { id: id.into(), status: StepStatus::Done, summary: None, output: None, exit_code: None }
    }

    #[test]
    fn a_task_is_followed_as_a_conversation() {
        let mut c = Conversation::default();
        c.send(UserMessage::text("vai"), 1);
        for (i, e) in [
            step("t", StepKind::Task, None),
            step("altro", StepKind::Task, None),
            step("a", StepKind::Read, Some("t")),
            step("x", StepKind::Read, Some("altro")),
            step("n", StepKind::Task, Some("t")),
            step("b", StepKind::Execute, Some("n")),
        ]
        .into_iter()
        .enumerate()
        {
            c.apply(e, 10 + i as u64);
        }
        let view = TaskView::of(c.entries(), 1).unwrap();
        assert_eq!(view.steps.iter().map(|(_, s, _)| s.step.id.as_str()).collect::<Vec<_>>(), ["a", "n", "b"], "anche di chi ha avviato lui");
        assert!(view.running() && view.duration(110) == 100);
        assert!(TaskView::of(c.entries(), 3).is_none(), "una lettura non è un subagente");

        let copy = c.task_conversation("t", "Claude Code", None).unwrap();
        assert_eq!((copy.entries().len(), copy.activity()), (4, Activity::Working));
        let seen = Some(copy.changes());
        c.apply(ChatEvent::Text { item: "m".into(), text: "intanto".into() }, 30);
        assert!(c.task_conversation("t", "Claude Code", seen).is_none(), "ciò che non lo riguarda non conta");
        c.apply(ChatEvent::StepOutput { id: "t".into(), text: "Sto leggendo".into(), replace: false }, 31);
        assert_eq!(c.task_conversation("t", "Claude Code", seen).unwrap().entries().len(), 5);

        // Quello in secondo piano ha già risposto ma i suoi passi continuano.
        c.apply(done("t"), 40);
        assert!(TaskView::of(c.entries(), 1).unwrap().running());
        for id in ["a", "n", "b"] {
            c.apply(done(id), 50);
        }
        let view = TaskView::of(c.entries(), 1).unwrap();
        assert!(!view.running() && view.duration(9999) == 40);
        assert_eq!(c.task_conversation("t", "Claude Code", seen).unwrap().activity(), Activity::Done);
        assert!(c.task_conversation("manca", "Claude Code", None).is_none());
    }
}
