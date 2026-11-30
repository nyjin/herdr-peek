//! The scripts that draw a page's diagrams (spec "Drawing diagrams in the page"), evaluated by peek like every other
//! script of its own: page scripts stay off. In order, for a page whose build reports renderers to run:
//!
//! 1. `shim`: timers and `queueMicrotask` that need no callback from the engine (Chrome with scripts off runs only
//!    promise jobs), `window.trustedTypes` hidden (DOMPurify would make a policy Chrome refuses), and the stand-in
//!    `Worker` D2 runs with.
//! 2. `library` per kind: the pinned files, with the text changes they need, and the kind's adapter.
//! 3. `run`: each adapter on every container of its kind not drawn yet.
//! 4. `progress` on every poll: the queued timers that are due run, and the answer says what is left.
//! 5. `give_up` at the time limit; `drawn` once the page shows, for the drawings cache.
//!
//! The page build writes the containers (`page`): `<div class="peek-diagram" data-renderer="<id>" data-key="<hex>">`
//! holding the block's `<pre><code>`, and for inline math `<span class="peek-math" data-renderer="math"
//! data-display="false">`. A block's text is read from its container in the page, never put in a script.
use crate::services::renderers::{self, renderer, Kind};
use regex::Regex;
use serde_json::json;
use std::collections::HashMap;
use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex};

/// Raised whenever an adapter changes what it draws, so drawings cached by the old adapter are not reused (it is
/// part of the drawings cache's key).
pub const ADAPTER_REVISION: u32 = 2;

/// D2's `index.js` as a classic script: the module's `export{<name> as D2}` dropped, its body wrapped in a function
/// of its own (its top-level `var`s stay inside), and the class put on `globalThis`. An error when the file does not
/// end in that export: a pin whose file changed shape is not evaluated half changed.
pub fn d2_classic(module: &str) -> io::Result<String> {
    static EXPORT: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"export\s*\{\s*([A-Za-z_$][\w$]*)\s+as\s+D2\s*\}\s*;?\s*$").unwrap());
    let m = EXPORT.captures(module).ok_or_else(|| shape("index.js does not end in export{… as D2}"))?;
    let body = &module[..m.get(0).unwrap().start()];
    Ok(format!("(() => {{\n{body}\n;globalThis.D2 = {};\n}})();", &m[1]))
}

/// D2's `worker.js` (TinyGo's `wasm_exec` and the message handler) to run on the main thread: its one call
/// `<f>(!1,self,…)`, which would start the handler on the worker's global, becomes `globalThis.__d2Start(port)`, and
/// a trailing `export{…}` goes. An error when that call is not there exactly once.
pub fn d2_worker_on_main(worker: &str) -> io::Result<String> {
    static CALL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"([A-Za-z_$][\w$]*)\(!1,self,").unwrap());
    static EXPORT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"export\s*\{[^}]*\}\s*;?\s*$").unwrap());
    let calls: Vec<_> = CALL.captures_iter(worker).collect();
    let [call] = calls.as_slice() else {
        return Err(shape("worker.js does not start its handler once with (!1,self,…)"));
    };
    let whole = call.get(0).unwrap();
    let started = format!("globalThis.__d2Start=(self)=>{}(!1,self,", &call[1]);
    let changed = format!("{}{started}{}", &worker[..whole.start()], &worker[whole.end()..]);
    let body = EXPORT.replace(&changed, "");
    Ok(format!("(() => {{\n{body}\n}})();"))
}

/// KaTeX's stylesheet with its fonts (`url(fonts/…)`, which would resolve against the page's `<base>`) at absolute
/// `file://` URLs in `fonts_dir`.
pub fn katex_css(css: &str, fonts_dir: &Path) -> String {
    css.replace("url(fonts/", &format!("url({}/", crate::services::page::file_url(fonts_dir)))
}

fn shape(what: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, what.to_string())
}

/// The libraries read so far, by cache, kind and version, each with the hold that keeps its version from pruning.
type Libraries = HashMap<(PathBuf, Kind, &'static str), (Arc<str>, Option<File>)>;
static LIBRARIES: LazyLock<Mutex<Libraries>> = LazyLock::new(|| Mutex::new(HashMap::new()));

/// The pinned files of `kind` in `cache` as one script, with their text changes made and the kind's adapter after
/// them, answering `'ok'` when it ran through. Read once per process for each cache and version, and held
/// (`renderers::hold`) from then on.
pub fn library(cache: &Path, kind: Kind) -> io::Result<Arc<str>> {
    let r = renderer(kind);
    let key = (cache.to_path_buf(), kind, r.version);
    if let Some((text, _)) = LIBRARIES.lock().unwrap().get(&key) {
        return Ok(text.clone());
    }
    let dir = cache.join(kind.id()).join(r.version);
    let read = |local: &str| {
        std::fs::read_to_string(dir.join(local))
            .map_err(|e| io::Error::new(e.kind(), format!("{} {}: {e}", kind.label(), local)))
    };
    let (lib, adapter) = match kind {
        Kind::Mermaid => (read("mermaid.min.js")?, MERMAID.to_string()),
        Kind::Graphviz => (read("viz-global.js")?, GRAPHVIZ.to_string()),
        Kind::D2 => {
            let worker = d2_worker_on_main(&read("worker.js")?)?;
            let index = d2_classic(&read("index.js")?)?;
            (format!("{worker}\n{index}"), D2.to_string())
        }
        Kind::Math => {
            let css = katex_css(&read("katex.min.css")?, &dir.join("fonts"));
            (read("katex.min.js")?, MATH.replace("__PEEK_KATEX_CSS__", &json!(css).to_string()))
        }
    };
    let text: Arc<str> = format!("{lib}\n;{adapter}\n;'ok'").into();
    let hold = renderers::hold(cache, r);
    let mut held = LIBRARIES.lock().unwrap();
    let entry = held.entry(key).or_insert((text, hold));
    Ok(entry.0.clone())
}

/// Each adapter: `setup(dark)` once a load, then `draw(text, id, dark, display)` per distinct block, answering the
/// HTML that goes in the container. Registered on `window.__peekAdapters`.
const MERMAID: &str = r#"(window.__peekAdapters = window.__peekAdapters || {}).mermaid = {
  setup: async (dark) => {
    // a block with an error shows its code and the message; Mermaid's own error drawing would land in the body
    mermaid.initialize({
      startOnLoad: false, securityLevel: 'strict', theme: dark ? 'dark' : 'default', suppressErrorRendering: true,
    });
  },
  // Mermaid scopes the drawing's styles and markers to `id`; what a failed render leaves in the body goes
  draw: async (text, id) => {
    try { return (await mermaid.render(id, text)).svg; }
    finally { for (const p of ['d', 'i']) { const n = document.getElementById(p + id); if (n) n.remove(); } }
  },
};"#;

/// Graphviz assumes a white background: on a dark page its drawing sits on a light card.
const GRAPHVIZ: &str = r#"(window.__peekAdapters = window.__peekAdapters || {}).graphviz = {
  setup: async () => { window.__peekViz = await Viz.instance(); },
  draw: async (text, id, dark) => {
    // labels in a font of the metrics viz.js measured them with
    const font = { fontname: 'Helvetica,Arial,sans-serif' };
    const svg = window.__peekViz.renderString(text, {
      format: 'svg', graphAttributes: font, nodeAttributes: font, edgeAttributes: font,
    });
    return __peekCard(svg, dark);
  },
};"#;

/// D2 with no worker of its own (its worker never answers in Chrome): the worker's code runs on the main thread
/// through the shim's stand-in `Worker`, restored once the instance has it. Its drawing has no size of its own: it is
/// given one in CSS, its natural width at most, no taller than 80% of the viewport and no wider than its container, so
/// a cached drawing fits a pane of another size too.
const D2: &str = r#"(window.__peekAdapters = window.__peekAdapters || {}).d2 = {
  setup: async () => {
    const restore = __peekFakeWorker();
    try { window.__peekD2 = new D2(); } finally { restore(); }
    await window.__peekD2.ready;
  },
  draw: async (text, id, dark) => {
    const svg = await window.__peekD2.renderSVG(text);
    const box = document.createElement('div');
    box.innerHTML = svg;
    const s = box.querySelector('svg');
    const vb = s && s.viewBox && s.viewBox.baseVal;
    if (vb && vb.width > 0 && vb.height > 0) {
      s.removeAttribute('width');
      s.removeAttribute('height');
      const vh = (80 * vb.width / vb.height).toFixed(3);
      s.setAttribute('style', 'width: min(' + Math.round(vb.width) + 'px, ' + vh + 'vh); max-width: 100%; height: auto;');
    }
    return __peekCard(box.innerHTML, dark);
  },
};"#;

/// KaTeX in the page's text colour; its stylesheet (`__PEEK_KATEX_CSS__`, the JSON text) goes in once.
const MATH: &str = r#"(window.__peekAdapters = window.__peekAdapters || {}).math = {
  setup: async () => {
    if (document.getElementById('peek-katex-css')) return;
    const s = document.createElement('style');
    s.id = 'peek-katex-css';
    s.textContent = __PEEK_KATEX_CSS__;
    document.head.appendChild(s);
  },
  draw: async (text, id, dark, display) =>
    katex.renderToString(text, { displayMode: display, throwOnError: false, output: 'html' }),
};"#;

/// What every load evaluates before any library.
const SHIM: &str = r#"(() => {
  // DOMPurify (in Mermaid) makes a Trusted Types policy when this exists, and Chrome refuses its callbacks
  Object.defineProperty(window, 'trustedTypes', { value: undefined, configurable: true });
  // Timers the engine need not call: queued, and run by __peekPump, which every progress poll calls
  const q = new Map(); let next = 1;
  const add = (fn, ms, args, every) => {
    const id = next++;
    q.set(id, { fn, at: performance.now() + (ms | 0), args, every });
    return id;
  };
  window.setTimeout = (fn, ms, ...args) => add(fn, ms, args, 0);
  window.setInterval = (fn, ms, ...args) => add(fn, ms, args, Math.max(1, ms | 0));
  window.clearTimeout = window.clearInterval = (id) => { q.delete(id); };
  window.requestAnimationFrame = (fn) => add(() => fn(performance.now()), 16, [], 0);
  window.cancelAnimationFrame = (id) => { q.delete(id); };
  // a promise job, which runs where a callback the engine calls does not
  window.queueMicrotask = (fn) => { Promise.resolve().then(() => fn()); };
  window.__peekPump = () => {
    const now = performance.now();
    for (const [id, t] of [...q]) {
      if (t.at > now) continue;
      if (t.every) t.at = now + t.every; else q.delete(id);
      try { if (typeof t.fn === 'function') t.fn(...t.args); } catch (e) {}
    }
    return q.size;
  };
  // D2's worker, on the main thread: messages both ways as promise jobs. Answers the function that restores Worker.
  window.__peekFakeWorker = () => {
    const real = window.Worker;
    window.Worker = class {
      constructor() {
        const outer = this;
        this.port = { postMessage: (m) => Promise.resolve().then(() => outer.onmessage && outer.onmessage({ data: m })) };
        globalThis.__d2Start(this.port);
      }
      postMessage(m) { const p = this.port; Promise.resolve().then(() => p.onmessage && p.onmessage({ data: m })); }
      terminate() {}
    };
    return () => { window.Worker = real; };
  };
  // A drawing that assumes a white background, on a light card on a dark page
  window.__peekCard = (svg, dark) => dark
    ? '<div style="display:inline-block;max-width:100%;box-sizing:border-box;background:#fff;border-radius:8px;padding:12px">' + svg + '</div>'
    : svg;
  return 'ok';
})()"#;

/// The script evaluated before any library on a load: see the module's notes.
pub fn shim() -> &'static str {
    SHIM
}

/// Starts each adapter of `kinds` on every container of its kind with no `data-drawn` (one at a time: D2 and Mermaid
/// both work on the main thread). Containers with the same key are drawn once, as one: Mermaid removes an element
/// of the id it draws. Each block draws in its own `try`: a drawn one gets `data-drawn` and its drawing, a failed one
/// keeps its code with the error under it. `window.__peekDiagrams` counts what is left and what failed.
pub fn run(kinds: &[Kind], dark: bool) -> String {
    run_within(kinds, dark, LIMIT_MS)
}

/// How long a page's diagrams may take to draw: then the blocks not drawn yet show their code and "renderer timed
/// out", and the page shows.
pub const LIMIT_MS: f64 = 5_000.0;

/// `run` with the time limit `limit_ms` (tests).
pub fn run_within(kinds: &[Kind], dark: bool, limit_ms: f64) -> String {
    let ids: Vec<&str> = kinds.iter().map(|k| k.id()).collect();
    format!("({RUN})({})", json!({ "kinds": ids, "dark": dark, "limit": limit_ms }))
}

const RUN: &str = r#"function (a) {
  const st = window.__peekDiagrams = { left: 0, failed: 0, over: false, fresh: [] };
  // past this time the blocks not drawn yet are given up, so a page of many blocks shows within the limit
  const end = performance.now() + a.limit;
  const fail = (els, msg) => {
    for (const el of els) {
      if (el.hasAttribute('data-drawn') || el.hasAttribute('data-failed')) continue;
      el.setAttribute('data-failed', '');
      const p = document.createElement(el.tagName === 'SPAN' ? 'span' : 'p');
      p.className = 'peek-diagram-error';
      p.textContent = msg;
      el.appendChild(p);
    }
  };
  const jobs = [];
  for (const kind of a.kinds) {
    const groups = new Map();
    for (const el of document.querySelectorAll('[data-renderer="' + kind + '"]:not([data-drawn]):not([data-failed])')) {
      // math has no key: each of its blocks is its own
      const key = el.getAttribute('data-key') || ('n' + groups.size);
      if (!groups.has(key)) groups.set(key, []);
      groups.get(key).push(el);
    }
    if (groups.size) jobs.push([kind, groups]);
    st.left += groups.size;
  }
  (async () => {
    for (const [kind, groups] of jobs) {
      const ad = (window.__peekAdapters || {})[kind];
      let setupErr = ad ? null : 'the ' + kind + ' renderer did not load';
      if (ad) { try { await ad.setup(a.dark); } catch (e) { setupErr = String((e && e.message) || e); } }
      for (const [key, els] of groups) {
        if (st.over) return;
        if (performance.now() > end) {
          st.failed += 1;
          fail(els, 'renderer timed out');
          st.left -= 1;
          continue;
        }
        try {
          if (setupErr) throw new Error(setupErr);
          const first = els[0];
          const text = (first.querySelector('code') || first).textContent;
          const display = first.getAttribute('data-display') !== 'false';
          const html = await ad.draw(text, 'peek-' + key, a.dark, display, first);
          if (st.over) return;
          for (const el of els) { el.innerHTML = html; el.setAttribute('data-drawn', ''); }
          if (first.hasAttribute('data-key')) st.fresh.push([key, text, html]);
        } catch (e) {
          if (st.over) return;
          st.failed += 1;
          fail(els, String((e && e.message) || e).slice(0, 500));
        }
        st.left -= 1;
      }
    }
  })();
  return 'ok';
}"#;

/// Runs the queued timers that are due, then answers `[left, failed]` (JSON); `null` before `run`.
pub fn progress() -> String {
    "(() => { if (window.__peekPump) window.__peekPump(); const s = window.__peekDiagrams; \
     return JSON.stringify(s ? [s.left, s.failed] : null); })()"
        .to_string()
}

/// Marks every container still undrawn with "renderer timed out", and stops the drawings still running from
/// landing later.
pub fn give_up() -> String {
    r#"(() => {
  const s = window.__peekDiagrams; if (s) s.over = true;
  for (const el of document.querySelectorAll('[data-renderer]:not([data-drawn]):not([data-failed])')) {
    el.setAttribute('data-failed', '');
    const p = document.createElement(el.tagName === 'SPAN' ? 'span' : 'p');
    p.className = 'peek-diagram-error';
    p.textContent = 'renderer timed out';
    el.appendChild(p);
  }
  return 'ok';
})()"#
        .to_string()
}

/// `[[key, text, html], …]` (JSON): the drawings made on this load and the text each drew, for the drawings cache.
pub fn drawn() -> String {
    "(() => { const s = window.__peekDiagrams; return JSON.stringify(s ? s.fresh : []); })()".to_string()
}
