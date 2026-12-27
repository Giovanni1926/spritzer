//! Orologio e stato delle micro-animazioni (#104, docs/studi/STUDIO-ESTETICA.md sezione 8).
//!
//! Le tracce pure stanno in `entity::anim`; qui l'app tiene quelle attive (sfondi sotto il mouse,
//! aperture di menu, popup e modali, indicatore della tab attiva, colore dello stato degli
//! agenti), fa avanzare il tempo a ogni disegno e accende il timer dei fotogrammi solo mentre
//! almeno una traccia è in corso. Con «Effetti di animazione» di Windows spento tutte le tracce
//! saltano all'ultimo fotogramma e il timer resta spento.

use super::{App, GAP};
use crate::boundary::platform::gfx::{Color, hex};
use crate::boundary::platform::window::Window;
use crate::control::input::Reply;

use super::panes::PaneState;
use crate::entity::chat::spritz;
use crate::entity::anim::{self, ColorTrack, DURATION_MS, HoverSet, ItemKey, OpenFx, OpenSet, Slide, ease_out};
use crate::entity::layout::{PaneId, Rect};
use crate::entity::theme::{Theme, state_color};

/// Colore del tema (`Color` in 0..=1) come `0xRRGGBB` per le tracce di colore.
fn color_u32(c: Color) -> u32 {
    let q = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u32;
    (q(c.r) << 16) | (q(c.g) << 8) | q(c.b)
}
use std::collections::HashMap;
use std::time::Instant;

/// Timer dei fotogrammi delle micro-animazioni: attivo solo mentre una traccia è in corso.
pub(super) const ANIM_TIMER: usize = 0x5F4E;

/// Timer dello spritz mentre un agente ragiona (#245): un passo per fotogramma, solo mentre
/// l'animazione è a vista.
pub(super) const SPRITZ_TIMER: usize = 0x5F50;

/// Superfici la cui comparsa è animata (#104).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Overlay {
    Menu,
    Env,
    WsPicker,
    Launcher,
    Settings,
    UsagePanel,
    BrowserErrors,
    SubAgent,
    IndexQueue,
    Shortcuts,
    ImportPicker,
    Search,
    FileFinder,
    TextFinder,
    SymbolPopup,
    Tooltip,
    Hint,
}

/// Stato delle animazioni dell'app.
pub(super) struct AppAnim {
    /// «Effetti di animazione» di Windows acceso.
    pub(super) enabled: bool,
    hover: HoverSet,
    overlays: OpenSet<Overlay>,
    /// Indicatore della tab attiva della barra del titolo (scorrimento da una tab all'altra).
    indicator: Option<Slide>,
    /// Il prossimo sync dell'indicatore salta subito alla destinazione (ridimensionamento, DPI):
    /// il layout non si anima.
    snap_indicator: bool,
    /// Colore di pallino e barretta per pane (transizione fra stati dell'agente).
    states: HashMap<PaneId, ColorTrack>,
    /// Da quando si vede la freccia di «Invia» (il tratteggio scorre finché resta).
    aim: Option<Instant>,
    /// Il timer dello spritz è acceso.
    spritz: bool,
    /// Ultimo istante a cui è stato fatto avanzare il tempo.
    last: Option<Instant>,
}

impl AppAnim {
    pub(super) fn new() -> Self {
        Self {
            enabled: Window::animations_enabled(),
            hover: HoverSet::default(),
            overlays: OpenSet::default(),
            indicator: None,
            snap_indicator: false,
            states: HashMap::new(),
            aim: None,
            spritz: false,
            last: None,
        }
    }

    /// Durata della traccia: 120 ms (con le animazioni spente si salta all'ultimo fotogramma).
    fn dur(&self) -> f32 {
        DURATION_MS
    }

    /// Fa passare il tempo fino a `now` per tutte le tracce attive.
    pub(super) fn advance(&mut self, now: Instant) {
        let dt = self.last.map_or(0.0, |t| now.saturating_duration_since(t).as_secs_f32() * 1000.0);
        self.last = Some(now);
        if dt <= 0.0 {
            return;
        }
        self.hover.advance(dt);
        self.overlays.advance(dt);
        if let Some(s) = &mut self.indicator {
            s.advance(dt);
        }
        for c in self.states.values_mut() {
            c.advance(dt);
        }
    }

    /// C'è almeno un'animazione in corso? (Se no, il timer resta spento.)
    pub(super) fn running(&self) -> bool {
        self.hover.running()
            || self.overlays.running()
            || self.indicator.as_ref().is_some_and(Slide::running)
            || self.states.values().any(ColorTrack::running)
            || self.aim.is_some()
    }

    /// La freccia di «Invia» si vede (`on`) o no in questo fotogramma.
    pub(super) fn sync_aim(&mut self, on: bool, now: Instant) {
        self.aim = if on { self.aim.or(Some(now)) } else { None };
    }

    /// Secondi da quando si vede la freccia (0 con le animazioni spente: resta ferma).
    pub(super) fn aim_secs(&self, now: Instant) -> f32 {
        self.aim.filter(|_| self.enabled).map_or(0.0, |t| now.saturating_duration_since(t).as_secs_f32())
    }

    /// Riquadri sotto il mouse con la loro alfa attuale, per il disegno del frame.
    pub(super) fn hover_alphas(&self) -> Vec<(ItemKey, f32)> {
        self.hover.iter().collect()
    }

    /// Aggiorna le tracce degli hover con i riquadri visti nell'ultimo frame.
    pub(super) fn sync_hover(&mut self, seen: &[ItemKey]) {
        self.hover.sync_seen(seen, self.enabled, self.dur());
    }

    /// Allinea le superfici aperte (apertura animata, chiusura istantanea).
    pub(super) fn sync_overlays(&mut self, flags: &[(Overlay, bool)]) {
        self.overlays.sync(flags, self.enabled);
    }

    /// Effetto di comparsa della superficie `o` (`opens_up`: menu che si apre in su).
    pub(super) fn overlay_fx(&self, o: Overlay, opens_up: bool) -> OpenFx {
        if !self.enabled {
            return OpenFx::NONE;
        }
        self.overlays.fx_dir(&o, opens_up)
    }

    /// Indicatore della tab attiva della barra del titolo: `target` è il rettangolo della tab
    /// attiva quest'ultimo frame; se la tab attiva è cambiata scorre da dove era.
    pub(super) fn sync_indicator(&mut self, target: Option<Rect>) {
        if !self.enabled || self.snap_indicator {
            self.indicator = target.map(Slide::snap);
            self.snap_indicator = false;
            return;
        }
        match target {
            None => self.indicator = None,
            Some(t) => match &mut self.indicator {
                Some(s) if s.target() == t => {}
                Some(s) => {
                    let from = s.rect();
                    *s = Slide::new(from, t);
                }
                None => self.indicator = Some(Slide::snap(t)),
            },
        }
    }

    /// Rettangolo attuale dell'indicatore della tab attiva (se la barra ne ha una).
    pub(super) fn indicator_rect(&self) -> Option<Rect> {
        self.indicator.map(|s| s.rect())
    }

    /// Il prossimo aggiornamento dell'indicatore salta alla destinazione (layout cambiato:
    /// ridimensionamento, DPI, compressione delle colonne). Niente animazioni sul layout.
    pub(super) fn snap_layout(&mut self) {
        self.snap_indicator = true;
    }

    /// Allinea i colori di pallino e barretta degli agenti con gli stati attuali. Il primo
    /// fotogramma di un pane (o l'avvio) non si anima; un cambio di stato mescola vecchio e nuovo.
    pub(super) fn sync_states(&mut self, t: &Theme, panes: &HashMap<PaneId, PaneState>) {
        self.states.retain(|id, _| panes.contains_key(id));
        for (id, p) in panes {
            let target = state_color(t, p.state.as_deref()).map(color_u32);
            match self.states.get_mut(id) {
                Some(c) => {
                    if self.enabled {
                        c.to(target, true, DURATION_MS);
                    } else {
                        *c = ColorTrack::snap(target);
                    }
                }
                None => {
                    self.states.insert(*id, ColorTrack::snap(target));
                }
            }
        }
    }

    /// Colore dello stato del pane `id` (pallino e barretta), mescolato durante la transizione.
    pub(super) fn state_color(&self, t: &Theme, id: PaneId, state: Option<&str>) -> Option<Color> {
        self.states
            .get(&id)
            .and_then(ColorTrack::color)
            .or_else(|| state_color(t, state).map(color_u32))
            .map(hex)
    }

    /// Salta ogni animazione all'ultimo fotogramma (impostazione spenta a metà, cambio a caldo).
    pub(super) fn finish_all(&mut self) {
        self.hover.finish_all();
        self.overlays.finish_all();
        if let Some(s) = &mut self.indicator {
            s.finish();
        }
        for c in self.states.values_mut() {
            c.finish();
        }
    }

    /// Rilegge l'impostazione di sistema: se si spegne, si salta subito all'ultimo fotogramma.
    pub(super) fn refresh_enabled(&mut self) -> bool {
        let on = Window::animations_enabled();
        if on != self.enabled {
            self.enabled = on;
            if !on {
                self.finish_all();
            }
            true
        } else {
            false
        }
    }
}

impl App {
    /// Superfici aperte in questo momento (per l'animazione di comparsa e la chiusura istantanea).
    pub(super) fn overlay_flags(&self) -> Vec<(Overlay, bool)> {
        let finder = self.ff.popup.is_some();
        let text = self.tf.popup.is_some();
        let symbol = self.sym.popup.is_some();
        vec![
            (Overlay::Menu, self.menu.is_some()),
            (Overlay::Env, self.env.open),
            (Overlay::WsPicker, self.ws_picker.is_some()),
            (Overlay::Launcher, self.launcher.is_some()),
            (Overlay::Settings, self.settings.is_some()),
            (Overlay::UsagePanel, self.usage_panel.is_open()),
            (Overlay::BrowserErrors, self.browser_errors.is_open()),
            (Overlay::SubAgent, self.subs.panel.is_open()),
            (Overlay::IndexQueue, self.idx.queue.open),
            (Overlay::Shortcuts, self.shortcuts.is_some()),
            (Overlay::ImportPicker, self.import_picker.is_some()),
            (Overlay::Search, self.search.is_some()),
            (Overlay::FileFinder, finder),
            (Overlay::TextFinder, text),
            (Overlay::SymbolPopup, symbol),
            (Overlay::Tooltip, self.tip.shown.is_some()),
            (Overlay::Hint, self.hint_open.is_some()),
        ]
    }

    /// Timer dei fotogrammi: parte (16 ms) solo se un'animazione è in corso, altrimenti si ferma.
    pub(super) fn sync_anim_timer(&mut self) {
        self.sync_spritz_timer();
        let want = self.anim.enabled && self.anim.running();
        if want != self.anim_timer_on {
            self.anim_timer_on = want;
            if want {
                self.win.set_timer(ANIM_TIMER, anim::FRAME_MS);
            } else {
                self.win.kill_timer(ANIM_TIMER);
            }
        }
    }

    /// Timer dello spritz: acceso se una conversazione a schermo mostra l'attesa, le animazioni
    /// sono accese e la finestra non è ridotta a icona. I secondi avanzano anche senza, con
    /// l'orologio delle conversazioni.
    fn sync_spritz_timer(&mut self) {
        let shows = |id: &PaneId| self.panes.get(id).and_then(PaneState::chat).is_some_and(|c| c.view.log.tail_visible());
        let want = self.anim.enabled && !self.win.is_minimized() && self.shown().rects(self.pane_area(), GAP).iter().any(|(id, _)| shows(id));
        if want != self.anim.spritz {
            self.anim.spritz = want;
            if want {
                self.win.set_timer(SPRITZ_TIMER, spritz::FRAME_MS);
            } else {
                self.win.kill_timer(SPRITZ_TIMER);
            }
        }
    }

    pub(super) fn spritz_tick(&mut self) {
        self.sync_spritz_timer();
        if self.anim.spritz {
            self.invalidate();
        }
    }

    /// Fotogramma del timer delle animazioni: ridisegna e il ridisegno fa avanzare le tracce.
    pub(super) fn anim_tick(&mut self) {
        self.invalidate();
    }

    /// `WM_SETTINGCHANGE`: rilegge «Effetti di animazione» di Windows; se spento salta subito
    /// all'ultimo fotogramma e spegne il timer.
    pub(super) fn on_settings_changed(&mut self) -> Reply {
        if self.anim.refresh_enabled() {
            self.sync_anim_timer();
            self.invalidate();
        }
        Reply::Handled
    }

    /// Colore dello stato animato di un pane (per viste costruite prima del disegno).
    pub(super) fn pane_state_color(&self, t: &Theme, id: PaneId, state: Option<&str>) -> Option<Color> {
        self.anim.state_color(t, id, state)
    }
}

/// Riquadro dell'indicatore della tab attiva nella barra del titolo: quello della tab con il
/// focus, se visibile.
pub(super) fn title_indicator_target(app: &App) -> Option<Rect> {
    let bar = app.tab_bar();
    let focus = app.tabs[app.active].layout.focus;
    bar.tabs.iter().find(|(id, _, _)| *id == focus).map(|(_, _, r)| crate::entity::style::tab_indicator(*r))
}

/// Comodità: l'ease-out usato anche dai test dell'app (evita import inutili altrove).
#[allow(dead_code)]
pub(super) fn _ease(t: f32) -> f32 {
    ease_out(t)
}
