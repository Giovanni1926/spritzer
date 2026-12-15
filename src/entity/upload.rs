//! File trascinati su un terminale: testo da incollare nei terminali locali e coda degli invii
//! verso le macchine SSH (eseguiti da src/boundary/system/upload.rs).

use std::path::PathBuf;

/// Percorsi da scrivere nel terminale: separati da spazio, tra virgolette doppie quelli con
/// spazi o caratteri speciali delle shell (vale per PowerShell, cmd e bash).
pub fn paste_text(paths: &[PathBuf]) -> String {
    paths
        .iter()
        .map(|p| {
            let s = p.to_string_lossy();
            let special = s.is_empty() || s.chars().any(|c| c.is_whitespace() || "&()[]{}^=;!'+,`~$#@%|<>\"".contains(c));
            if special { format!("\"{s}\"") } else { s.into_owned() }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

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

/// Coda degli invii: si svuota quando l'utente chiude il riepilogo finale.
#[derive(Default, Debug)]
pub struct Queue {
    pub items: Vec<Item>,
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

    /// Toglie la coda se è finita (click sul riepilogo). Vero se è stata tolta.
    pub fn dismiss(&mut self) -> bool {
        if self.summary().is_some_and(|s| s.finished) {
            self.items.clear();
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
    fn paste_quotes_only_when_needed() {
        let p = [PathBuf::from("C:\\src\\main.rs"), PathBuf::from("C:\\Documenti utente\\a.txt"), PathBuf::from("C:\\x&y")];
        assert_eq!(paste_text(&p), "C:\\src\\main.rs \"C:\\Documenti utente\\a.txt\" \"C:\\x&y\"");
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
}
