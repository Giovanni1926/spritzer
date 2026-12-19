//! Lampeggio del cursore di testo disegnato dall'app (editor, aree dei moduli, campi a riga
//! singola). Stato comune: acceso/spento e istante dell'ultimo input. Il tempo è sempre
//! passato da chi chiama (in millisecondi), così la logica si prova senza attese.
//!
//! Il timer lo gestisce `control::app`: gira solo se dall'ultimo passo qualche campo ha
//! disegnato il suo cursore con il focus ([`note_drawn`]), se Windows chiede di lampeggiare e se
//! l'ultimo input è più recente di [`IDLE_STOP_MS`]; altrimenti si ferma e il cursore resta
//! acceso.

use std::cell::RefCell;
use std::sync::OnceLock;
use std::time::Instant;

/// Dopo tanto senza input il cursore resta acceso e il timer si ferma.
pub const IDLE_STOP_MS: u64 = 30_000;

#[derive(Debug, Clone)]
pub struct Blink {
    on: bool,
    /// Istante (ms) dell'ultimo tasto o click.
    last_input: u64,
    /// Durata di una fase in ms; `None` = Windows dice di non lampeggiare.
    period: Option<u32>,
    /// Un cursore con il focus è stato disegnato dall'ultimo passo del timer.
    drawn: bool,
}

impl Blink {
    pub fn new(period: Option<u32>, now: u64) -> Self {
        Blink { on: true, last_input: now, period, drawn: false }
    }

    /// Il cursore va disegnato ora? Sempre sì se non si lampeggia.
    pub fn is_on(&self) -> bool {
        self.period.is_none() || self.on
    }

    pub fn period(&self) -> Option<u32> {
        self.period
    }

    /// Velocità di Windows (può cambiare dalle impostazioni): se cambia il cursore si riaccende.
    pub fn set_period(&mut self, period: Option<u32>) {
        if self.period != period {
            self.period = period;
            self.on = true;
        }
    }

    /// Un tasto o un click: cursore acceso e conteggio da capo.
    pub fn input(&mut self, now: u64) {
        self.on = true;
        self.last_input = now;
    }

    /// Un campo ha disegnato il suo cursore con il focus.
    pub fn note_drawn(&mut self) {
        self.drawn = true;
    }

    fn idle(&self, now: u64) -> bool {
        now.saturating_sub(self.last_input) >= IDLE_STOP_MS
    }

    /// Il timer deve girare? Serve lampeggio, un campo con il focus e input recente.
    pub fn wants_timer(&self, now: u64) -> bool {
        self.period.is_some() && self.drawn && !self.idle(now)
    }

    /// Passo del timer. Restituisce true se il timer deve continuare; se no il cursore resta
    /// acceso (senza campo con il focus, senza input da 30 s o senza lampeggio).
    pub fn tick(&mut self, now: u64) -> bool {
        let keep = self.wants_timer(now);
        self.drawn = false;
        if keep {
            self.on = !self.on;
        } else {
            self.on = true;
        }
        keep
    }
}

thread_local! {
    static BLINK: RefCell<Blink> = RefCell::new(Blink::new(None, 0));
}

fn now_ms() -> u64 {
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_millis() as u64
}

/// Il cursore disegnato è acceso in questo momento? (per i punti di disegno)
pub fn on() -> bool {
    BLINK.with(|b| b.borrow().is_on())
}

/// Chiamata dai campi che disegnano il cursore con il focus: serve a tenere acceso il timer.
pub fn note_drawn() {
    BLINK.with(|b| b.borrow_mut().note_drawn());
}

/// Tasto o click.
pub fn input() {
    BLINK.with(|b| b.borrow_mut().input(now_ms()));
}

pub fn set_period(period: Option<u32>) {
    BLINK.with(|b| b.borrow_mut().set_period(period));
}

pub fn period() -> Option<u32> {
    BLINK.with(|b| b.borrow().period())
}

pub fn wants_timer() -> bool {
    BLINK.with(|b| b.borrow().wants_timer(now_ms()))
}

pub fn tick() -> bool {
    BLINK.with(|b| b.borrow_mut().tick(now_ms()))
}

/// Per i punti di disegno: se `focused` annota che c'è un cursore con il focus e dice se va
/// disegnato in questa fase.
pub fn show(focused: bool) -> bool {
    if focused {
        note_drawn();
        on()
    } else {
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn starts_on_and_alternates_each_tick() {
        let mut b = Blink::new(Some(500), 0);
        b.note_drawn();
        assert!(b.is_on());
        assert!(b.tick(500));
        assert!(!b.is_on());
        b.note_drawn();
        assert!(b.tick(1000));
        assert!(b.is_on());
    }

    #[test]
    fn input_relights_and_restarts() {
        let mut b = Blink::new(Some(500), 0);
        b.note_drawn();
        b.tick(500);
        assert!(!b.is_on());
        b.input(600);
        assert!(b.is_on());
        // Ancora 30 s da 600: non è inattivo a 30_500.
        b.note_drawn();
        assert!(b.wants_timer(30_500));
        assert!(!b.wants_timer(30_600));
    }

    #[test]
    fn stops_after_idle_and_stays_on() {
        let mut b = Blink::new(Some(500), 0);
        b.note_drawn();
        b.tick(500);
        assert!(!b.is_on());
        b.note_drawn();
        assert!(!b.tick(IDLE_STOP_MS));
        assert!(b.is_on());
        // Fermo finché non c'è un nuovo input.
        b.note_drawn();
        assert!(!b.wants_timer(IDLE_STOP_MS + 500));
        b.input(IDLE_STOP_MS + 500);
        b.note_drawn();
        assert!(b.wants_timer(IDLE_STOP_MS + 1000));
    }

    #[test]
    fn no_blink_means_always_on_and_no_timer() {
        let mut b = Blink::new(None, 0);
        b.note_drawn();
        assert!(b.is_on());
        assert!(!b.wants_timer(10));
        assert!(!b.tick(10));
        assert!(b.is_on());
    }

    #[test]
    fn timer_stops_without_a_focused_field() {
        let mut b = Blink::new(Some(500), 0);
        b.note_drawn();
        assert!(b.tick(500));
        // Nessun cursore con il focus disegnato fino al passo dopo: si ferma e resta acceso.
        assert!(!b.tick(1000));
        assert!(b.is_on());
        assert!(!b.wants_timer(1000));
    }

    #[test]
    fn period_change_relights() {
        let mut b = Blink::new(Some(500), 0);
        b.note_drawn();
        b.tick(500);
        assert!(!b.is_on());
        b.set_period(Some(300));
        assert!(b.is_on());
        b.set_period(None);
        assert!(b.is_on());
    }
}
