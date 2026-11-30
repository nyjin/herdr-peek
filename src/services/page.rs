//! The page the viewer loads: markdown, source, image, SVG, HTML or a diagram file in peek's template (theme,
//! font size, CSP, find highlight styles).
//!
//! Diagrams (spec "Drawing diagrams in the page"): a fenced block of a known format and math become containers the
//! renderer draws in when it is ready (`services::diagrams` reads them), or the drawing itself when the drawings cache
//! holds it; a format not ticked stays code with one hint line above its first block. The build reports which
//! renderers the page must run (`Built::draws`) and which formats it has (`Built::uses`).
use crate::base::color::Rgb;
use crate::base::model::Mode;
use crate::base::text::esc;
use crate::services::filekind::{kind_of, syntax_for, FileKind, SYNTAXES};
use crate::services::renderers::{self, renderer, Kind, State, States};
use crate::services::script::dom;
use crate::services::theme::{css_code_fonts, PageTheme};
use pulldown_cmark::{html, CodeBlockKind, CowStr, Event, LinkType, Options, Parser, Tag, TagEnd};
use regex::{Captures, Regex};
use std::fmt::Write as _;
use std::fs;
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock};
use syntect::easy::HighlightLines;
use syntect::highlighting::{Theme, ThemeSet};
use syntect::html::{append_highlighted_html_for_styled_line, IncludeBackground};
use syntect::parsing::SyntaxReference;
use syntect::util::LinesWithEndings;

pub enum Doc {
    File(PathBuf),
}

#[derive(Clone, Debug, PartialEq)]
pub struct PageOptions {
    /// Colours, source highlighting and code font (`theme::PageTheme`).
    pub theme: Arc<PageTheme>,
    /// Base font size in CSS px.
    pub font_px: f32,
    pub mode: Mode,
    /// Line to mark and scroll to (source view).
    pub line: Option<u32>,
    /// The diagram renderers' cache (`renderers::cache_dir`); `None` reads every renderer as not ticked.
    pub renderers: Option<PathBuf>,
}

/// A built page, and what its diagrams need.
#[derive(Clone, Debug)]
pub struct Built {
    pub html: String,
    /// The ready renderers with a block to draw (not cached), in `Kind::ALL` order: the core runs these.
    pub draws: Vec<Kind>,
    /// Every format with a block or a hint on the page, in `Kind::ALL` order: a change of its renderer reopens it.
    pub uses: Vec<Kind>,
    /// The renderers' states the page was built with.
    pub states: States,
    /// The drawings cache keys of the page's containers: only drawings of these are cached.
    pub keys: Vec<String>,
    /// The page tells how to turn a renderer on (a format not ticked): the viewer may offer the screen.
    pub offer: bool,
}

/// Every page of peek's own template carries this policy. HTML files keep their own page and do without it: it
/// would block their linked stylesheets. Page scripts are off either way.
const CSP: &str = "default-src 'none'; img-src * data: file:; style-src 'unsafe-inline'; font-src data: file:";

/// What a page that runs a WebAssembly renderer (Graphviz, D2) adds to `CSP`: compiling WebAssembly, nothing more.
const CSP_WASM: &str = "; script-src 'wasm-unsafe-eval'";

/// Source past this line is plain text: syntect on a huge file would hold the page for seconds.
const HIGHLIGHT_LINES: usize = 20_000;

/// The source view shows this many lines: a table of 169,000 rows is laid out again by WebKit every 30 s, seconds
/// each time, and no tile capture is answered meanwhile. The rows after it are left out, with a notice row.
const SOURCE_LINES: usize = 50_000;

const MARKDOWN_OPTIONS: Options = Options::ENABLE_TABLES
    .union(Options::ENABLE_STRIKETHROUGH)
    .union(Options::ENABLE_TASKLISTS)
    .union(Options::ENABLE_FOOTNOTES);

static THEMES: LazyLock<ThemeSet> = LazyLock::new(ThemeSet::load_defaults);

pub fn build(doc: &Doc, opts: &PageOptions) -> io::Result<String> {
    build_page(doc, opts).map(|b| b.html)
}

/// The viewer's page and what its diagrams need.
pub fn build_page(doc: &Doc, opts: &PageOptions) -> io::Result<Built> {
    page(doc, opts, false, SOURCE_LINES)
}

/// `build` with the source view cut off after `cap` lines (`SOURCE_LINES` for `build`).
pub fn build_capped(doc: &Doc, opts: &PageOptions, cap: usize) -> io::Result<String> {
    page(doc, opts, false, cap).map(|b| b.html)
}

/// The same page for a browser: absolute `file://` references instead of a base inside the viewer's pages folder.
/// A `<base>` would send the page's own `#...` links to the document's folder.
pub fn browser_page(doc: &Doc, opts: &PageOptions) -> io::Result<String> {
    // a browser has no trouble with a long table: its copy shows the whole file
    page(doc, opts, true, usize::MAX).map(|b| b.html)
}

/// `file://` URL of a page file, percent-encoded, with `?peek=<marker>` so readiness can tell loads apart.
pub fn page_url(path: &Path, marker: u64) -> String {
    let path = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    format!("{}?peek={marker}", file_url(&path))
}

fn page(doc: &Doc, opts: &PageOptions, absolute: bool, cap: usize) -> io::Result<Built> {
    let Doc::File(path) = doc;
    let path = std::path::absolute(path)?;
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| path.display().to_string());
    let folder = folder_url(path.parent().unwrap_or(Path::new("/")));
    // the browser copy shows every block as code, with no hint: it runs no renderer
    let mut d = Diagrams::new(opts, absolute);
    let html = match (kind_of(&path), opts.mode) {
        (FileKind::Image, _) | (FileKind::Svg, Mode::Rendered) => {
            fs::metadata(&path)?;
            let body = format!(r#"<img src="{}" alt="{}">"#, file_url(&path), esc(&name));
            template(opts, &name, "", IMAGE_CSS, "image", &body, "")
        }
        (FileKind::Markdown, Mode::Rendered) => {
            let text = read_text(&path)?;
            let (head, body) = references(absolute, &folder, false, |base| markdown(&text, base, &mut d));
            template(opts, &name, &head, PROSE_CSS, "prose", &body, d.csp())
        }
        (FileKind::Html, Mode::Rendered) => html_file_page(&read_text(&path)?, &folder, opts, absolute),
        (FileKind::Diagram(kind), Mode::Rendered) if !absolute => {
            let text = read_text(&path)?;
            match d.state(kind) {
                State::Ready => {
                    let body = d.file_block(kind, &text);
                    template(opts, &name, "", PROSE_CSS, "prose", &body, d.csp())
                }
                _ => {
                    let hint = d.hint(kind, "p");
                    source_page(&text, syntax_for(&path), &name, opts, cap, &hint)
                }
            }
        }
        _ => source_page(&read_text(&path)?, syntax_for(&path), &name, opts, cap, ""),
    };
    Ok(d.built(html))
}

/// The diagrams of one page build: the renderers' states, and what the page has and must run.
struct Diagrams<'a> {
    cache: Option<&'a Path>,
    states: States,
    dark: bool,
    /// The browser copy: every block stays code, with no hint.
    plain: bool,
    draws: [bool; 4],
    uses: [bool; 4],
    hinted: [bool; 4],
    keys: Vec<String>,
    offer: bool,
}

impl<'a> Diagrams<'a> {
    fn new(opts: &'a PageOptions, plain: bool) -> Diagrams<'a> {
        let cache = opts.renderers.as_deref();
        let states = match cache {
            Some(cache) if !plain => States::read(cache),
            _ => States::OFF,
        };
        Diagrams {
            cache,
            states,
            dark: opts.theme.dark,
            plain,
            draws: [false; 4],
            uses: [false; 4],
            hinted: [false; 4],
            keys: Vec::new(),
            offer: false,
        }
    }

    fn state(&self, kind: Kind) -> State {
        self.states.get(kind)
    }

    fn built(self, html: String) -> Built {
        let pick = |set: [bool; 4]| Kind::ALL.into_iter().filter(|k| set[*k as usize]).collect::<Vec<_>>();
        let (draws, uses) = (pick(self.draws), pick(self.uses));
        Built { html, draws, uses, states: self.states, keys: self.keys, offer: self.offer }
    }

    /// The policy's addition: WebAssembly only where a WebAssembly renderer will run.
    fn csp(&self) -> &'static str {
        if Kind::ALL.iter().any(|k| k.wasm() && self.draws[*k as usize]) {
            CSP_WASM
        } else {
            ""
        }
    }

    /// The hint line above the first block of `kind` that is not ready, as a `tag` element (`p`, or `span` inside a
    /// paragraph); empty for a ready renderer or once given.
    fn hint(&mut self, kind: Kind, tag: &str) -> String {
        let i = kind as usize;
        self.uses[i] = true;
        let text = match self.state(kind) {
            State::Ready => return String::new(),
            State::Off if kind == Kind::Math => format!("Math: turn on its renderer with \"peek: diagrams\""),
            State::Off => format!("{} diagram: turn on its renderer with \"peek: diagrams\"", kind.label()),
            State::Pending => format!("{} renderer updating", kind.label()),
        };
        if std::mem::replace(&mut self.hinted[i], true) {
            return String::new();
        }
        self.offer |= self.state(kind) == State::Off;
        format!("<{tag} class=\"peek-hint\">{}</{tag}>\n", esc(&text))
    }

    /// `text`'s events. Math is parsed only when it is ready: otherwise the page reads exactly as it did before math
    /// existed (`**$HOME** and **$PATH**` stays two bold words), and only the hint above the first display math is
    /// placed, from a second parse that has math. With math ready, inline math whose dollar signs touch a word
    /// (`$HOME/bin:$PATH`, `US$5`) or a brace (`${A}`) is text: shell and prices, not TeX.
    fn parse<'e>(&mut self, text: &'e str) -> Vec<Event<'e>> {
        let math = !self.plain && self.state(Kind::Math) == State::Ready;
        let options = if math { MARKDOWN_OPTIONS.union(Options::ENABLE_MATH) } else { MARKDOWN_OPTIONS };
        let (mut events, ranges): (Vec<Event<'e>>, Vec<std::ops::Range<usize>>) =
            Parser::new_ext(text, options).into_offset_iter().unzip();
        if math {
            for (ev, range) in events.iter_mut().zip(&ranges) {
                if matches!(ev, Event::InlineMath(_)) && !tight_math(text, range) {
                    *ev = dollars_back(std::mem::replace(ev, Event::SoftBreak));
                }
            }
            return events;
        }
        if self.plain {
            return events;
        }
        let Some(at) = first_display_math(text) else { return events };
        // the innermost block holding it gets the hint as its first line
        let block = (0..events.len()).rev().find(|&i| {
            let holds = matches!(
                events[i],
                Event::Start(Tag::Paragraph | Tag::Heading { .. } | Tag::Item | Tag::TableCell)
            );
            holds && ranges[i].start <= at && at < ranges[i].end
        });
        let hint = self.hint(Kind::Math, "span");
        if let (Some(i), false) = (block, hint.is_empty()) {
            events.insert(i + 1, Event::InlineHtml(hint.into()));
        }
        events
    }

    /// The events of a Markdown document with its diagram blocks and math made into containers (or hints).
    fn events<'e>(&mut self, events: Vec<Event<'e>>) -> Vec<Event<'e>> {
        if self.plain {
            return events.into_iter().map(dollars_back).collect();
        }
        let mut out = Vec::with_capacity(events.len());
        let mut it = events.into_iter();
        while let Some(ev) = it.next() {
            match ev {
                Event::Start(Tag::CodeBlock(CodeBlockKind::Fenced(info))) if Kind::for_fence(&info).is_some() => {
                    let kind = Kind::for_fence(&info).unwrap();
                    let mut block = vec![Event::Start(Tag::CodeBlock(CodeBlockKind::Fenced(info)))];
                    let mut text = String::new();
                    for e in it.by_ref() {
                        let end = matches!(e, Event::End(TagEnd::CodeBlock));
                        if let Event::Text(t) = &e {
                            text.push_str(t);
                        }
                        block.push(e);
                        if end {
                            break;
                        }
                    }
                    out.extend(self.block(kind, &text, block));
                }
                Event::InlineMath(_) | Event::DisplayMath(_) => out.extend(self.math(ev)),
                ev => out.push(ev),
            }
        }
        out
    }

    /// A fenced block of `kind` (`code`: its events, as the HTML writer shows it as code).
    fn block<'e>(&mut self, kind: Kind, text: &str, code: Vec<Event<'e>>) -> Vec<Event<'e>> {
        let i = kind as usize;
        self.uses[i] = true;
        if self.state(kind) != State::Ready {
            let hint = self.hint(kind, "p");
            return std::iter::once(Event::Html(hint.into())).chain(code).collect();
        }
        if kind == Kind::Math {
            // math is never cached: its stylesheet arrives with its library
            self.draws[i] = true;
            let open = format!("<div class=\"peek-diagram\" data-renderer=\"{}\">", kind.id());
            return wrap(open, code);
        }
        let key = renderers::svg_key(kind, renderer(kind).version, self.dark, text);
        self.keys.push(key.clone());
        let id = kind.id();
        if let Some(svg) = self.cache.and_then(|c| renderers::cached_svg(c, &key)) {
            let div = format!("<div class=\"peek-diagram\" data-renderer=\"{id}\" data-key=\"{key}\" data-drawn=\"\">{svg}</div>\n");
            return vec![Event::Html(div.into())];
        }
        self.draws[i] = true;
        wrap(format!("<div class=\"peek-diagram\" data-renderer=\"{id}\" data-key=\"{key}\">"), code)
    }

    /// Inline or display math: a container when math is ready, else its text with the dollar signs put back (and,
    /// above the first display math, the hint: a stray pair of dollar signs in prose must not add one).
    fn math<'e>(&mut self, ev: Event<'e>) -> Vec<Event<'e>> {
        let (text, display) = match &ev {
            Event::InlineMath(t) => (t.clone(), false),
            Event::DisplayMath(t) => (t.clone(), true),
            _ => return vec![ev],
        };
        self.uses[Kind::Math as usize] = true;
        if self.state(Kind::Math) == State::Ready {
            self.draws[Kind::Math as usize] = true;
            let span = format!(
                "<span class=\"peek-math\" data-renderer=\"math\" data-display=\"{display}\">{}</span>",
                esc(&text)
            );
            return vec![Event::InlineHtml(span.into())];
        }
        let hint = if display { self.hint(Kind::Math, "span") } else { String::new() };
        let mut out = Vec::new();
        if !hint.is_empty() {
            out.push(Event::InlineHtml(hint.into()));
        }
        out.push(dollars_back(ev));
        out
    }

    /// A diagram file's page body, the whole file one block (its renderer is ready).
    fn file_block(&mut self, kind: Kind, text: &str) -> String {
        let code = vec![
            Event::Start(Tag::CodeBlock(CodeBlockKind::Fenced(kind.id().into()))),
            Event::Text(text.into()),
            Event::End(TagEnd::CodeBlock),
        ];
        let mut out = String::new();
        html::push_html(&mut out, self.block(kind, text, code).into_iter());
        out
    }
}

/// Where the first display math (`$$…$$`) starts in `text`, when it comes before any `math` fence (a fence gets the
/// math hint itself).
fn first_display_math(text: &str) -> Option<usize> {
    let options = MARKDOWN_OPTIONS.union(Options::ENABLE_MATH);
    for (ev, range) in Parser::new_ext(text, options).into_offset_iter() {
        match ev {
            Event::DisplayMath(_) => return Some(range.start),
            Event::Start(Tag::CodeBlock(CodeBlockKind::Fenced(info))) if Kind::for_fence(&info) == Some(Kind::Math) => {
                return None
            }
            _ => {}
        }
    }
    None
}

/// Whether inline math at `range` of `text` stands apart from the words around it: no letter or digit just before
/// its opening dollar sign, and no letter, digit, `_` or `{` just after its closing one.
fn tight_math(text: &str, range: &std::ops::Range<usize>) -> bool {
    let before = text[..range.start].chars().next_back();
    let after = text[range.end..].chars().next();
    !before.is_some_and(|c| c.is_alphanumeric())
        && !after.is_some_and(|c| c.is_alphanumeric() || c == '_' || c == '{' || c == '$')
}

/// `code` inside the container `open`.
fn wrap<'e>(open: String, code: Vec<Event<'e>>) -> Vec<Event<'e>> {
    std::iter::once(Event::Html(open.into())).chain(code).chain(std::iter::once(Event::Html("</div>\n".into()))).collect()
}

/// Math shown as the text it was written as, its dollar signs back.
fn dollars_back(ev: Event<'_>) -> Event<'_> {
    match ev {
        Event::InlineMath(t) => Event::Text(format!("${t}$").into()),
        Event::DisplayMath(t) => Event::Text(format!("$${t}$$").into()),
        ev => ev,
    }
}

/// The file's text, invalid UTF-8 replaced (a clicked file may be binary), a byte-order mark dropped.
fn read_text(path: &Path) -> io::Result<String> {
    let bytes = fs::read(path)?;
    let text = String::from_utf8_lossy(&bytes);
    Ok(text.strip_prefix('\u{feff}').unwrap_or(&text).to_string())
}

/// The one place the viewer's page and the browser copy differ in how they reach what lies around the document
/// (`base`: its folder or its web address). The viewer's page lies in the pages folder: its references stay as written
/// and a `<base>` leads them to `base`, unless the document brings its own (`own_base`). The browser copy gets no
/// `<base>`, which would send the page's own `#...` links to `base`: `body` is handed `base` to make every reference
/// absolute against, and makes what only the viewer's page has when it is handed none. Returns the `<base>` for the
/// head (or nothing) and what `body` made.
fn references<T>(absolute: bool, base: &str, own_base: bool, body: impl FnOnce(Option<&str>) -> T) -> (String, T) {
    if absolute {
        return (String::new(), body(Some(base)));
    }
    let tag = if own_base { String::new() } else { format!(r#"<base href="{}">"#, esc(base)) };
    (tag, body(None))
}

/// `extra_csp`: what the page adds to `CSP` (`CSP_WASM`, or nothing).
fn template(opts: &PageOptions, title: &str, head: &str, css: &str, class: &str, body: &str, extra_csp: &str) -> String {
    let p = &*opts.theme;
    format!(
        "<!doctype html>\n<html><head><meta charset=\"utf-8\">\n\
         <meta http-equiv=\"Content-Security-Policy\" content=\"{CSP}{extra_csp}\">\n{head}<title>{title}</title>\n\
         <style>\n{common}{css}{DIAGRAM_CSS}{find}</style></head>\n<body class=\"{class}\">{body}</body></html>\n",
        title = esc(title),
        common = common_css(p, opts.font_px),
        find = find_css(p),
    )
}

fn common_css(p: &PageTheme, font_px: f32) -> String {
    format!(
        ":root {{ color-scheme: {scheme}; --base: {base}; --mantle: {mantle}; --surface0: {surface0}; \
         --surface1: {surface1}; --text: {text}; --subtext0: {subtext0}; --overlay0: {overlay0}; --blue: {blue}; }}\n\
         html, body {{ margin: 0; background: var(--base); color: var(--text); }}\n\
         body {{ font: {font_px}px/1.6 -apple-system, \"Apple SD Gothic Neo\", sans-serif; }}\n\
         a {{ color: var(--blue); }}\n\
         code, pre, body.source {{ font-family: {code_fonts}; }}\n",
        scheme = if p.dark { "dark" } else { "light" },
        base = p.base.hex(),
        mantle = p.mantle.hex(),
        surface0 = p.surface0.hex(),
        surface1 = p.surface1.hex(),
        text = p.text.hex(),
        subtext0 = p.subtext0.hex(),
        overlay0 = p.overlay0.hex(),
        blue = p.blue.hex(),
        code_fonts = css_code_fonts(&p.code_fonts),
    )
}

/// In the page from the start: added at the first search, the first capture after it misses them.
fn find_css(p: &PageTheme) -> String {
    let Rgb(r, g, b) = p.find;
    format!(
        "::highlight(peek-find) {{ background-color: rgba({r}, {g}, {b}, {alpha}); }}\n\
         ::highlight(peek-cur) {{ background-color: {}; color: {}; }}\n",
        p.current.hex(),
        p.current_text.hex(),
        alpha = if p.dark { ".35" } else { ".3" },
    )
}

const PROSE_CSS: &str = "\
body.prose { padding: .2em 1em 2em; }
h1, h2, h3, h4, h5, h6 { color: var(--blue); line-height: 1.3; margin: 1.2em 0 .5em; }
h1 { font-size: 1.6em; border-bottom: 1px solid var(--surface0); padding-bottom: .3em; }
h2 { font-size: 1.35em; border-bottom: 1px solid var(--surface0); padding-bottom: .25em; }
code { font-size: .92em; background: var(--surface0); padding: .1em .35em; border-radius: 4px; }
pre { background: var(--mantle); padding: .8em 1em; border-radius: 6px; }
pre code { background: none; padding: 0; white-space: pre-wrap; word-break: break-all; }
table { border-collapse: collapse; margin: .8em 0; }
th, td { border: 1px solid var(--surface0); padding: .3em .6em; vertical-align: top; }
img { max-width: 100%; }
blockquote { margin: .8em 0; padding: 0 1em; color: var(--subtext0); border-left: 3px solid var(--overlay0); }
hr { border: none; border-top: 1px solid var(--surface0); }
.footnote-definition { font-size: .9em; color: var(--subtext0); }
";

/// The source view's styles, on its DOM (`script::dom`).
static SOURCE_CSS: LazyLock<String> = LazyLock::new(|| {
    let (source, hit, note, num, code) = (dom::SOURCE, dom::HIT, dom::NOTE, dom::NUM, dom::CODE);
    format!(
        "\
body.source {{ line-height: 1.5; tab-size: 4; }}
table.{source} {{ border-collapse: collapse; width: 100%; }}
td.{num} {{ color: var(--overlay0); text-align: right; padding: 0 1em 0 .6em; user-select: none; vertical-align: top; \
width: 1%; white-space: nowrap; }}
td.{code} {{ white-space: pre-wrap; word-break: break-all; padding-right: .6em; }}
tr.{hit} {{ background: var(--surface1); }}
tr.{note} td.{code} {{ color: var(--subtext0); font-style: italic; font-family: -apple-system, sans-serif; \
padding: .4em 0; }}
"
    )
});

/// The hint line, the containers and a renderer's error.
const DIAGRAM_CSS: &str = "\
.peek-hint { display: block; color: var(--overlay0); font-size: .85em; font-style: italic; margin: .8em 0 .3em; \
font-family: -apple-system, sans-serif; }
.peek-diagram { margin: .8em 0; overflow-x: auto; }
.peek-diagram > svg { max-width: 100%; }
.peek-diagram[data-renderer=graphviz] svg, .peek-diagram[data-renderer=d2] svg { max-width: 100%; height: auto; }
.peek-diagram-error { display: block; color: var(--subtext0); font-size: .85em; white-space: pre-wrap; margin: .3em 0; }
";

const IMAGE_CSS: &str = "\
body.image { display: flex; justify-content: center; align-items: flex-start; box-sizing: border-box; \
padding: 1em; }
body.image img { max-width: 100%; height: auto; }
";

fn markdown(text: &str, absolute_base: Option<&str>, d: &mut Diagrams) -> String {
    let parsed = with_heading_ids(d.parse(text));
    let events = d.events(parsed);
    let mut out = String::with_capacity(text.len() * 3 / 2);
    match absolute_base {
        None => html::push_html(&mut out, events.into_iter()),
        Some(base) => html::push_html(&mut out, events.into_iter().map(|ev| rebase_event(ev, base))),
    }
    out
}

/// Give headings without an id the one GitHub gives them, so links such as `#the-end` in a table of contents work:
/// the heading text in lower case, spaces as `-`, punctuation dropped, `-1`, `-2` ... for repeats.
fn with_heading_ids(mut events: Vec<Event<'_>>) -> Vec<Event<'_>> {
    let mut seen: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    for i in 0..events.len() {
        let Event::Start(Tag::Heading { id: None, .. }) = &events[i] else { continue };
        let mut text = String::new();
        for ev in &events[i + 1..] {
            match ev {
                Event::End(TagEnd::Heading(_)) => break,
                Event::Text(t) | Event::Code(t) => text.push_str(t),
                _ => {}
            }
        }
        let base: String = text
            .trim()
            .to_lowercase()
            .chars()
            .filter_map(|c| match c {
                ' ' => Some('-'),
                c if c.is_alphanumeric() || c == '-' || c == '_' => Some(c),
                _ => None,
            })
            .collect();
        let n = seen.entry(base.clone()).or_insert(0);
        let slug = if *n == 0 { base } else { format!("{base}-{n}") };
        *n += 1;
        if let Event::Start(Tag::Heading { id, .. }) = &mut events[i] {
            *id = Some(CowStr::from(slug));
        }
    }
    events
}

fn rebase_event<'a>(ev: Event<'a>, base: &str) -> Event<'a> {
    match ev {
        // An email autolink's destination is an address; the HTML writer adds `mailto:` to it.
        Event::Start(Tag::Link { link_type, dest_url, title, id }) if link_type != LinkType::Email => {
            Event::Start(Tag::Link { link_type, dest_url: absolutize(&dest_url, base).into(), title, id })
        }
        Event::Start(Tag::Image { link_type, dest_url, title, id }) => {
            Event::Start(Tag::Image { link_type, dest_url: absolutize(&dest_url, base).into(), title, id })
        }
        Event::Html(s) => Event::Html(CowStr::from(rebase_attrs(&s, base))),
        Event::InlineHtml(s) => Event::InlineHtml(CowStr::from(rebase_attrs(&s, base))),
        ev => ev,
    }
}

/// `src` and `href` attributes in raw HTML, made absolute against `base`.
fn rebase_attrs(html: &str, base: &str) -> String {
    static ATTR: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"(?i)(\s(?:src|href)\s*=\s*)(?:"([^"]*)"|'([^']*)'|([^\s"'>]+))"#).unwrap()
    });
    ATTR.replace_all(html, |c: &Captures| match (c.get(2), c.get(3), c.get(4)) {
        (_, Some(v), _) => format!("{}'{}'", &c[1], absolutize(v.as_str(), base)),
        (Some(v), _, _) | (_, _, Some(v)) => format!("{}\"{}\"", &c[1], absolutize(v.as_str(), base)),
        _ => c[0].to_string(),
    })
    .into_owned()
}

/// A reference resolved against `base` (a page or folder URL). In-page links (`#...`) and anything with a scheme
/// stay as written.
fn absolutize(r: &str, base: &str) -> String {
    static SCHEME: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[A-Za-z][A-Za-z0-9+.-]*:").unwrap());
    if r.is_empty() || r.starts_with('#') || SCHEME.is_match(r) {
        return r.to_string();
    }
    let scheme = base.split(':').next().unwrap_or("file");
    if r.starts_with("//") {
        return format!("{scheme}:{r}");
    }
    if r.starts_with('/') {
        let after = base.find("://").map_or(0, |i| i + 3);
        let origin = base[after..].find('/').map_or(base, |i| &base[..after + i]);
        return format!("{origin}{r}");
    }
    let page = base.split(['?', '#']).next().unwrap_or(base);
    format!("{}{r}", &page[..page.rfind('/').map_or(page.len(), |i| i + 1)])
}

/// An HTML file as it is (its own styles, no CSP of ours), with what the viewer needs added at the top of its head:
/// the charset (the text was read as UTF-8), the document folder as base, and the find styles. A browser gets
/// absolute references instead of the base.
const HTML_FILE_CSP: &str = r#"<meta http-equiv="Content-Security-Policy" content="script-src 'none'; object-src 'none'">"#;

fn html_file_page(text: &str, folder: &str, opts: &PageOptions, absolute: bool) -> String {
    static HAS_BASE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)<base[\s>]").unwrap());
    static HEAD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)<head(\s[^>]*)?>").unwrap());
    static HTML: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)<html(\s[^>]*)?>").unwrap());
    static DOCTYPE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)^\s*<!doctype[^>]*>").unwrap());
    // The find styles are the viewer's: the browser copy stays as the file is.
    let (base, (text, find)) = references(absolute, folder, HAS_BASE.is_match(text), |base| match base {
        Some(base) => (rebase_attrs(text, base), String::new()),
        None => (text.to_string(), format!("<style>\n{}</style>", find_css(&opts.theme))),
    });
    // An HTML file keeps its own stylesheets, images and fonts from anywhere; scripts and plugins never run, also in
    // the copy opened in a browser.
    let add = format!(r#"<meta charset="utf-8">{base}{HTML_FILE_CSP}{find}"#);
    // After <head>, else <html>, else the doctype: anything before the doctype puts the page in quirks mode.
    let at = [&*HEAD, &*HTML, &*DOCTYPE].iter().find_map(|re| re.find(&text)).map_or(0, |m| m.end());
    format!("{}{add}{}", &text[..at], &text[at..])
}

/// Line numbers and code in a table, one row per line (`id="L<n>"`, the marked line `class="hit"`); highlighted
/// with syntect up to `HIGHLIGHT_LINES`, plain text after that, and cut off after `cap` lines.
/// `hint`: HTML above the table (a diagram file's hint line), or nothing.
fn source_page(
    text: &str,
    syntax: Option<&SyntaxReference>,
    title: &str,
    opts: &PageOptions,
    cap: usize,
    hint: &str,
) -> String {
    let builtin = if opts.theme.dark { "base16-ocean.dark" } else { "base16-ocean.light" };
    let theme: &Theme = opts.theme.syntax.as_ref().unwrap_or(&THEMES.themes[builtin]);
    let mut hl = syntax.map(|s| HighlightLines::new(s, theme));
    let mark = opts.line.map(|l| l as usize);
    let mut rows = String::with_capacity(text.len() * 4 + 1024);
    let mut cell = String::new();
    for (i, line) in LinesWithEndings::from(text).enumerate() {
        let n = i + 1;
        if n > cap {
            // the rows after the cap are left out; a `:line` past it marks the notice
            let total = LinesWithEndings::from(text).count();
            let hit = if mark.is_some_and(|m| m > cap) { format!(" {}", dom::HIT) } else { String::new() };
            write!(
                rows,
                "<tr class=\"{note}{hit}\"><td class=\"{num}\"></td><td class=\"{code}\">\u{2026} {} more lines not \
                 shown ({} in all). The rendered view shows the whole file.</td></tr>",
                thousands(total - cap),
                thousands(total),
                note = dom::NOTE,
                num = dom::NUM,
                code = dom::CODE,
            )
            .unwrap();
            break;
        }
        if n == HIGHLIGHT_LINES + 1 && hl.take().is_some() {
            write!(
                rows,
                "<tr class=\"{note}\"><td class=\"{num}\"></td><td class=\"{code}\">Highlighting stops at line {}; \
                 the lines after it are plain text.</td></tr>",
                thousands(HIGHLIGHT_LINES),
                note = dom::NOTE,
                num = dom::NUM,
                code = dom::CODE,
            )
            .unwrap();
        }
        cell.clear();
        let highlighted = hl.as_mut().is_some_and(|h| highlight_line(h, line, &mut cell).is_ok());
        if !highlighted {
            // A syntect error ends highlighting for the rest of the file; the line itself is shown plain.
            hl = None;
            cell.clear();
            cell.push_str(&esc(line.trim_end_matches(['\n', '\r'])));
        }
        let hit = if mark == Some(n) { format!(r#" class="{}""#, dom::HIT) } else { String::new() };
        let (id, num, code) = (dom::LINE, dom::NUM, dom::CODE);
        write!(rows, r#"<tr id="{id}{n}"{hit}><td class="{num}">{n}</td>"#).unwrap();
        write!(rows, r#"<td class="{code}">{cell}</td></tr>"#).unwrap();
    }
    let body = format!(r#"{hint}<table class="{}"><tbody>{rows}</tbody></table>"#, dom::SOURCE);
    template(opts, title, "", &SOURCE_CSS, "source", &body, "")
}

fn highlight_line(h: &mut HighlightLines, line: &str, out: &mut String) -> Result<(), syntect::Error> {
    let mut regions = h.highlight_line(line, &SYNTAXES)?;
    if let Some(last) = regions.last_mut() {
        last.1 = last.1.trim_end_matches(['\n', '\r']);
    }
    append_highlighted_html_for_styled_line(&regions, IncludeBackground::No, out)
}

/// `20000` -> `20,000`.
fn thousands(n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// `file://` URL of an absolute path: every byte outside `A-Za-z0-9-._~/` percent-encoded.
pub(crate) fn file_url(path: &Path) -> String {
    let mut url = String::from("file://");
    for &b in path.as_os_str().as_bytes() {
        if b.is_ascii_alphanumeric() || b"-._~/".contains(&b) {
            url.push(b as char);
        } else {
            write!(url, "%{b:02X}").unwrap();
        }
    }
    url
}

/// `file://` URL of a folder, ending in `/` (the base for its documents' relative references).
fn folder_url(dir: &Path) -> String {
    let mut url = file_url(dir);
    if !url.ends_with('/') {
        url.push('/');
    }
    url
}
