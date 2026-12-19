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
    // ---- altri temi scuri ----
    Theme {
        name: "Catppuccin Frappé",
        bg: 0x303446, fg: 0xc6d0f5, cursor: 0xf2d5cf,
        base: 0x232634, mantle: 0x292c3c, surface: 0x414559, muted: 0x838ba7,
        accent: 0xef9f76, ok: 0xa6d189, warn: 0xe5c890, err: 0xe78284,
        ansi: [0x51576d, 0xe78284, 0xa6d189, 0xe5c890, 0x8caaee, 0xf4b8e4, 0x81c8be, 0xb5bfe2,
               0x626880, 0xe78284, 0xa6d189, 0xe5c890, 0x8caaee, 0xf4b8e4, 0x81c8be, 0xa5adce],
    },
    Theme {
        name: "Catppuccin Macchiato",
        bg: 0x24273a, fg: 0xcad3f5, cursor: 0xf4dbd6,
        base: 0x181926, mantle: 0x1e2030, surface: 0x363a4f, muted: 0x8087a2,
        accent: 0xf5a97f, ok: 0xa6da95, warn: 0xeed49f, err: 0xed8796,
        ansi: [0x494d64, 0xed8796, 0xa6da95, 0xeed49f, 0x8aadf4, 0xf5bde6, 0x8bd5ca, 0xb8c0e0,
               0x5b6078, 0xed8796, 0xa6da95, 0xeed49f, 0x8aadf4, 0xf5bde6, 0x8bd5ca, 0xa5adcb],
    },
    Theme {
        name: "Nord",
        bg: 0x2e3440, fg: 0xd8dee9, cursor: 0xd8dee9,
        base: 0x242933, mantle: 0x272c36, surface: 0x3b4252, muted: 0x7b88a1,
        accent: 0x88c0d0, ok: 0xa3be8c, warn: 0xebcb8b, err: 0xbf616a,
        ansi: [0x3b4252, 0xbf616a, 0xa3be8c, 0xebcb8b, 0x81a1c1, 0xb48ead, 0x88c0d0, 0xe5e9f0,
               0x4c566a, 0xbf616a, 0xa3be8c, 0xebcb8b, 0x81a1c1, 0xb48ead, 0x8fbcbb, 0xeceff4],
    },
    Theme {
        name: "Rosé Pine",
        bg: 0x191724, fg: 0xe0def4, cursor: 0xe0def4,
        base: 0x110f1a, mantle: 0x1f1d2e, surface: 0x26233a, muted: 0x6e6a86,
        accent: 0xebbcba, ok: 0x3e8fb0, warn: 0xf6c177, err: 0xeb6f92,
        ansi: [0x26233a, 0xeb6f92, 0x31748f, 0xf6c177, 0x9ccfd8, 0xc4a7e7, 0xebbcba, 0xe0def4,
               0x6e6a86, 0xeb6f92, 0x31748f, 0xf6c177, 0x9ccfd8, 0xc4a7e7, 0xebbcba, 0xe0def4],
    },
    Theme {
        name: "Rosé Pine Moon",
        bg: 0x232136, fg: 0xe0def4, cursor: 0xe0def4,
        base: 0x1a182b, mantle: 0x2a273f, surface: 0x393552, muted: 0x6e6a86,
        accent: 0xea9a97, ok: 0x3e8fb0, warn: 0xf6c177, err: 0xeb6f92,
        ansi: [0x393552, 0xeb6f92, 0x3e8fb0, 0xf6c177, 0x9ccfd8, 0xc4a7e7, 0xea9a97, 0xe0def4,
               0x6e6a86, 0xeb6f92, 0x3e8fb0, 0xf6c177, 0x9ccfd8, 0xc4a7e7, 0xea9a97, 0xe0def4],
    },
    Theme {
        name: "Kanagawa Wave",
        bg: 0x1f1f28, fg: 0xdcd7ba, cursor: 0xc8c093,
        base: 0x16161d, mantle: 0x1a1a22, surface: 0x2a2a37, muted: 0x727169,
        accent: 0x7e9cd8, ok: 0x98bb6c, warn: 0xe6c384, err: 0xc34043,
        ansi: [0x090618, 0xc34043, 0x76946a, 0xc0a36e, 0x7e9cd8, 0x957fb8, 0x6a9589, 0xc8c093,
               0x727169, 0xe82424, 0x98bb6c, 0xe6c384, 0x7fb4ca, 0x938aa9, 0x7aa89f, 0xdcd7ba],
    },
    Theme {
        name: "Kanagawa Dragon",
        bg: 0x181616, fg: 0xc5c9c5, cursor: 0xc8c093,
        base: 0x0d0c0c, mantle: 0x12120f, surface: 0x282727, muted: 0x737c73,
        accent: 0x8ba4b0, ok: 0x87a987, warn: 0xc4b28a, err: 0xc4746e,
        ansi: [0x0d0c0c, 0xc4746e, 0x8a9a7b, 0xc4b28a, 0x8ba4b0, 0xa292a3, 0x8ea4a2, 0xc8c093,
               0xa6a69c, 0xe46876, 0x87a987, 0xe6c384, 0x7fb4ca, 0x938aa9, 0x7aa89f, 0xc5c9c5],
    },
    Theme {
        name: "Everforest Dark",
        bg: 0x2d353b, fg: 0xd3c6aa, cursor: 0xd3c6aa,
        base: 0x232a2e, mantle: 0x272e33, surface: 0x3d484d, muted: 0x859289,
        accent: 0xe69875, ok: 0xa7c080, warn: 0xdbbc7f, err: 0xe67e80,
        ansi: [0x475258, 0xe67e80, 0xa7c080, 0xdbbc7f, 0x7fbbb3, 0xd699b6, 0x83c092, 0xd3c6aa,
               0x859289, 0xe67e80, 0xa7c080, 0xdbbc7f, 0x7fbbb3, 0xd699b6, 0x83c092, 0xd3c6aa],
    },
    Theme {
        name: "Ayu Dark",
        bg: 0x0b0e14, fg: 0xbfbdb6, cursor: 0xe6b450,
        base: 0x07090d, mantle: 0x0d1017, surface: 0x1c212b, muted: 0x6c7380,
        accent: 0xe6b450, ok: 0xaad94c, warn: 0xffb454, err: 0xf07178,
        ansi: [0x01060e, 0xea6c73, 0x91b362, 0xf9af4f, 0x53bdfa, 0xfae994, 0x90e1c6, 0xc7c7c7,
               0x686868, 0xf07178, 0xc2d94c, 0xffb454, 0x59c2ff, 0xffee99, 0x95e6cb, 0xffffff],
    },
    Theme {
        name: "Ayu Mirage",
        bg: 0x1f2430, fg: 0xcccac2, cursor: 0xffcc66,
        base: 0x171b24, mantle: 0x1c212b, surface: 0x34455a, muted: 0x707a8c,
        accent: 0xffcc66, ok: 0xd5ff80, warn: 0xffa759, err: 0xf28779,
        ansi: [0x191e2a, 0xed8274, 0xa6cc70, 0xfad07b, 0x6dcbfa, 0xcfbafa, 0x90e1c6, 0xc7c7c7,
               0x686868, 0xf28779, 0xbae67e, 0xffd580, 0x73d0ff, 0xd4bfff, 0x95e6cb, 0xffffff],
    },
    Theme {
        name: "Monokai",
        bg: 0x272822, fg: 0xf8f8f2, cursor: 0xf8f8f0,
        base: 0x1e1f1c, mantle: 0x21221d, surface: 0x3e3d32, muted: 0x8f8f80,
        accent: 0xfd971f, ok: 0xa6e22e, warn: 0xe6db74, err: 0xf92672,
        ansi: [0x272822, 0xf92672, 0xa6e22e, 0xf4bf75, 0x66d9ef, 0xae81ff, 0xa1efe4, 0xf8f8f2,
               0x75715e, 0xf92672, 0xa6e22e, 0xf4bf75, 0x66d9ef, 0xae81ff, 0xa1efe4, 0xf9f8f5],
    },
    Theme {
        name: "Monokai Pro",
        bg: 0x2d2a2e, fg: 0xfcfcfa, cursor: 0xfcfcfa,
        base: 0x19181a, mantle: 0x221f22, surface: 0x403e41, muted: 0x939293,
        accent: 0xfc9867, ok: 0xa9dc76, warn: 0xffd866, err: 0xff6188,
        ansi: [0x403e41, 0xff6188, 0xa9dc76, 0xffd866, 0xfc9867, 0xab9df2, 0x78dce8, 0xfcfcfa,
               0x727072, 0xff6188, 0xa9dc76, 0xffd866, 0xfc9867, 0xab9df2, 0x78dce8, 0xfcfcfa],
    },
    Theme {
        name: "Night Owl",
        bg: 0x011627, fg: 0xd6deeb, cursor: 0x80a4c2,
        base: 0x010e1a, mantle: 0x01111d, surface: 0x0b2942, muted: 0x637777,
        accent: 0x82aaff, ok: 0xaddb67, warn: 0xecc48d, err: 0xef5350,
        ansi: [0x011627, 0xef5350, 0x22da6e, 0xaddb67, 0x82aaff, 0xc792ea, 0x21c7a8, 0xffffff,
               0x575656, 0xef5350, 0x22da6e, 0xffeb95, 0x82aaff, 0xc792ea, 0x7fdbca, 0xffffff],
    },
    Theme {
        name: "Material Ocean",
        bg: 0x0f111a, fg: 0x8f93a2, cursor: 0xffcc00,
        base: 0x090b10, mantle: 0x0b0d14, surface: 0x1f2233, muted: 0x697098,
        accent: 0x82aaff, ok: 0xc3e88d, warn: 0xffcb6b, err: 0xf07178,
        ansi: [0x000000, 0xff5370, 0xc3e88d, 0xffcb6b, 0x82aaff, 0xc792ea, 0x89ddff, 0xffffff,
               0x464b5d, 0xff5370, 0xc3e88d, 0xffcb6b, 0x82aaff, 0xc792ea, 0x89ddff, 0xffffff],
    },
    Theme {
        name: "Palenight",
        bg: 0x292d3e, fg: 0xa6accd, cursor: 0xffcc00,
        base: 0x1b1e2b, mantle: 0x202331, surface: 0x444267, muted: 0x676e95,
        accent: 0xc792ea, ok: 0xc3e88d, warn: 0xffcb6b, err: 0xf07178,
        ansi: [0x292d3e, 0xf07178, 0xc3e88d, 0xffcb6b, 0x82aaff, 0xc792ea, 0x89ddff, 0x959dcb,
               0x676e95, 0xf07178, 0xc3e88d, 0xffcb6b, 0x82aaff, 0xc792ea, 0x89ddff, 0xffffff],
    },
    Theme {
        name: "Cobalt2",
        bg: 0x193549, fg: 0xffffff, cursor: 0xffc600,
        base: 0x15232d, mantle: 0x122738, surface: 0x1f4662, muted: 0x7f98ad,
        accent: 0xffc600, ok: 0x3ad900, warn: 0xff9d00, err: 0xff628c,
        ansi: [0x000000, 0xff0000, 0x38de21, 0xffe50a, 0x1460d2, 0xff005d, 0x00bbbb, 0xbbbbbb,
               0x555555, 0xf40e17, 0x3bd01d, 0xedc809, 0x5555ff, 0xff55ff, 0x6ae3fa, 0xffffff],
    },
    Theme {
        name: "Synthwave '84",
        bg: 0x262335, fg: 0xffffff, cursor: 0xff7edb,
        base: 0x171520, mantle: 0x1f1c2e, surface: 0x34294f, muted: 0x848bbd,
        accent: 0xff7edb, ok: 0x72f1b8, warn: 0xfede5d, err: 0xfe4450,
        ansi: [0x262335, 0xfe4450, 0x72f1b8, 0xfede5d, 0x03edf9, 0xff7edb, 0x36f9f6, 0xffffff,
               0x614d85, 0xfe4450, 0x72f1b8, 0xf97e72, 0x03edf9, 0xff7edb, 0x36f9f6, 0xffffff],
    },
    Theme {
        name: "Horizon",
        bg: 0x1c1e26, fg: 0xcbced0, cursor: 0xe95678,
        base: 0x16161c, mantle: 0x1a1c23, surface: 0x2e303e, muted: 0x6c6f93,
        accent: 0xe95678, ok: 0x29d398, warn: 0xfab795, err: 0xe95678,
        ansi: [0x1c1e26, 0xe95678, 0x29d398, 0xfab795, 0x26bbd9, 0xee64ac, 0x59e1e3, 0xd5d8da,
               0x6c6f93, 0xec6a88, 0x3fdaa4, 0xfbc3a7, 0x3fc6de, 0xf075b5, 0x6be6e6, 0xd5d8da],
    },
    Theme {
        name: "Oxocarbon",
        bg: 0x161616, fg: 0xf2f4f8, cursor: 0xf2f4f8,
        base: 0x0b0b0b, mantle: 0x121212, surface: 0x262626, muted: 0x878d96,
        accent: 0x78a9ff, ok: 0x42be65, warn: 0xffe97b, err: 0xee5396,
        ansi: [0x262626, 0xff7eb6, 0x42be65, 0xffe97b, 0x33b1ff, 0xbe95ff, 0x3ddbd9, 0xdde1e6,
               0x393939, 0xff7eb6, 0x42be65, 0xffe97b, 0x78a9ff, 0xbe95ff, 0x08bdba, 0xffffff],
    },
    Theme {
        name: "Nightfox",
        bg: 0x192330, fg: 0xcdcecf, cursor: 0xcdcecf,
        base: 0x131a24, mantle: 0x161f2b, surface: 0x29394f, muted: 0x71839b,
        accent: 0x719cd6, ok: 0x81b29a, warn: 0xdbc074, err: 0xc94f6d,
        ansi: [0x393b44, 0xc94f6d, 0x81b29a, 0xdbc074, 0x719cd6, 0x9d79d6, 0x63cdcf, 0xdfdfe0,
               0x575860, 0xd16983, 0x8ebaa4, 0xe0c989, 0x86abdc, 0xbaa1e2, 0x7ad5d6, 0xe4e4e5],
    },
    Theme {
        name: "Carbonfox",
        bg: 0x161616, fg: 0xf2f4f8, cursor: 0xf2f4f8,
        base: 0x0c0c0c, mantle: 0x101010, surface: 0x2a2a2a, muted: 0x7b7c7e,
        accent: 0x78a9ff, ok: 0x25be6a, warn: 0xf1c21b, err: 0xee5396,
        ansi: [0x282828, 0xee5396, 0x25be6a, 0x08bdba, 0x78a9ff, 0xbe95ff, 0x33b1ff, 0xdfdfe0,
               0x484848, 0xf16da6, 0x46c880, 0x2dc7c4, 0x8cb6ff, 0xc8a5ff, 0x52bdff, 0xe4e4e5],
    },
    Theme {
        name: "Tokyo Night Storm",
        bg: 0x24283b, fg: 0xc0caf5, cursor: 0xc0caf5,
        base: 0x1b1e2e, mantle: 0x1f2335, surface: 0x2f334d, muted: 0x7a82ad,
        accent: 0x7aa2f7, ok: 0x9ece6a, warn: 0xe0af68, err: 0xf7768e,
        ansi: [0x1d202f, 0xf7768e, 0x9ece6a, 0xe0af68, 0x7aa2f7, 0xbb9af7, 0x7dcfff, 0xa9b1d6,
               0x414868, 0xf7768e, 0x9ece6a, 0xe0af68, 0x7aa2f7, 0xbb9af7, 0x7dcfff, 0xc0caf5],
    },
    Theme {
        name: "Gruvbox Material",
        bg: 0x282828, fg: 0xd4be98, cursor: 0xd4be98,
        base: 0x1d2021, mantle: 0x252525, surface: 0x3c3836, muted: 0x928374,
        accent: 0xe78a4e, ok: 0xa9b665, warn: 0xd8a657, err: 0xea6962,
        ansi: [0x3c3836, 0xea6962, 0xa9b665, 0xd8a657, 0x7daea3, 0xd3869b, 0x89b482, 0xd4be98,
               0x928374, 0xea6962, 0xa9b665, 0xd8a657, 0x7daea3, 0xd3869b, 0x89b482, 0xddc7a1],
    },
    Theme {
        name: "Moonlight",
        bg: 0x222436, fg: 0xc8d3f5, cursor: 0xc8d3f5,
        base: 0x191a2a, mantle: 0x1e2030, surface: 0x2f334d, muted: 0x7a88cf,
        accent: 0x82aaff, ok: 0xc3e88d, warn: 0xffc777, err: 0xff757f,
        ansi: [0x1b1d2b, 0xff757f, 0xc3e88d, 0xffc777, 0x82aaff, 0xc099ff, 0x86e1fc, 0x828bb8,
               0x444a73, 0xff8d94, 0xc7fb6d, 0xffd8ab, 0x9ab8ff, 0xcaabff, 0xb2ebff, 0xc8d3f5],
    },
    Theme {
        name: "Vesper",
        bg: 0x101010, fg: 0xffffff, cursor: 0xffc799,
        base: 0x0a0a0a, mantle: 0x161616, surface: 0x232323, muted: 0x8b8b8b,
        accent: 0xffc799, ok: 0x99ffe4, warn: 0xffc799, err: 0xff8080,
        ansi: [0x101010, 0xf5a191, 0x90b99f, 0xe6b99d, 0xaca1cf, 0xe29eca, 0xea83a5, 0xa0a0a0,
               0x7e7e7e, 0xff8080, 0x99ffe4, 0xffc799, 0xb9aeda, 0xecaad6, 0xf591b2, 0xffffff],
    },
    Theme {
        name: "GitHub Dark",
        bg: 0x0d1117, fg: 0xe6edf3, cursor: 0x2f81f7,
        base: 0x010409, mantle: 0x161b22, surface: 0x21262d, muted: 0x8b949e,
        accent: 0x2f81f7, ok: 0x3fb950, warn: 0xd29922, err: 0xf85149,
        ansi: [0x484f58, 0xff7b72, 0x3fb950, 0xd29922, 0x58a6ff, 0xbc8cff, 0x39c5cf, 0xb1bac4,
               0x6e7681, 0xffa198, 0x56d364, 0xe3b341, 0x79c0ff, 0xd2a8ff, 0x56d4dd, 0xf0f6fc],
    },
    // ---- altri temi chiari ----
    Theme {
        name: "Solarized Light",
        bg: 0xfdf6e3, fg: 0x586e75, cursor: 0x586e75,
        base: 0xddd6c1, mantle: 0xeee8d5, surface: 0xe6dfcb, muted: 0x839496,
        accent: 0xcb4b16, ok: 0x859900, warn: 0xb58900, err: 0xdc322f,
        ansi: [0x073642, 0xdc322f, 0x859900, 0xb58900, 0x268bd2, 0xd33682, 0x2aa198, 0xeee8d5,
               0x002b36, 0xcb4b16, 0x586e75, 0x657b83, 0x839496, 0x6c71c4, 0x93a1a1, 0xfdf6e3],
    },
    Theme {
        name: "Gruvbox Light",
        bg: 0xfbf1c7, fg: 0x3c3836, cursor: 0x3c3836,
        base: 0xd5c4a1, mantle: 0xebdbb2, surface: 0xe3d3ac, muted: 0x7c6f64,
        accent: 0xaf3a03, ok: 0x79740e, warn: 0xb57614, err: 0x9d0006,
        ansi: [0xfbf1c7, 0xcc241d, 0x98971a, 0xd79921, 0x458588, 0xb16286, 0x689d6a, 0x7c6f64,
               0x928374, 0x9d0006, 0x79740e, 0xb57614, 0x076678, 0x8f3f71, 0x427b58, 0x3c3836],
    },
    Theme {
        name: "One Light",
        bg: 0xfafafa, fg: 0x383a42, cursor: 0x526fff,
        base: 0xdbdbdc, mantle: 0xf0f0f0, surface: 0xe5e5e6, muted: 0x696c77,
        accent: 0x4078f2, ok: 0x50a14f, warn: 0xc18401, err: 0xe45649,
        ansi: [0x383a42, 0xe45649, 0x50a14f, 0xc18401, 0x4078f2, 0xa626a4, 0x0184bc, 0xa0a1a7,
               0x4f525e, 0xe06c75, 0x98c379, 0xe5c07b, 0x61afef, 0xc678dd, 0x56b6c2, 0xffffff],
    },
    Theme {
        name: "Rosé Pine Dawn",
        bg: 0xfaf4ed, fg: 0x575279, cursor: 0x575279,
        base: 0xdfdad9, mantle: 0xfffaf3, surface: 0xf2e9e1, muted: 0x797593,
        accent: 0xd7827e, ok: 0x286983, warn: 0xea9d34, err: 0xb4637a,
        ansi: [0xf2e9e1, 0xb4637a, 0x286983, 0xea9d34, 0x56949f, 0x907aa9, 0xd7827e, 0x575279,
               0x9893a5, 0xb4637a, 0x286983, 0xea9d34, 0x56949f, 0x907aa9, 0xd7827e, 0x575279],
    },
    Theme {
        name: "Everforest Light",
        bg: 0xfdf6e3, fg: 0x5c6a72, cursor: 0x5c6a72,
        base: 0xe0dcc7, mantle: 0xf4f0d9, surface: 0xe6e2cc, muted: 0x829181,
        accent: 0xf57d26, ok: 0x8da101, warn: 0xdfa000, err: 0xf85552,
        ansi: [0x5c6a72, 0xf85552, 0x8da101, 0xdfa000, 0x3a94c5, 0xdf69ba, 0x35a77c, 0xdfddc8,
               0x829181, 0xf85552, 0x8da101, 0xdfa000, 0x3a94c5, 0xdf69ba, 0x35a77c, 0xfffbef],
    },
    Theme {
        name: "Ayu Light",
        bg: 0xfcfcfc, fg: 0x5c6166, cursor: 0xff9940,
        base: 0xdcdddf, mantle: 0xf3f4f5, surface: 0xe7e8e9, muted: 0x8a9199,
        accent: 0xff9940, ok: 0x86b300, warn: 0xf2ae49, err: 0xf07171,
        ansi: [0x000000, 0xea6c6d, 0x6cbf43, 0xeca944, 0x3199e1, 0x9e75c7, 0x46ba94, 0xbababa,
               0x686868, 0xf07171, 0x86b300, 0xf2ae49, 0x399ee6, 0xa37acc, 0x4cbf99, 0xd1d1d1],
    },
    Theme {
        name: "Tokyo Night Day",
        bg: 0xe1e2e7, fg: 0x3760bf, cursor: 0x3760bf,
        base: 0xc4c8da, mantle: 0xd0d5e3, surface: 0xb6bfe2, muted: 0x848cb5,
        accent: 0x2e7de9, ok: 0x587539, warn: 0x8c6c3e, err: 0xf52a65,
        ansi: [0xb4b5b9, 0xf52a65, 0x587539, 0x8c6c3e, 0x2e7de9, 0x9854f1, 0x007197, 0x6172b0,
               0xa1a6c5, 0xff4774, 0x5c8524, 0xa27629, 0x358aff, 0xa463ff, 0x007ea8, 0x3760bf],
    },
    Theme {
        name: "Night Owl Light",
        bg: 0xfbfbfb, fg: 0x403f53, cursor: 0x90a7b2,
        base: 0xd9d9d9, mantle: 0xf0f0f0, surface: 0xe0e7ea, muted: 0x989fb1,
        accent: 0x288ed7, ok: 0x08916a, warn: 0xe0af02, err: 0xde3d3b,
        ansi: [0x403f53, 0xde3d3b, 0x08916a, 0xe0af02, 0x288ed7, 0xd6438a, 0x2aa298, 0xf0f0f0,
               0x989fb1, 0xde3d3b, 0x08916a, 0xdaaa01, 0x288ed7, 0xd6438a, 0x2aa298, 0xf0f0f0],
    },
];

impl Theme {
    /// Sfondo della selezione nel terminale: il blu ANSI del tema mescolato allo sfondo
    /// (più deciso sui temi scuri, più tenue su quelli chiari), così il testo resta leggibile.
    pub fn selection(&self) -> u32 {
        let amount = if self.is_dark() { 0.40 } else { 0.25 };
        mix(self.bg, self.ansi[4], amount)
    }

    /// Tema scuro: luminanza dello sfondo sotto la metà.
    pub fn is_dark(&self) -> bool {
        let v = self.bg;
        ((v >> 16) & 0xff) * 299 + ((v >> 8) & 0xff) * 587 + (v & 0xff) * 114 < 128_000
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

pub fn by_name(name: &str) -> &'static Theme {
    THEMES.iter().find(|t| t.name.eq_ignore_ascii_case(name)).unwrap_or(&THEMES[0])
}

pub fn index_of(name: &str) -> usize {
    THEMES.iter().position(|t| t.name.eq_ignore_ascii_case(name)).unwrap_or(0)
}

/// Colore dello stato di un agente (pallino, bordo del pane): `None` se è inattivo o sconosciuto.
pub fn state_color(t: &Theme, state: Option<&str>) -> Option<crate::entity::geom::Color> {
    use crate::entity::geom::hex;
    match state {
        Some("blocked") => Some(hex(t.err)),
        Some("working") => Some(hex(t.warn)),
        Some("done") => Some(hex(t.ok)),
        Some("error") => Some(hex(t.err)),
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
        assert_eq!(t.bg, 0x2b2b2b);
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
            assert!(contrast(t.fg, t.bg) >= 4.5, "fg/bg {}: {:.2}", t.name, contrast(t.fg, t.bg));
            assert!(contrast(t.muted, t.bg) >= 2.0, "muted/bg {}: {:.2}", t.name, contrast(t.muted, t.bg));
        }
    }

    #[test]
    fn panel_shades_differ_from_bg() {
        for t in THEMES {
            assert_ne!(t.base, t.bg, "{}", t.name);
            assert_ne!(t.mantle, t.bg, "{}", t.name);
            assert_ne!(t.surface, t.bg, "{}", t.name);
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
            assert_ne!(t.selection(), t.bg, "{}", t.name);
        }
    }

    /// In attesa ed errore in rosso, al lavoro in arancione, finito in verde; il resto senza colore.
    #[test]
    fn state_colors() {
        use crate::entity::geom::hex;
        let t = &THEMES[0];
        assert_eq!(state_color(t, Some("blocked")), Some(hex(t.err)));
        assert_eq!(state_color(t, Some("error")), Some(hex(t.err)));
        assert_eq!(state_color(t, Some("working")), Some(hex(t.warn)));
        assert_eq!(state_color(t, Some("done")), Some(hex(t.ok)));
        assert_eq!(state_color(t, Some("idle")), None);
        assert_eq!(state_color(t, None), None);
    }
}
