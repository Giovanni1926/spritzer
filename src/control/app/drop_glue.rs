//! File trascinati da Esplora file sulla finestra (e voci dell'albero portate su un terminale o
//! fuori dalla finestra): sull'albero dell'explorer si copiano nella
//! cartella sotto il mouse; nei terminali locali si scrivono i percorsi (come incollati, tradotti
//! per WSL e sandbox); nei terminali SSH i file si caricano dentro la sessione aperta
//! (`ssh_upload.rs`). Se fra gli elementi c'è una cartella, che quel protocollo non gestisce, tutto
//! passa da `scp` (src/boundary/system/upload.rs). La coda degli invii si vede nella barra di
//! stato, a sinistra dell'avviso di aggiornamento: «⇡ 2/5 nome» con la barra di avanzamento, poi
//! il riepilogo (click per toglierlo). La «✕» in fondo svuota la coda in qualunque momento.

use super::{App, GAP, STATUS_H, sandbox_mount};
use crate::boundary::platform::gfx::{Draw, hex};
use crate::boundary::platform::window::PromptColors;
use crate::boundary::system::ssh::scp_executable;
use crate::control::workspace::Program;
use crate::entity::drop_paths;
use crate::entity::layout::{PaneId, Rect};
use crate::entity::theme::Theme;
use crate::entity::upload::{Item, Status, Summary};
use crate::entity::prompt::attachments::{Attachments, Candidate, Lines};
use std::path::{Path, PathBuf};

/// Larghezza della sezione dei caricamenti nella barra di stato.
const UPLOAD_W: f32 = 300.0;
/// Larghezza della «✕» che svuota la coda, in fondo alla sezione.
pub(super) const CLEAR_W: f32 = 22.0;
/// Righe al massimo nel tooltip della coda.
const TIP_LINES: usize = 12;

impl App {
    /// File rilasciati nel punto (x, y) DIP.
    pub(super) fn on_drop(&mut self, x: f32, y: f32, paths: Vec<PathBuf>) {
        if paths.is_empty() || self.settings.is_some() {
            return;
        }
        if self.explorer.drop_files(&paths, x, y) {
            self.invalidate();
            return;
        }
        let target = self
            .drop_pane(x, y)
            .or_else(|| self.panes.contains_key(&self.tabs[self.active].layout.focus).then_some(self.tabs[self.active].layout.focus));
        let Some(id) = target else {
            self.status_msg = crate::entity::i18n::tr("rilascia i file su un terminale").to_string();
            self.invalidate();
            return;
        };
        self.drop_on_pane(id, paths);
    }

    /// Terminale visibile sotto il punto.
    fn drop_pane(&self, x: f32, y: f32) -> Option<PaneId> {
        let rects = self.shown().rects(self.pane_area(), GAP);
        rects.into_iter().find(|(id, r)| self.panes.contains_key(id) && r.contains(x, y)).map(|(id, _)| id)
    }

    /// Terminale su cui finirebbe la voce dell'albero che si sta trascinando.
    pub(super) fn tree_drop_pane(&self) -> Option<PaneId> {
        let (_, x, y) = self.explorer.dragging()?;
        self.drop_pane(x, y)
    }

    /// Voce dell'albero rilasciata: su un terminale vale come un file trascinato da Windows. Falso
    /// se il rilascio riguarda l'explorer.
    pub(super) fn tree_drop(&mut self, x: f32, y: f32) -> bool {
        if self.explorer.dragging().is_none() {
            return false;
        }
        let Some(id) = self.drop_pane(x, y) else { return false };
        let Some(paths) = self.explorer.take_dragged() else { return false };
        self.explorer.release_if_outside(x, y);
        self.drop_on_pane(id, paths);
        true
    }

    /// Voce dell'albero portata fuori dalla finestra: il trascinamento passa a Windows, così si
    /// può rilasciare in Esplora file o in un'altra app.
    pub(super) fn tree_drag_out(&mut self, x: f32, y: f32) {
        let (w, h) = self.client_dip();
        if self.explorer.dragging().is_none() || Rect::new(0.0, 0.0, w, h).contains(x, y) {
            return;
        }
        let Some(paths) = self.explorer.take_dragged() else { return };
        self.explorer.set_dragged_out(paths.clone());
        self.invalidate();
        if let Err(e) = self.win.drag_files(&paths) {
            self.status_msg = crate::entity::i18n::fill("trascinamento non riuscito: {}", &[&e.message()]);
            self.invalidate();
        }
    }

    fn drop_on_pane(&mut self, id: PaneId, paths: Vec<PathBuf>) {
        self.set_focus(id);
        let (program, cwd) = (self.panes[&id].program.clone(), self.panes[&id].cwd.clone());
        let strs: Vec<String> = paths.iter().map(|p| p.to_string_lossy().into_owned()).collect();
        let text = match &program {
            Program::Ssh(name) => {
                if paths.iter().any(|p| p.is_dir()) {
                    self.upload(id, name, &paths);
                } else {
                    self.drop_on_ssh(id, paths);
                }
                self.invalidate();
                return;
            }
            Program::Wsl(_) => drop_paths::join(strs.iter().map(|p| drop_paths::wsl_arg(p))),
            Program::Sandbox => {
                let (mount, _) = sandbox_mount(&self.config.sandbox, &cwd);
                let mapped: Option<Vec<String>> = strs.iter().map(|p| drop_paths::sandbox_arg(p, &mount)).collect();
                let Some(mapped) = mapped else {
                    self.status_msg = crate::entity::i18n::tr("file fuori da /work: la sandbox vede solo la cartella montata").to_string();
                    self.invalidate();
                    return;
                };
                drop_paths::join(mapped)
            }
            _ => drop_paths::join(strs.iter().map(|p| drop_paths::windows_arg(p))),
        };
        self.paste_text(&text);
        self.invalidate();
    }

    /// Accoda l'invio di `paths` alla macchina della connessione `name` (terminale `id`).
    fn upload(&mut self, id: PaneId, name: &str, paths: &[PathBuf]) {
        let cfg = &self.config.ssh;
        let conn = cfg.resolve(name);
        let dir = conn.upload_dir(&self.panes[&id].cwd);
        let exe = scp_executable(cfg);
        let dest = if dir.is_empty() { format!("{name}:~") } else { format!("{name}:{dir}") };
        let items: Vec<Item> = paths
            .iter()
            .map(|p| {
                let meta = std::fs::metadata(p).ok();
                let is_dir = meta.as_ref().is_some_and(|m| m.is_dir());
                Item {
                    name: p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| p.to_string_lossy().into_owned()),
                    dest: dest.clone(),
                    bytes: meta.filter(|m| m.is_file()).map_or(0, |m| m.len()),
                    exe: exe.clone(),
                    args: conn.scp_args(cfg, &p.to_string_lossy(), &dir, is_dir),
                    status: Status::Waiting,
                }
            })
            .collect();
        self.status_msg = crate::entity::i18n::fill("invio di {} file a {}", &[&items.len().to_string(), &dest]);
        self.uploads.enqueue(items);
    }

    /// Rettangolo della sezione dei caricamenti, se c'è una coda.
    pub(super) fn upload_rect(&self) -> Option<(Rect, Summary)> {
        let s = self.uploads.summary()?;
        let (w, h) = self.client_dip();
        let right = self.update_badge().map_or(w - 4.0, |(r, _)| r.x - 6.0);
        Some((Rect::new((right - UPLOAD_W).max(0.0), h - STATUS_H, UPLOAD_W.min(right), STATUS_H), s))
    }

    /// Click sulla sezione: la «✕» svuota la coda (con conferma se ci sono invii da finire); a coda
    /// finita basta un click ovunque. Vero se il click era suo.
    pub(super) fn upload_click(&mut self, x: f32, y: f32) -> bool {
        let Some((r, s)) = self.upload_rect().filter(|(r, _)| r.contains(x, y)) else { return false };
        if !s.finished && clear_rect(r).contains(x, y) {
            let t = self.theme;
            let colors = PromptColors { bg: t.mantle, fg: t.fg, muted: t.muted, field: t.surface, accent: t.accent, warn: t.warn, err: t.err };
            let text = crate::entity::i18n::fill(
                "File non ancora inviati: {}. Quello in corso viene interrotto e può restare incompleto sulla macchina remota.",
                &[&(s.total - s.done).to_string()],
            );
            if self.win.confirm("Svuotare la coda dei caricamenti?", &text, "Svuota", colors) {
                self.uploads.clear();
                self.status_msg = crate::entity::i18n::tr("coda dei caricamenti svuotata").to_string();
                self.invalidate();
            }
        } else if self.uploads.dismiss() {
            self.invalidate();
        }
        true
    }

    /// Tooltip della coda: un file per riga con l'esito.
    pub(super) fn upload_tip(&self) -> String {
        let tr = crate::entity::i18n::tr;
        let mut lines: Vec<String> = self
            .uploads
            .lines(TIP_LINES)
            .into_iter()
            .map(|(name, st, dest)| match st {
                Status::Waiting => format!("· {name} → {dest} ({})", tr("in coda")),
                Status::Running => format!("⇡ {name} → {dest}"),
                Status::Done => format!("✓ {name} → {dest}"),
                Status::Failed(e) => format!("✗ {name} → {dest}: {e}"),
            })
            .collect();
        if self.uploads.summary().is_some_and(|s| s.finished) {
            lines.push(tr("Clic per chiudere").to_string());
        } else {
            lines.push(tr("✕ svuota la coda").to_string());
        }
        lines.join("\n")
    }
}

/// Candidati per gli allegati della finestra del prompt (#182) dai file, cartelle o selezione
/// dell'albero trascinati: i percorsi dentro `base` (cartella del workspace) diventano relativi
/// con `/`, gli altri restano come sono. Un file inesistente resta un candidato mancante; un
/// contenuto binario viene riconosciuto da [`Candidate::from_bytes`]. `lines` vale solo per un
/// file singolo selezionato nell'editor (`file:inizio-fine`).
#[allow(dead_code)]
pub(super) fn attachment_candidates(paths: &[PathBuf], base: &Path, lines: Option<Lines>) -> Vec<Candidate> {
    paths.iter().map(|p| candidate_for_path(p, base, lines)).collect()
}

fn candidate_for_path(path: &Path, base: &Path, lines: Option<Lines>) -> Candidate {
    let display = relative_path(path, base);
    let Ok(meta) = std::fs::metadata(path) else {
        return Candidate::missing(display);
    };
    if meta.is_dir() {
        return Candidate::folder(display);
    }
    match std::fs::read(path) {
        Ok(bytes) => {
            let c = Candidate::from_bytes(display, &bytes);
            if let Some(lines) = lines { c.with_lines(lines) } else { c }
        }
        Err(_) => Candidate::missing(display),
    }
}

/// Aggiunge agli allegati della finestra del prompt i percorsi trascinati nell'area «Prima»;
/// `include_content` è vero tenendo `Ctrl`. Restituisce gli indici delle voci aggiunte (le note
/// dei rifiuti restano in [`Attachments::notes`]). Da chiamare dal gestore del rilascio nella
/// finestra del prompt quando esisterà (#137): qui sta la parte indipendente di drag/drop.
#[allow(dead_code)]
pub(super) fn add_attachment_paths(
    attachments: &mut Attachments,
    paths: &[PathBuf],
    base: &Path,
    lines: Option<Lines>,
    include_content: bool,
) -> Vec<usize> {
    attachment_candidates(paths, base, lines)
        .into_iter()
        .filter_map(|c| attachments.add(c, include_content))
        .collect()
}

fn relative_path(path: &Path, base: &Path) -> String {
    if let Ok(rel) = path.strip_prefix(base) {
        let s = rel.to_string_lossy().replace('\\', "/");
        if !s.is_empty() {
            return s;
        }
    }
    path.to_string_lossy().replace('\\', "/")
}

/// Nome della voce trascinata dall'albero, accanto al mouse.
pub(super) fn draw_dragged(d: &mut Draw, t: &Theme, dragged: Option<(&[PathBuf], f32, f32)>) {
    let Some((ps, x, y)) = dragged else { return };
    // Una voce: il suo nome; più voci: quante sono.
    let name = match ps {
        [p] => p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
        _ => crate::entity::i18n::fill("{} elementi", &[&ps.len().to_string()]),
    };
    let w = d.r.ui_text_width(&name) + 16.0;
    let (x, y) = (x + 14.0, y + 12.0);
    d.fill(x, y, w, 24.0, hex(t.surface));
    d.outline(x, y, w, 24.0, hex(t.accent), 1.0);
    d.ui_text(&name, x + 8.0, y + 4.0, w, 20.0, hex(t.fg));
}

/// Zona della «✕» nella sezione `r`.
fn clear_rect(r: Rect) -> Rect {
    Rect::new(r.x + r.w - CLEAR_W, r.y, CLEAR_W, r.h)
}

/// Disegna la sezione dei caricamenti nella barra di stato.
pub(super) fn draw(d: &mut Draw, t: &Theme, view: &Option<(Rect, Summary)>) {
    let Some((r, s)) = view else { return };
    d.fill(r.x, r.y, r.w, r.h, hex(t.mantle));
    let (text, color) = if s.finished {
        if s.failed > 0 {
            (crate::entity::i18n::fill("✗ {} di {} file non inviati", &[&s.failed.to_string(), &s.total.to_string()]), t.err)
        } else {
            (crate::entity::i18n::fill("✓ {} file inviati", &[&s.total.to_string()]), t.fg)
        }
    } else {
        let n = (s.done + 1).min(s.total);
        (format!("⇡ {n}/{} {}", s.total, s.current.as_deref().unwrap_or("")), t.fg)
    };
    // Testo a sinistra, poi barra di avanzamento e «✕».
    let bw = 70.0;
    let x = clear_rect(*r);
    crate::boundary::ui::widgets::close_glyph(d, t, x, crate::entity::style::glyph::Zone::Chrome, false);
    let (bx, by) = (x.x - bw - 4.0, r.y + r.h / 2.0 - 3.0);
    d.fill(bx, by, bw, 6.0, hex(t.surface));
    let fill = if s.finished && s.failed > 0 { t.err } else { t.accent };
    d.fill(bx, by, bw * s.frac.clamp(0.0, 1.0), 6.0, hex(fill));
    d.ui_text(&text, r.x + 6.0, crate::entity::style::text_top(r.y, r.h), (bx - r.x - 12.0).max(0.0), r.h, hex(color));
}
