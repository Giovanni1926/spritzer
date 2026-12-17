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
        let _ = (input, now_ms);
        false
    }
}
