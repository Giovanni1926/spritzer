//! Temi: colori del terminale (default + 16 ANSI) e della UI di spritzer.

#[derive(Clone, Debug, PartialEq)]
pub struct Theme {
    pub name: &'static str,
    pub bg: u32,
    pub fg: u32,
    pub cursor: u32,
    /// Sfondo finestra/separatori.
    pub base: u32,
    /// Barre (tab, sidebar, stato).
    pub mantle: u32,
    /// Elementi selezionati.
    pub surface: u32,
    pub muted: u32,
    pub accent: u32,
    pub ok: u32,
    pub warn: u32,
    pub err: u32,
    pub ansi: [u32; 16],
}

pub const THEMES: &[Theme] = &[
    Theme {
        name: "Catppuccin Mocha",
        bg: 0x1e1e2e, fg: 0xcdd6f4, cursor: 0xf5e0dc,
        base: 0x11111b, mantle: 0x181825, surface: 0x313244, muted: 0x7f849c,
        accent: 0xfab387, ok: 0xa6e3a1, warn: 0xf9e2af, err: 0xf38ba8,
        ansi: [0x45475a, 0xf38ba8, 0xa6e3a1, 0xf9e2af, 0x89b4fa, 0xf5c2e7, 0x94e2d5, 0xbac2de,
               0x585b70, 0xf38ba8, 0xa6e3a1, 0xf9e2af, 0x89b4fa, 0xf5c2e7, 0x94e2d5, 0xa6adc8],
    },
    Theme {
        name: "Dracula",
        bg: 0x282a36, fg: 0xf8f8f2, cursor: 0xf8f8f2,
        base: 0x191a21, mantle: 0x21222c, surface: 0x44475a, muted: 0x6272a4,
        accent: 0xbd93f9, ok: 0x50fa7b, warn: 0xf1fa8c, err: 0xff5555,
        ansi: [0x21222c, 0xff5555, 0x50fa7b, 0xf1fa8c, 0xbd93f9, 0xff79c6, 0x8be9fd, 0xf8f8f2,
               0x6272a4, 0xff6e6e, 0x69ff94, 0xffffa5, 0xd6acff, 0xff92df, 0xa4ffff, 0xffffff],
    },
    Theme {
        name: "One Dark",
        bg: 0x282c34, fg: 0xabb2bf, cursor: 0x528bff,
        base: 0x1b1d23, mantle: 0x21252b, surface: 0x3e4451, muted: 0x5c6370,
        accent: 0x61afef, ok: 0x98c379, warn: 0xe5c07b, err: 0xe06c75,
        ansi: [0x282c34, 0xe06c75, 0x98c379, 0xe5c07b, 0x61afef, 0xc678dd, 0x56b6c2, 0xabb2bf,
               0x5c6370, 0xe06c75, 0x98c379, 0xe5c07b, 0x61afef, 0xc678dd, 0x56b6c2, 0xffffff],
    },
    Theme {
        name: "Gruvbox Dark",
        bg: 0x282828, fg: 0xebdbb2, cursor: 0xebdbb2,
        base: 0x1d2021, mantle: 0x1d2021, surface: 0x3c3836, muted: 0x928374,
        accent: 0xfe8019, ok: 0xb8bb26, warn: 0xfabd2f, err: 0xfb4934,
        ansi: [0x282828, 0xcc241d, 0x98971a, 0xd79921, 0x458588, 0xb16286, 0x689d6a, 0xa89984,
               0x928374, 0xfb4934, 0xb8bb26, 0xfabd2f, 0x83a598, 0xd3869b, 0x8ec07c, 0xebdbb2],
    },
    Theme {
        name: "Tokyo Night",
        bg: 0x1a1b26, fg: 0xc0caf5, cursor: 0xc0caf5,
        base: 0x13141c, mantle: 0x16161e, surface: 0x292e42, muted: 0x565f89,
        accent: 0x7aa2f7, ok: 0x9ece6a, warn: 0xe0af68, err: 0xf7768e,
        ansi: [0x15161e, 0xf7768e, 0x9ece6a, 0xe0af68, 0x7aa2f7, 0xbb9af7, 0x7dcfff, 0xa9b1d6,
               0x414868, 0xf7768e, 0x9ece6a, 0xe0af68, 0x7aa2f7, 0xbb9af7, 0x7dcfff, 0xc0caf5],
    },
    Theme {
        name: "Solarized Dark",
        bg: 0x002b36, fg: 0x839496, cursor: 0x93a1a1,
        base: 0x001f27, mantle: 0x00252e, surface: 0x073642, muted: 0x586e75,
        accent: 0xcb4b16, ok: 0x859900, warn: 0xb58900, err: 0xdc322f,
        ansi: [0x073642, 0xdc322f, 0x859900, 0xb58900, 0x268bd2, 0xd33682, 0x2aa198, 0xeee8d5,
               0x002b36, 0xcb4b16, 0x586e75, 0x657b83, 0x839496, 0x6c71c4, 0x93a1a1, 0xfdf6e3],
    },
    Theme {
        name: "Darcula",
        bg: 0x2b2b2b, fg: 0xa9b7c6, cursor: 0xbbbbbb,
        base: 0x1e1f22, mantle: 0x3c3f41, surface: 0x4b4f52, muted: 0x808080,
        accent: 0xcc7832, ok: 0x6a8759, warn: 0xbbb529, err: 0xbc3f3c,
        ansi: [0x000000, 0xcc666e, 0x6a8759, 0xbbb529, 0x589df6, 0x9876aa, 0x299999, 0xa9b7c6,
               0x555555, 0xff6b68, 0xa5c261, 0xffc66d, 0x6d9cbe, 0xcc7832, 0x4eb5b5, 0xffffff],
    },
    Theme {
        name: "Catppuccin Latte",
        bg: 0xeff1f5, fg: 0x4c4f69, cursor: 0xdc8a78,
        base: 0xdce0e8, mantle: 0xe6e9ef, surface: 0xccd0da, muted: 0x8c8fa1,
        accent: 0xfe640b, ok: 0x40a02b, warn: 0xdf8e1d, err: 0xd20f39,
        ansi: [0x5c5f77, 0xd20f39, 0x40a02b, 0xdf8e1d, 0x1e66f5, 0xea76cb, 0x179299, 0xacb0be,
               0x6c6f85, 0xd20f39, 0x40a02b, 0xdf8e1d, 0x1e66f5, 0xea76cb, 0x179299, 0xbcc0cc],
    },
    Theme {
        name: "GitHub Light",
        bg: 0xffffff, fg: 0x24292f, cursor: 0x0969da,
        base: 0xd0d7de, mantle: 0xf6f8fa, surface: 0xddf4ff, muted: 0x6e7781,
        accent: 0x0969da, ok: 0x1a7f37, warn: 0x9a6700, err: 0xcf222e,
        ansi: [0x24292f, 0xcf222e, 0x116329, 0x4d2d00, 0x0969da, 0x8250df, 0x1b7c83, 0x6e7781,
               0x57606a, 0xa40e26, 0x1a7f37, 0x633c01, 0x218bff, 0xa475f9, 0x3192aa, 0x8c959f],
    },
];

impl Theme {
    /// Sfondo della selezione nel terminale: il blu ANSI del tema mescolato allo sfondo
    /// (più deciso sui temi scuri, più tenue su quelli chiari), così il testo resta leggibile.
    pub fn selection(&self) -> u32 {
        let lum = |v: u32| ((v >> 16) & 0xff) * 299 + ((v >> 8) & 0xff) * 587 + (v & 0xff) * 114;
        let amount = if lum(self.bg) < 128_000 { 0.40 } else { 0.25 };
        mix(self.bg, self.ansi[4], amount)
    }
}

/// Miscela lineare `a`→`b` (0.0 = `a`, 1.0 = `b`) di due colori 0xRRGGBB.
pub fn mix(a: u32, b: u32, t: f32) -> u32 {
    let ch = |v: u32, s: u32| ((v >> s) & 0xff) as f32;
    let one = |s: u32| ((ch(a, s) + (ch(b, s) - ch(a, s)) * t).round().clamp(0.0, 255.0) as u32) << s;
    one(16) | one(8) | one(0)
}

pub fn by_name(name: &str) -> &'static Theme {
    THEMES.iter().find(|t| t.name.eq_ignore_ascii_case(name)).unwrap_or(&THEMES[0])
}

pub fn index_of(name: &str) -> usize {
    THEMES.iter().position(|t| t.name.eq_ignore_ascii_case(name)).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn darcula_exists() {
        let t = by_name("Darcula");
        assert_eq!(t.name, "Darcula");
        assert_eq!(t.bg, 0x2b2b2b);
    }

    #[test]
    fn mix_and_selection_color() {
        assert_eq!(mix(0x000000, 0xffffff, 0.0), 0x000000);
        assert_eq!(mix(0x000000, 0xffffff, 1.0), 0xffffff);
        assert_eq!(mix(0x000000, 0x204060, 0.5), 0x102030);
        for t in THEMES {
            // La selezione si distingue dallo sfondo in tutti i temi.
            assert_ne!(t.selection(), t.bg, "{}", t.name);
        }
    }
}
