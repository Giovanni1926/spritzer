//! Freccia da «Invia» di una finestra del prompt staccata al terminale nella finestra principale.
//!
//! Le due finestre possono stare ovunque, anche su schermi diversi: la curva si calcola in
//! coordinate dello schermo e si disegna in una finestra trasparente sopra tutte
//! ([`Overlay`]), che il mouse attraversa. La finestra staccata dice dov'è il pulsante a ogni suo
//! disegno ([`App::aim_from_float`]); il disegno della principale, che conosce i terminali, traccia
//! la freccia ([`App::aim_float_draw`]).

use super::App;
use crate::boundary::platform::gfx::{Area, Overlay};
use crate::boundary::platform::window::Window;
use crate::boundary::ui::aim::{self, Route, Target};
use crate::entity::layout::Rect;
use crate::entity::prompt::aim::bounds;

/// Spazio attorno alla curva per lo spessore del tratto e la punta, in DIP.
const PAD: f32 = 12.0;

#[derive(Default)]
pub(super) struct FloatAim {
    /// Finestra staccata con il mouse su «Invia» e riquadro del pulsante nella sua area client.
    from: Option<(Window, Rect)>,
    overlay: Option<Overlay>,
}

/// Riquadro dell'area client di `win` in DIP dello schermo. Tutte le finestre dell'app si disegnano
/// a `dpi`, quello della principale, anche su uno schermo con un altro ingrandimento.
fn on_screen(win: Window, r: Rect, dpi: f32) -> Rect {
    let k = dpi / 96.0;
    let (x, y) = win.client_to_screen((r.x * k).round() as i32, (r.y * k).round() as i32);
    Rect::new(x as f32 / k, y as f32 / k, r.w, r.h)
}

/// Zona in pixel che copre `r` (DIP dello schermo).
fn area_of(r: Rect, dpi: f32) -> Area {
    let k = dpi / 96.0;
    let (x, y) = ((r.x * k).floor() as i32, (r.y * k).floor() as i32);
    Area { x, y, w: ((r.x + r.w) * k).ceil() as i32 - x, h: ((r.y + r.h) * k).ceil() as i32 - y }
}

impl App {
    /// La finestra staccata `win` si è appena disegnata con il mouse su «Invia» in `from` (`None` =
    /// il mouse non è lì, o lì non c'è la finestra del prompt).
    pub(super) fn aim_from_float(&mut self, win: Window, from: Option<Rect>) {
        let aim = &mut self.dock.aim;
        let new = from.map(|r| (win, r));
        // Le altre finestre staccate non sanno niente della freccia.
        if new == aim.from || (new.is_none() && aim.from.is_some_and(|(w, _)| w != win)) {
            return;
        }
        aim.from = new;
        if new.is_none()
            && let Some(o) = &mut aim.overlay
        {
            // Subito: la finestra principale, se è ridotta a icona, non si ridisegna.
            o.hide();
        }
        self.invalidate();
    }

    /// C'è il mouse su «Invia» in una finestra staccata.
    pub(super) fn aim_float_on(&self) -> bool {
        self.dock.aim.from.is_some()
    }

    /// La finestra staccata `win` sta per chiudersi: prima se ne va la freccia, che è una finestra sua.
    pub(super) fn aim_float_close(&mut self, win: Window) {
        let aim = &mut self.dock.aim;
        aim.from.take_if(|(w, _)| *w == win);
        aim.overlay.take_if(|o| o.owned_by(win));
    }

    /// Traccia la freccia verso i terminali `targets` della finestra principale che si vedono
    /// davvero (non dietro altre finestre). True se c'è almeno una freccia.
    pub(super) fn aim_float_draw(&mut self, targets: &[Target], secs: f32) -> bool {
        let dpi = self.renderer.dpi;
        let main = self.win;
        let Some((win, button)) = self.dock.aim.from else { return false };
        let origin = |w: Window| on_screen(w, Rect::new(0.0, 0.0, 0.0, 0.0), dpi).y;
        let top = origin(win).min(origin(main)) + 4.0;
        let button = on_screen(win, button, dpi);
        let k = dpi / 96.0;
        let in_sight = |r: &Route| {
            let (x, y) = r.arrival();
            main.shows_at((x * k).round() as i32, (y * k).round() as i32)
        };
        let routes: Vec<Route> = targets
            .iter()
            .filter(|_| !main.is_minimized())
            .filter_map(|g| {
                let to = Target { row: on_screen(main, g.row, dpi), ..*g };
                [Route::new(button, to, top), Route::far(button, to, top)].into_iter().find(in_sight)
            })
            .collect();
        let aim = &mut self.dock.aim;
        let Some(zone) = bounds(routes.iter().map(Route::points), PAD) else {
            if let Some(o) = &mut aim.overlay {
                o.hide();
            }
            return false;
        };
        if aim.overlay.as_ref().is_none_or(|o| !o.owned_by(win)) {
            aim.overlay = Overlay::new(win).ok();
        }
        let Some(overlay) = &mut aim.overlay else { return false };
        let area = area_of(zone, dpi);
        let shift = (-(area.x as f32) / k, -(area.y as f32) / k);
        let t = self.theme;
        overlay.show(&self.renderer, area, dpi, |d| aim::arrows(d, t, &routes, shift, secs)).is_ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn area_covers_the_zone_in_pixels() {
        assert_eq!(area_of(Rect::new(10.0, 20.0, 30.0, 40.0), 96.0), Area { x: 10, y: 20, w: 30, h: 40 });
        // A 144 DPI un DIP è un pixel e mezzo: la zona si allarga al pixel intero.
        assert_eq!(area_of(Rect::new(1.0, -1.0, 1.0, 1.0), 144.0), Area { x: 1, y: -2, w: 2, h: 2 });
    }
}
