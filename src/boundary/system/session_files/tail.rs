//! Lettura incrementale di un file JSONL dall'ultimo offset, solo righe complete.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::PathBuf;

/// Un file JSONL letto dall'ultimo offset, riga per riga.
pub(crate) struct Tail {
    pub(crate) path: PathBuf,
    offset: u64,
    pending: Vec<u8>,
}

impl Tail {
    pub(crate) fn new(path: PathBuf) -> Self {
        Self { path, offset: 0, pending: Vec::new() }
    }

    /// Passa a `feed` le righe complete aggiunte dall'ultima volta. `None` se il file è
    /// stato troncato (va riletto da capo) o non si può leggere; `Some(false)` se non c'era
    /// niente di nuovo.
    pub(crate) fn read_new(&mut self, mut feed: impl FnMut(&str)) -> Option<bool> {
        let len = std::fs::metadata(&self.path).ok()?.len();
        if len < self.offset {
            return None;
        }
        if len == self.offset {
            return Some(false);
        }
        let mut f = File::open(&self.path).ok()?;
        f.seek(SeekFrom::Start(self.offset)).ok()?;
        let mut chunk = vec![0u8; 256 * 1024];
        loop {
            let n = f.read(&mut chunk).ok()?;
            if n == 0 {
                break;
            }
            self.offset += n as u64;
            self.pending.extend_from_slice(&chunk[..n]);
            let mut start = 0;
            while let Some(i) = self.pending[start..].iter().position(|b| *b == b'\n') {
                if let Ok(line) = std::str::from_utf8(&self.pending[start..start + i]) {
                    feed(line.trim_end_matches('\r'));
                }
                start += i + 1;
            }
            self.pending.drain(..start);
        }
        // Fra una lettura e l'altra resta solo la riga incompleta: chi tiene un `Tail` per file
        // (pannello consumo, subagent) altrimenti conserva un buffer vuoto per ognuno.
        self.pending.shrink_to_fit();
        Some(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tail_reads_incrementally() {
        let dir = std::env::temp_dir().join(format!("spritzer-session-facts-tail-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("t.jsonl");
        std::fs::write(&p, "a\nb\npar").unwrap();
        let mut t = Tail::new(p.clone());
        let mut got = Vec::new();
        assert_eq!(t.read_new(|l| got.push(l.to_string())), Some(true));
        assert_eq!(got, ["a", "b"]);
        use std::io::Write;
        std::fs::OpenOptions::new().append(true).open(&p).unwrap().write_all(b"tial\n").unwrap();
        got.clear();
        t.read_new(|l| got.push(l.to_string()));
        assert_eq!(got, ["partial"]);
        assert_eq!(t.read_new(|_| {}), Some(false));
        std::fs::write(&p, "x\n").unwrap();
        assert_eq!(t.read_new(|_| {}), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn tail_keeps_no_buffer_between_reads() {
        let dir = std::env::temp_dir().join(format!("spritzer-session-facts-tail-buffer-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("t.jsonl");
        // Una riga più lunga del blocco di lettura, poi una riga incompleta.
        std::fs::write(&p, format!("{}\nresto", "x".repeat(600 * 1024))).unwrap();
        let mut t = Tail::new(p);
        let mut longest = 0;
        assert_eq!(t.read_new(|l| longest = l.len()), Some(true));
        assert_eq!(longest, 600 * 1024);
        assert_eq!(t.pending, b"resto");
        assert!(t.pending.capacity() < 1024, "capacità rimasta: {}", t.pending.capacity());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn tail_reads_only_appended_lines() {
        let dir = std::env::temp_dir().join(format!("spritzer-session-facts-tail-append-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("t.jsonl");
        std::fs::write(&p, "1\n2\n3\n").unwrap();
        let mut t = Tail::new(p.clone());
        let mut got = Vec::new();
        t.read_new(|l| got.push(l.to_string()));
        assert_eq!(got, ["1", "2", "3"]);
        use std::io::Write;
        std::fs::OpenOptions::new().append(true).open(&p).unwrap().write_all(b"4\n5\n6\n").unwrap();
        got.clear();
        let mut seen = 0;
        assert_eq!(t.read_new(|l| {
            seen += 1;
            got.push(l.to_string());
        }), Some(true));
        assert_eq!(seen, 3);
        assert_eq!(got, ["4", "5", "6"]);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
