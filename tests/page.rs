//! The page the viewer loads: template (theme, font size, CSP, find styles), markdown, source, images, HTML files,
//! URLs. Files are written to temporary folders so every path in an assertion is known.
mod common;

use common::write_file;
use peek::base::model::Mode;
use peek::services::page::{browser_page, build, build_capped, build_page, page_url, Built, Doc, PageOptions};
use peek::services::renderers::{cache_svgs, renderer, svg_key, Kind};
use peek::services::theme::{take_answer, PageTheme, TermColors};
use std::path::Path;
use std::sync::Arc;

const CSP: &str = "default-src 'none'; img-src * data: file:; style-src 'unsafe-inline'; font-src data: file:";

fn opts(dark: bool, mode: Mode, line: Option<u32>) -> PageOptions {
    PageOptions { theme: Arc::new(PageTheme::builtin(dark)), font_px: 15.0, mode, line, renderers: None }
}

fn rendered() -> PageOptions {
    opts(true, Mode::Rendered, None)
}

fn page_of(path: &Path, o: &PageOptions) -> String {
    build(&Doc::File(path.to_path_buf()), o).unwrap()
}

/// The page's text without tags (highlighting splits a line into one span per token).
fn text_of(page: &str) -> String {
    regex::Regex::new("<[^>]*>").unwrap().replace_all(page, "").into_owned()
}

/// `file://` URL of a folder whose path needs no percent-encoding (temporary folders), with a trailing slash.
fn folder_url(dir: &Path) -> String {
    let s = dir.to_str().unwrap();
    assert!(s.bytes().all(|b| b.is_ascii_alphanumeric() || b"/-._~".contains(&b)), "{s} needs encoding");
    format!("file://{s}/")
}

#[test]
fn markdown_page_has_csp_and_no_script_tag_of_ours() {
    let t = tempfile::tempdir().unwrap();
    let page = page_of(&write_file(t.path(), "doc.md", b"# Title\n\nHello *there*\n"), &rendered());
    assert!(page.contains(&format!(r#"<meta http-equiv="Content-Security-Policy" content="{CSP}">"#)));
    assert!(page.contains(r#"<h1 id="title">Title</h1>"#));
    assert!(page.contains("<em>there</em>"));
    assert!(!page.to_ascii_lowercase().contains("<script"), "the template must not add a script");
}

#[test]
fn raw_html_is_kept_but_inert() {
    let t = tempfile::tempdir().unwrap();
    let md = b"Before\n\n<script>alert(1)</script>\n\n<img src=\"x.png\" onerror=\"alert(2)\">\n";
    let page = page_of(&write_file(t.path(), "doc.md", md), &rendered());
    assert!(page.contains("<script>alert(1)</script>"));
    assert!(page.contains(r#"onerror="alert(2)""#));
    assert!(page.contains(CSP));
}

#[test]
fn find_styles_in_template() {
    let t = tempfile::tempdir().unwrap();
    let docs = [
        Doc::File(write_file(t.path(), "a.md", b"text\n")),
        Doc::File(write_file(t.path(), "a.rs", b"fn main() {}\n")),
        Doc::File(write_file(t.path(), "a.png", b"\x89PNG")),
        Doc::File(write_file(t.path(), "a.html", b"<!doctype html><html><head></head><body>x</body></html>")),
    ];
    for doc in &docs {
        let page = build(doc, &rendered()).unwrap();
        assert!(page.contains("::highlight(peek-find)"), "{page}");
        assert!(page.contains("::highlight(peek-cur)"), "{page}");
    }
}

#[test]
fn relative_image_uses_document_base() {
    let t = tempfile::tempdir().unwrap();
    let folder = t.path().join("doc-folder");
    let page = page_of(&write_file(&folder, "doc.md", b"![shot](img/a.png)\n"), &rendered());
    assert!(page.contains(&format!(r#"<base href="{}">"#, folder_url(&folder))), "{page}");
    assert!(page.contains(r#"src="img/a.png""#));
}

#[test]
fn source_page_marks_line() {
    let t = tempfile::tempdir().unwrap();
    let src: String = (1..=200).map(|n| format!("let v{n} = {n};\n")).collect();
    let page = page_of(&write_file(t.path(), "main.rs", src.as_bytes()), &opts(true, Mode::Rendered, Some(120)));
    assert!(page.contains(r#"id="L120" class="hit""#));
    assert!(page.contains(r#"<tr id="L119">"#));
    assert!(page.contains(r#"<tr id="L200">"#));
    assert_eq!(page.matches("class=\"hit\"").count(), 1);
    assert!(page.contains("<span"), "a .rs file is highlighted");
}

/// The source view stops at the cap and says how much it left out. The cap is a parameter, 10 here (50,000 by
/// default). The notice row has the note row's class, so find and the selection skip it by construction (`SKIP`).
#[test]
fn source_page_stops_at_the_line_cap() {
    let t = tempfile::tempdir().unwrap();
    let doc = |n: usize| {
        let src: String = (1..=n).map(|i| format!("line {i}\n")).collect();
        Doc::File(write_file(t.path(), &format!("f{n}.txt"), src.as_bytes()))
    };
    let at = build_capped(&doc(10), &rendered(), 10).unwrap();
    assert!(at.contains(r#"<tr id="L10">"#) && !at.contains("not shown"), "10 lines are shown whole");
    let over = build_capped(&doc(11), &rendered(), 10).unwrap();
    assert!(over.contains(r#"<tr id="L10">"#) && !over.contains(r#"id="L11""#), "10 lines, not the 11th");
    assert!(over.contains("<tr class=\"note\"><td class=\"n\"></td><td class=\"c\">\u{2026} 1 more lines not shown (11 in all)"));
    let long = build_capped(&doc(12_345), &rendered(), 10).unwrap();
    assert!(long.contains("12,335 more lines not shown (12,345 in all). The rendered view shows the whole file."));
    // a `:line` past the cap marks the notice; one inside it marks its line
    let past = build_capped(&doc(11), &opts(true, Mode::Rendered, Some(11)), 10).unwrap();
    assert!(past.contains(r#"<tr class="note hit">"#) && !past.contains(r#"id="L10" class="hit""#));
    let inside = build_capped(&doc(11), &opts(true, Mode::Rendered, Some(3)), 10).unwrap();
    assert!(inside.contains(r#"id="L3" class="hit""#) && !inside.contains("note hit"));
}

/// The default cap is 50,000 lines, and the browser copy has none.
#[test]
fn source_page_default_cap_is_fifty_thousand() {
    let t = tempfile::tempdir().unwrap();
    let f = write_file(t.path(), "big.txt", "x\n".repeat(50_001).as_bytes());
    let page = page_of(&f, &rendered());
    assert!(page.contains(r#"<tr id="L50000">"#) && !page.contains(r#"id="L50001""#));
    assert!(page.contains("1 more lines not shown (50,001 in all)"));
    let full = browser_page(&Doc::File(f), &rendered()).unwrap();
    assert!(full.contains(r#"<tr id="L50001">"#) && !full.contains("not shown"));
}

#[test]
fn source_page_caps_highlighting() {
    let t = tempfile::tempdir().unwrap();
    let page = page_of(&write_file(t.path(), "big.py", "x = 1\n".repeat(40_000).as_bytes()), &rendered());
    assert!(page.contains(r#"<tr id="L1">"#));
    assert!(page.contains(r#"<tr id="L40000">"#));
    assert!(page.contains("Highlighting stops at line 20,000"));
    let cut = page.find(r#"id="L20001""#).unwrap();
    let last_highlighted = &page[page.find(r#"id="L20000""#).unwrap()..cut];
    assert!(last_highlighted.contains("<span"), "line 20,000 is still highlighted");
    assert!(!page[cut..].contains("<span"), "no highlighting after line 20,000");
}

#[test]
fn invalid_utf8_is_shown_lossily() {
    let t = tempfile::tempdir().unwrap();
    let bytes = b"ok\xff\xfe\x00 end\n";
    for name in ["bad.txt", "bad.rs", "bad.md", "bad.html", "no-extension"] {
        let text = text_of(&page_of(&write_file(t.path(), name, bytes), &rendered()));
        assert!(text.contains("ok\u{fffd}\u{fffd}"), "{name}: {text}");
        assert!(text.contains(" end"), "{name}");
    }
    let text = text_of(&page_of(&write_file(t.path(), "bad.md", bytes), &opts(true, Mode::Source, None)));
    assert!(text.contains("ok\u{fffd}\u{fffd}"));
}

#[test]
fn theme_follows_flag() {
    let t = tempfile::tempdir().unwrap();
    for path in [write_file(t.path(), "a.md", b"# x\n"), write_file(t.path(), "a.rs", b"fn x() {}\n")] {
        let dark = page_of(&path, &opts(true, Mode::Rendered, None));
        let light = page_of(&path, &opts(false, Mode::Rendered, None));
        // Catppuccin Mocha and Latte base colours
        assert!(dark.contains("#1e1e2e") && !dark.contains("#eff1f5"), "{}", path.display());
        assert!(light.contains("#eff1f5") && !light.contains("#1e1e2e"), "{}", path.display());
        assert!(dark.contains("color-scheme: dark") && light.contains("color-scheme: light"));
    }
}

#[test]
fn font_size_from_options() {
    let t = tempfile::tempdir().unwrap();
    for path in [write_file(t.path(), "a.md", b"x\n"), write_file(t.path(), "a.rs", b"fn x() {}\n")] {
        let big = page_of(&path, &PageOptions { font_px: 17.5, ..rendered() });
        let small = page_of(&path, &PageOptions { font_px: 11.25, ..rendered() });
        assert!(big.contains("17.5px") && !big.contains("11.25px"), "{big}");
        assert!(small.contains("11.25px") && !small.contains("17.5px"));
    }
}

#[test]
fn image_and_svg_pages() {
    let t = tempfile::tempdir().unwrap();
    let base = folder_url(t.path());
    let png = write_file(t.path(), "a b.png", b"\x89PNG");
    let page = page_of(&png, &rendered());
    assert!(page.contains(&format!(r#"<img src="{base}a%20b.png""#)), "{page}");
    // A raster image has no source view: the image page again.
    assert!(page_of(&png, &opts(true, Mode::Source, None)).contains("<img src="));

    let svg = write_file(t.path(), "d.svg", b"<svg xmlns=\"http://www.w3.org/2000/svg\"><circle r=\"4\"/></svg>\n");
    assert!(page_of(&svg, &rendered()).contains(&format!(r#"<img src="{base}d.svg""#)));
    let source = page_of(&svg, &opts(true, Mode::Source, None));
    assert!(source.contains(r#"<tr id="L1">"#) && source.contains("&lt;"), "{source}");
    assert!(!source.contains("<img"));
}

#[test]
fn page_file_url_is_encoded() {
    // A Korean file name (U+D55C U+AE00) and a space: each UTF-8 byte is percent-encoded.
    assert_eq!(
        page_url(Path::new("/tmp/peek-501/my docs/한글.html"), 7),
        "file:///tmp/peek-501/my%20docs/%ED%95%9C%EA%B8%80.html?peek=7"
    );
    assert_eq!(page_url(Path::new("/tmp/a#b/c?d%e.html"), 1), "file:///tmp/a%23b/c%3Fd%25e.html?peek=1");

    // The document base of a markdown file in a folder with a space and a Korean name is encoded the same way.
    let t = tempfile::tempdir().unwrap();
    let page = page_of(&write_file(&t.path().join("my 한글"), "doc.md", b"x\n"), &rendered());
    assert!(page.contains(&format!(r#"<base href="{}my%20%ED%95%9C%EA%B8%80/">"#, folder_url(t.path()))), "{page}");
}

#[test]
fn browser_page_uses_absolute_urls() {
    let t = tempfile::tempdir().unwrap();
    let folder = t.path().join("doc folder");
    let md = b"![i](img/a.png) [o](other.md) [f](#top) [w](https://example.com/x) [r](/etc/hosts) <me@example.com>\n\n\
               <img src=\"raw.png\">\n";
    let doc = Doc::File(write_file(&folder, "doc.md", md));
    let page = browser_page(&doc, &rendered()).unwrap();
    let base = format!("{}doc%20folder/", folder_url(t.path()));
    assert!(page.contains(&format!(r#"src="{base}img/a.png""#)), "{page}");
    assert!(page.contains(&format!(r#"href="{base}other.md""#)));
    assert!(page.contains(&format!(r#"src="{base}raw.png""#)));
    assert!(page.contains(r##"href="#top""##), "in-page links stay in the page");
    assert!(page.contains(r#"href="https://example.com/x""#));
    assert!(page.contains(r#"href="file:///etc/hosts""#));
    assert!(page.contains(r#"href="mailto:me@example.com""#), "an email autolink is not a path");
    assert!(!page.contains("<base"));
    assert!(page.contains(CSP), "the CSP keeps raw HTML inert in a browser too");
}

#[test]
fn source_mode_shows_markdown_as_source() {
    let t = tempfile::tempdir().unwrap();
    let page = page_of(&write_file(t.path(), "doc.md", b"# Title\n\ntext\n"), &opts(true, Mode::Source, Some(3)));
    assert!(page.contains(r#"<tr id="L1">"#));
    assert!(page.contains(r#"id="L3" class="hit""#));
    assert!(text_of(&page).contains("# Title"), "{page}");
    assert!(!page.contains("<h1>"));
}

#[test]
fn html_file_keeps_its_own_page() {
    let t = tempfile::tempdir().unwrap();
    let folder = t.path().join("site");
    let html = b"<!DOCTYPE html>\n<html lang=\"en\"><head><link rel=\"stylesheet\" href=\"s.css\"></head>\
                 <body><p>hi</p></body></html>";
    let page = page_of(&write_file(&folder, "index.html", html), &rendered());
    assert!(page.starts_with("<!DOCTYPE html>"), "nothing before the doctype (quirks mode)");
    let head = page.find("<head>").unwrap();
    let base = page.find(&format!(r#"<base href="{}">"#, folder_url(&folder))).unwrap();
    assert!(head < base && base < page.find("<link").unwrap(), "{page}");
    assert!(page.contains(r#"<link rel="stylesheet" href="s.css">"#));
    // Linked stylesheets of the file still load: our CSP for HTML files only stops scripts and plugins.
    assert!(!page.contains("default-src"));

    // A file with its own base keeps it.
    let own_base = b"<html><head><base href=\"https://x.org/\"></head></html>";
    let own = page_of(&write_file(&folder, "own.html", own_base), &rendered());
    assert_eq!(own.matches("<base").count(), 1);
    assert!(own.contains("https://x.org/"));
}

#[test]
fn missing_file_is_an_error() {
    let t = tempfile::tempdir().unwrap();
    for name in ["gone.md", "gone.rs", "gone.png"] {
        assert!(build(&Doc::File(t.path().join(name)), &rendered()).is_err(), "{name}");
    }
}

#[test]
fn html_file_blocks_scripts_but_keeps_its_styles() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("report.html");
    std::fs::write(&file, "<!doctype html><html><head><link rel=\"stylesheet\" href=\"style.css\"></head><body><script>x()</script>hi</body></html>").unwrap();
    let opts = peek::services::page::PageOptions { font_px: 14.0, ..rendered() };
    for page in [peek::services::page::build(&peek::services::page::Doc::File(file.clone()), &opts).unwrap(), peek::services::page::browser_page(&peek::services::page::Doc::File(file.clone()), &opts).unwrap()] {
        assert!(page.contains("script-src 'none'; object-src 'none'"), "{page}");
        assert!(!page.contains("default-src 'none'")); // its own stylesheet must still load
        assert!(page.contains("style.css"));
    }
}

#[test]
fn headings_get_github_style_ids() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("toc.md");
    // a Korean heading keeps its letters, as on GitHub
    std::fs::write(&file, "# Page A\n\n## The end\n\n## The end\n\n## \u{d55c}\u{ae00} \u{c81c}\u{baa9}!\n\n## Custom {#own}\n").unwrap();
    let opts = peek::services::page::PageOptions { font_px: 14.0, ..rendered() };
    let page = peek::services::page::build(&peek::services::page::Doc::File(file), &opts).unwrap();
    for id in ["page-a", "the-end", "the-end-1", "\u{d55c}\u{ae00}-\u{c81c}\u{baa9}"] {
        assert!(page.contains(&format!("id=\"{id}\"")), "{id}: {page}");
    }
}

/// The theme the viewer makes from herdr's answers under Ghostty's Catppuccin Mocha, with Ghostty's font.
fn terminal_theme() -> PageTheme {
    let mut c = TermColors::default();
    let palette = [
        "45/47/5a", "f3/8b/a8", "a6/e3/a1", "f9/e2/af", "89/b4/fa", "f5/c2/e7", "94/e2/d5", "ba/c2/de", "58/5b/70",
        "f7/ae/c2", "c2/ec/bf", "fc/d6/82", "ae/cc/fc", "f3/98/da", "b1/ea/e1", "a6/ad/c8",
    ];
    let mut answers = vec!["10;rgb:cd/d6/f4".to_string(), "11;rgb:1e/1e/2e".to_string()];
    answers.extend(palette.iter().enumerate().map(|(n, rgb)| format!("4;{n};rgb:{rgb}")));
    for a in &answers {
        assert!(take_answer(&mut c, a), "{a}");
    }
    PageTheme::from_terminal(&c, false, vec!["Jetendard".into()])
}

fn terminal_opts() -> PageOptions {
    PageOptions { theme: Arc::new(terminal_theme()), ..rendered() }
}

#[test]
fn terminal_colours_and_font_reach_the_page() {
    let t = tempfile::tempdir().unwrap();
    for path in [write_file(t.path(), "a.md", b"# x\n\n`code`\n"), write_file(t.path(), "a.rs", b"fn x() {}\n")] {
        let page = page_of(&path, &terminal_opts());
        assert!(page.contains("--surface0: #333446"), "{page}");
        assert!(page.contains(r#"code, pre, body.source { font-family: "Jetendard", "JetBrains Mono""#), "{page}");
        let body_rule = &page[page.find("body { font:").unwrap()..];
        let body_rule = &body_rule[..body_rule.find('}').unwrap()];
        assert!(!body_rule.contains("Jetendard"), "{body_rule}");
    }
}

#[test]
fn source_page_uses_the_terminal_highlighting() {
    let t = tempfile::tempdir().unwrap();
    let page = page_of(&write_file(t.path(), "a.rs", b"fn main() { let s = \"x\"; }\n"), &terminal_opts());
    assert!(page.contains("color:#a6e3a1;"), "{page}");
    assert!(page.contains("color:#f5c2e7;"), "{page}");
}

#[test]
fn html_file_find_marks_follow_the_theme() {
    let t = tempfile::tempdir().unwrap();
    let path = write_file(t.path(), "a.html", b"<!doctype html><html><head></head><body>x</body></html>");
    let page = page_of(&path, &terminal_opts());
    assert!(page.contains("rgba(249, 226, 175, .35)"), "{page}");
}

// Diagrams and math (spec "Drawing diagrams in the page"): each test sets the renderers' states with folders in a
// renderer cache of its own.

/// `kind` ready in `cache`: its pinned version's folder with every file (empty stand-ins).
fn ready(cache: &Path, kind: Kind) {
    let r = renderer(kind);
    for f in r.files {
        write_file(&cache.join(kind.id()).join(r.version), f.local, b"");
    }
}

/// `kind` ticked but not ready in `cache`: an older version's folder.
fn pending(cache: &Path, kind: Kind) {
    std::fs::create_dir_all(cache.join(kind.id()).join("0.0.1")).unwrap();
}

/// The page of `md` (written as `doc.md`, or as `name` when given) with the renderer cache `cache`.
fn built(dir: &Path, name: &str, md: &str, cache: &Path, o: PageOptions) -> Built {
    let o = PageOptions { renderers: Some(cache.to_path_buf()), ..o };
    build_page(&Doc::File(write_file(dir, name, md)), &o).unwrap()
}

const TWO_MERMAID: &str = "# T\n\n```mermaid\ngraph TD; A-->B\n```\n\ntext\n\n```mermaid\ngraph TD; C-->D\n```\n";

#[test]
fn off_renderer_keeps_code_and_hints_once() {
    let (t, cache) = (common::Temp::new(), common::Temp::new());
    let b = built(&t.root, "doc.md", TWO_MERMAID, &cache.root, rendered());
    assert_eq!(b.html.matches("<pre>").count(), 2, "{}", b.html);
    assert_eq!(b.html.matches("turn on its renderer").count(), 1, "{}", b.html);
    assert!(b.html.contains(r#"Mermaid diagram: turn on its renderer with &quot;peek: diagrams&quot;"#), "{}", b.html);
    assert!(!b.html.contains(r#"class="peek-diagram""#));
    assert!(b.draws.is_empty());
    assert_eq!(b.uses, [Kind::Mermaid]);
}

#[test]
fn ready_renderer_wraps_blocks_and_draws() {
    let (t, cache) = (common::Temp::new(), common::Temp::new());
    ready(&cache.root, Kind::Mermaid);
    let b = built(&t.root, "doc.md", TWO_MERMAID, &cache.root, rendered());
    assert_eq!(b.html.matches(r#"<div class="peek-diagram" data-renderer="mermaid" data-key=""#).count(), 2, "{}", b.html);
    assert!(b.html.contains("A--&gt;B"), "the code stays in the container until it is drawn");
    assert!(!b.html.contains(r#"class="peek-hint""#));
    assert_eq!(b.draws, [Kind::Mermaid]);
    assert_eq!(b.keys.len(), 2);
}

#[test]
fn pending_renderer_says_updating() {
    let (t, cache) = (common::Temp::new(), common::Temp::new());
    pending(&cache.root, Kind::Mermaid);
    let b = built(&t.root, "doc.md", TWO_MERMAID, &cache.root, rendered());
    assert_eq!(b.html.matches("Mermaid renderer updating").count(), 1, "{}", b.html);
    assert!(!b.html.contains("turn on its renderer"));
    assert!(b.draws.is_empty());
}

#[test]
fn cached_svg_is_inlined_and_not_drawn_again() {
    let (t, cache) = (common::Temp::new(), common::Temp::new());
    ready(&cache.root, Kind::Mermaid);
    let md = "```mermaid\ngraph TD; A-->B\n```\n";
    let key = svg_key(Kind::Mermaid, renderer(Kind::Mermaid).version, true, "graph TD; A-->B\n");
    cache_svgs(&cache.root, &[(key.clone(), r#"<svg id="c"/>"#.to_string())]).unwrap();
    let b = built(&t.root, "doc.md", md, &cache.root, rendered());
    let div = format!(r#"<div class="peek-diagram" data-renderer="mermaid" data-key="{key}" data-drawn=""><svg id="c"/></div>"#);
    assert!(b.html.contains(&div), "{}", b.html);
    assert!(b.draws.is_empty());
    assert_eq!(b.uses, [Kind::Mermaid]);
}

#[test]
fn the_theme_is_part_of_the_cache_key() {
    let (t, cache) = (common::Temp::new(), common::Temp::new());
    ready(&cache.root, Kind::Mermaid);
    let md = "```mermaid\ngraph TD; A-->B\n```\n";
    let key = svg_key(Kind::Mermaid, renderer(Kind::Mermaid).version, true, "graph TD; A-->B\n");
    cache_svgs(&cache.root, &[(key, r#"<svg id="c"/>"#.to_string())]).unwrap();
    let b = built(&t.root, "doc.md", md, &cache.root, opts(false, Mode::Rendered, None));
    assert!(!b.html.contains(r#"<svg id="c"/>"#), "a dark drawing on a light page");
    assert_eq!(b.draws, [Kind::Mermaid]);
}

#[test]
fn wasm_is_allowed_only_where_a_wasm_renderer_runs() {
    let wasm = format!("{CSP}; script-src 'wasm-unsafe-eval'");
    let (t, cache) = (common::Temp::new(), common::Temp::new());
    ready(&cache.root, Kind::Graphviz);
    ready(&cache.root, Kind::Mermaid);
    let dot = "```dot\ndigraph { a -> b }\n```\n";
    let b = built(&t.root, "dot.md", dot, &cache.root, rendered());
    assert!(b.html.contains(&format!(r#"content="{wasm}""#)), "{}", b.html);
    let b = built(&t.root, "mermaid.md", TWO_MERMAID, &cache.root, rendered());
    assert!(b.html.contains(&format!(r#"content="{CSP}""#)) && !b.html.contains("wasm-unsafe-eval"));
    // every Graphviz block cached: nothing compiles WebAssembly
    let key = svg_key(Kind::Graphviz, renderer(Kind::Graphviz).version, true, "digraph { a -> b }\n");
    cache_svgs(&cache.root, &[(key, "<svg/>".to_string())]).unwrap();
    let b = built(&t.root, "dot.md", dot, &cache.root, rendered());
    assert!(!b.html.contains("wasm-unsafe-eval"), "{}", b.html);
    assert!(b.draws.is_empty());
}

#[test]
fn dollars_in_prose_and_code_stay_text() {
    let (t, cache) = (common::Temp::new(), common::Temp::new());
    let md = "It costs $5 and $10.\n\nRun `echo $HOME` with $PATH set.\n";
    for state in ["off", "ready"] {
        if state == "ready" {
            ready(&cache.root, Kind::Math);
        }
        let b = built(&t.root, "doc.md", md, &cache.root, rendered());
        assert!(!b.html.contains(r#"class="peek-math""#) && !b.html.contains(r#"class="peek-hint""#), "{state}: {}", b.html);
        assert!(b.html.contains("It costs $5 and $10."), "{state}: {}", b.html);
        assert!(b.html.contains("<code>echo $HOME</code> with $PATH set."), "{state}: {}", b.html);
        assert!(b.draws.is_empty() && b.uses.is_empty(), "{state}");
    }
}

#[test]
fn inline_math_becomes_a_container() {
    let (t, cache) = (common::Temp::new(), common::Temp::new());
    let md = "Area is $x^2$ here.\n";
    let b = built(&t.root, "doc.md", md, &cache.root, rendered());
    assert!(b.html.contains("Area is $x^2$ here."), "{}", b.html);
    assert!(!b.html.contains(r#"class="peek-math""#) && !b.html.contains(r#"class="peek-hint""#), "{}", b.html);
    ready(&cache.root, Kind::Math);
    let b = built(&t.root, "doc.md", md, &cache.root, rendered());
    assert!(b.html.contains(r#"<span class="peek-math" data-renderer="math" data-display="false">x^2</span>"#), "{}", b.html);
    assert_eq!(b.draws, [Kind::Math]);
}

#[test]
fn display_math_hints_when_off() {
    let (t, cache) = (common::Temp::new(), common::Temp::new());
    let b = built(&t.root, "doc.md", "Then\n\n$$\\int x$$\n\nand $$y$$.\n", &cache.root, rendered());
    assert_eq!(b.html.matches("Math: turn on its renderer").count(), 1, "{}", b.html);
    assert!(b.html.contains("$$\\int x$$"), "{}", b.html);
}

#[test]
fn browser_copy_has_no_containers() {
    let (t, cache) = (common::Temp::new(), common::Temp::new());
    ready(&cache.root, Kind::Mermaid);
    let o = PageOptions { renderers: Some(cache.root.clone()), ..rendered() };
    let page = browser_page(&Doc::File(write_file(&t.root, "doc.md", TWO_MERMAID)), &o).unwrap();
    assert!(!page.contains(r#"class="peek-diagram""#) && !page.contains(r#"class="peek-hint""#), "{page}");
    assert!(page.contains(r#"<code class="language-mermaid">"#));
    let page = browser_page(&Doc::File(write_file(&t.root, "m.md", "So $x$ and $$y$$.\n")), &o).unwrap();
    assert!(page.contains("So $x$ and $$y$$."), "{page}");
}

#[test]
fn diagram_file_renders_and_toggles() {
    let (t, cache) = (common::Temp::new(), common::Temp::new());
    ready(&cache.root, Kind::D2);
    let b = built(&t.root, "a.d2", "x -> y\n", &cache.root, rendered());
    assert_eq!(b.html.matches(r#"<div class="peek-diagram" data-renderer="d2""#).count(), 1, "{}", b.html);
    assert_eq!(b.draws, [Kind::D2]);
    assert!(b.html.contains("wasm-unsafe-eval"));
    let b = built(&t.root, "a.d2", "x -> y\n", &cache.root, opts(true, Mode::Source, None));
    assert!(b.html.contains(r#"<tr id="L1">"#) && !b.html.contains(r#"class="peek-diagram""#), "{}", b.html);
    assert!(b.draws.is_empty());
}

#[test]
fn diagram_file_without_its_renderer_hints() {
    let (t, cache) = (common::Temp::new(), common::Temp::new());
    let b = built(&t.root, "a.mmd", "graph TD; A-->B\n", &cache.root, rendered());
    assert!(b.html.contains(r#"<tr id="L1">"#), "today's text view: {}", b.html);
    assert!(b.html.contains("Mermaid diagram: turn on its renderer"), "{}", b.html);
    assert_eq!(b.uses, [Kind::Mermaid]);
    pending(&cache.root, Kind::Mermaid);
    let b = built(&t.root, "a.mmd", "graph TD; A-->B\n", &cache.root, rendered());
    assert!(b.html.contains(r#"<tr id="L1">"#) && b.html.contains("Mermaid renderer updating"), "{}", b.html);
}

#[test]
fn math_is_drawn_every_time() {
    let (t, cache) = (common::Temp::new(), common::Temp::new());
    ready(&cache.root, Kind::Math);
    std::fs::create_dir_all(cache.root.join("svg")).unwrap();
    let b = built(&t.root, "doc.md", "```math\nx^2\n```\n", &cache.root, rendered());
    assert!(b.html.contains(r#"<div class="peek-diagram" data-renderer="math">"#), "{}", b.html);
    assert!(!b.html.contains("data-key"), "{}", b.html);
    assert_eq!(b.draws, [Kind::Math]);
}

#[test]
fn markdown_reads_as_before_while_math_is_off() {
    // with math not ready the page is parsed as before math existed: dollar signs pair with nothing
    let (t, cache) = (common::Temp::new(), common::Temp::new());
    let md = "**$HOME** and **$PATH**\n\n[$a](x), [$b](y)\n";
    let b = built(&t.root, "doc.md", md, &cache.root, rendered());
    assert!(b.html.contains("<strong>$HOME</strong> and <strong>$PATH</strong>"), "{}", b.html);
    assert!(b.html.contains(r#"<a href="x">$a</a>, <a href="y">$b</a>"#), "{}", b.html);
    assert!(b.uses.is_empty());
}

#[test]
fn shell_and_price_dollars_stay_text_with_math_on() {
    let (t, cache) = (common::Temp::new(), common::Temp::new());
    ready(&cache.root, Kind::Math);
    for md in ["export PATH=$HOME/bin:$PATH\n", "Set \"$A:$B\" here.\n", "Use ${A}/${B} here.\n", "It is (US$5/CA$7).\n"] {
        let b = built(&t.root, "doc.md", md, &cache.root, rendered());
        assert!(!b.html.contains(r#"class="peek-math""#), "{md}: {}", b.html);
        assert!(b.draws.is_empty(), "{md}");
    }
    let b = built(&t.root, "doc.md", "Area $x^2$, sum $a+b$.\n", &cache.root, rendered());
    assert_eq!(b.html.matches(r#"class="peek-math""#).count(), 2, "{}", b.html);
}
