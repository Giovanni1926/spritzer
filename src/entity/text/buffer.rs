//! Buffer di testo dell'editor: righe, cursore/selezione, modifiche con annulla/ripeti.
//!
//! Le colonne sono offset in byte dentro la riga (sempre su un confine di carattere UTF-8);
//! le colonne "visive" contano le celle a schermo (tab fino al multiplo di `TAB`, caratteri
//! larghi = 2). Ogni modifica è una sostituzione di un intervallo: l'annulla rimette il testo
//! tolto; le battute consecutive e le cancellazioni consecutive si fondono in un solo passo.

use super::search::{MAX_MATCHES, Searcher};
use super::wrap::Wrap;

pub const TAB: usize = 4;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Pos {
    pub line: usize,
    pub col: usize,
}

impl Pos {
    pub fn new(line: usize, col: usize) -> Self {
        Self { line, col }
    }
}

/// Tipo di modifica, per fondere i passi di annulla.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Type,
    Delete,
    Other,
}

#[derive(Clone, Debug)]
struct Edit {
    id: u64,
    kind: Kind,
    start: Pos,
    removed: String,
    inserted: String,
    /// (cursore, ancora) prima e dopo.
    before: (Pos, Pos),
    after: (Pos, Pos),
}

pub struct Buffer {
    pub lines: Vec<String>,
    pub cursor: Pos,
    /// Altro capo della selezione (= cursore se non c'è selezione).
    pub anchor: Pos,
    /// Colonna visiva da mantenere spostandosi su/giù.
    pub goal: Option<usize>,
    undo: Vec<Edit>,
    redo: Vec<Edit>,
    next_id: u64,
    saved_id: u64,
    /// Cresce a ogni modifica (per le cache di chi disegna).
    pub version: u64,
    /// Prima riga cambiata dall'ultima volta che qualcuno l'ha azzerata (`usize::MAX` = nessuna).
    pub dirty_from: usize,
    /// Timbro dell'ultima modifica che ha toccato ogni riga (per le cache per riga, come il
    /// a capo automatico): stesso indice di `lines`.
    pub line_stamps: Vec<u64>,
    /// Ultima istantanea del testo per `snapshot` (`version`, testo).
    snap: Option<(u64, std::sync::Arc<str>)>,
}

/// Celle occupate da un carattere (CJK, emoji e simili = 2, segni combinanti = 0).
pub fn char_cols(c: char) -> usize {
    let u = c as u32;
    if u < 0x300 {
        return 1;
    }
    if (0x300..0x370).contains(&u) || (0x200B..=0x200F).contains(&u) || (0xFE00..=0xFE0F).contains(&u) {
        return 0;
    }
    let wide = (0x1100..=0x115F).contains(&u)
        || (0x2E80..=0x303E).contains(&u)
        || (0x3041..=0x33FF).contains(&u)
        || (0x3400..=0x4DBF).contains(&u)
        || (0x4E00..=0x9FFF).contains(&u)
        || (0xA000..=0xA4CF).contains(&u)
        || (0xAC00..=0xD7A3).contains(&u)
        || (0xF900..=0xFAFF).contains(&u)
        || (0xFE30..=0xFE4F).contains(&u)
        || (0xFF00..=0xFF60).contains(&u)
        || (0xFFE0..=0xFFE6).contains(&u)
        || (0x1F300..=0x1F64F).contains(&u)
        || (0x1F900..=0x1F9FF).contains(&u)
        || (0x20000..=0x3FFFD).contains(&u);
    if wide { 2 } else { 1 }
}

/// Colonna visiva del byte `col` della riga.
pub fn vcol(line: &str, col: usize) -> usize {
    let mut v = 0;
    for (i, c) in line.char_indices() {
        if i >= col {
            break;
        }
        v = if c == '\t' { (v / TAB + 1) * TAB } else { v + char_cols(c) };
    }
    v
}

/// Byte della riga più vicino alla colonna visiva `target` (arrotonda al carattere più vicino).
pub fn col_at(line: &str, target: usize) -> usize {
    let mut v = 0;
    for (i, c) in line.char_indices() {
        let next = if c == '\t' { (v / TAB + 1) * TAB } else { v + char_cols(c) };
        if next > target {
            return if target - v > (next - v) / 2 { i + c.len_utf8() } else { i };
        }
        v = next;
    }
    line.len()
}

#[derive(PartialEq, Eq, Clone, Copy)]
enum Class {
    Space,
    Word,
    Other,
}

fn class(c: char) -> Class {
    if c.is_whitespace() {
        Class::Space
    } else if c.is_alphanumeric() || c == '_' {
        Class::Word
    } else {
        Class::Other
    }
}

/// Posizione dopo aver inserito `text` in `start`.
fn end_of(start: Pos, text: &str) -> Pos {
    match text.rfind('\n') {
        Some(p) => Pos::new(start.line + text.matches('\n').count(), text.len() - p - 1),
        None => Pos::new(start.line, start.col + text.len()),
    }
}

impl Buffer {
    /// Crea il buffer da un testo con fine riga qualsiasi (`\r\n`, `\n`, `\r`).
    pub fn new(text: &str) -> Self {
        let lf = if text.contains('\r') { text.replace("\r\n", "\n").replace('\r', "\n") } else { text.to_string() };
        Self::from_lf(lf)
    }

    /// Come [`Buffer::new`], consumando il testo già decodificato (niente copia intermedia quando
    /// le fine riga sono già `\n`, il caso comune dei file grandi).
    pub fn from_owned(text: String) -> Self {
        let lf = if text.contains('\r') { text.replace("\r\n", "\n").replace('\r', "\n") } else { text };
        Self::from_lf(lf)
    }

    fn from_lf(lf: String) -> Self {
        let lines: Vec<String> = lf.split('\n').map(str::to_string).collect();
        let line_stamps = vec![0; lines.len()];
        Self {
            lines,
            cursor: Pos::default(),
            anchor: Pos::default(),
            goal: None,
            undo: Vec::new(),
            redo: Vec::new(),
            next_id: 0,
            saved_id: 0,
            version: 0,
            dirty_from: 0,
            line_stamps,
            snap: None,
        }
    }

    /// Testo con fine riga `\n`.
    pub fn text(&self) -> String {
        self.lines.join("\n")
    }

    /// Istantanea del testo per Cerca nei file e `Ctrl+Click` (docs/studi/PIANO-RICERCA-E-INDICE.md
    /// §4-bis): `(version, testo)`. Ondata 1 (agente 1f): memorizzata per `version`, così
    /// chiederla di nuovo senza modifiche non ricopia il testo.
    pub fn snapshot(&mut self) -> (u64, std::sync::Arc<str>) {
        if let Some((v, s)) = &self.snap
            && *v == self.version
        {
            return (*v, s.clone());
        }
        let s: std::sync::Arc<str> = std::sync::Arc::from(self.text());
        self.snap = Some((self.version, s.clone()));
        (self.version, s)
    }

    pub fn modified(&self) -> bool {
        self.undo.last().map_or(0, |e| e.id) != self.saved_id
    }

    /// Id del passo di annulla in cima allo storico (0 se non ce ne sono): due testi con lo stesso
    /// id vengono dallo stesso passo, anche dopo annulla e ripeti.
    pub fn edit_id(&self) -> u64 {
        self.undo.last().map_or(0, |e| e.id)
    }

    pub fn mark_saved(&mut self) {
        self.saved_id = self.undo.last().map_or(0, |e| e.id);
    }

    pub fn has_sel(&self) -> bool {
        self.cursor != self.anchor
    }

    /// Selezione ordinata (inizio, fine).
    pub fn sel(&self) -> (Pos, Pos) {
        if self.cursor < self.anchor { (self.cursor, self.anchor) } else { (self.anchor, self.cursor) }
    }

    pub fn text_range(&self, a: Pos, b: Pos) -> String {
        if a.line == b.line {
            return self.lines[a.line][a.col..b.col].to_string();
        }
        let mut s = self.lines[a.line][a.col..].to_string();
        for l in &self.lines[a.line + 1..b.line] {
            s.push('\n');
            s.push_str(l);
        }
        s.push('\n');
        s.push_str(&self.lines[b.line][..b.col]);
        s
    }

    pub fn selected_text(&self) -> String {
        let (a, b) = self.sel();
        self.text_range(a, b)
    }

    /// Riporta una posizione dentro il testo e su un confine di carattere.
    pub fn clamp(&self, p: Pos) -> Pos {
        let line = p.line.min(self.lines.len() - 1);
        let s = &self.lines[line];
        let mut col = p.col.min(s.len());
        while !s.is_char_boundary(col) {
            col -= 1;
        }
        Pos::new(line, col)
    }

    /// Sostituzione senza registrazione: restituisce la fine del testo inserito.
    fn raw_replace(&mut self, a: Pos, b: Pos, text: &str) -> Pos {
        let tail = self.lines[b.line][b.col..].to_string();
        let head = self.lines[a.line][..a.col].to_string();
        let mut parts: Vec<String> = text.split('\n').map(str::to_string).collect();
        let new_len = parts.len();
        let end = Pos::new(a.line + new_len - 1, if new_len == 1 { a.col + parts[0].len() } else { parts.last().unwrap().len() });
        parts[0].insert_str(0, &head);
        parts.last_mut().unwrap().push_str(&tail);
        self.lines.splice(a.line..=b.line, parts);
        self.version += 1;
        self.line_stamps.splice(a.line..=b.line, vec![self.version; new_len]);
        self.dirty_from = self.dirty_from.min(a.line);
        end
    }

    /// Sostituisce `a..b` con `text` registrando il passo di annulla; il cursore va alla fine.
    pub fn edit(&mut self, a: Pos, b: Pos, text: &str, kind: Kind) {
        let (a, b) = if a <= b { (a, b) } else { (b, a) };
        if a == b && text.is_empty() {
            return;
        }
        let before = (self.cursor, self.anchor);
        let removed = self.text_range(a, b);
        let end = self.raw_replace(a, b, text);
        self.cursor = end;
        self.anchor = end;
        self.goal = None;
        self.redo.clear();
        let after = (end, end);
        if let Some(last) = self.undo.last_mut() && last.id != self.saved_id && last.kind == kind {
            let typed = kind == Kind::Type
                && removed.is_empty()
                && last.removed.is_empty()
                && end_of(last.start, &last.inserted) == a
                && !text.contains('\n')
                && !(text.starts_with(' ') && !last.inserted.ends_with(' '));
            if typed {
                last.inserted.push_str(text);
                last.after = after;
                return;
            }
            if kind == Kind::Delete && text.is_empty() && last.inserted.is_empty() {
                if b == last.start {
                    last.removed.insert_str(0, &removed);
                    last.start = a;
                    last.after = after;
                    return;
                }
                if a == last.start {
                    last.removed.push_str(&removed);
                    last.after = after;
                    return;
                }
            }
        }
        self.next_id += 1;
        self.undo.push(Edit { id: self.next_id, kind, start: a, removed, inserted: text.to_string(), before, after });
    }

    /// Sostituisce tutto il testo con `text` in un solo passo di annulla, toccando solo il tratto
    /// che cambia (prefisso e suffisso comuni restano). Niente se il testo è uguale.
    pub fn set_text(&mut self, text: &str) {
        let new = text.replace("\r\n", "\n").replace('\r', "\n");
        let old = self.text();
        if old == new {
            return;
        }
        let (ob, nb) = (old.as_bytes(), new.as_bytes());
        let mut pre = ob.iter().zip(nb).take_while(|(a, b)| a == b).count();
        while !old.is_char_boundary(pre) || !new.is_char_boundary(pre) {
            pre -= 1;
        }
        let max_suf = (ob.len() - pre).min(nb.len() - pre);
        let mut suf = ob.iter().rev().zip(nb.iter().rev()).take(max_suf).take_while(|(a, b)| a == b).count();
        while !old.is_char_boundary(ob.len() - suf) || !new.is_char_boundary(nb.len() - suf) {
            suf -= 1;
        }
        let pos = |s: &str, at: usize| {
            let head = &s[..at];
            let line = head.matches('\n').count();
            Pos::new(line, at - head.rfind('\n').map_or(0, |i| i + 1))
        };
        let (a, b) = (pos(&old, pre), pos(&old, ob.len() - suf));
        self.edit(a, b, &new[pre..nb.len() - suf], Kind::Other);
    }

    /// Sostituisce `a..b` con `new` (testo formattato) in un solo passo di annulla, toccando solo il
    /// tratto che cambia. Con `select` il risultato resta selezionato; senza, cursore e ancora si
    /// rimettono nello stesso punto logico (stesso numero di caratteri non bianchi prima). Niente
    /// se il testo è uguale (nessun passo di annulla, il documento non risulta modificato):
    /// restituisce se è cambiato qualcosa.
    pub fn replace_mapped(&mut self, a: Pos, b: Pos, new: &str, select: bool) -> bool {
        let old = self.text_range(a, b);
        if old == new {
            return false;
        }
        let maps: Vec<usize> = [self.cursor, self.anchor]
            .iter()
            .map(|&p| {
                let p = if p < a { a } else if p > b { b } else { p };
                let off = self.text_range(a, p).len();
                let k = old[..off].chars().filter(|c| !c.is_whitespace()).count();
                let touches = old[off..].chars().next().is_some_and(|c| !c.is_whitespace());
                // Dopo il k-esimo carattere non bianco, o davanti al successivo se il cursore lo toccava.
                let mut seen = 0;
                let mut at = if touches || k > 0 { new.len() } else { 0 };
                for (i, c) in new.char_indices() {
                    if c.is_whitespace() {
                        continue;
                    }
                    if touches && seen == k {
                        at = i;
                        break;
                    }
                    seen += 1;
                    if !touches && seen == k {
                        at = i + c.len_utf8();
                        break;
                    }
                }
                at
            })
            .collect();
        let (ob, nb) = (old.as_bytes(), new.as_bytes());
        let mut pre = ob.iter().zip(nb).take_while(|(x, y)| x == y).count();
        while !old.is_char_boundary(pre) || !new.is_char_boundary(pre) {
            pre -= 1;
        }
        let max_suf = (ob.len() - pre).min(nb.len() - pre);
        let mut suf = ob.iter().rev().zip(nb.iter().rev()).take(max_suf).take_while(|(x, y)| x == y).count();
        while !old.is_char_boundary(ob.len() - suf) || !new.is_char_boundary(nb.len() - suf) {
            suf -= 1;
        }
        let (pa, pb) = (end_of(a, &old[..pre]), end_of(a, &old[..ob.len() - suf]));
        let at_start = |s: &str, off: usize| if off == 0 { a } else { end_of(a, &s[..off]) };
        self.edit(pa, pb, &new[pre..nb.len() - suf], Kind::Other);
        if select {
            self.anchor = a;
            self.cursor = end_of(a, new);
        } else {
            self.cursor = self.clamp(at_start(new, maps[0]));
            self.anchor = self.clamp(at_start(new, maps[1]));
        }
        self.goal = None;
        true
    }

    /// Sostituisce la selezione (o inserisce al cursore).
    pub fn insert(&mut self, text: &str, kind: Kind) {
        let (a, b) = self.sel();
        let kind = if a != b && kind == Kind::Type { Kind::Other } else { kind };
        self.edit(a, b, text, kind);
    }

    /// C'è una modifica da annullare.
    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn undo(&mut self) -> bool {
        let Some(e) = self.undo.pop() else { return false };
        let end = end_of(e.start, &e.inserted);
        self.raw_replace(e.start, end, &e.removed);
        (self.cursor, self.anchor) = e.before;
        self.goal = None;
        self.redo.push(e);
        true
    }

    pub fn redo(&mut self) -> bool {
        let Some(e) = self.redo.pop() else { return false };
        let end = end_of(e.start, &e.removed);
        self.raw_replace(e.start, end, &e.inserted);
        (self.cursor, self.anchor) = e.after;
        self.goal = None;
        self.undo.push(e);
        true
    }

    // ---------- movimenti ----------

    pub fn left(&self, p: Pos) -> Pos {
        if p.col > 0 {
            let s = &self.lines[p.line][..p.col];
            Pos::new(p.line, s.char_indices().next_back().map_or(0, |(i, _)| i))
        } else if p.line > 0 {
            Pos::new(p.line - 1, self.lines[p.line - 1].len())
        } else {
            p
        }
    }

    pub fn right(&self, p: Pos) -> Pos {
        let s = &self.lines[p.line];
        if p.col < s.len() {
            Pos::new(p.line, p.col + s[p.col..].chars().next().map_or(1, char::len_utf8))
        } else if p.line + 1 < self.lines.len() {
            Pos::new(p.line + 1, 0)
        } else {
            p
        }
    }

    fn char_before(&self, p: Pos) -> Option<char> {
        if p.col == 0 { (p.line > 0).then_some('\n') } else { self.lines[p.line][..p.col].chars().next_back() }
    }

    fn char_at(&self, p: Pos) -> Option<char> {
        let s = &self.lines[p.line];
        if p.col < s.len() { s[p.col..].chars().next() } else { (p.line + 1 < self.lines.len()).then_some('\n') }
    }

    /// Inizio della parola precedente (salta prima gli spazi).
    pub fn word_left(&self, mut p: Pos) -> Pos {
        while self.char_before(p).is_some_and(|c| class(c) == Class::Space) {
            p = self.left(p);
        }
        if let Some(k) = self.char_before(p).map(class) {
            while self.char_before(p).is_some_and(|c| class(c) == k && c != '\n') {
                p = self.left(p);
            }
        }
        p
    }

    /// Fine della parola successiva (salta poi gli spazi sulla stessa riga).
    pub fn word_right(&self, mut p: Pos) -> Pos {
        if self.char_at(p) == Some('\n') {
            return self.right(p);
        }
        if let Some(k) = self.char_at(p).map(class) {
            while self.char_at(p).is_some_and(|c| class(c) == k && c != '\n') {
                p = self.right(p);
            }
        }
        while self.char_at(p).is_some_and(|c| class(c) == Class::Space && c != '\n') {
            p = self.right(p);
        }
        p
    }

    /// Inizio riga "intelligente": primo carattere non bianco, o inizio del segmento se già lì.
    /// Con `wrap` segue la riga di schermo (il segmento che contiene `p`).
    pub fn home(&self, p: Pos, wrap: Option<&Wrap>) -> Pos {
        if let Some(w) = wrap
            && let Some(seg) = w.segment_of(p)
        {
            let line = &self.lines[p.line];
            let a = seg.start.min(line.len());
            let b = seg.end.min(line.len());
            let s = &line[a..b];
            let first = a + (s.len() - s.trim_start().len());
            return Pos::new(p.line, if p.col == first { a } else { first });
        }
        let s = &self.lines[p.line];
        let first = s.len() - s.trim_start().len();
        Pos::new(p.line, if p.col == first { 0 } else { first })
    }

    /// Fine riga (o del segmento che contiene `p` con `wrap`).
    pub fn end(&self, p: Pos, wrap: Option<&Wrap>) -> Pos {
        if let Some(w) = wrap
            && let Some(seg) = w.segment_of(p)
        {
            return Pos::new(p.line, seg.end.min(self.lines[p.line].len()));
        }
        Pos::new(p.line, self.lines[p.line].len())
    }

    /// Riga `p.line + delta` alla colonna visiva desiderata. Con `wrap` si sposta di `delta`
    /// righe di schermo, ricordando la colonna visiva nella riga di schermo.
    pub fn vertical(&mut self, p: Pos, delta: isize, wrap: Option<&Wrap>) -> Pos {
        if let Some(w) = wrap {
            let (row, x) = w.screen_of(&self.lines, p);
            let goal = *self.goal.get_or_insert(x);
            let rows = w.rows();
            if rows > 0 {
                let target = (row as isize + delta).clamp(0, rows as isize - 1) as usize;
                if target == row {
                    return match w.segment_of(p) {
                        Some(seg) => Pos::new(p.line, if delta < 0 { seg.start } else { seg.end }),
                        None => p,
                    };
                }
                return w.pos_at(&self.lines, target, goal);
            }
        }
        let goal = *self.goal.get_or_insert_with(|| vcol(&self.lines[p.line], p.col));
        let line = (p.line as isize + delta).clamp(0, self.lines.len() as isize - 1) as usize;
        if line == p.line {
            return if delta < 0 { Pos::new(line, 0) } else { self.end(p, None) };
        }
        Pos::new(line, col_at(&self.lines[line], goal))
    }

    /// Sposta il cursore; senza `select` la selezione si annulla.
    pub fn move_to(&mut self, p: Pos, select: bool) {
        self.cursor = self.clamp(p);
        if !select {
            self.anchor = self.cursor;
        }
    }

    pub fn select_all(&mut self) {
        self.anchor = Pos::default();
        self.cursor = Pos::new(self.lines.len() - 1, self.lines.last().map_or(0, String::len));
    }

    /// Seleziona la parola (o il gruppo di spazi/simboli) sotto `p`.
    pub fn select_word(&mut self, p: Pos) {
        let p = self.clamp(p);
        let s = &self.lines[p.line];
        let Some(k) = s[p.col..].chars().next().or_else(|| s[..p.col].chars().next_back()).map(class) else { return };
        let mut a = p.col;
        while let Some(c) = s[..a].chars().next_back().filter(|&c| class(c) == k) {
            a -= c.len_utf8();
        }
        let mut b = p.col;
        while let Some(c) = s[b..].chars().next().filter(|&c| class(c) == k) {
            b += c.len_utf8();
        }
        self.anchor = Pos::new(p.line, a);
        self.cursor = Pos::new(p.line, b);
    }

    // ---------- comandi di modifica ----------

    pub fn backspace(&mut self, word: bool) {
        if self.has_sel() {
            self.insert("", Kind::Delete);
            return;
        }
        let to = if word { self.word_left(self.cursor) } else { self.left(self.cursor) };
        self.edit(to, self.cursor, "", Kind::Delete);
    }

    pub fn delete(&mut self, word: bool) {
        if self.has_sel() {
            self.insert("", Kind::Delete);
            return;
        }
        let to = if word { self.word_right(self.cursor) } else { self.right(self.cursor) };
        self.edit(self.cursor, to, "", Kind::Delete);
    }

    /// A capo mantenendo il rientro della riga.
    pub fn newline(&mut self) {
        let (a, _) = self.sel();
        let s = &self.lines[a.line];
        let indent: String = s[..a.col.min(s.len())].chars().take_while(|c| *c == ' ' || *c == '\t').collect();
        self.insert(&format!("\n{indent}"), Kind::Other);
    }

    /// Righe coperte dalla selezione (la riga finale non conta se la selezione vi inizia a colonna 0).
    fn sel_lines(&self) -> (usize, usize) {
        let (a, b) = self.sel();
        let last = if b.line > a.line && b.col == 0 { b.line - 1 } else { b.line };
        (a.line, last)
    }

    /// Tab: con selezione su più righe rientra le righe, altrimenti inserisce il rientro.
    pub fn indent(&mut self, unit: &str) {
        let (a, b) = self.sel();
        if a.line == b.line {
            let unit = if unit == "\t" {
                "\t".to_string()
            } else {
                let v = vcol(&self.lines[a.line], a.col);
                " ".repeat(TAB - v % TAB)
            };
            self.insert(&unit, Kind::Other);
            return;
        }
        let (first, last) = self.sel_lines();
        self.map_lines(first, last, |l| if l.is_empty() { String::new() } else { format!("{unit}{l}") });
    }

    /// Shift+Tab: toglie un livello di rientro alle righe selezionate.
    pub fn outdent(&mut self) {
        let (first, last) = self.sel_lines();
        self.map_lines(first, last, |l| {
            if let Some(rest) = l.strip_prefix('\t') {
                return rest.to_string();
            }
            let n = l.bytes().take(TAB).take_while(|&c| c == b' ').count();
            l[n..].to_string()
        });
    }

    /// Riscrive le righe `first..=last` in un solo passo di annulla, riselezionandole.
    fn map_lines(&mut self, first: usize, last: usize, f: impl Fn(&str) -> String) {
        let old: Vec<String> = self.lines[first..=last].to_vec();
        let new: Vec<String> = old.iter().map(|l| f(l)).collect();
        if old == new {
            return;
        }
        let end = Pos::new(last, self.lines[last].len());
        self.edit(Pos::new(first, 0), end, &new.join("\n"), Kind::Other);
        self.anchor = Pos::new(first, 0);
        self.cursor = Pos::new(last, self.lines[last].len());
    }

    /// Prossima occorrenza della ricerca dopo/prima di `from`, ricominciando dall'altro capo.
    /// Restituisce (inizio, fine). La ricerca è riga per riga.
    pub fn find(&self, s: &Searcher, from: Pos, forward: bool) -> Option<(Pos, Pos)> {
        let n = self.lines.len();
        let hits = |line: usize| self.line_hits(line, s);
        let found = |line: usize, (a, b): (usize, usize)| Some((Pos::new(line, a), Pos::new(line, b)));
        if forward {
            for k in 0..=n {
                let line = (from.line + k) % n;
                if let Some(&h) = hits(line).iter().find(|h| k > 0 || h.0 >= from.col) {
                    return found(line, h);
                }
            }
        } else {
            for k in 0..=n {
                let line = (from.line + n * 2 - k) % n;
                if let Some(&h) = hits(line).iter().rev().find(|h| k > 0 || h.1 <= from.col) {
                    return found(line, h);
                }
            }
        }
        None
    }

    /// Occorrenze della ricerca nella riga: intervalli in byte (per evidenziarle e contarle).
    pub fn line_hits(&self, line: usize, s: &Searcher) -> Vec<(usize, usize)> {
        s.find_in(&self.lines[line], MAX_MATCHES)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(b: &Buffer) -> (usize, usize) {
        (b.cursor.line, b.cursor.col)
    }

    #[test]
    fn snapshot_cached_by_version() {
        let mut b = Buffer::new("uno\ndue");
        let (v1, a) = b.snapshot();
        let (v2, c) = b.snapshot();
        assert_eq!(v1, v2);
        assert!(std::sync::Arc::ptr_eq(&a, &c));
        b.move_to(Pos::new(0, 3), false);
        b.insert("!", Kind::Type);
        let (v3, d) = b.snapshot();
        assert_ne!(v1, v3);
        assert_eq!(&*d, "uno!\ndue");
    }

    #[test]
    fn insert_delete_and_lines() {
        let mut b = Buffer::new("uno\r\ndue");
        assert_eq!(b.lines, ["uno", "due"]);
        b.move_to(Pos::new(0, 3), false);
        b.insert("!", Kind::Type);
        b.newline();
        b.insert("x", Kind::Type);
        assert_eq!(b.text(), "uno!\nx\ndue");
        assert_eq!(at(&b), (1, 1));
        b.backspace(false);
        b.backspace(false);
        assert_eq!(b.text(), "uno!\ndue");
        b.move_to(Pos::new(0, 0), false);
        b.move_to(Pos::new(1, 1), true);
        assert_eq!(b.selected_text(), "uno!\nd");
        b.insert("Z", Kind::Type);
        assert_eq!(b.text(), "Zue");
    }

    #[test]
    fn undo_redo_and_grouping() {
        let mut b = Buffer::new("");
        for c in "ciao mondo".chars() {
            b.insert(&c.to_string(), Kind::Type);
        }
        assert!(b.modified());
        // "ciao" e " mondo" sono due passi (lo spazio inizia una nuova parola).
        assert!(b.undo());
        assert_eq!(b.text(), "ciao");
        assert!(b.undo());
        assert_eq!(b.text(), "");
        assert!(!b.modified());
        assert!(b.redo());
        assert!(b.redo());
        assert_eq!(b.text(), "ciao mondo");
        assert_eq!(at(&b), (0, 10));
        // Backspace consecutivi = un passo.
        b.backspace(false);
        b.backspace(false);
        b.backspace(false);
        assert_eq!(b.text(), "ciao mo");
        b.undo();
        assert_eq!(b.text(), "ciao mondo");
        // Una nuova modifica svuota il ripeti.
        b.insert("!", Kind::Type);
        assert!(!b.redo());
    }

    #[test]
    fn saved_marker() {
        let mut b = Buffer::new("a");
        b.move_to(Pos::new(0, 1), false);
        b.insert("b", Kind::Type);
        b.mark_saved();
        assert!(!b.modified());
        // Dopo il salvataggio le battute non si fondono col passo salvato.
        b.insert("c", Kind::Type);
        assert!(b.modified());
        b.undo();
        assert!(!b.modified());
        assert_eq!(b.text(), "ab");
        b.undo();
        assert!(b.modified());
    }

    #[test]
    fn utf8_moves_and_words() {
        let mut b = Buffer::new("città è_bella, ok");
        b.move_to(Pos::new(0, 0), false);
        let p = b.word_right(b.cursor);
        assert_eq!(&b.lines[0][..p.col], "città ");
        let p = b.word_right(p);
        assert_eq!(&b.lines[0][..p.col], "città è_bella");
        assert_eq!(b.left(Pos::new(0, 6)), Pos::new(0, 4));
        assert_eq!(b.right(Pos::new(0, 4)), Pos::new(0, 6));
        b.move_to(Pos::new(0, 8), false);
        b.select_word(b.cursor);
        assert_eq!(b.selected_text(), "è_bella");
        b.move_to(Pos::new(0, b.lines[0].len()), false);
        b.backspace(true);
        assert_eq!(b.text(), "città è_bella, ");
    }

    #[test]
    fn columns_and_vertical() {
        assert_eq!(vcol("\tab", 1), 4);
        assert_eq!(vcol("a\tb", 2), 4);
        assert_eq!(vcol("漢x", 3), 2);
        assert_eq!(col_at("\tab", 4), 1);
        assert_eq!(col_at("\tab", 1), 0);
        assert_eq!(col_at("漢x", 2), 3);
        let mut b = Buffer::new("abcdef\nab\nabcdef");
        b.move_to(Pos::new(0, 5), false);
        let p = b.vertical(b.cursor, 1, None);
        assert_eq!(p, Pos::new(1, 2));
        b.move_to(p, false);
        assert_eq!(b.vertical(b.cursor, 1, None), Pos::new(2, 5), "la colonna desiderata resta");
    }

    #[test]
    fn line_stamps_change_only_on_edited_lines() {
        let mut b = Buffer::new("uno\ndue\ntre");
        assert_eq!(b.line_stamps, vec![0, 0, 0]);
        b.move_to(Pos::new(1, 3), false);
        b.insert("!", Kind::Type);
        assert!(b.line_stamps[1] > 0);
        assert_eq!((b.line_stamps[0], b.line_stamps[2]), (0, 0));
        let v = b.version;
        b.insert("\nquattro", Kind::Type);
        assert_eq!(b.lines, ["uno", "due!", "quattro", "tre"]);
        assert_eq!(b.line_stamps.len(), b.lines.len());
        assert_eq!(b.line_stamps[0], 0);
        assert_eq!(b.line_stamps[3], 0);
        assert!(b.line_stamps[1] >= v && b.line_stamps[2] >= v);
        // Annullare tocca di nuovo le righe ripristinate.
        b.undo();
        assert_eq!(b.lines, ["uno", "due!", "tre"]);
        assert_eq!(b.line_stamps[2], 0);
    }

    #[test]
    fn wrap_moves_follow_screen_rows() {
        use super::super::wrap::Wrap;
        let mut b = Buffer::new("abcdefghij\nxyz");
        let stamps = vec![1u64, 2];
        let mut w = Wrap::new();
        w.update(&b.lines, &stamps, 4);
        b.move_to(Pos::new(0, 1), false);
        // Giù: stessa colonna visiva (1) nella riga di schermo successiva.
        let p = b.vertical(b.cursor, 1, Some(&w));
        assert_eq!(p, Pos::new(0, 5));
        b.move_to(p, false);
        let p = b.vertical(b.cursor, 1, Some(&w));
        assert_eq!(p, Pos::new(0, 9));
        b.move_to(p, false);
        let p = b.vertical(b.cursor, 1, Some(&w));
        assert_eq!(p, Pos::new(1, 1));
        // Fine e inizio seguono il segmento della riga di schermo.
        b.move_to(Pos::new(0, 2), false);
        assert_eq!(b.end(b.cursor, Some(&w)), Pos::new(0, 4));
        assert_eq!(b.home(Pos::new(0, 2), Some(&w)), Pos::new(0, 0));
        let p = b.vertical(b.cursor, 1, Some(&w));
        assert_eq!(p, Pos::new(0, 5));
        assert_eq!(b.end(Pos::new(0, 5), Some(&w)), Pos::new(0, 8));
        assert_eq!(b.end(Pos::new(0, 8), Some(&w)), Pos::new(0, 10));
        assert_eq!(b.home(Pos::new(0, 6), Some(&w)), Pos::new(0, 4));
        // Senza mappa resta il comportamento di prima.
        b.goal = None;
        assert_eq!(b.end(Pos::new(0, 2), None), Pos::new(0, 10));
    }

    #[test]
    fn indent_outdent_and_newline_indent() {
        let mut b = Buffer::new("a\n  b\nc");
        b.move_to(Pos::new(0, 0), false);
        b.move_to(Pos::new(2, 0), true);
        b.indent("    ");
        assert_eq!(b.text(), "    a\n      b\nc");
        b.outdent();
        b.outdent();
        assert_eq!(b.text(), "a\nb\nc");
        b.undo();
        assert_eq!(b.text(), "a\n  b\nc");
        b.move_to(Pos::new(1, 3), false);
        b.newline();
        assert_eq!(b.text(), "a\n  b\n  \nc");
        b.move_to(Pos::new(0, 1), false);
        b.indent("    ");
        assert_eq!(b.lines[0], "a   ");
    }

    #[test]
    fn find_wraps_and_is_case_insensitive() {
        let b = Buffer::new("Alfa beta\ngamma ALFA\nalfa");
        let q = |t: &str| Searcher::new(t, Default::default()).unwrap().unwrap();
        let (s, _) = b.find(&q("alfa"), Pos::new(0, 1), true).unwrap();
        assert_eq!(s, Pos::new(1, 6));
        let (s, _) = b.find(&q("alfa"), Pos::new(2, 1), true).unwrap();
        assert_eq!(s, Pos::new(0, 0), "riparte dall'inizio");
        let (s, _) = b.find(&q("alfa"), Pos::new(1, 6), false).unwrap();
        assert_eq!(s, Pos::new(0, 0));
        assert!(b.find(&q("zzz"), Pos::default(), true).is_none());
        let b = Buffer::new("xaxxaxxa\nfoo");
        assert_eq!(b.line_hits(0, &q("a")), vec![(1, 2), (4, 5), (7, 8)]);
    }

    #[test]
    fn set_text_is_one_minimal_undo_step() {
        let mut b = Buffer::new("uno\ndue è\ntre");
        b.set_text("uno\ndue é\ntre\nquattro");
        assert_eq!(b.text(), "uno\ndue é\ntre\nquattro");
        assert!(b.modified());
        b.set_text("uno\ndue é\ntre\nquattro");
        b.undo();
        assert_eq!(b.text(), "uno\ndue è\ntre");
        assert!(!b.modified());
        b.set_text("");
        assert_eq!(b.text(), "");
        b.set_text("aaa");
        b.set_text("aa");
        assert_eq!(b.text(), "aa");
    }
}
