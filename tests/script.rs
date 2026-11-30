//! The scripts peek runs in the page. There is no browser here, so the tests read what Rust puts into each
//! script: every script with arguments has the shape `(function (a) { ... })(<JSON>)`, and the JSON is where the
//! query, flags, coordinates and marker go. What the bodies do in a page was checked by hand in a WebKit view
//! with page scripts off (the spike renderer's `eval` command); the selection script's behaviour is checked by hand
//! against the spec's copy table (plan task 8).
use peek::base::model::{Action, FindQuery, SelOp};
use peek::services::script::{
    decode, element_top, find, find_clear, hit, images_pending, ready, restore, scroll_anchor, scroll_probe,
    selection, top_source_line, width_probe, FindReply, ReadyReply, WidthReply, SKIP,
};
use peek::services::script::dom;
use serde_json::{json, Value};

/// The JSON argument of a script `(function (a) { ... })(<JSON>)`.
fn args(script: &str) -> Value {
    let at = script.find("})(").unwrap_or_else(|| panic!("no argument in {script}"));
    let json = script[at + 3..].strip_suffix(')').unwrap();
    serde_json::from_str(json).unwrap_or_else(|e| panic!("{e}: {json}"))
}

fn q(text: &str, case: bool, word: bool, regex: bool) -> FindQuery {
    FindQuery { text: text.into(), case, word, regex }
}

/// Every script is one expression whose value is `JSON.stringify(...)`.
fn assert_replies_json(script: &str) {
    assert!(script.starts_with('(') && script.ends_with(')'), "{script}");
    assert!(script.contains("JSON.stringify("), "{script}");
}

#[test]
fn find_escapes_query() {
    let s = find(&q(r#"a.b"c\d(e)*'"#, false, false, false), 0);
    assert_replies_json(&s);
    // Regex syntax in the text is escaped; quotes and backslashes survive the trip into the script.
    assert_eq!(args(&s)["src"], json!(r#"a\.b"c\\d\(e\)\*'"#));
    // the body's own marks (the shared helpers only delete them)
    assert!(s.contains("CSS.highlights.set('peek-find'") && s.contains("CSS.highlights.set('peek-cur'"), "{s}");
    assert!(s.contains("createTreeWalker"));
}

#[test]
fn find_word_and_case_flags() {
    let plain = args(&find(&q("Foo", false, false, false), 2));
    assert_eq!(plain["src"], json!("Foo"));
    assert_eq!(plain["flags"], json!("gui"), "case off: ignore case");
    assert_eq!(plain["index"], json!(2));

    let cased = args(&find(&q("Foo", true, false, false), -1));
    assert_eq!(cased["flags"], json!("gu"));
    assert_eq!(cased["index"], json!(-1), "the script normalises the index against the count");

    let word = args(&find(&q("a+b", true, true, false), 0));
    assert_eq!(word["src"], json!(r"(?<![\p{L}\p{M}\p{N}_])(?:a\+b)(?![\p{L}\p{M}\p{N}_])"));
}

#[test]
fn find_regex_flag_and_bad_regex_reply() {
    let re = find(&q(r"fo+\s(bar|baz)", false, false, true), 0);
    assert_eq!(args(&re)["src"], json!(r"fo+\s(bar|baz)"), "a regular expression is passed as written");
    let word = args(&find(&q("a|b", false, true, true), 0));
    assert_eq!(word["src"], json!(r"(?<![\p{L}\p{M}\p{N}_])(?:a|b)(?![\p{L}\p{M}\p{N}_])"));

    let bad = find(&q("(", false, false, true), 0);
    assert_eq!(args(&bad)["src"], json!("("));
    // new RegExp runs inside try; an invalid one replies [-1, 0, -1].
    assert!(bad.contains("try") && bad.contains("new RegExp(a.src, a.flags)"));
    assert!(bad.contains("[-1, 0, -1]"));

    // An empty query clears the marks and replies "no match".
    let empty = find(&q("", false, true, true), 0);
    assert_eq!(args(&empty)["src"], json!(""));
    assert!(empty.contains("[0, 0, -1]"));
}

#[test]
fn find_script_passes_no_filter_function() {
    // Chrome refuses a DOM callback into script while page scripts are off ("The provided callback is no longer
    // runnable"): the walk skips `SKIP`'s elements in its own loop
    let s = find(&q("x", false, false, false), 0);
    assert!(!s.contains("acceptNode"), "{s}");
    assert!(s.contains("createTreeWalker") && s.contains("nextSibling"), "{s}");
}

#[test]
fn find_clear_removes_marks() {
    let s = find_clear();
    assert_replies_json(&s);
    // the body calls the shared `unmark`, which deletes both marks
    assert!(s.contains("\nunmark();\n"), "{s}");
    assert!(s.contains("CSS.highlights.delete('peek-find')") && s.contains("CSS.highlights.delete('peek-cur')"));
}

#[test]
fn hit_returns_closest_anchor_href() {
    let s = hit(12.5, 40.0);
    assert_replies_json(&s);
    assert_eq!(args(&s), json!({"x": 12.5, "y": 40.0}));
    // The point is in document px: the script scrolls it into the viewport (the shared `intoView`), then tests it
    // there.
    assert!(s.contains("window.scrollTo(0, Math.max(0, y - window.innerHeight / 2)); return y - window.scrollY;"));
    assert!(s.contains("document.elementFromPoint(a.x, intoView(a.y))"));
    assert!(s.contains(".closest('a[href]')"));
    // An in-page link resolves against <base> (the document's folder), so its raw "#..." is returned instead.
    assert!(s.contains("getAttribute('href')") && s.contains("startsWith('#')"));
    assert!(s.contains("document.baseURI"));
}

#[test]
fn ready_checks_marker_and_ready_state() {
    let s = ready(7);
    assert_replies_json(&s);
    assert_eq!(args(&s), json!({"search": "?peek=7"}));
    assert_ne!(args(&ready(8)), args(&s));
    assert!(s.contains("location.search === a.search"));
    assert!(s.contains("document.readyState === 'complete'"));
    // the page's height as `docHeight` measures it (`cdp_webview` checks it in Chrome)
    assert!(s.contains("[ready, docHeight(),"), "{s}");
    // the marked source line gives the top hint
    assert!(s.contains("querySelector(DOM.hit)") && s.contains(r#""hit":"tr.hit""#), "{s}");
}

#[test]
fn restore_reemits_anchor_numbers() {
    let s = restore("[12, 0.25]");
    assert_replies_json(&s);
    assert_eq!(args(&s), json!([12, 0.25]));
    // Anything that is not an anchor reply evaluates to null and never reaches the script as code.
    for bad in ["", "alert(1)", "[1]", r#"{"a":1}"#, "[1, 2, 3]", "[-1, 0]"] {
        assert_eq!(restore(bad), "JSON.stringify(null)", "{bad}");
    }
}

#[test]
fn anchor_and_images_pending_reply_json() {
    for s in [scroll_anchor(0.0), images_pending()] {
        assert_replies_json(&s);
    }
    assert!(scroll_anchor(0.0).contains("elementFromPoint(window.innerWidth / 2, y)"));
    assert!(images_pending().contains("document.images") && images_pending().contains(".complete"));
}

#[test]
fn whole_word_and_regex_exclude_each_other_but_case_goes_with_both() {
    let mut q = FindQuery::default();
    q.toggle(Action::Word);
    q.toggle(Action::Regex);
    assert!(q.regex && !q.word);
    q.toggle(Action::Word);
    assert!(q.word && !q.regex);
    q.toggle(Action::Case);
    assert!(q.case && q.word);
    q.toggle(Action::Regex);
    assert!(q.case && q.regex && !q.word);
    q.toggle(Action::Regex);
    assert!(!q.regex && !q.word && q.case);
}

#[test]
fn selection_scripts_carry_their_arguments() {
    let points = [
        (SelOp::Press { x: 12.5, y: 40.0 }, "press"),
        (SelOp::Word { x: 3.0, y: 4.25 }, "word"),
        (SelOp::Extend { x: 99.0, y: 7.0 }, "extend"),
    ];
    for (op, name) in points {
        let s = selection(op);
        assert_replies_json(&s);
        let a = args(&s);
        assert!(a.get("top").is_none(), "{name}");
        assert_eq!(a["op"], json!(name));
        let (x, y) = match op {
            SelOp::Press { x, y } | SelOp::Word { x, y } | SelOp::Extend { x, y } => (x, y),
            _ => unreachable!(),
        };
        assert_eq!((a["x"].as_f64(), a["y"].as_f64()), (Some(x), Some(y)), "{name}");
    }
    for (op, name) in [(SelOp::Rects, "rects"), (SelOp::Text, "text"), (SelOp::Clear, "clear")] {
        let s = selection(op);
        assert_replies_json(&s);
        let a = args(&s);
        assert_eq!(a["op"], json!(name));
        assert!(a.get("top").is_none() && a.get("x").is_none() && a.get("y").is_none(), "{name}");
    }
    // Points are in document px, scrolled into the viewport (`intoView`, as `hit` does) only where a point is taken.
    let s = selection(SelOp::Rects);
    assert!(s.contains("const y = intoView(a.y)") && s.contains("caretRangeFromPoint(a.x, y)"), "{s}");
    assert!(s.contains("peekSel"), "{s}");
    assert!(!s.contains("a.top"), "{s}");
}

#[test]
fn selection_coordinates_stay_json() {
    // NaN and infinity are not JSON: they become 0 rather than null or a bare word in the script
    let s = selection(SelOp::Extend { x: f64::NAN, y: f64::NEG_INFINITY });
    assert_replies_json(&s);
    let a = args(&s);
    assert_eq!((a["x"].as_f64(), a["y"].as_f64()), (Some(0.0), Some(0.0)));
    assert!(!s.contains("NaN") && !s.contains("inf"), "{s}");
}

#[test]
fn selection_in_the_source_view_never_takes_line_numbers() {
    // Checked in a WebKit view by hand (plan task 8): what the script must hold for the source view's copy.
    let s = selection(SelOp::Text);
    // the source view's own text whenever the selection touches its table, wherever its ends lie
    assert!(s.contains("range.intersectsNode(table)"), "{s}");
    // an end on a line number stands for that line's code: its start, or its end
    assert!(s.contains("closest(DOM.num)") && s.contains("querySelector(DOM.code)"), "{s}");
    assert!(s.contains(r#""num":"td.n""#) && s.contains(r#""code":"td.c""#), "{s}");
    // below or above all text WebKit may answer with the body itself: that is the document's end or start
    assert!(s.contains("document.body") && s.contains("lastElementChild"), "{s}");
}

#[test]
fn replies_decode_from_script_json() {
    let FindReply(count, index, y) = decode(Some("[3,1,120.5]".into())).unwrap();
    assert_eq!((count, index, y), (3, 1, 120.5));
    // no reply (the script failed), garbage, or the wrong shape: nothing
    assert!(decode::<FindReply>(None).is_none());
    assert!(decode::<FindReply>(Some("garbage".into())).is_none());
    assert!(decode::<FindReply>(Some("[3, 1]".into())).is_none());
    // a script's `null` is an answer: no link under the point, no selection
    assert_eq!(decode::<Option<String>>(Some("null".into())), Some(None));
    assert_eq!(decode::<Option<String>>(Some(r#""https://x/""#.into())), Some(Some("https://x/".into())));
    let ReadyReply(ready, doc_h, top_hint) = decode(Some("[true,1200,40]".into())).unwrap();
    assert_eq!((ready, doc_h, top_hint), (true, 1200.0, 40.0));
    let WidthReply(width, height) = decode(Some("[333,4000.5]".into())).unwrap();
    assert_eq!((width, height), (333.0, 4000.5));
    assert_eq!(decode::<Vec<[f64; 4]>>(Some("[[1,2,3,4.5]]".into())), Some(vec![[1.0, 2.0, 3.0, 4.5]]));
    assert_eq!(decode::<f64>(Some("12.5".into())), Some(12.5));
}

#[test]
fn inline_scripts_take_their_values_as_json() {
    let s = element_top("a\"b");
    assert_replies_json(&s);
    assert_eq!(args(&s), json!({"id": "a\"b"}));
    assert!(s.contains("document.getElementById(a.id)"), "{s}");
    let scrolls = [
        (scroll_anchor(120.5), "scroll_anchor"),
        (scroll_probe(120.5), "scroll_probe"),
        (top_source_line(120.5), "top_source_line"),
    ];
    for (s, name) in scrolls {
        assert_replies_json(&s);
        assert_eq!(args(&s), json!({"top": 120.5}), "{name}");
        assert!(s.contains("window.scrollTo(0, a.top)"), "{name}: {s}");
    }
    assert!(scroll_anchor(0.0).contains("elementFromPoint(window.innerWidth / 2, y)"), "the anchor after the scroll");
    let line = top_source_line(0.0);
    assert!(line.contains("closest(DOM.line)") && line.contains(r#""line":"tr[id^=L]""#), "{line}");
    // a top that is no number scrolls to 0, and never reaches the script as a bare word
    assert_eq!(args(&scroll_probe(f64::NAN)), json!({"top": 0.0}));
    let w = width_probe();
    assert_replies_json(&w);
    assert!(w.contains("[window.innerWidth, docHeight()]"), "{w}");
}

#[test]
fn find_and_selection_skip_the_same_nodes() {
    // Behaviour decision 2: one list for both walks over the page's text. Find no longer matches the source view's
    // note row ("Highlighting stops at line ..."), which selection already passed over.
    // and drawn diagrams, whose text is a drawing's, not the document's
    assert_eq!(SKIP, "script, style, noscript, template, td.n, tr.note, [data-drawn]");
    assert!(SKIP.contains(&format!("td.{}, tr.{}", dom::NUM, dom::NOTE)), "the source view's own names");
    let (find_js, sel_js) = (find(&q("x", false, false, false), 0), selection(SelOp::Rects));
    for s in [&find_js, &sel_js] {
        assert_eq!(s.matches(SKIP).count(), 1, "the one list, from the helpers: {s}");
    }
    assert!(find_js.contains("n.matches(SKIP)"), "{find_js}");
    assert!(sel_js.contains("closest(SKIP)"), "{sel_js}");
    assert!(!find_js.contains("'script, style, noscript, template, td.n'") && !sel_js.contains("'td.n, tr.note'"));
}
