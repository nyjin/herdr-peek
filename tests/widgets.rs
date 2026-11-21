//! Row 1 (the top bar, the zoom row and the find row), and the toast and status on the last row.
use peek::base::model::{Action, FindQuery};
use peek::services::widgets::*;

#[test]
fn bar_order_icons_and_words() {
    let actions: Vec<&str> = bar_items(false, false).iter().map(|i| i.action.as_str()).collect();
    assert_eq!(actions, ["reload", "find", "toggle", "browser", "more"]);
    let (text, ranges) = render_bar("plan.md", false, false, 120, None);
    assert_eq!(ranges.len(), 5);
    // ⟳ and ⌕ draw wider than their cell in common fonts: two spaces keep them off the word
    for cell in ["\u{27f3}  Reload", "\u{2315}  Find", "</> Source", "\u{2197} Browser", "\u{2026} More"] {
        assert!(text.contains(cell), "{cell} missing from {text:?}");
    }
    assert!(text.contains("plan.md") && !text.contains('%'));
    assert!(ranges.last().unwrap().1 <= 120);
    // hovering an item shows its tooltip (name and key) and marks the item
    let (hover, _) = render_bar("plan.md", false, false, 120, Some(0));
    assert!(hover.contains("Reload (r)") && hover.contains("\x1b[7m"));
}

#[test]
fn the_back_button_stands_first_only_with_somewhere_to_go_back_to() {
    // without history the bar is as it was
    assert!(bar_items(false, false).iter().all(|i| i.action != Action::Back));
    let (text, ranges) = render_bar("plan.md", false, false, 120, None);
    assert!(!text.contains("Back") && !text.contains('\u{2190}') && ranges.len() == 5);
    // after following a link: Back first, with a tooltip like the others
    let items = bar_items(false, true);
    let actions: Vec<&str> = items.iter().map(|i| i.action.as_str()).collect();
    assert_eq!(actions, ["back", "reload", "find", "toggle", "browser", "more"]);
    assert_eq!(tooltip(&items[0]), "Back (h)");
    let (text, ranges) = render_bar("plan.md", false, true, 120, None);
    assert_eq!(ranges.len(), 6);
    let back = text.find("\u{2190} Back").expect("the Back item");
    assert!(back < text.find("Reload").unwrap(), "{text:?}");
    // the hovered Back shows its tooltip
    let (hover, _) = render_bar("plan.md", false, true, 120, Some(0));
    assert!(hover.contains("Back (h)"));
    // the source view has it too
    assert_eq!(bar_items(true, true)[0].action, Action::Back);
}

#[test]
fn the_back_button_follows_the_bar_rules() {
    // one column apart, like the others
    let (_, ranges) = render_bar("plan.md", false, true, 120, None);
    let gaps: Vec<u16> = ranges.windows(2).map(|w| w[1].0 - w[0].1).collect();
    assert!(gaps.iter().all(|g| *g == 2), "{ranges:?}");
    // a narrow pane keeps the symbol without the word
    let (text, ranges) = render_bar("a-very-long-document-name-that-does-not-fit.md", false, true, 40, None);
    assert!(ranges.last().unwrap().1 <= 40, "{ranges:?}");
    assert!(text.contains('\u{2190}') && !text.contains("Back"));
}

#[test]
fn the_source_button_turns_into_view() {
    let (rendered, _) = render_bar("plan.md", false, false, 120, None);
    let (source, _) = render_bar("plan.md", true, false, 120, None);
    assert!(rendered.contains("</> Source") && !rendered.contains("View"));
    assert!(source.contains("\u{25c9} View") && !source.contains("Source"));
    let tip = |showing_source: bool| tooltip(&bar_items(showing_source, false)[2]);
    assert_eq!((tip(false).as_str(), tip(true).as_str()), ("Show source (v)", "Show rendered (v)"));
}

#[test]
fn items_stand_an_even_distance_apart() {
    for (_, ranges) in [render_bar("plan.md", false, false, 120, None), render_bar("plan.md", true, false, 120, None)] {
        let gaps: Vec<u16> = ranges.windows(2).map(|w| w[1].0 - w[0].1).collect();
        assert!(gaps.iter().all(|g| *g == 2), "{ranges:?}");
    }
}

#[test]
fn a_symbol_takes_one_column() {
    let (_, ranges) = render_bar("plan.md", false, false, 120, None);
    // " ⟳  Reload " is eleven columns although "⟳" is three bytes
    assert_eq!(ranges[0].1 - ranges[0].0 + 1, 11);
}

#[test]
fn a_narrow_bar_keeps_the_icons() {
    let (text, ranges) = render_bar("a-very-long-document-name-that-does-not-fit.md", false, false, 40, None);
    assert!(ranges.last().unwrap().1 <= 40, "{ranges:?}");
    assert!(text.contains("\u{27f3}") && !text.contains("Reload"));
}

#[test]
fn tooltips_name_the_key() {
    let items = bar_items(false, false).into_iter().chain(bar_items(true, false)).chain(more_items()).chain(find_items());
    let tips: Vec<String> = items.map(|i| tooltip(&i)).collect();
    for tip in [
        "Open in browser (o)",
        "More: zoom, screenshot",
        "Zoom in (+)",
        "Zoom out (-)",
        "Screenshot (s)",
        "Next match (Enter)",
        "Close (Esc)",
    ] {
        assert!(tips.contains(&tip.to_string()), "{tip} missing from {tips:?}");
    }
}

#[test]
fn more_row_holds_zoom_and_screenshot() {
    let (text, ranges) = render_more("plan.md", 110, 120, None);
    assert_eq!(ranges.len(), more_items().len());
    assert!(text.contains("110%") && text.contains("\u{2399} Screenshot"));
    // the percentage stands between zoom out and zoom in
    let plain = text.replace("\x1b[1;1H\x1b[2K", "");
    let between: String = plain.chars().skip(ranges[0].1 as usize).take((ranges[1].0 - ranges[0].1 - 1) as usize).collect();
    assert_eq!(between.trim(), "110%");
    assert!(ranges.last().unwrap().1 <= 120);
}

#[test]
fn find_row_shows_the_query_options_position_and_caret() {
    let q = FindQuery { text: "agent".into(), case: true, word: false, regex: true };
    let row = render_find(&q, 22, 2, 100, None);
    assert!(row.text.contains("agent") && row.text.contains("3/22"));
    // an option that is on is drawn inverted; one that is off is not
    assert!(row.text.contains("\x1b[7m Aa \x1b[27m") && row.text.contains("\x1b[7m .* \x1b[27m"));
    assert!(!row.text.contains("\x1b[7m ab \x1b[27m"));
    for glyph in ["\u{2315}", "\u{2191}", "\u{2193}", "\u{2715}"] {
        assert!(row.text.contains(glyph), "{glyph}");
    }
    assert_eq!(row.ranges.len(), find_items().len());
    for w in row.ranges.windows(2) {
        assert!(w[0].1 < w[1].0, "{:?}", row.ranges);
    }
    assert_eq!(row.ranges.last().unwrap().1, 100);
    // the caret stands right after the query: " ⌕ " is three columns, so "agent" ends at column 8
    assert_eq!(row.caret, Some(9));
    assert!(render_find(&q, 0, 0, 100, None).text.contains("No results"));
    assert!(render_find(&q, -1, 0, 100, None).text.contains("Bad regex"));
}

#[test]
fn an_empty_find_field_says_find_and_takes_the_caret() {
    let row = render_find(&FindQuery::default(), 0, 0, 80, None);
    assert!(row.text.contains("\x1b[2mFind"));
    assert_eq!(row.caret, Some(4));
}

#[test]
fn hovering_a_find_button_shows_its_tooltip_in_the_field() {
    let q = FindQuery { text: "agent".into(), ..Default::default() };
    let next = find_items().iter().position(|i| i.action == Action::Next).unwrap();
    let row = render_find(&q, 3, 0, 100, Some(next));
    assert!(row.text.contains("Next match (Enter)"));
    assert_eq!(row.caret, None);
}

#[test]
fn a_long_query_shows_its_end() {
    let q = FindQuery { text: format!("{}tail", "x".repeat(200)), ..Default::default() };
    let row = render_find(&q, 1, 0, 80, None);
    assert!(row.text.contains("\u{2026}") && row.text.contains("tail"));
    let caret = row.caret.unwrap();
    assert!(caret < row.ranges[0].0, "caret {caret} past the field: {:?}", row.ranges);
}

#[test]
fn a_toast_stands_centred_in_a_pill_on_the_last_row() {
    let row = render_toast("Screenshot saved", 24, 40);
    assert!(row.starts_with("\x1b[24;1H\x1b[2K"), "{row:?}");
    let plain = row.replace("\x1b[24;1H\x1b[2K", "");
    let lead = plain.chars().take_while(|c| *c == ' ').count();
    // " Screenshot saved " is 18 columns: (40 - 18) / 2 = 11 spaces before it
    assert_eq!(lead, 11, "{row:?}");
    assert!(row.contains("\x1b[7m Screenshot saved \x1b[27m"));
}

#[test]
fn status_pill_is_inverted_at_the_left() {
    let row = render_status("x", 24);
    assert!(row.starts_with("\x1b[24;1H\x1b[2K\x1b[7m x "), "{row:?}");
    assert!(row.ends_with("\x1b[27m"), "{row:?}");
}

/// Every row 1 the renderer draws, one line each: the bar (rendered and source view, with and without Back), the
/// zoom row and the find row (empty, a query with options on and each position, a query too long for its field), in
/// a wide and a narrow pane, with nothing and then each item hovered.
fn golden_rows() -> String {
    let mut out = String::new();
    let mut line = |label: String, text: &str, ranges: &[(u16, u16)], caret: Option<u16>| {
        out.push_str(&format!("{label}: {text:?} {ranges:?} {caret:?}\n"));
    };
    for cols in [120u16, 40] {
        for title in ["plan.md", "a-very-long-document-name-that-does-not-fit.md"] {
            for (source, back) in [(false, false), (true, false), (false, true), (true, true)] {
                for hover in std::iter::once(None).chain((0..bar_items(source, back).len()).map(Some)) {
                    let (text, ranges) = render_bar(title, source, back, cols, hover);
                    let label = format!("bar {cols} {title} source={source} back={back} hover={hover:?}");
                    line(label, &text, &ranges, None);
                }
            }
            for zoom in [50, 110, 200] {
                for hover in std::iter::once(None).chain((0..more_items().len()).map(Some)) {
                    let (text, ranges) = render_more(title, zoom, cols, hover);
                    line(format!("more {cols} {title} zoom={zoom} hover={hover:?}"), &text, &ranges, None);
                }
            }
        }
    }
    let queries = [
        (FindQuery::default(), 0, 0),
        (FindQuery { text: "agent".into(), case: true, word: false, regex: true }, 22, 2),
        (FindQuery { text: "agent".into(), case: false, word: true, regex: false }, 0, 0),
        (FindQuery { text: "(".into(), regex: true, ..Default::default() }, -1, 0),
        (FindQuery { text: format!("{}tail", "x".repeat(200)), ..Default::default() }, 3, -1),
    ];
    for cols in [100u16, 40] {
        for (q, count, index) in &queries {
            for hover in std::iter::once(None).chain((0..find_items().len()).map(Some)) {
                let row = render_find(q, *count, *index, cols, hover);
                let label = format!("find {cols} {:?} {count} {index} hover={hover:?}", q.text.len());
                line(label, &row.text, &row.ranges, row.caret);
            }
        }
    }
    out
}

#[test]
fn keys_come_from_the_items() {
    let key = |c: char| peek::base::input::Key::Char(c);
    let page: Vec<BarItem> = bar_items(false, true).into_iter().chain(more_items()).collect();
    let bound = [
        ('r', Action::Reload),
        ('v', Action::Toggle),
        ('/', Action::Find),
        ('o', Action::Browser),
        ('h', Action::Back),
        ('-', Action::ZoomOut),
        ('+', Action::ZoomIn),
        ('0', Action::ZoomReset),
        ('s', Action::Screenshot),
    ];
    for (c, action) in bound {
        assert_eq!(key_action(&page, &key(c)), Some(action), "{c}");
    }
    // the page's own keys and the choice list's digits are no item's
    for c in "qjkbgG 123456789".chars() {
        assert_eq!(key_action(&page, &key(c)), None, "{c:?}");
    }
    use peek::base::input::Key;
    assert_eq!(key_action(&page, &Key::Enter), None);
    let find = find_items();
    let named = [
        (Key::Alt('c'), Action::Case),
        (Key::Alt('w'), Action::Word),
        (Key::Alt('r'), Action::Regex),
        (Key::Enter, Action::Next),
        (Key::ShiftEnter, Action::Prev),
        (Key::Esc, Action::Close),
    ];
    for (k, action) in named {
        assert_eq!(key_action(&find, &k), Some(action), "{k:?}");
    }
    // typing goes into the query
    assert_eq!(key_action(&find, &key('x')), None);
    assert_eq!(key_action(&find, &Key::Alt('x')), None);
}

#[test]
fn golden_rows_stay_the_same() {
    // Written against the row functions before the one row renderer replaced them; the file holds their output.
    let want = include_str!("fixtures/rows.golden");
    let got = golden_rows();
    for (n, (g, w)) in got.lines().zip(want.lines()).enumerate() {
        assert_eq!(g, w, "line {}", n + 1);
    }
    assert_eq!(got.lines().count(), want.lines().count());
}
