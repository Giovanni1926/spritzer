//! Geometria e colori neutri rispetto alla piattaforma, in DIP (1/96 di pollice).
//!
//! I widget e il controllo usano solo questi tipi; l'adattatore grafico li converte nei tipi
//! del motore di disegno (Direct2D su Windows).

use libghostty_vt::style::RgbColor;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }
    pub fn cx(&self) -> f32 {
        self.x + self.w / 2.0
    }
    pub fn cy(&self) -> f32 {
        self.y + self.h / 2.0
    }
    pub fn contains(&self, px: f32, py: f32) -> bool {
        px >= self.x && px < self.x + self.w && py >= self.y && py < self.y + self.h
    }
}

/// Colore RGBA con componenti in 0..=1.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Color {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

impl Color {
    /// Lo stesso colore con opacità `a`.
    pub fn with_alpha(mut self, a: f32) -> Self {
        self.a = a;
        self
    }
}

/// Colore opaco da un colore del terminale.
pub fn rgb(c: RgbColor) -> Color {
    Color { r: c.r as f32 / 255.0, g: c.g as f32 / 255.0, b: c.b as f32 / 255.0, a: 1.0 }
}

/// Colore opaco da `0xRRGGBB` (formato dei temi).
pub fn hex(v: u32) -> Color {
    rgb(RgbColor { r: (v >> 16) as u8, g: (v >> 8) as u8, b: v as u8 })
}
