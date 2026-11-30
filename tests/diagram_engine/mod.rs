//! The diagram cases both engines run (`mac_diagrams` on WebKit, `cdp_diagrams` on headless Chrome): each builds a
//! page with `page::build_page`, loads it as the viewer does, and drives the scripts the core drives
//! (`services::diagrams`: the shim, each library, the run, the progress poll, the drawn drawings), with the real
//! pinned renderers.
//!
//! The renderers come from `$PEEK_TEST_RENDERERS`, a renderer cache (`peek diagrams --install mermaid graphviz d2
//! math` with `XDG_CACHE_HOME` set puts one at `$XDG_CACHE_HOME/peek/renderers`). Unset, or a renderer not ready
//! there, the cases are skipped with a line saying so, unless `PEEK_TESTS_REQUIRE_RENDERERS=1` (CI), where that fails.
#![allow(dead_code)]
use peek::base::model::Mode;
use peek::services::diagrams;
use peek::services::page::{self, Built, Doc, PageOptions};
use peek::services::renderers::{self, renderer, Kind, State};
use peek::services::script;
use peek::services::theme::PageTheme;
use serde_json::Value;
use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// One web view as the viewer sets it up.
pub trait Engine {
    /// Load `url`, not waiting.
    fn load(&self, url: &str);
    /// `js`'s string answer; `None` when it threw or answered no string.
    fn eval(&self, js: &str) -> Option<String>;
    /// Let the loop run for `ms`.
    fn wait(&self, ms: u64);
    /// Size the view in points.
    fn set_frame(&self, w: f64, h: f64);
}

/// The renderer cache the cases use, or `None` (skipped, saying so) when there is none with every renderer ready.
pub fn renderers(test: &str) -> Option<PathBuf> {
    let require = std::env::var("PEEK_TESTS_REQUIRE_RENDERERS").is_ok_and(|v| v == "1");
    let skip = |why: String| {
        assert!(!require, "{test}: {why}, and PEEK_TESTS_REQUIRE_RENDERERS=1");
        println!("{test}: skipped, {why}");
        None
    };
    let Some(root) = std::env::var_os("PEEK_TEST_RENDERERS").filter(|v| !v.is_empty()).map(PathBuf::from) else {
        return skip("PEEK_TEST_RENDERERS is unset".into());
    };
    for kind in Kind::ALL {
        if renderers::state(&root, renderer(kind)) != State::Ready {
            return skip(format!("the {} renderer is not ready in {}", kind.label(), root.display()));
        }
    }
    Some(root)
}

/// A folder for one case's documents and pages, and a renderer cache of its own whose renderers are links to the
/// shared ones: its drawings cache starts empty.
pub struct Fixture {
    _dir: tempfile::TempDir,
    pub dir: PathBuf,
    pub cache: PathBuf,
    marker: Cell<u64>,
}

impl Fixture {
    pub fn new(shared: &Path) -> Fixture {
        let dir = tempfile::tempdir().unwrap();
        let root = std::fs::canonicalize(dir.path()).unwrap();
        let cache = root.join("renderers");
        std::fs::create_dir_all(&cache).unwrap();
        for kind in Kind::ALL {
            std::os::unix::fs::symlink(shared.join(kind.id()), cache.join(kind.id())).unwrap();
        }
        Fixture { _dir: dir, dir: root, cache, marker: Cell::new(1000) }
    }
}

/// What one load of a page drew.
pub struct Shown {
    pub built: Built,
    /// The page's height before the drawings and after them (CSS px).
    pub before: f64,
    pub after: f64,
    /// The blocks that failed.
    pub failed: u64,
    /// The libraries evaluated.
    pub libraries: usize,
}

/// `answer` as JSON (`Null` for none).
pub fn json(answer: Option<String>) -> Value {
    answer.and_then(|s| serde_json::from_str(&s).ok()).unwrap_or(Value::Null)
}

/// `js`'s JSON answer.
pub fn ask(e: &dyn Engine, js: &str) -> Value {
    json(e.eval(js))
}

fn height(e: &dyn Engine, marker: u64) -> Option<f64> {
    script::decode::<script::ReadyReply>(e.eval(&script::ready(marker))).filter(|r| r.0).map(|r| r.1)
}

/// Write `md` as `name`, build its page (dark or light), load it, draw its diagrams as the core does, and keep the
/// drawings made in the case's drawings cache.
pub fn show(e: &dyn Engine, f: &Fixture, name: &str, md: &str, dark: bool) -> Shown {
    show_within(e, f, name, md, dark, diagrams::LIMIT_MS)
}

/// `show` with the drawings' time limit `limit_ms`.
pub fn show_within(e: &dyn Engine, f: &Fixture, name: &str, md: &str, dark: bool, limit_ms: f64) -> Shown {
    let doc = f.dir.join(name);
    std::fs::write(&doc, md).unwrap();
    let opts = PageOptions {
        theme: Arc::new(PageTheme::builtin(dark)),
        font_px: 15.0,
        mode: Mode::Rendered,
        line: None,
        renderers: Some(f.cache.clone()),
    };
    let built = page::build_page(&Doc::File(doc), &opts).unwrap();
    let marker = f.marker.get() + 1;
    f.marker.set(marker);
    let file = f.dir.join(format!("page-{marker}.html"));
    std::fs::write(&file, &built.html).unwrap();
    e.load(&page::page_url(&file, marker));
    let start = Instant::now();
    let before = loop {
        if let Some(h) = height(e, marker) {
            break h;
        }
        assert!(start.elapsed() < Duration::from_secs(20), "{name}: the page did not load");
        e.wait(10);
    };
    let (mut failed, mut libraries) = (0, 0);
    if !built.draws.is_empty() {
        assert_eq!(e.eval(diagrams::shim()).as_deref(), Some("ok"), "{name}: the shim");
        for &kind in &built.draws {
            let lib = diagrams::library(&f.cache, kind).unwrap();
            assert_eq!(e.eval(&lib).as_deref(), Some("ok"), "{name}: the {} library", kind.label());
            libraries += 1;
        }
        let run = diagrams::run_within(&built.draws, dark, limit_ms);
        assert_eq!(e.eval(&run).as_deref(), Some("ok"), "{name}: the run");
        let start = Instant::now();
        loop {
            let p = ask(e, &diagrams::progress());
            if p[0] == 0 {
                failed = p[1].as_u64().unwrap();
                break;
            }
            assert!(start.elapsed() < Duration::from_secs(25), "{name}: still drawing after 25 s: {p}");
            e.wait(5);
        }
        let drawn: Vec<(String, String, String)> = serde_json::from_value(ask(e, &diagrams::drawn())).unwrap();
        let kept: Vec<_> =
            drawn.into_iter().filter(|(k, _, _)| built.keys.contains(k)).map(|(k, _, html)| (k, html)).collect();
        renderers::cache_svgs(&f.cache, &kept).unwrap();
    }
    let after = height(e, marker).expect("the page stays loaded");
    Shown { built, before, after, failed, libraries }
}

/// The drawings on the page: `[renderer, drawn, svg count, error text]` per container.
pub fn containers(e: &dyn Engine) -> Value {
    ask(
        e,
        "JSON.stringify([...document.querySelectorAll('[data-renderer]')].map(c => [c.getAttribute('data-renderer'), \
         c.hasAttribute('data-drawn'), c.querySelectorAll('svg').length, \
         (c.querySelector('.peek-diagram-error') || {}).textContent || null]))",
    )
}

fn drawn_svgs(e: &dyn Engine) -> u64 {
    ask(e, "JSON.stringify(document.querySelectorAll('.peek-diagram[data-drawn] > svg, .peek-diagram[data-drawn] > div > svg').length)")
        .as_u64()
        .unwrap()
}

const THREE_MERMAID: &str = "# Three\n\n```mermaid\nflowchart LR\n  A[Agent edits] --> B{peek sees it}\n  B --> C[Page]\n```\n\n\
```mermaid\nsequenceDiagram\n  participant V as Viewer\n  participant W as WebView\n  V->>W: load\n  W-->>V: ready\n```\n\n\
```mermaid\nmindmap\n  root((peek))\n    Formats\n      Mermaid\n      D2\n    Engines\n      WebKit\n```\n";

pub fn mermaid_draws_three_diagrams(e: &dyn Engine, r: &Path) {
    let f = Fixture::new(r);
    let s = show(e, &f, "three.md", THREE_MERMAID, true);
    assert_eq!(s.built.draws, [Kind::Mermaid]);
    assert_eq!(s.failed, 0, "{}", containers(e));
    assert_eq!(drawn_svgs(e), 3, "{}", containers(e));
    assert!(s.after > s.before, "the page grew: {} -> {}", s.before, s.after);
}

pub fn graphviz_draws_with_wasm_allowed(e: &dyn Engine, r: &Path) {
    let f = Fixture::new(r);
    let s = show(e, &f, "dot.md", "```dot\ndigraph G { rankdir=LR; markdown -> page -> tiles; }\n```\n", true);
    assert!(s.built.html.contains("script-src 'wasm-unsafe-eval'"));
    assert_eq!(s.failed, 0, "{}", containers(e));
    assert_eq!(drawn_svgs(e), 1, "{}", containers(e));
}

pub fn d2_draws_without_a_worker(e: &dyn Engine, r: &Path) {
    let f = Fixture::new(r);
    let s = show(e, &f, "d2.md", "```d2\nviewer -> webview: eval\nwebview -> page: draws\n```\n", false);
    assert_eq!(s.failed, 0, "{}", containers(e));
    assert_eq!(drawn_svgs(e), 1, "{}", containers(e));
    let fit = ask(
        e,
        "(() => { const c = document.querySelector('.peek-diagram'); const s = c.querySelector('svg'); \
         return JSON.stringify([s.getBoundingClientRect().width, c.clientWidth, s.getBoundingClientRect().height, \
         window.innerHeight]); })()",
    );
    let n = |i: usize| fit[i].as_f64().unwrap();
    assert!(n(0) <= n(1) + 1.0, "no wider than its container: {fit}");
    assert!(n(2) <= 0.8 * n(3) + 1.0, "no taller than 80% of the view: {fit}");
    // the cached drawing, in a pane half as wide, fits it too (on a dark page's card as well)
    for dark in [false, true] {
        let wide = "```d2\ndirection: right\nagent -> file -> watcher -> viewer -> webview -> page -> tiles -> pane\n```\n";
        show(e, &f, "wide.md", wide, dark);
        e.set_frame(300.0, 600.0);
        let again = show(e, &f, "wide.md", wide, dark);
        assert!(again.built.draws.is_empty(), "from the cache");
        let fit = ask(
            e,
            "(() => { const c = document.querySelector('.peek-diagram'); const s = c.querySelector('svg'); \
             const r = s.getBoundingClientRect(), b = c.getBoundingClientRect(); \
             const v = s.viewBox.baseVal; \
             return JSON.stringify([r.left - b.left, r.right - b.left, c.clientWidth, r.width / r.height, v.width / v.height]); })()",
        );
        let n = |i: usize| fit[i].as_f64().unwrap();
        assert!(n(0) >= -1.0 && n(1) <= n(2) + 1.0, "dark {dark}: {fit}");
        // scaled, not letterboxed: the box keeps the drawing's shape
        assert!((n(3) / n(4) - 1.0).abs() < 0.03, "dark {dark}: {fit}");
        e.set_frame(800.0, 600.0);
    }
}

pub fn math_draws_with_katex_fonts(e: &dyn Engine, r: &Path) {
    let f = Fixture::new(r);
    let md = "```math\n\\int_0^1 x^2\\,dx = \\frac{1}{3}\n```\n\nInline $x^2$ and prices $5 and $10.\n";
    let s = show(e, &f, "math.md", md, true);
    assert_eq!(s.built.draws, [Kind::Math]);
    assert_eq!(s.failed, 0, "{}", containers(e));
    assert!(ask(e, "JSON.stringify(document.querySelectorAll('.katex').length)").as_u64().unwrap() >= 2);
    assert!(e.eval("document.body.textContent").unwrap().contains("prices $5 and $10."));
    // the drawing is done only once its fonts have loaded: the height is read, and the tiles captured, after them
    let loaded = "JSON.stringify([...document.fonts].some(f => f.family.replace(/\"/g, '') === 'KaTeX_Main' && \
                  f.status === 'loaded'))";
    assert_eq!(ask(e, loaded), Value::Bool(true), "KaTeX_Main loaded from file: when the drawing is done");
}

pub fn many_diagrams_meet_the_time_limit(e: &dyn Engine, r: &Path) {
    // twenty blocks and a limit too short for them: the page is done within it, every block drawn or timed out
    let f = Fixture::new(r);
    let md: String = (0..20).map(|i| format!("```mermaid\nflowchart LR\n  A{i} --> B{i} --> C{i}\n```\n\n")).collect();
    let start = Instant::now();
    let s = show_within(e, &f, "many.md", &md, true, 400.0);
    assert!(start.elapsed() < Duration::from_secs(10), "{:?}", start.elapsed());
    let c = containers(e);
    let c = c.as_array().unwrap();
    assert_eq!(c.len(), 20);
    let drawn = c.iter().filter(|x| x[1] == true).count();
    let timed_out = c.iter().filter(|x| x[3] == "renderer timed out").count();
    assert_eq!(drawn + timed_out, 20, "{c:?}");
    assert!(timed_out >= 1, "the limit was too long to test: {c:?}");
    assert_eq!(s.failed as usize, timed_out);
}

pub fn a_broken_block_does_not_stop_others(e: &dyn Engine, r: &Path) {
    let f = Fixture::new(r);
    let md = "```mermaid\nflowchart LR\n  A --> B\n```\n\n```mermaid\nthis is no diagram at all\n```\n\n\
              ```mermaid\nflowchart LR\n  C --> D\n```\n";
    let s = show(e, &f, "broken.md", md, true);
    assert_eq!(s.failed, 1, "{}", containers(e));
    assert_eq!(drawn_svgs(e), 2, "{}", containers(e));
    let c = containers(e);
    assert_eq!(c[1][1], false, "{c}");
    assert!(c[1][3].as_str().is_some_and(|t| !t.is_empty()), "the error under the code: {c}");
    assert!(e.eval("document.querySelectorAll('.peek-diagram')[1].querySelector('pre').textContent").unwrap().contains("no diagram"));
    // nothing of Mermaid's own error drawing is left outside the containers
    let stray = "JSON.stringify([...document.querySelectorAll('svg')].filter(s => !s.closest('[data-renderer]')).length)";
    assert_eq!(ask(e, stray), 0, "{}", e.eval("document.body.innerHTML.slice(-600)").unwrap_or_default());
}

pub fn page_scripts_stay_off(e: &dyn Engine, r: &Path) {
    let f = Fixture::new(r);
    let md = "<script>window.__pageRan = 1;</script>\n\n```mermaid\nflowchart LR\n  A --> B\n```\n";
    let s = show(e, &f, "script.md", md, true);
    assert_eq!(s.failed, 0);
    assert_eq!(e.eval("typeof window.__pageRan").as_deref(), Some("undefined"));
}

pub fn a_second_load_draws_from_the_cache(e: &dyn Engine, r: &Path) {
    let f = Fixture::new(r);
    let first = show(e, &f, "again.md", THREE_MERMAID, true);
    assert_eq!(first.libraries, 1);
    let svgs = drawn_svgs(e);
    let again = show(e, &f, "again.md", THREE_MERMAID, true);
    assert!(again.built.draws.is_empty(), "every block cached");
    assert_eq!(again.libraries, 0, "no library evaluated");
    assert_eq!(drawn_svgs(e), svgs);
    assert!((again.after - first.after).abs() <= 1.0, "{} vs {}", first.after, again.after);
}

pub fn a_cached_block_beside_a_new_one(e: &dyn Engine, r: &Path) {
    let f = Fixture::new(r);
    let x = "```mermaid\nflowchart LR\n  A[cached] --> B\n```\n";
    show(e, &f, "a.md", x, true);
    let s = show(e, &f, "b.md", &format!("{x}\n```mermaid\nflowchart TD\n  N[new] --> M\n```\n"), true);
    assert_eq!(s.built.draws, [Kind::Mermaid]);
    assert_eq!(s.failed, 0, "{}", containers(e));
    let ids = ask(
        e,
        "JSON.stringify([...document.querySelectorAll('.peek-diagram > svg')].map(s => \
         [s.id, !!s.querySelector('style') && s.querySelector('style').textContent.includes('#' + s.id)]))",
    );
    let ids = ids.as_array().unwrap();
    assert_eq!(ids.len(), 2, "{ids:?}");
    assert_ne!(ids[0][0], ids[1][0], "{ids:?}");
    assert!(ids.iter().all(|i| i[1] == true), "each drawing's styles are its own: {ids:?}");
}

/// Every case, by name.
pub const CASES: &[(&str, fn(&dyn Engine, &Path))] = &[
    ("mermaid_draws_three_diagrams", mermaid_draws_three_diagrams),
    ("graphviz_draws_with_wasm_allowed", graphviz_draws_with_wasm_allowed),
    ("d2_draws_without_a_worker", d2_draws_without_a_worker),
    ("math_draws_with_katex_fonts", math_draws_with_katex_fonts),
    ("a_broken_block_does_not_stop_others", a_broken_block_does_not_stop_others),
    ("page_scripts_stay_off", page_scripts_stay_off),
    ("a_second_load_draws_from_the_cache", a_second_load_draws_from_the_cache),
    ("a_cached_block_beside_a_new_one", a_cached_block_beside_a_new_one),
    ("many_diagrams_meet_the_time_limit", many_diagrams_meet_the_time_limit),
];
