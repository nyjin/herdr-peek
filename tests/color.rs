//! Colours as terminals answer them.
use peek::base::color::*;

fn rgb(hex: u32) -> Rgb {
    Rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

#[test]
fn colour_forms() {
    for s in ["rgb:cdcd/d6d6/f4f4", "rgb:cd/d6/f4", "#CDD6F4"] {
        assert_eq!(parse_color(s), Some(rgb(0xcdd6f4)), "{s}");
    }
    assert_eq!(parse_color("rgb:f/0/8"), Some(Rgb(255, 0, 136)));
    assert_eq!(parse_color("rgb:FFFF/0000/8080"), Some(Rgb(255, 0, 128)));
    for s in ["rgba:1/2/3/4", "rgb:12/34", "rgb:12/34/zz", "rgb:12345/0/0", "#12345", "nonsense", ""] {
        assert_eq!(parse_color(s), None, "{s}");
    }
}

#[test]
fn light_or_dark() {
    assert!(!is_light(rgb(0x1e1e2e)));
    assert!(!is_light(rgb(0x303446))); // Catppuccin Frappe: Ghostty's "light" theme here, a dark background
    assert!(is_light(rgb(0xeff1f5)));
}
