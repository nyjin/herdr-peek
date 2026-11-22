# peek: follow the monitor's scale (short design)

Date: 2026-11-22. Status: approved by the user on 2026-11-22. A small change on the `layered-core` branch, before
that branch merges.

## Intent

The user has two monitors with different scales. When the terminal window moves from the lower-resolution monitor to
the higher one, peek's text becomes too small to read. peek must re-lay out for the monitor the window is now on:

- its text keeps the same size relative to the terminal's text;
- it is captured at the new monitor's density.

## Why it happens

- **The device pixel ratio is read once.** `dpr` comes from macOS's main screen at start (`mac::system`,
  `driver::run`) and never changes.
- **The cells change, the ratio does not.** Moving the window to a 2x monitor doubles the pane's cell size in pixels
  (for example 18 → 36 px) while `dpr` stays 1.
  - The page's CSS width (`cols × cell_w / dpr`) doubles.
  - The font size, set from `cell_h / dpr` when the page was built, does not.
  - So the text shows at half size.
- **A terminal font change hits the same path.** Changing the font size (Cmd + / −) changes the cells the same way,
  and is wrong in the same way until a reload.

## Approaches

| | Approach | Trade-off | Verdict |
|---|---|---|---|
| A | `dpr` follows the cell size: when the pane's cell size in pixels changes, scale `dpr` by the same ratio | Portable (no OS query, so it serves the later Linux and WSL2 work); the page's CSS width and font size stay as they were, so only a relayout and new captures are needed; a terminal font change follows too | **Chosen** |
| B | Ask macOS for the scale of the screen the window is on, on each resize | Exact, but macOS-only; "the main screen" follows keyboard focus, so it is wrong while another app on the other monitor has focus | Rejected |
| C | Keep `dpr`, rebuild the page with a new font size on each resize | Text size right, but captured at the old density (blurry on the 2x monitor), and the page reflows | Rejected |

## Design

1. **The anchor.** The core keeps the cell height in points: `cell_h_pt = cell_h / dpr`, from the first measurement
   whose pixel size is real (`Reading.pixels_known`), with the system's `dpr`.
2. **The update.**
   - When a later measurement with a real pixel size has a different `cell_h`, `dpr` becomes `cell_h / cell_h_pt`.
     That is the same ratio as the cell change, with no drift over repeated moves.
   - A measurement without a real pixel size never changes `dpr`. herdr 0.9.0 reports 8 × 18 px for hidden tabs.
3. **The relayout.** A changed `dpr` relays out exactly as a resize does: the same anchor, the same lock, and
   `SetFrame` with the new point size. Then the tiles are invalidated, recaptured and the selection's rectangles
   refreshed.
   - `css_w`, `font_px` and the reading position stay as they were.
   - The page is not rebuilt.
   - The log gets a `scale` line with the old and new `dpr`.
4. **WebKit's own density (to verify first).** The tiles are drawn into buffers of the pane's device pixels, so sizes
   are right whatever WebKit renders. But a hidden `WKWebView` may keep rendering at the scale it started with, so
   on the 2x monitor the image would be upscaled and slightly blurry. The implementer checks this first, in a
   WKWebView harness and on the user's two monitors if needed. If the density does not follow, they find a way to
   make it follow `dpr`, preferring public API, and report what they chose.
5. **Font zoom.** A terminal font-size change takes the same path. peek's text follows the terminal's, and the
   page's width in CSS pixels stays the same.

## Non-goals

- A zoom preference per monitor.
- Reacting when herdr sends no resize for a pixel-size change. If herdr 0.9.0 does not signal a move between
  monitors, the implementer says so; the user's report suggests it does.
- Any change to peek's own zoom (`+`, `-`, `0`).

## Tests

- **Core tests:**
  - a measurement with doubled cells doubles `dpr`, keeps `css_w` and `font_px`, and relays out keeping the anchor;
  - moving back halves it;
  - a measurement without a real pixel size changes nothing;
  - the anchor comes from the first real measurement;
  - repeated moves do not drift.
- **Behaviour.** This is a new behaviour, so it lands as a `feat:` commit, and the current design doc says how
  `dpr` is found.
- **Hand test:** a row in Checkpoint B.
  - Move the terminal window between the two monitors, both ways. The text keeps its size and is sharp on each.
  - Change the terminal's font size: peek's text follows.
