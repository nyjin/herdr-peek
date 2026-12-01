//! Text for the terminal and for pages: terminal widths and cutting to them, paths shortened to fit, the status row's
//! sanitised link text, percent decoding, HTML escaping, times, and web addresses.
use std::time::{SystemTime, UNIX_EPOCH};

/// Terminal columns a character takes: East Asian wide characters (Hangul, CJK, full-width forms) count two.
fn char_width(c: char) -> usize {
    match c as u32 {
        0x1100..=0x115f | 0x2e80..=0xa4cf | 0xac00..=0xd7a3 | 0xf900..=0xfaff | 0xfe30..=0xfe4f | 0xff00..=0xff60 | 0xffe0..=0xffe6 => 2,
        _ => 1,
    }
}

/// Terminal columns a string takes: East Asian wide characters (Hangul, CJK, full-width forms) count two.
pub fn display_width(s: &str) -> usize {
    s.chars().map(char_width).sum()
}

/// The longest start of `s` (its end when `from_end`) in at most `width` columns. Stops at the first character that
/// does not fit, even if a narrower one after it would.
pub fn take_width(s: &str, width: usize, from_end: bool) -> &str {
    let mut used = 0;
    if from_end {
        for (i, c) in s.char_indices().rev() {
            used += char_width(c);
            if used > width {
                return &s[i + c.len_utf8()..];
            }
        }
    } else {
        for (i, c) in s.char_indices() {
            used += char_width(c);
            if used > width {
                return &s[..i];
            }
        }
    }
    s
}

/// `s` cut to at most `width` columns, with `~` when cut.
pub fn fit(s: &str, width: usize) -> String {
    cut(s, width, '~')
}

/// `s` cut to at most `width` columns, with `mark` at the end when cut.
pub fn cut(s: &str, width: usize, mark: char) -> String {
    if display_width(s) <= width {
        return s.to_string();
    }
    let mut out = take_width(s, width.saturating_sub(1), false).to_string();
    if width > 0 {
        out.push(mark);
    }
    out
}

/// The end of `s` in at most `width` columns, with `…` in front when cut: what a text field shows of a long entry.
pub fn fit_tail(s: &str, width: usize) -> String {
    if display_width(s) <= width {
        return s.to_string();
    }
    let kept = take_width(s, width.saturating_sub(1), true);
    if width > 0 {
        format!("\u{2026}{kept}")
    } else {
        kept.to_string()
    }
}

/// `path` in at most `width` columns: whole when it fits, else its start, `…` and the file name
/// (`/tmp/peek-501/…/screenshots/a.png`), or only the file name's end when even that is too long.
pub fn shorten_path(path: &str, width: usize) -> String {
    if display_width(path) <= width {
        return path.to_string();
    }
    let (dir, file) = path.rsplit_once('/').map_or(("", path), |(d, f)| (d, f));
    let tail = format!("\u{2026}/{file}");
    let room = width.saturating_sub(display_width(&tail));
    if dir.is_empty() || room < 2 {
        return fit_tail(file, width);
    }
    format!("{}{tail}", take_width(dir, room, false))
}

/// A link's destination for the status row in at most `width` columns: a `file://` URL as the path it names
/// (decoded, `shorten_path` when too long), anything else (`#anchor`, web and mail addresses) as written, its end
/// cut with `…` when too long.
pub fn status_text(href: &str, width: usize) -> String {
    // The text comes from the page and is drawn raw: a control character (`%1b` decodes to ESC) would be a terminal
    // command, and a bidi format character (U+202E right-to-left override ...) would make the row read as another
    // destination than a click opens, so each becomes U+FFFD before anything measures or draws it.
    let hidden = |c: char| {
        c.is_control()
            || matches!(c, '\u{61c}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
    };
    let plain = |s: &str| s.chars().map(|c| if hidden(c) { '\u{fffd}' } else { c }).collect::<String>();
    match href.strip_prefix("file://") {
        Some(rest) => shorten_path(&plain(&percent_decode(rest)), width),
        None => cut(&plain(href), width, '\u{2026}'),
    }
}

/// `s` with `%XX` escapes decoded (invalid ones stay as they are).
pub fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    // the digits are read as bytes: slicing `s` after a `%` could cut a multi-byte character in two (a panic)
    let hex = |c: u8| (c as char).to_digit(16);
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let (Some(hi), Some(lo)) = (hex(b[i + 1]), hex(b[i + 2])) {
                out.push((hi * 16 + lo) as u8);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// `s` safe in HTML text and in quoted attribute values: `&`, `<`, `>`, `"` and `'` escaped.
pub fn esc(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c => out.push(c),
        }
    }
    out
}

/// `2026-11-01T10:00:00.000+0900` → `2026-11-01 10:00`.
pub fn short_time(iso: &str) -> String {
    iso.chars().take(16).collect::<String>().replace('T', " ")
}

/// Now in UTC, RFC 3339 to the second.
pub fn now() -> String {
    let secs = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs()) as i64;
    let (days, rest) = (secs.div_euclid(86_400), secs.rem_euclid(86_400));
    // Civil date from days since 1970-01-01 (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let (era, doe) = (z.div_euclid(146_097), z.rem_euclid(146_097));
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z", rest / 3600, rest % 3600 / 60, rest % 60)
}

/// Whether `s` is a web address: it starts with `http://` or `https://` (as written, lower case).
pub fn is_web_address(s: &str) -> bool {
    s.starts_with("http://") || s.starts_with("https://")
}

/// Which of `len` rows to draw in `height` rows so that row `cursor` shows: all of them when they fit, else from the
/// top until the cursor would fall below, then just enough further down to keep it on the last row.
pub fn rows_shown(len: usize, height: usize, cursor: usize) -> std::ops::Range<usize> {
    let height = height.max(1);
    if len <= height {
        return 0..len;
    }
    let start = (cursor + 1).saturating_sub(height).min(len - height);
    start..start + height
}
