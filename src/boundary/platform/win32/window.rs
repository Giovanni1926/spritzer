//! Finestra principale Win32: classe, ciclo dei messaggi e traduzione dei `WM_*` in
//! [`Event`] neutri per il controllo. [`Window`] offre al controllo i servizi della finestra
//! (ridisegno, timer, cattura del mouse, titolo, dialoghi) senza esporre `HWND`.

use crate::control::input::{CursorKind, Event, Handler, ImeUpdate, Mods, MouseButton, Reply, Wake, Waker};
use std::time::Duration;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{DWMWA_BORDER_COLOR, DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute};
use windows::Win32::Foundation::COLORREF;
use windows::Win32::Graphics::Gdi::{BeginPaint, ClientToScreen, EndPaint, InvalidateRect, PAINTSTRUCT, ScreenToClient, ValidateRect};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::Ime::{
    CANDIDATEFORM, CFS_CANDIDATEPOS, GCS_COMPATTR, GCS_COMPSTR, GCS_CURSORPOS, GCS_RESULTSTR, HIMC, IME_COMPOSITION_STRING,
    ImmGetCompositionStringW, ImmGetContext, ImmReleaseContext, ImmSetCandidateWindow,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, GetDoubleClickTime, GetFocus, GetKeyState, ReleaseCapture, SetCapture, SetFocus, TME_LEAVE, TRACKMOUSEEVENT,
    TrackMouseEvent, VK_CONTROL, VK_ESCAPE, VK_LBUTTON, VK_LWIN, VK_MENU, VK_RBUTTON, VK_RWIN, VK_SHIFT,
};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, PCWSTR, w};

/// Unico messaggio con cui i thread di lavoro svegliano la finestra; `wParam` = [`Wake`].
const WM_WAKE: u32 = WM_APP + 1;
/// Distruzione differita di una finestra secondaria ([`Window::destroy`]): fuori dal gestore,
/// così l'attivazione della finestra principale non rientra nel gestore mentre lavora.
const WM_DESTROY_SELF: u32 = WM_APP + 2;
/// Spostamento col mouse chiesto da [`Window::begin_move_drag`]: anche questo fuori dal
/// gestore, perché il ciclo modale dello spostamento consegna gli eventi della finestra.
const WM_BEGIN_MOVE: u32 = WM_APP + 3;
/// Nome della classe: `spritzer.exe hook` cerca la finestra per classe (src/boundary/cli/hook.rs).
pub const CLASS_NAME: PCWSTR = w!("SpritzerWindow");
pub(super) const CLASS_NAME_STR: &str = "SpritzerWindow";
/// Classe delle finestre secondarie (documenti staccati): diversa da quella principale, così
/// `spritzer.exe hook` e i comandi da riga di comando trovano sempre la principale.
const DOC_CLASS_NAME: PCWSTR = w!("SpritzerDocWindow");

/// Identità dell'app per la barra delle applicazioni. Senza, Windows la ricava dal percorso dell'exe
/// e dopo un aggiornamento tiene l'icona vecchia. `install.ps1` scrive la stessa sui collegamenti
/// (un'icona fissata e la finestra restano un bottone solo) e avvisa Explorer che è cambiata.
const APP_USER_MODEL_ID: PCWSTR = w!("GiovanniBalzano.Spritzer");

thread_local! {
    /// Gestore creato in `run` (puntatore in `GWLP_USERDATA` di ogni finestra dell'app).
    static HANDLER: std::cell::Cell<isize> = const { std::cell::Cell::new(0) };
    /// Finestra del messaggio in gestione ([`event_window`]).
    static CURRENT: std::cell::Cell<isize> = const { std::cell::Cell::new(0) };
}

/// Finestra da cui viene l'evento che il gestore sta trattando (la principale o una secondaria
/// creata con [`Window::create_secondary`]). `None` fuori dalla gestione di un messaggio.
pub fn event_window() -> Option<Window> {
    let h = CURRENT.with(|c| c.get());
    (h != 0).then(|| Window(HWND(h as _)))
}

fn wake_code(w: Wake) -> usize {
    match w {
        Wake::Pty => 0,
        Wake::Usage => 1,
        Wake::Git => 2,
        Wake::GitRemovals => 3,
        Wake::Browser => 4,
        Wake::Assets => 5,
        Wake::Sessions => 6,
        Wake::Api => 7,
        Wake::Fs => 8,
        Wake::Update => 9,
        Wake::Upload => 10,
        Wake::Sql => 11,
        Wake::Files => 12,
        Wake::Index => 13,
        Wake::Search => 14,
        Wake::Integrations => 15,
        Wake::Spelling => 17,
        Wake::Prose => 19,
        Wake::Editor => 18,
        Wake::Chat => 20,
        Wake::Delegate => 21,
        Wake::Pdf => 22,
    }
}

fn wake_from(code: usize) -> Option<Wake> {
    Some(match code {
        0 => Wake::Pty,
        1 => Wake::Usage,
        2 => Wake::Git,
        3 => Wake::GitRemovals,
        4 => Wake::Browser,
        5 => Wake::Assets,
        6 => Wake::Sessions,
        7 => Wake::Api,
        8 => Wake::Fs,
        9 => Wake::Update,
        10 => Wake::Upload,
        11 => Wake::Sql,
        12 => Wake::Files,
        13 => Wake::Index,
        14 => Wake::Search,
        15 => Wake::Integrations,
        17 => Wake::Spelling,
        19 => Wake::Prose,
        18 => Wake::Editor,
        20 => Wake::Chat,
        21 => Wake::Delegate,
        22 => Wake::Pdf,
        _ => return None,
    })
}

/// Esito di un messaggio modale.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    Ok,
    Yes,
    No,
    Cancel,
}

/// Tipo di messaggio modale.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MessageKind {
    Info,
    Warning,
    Error,
    /// Domanda con Sì / No.
    YesNo,
    /// Avviso con Sì / No / Annulla.
    YesNoCancel,
}

/// Colori `0xRRGGBB` del tema per il campo di testo modale.
pub use super::prompt::Colors as PromptColors;

/// La finestra principale, vista dal controllo. Si copia liberamente sul thread UI.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Window(HWND);

impl Window {
    /// Maniglia nativa, solo per gli altri adattatori Win32 (renderer, browser).
    pub(crate) fn hwnd(self) -> HWND {
        self.0
    }

    /// Identificatore numerico della finestra, passato ai processi figli (hook).
    pub fn id(self) -> isize {
        self.0.0 as isize
    }

    /// Maniglia `Send` per svegliare il thread UI da altri thread.
    pub fn waker(self) -> Waker {
        let raw = self.id();
        // SAFETY: PostMessageW si può chiamare da qualsiasi thread; se la finestra non esiste
        // più la chiamata fallisce senza effetti.
        Waker::new(move |w| unsafe {
            let _ = PostMessageW(Some(HWND(raw as _)), WM_WAKE, WPARAM(wake_code(w)), LPARAM(0));
        })
    }

    /// Chiede un ridisegno.
    pub fn invalidate(self) {
        let _ = unsafe { InvalidateRect(Some(self.0), None, false) };
    }

    /// Segna la finestra come appena ridisegnata (dopo un disegno fuori da `Event::Paint`).
    pub fn validate(self) {
        let _ = unsafe { ValidateRect(Some(self.0), None) };
    }

    pub fn dpi(self) -> f32 {
        unsafe { GetDpiForWindow(self.0) as f32 }
    }

    /// Dimensione dell'area client in pixel.
    pub fn client_size(self) -> (u32, u32) {
        let mut rc = RECT::default();
        let _ = unsafe { GetClientRect(self.0, &mut rc) };
        ((rc.right - rc.left).max(0) as u32, (rc.bottom - rc.top).max(0) as u32)
    }

    pub fn capture_mouse(self) {
        unsafe { SetCapture(self.0) };
    }

    pub fn release_mouse(self) {
        let _ = unsafe { ReleaseCapture() };
    }

    /// Mostra subito il cursore indicato: con il mouse catturato Windows non chiede il cursore
    /// (`Event::QueryCursor`), così un trascinamento può cambiarlo da sé.
    pub fn show_cursor(self, kind: CursorKind) {
        set_cursor(kind);
    }

    /// Trascinamento di file dall'app verso un'altra finestra (`DoDragDrop`, solo copia). Va
    /// chiamato col tasto sinistro premuto e ritorna al rilascio. I file rilasciati su questa
    /// stessa finestra arrivano come [`Event::DropFiles`].
    pub fn drag_files(self, paths: &[std::path::PathBuf]) -> windows::core::Result<()> {
        use windows::Win32::System::Ole::{DROPEFFECT_COPY, IDropSource, OleInitialize, OleUninitialize};
        use windows::Win32::UI::Shell::SHDoDragDrop;
        // SAFETY: `OleInitialize` riuscita è bilanciata da `OleUninitialize`, dopo che `data` è
        // stato rilasciato; siamo sul thread della finestra.
        unsafe {
            let _ = ReleaseCapture();
            OleInitialize(None)?;
            let res = file_data(paths).and_then(|data| SHDoDragDrop(Some(self.0), &data, None::<&IDropSource>, DROPEFFECT_COPY));
            OleUninitialize();
            res.map(|_| ())
        }
    }

    /// Avvisa con `Event::MouseLeave` quando il mouse esce dalla finestra.
    pub fn track_mouse_leave(self) {
        let mut tme = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: self.0, dwHoverTime: 0 };
        let _ = unsafe { TrackMouseEvent(&mut tme) };
    }

    /// Posizione del mouse in pixel dell'area client.
    pub fn cursor_pos(self) -> (i32, i32) {
        let mut pt = POINT::default();
        unsafe {
            let _ = GetCursorPos(&mut pt);
            let _ = ScreenToClient(self.0, &mut pt);
        }
        (pt.x, pt.y)
    }

    /// Timer periodico `id` che produce `Event::Timer(id)`; riarmarlo ne cambia il periodo.
    pub fn set_timer(self, id: usize, ms: u32) {
        unsafe { SetTimer(Some(self.0), id, ms, None) };
    }

    pub fn kill_timer(self, id: usize) {
        let _ = unsafe { KillTimer(Some(self.0), id) };
    }

    /// «Effetti di animazione» di Windows acceso? (`SPI_GETCLIENTAREAANIMATION`). Con false le
    /// micro-animazioni dell'app sono istantanee (anche in Desktop remoto). Il valore si rilegge
    /// a ogni `Event::SettingsChanged`.
    pub fn animations_enabled() -> bool {
        use windows::Win32::UI::WindowsAndMessaging::{SPI_GETCLIENTAREAANIMATION, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SystemParametersInfoW};
        let mut on: i32 = 0;
        // SAFETY: `on` è un BOOL/i32 vivo per la durata della chiamata.
        let ok = unsafe {
            SystemParametersInfoW(
                SPI_GETCLIENTAREAANIMATION,
                0,
                Some(&mut on as *mut i32 as *mut core::ffi::c_void),
                SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
            )
        };
        ok.is_ok() && on != 0
    }

    /// Durata in ms di una fase (acceso o spento) del cursore lampeggiante secondo Windows;
    /// `None` se Windows dice di non lampeggiare (o non risponde).
    pub fn caret_blink_ms() -> Option<u32> {
        // 0 = errore, u32::MAX (INFINITE) = il cursore non lampeggia.
        match unsafe { GetCaretBlinkTime() } {
            0 | u32::MAX => None,
            ms => Some(ms),
        }
    }

    /// Intervallo e distanza (pixel) entro cui due click sono un doppio click.
    pub fn double_click(self) -> (Duration, f64) {
        let interval = Duration::from_millis(unsafe { GetDoubleClickTime() } as u64);
        let distance = unsafe { GetSystemMetrics(SM_CXDOUBLECLK) }.max(4) as f64;
        (interval, distance)
    }

    pub fn set_title(self, text: &str) {
        let _ = unsafe { SetWindowTextW(self.0, &HSTRING::from(text)) };
    }

    /// Barra del titolo scura (temi scuri) o chiara.
    pub fn set_dark_title_bar(self, dark: bool) {
        let dark = dark as i32;
        let _ = unsafe { DwmSetWindowAttribute(self.0, DWMWA_USE_IMMERSIVE_DARK_MODE, &dark as *const i32 as _, 4) };
    }

    /// Colore `0xRRGGBB` del filo attorno alla finestra (Windows 11, build 22000+; su Windows 10
    /// la chiamata non ha effetto e resta quello di sistema).
    pub fn set_border_color(self, rgb: u32) {
        let bgr = ((rgb & 0xff) << 16) | (rgb & 0xff00) | ((rgb >> 16) & 0xff);
        let _ = unsafe { DwmSetWindowAttribute(self.0, DWMWA_BORDER_COLOR, &bgr as *const u32 as _, 4) };
    }

    /// Testo del titolo della finestra (barra delle applicazioni, Alt+Tab), che l'app disegna
    /// anche nella sua barra del titolo.
    pub fn title(self) -> String {
        let mut buf = [0u16; 512];
        let n = unsafe { GetWindowTextW(self.0, &mut buf) }.max(0) as usize;
        String::from_utf16_lossy(&buf[..n.min(buf.len())])
    }

    /// Zone della barra del titolo disegnata dall'app (DIP dell'area client), da pubblicare
    /// dopo ogni layout o disegno: la finestra le usa per dire al sistema dove si trascina, dove
    /// c'è il menu di sistema e dove sono i controlli. Senza effetto sulle finestre secondarie,
    /// che hanno la cornice del sistema.
    pub fn set_title_zones(self, zones: crate::entity::titlebar::TitleZones) {
        super::frame::set_zones(self.0, zones);
    }

    /// Stato dei controlli della finestra disegnati dall'app: mouse sopra, premuto, finestra
    /// ingrandita, attiva. La finestra chiede un ridisegno quando cambia.
    pub fn caption_state(self) -> crate::entity::titlebar::CaptionState {
        super::frame::state(self.0)
    }

    /// True se la finestra è quella in primo piano.
    pub fn is_foreground(self) -> bool {
        unsafe { GetForegroundWindow() == self.0 }
    }

    /// Porta la finestra in primo piano (la ripristina se ridotta a icona). Il processo che ha
    /// inviato il comando ha chiamato `AllowSetForegroundWindow`; se Windows rifiuta, la taskbar lampeggia.
    pub fn bring_to_front(self) {
        unsafe {
            if IsIconic(self.0).as_bool() {
                let _ = ShowWindow(self.0, SW_RESTORE);
            }
            if !SetForegroundWindow(self.0).as_bool() {
                self.flash_if_background();
            }
        }
    }

    pub fn is_minimized(self) -> bool {
        unsafe { IsIconic(self.0) }.as_bool()
    }

    /// Vero se nella coda del thread ci sono tasti o eventi del mouse non ancora letti. I
    /// risvegli dei thread di lavoro sono messaggi accodati e passano davanti all'input: chi
    /// smaltisce molto lavoro a pezzi lo chiede per cedere il passo (src/control/app/panes.rs).
    pub fn input_pending(self) -> bool {
        // SAFETY: lettura dello stato della coda dei messaggi del thread, senza puntatori.
        unsafe { GetQueueStatus(QS_INPUT) >> 16 != 0 }
    }

    /// Riprende la tastiera da una finestra figlia (pannello browser).
    pub fn take_focus(self) {
        unsafe {
            if GetFocus() != self.0 {
                let _ = SetFocus(Some(self.0));
            }
        }
    }

    /// Lampeggia l'icona nella taskbar finché l'utente non torna sulla finestra.
    pub fn flash_if_background(self) {
        if self.is_foreground() {
            return;
        }
        let info = FLASHWINFO { cbSize: size_of::<FLASHWINFO>() as u32, hwnd: self.0, dwFlags: FLASHW_ALL | FLASHW_TIMERNOFG, uCount: 0, dwTimeout: 0 };
        let _ = unsafe { FlashWindowEx(&info) };
    }

    /// Scarta i caratteri già in coda generati dal tasto appena gestito (es. 0x02 di Ctrl+B),
    /// così non arrivano anche alla shell.
    pub fn discard_pending_chars(self) {
        let mut msg = MSG::default();
        unsafe {
            while PeekMessageW(&mut msg, Some(self.0), WM_CHAR, WM_CHAR, PM_REMOVE).as_bool() {}
            while PeekMessageW(&mut msg, Some(self.0), WM_SYSCHAR, WM_SYSCHAR, PM_REMOVE).as_bool() {}
        }
    }

    /// Posiziona la finestra dei candidati IME (pixel dell'area client).
    pub fn set_ime_candidate_pos(self, x: i32, y: i32) {
        unsafe {
            let himc = ImmGetContext(self.0);
            if himc.is_invalid() {
                return;
            }
            let cand = CANDIDATEFORM { dwIndex: 0, dwStyle: CFS_CANDIDATEPOS, ptCurrentPos: POINT { x, y }, ..Default::default() };
            let _ = ImmSetCandidateWindow(himc, &cand);
            let _ = ImmReleaseContext(self.0, himc);
        }
    }

    /// Caret di sistema invisibile (l'IME apre lì la composizione). `None` lo distrugge.
    /// Restituisce true se il caret esiste dopo la chiamata.
    pub fn set_caret(self, at: Option<(i32, i32, i32)>, exists: bool) -> bool {
        unsafe {
            match at {
                Some((x, y, h)) => {
                    let ok = exists || CreateCaret(self.0, None, 2, h).is_ok();
                    let _ = SetCaretPos(x, y);
                    // Il cursore visibile lo disegna l'app: il caret di sistema serve solo come
                    // punto per la finestra dell'IME e resta sempre nascosto.
                    let _ = HideCaret(Some(self.0));
                    ok
                }
                None => {
                    if exists {
                        let _ = DestroyCaret();
                    }
                    false
                }
            }
        }
    }

    /// Messaggio modale nei colori del tema, con il titolo dell'app (niente MessageBox di
    /// Windows): i pulsanti dipendono da `kind` (OK, Sì/No, Sì/No/Annulla).
    pub fn message(self, text: &str, kind: MessageKind, colors: PromptColors) -> Answer {
        super::confirm::message(self.0, "Spritzer", crate::entity::i18n::tr_str(text), kind, colors)
    }

    /// Messaggio di errore con un secondo pulsante d'azione (`action`): `true` se scelto.
    pub fn message_action(self, text: &str, action: &str, colors: PromptColors) -> bool {
        super::confirm::message_action(self.0, "Spritzer", crate::entity::i18n::tr_str(text), crate::entity::i18n::tr_str(action), colors)
    }

    /// Domanda modale nei colori del tema con i pulsanti `labels` (da 1 a 3, tradotti; il primo
    /// è il predefinito). Indice del pulsante scelto, `None` se annullata (Esc o chiusura).
    pub fn choose(self, text: &str, labels: &[&str], colors: PromptColors) -> Option<usize> {
        let labels = labels.iter().map(|l| crate::entity::i18n::tr_str(l).to_string()).collect();
        super::confirm::choose(self.0, "Spritzer", crate::entity::i18n::tr_str(text), labels, colors)
    }

    /// Campo di testo modale nei colori del tema. `None` se annullato.
    pub fn prompt(self, title: &str, label: &str, initial: &str, colors: PromptColors) -> Option<String> {
        super::prompt::prompt(self.0, crate::entity::i18n::tr_str(title), crate::entity::i18n::tr_str(label), initial, colors, false)
    }

    /// Come [`Window::prompt`], con il campo mascherato (password). Il testo resta solo in memoria.
    pub fn prompt_secret(self, title: &str, label: &str, colors: PromptColors) -> Option<String> {
        super::prompt::prompt(self.0, crate::entity::i18n::tr_str(title), crate::entity::i18n::tr_str(label), "", colors, true)
    }

    /// Conferma modale nei colori del tema, con i pulsanti disegnati dall'app
    /// (Annulla e `confirm_label`). `true` se l'utente conferma.
    pub fn confirm(self, title: &str, text: &str, confirm_label: &str, colors: PromptColors) -> bool {
        let i18n = crate::entity::i18n::tr_str;
        super::confirm::confirm(self.0, i18n(title), i18n(text), i18n(confirm_label), colors)
    }

    /// Selettore di cartelle del sistema. `None` se annullato.
    pub fn pick_folder(self, title: &str, start: &str) -> Option<String> {
        pick_folder(self.0, title, start)
    }

    /// Selettore di un file esistente del sistema, aperto nella cartella `start` (o in quella
    /// del file `start`). `None` se annullato.
    pub fn pick_file(self, title: &str, start: &str) -> Option<String> {
        pick_file(self.0, crate::entity::i18n::tr_str(title), start)
    }

    /// Finestra «Salva con nome» del sistema, nella cartella `start` con il nome proposto `name`
    /// (l'estensione di `name` è quella predefinita). `None` se annullata.
    pub fn save_file(self, title: &str, start: &str, name: &str) -> Option<String> {
        save_file(self.0, crate::entity::i18n::tr_str(title), start, name)
    }

    /// Termina il ciclo dei messaggi.
    pub fn quit(self) {
        unsafe { PostQuitMessage(0) };
    }

    /// Finestra di primo livello in più (documento staccato), con area client `w`×`h` pixel e
    /// l'angolo in (`x`, `y`) dello schermo. Non ha proprietario: va dietro o accanto alla
    /// principale e su un altro monitor, con la sua icona nella barra delle applicazioni. I suoi
    /// eventi arrivano allo stesso gestore ([`event_window`] dice da quale finestra vengono);
    /// la chiusura (X, Alt+F4) arriva come `Event::Close` e non chiude l'app. Va chiamata dal
    /// gestore, sul thread della finestra principale.
    pub fn create_secondary(title: &str, x: i32, y: i32, w: i32, h: i32) -> Result<Window, String> {
        let err = |e: windows::core::Error| e.message();
        let handler = HANDLER.with(|c| c.get());
        if handler == 0 {
            return Err("nessun gestore".into());
        }
        unsafe {
            let instance = GetModuleHandleW(None).map_err(err)?;
            let style = WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN;
            let mut rc = RECT { left: 0, top: 0, right: w.max(200), bottom: h.max(150) };
            let _ = AdjustWindowRectEx(&mut rc, style, false, WINDOW_EX_STYLE::default());
            let hwnd = CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                DOC_CLASS_NAME,
                &HSTRING::from(title),
                style,
                x,
                y,
                rc.right - rc.left,
                rc.bottom - rc.top,
                None,
                None,
                Some(instance.into()),
                None,
            )
            .map_err(err)?;
            // Prima si mostra, poi si collega il gestore: i messaggi sincroni di `ShowWindow`
            // (attivazione, focus, dimensione) non rientrano nel gestore che sta creando la finestra.
            let _ = ShowWindow(hwnd, SW_SHOW);
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, handler);
            Ok(Window(hwnd))
        }
    }

    /// Chiude una finestra secondaria: da qui non manda più eventi; viene distrutta appena il
    /// gestore ha finito (messaggio differito).
    pub fn destroy(self) {
        unsafe {
            SetWindowLongPtrW(self.0, GWLP_USERDATA, 0);
            let _ = PostMessageW(Some(self.0), WM_DESTROY_SELF, WPARAM(0), LPARAM(0));
        }
    }

    /// Angolo in alto a sinistra della finestra (bordi compresi), in pixel dello schermo.
    pub fn screen_pos(self) -> (i32, i32) {
        let mut rc = RECT::default();
        let _ = unsafe { GetWindowRect(self.0, &mut rc) };
        (rc.left, rc.top)
    }

    /// Punto dello schermo (pixel) in coordinate dell'area client di questa finestra, in DIP.
    pub fn screen_to_client_dip(self, x: i32, y: i32) -> (f32, f32) {
        let mut pt = POINT { x, y };
        let _ = unsafe { ScreenToClient(self.0, &mut pt) };
        let k = 96.0 / self.dpi().max(1.0);
        (pt.x as f32 * k, pt.y as f32 * k)
    }

    /// Punto dell'area client in DIP in pixel dello schermo.
    pub fn client_dip_to_screen(self, x: f32, y: f32) -> (i32, i32) {
        let k = self.dpi() / 96.0;
        self.client_to_screen((x * k).round() as i32, (y * k).round() as i32)
    }

    /// Punto dell'area client in pixel dello schermo.
    pub fn client_to_screen(self, x: i32, y: i32) -> (i32, i32) {
        let mut pt = POINT { x, y };
        let _ = unsafe { ClientToScreen(self.0, &mut pt) };
        (pt.x, pt.y)
    }

    /// Sposta la finestra (senza cambiarne la dimensione né attivarla) in modo che l'angolo in
    /// alto a sinistra dell'area client stia nel punto (`x`, `y`) dello schermo, in pixel.
    pub fn move_client_to(self, x: i32, y: i32) {
        let (cx, cy) = self.client_dip_to_screen(0.0, 0.0);
        let (wx, wy) = self.screen_pos();
        let flags = SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE;
        let _ = unsafe { SetWindowPos(self.0, None, x - (cx - wx), y - (cy - wy), 0, 0, flags) };
    }

    /// Fa seguire il mouse alla finestra come se l'utente ne avesse preso la barra del titolo
    /// (ciclo modale dello spostamento del sistema), finché il tasto sinistro resta premuto. Si
    /// chiama col tasto premuto (un trascinamento in corso): la cattura del mouse passa alla
    /// finestra, che riceve `Event::MoveStart`, `Event::Moving` e `Event::MoveEnd`. Il ciclo
    /// parte appena il gestore ha finito (messaggio differito); se nel frattempo il tasto è stato
    /// rilasciato non parte.
    pub fn begin_move_drag(self) {
        let _ = unsafe { PostMessageW(Some(self.0), WM_BEGIN_MOVE, WPARAM(0), LPARAM(0)) };
    }

    /// Opacità della finestra (0..1): sotto 1 diventa semitrasparente (finestra a strati).
    pub fn set_opacity(self, a: f32) {
        unsafe {
            let ex = GetWindowLongPtrW(self.0, GWL_EXSTYLE);
            let layered = WS_EX_LAYERED.0 as isize;
            if a >= 1.0 {
                if ex & layered != 0 {
                    SetWindowLongPtrW(self.0, GWL_EXSTYLE, ex & !layered);
                    let _ = InvalidateRect(Some(self.0), None, false);
                }
                return;
            }
            if ex & layered == 0 {
                SetWindowLongPtrW(self.0, GWL_EXSTYLE, ex | layered);
            }
            let _ = SetLayeredWindowAttributes(self.0, COLORREF(0), (a.clamp(0.1, 1.0) * 255.0) as u8, LWA_ALPHA);
        }
    }
}

/// Posizione del mouse in pixel dello schermo.
pub fn cursor_screen_pos() -> (i32, i32) {
    let mut pt = POINT::default();
    let _ = unsafe { GetCursorPos(&mut pt) };
    (pt.x, pt.y)
}

/// Mostra il cursore indicato (risposta a `Event::QueryCursor`).
fn set_cursor(kind: CursorKind) {
    let id = match kind {
        CursorKind::Arrow => IDC_ARROW,
        CursorKind::IBeam => IDC_IBEAM,
        CursorKind::Hand => IDC_HAND,
        CursorKind::SizeWE => IDC_SIZEWE,
        CursorKind::SizeNS => IDC_SIZENS,
        CursorKind::Move => IDC_SIZEALL,
    };
    unsafe {
        if let Ok(c) = LoadCursorW(None, id) {
            SetCursor(Some(c));
        }
    }
}

/// Modificatori premuti adesso.
pub fn mods() -> Mods {
    let down = |vk: windows::Win32::UI::Input::KeyboardAndMouse::VIRTUAL_KEY| unsafe { GetKeyState(vk.0 as i32) } < 0;
    Mods { ctrl: down(VK_CONTROL), alt: down(VK_MENU), shift: down(VK_SHIFT), meta: down(VK_LWIN) || down(VK_RWIN) }
}

/// Crea la finestra, costruisce il gestore con `init` e gira il ciclo dei messaggi fino alla
/// chiusura. `init` riceve la finestra ancora nascosta.
pub fn run<H: Handler>(title: &str, init: impl FnOnce(Window) -> Result<H, String>) -> Result<(), String> {
    let err = |e: windows::core::Error| e.message();
    unsafe {
        // Prima di creare qualunque finestra.
        let _ = windows::Win32::UI::Shell::SetCurrentProcessExplicitAppUserModelID(APP_USER_MODEL_ID);
        let instance = GetModuleHandleW(None).map_err(err)?;
        let icon = LoadIconW(Some(instance.into()), PCWSTR(1 as _)).unwrap_or_default();
        let wc = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW | CS_DBLCLKS,
            lpfnWndProc: Some(wndproc::<H>),
            hInstance: instance.into(),
            hIcon: icon,
            hIconSm: icon,
            hCursor: LoadCursorW(None, IDC_ARROW).map_err(err)?,
            lpszClassName: CLASS_NAME,
            ..Default::default()
        };
        RegisterClassExW(&wc);
        // Finestre secondarie: stessa procedura, nome di classe diverso.
        RegisterClassExW(&WNDCLASSEXW { lpszClassName: DOC_CLASS_NAME, ..wc });
        let hwnd = CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            CLASS_NAME,
            &HSTRING::from(title),
            // WS_CLIPCHILDREN: il pannello del browser (finestra figlia) non va coperto dal disegno.
            WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            1200,
            760,
            None,
            None,
            Some(instance.into()),
            None,
        )
        .map_err(err)?;
        // Barra del titolo disegnata dall'app (src/boundary/platform/win32/frame.rs): prima di
        // `init`, così l'app parte con l'area client definitiva.
        super::frame::install(hwnd);
        super::clipboard::set_owner(hwnd);
        // File trascinati da Esplora file: WM_DROPFILES.
        windows::Win32::UI::Shell::DragAcceptFiles(hwnd, true);
        let handler = Box::into_raw(Box::new(init(Window(hwnd))?));
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, handler as isize);
        HANDLER.with(|c| c.set(handler as isize));
        // `SPRITZER_SHOW_INACTIVE`: la finestra compare senza prendere il fuoco (banchi di prova e
        // screenshot che non devono rubare la tastiera a chi sta scrivendo altrove).
        let show = if std::env::var_os("SPRITZER_SHOW_INACTIVE").is_some() { SW_SHOWNOACTIVATE } else { SW_SHOW };
        let _ = ShowWindow(hwnd, show);
        super::stall::start(hwnd, message_name);

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
        HANDLER.with(|c| c.set(0));
        let mut handler = Box::from_raw(handler);
        handler.shutdown();
    }
    Ok(())
}

extern "system" fn wndproc<H: Handler>(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if msg == WM_DESTROY_SELF {
        let _ = unsafe { DestroyWindow(hwnd) };
        return LRESULT(0);
    }
    if msg == WM_BEGIN_MOVE {
        // SAFETY: chiamate sul thread della finestra; il ciclo modale di `DefWindowProcW` manda
        // i messaggi (WM_ENTERSIZEMOVE, WM_MOVING, ...) a questa stessa procedura, fuori dal
        // gestore. `lp` è la posizione del mouse sullo schermo, come per un click sulla barra.
        unsafe {
            // GetAsyncKeyState legge i tasti fisici: con i tasti invertiti il principale è il destro.
            let primary = if GetSystemMetrics(SM_SWAPBUTTON) != 0 { VK_RBUTTON } else { VK_LBUTTON };
            if GetAsyncKeyState(primary.0 as i32) < 0 {
                let _ = ReleaseCapture();
                let (x, y) = cursor_screen_pos();
                let lp = LPARAM(((y as u16 as isize) << 16) | x as u16 as isize);
                DefWindowProcW(hwnd, WM_SYSCOMMAND, WPARAM((SC_MOVE | HTCAPTION) as usize), lp);
            }
        }
        return LRESULT(0);
    }
    // Cornice personalizzata della finestra principale (anche prima che il gestore sia collegato).
    if let Some(r) = super::frame::handle(hwnd, msg, wp, lp) {
        return r;
    }
    // La finestra del messaggio resta nota al gestore per tutta la gestione (anche annidata).
    let prev = CURRENT.with(|c| c.replace(hwnd.0 as isize));
    // La sentinella (stall.rs) sa quale messaggio è in gestione se la finestra smette di rispondere.
    let doing = super::stall::enter(msg, wp.0);
    let r = dispatch::<H>(hwnd, msg, wp, lp);
    super::stall::leave(doing);
    CURRENT.with(|c| c.set(prev));
    r
}

/// Nome leggibile di un messaggio per il registro della sentinella.
fn message_name(msg: u32, wp: usize) -> String {
    match msg {
        WM_WAKE => match wake_from(wp) {
            Some(w) => format!("risveglio {w:?}"),
            None => format!("risveglio {wp}"),
        },
        WM_TIMER => format!("timer {wp:#x}"),
        WM_PAINT => "disegno".into(),
        WM_KEYDOWN | WM_SYSKEYDOWN => format!("tasto {wp:#x}"),
        WM_CHAR | WM_SYSCHAR => "carattere".into(),
        WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN | WM_LBUTTONDBLCLK => "clic".into(),
        WM_LBUTTONUP | WM_RBUTTONUP | WM_MBUTTONUP => "rilascio del mouse".into(),
        WM_MOUSEMOVE => "movimento del mouse".into(),
        WM_MOUSEWHEEL | WM_MOUSEHWHEEL => "rotella".into(),
        WM_SIZE => "ridimensionamento".into(),
        WM_SETFOCUS | WM_KILLFOCUS | WM_ACTIVATE => "cambio di fuoco".into(),
        WM_DROPFILES => "file trascinati".into(),
        WM_CLOSE => "chiusura".into(),
        _ => format!("messaggio {msg:#06x}"),
    }
}

fn dispatch<H: Handler>(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *mut H;
    if ptr.is_null() {
        return unsafe { DefWindowProcW(hwnd, msg, wp, lp) };
    }
    // SAFETY: il puntatore è il gestore creato in `run`, vivo finché il ciclo gira.
    let handler = unsafe { &mut *ptr };
    let default = || unsafe { DefWindowProcW(hwnd, msg, wp, lp) };
    // Messaggi gestiti del tutto qui.
    match msg {
        WM_ERASEBKGND => return LRESULT(1),
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            unsafe { BeginPaint(hwnd, &mut ps) };
            handler.handle(Event::Paint);
            let _ = unsafe { EndPaint(hwnd, &ps) };
            return LRESULT(0);
        }
        WM_DPICHANGED => {
            // SAFETY: per WM_DPICHANGED `lp` punta al rettangolo suggerito.
            let rc = unsafe { &*(lp.0 as *const RECT) };
            let _ = unsafe { SetWindowPos(hwnd, None, rc.left, rc.top, rc.right - rc.left, rc.bottom - rc.top, SWP_NOZORDER | SWP_NOACTIVATE) };
            handler.handle(Event::DpiChanged((wp.0 & 0xffff) as f32));
            return LRESULT(0);
        }
        WM_SETCURSOR if (lp.0 & 0xffff) as u32 == HTCLIENT => {
            let (x, y) = Window(hwnd).cursor_pos();
            return match handler.handle(Event::QueryCursor { x, y }) {
                Reply::Cursor(kind) => {
                    set_cursor(kind);
                    LRESULT(1)
                }
                _ => default(),
            };
        }
        _ => {}
    }
    let Some(ev) = translate(hwnd, msg, wp, lp) else { return default() };
    // Risposta "gestito": 1 per i messaggi che lo richiedono, altrimenti 0.
    let handled = if matches!(msg, WM_COPYDATA | WM_IME_STARTCOMPOSITION | WM_IME_COMPOSITION | WM_IME_ENDCOMPOSITION | WM_IME_CHAR) {
        LRESULT(1)
    } else {
        LRESULT(0)
    };
    match handler.handle(ev) {
        Reply::Default => default(),
        _ => handled,
    }
}

/// Coordinate client (con segno) di un messaggio del mouse.
fn point(lp: LPARAM) -> (i32, i32) {
    ((lp.0 & 0xffff) as i16 as i32, ((lp.0 >> 16) & 0xffff) as i16 as i32)
}

fn translate(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> Option<Event> {
    let down = |button, double| {
        let (x, y) = point(lp);
        Event::MouseDown { button, x, y, double, mods: mods() }
    };
    let up = |button| {
        let (x, y) = point(lp);
        Event::MouseUp { button, x, y, mods: mods() }
    };
    Some(match msg {
        WM_WAKE => Event::Wake(wake_from(wp.0)?),
        WM_TIMER => Event::Timer(wp.0),
        // SAFETY: `lp` è l'LPARAM di questo WM_COPYDATA, valido durante la gestione.
        WM_COPYDATA => {
            if let Some(data) = unsafe { super::os::read_launch(lp) } {
                Event::Launch(String::from_utf8_lossy(data).into_owned())
            } else {
                let (pane, sig) = crate::boundary::cli::hook::decode(unsafe { super::os::read_copydata(lp) }?)?;
                Event::Hook { pane, sig }
            }
        }
        WM_SIZE => Event::Resize { w: (lp.0 & 0xffff) as u32, h: ((lp.0 >> 16) & 0xffff) as u32 },
        WM_SETFOCUS => Event::Focus(true),
        WM_KILLFOCUS => Event::Focus(false),
        WM_IME_STARTCOMPOSITION => Event::ImeStart,
        WM_IME_COMPOSITION => Event::ImeComposition(read_ime(hwnd, IME_COMPOSITION_STRING(wp.0 as u32))?),
        WM_IME_ENDCOMPOSITION => Event::ImeEnd,
        WM_IME_CHAR => Event::ImeChar(wp.0 as u16),
        WM_KEYDOWN | WM_SYSKEYDOWN => Event::KeyDown { key: wp.0 as u16, mods: mods() },
        WM_KEYUP | WM_SYSKEYUP => Event::KeyUp { key: wp.0 as u16, mods: mods() },
        WM_CHAR | WM_SYSCHAR => Event::Char { unit: wp.0 as u16, sys: msg == WM_SYSCHAR },
        WM_LBUTTONDOWN => down(MouseButton::Left, false),
        WM_LBUTTONDBLCLK => down(MouseButton::Left, true),
        WM_RBUTTONDOWN => down(MouseButton::Right, false),
        WM_MBUTTONDOWN => down(MouseButton::Middle, false),
        WM_LBUTTONUP => up(MouseButton::Left),
        WM_RBUTTONUP => up(MouseButton::Right),
        WM_MBUTTONUP => up(MouseButton::Middle),
        WM_MOUSEMOVE => {
            let (x, y) = point(lp);
            Event::MouseMove { x, y, mods: mods() }
        }
        WM_MOUSEWHEEL => {
            // WM_MOUSEWHEEL porta coordinate schermo.
            let (x, y) = point(lp);
            let mut pt = POINT { x, y };
            let _ = unsafe { ScreenToClient(hwnd, &mut pt) };
            Event::Wheel { delta: ((wp.0 >> 16) & 0xffff) as i16 as i32, x: pt.x, y: pt.y, mods: mods() }
        }
        WM_MOUSEHWHEEL => {
            let (x, y) = point(lp);
            let mut pt = POINT { x, y };
            let _ = unsafe { ScreenToClient(hwnd, &mut pt) };
            let raw = ((wp.0 >> 16) & 0xffff) as i16 as i32;
            Event::HWheel { delta: crate::control::input::hwheel_delta(raw), x: pt.x, y: pt.y, mods: mods() }
        }
        WM_MOUSELEAVE => Event::MouseLeave,
        WM_CAPTURECHANGED => Event::CaptureLost,
        WM_SETTINGCHANGE => Event::SettingsChanged,
        WM_CLOSE => Event::Close,
        // Ciclo modale dello spostamento/ridimensionamento (barra del titolo o `begin_move_drag`):
        // il mouse si legge dallo schermo, Esc annulla (la finestra torna dov'era).
        WM_ENTERSIZEMOVE => Event::MoveStart,
        WM_MOVING => {
            let (x, y) = cursor_screen_pos();
            Event::Moving { x, y }
        }
        WM_EXITSIZEMOVE => Event::MoveEnd { canceled: unsafe { GetAsyncKeyState(VK_ESCAPE.0 as i32) } < 0 },
        WM_DROPFILES => read_drop(wp)?,
        _ => return None,
    })
}

/// File trascinati sulla finestra (`WM_DROPFILES`): percorsi e punto di rilascio (client).
fn read_drop(wp: WPARAM) -> Option<Event> {
    use windows::Win32::UI::Shell::{DragFinish, DragQueryFileW, DragQueryPoint, HDROP};
    let hdrop = HDROP(wp.0 as _);
    // SAFETY: `wp` è l'HDROP di questo WM_DROPFILES, liberato con DragFinish qui sotto.
    unsafe {
        let mut pt = POINT::default();
        let _ = DragQueryPoint(hdrop, &mut pt);
        let n = DragQueryFileW(hdrop, u32::MAX, None);
        let mut paths = Vec::with_capacity(n as usize);
        for i in 0..n {
            let len = DragQueryFileW(hdrop, i, None) as usize;
            let mut buf = vec![0u16; len + 1];
            let got = DragQueryFileW(hdrop, i, Some(&mut buf)) as usize;
            paths.push(std::path::PathBuf::from(<std::ffi::OsString as std::os::windows::ffi::OsStringExt>::from_wide(&buf[..got.min(len)])));
        }
        DragFinish(hdrop);
        (!paths.is_empty()).then_some(Event::DropFiles { x: pt.x, y: pt.y, paths })
    }
}

/// Oggetto dati della shell per `paths` (contiene `CF_HDROP`), come quello di Esplora file.
fn file_data(paths: &[std::path::PathBuf]) -> windows::core::Result<windows::Win32::System::Com::IDataObject> {
    use windows::Win32::UI::Shell::{Common::ITEMIDLIST, ILFree, SHCreateDataObject, SHParseDisplayName};
    let mut ids: Vec<*const ITEMIDLIST> = Vec::with_capacity(paths.len());
    let mut res = Ok(());
    for p in paths {
        // La shell vuole «\» e niente prefisso `\\?\`.
        let s = p.to_string_lossy().replace('/', "\\");
        let s = HSTRING::from(s.strip_prefix(r"\\?\").unwrap_or(&s));
        let mut id: *mut ITEMIDLIST = std::ptr::null_mut();
        // SAFETY: `s` vive per tutta la chiamata; `id` è liberato con `ILFree` qui sotto.
        res = unsafe { SHParseDisplayName(&s, None, &mut id, 0, None) };
        if res.is_err() {
            break;
        }
        ids.push(id);
    }
    // SAFETY: gli identificativi sono assoluti (cartella base = desktop) e validi fino a `ILFree`.
    unsafe {
        let out = res.and_then(|()| SHCreateDataObject(None, Some(&ids), None));
        ids.iter().for_each(|id| ILFree(Some(*id)));
        out
    }
}

// ---------- IME ----------

fn has(flags: IME_COMPOSITION_STRING, kind: IME_COMPOSITION_STRING) -> bool {
    (flags & kind).0 != 0
}

/// Legge dal contesto IME il risultato (se c'è), il testo in composizione, i suoi attributi e
/// il caret. `None` se la finestra non ha un contesto IME.
fn read_ime(hwnd: HWND, flags: IME_COMPOSITION_STRING) -> Option<ImeUpdate> {
    unsafe {
        let himc = ImmGetContext(hwnd);
        if himc.is_invalid() {
            return None;
        }
        let result = if has(flags, GCS_RESULTSTR) { read_utf16(himc, GCS_RESULTSTR) } else { None };
        let text = read_utf16(himc, GCS_COMPSTR).unwrap_or_default();
        let attrs = read_attrs(himc, &text);
        let caret = read_cursor(himc, &text);
        let _ = ImmReleaseContext(hwnd, himc);
        Some(ImeUpdate { result, text, attrs, caret })
    }
}

/// Testo UTF-16 letto dal contesto IME (`GCS_COMPSTR` o `GCS_RESULTSTR`).
unsafe fn read_utf16(himc: HIMC, kind: IME_COMPOSITION_STRING) -> Option<String> {
    let len = unsafe { ImmGetCompositionStringW(himc, kind, None, 0) };
    if len <= 0 {
        return None;
    }
    let mut buf = vec![0u16; len as usize / 2 + 1];
    let got = unsafe { ImmGetCompositionStringW(himc, kind, Some(buf.as_mut_ptr().cast()), len as u32) };
    if got <= 0 {
        return None;
    }
    Some(String::from_utf16_lossy(&buf[..got as usize / 2]))
}

/// Attributi `GCS_COMPATTR` (uno per unità UTF-16) allineati ai caratteri del testo.
unsafe fn read_attrs(himc: HIMC, text: &str) -> Vec<u8> {
    let len = unsafe { ImmGetCompositionStringW(himc, GCS_COMPATTR, None, 0) };
    if len <= 0 {
        return Vec::new();
    }
    let mut buf = vec![0u8; len as usize];
    let got = unsafe { ImmGetCompositionStringW(himc, GCS_COMPATTR, Some(buf.as_mut_ptr().cast()), len as u32) };
    if got <= 0 {
        return Vec::new();
    }
    let buf = &buf[..got as usize];
    let mut out = Vec::with_capacity(text.chars().count());
    let mut unit = 0;
    for c in text.chars() {
        out.push(buf.get(unit).copied().unwrap_or(0));
        unit += c.len_utf16();
    }
    out
}

/// Posizione del caret IME (`GCS_CURSORPOS`, in unità UTF-16) come indice di carattere.
unsafe fn read_cursor(himc: HIMC, text: &str) -> usize {
    let mut pos: u32 = 0;
    let got = unsafe { ImmGetCompositionStringW(himc, GCS_CURSORPOS, Some((&mut pos as *mut u32).cast()), 4) };
    if got <= 0 {
        return text.chars().count();
    }
    let mut unit = 0;
    let mut idx = 0;
    for c in text.chars() {
        if unit >= pos as usize {
            break;
        }
        unit += c.len_utf16();
        idx += 1;
    }
    idx
}

// ---------- selettore di cartelle ----------

/// Inizializza COM (apartment) una volta per thread, per i dialoghi della shell.
fn ensure_com() {
    use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
    thread_local! {
        static READY: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    }
    READY.with(|ready| {
        if !ready.get() {
            let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
            ready.set(true);
        }
    });
}

/// Finestra di selezione cartella di Windows (`IFileOpenDialog` + `FOS_PICKFOLDERS`).
fn pick_folder(hwnd: HWND, title: &str, start: &str) -> Option<String> {
    use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, CoTaskMemFree};
    use windows::Win32::UI::Shell::{
        FOS_FORCEFILESYSTEM, FOS_PICKFOLDERS, FileOpenDialog, IFileOpenDialog, IShellItem, SHCreateItemFromParsingName, SIGDN_FILESYSPATH,
    };
    ensure_com();
    unsafe {
        let dialog: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        let opts = dialog.GetOptions().ok()?;
        dialog.SetOptions(opts | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM).ok()?;
        let _ = dialog.SetTitle(&HSTRING::from(title));
        if !start.is_empty()
            && let Ok(item) = SHCreateItemFromParsingName::<_, _, IShellItem>(&HSTRING::from(start), None)
        {
            let _ = dialog.SetFolder(&item);
        }
        dialog.Show(Some(hwnd)).ok()?;
        let item = dialog.GetResult().ok()?;
        let p = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let path = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as _));
        path
    }
}

/// Finestra di apertura file di Windows (`IFileOpenDialog`), per scegliere un file esistente.
fn pick_file(hwnd: HWND, title: &str, start: &str) -> Option<String> {
    use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, CoTaskMemFree};
    use windows::Win32::UI::Shell::{
        FOS_FILEMUSTEXIST, FOS_FORCEFILESYSTEM, FileOpenDialog, IFileOpenDialog, IShellItem, SHCreateItemFromParsingName, SIGDN_FILESYSPATH,
    };
    ensure_com();
    unsafe {
        let dialog: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        let opts = dialog.GetOptions().ok()?;
        dialog.SetOptions(opts | FOS_FILEMUSTEXIST | FOS_FORCEFILESYSTEM).ok()?;
        let _ = dialog.SetTitle(&HSTRING::from(title));
        let p = std::path::Path::new(start);
        let folder = if p.is_dir() { Some(p) } else { p.parent().filter(|d| d.is_dir()) };
        if let Some(dir) = folder.and_then(|d| d.to_str())
            && let Ok(item) = SHCreateItemFromParsingName::<_, _, IShellItem>(&HSTRING::from(dir), None)
        {
            let _ = dialog.SetFolder(&item);
        }
        dialog.Show(Some(hwnd)).ok()?;
        let item = dialog.GetResult().ok()?;
        let p = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let path = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as _));
        path
    }
}

/// Finestra «Salva con nome» di Windows (`IFileSaveDialog`; chiede da sola se sovrascrivere).
fn save_file(hwnd: HWND, title: &str, start: &str, name: &str) -> Option<String> {
    use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, CoTaskMemFree};
    use windows::Win32::UI::Shell::{FOS_FORCEFILESYSTEM, FileSaveDialog, IFileSaveDialog, IShellItem, SHCreateItemFromParsingName, SIGDN_FILESYSPATH};
    ensure_com();
    unsafe {
        let dialog: IFileSaveDialog = CoCreateInstance(&FileSaveDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        let opts = dialog.GetOptions().ok()?;
        dialog.SetOptions(opts | FOS_FORCEFILESYSTEM).ok()?;
        let _ = dialog.SetTitle(&HSTRING::from(title));
        let _ = dialog.SetFileName(&HSTRING::from(name));
        if let Some((_, ext)) = name.rsplit_once('.') {
            let _ = dialog.SetDefaultExtension(&HSTRING::from(ext));
        }
        if !start.is_empty()
            && let Ok(item) = SHCreateItemFromParsingName::<_, _, IShellItem>(&HSTRING::from(start), None)
        {
            let _ = dialog.SetFolder(&item);
        }
        dialog.Show(Some(hwnd)).ok()?;
        let item = dialog.GetResult().ok()?;
        let p = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let path = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as _));
        path
    }
}
