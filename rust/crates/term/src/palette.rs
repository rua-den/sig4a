//! Terminal colour palette matching the dashboard dark theme.

use alacritty_terminal::vte::ansi::{Color, Rgb};
use egui::Color32;

/// Default background (`#0a0a0a`).
pub const BG: Color32 = Color32::from_rgb(0x0a, 0x0a, 0x0a);
/// Default foreground (`#f6eee8`).
pub const FG: Color32 = Color32::from_rgb(0xf6, 0xee, 0xe8);
/// Accent (`#fab283`), used for the cursor and selection.
pub const ACCENT: Color32 = Color32::from_rgb(0xfa, 0xb2, 0x83);

/// The 16 standard ANSI colours, tuned for a dark background.
pub const ANSI16: [Color32; 16] = [
    Color32::from_rgb(0x2b, 0x2b, 0x2b), // black
    Color32::from_rgb(0xe0, 0x6c, 0x75), // red
    Color32::from_rgb(0x7f, 0xd9, 0x62), // green
    Color32::from_rgb(0xe5, 0xc0, 0x7b), // yellow
    Color32::from_rgb(0x5c, 0x9c, 0xf5), // blue
    Color32::from_rgb(0xbf, 0x7a, 0xf0), // magenta
    Color32::from_rgb(0x56, 0xb6, 0xc2), // cyan
    Color32::from_rgb(0xd4, 0xcd, 0xc8), // white
    Color32::from_rgb(0x6b, 0x64, 0x60), // bright black
    Color32::from_rgb(0xff, 0x8a, 0x8a), // bright red
    Color32::from_rgb(0x9f, 0xf0, 0x8a), // bright green
    Color32::from_rgb(0xff, 0xd9, 0x8a), // bright yellow
    Color32::from_rgb(0x82, 0xb4, 0xff), // bright blue
    Color32::from_rgb(0xd6, 0xa3, 0xff), // bright magenta
    Color32::from_rgb(0x7f, 0xd6, 0xe0), // bright cyan
    Color32::from_rgb(0xff, 0xff, 0xff), // bright white
];

/// Colour of an xterm 256-colour palette index.
pub fn indexed(i: u8) -> Color32 {
    match i {
        0..=15 => ANSI16[i as usize],
        16..=231 => {
            let n = i - 16;
            let level = |v: u8| if v == 0 { 0 } else { 55 + v * 40 };
            Color32::from_rgb(level(n / 36), level((n / 6) % 6), level(n % 6))
        }
        232..=255 => {
            let v = 8 + (i - 232) * 10;
            Color32::from_rgb(v, v, v)
        }
    }
}

/// Blends `c` towards the background (used for the DIM attribute).
pub fn dim(c: Color32) -> Color32 {
    let mix = |a: u8, b: u8| ((u16::from(a) * 2 + u16::from(b)) / 3) as u8;
    Color32::from_rgb(mix(c.r(), BG.r()), mix(c.g(), BG.g()), mix(c.b(), BG.b()))
}

/// Resolves a terminal cell colour. `bold` brightens the 8 base colours.
pub fn resolve(color: Color, bold: bool) -> Color32 {
    match color {
        Color::Spec(Rgb { r, g, b }) => Color32::from_rgb(r, g, b),
        Color::Indexed(i) if i < 8 && bold => ANSI16[i as usize + 8],
        Color::Indexed(i) => indexed(i),
        Color::Named(n) => match n as usize {
            i @ 0..=7 if bold => ANSI16[i + 8],
            i @ 0..=15 => ANSI16[i],
            256 | 267 => FG,
            257 => BG,
            258 => ACCENT,
            // Dim variants of the 8 base colours.
            i @ 259..=266 => dim(ANSI16[i - 259]),
            _ => dim(FG),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alacritty_terminal::vte::ansi::NamedColor;

    #[test]
    fn cube_and_gray() {
        assert_eq!(indexed(16), Color32::from_rgb(0, 0, 0));
        assert_eq!(indexed(231), Color32::from_rgb(255, 255, 255));
        assert_eq!(indexed(196), Color32::from_rgb(255, 0, 0));
        assert_eq!(indexed(232), Color32::from_rgb(8, 8, 8));
        assert_eq!(indexed(255), Color32::from_rgb(238, 238, 238));
    }

    #[test]
    fn named_defaults() {
        assert_eq!(resolve(Color::Named(NamedColor::Foreground), false), FG);
        assert_eq!(resolve(Color::Named(NamedColor::Background), false), BG);
        assert_eq!(resolve(Color::Named(NamedColor::Red), true), ANSI16[9]);
    }
}
