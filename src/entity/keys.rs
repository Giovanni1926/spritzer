//! Codici dei tasti usati da keymap, menu, launcher ed editor, e codifica per il terminale dei
//! tasti che non sono caratteri (`special_key`, `win32_ctrl_seq`).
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

/// Ctrl+S / Ctrl+X come sequenze win32-input-mode `CSI Vk;Sc;Uc;Kd;Cs;Rc _` (pressione e
/// rilascio): Vk codice virtuale, Sc scan code, Uc carattere (il controllo C0), Cs stato dei
/// modificatori (0x8 Ctrl sinistro, 0x10 Shift). `None` per gli altri tasti.
pub fn win32_ctrl_seq(vk: u16, shift: bool) -> Option<Vec<u8>> {
    let (sc, uc) = match vk {
        0x53 => (0x1F, 0x13), // S
        0x58 => (0x2D, 0x18), // X
        _ => return None,
    };
    let cs = 0x8 | if shift { 0x10 } else { 0 };
    Some(format!("\x1b[{vk};{sc};{uc};1;{cs};1_\x1b[{vk};{sc};{uc};0;{cs};1_").into_bytes())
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

    /// Ctrl+S e Ctrl+X diventano pressione e rilascio in win32-input-mode; gli altri tasti no.
    #[test]
    fn ctrl_s_x_as_win32_input() {
        assert_eq!(win32_ctrl_seq(0x53, false).unwrap(), b"\x1b[83;31;19;1;8;1_\x1b[83;31;19;0;8;1_");
        assert_eq!(win32_ctrl_seq(0x58, true).unwrap(), b"\x1b[88;45;24;1;24;1_\x1b[88;45;24;0;24;1_");
        assert!(win32_ctrl_seq(0x52, false).is_none());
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
