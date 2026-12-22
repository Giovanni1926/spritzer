//! Elenco compatto dei file di un workspace (la `FileTable` tenuta in RAM): tutti i percorsi in
//! un'unica stringa con la fine di ognuno, e `mtime`, `size`, linguaggio in vettori paralleli.
//! Su 105 000 file costa circa la metà di un `Vec<FileEntry>` (una `String` per percorso, con
//! le sue intestazioni e il costo dell'allocatore), e si libera in un colpo solo.
//!
//! Ordine e significato come la `FileTable`: la posizione è il `FileId`, i percorsi sono
//! relativi alla cartella del workspace con separatore `/`, ordinati per byte quando l'elenco
//! viene dall'indice o dalla scoperta.

use super::FileEntry;
use crate::entity::text::syntax::Lang;

/// Un file dell'elenco, preso in prestito: stessi campi di [`FileEntry`], percorso senza copia.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FileRef<'a> {
    pub path: &'a str,
    pub mtime: i64,
    pub size: u64,
    pub lang: Lang,
}

impl FileRef<'_> {
    pub fn to_entry(self) -> FileEntry {
        FileEntry { path: self.path.to_string(), mtime: self.mtime, size: self.size, lang: self.lang }
    }
}

impl FileEntry {
    /// Vista della voce come [`FileRef`].
    pub fn view(&self) -> FileRef<'_> {
        FileRef { path: &self.path, mtime: self.mtime, size: self.size, lang: self.lang }
    }
}

/// Elenco compatto (vedi il modulo).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FileList {
    /// Percorsi uno dopo l'altro, senza separatori.
    text: String,
    /// Fine di ogni percorso in `text` (l'inizio è la fine del precedente).
    ends: Vec<u32>,
    mtimes: Vec<i64>,
    sizes: Vec<u64>,
    langs: Vec<Lang>,
}

impl FileList {
    /// Elenco vuoto con spazio per `n` file e `text` byte di percorsi.
    pub fn with_capacity(n: usize, text: usize) -> Self {
        Self {
            text: String::with_capacity(text),
            ends: Vec::with_capacity(n),
            mtimes: Vec::with_capacity(n),
            sizes: Vec::with_capacity(n),
            langs: Vec::with_capacity(n),
        }
    }

    pub fn push(&mut self, path: &str, mtime: i64, size: u64, lang: Lang) {
        self.text.push_str(path);
        // Oltre 4 GB di percorsi (decine di milioni di file) non si arriva.
        self.ends.push(u32::try_from(self.text.len()).unwrap_or(u32::MAX));
        self.mtimes.push(mtime);
        self.sizes.push(size);
        self.langs.push(lang);
    }

    pub fn len(&self) -> usize {
        self.ends.len()
    }

    pub fn is_empty(&self) -> bool {
        self.ends.is_empty()
    }

    /// Percorso del file `i` (panic fuori dai limiti, come l'indicizzazione di un `Vec`).
    pub fn path(&self, i: usize) -> &str {
        let start = if i == 0 { 0 } else { self.ends[i - 1] as usize };
        &self.text[start..self.ends[i] as usize]
    }

    pub fn get(&self, i: usize) -> Option<FileRef<'_>> {
        (i < self.len()).then(|| FileRef { path: self.path(i), mtime: self.mtimes[i], size: self.sizes[i], lang: self.langs[i] })
    }

    pub fn iter(&self) -> impl DoubleEndedIterator<Item = FileRef<'_>> + ExactSizeIterator + '_ {
        (0..self.len()).map(|i| FileRef { path: self.path(i), mtime: self.mtimes[i], size: self.sizes[i], lang: self.langs[i] })
    }

    /// Posizione del percorso in un elenco ordinato (ricerca binaria).
    pub fn find(&self, path: &str) -> Option<usize> {
        let i = self.partition_point(|p| p < path);
        (i < self.len() && self.path(i) == path).then_some(i)
    }

    /// Primo file per cui `pred` sul percorso è falso (elenco partizionato da `pred`).
    pub fn partition_point(&self, mut pred: impl FnMut(&str) -> bool) -> usize {
        let (mut lo, mut hi) = (0, self.len());
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            if pred(self.path(mid)) {
                lo = mid + 1;
            } else {
                hi = mid;
            }
        }
        lo
    }

    /// File sotto la cartella `dir` (relativa, senza `/` finale) in un elenco ordinato: posizione
    /// e percorso.
    pub fn under(&self, dir: &str) -> impl Iterator<Item = (usize, &str)> {
        let prefix = format!("{dir}/");
        let start = self.partition_point(|p| p < prefix.as_str());
        (start..self.len()).map(move |i| (i, self.path(i))).take_while(move |(_, p)| p.starts_with(&prefix))
    }

    /// Stesso contenuto di `entries`, voce per voce?
    pub fn same_as(&self, entries: &[FileEntry]) -> bool {
        self.len() == entries.len() && self.iter().zip(entries).all(|(a, b)| a == b.view())
    }

    /// Copia come `Vec<FileEntry>` (per la costruzione e la scrittura del `.spx`).
    pub fn to_vec(&self) -> Vec<FileEntry> {
        self.iter().map(|f| f.to_entry()).collect()
    }

    /// Libera la capacità in più (dopo l'ultima `push`).
    pub fn shrink_to_fit(&mut self) {
        self.text.shrink_to_fit();
        self.ends.shrink_to_fit();
        self.mtimes.shrink_to_fit();
        self.sizes.shrink_to_fit();
        self.langs.shrink_to_fit();
    }

    /// Byte allocati (capacità), per le misure.
    #[cfg(test)]
    pub fn heap_bytes(&self) -> usize {
        self.text.capacity() + self.ends.capacity() * 4 + self.mtimes.capacity() * 8 + self.sizes.capacity() * 8 + self.langs.capacity()
    }
}

impl From<&[FileEntry]> for FileList {
    fn from(v: &[FileEntry]) -> Self {
        let mut l = FileList::with_capacity(v.len(), v.iter().map(|f| f.path.len()).sum());
        for f in v {
            l.push(&f.path, f.mtime, f.size, f.lang);
        }
        l
    }
}

impl From<Vec<FileEntry>> for FileList {
    fn from(v: Vec<FileEntry>) -> Self {
        FileList::from(v.as_slice())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fe(path: &str, mtime: i64, size: u64, lang: Lang) -> FileEntry {
        FileEntry { path: path.into(), mtime, size, lang }
    }

    fn sample() -> Vec<FileEntry> {
        vec![
            fe("a.rs", -5, 0, Lang::Rust),
            fe("b/c.sql", i64::MAX / 2, u64::MAX, Lang::Sql),
            fe("b/città.md", 1_700_000_000, 42, Lang::Markdown),
            fe("b/d/e.txt", 1, 1, Lang::Plain),
            fe("z", 0, 7, Lang::Plain),
        ]
    }

    #[test]
    fn equivalente_al_vec() {
        let v = sample();
        let l = FileList::from(v.as_slice());
        assert_eq!(l.len(), v.len());
        assert!(!l.is_empty() && FileList::default().is_empty());
        assert_eq!(l.to_vec(), v);
        assert!(l.same_as(&v));
        for (i, e) in v.iter().enumerate() {
            assert_eq!(l.path(i), e.path);
            assert_eq!(l.get(i), Some(e.view()));
            assert_eq!(l.get(i).unwrap().to_entry(), *e);
            assert_eq!(l.find(&e.path), Some(i));
        }
        assert_eq!(l.get(v.len()), None);
        assert_eq!(l.iter().next_back().map(|f| f.path), Some("z"));
        assert_eq!(l.iter().len(), v.len());
        // Ricerca binaria e partizione come sullo slice.
        for p in ["", "a", "a.rs", "b/", "b/c", "b/d/", "y", "zz"] {
            assert_eq!(l.find(p), v.binary_search_by(|e| e.path.as_str().cmp(p)).ok(), "{p}");
            assert_eq!(l.partition_point(|x| x < p), v.partition_point(|e| e.path.as_str() < p), "{p}");
        }
        let mut w = v.clone();
        w[2].size = 43;
        assert!(!l.same_as(&w) && !l.same_as(&v[..4]));
        assert_ne!(l, FileList::from(w));
        assert_eq!(l, FileList::from(v.clone()));
    }

    #[test]
    fn meno_memoria_del_vec() {
        let v: Vec<FileEntry> =
            (0..10_000).map(|i| fe(&format!("src/mod{:03}/sub{:02}/file{i:05}.java", i / 100, i % 37), i, i as u64, Lang::Java)).collect();
        let mut l = FileList::from(v.as_slice());
        l.shrink_to_fit();
        let old = v.len() * std::mem::size_of::<FileEntry>() + v.iter().map(|f| f.path.capacity()).sum::<usize>();
        assert!(l.heap_bytes() * 10 < old * 7, "{} contro {old}", l.heap_bytes());
    }
}
