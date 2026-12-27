//! Da quando una scheda accetta risposte: chi sta scrivendo non deve approvare per sbaglio una
//! richiesta comparsa sotto le sue dita.

use std::time::{Duration, Instant};

/// Tempo in cui una scheda appena comparsa non accetta né tasti né click.
pub const DELAY: Duration = Duration::from_millis(500);

#[derive(Clone, Copy, Debug, Default)]
pub struct Guard {
    /// La scheda si vede da qui.
    shown: Option<Instant>,
    /// Si vede e il campo è vuoto da qui.
    idle: Option<Instant>,
}

impl Guard {
    /// La scheda è un'altra, o non si vede più: si ricomincia quando si rivede.
    pub fn rearm(&mut self) {
        *self = Self::default();
    }

    /// La scheda è a vista; `typing` = nel campo c'è qualcosa.
    pub fn seen(&mut self, typing: bool, now: Instant) {
        self.shown.get_or_insert(now);
        if typing {
            self.idle = None;
        } else {
            self.idle.get_or_insert(now);
        }
    }

    /// Accetta un click, o il testo scritto nel campo.
    pub fn is_open(&self, now: Instant) -> bool {
        long_enough(self.shown, now)
    }

    /// Accetta un tasto da solo.
    pub fn takes_keys(&self, now: Instant) -> bool {
        long_enough(self.idle, now)
    }
}

fn long_enough(since: Option<Instant>, now: Instant) -> bool {
    since.is_some_and(|s| now.saturating_duration_since(s) >= DELAY)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_is_accepted_in_the_first_half_second() {
        let t = Instant::now();
        let ms = |n| t + Duration::from_millis(n);
        let mut g = Guard::default();
        assert!(!g.is_open(ms(9000)) && !g.takes_keys(ms(9000)), "mai vista");
        g.seen(false, t);
        assert!(!g.is_open(ms(499)) && !g.takes_keys(ms(499)));
        g.seen(false, ms(490));
        assert!(g.is_open(ms(500)) && g.takes_keys(ms(500)), "rivederla non fa ricominciare");
        g.rearm();
        assert!(!g.is_open(ms(900)) && !g.takes_keys(ms(900)));
        g.seen(false, ms(1000));
        assert!(!g.takes_keys(ms(1400)) && g.takes_keys(ms(1500)), "scheda successiva");
    }

    #[test]
    fn typing_stops_the_keys_and_emptying_the_field_starts_over() {
        let t = Instant::now();
        let ms = |n| t + Duration::from_millis(n);
        let mut g = Guard::default();
        g.seen(true, t);
        assert!(g.is_open(ms(600)) && !g.takes_keys(ms(600)));
        g.seen(false, ms(5000));
        assert!(!g.takes_keys(ms(5100)), "campo appena svuotato");
        assert!(g.takes_keys(ms(5500)));
        assert!(!g.is_open(t - Duration::from_millis(1)), "orologio indietro");
    }
}
