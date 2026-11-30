//! Every script peek runs in the page through `evaluateJavaScript` (page scripts are off). Each evaluates to a JSON
//! string and has the shape `(function (a) { <helpers> <body> })(<JSON>)`: the body is a constant, the helpers are
//! the snippets the scripts share (`HELPERS`), and everything that comes from outside (query text, coordinates,
//! marker, an element id) is the JSON value `a`, never code. Replies are read with `decode`.
//!
//! The selection (`selection`) lives in the page as `window.peekSel`, a DOM `Range` and its anchor that only peek's
//! script knows: nothing in the page is painted for it. The script answers with the text's rectangles, which peek
//! draws as overlay strips, and with the selected text, which peek copies.

use crate::base::model::{FindQuery, SelOp};
use serde::de::DeserializeOwned;
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::LazyLock;

/// The source view's DOM, as `page` writes it and the scripts read it: a `<table class="source">` of one
/// `<tr id="L<n>">` per line (the marked line also `class="hit"`), each a `<td class="n">` line number and a
/// `<td class="c">` of code, and past the highlighting limit a `<tr class="note">` that is no line of the file.
pub mod dom {
    /// The table's class.
    pub const SOURCE: &str = "source";
    /// The start of a line row's id: line 12 is `L12`.
    pub const LINE: &str = "L";
    /// The marked line's class.
    pub const HIT: &str = "hit";
    /// The note row's class.
    pub const NOTE: &str = "note";
    /// The line number cell's class.
    pub const NUM: &str = "n";
    /// The code cell's class.
    pub const CODE: &str = "c";
}

/// The elements whose text the walks over the page's text pass over, find and selection alike: what is never shown,
/// the source view's line numbers, its note row, which is no line of the file, and drawn diagrams.
pub const SKIP: &str = "script, style, noscript, template, td.n, tr.note, [data-drawn]";

/// What every script starts with: `DOM`, the source view's selectors (from `dom`), `SKIP`, and the snippets several
/// scripts share.
static HELPERS: LazyLock<String> = LazyLock::new(|| {
    let selectors = json!({
        "source": format!("table.{}", dom::SOURCE),
        "line": format!("tr[id^={}]", dom::LINE),
        "lineId": dom::LINE,
        "hit": format!("tr.{}", dom::HIT),
        "note": format!("tr.{}", dom::NOTE),
        "num": format!("td.{}", dom::NUM),
        "code": format!("td.{}", dom::CODE),
    });
    let skip = json!(SKIP);
    let skip = format!("// The walks over the page's text pass over these.\nconst SKIP = {skip};");
    format!("const DOM = {selectors};\n{skip}\n{SHARED}")
});

const SHARED: &str = r#"// Find's marks: every match, and the current one.
const unmark = () => { CSS.highlights.delete('peek-find'); CSS.highlights.delete('peek-cur'); };
// A document point at `y` (CSS px from the document's top) scrolled into the viewport, half a viewport down where the
// document allows (the view may not reach it: near the end, or a pane taller than the view); its y in the viewport.
const intoView = (y) => { window.scrollTo(0, Math.max(0, y - window.innerHeight / 2)); return y - window.scrollY; };
// The element a DOM point lies in: the node itself, or a text node's parent.
const elementOf = (node) => node.nodeType === 1 ? node : node.parentElement;
// The document's height in CSS px. The root's scrollHeight is never less than the viewport, which is a tile tall, so
// a page no taller than the viewport is as tall as the root element's box instead. At a page zoom the viewport is a
// fractional height: WebKit rounds scrollHeight up and innerHeight down, a px apart.
const docHeight = () => {
  const d = document.documentElement;
  if (!d) return 0;
  const h = d.scrollHeight;
  return h > window.innerHeight + 1 ? h : Math.min(h, Math.round(d.getBoundingClientRect().height));
};
"#;

/// A script's reply as `T`: `None` when there is none (the script failed) or it is not a `T`. A script's own `null` is
/// an answer: decode it as an `Option`.
pub fn decode<T: DeserializeOwned>(reply: Option<String>) -> Option<T> {
    serde_json::from_str(&reply?).ok()
}

/// `ready`'s reply: whether the page is the one asked for and complete, its height and the top hint (CSS px).
#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
pub struct ReadyReply(pub bool, pub f64, pub f64);

/// `find`'s reply: the number of matches (`-1` for a bad regular expression), the current one, and its top in
/// document CSS px (`-1` without one).
#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
pub struct FindReply(pub i64, pub i64, pub f64);

/// The width probe's reply: the page's own width and its height, CSS px.
#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
pub struct WidthReply(pub f64, pub f64);

/// A word character for "whole word": any letter, combining mark or digit (not only ASCII), or `_`.
const WORD_CHAR: &str = r"[\p{L}\p{M}\p{N}_]";

/// Searches the page's text as one string, so a match may span elements (highlighted source puts every token in
/// its own span); a line break stands between blocks. `window.peekFind` keeps the text (collected once per page:
/// page scripts are off, so the DOM does not change), the last query's matches, and the marked window: at most
/// `LIMIT` matches around the current one are marked, and stepping inside that window only moves the current mark.
const FIND: &str = r#"  const LIMIT = 10000;
  const BLOCK = 'address, article, aside, blockquote, body, dd, details, div, dl, dt, fieldset, figcaption, figure, '
    + 'footer, form, h1, h2, h3, h4, h5, h6, header, hr, li, main, nav, ol, p, pre, section, summary, table, td, '
    + 'th, tr, ul';
  let st = window.peekFind;
  if (!st) {
    const nodes = [], starts = [], parts = [];
    let len = 0, last = null;
    // No filter function: Chrome refuses a DOM callback while page scripts are off. An element matching SKIP is
    // passed over with its subtree here instead: the walk goes on at its next sibling, or an ancestor's.
    const walk = document.createTreeWalker(document.body || document.documentElement,
      NodeFilter.SHOW_ELEMENT | NodeFilter.SHOW_TEXT);
    const past = () => {
      for (;;) {
        const s = walk.nextSibling();
        if (s) return s;
        if (!walk.parentNode()) return null;
      }
    };
    for (let n = walk.nextNode(); n;) {
      if (n.nodeType === 1 && n.matches(SKIP)) { n = past(); continue; }
      if (n.nodeType === 3 && n.data) {
        const block = n.parentElement.closest(BLOCK);
        if (block !== last && len) { parts.push('\n'); len += 1; }
        last = block;
        nodes.push(n); starts.push(len); parts.push(n.data); len += n.data.length;
      }
      n = walk.nextNode();
    }
    st = window.peekFind = { nodes, starts, text: parts.join(''), src: null, flags: null, ms: [], all: null, lo: 0 };
  }
  if (st.src !== a.src || st.flags !== a.flags) {
    unmark();
    st.src = null; st.ms = []; st.all = null;
    if (!a.src) return JSON.stringify([0, 0, -1]);
    let re;
    try { re = new RegExp(a.src, a.flags); } catch (e) { return JSON.stringify([-1, 0, -1]); }
    for (const m of st.text.matchAll(re)) {
      if (m[0].length) st.ms.push(m.index, m.index + m[0].length);
    }
    st.src = a.src; st.flags = a.flags;
  }
  const count = st.ms.length / 2;
  if (!count) return JSON.stringify([0, 0, -1]);
  const at = (off, end) => {
    let lo = 0, hi = st.starts.length - 1;
    while (lo < hi) { const mid = (lo + hi + 1) >> 1; if (st.starts[mid] <= off) lo = mid; else hi = mid - 1; }
    const n = st.nodes[lo], o = off - st.starts[lo];
    if (o <= n.data.length) return [n, o];
    return end ? [n, n.data.length] : [st.nodes[lo + 1], 0];
  };
  const range = (k) => {
    const r = new Range(), s = at(st.ms[2 * k], false), e = at(st.ms[2 * k + 1], true);
    r.setStart(s[0], s[1]); r.setEnd(e[0], e[1]);
    return r;
  };
  const i = ((a.index % count) + count) % count;
  if (!st.all || i < st.lo || i >= st.lo + LIMIT) {
    st.lo = Math.max(0, Math.min(i - LIMIT / 2, count - LIMIT));
    st.all = new Highlight();
    for (let k = st.lo; k < Math.min(count, st.lo + LIMIT); k++) st.all.add(range(k));
    CSS.highlights.set('peek-find', st.all);
  }
  const cur = range(i);
  const strong = new Highlight(cur);
  strong.priority = 1;
  CSS.highlights.set('peek-cur', strong);
  return JSON.stringify([count, i, Math.round(cur.getBoundingClientRect().top + window.scrollY)]);"#;

/// Removes the marks and forgets the query; the page's collected text stays for the next search.
const FIND_CLEAR: &str = r#"unmark();
const st = window.peekFind;
if (st) { st.src = null; st.ms = []; st.all = null; }
return JSON.stringify(null);"#;

const HIT: &str = r#"  const e = document.elementFromPoint(a.x, intoView(a.y));
  const link = e && e.closest('a[href]');
  if (!link) return JSON.stringify(null);
  const raw = link.getAttribute('href');
  if (raw.startsWith('#')) return JSON.stringify(raw);
  try { return JSON.stringify(new URL(raw, document.baseURI).href); } catch (err) { return JSON.stringify(raw); }"#;

/// The first element under the middle of the viewport, scanning down from the top past margins; the offset is how
/// far the viewport top lies into it, as a fraction of its height, so it survives a re-layout.
const ANCHOR: &str = r#"  const all = document.getElementsByTagName('*');
  for (let y = 1; y < window.innerHeight; y += 8) {
    const e = document.elementFromPoint(window.innerWidth / 2, y);
    if (!e || e === document.body || e === document.documentElement) continue;
    const r = e.getBoundingClientRect();
    if (r.height > 0) return JSON.stringify([Array.prototype.indexOf.call(all, e), -r.top / r.height]);
  }
  return JSON.stringify([-1, 0]);"#;

const RESTORE: &str = r#"  const e = document.getElementsByTagName('*')[a[0]];
  if (!e) return JSON.stringify(null);
  const r = e.getBoundingClientRect();
  return JSON.stringify(Math.max(0, Math.round(r.top + window.scrollY + a[1] * r.height)));"#;

/// The top hint puts the marked source line a third of the way down the viewport.
const READY: &str = r#"  const hit = document.querySelector(DOM.hit);
  const ready = location.search === a.search && document.readyState === 'complete';
  const y = hit ? hit.getBoundingClientRect().top + window.scrollY - window.innerHeight / 3 : 0;
  return JSON.stringify([ready, docHeight(), Math.max(0, Math.round(y))]);"#;

/// The selection: `window.peekSel = { anchor, range }`, a point and a `Range` that only this script touches. Points
/// come in document px; the point ops scroll their point into the viewport and take `caretRangeFromPoint` there;
/// when it finds nothing the state stays as it is. Replies: rectangles
/// `[[x, y, w, h], ...]` in document CSS px (`word`, `extend`, `rects`), the text or null (`text`), null otherwise.
const SEL: &str = r#"  const st = window.peekSel || (window.peekSel = { anchor: null, range: null });
  // The document point, scrolled into the viewport first as `hit` does; only the point ops scroll.
  const point = () => {
    const y = intoView(a.y);
    const r = document.caretRangeFromPoint(a.x, y);
    if (!r) return null;
    // Below or above all text WebKit may answer with the body itself, even with its start under the last line (in
    // the source view's number column): that point is the document's end or start.
    const body = document.body, at = r.startContainer;
    if (body && (at === body || at === document.documentElement)) {
      const last = body.lastElementChild, first = body.firstElementChild;
      if (last && y >= last.getBoundingClientRect().bottom) return { node: body, offset: body.childNodes.length };
      if (first && y < first.getBoundingClientRect().top) return { node: body, offset: 0 };
    }
    return { node: r.startContainer, offset: r.startOffset };
  };
  // In the source view a line number is no text: an end of the selection on one stands for that line's code, from
  // its start (`atEnd` false) or to its end.
  const code = (p, atEnd) => {
    const el = elementOf(p.node);
    const n = el && el.closest(DOM.num);
    const c = n && n.parentElement.querySelector(DOM.code);
    return c ? { node: c, offset: atEnd ? c.childNodes.length : 0 } : p;
  };
  const rects = () => {
    const out = [], range = st.range;
    if (!range || range.collapsed) return out;
    const root = range.commonAncestorContainer;
    const nodes = [];
    if (root.nodeType === 3) {
      nodes.push(root);
    } else {
      // Only the text nodes from the range's start to its end: a selection across two blocks of a flat page has the
      // body for its common ancestor, and the whole document's nodes are not the range's. No ordering of positions
      // either (it costs the siblings' count): the walk starts at the start's node and stops at the end's.
      const after = (n) => { for (; n && n !== root; n = n.parentNode) if (n.nextSibling) return n.nextSibling; return null; };
      const sc = range.startContainer, so = range.startOffset, ec = range.endContainer, eo = range.endOffset;
      // the first node at or after the start; the first text node past the end (null: none left under the root)
      const first = sc.nodeType === 3 ? sc : so < sc.childNodes.length ? sc.childNodes[so] : after(sc);
      const past = ec.nodeType === 3 ? null : eo < ec.childNodes.length ? ec.childNodes[eo] : after(ec);
      const walk = document.createTreeWalker(root, NodeFilter.SHOW_TEXT);
      // The node past the end may hold no text (a rule, an image, an empty cell): its next text node is the stop, or
      // the walk would not meet it and would run to the page's end.
      let stop = null;
      if (past) {
        walk.currentNode = past;
        stop = past.nodeType === 3 ? past : walk.nextNode();
      }
      walk.currentNode = first || root;
      let n = first && first.nodeType === 3 ? first : first ? walk.nextNode() : null;
      for (; n; n = walk.nextNode()) {
        if (n === stop) break;
        nodes.push(n);
        if (n === ec) break;
      }
    }
    for (const n of nodes) {
      if (n.parentElement && n.parentElement.closest(SKIP)) continue;
      // the part of this text node inside the range
      const part = new Range();
      part.setStart(n, n === range.startContainer ? range.startOffset : 0);
      part.setEnd(n, n === range.endContainer ? range.endOffset : n.data.length);
      for (const r of part.getClientRects()) {
        if (r.width > 0 && r.height > 0) out.push([r.left + window.scrollX, r.top + window.scrollY, r.width, r.height]);
      }
    }
    return out;
  };
  // The source view: the code cells of the rows the range touches, each clipped to the range, one line each.
  const sourceText = (table) => {
    const range = st.range;
    const rows = Array.prototype.slice.call(table.rows);
    const rowOf = (node, fallback) => {
      const el = elementOf(node);
      const tr = el && el.closest('tr');
      return tr && rows.indexOf(tr) >= 0 ? rows.indexOf(tr) : fallback;
    };
    const lines = [];
    // the last row once, not on every pass: each lookup scans the rows
    const last = rowOf(range.endContainer, rows.length - 1);
    for (let i = rowOf(range.startContainer, 0); i <= last; i++) {
      const cell = rows[i].matches(DOM.note) ? null : rows[i].querySelector(DOM.code);
      if (!cell) continue;
      // the range ends before this cell, or starts after it
      if (range.comparePoint(cell, 0) > 0 || range.comparePoint(cell, cell.childNodes.length) < 0) continue;
      const part = new Range();
      part.selectNodeContents(cell);
      if (range.compareBoundaryPoints(Range.START_TO_START, part) > 0) part.setStart(range.startContainer, range.startOffset);
      if (range.compareBoundaryPoints(Range.END_TO_END, part) < 0) part.setEnd(range.endContainer, range.endOffset);
      lines.push(part.toString());
    }
    return lines.join('\n');
  };
  switch (a.op) {
    case 'press': {
      const p = point();
      if (p) st.anchor = p;
      return JSON.stringify(null);
    }
    case 'extend': {
      const p = point();
      if (p) {
        if (!st.anchor) st.anchor = p;
        // a collapsed range at the anchor tells which of the two points comes first
        const probe = new Range();
        probe.setStart(st.anchor.node, st.anchor.offset);
        probe.collapse(true);
        const first = probe.comparePoint(p.node, p.offset) >= 0 ? [st.anchor, p] : [p, st.anchor];
        const start = code(first[0], false), end = code(first[1], true);
        const range = new Range();
        range.setStart(start.node, start.offset);
        range.setEnd(end.node, end.offset);
        st.range = range;
      }
      return JSON.stringify(rects());
    }
    case 'word': {
      const p = point();
      if (p && p.node.nodeType === 3 && p.node.data) {
        // The word segment holding the offset; at the node's end, the last one. At a boundary the offset also lies
        // just after the previous segment (a click on a word's right half reports it): a word beats a space or
        // punctuation there.
        let hit = null, prev = null;
        for (const seg of new Intl.Segmenter(undefined, { granularity: 'word' }).segment(p.node.data)) {
          if (seg.index + seg.segment.length > p.offset) { hit = seg; break; }
          prev = seg;
        }
        if (!hit) hit = prev;
        else if (!hit.isWordLike && prev && prev.isWordLike && prev.index + prev.segment.length === p.offset) hit = prev;
        if (hit) {
          const range = new Range();
          range.setStart(p.node, hit.index);
          range.setEnd(p.node, hit.index + hit.segment.length);
          st.range = range;
          st.anchor = { node: p.node, offset: hit.index };
        }
      }
      return JSON.stringify(rects());
    }
    case 'rects':
      return JSON.stringify(rects());
    case 'text': {
      const range = st.range;
      if (!range) return JSON.stringify(null);
      // the source view's lines whenever the selection touches its table, wherever its ends lie (a selection that
      // reaches past the file's end ends at the body)
      const table = document.querySelector(DOM.source);
      if (table && range.intersectsNode(table)) return JSON.stringify(sourceText(table));
      // Safari's own rendering of the text: select the range, read it, and empty the selection again
      const sel = window.getSelection();
      sel.removeAllRanges();
      sel.addRange(range);
      const text = sel.toString();
      sel.removeAllRanges();
      return JSON.stringify(text);
    }
    default:
      st.anchor = null;
      st.range = null;
      return JSON.stringify(null);
  }"#;

const IMAGES_PENDING: &str =
    "return JSON.stringify(Array.prototype.filter.call(document.images, (i) => !i.complete).length);";

/// The view's top to `a.top` (CSS px), then where it stopped: WebKit stops short of a fractional position, and of
/// the document's end.
const SCROLL_PROBE: &str = "window.scrollTo(0, a.top);\nreturn JSON.stringify(window.scrollY);";

/// The view's top to `a.top`, then the source line at its top left, as text (`"12"`), or null.
const TOP_SOURCE_LINE: &str = r#"window.scrollTo(0, a.top);
const e = document.elementFromPoint(40, 4);
const tr = e && e.closest(DOM.line);
return JSON.stringify(tr ? tr.id.slice(DOM.lineId.length) : null);"#;

const ELEMENT_TOP: &str = r#"const e = document.getElementById(a.id);
return JSON.stringify(e ? e.getBoundingClientRect().top + window.scrollY : -1);"#;

const WIDTH_PROBE: &str = "return JSON.stringify([window.innerWidth, docHeight()]);";

fn call(body: &str, args: &Value) -> String {
    format!("(function (a) {{\n{}{body}\n}})({args})", *HELPERS)
}

/// A number as JSON: NaN and infinity are not JSON, so they become 0 rather than null or a bare word in the script.
fn num(v: f64) -> f64 {
    if v.is_finite() { v } else { 0.0 }
}

/// The regular expression source for a query: the text itself when `regex` is set, else the text with its regex
/// syntax escaped; wrapped in Unicode-aware word boundaries when `word` is set. Empty text stays empty.
fn source(q: &FindQuery) -> String {
    if q.text.is_empty() {
        return String::new();
    }
    let mut src = String::new();
    if q.regex {
        src.push_str(&q.text);
    } else {
        for c in q.text.chars() {
            if r"\^$.|?*+()[]{}".contains(c) {
                src.push('\\');
            }
            src.push(c);
        }
    }
    if q.word {
        src = format!("(?<!{WORD_CHAR})(?:{src})(?!{WORD_CHAR})");
    }
    src
}

/// Mark every match (CSS Custom Highlight API) and make match `index` current: `[count, index, y]`; no match
/// `[0, 0, -1]`; an invalid regular expression `[-1, 0, -1]`. `index` may be negative or past the end; the reply
/// carries it normalised. `y` is the current match's top in document CSS px.
pub fn find(q: &FindQuery, index: i64) -> String {
    let flags = if q.case { "gu" } else { "gui" };
    call(FIND, &json!({ "src": source(q), "flags": flags, "index": index }))
}

pub fn find_clear() -> String {
    call(FIND_CLEAR, &Value::Null)
}

/// The `href` of the link under the document point (CSS px from the document's top left), or `null`. The script
/// scrolls the point into the viewport first. A link within the page (`#...`) comes back as written; any other is
/// resolved to an absolute URL.
pub fn hit(x_css: f64, y_doc: f64) -> String {
    call(HIT, &json!({ "x": x_css, "y": y_doc }))
}

/// The element at the top of the viewport once the view's top is scrolled to `top_css` (CSS px), to keep the reading
/// position: `[element index, offset]`, the index among `document.getElementsByTagName('*')`, the offset a fraction of
/// its height. `[-1, 0]` if none.
pub fn scroll_anchor(top_css: f64) -> String {
    call(&format!("window.scrollTo(0, a.top);\n{ANCHOR}"), &json!({ "top": num(top_css) }))
}

/// The scroll y that puts the element from `scroll_anchor` back at the top, or `null` when it is gone. Anything that
/// is not a `scroll_anchor` reply gives `null`.
pub fn restore(anchor_json: &str) -> String {
    match decode::<(i64, f64)>(Some(anchor_json.to_string())) {
        Some((index, offset)) if index >= 0 && offset.is_finite() => call(RESTORE, &json!([index, offset])),
        _ => "JSON.stringify(null)".to_string(),
    }
}

/// `[ready, height, topHint]`, the height `docHeight`'s: ready when the page URL carries `?peek=<marker>` and
/// `readyState` is complete.
pub fn ready(marker: u64) -> String {
    call(READY, &json!({ "search": format!("?peek={marker}") }))
}

/// Number of images not finished loading.
pub fn images_pending() -> String {
    call(IMAGES_PENDING, &Value::Null)
}

/// Scroll the view's top to `top_css` (CSS px) and tell where it stopped (`f64`, CSS px): a capture's or a
/// screenshot's first step.
pub fn scroll_probe(top_css: f64) -> String {
    call(SCROLL_PROBE, &json!({ "top": num(top_css) }))
}

/// The screenshot's line probe: scroll the view's top to `top_css`, then the source line at its top left
/// (`Option<String>`), which names the screenshot.
pub fn top_source_line(top_css: f64) -> String {
    call(TOP_SOURCE_LINE, &json!({ "top": num(top_css) }))
}

/// The top in document CSS px of the element whose id is `id` (`f64`), or -1 when there is none: where a link to
/// `#id` scrolls.
pub fn element_top(id: &str) -> String {
    call(ELEMENT_TOP, &json!({ "id": id }))
}

/// `WidthReply`: the page's own width, which tells when a frame or zoom change has taken effect, and its height.
pub fn width_probe() -> String {
    call(WIDTH_PROBE, &Value::Null)
}

/// The selection script doing `op`. The point ops (`Press`, `Word`, `Extend`) scroll their point into the viewport
/// first; the others do not scroll (rectangles come back in document CSS px either way). A coordinate that is not
/// finite is sent as 0.
pub fn selection(op: SelOp) -> String {
    let args = match op {
        SelOp::Press { x, y } => json!({ "op": "press", "x": num(x), "y": num(y) }),
        SelOp::Word { x, y } => json!({ "op": "word", "x": num(x), "y": num(y) }),
        SelOp::Extend { x, y } => json!({ "op": "extend", "x": num(x), "y": num(y) }),
        SelOp::Rects => json!({ "op": "rects" }),
        SelOp::Text => json!({ "op": "text" }),
        SelOp::Clear => json!({ "op": "clear" }),
    };
    call(SEL, &args)
}
