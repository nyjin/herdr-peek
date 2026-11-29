# peek: WebKit viewer in one Rust binary — Design

> Current design for peek from 2026-11-15 (this repository; until 2026-11-17 the plugin lived in nyjin/herdr-skills under
> `herdr-plugins/peek`, where the versions 0.1.0 to 0.6.0 named below were released; releases here start again at 0.1.0). It replaces the glow/bat design
> (`2026-11-13-glow-preview-design.md`, kept as the record of the earlier versions). Measurements behind it:
> `evals/spike/README.md`.

## Purpose

A click on a path or link in a Claude Code pane shows it, rendered like a web page, in the pane to the right of that
Claude pane: markdown, source code, images and HTML (GitHub PR, Jira and Confluence content too until 2026-11-18 and
2026-11-28: "Jira and Confluence removed" and "PR links in the browser" below). Nothing has to be installed besides the plugin itself (the old version needed glow, bat, acli, jira-cli, cme and gh).

## User decisions (2026-11-15)

- Render inside the herdr pane; a window outside the pane is not a plugin. A light browser engine (macOS's own WebKit,
  hidden) renders; the frames are shown with Kitty graphics. Not Electron, not a terminal-text renderer.
- The whole plugin is one Rust binary. Python, glow and bat go.
- Text must stay sharp: frames use the pane's native pixels.
- Controls: keys in the viewer, herdr actions, and a top bar; hovering a top bar item shows a tooltip with its
  shortcut.
- Find works like an editor's: match case, whole word, regular expression.
- Remote images in local documents always load.
- A changed file is redrawn automatically (file change events, not polling).
- Links inside a rendered page: a local file opens in peek (with back); a web address opens in the default browser.
- File types: markdown, source, images, SVG and HTML. PDF only if it renders well (left out of 0.5.0).
- Jira, Confluence and GitHub PR content was fetched through each service's API with a token that the user registered
  with `peek auth`, and shown in the pane. (Jira and Confluence were removed on 2026-11-18, GitHub PRs on 2026-11-28:
  their addresses open in the browser.)
- Screenshots go under `/tmp` (layout below).
- Theme follows the system (dark/light); the page's font size follows the terminal's; zoom 50-200 % in 10 % steps,
  remembered. (Since 2026-11-18 the colours are the terminal's and the code font Ghostty's:
  `2026-11-18-peek-terminal-theme-and-fonts-design.md`.)
- Page scripts are off; HTML inside markdown is shown but never runs. Mermaid and math show as code blocks for now.
- Scope of this round: implementation, tests and commits. No PR, merge or release.

## What goes, what stays

Goes (from the 2026-11-13 design and the README): glow, bat and the `brew install` step; acli, jira-cli, cme, gh and
the `claude -p` MCP fallback; the "do not open a browser" non-goal (there is now an open-in-browser command); the less
menu and its keys (`s`, `f`, `m`); `~/.cache/peek` documents as markdown; Python and its tests.

Stays: one viewer per Claude pane, opened with `herdr plugin pane open --placement split --target-pane <source>
--direction right --no-focus`; the state file per source pane (`~/.local/state/peek/<source>.json`) and the
`.viewer` file; nothing opens without a click (0.6.0: or a selection); the herdr action that toggles rendered/source; path resolution
(below, moved here unchanged).

## Requirements

- macOS (WebKit through objc2). herdr ≥ 0.9.3 (`link_handlers`, `plugin pane open --env`; standard Kitty graphics
  in panes since 0.9.2). Kitty graphics are on by default in herdr 0.9.5 (`[terminal] kitty_graphics`).
- A terminal with Kitty graphics outside herdr (Ghostty).
- No other tool.

## Binary and plugin layout

```
herdr-peek/                (repository root)
  herdr-plugin.toml        panes, actions and link handlers run bin/peek
  bin/peek                 launcher: runs target/release/peek; if it is missing, prints how to build it
  Cargo.toml, src/         the crate
  tests/                   cargo integration tests (platform-neutral)
  evals/                   spike and screenshots (not shipped behaviour)
```

Subcommands: `peek link` (link handler action), `peek action <name>` (herdr actions: toggle, reload, find, zoom-in,
zoom-out, zoom-reset, screenshot, browser, back; and select-to-open, the switch), `peek viewer` (the pane); since 0.6.0 `peek watch [--spawn]` (the select-to-open watcher, or start it detached)
and `peek select <text>` (one selection through select to open, as the watcher would; for tests and by hand).

The crate is in layers, each importing only its own layer or lower ones; `tests/layers.rs` fails on any import
against that direction (since 2026-11-22: `2026-11-21-peek-layered-core-design.md`). Everything but `mac/` builds and
tests on Linux; CI runs `cargo test` on Ubuntu and macOS.

| Layer | Folder | Modules |
|---|---|---|
| 1 base | `base/` | `model` (the state file's items and mode, a clicked string classified as a path or web address with `:line`, actions, the find query), `geom` (`Viewport`: rows, tiles and CSS px at the page zoom, a cell's centre), `input` (keys, SGR cell mouse reports, Kitty replies and OSC answers parsed; `Gestures`), `text` (terminal widths, cutting, the status row's text), `ansi` (Kitty graphics commands, mouse modes, the caret, the colour query, entering and leaving the terminal), `color`, `fsutil`, `proc`, `platform` (the traits an adapter implements) |
| 2 services | `services/` | `resolve` (clicked text to candidates, rules below), `select` (select to open), `state` (state files, viewer bookkeeping, the zoom preference, the `/tmp` layout), `herdr` (the herdr CLI), `page` (page HTML: template, theme, CSP), `script` (peek's own page scripts), `theme` (the terminal's colours and Ghostty's font), `filekind`, `overlay` (the selection's strips), `widgets` (row 1 and the toast) |
| 3 core | `core/` | the viewer's state and rules, with no platform call, global or clock: `Viewer` and its one entry `handle(Event, now) -> Vec<Effect>`; the sub-states (`document`, `tiles`, `lock`, `pointer`, `selection`, `last_row`, `row1`, `theme_state`, `history`, `choices`); the handlers by concern in `ext/` (`document`, `draw`, `relayout`, `screenshot`, `theme_ask`, `choices`, `find`, `jobs`, `hover`, `selection`, `links`) |
| 4 entry | `main.rs`, `compose/`, `cli/`, `driver/` | `main.rs` (the subcommands only), `compose` (since 2026-11-29: the table of which adapter serves each trait by OS and access, and the platform put together from it), `cli/link` (`peek link`, `peek action`, one selection), `cli/watch` (the select-to-open watcher), `driver` (`peek viewer`: the main loop, its threads and the core's effects, through the traits only) |
| adapters | `unix/`, `portable/`, `cdp/`, `linux/`, `wsl/`, `mac/` | each implements `base::platform`'s traits and imports only `base`; the composition module chooses them and injects what they need. `unix/`: the terminal (`tty`: size, raw mode, resize and signals), shared memory for tiles (`shm`), locks, the herdr socket check, OSC 52 copies (`osc52`). `portable/`: file change events on `notify` (`watch`), the command opener (`CommandOpener`, with the command the composition module chose), a main loop, plain system values. `cdp/`: headless Chrome over its CDP pipe. `linux/`: desktop settings, the X11 and Wayland clipboard. `wsl/`: the Windows clipboard, settings and browser through one `powershell.exe`. `mac/` (macOS only): the hidden `WKWebView` (`webview`), the main loop, system values, the pasteboard |

Sections written before 2026-11-22 name the modules as they were then: `target` is now in `base::model`; `kitty` in
`base::ansi`, `core::tiles` and `unix::shm`; `term` in `base::input`, `unix::tty` and `services::widgets`; `gesture`
in `base::input`; `render` in `mac::webview` (its loops and band arithmetic in `core`); `viewer` in `core` and `driver`;
`watch` in `portable::watch`; `watcher` in `cli::watch`; `link` in `cli::link`.

`bin/peek` runs the checkout's build (`target/release/peek`) when there is one, else the release binary for the
plugin's version and platform (`peek-<os>-<arch>` of the GitHub release `v<version>`), fetched once into
`.release/<version>/` and checked against its `.sha256` (since 2026-11-29; "peek on Linux, WSL and SSH" below).

## Flow

1. A click matches a link handler → herdr runs `peek link` with `HERDR_PLUGIN_CLICKED_URL` and `HERDR_PANE_ID`.
2. `peek link` classifies the text. A web address (a GitHub PR among them) goes to the opener and nothing else happens.
   A path is resolved (below) and written to the state file, and the viewer pane opens if the source pane has none.
   Focus stays on Claude.
3. The viewer sees the state change, shows `Loading <name> ...` as terminal text, builds the page, loads it in the
   hidden WebKit view, captures and shows it. A scroll key pressed before the page is ready is undone: the load puts
   the view where the page opens (its line, or the position a reload or Back keeps). Clicks and hovers on a page still
   loading are dropped. Both were so before the layers too.

Inside the viewer (since 2026-11-22): `driver::run` starts the core (`core::Viewer`) on the platform's main loop. What
happens is an `Event`: the start, terminal input (with the time it was read), a new pane size, a new state, a file
change, and every answer the platform gives back. The driver hands each to `Viewer::handle` with the time it handles
it, and runs the `Effect`s that come back in order, through the platform traits: write to the terminal, load a page,
run a script, snapshot, transmit or free a tile, set a timer, copy, open, read the fonts, measure the pane,
write a log line, follow a file, quit. A script's or snapshot's answer and a timer come back carrying the `Reply` or
`Timer` the effect named, with the epoch it belongs to (the page load, the tile layout, the lock hold, the toast, the
open, the colour query), and the core drops what is stale. Only the input thread, the state thread (the state file
every 30 ms), the font thread, the opener and the file watch run off the main loop, and they only post
events to it (the opener posts nothing).

### Path resolution (on a link click; unchanged from the 2026-11-13 design)

The clicked string is judged after stripping `file://`, a trailing `:line[:col]`, and quotes, brackets and punctuation.

1. Absolute path or `~/`: open it right away if the file exists.
2. Any other path: collect candidates from the four sources below all at once. The order does not affect the result.
   - Working folder: join onto the `foreground_cwd` of the clicked pane (not `cwd`; in a session that moved into a
     worktree, `cwd` points at the old location).
   - scratchpad: join onto `<Claude's temp root>/*/<session id>/scratchpad`. The root is `claude-<uid>` under
     `$CLAUDE_CODE_TMPDIR` when set, else under `/tmp` (on macOS by its real path, `/private/tmp`), as
     `compose::claude_tmp_root` gives it. The session id is the pane's `agent_session.value`. A leading
     `scratchpad/` is dropped before joining.
   - Transcript: absolute paths found in `~/.claude/projects/*/<session id>.jsonl` whose tail matches.
   - git: files (tracked and untracked, ignored files excluded) of the repository that `foreground_cwd` belongs to
     whose tail matches.
   - A string that starts with `…/` is used only for tail matching.
3. Remove duplicates by real file (realpath). One candidate opens; several show a selection list in the viewer (as
   terminal text, the most recent in the transcript first); none gives a herdr notification "file not found". The list
   takes the shown page's place, as loading does: nothing draws, scrolls or follows that file's changes until another
   page opens: a number, or `r`, `v` or `h`, which do what they would have done without the list. Nothing the pointer
   did on the page stands: its waiting scripts, the status row and the selection (the selection since 2026-11-21,
   behaviour decision 7 of the layered-core design). Showing the list ends what was under way for the old page: a load,
   a start-up retry or a relayout that finishes later leaves the list alone, and no relayout starts while it
   stands: one that was waiting applies only its size and zoom, for the next page, and `+`, `-` and `0` under the list
   do nothing, as on main. Since 2026-11-21 (decision 8); before, any of them could draw the old page over the list. Of
   two opens still waiting (for the cell size or the terminal's colours, or a reload for the
   colours), the one asked for last wins. A relayout that a page load overtakes is dropped, as the load lays the page
   out again; the size and zoom it applied stay. A ready poll or a late-image watch for a page that went stops (since
   2026-11-22; before, a poll for a page replaced could write its "did not finish loading" over the newer page). Every
   way a page opens ends the list (decision 9; before, a reload of a link page left the list's digits active and the
   page's pointer scripts blocked; link pages are gone since 2026-11-28).

## The page

- Markdown: pulldown-cmark with tables, strikethrough, task lists and footnotes. Source: syntect with the onig engine
  (line numbers; the clicked line marked and scrolled to). Images and SVG: an image element on the page background.
  HTML files: loaded as they are, scripts still off.
- Template: the terminal's colours and, under Ghostty, its font for code (`theme`; asked at start and on reload),
  Catppuccin Mocha (dark) or Latte (light) when the terminal does not answer; the base font size follows the
  terminal cell height in CSS pixels; the find highlight styles (`::highlight(peek-find)`, `::highlight(peek-cur)`)
  are in the template from the start (inserted later, the first capture misses them).
- CSP: `default-src 'none'; img-src * data: file:; style-src 'unsafe-inline'; font-src data: file:`. Page scripts
  off through `WKWebpagePreferences.allowsContentJavaScript = false`; peek's own scripts run through
  `evaluateJavaScript`.
- Page files go to `/tmp/peek-<uid>/<project>/<session>/pages/`. The read-access root given to `loadFileURL` must
  cover both the page and the document's folder (relative images fail otherwise): use `/`.
- Ready when the navigation's own marker (a query on the page URL) is current and `document.readyState` is
  `complete`. Images that finish after the first capture trigger a re-capture of the screen.

## Showing it in the pane

- Kitty graphics written to the viewer's own terminal; herdr renders them. Transmission through POSIX shared memory
  (`t=s`). Tiles go as RGB (`f=24`, 3 bytes a pixel, since 2026-11-28): they are opaque, because the page's
  background is filled in at alpha 255 before the snapshot is drawn, so the alpha byte is dropped as the tile is
  stashed (the web view draws RGBA, the transport packs). The selection's strips stay RGBA (`f=32`): they are
  translucent. Temp files are accepted only from `$TMPDIR`; inline base64 is far too slow for whole screens.
- The pane's own pixels (scale 1.0) while the picture fits the terminal's image memory, a lower resolution when it
  does not (since 2026-11-28, `2026-11-28-peek-adaptive-resolution-design.md`).
  - The layout stays at the pane's cell size: `css_scale`, rows, the web view's frame, hit tests, the selection and
    its strips. Only the raster changes (`geom::raster`): the tile snapshot's output size, the tile's bytes and the
    placement's source rect.
  - The raster is a whole number of pixels a cell row, `row_px`, from the cell's height down to a quarter of it. It
    is native when some tile height of at least `MIN_TILE_ROWS` (4) rows passes the fit rule below (the tiles a
    view spans, two spare tiles and the strip reserve within the budget); else the largest `row_px` at which one
    does. A pane so large that not even a quarter fits keeps the quarter, and the retake covers the rest. The
    raster is decided where a layout is made (a page's first layout, a resize, a change of the cells' pixel size),
    not on a zoom or a selection.
  - A placement below native carries `c=<cols>,r=<rows>` and a source rect in raster pixels: the terminal stretches
    it over those whole cells, and stacked placements meet without a gap. At native the placement is as it was,
    without `c=`/`r=`. No pixel offsets (`X=`/`Y=`): herdr stretches the image to fill whole cells.
  - The budget is `PEEK_IMAGE_BUDGET_MIB` MiB when that variable is a positive whole number (read once, at the
    start; a bad value is ignored and logged), else `TERMINAL_BUDGET`. A hand test sees a lower resolution with it,
    and a herdr with another limit can be matched.
  - Entering a lower resolution shows a toast once, `Lower resolution: the pane is larger than herdr's image
    memory`; coming back shows nothing. Every raster change writes a `raster` log line (`row_px`, `cell_h`,
    `tile_rows`). The screenshot (`s`) stays native: it does not go through the terminal.
- Byte budget per image, not a fixed size: one image costs about 91 ms on screen at 12 MB and 318 ms at 21.5 MB (two
  data points; 67 MB was refused). So the document is captured in tiles of at most 12 MB (tile height = budget / (pane
  pixel width × 3), fewer rows when the terminal's budget asks, below), possibly less than a screen. The visible
  screen is shown as one placement per visible tile, each with a source rect inside its tile (a source rect past an
  image's end stretches the picture).
- Scrolling moves placements only (measured 34-40 ms key-to-screen, the same as terminal text). Tiles around the view
  are captured ahead while idle; tiles far away are deleted (`a=d`).
- The terminal holds a budget of images, not all of them (since 2026-11-28; before, a long document showed blank
  bands). Herdr's pane keeps 64 MiB of Kitty images (0.9.0 to 0.9.5) and, to take a new one, frees old ones without a
  word: the unplaced ones first, then placed ones, the oldest first; Ghostty 1.4.0 keeps 320 MB per screen. Peek kept
  up to eight 12 MB tiles ready, so a tile it placed later was gone and showed as the page background. Now the tiles
  held, with the selection's images (those sent, or those the view is about to send), stay within 64 MiB
  (`geom::TERMINAL_BUDGET`). A capture for the view first frees the ready tiles farthest from it, and the idle
  prefetch takes the missing tile nearest the view only when a farther one can make room. Tiles are cut to fit
  (`geom::raster`, its `tile_rows`): at most 12 MiB, and small enough that the tiles a view spans, two spare tiles
  and a fixed reserve of 1 MiB for the selection's images (`geom::STRIP_RESERVE_BYTES`) fit (tiles count 3 bytes a
  pixel). That leaves 1x full-width tiles at 96 rows (12 MB); at 2x full width they are 18 rows (9.4 MB, 5 per view)
  where 12 MiB tiles (24 rows, 4 per view) left no room for the two spare tiles. At equal distance from the view the
  tile above is freed before the one below, the prefetch having taken below first. Placements report errors
  (`q=1`): a tile the terminal answers `ENOENT` for is captured again, once per tile and view position, so a terminal
  that cannot hold the view does not loop.
- The selection's images (`services::overlay`). Herdr places images in whole cells, so each cell row of the
  selection is cut into runs of whole cells:
  - consecutive cells the coverage does not change across, left to right (coloured over the same pixel rows in every
    column), are one image 1 px wide and a cell tall, stretched over them with `c=<cells>,r=1`;
  - a cell the coverage changes inside (a selection's edge) has an image of its own, a cell large, placed as it is.
  - Images with the same pixels are sent once and placed as often as needed, each placement under its own `p=`.
    No pixel offsets (`X=`/`Y=`), which herdr distorts.
  - A change of the selection removes the placements it stops using (`a=d,d=i,i=,p=`) and frees an image nothing
    places any more (`d=I`); image ids stay below every tile id. The colour, the alpha and "set, not blended" are
    as they were.
  - A paragraph of 20 lines at 2x full width is a handful of images and under 100 KB, where it was 14 MB. The
    reserve is a fixed 1 MiB; a selection over it is covered by the retake.
- Resize: re-measure (cells and pixels from `TIOCGWINSZ`), re-lay out, keep the reading position by the element at
  the top of the screen, drop and rebuild the tiles.
- The device pixel ratio starts as the scale of the screen showing the terminal's window, then follows the pane's
  cell size in pixels (since 2026-11-22: `2026-11-22-peek-follow-monitor-scale-design.md`; before, it was the main
  screen's and kept its start value, and on a 2x monitor the page's text could show at half size).
  - The start: the frontmost application's frontmost window (`NSWorkspace`'s frontmost application, its first
    on-screen window at layer 0 from `CGWindowListCopyWindowInfo`), which is the terminal that opened peek. Its
    bounds are turned from Quartz's coordinates to Cocoa's, and the screen holding the window's centre gives the scale.
    If any of that is missing, the main screen's scale is used. For a process with no window the main screen is the
    menu bar's, which need not be the terminal's.
  - The first measurement with a real pixel size chooses the starting ratio and anchors the cell height in points.
    The frontmost window's screen is only the guess until then (peek may start with another window in front, on
    another screen: a pane on the 1x screen came up at 2x, twice the text size, and kept it). The choice is among the
    connected screens' scales (`Density`): the one for which the cell height over the scale is closest, in ratio, to
    the terminal's font size times 1.3 (`ghostty +show-config`: `font-size`, read with the fonts; Ghostty's 14 gives
    cells of 18 px on 1x and 37 px on 2x). With no font size, or screens of one scale, the frontmost window's screen
    stays the rule. The anchor waits while the font size is being read (the colour query, 300 ms at most).
  - A later one with another cell height sets the ratio to that height over the anchor, the same ratio as the
    cells'. The ratio snaps to a screen's scale within 4 %: 8 x 18 px cells after 17 x 37 px ones give 1.0, not 0.973 (the
    anchor, 18.5 pt, comes from the 2x cells). That also corrects a first measurement from a tab never shown. This happens when the window moves to a monitor with another scale, or the terminal's font size changes.
    herdr resizes its panes when only the pixel size changes, so it arrives as a resize.
  - The change is logged (`scale`, the old and new ratio) and relays out as a resize does. The page keeps its font
    size, row height and reading position, and its tiles are captured again at the new density. Its CSS width stays
    too while the cells keep their proportions. Whole-pixel cells seldom keep both exactly: 8 x 18 to 17 x 37 px
    widens it by about 3 %, and the page reflows. That small reflow is accepted, as the text size is right.
  - A pane that reports no pixels (the 8 × 18 px fallback) changes nothing.
  - Snapshots, the screenshot's included, are rendered at the pane's density. WebKit renders a windowless view's
    snapshot at the main screen's scale, which need not be the pane's, so peek asks for the `snapshotWidth` that
    gives the tile's pixel width, from the scale the last snapshot came back with.
- A document position becomes a row by one of two rules: bringing something into view (the clicked line, a find
  match, an anchor) takes the row it falls in (floor); putting a position back after a relayout takes the nearest row
  (round). Behaviour decision 1 of the layered-core design named the two rules (2026-11-21); what each place does did
  not change.
- The top row is terminal text (the top bar); images start on the second row.

## Input

Changed 2026-11-20 (text selection and link hover; design: `2026-11-19-peek-text-selection-and-link-hover-design.md`).

- Raw mode. Mouse reports in SGR cells: `?1000h ?1003h ?1006h` (presses, releases, drags and moves, wheel); a
  report's cell stands for the pixel at its centre (`geom::cell_center`), so the pointer moves in steps of a cell.
  Until 2026-11-20 peek asked for pixels (`?1016h`), but herdr before 0.9.4 answers that with cell numbers, which
  cannot be told apart from pixels (found in the hand test); herdr 0.9.4 and later take a cell's centre the same way.
  `input::Gestures` tells a click, a drag, a double-click (the system's double-click interval) and hover apart.
- Wheel scrolls.
- A click (press and release in one cell) follows a link on release, so a drag that starts on a link does not open
  it. The pixel becomes a document point (CSS px: device px / (device pixel ratio × page zoom), plus the view's top);
  peek's hit script scrolls that point into the web view and takes `elementFromPoint(...).closest('a')`. A local file
  opens in the same viewer and pushes history; a web address goes to `$PEEK_OPEN`, else `open` (as do `o` and
  `peek link`'s web addresses; the viewer honours `$PEEK_OPEN` since 2026-11-21, behaviour decision 4 of the
  layered-core design); `#anchor` scrolls.
- A drag selects from the press to the pointer; a double-click selects a word (`Intl.Segmenter`, Korean included; at
  a word's end, that word). Releasing copies the rendered text as plain text, as Safari copies it (the source view:
  the file's lines without line numbers), with a pasteboard mark that select to open skips, and a toast
  `● Copied to clipboard` stands for 2 s (since 2026-11-29: `✕ Copying is not available here` where the platform has
  no text copy, and `✕ Copy failed: <why>` when the copy failed, as an OSC 52 copy too large for the outer terminal
  does). The selection is drawn as small translucent images over the tiles in herdr's own selection colour (since
  2026-11-28: before, one image the pane's width for each row of the selection, up to 693 KB each at 2x); `Esc`
  (when neither the find row nor the `…` row is open), a click and another page take it away;
  zoom and a pane resize keep it. Its rectangles are asked for again after a resize, a zoom or late images; until the
  answer it is not drawn, but it is still there, and `Esc` or a click takes it away then too (changed 2026-11-21,
  behaviour decision 6 of the layered-core design: before, the emptied rectangle list read as no selection).
- The rectangles are found by walking only the text nodes from the range's start to its end (the walk starts at the
  start's node and stops at the end's, with no ordering of positions), so the work follows the selection, not the
  document (changed 2026-11-28: a selection across two blocks of a long flat page has the body for its common
  ancestor, and walking all of the body's text nodes with `intersectsNode` held WebKit at 100 % CPU for minutes).
  `tests/mac_selection.rs` holds both: the same rectangles as the whole walk gave, and a count of node visits on a
  document of 20,000 paragraphs.
- Hovering a link shows where a click would go on the last row (the status row: a file's path, a web address, an
  `#anchor`), in an inverted pill like the toast's, at the row's left end; the page draws one row shorter meanwhile.
  A toast wins over it; while the button is held it gives way to the page; while the pointer is on that row it does
  not change, and a click there follows the link it shows.
- One lock covers the web view's scroll position (WebKit takes a snapshot wherever the page was last scrolled to).
  Whatever scrolls the view for a result holds it for its whole span:
  - a capture, from its probe to its snapshot;
  - a pointer script (hit test, selection), for its eval;
  - a screenshot, from its line probe to its snapshot;
  - a relayout (a resize or a zoom), from its scroll-and-anchor to its restore.

  Anything else that needs it waits; nothing is dropped. Resizes and zooms asked for meanwhile merge into one
  relayout (the latest zoom wins), each screenshot asked for takes its turn, and a waiting relayout or screenshot
  starts on the release, before the next capture or pointer script. Pointer scripts run one at a time and keep their
  coalescing. Tiles already captured are still placed while a pointer script runs (changed 2026-11-21, behaviour
  decision 5 of the layered-core design: until then a pointer script did not hold the view, relayouts took no lock,
  and a polling screenshot could lose its turn to the next capture). A held page-script reply is nudged; only 5 s
  of silence fails the step: a pointer script unanswered after 100 ms gets a no-op script sent after it every
  100 ms, since WebKit sometimes holds an answer until the next script comes; after 5 s it fails, the lock goes and
  what waited starts, a later answer is dropped, and a failed selection step still counts as a selection for Esc
  and clicks (since 2026-11-22, behaviour decision 11 of the layered-core design: the held answer froze the
  viewer). The other holders' scripts are nudged the same way (a capture's scroll probe, a screenshot's line and
  scroll probes, a relayout's anchor, width poll and restore) and fail after 5 s, as their snapshots do: a failed
  capture is logged and its tile asked for again, a failed screenshot says so in a toast, and a failed relayout step
  goes on without its answer, so the new size and zoom still apply (since 2026-11-22). Each script of a relayout's
  width poll is a step of its own: a poll that goes silent goes on with the last height an answer gave, and one still
  answering at the old width ends after 5 s, as before.
- Default keys: `j`/`k`/↑/↓ a few lines, `space`/`b`/PgDn/PgUp a screen, `g`/`G` top/bottom, `/` find (keys on the
  find row: "Top bar"), `r` reload, `v` rendered/source (was `t` until 2026-11-17), `+`/`-`/`0` zoom in/out/reset,
  `s` screenshot, `o` open in browser, `h`/Backspace back, `q` close.
- SIGINT, SIGTERM and SIGHUP quit as `q` does; if the viewer is stuck, it restores the terminal and exits 500 ms
  later with 128 + the signal number (since 2026-11-21; before, a signal ended the viewer with the terminal left in
  raw mode with mouse reporting on). A panic on the main loop also leaves the terminal as `q` does.
- The same commands exist as herdr actions, so they work from the Claude pane too.

## Top bar

One text row: file name, then `⟳ Reload` · `⌕ Find` · `</> Source` · `↗ Browser` · `… More`, one column apart
(changed 2026-11-17 at the user's request: a symbol and a word per item, this order, zoom and screenshot behind
`…`). After following a link to another file, `← Back` (key `h`) stands first, as long as there is a page to go back
to (added 2026-11-20 at the user's request: nothing on screen said how to go back). The source button names what it
switches to: `</> Source` while the page is rendered, `◉ View` while the source shows. `… More` turns the row into:
`−` · percentage · `+` · `Reset` · `⎙ Screenshot` · `✕`; `Esc` or `✕`
returns to the bar, and zooming leaves it open for the next click. Hovering an item shows a tooltip with its name and
key (`Reload (r)`). Clicking runs it. A narrow pane shows the symbols without the words. A dropdown under `…` was not built: text over the page picture needs the
picture below the cell layer, which herdr's rendering of Kitty placements was not checked for.

While finding, the row becomes the find row, laid out after editors' find widgets (VS Code, Chrome): `⌕`, an
underlined field with the terminal cursor (a blinking bar) after the query and a dim `Find` while empty, `Aa` `ab`
`.*`, the position (`3/22`, `No results`, `Bad regex`), `↑` `↓` `✕`. Hovering a button shows its tooltip in the
field. While the row is open, keys go to the field as in an editor's focused find box: `Enter` and Down step to the
next match, `Shift-Enter` (`CSI 13;2u` or `CSI 27;2;13~`) and Up to the previous one, Backspace edits, `Esc` closes;
PgUp, PgDn, Home, End and the wheel scroll the page. Placing tiles moves the cursor, so every draw puts it back.
Every switch between the bar, the zoom row and the find row forgets the hovered item: a page that opens while the find
row shows closes it, and no item is hovered until the pointer moves (behaviour decision 10 of the layered-core design,
2026-11-21: before, a bar item the pointer was not on could show as hovered after the find row closed).

## Find

App-injected script, so it works with page scripts off. Matches are marked with the CSS Custom Highlight API (the
DOM is untouched): all matches lightly, the current one strongly. Options: match case, whole word, regular
expression (JavaScript syntax). Whole word and regular expression exclude each other, as in IntelliJ's and Xcode's
find (a pattern sets its own word bounds); match case goes with either (`FindQuery::toggle`). Measured 11-23 ms for a search, about 2 ms to step.
Find and selection pass over the same elements (`script::SKIP`): those never shown (`script`, `style`, `noscript`,
`template`), the source view's line numbers, and its note row past the highlighting limit, which is no line of the
file (since 2026-11-21, behaviour decision 2 of the layered-core design: before, find matched that note).

### Source view line cap

The source view shows the first 50,000 lines of a file (`SOURCE_LINES` in `services/page.rs`, beside the 20,000-line
highlighting limit). After them comes one more note row (the same class, so find and the selection skip it): "… N more
lines not shown (M in all). The rendered view shows the whole file." A `:line` past the cap marks that row (`note hit`)
and scrolls to it. The browser copy is not cut. Why: WebKit lays a whole page out again on its own every 30 s, and for a
table of 169,000 rows that took 9 to 23 s each time, during which the content process answers nothing and every tile
capture times out (measured 2026-11-28: 8 `no answer in 5 s` errors in 14 captures, 22 s to ready). Block rows lay out
1.5x faster and `content-visibility` chunks do not help once laid out, so neither fixed it; the cap does.

## Zoom

`pageZoom`, 50-200 % in 10 % steps, remembered in the state folder; the element at the top of the screen stays at the
top. Measured re-layout 38-40 ms plus capture. Each press steps from the zoom asked for last; presses made while a
relayout runs merge into the next one, so `+` pressed three times quickly lays out twice (at 110 % and then 130 %).
The viewer's zoom, which every conversion uses, changes in the same step as the web view's, once the relayout has read
the element at the top (changed 2026-11-21, behaviour decision 3 of the layered-core design: before, it changed at the
press, so for the length of that read the conversions used a zoom the page did not have yet).

At zoom Z % one CSS px is Z / 100 view points, while scroll positions, the document's height and client rects stay in
CSS px: every conversion between device px (or rows) and CSS px uses the device pixel ratio × the zoom (fixed
2026-11-20; before, tiles after the first left gaps or overlapped at any zoom but 100 %). WebKit stops a scroll at
whole CSS px and whole points, short of a fractional position, so at zooms other than 100 % the web view is 4 pt
taller than a tile and a capture keeps the whole tile in view.

## Screenshot

The current screen as PNG, also copied to the clipboard where pictures can be copied (since 2026-11-29: not over SSH
or at a console, where the toast says saved only). A toast in the middle of the pane's last row (an inverted
pill, like herdr's own "copied to clipboard") gives the path for 5 s, the middle of a long path cut so the file name
stays; a click on it takes it away sooner. Row 1 would hide the bar, and the page picture covers text, so the page
draws one row shorter while the toast stands. No herdr notification (user requests, 2026-11-17).

```
/tmp/peek-<uid>/                         0700, created and checked to be ours (not a link, owned by the user)
└── <project>/                           Claude's project name for the folder (as in ~/.claude/projects)
    └── <session>/                       the Claude session id of the source pane; pane-<id> if it has none
        ├── screenshots/<YYYYMMDD-HHMMSS>-<document>-L<line>.png
        ├── browser/<document>.html      the page handed to the browser by "open in browser"
        └── pages/                       pages the viewer loads
```

`/tmp` may be emptied on restart; that is accepted.

## Open in browser

A local document: write its page with absolute `file://` references to `browser/` and hand it to the opener
(`$PEEK_OPEN`, else `open`; the opener since 2026-11-21, behaviour decision 4 of the layered-core design). 

## File changes

Subscribe to file change events (`notify`: FSEvents on macOS, inotify on Linux) for the shown file's folder; react to
the file (writes, atomic renames). Debounce 300 ms; reload and keep the reading position.

## PR links in the browser (2026-11-28)

Design: `2026-11-28-peek-pr-links-in-browser-design.md`; plan: `docs/superpowers/plans/2026-11-28-peek-pr-links-in-browser.md`.
GitHub PR addresses were fetched through the GitHub API and shown in the viewer (title, state, description and
comments; a token from `peek auth github` in the macOS Keychain; fetched pages cached in `~/.cache/peek/links/`).
Since 2026-11-28 a PR address is a web address like any other: `peek link` hands it to the opener and no viewer pane
opens. Removed with it: `services/fetch/`, `Target::GithubPr`, `Fetched`, `Item.url`, the core's `Effect::Fetch`,
`Event::Fetched` and link reload, `peek auth`, `TokenStore` with the Keychain adapter, and the `ureq`,
`security-framework` and `tiny_http` dependencies. A state file an older peek wrote, with an item that has a web
address and no path, shows "Nothing to show". The token and the cache an earlier version left are removed by hand
(the README says how).

## Tests

- `cargo test` covers the platform-neutral modules: resolution (the old Python cases ported), classification, page
  building, find query building, tile and placement arithmetic, Kitty command encoding, state and `/tmp` layout.
- Since 2026-11-22 the viewer's rules are tested too: the core takes events and returns effects, so `tests/core_*.rs`
  feed it keys, mouse reports, answers and timers and check the effects and the state (row 1, toasts and find; the
  pointer, selection, hover and links; the document, tiles, relayout, screenshot, colour query and choice list; stale
  answers, the lock, page zoom 150 %); `tests/driver.rs` runs effects through fake adapters; `tests/layers.rs` checks
  the layer direction.
- `cargo test` runs everything, the language rule included (`tests/language.rs`). CI runs it on Ubuntu and macOS;
  `tests/mac_webview.rs` (the web view's script answers) and `tests/watcher.rs` (the watcher, which reads the
  pasteboard) run on macOS only.
- The viewer in WebKit is checked by hand and with the spike's harness in a herdr 0.9.5 session (key-to-screen, two
  viewers, resize, mouse); results go to `evals/`. While the layers were built, each change to the viewer's wiring was
  also run in a pty against the commit before (`peek viewer <file>` with scripted input, `viewer.log` compared).

## Left to the implementer

The exact keys for the find toggles, tooltip placement, tile budget tuning, the font size formula, and error page wording.

## Select to open (0.6.0, decided 2026-11-16)

herdr hands plugins no click on a path printed as plain text (see "What shipped" below), and no selection or copy
event either (`src/api/schema/events.rs` lists pane, tab, workspace and worktree events only). What herdr does do: when
a mouse selection ends, by drag or double-click, it copies the text to the system clipboard (`[ui] copy_on_select`, on
by default; `pbcopy` on macOS). peek uses that copy as its signal.

User decisions: web addresses and hyperlinks keep Ctrl+click; paths open by selecting them (drag or double-click).
Nothing changes what agents or programs print, and nothing sits between herdr and the pane's shell. If herdr starts
matching plugin link handler patterns against plain text (asked in herdr discussions #4465, #4771 and #5010; #609
asks for plain-text paths in general), paths open by Ctrl+click through the existing link handlers, and select to
open is reconsidered then (off by default or removed).

Checked by hand in a herdr 0.9.5 session (2026-11-16): a drag copied `2026-11-15-repo-layout-and-language-design.md`
from a shell pane; a double-click copied `docs/superpowers/specs/` plus the Korean particle U+C5D0 written right after
it, from a Claude Code pane (herdr's word selection splits at spaces, and Korean attaches particles without one). In
both cases the system clipboard changed and the text was on that pane's screen. herdr did not move focus to the pane
the selection was made in. `copy_on_select` and `[[startup]]` hooks exist in herdr 0.9.3, so the minimum stays.

### The watcher

`peek watch` is a background process, one per herdr server.

- Started detached by a `[[startup]]` hook (`peek watch --spawn`, which forks and returns) and, so that a fresh
  `herdr plugin link` needs no restart, by every `peek link`, `peek action` and `peek viewer` run when none is running.
  One per server: a lock file in `~/.local/state/peek/` keyed by `HERDR_SOCKET_PATH`. It exits when the server's
  socket stops answering twice in a row, 5 s apart (a live handoff reruns the startup hook under the new server).
- Every 150 ms it reads the pasteboard's change count (`NSPasteboard.changeCount`), not its contents. Only when the
  count changed does it read the string, and only when select to open is on.
- A change that carries peek's own mark (pasteboard type `local.peek.copy`, written with the viewer's text selection
  copies since 2026-11-20) is skipped, so a path copied in the viewer never opens through select to open. herdr's
  next copy clears the mark, as any write to the pasteboard does.
- The text is kept in memory for the checks below and never written anywhere; the watcher's `watch.log` in the state
  folder records what it opened and its errors only.

### Which pane, which file

1. The text is one line, 1 to 1024 characters, without control characters. A path the program itself broke over
   two lines (Claude Code wraps long lines with real line breaks) is therefore not opened; selecting the part on one
   line, such as the file name, still works.
2. The panes of the tab shown in the focused workspace (`herdr pane list`), except peek's viewer panes, are read
   (`herdr pane read --source visible`). A pane matches when the text is in one of its rows, or in its rows joined
   without line breaks (a long line the terminal wrapped; to be checked in the integration test). The focused pane wins when several match, otherwise the first.
   No match: the copy came from elsewhere (a browser, an editor) and nothing happens.
3. The text is resolved for the matched pane like a click (path resolution above), with two additions:
   - **Trailing characters.** When the text as selected resolves to nothing, up to 4 characters are dropped from its
     end, one at a time, and the longest form that resolves wins. Nothing is judged by script, so Korean folder and
     file names open as selected; a path followed by a one- or two-syllable particle opens without it (`kitty.rs:58`
     plus a particle opens line 58); a file whose name really ends in what looks like a particle still opens as
     selected.
   - **Path shape.** The form that resolves must contain a `/`, a file extension (`.md`, `.rs` ...) or a `:line`.
     Selection has no link handler pattern in front of it, so without this a double-click on a word in prose would
     open whatever file the word names: `peek` matches `bin/peek` by its tail, `peeking` would
     trim to it, `LICENSE` exists. Those stay no-ops; a bare extensionless name opens by Ctrl+click on a hyperlink
     only.
   Folders open nothing in this round (TODO below).
   Binary files other than images (a NUL byte in the first 8 KiB) are skipped. Nothing found: nothing happens, no
   notification (most selections are not paths).
4. One result opens in the viewer beside the matched pane without taking focus, as a click does; several show the
   numbered list.

### Turning it off

On by default. The herdr action `peek: select to open on/off` (`select-to-open`) toggles it; the choice is kept with
the zoom in `~/.local/state/peek/`. The README says what it relies on and what it cannot see:

- `copy_on_select` must stay on.
- Selecting the same text twice in a row opens nothing the second time: herdr does not copy text the clipboard
  already holds.
- A client attached over SSH copies to its own machine's clipboard, which peek cannot see.
- Selecting a path only to copy it also opens it (without focus).

Open item: newer macOS versions may ask the user before an app reads the pasteboard without a paste. macOS 15.6 asked
nothing in the hand check; later versions are not checked.

Checked with a throwaway plugin in the separate session (2026-11-16): herdr leaves a child of an action running after
the action ends (it is reparented to launchd), and records the action as succeeded, but only when the child does not
hold the action's stdout and stderr: herdr reads both pipes to the end (`finish_plugin_child` in
`src/app/api/plugins/runtime.rs`), so a child that keeps them leaves the action "running" until it exits. `peek watch
--spawn` therefore starts the watcher with stdin, stdout and stderr on `/dev/null` in a process group of its own, and
returns. Startup hooks run through the same code.

TODO (not in 0.6.0, user decision 2026-11-16): a selected folder opens a folder page (folders first, then files, by
name, with size and time; `..`; capped; entries open in peek; redrawn on change). Left out because everything else
peek shows is a file.

### Tests

- Neutral (`select` module): the text filter; pane matching (row, wrapped rows, several panes, focus preference, no
  match); trailing-character trimming; the path-shape gate (`peek`, `peeking`, `LICENSE` open nothing); resolution
  against temporary folders with Korean folder and file names in both NFC and NFD form, particles after files and
  lines, a selected folder opening nothing; binary skip; the watcher's decision loop driven by
  a fake clipboard (change count and string) and fake screens.
- macOS: the pasteboard reader; the lock and the exit on a dead socket.
- Integration in a separate herdr 0.9.5 session: a selection by drag and by double-click opens the viewer beside the
  pane it was made in (made by hand, as no API makes a herdr selection), plus `pbcopy` of on-screen and off-screen
  text for the timing (copy to first change) and the no-op cases.

## What shipped (0.5.0, 2026-11-15)

Built as designed, in the order of `docs/superpowers/plans/2026-11-15-peek-webkit-viewer-plan.md` (Tasks 2-4 by
three workers in parallel, the viewer in one stream). Integration test and timings: `evals/results.md`
(key to screen 44-52 ms against 38 ms for terminal text; click to the viewer's first change about 120 ms).

Differences from the design above:

- HTML files get `script-src 'none'; object-src 'none'` instead of the page CSP, so their own stylesheets, images and
  fonts load; scripts stay off (also in the browser copy).
- Markdown headings get GitHub-style ids (`#the-end`), so in-page links work.
- Jira comments come from a second call (`/rest/api/3/issue/<KEY>/comment?expand=renderedBody`), paged.
- Images on the same Atlassian site are downloaded with the token, attachments or not.
- The first page waits for the pane's pixel size (herdr reports it a moment after the pane starts); the page's font
  size is the cell height in CSS px / 1.35.
- The viewer checks the state file's modification time every 30 ms; a command already in the file when the viewer
  starts is skipped.
- The file watch reacts only when the file's modification time or size differs.
- In a narrow pane the top bar shows the keys instead of the words. `Enter` in the find field also steps to the next
  match. `=` zooms in as well as `+`.
- Each viewer writes `viewer.log` (timings, errors) in its session folder.
- PDF is not handled (it shows as text); no time was spent on it in this round.
- Clicks reach peek only as herdr hands them over (checked against herdr 0.9.5 on 2026-11-16, `src/app/actions.rs`
  `url_from_link_target`): with Control held, on OSC 8 hyperlinks (any target) and on `http(s)` addresses in plain
  text. A path printed as plain text, which is how Claude Code prints paths in a herdr pane, is not clickable; herdr
  does not detect paths in plain text (herdr discussion #609). Ways around it that change what agents print or put a
  relay between herdr and the shell were rejected: the first changes the user's output, the second hides the pane's
  foreground process from herdr's agent detection and working-folder tracking. Paths open by selection instead:
  "Select to open" above.

## What shipped (0.6.0, 2026-11-17)

Select to open as designed above, plus the bar and find changes asked for while trying it (sections "Top bar",
"Find" and "Screenshot" describe the result). Test record: `evals/results.md`.

Differences from the design:

- `peek select <text>` runs one selection the way the watcher does, for the integration tests (through the fake
  herdr) and by hand.
- The watcher also exits when the peek binary is replaced (checked with the server, every 5 s), so a rebuild or a
  plugin update does not leave an old watcher running; the next peek run starts the new one. `$PEEK_WATCH_CHECK_MS`
  shortens the check for the lifetime test.
- The rendered/source key is `v` (was `t`); the screenshot toast stands on the last row, which the page gives up
  while it shows.

## Own repository (2026-11-17)

peek moved out of nyjin/herdr-skills into this repository, with the history of `herdr-plugins/peek` (the glow-preview
history before the rename stays there). The plugin is the repository root, so `herdr plugin link` takes the checkout.
Checks are `cargo test` alone: the language rule became `tests/language.rs` (no Python). Releases are made by
semantic-release on every push to `main` (`CLAUDE.md`, "Releases"); a `v0.0.0` tag on the initial commit makes the
first release 0.1.0.

## Jira and Confluence removed (2026-11-18)

User decision: take Jira and Confluence out now and review them again later. GitHub PRs stay.

How it came to this: looking at the approach again, the Atlassian path (REST API with a token from
`peek auth atlassian <site>`) had never been run with a real token (`evals/results.md`: "fetching with real tokens
(none registered)"), and no token was registered. After trying a click without a token in a separate herdr session,
the user decided to take it out and review it later.

Now: an Atlassian address is a plain web address. A Ctrl+click on one goes to the browser like any other address;
selecting one opens nothing (select to open takes paths only). `peek auth atlassian` is no longer accepted. A viewer
whose state still holds an Atlassian link shows "… is not a GitHub PR link."

Removed: the `jira` and `confluence` link handlers, `Target::Jira` and `Target::Confluence`, `src/fetch/jira.rs`,
`src/fetch/confluence.rs`, the Atlassian client, token and auth prompt, and the download of images that need the token
(`localize` and its helpers in `src/fetch/mod.rs`, the attachment folder in the link cache), with their tests and
fixtures. All of it is in the history before this change.

For the review:

- Approach as built: Jira `GET /rest/api/3/issue/<KEY>?expand=renderedFields&fields=summary,status,assignee,description,comment`
  plus paged `GET /rest/api/3/issue/<KEY>/comment?expand=renderedBody`; Confluence
  `GET /wiki/api/v2/pages/<id>?body-format=view`. Both answer with rendered HTML, which suits the WebKit page. Basic
  auth with the account email and an API token, per site, in the Keychain (`atlassian:<host>`).
- The earlier way (2026-11-13 design): acli, jira-cli, cme, then the Atlassian MCP through `claude -p`. acli answers
  with ADF (a converter is needed), cme took 1.7-6 s and up to 121 s for a page, MCP 13-30 s and costs usage.
- Link shapes in past sessions (about 400 distinct Atlassian addresses): about 180 `/browse/<KEY>`, about 120
  `/wiki/spaces/<space>/pages/<id>/…`; the old patterns covered these. Not covered: tiny links (`/wiki/x/…`),
  `/wiki/pages/viewpage.action?pageId=<id>` and space home pages, a few each.
- API tokens appear to be allowed on the site in use (another tool there works with one); a site whose admins block
  API tokens would need OAuth (acli, MCP) instead.
- Not checked here: a token created with scopes is said to work only through `api.atlassian.com/ex/...`, not the
  site's own address that peek called; Atlassian API tokens are said to expire (at most a year). The 401 page covered
  an expired token.

## Text selection, copy and link hover (2026-11-20)

Design: `2026-11-19-peek-text-selection-and-link-hover-design.md`; plan:
`docs/superpowers/plans/2026-11-20-peek-text-selection-and-link-hover.md`. Built as designed ("Input" above
describes the result); hand test record: `evals/results.md`.

Differences from that design, and what building it found:

- The hit test and the selection script take a document point and scroll it into the web view themselves. Scrolled
  to the view's top, a point missed near the document's end (the view cannot scroll that far) and in panes taller
  than one tile (the web view is one tile tall).
- Page zoom was wrong in the viewer's arithmetic at any zoom but 100 % (it converted with the device pixel ratio
  alone); fixed as described in "Zoom".
- The status row never moves the page: the scroll limit counts the bar and a toast, not the status row.
- `prefetch` waits while the button is held and starts again after any release.

## Layered layout (2026-11-22)

Design: `2026-11-21-peek-layered-core-design.md`; plan: `docs/superpowers/plans/2026-11-21-peek-layered-core.md`.
The viewer had grown into one macOS file (`src/mac/viewer.rs`, about 1,500 lines) whose logic was almost all
platform-neutral and none of it reachable from a test. The crate is now in layers ("Binary and plugin layout"), the
viewer a core that takes events and returns effects and a neutral driver that runs it ("Flow"), and the platform
adapters behind traits.

- What a user sees stayed as it was, but for the design's behaviour decisions, each described where it applies above:
  1 (two row rules, "Showing it in the pane"), 2 (one skip list, "Find"), 3 (the zoom changes with the web view's,
  "Zoom"), 4 (`$PEEK_OPEN` in the viewer too, "Input"), 5 (one lock that queues, "Input"), 6 (an explicit "has a
  selection", "Input"), 7-9 (the choice list, "Path resolution"), 10 (row-1 switches forget the hovered item, "Top
  bar") and 11 (a held page-script answer is nudged, 5 s of silence fails the step, "Input"). Decisions 2-9 and 11
  came as `fix:` commits with tests; 1 changed nothing, and 10 landed with the `Row1` refactor. What was ruled outside
  that list while it was built (signals quit as `q` does, among others) is listed in that design's "Behaviour
  decisions".
- The core has no platform call, global or clock, so the viewer's rules have unit tests ("Tests"). Each change to the
  viewer's wiring was also run in a pty against the commit before; Checkpoint A, a scripted run in a herdr tab, is in
  `evals/results.md`.
- Everything but `mac/` builds and tests on Linux (`scripts/test-linux.sh`). On Linux `peek viewer` and `peek watch`
  still said they needed macOS then; since 2026-11-29 they run there ("peek on Linux, WSL and SSH" below), put
  together by the composition module, not `main.rs`.

## peek on Linux, WSL and SSH (2026-11-29)

peek runs on Linux (x86_64 and aarch64), in WSL2 and over SSH. The design is
`docs/superpowers/specs/2026-11-28-peek-linux-support-design.md`, kept current with what was built; the plan is
`docs/superpowers/plans/2026-11-29-peek-linux-support.md`.

**The structure:**

- **`compose/` puts the platform together.** It is a table of `(Os, Access)` to the implementation each trait gets,
  or none. `main.rs` only handles arguments.
- **The new adapters:** `cdp/` (headless Chrome as the web view, on the portable main loop), `linux/` (desktop
  settings, the X11 and Wayland clipboard) and `wsl/` (the Windows clipboard, settings and browser through one
  `powershell.exe`), with OSC 52 copies in `unix/`.
- **The clipboard traits** are split: `ClipboardWatcher` for select to open, with a fallible `change_id` whose `Err`
  stops the watcher, and `CopyHandler<str>` and `CopyHandler<Png>`, each an `Option` in the `Platform`.

**What a user of the macOS viewer sees change:**

- **Copies a session cannot make** toast `✕ Copying is not available here`. A screenshot is then saved, not copied.
- **Over SSH:** text copies go as OSC 52, addresses are shown in a herdr notification, and select to open is not
  offered.
- **`bin/peek`** runs the release binary when the checkout has no build.

Locally on macOS the viewer behaves as before.

