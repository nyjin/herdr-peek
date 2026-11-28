//! The page's colours and code font, from the terminal the viewer runs in.
//!
//! Colours: the viewer asks the terminal (`ansi::color_query`) for its foreground, background and 16 palette
//! colours; herdr answers with the outer terminal's. `PageTheme::from_terminal` turns the answers into the page
//! palette, with today's built-in Catppuccin Mocha / Latte for whatever is not answered. Design:
//! `docs/superpowers/specs/2026-11-18-peek-terminal-theme-and-fonts-design.md`.

use crate::base::color::{is_light, mix, parse_color, Rgb};
use crate::base::proc::output_within;

/// What the terminal answered.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TermColors {
    pub fg: Option<Rgb>,
    pub bg: Option<Rgb>,
    pub ansi: [Option<Rgb>; 16],
}

impl TermColors {
    pub fn answered(&self) -> usize {
        usize::from(self.fg.is_some()) + usize::from(self.bg.is_some()) + self.ansi.iter().flatten().count()
    }

    /// Every colour `ansi::color_query` asks for.
    pub fn complete(&self) -> bool {
        self.answered() == 18
    }
}

/// Records one OSC answer (`10;<colour>`, `11;<colour>`, `4;<n>;<colour>`); false for anything else.
pub fn take_answer(colors: &mut TermColors, osc_body: &str) -> bool {
    let Some((code, rest)) = osc_body.split_once(';') else { return false };
    let (slot, colour) = match code {
        "10" => (&mut colors.fg, rest),
        "11" => (&mut colors.bg, rest),
        "4" => {
            let Some((n, colour)) = rest.split_once(';') else { return false };
            match n.parse::<usize>() {
                Ok(n) if n < 16 => (&mut colors.ansi[n], colour),
                _ => return false,
            }
        }
        _ => return false,
    };
    match parse_color(colour) {
        Some(c) => {
            *slot = Some(c);
            true
        }
        None => false,
    }
}

/// Everything a page's look needs.
#[derive(Clone, Debug, PartialEq)]
pub struct PageTheme {
    pub dark: bool,
    /// Page background.
    pub base: Rgb,
    /// Code block background.
    pub mantle: Rgb,
    /// Inline code, borders, table lines.
    pub surface0: Rgb,
    /// The marked source line.
    pub surface1: Rgb,
    pub text: Rgb,
    /// Quotes, footnotes, the fetch line.
    pub subtext0: Rgb,
    /// Line numbers, the quote bar.
    pub overlay0: Rgb,
    /// Links and headings.
    pub blue: Rgb,
    /// Find marks: every match (translucent), the current one, and the current one's text.
    pub find: Rgb,
    pub current: Rgb,
    pub current_text: Rgb,
    /// Source highlighting; `None` uses syntect's `base16-ocean` for `dark`.
    pub syntax: Option<syntect::highlighting::Theme>,
    /// Font families put before peek's own for code and source text.
    pub code_fonts: Vec<String>,
}

impl PageTheme {
    /// Catppuccin Mocha (dark) or Latte (light), https://github.com/catppuccin/palette.
    pub fn builtin(dark: bool) -> PageTheme {
        let c = |hex: u32| Rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8);
        let [base, mantle, surface0, surface1, text, subtext0, overlay0, blue, find, current_text] = if dark {
            [0x1e1e2e, 0x181825, 0x313244, 0x45475a, 0xcdd6f4, 0xa6adc8, 0x6c7086, 0x89b4fa, 0xf9e2af, 0x11111b]
        } else {
            [0xeff1f5, 0xe6e9ef, 0xccd0da, 0xbcc0cc, 0x4c4f69, 0x6c6f85, 0x9ca0b0, 0x1e66f5, 0xdf8e1d, 0xeff1f5]
        }
        .map(c);
        PageTheme {
            dark,
            base,
            mantle,
            surface0,
            surface1,
            text,
            subtext0,
            overlay0,
            blue,
            find,
            current: find,
            current_text,
            syntax: None,
            code_fonts: Vec::new(),
        }
    }

    /// The page palette from the terminal's answers; `system_dark` decides dark or light when the background was not
    /// answered, and with neither foreground nor background the built-in palette is used whole.
    pub fn from_terminal(colors: &TermColors, system_dark: bool, code_fonts: Vec<String>) -> PageTheme {
        let dark = colors.bg.map_or(system_dark, |bg| !is_light(bg));
        let builtin = PageTheme { code_fonts, ..PageTheme::builtin(dark) };
        if colors.fg.is_none() && colors.bg.is_none() {
            return builtin;
        }
        let bg = colors.bg.unwrap_or(builtin.base);
        let fg = colors.fg.unwrap_or(builtin.text);
        let (find, current, current_text) = match colors.ansi[3] {
            Some(yellow) => (yellow, yellow, bg),
            None => (builtin.find, builtin.current, builtin.current_text),
        };
        PageTheme {
            dark,
            base: bg,
            mantle: if dark { mix(bg, Rgb(0, 0, 0), 20) } else { mix(bg, fg, 5) },
            surface0: mix(bg, fg, 12),
            surface1: mix(bg, fg, 22),
            text: fg,
            subtext0: mix(bg, fg, 78),
            overlay0: mix(bg, fg, 45),
            blue: colors.ansi[4].unwrap_or(builtin.blue),
            find,
            current,
            current_text,
            syntax: syntax_theme(colors, fg, mix(bg, fg, 45)),
            ..builtin
        }
    }
}

/// Source highlighting in the terminal's colours, in the spirit of bat's `ansi` theme but with exact RGB: `None`
/// unless palette colours 1 to 6 were all answered. `comment` is the page's `overlay0`: palette 8 is often too dark to
/// read on the background (Mocha's `#585b70` on `#1e1e2e`).
pub fn syntax_theme(colors: &TermColors, text: Rgb, comment: Rgb) -> Option<syntect::highlighting::Theme> {
    use syntect::highlighting::{Color, FontStyle, ScopeSelectors, StyleModifier, Theme, ThemeItem, ThemeSettings};
    let ansi = |n: usize| colors.ansi[n];
    let colour = |c: Rgb| Color { r: c.0, g: c.1, b: c.2, a: 0xff };
    // syntect's Rust grammar scopes `fn` and `let` as `storage.type…`: they stay with keywords, not types.
    let rows = [
        ("comment", comment, Some(FontStyle::ITALIC)),
        ("string", ansi(2)?, None),
        ("constant", ansi(3)?, None),
        ("keyword, storage", ansi(5)?, None),
        ("entity.name.function, support.function", ansi(4)?, None),
        ("entity.name.type, entity.name.class, support.type, support.class", ansi(6)?, None),
        ("entity.name.tag, invalid", ansi(1)?, None),
    ];
    let scopes = rows
        .into_iter()
        .map(|(selector, c, font_style)| ThemeItem {
            scope: selector.parse::<ScopeSelectors>().expect("a fixed selector"),
            style: StyleModifier { foreground: Some(colour(c)), background: None, font_style },
        })
        .collect();
    Some(Theme {
        name: Some("terminal".into()),
        settings: ThemeSettings { foreground: Some(colour(text)), ..ThemeSettings::default() },
        scopes,
        ..Theme::default()
    })
}

/// The `font-family` values of `ghostty +show-config` output, in order; an empty value clears the list so far, as in
/// Ghostty's configuration.
pub fn ghostty_fonts(show_config: &str) -> Vec<String> {
    let mut fonts = Vec::new();
    for line in show_config.lines() {
        let Some((key, value)) = line.split_once('=') else { continue };
        if key.trim() != "font-family" {
            continue;
        }
        let value = value.trim();
        let value = value.strip_prefix('"').and_then(|v| v.strip_suffix('"')).unwrap_or(value);
        if value.is_empty() {
            fonts.clear();
        } else {
            fonts.push(value.to_string());
        }
    }
    fonts
}

/// The `font-size` of `ghostty +show-config` output in points: the last valid one.
pub fn ghostty_font_size(show_config: &str) -> Option<f64> {
    show_config
        .lines()
        .filter_map(|l| l.split_once('='))
        .filter(|(k, _)| k.trim() == "font-size")
        .filter_map(|(_, v)| v.trim().parse::<f64>().ok())
        .filter(|v| *v > 0.0)
        .last()
}

/// The output of `ghostty +show-config` when `bin_dir` (`GHOSTTY_BIN_DIR`, which only Ghostty sets) holds its binary
/// and `term_program` names no other terminal: Ghostty, herdr (herdr 0.9.5 sets `TERM_PROGRAM=herdr` in its panes) or
/// unset. Given `limit` to answer; `None` otherwise, or when it fails or takes too long.
fn show_config(term_program: Option<&str>, bin_dir: Option<&std::path::Path>, limit: std::time::Duration) -> Option<String> {
    let dir = bin_dir?;
    if term_program.is_some_and(|p| !p.eq_ignore_ascii_case("ghostty") && !p.eq_ignore_ascii_case("herdr")) {
        return None;
    }
    match output_within(std::process::Command::new(dir.join("ghostty")).arg("+show-config"), limit) {
        Ok(out) if out.status.success() => String::from_utf8(out.stdout).ok(),
        _ => None,
    }
}

/// Ghostty's font families (`show_config`); empty when there is no answer.
pub fn fonts_from(term_program: Option<&str>, bin_dir: Option<&std::path::Path>, limit: std::time::Duration) -> Vec<String> {
    show_config(term_program, bin_dir, limit).map(|t| ghostty_fonts(&t)).unwrap_or_default()
}

/// Ghostty's font families and font size from one `ghostty +show-config` for the terminal this process runs in: herdr
/// panes carry the environment of the terminal the herdr server started in (`GHOSTTY_BIN_DIR`).
pub fn read_code_config() -> (Vec<String>, Option<f64>) {
    let program = std::env::var("TERM_PROGRAM").ok();
    let dir = std::env::var_os("GHOSTTY_BIN_DIR").map(std::path::PathBuf::from);
    match show_config(program.as_deref(), dir.as_deref(), std::time::Duration::from_secs(1)) {
        Some(t) => (ghostty_fonts(&t), ghostty_font_size(&t)),
        None => (Vec::new(), None),
    }
}

/// The CSS font list for code and source text: `families` as CSS strings, then peek's own.
pub fn css_code_fonts(families: &[String]) -> String {
    let mut css = String::new();
    for f in families {
        // `<` escaped too: the list sits in a <style> element, which a `</style>` in a name would end.
        let quoted = f.replace('\\', "\\\\").replace('"', "\\\"").replace('<', "\\3c ");
        css.push_str(&format!("\"{quoted}\", "));
    }
    css.push_str("\"JetBrains Mono\", Menlo, monospace");
    css
}

/// The viewer's colour query (`core::Viewer`'s `ask_terminal`): one at a time, numbered. Done when the fonts
/// are read and every colour is in, when the device attributes come with no colour (the terminal answers none), or
/// when its deadline is up (`finish(Some(id))`).
#[derive(Debug, Default)]
pub struct Asker {
    current: Option<Ask>,
    last: u64,
    /// The last query finished without its fonts (deadline): they are still wanted when they come.
    fonts_owed: bool,
}

#[derive(Debug)]
struct Ask {
    id: u64,
    colors: TermColors,
    attributes: bool,
    fonts: Option<Vec<String>>,
}

impl Asker {
    /// A new query's id, or `None` while one is in flight (the caller joins that one).
    pub fn start(&mut self) -> Option<u64> {
        if self.current.is_some() {
            return None;
        }
        self.last += 1;
        self.fonts_owed = false;
        self.current = Some(Ask { id: self.last, colors: TermColors::default(), attributes: false, fonts: None });
        Some(self.last)
    }

    pub fn in_flight(&self) -> bool {
        self.current.is_some()
    }

    /// An OSC answer for the query in flight; false when it is not a colour or nothing is asked.
    pub fn answer(&mut self, osc_body: &str) -> bool {
        self.current.as_mut().is_some_and(|a| take_answer(&mut a.colors, osc_body))
    }

    /// The device attributes came.
    pub fn attributes(&mut self) {
        if let Some(a) = self.current.as_mut() {
            a.attributes = true;
        }
    }

    /// Fonts read for query `id`. `Some` when that query already finished without them and is still the latest:
    /// the caller puts them into the theme it built (the read start or reload asked for, completed late).
    pub fn fonts(&mut self, id: u64, fonts: Vec<String>) -> Option<Vec<String>> {
        match self.current.as_mut() {
            Some(a) if a.id == id => {
                a.fonts = Some(fonts);
                None
            }
            None if id == self.last && self.fonts_owed => {
                self.fonts_owed = false;
                Some(fonts)
            }
            _ => None,
        }
    }

    /// The answers and fonts (`None`: not read in time) once the query in flight is done, or when `deadline` names it.
    pub fn finish(&mut self, deadline: Option<u64>) -> Option<(TermColors, Option<Vec<String>>)> {
        let a = self.current.as_ref()?;
        let done = a.fonts.is_some() && (a.colors.complete() || (a.attributes && a.colors.answered() == 0));
        if !done && deadline != Some(a.id) {
            return None;
        }
        let a = self.current.take()?;
        self.fonts_owed = a.fonts.is_none();
        Some((a.colors, a.fonts))
    }
}
