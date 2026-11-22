# peek layered core: implementation plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or
> superpowers:executing-plans to implement this plan task by task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Reorganise peek into the layers base → services → core → entry, plus adapters, without changing
behaviour. The viewer's logic becomes a platform-neutral `handle(Event) -> Vec<Effect>` core with unit tests.

**Architecture:**

- **Pieces first, then the shell.** Types and pure helpers move down into `src/base/`, and neutral modules into
  `src/services/`. Then the viewer's state is split into tested sub-states in `src/core/`.
- **Strangling the viewer.** Each function in `src/mac/viewer.rs` becomes a core method that returns effects. A
  neutral executor in `src/driver/` runs those effects through the platform traits. When every function has moved,
  `viewer.rs` is gone and the driver feeds events into one `handle`.

**Tech Stack:** Rust 2021, one crate, objc2 WebKit on macOS, `cargo test` on macOS and in a Linux container
(colima, `rust:1-bookworm`).

**Spec:** `docs/superpowers/specs/2026-11-21-peek-layered-core-design.md`. Read it first. It holds:

- the layer table;
- the sub-state table;
- the event and effect sketch;
- the nine behaviour decisions;
- "Left to the builder".

## Global Constraints

- Everything in the repository is English; `tests/language.rs` enforces it.
- Behaviour stays as on main. The only changes are the spec's behaviour decisions 1–9. Each is its own `fix:`
  commit with a test, except decision 1, which keeps today's behaviour and only names the rules.
- Each task ends with all of these green and quiet:
  - `cargo build` without warnings;
  - `cargo test` on macOS;
  - `scripts/test-linux.sh` (Task 1 adds it);
  - `cargo build --release`.
- No new crates. The only dependency change: `notify` moves from the macOS-only table to `[dependencies]` (Task 8).
- One crate; no Cargo workspace. `herdr-plugin.toml`, `bin/peek`, the release scripts and the CLI stay as they are.
- Layer rule: a file imports only its own layer or lower ones. Adapters (`mac/`, `unix/`, `portable/`) import only
  `base`. `tests/layers.rs` enforces this from Task 2 on.
  - Its temporary exceptions (`mac/viewer.rs`, `mac/render.rs`) are listed in the test, each with the task that
    removes it.
  - Task 12 ends with no exceptions.
- No old path kept "for now". A moved item has one home; no re-exports under the old path; tests use the new
  paths.
- Commits follow Conventional Commits (`refactor:`, `test:`, `fix:`, `docs:`, `build:`). Each message ends with
  `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>`.
- The viewer's wiring has no unit tests until it reaches `core`. When a task changes wiring that runs in WebKit,
  the implementer runs the viewer in a pty (`peek viewer <file>` with a scripted input) and compares `viewer.log`
  events with the base commit. The `viewer-bugs` worker did this, with its scripts in
  `~/.local/share/herdr-skills/herdr-parallel-worktree/briefs/viewer-bugs/evidence/`.

## Review Focus

1. **A stale async reply applied to newer state**: a capture for an old tile layout, a pointer eval for an old
   page, a toast timer for an earlier toast, a fetch that finishes after the choice list showed. Every `Reply` and
   `Timer` carries its epoch. Tests in Tasks 6, 9, 10 and 11 feed a stale one and expect no effect.
2. **A lock that is never released**: an eval that returns `None`, a failed snapshot, a page replaced mid-capture.
   Whatever holds the lock releases it on every reply, including failures, and the queued work then starts. Tests
   in Tasks 6 and 11.
3. **Positions at a page zoom other than 100 % and after a relayout**:
   - tile tops;
   - pointer points;
   - selection rectangles;
   - find and anchor rows.

   `Viewport` tests at zoom 150 % (Task 3); a core test of selection after a relayout (Task 11).
4. **The terminal left in raw mode or with mouse reporting on** after `quit`, a panic or Ctrl-C, once termios
   moves into a guard (Task 8). The guard restores on drop, and `quit` writes `MOUSE_OFF`. The implementer checks
   it in a pty and reports.
5. **The choice list against reload, toggle, back and the digits**:
   - the page stays inert;
   - `r`/`v`/`h` do what they did before;
   - a digit opens its file;
   - nothing late replaces the list (decisions 8 and 9).

   Core tests in Task 11.

---

### Task 1: The base layer

Move data types and pure helpers into `src/base/`, with no behaviour change.

**Files:**
- Create: `src/base/mod.rs` and these modules:
  - `model.rs`, `color.rs`, `text.rs`, `geom.rs`;
  - `ansi.rs`, `input.rs`, `filekind.rs`;
  - `fsutil.rs`, `proc.rs`, `platform.rs`.
- Modify: `src/lib.rs`, plus every module and test that used a moved item.
- Delete: `src/kitty.rs`, `src/gesture.rs`, `src/target.rs`. Their tests move to the module names they now cover.
- Create: `scripts/test-linux.sh`, and a line in `CLAUDE.md` "Checks" that names it.
  - It runs `cargo test` in `rust:1-bookworm` on the `colima` Docker context. It mounts the repository's main
    checkout at its own absolute path, read-only, so a worktree's `.git` file resolves.
  - It finds the main checkout with `git rev-parse --git-common-dir`.
  - It uses the volumes `peek-target` (as `CARGO_TARGET_DIR=/target`) and `peek-cargo`, and runs
    `git config --global --add safe.directory '*'` first.
  - It prints the test summary and exits non-zero on failure.
  - It is the first file of the task: every later check uses it.

**What moves where** (one home each):

| To | From |
|---|---|
| `model` | `state::{Item, Mode, ViewState}`; `target::{Target, classify}` with `Target::url`, plus `fetch::name` and `fetch::auth_hint` as `Target::name`/`Target::auth_hint` (D36); `resolve::split_line`; `fetch::Fetched`, now deriving `Serialize, Deserialize`, so `fetch::cache` uses serde (D34); `script::{FindQuery, SelOp}` |
| `color` | `theme::{Rgb, mix, is_light, parse_color}` |
| `text` | `term::{display_width, cut, fit, fit_tail, shorten_path, percent_decode, status_text}`, with one `take_width(s, width, from_end) -> &str` behind `cut`/`fit_tail`/the head loop of `shorten_path` (D10); one `esc` for `page::esc` and `fetch::esc` (same output, D24); `fetch::{short_time, now}`; `is_web_address(s) -> bool` for the four `http(s)://` checks (D22) |
| `geom` | `kitty::{Geometry, TILE_BUDGET, tile_rows, Placement, layout, image_id}`, `gesture::page_point`, `term::cell_center`, `overlay::Rect` |
| `ansi` | the `kitty::{transmit_shm, transmit_direct, place_at, place, unplace, delete_image, delete_all}` commands; `term::{MOUSE_ON, MOUSE_OFF, caret}`; `theme::query` as `color_query()`; new `pill(text, row, cols, centred)` and `clear_row(row)`, used by `render_toast`/`render_status` and the viewer's two last-row clears (D9) |
| `input` | `term::{Key, MouseKind, Mouse, Input, parse, give_up}`, `gesture::{Gesture, Gestures}` |
| `filekind` | `page::{FileKind, kind_of}`, `select::is_binary` |
| `fsutil` | `state::write_atomic`, used by `fetch::cache::store` too (D25); `state::private_dir` and `cache::make_dir` as two named functions in one place, keeping their different checks (D26). POSIX code under `#[cfg(unix)]` |
| `proc` | `herdr::output_within`, also used by `theme::fonts_from` instead of its own `try_wait` loop (D27) |
| `platform` | `watcher::{Clipboard, PEEK_COPY_TYPE}`, `fetch::TokenStore` (Task 8 extends this file) |

**Interfaces:**
- Produces: the paths above (`peek::base::model::Item`, `peek::base::geom::Geometry`, …). Later tasks use these
  names.
- Consumes: nothing new.

- [ ] **Step 1: Point the tests at the new paths.** Update every `use peek::…` in `tests/` to the table above and
  move the dissolved modules' tests (`tests/kitty.rs`, `tests/gesture.rs`) to `tests/geom.rs`, `tests/ansi.rs`
  and `tests/input.rs`. Add:
  - `text_take_width_matches_cut_and_fit_tail`: `cut`, `fit_tail` and `shorten_path` give the same strings as at
    the base commit, for ASCII, CJK (escaped, with an English comment) and an emoji;
  - `one_esc_for_pages_and_error_pages`: `esc("<a href=\"x\">&'")` equals what both old functions gave;
  - `fetched_round_trips_through_serde`: `Fetched` → JSON → `Fetched`;
  - `target_names_and_auth_hints`: the strings `fetch::name`/`auth_hint` gave.
- [ ] **Step 2:** `cargo test` fails to compile (the new paths do not exist).
- [ ] **Step 3: Move the items** with `git mv` where a file moves whole. Update every caller. Keep doc comments
  with the items.
- [ ] **Step 4:** `cargo build` (no warnings), `cargo test` on macOS, the Linux container run, and
  `cargo build --release`: all green.
- [ ] **Step 5: Commit** as `refactor(base): move types and pure helpers into the base layer`, splitting into a
  few commits by module group if the diff reads better.

### Task 2: Services, entry points, the layering test, test commons, the Linux script

**Files:**
- Move with `git mv` into `src/services/`: `page.rs`, `theme.rs`, `script.rs`, `overlay.rs`, `fetch/`,
  `resolve.rs`, `select.rs`, `state.rs`, `herdr.rs`.
- Create:
  - `src/services/widgets.rs`: what is left of `term.rs`, namely the row-1 widgets, toast and status pills,
    `BarItem` and its lists, and `tooltip`.
  - `src/unix/mod.rs` and `src/unix/tty.rs`: `term::{geometry, pixel_size_known}` and `fetch::NoEcho` with
    `read_secret`.
- Create `src/cli/` with:
  - `link.rs`: `link.rs` moved;
  - `watch.rs`: the `watcher.rs` loop, `spawn`, `ensure_running`, `lock_path`, `try_lock`;
  - `auth.rs`: `fetch::run_auth`.
- Delete: `src/term.rs`, `src/watcher.rs`.
- Create: `tests/layers.rs`, `tests/common/mod.rs`, `tests/state.rs`.
- Modify: `src/lib.rs`, `src/main.rs`, `CLAUDE.md` ("Layout").
- Modify `src/services/herdr.rs`: `pane_ids` becomes `panes()` mapped to ids, with one status check (D30).

**Interfaces:**
- **Produces:**
  - `peek::services::{page, theme, script, overlay, fetch, resolve, select, state, herdr, widgets}`;
  - `peek::cli::{link, watch, auth}`;
  - `peek::unix::tty::{geometry, pixel_size_known, NoEcho, read_secret}`.
- **Changes:** `cli::watch::run(clip: &impl Clipboard, on_select: impl FnMut(&str) -> io::Result<Option<String>>)`
  takes the select handler, so it no longer calls `link` (the §6.2 `watcher → link` edge). `main.rs` passes
  `cli::link::run_select`.

- [ ] **Step 1: Write `tests/layers.rs`.**
  - It maps each `src/**/*.rs` to a layer by path:
    - `base/` → 1;
    - `services/` → 2;
    - `core/` → 3;
    - `main.rs`, `lib.rs`, `cli/`, `driver/` → 4;
    - `mac/`, `unix/`, `portable/` → adapter.
  - It reads every `crate::<a>::…` path and every `super::…` path, resolved against the file's module path, and
    fails with `file:line` on:
    - an import of a higher layer;
    - an adapter importing anything but `base` or its own directory.
  - Exceptions: `mac/viewer.rs` ("until Task 12") and `mac/render.rs` ("until Task 8") count as layer 4.
  - Tests:
    - `layers_only_import_downwards`;
    - `layer_map_covers_every_source_file` (no file without a layer);
    - `a_planted_upward_import_is_caught` (the checker run on an in-memory sample `base` file importing
      `crate::services::page`).
- [ ] **Step 2:** `cargo test --test layers` fails on today's tree: the neutral modules still at `src/*.rs` have no
  layer (`layer_map_covers_every_source_file`).
- [ ] **Step 3: Do the moves and the `watch::run` injection.**
  - Write `tests/common/mod.rs` from the shared fixtures (D35):
    - a temp repository with `git init` and its canonicalized path;
    - `write_file(dir, rel, text) -> PathBuf`;
    - `ctx(...) -> Context`;
    - `rgb(hex) -> Rgb`;
    - `peek_command()`, with a clean environment that removes the union of the variables `tests/link.rs` and
      `tests/watcher.rs` remove today;
    - `PEEK`.
  - Move the state tests (`session_dir`, zoom, state files) from `tests/link.rs` to `tests/state.rs`.
- [ ] **Step 4:** `cargo build`, `cargo test` (macOS), `scripts/test-linux.sh` and `cargo build --release` are
  green, and `tests/layers.rs` passes.
- [ ] **Step 5: Commit**, for example as:
  - `refactor: services, entry points and adapters in their own directories`;
  - `test: enforce the layer direction`;
  - `test: shared fixtures in tests/common`.

### Task 3: Viewport, typed eval replies, one home for page scripts

**Files:**
- Modify: `src/base/geom.rs`, `src/services/script.rs`, `src/services/page.rs`, `src/mac/viewer.rs`,
  `src/mac/render.rs`.
- Test: `tests/geom.rs`, `tests/script.rs`.

**Interfaces:**
- Produces `base::geom::Viewport { g: Geometry, dpr: f64, zoom: u32, doc_h: f64, view_top: u64 }`. It replaces the
  viewer fields `g`, `dpr`, `zoom`, `tile_rows`, `css_w`, `doc_h`, `view_top`; the cached `tile_rows` and `css_w`
  become methods. Methods:
  - `css_scale() -> f64` (dpr × zoom / 100);
  - `doc_rows() -> u64` (ceil);
  - `tile_rows() -> u32`;
  - `css_w() -> f64` (floor of pane px / dpr);
  - `inner_width() -> f64` (round of css_w × 100 / zoom, D7);
  - `width_px() -> u32`;
  - `rows_to_css(rows: u64) -> f64`;
  - `tile_top_css(tile: u64) -> f64`;
  - `row_at(y_css: f64) -> u64` (floor: "bring into view");
  - `row_nearest(y_css: f64) -> u64` (round: "restore");
  - `max_top(scroll_rows: u32) -> u64`;
  - `font_px() -> f32` (cell_h / dpr / 1.35, clamped 10..=28);
  - `frame_pt() -> (f64, f64)` (a tile tall, without slack).
- Produces in `services::script`:
  - `decode<T: DeserializeOwned>(reply: Option<String>) -> Option<T>`;
  - reply types `ReadyReply(bool, f64, f64)`, `FindReply(i64, i64, f64)`, `WidthReply(f64, f64)` (tuple structs
    that deserialize from the scripts' arrays);
  - `Option<String>` for `hit` and selection text, `Vec<[f64; 4]>` for selection rectangles, `f64` for scroll
    probes.
- Produces new script builders for the inline JavaScript (D5):
  - `scroll_anchor(top_css: f64) -> String` (scroll, then `anchor()`);
  - `scroll_probe(top_css: f64) -> String`;
  - `top_source_line(top_css: f64) -> String` (the screenshot's line probe);
  - `element_top(id: &str) -> String`;
  - `width_probe() -> String`.
- Produces `script::dom`: constants for the source-view contract (`table.source`, `tr#L<n>`, `tr.hit`, `tr.note`,
  `td.n`, `td.c`), used by `page` and by the script bodies.

- [ ] **Step 1: Write the failing tests.**
  - `viewport_conversions_at_100_and_150_percent` (dpr 2, cell 20 px):
    - `css_scale` 2.0 and 3.0;
    - `rows_to_css(3)` 30.0 and 20.0;
    - `row_at(29.9)` = 2 and `row_nearest(29.9)` = 3 at 100 %;
    - `tile_top_css`;
    - `inner_width` for a 1001 px pane at 150 % (= round(500 × 100 / 150) = 333).
  - `viewport_max_top_and_doc_rows`.
  - `replies_decode_from_script_json`:
    - `decode::<FindReply>(Some("[3,1,120.5]"))`;
    - `None`/garbage → `None`;
    - `decode::<Option<String>>(Some("null"))` → `Some(None)`.
  - `inline_scripts_take_their_values_as_json`: `element_top("a\"b")` carries the id as a JSON string.
  - `find_and_selection_skip_the_same_nodes` (decision 2): both bodies use the one skip constant
    `script, style, noscript, template, td.n, tr.note`.
- [ ] **Step 2:** The tests fail.
- [ ] **Step 3: Implement.**
  - The viewer holds `vp: Viewport` and uses its methods at every conversion site (D7).
  - Every eval reply goes through `decode` (the 14 sites of D4, the renderer's included).
  - The five inline scripts move into `script` (D5); the repeated JS snippets become shared helpers in the script
    bodies (D6).
  - `page`'s `absolute` switch lives in one function (D36).
  - Rounding (decision 1): the load top hint, find and anchors use `row_at`; `resized` and `restore_and_draw` use
    `row_nearest`. That is today's behaviour, now named.
- [ ] **Step 4:** All checks green. In a pty run, the base commit and this one log the same `measure`, `load` and
  `relayout` rows for one Markdown file at zoom 100 and 150.
- [ ] **Step 5: Commit** in three parts:
  - `refactor: Viewport and typed script replies`;
  - `refactor(script): every page script in one module`;
  - `fix(script): find skips the source view's note row, as selection does`.

### Task 4: One snapshot band and one poll loop

**Files:**
- Modify: `src/base/geom.rs` (band arithmetic, slack), `src/mac/render.rs`.
- Test: `tests/geom.rs`.

**Interfaces:**
- Produces in `base::geom`:
  - `SCROLL_SLACK_PT`, `slack(zoom: f64) -> f64`;
  - `struct Band { offset_pt: f64, height_pt: f64 }`;
  - `band(top_css, scroll_y, zoom, frame_h_pt, want_h_pt: Option<f64>) -> Band`. `None` means a tile: the slack is
    removed, as `capture` does. `Some(h)` means `h_css × zoom`, as `snapshot_png` does. This keeps both behaviours.
  - `image_rows(band: &Band, tile_h_pt: f64, h_px: u32) -> usize`.
- `render.rs` keeps three pieces:
  - one private `snapshot_band(top_css, want_h_pt, sink: impl FnOnce(&NSImage) -> Result<(), String>, done)`, used
    by `capture` and `snapshot_png` (D1);
  - one `poll(js, every_ms, timeout, decide: impl Fn(&serde_json::Value) -> Option<T>, done)`, used by `load` and
    `wait_width` (D2);
  - one `once(f)` helper for the callback cells (D3).

- [ ] **Step 1: Write the failing test** `band_matches_the_capture_and_screenshot_arithmetic`, using the values from
  render.rs:
  - zoom 1.0 has no slack;
  - zoom 1.5 has slack 4;
  - a scroll short by 2 px gives `offset_pt` 3.0 at 1.5;
  - near the end, `height_pt` = shown − offset;
  - the `Some(h)` branch is clamped the same way.
- [ ] **Step 2:** The test fails.
- [ ] **Step 3:** Implement. `render.rs` calls `band`.
- [ ] **Step 4:** All checks green. In a pty run, captures and a screenshot at 100 % and 150 % match the base
  commit's log and PNG size.
- [ ] **Step 5: Commit** as `refactor(render): one snapshot band and one poll loop`.

### Task 5: Actions, Row1 and one row renderer

**Files:**
- Modify:
  - `src/base/model.rs` (`Action`);
  - `src/services/widgets.rs` (row model);
  - `src/cli/link.rs`;
  - `src/mac/viewer.rs`;
  - `src/services/state.rs` (zoom limits, D31).
- Create: `src/core/mod.rs`, `src/core/row1.rs`.
- Test: `tests/model.rs`, `tests/widgets.rs`, `tests/core_row1.rs`.

**Interfaces:**
- Produces `base::model::Action`:
  - one variant per action string in use today: `link::ACTIONS`, every `BarItem.action`, and the row-local
    `more`, `close`, `case`, `word`, `regex`, `prev`, `next`;
  - `FromStr`, `as_str()`, and `Action::COMMANDS`, the actions a herdr action may send (it replaces `ACTIONS`).
- `BarItem.action` becomes `Action`. The viewer's `act`, `row_click` and `on_key` match on `Action`. `on_key` takes
  its keys from `BarItem.key`, so key bindings have one source (D11).
- `services::widgets` produces:
  - `struct RowSpec<'a> { left: Left<'a>, items: &'a [BarItem], extra: Option<(usize, String)>, lit: &'a dyn Fn(&BarItem) -> bool, hover: Option<usize>, cols: u16 }`;
  - `enum Left<'a> { Title(&'a str), Field { text: &'a str, status: &'a str } }`;
  - `render_row(&RowSpec) -> RowOut { text, ranges, caret }`.

  `render_bar`, `render_more` and `render_find` become thin wrappers over it (D8).
- `core::row1` produces:
  - `enum Row1 { Bar, More, Find { find: Find, back_to: Back } }` and `enum Back { Bar, More }`;
  - `struct Row1State { row: Row1, hover: Option<usize>, ranges: Vec<(u16, u16)>, caret: Option<u16> }`;
  - `open_find`, `close_find` (returns to `back_to`), `open_more`, `close_more`, `set_hover`.

  Every switch resets `hover` (D12). `Find { q: FindQuery, count: i64, index: i64 }` moves here from the viewer.

- [ ] **Step 1: Write the failing tests.**
  - `golden_rows_stay_the_same`: written against the old `render_bar`/`render_more`/`render_find` at the base
    commit first. It captures their output for:
    - a narrow and a wide pane;
    - hover on each item;
    - find with a status;
    - the source view;
    - Back.

    It then holds for the new renderer.
  - `actions_round_trip_and_match_the_manifest`:
    - every `Action::COMMANDS` entry parses back;
    - the herdr action ids in `herdr-plugin.toml` map onto them, as `tests/skeleton.rs` checks today.
  - `find_opened_from_more_returns_to_more`.
  - `every_row_switch_resets_hover`.
  - `zoom_steps_use_the_state_limits`.
- [ ] **Step 2:** The tests fail (the new items are missing), except the golden rows at the base commit.
- [ ] **Step 3:** Implement. The viewer holds `row1: Row1State` in place of `find`, `menu`, `hover`, `bar` and
  `caret`.
- [ ] **Step 4:** All checks green. `tests/layers.rs` is green with `core` present.
- [ ] **Step 5: Commit** as `refactor: Action, Row1 and one row renderer`.

### Task 6: The viewer's sub-states as tested core types

Pure types only. Task 7 wires them in.

**Files:**
- Create in `src/core/`: `document.rs`, `tiles.rs`, `lock.rs`, `pointer.rs`, `selection.rs`, `last_row.rs`,
  `history.rs`, `theme_state.rs`, `choices.rs`.
- Test: `tests/core_state.rs`.

**Interfaces:**
- **`Document`** has the fields from the spec's table, and `begin_load() -> u64`, which moves `marker` on and
  returns it.
- **`Tiles`** holds `generation`, `ready`, `placed`, `dirty` and `shm_seq`. Methods:
  - `invalidate()`;
  - `plan(vp: &Viewport, view_rows: u32, first_row: u16) -> DrawPlan { capture: Option<u64>, place: Vec<(u64, Placement)>, unplace: Vec<u32> }`, the draw decisions;
  - `prefetch(vp: &Viewport, view_rows: u32) -> PrefetchPlan { evict: Vec<u64>, capture: Option<u64> }` (D15, D16).
- **`Lock`** and **`Gate`**:
  - `enum Lock { Free, Capture(u64), Pointer, Shot, Relayout }`;
  - `struct Gate { lock: Lock, relayout: Option<RelayoutReq>, shot: bool }`;
  - `RelayoutReq { zoom: Option<u32>, resize: bool }`. Requests merge; the latest zoom wins (decision 5);
  - `request_relayout(req)`, `request_shot()`, `try_take(Lock) -> bool`, `release() -> Option<Next>`.
  - `Next` is `Relayout(RelayoutReq)` or `Shot`. Relayouts go before shots; captures and pointer jobs resume after.
- **`Pointer`** holds `gestures` and `jobs: VecDeque<Job>`, with `Job` and its coalescing (Hover and Extend replace
  a queued one) moved from `viewer::job`.
- **`Selection`** holds `rects`, `strips` and `has: bool` (decision 6): `begin_refresh()` (keeps `has`),
  `set_rects`, `clear()`.
- **`LastRow`** holds `toast: Option<Toast { text, id }>`, `next_id` and `status`. Methods:
  - `show_toast(text) -> u64`;
  - `end_toast_if(id) -> bool`;
  - `owner(held: bool) -> Owner { Page, Toast, Status }`;
  - `view_rows(g, held) -> u32`;
  - `scroll_rows(g) -> u32`.

  These replace `view_rows`, `scroll_rows`, `status_shown` and draw's inline copy.
- **`History`** is `Vec<Place { item: Item, mode: Mode, top: u64 }>`, with `push` and `pop` (D18).
- **`ThemeState`** holds `theme` and `system_dark`, and an `Asker` holding its waiters (`after_ask` moves in).
  While the viewer is callback-driven, the waiters stay closures; Task 11 makes them data.
- **`Choices`** holds the items, with `standing() -> bool`.

- [ ] **Step 1: Write the failing tests.** Each pins today's rule or a spec decision:
  - `toast_ids_never_repeat_and_an_old_timer_ends_nothing`;
  - `last_row_owner_matches_todays_view_and_scroll_rows`: the table of toast, status and held, against the formulas
    at the base commit;
  - `draw_plan_captures_the_first_missing_tile_then_places_all`;
  - `prefetch_evicts_far_tiles_and_takes_the_nearest_missing`;
  - `lock_queues_relayouts_merging_them_latest_zoom_wins`;
  - `released_lock_starts_relayout_before_shot`;
  - `jobs_coalesce_hover_and_extend`;
  - `selection_survives_a_refresh`;
  - `history_push_pop_places`;
  - `begin_load_moves_the_marker_on`.
- [ ] **Step 2:** The tests fail.
- [ ] **Step 3:** Implement the types, moving their logic out of `viewer.rs` where it exists. Do not wire them in
  yet. Mark each with `#[allow(dead_code)]` only if the compiler insists, and note it for Task 7.
- [ ] **Step 4:** All checks green.
- [ ] **Step 5: Commit** as `refactor(core): the viewer's state as tested sub-states`.

### Task 7: The viewer on the sub-states, one relayout, and the behaviour fixes

**Files:**
- Modify: `src/mac/viewer.rs`, `src/core/*.rs`.
- Test: `tests/core_state.rs`.

**Interfaces:**
- `viewer.rs`'s `Viewer` holds these, and none of the old fields remain:
  - `vp`, `doc`, `tiles`, `gate`, `pointer`, `sel`, `last`, `row1`, `theme`, `history`, `choices`;
  - the platform handles (`r`, `log`, `watcher`).
- Produces one `relayout(anchor: Option<String>, fallback: Fallback)` for `resized` and `zoom` (D14), and
  `Place::current(&doc, &vp)` in place of the triple (D18). Also `Document::file_name(fallback: &str) -> String` for
  the shown item's file name (`open_now`, `screenshot`, `browser`; D19).

- [ ] **Step 1: Write the failing tests** for the core-level parts of decisions 3 and 5–9:
  - `zoom_and_its_scale_change_together`;
  - `resize_during_capture_waits_for_the_lock`;
  - `esc_during_refresh_clears_the_selection`;
  - `choice_list_clears_the_selection`;
  - `choice_list_moves_the_load_epoch_on`;
  - `opening_any_page_clears_the_choice_list`.

  The wiring around them is checked in the pty run.
- [ ] **Step 2:** The tests fail.
- [ ] **Step 3: Wire the sub-states in**, one `fix:` commit per behaviour decision:
  - **Decision 3:** `Viewport.zoom` and `r.set_zoom` are set in one place.
  - **Decision 5:** `resized`, `zoom` and `screenshot` go through the `Gate`; `draw`, `prefetch` and `next_job` use
    `try_take`; every completion calls `release`.
  - **Decisions 6 and 7.**
  - **Decision 8:** `on_state` with several items calls `doc.begin_load()`, and no relayout starts while
    `choices.standing()`.
  - **Decision 9:** `fetch_link`'s reload path clears the list as `open_now` does.
- [ ] **Step 4: Check.**
  - All checks green.
  - A pty run compares load, scroll, find, selection, zoom and resize logs with the base commit.
  - Any difference in the log is one of the listed decisions.
- [ ] **Step 5: Commit**:
  - `refactor(viewer): state in core sub-states, one relayout`;
  - then the `fix(viewer): …` commits, one per decision.

### Checkpoint A (controller, not an implementer task)

The controller hand-tests in a separate herdr session (the spec's step-5 checkpoint). It sends keys and SGR mouse
reports through the herdr API to a `peek viewer` built from the branch, and checks:

- scrolling;
- zoom;
- resize;
- drag, double-click and copy;
- hover and the status row;
- link and Back;
- find;
- screenshot;
- reload;
- the choice list.

Results go to `evals/results.md`, rows checked and not checked. Each regression becomes a fix brief for Task 7's
implementer before Task 8 starts.

### Task 8: Platform traits and adapters

**Files:**
- Modify: `src/base/platform.rs`.
- Create:
  - `src/mac/{webview.rs, main_loop.rs, system.rs}`;
  - `src/unix/{shm.rs, lock.rs, socket.rs}`;
  - `src/portable/{mod.rs, watch.rs, opener.rs}`;
  - `src/driver/{mod.rs, web.rs}`.
- Move: `src/mac/watch.rs` → `src/portable/watch.rs`.
- Modify: `Cargo.toml` (`notify` to `[dependencies]`), `tests/watch.rs` (drop the macOS gate),
  `src/mac/{clipboard.rs, keychain.rs, render.rs, viewer.rs}`, `src/unix/tty.rs`, `src/cli/*`.

**Interfaces** (trait objects held in one `Platform` struct of `Rc<dyn …>`; no generics):

- `WebView`:
  - `load(url: &str)`;
  - `eval(js: &str, done: Box<dyn FnOnce(Option<String>)>)`;
  - `set_frame(w_pt: f64, h_pt: f64)`, `set_zoom(pct: u32)`;
  - `snapshot(rect_pt: [f64; 4], out_px: (u32, u32), bg: [u8; 3], sink: Sink, done: Box<dyn FnOnce(Option<Payload>)>)`.
- `Sink` and `Payload`:
  - `Sink` is `Tile` or `Png(PathBuf)`;
  - `Payload` is `Shm { name: String, w: u32, h: u32 }`, `Rgba { w: u32, h: u32, bytes: Vec<u8> }` or
    `Png(PathBuf)`.
- `MainLoop`: `post(f: Box<dyn FnOnce() + Send>)`, `after(ms: u64, f: Box<dyn FnOnce()>)`, `run()`.
- `System`: `values() -> SystemValues { dpr: f64, dark: bool, double_click_ms: f64 }`.
- `Clipboard` extends today's read side with `copy_text(text: &str) -> bool` and `copy_png(path: &Path) -> bool`.
- `TokenStore`: unchanged.
- `FileWatch`: `watch(path: &Path, on_change: Box<dyn Fn() + Send>) -> Box<dyn Any>`, where the guard stops the
  watch on drop.
- `Opener`: `open(target: &str) -> io::Result<()>`. It honours `$PEEK_OPEN`, then uses `open` on macOS and
  `xdg-open` elsewhere (decision 4).
- `Tty`:
  - `raw() -> Box<dyn Any>`, a guard that restores on drop;
  - `size() -> Geometry`, `pixel_size_known() -> bool`;
  - `resized() -> bool`, which takes the SIGWINCH flag;
  - `read(timeout_ms) -> Vec<u8>`.

  `unix::tty::NoEcho` is the second guard (D28).
- `ImageTransport`: `stash(w, h, fill: &mut dyn FnMut(&mut [u8])) -> Option<Payload>`, `discard(&Payload)`. The
  unix version uses POSIX shm, and `ansi::transmit_shm` is picked for `Payload::Shm`.
  - `mac::webview` fills the buffer with CoreGraphics through `stash`. The CoreGraphics code stays in `mac/`, and
    the shm code moves to `unix/shm.rs`.
- `unix::lock`: `SourceLock` (from `cli/link.rs`) and `try_lock` (flock), both moved here (D29). `unix::socket`:
  the herdr socket check.
- `driver::web`, neutral and generic over the traits:
  - `load_and_wait(url, marker, done)`;
  - `wait_width(inner, done)`;
  - `capture_band(top_css, …, done)`, built on `geom::band` and `script::scroll_probe`.

  These move here from `render.rs`, which is then deleted, and so is its exception in `tests/layers.rs`.
  `mac::webview` holds only the WKWebView primitives.

- [ ] **Step 1: Write the failing tests:**
  - `tests/watch.rs` runs on Linux (ungated);
  - `opener_honours_peek_open` (a fake opener script in a temp dir);
  - `shm_stash_and_discard` (unix);
  - `layers_only_import_downwards` now also covers `portable/` and `driver/`.
- [ ] **Step 2:** The tests fail.
- [ ] **Step 3:** Implement. `viewer.rs` reaches the platform only through `Platform`. `libc` calls leave
  `viewer.rs` for the adapters. `fix(viewer): opening a link honours PEEK_OPEN` is its own commit (decision 4).
- [ ] **Step 4:** All checks green. Linux now also runs `tests/watch.rs`. In a pty: quit with `q`, then with
  Ctrl-C and a forced panic (a temporary env switch, removed before commit). Each time the terminal is back in
  cooked mode with mouse reporting off (Review Focus 4).
- [ ] **Step 5: Commit**, for example as `refactor: platform traits; macOS, unix and portable adapters`, plus the
  `fix` commit.

### Task 9: The effect protocol, the executor, and the first concerns in core

**Files:**
- Modify: `src/core/mod.rs` (`Viewer`, `Event`, `Effect`, `Reply`, `Timer`), `src/driver/mod.rs` (executor),
  `src/mac/viewer.rs`.
- Create: `src/core/ext/{mod.rs, find.rs}`.
- Test: `tests/core_view.rs`.

**Interfaces:**
- `core::Viewer` holds the sub-states and the viewer's own data (no platform handles). `mac/viewer.rs` keeps
  `with` over `{ core: core::Viewer, p: Platform }` until Task 12.
- `Effect` and `Event` follow the spec's sketch. `driver::execute(p: &Platform, effects: Vec<Effect>, post: impl Fn(Event))`
  executes effects (Task 12's `driver::run` is the viewer's entry, a different function). Replies come back as `Event`s that a viewer function hands to the matching core method.
- The functions that move into core methods returning `Vec<Effect>`, each taking `now_ms` where it needs time:
  - `draw_bar` (with `Row1State`);
  - `message`;
  - `toast`, `toast_for`, `end_toast` (`After(ms, Timer::Toast(id))`);
  - `redraw_status`;
  - `act` for the commands that need no async work;
  - `on_key` dispatch;
  - `row_click`;
  - find (`run_find`, `close_find`, `on_find_key`, `find_option`, `find_step`, `find_edit` into `core::ext::find`).

  After this task, each viewer function in this list is one line: `let fx = with(|v| v.core.x(..)); driver::execute(..)`.

- [ ] **Step 1: Write the failing tests.** They feed core methods and assert effects:
  - `toast_timer_for_an_earlier_toast_does_nothing`;
  - `keys_map_to_actions_through_bar_items`;
  - `find_typing_evals_find_and_moves_to_the_match_row` (`Evaluated(Reply::Find{marker}, "[2,0,300]")` → `view_top`
    = `row_at(300)` − a third of the view);
  - `stale_find_reply_is_dropped`;
  - `find_esc_clears_and_returns_to_the_row_it_came_from`.
- [ ] **Step 2:** The tests fail.
- [ ] **Step 3:** Implement.
- [ ] **Step 4:** All checks green. A pty run of keys, find and toasts matches the base.
- [ ] **Step 5: Commit** as `refactor(core): effects and events; row 1, toasts and find in core`.

### Task 10: The pointer in core

**Files:**
- Modify: `src/core/*`, `src/mac/viewer.rs`.
- Create: `src/core/ext/{selection.rs, hover.rs, links.rs}`.
- Test: `tests/core_pointer.rs`.

**Interfaces:**
- The functions that move into core: `on_mouse`, `pointer`, `job`, `next_job`, `selected`, `hit_href`, `hovered`,
  `follow`, `scroll_to_anchor`, `history_changed`, `browser`, `refresh_selection`.
- New effects: `CopyText`, `Open`, and `Eval(.., Reply::Hit/Sel{marker, op})`.

- [ ] **Step 1: Write the failing tests:**
  - `drag_extends_then_copies_on_release_with_a_toast`;
  - `double_click_selects_a_word`;
  - `hover_shows_the_status_row_unless_held_or_toasted`;
  - `click_on_a_link_opens_or_pushes_history_and_back_returns`;
  - `pointer_job_waits_while_a_capture_holds_the_lock`;
  - `stale_pointer_reply_is_dropped`;
  - `selection_rects_follow_a_relayout`.
- [ ] **Step 2:** The tests fail.
- [ ] **Step 3:** Implement.
- [ ] **Step 4:** All checks green. A pty run with SGR mouse input (drag, double-click, hover, click on a link,
  Back) matches the base log.
- [ ] **Step 5: Commit** as `refactor(core): pointer, selection, hover and links in core`.

### Task 11: Document, tiles, relayout, screenshot and theme in core

**Files:**
- Modify: `src/core/*`, `src/mac/viewer.rs`, `src/driver/*`.
- Create: `src/core/ext/{relayout.rs, screenshot.rs, theme_ask.rs, choices.rs}`.
- Test: `tests/core_document.rs`.

**Interfaces:**
- The functions that move into core:
  - `open`, `open_when_measured`, `open_now`, `fetch_link` (`Effect::Fetch`, `Event::Fetched`);
  - `load_page` (the page file is written directly; `Effect::Load`, then ready polling as
    `Eval(Reply::Ready{marker})` and `After(3, Timer::Ready{marker})`);
  - `watch_images`, `file_changed`;
  - `invalidate`, `draw`, `capture` (`Snapshot(.., Sink::Tile, Reply::Tile{generation, tile})` → `Snapshotted` →
    `Transmit` or `Discard`), `prefetch`, `scroll`;
  - `resized` and `zoom` through `relayout`, `restore_and_draw`;
  - `screenshot` (`Snapshot(.., Sink::Png)` → `CopyPng`, toast);
  - `ask_terminal`, `on_osc`, `on_attributes`, `finish_asking` (the `Asker` waiters become data);
  - `on_state` (the choice list).

- [ ] **Step 1: Write the failing tests:**
  - `load_draws_captures_and_transmits`;
  - `stale_tile_payload_is_discarded`;
  - `failed_snapshot_releases_the_lock_and_queued_work_runs`;
  - `wheel_stops_at_the_last_row_owner`;
  - `zoom_keeps_the_anchor_and_merges_repeated_presses`;
  - `resize_restores_the_anchor_with_the_proportional_fallback`;
  - `choice_list_blocks_draws_and_digits_open`;
  - `late_fetch_after_the_choice_list_is_dropped`;
  - `reload_queries_the_theme_then_reopens_at_the_same_place`;
  - `file_change_reloads_at_the_same_place`.
- [ ] **Step 2:** The tests fail.
- [ ] **Step 3:** Implement.
- [ ] **Step 4:** All checks green. A pty run covering open, scroll, zoom, resize, screenshot, reload, a file
  change, late images and the choice list matches the base (the listed decisions excepted).
- [ ] **Step 5: Commit** as `refactor(core): document, tiles, relayout, screenshot and theme in core`.

### Task 12: One `handle`, the driver owns the loop, `viewer.rs` goes

**Files:**
- Modify: `src/core/mod.rs` (`handle(&mut self, ev: Event) -> Vec<Effect>`), `src/driver/mod.rs`
  (`run(p: Platform, source: &str, path: Option<&Path>) -> io::Result<()>`), `src/main.rs`, `src/mac/mod.rs`
  (`platform() -> Platform`).
- Delete: `src/mac/viewer.rs`.
- Modify: `tests/layers.rs` (no exceptions left).

**Interfaces:**
- The driver starts four threads that post events through `MainLoop::post`:
  - input, via `Tty::read`;
  - the state file;
  - fetches;
  - font reads.

  It also holds the file watch guard. `main.rs` on macOS calls `driver::run(mac::platform(), …)`. Elsewhere it
  keeps today's "needs macOS" errors.

- [ ] **Step 1: Write the failing test.** `layers_only_import_downwards` with the exception list emptied fails while
  `mac/viewer.rs` exists.
- [ ] **Step 2:** It fails.
- [ ] **Step 3:** Implement. Every remaining viewer function becomes an `Event` arm of `handle`.
- [ ] **Step 4:** All checks green. The pty runs from Tasks 9–11 all pass on the release build.
- [ ] **Step 5: Commit** as `refactor: the viewer is core::handle driven by driver::run`.

### Task 13: Docs

**Files:**
- Modify:
  - `docs/superpowers/specs/2026-11-15-peek-webkit-viewer-design.md` (module table, flow, platform notes);
  - `CLAUDE.md` (Layout);
  - `README.md` and `README.ko.md` where they describe structure or platforms;
  - `evals/results.md` (the Checkpoint A rows).

- [ ] **Step 1:** Rewrite the module table as the layer table, from the code as it now stands. Fix every statement
  the new layout makes false.
- [ ] **Step 2:** `cargo test` passes (`tests/language.rs`).
- [ ] **Step 3: Commit** as `docs: the layered layout`.

### Checkpoint B (the user)

The user runs the full hand-test checklist in their own herdr, like the text-selection hand test. It is the
`evals/results.md` checklist plus the browser view, a GitHub link with a token, and the choice list. Then the final
whole-branch review and the merge and push of main.

---

## Added 2026-11-22: follow the monitor's scale

The user asked for it before Checkpoint B. Spec: `docs/superpowers/specs/2026-11-22-peek-follow-monitor-scale-design.md`
(short design, approved). It lands on this branch, so Checkpoint B covers it.

### Task 14: `dpr` follows the cell size

**Files:**
- Modify: `src/base/geom.rs` (`Viewport`: the anchor and the update), the core's measurement path
  (`src/core/ext/document.rs` `apply_geometry` and its callers, `src/core/ext/relayout.rs`), and the macOS web view
  adapter (`src/mac/webview.rs`) if WebKit's density must be made to follow.
- Modify: the current design doc (`docs/superpowers/specs/2026-11-15-peek-webkit-viewer-design.md`): how `dpr` is
  found.
- Test: `tests/geom.rs`, `tests/core_document.rs` (or the core test file that holds the resize tests).

**Interfaces:**
- **Produces:**
  - `Viewport.cell_h_pt: Option<f64>`, the anchor, set from the first measurement whose pixel size is real;
  - `Viewport::follow_cells(&mut self, g: Geometry, pixels_known: bool) -> Option<(f64, f64)>`, which returns
    `(old_dpr, new_dpr)` when `dpr` changed.
- **The rule:** `dpr = g.cell_h / cell_h_pt` when `pixels_known` and `cell_h` changed. Never without real pixels
  (herdr 0.9.0's 8 × 18 for hidden tabs).
- **Consumes:** the resize relayout. A `dpr` change takes exactly that path (anchor, lock, `SetFrame`, invalidate,
  selection refresh) and logs `{"ev": "scale", "from": old, "to": new}`.

- [ ] **Step 1: Check WebKit's density first.** In a WKWebView harness, take a snapshot from the hidden view and
  report its pixel size against `snapshotWidth × the main screen's scale`.
  - Say whether the density follows the screen; on the user's two monitors this needs the user, so say what to check.
  - If it does not follow, find a way to make it follow `dpr` (public API preferred) and report the choice before
    building on it.
- [ ] **Step 2: Write the failing tests:**
  - `cells_doubled_doubles_dpr_and_keeps_css_width_and_font` (dpr 1 → 2 for cells 9×18 → 18×36; `css_w`, `font_px`
    unchanged);
  - `cells_halved_halves_dpr`;
  - `unknown_pixels_never_change_dpr`;
  - `anchor_comes_from_the_first_real_measurement`;
  - `repeated_moves_do_not_drift` (1 → 2 → 1 → 2 gives exactly 2.0);
  - `a_scale_change_relays_out_keeping_the_anchor` (core: a `Reading` with doubled cells emits the resize relayout's
    effects and a `scale` log line, and keeps `view_top`'s anchor).
- [ ] **Step 3:** The tests fail.
- [ ] **Step 4:** Implement. If Step 1 showed WebKit's density must be set, do it in `mac/webview.rs` behind the
  `WebView` trait (for example, `set_scale(dpr)`), so other adapters can do the same.
- [ ] **Step 5: Check.**
  - The four checks.
  - A pty run: a resize to doubled pixel cells (TIOCSWINSZ with new pixels, then SIGWINCH) logs `scale` 1 → 2 and a
    relayout, with the same `doc_h` in CSS px.
  - Back to normal, the reverse.
- [ ] **Step 6: Commit** as `feat(viewer): the page follows the monitor's scale when the window moves`, with the
  design doc line, ending with `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>`.
