//! Scelta dei file candidati per una ricerca (piano §5.B.0 e §5.B.1) e unione dei risultati fra
//! indice su disco, `DirtyOverlay` e documenti non salvati (§4 e §4-bis). Puro: riceve le
//! risposte dell'indice tramite il tratto [`Lookup`], così si prova con indici finti.
//!
//! Regole:
//! - sottostringa / maiuscole: trigrammi case-folded (`trigram::plan`);
//! - parola intera: gli stessi trigrammi della sottostringa (sovrainsieme). **Non** l'`IdIndex`:
//!   contiene solo gli identificatori del codice, quindi perderebbe le parole nei commenti, nelle
//!   stringhe e le parole chiave, che Cerca nei file deve trovare;
//! - regex: formula di Russ Cox; senza letterali utili → tutti;
//! - *dumb mode* (`IndexState::is_dumb`) → tutti i file;
//! - sempre: + file sporchi dell'overlay non ancora ricalcolati; − file aperti non salvati (si
//!   cercano in memoria, a parte).
//!
//! Ondata 1, agente 1e.

use super::{trigram, FileId, SearchOpts, BUCKET_SHIFT};
use std::collections::HashSet;

/// Ciò che il piano chiede all'indice (implementato da `boundary::system::index` sul `.spx`).
pub trait Lookup {
    fn file_count(&self) -> u32;
    /// File con simboli (`symbols::has_symbols`) — per la parola intera.
    fn has_symbols(&self, file: FileId) -> bool;
    /// Posting list di un identificatore case-folded.
    fn ids(&mut self, folded: &str) -> Vec<(FileId, u8)>;
    /// Bucket di un trigramma (`None` = assente).
    fn trigram(&mut self, tri: u32) -> Option<Vec<u32>>;
}

/// File da verificare.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Candidates {
    /// Tutti i file non binari del workspace (escluso `skip`).
    All { skip: HashSet<FileId> },
    /// Solo questi, crescenti.
    Some(Vec<FileId>),
}

/// Input del piano.
pub struct Request<'a> {
    pub query: &'a str,
    pub opts: SearchOpts,
    /// L'indice non è pronto: niente filtri.
    pub dumb: bool,
    /// File cambiati sul disco ma non ancora ricalcolati (sempre candidati).
    pub dirty: &'a HashSet<FileId>,
    /// File aperti con modifiche non salvate (mai dal disco).
    pub unsaved: &'a HashSet<FileId>,
}

/// Candidati per la richiesta.
pub fn candidates(req: &Request, idx: &mut dyn Lookup) -> Candidates {
    if req.dumb {
        return Candidates::All { skip: req.unsaved.clone() };
    }
    let q = super::trigram::plan(req.query, req.opts);
    candidates_with(req, idx, &q)
}

/// Come [`candidates`] ma con la formula dei trigrammi già calcolata.
pub fn candidates_with(req: &Request, idx: &mut dyn Lookup, tri_query: &trigram::Query) -> Candidates {
    let all = || Candidates::All { skip: req.unsaved.clone() };
    if req.dumb {
        return all();
    }
    let n = idx.file_count();
    let mut found: Vec<FileId> = match tri_files(tri_query, idx, n) {
        Some(t) => t,
        None => return all(),
    };
    found.extend(req.dirty.iter().copied());
    found.retain(|f| !req.unsaved.contains(f));
    found.sort_unstable();
    found.dedup();
    Candidates::Some(found)
}

/// File ammessi dalla formula (`None` = tutti), espandendo i bucket e limitandoli a `n` file.
fn tri_files(q: &trigram::Query, idx: &mut dyn Lookup, n: u32) -> Option<Vec<FileId>> {
    let buckets = trigram::eval(q, &mut |t| idx.trigram(t))?;
    let per = 1u32 << BUCKET_SHIFT;
    let mut out = Vec::new();
    for b in buckets {
        let start = (b as u64) << BUCKET_SHIFT;
        let end = (start + per as u64).min(n as u64);
        let mut f = start;
        while f < end {
            out.push(f as FileId);
            f += 1;
        }
    }
    Some(out)
}

/// La query è un identificatore singolo (lettere, cifre, `_`, non inizia con una cifra).
pub fn is_identifier(q: &str) -> bool {
    let mut cs = q.chars();
    matches!(cs.next(), Some(c) if c.is_alphabetic() || c == '_') && cs.all(|c| c.is_alphanumeric() || c == '_')
}

#[cfg(test)]
mod tests {
    use super::*;
    use trigram::Query;

    struct Fake {
        n: u32,
        syms: Vec<bool>,
        ids: Vec<(FileId, u8)>,
        tris: Vec<(u32, Vec<u32>)>,
    }
    impl Lookup for Fake {
        fn file_count(&self) -> u32 {
            self.n
        }
        fn has_symbols(&self, f: FileId) -> bool {
            self.syms[f as usize]
        }
        fn ids(&mut self, _: &str) -> Vec<(FileId, u8)> {
            self.ids.clone()
        }
        fn trigram(&mut self, t: u32) -> Option<Vec<u32>> {
            self.tris.iter().find(|(k, _)| *k == t).map(|(_, v)| v.clone())
        }
    }

    fn set(v: &[u32]) -> HashSet<FileId> {
        v.iter().copied().collect()
    }

    fn fake() -> Fake {
        Fake { n: 20, syms: (0..20).map(|i| i < 10).collect(), ids: vec![(2, 2), (5, 1)], tris: vec![] }
    }

    #[test]
    fn dumb_e_tutti() {
        let d = set(&[1]);
        let u = set(&[7]);
        let req = Request { query: "abc", opts: SearchOpts::default(), dumb: true, dirty: &d, unsaved: &u };
        assert_eq!(candidates(&req, &mut fake()), Candidates::All { skip: u.clone() });
    }

    #[test]
    fn formula_all_da_tutti() {
        let (d, u) = (set(&[]), set(&[3]));
        let req = Request { query: "ab", opts: SearchOpts::default(), dumb: false, dirty: &d, unsaved: &u };
        assert_eq!(candidates_with(&req, &mut fake(), &Query::All), Candidates::All { skip: u.clone() });
    }

    #[test]
    fn trigrammi_bucket_dirty_unsaved() {
        let t = trigram::tri(b'a', b'b', b'c');
        let mut f = fake();
        f.tris.push((t, vec![0, 2])); // file 0..8 e 16..20 (limitato a 20)
        let (d, u) = (set(&[9, 1]), set(&[3]));
        let req = Request { query: "abc", opts: SearchOpts::default(), dumb: false, dirty: &d, unsaved: &u };
        let got = candidates_with(&req, &mut f, &Query::Tri(t));
        let mut want: Vec<u32> = (0..8).chain(16..20).chain([9]).filter(|&x| x != 3).collect();
        want.sort();
        assert_eq!(got, Candidates::Some(want));
    }

    #[test]
    fn trigramma_assente_solo_dirty() {
        let (d, u) = (set(&[4]), set(&[]));
        let req = Request { query: "zzz", opts: SearchOpts::default(), dumb: false, dirty: &d, unsaved: &u };
        let got = candidates_with(&req, &mut fake(), &Query::Tri(trigram::tri(b'z', b'z', b'z')));
        assert_eq!(got, Candidates::Some(vec![4]));
    }

    #[test]
    fn parola_intera_usa_i_trigrammi_non_gli_id() {
        // Le parole nei commenti e nelle stringhe non sono nell'IdIndex: si filtra coi trigrammi.
        let t = trigram::tri(b'f', b'o', b'o');
        let mut f = fake();
        f.tris.push((t, vec![1]));
        let (d, u) = (set(&[]), set(&[]));
        let opts = SearchOpts { whole_word: true, ..Default::default() };
        let req = Request { query: "foo", opts, dumb: false, dirty: &d, unsaved: &u };
        let got = candidates_with(&req, &mut f, &Query::Tri(t));
        assert_eq!(got, Candidates::Some((8..16).collect()));
    }

    #[test]
    fn identificatore() {
        assert!(is_identifier("foo_1"));
        assert!(!is_identifier("1foo"));
        assert!(!is_identifier("a b"));
        assert!(!is_identifier(""));
    }
}
