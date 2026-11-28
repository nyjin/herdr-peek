# Fit herdr's image memory: implementation plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or
> superpowers:executing-plans to implement this plan task by task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** peek's picture always fits herdr's 64 MiB per-pane image store. Tiles go as RGB. A pane too large for the
budget at its own density is drawn at the sharpest lower density that fits. The selection highlight becomes a few
small stretched images.

**Architecture:**

- **Task 1** changes the tile pixel format and the budget arithmetic in `base` and the transport.
- **Task 2** adds a raster (pixels per cell row) beside the unchanged layout scale. `geom` decides it from the pane;
  the core asks WebKit for snapshots at it and places them stretched over their cells.
- **Task 3** replaces the per-row strips with deduplicated column and cell images placed over runs of cells.

**Tech Stack:** Rust 2021, one crate (layered: base, services, core, entry, adapters).

**Spec:** `docs/superpowers/specs/2026-11-28-peek-adaptive-resolution-design.md`.

**Branch:** `adaptive-resolution` in `.worktrees/adaptive-resolution`, from `blank-tiles` at `6d2f10d`.

## Global Constraints

- **Language:** everything in the repository is English; `tests/language.rs` enforces it.
- **Checks:** each task ends with these green and quiet:
  - `cargo build` without warnings;
  - `cargo test` on macOS;
  - `scripts/test-linux.sh`;
  - `cargo build --release`;
  - `tests/layers.rs`.
- **Commits:** Conventional Commits, each message ending with `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>`.
  - Task 1: `perf(viewer): …`.
  - Task 2: `feat(viewer): …`.
  - Task 3: `perf(viewer): …`.
  - A separate fix inside a task: `fix(viewer): …`.
- **Dependencies:** no new crates.
- **Layers:** the layer rule holds. Rules go in `base`/`services`/`core`, WebKit specifics in `src/mac/webview.rs`,
  shared memory in `src/unix/shm.rs`.
- **Privacy:** never touch the user's clipboard. No real `s` or copy in a run unless a build has the clipboard seam.
  The private eval document is never copied anywhere.
- **The budget:** `TERMINAL_BUDGET` stays 64 MiB unless `PEEK_IMAGE_BUDGET_MIB` is set (Task 2).
- **The layout scale never changes with the raster:**
  - `css_scale`, `doc_rows`, `row_at`, `row_nearest` and `frame_pt`;
  - hit tests and the selection's rectangles;
  - the strips' geometry.
- **Docs:** when behaviour changes, update the current design doc
  (`docs/superpowers/specs/2026-11-15-peek-webkit-viewer-design.md`).
- **On purpose:** `blank-tiles`' expected tile heights change in this plan: 2x full width goes from 5 to 14 to 18
  rows, and 1x full width from 72 to 96. Update those tests; do not keep the old numbers.

## Review Focus

1. **Colours stay exactly as they were after RGB** (no channel swap, no premultiplied tint). This includes images
   inside the page and the background below the document's end.
2. **Text under the pointer at a reduced raster.** A click, a drag selection, a hover link or a find match lands on
   the same text it would at native: the layout scale is untouched.
3. **Moving a pane across the threshold and back** (a resize, a monitor move, the budget variable) rebuilds the
   tiles once each way. No stale tile from the other raster is placed, and there is no blank band.
4. **Tiles at a reduced raster meet without a seam** at every tile boundary, and the view's last, partly covered
   row shows no stretched slice.
5. **Selecting the whole view at 2x full width** (after Task 3) keeps every view tile ready, with no `ENOENT`.

---

### Task 1: Tiles in RGB

**Files:**
- Modify: `src/base/ansi.rs` (`transmit_shm`, the in-memory tile transmit), `src/base/platform.rs` (`Payload`,
  `ImageTransport` docs), `src/unix/shm.rs` (`stash`), `src/base/geom.rs` (`tile_bytes`, `fit_tile_rows`'s
  arithmetic), `src/driver/mod.rs` (`Transmit`), `src/core/tiles.rs` (`make_room` tie-break), the design doc.
- Test: `tests/ansi.rs`, `tests/geom.rs`, `tests/core_state.rs`, `tests/driver.rs`, the shm test file, `tests/core_document.rs`.

**Interfaces:**
- Produces:
  - Tile pixels reach the terminal as `f=24`, `w × h × 3` bytes, whichever transport carries them.
  - `ImageTransport::stash(w, h, fill)` still hands `fill` an RGBA buffer (CoreGraphics draws RGBA). What it stashes
    is RGB, the drawn alpha dropped.
  - `Payload::Rgba` becomes `Payload::Rgb { w, h, bytes }`.
  - Strips keep `ansi::transmit_direct` with `f=32`.
- Budget arithmetic: a tile's bytes are `width_px × rows × cell_h × 3`. `fit_tile_rows` takes its room in bytes:
  `TERMINAL_BUDGET − (STRIP_RESERVE_ROWS + 1) × strip bytes (RGBA)`, divided by a tile row's RGB bytes.

- [ ] **Step 1: Carry-overs from the `blank-tiles` review (their own commit, `fix(viewer): …`).**
  - **The eviction tie-break.** `Tiles::make_room` frees, at equal distance, the tile above the view before the one
    below, matching the prefetch's "below first". Today `max()` of `(distance, tile)` frees the one below. The test
    gives a ready tile above and one below at the same distance and a full budget, and the one above is freed.
  - **A stale comment.** `tests/core_state.rs`'s `HERDR_PANE_IMAGES` comment gets the eviction order of
    `geom::TERMINAL_BUDGET`'s doc: unplaced first, then placed, oldest first.
- [ ] **Step 2: Write the failing tests.**
  - `tiles_go_to_the_terminal_as_rgb`: `transmit_shm(…, 10, 2)` contains `f=24` and `S=60`.
  - The shm stash test: a `2 × 1` stash whose fill writes `[1,2,3,255, 4,5,6,255]` holds the 6 bytes
    `[1,2,3,4,5,6]`.
  - `fit_tile_rows`:
    - 301 × 71 cells at 16 × 36 px gives 14;
    - 301 × 71 at 8 × 18 gives 96;
    - 150 × 71 at 16 × 36 gives the value the new arithmetic computes (state it in the test).
  - Driver: `Payload::Rgb` is written with `f=24`.
- [ ] **Step 3:** They fail.
- [ ] **Step 4:** Implement. `draw_tile` and its background fill stay as they are; the transport packs.
- [ ] **Step 5:** All checks green.
  - `tests/core_state.rs`'s budget walks still hold: held bytes ≤ 64 MiB, the view's tiles always ready.
  - On a real WebKit snapshot (`tests/mac_snapshot.rs`, local), a red block in the page comes out as red RGB bytes.
- [ ] **Step 6:** Design doc: tiles are RGB, strips RGBA, the new tile heights.
- [ ] **Step 7: Commit** `perf(viewer): tiles go to the terminal as RGB, a quarter fewer bytes`.

### Task 2: Adaptive resolution

**Files:**
- Modify: `src/base/geom.rs` (`Raster`, `raster`, `MIN_TILE_ROWS`, `Viewport`), `src/base/ansi.rs` (`place`),
  `src/core/ext/draw.rs` (the snapshot's `out`, placements), the core's relayout and load paths (the toast, the log
  line), `src/main.rs` or the budget's reader (`PEEK_IMAGE_BUDGET_MIB`), the design doc.
- Test: `tests/geom.rs`, `tests/ansi.rs`, `tests/core_view.rs`, `tests/core_document.rs`, `tests/core_pointer.rs`.

**Interfaces:**
- Produces:
  - `geom::Raster { row_px: u32, width_px: u32, tile_rows: u32 }`.
  - `geom::raster(g: &Geometry, budget: usize) -> Raster`, a pure function with the spec's rule:
    - native `row_px = cell_h` when some tile height ≥ `MIN_TILE_ROWS` (4) passes the fit rule;
    - else the largest `row_px` that does, not below `cell_h.div_ceil(4)`;
    - `width_px = round(cols × cell_w × row_px / cell_h)`;
    - `tile_rows` is the largest that fits at that raster.
  - `Viewport::raster()`. `tile_rows()` and `tile_bytes()` come from it. `width_px()` stays the pane's native width
    (layout, hit tests, strips).
  - The tile snapshot's `out` is `(raster.width_px, tile_rows × row_px)`.
  - `ansi::place`:
    - at native: the same string as today;
    - below native: the source rect in raster pixels (`y = src_row × row_px`, `w = raster.width_px`,
      `h = rows × row_px`) plus `c={cols},r={rows}`.
  - The budget is `PEEK_IMAGE_BUDGET_MIB` × 1 MiB when that variable is set (a positive whole number), else
    `TERMINAL_BUDGET`. It is read once at the start and reaches `geom::raster` and `Tiles::capacity` as a value. A
    bad value is ignored, with a log line.
  - The toast is exactly `Lower resolution: the pane is larger than herdr's image memory`. It shows when a new
    layout's raster is below native and the previous layout's was native, or there was none.
  - The log line `{"ev":"raster","row_px":…,"cell_h":…,"tile_rows":…}` is written on every raster change, the
    first included.

- [ ] **Step 1: Write the failing tests.**
  - `geom::raster`:
    - 301 × 71 at 16 × 36, 64 MiB: `row_px` 36, `tile_rows` 14;
    - 376 × 94 at 16 × 36: `row_px` 33, `width_px` 5515, `tile_rows` 5;
    - 301 × 71 at 16 × 36 with a 24 MiB budget: below 36, and the result satisfies the fit rule with
      `tile_rows ≥ 4` while `row_px + 1` does not;
    - 2000 × 600 at 16 × 36: `row_px` 9 (the floor).
  - `ansi::place` below native: `y=`, `w=`, `h=` in raster pixels and `c=`/`r=`. At native: unchanged.
  - Core, with the 376 × 94 pane:
    - the first tile snapshot asks for `out = (5515, 165)`;
    - the draw's placements carry `c=376`;
    - the toast and the `raster` log line appear;
    - after a resize to 301 × 71, `out` is `(4816, 504)`, placements have no `c=`, no toast, and a `raster` log
      line.
  - Core: a click on the same cell gives the same page point (the pointer script's arguments) at the 376 × 94
    reduced raster as at native with the budget unset. Use the existing pointer test helpers.
  - Core: a screenshot's snapshot at a reduced raster asks for the native width (as today).
- [ ] **Step 2:** They fail.
- [ ] **Step 3:** Implement. The raster is decided wherever a layout is made today (load, resize, a `dpr` change).
  A change of raster makes a new tile generation.
- [ ] **Step 4:** All checks green.
- [ ] **Step 5: A pty run** with `PEEK_IMAGE_BUDGET_MIB=16` on the synthetic long document (`gen_long.py` in
  `briefs/blank-tiles/evidence/`), 1x, 301 columns.
  - The log shows a reduced `raster`.
  - Jumps and 3-row scrolls give 0 `ENOENT`.
  - Every placement carries `c=`.
- [ ] **Step 6:** Design doc: "Native pixels always" becomes the raster rule, the budget variable, the toast.
- [ ] **Step 7: Commit** `feat(viewer): a lower resolution when the pane's picture cannot fit herdr's image memory`.

### Task 3: The selection highlight as small stretched images

**Files:**
- Modify: `src/services/overlay.rs` (runs, images, `Strips`), `src/base/ansi.rs` (placing an image over `c × r`
  cells with its own `p=`, removing one placement), `src/base/geom.rs` (`STRIP_RESERVE_BYTES` replaces
  `STRIP_RESERVE_ROWS`), `src/core/ext/draw.rs` (`strip_reserve`), `src/core/tiles.rs` (`capacity`), the design doc.
- Test: `tests/overlay.rs`, `tests/ansi.rs`, `tests/core_state.rs`, `tests/geom.rs`.

**Interfaces:**
- Produces:
  - Per cell row, the selection is cut into runs of whole cells:
    - **column runs:** consecutive cells whose coverage is the same in every pixel column and the same from cell
      to cell, drawn by one `1 × cell_h` RGBA image stretched with `c=<cells>,r=1`;
    - **cell images:** a cell whose coverage changes inside it, drawn by its own `cell_w × cell_h` RGBA image.
  - Images with equal pixels are sent once and placed as often as needed under distinct `p=` ids.
  - Image ids stay below every tile id (`geom::image_id`).
  - No `X=`/`Y=` offsets.
  - `STRIP_RESERVE_BYTES = 1 MiB` replaces `STRIP_RESERVE_ROWS` and its headroom row in `fit_tile_rows` and
    `Tiles::capacity`. `Strips::bytes` counts the distinct images held.

- [ ] **Step 1: Write the failing tests.**
  - `the_runs_paint_what_the_strip_painted`: for a set of rectangles, a row composed from its runs equals
    `overlay::strip`'s row pixel for pixel. Keep `strip` as the reference, in the tests if nothing else uses it. Use
    at least these sets:
    - a full line;
    - a line ending mid-cell;
    - a line box boundary inside the row;
    - overlapping rects;
    - an empty row.
  - `a_paragraph_selection_sends_few_images`: 20 full lines at 2x full width send at most 4 distinct images and
    under 100 KB.
  - `fit_tile_rows`: 301 × 71 at 16 × 36 gives 18.
  - `core_state`: selecting the whole view at 2x full width keeps every view tile ready, and the bytes held stay
    within 64 MiB along a scroll.
- [ ] **Step 2:** They fail.
- [ ] **Step 3:** Implement. A selection change removes the placements it no longer uses and frees images nothing
  places.
- [ ] **Step 4:** All checks green. A pty drag selection over 30 rows at 2x geometry (fake terminal, as in
  `blank-tiles` round 1) gives 0 `ENOENT`.
- [ ] **Step 5:** Design doc: the highlight's images, the byte reserve.
- [ ] **Step 6: Commit** `perf(viewer): the selection highlight as small stretched images`.

### Hand check (the user)

- **Colours and sharpness unchanged on both screens,** with the long document. Jumps and scrolls show no blank band.
- **With `PEEK_IMAGE_BUDGET_MIB=16`:**
  - the toast appears;
  - the text is softer but readable;
  - a click and a drag select the right text;
  - moving the window to the other monitor and back shows no blank band.
- **A large drag selection at 2x** stays highlighted and the page under it stays drawn.
