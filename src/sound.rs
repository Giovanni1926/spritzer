//! Feedback sonoro per gli agenti: suoni rilassanti sintetizzati in memoria (`spritzer:*`),
//! più, per compatibilità, alias di sistema già salvati in config e file .wav dell'utente.

mod synth;

use std::sync::OnceLock;
use windows::Win32::Media::Audio::{
    PlaySoundW, SND_ALIAS, SND_ASYNC, SND_FILENAME, SND_MEMORY, SND_NODEFAULT,
};
use windows::core::PCWSTR;

/// (id salvato in config, etichetta). "none" = nessun suono.
pub const CHOICES: &[(&str, &str)] = &[
    ("none", "Nessuno"),
    ("spritzer:drop", "Goccia d'acqua"),
    ("spritzer:bell", "Campanella morbida"),
    ("spritzer:bowl", "Ciotola tibetana"),
    ("spritzer:bubble", "Bolla"),
    ("spritzer:marimba", "Marimba"),
    ("spritzer:chime", "Due note dolci"),
];

/// Vecchi id di config -> alias di Windows (non più nella lista di scelta, ma ancora riproducibili).
const LEGACY: &[(&str, &str, &str)] = &[
    ("notify", "Notifica", "Notification.Default"),
    ("im", "Messaggio", "Notification.IM"),
    ("reminder", "Promemoria", "Notification.Reminder"),
    ("mail", "Posta", "Notification.Mail"),
    ("exclamation", "Esclamazione", "SystemExclamation"),
    ("asterisk", "Asterisco", "SystemAsterisk"),
    ("ding", "Ding", "SystemDefault"),
    ("hand", "Errore critico", "SystemHand"),
];

/// Etichetta leggibile per un valore di config (id noto, vecchio alias o percorso .wav).
pub fn label(value: &str) -> String {
    if let Some(c) = CHOICES.iter().find(|c| c.0 == value) {
        return c.1.to_string();
    }
    if let Some(c) = LEGACY.iter().find(|c| c.0 == value) {
        return c.1.to_string();
    }
    format!("File: {}", value.rsplit(['\\', '/']).next().unwrap_or(value))
}

/// Posizione nella lista; i valori vecchi o i percorsi .wav stanno fuori lista (None).
pub fn index_of(value: &str) -> Option<usize> {
    CHOICES.iter().position(|c| c.0 == value)
}

/// Buffer WAV di un suono sintetizzato, generato alla prima richiesta e poi tenuto vivo.
fn buffer(id: &str) -> Option<&'static [u8]> {
    static CACHE: [OnceLock<Vec<u8>>; 6] =
        [OnceLock::new(), OnceLock::new(), OnceLock::new(), OnceLock::new(), OnceLock::new(), OnceLock::new()];
    let (slot, make): (usize, fn() -> Vec<u8>) = match id {
        "spritzer:drop" => (0, synth::drop),
        "spritzer:bell" => (1, synth::bell),
        "spritzer:bowl" => (2, synth::bowl),
        "spritzer:bubble" => (3, synth::bubble),
        "spritzer:marimba" => (4, synth::marimba),
        "spritzer:chime" => (5, synth::chime),
        _ => return None,
    };
    Some(CACHE[slot].get_or_init(make).as_slice())
}

pub fn play(value: &str) {
    if value == "none" || value.is_empty() {
        return;
    }
    if let Some(buf) = buffer(value) {
        // SND_MEMORY|SND_ASYNC: il buffer deve restare valido, ed è statico.
        unsafe {
            let _ = PlaySoundW(PCWSTR(buf.as_ptr() as *const u16), None, SND_MEMORY | SND_ASYNC | SND_NODEFAULT);
        }
        return;
    }
    let (target, flags) = match LEGACY.iter().find(|c| c.0 == value) {
        Some((_, _, alias)) => (alias.to_string(), SND_ALIAS),
        None if value.to_ascii_lowercase().ends_with(".wav") => (value.to_string(), SND_FILENAME),
        None => return,
    };
    let wide: Vec<u16> = target.encode_utf16().chain(Some(0)).collect();
    // SND_ASYNC copia il nome prima di tornare: il buffer locale può essere rilasciato.
    unsafe {
        let _ = PlaySoundW(PCWSTR(wide.as_ptr()), None, flags | SND_ASYNC | SND_NODEFAULT);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels() {
        assert_eq!(label("spritzer:drop"), "Goccia d'acqua");
        assert_eq!(label("notify"), "Notifica");
        assert_eq!(label(r"C:\suoni\ping.wav"), "File: ping.wav");
        assert_eq!(index_of("none"), Some(0));
        assert_eq!(index_of("notify"), None);
        assert_eq!(index_of(r"C:\x.wav"), None);
    }

    #[test]
    fn synth_wavs_are_valid() {
        for (id, _) in CHOICES.iter().filter(|c| c.0 != "none") {
            let w = buffer(id).expect(id);
            assert_eq!(&w[0..4], b"RIFF");
            assert_eq!(&w[8..16], b"WAVEfmt ");
            assert_eq!(u16::from_le_bytes([w[20], w[21]]), 1);
            assert_eq!(u16::from_le_bytes([w[22], w[23]]), 1);
            assert_eq!(u32::from_le_bytes(w[24..28].try_into().unwrap()), 44_100);
            assert_eq!(u16::from_le_bytes([w[34], w[35]]), 16);
            assert_eq!(&w[36..40], b"data");
            let data_len = u32::from_le_bytes(w[40..44].try_into().unwrap()) as usize;
            assert_eq!(w.len(), 44 + data_len);
            assert_eq!(u32::from_le_bytes(w[4..8].try_into().unwrap()) as usize, w.len() - 8);
            let samples: Vec<i16> = w[44..].chunks(2).map(|c| i16::from_le_bytes([c[0], c[1]])).collect();
            let secs = samples.len() as f32 / 44_100.0;
            assert!(secs > 0.2 && secs <= 2.5, "{id}: {secs}s");
            assert!(samples.iter().all(|&s| s != i16::MIN));
            assert!(samples.iter().any(|&s| s.abs() > 3000), "{id}: troppo silenzioso");
            assert!(samples[0].abs() < 100, "{id}: inizio");
            assert!(samples[samples.len() - 1].abs() < 100, "{id}: fine");
        }
    }
}
