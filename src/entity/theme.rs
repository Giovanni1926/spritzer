//! Temi: catalogo con colori della UI, del terminale e della sintassi.
//!
//! Ogni tema è una voce di catalogo con tre parti indipendenti: la UI dell'app ([UiTheme]),
//! il terminale ([TerminalTheme]) e la palette di sintassi dell'editor ([SyntaxPalette]).
//! I temi esistenti mantengono i colori UI e ANSI di sempre; la palette di sintassi segue i
//! colori dei token dei temi di editor della stessa famiglia (VS Code), con varianti più
//! leggibili dove servono per il contrasto sullo sfondo.

/// Colori della sola interfaccia dell'app.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UiTheme {
    pub bg: u32,
    pub fg: u32,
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
}

impl UiTheme {
    /// Tema scuro: luminanza dello sfondo sotto la metà.
    pub fn is_dark(&self) -> bool {
        is_dark_bg(self.bg)
    }
}

/// Tema scuro: luminanza dello sfondo sotto la metà.
fn is_dark_bg(v: u32) -> bool {
    ((v >> 16) & 0xff) * 299 + ((v >> 8) & 0xff) * 587 + (v & 0xff) * 114 < 128_000
}

/// Colori del terminale: sfondo, testo, cursore e 16 ANSI.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TerminalTheme {
    pub bg: u32,
    pub fg: u32,
    pub cursor: u32,
    pub ansi: [u32; 16],
}

impl TerminalTheme {
    /// Sfondo della selezione nel terminale: il blu ANSI del tema mescolato allo sfondo
    /// (più deciso sui temi scuri, più tenue su quelli chiari), così il testo resta leggibile.
    pub fn selection(&self) -> u32 {
        let amount = if self.is_dark() { 0.40 } else { 0.25 };
        mix(self.bg, self.ansi[4], amount)
    }

    /// Tema scuro: luminanza dello sfondo sotto la metà.
    pub fn is_dark(&self) -> bool {
        is_dark_bg(self.bg)
    }
}

/// Palette di sintassi dell'editor: un colore per ogni categoria di token;
/// `Text` e `Strong` restano il `fg` del tema dell'app.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SyntaxPalette {
    pub keyword: u32,
    pub ty: u32,
    pub string: u32,
    pub num: u32,
    pub constant: u32,
    pub comment: u32,
    pub punct: u32,
    pub func: u32,
    pub attr: u32,
    pub tag: u32,
    pub key: u32,
    pub heading: u32,
}

impl SyntaxPalette {
    /// Tutti i colori della palette, con il nome della categoria (per test e anteprime).
    pub fn entries(&self) -> [(&'static str, u32); 12] {
        [
            ("Keyword", self.keyword),
            ("Type", self.ty),
            ("Str", self.string),
            ("Num", self.num),
            ("Const", self.constant),
            ("Comment", self.comment),
            ("Punct", self.punct),
            ("Func", self.func),
            ("Attr", self.attr),
            ("Tag", self.tag),
            ("Key", self.key),
            ("Heading", self.heading),
        ]
    }
}

/// Voce del catalogo temi: nome più le tre parti indipendenti UI, terminale e sintassi.
///
/// Gli usi della UI possono accedere ai campi della parte UI anche direttamente
/// (`t.bg`, `t.fg`, …) grazie a `Deref`; `style` e `Tones::of` leggono solo la parte UI.
#[derive(Clone, Debug, PartialEq)]
pub struct Theme {
    pub name: &'static str,
    pub ui: UiTheme,
    pub terminal: TerminalTheme,
    pub syntax: SyntaxPalette,
}

impl std::ops::Deref for Theme {
    type Target = UiTheme;
    fn deref(&self) -> &UiTheme {
        &self.ui
    }
}

pub const THEMES: &[Theme] = &[
    Theme {
        name: "Catppuccin Mocha",
        ui: UiTheme {
            bg: 0x1e1e2e, fg: 0xcdd6f4, base: 0x11111b, mantle: 0x181825, surface: 0x313244,
            muted: 0x7f849c, accent: 0xfab387, ok: 0xa6e3a1, warn: 0xf9e2af, err: 0xf38ba8 },
        terminal: TerminalTheme {
            bg: 0x1e1e2e, fg: 0xcdd6f4, cursor: 0xf5e0dc,
            ansi: [0x45475a, 0xf38ba8, 0xa6e3a1, 0xf9e2af, 0x89b4fa, 0xf5c2e7, 0x94e2d5, 0xbac2de,
                   0x585b70, 0xf38ba8, 0xa6e3a1, 0xf9e2af, 0x89b4fa, 0xf5c2e7, 0x94e2d5, 0xa6adc8] },
        syntax: SyntaxPalette {
            keyword: 0xcba6f7, ty: 0xf9e2af, string: 0xa6e3a1, num: 0xfab387, constant: 0xfab387,
            comment: 0x6c7086, punct: 0x9399b2, func: 0x89b4fa, attr: 0xf9e2af, tag: 0xf38ba8,
            key: 0x89b4fa, heading: 0x89b4fa },
    },
    Theme {
        name: "Dracula",
        ui: UiTheme {
            bg: 0x282a36, fg: 0xf8f8f2, base: 0x191a21, mantle: 0x21222c, surface: 0x44475a,
            muted: 0x6272a4, accent: 0xbd93f9, ok: 0x50fa7b, warn: 0xf1fa8c, err: 0xff5555 },
        terminal: TerminalTheme {
            bg: 0x282a36, fg: 0xf8f8f2, cursor: 0xf8f8f2,
            ansi: [0x21222c, 0xff5555, 0x50fa7b, 0xf1fa8c, 0xbd93f9, 0xff79c6, 0x8be9fd, 0xf8f8f2,
                   0x6272a4, 0xff6e6e, 0x69ff94, 0xffffa5, 0xd6acff, 0xff92df, 0xa4ffff, 0xffffff] },
        syntax: SyntaxPalette {
            keyword: 0xff79c6, ty: 0x8be9fd, string: 0xf1fa8c, num: 0xbd93f9, constant: 0xbd93f9,
            comment: 0x6272a4, punct: 0xf8f8f2, func: 0x50fa7b, attr: 0xffb86c, tag: 0xff79c6,
            key: 0x8be9fd, heading: 0xbd93f9 },
    },
    Theme {
        name: "One Dark",
        ui: UiTheme {
            bg: 0x282c34, fg: 0xabb2bf, base: 0x1b1d23, mantle: 0x21252b, surface: 0x3e4451,
            muted: 0x5c6370, accent: 0x61afef, ok: 0x98c379, warn: 0xe5c07b, err: 0xe06c75 },
        terminal: TerminalTheme {
            bg: 0x282c34, fg: 0xabb2bf, cursor: 0x528bff,
            ansi: [0x282c34, 0xe06c75, 0x98c379, 0xe5c07b, 0x61afef, 0xc678dd, 0x56b6c2, 0xabb2bf,
                   0x5c6370, 0xe06c75, 0x98c379, 0xe5c07b, 0x61afef, 0xc678dd, 0x56b6c2, 0xffffff] },
        syntax: SyntaxPalette {
            keyword: 0xc678dd, ty: 0xe5c07b, string: 0x98c379, num: 0xd19a66, constant: 0xd19a66,
            comment: 0x7f848e, punct: 0xabb2bf, func: 0x61afef, attr: 0xd19a66, tag: 0xe06c75,
            key: 0xe06c75, heading: 0x61afef },
    },
    Theme {
        name: "Gruvbox Dark",
        ui: UiTheme {
            bg: 0x282828, fg: 0xebdbb2, base: 0x1d2021, mantle: 0x1d2021, surface: 0x3c3836,
            muted: 0x928374, accent: 0xfe8019, ok: 0xb8bb26, warn: 0xfabd2f, err: 0xfb4934 },
        terminal: TerminalTheme {
            bg: 0x282828, fg: 0xebdbb2, cursor: 0xebdbb2,
            ansi: [0x282828, 0xcc241d, 0x98971a, 0xd79921, 0x458588, 0xb16286, 0x689d6a, 0xa89984,
                   0x928374, 0xfb4934, 0xb8bb26, 0xfabd2f, 0x83a598, 0xd3869b, 0x8ec07c, 0xebdbb2] },
        syntax: SyntaxPalette {
            keyword: 0xfb4934, ty: 0xfabd2f, string: 0xb8bb26, num: 0xd3869b, constant: 0xfe8019,
            comment: 0x928374, punct: 0xa89984, func: 0xb8bb26, attr: 0xfe8019, tag: 0xfb4934,
            key: 0x83a598, heading: 0xfabd2f },
    },
    Theme {
        name: "Tokyo Night",
        ui: UiTheme {
            bg: 0x1a1b26, fg: 0xc0caf5, base: 0x13141c, mantle: 0x16161e, surface: 0x292e42,
            muted: 0x565f89, accent: 0x7aa2f7, ok: 0x9ece6a, warn: 0xe0af68, err: 0xf7768e },
        terminal: TerminalTheme {
            bg: 0x1a1b26, fg: 0xc0caf5, cursor: 0xc0caf5,
            ansi: [0x15161e, 0xf7768e, 0x9ece6a, 0xe0af68, 0x7aa2f7, 0xbb9af7, 0x7dcfff, 0xa9b1d6,
                   0x414868, 0xf7768e, 0x9ece6a, 0xe0af68, 0x7aa2f7, 0xbb9af7, 0x7dcfff, 0xc0caf5] },
        syntax: SyntaxPalette {
            keyword: 0xbb9af7, ty: 0x2ac3de, string: 0x9ece6a, num: 0xff9e64, constant: 0xff9e64,
            comment: 0x737aa2, punct: 0xa9b1d6, func: 0x7aa2f7, attr: 0xe0af68, tag: 0xf7768e,
            key: 0x7dcfff, heading: 0x7aa2f7 },
    },
    Theme {
        name: "Solarized Dark",
        ui: UiTheme {
            bg: 0x002b36, fg: 0x839496, base: 0x001f27, mantle: 0x00252e, surface: 0x073642,
            muted: 0x586e75, accent: 0xcb4b16, ok: 0x859900, warn: 0xb58900, err: 0xdc322f },
        terminal: TerminalTheme {
            bg: 0x002b36, fg: 0x839496, cursor: 0x93a1a1,
            ansi: [0x073642, 0xdc322f, 0x859900, 0xb58900, 0x268bd2, 0xd33682, 0x2aa198, 0xeee8d5,
                   0x002b36, 0xcb4b16, 0x586e75, 0x657b83, 0x839496, 0x6c71c4, 0x93a1a1, 0xfdf6e3] },
        syntax: SyntaxPalette {
            keyword: 0x859900, ty: 0xb58900, string: 0x2aa198, num: 0xd33682, constant: 0xcb4b16,
            comment: 0x657b83, punct: 0x839496, func: 0x268bd2, attr: 0xb58900, tag: 0x268bd2,
            key: 0x268bd2, heading: 0xcb4b16 },
    },
    Theme {
        name: "Darcula",
        ui: UiTheme {
            bg: 0x2b2b2b, fg: 0xa9b7c6, base: 0x1e1f22, mantle: 0x3c3f41, surface: 0x4b4f52,
            muted: 0x808080, accent: 0xcc7832, ok: 0x6a8759, warn: 0xbbb529, err: 0xbc3f3c },
        terminal: TerminalTheme {
            bg: 0x2b2b2b, fg: 0xa9b7c6, cursor: 0xbbbbbb,
            ansi: [0x000000, 0xcc666e, 0x6a8759, 0xbbb529, 0x589df6, 0x9876aa, 0x299999, 0xa9b7c6,
                   0x555555, 0xff6b68, 0xa5c261, 0xffc66d, 0x6d9cbe, 0xcc7832, 0x4eb5b5, 0xffffff] },
        syntax: SyntaxPalette {
            keyword: 0xcc7832, ty: 0xbbb529, string: 0x6a8759, num: 0x6897bb, constant: 0x9876aa,
            comment: 0x808080, punct: 0xa9b7c6, func: 0xffc66d, attr: 0xbbb529, tag: 0xe8bf6a,
            key: 0x9876aa, heading: 0xffc66d },
    },
    Theme {
        name: "Catppuccin Latte",
        ui: UiTheme {
            bg: 0xeff1f5, fg: 0x4c4f69, base: 0xdce0e8, mantle: 0xe6e9ef, surface: 0xccd0da,
            muted: 0x8c8fa1, accent: 0xfe640b, ok: 0x40a02b, warn: 0xdf8e1d, err: 0xd20f39 },
        terminal: TerminalTheme {
            bg: 0xeff1f5, fg: 0x4c4f69, cursor: 0xdc8a78,
            ansi: [0x5c5f77, 0xd20f39, 0x40a02b, 0xdf8e1d, 0x1e66f5, 0xea76cb, 0x179299, 0xacb0be,
                   0x6c6f85, 0xd20f39, 0x40a02b, 0xdf8e1d, 0x1e66f5, 0xea76cb, 0x179299, 0xbcc0cc] },
        syntax: SyntaxPalette {
            keyword: 0x8839ef, ty: 0xb86e00, string: 0x2e7d1e, num: 0xd95400, constant: 0xd95400,
            comment: 0x6c6f85, punct: 0x7c7f93, func: 0x1e66f5, attr: 0xb86e00, tag: 0xd20f39,
            key: 0x1e66f5, heading: 0x1e66f5 },
    },
    Theme {
        name: "GitHub Light",
        ui: UiTheme {
            bg: 0xffffff, fg: 0x24292f, base: 0xd0d7de, mantle: 0xf6f8fa, surface: 0xddf4ff,
            muted: 0x6e7781, accent: 0x0969da, ok: 0x1a7f37, warn: 0x9a6700, err: 0xcf222e },
        terminal: TerminalTheme {
            bg: 0xffffff, fg: 0x24292f, cursor: 0x0969da,
            ansi: [0x24292f, 0xcf222e, 0x116329, 0x4d2d00, 0x0969da, 0x8250df, 0x1b7c83, 0x6e7781,
                   0x57606a, 0xa40e26, 0x1a7f37, 0x633c01, 0x218bff, 0xa475f9, 0x3192aa, 0x8c959f] },
        syntax: SyntaxPalette {
            keyword: 0xcf222e, ty: 0x0550ae, string: 0x0a3069, num: 0x953800, constant: 0x0550ae,
            comment: 0x6e7781, punct: 0x57606a, func: 0x8250df, attr: 0x953800, tag: 0x116329,
            key: 0x0550ae, heading: 0x0969da },
    },
    // ---- altri temi scuri ----
    Theme {
        name: "Catppuccin Frappé",
        ui: UiTheme {
            bg: 0x303446, fg: 0xc6d0f5, base: 0x232634, mantle: 0x292c3c, surface: 0x414559,
            muted: 0x838ba7, accent: 0xef9f76, ok: 0xa6d189, warn: 0xe5c890, err: 0xe78284 },
        terminal: TerminalTheme {
            bg: 0x303446, fg: 0xc6d0f5, cursor: 0xf2d5cf,
            ansi: [0x51576d, 0xe78284, 0xa6d189, 0xe5c890, 0x8caaee, 0xf4b8e4, 0x81c8be, 0xb5bfe2,
                   0x626880, 0xe78284, 0xa6d189, 0xe5c890, 0x8caaee, 0xf4b8e4, 0x81c8be, 0xa5adce] },
        syntax: SyntaxPalette {
            keyword: 0xca9ee6, ty: 0xe5c890, string: 0xa6d189, num: 0xef9f76, constant: 0xef9f76,
            comment: 0x838ba7, punct: 0x949cbb, func: 0x8caaee, attr: 0xe5c890, tag: 0xe78284,
            key: 0x8caaee, heading: 0x8caaee },
    },
    Theme {
        name: "Catppuccin Macchiato",
        ui: UiTheme {
            bg: 0x24273a, fg: 0xcad3f5, base: 0x181926, mantle: 0x1e2030, surface: 0x363a4f,
            muted: 0x8087a2, accent: 0xf5a97f, ok: 0xa6da95, warn: 0xeed49f, err: 0xed8796 },
        terminal: TerminalTheme {
            bg: 0x24273a, fg: 0xcad3f5, cursor: 0xf4dbd6,
            ansi: [0x494d64, 0xed8796, 0xa6da95, 0xeed49f, 0x8aadf4, 0xf5bde6, 0x8bd5ca, 0xb8c0e0,
                   0x5b6078, 0xed8796, 0xa6da95, 0xeed49f, 0x8aadf4, 0xf5bde6, 0x8bd5ca, 0xa5adcb] },
        syntax: SyntaxPalette {
            keyword: 0xc6a0f6, ty: 0xeed49f, string: 0xa6da95, num: 0xf5a97f, constant: 0xf5a97f,
            comment: 0x8087a2, punct: 0x939ab7, func: 0x8aadf4, attr: 0xeed49f, tag: 0xed8796,
            key: 0x8aadf4, heading: 0x8aadf4 },
    },
    Theme {
        name: "Nord",
        ui: UiTheme {
            bg: 0x2e3440, fg: 0xd8dee9, base: 0x242933, mantle: 0x272c36, surface: 0x3b4252,
            muted: 0x7b88a1, accent: 0x88c0d0, ok: 0xa3be8c, warn: 0xebcb8b, err: 0xbf616a },
        terminal: TerminalTheme {
            bg: 0x2e3440, fg: 0xd8dee9, cursor: 0xd8dee9,
            ansi: [0x3b4252, 0xbf616a, 0xa3be8c, 0xebcb8b, 0x81a1c1, 0xb48ead, 0x88c0d0, 0xe5e9f0,
                   0x4c566a, 0xbf616a, 0xa3be8c, 0xebcb8b, 0x81a1c1, 0xb48ead, 0x8fbcbb, 0xeceff4] },
        syntax: SyntaxPalette {
            keyword: 0x81a1c1, ty: 0x8fbcbb, string: 0xa3be8c, num: 0xb48ead, constant: 0xb48ead,
            comment: 0x7b88a1, punct: 0xd8dee9, func: 0x88c0d0, attr: 0xd08770, tag: 0xbf616a,
            key: 0x8fbcbb, heading: 0x88c0d0 },
    },
    Theme {
        name: "Rosé Pine",
        ui: UiTheme {
            bg: 0x191724, fg: 0xe0def4, base: 0x110f1a, mantle: 0x1f1d2e, surface: 0x26233a,
            muted: 0x6e6a86, accent: 0xebbcba, ok: 0x3e8fb0, warn: 0xf6c177, err: 0xeb6f92 },
        terminal: TerminalTheme {
            bg: 0x191724, fg: 0xe0def4, cursor: 0xe0def4,
            ansi: [0x26233a, 0xeb6f92, 0x31748f, 0xf6c177, 0x9ccfd8, 0xc4a7e7, 0xebbcba, 0xe0def4,
                   0x6e6a86, 0xeb6f92, 0x31748f, 0xf6c177, 0x9ccfd8, 0xc4a7e7, 0xebbcba, 0xe0def4] },
        syntax: SyntaxPalette {
            keyword: 0x31748f, ty: 0x9ccfd8, string: 0xf6c177, num: 0xc4a7e7, constant: 0xc4a7e7,
            comment: 0x6e6a86, punct: 0x908caa, func: 0xebbcba, attr: 0xc4a7e7, tag: 0xeb6f92,
            key: 0x9ccfd8, heading: 0xebbcba },
    },
    Theme {
        name: "Rosé Pine Moon",
        ui: UiTheme {
            bg: 0x232136, fg: 0xe0def4, base: 0x1a182b, mantle: 0x2a273f, surface: 0x393552,
            muted: 0x6e6a86, accent: 0xea9a97, ok: 0x3e8fb0, warn: 0xf6c177, err: 0xeb6f92 },
        terminal: TerminalTheme {
            bg: 0x232136, fg: 0xe0def4, cursor: 0xe0def4,
            ansi: [0x393552, 0xeb6f92, 0x3e8fb0, 0xf6c177, 0x9ccfd8, 0xc4a7e7, 0xea9a97, 0xe0def4,
                   0x6e6a86, 0xeb6f92, 0x3e8fb0, 0xf6c177, 0x9ccfd8, 0xc4a7e7, 0xea9a97, 0xe0def4] },
        syntax: SyntaxPalette {
            keyword: 0x3e8fb0, ty: 0x9ccfd8, string: 0xf6c177, num: 0xc4a7e7, constant: 0xc4a7e7,
            comment: 0x6e6a86, punct: 0x908caa, func: 0xea9a97, attr: 0xc4a7e7, tag: 0xeb6f92,
            key: 0x9ccfd8, heading: 0xea9a97 },
    },
    Theme {
        name: "Kanagawa Wave",
        ui: UiTheme {
            bg: 0x1f1f28, fg: 0xdcd7ba, base: 0x16161d, mantle: 0x1a1a22, surface: 0x2a2a37,
            muted: 0x727169, accent: 0x7e9cd8, ok: 0x98bb6c, warn: 0xe6c384, err: 0xc34043 },
        terminal: TerminalTheme {
            bg: 0x1f1f28, fg: 0xdcd7ba, cursor: 0xc8c093,
            ansi: [0x090618, 0xc34043, 0x76946a, 0xc0a36e, 0x7e9cd8, 0x957fb8, 0x6a9589, 0xc8c093,
                   0x727169, 0xe82424, 0x98bb6c, 0xe6c384, 0x7fb4ca, 0x938aa9, 0x7aa89f, 0xdcd7ba] },
        syntax: SyntaxPalette {
            keyword: 0x957fb8, ty: 0x7fb4ca, string: 0x98bb6c, num: 0xd27e99, constant: 0xffa066,
            comment: 0x727169, punct: 0xc8c093, func: 0x7e9cd8, attr: 0xffa066, tag: 0xc34043,
            key: 0x7e9cd8, heading: 0xe6c384 },
    },
    Theme {
        name: "Kanagawa Dragon",
        ui: UiTheme {
            bg: 0x181616, fg: 0xc5c9c5, base: 0x0d0c0c, mantle: 0x12120f, surface: 0x282727,
            muted: 0x737c73, accent: 0x8ba4b0, ok: 0x87a987, warn: 0xc4b28a, err: 0xc4746e },
        terminal: TerminalTheme {
            bg: 0x181616, fg: 0xc5c9c5, cursor: 0xc8c093,
            ansi: [0x0d0c0c, 0xc4746e, 0x8a9a7b, 0xc4b28a, 0x8ba4b0, 0xa292a3, 0x8ea4a2, 0xc8c093,
                   0xa6a69c, 0xe46876, 0x87a987, 0xe6c384, 0x7fb4ca, 0x938aa9, 0x7aa89f, 0xc5c9c5] },
        syntax: SyntaxPalette {
            keyword: 0xa292a3, ty: 0x7fb4ca, string: 0x87a987, num: 0xc4746e, constant: 0xe6c384,
            comment: 0x7a8382, punct: 0xc8c093, func: 0x8ba4b0, attr: 0xc4b28a, tag: 0xe46876,
            key: 0x8ea4a2, heading: 0xe6c384 },
    },
    Theme {
        name: "Everforest Dark",
        ui: UiTheme {
            bg: 0x2d353b, fg: 0xd3c6aa, base: 0x232a2e, mantle: 0x272e33, surface: 0x3d484d,
            muted: 0x859289, accent: 0xe69875, ok: 0xa7c080, warn: 0xdbbc7f, err: 0xe67e80 },
        terminal: TerminalTheme {
            bg: 0x2d353b, fg: 0xd3c6aa, cursor: 0xd3c6aa,
            ansi: [0x475258, 0xe67e80, 0xa7c080, 0xdbbc7f, 0x7fbbb3, 0xd699b6, 0x83c092, 0xd3c6aa,
                   0x859289, 0xe67e80, 0xa7c080, 0xdbbc7f, 0x7fbbb3, 0xd699b6, 0x83c092, 0xd3c6aa] },
        syntax: SyntaxPalette {
            keyword: 0xe67e80, ty: 0xdbbc7f, string: 0xa7c080, num: 0xd699b6, constant: 0xe69875,
            comment: 0x859289, punct: 0xd3c6aa, func: 0x7fbbb3, attr: 0xe69875, tag: 0xe67e80,
            key: 0x7fbbb3, heading: 0xa7c080 },
    },
    Theme {
        name: "Ayu Dark",
        ui: UiTheme {
            bg: 0x0b0e14, fg: 0xbfbdb6, base: 0x07090d, mantle: 0x0d1017, surface: 0x1c212b,
            muted: 0x6c7380, accent: 0xe6b450, ok: 0xaad94c, warn: 0xffb454, err: 0xf07178 },
        terminal: TerminalTheme {
            bg: 0x0b0e14, fg: 0xbfbdb6, cursor: 0xe6b450,
            ansi: [0x01060e, 0xea6c73, 0x91b362, 0xf9af4f, 0x53bdfa, 0xfae994, 0x90e1c6, 0xc7c7c7,
                   0x686868, 0xf07178, 0xc2d94c, 0xffb454, 0x59c2ff, 0xffee99, 0x95e6cb, 0xffffff] },
        syntax: SyntaxPalette {
            keyword: 0xff8f40, ty: 0x39bae6, string: 0xaad94c, num: 0xd2a6ff, constant: 0xd2a6ff,
            comment: 0x6c7380, punct: 0xbfbdb6, func: 0xffb454, attr: 0xffb454, tag: 0xf07178,
            key: 0x59c2ff, heading: 0xffb454 },
    },
    Theme {
        name: "Ayu Mirage",
        ui: UiTheme {
            bg: 0x1f2430, fg: 0xcccac2, base: 0x171b24, mantle: 0x1c212b, surface: 0x34455a,
            muted: 0x707a8c, accent: 0xffcc66, ok: 0xd5ff80, warn: 0xffa759, err: 0xf28779 },
        terminal: TerminalTheme {
            bg: 0x1f2430, fg: 0xcccac2, cursor: 0xffcc66,
            ansi: [0x191e2a, 0xed8274, 0xa6cc70, 0xfad07b, 0x6dcbfa, 0xcfbafa, 0x90e1c6, 0xc7c7c7,
                   0x686868, 0xf28779, 0xbae67e, 0xffd580, 0x73d0ff, 0xd4bfff, 0x95e6cb, 0xffffff] },
        syntax: SyntaxPalette {
            keyword: 0xffa759, ty: 0x73d0ff, string: 0xbae67e, num: 0xd4bfff, constant: 0xd4bfff,
            comment: 0x707a8c, punct: 0xcccac2, func: 0xffd580, attr: 0xffd580, tag: 0xf28779,
            key: 0x73d0ff, heading: 0xffd580 },
    },
    Theme {
        name: "Monokai",
        ui: UiTheme {
            bg: 0x272822, fg: 0xf8f8f2, base: 0x1e1f1c, mantle: 0x21221d, surface: 0x3e3d32,
            muted: 0x8f8f80, accent: 0xfd971f, ok: 0xa6e22e, warn: 0xe6db74, err: 0xf92672 },
        terminal: TerminalTheme {
            bg: 0x272822, fg: 0xf8f8f2, cursor: 0xf8f8f0,
            ansi: [0x272822, 0xf92672, 0xa6e22e, 0xf4bf75, 0x66d9ef, 0xae81ff, 0xa1efe4, 0xf8f8f2,
                   0x75715e, 0xf92672, 0xa6e22e, 0xf4bf75, 0x66d9ef, 0xae81ff, 0xa1efe4, 0xf9f8f5] },
        syntax: SyntaxPalette {
            keyword: 0xf92672, ty: 0x66d9ef, string: 0xe6db74, num: 0xae81ff, constant: 0xae81ff,
            comment: 0x75715e, punct: 0xf8f8f2, func: 0xa6e22e, attr: 0xfd971f, tag: 0xf92672,
            key: 0x66d9ef, heading: 0xa6e22e },
    },
    Theme {
        name: "Monokai Pro",
        ui: UiTheme {
            bg: 0x2d2a2e, fg: 0xfcfcfa, base: 0x19181a, mantle: 0x221f22, surface: 0x403e41,
            muted: 0x939293, accent: 0xfc9867, ok: 0xa9dc76, warn: 0xffd866, err: 0xff6188 },
        terminal: TerminalTheme {
            bg: 0x2d2a2e, fg: 0xfcfcfa, cursor: 0xfcfcfa,
            ansi: [0x403e41, 0xff6188, 0xa9dc76, 0xffd866, 0xfc9867, 0xab9df2, 0x78dce8, 0xfcfcfa,
                   0x727072, 0xff6188, 0xa9dc76, 0xffd866, 0xfc9867, 0xab9df2, 0x78dce8, 0xfcfcfa] },
        syntax: SyntaxPalette {
            keyword: 0xff6188, ty: 0x78dce8, string: 0xffd866, num: 0xab9df2, constant: 0xab9df2,
            comment: 0x939293, punct: 0xfcfcfa, func: 0xa9dc76, attr: 0xfc9867, tag: 0xff6188,
            key: 0x78dce8, heading: 0xa9dc76 },
    },
    Theme {
        name: "Night Owl",
        ui: UiTheme {
            bg: 0x011627, fg: 0xd6deeb, base: 0x010e1a, mantle: 0x01111d, surface: 0x0b2942,
            muted: 0x637777, accent: 0x82aaff, ok: 0xaddb67, warn: 0xecc48d, err: 0xef5350 },
        terminal: TerminalTheme {
            bg: 0x011627, fg: 0xd6deeb, cursor: 0x80a4c2,
            ansi: [0x011627, 0xef5350, 0x22da6e, 0xaddb67, 0x82aaff, 0xc792ea, 0x21c7a8, 0xffffff,
                   0x575656, 0xef5350, 0x22da6e, 0xffeb95, 0x82aaff, 0xc792ea, 0x7fdbca, 0xffffff] },
        syntax: SyntaxPalette {
            keyword: 0xc792ea, ty: 0xffcb8b, string: 0xecc48d, num: 0xf78c6c, constant: 0xf78c6c,
            comment: 0x637777, punct: 0xd6deeb, func: 0x82aaff, attr: 0xaddb67, tag: 0x7fdbca,
            key: 0xaddb67, heading: 0x82aaff },
    },
    Theme {
        name: "Material Ocean",
        ui: UiTheme {
            bg: 0x0f111a, fg: 0x8f93a2, base: 0x090b10, mantle: 0x0b0d14, surface: 0x1f2233,
            muted: 0x697098, accent: 0x82aaff, ok: 0xc3e88d, warn: 0xffcb6b, err: 0xf07178 },
        terminal: TerminalTheme {
            bg: 0x0f111a, fg: 0x8f93a2, cursor: 0xffcc00,
            ansi: [0x000000, 0xff5370, 0xc3e88d, 0xffcb6b, 0x82aaff, 0xc792ea, 0x89ddff, 0xffffff,
                   0x464b5d, 0xff5370, 0xc3e88d, 0xffcb6b, 0x82aaff, 0xc792ea, 0x89ddff, 0xffffff] },
        syntax: SyntaxPalette {
            keyword: 0xc792ea, ty: 0xffcb6b, string: 0xc3e88d, num: 0xf78c6c, constant: 0xf78c6c,
            comment: 0x697098, punct: 0x8f93a2, func: 0x82aaff, attr: 0xffcb6b, tag: 0xff5370,
            key: 0x89ddff, heading: 0x82aaff },
    },
    Theme {
        name: "Palenight",
        ui: UiTheme {
            bg: 0x292d3e, fg: 0xa6accd, base: 0x1b1e2b, mantle: 0x202331, surface: 0x444267,
            muted: 0x676e95, accent: 0xc792ea, ok: 0xc3e88d, warn: 0xffcb6b, err: 0xf07178 },
        terminal: TerminalTheme {
            bg: 0x292d3e, fg: 0xa6accd, cursor: 0xffcc00,
            ansi: [0x292d3e, 0xf07178, 0xc3e88d, 0xffcb6b, 0x82aaff, 0xc792ea, 0x89ddff, 0x959dcb,
                   0x676e95, 0xf07178, 0xc3e88d, 0xffcb6b, 0x82aaff, 0xc792ea, 0x89ddff, 0xffffff] },
        syntax: SyntaxPalette {
            keyword: 0xc792ea, ty: 0xffcb6b, string: 0xc3e88d, num: 0xf78c6c, constant: 0xf78c6c,
            comment: 0x8a90b2, punct: 0xa6accd, func: 0x82aaff, attr: 0xffcb6b, tag: 0xf07178,
            key: 0x89ddff, heading: 0x82aaff },
    },
    Theme {
        name: "Cobalt2",
        ui: UiTheme {
            bg: 0x193549, fg: 0xffffff, base: 0x15232d, mantle: 0x122738, surface: 0x1f4662,
            muted: 0x7f98ad, accent: 0xffc600, ok: 0x3ad900, warn: 0xff9d00, err: 0xff628c },
        terminal: TerminalTheme {
            bg: 0x193549, fg: 0xffffff, cursor: 0xffc600,
            ansi: [0x000000, 0xff0000, 0x38de21, 0xffe50a, 0x1460d2, 0xff005d, 0x00bbbb, 0xbbbbbb,
                   0x555555, 0xf40e17, 0x3bd01d, 0xedc809, 0x5555ff, 0xff55ff, 0x6ae3fa, 0xffffff] },
        syntax: SyntaxPalette {
            keyword: 0xff9d00, ty: 0x80fcff, string: 0x3ad900, num: 0xff628c, constant: 0xff628c,
            comment: 0x0088ff, punct: 0xbbbbbb, func: 0xffc600, attr: 0xffc600, tag: 0xff628c,
            key: 0x80fcff, heading: 0xffc600 },
    },
    Theme {
        name: "Synthwave '84",
        ui: UiTheme {
            bg: 0x262335, fg: 0xffffff, base: 0x171520, mantle: 0x1f1c2e, surface: 0x34294f,
            muted: 0x848bbd, accent: 0xff7edb, ok: 0x72f1b8, warn: 0xfede5d, err: 0xfe4450 },
        terminal: TerminalTheme {
            bg: 0x262335, fg: 0xffffff, cursor: 0xff7edb,
            ansi: [0x262335, 0xfe4450, 0x72f1b8, 0xfede5d, 0x03edf9, 0xff7edb, 0x36f9f6, 0xffffff,
                   0x614d85, 0xfe4450, 0x72f1b8, 0xf97e72, 0x03edf9, 0xff7edb, 0x36f9f6, 0xffffff] },
        syntax: SyntaxPalette {
            keyword: 0xff7edb, ty: 0x72f1b8, string: 0xfede5d, num: 0xf97e72, constant: 0xf97e72,
            comment: 0x848bbd, punct: 0xffffff, func: 0x36f9f6, attr: 0xfede5d, tag: 0xfe4450,
            key: 0x03edf9, heading: 0xff7edb },
    },
    Theme {
        name: "Horizon",
        ui: UiTheme {
            bg: 0x1c1e26, fg: 0xcbced0, base: 0x16161c, mantle: 0x1a1c23, surface: 0x2e303e,
            muted: 0x6c6f93, accent: 0xe95678, ok: 0x29d398, warn: 0xfab795, err: 0xe95678 },
        terminal: TerminalTheme {
            bg: 0x1c1e26, fg: 0xcbced0, cursor: 0xe95678,
            ansi: [0x1c1e26, 0xe95678, 0x29d398, 0xfab795, 0x26bbd9, 0xee64ac, 0x59e1e3, 0xd5d8da,
                   0x6c6f93, 0xec6a88, 0x3fdaa4, 0xfbc3a7, 0x3fc6de, 0xf075b5, 0x6be6e6, 0xd5d8da] },
        syntax: SyntaxPalette {
            keyword: 0xe95678, ty: 0x59e1e3, string: 0xfab795, num: 0xee64ac, constant: 0xee64ac,
            comment: 0x6c6f93, punct: 0xcbced0, func: 0x26bbd9, attr: 0xfab795, tag: 0xe95678,
            key: 0x26bbd9, heading: 0x59e1e3 },
    },
    Theme {
        name: "Oxocarbon",
        ui: UiTheme {
            bg: 0x161616, fg: 0xf2f4f8, base: 0x0b0b0b, mantle: 0x121212, surface: 0x262626,
            muted: 0x878d96, accent: 0x78a9ff, ok: 0x42be65, warn: 0xffe97b, err: 0xee5396 },
        terminal: TerminalTheme {
            bg: 0x161616, fg: 0xf2f4f8, cursor: 0xf2f4f8,
            ansi: [0x262626, 0xff7eb6, 0x42be65, 0xffe97b, 0x33b1ff, 0xbe95ff, 0x3ddbd9, 0xdde1e6,
                   0x393939, 0xff7eb6, 0x42be65, 0xffe97b, 0x78a9ff, 0xbe95ff, 0x08bdba, 0xffffff] },
        syntax: SyntaxPalette {
            keyword: 0xbe95ff, ty: 0x3ddbd9, string: 0x42be65, num: 0xff7eb6, constant: 0xffe97b,
            comment: 0x878d96, punct: 0xdde1e6, func: 0x78a9ff, attr: 0xffe97b, tag: 0xff7eb6,
            key: 0x78a9ff, heading: 0x78a9ff },
    },
    Theme {
        name: "Nightfox",
        ui: UiTheme {
            bg: 0x192330, fg: 0xcdcecf, base: 0x131a24, mantle: 0x161f2b, surface: 0x29394f,
            muted: 0x71839b, accent: 0x719cd6, ok: 0x81b29a, warn: 0xdbc074, err: 0xc94f6d },
        terminal: TerminalTheme {
            bg: 0x192330, fg: 0xcdcecf, cursor: 0xcdcecf,
            ansi: [0x393b44, 0xc94f6d, 0x81b29a, 0xdbc074, 0x719cd6, 0x9d79d6, 0x63cdcf, 0xdfdfe0,
                   0x575860, 0xd16983, 0x8ebaa4, 0xe0c989, 0x86abdc, 0xbaa1e2, 0x7ad5d6, 0xe4e4e5] },
        syntax: SyntaxPalette {
            keyword: 0x9d79d6, ty: 0x63cdcf, string: 0x81b29a, num: 0xdbc074, constant: 0xdbc074,
            comment: 0x71839b, punct: 0xcdcecf, func: 0x719cd6, attr: 0xdbc074, tag: 0xc94f6d,
            key: 0x86abdc, heading: 0x719cd6 },
    },
    Theme {
        name: "Carbonfox",
        ui: UiTheme {
            bg: 0x161616, fg: 0xf2f4f8, base: 0x0c0c0c, mantle: 0x101010, surface: 0x2a2a2a,
            muted: 0x7b7c7e, accent: 0x78a9ff, ok: 0x25be6a, warn: 0xf1c21b, err: 0xee5396 },
        terminal: TerminalTheme {
            bg: 0x161616, fg: 0xf2f4f8, cursor: 0xf2f4f8,
            ansi: [0x282828, 0xee5396, 0x25be6a, 0x08bdba, 0x78a9ff, 0xbe95ff, 0x33b1ff, 0xdfdfe0,
                   0x484848, 0xf16da6, 0x46c880, 0x2dc7c4, 0x8cb6ff, 0xc8a5ff, 0x52bdff, 0xe4e4e5] },
        syntax: SyntaxPalette {
            keyword: 0xbe95ff, ty: 0x08bdba, string: 0x25be6a, num: 0xee5396, constant: 0xf1c21b,
            comment: 0x7b7c7e, punct: 0xdfdfe0, func: 0x78a9ff, attr: 0xf1c21b, tag: 0xee5396,
            key: 0x78a9ff, heading: 0x78a9ff },
    },
    Theme {
        name: "Tokyo Night Storm",
        ui: UiTheme {
            bg: 0x24283b, fg: 0xc0caf5, base: 0x1b1e2e, mantle: 0x1f2335, surface: 0x2f334d,
            muted: 0x7a82ad, accent: 0x7aa2f7, ok: 0x9ece6a, warn: 0xe0af68, err: 0xf7768e },
        terminal: TerminalTheme {
            bg: 0x24283b, fg: 0xc0caf5, cursor: 0xc0caf5,
            ansi: [0x1d202f, 0xf7768e, 0x9ece6a, 0xe0af68, 0x7aa2f7, 0xbb9af7, 0x7dcfff, 0xa9b1d6,
                   0x414868, 0xf7768e, 0x9ece6a, 0xe0af68, 0x7aa2f7, 0xbb9af7, 0x7dcfff, 0xc0caf5] },
        syntax: SyntaxPalette {
            keyword: 0xbb9af7, ty: 0x2ac3de, string: 0x9ece6a, num: 0xff9e64, constant: 0xff9e64,
            comment: 0x737aa2, punct: 0xa9b1d6, func: 0x7aa2f7, attr: 0xe0af68, tag: 0xf7768e,
            key: 0x7dcfff, heading: 0x7aa2f7 },
    },
    Theme {
        name: "Gruvbox Material",
        ui: UiTheme {
            bg: 0x282828, fg: 0xd4be98, base: 0x1d2021, mantle: 0x252525, surface: 0x3c3836,
            muted: 0x928374, accent: 0xe78a4e, ok: 0xa9b665, warn: 0xd8a657, err: 0xea6962 },
        terminal: TerminalTheme {
            bg: 0x282828, fg: 0xd4be98, cursor: 0xd4be98,
            ansi: [0x3c3836, 0xea6962, 0xa9b665, 0xd8a657, 0x7daea3, 0xd3869b, 0x89b482, 0xd4be98,
                   0x928374, 0xea6962, 0xa9b665, 0xd8a657, 0x7daea3, 0xd3869b, 0x89b482, 0xddc7a1] },
        syntax: SyntaxPalette {
            keyword: 0xea6962, ty: 0xd8a657, string: 0xa9b665, num: 0xd3869b, constant: 0xe78a4e,
            comment: 0x928374, punct: 0xa89984, func: 0x7daea3, attr: 0xe78a4e, tag: 0xea6962,
            key: 0x7daea3, heading: 0xd8a657 },
    },
    Theme {
        name: "Moonlight",
        ui: UiTheme {
            bg: 0x222436, fg: 0xc8d3f5, base: 0x191a2a, mantle: 0x1e2030, surface: 0x2f334d,
            muted: 0x7a88cf, accent: 0x82aaff, ok: 0xc3e88d, warn: 0xffc777, err: 0xff757f },
        terminal: TerminalTheme {
            bg: 0x222436, fg: 0xc8d3f5, cursor: 0xc8d3f5,
            ansi: [0x1b1d2b, 0xff757f, 0xc3e88d, 0xffc777, 0x82aaff, 0xc099ff, 0x86e1fc, 0x828bb8,
                   0x444a73, 0xff8d94, 0xc7fb6d, 0xffd8ab, 0x9ab8ff, 0xcaabff, 0xb2ebff, 0xc8d3f5] },
        syntax: SyntaxPalette {
            keyword: 0xc099ff, ty: 0x86e1fc, string: 0xc3e88d, num: 0xff966c, constant: 0xffc777,
            comment: 0x7a88cf, punct: 0x828bb8, func: 0x82aaff, attr: 0xffc777, tag: 0xff757f,
            key: 0x82aaff, heading: 0x82aaff },
    },
    Theme {
        name: "Vesper",
        ui: UiTheme {
            bg: 0x101010, fg: 0xffffff, base: 0x0a0a0a, mantle: 0x161616, surface: 0x232323,
            muted: 0x8b8b8b, accent: 0xffc799, ok: 0x99ffe4, warn: 0xffc799, err: 0xff8080 },
        terminal: TerminalTheme {
            bg: 0x101010, fg: 0xffffff, cursor: 0xffc799,
            ansi: [0x101010, 0xf5a191, 0x90b99f, 0xe6b99d, 0xaca1cf, 0xe29eca, 0xea83a5, 0xa0a0a0,
                   0x7e7e7e, 0xff8080, 0x99ffe4, 0xffc799, 0xb9aeda, 0xecaad6, 0xf591b2, 0xffffff] },
        syntax: SyntaxPalette {
            keyword: 0xe29eca, ty: 0xaca1cf, string: 0x99ffe4, num: 0xffc799, constant: 0xffc799,
            comment: 0x8b8b8b, punct: 0xa0a0a0, func: 0xffc799, attr: 0xe6b99d, tag: 0xff8080,
            key: 0xb9aeda, heading: 0xffc799 },
    },
    Theme {
        name: "GitHub Dark",
        ui: UiTheme {
            bg: 0x0d1117, fg: 0xe6edf3, base: 0x010409, mantle: 0x161b22, surface: 0x21262d,
            muted: 0x8b949e, accent: 0x2f81f7, ok: 0x3fb950, warn: 0xd29922, err: 0xf85149 },
        terminal: TerminalTheme {
            bg: 0x0d1117, fg: 0xe6edf3, cursor: 0x2f81f7,
            ansi: [0x484f58, 0xff7b72, 0x3fb950, 0xd29922, 0x58a6ff, 0xbc8cff, 0x39c5cf, 0xb1bac4,
                   0x6e7681, 0xffa198, 0x56d364, 0xe3b341, 0x79c0ff, 0xd2a8ff, 0x56d4dd, 0xf0f6fc] },
        syntax: SyntaxPalette {
            keyword: 0xff7b72, ty: 0x79c0ff, string: 0xa5d6ff, num: 0x79c0ff, constant: 0x79c0ff,
            comment: 0x8b949e, punct: 0xb1bac4, func: 0xd2a8ff, attr: 0xffa657, tag: 0x7ee787,
            key: 0x79c0ff, heading: 0x79c0ff },
    },
    Theme {
        name: "Zenburn",
        ui: UiTheme {
            bg: 0x3f3f3f, fg: 0xdcdccc, base: 0x2f2f2f, mantle: 0x353535, surface: 0x505050,
            muted: 0x9a9a9a, accent: 0xdfaf8f, ok: 0x7f9f7f, warn: 0xf0dfaf, err: 0xcc9393 },
        terminal: TerminalTheme {
            bg: 0x3f3f3f, fg: 0xdcdccc, cursor: 0xdcdccc,
            ansi: [0x4f4f4f, 0xcc9393, 0x7f9f7f, 0xf0dfaf, 0x8cd0d3, 0xdc8cc3, 0x93e0e3, 0xdcdccc,
                   0x709080, 0xdca3a3, 0xbfebbf, 0xf0dfaf, 0x94bff3, 0xec93d3, 0x93e0e3, 0xffffff] },
        syntax: SyntaxPalette {
            keyword: 0xf0dfaf, ty: 0x8cd0d3, string: 0xcc9393, num: 0xdfaf8f, constant: 0xdfaf8f,
            comment: 0x9a9a9a, punct: 0xdcdccc, func: 0xefef8f, attr: 0xdfaf8f, tag: 0xcc9393,
            key: 0x8cd0d3, heading: 0xf0dfaf },
    },
    Theme {
        name: "Tomorrow Night",
        ui: UiTheme {
            bg: 0x1d1f21, fg: 0xc5c8c6, base: 0x151719, mantle: 0x282a2e, surface: 0x373b41,
            muted: 0x969896, accent: 0x81a2be, ok: 0xb5bd68, warn: 0xf0c674, err: 0xcc6666 },
        terminal: TerminalTheme {
            bg: 0x1d1f21, fg: 0xc5c8c6, cursor: 0xc5c8c6,
            ansi: [0x282a2e, 0xcc6666, 0xb5bd68, 0xf0c674, 0x81a2be, 0xb294bb, 0x8abeb7, 0xc5c8c6,
                   0x969896, 0xd54e53, 0xb9ca4a, 0xe7c547, 0x7aa6da, 0xc397d8, 0x70c0b1, 0xffffff] },
        syntax: SyntaxPalette {
            keyword: 0xb294bb, ty: 0xf0c674, string: 0xb5bd68, num: 0xde935f, constant: 0xde935f,
            comment: 0x969896, punct: 0xc5c8c6, func: 0x81a2be, attr: 0xde935f, tag: 0xcc6666,
            key: 0x81a2be, heading: 0x81a2be },
    },
    Theme {
        name: "Iceberg Dark",
        ui: UiTheme {
            bg: 0x161821, fg: 0xc6c8d1, base: 0x0f1117, mantle: 0x1e2132, surface: 0x2e313f,
            muted: 0x6b7089, accent: 0x84a0c6, ok: 0xb5bf82, warn: 0xe2a478, err: 0xe27878 },
        terminal: TerminalTheme {
            bg: 0x161821, fg: 0xc6c8d1, cursor: 0xc6c8d1,
            ansi: [0x1e2132, 0xe27878, 0xb5bf82, 0xe9b189, 0x84a0c6, 0xa093c7, 0x89b8c2, 0xc6c8d1,
                   0x6b7089, 0xe98989, 0xc0ca8e, 0xf0b189, 0x91acd1, 0xada0d3, 0x95c4ce, 0xd2d4de] },
        syntax: SyntaxPalette {
            keyword: 0xa093c7, ty: 0x89b8c2, string: 0xb5bf82, num: 0xe2a478, constant: 0xe2a478,
            comment: 0x6b7089, punct: 0xc6c8d1, func: 0x84a0c6, attr: 0xe2a478, tag: 0xe27878,
            key: 0x84a0c6, heading: 0x84a0c6 },
    },
    Theme {
        name: "Oceanic Next",
        ui: UiTheme {
            bg: 0x1b2b34, fg: 0xc0c5ce, base: 0x16232b, mantle: 0x1f303b, surface: 0x343d46,
            muted: 0x65737e, accent: 0x6699cc, ok: 0x99c794, warn: 0xfac863, err: 0xec5f67 },
        terminal: TerminalTheme {
            bg: 0x1b2b34, fg: 0xc0c5ce, cursor: 0xc0c5ce,
            ansi: [0x343d46, 0xec5f67, 0x99c794, 0xfac863, 0x6699cc, 0xc594c5, 0x5fb3b3, 0xc0c5ce,
                   0x65737e, 0xf2777a, 0x99c794, 0xfac863, 0x6699cc, 0xc594c5, 0x5fb3b3, 0xffffff] },
        syntax: SyntaxPalette {
            keyword: 0xc594c5, ty: 0xfac863, string: 0x99c794, num: 0xf99157, constant: 0xf99157,
            comment: 0x6b7a85, punct: 0xc0c5ce, func: 0x6699cc, attr: 0xfac863, tag: 0xec5f67,
            key: 0x6699cc, heading: 0x6699cc },
    },
    Theme {
        name: "One Half Dark",
        ui: UiTheme {
            bg: 0x282c34, fg: 0xdcdfe4, base: 0x1e2127, mantle: 0x21252b, surface: 0x3e4451,
            muted: 0x636a76, accent: 0x61afef, ok: 0x98c379, warn: 0xe5c07b, err: 0xe06c75 },
        terminal: TerminalTheme {
            bg: 0x282c34, fg: 0xdcdfe4, cursor: 0xdcdfe4,
            ansi: [0x282c34, 0xe06c75, 0x98c379, 0xe5c07b, 0x61afef, 0xc678dd, 0x56b6c2, 0xdcdfe4,
                   0x5c6370, 0xe06c75, 0x98c379, 0xe5c07b, 0x61afef, 0xc678dd, 0x56b6c2, 0xffffff] },
        syntax: SyntaxPalette {
            keyword: 0xc678dd, ty: 0xe5c07b, string: 0x98c379, num: 0xd19a66, constant: 0xd19a66,
            comment: 0x767d89, punct: 0xabb2bf, func: 0x61afef, attr: 0xd19a66, tag: 0xe06c75,
            key: 0xe06c75, heading: 0x61afef },
    },
    Theme {
        name: "GitHub Dark Dimmed",
        ui: UiTheme {
            bg: 0x22272e, fg: 0xadbac7, base: 0x1c2128, mantle: 0x1c2128, surface: 0x373e47,
            muted: 0x768390, accent: 0x539bf5, ok: 0x57ab5a, warn: 0xc69026, err: 0xe5534b },
        terminal: TerminalTheme {
            bg: 0x22272e, fg: 0xadbac7, cursor: 0x539bf5,
            ansi: [0x545d68, 0xf47067, 0x57ab5a, 0xc69026, 0x539bf5, 0xb083f0, 0x39c5cf, 0x909dab,
                   0x636e7b, 0xff938a, 0x6bc46d, 0xdaaa3f, 0x6cb6ff, 0xdcbdfb, 0x56d4dd, 0xcdd9e5] },
        syntax: SyntaxPalette {
            keyword: 0xf47067, ty: 0x6cb6ff, string: 0x96d0ff, num: 0x6cb6ff, constant: 0x6cb6ff,
            comment: 0x768390, punct: 0xadbac7, func: 0xdcbdfb, attr: 0xf69d50, tag: 0x8ddb8c,
            key: 0x6cb6ff, heading: 0x6cb6ff },
    },
    Theme {
        name: "Nightfly",
        ui: UiTheme {
            bg: 0x011627, fg: 0xd6deeb, base: 0x01111d, mantle: 0x0b253a, surface: 0x1d3b53,
            muted: 0x7e8aa0, accent: 0x82aaff, ok: 0xa1cd5e, warn: 0xe3d18a, err: 0xfc514e },
        terminal: TerminalTheme {
            bg: 0x011627, fg: 0xd6deeb, cursor: 0x82aaff,
            ansi: [0x1d3b53, 0xfc514e, 0xa1cd5e, 0xe3d18a, 0x82aaff, 0xae81ff, 0x7fdbca, 0xd6deeb,
                   0x7e8aa0, 0xff6e6e, 0xb8e071, 0xffe08a, 0x9ab8ff, 0xc7a0ff, 0x8ce6d8, 0xffffff] },
        syntax: SyntaxPalette {
            keyword: 0xc792ea, ty: 0xffcb8b, string: 0xa1cd5e, num: 0xf78c6c, constant: 0xf78c6c,
            comment: 0x7e8aa0, punct: 0xd6deeb, func: 0x82aaff, attr: 0xaddb67, tag: 0x7fdbca,
            key: 0xaddb67, heading: 0x82aaff },
    },
    // ---- altri temi chiari ----
    // Zinc: palette neutra in stile shadcn/ui (scala «zinc» di Tailwind), accento monocromo.
    Theme {
        name: "Zinc",
        ui: UiTheme {
            bg: 0x09090b, fg: 0xfafafa, base: 0x000000, mantle: 0x18181b, surface: 0x27272a,
            muted: 0x71717a, accent: 0xe4e4e7, ok: 0x4ade80, warn: 0xfacc15, err: 0xf87171 },
        terminal: TerminalTheme {
            bg: 0x09090b, fg: 0xfafafa, cursor: 0xfafafa,
            ansi: [0x27272a, 0xf87171, 0x4ade80, 0xfacc15, 0x60a5fa, 0xc084fc, 0x22d3ee, 0xd4d4d8,
                   0x52525b, 0xfca5a5, 0x86efac, 0xfde047, 0x93c5fd, 0xd8b4fe, 0x67e8f9, 0xfafafa] },
        syntax: SyntaxPalette {
            keyword: 0xc084fc, ty: 0x67e8f9, string: 0x86efac, num: 0xfdba74, constant: 0xfdba74,
            comment: 0x71717a, punct: 0xa1a1aa, func: 0x93c5fd, attr: 0xfde047, tag: 0xf87171,
            key: 0x93c5fd, heading: 0x93c5fd },
    },
    Theme {
        name: "Solarized Light",
        ui: UiTheme {
            bg: 0xfdf6e3, fg: 0x586e75, base: 0xddd6c1, mantle: 0xeee8d5, surface: 0xe6dfcb,
            muted: 0x839496, accent: 0xcb4b16, ok: 0x859900, warn: 0xb58900, err: 0xdc322f },
        terminal: TerminalTheme {
            bg: 0xfdf6e3, fg: 0x586e75, cursor: 0x586e75,
            ansi: [0x073642, 0xdc322f, 0x859900, 0xb58900, 0x268bd2, 0xd33682, 0x2aa198, 0xeee8d5,
                   0x002b36, 0xcb4b16, 0x586e75, 0x657b83, 0x839496, 0x6c71c4, 0x93a1a1, 0xfdf6e3] },
        syntax: SyntaxPalette {
            keyword: 0x7a8a00, ty: 0xa67c00, string: 0x1f8f86, num: 0xd33682, constant: 0xcb4b16,
            comment: 0x657b83, punct: 0x657b83, func: 0x268bd2, attr: 0xa67c00, tag: 0x268bd2,
            key: 0x268bd2, heading: 0xcb4b16 },
    },
    Theme {
        name: "Gruvbox Light",
        ui: UiTheme {
            bg: 0xfbf1c7, fg: 0x3c3836, base: 0xd5c4a1, mantle: 0xebdbb2, surface: 0xe3d3ac,
            muted: 0x7c6f64, accent: 0xaf3a03, ok: 0x79740e, warn: 0xb57614, err: 0x9d0006 },
        terminal: TerminalTheme {
            bg: 0xfbf1c7, fg: 0x3c3836, cursor: 0x3c3836,
            ansi: [0xfbf1c7, 0xcc241d, 0x98971a, 0xd79921, 0x458588, 0xb16286, 0x689d6a, 0x7c6f64,
                   0x928374, 0x9d0006, 0x79740e, 0xb57614, 0x076678, 0x8f3f71, 0x427b58, 0x3c3836] },
        syntax: SyntaxPalette {
            keyword: 0x9d0006, ty: 0xb57614, string: 0x79740e, num: 0x8f3f71, constant: 0xaf3a03,
            comment: 0x7c6f64, punct: 0x7c6f64, func: 0x076678, attr: 0xaf3a03, tag: 0x9d0006,
            key: 0x076678, heading: 0xb57614 },
    },
    Theme {
        name: "One Light",
        ui: UiTheme {
            bg: 0xfafafa, fg: 0x383a42, base: 0xdbdbdc, mantle: 0xf0f0f0, surface: 0xe5e5e6,
            muted: 0x696c77, accent: 0x4078f2, ok: 0x50a14f, warn: 0xc18401, err: 0xe45649 },
        terminal: TerminalTheme {
            bg: 0xfafafa, fg: 0x383a42, cursor: 0x526fff,
            ansi: [0x383a42, 0xe45649, 0x50a14f, 0xc18401, 0x4078f2, 0xa626a4, 0x0184bc, 0xa0a1a7,
                   0x4f525e, 0xe06c75, 0x98c379, 0xe5c07b, 0x61afef, 0xc678dd, 0x56b6c2, 0xffffff] },
        syntax: SyntaxPalette {
            keyword: 0xa626a4, ty: 0xc18401, string: 0x50a14f, num: 0x986801, constant: 0x986801,
            comment: 0x696c77, punct: 0x383a42, func: 0x4078f2, attr: 0x986801, tag: 0xe45649,
            key: 0xe45649, heading: 0x4078f2 },
    },
    Theme {
        name: "Rosé Pine Dawn",
        ui: UiTheme {
            bg: 0xfaf4ed, fg: 0x575279, base: 0xdfdad9, mantle: 0xfffaf3, surface: 0xf2e9e1,
            muted: 0x797593, accent: 0xd7827e, ok: 0x286983, warn: 0xea9d34, err: 0xb4637a },
        terminal: TerminalTheme {
            bg: 0xfaf4ed, fg: 0x575279, cursor: 0x575279,
            ansi: [0xf2e9e1, 0xb4637a, 0x286983, 0xea9d34, 0x56949f, 0x907aa9, 0xd7827e, 0x575279,
                   0x9893a5, 0xb4637a, 0x286983, 0xea9d34, 0x56949f, 0x907aa9, 0xd7827e, 0x575279] },
        syntax: SyntaxPalette {
            keyword: 0x286983, ty: 0x56949f, string: 0xb07612, num: 0x907aa9, constant: 0x907aa9,
            comment: 0x797593, punct: 0x797593, func: 0xc06a66, attr: 0x907aa9, tag: 0xb4637a,
            key: 0x56949f, heading: 0xc06a66 },
    },
    Theme {
        name: "Everforest Light",
        ui: UiTheme {
            bg: 0xfdf6e3, fg: 0x5c6a72, base: 0xe0dcc7, mantle: 0xf4f0d9, surface: 0xe6e2cc,
            muted: 0x829181, accent: 0xf57d26, ok: 0x8da101, warn: 0xdfa000, err: 0xf85552 },
        terminal: TerminalTheme {
            bg: 0xfdf6e3, fg: 0x5c6a72, cursor: 0x5c6a72,
            ansi: [0x5c6a72, 0xf85552, 0x8da101, 0xdfa000, 0x3a94c5, 0xdf69ba, 0x35a77c, 0xdfddc8,
                   0x829181, 0xf85552, 0x8da101, 0xdfa000, 0x3a94c5, 0xdf69ba, 0x35a77c, 0xfffbef] },
        syntax: SyntaxPalette {
            keyword: 0xf85552, ty: 0xb07c00, string: 0x7a8a00, num: 0xc453a0, constant: 0xd9661a,
            comment: 0x829181, punct: 0x5c6a72, func: 0x3a94c5, attr: 0xd9661a, tag: 0xf85552,
            key: 0x3a94c5, heading: 0x7a8a00 },
    },
    Theme {
        name: "Ayu Light",
        ui: UiTheme {
            bg: 0xfcfcfc, fg: 0x5c6166, base: 0xdcdddf, mantle: 0xf3f4f5, surface: 0xe7e8e9,
            muted: 0x8a9199, accent: 0xff9940, ok: 0x86b300, warn: 0xf2ae49, err: 0xf07171 },
        terminal: TerminalTheme {
            bg: 0xfcfcfc, fg: 0x5c6166, cursor: 0xff9940,
            ansi: [0x000000, 0xea6c6d, 0x6cbf43, 0xeca944, 0x3199e1, 0x9e75c7, 0x46ba94, 0xbababa,
                   0x686868, 0xf07171, 0x86b300, 0xf2ae49, 0x399ee6, 0xa37acc, 0x4cbf99, 0xd1d1d1] },
        syntax: SyntaxPalette {
            keyword: 0xd96f1a, ty: 0x1f7fc4, string: 0x6a8f00, num: 0xa37acc, constant: 0xa37acc,
            comment: 0x8a9199, punct: 0x5c6166, func: 0xc46a12, attr: 0xb8801a, tag: 0xc94f4f,
            key: 0x1f7fc4, heading: 0xc46a12 },
    },
    Theme {
        name: "Tokyo Night Day",
        ui: UiTheme {
            bg: 0xe1e2e7, fg: 0x3760bf, base: 0xc4c8da, mantle: 0xd0d5e3, surface: 0xb6bfe2,
            muted: 0x848cb5, accent: 0x2e7de9, ok: 0x587539, warn: 0x8c6c3e, err: 0xf52a65 },
        terminal: TerminalTheme {
            bg: 0xe1e2e7, fg: 0x3760bf, cursor: 0x3760bf,
            ansi: [0xb4b5b9, 0xf52a65, 0x587539, 0x8c6c3e, 0x2e7de9, 0x9854f1, 0x007197, 0x6172b0,
                   0xa1a6c5, 0xff4774, 0x5c8524, 0xa27629, 0x358aff, 0xa463ff, 0x007ea8, 0x3760bf] },
        syntax: SyntaxPalette {
            keyword: 0x9854f1, ty: 0x007197, string: 0x587539, num: 0xb15c00, constant: 0xb15c00,
            comment: 0x6172b0, punct: 0x6172b0, func: 0x2e7de9, attr: 0x8c6c3e, tag: 0xf52a65,
            key: 0x2e7de9, heading: 0x2e7de9 },
    },
    Theme {
        name: "Night Owl Light",
        ui: UiTheme {
            bg: 0xfbfbfb, fg: 0x403f53, base: 0xd9d9d9, mantle: 0xf0f0f0, surface: 0xe0e7ea,
            muted: 0x989fb1, accent: 0x288ed7, ok: 0x08916a, warn: 0xe0af02, err: 0xde3d3b },
        terminal: TerminalTheme {
            bg: 0xfbfbfb, fg: 0x403f53, cursor: 0x90a7b2,
            ansi: [0x403f53, 0xde3d3b, 0x08916a, 0xe0af02, 0x288ed7, 0xd6438a, 0x2aa298, 0xf0f0f0,
                   0x989fb1, 0xde3d3b, 0x08916a, 0xdaaa01, 0x288ed7, 0xd6438a, 0x2aa298, 0xf0f0f0] },
        syntax: SyntaxPalette {
            keyword: 0xd6438a, ty: 0xa87d00, string: 0x08916a, num: 0xa87d00, constant: 0xa87d00,
            comment: 0x7a8398, punct: 0x403f53, func: 0x288ed7, attr: 0xa87d00, tag: 0xde3d3b,
            key: 0x288ed7, heading: 0x288ed7 },
    },
    Theme {
        name: "Iceberg Light",
        ui: UiTheme {
            bg: 0xe8e9ec, fg: 0x33374c, base: 0xdcdfe7, mantle: 0xd2d5df, surface: 0xc0c5d3,
            muted: 0x6e7389, accent: 0x2d539e, ok: 0x668e3d, warn: 0xc57339, err: 0xcc517a },
        terminal: TerminalTheme {
            bg: 0xe8e9ec, fg: 0x33374c, cursor: 0x33374c,
            ansi: [0xdcdfe7, 0xcc517a, 0x668e3d, 0xc57339, 0x2d539e, 0x7759b4, 0x3f83a6, 0x33374c,
                   0x8389a3, 0xcc3768, 0x598030, 0xb6662d, 0x22478e, 0x6845ad, 0x327698, 0x262a3f] },
        syntax: SyntaxPalette {
            keyword: 0x7759b4, ty: 0x3f83a6, string: 0x598030, num: 0xb6662d, constant: 0xb6662d,
            comment: 0x6e7389, punct: 0x33374c, func: 0x2d539e, attr: 0xb6662d, tag: 0xcc517a,
            key: 0x2d539e, heading: 0x2d539e },
    },
    Theme {
        name: "One Half Light",
        ui: UiTheme {
            bg: 0xfafafa, fg: 0x383a42, base: 0xdbdbdc, mantle: 0xf0f0f0, surface: 0xe5e5e6,
            muted: 0x696c77, accent: 0x0184bc, ok: 0x50a14f, warn: 0xc18401, err: 0xe45649 },
        terminal: TerminalTheme {
            bg: 0xfafafa, fg: 0x383a42, cursor: 0x526fff,
            ansi: [0x383a42, 0xe45649, 0x50a14f, 0xc18401, 0x0184bc, 0xa626a4, 0x0997b3, 0xa0a1a7,
                   0x4f525e, 0xe06c75, 0x98c379, 0xe5c07b, 0x61afef, 0xc678dd, 0x56b6c2, 0xffffff] },
        syntax: SyntaxPalette {
            keyword: 0xa626a4, ty: 0x986801, string: 0x50a14f, num: 0x986801, constant: 0x986801,
            comment: 0x696c77, punct: 0x383a42, func: 0x4078f2, attr: 0x986801, tag: 0xe45649,
            key: 0xe45649, heading: 0x4078f2 },
    },
    Theme {
        name: "Dracula Alucard",
        ui: UiTheme {
            bg: 0xfffbeb, fg: 0x1f1f1f, base: 0xf1ebd9, mantle: 0xf5efdd, surface: 0xe5dfcd,
            muted: 0x6c664b, accent: 0x644ac9, ok: 0x14710a, warn: 0x846e15, err: 0xcb3a2a },
        terminal: TerminalTheme {
            bg: 0xfffbeb, fg: 0x1f1f1f, cursor: 0x644ac9,
            ansi: [0x1f1f1f, 0xcb3a2a, 0x14710a, 0x846e15, 0x644ac9, 0xa3144d, 0x036a96, 0xcfcfde,
                   0x6c664b, 0xcb3a2a, 0x14710a, 0x846e15, 0x644ac9, 0xa3144d, 0x036a96, 0x1f1f1f] },
        syntax: SyntaxPalette {
            keyword: 0x644ac9, ty: 0x036a96, string: 0x14710a, num: 0xa34d14, constant: 0xa34d14,
            comment: 0x6c664b, punct: 0x1f1f1f, func: 0x14710a, attr: 0xa34d14, tag: 0xcb3a2a,
            key: 0x036a96, heading: 0x644ac9 },
    },
    Theme {
        name: "Zinc Light",
        ui: UiTheme {
            bg: 0xffffff, fg: 0x09090b, base: 0xf4f4f5, mantle: 0xfafafa, surface: 0xe4e4e7,
            muted: 0x71717a, accent: 0x18181b, ok: 0x16a34a, warn: 0xca8a04, err: 0xdc2626 },
        terminal: TerminalTheme {
            bg: 0xffffff, fg: 0x18181b, cursor: 0x18181b,
            ansi: [0x18181b, 0xdc2626, 0x16a34a, 0xca8a04, 0x2563eb, 0x9333ea, 0x0891b2, 0x71717a,
                   0x52525b, 0xef4444, 0x22c55e, 0xeab308, 0x3b82f6, 0xa855f7, 0x06b6d4, 0xa1a1aa] },
        syntax: SyntaxPalette {
            keyword: 0x9333ea, ty: 0x0e7490, string: 0x15803d, num: 0xc2410c, constant: 0xc2410c,
            comment: 0x71717a, punct: 0x52525b, func: 0x1d4ed8, attr: 0xa16207, tag: 0xdc2626,
            key: 0x1d4ed8, heading: 0x1d4ed8 },
    },
];

impl Theme {
    /// Sfondo della selezione nel terminale, derivato dalla parte terminale del tema.
    pub fn selection(&self) -> u32 {
        self.terminal.selection()
    }

    /// Tema scuro: luminanza dello sfondo della parte UI sotto la metà.
    pub fn is_dark(&self) -> bool {
        self.ui.is_dark()
    }
}

/// Miscela lineare `a`→`b` (0.0 = `a`, 1.0 = `b`) di due colori 0xRRGGBB.
pub fn mix(a: u32, b: u32, t: f32) -> u32 {
    let ch = |v: u32, s: u32| ((v >> s) & 0xff) as f32;
    let one = |s: u32| ((ch(a, s) + (ch(b, s) - ch(a, s)) * t).round().clamp(0.0, 255.0) as u32) << s;
    one(16) | one(8) | one(0)
}

/// Luminanza relativa WCAG (0 = nero, 1 = bianco) di un colore 0xRRGGBB.
pub fn luminance(v: u32) -> f64 {
    let lin = |c: u32| {
        let c = c as f64 / 255.0;
        if c <= 0.03928 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
    };
    0.2126 * lin((v >> 16) & 0xff) + 0.7152 * lin((v >> 8) & 0xff) + 0.0722 * lin(v & 0xff)
}

/// Rapporto di contrasto WCAG fra due colori 0xRRGGBB (1 = uguali, 21 = nero su bianco).
pub fn contrast(a: u32, b: u32) -> f64 {
    let (la, lb) = (luminance(a), luminance(b));
    (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
}

/// Contrasto minimo dei colori di sintassi sul proprio sfondo (verificato su tutti i temi).
pub const MIN_SYNTAX_CONTRAST: f64 = 3.0;

pub fn by_name(name: &str) -> &'static Theme {
    THEMES.iter().find(|t| t.name.eq_ignore_ascii_case(name)).unwrap_or(&THEMES[0])
}

/// Tema del catalogo con esattamente questo nome (senza distinguere maiuscole);
/// `None` se il nome è vuoto o sconosciuto.
pub fn find(name: &str) -> Option<&'static Theme> {
    if name.is_empty() {
        return None;
    }
    THEMES.iter().find(|t| t.name.eq_ignore_ascii_case(name))
}

/// I temi in uso risolti dalla configurazione.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ResolvedThemes {
    /// Tema dell'app (interfaccia), da `theme` con fallback al predefinito.
    pub app: &'static Theme,
    /// Tema del terminale: da `terminal_theme`, oppure quello dell'app se vuoto o sconosciuto.
    pub terminal: &'static Theme,
    /// Tema dell'editor: da `editor_theme`, oppure quello dell'app se vuoto o sconosciuto.
    pub editor: &'static Theme,
    /// Tema delle conversazioni: da `chat_theme`, oppure quello dell'app se vuoto o sconosciuto.
    pub chat: &'static Theme,
}

/// Tema del terminale che eredita dall'app quando il nome è vuoto o sconosciuto.
pub fn resolve_terminal(config: &crate::entity::config::Config, app: &'static Theme) -> &'static Theme {
    find(&config.terminal_theme).unwrap_or(app)
}

/// Tema dell'editor che eredita dall'app quando il nome è vuoto o sconosciuto.
pub fn resolve_editor(config: &crate::entity::config::Config, app: &'static Theme) -> &'static Theme {
    find(&config.editor_theme).unwrap_or(app)
}

/// Tema delle conversazioni che eredita dall'app quando il nome è vuoto o sconosciuto.
pub fn resolve_chat(config: &crate::entity::config::Config, app: &'static Theme) -> &'static Theme {
    find(&config.chat_theme).unwrap_or(app)
}

/// Risolve i temi dalla configurazione: `theme` sceglie l'app (fallback al predefinito),
/// `terminal_theme`, `editor_theme` e `chat_theme` vuoti o sconosciuti seguono il tema dell'app.
pub fn resolve_themes(config: &crate::entity::config::Config) -> ResolvedThemes {
    let app = by_name(&config.theme);
    ResolvedThemes {
        app,
        terminal: resolve_terminal(config, app),
        editor: resolve_editor(config, app),
        chat: resolve_chat(config, app),
    }
}

pub fn index_of(name: &str) -> usize {
    THEMES.iter().position(|t| t.name.eq_ignore_ascii_case(name)).unwrap_or(0)
}

/// Colore dello stato di un agente (pallino, bordo del pane): `None` se è inattivo o sconosciuto.
pub fn state_color(t: &Theme, state: Option<&str>) -> Option<crate::entity::geom::Color> {
    use crate::entity::geom::hex;
    let ui = &t.ui;
    match state {
        Some("blocked") => Some(hex(ui.err)),
        Some("working") => Some(hex(ui.warn)),
        Some("done") => Some(hex(ui.ok)),
        Some("error") => Some(hex(ui.err)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn darcula_exists() {
        let t = by_name("Darcula");
        assert_eq!(t.name, "Darcula");
        assert_eq!(t.ui.bg, 0x2b2b2b);
    }

    #[test]
    fn classic_themes_exist_in_their_sections() {
        let dark = [
            "Zenburn", "Tomorrow Night", "Iceberg Dark", "Oceanic Next",
            "One Half Dark", "GitHub Dark Dimmed", "Nightfly",
        ];
        let light = ["Iceberg Light", "One Half Light", "Dracula Alucard"];
        for name in dark {
            let t = THEMES.iter().find(|t| t.name == name).expect(name);
            assert!(t.is_dark(), "{name} dovrebbe essere scuro");
        }
        for name in light {
            let t = THEMES.iter().find(|t| t.name == name).expect(name);
            assert!(!t.is_dark(), "{name} dovrebbe essere chiaro");
        }
    }

    #[test]
    fn contrast_limits() {
        assert!((contrast(0x000000, 0xffffff) - 21.0).abs() < 1e-9);
        assert!((contrast(0x123456, 0x123456) - 1.0).abs() < 1e-9);
        assert_eq!(contrast(0x000000, 0x808080), contrast(0x808080, 0x000000));
    }

    #[test]
    fn names_unique() {
        for (i, t) in THEMES.iter().enumerate() {
            for u in &THEMES[i + 1..] {
                assert!(!t.name.eq_ignore_ascii_case(u.name), "duplicato: {}", t.name);
            }
        }
    }

    #[test]
    fn readable_contrast() {
        for t in THEMES {
            let ui = &t.ui;
            assert!(contrast(ui.fg, ui.bg) >= 4.5, "fg/bg {}: {:.2}", t.name, contrast(ui.fg, ui.bg));
            assert!(contrast(ui.muted, ui.bg) >= 2.0, "muted/bg {}: {:.2}", t.name, contrast(ui.muted, ui.bg));
        }
    }

    #[test]
    fn syntax_colors_contrast_with_bg() {
        for t in THEMES {
            for (tok, color) in t.syntax.entries() {
                let c = contrast(color, t.ui.bg);
                assert!(c >= MIN_SYNTAX_CONTRAST, "sintassi {tok}/bg {}: {c:.2}", t.name);
            }
        }
    }

    #[test]
    fn panel_shades_differ_from_bg() {
        for t in THEMES {
            let ui = &t.ui;
            assert_ne!(ui.base, ui.bg, "{}", t.name);
            assert_ne!(ui.mantle, ui.bg, "{}", t.name);
            assert_ne!(ui.surface, ui.bg, "{}", t.name);
        }
    }

    #[test]
    fn dark_themes_precede_light_ones() {
        // I primi 9 sono l'ordine storico (default compreso); dal decimo in poi prima gli scuri, poi i chiari.
        let extra = &THEMES[9..];
        let first_light = extra.iter().position(|t| !t.is_dark()).unwrap_or(extra.len());
        assert!(extra[first_light..].iter().all(|t| !t.is_dark()), "tema scuro dopo uno chiaro");
        assert!(THEMES[0].is_dark());
    }

    #[test]
    fn mix_and_selection_color() {
        assert_eq!(mix(0x000000, 0xffffff, 0.0), 0x000000);
        assert_eq!(mix(0x000000, 0xffffff, 1.0), 0xffffff);
        assert_eq!(mix(0x000000, 0x204060, 0.5), 0x102030);
        for t in THEMES {
            // La selezione si distingue dallo sfondo in tutti i temi.
            assert_ne!(t.selection(), t.terminal.bg, "{}", t.name);
        }
    }

    /// La selezione del terminale si deriva dalla parte terminale del tema, non dalla UI:
    /// cambiando la UI (o il tema app) resta quella del tema del terminale.
    #[test]
    fn selection_uses_terminal_part_not_ui() {
        let app = by_name("Dracula");
        let term = by_name("Nord");
        let mut split = app.clone();
        split.terminal = term.terminal;
        assert_eq!(split.selection(), term.terminal.selection());
        assert_ne!(split.selection(), app.terminal.selection());
        let mut other_ui = by_name("GitHub Light").clone();
        other_ui.terminal = term.terminal;
        assert_eq!(other_ui.selection(), split.selection());
    }

    #[test]
    fn find_theme_by_name() {
        assert_eq!(find("Darcula").unwrap().name, "Darcula");
        assert_eq!(find("darcula").unwrap().name, "Darcula");
        assert!(find("").is_none());
        assert!(find("Tema Rimosso").is_none());
    }

    #[test]
    fn resolve_themes_inheritance_and_fallback() {
        use crate::entity::config::Config;
        // Config senza chiavi nuove: terminale ed editor seguono l'app.
        let mut c = Config::default();
        let t = resolve_themes(&c);
        assert_eq!(t.app.name, "Zinc");
        assert!(std::ptr::eq(t.terminal, t.app) && std::ptr::eq(t.editor, t.app));
        // Tema dell'app scelto: i due vuoti lo seguono.
        c.theme = "Dracula".into();
        let t = resolve_themes(&c);
        assert_eq!(t.app.name, "Dracula");
        assert!(std::ptr::eq(t.terminal, t.app) && std::ptr::eq(t.editor, t.app));
        // Tema dell'app sconosciuto: fallback attuale al predefinito, seguito da terminale/editor.
        c.theme = "non esiste".into();
        let t = resolve_themes(&c);
        assert_eq!(t.app.name, THEMES[0].name);
        assert!(std::ptr::eq(t.terminal, t.app) && std::ptr::eq(t.editor, t.app));
        // Nomi validi indipendenti.
        let mutual = Config {
            theme: "Dracula".into(),
            terminal_theme: "Nord".into(),
            editor_theme: "GitHub Light".into(),
            ..Default::default()
        };
        let t = resolve_themes(&mutual);
        assert_eq!(
            (t.app.name, t.terminal.name, t.editor.name),
            ("Dracula", "Nord", "GitHub Light")
        );
        // Sconosciuti costruiti a mano (saltando la lettura): ereditano comunque l'app.
        let unknown = Config {
            theme: "Dracula".into(),
            terminal_theme: "Rimosso".into(),
            editor_theme: "klingon".into(),
            ..Default::default()
        };
        let t = resolve_themes(&unknown);
        assert!(std::ptr::eq(t.terminal, t.app) && std::ptr::eq(t.editor, t.app));
        // Solo il terminale personalizzato: l'editor segue l'app.
        let terminal_only = Config {
            terminal_theme: "Nord".into(),
            editor_theme: String::new(),
            ..mutual.clone()
        };
        let t = resolve_themes(&terminal_only);
        assert_eq!(t.terminal.name, "Nord");
        assert!(std::ptr::eq(t.editor, t.app));
        // Solo l'editor personalizzato: il terminale segue l'app.
        let editor_only = Config { terminal_theme: String::new(), editor_theme: "Nord".into(), ..mutual };
        let t = resolve_themes(&editor_only);
        assert!(std::ptr::eq(t.terminal, t.app));
        assert_eq!(t.editor.name, "Nord");
        // Maiuscole diverse: trova il tema del catalogo.
        let cased = Config { terminal_theme: "nord".into(), ..Default::default() };
        assert_eq!(resolve_themes(&cased).terminal.name, "Nord");
    }

    /// In attesa ed errore in rosso, al lavoro in arancione, finito in verde; il resto senza colore.
    #[test]
    fn state_colors() {
        use crate::entity::geom::hex;
        let t = &THEMES[0];
        assert_eq!(state_color(t, Some("blocked")), Some(hex(t.ui.err)));
        assert_eq!(state_color(t, Some("error")), Some(hex(t.ui.err)));
        assert_eq!(state_color(t, Some("working")), Some(hex(t.ui.warn)));
        assert_eq!(state_color(t, Some("done")), Some(hex(t.ui.ok)));
        assert_eq!(state_color(t, Some("idle")), None);
        assert_eq!(state_color(t, None), None);
    }
}
