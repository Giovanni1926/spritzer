//! Differenze di un file come le mostra la chat. Gli agenti le danno in due forme: patch unificata
//! (Codex, opencode) o testo prima e dopo (Claude Code, ACP).

use crate::entity::prompt::instructions::{DiffOp, diff_lines};
use serde::{Deserialize, Serialize};

/// Righe uguali tenute attorno a ogni modifica.
const CONTEXT: usize = 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineKind {
    Same,
    Added,
    Removed,
}

/// Riga di un diff. In JSON è una stringa con il segno davanti, come in una patch.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "String", into = "String")]
pub struct DiffLine {
    pub kind: LineKind,
    pub text: String,
}

impl From<String> for DiffLine {
    fn from(s: String) -> Self {
        let kind = match s.as_bytes().first() {
            Some(b'+') => LineKind::Added,
            Some(b'-') => LineKind::Removed,
            _ => LineKind::Same,
        };
        let text = if s.starts_with(['+', '-', ' ']) { s[1..].to_string() } else { s };
        Self { kind, text }
    }
}

impl From<DiffLine> for String {
    fn from(l: DiffLine) -> Self {
        let sign = match l.kind {
            LineKind::Same => ' ',
            LineKind::Added => '+',
            LineKind::Removed => '-',
        };
        format!("{sign}{}", l.text)
    }
}

/// Gruppo di righe vicine. I numeri di riga partono da 1.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Hunk {
    pub old_start: u32,
    pub new_start: u32,
    pub lines: Vec<DiffLine>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct FileDiff {
    pub hunks: Vec<Hunk>,
}

impl FileDiff {
    /// Diff fra due testi. Per un file nuovo `old` è vuoto, per uno eliminato lo è `new`.
    pub fn from_texts(old: &str, new: &str) -> Self {
        let (a, b): (Vec<&str>, Vec<&str>) = (old.lines().collect(), new.lines().collect());
        // Le parti uguali in testa e in coda sono quasi tutto il file: il confronto riga per riga
        // si fa solo in mezzo.
        let head = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
        let tail = a[head..].iter().rev().zip(b[head..].iter().rev()).take_while(|(x, y)| x == y).count();
        let line = |kind, t: &str| DiffLine { kind, text: t.to_string() };
        let first = head.saturating_sub(CONTEXT);
        let mut lines: Vec<DiffLine> = a[first..head].iter().map(|t| line(LineKind::Same, t)).collect();
        lines.extend(diff_lines(&a[head..a.len() - tail], &b[head..b.len() - tail]).into_iter().map(|op| match op {
            DiffOp::Same(text) => DiffLine { kind: LineKind::Same, text },
            DiffOp::Removed(text) => DiffLine { kind: LineKind::Removed, text },
            DiffOp::Added(text) => DiffLine { kind: LineKind::Added, text },
        }));
        lines.extend(a[a.len() - tail..].iter().take(CONTEXT).map(|t| line(LineKind::Same, t)));
        Self { hunks: split_hunks(lines, first as u32 + 1) }
    }

    /// Diff da una patch unificata di un solo file; le intestazioni si saltano.
    pub fn from_unified(patch: &str) -> Self {
        let mut hunks: Vec<Hunk> = Vec::new();
        // Righe che il gruppo aperto deve ancora avere: così `--- x` dentro un gruppo è una riga
        // tolta e non l'intestazione di un file.
        let (mut old_left, mut new_left) = (0u32, 0u32);
        for l in patch.lines() {
            if old_left == 0 && new_left == 0 {
                if let Some((old, new)) = hunk_header(l) {
                    (old_left, new_left) = (old.1, new.1);
                    hunks.push(Hunk { old_start: old.0, new_start: new.0, lines: Vec::new() });
                }
                continue;
            }
            // «\ No newline at end of file»
            if l.starts_with('\\') {
                continue;
            }
            let line = DiffLine::from(l.to_string());
            if line.kind != LineKind::Added {
                old_left = old_left.saturating_sub(1);
            }
            if line.kind != LineKind::Removed {
                new_left = new_left.saturating_sub(1);
            }
            if let Some(h) = hunks.last_mut() {
                h.lines.push(line);
            }
        }
        Self { hunks }
    }

    pub fn is_empty(&self) -> bool {
        self.hunks.is_empty()
    }

    /// Righe aggiunte e tolte.
    pub fn counts(&self) -> (usize, usize) {
        let count = |k| self.hunks.iter().flat_map(|h| &h.lines).filter(|l| l.kind == k).count();
        (count(LineKind::Added), count(LineKind::Removed))
    }

    /// Prima riga cambiata nel file nuovo (per aprire l'editor lì).
    pub fn first_line(&self) -> Option<u32> {
        let h = self.hunks.first()?;
        let same = h.lines.iter().take_while(|l| l.kind == LineKind::Same).count() as u32;
        Some((h.new_start + same).max(1))
    }
}

/// Toglie i tratti uguali lunghi e divide in gruppi; `start` è la riga (nei due file) della prima.
fn split_hunks(lines: Vec<DiffLine>, start: u32) -> Vec<Hunk> {
    let changed: Vec<usize> = lines.iter().enumerate().filter(|(_, l)| l.kind != LineKind::Same).map(|(i, _)| i).collect();
    // Intervalli [da, a) da tenere, uniti quando si toccano.
    let mut keep: Vec<(usize, usize)> = Vec::new();
    for i in changed {
        let (from, to) = (i.saturating_sub(CONTEXT), (i + CONTEXT + 1).min(lines.len()));
        match keep.last_mut() {
            Some(last) if from <= last.1 => last.1 = to,
            _ => keep.push((from, to)),
        }
    }
    let (mut old, mut new) = (start, start);
    let mut hunks = Vec::new();
    let mut ranges = keep.into_iter().peekable();
    let mut open: Option<Hunk> = None;
    for (i, l) in lines.into_iter().enumerate() {
        let Some(&(from, to)) = ranges.peek() else { break };
        if i == from {
            open = Some(Hunk { old_start: old, new_start: new, lines: Vec::new() });
        }
        if l.kind != LineKind::Added {
            old += 1;
        }
        if l.kind != LineKind::Removed {
            new += 1;
        }
        if let Some(h) = &mut open {
            h.lines.push(l);
        }
        if i + 1 == to {
            hunks.extend(open.take());
            ranges.next();
        }
    }
    hunks
}

/// `@@ -12,5 +12,7 @@ …` → (inizio, righe) dei due file.
fn hunk_header(l: &str) -> Option<((u32, u32), (u32, u32))> {
    let mut parts = l.strip_prefix("@@ -")?.split_whitespace();
    let range = |s: &str| -> Option<(u32, u32)> {
        let (start, len) = s.split_once(',').unwrap_or((s, "1"));
        Some((start.parse().ok()?, len.parse().ok()?))
    };
    Some((range(parts.next()?)?, range(parts.next()?.strip_prefix('+')?)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(h: &Hunk) -> Vec<String> {
        h.lines.iter().cloned().map(String::from).collect()
    }

    #[test]
    fn texts_become_hunks_with_line_numbers() {
        let old: String = (1..=30).map(|i| format!("r{i}\n")).collect();
        let new = old.replace("r5\n", "r5b\nnuova\n").replace("r25\n", "");
        let d = FileDiff::from_texts(&old, &new);
        assert_eq!(d.counts(), (2, 2));
        assert_eq!(d.hunks.len(), 2);
        assert_eq!((d.hunks[0].old_start, d.hunks[0].new_start), (2, 2));
        assert_eq!(lines(&d.hunks[0]), [" r2", " r3", " r4", "-r5", "+r5b", "+nuova", " r6", " r7", " r8"]);
        assert_eq!((d.hunks[1].old_start, d.hunks[1].new_start), (22, 23));
        assert_eq!(lines(&d.hunks[1]), [" r22", " r23", " r24", "-r25", " r26", " r27", " r28"]);
        assert_eq!(d.first_line(), Some(5));
    }

    #[test]
    fn new_deleted_and_equal_files() {
        let d = FileDiff::from_texts("", "a\nb\n");
        assert_eq!((d.counts(), d.hunks[0].new_start, d.first_line()), ((2, 0), 1, Some(1)));
        assert_eq!(FileDiff::from_texts("a\nb\n", "").counts(), (0, 2));
        assert!(FileDiff::from_texts("a\n", "a\n").is_empty());
        assert_eq!(FileDiff::default().first_line(), None);
    }

    #[test]
    fn unified_patch_is_read_by_counted_lines() {
        let patch = "diff --git a/x b/x\n--- a/x\n+++ b/x\n@@ -10,3 +10,3 @@ fn f() {\n a\n--- commento\n+++ altro\n b\n\\ No newline at end of file\n@@ -40 +40,2 @@\n z\n+w\n";
        let d = FileDiff::from_unified(patch);
        assert_eq!(d.hunks.len(), 2);
        assert_eq!(lines(&d.hunks[0]), [" a", "--- commento", "+++ altro", " b"]);
        assert_eq!((d.hunks[1].old_start, d.counts()), (40, (2, 1)));
        assert!(FileDiff::from_unified("niente di utile").is_empty());
    }

    #[test]
    fn json_lines_keep_their_sign() {
        let d = FileDiff::from_texts("- voce\n", "+ voce\nè\n");
        let json = serde_json::to_string(&d).unwrap();
        assert!(json.contains("\"-- voce\"") && json.contains("\"++ voce\""), "{json}");
        assert_eq!(serde_json::from_str::<FileDiff>(&json).unwrap(), d);
        assert_eq!(DiffLine::from("è".to_string()).text, "è", "senza segno: riga uguale");
    }
}
