//! Git nel pannello explorer: marcatori dei file toccati nell'albero e sezione "MODIFICHE"
//! (branch con ↑ahead ↓behind e lista dei file toccati, click = apre il file).
//! I dati arrivano da [`crate::boundary::system::git::Monitor`] tramite [`GitView::new`].

use crate::boundary::system::git::{Kind, RepoStatus};
use crate::entity::layout::Rect;
use crate::boundary::platform::gfx::{Draw, hex};
use crate::entity::theme::Theme;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use crate::entity::geom::Color;

const HEAD_H: f32 = 26.0;
const ROW_H: f32 = 20.0;
/// Righe di file mostrate al massimo (le altre si scorrono con la rotella).
const MAX_ROWS: usize = 8;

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
        let mut untracked_dirs = Vec::new();
        for c in &repo.status.changes {
            let k = key_of(&c.path);
            if k.ends_with('/') {
                untracked_dirs.push(k.clone());
            } else {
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
        (HEAD_H + rows as f32 * ROW_H + 8.0).min(panel_h * 0.45).max(HEAD_H)
    }

    fn rows_fit(r: Rect) -> usize {
        ((r.h - HEAD_H - 4.0) / ROW_H).floor().max(0.0) as usize
    }

    /// Riga della lista sotto il punto (indice in `changes`).
    pub fn row_at(&self, r: Rect, x: f32, y: f32) -> Option<usize> {
        if !r.contains(x, y) || y < r.y + HEAD_H {
            return None;
        }
        let i = self.scroll + ((y - r.y - HEAD_H) / ROW_H).floor() as usize;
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
            d.ui_text(k.letter(), x1 - 16.0, y + 3.0, 14.0, row_h, c);
            Some(c)
        }
        Mark::Dir => {
            d.fill(x1 - 12.0, y + row_h / 2.0 - 2.5, 5.0, 5.0, hex(t.warn).with_alpha(0.8));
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
    d.fill(r.x, r.y, r.w, r.h, hex(t.mantle));
    d.fill(r.x + 1.0, r.y, r.w - 1.0, 1.0, hex(t.surface));
    let st = &view.repo.status;
    let n = st.changes.len();
    let mut head = format!("{} · ⎇ {}", crate::entity::i18n::tr("MODIFICHE"), st.branch_label());
    if st.ahead > 0 {
        head.push_str(&format!(" ↑{}", st.ahead));
    }
    if st.behind > 0 {
        head.push_str(&format!(" ↓{}", st.behind));
    }
    if view.repo.linked {
        head.push_str(" · worktree");
    }
    d.ui_text(&head, r.x + 12.0, r.y + 6.0, r.w - 50.0, 20.0, hex(t.muted));
    if n > 0 {
        d.ui_text(&n.to_string(), r.x + r.w - 34.0, r.y + 6.0, 28.0, 20.0, hex(t.muted));
    }
    let top = r.y + HEAD_H;
    if n == 0 {
        d.ui_text("nessuna modifica", r.x + 12.0, top, r.w - 24.0, ROW_H, hex(t.muted));
    }
    let fit = GitView::rows_fit(r);
    let sel_key = selected.map(crate::boundary::system::git::path_key);
    for (row, c) in st.changes.iter().skip(view.scroll).take(fit).enumerate() {
        let y = top + row as f32 * ROW_H;
        let abs = view.repo.root.join(c.path.replace('/', "\\"));
        let is_sel = sel_key.as_ref().is_some_and(|s| *s == crate::boundary::system::git::path_key(&abs));
        let is_hov = hover.is_some_and(|(hx, hy)| hx >= r.x && hx < r.x + r.w && hy >= y && hy < y + ROW_H);
        if is_sel {
            d.fill(r.x + 1.0, y, r.w - 1.0, ROW_H, hex(t.surface));
            d.fill(r.x + 1.0, y, 3.0, ROW_H, hex(t.accent));
        } else if is_hov {
            d.fill(r.x + 1.0, y, r.w - 1.0, ROW_H, hex(t.surface).with_alpha(0.5));
        }
        let col = kind_color(t, c.kind);
        d.ui_text(c.kind.letter(), r.x + 12.0, y + 1.0, 14.0, ROW_H, col);
        let path = c.path.trim_end_matches('/');
        let (dir, name) = match path.rfind('/') {
            Some(i) => (&path[..i], &path[i + 1..]),
            None => ("", path),
        };
        let name = if c.path.ends_with('/') { format!("{name}/") } else { name.to_string() };
        let name_w = d.r.ui_text_width(&name);
        let fg = if c.kind == Kind::Deleted { hex(t.muted) } else { hex(t.fg) };
        d.ui_text(&name, r.x + 28.0, y + 1.0, r.w - 36.0, ROW_H, fg);
        if !dir.is_empty() && 28.0 + name_w + 8.0 < r.w - 8.0 {
            d.ui_text(dir, r.x + 28.0 + name_w + 8.0, y + 1.0, r.w - 44.0 - name_w, ROW_H, hex(t.muted));
        }
    }
    if n > fit && fit > 0 {
        // Barra di scorrimento sottile.
        let track = fit as f32 * ROW_H;
        let h = (track * fit as f32 / n as f32).max(10.0);
        let y = top + (track - h) * view.scroll as f32 / (n - fit) as f32;
        d.fill(r.x + r.w - 4.0, y, 3.0, h, hex(t.surface));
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
                changes: vec![ch("src/app.rs", Kind::Modified), ch("docs/a/b.md", Kind::Added), ch("tmp/", Kind::Untracked), ch("gone.txt", Kind::Deleted)],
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
    fn section_height_is_bounded() {
        let v = view();
        assert_eq!(v.height(1000.0), HEAD_H + 4.0 * ROW_H + 8.0);
        assert!(v.height(100.0) <= 45.0);
    }
}
