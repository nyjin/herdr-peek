//! The viewer's terminal widgets: row 1 (the top bar, the zoom row behind its `…`, and the find row), and the toast
//! and status pills on the pane's last row.
use crate::base::ansi;
use crate::base::input::Key;
use crate::base::model::{Action, FindQuery};
use crate::base::text::{display_width, fit, fit_tail};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BarItem {
    /// The name in the tooltip.
    pub label: &'static str,
    /// The key that does the same, `""` when there is none: a character (`"h"`), or a named key (`"Esc"`, `"Enter"`,
    /// `"Shift-Enter"`, `"Alt-c"`). The viewer takes its keys from here (`key_action`).
    pub key: &'static str,
    pub action: Action,
    /// The item's symbol, `""` for a word alone.
    pub glyph: &'static str,
    /// The word after the symbol, `""` for a symbol alone.
    pub text: &'static str,
}

const fn item(
    label: &'static str,
    key: &'static str,
    action: Action,
    glyph: &'static str,
    text: &'static str,
) -> BarItem {
    BarItem { label, key, action, glyph, text }
}

/// The top bar's commands, left to right: `Back` first while there is a page to go back to (`can_go_back`, after
/// following a link to a file). The source button names what it switches to: `Source` while the page is rendered,
/// `View` while the source shows. Zoom and screenshot sit behind `…` (`more_items`).
pub fn bar_items(showing_source: bool, can_go_back: bool) -> Vec<BarItem> {
    let toggle = if showing_source {
        item("Show rendered", "v", Action::Toggle, "\u{25c9}", "View")
    } else {
        item("Show source", "v", Action::Toggle, "</>", "Source")
    };
    let back = can_go_back.then_some(item("Back", "h", Action::Back, "\u{2190}", "Back"));
    back.into_iter()
        .chain([
            item("Reload", "r", Action::Reload, "\u{27f3}", "Reload"),
            item("Find", "/", Action::Find, "\u{2315}", "Find"),
            toggle,
            item("Open in browser", "o", Action::Browser, "\u{2197}", "Browser"),
            item("More: zoom, screenshot", "", Action::More, "\u{2026}", "More"),
        ])
        .collect()
}

/// The row `…` opens in place of the bar: zoom out, zoom in (the percentage between them), reset, screenshot, close.
pub fn more_items() -> Vec<BarItem> {
    vec![
        item("Zoom out", "-", Action::ZoomOut, "\u{2212}", ""),
        item("Zoom in", "+", Action::ZoomIn, "+", ""),
        item("Reset zoom", "0", Action::ZoomReset, "", "Reset"),
        item("Screenshot", "s", Action::Screenshot, "\u{2399}", "Screenshot"),
        item("Close", "Esc", Action::Close, "\u{2715}", ""),
    ]
}

/// The find row's buttons, after the query field: the options, then previous, next and close.
pub fn find_items() -> Vec<BarItem> {
    vec![
        item("Match case", "Alt-c", Action::Case, "Aa", ""),
        item("Whole word", "Alt-w", Action::Word, "ab", ""),
        item("Regular expression", "Alt-r", Action::Regex, ".*", ""),
        item("Previous match", "Shift-Enter", Action::Prev, "\u{2191}", ""),
        item("Next match", "Enter", Action::Next, "\u{2193}", ""),
        item("Close", "Esc", Action::Close, "\u{2715}", ""),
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

/// The name a key has in an item's `key`.
fn key_name(key: &Key) -> Option<String> {
    Some(match key {
        Key::Char(c) => c.to_string(),
        Key::Alt(c) => format!("Alt-{c}"),
        Key::Esc => "Esc".into(),
        Key::Enter => "Enter".into(),
        Key::ShiftEnter => "Shift-Enter".into(),
        _ => return None,
    })
}

/// The action of the item among `items` whose key is `key`: key bindings and items have one source.
pub fn key_action(items: &[BarItem], key: &Key) -> Option<Action> {
    let name = key_name(key)?;
    items.iter().find(|i| i.key == name).map(|i| i.action)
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

/// What a row 1 shows at its left.
pub enum Left<'a> {
    /// A title, or while hovering the hovered item's tooltip. The items stand right-aligned, one column apart, as
    /// symbols alone when the row is narrow.
    Title(&'a str),
    /// The find field: `⌕` and the query (underlined; `Find` in dim when empty; the hovered item's tooltip in its
    /// place while hovering), the items right after it, and `status` (the position) before the last three of them.
    Field { text: &'a str, status: &'a str },
}

/// One row 1 to draw.
pub struct RowSpec<'a> {
    pub left: Left<'a>,
    pub items: &'a [BarItem],
    /// Text that is no item, standing before item `.0` (the zoom row's percentage).
    pub extra: Option<(usize, String)>,
    /// Whether an item is drawn inverted although the pointer is not on it (a find option that is on).
    pub lit: &'a dyn Fn(&BarItem) -> bool,
    pub hover: Option<usize>,
    pub cols: u16,
}

/// A drawn row 1: its text (with its escape sequences), the 1-based column range of each item for hit-testing, and
/// where the cursor goes (`None`: hidden).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RowOut {
    pub text: String,
    pub ranges: Vec<(u16, u16)>,
    pub caret: Option<u16>,
}

/// Every row 1: the bar, the zoom row and the find row.
pub fn render_row(spec: &RowSpec) -> RowOut {
    match spec.left {
        Left::Title(title) => title_row(spec, title),
        Left::Field { text, status } => field_row(spec, text, status),
    }
}

/// `items` laid out right-aligned on a `cols`-wide row after `title` (or the hovered item's tooltip), one column
/// apart, with `extra` text (not an item) standing before item `extra.0`.
fn title_row(spec: &RowSpec, title: &str) -> RowOut {
    const GAP: usize = 1;
    let (items, hover, cols) = (spec.items, spec.hover, spec.cols as usize);
    // what stands on the right: (item index or none, text)
    let segments = |narrow: bool| -> Vec<(Option<usize>, String)> {
        let mut out = Vec::new();
        for (n, it) in items.iter().enumerate() {
            if let Some((before, e)) = &spec.extra {
                if *before == n {
                    out.push((None, e.clone()));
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
        None => title.to_string(),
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
        let inverted = n.is_some_and(|n| hover == Some(n) || (spec.lit)(&items[n]));
        if inverted {
            text.push_str(&format!("\x1b[7m{seg}\x1b[27m"));
        } else {
            text.push_str(seg);
        }
        col += w;
    }
    RowOut { text, ranges, caret: None }
}

/// The find field, then `items` (symbols alone) right after it, with `status` (10 columns) before the last three;
/// the field takes the columns the rest leaves.
fn field_row(spec: &RowSpec, query: &str, status: &str) -> RowOut {
    let (items, hover) = (spec.items, spec.hover);
    let status_at = items.len().saturating_sub(3);
    // " ⌕ " + field + " " + the items + " " + status (10) + " "
    let right_w = items.iter().map(|i| display_width(&cell(i, true))).sum::<usize>() + 1 + 10 + 1;
    let field_w = (spec.cols as usize).saturating_sub(3 + 1 + right_w).max(1);
    let (field, caret) = match hover.and_then(|h| items.get(h)) {
        Some(item) => (format!("\x1b[2m{}\x1b[22m", pad(&fit(&tooltip(item), field_w), field_w)), None),
        None if query.is_empty() => (format!("\x1b[2m{}\x1b[22m", pad(&fit("Find", field_w), field_w)), Some(4)),
        None => {
            let shown = fit_tail(query, field_w.saturating_sub(1));
            let caret = 4 + display_width(&shown) as u16;
            (pad(&shown, field_w), Some(caret))
        }
    };
    let mut text = format!("\x1b[1;1H\x1b[2K \u{2315} \x1b[4m{field}\x1b[24m ");
    let mut col = 3 + field_w + 2;
    let mut ranges = Vec::new();
    for (n, item) in items.iter().enumerate() {
        if n == status_at {
            text.push_str(&format!(" {status:<10} "));
            col += 12;
        }
        let word = cell(item, true);
        let w = display_width(&word);
        ranges.push((col as u16, (col + w - 1) as u16));
        let lit = (spec.lit)(item) || hover == Some(n);
        text.push_str(&if lit { format!("\x1b[7m{word}\x1b[27m") } else { word });
        col += w;
    }
    RowOut { text, ranges, caret }
}

/// Row-1 text (with its escape sequences) and the 1-based column range `(start, end)` of each bar item, for
/// hit-testing. The title (or, while hovering, the hovered item's tooltip) sits left; the items sit right.
pub fn render_bar(title: &str, showing_source: bool, can_go_back: bool, cols: u16, hover: Option<usize>) -> (String, Vec<(u16, u16)>) {
    let items = bar_items(showing_source, can_go_back);
    let spec = RowSpec { left: Left::Title(title), items: &items, extra: None, lit: &|_| false, hover, cols };
    let out = render_row(&spec);
    (out.text, out.ranges)
}

/// The row `…` opens: `more_items`, with the zoom percentage between zoom out and zoom in.
pub fn render_more(title: &str, zoom: u32, cols: u16, hover: Option<usize>) -> (String, Vec<(u16, u16)>) {
    let items = more_items();
    let extra = Some((1, format!("{zoom}%")));
    let out = render_row(&RowSpec { left: Left::Title(title), items: &items, extra, lit: &|_| false, hover, cols });
    (out.text, out.ranges)
}

/// A toast on row `row` (the pane's last): `text` in an inverted pill in the middle, like herdr's own "copied to
/// clipboard".
pub fn render_toast(text: &str, row: u16, cols: u16) -> String {
    ansi::pill(&fit(text, (cols as usize).saturating_sub(2)), row, Some(cols))
}

/// The status row: `text` in an inverted pill at the left of row `row` (the pane's last), the rest of the row
/// cleared.
pub fn render_status(text: &str, row: u16) -> String {
    ansi::pill(text, row, None)
}

/// The find row: `⌕`, the query field, the options (inverted when on), the position (`3/22`, `No results`,
/// `Bad regex`), and previous, next and close (`find_items`). The caret stands after the query (`None` while a
/// tooltip fills the field).
pub fn render_find(q: &FindQuery, count: i64, index: i64, cols: u16, hover: Option<usize>) -> RowOut {
    let items = find_items();
    let status = match count {
        c if c < 0 => "Bad regex".to_string(),
        0 if q.text.is_empty() => String::new(),
        0 => "No results".to_string(),
        c => format!("{}/{c}", index.rem_euclid(c) + 1),
    };
    let lit = |i: &BarItem| q.is_on(i.action);
    let left = Left::Field { text: &q.text, status: &status };
    render_row(&RowSpec { left, items: &items, extra: None, lit: &lit, hover, cols })
}

/// `s` padded with spaces to `width` columns.
fn pad(s: &str, width: usize) -> String {
    format!("{s}{}", " ".repeat(width.saturating_sub(display_width(s))))
}
