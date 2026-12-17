//! Matcher a salti per Cerca file (piano §5.A.2), in stile `MinusculeMatcher` di IntelliJ:
//! lettere in ordine anche non contigue (`FiTr` → `file_tree.rs`), `/` nella query vincola il
//! segmento di cartella (`exp/ed` → `explorer/editor.rs`), spazi separano più token. Bonus per
//! corrispondenze nel nome del file, inizi parola (dopo `/`, `_`, `-`, `.`), gobbe CamelCase,
//! caratteri consecutivi e percorsi più corti.
//!
//! Ondata 1, agente 1d.

use std::cmp::{Ordering, Reverse};
use std::collections::BinaryHeap;

/// Risultato per un candidato.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Match {
    /// Indice del candidato nella lista passata a [`rank`].
    pub index: u32,
    /// Più alto = migliore.
    pub score: i32,
    /// Byte dei caratteri trovati nel percorso, crescenti (per l'evidenziazione).
    pub positions: Vec<u32>,
}

const NEG: i32 = i32::MIN / 2;
const BASE: i32 = 10;
const CASE_EXACT_UPPER: i32 = 15;
const CASE_EXACT_LOWER: i32 = 1;
const UPPER_ON_LOWER: i32 = -5;
const WORD_START: i32 = 30;
const HUMP: i32 = 25;
const IN_FILENAME: i32 = 15;
const FILENAME_START: i32 = 20;
const CONSECUTIVE: i32 = 20;
const GAP: i32 = 3;

fn fold(c: char) -> char {
    if c.is_ascii() { c.to_ascii_lowercase() } else { c.to_lowercase().next().unwrap_or(c) }
}

/// Ogni carattere dei token compare nel percorso, in ordine (senza allocare).
fn subsequence(token: &str, path: &str) -> bool {
    let mut p = path.chars();
    token.chars().all(|q| {
        let q = fold(q);
        p.any(|c| fold(c) == q)
    })
}

/// Punteggio di un singolo token (senza spazi) contro il percorso.
fn score_token(token: &str, path: &str) -> Option<(i32, Vec<u32>)> {
    let q: Vec<char> = token.chars().collect();
    let p: Vec<(u32, char)> = path.char_indices().map(|(i, c)| (i as u32, c)).collect();
    let (m, n) = (q.len(), p.len());
    if m == 0 {
        return Some((0, Vec::new()));
    }
    if m > n {
        return None;
    }
    let qf: Vec<char> = q.iter().map(|&c| fold(c)).collect();
    let pf: Vec<char> = p.iter().map(|&(_, c)| fold(c)).collect();
    let has_slash = q.contains(&'/');
    // Segmento di cartella di ogni carattere (lo `/` appartiene a quello che chiude).
    let mut seg = Vec::with_capacity(n);
    let mut s = 0u32;
    for &(_, c) in &p {
        seg.push(s);
        if c == '/' {
            s += 1;
        }
    }
    let fstart = p.iter().rposition(|&(_, c)| c == '/').map_or(0, |i| i + 1);

    let ch = |i: usize, j: usize| -> i32 {
        let (qo, c) = (q[i], p[j].1);
        if qf[i] == '/' {
            return 5;
        }
        let mut sc = BASE;
        if qo.is_uppercase() {
            sc += if c == qo { CASE_EXACT_UPPER } else { UPPER_ON_LOWER };
        } else if c == qo {
            sc += CASE_EXACT_LOWER;
        }
        let prev = if j > 0 { Some(p[j - 1].1) } else { None };
        match prev {
            None => sc += WORD_START,
            Some(pc) if matches!(pc, '/' | '_' | '-' | '.' | ' ') => sc += WORD_START,
            Some(pc) if c.is_uppercase() && (pc.is_lowercase() || pc.is_ascii_digit()) => sc += HUMP,
            _ => {}
        }
        if j >= fstart {
            sc += IN_FILENAME;
            if j == fstart {
                sc += FILENAME_START;
            }
        }
        sc
    };

    let mut best = vec![NEG; m * n];
    let mut from = vec![u32::MAX; m * n];
    for j in 0..n {
        if pf[j] == qf[0] {
            best[j] = ch(0, j);
        }
    }
    for i in 1..m {
        let constrained = has_slash && qf[i] != '/' && qf[i - 1] != '/';
        let mut far = NEG; // miglior `best[i-1][k]` con k <= j-2 (nello stesso segmento se vincolato)
        let mut far_k = u32::MAX;
        for j in i..n {
            if constrained && seg[j] != seg[j - 1] {
                far = NEG;
            } else if j >= 2 {
                let k = j - 2;
                let v = best[(i - 1) * n + k];
                if v > far && (!constrained || seg[k] == seg[j]) {
                    far = v;
                    far_k = k as u32;
                }
            }
            if pf[j] != qf[i] {
                continue;
            }
            let mut cand = NEG;
            let mut cand_k = u32::MAX;
            let prev = best[(i - 1) * n + j - 1];
            if prev > NEG && (!constrained || seg[j - 1] == seg[j]) {
                cand = prev + CONSECUTIVE;
                cand_k = (j - 1) as u32;
            }
            if far > NEG && far - GAP > cand {
                cand = far - GAP;
                cand_k = far_k;
            }
            if cand > NEG {
                best[i * n + j] = cand + ch(i, j);
                from[i * n + j] = cand_k;
            }
        }
    }
    let (mut j, mut top) = (usize::MAX, NEG);
    for k in 0..n {
        let v = best[(m - 1) * n + k];
        if v > top {
            top = v;
            j = k;
        }
    }
    if top <= NEG {
        return None;
    }
    let mut pos = vec![0u32; m];
    for i in (0..m).rev() {
        pos[i] = p[j].0;
        if i > 0 {
            j = from[i * n + j] as usize;
        }
    }
    Some((top, pos))
}

/// Punteggio di un percorso (relativo, `/`); `None` se non corrisponde.
pub fn score(query: &str, path: &str) -> Option<(i32, Vec<u32>)> {
    let mut total = 0;
    let mut positions: Vec<u32> = Vec::new();
    for token in query.split_whitespace() {
        let (s, pos) = score_token(token, path)?;
        total += s;
        positions.extend(pos);
    }
    positions.sort_unstable();
    positions.dedup();
    // Percorsi più corti leggermente avanti.
    total -= (path.len() as i32) / 8;
    Some((total, positions))
}

struct Entry<'a> {
    score: i32,
    path: &'a str,
    index: u32,
    positions: Vec<u32>,
}

impl Entry<'_> {
    /// `Greater` = migliore.
    fn key_cmp(&self, o: &Self) -> Ordering {
        self.score
            .cmp(&o.score)
            .then_with(|| o.path.len().cmp(&self.path.len()))
            .then_with(|| o.path.cmp(self.path))
            .then_with(|| o.index.cmp(&self.index))
    }
}
impl PartialEq for Entry<'_> {
    fn eq(&self, o: &Self) -> bool {
        self.key_cmp(o) == Ordering::Equal
    }
}
impl Eq for Entry<'_> {}
impl PartialOrd for Entry<'_> {
    fn partial_cmp(&self, o: &Self) -> Option<Ordering> {
        Some(self.cmp(o))
    }
}
impl Ord for Entry<'_> {
    fn cmp(&self, o: &Self) -> Ordering {
        self.key_cmp(o)
    }
}

/// I migliori `limit` candidati per punteggio decrescente (a parità: percorso più corto, poi
/// ordine alfabetico). Query vuota: i primi `limit` nell'ordine dato.
pub fn rank<'a>(query: &str, paths: impl Iterator<Item = &'a str>, limit: usize) -> Vec<Match> {
    if limit == 0 {
        return Vec::new();
    }
    let empty = query.split_whitespace().next().is_none();
    if empty {
        return paths
            .take(limit)
            .enumerate()
            .map(|(i, _)| Match { index: i as u32, score: 0, positions: Vec::new() })
            .collect();
    }
    let mut heap: BinaryHeap<Reverse<Entry<'a>>> = BinaryHeap::with_capacity(limit + 1);
    for (i, path) in paths.enumerate() {
        // Scarto veloce, senza allocare.
        if !query.split_whitespace().all(|t| subsequence(t, path)) {
            continue;
        }
        let Some((score, positions)) = score(query, path) else { continue };
        let e = Entry { score, path, index: i as u32, positions };
        if heap.len() < limit {
            heap.push(Reverse(e));
        } else if heap.peek().is_some_and(|w| e > w.0) {
            heap.pop();
            heap.push(Reverse(e));
        }
    }
    let mut v: Vec<Entry> = heap.into_iter().map(|r| r.0).collect();
    v.sort_by(|a, b| b.key_cmp(a));
    v.into_iter().map(|e| Match { index: e.index, score: e.score, positions: e.positions }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn top(query: &str, paths: &[&str]) -> Vec<String> {
        rank(query, paths.iter().copied(), 10).into_iter().map(|m| paths[m.index as usize].to_string()).collect()
    }

    #[test]
    fn empty_query_keeps_order() {
        let r = rank("", ["b", "a", "c"].into_iter(), 2);
        assert_eq!(r.iter().map(|m| m.index).collect::<Vec<_>>(), [0, 1]);
        assert!(r.iter().all(|m| m.positions.is_empty()));
        assert!(score("  ", "x").is_some());
    }

    #[test]
    fn subsequence_and_no_match() {
        assert!(score("xyz", "src/file_tree.rs").is_none());
        assert!(score("ftr", "src/file_tree.rs").is_some());
        assert!(score("ftrr", "ft").is_none());
        assert!(score("longerquery", "ab").is_none());
    }

    #[test]
    fn camel_hump_query() {
        let r = top("FiTr", &["src/fixture_trace.rs", "src/file_tree.rs", "src/FileTree.java", "docs/other.md"]);
        assert_eq!(r.len(), 3);
        assert!(r[..2].contains(&"src/file_tree.rs".to_string()));
        assert!(r[..2].contains(&"src/FileTree.java".to_string()));
    }

    #[test]
    fn slash_constrains_segments() {
        let r = top("exp/ed", &["src/explorer/editor.rs", "src/x/e/p/ed.rs", "src/editor/explorer.rs"]);
        assert_eq!(r[0], "src/explorer/editor.rs");
        assert!(!r.contains(&"src/x/e/p/ed.rs".to_string()));
    }

    #[test]
    fn filename_beats_directory() {
        let r = top("main", &["main/zzz.rs", "src/main.rs"]);
        assert_eq!(r[0], "src/main.rs");
    }

    #[test]
    fn multiple_tokens_all_required() {
        let r = top("edit rs", &["src/editor.rs", "src/editor.txt", "src/other.rs"]);
        assert_eq!(r, ["src/editor.rs"]);
    }

    #[test]
    fn shorter_wins_on_tie() {
        let r = top("a", &["dir/aaa", "a"]);
        assert_eq!(r[0], "a");
    }

    #[test]
    fn positions_are_bytes() {
        let (_, pos) = score("ér", "é/ér").unwrap();
        // `é` = 2 byte: "é/" occupa 0..3, poi `é` a 3 e `r` a 5.
        assert_eq!(pos, [3, 5]);
        assert!(score("É", "dir/é.txt").is_some());
    }

    #[test]
    fn limit_and_order() {
        let paths: Vec<String> = (0..50).map(|i| format!("d{i}/file{i}.rs")).collect();
        let r = rank("file", paths.iter().map(String::as_str), 5);
        assert_eq!(r.len(), 5);
        assert!(r.windows(2).all(|w| w[0].score >= w[1].score));
    }
}
