//! Text for the terminal and for pages: widths and cutting, paths, the status row's text, escaping, times and
//! web addresses.
use peek::base::text::*;

#[test]
fn a_long_path_keeps_its_start_and_file_name() {
    let path = "/tmp/peek-501/-Users-nyjin-src-herdr-skills-peek/18b74fa6-f5db-42ec/screenshots/20261117-101500-plan.md.png";
    let short = shorten_path(path, 50);
    assert!(display_width(&short) <= 50, "{short}");
    assert!(short.starts_with("/tmp/") && short.ends_with("/20261117-101500-plan.md.png"), "{short}");
    assert!(short.contains('\u{2026}'));
    assert_eq!(shorten_path("/tmp/a.png", 50), "/tmp/a.png");
    // too narrow even for the file name: its end
    assert!(display_width(&shorten_path(path, 12)) <= 12);
}

#[test]
fn status_shows_a_file_as_its_path() {
    assert_eq!(status_text("file:///Users/me/docs/a%20b.md", 80), "/Users/me/docs/a b.md");
    let long = format!("file:///{}/notes.md", "dir".repeat(40));
    let shown = status_text(&long, 30);
    assert!(shown.ends_with("notes.md"), "{shown}");
    assert!(shown.contains('\u{2026}'), "{shown}");
    assert!(display_width(&shown) <= 30, "{shown}");
}

#[test]
fn status_shows_anchors_and_addresses_as_written() {
    assert_eq!(status_text("#install", 80), "#install");
    assert_eq!(status_text("https://example.com/a?b=c", 80), "https://example.com/a?b=c");
    let long = format!("https://example.com/{}", "x".repeat(180));
    let shown = status_text(&long, 40);
    assert!(display_width(&shown) <= 40, "{shown}");
    assert!(shown.ends_with('\u{2026}'), "{shown}");
}

#[test]
fn status_never_carries_control_characters() {
    // a link can name a file `%1b]0;x%07`: decoded, that is a terminal escape sequence
    for href in ["file:///a/%1b]0;x%07", "file:///a/b%0a%0dc", "#a\u{1b}b", "https://x/\u{7}y\u{9b}z"] {
        for width in [80, 12] {
            let shown = status_text(href, width);
            assert!(!shown.chars().any(char::is_control), "{href:?} -> {shown:?}");
            assert!(display_width(&shown) <= width, "{shown:?}");
        }
    }
    assert_eq!(status_text("#a\u{1b}b", 80), "#a\u{fffd}b");
    assert_eq!(status_text("file:///a/%1b]0;x%07", 80), "/a/\u{fffd}]0;x\u{fffd}");
}

#[test]
fn percent_decoding_never_splits_a_character() {
    // A `%` before a multi-byte character (U+AC00, a Korean syllable: three UTF-8 bytes) is no escape: it stays as
    // written instead of slicing the string inside that character. A hovered link can carry one (`file://%\u{ac00}/x`
    // comes back from the hit test as written).
    assert_eq!(percent_decode("%\u{ac00}"), "%\u{ac00}");
    assert_eq!(percent_decode("a%2"), "a%2");
    assert_eq!(percent_decode("%"), "%");
    assert_eq!(percent_decode("a%20b%2"), "a b%2");
    assert_eq!(percent_decode("%\u{ac00}%20"), "%\u{ac00} ");
    assert_eq!(status_text("file://%\u{ac00}/x", 40), "%\u{ac00}/x");
}

#[test]
fn status_never_carries_bidi_controls() {
    // U+202E (right-to-left override) would make a link to `https://a<U+202E>gpj.exe` read `https://aexe.jpg`: the
    // status row would show another destination than a click opens.
    let shown = status_text("https://a\u{202e}gpj.exe", 80);
    assert!(!shown.contains('\u{202e}'), "{shown:?}");
    assert_eq!(shown, "https://a\u{fffd}gpj.exe");
    // the other bidi format characters: marks, embeddings, overrides, isolates
    let bidi = ['\u{61c}', '\u{200e}', '\u{200f}', '\u{202a}', '\u{202b}', '\u{202c}', '\u{202d}'];
    for c in bidi.into_iter().chain(['\u{2066}', '\u{2067}', '\u{2068}', '\u{2069}']) {
        assert_eq!(status_text(&format!("#a{c}b"), 80), "#a\u{fffd}b", "{c:?}");
    }
    // decoded from a file URL as well: %E2%80%AE is U+202E
    assert_eq!(status_text("file:///a/%E2%80%AEb", 80), "/a/\u{fffd}b");
}

#[test]
fn text_take_width_matches_cut_and_fit_tail() {
    // The strings `cut`, `fit` (`cut` with `~`), `fit_tail` and `shorten_path` gave before they shared `take_width`.
    // The CJK sample is a Korean word (each syllable two columns wide) and the emoji takes one column, as
    // `display_width` counts it; both are written as escapes.
    let ascii = "hello world";
    let cjk = "\u{d55c}\u{ae00}\u{bb38}\u{c11c}";
    let emoji = "ab\u{1f600}cd";
    for (s, width, mark, want) in [
        (ascii, 5, '~', "hell~"),
        (ascii, 11, '~', "hello world"),
        (ascii, 0, '~', ""),
        (cjk, 5, '\u{2026}', "\u{d55c}\u{ae00}\u{2026}"),
        (cjk, 4, '~', "\u{d55c}~"),
        (cjk, 1, '~', "~"),
        (emoji, 4, '~', "ab\u{1f600}~"),
        (emoji, 3, '\u{2026}', "ab\u{2026}"),
    ] {
        assert_eq!(cut(s, width, mark), want, "cut({s:?}, {width})");
    }
    for (s, width, want) in [(ascii, 6, "hello~"), (cjk, 6, "\u{d55c}\u{ae00}~"), (emoji, 2, "a~")] {
        assert_eq!(fit(s, width), want, "fit({s:?}, {width})");
    }
    for (s, width, want) in [
        (ascii, 5, "\u{2026}orld"),
        (ascii, 0, ""),
        (cjk, 5, "\u{2026}\u{bb38}\u{c11c}"),
        (cjk, 4, "\u{2026}\u{c11c}"),
        (cjk, 2, "\u{2026}"),
        (emoji, 4, "\u{2026}\u{1f600}cd"),
        (emoji, 3, "\u{2026}cd"),
    ] {
        assert_eq!(fit_tail(s, width), want, "fit_tail({s:?}, {width})");
    }
    let screenshot = "/tmp/peek-501/project/session/screenshots/a.png";
    let home = "/home/\u{c0ac}\u{c6a9}\u{c790}/\u{bb38}\u{c11c}/notes.md";
    let logs = "/srv/\u{1f600}\u{1f600}data/logs/x.txt";
    for (path, width, want) in [
        (screenshot, 100, screenshot),
        (screenshot, 30, "/tmp/peek-501/project/s\u{2026}/a.png"),
        (screenshot, 12, "/tmp/\u{2026}/a.png"),
        (home, 19, "/home/\u{c0ac}\u{2026}/notes.md"),
        (home, 18, "/home/\u{c0ac}\u{2026}/notes.md"),
        (home, 16, "/home/\u{2026}/notes.md"),
        (home, 15, "/home\u{2026}/notes.md"),
        (logs, 14, "/srv/\u{1f600}\u{1f600}\u{2026}/x.txt"),
        ("/a/very-long-file-name-here.txt", 10, "\u{2026}-here.txt"),
        ("plain-name.txt", 8, "\u{2026}ame.txt"),
    ] {
        assert_eq!(shorten_path(path, width), want, "shorten_path({path:?}, {width})");
    }
    // the shared loop itself: the longest start or end within the width, never past a character that does not fit
    assert_eq!(take_width(cjk, 3, false), "\u{d55c}");
    assert_eq!(take_width(cjk, 3, true), "\u{c11c}");
    assert_eq!(take_width(emoji, 3, false), "ab\u{1f600}");
    assert_eq!(take_width(ascii, 100, true), ascii);
    assert_eq!(take_width(ascii, 0, false), "");
}

#[test]
fn esc_escapes_the_five_html_characters() {
    assert_eq!(esc("<a href=\"x\">&'"), "&lt;a href=&quot;x&quot;&gt;&amp;&#39;");
}

#[test]
fn web_addresses_are_http_and_https() {
    assert!(is_web_address("https://github.com/o/r/blob/main/README.md"));
    assert!(is_web_address("http://localhost:8080/"));
    for s in ["file:///tmp/a.md", "mailto:a@b.c", "docs/https://x", "HTTPS://x", "/tmp/a.md"] {
        assert!(!is_web_address(s), "{s}");
    }
}

#[test]
fn a_window_of_rows_keeps_the_cursor_in_view() {
    assert_eq!(rows_shown(5, 10, 3), 0..5, "all rows fit");
    assert_eq!(rows_shown(30, 10, 0), 0..10, "from the top while the cursor is there");
    assert_eq!(rows_shown(30, 10, 9), 0..10);
    assert_eq!(rows_shown(30, 10, 25), 16..26, "scrolled just enough");
    assert_eq!(rows_shown(30, 0, 25), 25..26, "the cursor's row at least");
}
