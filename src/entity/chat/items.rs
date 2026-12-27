//! Righe del registro come le vede l'utente: i passi vicini, anche di tipo diverso, stanno in una
//! riga sola, il passo che ha prodotto una modifica lascia il posto alla scheda del file, ciò che non ha
//! niente da mostrare non occupa spazio.
//!
//! [`Items`] si aggiorna da ciò che è cambiato: a ogni frammento che arriva si rifà solo l'ultimo
//! turno, così una conversazione di migliaia di messaggi costa quanto una corta.

use super::*;
use crate::entity::i18n::{fill, tr};
use std::collections::{HashMap, HashSet};

/// Riga del registro: i blocchi `first..end` della conversazione, tutti dello stesso genere.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Item {
    /// Primo blocco: non cambia mai, quindi è anche il nome della riga (aperta, col focus…).
    pub first: usize,
    pub end: usize,
    /// Cambia quando va reimpaginata.
    pub sig: u64,
    /// Riga bassa (passi, ragionamento): quelle vicine stanno attaccate.
    pub slim: bool,
}

/// Elenco delle righe, tenuto aggiornato con la conversazione.
#[derive(Default)]
pub struct Items {
    list: Vec<Item>,
    /// `rev` dei blocchi all'ultimo aggiornamento.
    revs: Vec<u32>,
}

impl Items {
    pub fn list(&self) -> &[Item] {
        &self.list
    }

    /// Allinea le righe ai blocchi `entries`. Restituisce quante, dall'inizio, sono rimaste com'erano.
    ///
    /// Un subagente in secondo piano lavora anche nei turni dopo: la sua riga sta in quello in cui è
    /// partito, e si riparte da lì.
    pub fn update(&mut self, entries: &[Entry]) -> usize {
        let same = self.revs.iter().zip(entries).take_while(|(r, e)| **r == e.rev).count();
        if same == entries.len() && same == self.revs.len() {
            return self.list.len();
        }
        // Le righe dipendono solo da ciò che sta nel loro turno: si riparte dal suo messaggio.
        let turn_of = |i: usize| entries[..i].iter().rposition(|e| matches!(e.kind, EntryKind::User(_))).unwrap_or(0);
        let mut from = turn_of(same);
        let mut late: Vec<&str> = entries[from..].iter().filter_map(|e| parent(&e.kind)).collect();
        late.sort_unstable();
        late.dedup();
        while let Some(id) = late.pop() {
            if let Some(i) = entries[..from].iter().position(|e| matches!(&e.kind, EntryKind::Step(s) if s.step.id == id)) {
                // Nei turni che si aggiungono possono esserci passi di altri subagenti.
                let start = turn_of(i + 1);
                late.extend(entries[start..from].iter().filter_map(|e| parent(&e.kind)));
                from = start;
            }
        }
        self.revs.truncate(from);
        self.revs.extend(entries[from..].iter().map(|e| e.rev));
        let kept = self.list.partition_point(|i| i.first < from);
        self.list.truncate(kept);
        group(entries, from, &mut self.list);
        kept
    }
}

fn group(entries: &[Entry], from: usize, out: &mut Vec<Item>) {
    let changed: HashSet<&str> = entries[from..]
        .iter()
        .filter_map(|e| match &e.kind {
            EntryKind::File(f) => f.step.as_deref(),
            _ => None,
        })
        .collect();
    // Riga di ogni subagente, e di quelli avviati da lui: i suoi passi stanno lì.
    let mut tasks: HashMap<&str, usize> = HashMap::new();
    for (i, e) in entries.iter().enumerate().skip(from) {
        if let EntryKind::Step(s) = &e.kind {
            let row = s.step.parent.as_deref().and_then(|p| tasks.get(p).copied());
            if s.step.kind == StepKind::Task {
                tasks.insert(&s.step.id, row.unwrap_or(out.len()));
            }
            if let Some(row) = row {
                out[row].sig = sig(out[row].sig, i, e.rev);
                continue;
            }
        }
        if hidden(&e.kind, &changed) {
            continue;
        }
        if let Some(last) = out.last_mut()
            && last.first >= from
            && together(&entries[last.first].kind, &e.kind)
            // In mezzo solo ciò che non si vede, e nessun passo: la riga mostra tutti i suoi.
            && !entries[last.end..i].iter().any(|e| matches!(e.kind, EntryKind::Step(_)))
        {
            last.end = i + 1;
            last.sig = sig(last.sig, i, e.rev);
            continue;
        }
        let slim = match &e.kind {
            EntryKind::Step(s) => s.step.kind != StepKind::Task,
            EntryKind::Thinking { .. } => true,
            _ => false,
        };
        out.push(Item { first: i, end: i + 1, sig: sig(0, i, e.rev), slim });
    }
}

/// Subagente di cui fa parte un passo.
fn parent(kind: &EntryKind) -> Option<&str> {
    match kind {
        EntryKind::Step(s) => s.step.parent.as_deref(),
        _ => None,
    }
}

fn sig(before: u64, i: usize, rev: u32) -> u64 {
    (before ^ ((i as u64) << 32 | u64::from(rev))).wrapping_mul(0x100_0000_01b3).wrapping_add(1)
}

fn hidden(kind: &EntryKind, changed: &HashSet<&str>) -> bool {
    match kind {
        EntryKind::Text { text, .. } => text.trim().is_empty(),
        // Finché ragiona lo dice la coda del registro.
        EntryKind::Thinking { ended: None, .. } => true,
        // Fallito o rifiutato resta: la scheda mostrerebbe una modifica che non c'è.
        EntryKind::Step(s) => changed.contains(s.step.id.as_str()) && matches!(s.status, StepStatus::Running | StepStatus::Done),
        _ => false,
    }
}

/// `b` sta nella riga che comincia con `a`: passi vicini dello stesso subagente, qualunque cosa
/// facciano, e i ragionamenti in mezzo (molti modelli ragionano prima di ogni comando).
fn together(a: &EntryKind, b: &EntryKind) -> bool {
    match (a, b) {
        (EntryKind::Step(a), EntryKind::Step(b)) => {
            let (a, b) = (&a.step, &b.step);
            a.parent == b.parent && a.kind != StepKind::Task && b.kind != StepKind::Task
        }
        (EntryKind::Step(a), EntryKind::Thinking { .. }) => a.step.parent.is_none() && a.step.kind != StepKind::Task,
        _ => false,
    }
}

// ---------- testi delle righe ----------

/// Come va colorato l'esito.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Plain,
    Good,
    Bad,
}

/// Cosa ha fatto un passo, o più passi uguali.
pub fn verb(kind: StepKind, many: bool) -> &'static str {
    tr(match (kind, many) {
        (StepKind::Read, false) => "Letto",
        (StepKind::Read, true) => "Letti",
        (StepKind::Search, _) => "Cercato",
        (StepKind::Execute, _) => "Eseguito",
        (StepKind::Edit, _) => "Modifica di",
        (StepKind::Delete, _) => "Eliminazione di",
        (StepKind::Move, _) => "Spostamento di",
        (StepKind::Fetch, _) => "Scaricato",
        (StepKind::Task, _) => "Affidato a un subagente",
        (StepKind::Tool, _) => "Strumento",
        (StepKind::Other, _) => "Passo",
    })
}

/// Un verbo solo non li riassume: tipi diversi, oppure comandi o strumenti diversi, i cui nomi in
/// fila non si leggerebbero.
pub fn mixed(steps: &[(&StepState, u64)]) -> bool {
    steps.windows(2).any(|w| {
        let (a, b) = (&w[0].0.step, &w[1].0.step);
        a.kind != b.kind || (matches!(a.kind, StepKind::Execute | StepKind::Tool) && a.title.trim() != b.title.trim())
    })
}

/// Riassunto di passi diversi, nell'ordine in cui compaiono: «3 letture · 2 comandi».
pub fn tally(steps: &[(&StepState, u64)]) -> String {
    let mut counts: Vec<(StepKind, usize)> = Vec::new();
    for (s, _) in steps {
        match counts.iter_mut().find(|(k, _)| *k == s.step.kind) {
            Some((_, n)) => *n += 1,
            None => counts.push((s.step.kind, 1)),
        }
    }
    let say = |(kind, n): &(StepKind, usize)| {
        let (one, many) = match kind {
            StepKind::Read => ("1 lettura", "{} letture"),
            StepKind::Search => ("1 ricerca", "{} ricerche"),
            StepKind::Execute => ("1 comando", "{} comandi"),
            StepKind::Edit => ("1 modifica", "{} modifiche"),
            StepKind::Delete => ("1 eliminazione", "{} eliminazioni"),
            StepKind::Move => ("1 spostamento", "{} spostamenti"),
            StepKind::Fetch => ("1 pagina scaricata", "{} pagine scaricate"),
            StepKind::Tool => ("1 strumento", "{} strumenti"),
            StepKind::Task | StepKind::Other => ("1 passo", "{} passi"),
        };
        if *n == 1 { tr(one).to_string() } else { fill(many, &[&n.to_string()]) }
    };
    counts.iter().map(say).collect::<Vec<_>>().join(" · ")
}

/// Esito di una riga di passi: quello del passo se è uno solo, altrimenti quanti sono falliti o la
/// somma dei riassunti.
pub fn result(steps: &[(&StepState, u64)]) -> (String, Tone) {
    if let [(s, at)] = steps {
        return step_result(s, *at);
    }
    let failed = steps.iter().filter(|(s, _)| s.status == StepStatus::Failed).count();
    if failed > 0 {
        let text = if failed == 1 { tr("1 fallito").to_string() } else { fill("{} falliti", &[&failed.to_string()]) };
        return (text, Tone::Bad);
    }
    // Un altro stato fra i passi (in corso, rifiutato, interrotto) conta più dei riassunti.
    if let Some((s, at)) = steps.iter().rev().find(|(s, _)| s.status != StepStatus::Done) {
        return step_result(s, *at);
    }
    // Righe lette e risultati trovati non si sommano: lo dice già il riassunto.
    if mixed(steps) {
        return (String::new(), Tone::Plain);
    }
    let sum = sum_counts(steps.iter().map(|(s, _)| s.summary.as_deref()));
    let done = steps.first().is_some_and(|(s, _)| s.step.kind == StepKind::Execute);
    (sum.unwrap_or_default(), if done { Tone::Good } else { Tone::Plain })
}

/// Esito di un passo cominciato a `at` (millisecondi Unix).
pub fn step_result(s: &StepState, at: u64) -> (String, Tone) {
    let summary = s.summary.as_deref().map(|t| t.trim().replace(['\n', '\r'], " ")).filter(|t| !t.is_empty());
    let tone = match s.status {
        StepStatus::Running => return (tr("in corso").into(), Tone::Plain),
        StepStatus::Denied => return (tr("rifiutato").into(), Tone::Plain),
        StepStatus::Interrupted => return (tr("interrotto").into(), Tone::Plain),
        StepStatus::Failed => {
            let code = s.exit_code.filter(|c| *c != 0).map(|c| fill("codice {}", &[&c.to_string()]));
            return (summary.or(code).unwrap_or_else(|| tr("fallito").into()), Tone::Bad);
        }
        StepStatus::Done if s.step.kind == StepKind::Execute => Tone::Good,
        StepStatus::Done => Tone::Plain,
    };
    let time = s.ended.map(|e| e.saturating_sub(at)).filter(|ms| s.step.kind == StepKind::Execute && *ms >= 1000).map(duration);
    let lines = s.output.lines().filter(|l| !l.trim().is_empty()).count();
    let lines = (summary.is_none() && lines > 0).then(|| fill("righe: {}", &[&lines.to_string()]));
    (summary.or(lines).into_iter().chain(time).collect::<Vec<_>>().join(" · "), tone)
}

/// «52 righe» e «38 righe» → «90 righe». `None` se non sono tutti numeri della stessa cosa.
fn sum_counts<'a>(all: impl Iterator<Item = Option<&'a str>>) -> Option<String> {
    let (mut total, mut unit, mut n) = (0u64, None, 0);
    for s in all {
        let (count, what) = s?.trim().split_once(' ')?;
        let count: u64 = count.parse().ok()?;
        n += 1;
        total = total.checked_add(count)?;
        // «1 riga» si somma con «52 righe», ma il nome da scrivere è il plurale.
        if count != 1 {
            if unit.is_some_and(|u| u != what) {
                return None;
            }
            unit = Some(what);
        }
    }
    (n > 0).then_some(())?;
    Some(format!("{total} {}", unit?))
}

/// «3,1 s», «12 s», «2 min 5 s».
pub fn duration(ms: u64) -> String {
    let s = ms / 1000;
    if ms < 10_000 {
        let tenths = ms / 100;
        if tenths % 10 == 0 {
            return format!("{s} s");
        }
        let sep = if crate::entity::i18n::lang() == crate::entity::i18n::Lang::It { ',' } else { '.' };
        return format!("{s}{sep}{} s", tenths % 10);
    }
    if s < 60 { format!("{s} s") } else { format!("{} min {} s", s / 60, s % 60) }
}

/// Testo di un programma senza sequenze di controllo del terminale; di una riga riscritta con
/// `\r` resta l'ultima versione. I tab diventano spazi.
pub fn clean_output(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    // Dove comincia la riga in corso.
    let mut line = 0;
    let mut it = text.chars().peekable();
    while let Some(c) = it.next() {
        match c {
            '\x1b' => match it.next() {
                Some('[') => {
                    for c in it.by_ref() {
                        if ('\x40'..='\x7e').contains(&c) {
                            break;
                        }
                    }
                }
                // OSC, DCS…: fino a BEL o `ESC \`.
                Some(']' | 'P' | 'X' | '^' | '_') => {
                    while let Some(c) = it.next() {
                        if c == '\x07' || (c == '\x1b' && it.next_if_eq(&'\\').is_some()) {
                            break;
                        }
                    }
                }
                _ => {}
            },
            '\r' if it.peek().is_none_or(|n| matches!(n, '\n' | '\r')) => {}
            '\r' => out.truncate(line),
            '\n' => {
                out.push('\n');
                line = out.len();
            }
            '\t' => out.push_str("    "),
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out
}

/// Ultime `max_lines` righe di `text`, al massimo `max_bytes` byte; `true` se ne manca l'inizio.
pub fn tail_lines(text: &str, max_lines: usize, max_bytes: usize) -> (&str, bool) {
    let text = text.trim_end();
    let mut from = text.len().saturating_sub(max_bytes);
    while !text.is_char_boundary(from) {
        from += 1;
    }
    let by_lines = text.rmatch_indices('\n').nth(max_lines.saturating_sub(1)).map_or(0, |(i, _)| i + 1);
    let from = from.max(by_lines);
    (&text[from..], from > 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn step(id: &str, kind: StepKind) -> ChatEvent {
        ChatEvent::Step { step: Step { id: id.into(), kind, title: id.into(), ..Default::default() } }
    }

    fn text(item: &str, t: &str) -> ChatEvent {
        ChatEvent::Text { item: item.into(), text: t.into() }
    }

    fn file(id: &str, step: &str) -> ChatEvent {
        ChatEvent::File { change: FileChange { id: id.into(), step: Some(step.into()), path: "a".into(), ..Default::default() } }
    }

    /// Un modello che ragiona prima di ogni comando: una riga sola, con dentro i ragionamenti.
    #[test]
    fn i_ragionamenti_fra_i_comandi_non_spezzano_la_riga() {
        let think = |id: &str| ChatEvent::Thinking { item: id.into(), text: "uhm".into() };
        let thought = |id: &str| ChatEvent::ThinkingDone { item: id.into(), text: None };
        let events = vec![think("r0"), thought("r0"), step("a", StepKind::Execute), think("r1"), thought("r1"), step("b", StepKind::Execute), think("r2"), thought("r2"), step("c", StepKind::Read), text("m", "fatto")];
        let c = chat(events);
        let mut items = Items::default();
        items.update(c.entries());
        assert_eq!(spans(&items), [(0, 1), (1, 2), (2, 7), (7, 8)]);
        let steps: Vec<_> = c.entries()[2..5].iter().filter_map(|e| if let EntryKind::Step(s) = &e.kind { Some((s, e.at)) } else { None }).collect();
        assert!(mixed(&steps) && tally(&steps) == "2 comandi", "comandi diversi si contano");
    }

    /// Due subagenti in secondo piano partiti in turni diversi: a ogni passo le righe sono quelle
    /// che verrebbero rifacendole da capo.
    #[test]
    fn subagenti_di_turni_diversi() {
        let child = |id: &str, of: &str| ChatEvent::Step { step: Step { id: id.into(), kind: StepKind::Read, title: id.into(), parent: Some(of.into()), ..Default::default() } };
        let end = || ChatEvent::TurnEnded { end: TurnEnd::Completed };
        let mut c = Conversation::default();
        let mut items = Items::default();
        let turns = [vec![step("t1", StepKind::Task)], vec![step("t2", StepKind::Task), child("x", "t1")], vec![child("y", "t2"), child("z", "t1")]];
        for (n, events) in turns.into_iter().enumerate() {
            c.send(UserMessage::text("vai"), n as u64);
            for e in events {
                c.apply(e, 1);
                items.update(c.entries());
                let mut fresh = Items::default();
                fresh.update(c.entries());
                assert_eq!(items.list(), fresh.list());
            }
            c.apply(end(), 2);
        }
        assert_eq!(items.list().len(), 5, "tre messaggi e due subagenti");
    }

    fn spans(i: &Items) -> Vec<(usize, usize)> {
        i.list().iter().map(|i| (i.first, i.end)).collect()
    }

    fn chat(events: Vec<ChatEvent>) -> Conversation {
        let mut c = Conversation::default();
        c.send(UserMessage::text("ciao"), 1);
        for (i, e) in events.into_iter().enumerate() {
            c.apply(e, 10 + i as u64);
        }
        c
    }

    fn state(kind: StepKind, status: StepStatus, summary: Option<&str>) -> StepState {
        StepState {
            step: Step { kind, ..Default::default() },
            status,
            summary: summary.map(str::to_string),
            output: String::new(),
            truncated: false,
            exit_code: None,
            ended: Some(5_100),
        }
    }

    #[test]
    fn neighbouring_steps_share_a_row() {
        let c = chat(vec![step("a", StepKind::Read), step("b", StepKind::Read), step("c", StepKind::Search), text("m", "ok"), step("d", StepKind::Read)]);
        let mut i = Items::default();
        i.update(c.entries());
        assert_eq!(spans(&i), [(0, 1), (1, 4), (4, 5), (5, 6)]);
        assert_eq!(i.list().iter().map(|i| i.slim).collect::<Vec<_>>(), [false, true, false, true]);
        // Un testo vuoto in mezzo non si vede e non divide.
        let c = chat(vec![step("a", StepKind::Read), text("m", " \n"), step("b", StepKind::Execute)]);
        let mut i = Items::default();
        i.update(c.entries());
        assert_eq!(spans(&i), [(0, 1), (1, 4)]);
        // Neanche un passo nascosto finisce dentro la riga degli altri.
        let c = chat(vec![step("a", StepKind::Read), step("e", StepKind::Edit), step("b", StepKind::Read), file("f", "e")]);
        let mut i = Items::default();
        i.update(c.entries());
        assert_eq!(spans(&i), [(0, 1), (1, 2), (3, 4), (4, 5)]);
        // Subagenti mai insieme; i loro passi stanno nella riga di ciascuno.
        let mut c = chat(vec![step("t1", StepKind::Task), step("t2", StepKind::Task)]);
        for (id, parent) in [("x", "t1"), ("y", "t2")] {
            c.apply(ChatEvent::Step { step: Step { id: id.into(), kind: StepKind::Read, parent: Some(parent.into()), ..Default::default() } }, 50);
        }
        let mut i = Items::default();
        i.update(c.entries());
        assert_eq!(spans(&i), [(0, 1), (1, 2), (2, 3)]);
        // Anche se arrivano nel turno dopo.
        c.apply(ChatEvent::TurnEnded { end: TurnEnd::Completed }, 60);
        c.send(UserMessage::text("due"), 61);
        i.update(c.entries());
        let before = i.list().to_vec();
        c.apply(ChatEvent::Step { step: Step { id: "z".into(), kind: StepKind::Read, parent: Some("t1".into()), ..Default::default() } }, 62);
        i.update(c.entries());
        assert_eq!(spans(&i), [(0, 1), (1, 2), (2, 3), (5, 6)]);
        assert!(before[1].sig != i.list()[1].sig && before[2].sig == i.list()[2].sig);
        // Di un subagente che non c'è restano righe normali.
        let c = chat(vec![ChatEvent::Step { step: Step { id: "o".into(), parent: Some("perso".into()), ..Default::default() } }]);
        let mut i = Items::default();
        i.update(c.entries());
        assert_eq!(spans(&i), [(0, 1), (1, 2)]);
    }

    #[test]
    fn a_change_replaces_its_step_unless_it_failed() {
        let mut c = chat(vec![step("e", StepKind::Edit)]);
        let mut i = Items::default();
        i.update(c.entries());
        assert_eq!(spans(&i), [(0, 1), (1, 2)]);
        c.apply(file("f", "e"), 20);
        i.update(c.entries());
        assert_eq!(spans(&i), [(0, 1), (2, 3)], "resta la scheda");
        c.apply(ChatEvent::StepDone { id: "e".into(), status: StepStatus::Failed, summary: None, output: None, exit_code: None }, 21);
        i.update(c.entries());
        assert_eq!(spans(&i), [(0, 1), (1, 2), (2, 3)]);
    }

    #[test]
    fn empty_text_and_running_thoughts_take_no_room() {
        let mut c = chat(vec![text("m", " \n"), ChatEvent::Thinking { item: "t".into(), text: String::new() }]);
        let mut i = Items::default();
        i.update(c.entries());
        assert_eq!(spans(&i), [(0, 1)]);
        c.apply(ChatEvent::ThinkingDone { item: "t".into(), text: None }, 30);
        i.update(c.entries());
        assert_eq!(spans(&i), [(0, 1), (2, 3)]);
    }

    #[test]
    fn only_the_last_turn_is_grouped_again() {
        let mut c = Conversation::default();
        for n in 0..1000 {
            c.send(UserMessage::text("domanda"), n);
            c.apply(text("m", "risposta"), n);
            c.apply(ChatEvent::TurnEnded { end: TurnEnd::Completed }, n);
        }
        let mut i = Items::default();
        assert_eq!(i.update(c.entries()), 0);
        assert_eq!((i.list().len(), i.update(c.entries())), (2000, 2000), "niente di nuovo");
        c.send(UserMessage::text("ancora"), 5000);
        c.apply(text("m", "a"), 5001);
        assert_eq!(i.update(c.entries()), 1998, "si riparte dall'ultimo turno già visto");
        let before = i.list().to_vec();
        c.apply(text("m", "b"), 5002);
        assert_eq!(i.update(c.entries()), 2000);
        assert_eq!(i.list()[..2001], before[..2001]);
        assert_ne!(i.list()[2001].sig, before[2001].sig);
        // Una conversazione diversa e più corta.
        i.update(&c.entries()[..1]);
        assert_eq!(i.list().len(), 1);
        i.update(&[]);
        assert!(i.list().is_empty());
    }

    #[test]
    fn a_step_updated_in_an_old_turn_is_seen() {
        let mut c = chat(vec![step("s", StepKind::Task), ChatEvent::TurnEnded { end: TurnEnd::Completed }]);
        c.send(UserMessage::text("due"), 50);
        let mut i = Items::default();
        i.update(c.entries());
        let before = i.list().to_vec();
        c.apply(ChatEvent::StepOutput { id: "s".into(), text: "tardi".into(), replace: false }, 60);
        assert_eq!(i.update(c.entries()), 0);
        assert_eq!((before[0], before[2]), (i.list()[0], i.list()[2]));
        assert_ne!(before[1].sig, i.list()[1].sig);
    }

    #[test]
    fn results_add_up() {
        let (a, b, c) = (
            state(StepKind::Read, StepStatus::Done, Some("52 righe")),
            state(StepKind::Read, StepStatus::Done, Some("38 righe")),
            state(StepKind::Read, StepStatus::Done, Some("1 riga")),
        );
        assert_eq!(result(&[(&a, 0), (&b, 0), (&c, 0)]), ("91 righe".into(), Tone::Plain));
        assert_eq!(result(&[(&a, 0)]), ("52 righe".into(), Tone::Plain));
        assert_eq!(result(&[(&c, 0), (&c, 0)]).0, "", "il plurale non si inventa");
        let other = state(StepKind::Read, StepStatus::Done, Some("2 pagine"));
        assert_eq!(result(&[(&a, 0), (&other, 0)]).0, "");
        assert_eq!(result(&[(&a, 0), (&state(StepKind::Read, StepStatus::Done, None), 0)]).0, "");
        let bad = state(StepKind::Read, StepStatus::Failed, None);
        assert_eq!(result(&[(&a, 0), (&bad, 0)]), ("1 fallito".into(), Tone::Bad));
        let run = state(StepKind::Read, StepStatus::Running, None);
        assert_eq!(result(&[(&a, 0), (&run, 0), (&b, 0)]).0, "in corso");
        assert_eq!(sum_counts(["18446744073709551615 x", "2 x"].into_iter().map(Some)), None);
    }

    #[test]
    fn different_steps_are_counted_by_kind() {
        let of = |kind| state(kind, StepStatus::Done, Some("3 righe"));
        let (read, run, find) = (of(StepKind::Read), of(StepKind::Execute), of(StepKind::Search));
        let all = [(&read, 0), (&run, 0), (&read, 0), (&find, 0)];
        assert_eq!(tally(&all), "2 letture · 1 comando · 1 ricerca");
        assert!(mixed(&all) && !mixed(&[(&read, 0), (&read, 0)]));
        assert_eq!(result(&all), (String::new(), Tone::Plain), "righe di cose diverse non si sommano");
        let bad = state(StepKind::Execute, StepStatus::Failed, None);
        assert_eq!(result(&[(&read, 0), (&bad, 0)]), ("1 fallito".into(), Tone::Bad));
    }

    #[test]
    fn a_command_says_how_long_and_how_it_went() {
        let ok = state(StepKind::Execute, StepStatus::Done, Some("27 test passati"));
        assert_eq!(step_result(&ok, 2_000), ("27 test passati · 3,1 s".into(), Tone::Good));
        assert_eq!(step_result(&ok, 5_000).0, "27 test passati", "sotto il secondo non si dice");
        let quiet = StepState { output: "a\n\nb\n".into(), summary: None, ..ok };
        assert_eq!(step_result(&quiet, 5_000).0, "righe: 2");
        let bad = StepState { exit_code: Some(2), ..state(StepKind::Execute, StepStatus::Failed, None) };
        assert_eq!(step_result(&bad, 0), ("codice 2".into(), Tone::Bad));
        assert_eq!(step_result(&state(StepKind::Execute, StepStatus::Failed, None), 0).0, "fallito");
    }

    #[test]
    fn durations() {
        let all = [0, 999, 3_000, 3_149, 12_900, 59_999, 125_000].map(duration);
        assert_eq!(all, ["0 s", "0,9 s", "3 s", "3,1 s", "12 s", "59 s", "2 min 5 s"]);
    }

    #[test]
    fn terminal_codes_are_dropped() {
        assert_eq!(clean_output("\x1b[1;32mok\x1b[0m\t1\r\n"), "ok    1\n");
        assert_eq!(clean_output("10%\r50%\r100%\nfine\r"), "100%\nfine");
        assert_eq!(clean_output("\x1b]8;;http://x\x07link\x1b]8;;\x1b\\ \x07è"), "link è");
        assert_eq!(clean_output("a\x1b["), "a", "sequenza tronca");
    }

    #[test]
    fn long_output_keeps_the_end() {
        assert_eq!(tail_lines("a\nb\nc\n", 2, 100), ("b\nc", true));
        assert_eq!(tail_lines("a\nb", 2, 100), ("a\nb", false));
        assert_eq!(tail_lines("àà", 9, 3), ("à", true), "mai a metà di un carattere");
        assert_eq!(tail_lines("", 3, 3), ("", false));
    }
}
