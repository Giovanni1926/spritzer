//! Coda degli invii `scp` verso le macchine SSH (eseguiti da src/boundary/system/upload.rs). Il
//! testo incollato nei terminali locali è in src/entity/drop_paths.rs.

#[derive(Clone, Debug, PartialEq)]
pub enum Status {
    Waiting,
    Running,
    Done,
    Failed(String),
}

/// Un file (o una cartella) da inviare.
#[derive(Clone, Debug)]
pub struct Item {
    /// Nome mostrato (ultimo pezzo del percorso).
    pub name: String,
    /// Connessione e cartella di destinazione, per i messaggi (`web:/srv/app`).
    pub dest: String,
    /// Dimensione in byte (0 per le cartelle): pesa l'avanzamento.
    pub bytes: u64,
    /// Programma e argomenti che eseguono l'invio.
    pub exe: String,
    pub args: Vec<String>,
    pub status: Status,
}

/// Coda degli invii: si svuota quando l'utente chiude il riepilogo finale o con [`Queue::clear`].
#[derive(Default, Debug)]
pub struct Queue {
    pub items: Vec<Item>,
    /// Cambia a ogni svuotamento: l'invio iniziato con un altro numero non riguarda più la coda.
    pub epoch: u64,
}

/// Stato riassunto per la barra.
#[derive(Clone, Debug, PartialEq)]
pub struct Summary {
    pub total: usize,
    pub done: usize,
    pub failed: usize,
    /// Nome del file in corso.
    pub current: Option<String>,
    /// Avanzamento 0..=1 (byte completati, o file se tutti vuoti).
    pub frac: f32,
    pub finished: bool,
}

impl Queue {
    /// Prossimo invio in attesa, segnato «in corso».
    pub fn start_next(&mut self) -> Option<(usize, Item)> {
        let i = self.items.iter().position(|it| it.status == Status::Waiting)?;
        self.items[i].status = Status::Running;
        Some((i, self.items[i].clone()))
    }

    pub fn summary(&self) -> Option<Summary> {
        if self.items.is_empty() {
            return None;
        }
        let total = self.items.len();
        let ended = |s: &Status| matches!(s, Status::Done | Status::Failed(_));
        let done = self.items.iter().filter(|it| ended(&it.status)).count();
        let failed = self.items.iter().filter(|it| matches!(it.status, Status::Failed(_))).count();
        let current = self.items.iter().find(|it| it.status == Status::Running).map(|it| it.name.clone());
        let all_bytes: u64 = self.items.iter().map(|it| it.bytes).sum();
        let frac = if all_bytes > 0 {
            self.items.iter().filter(|it| ended(&it.status)).map(|it| it.bytes).sum::<u64>() as f32 / all_bytes as f32
        } else {
            done as f32 / total as f32
        };
        Some(Summary { total, done, failed, current, frac, finished: done == total })
    }

    /// Svuota la coda in qualunque momento (l'invio in corso lo ferma chi lo esegue).
    pub fn clear(&mut self) {
        self.items.clear();
        self.epoch += 1;
    }

    /// Esito dell'invio `i` iniziato nell'epoca `epoch`; ignorato se intanto la coda è stata svuotata.
    pub fn finish(&mut self, epoch: u64, i: usize, status: Status) {
        if epoch == self.epoch
            && let Some(it) = self.items.get_mut(i)
        {
            it.status = status;
        }
    }

    /// Toglie la coda se è finita (click sul riepilogo). Vero se è stata tolta.
    pub fn dismiss(&mut self) -> bool {
        if self.summary().is_some_and(|s| s.finished) {
            self.clear();
            return true;
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(name: &str, bytes: u64) -> Item {
        Item { name: name.into(), dest: "web:".into(), bytes, exe: "scp".into(), args: Vec::new(), status: Status::Waiting }
    }

    #[test]
    fn queue_progress() {
        let mut q = Queue::default();
        assert_eq!(q.summary(), None);
        q.items = vec![item("a", 100), item("b", 300)];
        let (i, it) = q.start_next().unwrap();
        assert_eq!((i, it.name.as_str()), (0, "a"));
        let s = q.summary().unwrap();
        assert_eq!((s.done, s.total, s.current.as_deref(), s.finished), (0, 2, Some("a"), false));
        assert!(!q.dismiss(), "una coda in corso non si chiude");
        q.items[0].status = Status::Done;
        assert!((q.summary().unwrap().frac - 0.25).abs() < 1e-6);
        q.start_next();
        q.items[1].status = Status::Failed("Permission denied".into());
        let s = q.summary().unwrap();
        assert_eq!((s.done, s.failed, s.finished), (2, 1, true));
        assert!(q.start_next().is_none());
        assert!(q.dismiss());
        assert!(q.items.is_empty());
    }

    #[test]
    fn clearing_while_running() {
        let mut q = Queue { items: vec![item("a", 1), item("b", 1)], ..Default::default() };
        let (epoch, (i, _)) = (q.epoch, q.start_next().unwrap());
        q.clear();
        assert_eq!(q.summary(), None);
        assert!(q.start_next().is_none());
        // L'esito in ritardo dell'invio fermato non tocca i file accodati dopo.
        q.items.push(item("c", 1));
        q.finish(epoch, i, Status::Failed("fermato".into()));
        assert_eq!(q.items[0].status, Status::Waiting);
        let (i, _) = q.start_next().unwrap();
        q.finish(q.epoch, i, Status::Done);
        assert!(q.summary().unwrap().finished);
    }
}
