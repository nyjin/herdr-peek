//! sRGB colours: read as terminals answer them, mixed, and told light from dark.

/// An sRGB colour.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rgb(pub u8, pub u8, pub u8);

impl Rgb {
    /// `#rrggbb`.
    pub fn hex(self) -> String {
        format!("#{:02x}{:02x}{:02x}", self.0, self.1, self.2)
    }
}

/// `a` moved `pct` percent of the way to `b`, per channel, rounded.
pub fn mix(a: Rgb, b: Rgb, pct: u32) -> Rgb {
    let m = |x: u8, y: u8| ((x as u32 * (100 - pct) + y as u32 * pct + 50) / 100) as u8;
    Rgb(m(a.0, b.0), m(a.1, b.1), m(a.2, b.2))
}

/// herdr's rule for a light background.
pub fn is_light(c: Rgb) -> bool {
    299 * c.0 as u32 + 587 * c.1 as u32 + 114 * c.2 as u32 >= 128_000
}

/// A colour as terminals answer it: `rgb:R/G/B` with 1 to 4 hex digits per channel, or `#rrggbb`.
pub fn parse_color(s: &str) -> Option<Rgb> {
    if let Some(hex) = s.strip_prefix('#') {
        if hex.len() != 6 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        let ch = |i: usize| u8::from_str_radix(&hex[i..i + 2], 16).ok();
        return Some(Rgb(ch(0)?, ch(2)?, ch(4)?));
    }
    let parts: Vec<&str> = s.strip_prefix("rgb:")?.split('/').collect();
    let channel = |p: &str| -> Option<u8> {
        if p.is_empty() || p.len() > 4 || !p.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        let max = (1u32 << (4 * p.len())) - 1;
        let v = u32::from_str_radix(p, 16).ok()?;
        Some(((v * 255 + max / 2) / max) as u8)
    };
    match parts[..] {
        [r, g, b] => Some(Rgb(channel(r)?, channel(g)?, channel(b)?)),
        _ => None,
    }
}
