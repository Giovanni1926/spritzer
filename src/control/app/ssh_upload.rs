//! Caricamento dei file trascinati su un pane SSH (protocollo e macchina a stati in
//! `src/entity/ssh_upload.rs`). Qui il collegamento con l'app: righe scritte nel pty come se le
//! battesse l'utente, filtro dell'output del pane (durante il caricamento niente arriva
//! all'emulatore VT, tranne gli `OSC 7502`), thread che invia i dati in base64 senza bloccare la
//! UI, conferme modali, tastiera bloccata (Esc o Ctrl+C annullano) e striscia di avanzamento.

use super::{App, PaneIo};
use crate::boundary::platform::window::{MessageKind, PromptColors};
use crate::control::workspace::Program;
use crate::entity::i18n::{fill, tr};
use crate::entity::layout::{PaneId, Rect};
use crate::entity::ssh_upload::{self as proto, Item, Outcome, Phase, Step, Upload};
use crate::entity::term::osc::{OscScanner, Report};
use sha2::{Digest, Sha256};
use std::fs::File;
use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

/// Timer che controlla timeout, fine dell'invio e ridisegno dell'avanzamento.
pub(super) const TICK_TIMER: usize = 0x5502;
const TICK_MS: u32 = 120;
/// Altezza della striscia di avanzamento in fondo al pane.
const STRIP_H: f32 = 30.0;

/// Stato condiviso con il thread che invia i dati.
#[derive(Default)]
struct Shared {
    sent: AtomicU64,
    cancel: AtomicBool,
    finished: AtomicBool,
    /// Il comando di annullamento è già stato scritto (dal thread o dall'app).
    abort_sent: AtomicBool,
    error: Mutex<Option<String>>,
    sha: Mutex<Option<String>>,
}

/// Messaggio da mostrare a fine caricamento: `true` = problema (finestra), `false` = riga di stato.
type Notice = (String, bool);

/// Caricamento in corso su un pane.
pub(super) struct Active {
    pane: PaneId,
    up: Upload,
    scanner: OscScanner,
    /// Inizio della fase corrente (per i timeout).
    since: Instant,
    /// Conferma da chiedere: (cartella remota, il file esiste già).
    ask: Option<(String, bool)>,
    shared: Option<Arc<Shared>>,
    /// Totale dei file e indice (da 0) di quello corrente.
    total_files: usize,
    index: usize,
    /// Perché si sta annullando (nulla se l'ha chiesto l'utente).
    reason: Option<String>,
    unverified: bool,
}

/// Stato del caricamento nell'app (un solo campo in `App`).
#[derive(Default)]
pub(super) struct UploadState {
    active: Option<Active>,
    notice: Option<Notice>,
}

fn colors(t: &'static crate::entity::theme::Theme) -> PromptColors {
    PromptColors { bg: t.mantle, fg: t.fg, muted: t.muted, field: t.surface, accent: t.accent, warn: t.warn, err: t.err }
}

fn make_nonce() -> String {
    let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    let mixed = (t as u64) ^ ((std::process::id() as u64) << 32) ^ (t >> 64) as u64;
    format!("{:x}", mixed.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 16)
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Legge fino a riempire `buf` (o fino a EOF); ritorna i byte letti.
fn read_full(f: &mut File, buf: &mut [u8]) -> std::io::Result<usize> {
    let mut n = 0;
    while n < buf.len() {
        match f.read(&mut buf[n..])? {
            0 => break,
            k => n += k,
        }
    }
    Ok(n)
}

/// Thread di invio: legge il file a blocchi, calcola lo sha256, scrive le righe base64 e `Ctrl+D`.
fn run_sender(mut out: impl Write, path: PathBuf, abort: Vec<u8>, sh: Arc<Shared>) {
    let res = (|| -> std::io::Result<bool> {
        let mut f = File::open(&path)?;
        let mut hasher = Sha256::new();
        let mut buf = vec![0u8; proto::LINE_BYTES * 512];
        loop {
            if sh.cancel.load(Ordering::Relaxed) {
                return Ok(false);
            }
            let n = read_full(&mut f, &mut buf)?;
            if n == 0 {
                break;
            }
            hasher.update(&buf[..n]);
            out.write_all(&proto::encode_lines(&buf[..n]))?;
            sh.sent.fetch_add(n as u64, Ordering::Relaxed);
            if n < buf.len() {
                break;
            }
        }
        *sh.sha.lock().unwrap_or_else(|e| e.into_inner()) = Some(hex(hasher.finalize().as_slice()));
        out.write_all(b"\x04")?;
        Ok(true)
    })();
    match res {
        Ok(true) => {}
        Ok(false) | Err(_) => {
            if let Err(e) = &res {
                *sh.error.lock().unwrap_or_else(|e| e.into_inner()) = Some(e.to_string());
            }
            if !sh.abort_sent.swap(true, Ordering::SeqCst) {
                let _ = out.write_all(&abort);
            }
        }
    }
    sh.finished.store(true, Ordering::SeqCst);
}

impl App {
    /// File trascinati da Windows su un pane SSH: avvia il caricamento nella cartella corrente
    /// della shell remota.
    pub(super) fn drop_on_ssh(&mut self, pane: PaneId, paths: Vec<std::path::PathBuf>) {
        let t = self.theme;
        let warn = |app: &App, text: &str| {
            app.win.message(text, MessageKind::Warning, colors(t));
        };
        let ssh_pty = self.panes.get(&pane).is_some_and(|p| matches!(p.program, Program::Ssh(_)) && p.pid().is_some());
        if !ssh_pty {
            return;
        }
        if self.ssh_upload.active.is_some() {
            warn(self, tr("Un caricamento è già in corso."));
            return;
        }
        let mut items = Vec::new();
        let mut dirs = Vec::new();
        let mut bad = Vec::new();
        for path in paths {
            let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            match std::fs::metadata(&path) {
                Ok(m) if m.is_dir() => dirs.push(name),
                Ok(m) if proto::valid_name(&name) => items.push(Item { path, name, size: m.len() }),
                _ => bad.push(name),
            }
        }
        if !dirs.is_empty() {
            warn(self, &fill("Cartelle non ancora supportate: {}", &[&dirs.join(", ")]));
        }
        if !bad.is_empty() {
            warn(self, &fill("File non caricabili: {}", &[&bad.join(", ")]));
        }
        if items.is_empty() {
            return;
        }
        let total_files = items.len();
        let mut up = Upload::new(make_nonce(), items);
        let Some(line) = up.next_probe() else { return };
        if let Some(p) = self.panes.get(&pane) {
            p.write(line.as_bytes());
        }
        self.ssh_upload.active = Some(Active {
            pane,
            up,
            scanner: OscScanner::default(),
            since: Instant::now(),
            ask: None,
            shared: None,
            total_files,
            index: 0,
            reason: None,
            unverified: false,
        });
        self.win.set_timer(TICK_TIMER, TICK_MS);
        self.invalidate();
    }

    /// Filtro dell'output del pane `id`: durante il caricamento niente va all'emulatore (solo gli
    /// `OSC 7502` fanno avanzare il protocollo). Ritorna i byte da passare al VT, se ce ne sono.
    pub(super) fn upload_filter(&mut self, id: PaneId, data: Vec<u8>) -> Option<Vec<u8>> {
        let a = match self.ssh_upload.active.as_mut() {
            Some(a) if a.pane == id => a,
            _ => return Some(data),
        };
        let mut reports = Vec::new();
        a.scanner.feed(&data, &mut reports);
        let end = a.scanner.last_end;
        let nonce = a.up.nonce.clone();
        for r in reports {
            if let Report::Upload(p) = r
                && let Some(reply) = proto::parse_reply(&nonce, &p)
            {
                self.upload_reply(reply);
            }
        }
        if self.ssh_upload.active.is_some() {
            return None;
        }
        // Finito: ciò che segue l'ultima risposta (di solito il nuovo prompt) torna visibile.
        end.map(|e| data[e..].to_vec()).filter(|d| !d.is_empty())
    }

    fn upload_reply(&mut self, reply: proto::Reply) {
        let Some(a) = self.ssh_upload.active.as_mut() else { return };
        let local_sha = a.shared.as_ref().and_then(|s| s.sha.lock().unwrap_or_else(|e| e.into_inner()).clone());
        let step = a.up.on_reply(reply, local_sha.as_deref());
        a.since = Instant::now();
        match step {
            Step::Ignore => {}
            Step::Ask { dir, exists } => a.ask = Some((dir, exists)),
            Step::NoBase64 => self.upload_end(Some((tr("Il server non ha il comando base64: impossibile caricare i file.").to_string(), true))),
            Step::Send => self.upload_start_sender(),
            Step::Finished(o) => {
                a.unverified |= o == Outcome::Unverified;
                a.up.record(&o);
                a.shared = None;
                self.upload_next();
            }
            Step::Aborted => {
                let notice = a.reason.take().map(|r| (r, true));
                self.upload_end(notice);
            }
        }
    }

    /// File successivo (sonda) o fine del caricamento con il riepilogo.
    fn upload_next(&mut self) {
        let Some(a) = self.ssh_upload.active.as_mut() else { return };
        match a.up.next_probe() {
            Some(line) => {
                a.index += 1;
                a.since = Instant::now();
                let pane = a.pane;
                if let Some(p) = self.panes.get(&pane) {
                    p.write(line.as_bytes());
                }
            }
            None => {
                let notice = if !a.up.errors.is_empty() {
                    (fill("Caricamento non riuscito:\n\n{}", &[&a.up.errors.join("\n")]), true)
                } else if a.up.done.is_empty() {
                    return self.upload_end(None);
                } else {
                    let tail = if a.unverified { tr(" (sha256 non verificabile sul server)") } else { "" };
                    let text = if a.up.done.len() == 1 {
                        fill("✓ caricato «{}» in {}", &[&a.up.done[0], &a.up.dir])
                    } else {
                        fill("✓ caricati {} file in {}", &[&a.up.done.len().to_string(), &a.up.dir])
                    };
                    (format!("{text}{tail}"), false)
                };
                self.upload_end(Some(notice));
            }
        }
    }

    fn upload_start_sender(&mut self) {
        let Some(a) = self.ssh_upload.active.as_mut() else { return };
        let Some(item) = a.up.cur.clone() else { return };
        let writer = match self.panes.get(&a.pane).and_then(|p| p.term()).map(|p| &p.pty) {
            Some(PaneIo::Pty(p)) => p.input_writer(),
            _ => return self.upload_end(None),
        };
        match writer {
            Ok(out) => {
                let sh = Arc::new(Shared::default());
                let abort = proto::abort_bytes(&a.up.nonce, &item.name);
                a.shared = Some(sh.clone());
                let spawned = std::thread::Builder::new().name("ssh-upload".into()).spawn(move || run_sender(out, item.path, abort, sh));
                if let Err(e) = spawned {
                    self.upload_end(Some((e.to_string(), true)));
                }
            }
            Err(e) => self.upload_end(Some((e.to_string(), true))),
        }
    }

    /// Chiude il caricamento: lo schermo del pane riparte da una riga pulita (il prompt di prima
    /// sta ancora sulla riga del cursore e la shell ne stampa uno nuovo).
    fn upload_end(&mut self, notice: Option<Notice>) {
        let Some(a) = self.ssh_upload.active.take() else { return };
        if let Some(sh) = &a.shared {
            sh.cancel.store(true, Ordering::Relaxed);
        }
        if let Some(p) = self.term_mut(a.pane) {
            let _ = p.vt.feed(b"\r\x1b[2K");
            p.vt.refresh();
        }
        self.win.kill_timer(TICK_TIMER);
        self.ssh_upload.notice = notice;
        self.invalidate();
    }

    /// Annulla scrivendo i comandi di pulizia (`reason`: motivo da mostrare, `None` se l'utente).
    fn upload_abort(&mut self, reason: Option<String>) {
        let Some(a) = self.ssh_upload.active.as_mut() else { return };
        let phase = a.up.phase;
        if matches!(phase, Phase::Aborting | Phase::Confirming) {
            return;
        }
        let bytes = a.up.abort();
        a.reason = reason;
        a.since = Instant::now();
        match &a.shared {
            // Il thread di invio scrive lui l'annullamento, in ordine con i dati.
            Some(sh) if !sh.finished.load(Ordering::SeqCst) => sh.cancel.store(true, Ordering::Relaxed),
            Some(sh) if !sh.abort_sent.swap(true, Ordering::SeqCst) => {
                let pane = a.pane;
                if let Some(p) = self.panes.get(&pane) {
                    p.write(&bytes);
                }
            }
            Some(_) => {}
            None => {
                let pane = a.pane;
                if let Some(p) = self.panes.get(&pane) {
                    p.write(&bytes);
                }
            }
        }
        self.invalidate();
    }

    /// Tasto con un caricamento sul pane in primo piano: la tastiera è bloccata, tranne Esc e
    /// Ctrl+C che annullano. `true` se il tasto è stato assorbito.
    pub(super) fn upload_key(&mut self, vk: u16) -> bool {
        // Con un popup di ricerca aperto la tastiera è sua (Ctrl+C copia, non annulla).
        if self.finders_open() {
            return false;
        }
        let focus = self.tabs[self.active].layout.focus;
        if !self.ssh_upload.active.as_ref().is_some_and(|a| a.pane == focus) {
            return false;
        }
        if vk == 0x1B || (self.mods.ctrl && vk == 0x43) {
            self.upload_abort(None);
        }
        self.eat_char();
        true
    }

    /// Click sulla «✕» della striscia: annulla il caricamento e i file che restano, anche se il pane
    /// non è quello in primo piano. Vero se il click era suo.
    pub(super) fn upload_strip_click(&mut self, x: f32, y: f32) -> bool {
        let Some(pane) = self.ssh_upload.active.as_ref().map(|a| a.pane) else { return false };
        let hit = self.shown().rects(self.pane_area(), super::GAP).into_iter().any(|(id, r)| id == pane && close_rect(super::header::body_rect(r)).contains(x, y));
        if hit {
            self.upload_abort(None);
        }
        hit
    }

    /// Un carattere (o IME) con un caricamento sul pane in primo piano va scartato.
    pub(super) fn upload_blocks_input(&self) -> bool {
        let focus = self.tabs[self.active].layout.focus;
        self.ssh_upload.active.as_ref().is_some_and(|a| a.pane == focus)
    }

    /// Timer e fine di ogni lettura: messaggio finale, conferma da chiedere, timeout, fine invio.
    pub(super) fn upload_tick(&mut self) {
        if let Some((text, problem)) = self.ssh_upload.notice.take() {
            if problem {
                self.win.message(&text, MessageKind::Warning, colors(self.theme));
            } else {
                self.status_msg = text;
            }
            self.invalidate();
        }
        let Some(a) = self.ssh_upload.active.as_mut() else {
            self.win.kill_timer(TICK_TIMER);
            return;
        };
        if !self.panes.contains_key(&a.pane) {
            return self.upload_end(None);
        }
        if let Some((dir, exists)) = a.ask.take() {
            let item = a.up.cur.clone().unwrap_or(Item { path: PathBuf::new(), name: String::new(), size: 0 });
            let mut text = fill("Carico «{}» ({}) in {}?", &[&item.name, &proto::human_size(item.size), &dir]);
            if exists {
                text.push_str(tr("\n\nEsiste già: verrà sovrascritto."));
            }
            let label = if exists { "Sovrascrivi" } else { "Carica" };
            let yes = self.win.confirm("Carica su SSH", &text, label, colors(self.theme));
            let Some(a) = self.ssh_upload.active.as_mut() else { return };
            if !self.panes.contains_key(&a.pane) {
                return self.upload_end(None);
            }
            a.since = Instant::now();
            if yes {
                if let Some(line) = a.up.begin_transfer() {
                    let pane = a.pane;
                    if let Some(p) = self.panes.get(&pane) {
                        p.write(line.as_bytes());
                    }
                }
            } else {
                // Saltato: il comando di trasferimento non è partito, si passa al prossimo.
                self.upload_next();
            }
            self.invalidate();
            return;
        }
        let elapsed = a.since.elapsed();
        match a.up.phase {
            Phase::Probing if elapsed > proto::PROBE_TIMEOUT => {
                let msg = tr("La shell remota non risponde: serve un prompt libero (niente programmi a schermo intero).").to_string();
                self.upload_end(Some((msg, true)));
            }
            Phase::AwaitReady if elapsed > proto::READY_TIMEOUT => {
                self.upload_abort(Some(tr("Il server non ha risposto al comando di trasferimento.").to_string()));
            }
            Phase::Sending => {
                let sh = a.shared.clone();
                if let Some(sh) = sh {
                    let err = sh.error.lock().unwrap_or_else(|e| e.into_inner()).take();
                    if let Some(e) = err {
                        a.up.phase = Phase::Aborting;
                        a.reason = Some(fill("Errore nell'invio del file: {}", &[&e]));
                        a.since = Instant::now();
                    } else if sh.finished.load(Ordering::SeqCst) {
                        a.up.sent_all();
                        a.since = Instant::now();
                    }
                }
                self.invalidate();
            }
            Phase::AwaitDone if elapsed > proto::DONE_TIMEOUT => {
                self.upload_abort(Some(tr("Il server non ha confermato il caricamento.").to_string()));
            }
            Phase::Aborting => {
                // Invio finito proprio mentre si annullava: il comando lo scrive l'app.
                if let (Some(sh), Some(item)) = (a.shared.clone(), a.up.cur.clone())
                    && sh.finished.load(Ordering::SeqCst)
                    && !sh.abort_sent.swap(true, Ordering::SeqCst)
                {
                    let bytes = proto::abort_bytes(&a.up.nonce, &item.name);
                    let pane = a.pane;
                    if let Some(p) = self.panes.get(&pane) {
                        p.write(&bytes);
                    }
                }
                let a = self.ssh_upload.active.as_mut().expect("attivo");
                if a.since.elapsed() > proto::ABORT_TIMEOUT {
                    let notice = a.reason.take().map(|r| (r, true));
                    self.upload_end(notice);
                }
            }
            Phase::AwaitDone | Phase::AwaitReady | Phase::Probing | Phase::Confirming => self.invalidate(),
        }
    }

    /// Testo e avanzamento (0..1) della striscia da disegnare sul pane `id`.
    pub(super) fn upload_view(&self) -> Option<(PaneId, String, f32)> {
        let a = self.ssh_upload.active.as_ref()?;
        let item = a.up.cur.as_ref()?;
        let sent = a.shared.as_ref().map_or(0, |s| s.sent.load(Ordering::Relaxed));
        let frac = if item.size == 0 { 0.0 } else { (sent as f32 / item.size as f32).clamp(0.0, 1.0) };
        let count = if a.total_files > 1 { format!("[{}/{}] ", a.index + 1, a.total_files) } else { String::new() };
        let what = match a.up.phase {
            Phase::Probing => tr("controllo la shell remota…").to_string(),
            Phase::Confirming => tr("in attesa di conferma").to_string(),
            Phase::AwaitReady => tr("preparo il server…").to_string(),
            Phase::Sending => format!(
                "{}%  ({} / {})  ·  {}",
                (frac * 100.0).floor() as u32,
                proto::human_size(sent),
                proto::human_size(item.size),
                tr("Esc annulla")
            ),
            Phase::AwaitDone => tr("verifico sul server…").to_string(),
            Phase::Aborting => tr("annullo…").to_string(),
        };
        let frac = if a.up.phase == Phase::AwaitDone { 1.0 } else { frac };
        Some((a.pane, format!("↑ {count}{}  —  {what}", item.name), frac))
    }
}

/// Zona della «✕» nella striscia in fondo a `body`.
fn close_rect(body: Rect) -> Rect {
    let h = STRIP_H.min(body.h);
    Rect::new(body.x + body.w - 26.0, body.y + body.h - h, 26.0, h)
}

/// Striscia di avanzamento in fondo al corpo del pane (`body`), con la «✕» che annulla.
pub(super) fn draw_strip(d: &mut crate::boundary::platform::gfx::Draw, t: &crate::entity::theme::Theme, body: Rect, text: &str, frac: f32) {
    use crate::boundary::platform::gfx::hex;
    let h = STRIP_H.min(body.h);
    let y = body.y + body.h - h;
    d.fill(body.x, y, body.w, h, hex(t.mantle));
    d.fill(body.x, y, body.w, 1.0, hex(t.surface));
    d.ui_text(text, body.x + 10.0, y + 4.0, (body.w - 40.0).max(0.0), 18.0, hex(t.fg));
    crate::boundary::ui::widgets::close_glyph(d, t, close_rect(body), crate::entity::style::glyph::Zone::Pane, false);
    let bar_w = (body.w - 40.0).max(0.0);
    d.fill(body.x + 10.0, y + h - 6.0, bar_w, 3.0, hex(t.surface));
    d.fill(body.x + 10.0, y + h - 6.0, bar_w * frac, 3.0, hex(t.accent));
}
