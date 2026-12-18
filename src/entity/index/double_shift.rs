//! Doppio `Shift` (piano §5.A.1): macchina a stati pura sugli istanti degli eventi. Scatta quando
//! `Shift` viene premuto e rilasciato due volte entro [`WINDOW_MS`] senza altri tasti in mezzo;
//! qualunque altro tasto, la ripetizione automatica di `Shift` tenuto premuto, un click o la
//! rotella azzerano.
//!
//! Ondata 1, agente 1d.

/// Finestra fra il primo rilascio e la seconda pressione.
pub const WINDOW_MS: u64 = 300;

/// Ingresso della macchina a stati.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Input {
    ShiftDown,
    ShiftUp,
    /// Qualunque altro tasto, click o rotella.
    Other,
}

#[derive(Clone, Debug, Default)]
pub struct DoubleShift {
    state: u8,
    at_ms: u64,
}

impl DoubleShift {
    /// Evento all'istante `now_ms` (monotono); `true` = doppio Shift riconosciuto (e azzera).
    pub fn feed(&mut self, input: Input, now_ms: u64) -> bool {
        // Stati: 0 = a riposo; 1 = primo Shift giù (`at_ms` = pressione); 2 = primo rilascio
        // (`at_ms` = rilascio); 3 = secondo Shift giù (`at_ms` = pressione).
        let held = now_ms.saturating_sub(self.at_ms);
        match (input, self.state) {
            (Input::ShiftDown, 0) => {
                self.state = 1;
                self.at_ms = now_ms;
            }
            (Input::ShiftDown, 2) => {
                if held <= WINDOW_MS {
                    self.state = 3;
                } else {
                    self.state = 1;
                }
                self.at_ms = now_ms;
            }
            (Input::ShiftUp, 1) => {
                if held < MAX_HOLD_MS {
                    self.state = 2;
                    self.at_ms = now_ms;
                } else {
                    self.state = 0;
                }
            }
            (Input::ShiftUp, 3) => {
                self.state = 0;
                return held < MAX_HOLD_MS;
            }
            // Ripetizione automatica: Shift tenuto premuto, ignora tutto fino al rilascio.
            (Input::ShiftDown, _) => self.state = 4,
            (Input::ShiftUp, _) => self.state = 0,
            (Input::Other, _) => self.state = 0,
        }
        false
    }
}

/// Durata massima di una pressione "breve".
const MAX_HOLD_MS: u64 = 500;

#[cfg(test)]
mod tests {
    use super::*;
    use Input::*;

    fn run(seq: &[(Input, u64)]) -> Vec<bool> {
        let mut d = DoubleShift::default();
        seq.iter().map(|&(i, t)| d.feed(i, t)).collect()
    }

    #[test]
    fn fires_on_second_up() {
        let r = run(&[(ShiftDown, 0), (ShiftUp, 50), (ShiftDown, 150), (ShiftUp, 200)]);
        assert_eq!(r, [false, false, false, true]);
    }

    #[test]
    fn too_slow_does_not_fire() {
        let r = run(&[(ShiftDown, 0), (ShiftUp, 50), (ShiftDown, 400), (ShiftUp, 450)]);
        assert!(!r.contains(&true));
    }

    #[test]
    fn long_hold_does_not_fire() {
        let r = run(&[(ShiftDown, 0), (ShiftUp, 600), (ShiftDown, 700), (ShiftUp, 750)]);
        assert!(!r.contains(&true));
        let r = run(&[(ShiftDown, 0), (ShiftUp, 50), (ShiftDown, 100), (ShiftUp, 700)]);
        assert!(!r.contains(&true));
    }

    #[test]
    fn auto_repeat_and_other_reset() {
        let r = run(&[(ShiftDown, 0), (ShiftDown, 30), (ShiftDown, 60), (ShiftUp, 90), (ShiftDown, 120), (ShiftUp, 150)]);
        assert!(!r.contains(&true));
        let r = run(&[(ShiftDown, 0), (ShiftUp, 50), (Other, 80), (ShiftDown, 100), (ShiftUp, 150)]);
        assert!(!r.contains(&true));
    }

    #[test]
    fn resets_after_firing() {
        let mut d = DoubleShift::default();
        for (i, t) in [(ShiftDown, 0), (ShiftUp, 10), (ShiftDown, 20)] {
            d.feed(i, t);
        }
        assert!(d.feed(ShiftUp, 30));
        assert!(!d.feed(ShiftUp, 40));
        assert!(!d.feed(ShiftDown, 50));
        assert!(!d.feed(ShiftUp, 60));
    }
}
