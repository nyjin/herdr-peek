//! The selection script's rectangles (`rects`) in real WebKit: the work grows with the selection, not with the
//! document, and the rectangles are the ones the whole-document walk found. macOS only. Like `mac_snapshot` it runs
//! without the test harness (WebKit needs the main thread's run loop) and returns at once on CI.
#[cfg(target_os = "macos")]
fn main() {
    mac::run();
}

#[cfg(not(target_os = "macos"))]
fn main() {}

#[cfg(target_os = "macos")]
mod mac {
    use objc2::MainThreadMarker;
    use objc2_foundation::{NSDate, NSDefaultRunLoopMode, NSRunLoop};
    use peek::base::model::{FindQuery, SelOp};
    use peek::base::platform::{ImageTransport, Payload, WebView};
    use peek::mac::main_loop::MacLoop;
    use peek::mac::webview::MacWebView;
    use peek::services::script;
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::time::{Duration, Instant};

    struct NoImages;
    impl ImageTransport for NoImages {
        fn stash(&self, _: u32, _: u32, _: &mut dyn FnMut(&mut [u8])) -> Result<Payload, String> {
            Err("no tiles here".into())
        }
        fn discard(&self, _: &Payload) {}
    }

    fn spin(what: &str, secs: u64, mut done: impl FnMut() -> bool) {
        let start = Instant::now();
        while !done() {
            assert!(start.elapsed() < Duration::from_secs(secs), "{what}: nothing after {secs} s");
            let until = NSDate::dateWithTimeIntervalSinceNow(0.02);
            unsafe { NSRunLoop::currentRunLoop().runMode_beforeDate(NSDefaultRunLoopMode, &until) };
        }
    }

    /// Run `js` (a string-valued expression) and wait for its answer.
    fn eval(web: &MacWebView, js: &str) -> String {
        let slot = Rc::new(RefCell::new(None::<Option<String>>));
        let s = slot.clone();
        web.eval(js, Box::new(move |a| *s.borrow_mut() = Some(a)));
        // WebKit may hold an answer until the next script runs; the viewer nudges it out the same way
        let mut last = Instant::now();
        spin(js, 60, || {
            if last.elapsed() > Duration::from_millis(100) {
                web.eval("'nudge'", Box::new(|_| {}));
                last = Instant::now();
            }
            slot.borrow().is_some()
        });
        let answer = slot.borrow_mut().take().unwrap();
        answer.unwrap_or_else(|| panic!("no answer from: {js}"))
    }

    fn open(mtm: MainThreadMarker, dir: &std::path::Path, name: &str, html: &str) -> MacWebView {
        let web = MacWebView::new(mtm, Rc::new(NoImages));
        web.set_frame(600.0, 400.0);
        let page = dir.join(name);
        std::fs::write(&page, html).unwrap();
        web.load(&format!("file://{}", page.display())).unwrap();
        spin("the page's load", 60, || eval(&web, "location.protocol + document.readyState") == "file:complete");
        web
    }

    /// The selection's range set directly: `(path, offset)` pairs are `[css selector, child index, offset]`; an
    /// element container is chosen by `child index` -1 and the offset counts its children.
    fn set_range(web: &MacWebView, start: &str, end: &str) {
        let js = format!(
            "(function(){{ try {{ const pt = (s) => {{ const [sel, i, off] = s; const e = document.querySelector(sel);
               if (i === -2) return [e.parentNode, Array.prototype.indexOf.call(e.parentNode.childNodes, e)];
               return i < 0 ? [e, off < 0 ? e.childNodes.length : off] : [e.childNodes[i], off]; }};
             const a = pt({start}), b = pt({end}); const r = new Range();
             r.setStart(a[0], a[1]); r.setEnd(b[0], b[1]);
             window.peekSel = {{ anchor: null, range: r }}; return 'ok'; }} catch (e) {{ return String(e); }} }})()"
        );
        assert_eq!(eval(web, &js), "ok");
    }

    /// The whole-document walk `rects` used before: the reference the fast walk must agree with.
    const REFERENCE: &str = r#"(function(){
      const SKIP = "script, style, noscript, template, td.n, tr.note";
      const out = [], range = window.peekSel.range;
      if (!range || range.collapsed) return JSON.stringify(out);
      const root = range.commonAncestorContainer, nodes = [];
      if (root.nodeType === 3) nodes.push(root);
      else {
        const walk = document.createTreeWalker(root, NodeFilter.SHOW_TEXT);
        for (let n = walk.nextNode(); n; n = walk.nextNode()) if (range.intersectsNode(n)) nodes.push(n);
      }
      for (const n of nodes) {
        if (n.parentElement && n.parentElement.closest(SKIP)) continue;
        const part = new Range();
        part.setStart(n, n === range.startContainer ? range.startOffset : 0);
        part.setEnd(n, n === range.endContainer ? range.endOffset : n.data.length);
        for (const r of part.getClientRects())
          if (r.width > 0 && r.height > 0) out.push([r.left + window.scrollX, r.top + window.scrollY, r.width, r.height]);
      }
      return JSON.stringify(out); })()"#;

    pub fn run() {
        if std::env::var_os("CI").is_some() {
            println!("mac_selection: skipped on CI: WebKit tests run locally");
            return;
        }
        let mtm = MainThreadMarker::new().expect("a harness-less test runs on the main thread");
        let _app = MacLoop::new(mtm);
        let dir = tempfile::tempdir().unwrap();
        same_rectangles(mtm, dir.path());
        finds_as_before(mtm, dir.path());
        finds_past_trailing_skips(mtm, dir.path());
        work_follows_selection(mtm, dir.path());
        println!("mac_selection: ok");
    }

    /// The small page: blocks, inlines, a script, a table with line numbers (`td.n`), a rule and an image.
    const SMALL: &str =
        "<html><body style='margin:8px;font:16px serif'><h1>Title</h1><p id=p>alpha <b>bold</b> beta</p>\
            <script>var x = 1;</script><ul id=u><li>one</li><li>two <i>it</i> end</li></ul>\
            <table><tr><td class=n>1</td><td class=c>code one</td></tr><tr><td class=n>2</td><td class=c>code two</td></tr></table>\
            <hr><p id=r><img src='data:image/gif;base64,R0lGODlhAQABAAAAACH5BAEKAAEALAAAAAABAAEAAAICTAEAOw==' width=20 height=20></p>\
            <p id=q>last paragraph</p></body></html>";

    /// Skipped elements that are last children: a script ending a `div` (text after the `div`) and one ending the body.
    pub const ENDS: &str = "<html><body style='margin:8px;font:16px serif'><div><p>first part</p>text in div\
        <script>var y = 2;</script></div>after the div <b>end</b><script>var z = 3;</script></body></html>";

    /// Every kind of selection end gives the rectangles the whole-document walk gave.
    fn same_rectangles(mtm: MainThreadMarker, dir: &std::path::Path) {
        let web = open(mtm, dir, "small.html", SMALL);
        // [start, end] as [selector, child index (-1: the element itself), offset]
        let cases: &[(&str, &str, &str)] = &[
            ("across blocks", r#"["h1",0,2]"#, r#"["p[id=q]",0,4]"#),
            ("inside one text node", r#"["p[id=p]",0,1]"#, r#"["p[id=p]",0,4]"#),
            ("starting in an element", r#"["body",-1,1]"#, r#"["p[id=q]",0,4]"#),
            ("ending in an element", r#"["h1",0,1]"#, r#"["ul[id=u]",-1,1]"#),
            ("ending after an element's last child", r#"["h1",0,1]"#, r#"["ul[id=u]",-1,2]"#),
            ("starting after an element's last child", r#"["ul[id=u]",-1,2]"#, r#"["p[id=q]",0,4]"#),
            ("all of body", r#"["body",-1,0]"#, r#"["body",-1,-1]"#),
            ("inside an inline", r#"["b",0,1]"#, r#"["i",0,1]"#),
            ("across the line numbers", r#"["td.c",0,2]"#, r#"["tr:nth-child(2) td.c",0,3]"#),
            ("from the end of a text node", r#"["p[id=p]",0,6]"#, r#"["p[id=q]",0,0]"#),
            ("ending before an hr", r#"["h1",0,1]"#, r#"["hr",-2,0]"#),
            ("ending in a paragraph holding only an image", r#"["h1",0,1]"#, r#"["p[id=r]",-1,0]"#),
            ("ending before a paragraph holding only an image", r#"["h1",0,1]"#, r#"["p[id=r]",-2,0]"#),
            ("starting before an hr", r#"["hr",-2,0]"#, r#"["p[id=q]",0,4]"#),
            ("starting in a paragraph holding only an image", r#"["p[id=r]",-1,0]"#, r#"["p[id=q]",0,4]"#),
            ("to the start of a text node", r#"["h1",0,0]"#, r#"["p[id=q]",0,0]"#),
        ];
        for (name, a, b) in cases {
            set_range(&web, a, b);
            let want = eval(&web, REFERENCE);
            let got = eval(&web, &script::selection(SelOp::Rects));
            assert_eq!(got, want, "{name}");
            println!("mac_selection: {name}: {} bytes of rectangles, as before", got.len());
        }
        // some of the cases must select something, or the comparison proves nothing
        set_range(&web, r#"["h1",0,2]"#, r#"["p[id=q]",0,4]"#);
        assert!(eval(&web, &script::selection(SelOp::Rects)).len() > 50);
    }

    /// `find` on the small page gives the replies the walk with a filter function gave (taken from it on this page
    /// before the walk changed): the same matches, the skipped elements (`SKIP`: the script, the line numbers)
    /// passed over with their text, the same current match and its top.
    fn finds_as_before(mtm: MainThreadMarker, dir: &std::path::Path) {
        let web = open(mtm, dir, "small-find.html", SMALL);
        let q = |text: &str| FindQuery { text: text.into(), case: false, word: false, regex: false };
        // `[count, index, y]`, as the old walk answered on this page (2026-11-29)
        let cases: &[(&str, i64, &str)] = &[
            ("code", 0, "[2,0,155]"),
            ("code", 1, "[2,1,177]"),
            ("e", 3, "[7,3,118]"),
            ("e", -1, "[7,6,177]"),
            // only in the script and the line numbers, which are skipped
            ("1", 0, "[0,0,-1]"),
            // across an inline's boundary
            ("alpha bold", 0, "[1,0,66]"),
            ("two", 1, "[2,1,177]"),
        ];
        for (text, index, want) in cases {
            let got = eval(&web, &script::find(&q(text), *index));
            println!("mac_selection: find {text:?} at {index}: {got}");
            assert_eq!(&got, want, "find {text:?} at {index}");
        }
    }

    /// `find` where a skipped element is the last child: a script at the end of a `div` with text after the `div`,
    /// and one at the end of the body. The walk climbs out of them to go on; the replies are the old walk's on this
    /// page (2026-11-29).
    fn finds_past_trailing_skips(mtm: MainThreadMarker, dir: &std::path::Path) {
        let web = open(mtm, dir, "ends.html", ENDS);
        let q = |text: &str| FindQuery { text: text.into(), case: false, word: false, regex: false };
        let cases: &[(&str, i64, &str)] = &[
            ("part", 0, "[1,0,8]"),
            // in the div, and after it: the walk went on past the div's last child, a script
            ("div", 1, "[2,1,60]"),
            ("div end", 0, "[1,0,60]"),
            // only in the scripts
            ("2", 0, "[0,0,-1]"),
            ("3", 0, "[0,0,-1]"),
        ];
        for (text, index, want) in cases {
            let got = eval(&web, &script::find(&q(text), *index));
            println!("mac_selection: find {text:?} at {index} (trailing skips): {got}");
            assert_eq!(&got, want, "find {text:?} at {index}");
        }
    }

    /// On a flat document of 20,000 paragraphs a selection across two neighbours (whose common ancestor is the body)
    /// visits a handful of nodes, not the document's.
    fn work_follows_selection(mtm: MainThreadMarker, dir: &std::path::Path) {
        let mut html = String::from("<html><body style='margin:0;font:16px serif'>");
        for i in 0..20_000 {
            html.push_str(&format!("<p>paragraph number {i} with a few words in it</p>"));
            // a rule right after the selection's end: the node past the end holds no text
            if i == 10_001 {
                html.push_str("<hr>");
            }
        }
        html.push_str("</body></html>");
        let web = open(mtm, dir, "long.html", &html);
        assert_eq!(
            eval(&web, "(function(){ window.__work = 0; for (const [P, m] of [[Range.prototype, 'intersectsNode'], \
              [Range.prototype, 'comparePoint'], [TreeWalker.prototype, 'nextNode'], [TreeWalker.prototype, 'nextSibling'], \
              [TreeWalker.prototype, 'firstChild']]) { const o = P[m]; \
              P[m] = function() { window.__work++; return o.apply(this, arguments); }; } return 'ok'; })()"),
            "ok"
        );
        set_range(&web, r#"["body > p:nth-child(10001)",0,3]"#, r#"["hr",-2,0]"#);
        let started = Instant::now();
        let rects = eval(&web, &script::selection(SelOp::Rects));
        let took = started.elapsed();
        let work: u32 = eval(&web, "String(window.__work)").parse().unwrap();
        println!("mac_selection: 20,000 paragraphs: {work} node visits, {took:?}");
        assert!(rects.len() > 20, "the selection has rectangles: {rects}");
        assert!(work < 100, "{work} node visits for a selection across two paragraphs of 20,000");
        assert!(took < Duration::from_secs(2), "{took:?} for a selection across two paragraphs");
    }
}
