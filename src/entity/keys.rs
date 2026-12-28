//! Codici dei tasti usati da keymap, menu, launcher ed editor, e codifica per il terminale dei
//! caratteri (`char_input`) e dei tasti che non lo sono (`special_key`).
//!
//! La numerazione è quella dei virtual-key di Windows: è il formato in cui `config.toml`
//! salva gli accordi e in cui la piattaforma consegna `Event::KeyDown`. Un port su un altro
//! sistema traduce i propri codici in questi.

pub const VK_TAB: u16 = 0x09;
pub const VK_RETURN: u16 = 0x0D;
pub const VK_CONTROL: u16 = 0x11;
pub const VK_ESCAPE: u16 = 0x1B;
pub const VK_SPACE: u16 = 0x20;
pub const VK_PRIOR: u16 = 0x21;
pub const VK_NEXT: u16 = 0x22;
pub const VK_END: u16 = 0x23;
pub const VK_HOME: u16 = 0x24;
pub const VK_LEFT: u16 = 0x25;
pub const VK_UP: u16 = 0x26;
pub const VK_RIGHT: u16 = 0x27;
pub const VK_DOWN: u16 = 0x28;
pub const VK_INSERT: u16 = 0x2D;
pub const VK_DELETE: u16 = 0x2E;
pub const VK_F1: u16 = 0x70;
pub const VK_F12: u16 = 0x7B;
pub const VK_OEM_COMMA: u16 = 0xBC;

/// Byte VT di un carattere digitato, Esc e Ctrl+lettera compresi (`0x1B`, `0x13`); con `alt` lo
/// precede `ESC`.
///
/// Mai sequenze win32-input-mode (`CSI Vk;Sc;Uc;Kd;Cs;Rc _`), nemmeno per un tasto solo: dalla
/// prima che riceve, conhost non considera più finito un `ESC` nudo e lo trattiene finché non
/// arriva altro, quindi Esc si perde e il tasto dopo diventa Alt+tasto, fino alla chiusura del
/// pane. O si codificano così tutti i tasti o nessuno.
pub fn char_input(c: char, alt: bool) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(5);
    if alt {
        bytes.push(0x1b);
    }
    match c {
        '\u{8}' => bytes.push(0x7f), // Backspace
        _ => bytes.extend_from_slice(c.encode_utf8(&mut [0u8; 4]).as_bytes()),
    }
    bytes
}

pub fn special_key(vk: u16, shift: bool) -> Option<libghostty_vt::key::Key> {
    use libghostty_vt::key::Key as K;
    const F: [K; 12] = [K::F1, K::F2, K::F3, K::F4, K::F5, K::F6, K::F7, K::F8, K::F9, K::F10, K::F11, K::F12];
    Some(match vk {
        VK_LEFT => K::ArrowLeft,
        VK_UP => K::ArrowUp,
        VK_RIGHT => K::ArrowRight,
        VK_DOWN => K::ArrowDown,
        VK_HOME => K::Home,
        VK_END => K::End,
        VK_PRIOR => K::PageUp,
        VK_NEXT => K::PageDown,
        VK_INSERT => K::Insert,
        VK_DELETE => K::Delete,
        VK_TAB if shift => K::Tab,
        VK_F1..=VK_F12 => F[(vk - VK_F1) as usize],
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use libghostty_vt::key::Key;

    /// Esc e Ctrl+lettera sono il loro byte di controllo; Alt antepone ESC, Backspace è DEL.
    #[test]
    fn chars_as_plain_vt() {
        assert_eq!(char_input('\u{1b}', false), b"\x1b");
        assert_eq!(char_input('\u{13}', false), b"\x13");
        assert_eq!(char_input('\u{18}', false), b"\x18");
        assert_eq!(char_input('\u{8}', false), b"\x7f");
        assert_eq!(char_input('a', true), b"\x1ba");
        assert_eq!(char_input('è', false), "è".as_bytes());
        assert_eq!(char_input('😀', true), "\x1b😀".as_bytes());
    }

    /// Frecce, pagine, F1–F12 e Shift+Tab vanno all'encoder; Tab senza Shift e le lettere no.
    #[test]
    fn special_keys() {
        assert_eq!(special_key(VK_LEFT, false), Some(Key::ArrowLeft));
        assert_eq!(special_key(VK_NEXT, true), Some(Key::PageDown));
        assert_eq!(special_key(VK_F1, false), Some(Key::F1));
        assert_eq!(special_key(VK_F12, false), Some(Key::F12));
        assert_eq!(special_key(VK_TAB, true), Some(Key::Tab));
        assert_eq!(special_key(VK_TAB, false), None);
        assert_eq!(special_key(0x41, false), None);
    }
}
