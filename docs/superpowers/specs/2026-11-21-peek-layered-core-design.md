# peek: layered modules and an effect-driven viewer core

Date: 2026-11-21. Status: approved by the user on 2026-11-21.

Evidence: a read-only inventory of the code at 17c314a (the text-selection merge). It lists state, behaviour,
duplication, platform coupling and the import graph with `file:line` references. This design cites its findings
as D1–D37 (duplication) and §-numbers. The inventory itself is a scratch file, not part of the repository; every
claim below that matters is restated here.

## Why

peek grew one feature at a time, and `src/mac/viewer.rs` (1,477 lines) became the whole viewer.

- **Untestable logic.** About 95% of viewer.rs is platform-neutral logic, yet none of it is reachable from
  `cargo test`, for three reasons:
  - all state lives in a thread-local reached through `with` (120 calls);
  - every continuation is a closure handed to WebKit, a timer or the main queue;
  - output goes straight to stdout.
- **Duplication and drift.** Copies of the same logic have started to disagree:
  - replies are decoded six ways (D4);
  - CSS↔row positions sometimes truncate and sometimes round (D7);
  - find and selection skip different nodes (D6);
  - the viewer bypasses the cache folder's 0700 rule (D23).
- **Tangled layers.** Small modules pull in big ones for a single type:
  - `gesture → term`;
  - `select → page`, which drags in syntect;
  - `page → fetch`;
  - `term → script`.
- **No port.** A Linux port needs a web engine adapter, but today there is no seam to plug one into.

The user asked to organise the code by state and behaviour, layer it by level of abstraction into a base and
extensions with a clear dependency direction, and remove the duplicated and near-duplicated code. They chose the
full version: a viewer core that is a pure state machine (`handle(Event) -> Vec<Effect>`), with platforms behind
adapters. A Linux backend comes after this project, as its own project. This design only has to make that backend
a matter of writing adapters.

## Starting point

The user ordered the work this way:

1. merge text-selection;
2. confirm and fix the viewer's suspected bugs (branch `viewer-bugs`);
3. push main;
4. this refactor;
5. push main;
6. Linux.

So this project starts from main after `viewer-bugs` has landed and been pushed. By then the 24 text-selection
commits and the bug fixes are already released. The refactor carries those fixes over, so their behaviour is
part of "today's behaviour" below.

## Goals

1. **Layers with one dependency direction**, enforced by a test (below).
2. **The viewer's logic as a platform-neutral core** that takes events and returns effects, with unit tests that
   run on Linux CI.
3. **One implementation of each repeated thing**:
   - eval replies (D4);
   - coordinates (D7);
   - inline JavaScript (D5, D6);
   - the snapshot band and poll loops (D1–D3);
   - row-1 rendering and dispatch (D8, D11, D12);
   - relayout (D14);
   - the action names (D32);
   - the smaller pairs listed under "Duplication to remove".
4. **One state model per concept**:
   - one renderer lock instead of `busy`, `job_running` and `shooting`;
   - one `Row1` enum instead of `find` and `menu`;
   - one "last row" owner instead of three helpers;
   - one place for the reading position;
   - a toast id that never repeats.
5. **macOS code reduced to adapters**: web view, main loop, system values, pasteboard, keychain. POSIX code
   (tty, shared memory, locks, private folders) sits in its own module. `notify` becomes an all-platform
   dependency, so the file watcher and its tests build on Linux.

## Non-goals

- No new features, no Linux or Windows backend, no change to `herdr-plugin.toml` platforms.
- No change to the herdr protocol use, the state file format or the CLI.
- No performance work beyond what unifying code gives for free. For example, one width loop replaces the three
  O(n²) ones (D10).

## Anti-goals (a failure even if it compiles)

- **A behaviour change the user notices**, in anything on the hand-test checklist:
  - scrolling, zoom, resize;
  - selection, copy, hover status, links and Back;
  - find;
  - the screenshot, the browser view;
  - reload with theme;
  - file-change reload, late images;
  - the choice list;
  - select to open;
  - GitHub links.
- **Two ways of doing a thing left side by side**, "the old path for now". Each step finishes its move.
- **A core that still calls a platform API, a global or a clock.** Time, system values and replies come in as
  events.

## Approaches considered

| | Approach | Trade-off | Verdict |
|---|---|---|---|
| A | Layers plus an effect-driven core (`handle(Event) -> Vec<Effect>`), adapters behind traits | Largest change (about 8–10 tasks). The viewer becomes testable and a port is adapters only | **Chosen by the user** |
| B | Split `Viewer` into structs and add adapter traits, keep callbacks and the global | Smaller; a port is possible; the logic stays mostly untestable | Rejected |
| C | Remove duplication and fix import edges only | Smallest; leaves viewer.rs bound to the macOS runtime, so no port | Rejected |

Within A, two calls are mine (the user can overrule them):

- **One crate, layered by directory, with a test that enforces the direction.** I did not choose a Cargo
  workspace with a crate per layer. A workspace would enforce the direction at compile time, but it would change:
  - the plugin layout (the repository root is the plugin);
  - `bin/peek`;
  - the release scripts (`scripts/set-version.sh` writes one `Cargo.toml`);
  - CI.

  None of that is worth the stricter check. The layering test, like `tests/language.rs`, fails on an upward
  import.
- **The core owns no traits; the driver does.** The core emits effects and never calls an adapter. A neutral
  driver, generic over the platform traits, runs the effects and turns results into events. A backend therefore
  implements traits, never core logic.

## The layers

Lower layers never import higher ones. Adapters import only the base (they implement its traits and use its
data types). Only the entry points wire adapters to the driver.

```
4  entry      main.rs · cli/ (link, action, select, auth) · watcher loop · viewer driver (neutral, generic)
3  core       viewer state machine: Viewer, Event, Effect, handle()  +  core/ext/ feature modules
2  services   page · theme · script · overlay · fetch (cache, github) · resolve · select · state · herdr
1  base       model · text · geom · ansi · input · filekind · fsutil · proc · platform (trait definitions)
   adapters   mac/ (WebKit view, main loop, system values, pasteboard, keychain) · unix/ (tty, shm, lock, private dirs)
              · portable/ (notify file watch, opener)
```

**Base** is plain data, pure functions and trait definitions. It depends on std, serde, regex and libc.

- Code that is POSIX-only (private 0700 folders, `getuid`) sits in `#[cfg(unix)]` items, so a later Windows port
  adds a `#[cfg(windows)]` twin next to it.
- `unix/` holds only what the driver and entry points use: the tty, shared memory, `flock`, the herdr socket
  check.

| Module | Holds (from today) |
|---|---|
| `model` | `Item`, `Mode`, `ViewState` (from state.rs); `Target` with `classify`, `split_line`, `url`, `name`, `auth_hint` (from target.rs, resolve.rs, fetch); `Fetched` (serde derive, D34); `Action` enum with `FromStr`/`as_str`, replacing `ACTIONS` and every action string (D32); `FindQuery`, `SelOp`, `Rect`, `Rgb` |
| `text` | `display_width`, one `take_width` for `cut`/`fit_tail`/`shorten_path` (D10), `fit`, `percent_decode`, the `status_text` sanitiser, one `esc` (D24), civil time (D33), `is_web_address` (D22) |
| `geom` | `Geometry`, `Viewport` (below), `tile_rows`, `layout`, `image_id`, `Placement`, `page_point`, `cell_center` |
| `ansi` | Kitty commands, the escape snippets (`pill`, `clear_row`, `inverse`, `caret`, mouse on/off, D9), the colour query string |
| `input` | `Key`, `Mouse`, `MouseKind`, `Input`, `parse`, `give_up`, `Gestures` |
| `filekind` | `FileKind`, `kind_of`, `is_binary` (so `select` no longer imports `page`) |
| `fsutil`, `proc` | one `write_atomic` (D25), one private-folder helper (D26), one child-with-timeout (D27) |
| `platform` | the adapter traits (below) and their neutral data (`Payload`, `Sink`, `SystemValues`) |

**Services** are neutral modules with heavier dependencies and no viewer state: `page`, `theme`, `script`,
`overlay`, `fetch`, `resolve`, `select`, `state` (files and preferences only), `herdr`.

- `script` becomes the only home of JavaScript. It gets the five inline bodies (D5) and shared helpers for the
  repeated snippets (D6). Each script has a typed reply (`FindReply`, `Option<String>` for hit, `SelReply`,
  `ReadyReply`, …) decoded by one `decode<T>` (D4).
- The source-view DOM contract (`table.source`, `tr#L<n>`, `tr.note`, `td.n`, `td.c`) becomes named constants
  shared by `page` and `script`.
- One skip list serves both find and selection (D6, see "Behaviour decisions").

**Core** is the viewer: `Viewer`, `Event`, `Effect` and `handle`.

- **Not allowed:** platform APIs, globals, the clock, WebKit, the terminal, threads, and timers.
- **Allowed:** calling services directly, and `std::fs` for synchronous file work:
  - `page::build` reading the document;
  - writing `pages/<n>.html` and deleting the previous one;
  - `is_file` / `is_dir` when following a link;
  - the browser copy;
  - `viewer.log`;
  - the zoom preference.

  Turning these into effects would add async steps that do not exist today. Core tests use temp folders, as the
  existing tests do.
- **Effects are for** what is async or platform-specific.

Its state is split along the inventory's concerns:

| Sub-state | Fields (today) | Note |
|---|---|---|
| `Viewport` | `g`, `dpr`, `zoom`, `tile_rows`, `css_w`, `doc_h`, `view_top` | holds every conversion; zoom has one owner (the core); the WebKit zoom and the preference file follow it via effects |
| `Document` | `item`, `mode`, `title`, `marker`, `loaded`, `page_file`, `keep_top`, `loaded_at`, `base` | `marker` and `generation` stay distinct (load vs tile layout) but are both bumped by one `epoch` method |
| `Tiles` | `generation`, `ready`, `placed`, `dirty`, `shm_seq` | the draw/prefetch planner (D15, D16) |
| `Lock` | replaces `busy`, `job_running`, `shooting` | `enum Lock { Free, Capture(tile), Pointer(job), Shot, Relayout }`: whatever scrolls the web view for a result holds it; nothing else that depends on scroll runs while it is held |
| `Pointer` | `gestures`, `jobs` | |
| `Selection` | `sel_rects`, `strips`, plus an explicit `has_selection` | stops "non-empty rects" doubling as "has a selection" (§2.2 E) |
| `LastRow` | `toast` with a monotonic id, `status` | the only answer to "who owns the last row" (replaces `view_rows`/`scroll_rows`/`status_shown` and draw's inline copy) |
| `Row1` | `enum Row1 { Bar, More, Find { find, back_to: Bar or More } }`, `hover`, `ranges`, `caret` | resetting `hover` is part of switching rows (D12). `back_to` keeps today's behaviour: find opened from the More row returns to it |
| `ThemeState` | `theme`, `system_dark`, `Asker` owning its waiters (`after_ask`) | |
| `History` | `Vec<Place { item, mode, top }>` | `Place` is the reading position; it replaces the triple built in three places (D18) |
| `Choices` | the choice list | when it stands, the page is inert by construction; keys and commands keep the behaviour main has after the `viewer-bugs` fix |

**Extensions** are modules under `core/ext/`. Each owns its slice of state and adds handlers that the core's
`handle` routes to. Each talks to the outside only through effects.

| Extension | Owns / uses |
|---|---|
| `selection` | `Selection`, `script::selection`, `CopyText` effect, toast |
| `hover` | `LastRow.status`, `script::hit`, `text::status_text` |
| `find` | `Row1::Find`, `script::find` |
| `relayout` | one `relayout(anchor, fallback)` for resize and zoom (D14), the zoom preference effect |
| `screenshot` | the source-line probe, `Snapshot` to a PNG sink, `CopyPng` effect |
| `links` | `follow`, anchors, `History`, `Open` effect, the browser page |
| `theme_ask` | the colour query, OSC and attribute events, font reading via an effect |
| `choices` | the choice list |

These are plain modules with functions, not a plugin trait: there is one viewer and no dynamic loading (YAGNI).

**Adapters** implement the base's `platform` traits:

| Trait | Methods (from today's call sites) | macOS | Elsewhere later |
|---|---|---|---|
| `WebView` | `load(file_url)`, `eval(js) -> Option<String>`, `set_frame(w_pt, h_pt)`, `set_zoom(pct)`, `snapshot(rect_pt, out_px, sink) -> Option<Payload>` | WKWebView (render.rs minus the neutral loops and arithmetic) | WebKitGTK or CDP |
| `MainLoop` | `post(f)`, `after(ms, f)`, `run()` | dispatch2 + NSApplication | GLib / own loop |
| `System` | `dpr()`, `dark()`, `double_click_ms()` | AppKit | config or defaults |
| `Clipboard` | read side (exists) + `copy_text`, `copy_png` | NSPasteboard | per platform |
| `TokenStore` | `get`, `set` (exists); gone since 2026-11-28, when PR links went to the browser | Keychain | Secret Service |
| `FileWatch` | `watch(path, on_change) -> guard` | `notify` (portable/) | same |
| `Opener` | `open(url_or_path)` honouring `$PEEK_OPEN` (D21) | `open` | `xdg-open` |
| `Tty` | raw-mode guard, no-echo guard (D28), size, resize events, read with timeout | unix/ | unix/ on Linux |
| `ImageTransport` | stash pixels under a name and give the Kitty command; discard | POSIX shm (unix/), with `transmit_direct` as the portable fallback | same |

The later Linux project includes WSL2 as a target: herdr and peek run in WSL, shown in WezTerm on Windows. So the
traits must not assume anything only a native desktop has:

- a clipboard change counter (a WSL adapter compares contents or watches the Windows clipboard);
- a running keyring (a WSL adapter needs a fallback; since 2026-11-28 the token store is gone, so this need is too);
- that `open` reaches the user's browser (in WSL, `wslview` or `explorer.exe` through `$PEEK_OPEN` or an adapter).

The web view's snapshot must not assume a rectangle API. WebKitGTK can only snapshot the visible area or the
whole document. So `snapshot` takes a rectangle inside the view's frame, and an adapter without rectangle support
crops the visible snapshot. The scroll probe, offset, slack and band height (render.rs:34-40, 93-132, 153-165)
move into the core, where they are tested once.

## The core's protocol

```
Event:  Start(SystemValues) · Input(Input) · Resize(Geometry) · StateChanged(ViewState) · FileChanged
        · Fetched(Result<Fetched>, request) · Loaded(request) · Evaluated(Reply, Option<String>)
        · Snapshotted(Reply, Option<Payload>) · Timer(Timer) · FontsRead(..)
        each carries now_ms
Effect: Write(String) · Load(url) · Eval(js, Reply) · SetFrame · SetZoom · Snapshot(rect, out, sink, Reply)
        · Transmit(id, Payload) · Discard(Payload) · After(ms, Timer) · CopyText · CopyPng · Open
        · Notify · Fetch(url, fresh) · Watch(path) / Unwatch · ReadFonts · Quit
```

- `Reply` and `Timer` are plain enums carrying the epoch they belong to (`marker`, `generation` or toast id). A
  stale reply is dropped in one place, by comparing epochs. Today three different keys are checked inside
  closures (D37).
- Staleness decisions stay in the core. A tile snapshot comes back as a `Payload`, and the core answers with
  `Transmit` or `Discard`. It never assumes the driver already sent it.
- The driver is neutral code, generic over the traits. It:
  - runs effects;
  - starts the input, state-file and fetch threads;
  - posts their results back as events through `MainLoop::post`.

  Writing a Linux viewer means implementing traits and calling the same driver.

The variant lists above are a sketch. The builder settles the exact variants, as long as the core stays pure and
every async seam in today's code (inventory §3.2) has an event.

## Behaviour decisions (where unifying forces a choice)

The rule: **keep main's behaviour.** The new model may change behaviour only where the change fixes a defect.
Each such change:

- is listed here;
- has a test;
- lands in a `fix:` commit.

Anything else that falls out of the new model and is not listed is a regression.

1. **Row positions get two named rules instead of an accident.**
   - "Bring into view" uses floor: the load top hint, find, anchors.
   - "Restore a position" uses round: relayout after resize or zoom.

   This keeps today's behaviour at every call site, but now each site has a name for its rule (D7).
2. **One skip list for text walks**: `script, style, noscript, template, td.n, tr.note`.
   - Find stops matching the source view's "Highlighting stops at line …" note. Selection already skips it.
   - This is the only intended visible change, and a fix.
3. **Zoom has one owner.** The core's `Viewport.zoom` changes only together with the `SetZoom` effect, in the same
   handler. That closes the window where `css_scale` disagreed with the page (§8.7).
4. **Opening URLs and files honours `$PEEK_OPEN` everywhere**, not only in `peek link` (D21).
5. **The lock queues; it never drops.** Whatever scrolls the web view for a result holds the lock for its whole
   span:
   - a capture, from its probe to its snapshot;
   - a pointer script, for its eval;
   - a screenshot, from its line probe to its snapshot;
   - a relayout, from its scroll-and-anchor to its restore.

   Anything else that needs the lock waits:
   - Resize and zoom requests that arrive while it is held merge into one pending relayout, and the latest zoom
     wins. Repeated `+` presses no longer start overlapping relayouts.
   - A screenshot waits its turn.
   - Pointer jobs keep their coalescing.

   If `viewer-bugs` already fixed part of this, keep its behaviour and extend it to the one lock.
6. **"Has a selection" is explicit.** Esc or a click while the selection's rectangles are being fetched again
   (after a relayout) clears it. Today it is silently ignored, because the emptied rectangle list reads as "no
   selection".
7. **A new state clears the selection too.** `on_state` already clears `jobs` and `status` when the choice list
   covers the page, but not the selection; `load_page` clears all three (D17).
8. **The choice list ends what was under way for the old page.** Showing the list moves the load epoch on, so
   nothing that finishes late can replace the list:
   - a fetch, a page load or a start-up retry;
   - a relayout that would wipe the list's text.

   The `viewer-bugs` report found these left over. Two rules come with it (ruled during Task 7's review):
   - **Among opens, the one asked for last wins**, whichever finishes first. This covers two opens each waiting for
     the cell size or the terminal's colours, two links each fetching, and a reload waiting for the colours. It
     includes a second reload over an open parked during the first reload's wait: `r`, `v`, `r` reloads the shown
     page in its old view, because the second `r` was asked for last. A reload with nothing shown yet asks for no
     open, so the start-up open still waiting stays current.
   - **A relayout overlapped by a page load is dropped**, because the load lays the page out again. The size and zoom
     the relayout applied stay, so the new page is laid out with them.
9. **Every way a page opens clears the choice list.** Today `r` on a link page reached under the list goes through
   `fetch_link` without `open_now`, so the list's state stays behind: pointer scripts stay blocked and the digits
   still follow the old list.
10. **Every row-1 switch resets the hovered item**, including the find row closing because a page opened. Today
    `open_now` drops the find row but keeps `hover`, an index into the find row's items, so a bar item the pointer
    is not on shows as hovered until the pointer moves. Found in Task 5; the change landed with the `Row1` type
    (D12).
11. **A held page-script reply is nudged; only 5 s of silence fails the step** (ruled during Task 8's review, made
    concrete in Task 9's). WebKit sometimes holds a script's answer, a drag's selection script for instance, and
    delivers it only when the next script is sent (traced in Task 9; main has it too). On main the captures kept
    sending scripts, so it seldom showed; under decision 5's one lock nothing else is sent, and the whole viewer
    froze until another page opened. While a script that holds the lock is unanswered:
    - after 100 ms, and every 100 ms after that, a no-op script goes to the web view, which brings the held answer
      out: `'0'`, a string, as every page script's answer must be (`Reply::Nudge`, its answer ignored;
      `After(100, Timer::Nudge { hold })`, stopped once the hold has let go of the lock);
    - only after 5000 ms of silence (`After(5000, Timer::Watchdog(reply))`) does the step fail: the lock goes and
      what waited starts. An answer that comes later is dropped, by the lock hold its reply carries (`Gate::hold`,
      new with every take of the lock and with every step its holder waits on). A failed selection step leaves
      "has a selection" set, since the page may still hold one, so Esc or a click still clears it.

    The load poll keeps its own 30 s. The width poll between a relayout's anchor and its restore is a step per script:
    its own 5 s are checked only at an answer, so a held one froze the relayout; now each of its scripts is nudged while
    unanswered, and 5 s without an answer ends the poll as its timeout does, with the last height an answer gave (the
    page's height as it was if none did). A poll still answering ends by its own 5 s, as on main. Pointer scripts have
    this since Task 9. Since Task 11 the other holders do too: a capture's scroll probe, a screenshot's line probe and
    scroll probe, and a relayout's anchor, width poll and restore are nudged and fail at 5 s; a snapshot (a tile's or a
    screenshot's) is not nudged, as none was seen held, and fails at 5 s. Each step a holder waits on has a hold of its
    own (`Gate::step`), so the step before's late answer, nudges and watchdog change nothing, and a snapshot's pixels
    that come after it failed are freed. A failed capture step gives the capture up (logged; the draw asks for its tile
    again); a failed screenshot step ends the screenshot with a toast saying why (a PNG written after that stays on
    disk, uncopied); a failed relayout step goes on as if it had answered nothing (no anchor: the fallback's place), so
    the new size and zoom still apply.

Ruled while it was built, outside decisions 1-11 (each a `fix:` commit with a test, unless said otherwise):

- **Signals quit as `q` does** (Task 8, ruling A). SIGINT, SIGTERM and SIGHUP set a flag the input thread turns into
  the quit, which restores the terminal; if the viewer is stuck, a fallback restores it and exits 500 ms later with
  128 + the signal. Before, a signal ended the viewer with the terminal raw and mouse reporting on.
- **A panic on the main thread restores the terminal** (Task 8): the panic hook writes the leave sequence and drops
  the raw-mode guard. A panic on another thread leaves the terminal alone, as before.
- **A ready poll or a late-image watch for a page that went stops**, by its load marker (Task 11, under decision 8).
  Before, a poll for a replaced page went on, and its "did not finish loading" could be written over the newer page.
- **A burst of input over 4 KiB is read whole** (`604d7d5`). The terminal was read through the buffered stdin, which
  handed back 4096 bytes and kept the rest (a mouse release, say) unseen by the next poll until more input came.
- **A script answer that is not a string reads as no answer** (`a7b4162`), as a failed eval does. Before, a number or
  an object ended the viewer; nothing sent one until the first nudge.
- **A zoom under the choice list does nothing, as on main** (the final review, Important 1). For a while the branch let
  `+`, `-` and `0` under the list save the preference and apply the zoom; `f1c289f` restores main. A relayout already
  waiting when the list shows still applies its size and zoom, for the next page (decision 8's second rule).

## Duplication to remove (beyond the goals list)

- herdr: `pane_ids` as `panes().map(..)`, and one status check (D30).
- Zoom limits taken from `state` (D31).
- `fetch::name` and `auth_hint` move onto `Target` (D36).
- The `absolute` switch in page.rs lives in one place (D36).
- Tests: a `tests/common/mod.rs` holding:
  - the temp repository;
  - "write a file";
  - `Context`;
  - `hex → Rgb`;
  - the clean `peek` command;
  - `PEEK` (D35).

  State tests move out of tests/link.rs.

## Enforcing the layers

A new `tests/layers.rs` reads every `src/**/*.rs`, maps each file to its layer by directory, and fails on any
`use crate::…` or `super::…` path that points to a higher layer, or from an adapter to anything above the base.
It is the same shape as `tests/language.rs` and runs on Linux and macOS CI.

## Order (each step keeps `cargo test` green and the app working)

1. **Move types into the base** with no behaviour change. This fixes the §6.2 edges.
2. **Add `Viewport` and typed eval replies; move every inline script into `script`.** Apply behaviour decisions 1
   and 2 here, with tests.
3. **Unify the snapshot band and the poll loops.** The neutral arithmetic leaves render.rs (D1–D3).
4. **Add `Row1`, one row renderer, and `Action`** (D8, D11, D12, D32).
5. **Split `Viewer` into the sub-states**, one lock, one `LastRow`, `Place`, and one `relayout`.
   - It is still driven by today's callbacks.
   - Hand-test checkpoint: the controller drives it.
6. **Introduce the `platform` traits and adapters.** Move POSIX code to `unix/` and `notify` to `portable/`; the
   macOS code shrinks to adapters.
7. **Turn the viewer into `handle(Event) -> Vec<Effect>` with the neutral driver.** Add core tests for each
   extension.
   - Final hand test: the user re-runs the full checklist from `evals/results.md`, extended with the rows never
     checked before (the browser view, a GitHub link with a token, the choice list).
8. **Docs.**
   - The current design doc's module table and flow get the new layout.
   - README files where they describe structure.
   - The superseded statements, such as "kitty: macOS shared memory", are fixed.

If the work has to stop early, it stops at a step boundary. Steps 1–5 are worth keeping on their own.

## Tests

- All 190 existing tests stay green at every step.
- New unit tests come with each moved piece:
  - the `Viewport` conversions;
  - typed reply decoding;
  - the band arithmetic;
  - the row renderer;
  - `Action` parsing;
  - the lock rules;
  - the `LastRow` ownership;
  - the toast ids.
- Core tests (step 7) feed events and assert effects, without WebKit. Covered:
  - load → draw → capture → transmit, and a stale tile discarded;
  - wheel scrolling bounded by the last row's owner;
  - a pointer job held while a capture holds the lock;
  - drag → `Sel` evals → strips → copy on release;
  - hover → status row;
  - a link click → `Open` or history push, and Back;
  - find and Esc;
  - zoom and resize keeping the anchor;
  - the choice list blocking page draws;
  - a toast timer not ending a newer toast;
  - reload with a theme query.
- `tests/layers.rs`.
- **Linux at every step** (the user's choice). Local Docker (colima) runs `cargo test` in a Rust Linux container
  after each step, because CI tests Linux only on branch and pull-request pushes, and this project pushes only to
  main. The same environment serves the later Linux project.
- **Hand tests** (the user's choice), recorded in `evals/results.md` with rows checked and not checked, as before:
  - **Step 5:** the controller drives what it can in a separate herdr session through the herdr API (keys, and
    SGR mouse reports sent as input) and records the rest as not checked.
  - **Step 7:** the user runs the full checklist in their own herdr, like the text-selection hand test.

## Constraints

- English everywhere (`tests/language.rs`); `cargo test` on Linux and macOS CI.
- No new crates, except moving `notify` to all platforms.
- Conventional Commits. Almost every commit is `refactor:` or `test:`, which releases nothing.
  - Behaviour decisions 2, 3 and 5–9 are `fix:` commits (10 landed inside Task 5's `Row1` refactor), so pushing this project makes a patch release.
  - The text-selection `feat:` commits were already released by the earlier push.
- The work happens in a worktree under `.worktrees/`. It is pushed to main once, at the end, as the user ordered.

## Left to the builder

- File names within each layer's directory, and whether `services` stays at `src/` top level or moves into
  `src/services/`. The layering test needs only an unambiguous file → layer map.
- The exact `Event`, `Effect`, `Reply` and `Timer` variants.
- How the driver threads results back (`MainLoop::post` with a channel or a closure).
- Whether `Gestures` stays in `input` or moves to `core`. It is pure either way.
