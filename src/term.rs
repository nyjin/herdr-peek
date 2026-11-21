//! Terminal side of the viewer: the pane's geometry, row 1 (the top bar, the zoom row behind its `…`, and the find
//! row), and the toast and status row on the pane's last row.
use crate::base::ansi;
use crate::base::geom::Geometry;
use crate::base::model::FindQuery;
use crate::base::text::{display_width, fit, fit_tail};

/// The pane's cells and pixels from `TIOCGWINSZ`; without pixels, 8 x 18 px cells; without a size, 80 x 24.
pub fn geometry() -> Geometry {
    let mut ws: libc::winsize = unsafe { std::mem::zeroed() };
    let ok = unsafe { libc::ioctl(libc::STDOUT_FILENO, libc::TIOCGWINSZ, &mut ws) } == 0;
    let (cols, rows) = if ok && ws.ws_col > 0 && ws.ws_row > 0 { (ws.ws_col, ws.ws_row) } else { (80, 24) };
    let (cell_w, cell_h) = if ok && ws.ws_xpixel > 0 && ws.ws_ypixel > 0 {
        (ws.ws_xpixel as u32 / cols as u32, ws.ws_ypixel as u32 / rows as u32)
    } else {
        (8, 18)
    };
    Geometry { cols, rows, cell_w: cell_w.max(1), cell_h: cell_h.max(1) }
}

/// Whether the pane reports its size in pixels yet. herdr sends it a moment after the pane starts; until then
/// `geometry` falls back to 8 x 18 px cells.
pub fn pixel_size_known() -> bool {
    let mut ws: libc::winsize = unsafe { std::mem::zeroed() };
    (unsafe { libc::ioctl(libc::STDOUT_FILENO, libc::TIOCGWINSZ, &mut ws) } == 0) && ws.ws_xpixel > 0 && ws.ws_ypixel > 0
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BarItem {
    /// The name in the tooltip.
    pub label: &'static str,
    /// The key that does the same, `""` when there is none.
    pub key: &'static str,
    /// One of `link::ACTIONS`, or a row's own: `more` (open the zoom row), `close` (leave the row),
    /// `case`, `word`, `regex`, `prev`, `next` (find row).
    pub action: &'static str,
    /// The item's symbol, `""` for a word alone.
    pub glyph: &'static str,
    /// The word after the symbol, `""` for a symbol alone.
    pub text: &'static str,
}

const fn item(label: &'static str, key: &'static str, action: &'static str, glyph: &'static str, text: &'static str) -> BarItem {
    BarItem { label, key, action, glyph, text }
}

/// The top bar's commands, left to right: `Back` first while there is a page to go back to (`can_go_back`, after
/// following a link to a file). The source button names what it switches to: `Source` while the page is rendered,
/// `View` while the source shows. Zoom and screenshot sit behind `…` (`more_items`).
pub fn bar_items(showing_source: bool, can_go_back: bool) -> Vec<BarItem> {
    let toggle = if showing_source {
        item("Show rendered", "v", "toggle", "\u{25c9}", "View")
    } else {
        item("Show source", "v", "toggle", "</>", "Source")
    };
    let back = can_go_back.then_some(item("Back", "h", "back", "\u{2190}", "Back"));
    back.into_iter()
        .chain([
            item("Reload", "r", "reload", "\u{27f3}", "Reload"),
            item("Find", "/", "find", "\u{2315}", "Find"),
            toggle,
            item("Open in browser", "o", "browser", "\u{2197}", "Browser"),
            item("More: zoom, screenshot", "", "more", "\u{2026}", "More"),
        ])
        .collect()
}

/// The row `…` opens in place of the bar: zoom out, zoom in (the percentage between them), reset, screenshot, close.
pub fn more_items() -> Vec<BarItem> {
    vec![
        item("Zoom out", "-", "zoom-out", "\u{2212}", ""),
        item("Zoom in", "+", "zoom-in", "+", ""),
        item("Reset zoom", "0", "zoom-reset", "", "Reset"),
        item("Screenshot", "s", "screenshot", "\u{2399}", "Screenshot"),
        item("Close", "Esc", "close", "\u{2715}", ""),
    ]
}

/// The find row's buttons, after the query field: the options, then previous, next and close.
pub fn find_items() -> Vec<BarItem> {
    vec![
        item("Match case", "Alt-c", "case", "Aa", ""),
        item("Whole word", "Alt-w", "word", "ab", ""),
        item("Regular expression", "Alt-r", "regex", ".*", ""),
        item("Previous match", "Shift-Enter", "prev", "\u{2191}", ""),
        item("Next match", "Enter", "next", "\u{2193}", ""),
        item("Close", "Esc", "close", "\u{2715}", ""),
    ]
}

/// "Reload (r)": an item's name and key, shown while the pointer is over it.
pub fn tooltip(item: &BarItem) -> String {
    if item.key.is_empty() {
        item.label.to_string()
    } else {
        format!("{} ({})", item.label, item.key)
    }
}

/// Symbols that common terminal fonts draw wider than their cell, so one space leaves them touching the word.
const WIDE_DRAWN: [&str; 2] = ["\u{27f3}", "\u{2315}"];

/// What an item shows, padded by a space on each side: symbol and word, or the symbol alone in a narrow pane.
fn cell(item: &BarItem, narrow: bool) -> String {
    match (item.glyph, item.text) {
        ("", text) => format!(" {text} "),
        (glyph, "") => format!(" {glyph} "),
        (glyph, _) if narrow => format!(" {glyph} "),
        (glyph, text) => {
            let gap = if WIDE_DRAWN.contains(&glyph) { "  " } else { " " };
            format!(" {glyph}{gap}{text} ")
        }
    }
}

/// `items` laid out right-aligned on a `cols`-wide row after `left` (the title, or the hovered item's tooltip),
/// one column apart, with `extra` text (not an item) standing before item `extra.0`: the row text and each item's
/// 1-based column range.
fn render_row(
    items: &[BarItem],
    left: &str,
    cols: u16,
    hover: Option<usize>,
    extra: Option<(usize, &str)>,
) -> (String, Vec<(u16, u16)>) {
    const GAP: usize = 1;
    let cols = cols as usize;
    // what stands on the right: (item index or none, text)
    let segments = |narrow: bool| -> Vec<(Option<usize>, String)> {
        let mut out = Vec::new();
        for (n, it) in items.iter().enumerate() {
            if let Some((before, e)) = extra {
                if before == n {
                    out.push((None, e.to_string()));
                }
            }
            out.push((Some(n), cell(it, narrow)));
        }
        out
    };
    let width = |segs: &[(Option<usize>, String)]| {
        segs.iter().map(|(_, t)| display_width(t)).sum::<usize>() + GAP * segs.len().saturating_sub(1)
    };
    let wide = segments(false);
    let segs = if width(&wide) + 12 > cols { segments(true) } else { wide };
    let right = width(&segs);
    let left = match hover.and_then(|h| items.get(h)) {
        Some(item) => tooltip(item),
        None => left.to_string(),
    };
    let left = fit(&left, cols.saturating_sub(right + 2));
    let mut text = format!("\x1b[1;1H\x1b[2K {left}");
    let mut col = 2 + display_width(&left);
    let start = cols.saturating_sub(right) + 1;
    text.push_str(&" ".repeat(start.saturating_sub(col)));
    col = start.max(col);
    let mut ranges = Vec::new();
    for (i, (n, seg)) in segs.iter().enumerate() {
        if i > 0 {
            text.push_str(&" ".repeat(GAP));
            col += GAP;
        }
        let w = display_width(seg);
        if n.is_some() {
            ranges.push((col as u16, (col + w - 1) as u16));
        }
        if n.is_some() && *n == hover {
            text.push_str(&format!("\x1b[7m{seg}\x1b[27m"));
        } else {
            text.push_str(seg);
        }
        col += w;
    }
    (text, ranges)
}

/// Row-1 text (with its escape sequences) and the 1-based column range `(start, end)` of each bar item, for
/// hit-testing. The title (or, while hovering, the hovered item's tooltip) sits left; the items sit right.
pub fn render_bar(title: &str, showing_source: bool, can_go_back: bool, cols: u16, hover: Option<usize>) -> (String, Vec<(u16, u16)>) {
    render_row(&bar_items(showing_source, can_go_back), title, cols, hover, None)
}

/// The row `…` opens: `more_items`, with the zoom percentage between zoom out and zoom in.
pub fn render_more(title: &str, zoom: u32, cols: u16, hover: Option<usize>) -> (String, Vec<(u16, u16)>) {
    let pct = format!("{zoom}%");
    render_row(&more_items(), title, cols, hover, Some((1, &pct)))
}

/// A toast on row `row` (the pane's last): `text` in an inverted pill in the middle, like herdr's own "copied to
/// clipboard".
pub fn render_toast(text: &str, row: u16, cols: u16) -> String {
    ansi::pill(&fit(text, (cols as usize).saturating_sub(2)), row, cols, true)
}

/// The status row: `text` in an inverted pill at the left of row `row` (the pane's last), the rest of the row
/// cleared.
pub fn render_status(text: &str, row: u16) -> String {
    ansi::pill(text, row, 0, false)
}

/// The find row: its text, the column range of each `find_items` button, and where the caret goes (`None` while
/// a tooltip fills the field).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FindRow {
    pub text: String,
    pub buttons: Vec<(u16, u16)>,
    pub caret: Option<u16>,
}

/// The find row: `⌕`, the query field (underlined; `Find` in dim when empty; the hovered button's tooltip in its
/// place while hovering), the options (inverted when on), the position (`3/22`, `No results`, `Bad regex`), and
/// previous, next and close.
pub fn render_find(q: &FindQuery, count: i64, index: i64, cols: u16, hover: Option<usize>) -> FindRow {
    let items = find_items();
    let status = match count {
        c if c < 0 => "Bad regex".to_string(),
        0 if q.text.is_empty() => String::new(),
        0 => "No results".to_string(),
        c => format!("{}/{c}", index.rem_euclid(c) + 1),
    };
    let on = |action: &str| match action {
        "case" => q.case,
        "word" => q.word,
        "regex" => q.regex,
        _ => false,
    };
    // " ⌕ " + field + " " + options (3 x 4) + " " + status (10) + " " + buttons (3 x 3)
    let cols_n = cols as usize;
    let right_w = 12 + 1 + 10 + 1 + 9;
    let field_w = cols_n.saturating_sub(3 + 1 + right_w).max(1);
    let (field, caret) = match hover.and_then(|h| items.get(h)) {
        Some(item) => (format!("\x1b[2m{}\x1b[22m", pad(&fit(&tooltip(item), field_w), field_w)), None),
        None if q.text.is_empty() => (format!("\x1b[2m{}\x1b[22m", pad(&fit("Find", field_w), field_w)), Some(4)),
        None => {
            let shown = fit_tail(&q.text, field_w.saturating_sub(1));
            let caret = 4 + display_width(&shown) as u16;
            (pad(&shown, field_w), Some(caret))
        }
    };
    let mut text = format!("\x1b[1;1H\x1b[2K \u{2315} \x1b[4m{field}\x1b[24m ");
    let mut col = 3 + field_w + 2;
    let mut buttons = Vec::new();
    for (n, item) in items.iter().enumerate() {
        if n == 3 {
            text.push_str(&format!(" {status:<10} "));
            col += 12;
        }
        let word = format!(" {} ", item.glyph);
        let w = display_width(&word);
        buttons.push((col as u16, (col + w - 1) as u16));
        let lit = on(item.action) || hover == Some(n);
        text.push_str(&if lit { format!("\x1b[7m{word}\x1b[27m") } else { word });
        col += w;
    }
    FindRow { text, buttons, caret }
}

/// `s` padded with spaces to `width` columns.
fn pad(s: &str, width: usize) -> String {
    format!("{s}{}", " ".repeat(width.saturating_sub(display_width(s))))
}
