//! File trascinati da Esplora file su un terminale: nei terminali locali si scrivono i percorsi
//! (come incollati), nei terminali SSH i file si inviano alla macchina con `scp`
//! (src/boundary/system/upload.rs). La coda degli invii si vede nella barra di stato, a sinistra
//! dell'avviso di aggiornamento: «⇡ 2/5 nome» con la barra di avanzamento, poi il riepilogo
//! (click per toglierlo).

use super::{App, GAP, STATUS_H};
use crate::boundary::platform::gfx::{Draw, hex};
use crate::boundary::system::ssh::scp_executable;
use crate::control::workspace::Program;
use crate::entity::layout::{PaneId, Rect};
use crate::entity::theme::Theme;
use crate::entity::upload::{Item, Status, Summary, paste_text};
use std::path::PathBuf;

/// Larghezza della sezione dei caricamenti nella barra di stato.
const UPLOAD_W: f32 = 300.0;
/// Righe al massimo nel tooltip della coda.
const TIP_LINES: usize = 12;

impl App {
    /// File rilasciati nel punto (x, y) DIP.
    pub(super) fn on_drop(&mut self, x: f32, y: f32, paths: Vec<PathBuf>) {
        let target = self
            .shown()
            .rects(self.pane_area(), GAP)
            .into_iter()
            .find(|(id, r)| self.panes.contains_key(id) && r.contains(x, y))
            .map(|(id, _)| id)
            .or_else(|| self.panes.contains_key(&self.tabs[self.active].layout.focus).then_some(self.tabs[self.active].layout.focus));
        let Some(id) = target else {
            self.status_msg = crate::entity::i18n::tr("rilascia i file su un terminale").to_string();
            self.invalidate();
            return;
        };
        self.set_focus(id);
        let ssh = match &self.panes[&id].program {
            Program::Ssh(name) => Some(name.clone()),
            _ => None,
        };
        match ssh {
            Some(name) => self.upload(id, &name, &paths),
            None => self.paste_text(&paste_text(&paths)),
        }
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

    /// Click sulla sezione: a coda finita toglie il riepilogo. Vero se il click era suo.
    pub(super) fn upload_click(&mut self, x: f32, y: f32) -> bool {
        if !self.upload_rect().is_some_and(|(r, _)| r.contains(x, y)) {
            return false;
        }
        if self.uploads.dismiss() {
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
        }
        lines.join("\n")
    }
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
    // Barra di avanzamento a destra, testo a sinistra.
    let bw = 70.0;
    let (bx, by) = (r.x + r.w - bw - 4.0, r.y + r.h / 2.0 - 3.0);
    d.fill(bx, by, bw, 6.0, hex(t.surface));
    let fill = if s.finished && s.failed > 0 { t.err } else { t.accent };
    d.fill(bx, by, bw * s.frac.clamp(0.0, 1.0), 6.0, hex(fill));
    d.ui_text(&text, r.x + 6.0, r.y + 3.0, (r.w - bw - 16.0).max(0.0), r.h, hex(color));
}
