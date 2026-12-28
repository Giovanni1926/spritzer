//! Git nel pannello explorer: marcatori dei file toccati nell'albero e sezione "MODIFICHE"
//! (branch con ↑ahead ↓behind e lista dei file toccati, click = apre il file).
//! I dati arrivano da [`crate::boundary::system::git::Monitor`] tramite [`GitView::new`].

use crate::boundary::system::git::{Kind, RepoStatus};
use crate::entity::layout::Rect;
use crate::boundary::platform::gfx::{Draw, hex};
use crate::boundary::ui::{es, structure};
use crate::entity::style;
use crate::entity::theme::Theme;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use crate::entity::geom::Color;

const HEAD_H: f32 = style::SECTION_H;
const ROW_H: f32 = style::ROW_H;

fn head_h() -> f32 {
    crate::boundary::ui::es(HEAD_H)
}

fn row_h() -> f32 {
    crate::boundary::ui::es(ROW_H)
}
/// Righe di file mostrate al massimo (le altre si scorrono con la rotella).
const MAX_ROWS: usize = 8;

/// Sotto questa larghezza la colonna è chiusa: restano il numero dei file e la lettera di ognuno,
/// centrati (il nome è nel suggerimento).
const NARROW_W: f32 = 80.0;

/// Marcatore di una riga dell'albero.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mark {
    /// File (o cartella non tracciata) toccato.
    File(Kind),
    /// Cartella che contiene file toccati: pallino.
    Dir,
}

pub struct GitView {
    pub repo: Arc<RepoStatus>,
    /// Chiave (percorso relativo minuscolo con `/`) → tipo.
    files: HashMap<String, Kind>,
    /// Cartelle (relative, minuscole) che contengono file toccati.
    dirs: HashSet<String>,
    /// Cartelle non tracciate (relative, minuscole, con `/` finale).
    untracked_dirs: Vec<String>,
    root_key: String,
    /// Prima riga visibile della lista dei file.
    pub scroll: usize,
}

fn key_of(p: &str) -> String {
    p.replace('\\', "/").to_lowercase()
}

impl GitView {
    pub fn new(repo: Arc<RepoStatus>) -> Self {
        let mut files = HashMap::new();
        let mut dirs = HashSet::new();
        let untracked_dirs: Vec<String> = repo.status.untracked_dirs.iter().map(|d| key_of(d)).collect();
        for c in &repo.status.changes {
            let k = key_of(&c.path);
            if !k.ends_with('/') {
                files.insert(k.clone(), c.kind);
            }
            // Tutte le cartelle antenate.
            let trimmed = k.trim_end_matches('/');
            let mut end = trimmed.len();
            while let Some(i) = trimmed[..end].rfind('/') {
                dirs.insert(trimmed[..i].to_string());
                end = i;
            }
        }
        let root_key = key_of(&repo.root.to_string_lossy()).trim_end_matches('/').to_string();
        Self { repo, files, dirs, untracked_dirs, root_key, scroll: 0 }
    }

    /// Percorso relativo alla radice del repository (minuscolo, `/`), se ci sta dentro.
    fn rel(&self, path: &Path) -> Option<String> {
        let k = key_of(&path.to_string_lossy());
        let rest = k.strip_prefix(&self.root_key)?;
        rest.strip_prefix('/').map(str::to_string)
    }

    /// Marcatore della riga `path` dell'albero.
    pub fn mark(&self, path: &Path, dir: bool) -> Option<Mark> {
        let rel = self.rel(path)?;
        if self.untracked_dirs.iter().any(|u| format!("{rel}/").starts_with(u.as_str())) {
            return Some(Mark::File(Kind::Untracked));
        }
        if dir {
            return self.dirs.contains(&rel).then_some(Mark::Dir);
        }
        self.files.get(&rel).map(|k| Mark::File(*k))
    }

    /// Altezza della sezione dentro un pannello alto `panel_h`.
    pub fn height(&self, panel_h: f32) -> f32 {
        let rows = self.repo.status.changes.len().clamp(1, MAX_ROWS);
        (head_h() + rows as f32 * row_h() + 8.0).min(panel_h * 0.45).max(head_h())
    }

    fn rows_fit(r: Rect) -> usize {
        ((r.h - head_h() - 4.0) / row_h()).floor().max(0.0) as usize
    }

    /// Riga della lista sotto il punto (indice in `changes`).
    pub fn row_at(&self, r: Rect, x: f32, y: f32) -> Option<usize> {
        if !r.contains(x, y) || y < r.y + head_h() {
            return None;
        }
        let i = self.scroll + ((y - r.y - head_h()) / row_h()).floor() as usize;
        if i >= self.scroll + Self::rows_fit(r) || i >= self.repo.status.changes.len() {
            return None;
        }
        Some(i)
    }

    /// File sotto il punto (percorso assoluto; `None` per le cartelle). Anche i file eliminati
    /// sono selezionabili: la vista diff ne mostra le righe tolte.
    pub fn hit(&self, r: Rect, x: f32, y: f32) -> Option<PathBuf> {
        let i = self.row_at(r, x, y)?;
        let c = self.repo.status.changes.get(i)?;
        if c.path.ends_with('/') {
            return None;
        }
        Some(self.repo.root.join(c.path.replace('/', "\\")))
    }

    /// Titolo della sezione: branch, commit avanti e indietro, worktree.
    fn head_text(&self) -> String {
        let st = &self.repo.status;
        let mut head = format!("{} · ⎇ {}", crate::entity::i18n::tr("Modifiche"), st.branch_label());
        if st.ahead > 0 {
            head.push_str(&format!(" ↑{}", st.ahead));
        }
        if st.behind > 0 {
            head.push_str(&format!(" ↓{}", st.behind));
        }
        if self.repo.linked {
            head.push_str(" · worktree");
        }
        head
    }

    /// Suggerimento a colonna chiusa, dove si vedono solo numero e lettere: titolo o percorso intero.
    pub fn tooltip_at(&self, r: Rect, x: f32, y: f32) -> Option<(Rect, String)> {
        if r.w >= NARROW_W || !r.contains(x, y) {
            return None;
        }
        if y < r.y + head_h() {
            return Some((Rect::new(r.x, r.y, r.w, head_h()), self.head_text()));
        }
        let i = self.row_at(r, x, y)?;
        let c = self.repo.status.changes.get(i)?;
        let row = Rect::new(r.x, r.y + head_h() + (i - self.scroll) as f32 * row_h(), r.w, row_h());
        Some((row, format!("{} · {}", c.kind.letter(), c.path)))
    }

    /// Rotella sulla lista dei file.
    pub fn wheel(&mut self, r: Rect, delta: i32) {
        let max = self.repo.status.changes.len().saturating_sub(Self::rows_fit(r).max(1));
        self.scroll = (self.scroll as isize - delta as isize / 40).clamp(0, max as isize) as usize;
    }
}

/// Sostituisce la vista con il nuovo stato, se riguarda la cartella `tree_root` mostrata
/// nell'albero. Restituisce true se l'elenco dei file toccati è cambiato (l'albero va riletto:
/// i file nuovi compaiono senza premere ⟳).
pub fn update(view: &mut Option<GitView>, repo: Option<Arc<RepoStatus>>, tree_root: &Path) -> bool {
    let repo = repo.filter(|r| crate::boundary::system::git::path_key(Path::new(&r.cwd)) == crate::boundary::system::git::path_key(tree_root));
    let old: Vec<&str> = view.as_ref().map(|v| v.repo.status.changes.iter().map(|c| c.path.as_str()).collect()).unwrap_or_default();
    let changed = match &repo {
        Some(r) => r.status.changes.iter().map(|c| c.path.as_str()).ne(old.iter().copied()),
        None => !old.is_empty(),
    };
    let scroll = view.as_ref().map_or(0, |v| v.scroll);
    *view = repo.map(|r| {
        let mut v = GitView::new(r);
        v.scroll = scroll.min(v.repo.status.changes.len().saturating_sub(1));
        v
    });
    changed
}

/// Colore del marcatore dal tema.
pub fn kind_color(t: &Theme, k: Kind) -> Color {
    hex(match k {
        Kind::Modified => t.warn,
        Kind::Added | Kind::Untracked => t.ok,
        Kind::Deleted | Kind::Conflict => t.err,
        Kind::Renamed => t.accent,
    })
}

/// Disegna nella riga dell'albero (x0..x1, y) il marcatore: lettera colorata o pallino.
/// Restituisce il colore da usare per il nome.
pub fn draw_mark(d: &mut Draw, t: &Theme, mark: Mark, x1: f32, y: f32, row_h: f32) -> Option<Color> {
    match mark {
        Mark::File(k) => {
            let c = kind_color(t, k);
            d.etext(k.letter(), x1 - es(16.0), structure::row_text_y(y, row_h), es(14.0), row_h, c);
            Some(c)
        }
        Mark::Dir => {
            d.ellipse(x1 - es(10.0), y + row_h / 2.0, es(2.5), es(2.5), hex(t.warn), None);
            None
        }
    }
}

/// Sezione "MODIFICHE": branch (↑ahead ↓behind, "worktree") e file toccati. La riga del file
/// aperto (editor, anteprima, immagine o diff) ha lo stesso alone di selezione dell'albero;
/// quella sotto il mouse è evidenziata come nell'albero.
pub fn draw_git_section(d: &mut Draw, t: &Theme, r: Rect, view: &GitView, selected: Option<&Path>, hover: Option<(f32, f32)>) {
    if r.h <= 0.0 {
        return;
    }
    d.push_clip(r.x, r.y, r.w, r.h);
    let o = style::tones(t);
    d.fill(r.x, r.y, r.w, r.h, hex(o.chrome));
    let st = &view.repo.status;
    let n = st.changes.len();
    let head = view.head_text();
    // Etichetta di sezione Semibold 11, senza maiuscolo forzato (src/boundary/ui/structure.rs).
    let end = r.x + r.w - style::COLUMN_PAD_X;
    let count = if n > 0 { n.to_string() } else { String::new() };
    let count_w = if n > 0 { d.r.etext_width(&count) } else { 0.0 };
    let narrow = r.w < NARROW_W;
    if narrow {
        let label = if n > 0 { count.as_str() } else { "⎇" };
        let w = d.r.etext_width(label);
        d.etext(label, r.x + (r.w - w) / 2.0, structure::row_text_y(r.y, head_h()), w + 2.0, es(20.0), hex(crate::entity::style::secondary(t)));
    } else {
        structure::section_label(d, t, &head, r.x + style::COLUMN_PAD_X, r.y, r.w - 2.0 * style::COLUMN_PAD_X - count_w - style::SP_8, head_h(), crate::boundary::ui::explorer_scale());
        if n > 0 {
            d.etext(&count, end - count_w, structure::row_text_y(r.y, head_h()), count_w + 2.0, es(20.0), hex(crate::entity::style::secondary(t)));
        }
    }
    let top = r.y + head_h();
    if n == 0 && !narrow {
        d.etext("nessuna modifica", r.x + style::COLUMN_PAD_X, structure::row_text_y(top, row_h()), r.w - 2.0 * style::COLUMN_PAD_X, row_h(), hex(crate::entity::style::secondary(t)));
    }
    let fit = GitView::rows_fit(r);
    let sel_key = selected.map(crate::boundary::system::git::path_key);
    for (row, c) in st.changes.iter().skip(view.scroll).take(fit).enumerate() {
        let y = top + row as f32 * row_h();
        let abs = view.repo.root.join(c.path.replace('/', "\\"));
        let is_sel = sel_key.as_ref().is_some_and(|s| *s == crate::boundary::system::git::path_key(&abs));
        let is_hov = hover.is_some_and(|(hx, hy)| hx >= r.x && hx < r.x + r.w && hy >= y && hy < y + row_h());
        structure::row_hover(d, t, r.x, r.w, y, row_h(), is_hov && !is_sel);
        if is_sel {
            structure::row_selected(d, t, r.x, r.w, y, row_h(), true);
        }
        let col = kind_color(t, c.kind);
        let (tx, ty) = (structure::column_text_x(r.x), structure::row_text_y(y, row_h()));
        if narrow {
            let w = d.r.etext_width(c.kind.letter());
            d.etext(c.kind.letter(), r.x + (r.w - w) / 2.0, ty, w + 2.0, row_h(), col);
            continue;
        }
        d.etext(c.kind.letter(), r.x + style::COLUMN_PAD_X, ty, es(14.0), row_h(), col);
        let path = c.path.trim_end_matches('/');
        let (dir, name) = match path.rfind('/') {
            Some(i) => (&path[..i], &path[i + 1..]),
            None => ("", path),
        };
        let name = if c.path.ends_with('/') { format!("{name}/") } else { name.to_string() };
        let name_w = d.r.etext_width(&name);
        let fg = if c.kind == Kind::Deleted { hex(crate::entity::style::secondary(t)) } else { hex(t.fg) };
        d.etext(&name, tx, ty, end - tx, row_h(), fg);
        let dx = tx + name_w + style::SP_8;
        if !dir.is_empty() && dx < end {
            let dir = crate::control::workspace::fit_text(dir, end - dx, |s: &str| d.r.etext_width(s));
            d.etext(&dir, dx, ty, end - dx, row_h(), hex(crate::entity::style::secondary(t)));
        }
    }
    if n > fit && fit > 0 {
        // Barra di scorrimento sottile.
        let track = fit as f32 * row_h();
        let h = (track * fit as f32 / n as f32).max(10.0);
        let y = top + (track - h) * view.scroll as f32 / (n - fit) as f32;
        structure::column_thumb(d, t, r.x, r.w, y, h);
    }
    d.pop_clip();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::boundary::system::git::{Change, Status};

    fn view() -> GitView {
        let ch = |p: &str, k| Change { path: p.into(), orig: None, kind: k };
        GitView::new(Arc::new(RepoStatus {
            cwd: "C:\\Repo\\src".into(),
            root: "C:\\Repo".into(),
            linked: false,
            status: Status {
                branch: Some("main".into()),
                changes: vec![ch("src/app.rs", Kind::Modified), ch("docs/a/b.md", Kind::Added), ch("tmp/x/y.txt", Kind::Untracked), ch("gone.txt", Kind::Deleted)],
                untracked_dirs: vec!["tmp/".into()],
                ..Default::default()
            },
        }))
    }

    #[test]
    fn marks_files_and_parent_dirs() {
        let v = view();
        assert_eq!(v.mark(Path::new("c:\\repo\\SRC\\app.rs"), false), Some(Mark::File(Kind::Modified)));
        assert_eq!(v.mark(Path::new("C:\\Repo\\src"), true), Some(Mark::Dir));
        assert_eq!(v.mark(Path::new("C:\\Repo\\docs"), true), Some(Mark::Dir));
        assert_eq!(v.mark(Path::new("C:\\Repo\\docs\\a"), true), Some(Mark::Dir));
        assert_eq!(v.mark(Path::new("C:\\Repo\\docs\\a\\b.md"), false), Some(Mark::File(Kind::Added)));
        assert_eq!(v.mark(Path::new("C:\\Repo\\tmp"), true), Some(Mark::File(Kind::Untracked)));
        assert_eq!(v.mark(Path::new("C:\\Repo\\tmp\\x\\y.txt"), false), Some(Mark::File(Kind::Untracked)));
        assert_eq!(v.mark(Path::new("C:\\Repo\\other.rs"), false), None);
        assert_eq!(v.mark(Path::new("C:\\Repo\\srcx"), true), None);
        assert_eq!(v.mark(Path::new("C:\\Repository\\src\\app.rs"), false), None);
        assert_eq!(v.mark(Path::new("D:\\x"), false), None);
    }

    #[test]
    fn closed_column_explains_letters() {
        let v = view();
        let r = Rect::new(500.0, 100.0, 44.0, 200.0);
        let (row, text) = v.tooltip_at(r, 520.0, 100.0 + HEAD_H + ROW_H + 2.0).unwrap();
        assert_eq!(row, Rect::new(500.0, 100.0 + HEAD_H + ROW_H, 44.0, ROW_H));
        assert!(text.ends_with(&v.repo.status.changes[1].path));
        assert_eq!(v.tooltip_at(r, 520.0, 110.0).unwrap().1, v.head_text());
        // A colonna aperta i nomi si leggono già.
        assert_eq!(v.tooltip_at(Rect::new(400.0, 100.0, 220.0, 200.0), 420.0, 110.0), None);
    }

    #[test]
    fn section_height_is_bounded() {
        let v = view();
        assert_eq!(v.height(1000.0), HEAD_H + 4.0 * ROW_H + 8.0);
        assert!(v.height(100.0) <= 45.0);
    }
}
