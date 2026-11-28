# peek: fit herdr's image memory (RGB tiles, adaptive resolution, a small highlight)

Date: 2026-11-28. Status: approved by the user on 2026-11-28 in conversation. Builds on the `blank-tiles` branch
(`6d2f10d`: the terminal budget, tiles cut to fit it, the retake of a lost tile).

## Intent

herdr keeps at most 64 MiB of Kitty images per pane and frees old ones silently when a new one does not fit. The
`blank-tiles` fix keeps peek's own images under that budget by cutting tiles smaller. On a large pane at 2x even that
runs out: the view's own pixels, plus the selection's strips, can be more than the budget, and then parts of the view
are freed and show blank.

The user's words: rather than being cut above 67 MB, show a lower resolution. Check the size of the picture; while
the user does not change the resolution, keep the lower resolution; when the resolution goes down again, come back.

So:

- **A pane whose picture cannot fit at its own density is drawn at a lower one,** sharp as the budget allows, and
  goes back to its own density when the pane's pixel size changes so that it fits again.
- **Two changes make the native density fit more often,** with no visible change:
  - tiles sent as RGB (3 bytes a pixel) instead of RGBA (4);
  - the selection highlight drawn as a few small images stretched over whole cells, instead of one image the pane's
    width per row.

## Facts this rests on

- herdr's pane stores every image as decoded pixels: zlib is inflated and PNG decoded into RGBA before an image is
  stored, and the 64 MiB counts those bytes (herdr 0.9.0, vendored `graphics_image.zig` and `graphics_storage.zig`).
  Compression does not help. RGB is stored at 3 bytes a pixel.
- herdr re-sends every placement to Ghostty with `c=`/`r=` and the image's own format (`f={format_code}`)
  (`src/kitty_graphics.rs`).
- Spike through herdr into Ghostty, on the 1x display
  (`~/.local/share/herdr-skills/herdr-parallel-worktree/briefs/adaptive-density/spike/results.md`):
  - A reduced-density image placed with a source rect and `c=`/`r=` fills exactly those cells. Two of them stacked
    meet without a gap or an overlap. The scaling is linear, so the picture is softer.
  - `f=24` through shared memory shows right, native and scaled.
  - One image placed twice (`p=1`, `p=2`), 1 px wide, stretched over 20 cells, translucent, blends over a tile and
    over text.
  - A pixel offset inside a cell (`X=`, `Y=`) moves the image but also stretches it: herdr asks Ghostty to fill
    whole cells. Offsets are not used.
- The tiles are already opaque: `draw_tile` fills each pixel with the page background at alpha 255 before it draws
  the snapshot. So RGB changes nothing on screen, translucent terminals included.

## Approaches

| | Approach | Verdict |
|---|---|---|
| A | Compute from the pane's size, before any capture, whether the view fits at the native density, and pick the density | **Chosen.** A tile's bytes are known before it is captured, so measuring a capture or waiting for a missing image gives the same answer later, after a blank band has shown once |
| B | Capture at the native density, and lower it after a capture too large or an `ENOENT` | Rejected: shows the failure first, same end state |
| C | Drop straight to 1x when the native density does not fit | Rejected: blurrier than needed. The largest density that fits is chosen instead |

The highlight: stretched small images (chosen) against cropping each strip to its selected columns. Cropping saves
little: a paragraph's selection spans most of the width.

## Behaviour

### 1. Tiles in RGB

- Tiles go to the terminal as `f=24`, 3 bytes a pixel. The strips stay RGBA, because they are translucent.
- The budget arithmetic counts 3 bytes per tile pixel and 4 per strip pixel.
- Nothing changes on screen.
- The incident's pane taken to 2x (301 × 71 cells of 16 × 36 px, the `blank-tiles` review's case) gets tiles of
  14 rows instead of 5 under today's strip reserve, so a jump captures about 6 tiles instead of 15. At 1x full
  width tiles grow from 72 rows to 96: the 12 MiB cap per image now holds more rows.

### 2. Adaptive resolution

- **Two scales.**
  - **The layout scale does not change.** That is `css_scale`, rows and `doc_rows`, the web view's frame, scroll
    positions, hit tests, the selection's rectangles, find, anchors, the strips. All stay at the pane's own cell size
    in pixels.
  - **Only the raster changes.** That is the snapshot's output size, the tile's bytes and the placement's source rect.
- **The raster is a whole number of pixels per cell row,** `row_px`, from `cell_h` (native) down. A fractional row
  height would make tiles meet off by a pixel.
  - The raster width is the pane's width in pixels × `row_px` / `cell_h`, rounded.
  - A tile of `T` rows is that width × `T × row_px`.
- **The rule.** The view fits at a raster when some tile height of at least `MIN_TILE_ROWS` rows passes `blank-tiles`'
  fit rule: the tiles the view can span, `SPARE_TILES` more and the strip reserve, all within `TERMINAL_BUDGET`.
  - Native when it fits at `row_px = cell_h`.
  - Otherwise the largest `row_px` at which it fits, but not below a quarter of `cell_h`. A pane so large that even
    that does not fit keeps the quarter, and the retake of a lost tile covers the rest.
  - The tile height is then the largest that fits at that raster, as today.
  - `MIN_TILE_ROWS = 4` is **the controller's call**. Without a floor, a pane just past the budget would keep the
    native density with one-row tiles, and a jump would need about 70 captures. The floor changes nothing on the
    user's screens: the built-in screen at 2x (3456 × 2234 px) and the external one at 1x (2560 × 1440) stay native
    for any pane. So does the `blank-tiles` review's 301 × 71 pane at 16 × 36, wider than either screen: tiles of
    5 rows today, 14 after RGB, 18 after the small highlight.
  - **A budget override, the controller's call:** `PEEK_IMAGE_BUDGET_MIB` (default 64) replaces `TERMINAL_BUDGET`
    when set. It is how a hand test sees a reduced raster on these screens, and how a herdr with another limit can
    be matched. It is read once at the start.
- **When it is decided.** At every new layout from the pane's pixel size: the start, a resize, a move to a monitor
  with another scale. Those already rebuild the tiles. It is not decided on a zoom, which does not change pixel
  sizes, and not on a selection, whose share is the fixed reserve.
- **Placements below native carry `c=cols,r=rows`.** The source rect is in raster pixels and the terminal stretches
  it over those cells. At native the placement is sent as today, without `c=`/`r=`, so today's path does not change
  (**the controller's call**).
- **Telling the user (the controller's calls).**
  - Entering a reduced raster shows a toast once: `Lower resolution: the pane is larger than herdr's image memory`.
    Coming back to native shows nothing.
  - Every raster change writes a log line (`"ev":"raster"`, with `row_px`, `cell_h` and the tile rows).
- **The screenshot (`s`) stays native.** It does not go through the terminal.

Examples, after RGB and the small highlight:

- **Any pane on the built-in screen at 2x (3456 × 2234 px):** native.
- **A 5K screen at 2x, full screen (about 320 × 80 cells):** native.
- **A 6K screen at 2x, full screen (about 376 × 94 cells):** `row_px` 34 of 36.

### 3. The selection highlight as small images

- Each cell row of the selection is cut into runs of whole cells.
  - **A cell the coverage does not change across, left to right** (coloured over the same pixel rows in every
    column): consecutive cells with the same vertical pattern become one run, drawn by one image 1 px wide and
    `cell_h` tall, stretched with `c=<cells>,r=1`.
  - **A cell the coverage changes inside** (a selection edge within the cell): its own image, `cell_w × cell_h`,
    placed without scaling.
- Images with the same pixels are one image, placed as often as needed with their own `p=` ids.
- No pixel offsets.
- The colour, the alpha and "set, not blended" stay as `overlay::strip` has them today.
- A selection then costs at most hundreds of KB.
  - The strip reserve becomes a fixed byte reserve, **1 MiB, the controller's call**, in place of
    `STRIP_RESERVE_ROWS`.
  - A selection larger than that is still covered by the retake.
  - At 2x full width, tiles become 18 rows.

## Order and releases

Each part is released on its own:

1. **RGB:** `perf(viewer): …`, a patch.
2. **Adaptive resolution:** `feat(viewer): …`, a minor release. It works with `blank-tiles`' strip reserve as it is,
   so it does not wait for part 3.
3. **The highlight:** `perf(viewer): …`, a patch.

## Left to the builder

- Where the raster is computed and cached (for example in `Viewport`, beside `tile_rows`), and its name.
- How a tile's pixels become RGB: pack the drawn RGBA, or draw into RGB directly.
- The image and placement id scheme for the highlight. It must keep the existing ranges: strips below every tile
  id.
- Test names.

## Not in this change

- A setting to force a lower resolution, or a resolution chosen by speed rather than the budget.
- The translucent background (a transparent page under RGBA tiles).
- herdr's per-transfer cap to Ghostty, which nothing here comes near. Its constant (`PANE_GRAPHICS_STREAM_MAX_BYTES`)
  was not read.
