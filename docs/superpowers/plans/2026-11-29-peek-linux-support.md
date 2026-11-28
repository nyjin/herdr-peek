# peek on Linux: implementation plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or
> superpowers:executing-plans to implement this plan task by task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** peek runs on desktop Linux, in WSL2 and over SSH, from one build per architecture, with headless Chrome
behind the existing platform traits; macOS is unchanged, and releases carry the Linux binaries that `bin/peek`
fetches.

**Architecture:**

- Three axes map onto `base::platform`'s traits in one composition module:
  - the engine: `WebView`, `MainLoop`;
  - the OS facilities: `System`, `ClipboardWatcher`, `CopyHandler<T>`, `Opener`;
  - the access: `Access`.
- Features (`core/`, `services/`, `driver/`, `cli/`) never branch on the OS or the access.
- New adapters:
  - `cdp/`: headless Chrome over CDP on a pipe;
  - `linux/`: X11 and Wayland, desktop settings;
  - `wsl/`: the Windows clipboard and settings through one PowerShell process.
- A portable main loop.

**Tech stack:**

- Rust 2021, one crate.
- New crates:
  - `ureq` (rustls) and `zip`: the Chrome download;
  - `indicatif`: its progress bar;
  - `png`: decoding CDP snapshots;
  - one X11 and Wayland clipboard crate, the implementer's choice (for example `arboard` with Wayland support).

**Spec:** `docs/superpowers/specs/2026-11-28-peek-linux-support-design.md`. It is the authority. Read its "Types",
"The mapping" and "Done when" before any task.

**Branch:** `linux-support` in `.worktrees/linux-support`, from `main` at `9684da1`.

## Global Constraints

- Everything in the repository is English (`tests/language.rs`). Korean only in `*.ko.md` files and in tests where it
  does a job, with an English comment.
- **Checks before each commit:**
  - `cargo build` without warnings;
  - `cargo test` on macOS.
- **Linux:**
  - A task whose code runs only on Linux also runs its own tests there, filtered:
    `scripts/test-linux.sh <cargo test args>` (Task 4 adds the arguments and a Chrome).
  - The full Linux suite runs once, by the controller, before the merge.
- **Tests:**
  - Tests sit at the boundaries, on sources sized to their case: a few dozen lines for behaviour, never thousands.
  - No timing test that depends on the machine's speed.
- **Commits:**
  - Conventional Commits. User-visible Linux support is `feat:`; restructuring that changes no behaviour is
    `refactor:`; docs are `docs:`; CI is `ci:`.
  - Each message ends with `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>`.
- **Layers** (`tests/layers.rs`):
  - adapters import only `base`;
  - `core/`, `services/` and `driver/` import no adapter;
  - adapters are chosen in the composition module alone.
- **Implementations:**
  - No implementation fakes success: what an environment cannot do is a trait it does not implement (`None` in the
    platform).
  - An adapter gets anything from outside `base` by injection: a path, a function.
- **Unchanged:**
  - macOS behaviour, except the toast for a copy that is not available.
  - `services::script` replies, except `find`'s inner walk (Task 6).
- **Chrome:**
  - Never pin a Chrome version in code.
  - Never touch the user's browser profile.
  - Never install system packages.

## Review Focus

1. **Two viewers starting together on a machine without Chrome:** one downloads, the other waits on the cache lock
   and then uses the same copy. No second download, no half-unpacked folder used. (Task 7:
   `two_ensures_download_once`)
2. **Chrome dying mid-session** (killed, crashed): every pending `eval` and `snapshot` answers `None` or `Err` at
   once, and the viewer does not hang. (Task 5: `closed_pipe_answers_every_pending_call`)
3. **Offline at the update check:** the viewer starts on the cached Chrome with no error shown, and the check is only
   logged. (Task 7: `offline_check_keeps_the_cached_chrome`)
4. **A document whose path has spaces and Korean** loads in Chrome by its `file://` URL, images included. (Task 6:
   `cdp_loads_a_page_under_a_korean_folder`)
5. **The WSL PowerShell host exiting** (killed, Windows sleep): the next call starts it again once. If that fails, the
   watcher logs and stops instead of spinning. (Task 10: `host_restarts_once_after_exit`)

---

### Task 1: `Access`, the composition module, and the layer rules

**Files:**

- Create:
  - `src/base/access.rs`;
  - `src/compose.rs` (an entry module, declared in `src/lib.rs`).
- Modify:
  - `src/base/mod.rs`, `src/lib.rs`;
  - `src/main.rs`: its `#[cfg]` viewer and watch bodies move into `compose`;
  - `tests/layers.rs`.
- Test: `tests/access.rs`, `tests/compose.rs`, `tests/layers.rs`.

**Interfaces:**

- **Produces** in `base::access`:
  - `pub enum Os { Mac, Linux }`;
  - `pub enum Access { Local, Console, Wsl, Ssh }`;
  - `pub struct EnvFacts { pub wsl_distro: bool, pub wsl_interop: bool, pub run_wsl: bool, pub binfmt_wsl: bool,
    pub kernel_release: String, pub ssh: bool, pub display: bool, pub forced: Option<String> }`;
  - `pub fn detect(os: Os, f: &EnvFacts) -> Access`.
- **Produces** in `compose`:
  - `pub fn env_facts() -> EnvFacts`: reads the variables and the marker files;
  - `pub fn current() -> (Os, Access)`;
  - `pub fn choose(os: Os, access: Access, peek_open: Option<&str>) -> Choice`: pure; the table;
  - `pub struct Choice { pub engine: Engine, pub system: SystemKind, pub watcher: Option<ClipKind>,
    pub copy_text: Option<ClipKind>, pub copy_image: Option<ClipKind>, pub opener: OpenerKind }`;
  - the enums `Engine { WebKit, Cdp }`, `SystemKind { Mac, Desktop, Windows, Plain }`,
    `ClipKind { Pasteboard, Desktop, Windows, Osc52 }`, and
    `OpenerKind { Command(Vec<String>), Wsl, Notify }`.
- **Produces** in `compose`, filled in by later tasks:
  - `pub fn viewer(path: Option<&Path>) -> io::Result<()>`;
  - `pub fn watch() -> io::Result<()>`;
  - `pub fn watcher_available() -> bool`.
- **Behaviour:** `main.rs` keeps argument handling only. On Linux, `viewer` and `watch` still answer "needs macOS"
  until Task 11.

Steps:

- [ ] **Step 1: Write the failing tests.**
  - **`tests/access.rs`:** `wsl_markers_mean_wsl`, `ssh_wins_over_wsl`,
    `linux_without_a_display_is_console`, `peek_access_overrides_detection`, `mac_is_always_local`.
    - Each builds `EnvFacts` by hand and asserts `detect`.
    - Mac is `Local` whatever the facts: a remote Mac is a non-goal.
  - **`tests/compose.rs`:** `the_table`, one assertion per `(Os, Access)` pair, against the spec's mapping:
    - `Mac`/`Local` → `Engine::WebKit`, `SystemKind::Mac`, every clipboard field `Some(ClipKind::Pasteboard)`,
      `OpenerKind::Command(["open"])`;
    - `Linux`/`Local` → `Cdp`, `Desktop`, every clipboard field `Some(Desktop)`, `Command(["xdg-open"])`;
    - `Linux`/`Wsl` → `Cdp`, `Windows`, every clipboard field `Some(Windows)`, `OpenerKind::Wsl`;
    - `Linux`/`Ssh` and `Linux`/`Console` → `Cdp`, `Plain`, `watcher: None`, `copy_text: Some(Osc52)`,
      `copy_image: None`, `OpenerKind::Notify`.
  - **`peek_open_wins_in_every_column`:** `Some("wslview --x")` gives `Command(["wslview", "--x"])` for every pair.
  - **`tests/layers.rs`:**
    - `compose` is a rank-4 entry module, and `cdp`, `linux` and `wsl` are adapters;
    - a new test, `features_name_no_access_or_target_os`, fails when any file under `core/`, `services/`, `driver/`
      or `cli/` contains `target_os` or `Access::`.
- [ ] **Step 2:** Run `cargo test --test access --test compose --test layers`. They fail: there is no `base::access`
  and no `compose`.
- [ ] **Step 3: Implement.**
  - `detect`:
    - `forced` (`PEEK_ACCESS`) wins;
    - on `Os::Mac` the answer is always `Local`;
    - on Linux, `ssh` is `Ssh`;
    - WSL is any WSL marker, or "microsoft" in `kernel_release` (case-insensitive);
    - otherwise `display` gives `Local`, else `Console`.
  - `choose`: the table above.
  - Move `main.rs`'s `viewer` and `watch` bodies into `compose`, and make `main.rs` call them.
  - `cli/link.rs` keeps working: Task 3 moves its opener.
- [ ] **Step 4:** Run `cargo test`. It passes, with no warnings. `tests/layers.rs` passes because no feature names
  `target_os` today. If one does, move that line into `compose` in this task.
- [ ] **Step 5: Commit** as `refactor: an access value and one composition module choose the platform`.

### Task 2: `ClipboardWatcher` and `CopyHandler<T>` in place of `Clipboard`

**Files:**

- Modify:
  - `src/base/platform.rs`: the traits, `Png`, `Platform`;
  - `src/base/model.rs`, or where `Event` lives (`src/core/mod.rs`): `CopyError`;
  - `src/mac/clipboard.rs`, `src/mac/mod.rs`;
  - `src/driver/mod.rs`: the `CopyText` and `CopyPng` effects;
  - `src/core/ext/selection.rs`, `src/core/ext/screenshot.rs`: the toasts;
  - `src/cli/watch.rs`;
  - `src/compose.rs`.
- Test: the existing core and watch tests, plus the new ones below.

**Interfaces:**

- **Produces** in `base::platform`:
  - `pub trait ClipboardWatcher { fn change_id(&self) -> u64; fn text(&self) -> Option<String>;
    fn is_peek_copy(&self) -> bool; }`;
  - `pub trait CopyHandler<T: ?Sized> { fn copy(&self, item: &T) -> Result<(), String>; }`;
  - `pub struct Png(pub PathBuf)`;
  - `pub enum CopyError { NotAvailable, Failed(String) }`.
- **The platform:** `Platform` loses `clipboard` and gains
  `copy_text: Option<Rc<dyn CopyHandler<str>>>` and `copy_image: Option<Rc<dyn CopyHandler<Png>>>`.
- **The events:** `Event::Copied { chars, result: Result<(), CopyError> }` and
  `Event::PngCopied { path, result: Result<(), CopyError> }`.
- **The watcher:** `cli::watch::run(clip: &dyn ClipboardWatcher, …)`. `Poll` keys on `change_id`, and
  `selected_text` calls `is_peek_copy`.
- **macOS:** `mac::Pasteboard` implements all three traits. `compose` hands it to the platform as two trait objects
  of one `Rc`, and to the watcher.

Steps:

- [ ] **Step 1: Write the failing tests.**
  - **`copy_not_available_toasts_not_available`** (core): `Event::Copied` with `Err(CopyError::NotAvailable)` toasts
    a message containing "not available".
  - **`copy_failed_still_toasts_copy_failed`:** `Err(Failed("x"))` toasts "Copy failed: x".
  - **`png_not_available_is_saved`:** for `PngCopied`, the toast says "saved", as today.
  - **`watch_poll_uses_change_id`** (`cli::watch`), with a fake `ClipboardWatcher`:
    - the first `change_id` does not count;
    - a change with `is_peek_copy` true yields no text;
    - a change while select to open is disabled reads no text: the fake counts `text()` calls.
- [ ] **Step 2:** The tests fail to compile: no such types.
- [ ] **Step 3: Implement.**
  - The driver posts `NotAvailable` when the platform's field is `None`, and `Failed` for an `Err`.
  - The new toast reads `✕ Copying is not available here`.
  - Keep `PEEK_COPY_TYPE` and the pasteboard's behaviour.
- [ ] **Step 4:** Run `cargo test`, including `mac_selection`. Everything passes.
- [ ] **Step 5: Commit** as `refactor: the clipboard as a watcher and a copy handler per content`.

### Task 3: openers chosen by the table, `NotifyOpener`, local time, Claude's temp folder

**Files:**

- Modify:
  - `src/portable/opener.rs`: no `cfg!`, no environment;
  - `src/cli/link.rs`: takes an opener, and `tmp_root`;
  - `src/compose.rs`;
  - `src/base/platform.rs`: `System::local_time` as a default method;
  - `src/base/proc.rs`, or a new `src/base/time.rs`: `local_time()`;
  - `src/mac/system.rs`.
- Create: `src/compose/notify_opener.rs`. If `compose` stays one file, `NotifyOpener` lives in `compose.rs`.
- Test: `tests/link.rs`, `tests/compose.rs`.

**Interfaces:**

- **Produces:**
  - `CommandOpener::new(words: Vec<String>)`, which appends the target;
  - `compose::opener() -> Arc<dyn Opener + Send + Sync>`: it builds `choose(…).opener`;
  - `NotifyOpener`, which implements `Opener` by `services::herdr::notify(&format!("Open on your machine: {target}"))`;
  - `compose::claude_tmp_root(os: Os, uid: u32) -> PathBuf`: `/private/tmp/claude-<uid>` on Mac,
    `/tmp/claude-<uid>` on Linux;
  - `base::…::local_time() -> LocalTime`.
- **Changes:** `cli::link::run_link` and `run_action` receive the opener from `main.rs` through `compose`. `Context`
  gets `tmp_root` from `claude_tmp_root`.

Steps:

- [ ] **Step 1: Write the failing tests.**
  - `opener_appends_the_target`;
  - `notify_opener_sends_the_address`: `$PEEK_HERDR` pointing to a fake that records its arguments;
  - `claude_tmp_root_by_os`.
  - **The existing `tests/link.rs` PR-address test** keeps passing with the opener injected: its fake `$PEEK_OPEN`
    now reaches the link through `compose::opener()`.
- [ ] **Step 2:** The tests fail.
- [ ] **Step 3: Implement.**
  - **The Linux temp folder:** confirm Claude Code's actual folder on Linux from its documentation, or from a run in
    the container. If it is not `/tmp/claude-<uid>`, use what it is and say so in the report.
- [ ] **Step 4:** `cargo test` passes.
- [ ] **Step 5: Commit** as `refactor: openers and paths come from the composition module`.

### Task 4: the portable main loop, and Linux test runs with a Chrome

**Files:**

- Create:
  - `src/portable/main_loop.rs`;
  - `scripts/linux-test.Dockerfile`: `rust:1-bookworm` with Debian's `chromium`, `fonts-noto-cjk`, `xvfb` and
    `xclip`.
- Modify: `scripts/test-linux.sh`.
- Test: `tests/main_loop.rs`.

**Interfaces:**

- **Produces:**
  - `portable::main_loop::ChannelLoop::new() -> ChannelLoop`, which implements `MainLoop` on the calling thread;
  - `scripts/test-linux.sh [cargo test args…]`: it builds and caches the image, and passes the arguments to
    `cargo test`.

Steps:

- [ ] **Step 1: Write the failing tests.**
  - `posts_run_in_order`;
  - `after_runs_timers_by_due_time`: 30 ms after 10 ms;
  - `poster_from_another_thread_reaches_the_loop`.
  - A test exits the loop by a job that calls `std::process::exit` in a subprocess test, or through a test-only
    `run_until(pred)`. Pick one and say which.
- [ ] **Step 2:** The tests fail.
- [ ] **Step 3: Implement.** An `mpsc` channel of boxed jobs, with a `BinaryHeap` of `(due, seq, job)` timers;
  `recv_timeout` until the next due timer.
- [ ] **Step 4:** Run `cargo test --test main_loop` on macOS, and
  `scripts/test-linux.sh --test main_loop`. Both pass. The image has `chromium --version` working.
- [ ] **Step 5: Commit** as `feat: a portable main loop, and Linux test runs with Chromium`.

### Task 5: the CDP connection and the Chrome process

**Files:**

- Create: `src/cdp/mod.rs`, `src/cdp/pipe.rs`, `src/cdp/launch.rs`.
- Test: `tests/cdp_pipe.rs` (fakes), and `tests/cdp_chrome.rs`, which needs a real Chrome and is skipped when none
  is found.

**Interfaces:**

- **Consumes:** `Poster` (`base::platform`).
- **Produces** `cdp::pipe::Connection`:
  - `fn new(to_chrome: File, from_chrome: File, poster: Poster) -> Connection`;
  - `fn call(&self, method: &str, params: serde_json::Value, done: Box<dyn FnOnce(Result<Value, String>)>)`;
  - `fn on_event(&self, method: &str, f: Box<dyn Fn(Value)>)`;
  - a reader thread. Messages are JSON, NUL-terminated, both ways.
- **Produces** `cdp::launch::launch(chrome: &Path, profile: &Path, poster: Poster) -> io::Result<Launched>`, where
  `Launched { child: Child, conn: Connection, sandboxed: bool }`:
  - flags: `--headless`, `--remote-debugging-pipe`, `--hide-scrollbars`, `--no-first-run`,
    `--user-data-dir=<profile>`;
  - fds 3 and 4 wired through `pre_exec`;
  - `PR_SET_PDEATHSIG` with SIGKILL on Linux;
  - a retry with `--no-sandbox` only when the first start exits before answering.
- **Chrome for tests:** `cdp::launch::find_for_tests() -> Option<PathBuf>`: `$PEEK_CHROME`, then the usual names
  on `PATH`, then the macOS app paths (Chrome, Brave). Task 7's locator replaces it for real use.

Steps:

- [ ] **Step 1: Write the failing tests.**
  - `frames_split_on_nul`: two messages in one read, and one message across two reads.
  - `replies_match_their_ids`: replies out of order reach the right callbacks.
  - **`closed_pipe_answers_every_pending_call`** (Review Focus 2): close the fake's end, and every pending callback
    gets `Err` once.
  - `cdp_chrome::launches_and_answers_browser_get_version`: a real Chrome; skipped without one.
- [ ] **Step 2:** The tests fail.
- [ ] **Step 3: Implement.** Callbacks run on the main loop through `poster`.
- [ ] **Step 4:** Run `cargo test --test cdp_pipe --test cdp_chrome` on macOS, which has Chrome and Brave, and on
  Linux (`scripts/test-linux.sh --test cdp_pipe --test cdp_chrome`). Both pass.
- [ ] **Step 5: Commit** as `feat: a CDP connection to headless Chrome over a pipe`.

### Task 6: `CdpWebView`, and a `find` without DOM callbacks

**Files:**

- Create: `src/cdp/webview.rs`.
- Modify: `src/services/script.rs` (`find`'s walk).
- Test: `tests/cdp_webview.rs` (real Chrome, skipped without one); `tests/script.rs`.
- Reuse: the engine trial's sample page shape, but small: a page of a few dozen lines with Korean, a link, a table
  and an image.

**Interfaces:**

- **Consumes:** `Connection`, `launch` (Task 5), `ImageTransport`, `Sink`, `Payload`, and `geom::slack`,
  `geom::image_rows`.
- **Produces:** `cdp::webview::CdpWebView::new(launched: Launched, images: Rc<dyn ImageTransport>) -> CdpWebView`,
  which implements `WebView` with the trait's documented meaning (see `mac/webview.rs`):
  - `load`: `Page.navigate`;
  - `eval`: `Runtime.evaluate` with `returnByValue`; a string reply, or `None`;
  - `set_frame` and `set_zoom`: the frame in points plus `geom::slack(zoom)`, through
    `Emulation.setDeviceMetricsOverride`, with a page zoom that re-lays the page out;
  - `snapshot`: `Page.captureScreenshot` with `clip` and the scale that gives `out_px.0` pixels across, decoded with
    `png` into `ImageTransport::stash` for `Sink::Tile` (the band's rows from `geom::image_rows`, `bg` below), or
    written as is for `Sink::Png`.
- **Page scripts off:** `Emulation.setScriptExecutionDisabled(true)`, set at start.

Steps:

- [ ] **Step 1: Write the failing tests.**
  - `cdp_eval_returns_strings`.
  - `cdp_snapshot_dpr1_and_2`: an 800×600 CSS-pt rectangle gives an 800-wide, then a 1600-wide picture, and its
    first rows are not all `bg`.
  - `cdp_tile_fills_below_the_band_with_bg`.
  - **`cdp_find_marks_matches`:** `script::find` on the small page returns `[count, 0, y]` with `count > 0`. It fails
    today with "The provided callback is no longer runnable".
  - **`cdp_loads_a_page_under_a_korean_folder`** (Review Focus 4): a temporary folder named with spaces and Korean.
  - `cdp_selection_rects_over_three_lines`.
  - In `tests/script.rs`: `find_script_passes_no_filter_function` (the text has no `acceptNode`).
- [ ] **Step 2:** The tests fail: no `CdpWebView`, and `find` uses a callback.
- [ ] **Step 3: Implement.**
  - `CdpWebView`.
  - `find`'s walk:
    - a `TreeWalker` with no filter;
    - an element matching `SKIP` is passed over with its subtree, by moving to its next sibling or an ancestor's;
    - the same text and offsets as before.
- [ ] **Step 4: Run.**
  - `cargo test`, including `mac_selection` and `mac_snapshot`: `find` is unchanged on WebKit.
  - `scripts/test-linux.sh --test cdp_webview --test script`.
  - Both pass.
- [ ] **Step 5: Commit** as `feat: a WebView on headless Chrome, and a find that needs no page callbacks`.

### Task 7: which Chrome, the cache, the download with progress, and `peek chrome`

**Files:**

- Create: `src/cdp/chrome.rs` (locate, cache, version, download, update).
- Modify:
  - `src/compose.rs`: `ensure_chrome()` with the `indicatif` progress, and the failure screen;
  - `src/main.rs`: `peek chrome`.
- Test: `tests/cdp_chrome_cache.rs`, using a local HTTP server on `127.0.0.1` in the test serving a small zip and a
  JSON.

**Interfaces:**

- **Produces** in `cdp::chrome`:
  - `pub struct LocateEnv { pub peek_chrome: Option<PathBuf>, pub path: Vec<PathBuf>, pub cache: PathBuf }`;
  - `pub fn locate(env: &LocateEnv) -> Option<PathBuf>`, in the spec's order;
  - `pub fn latest_stable(json: &str, platform: &str) -> Option<(String, String)>`: the version and the
    `chrome-headless-shell` URL;
  - `pub fn newer(a: &str, b: &str) -> bool`: dotted numbers;
  - `pub fn ensure(cache: &Path, feed_url: &str, on_progress: &mut dyn FnMut(Progress)) -> io::Result<PathBuf>`;
  - `pub fn check_for_update(cache: &Path, feed_url: &str) -> io::Result<Option<String>>`;
  - `pub enum Progress { Found { version, platform, bytes }, Downloaded(u64), Unpacking, Done(PathBuf) }`;
  - `pub fn missing_libraries(ldd_output: &str) -> Vec<String>`: the `=> not found` names. `compose` runs `ldd` on a
    Chrome that fails to start, and prints them with
    `sudo apt-get install --no-install-recommends <packages>`, mapped by a small table for the usual ones (`libnss3`
    and so on). Names it does not know are listed as they are.
- **The feed:** `https://googlechromelabs.github.io/chrome-for-testing/last-known-good-versions-with-downloads.json`,
  overridable by `$PEEK_CHROME_FEED` for tests.
- **The cache:** `~/.cache/peek/chrome/<version>/`. A lock (`std::fs::File::lock`) on `~/.cache/peek/chrome/.lock`
  covers download and prune.
- **Produces** in `compose`:
  - `ensure_chrome() -> io::Result<PathBuf>`: it draws the spec's progress lines with `indicatif`. On an error it
    prints the spec's failure text and waits for a key;
  - the background update thread, started by the viewer;
  - `peek chrome`: it prints the chosen Chrome and its source (`PEEK_CHROME`, `PATH`, cache), and ensures one when
    there is none.

Steps:

- [ ] **Step 1: Write the failing tests.**
  - `locate_prefers_peek_chrome_then_path_then_cache`, with fake executables in temporary folders.
  - `latest_stable_reads_the_feed`: a trimmed copy of the real JSON, a few dozen lines, with `linux64` and
    `linux-arm64`.
  - `newer_compares_numerically`: `158.0.10.1` is newer than `158.0.9.99`.
  - `ensure_downloads_unpacks_and_reports_progress`: the events arrive in order and the file is executable.
  - **`two_ensures_download_once`** (Review Focus 1): two threads, a slow server; one download, and both get the same
    path.
  - **`offline_check_keeps_the_cached_chrome`** (Review Focus 3): the feed is unreachable;
    `check_for_update` is `Err`, and `locate` still finds the cache.
  - `update_installs_next_to_the_old_and_prunes_to_two`.
  - `failed_download_leaves_no_partial_version`.
  - `missing_libraries_are_named`, on a recorded `ldd` output with two `not found` lines.
- [ ] **Step 2:** The tests fail.
- [ ] **Step 3: Implement.**
  - Unpack into a temporary folder in the cache, check `--version` runs (the test's zip holds a script that answers
    it), then rename into place.
  - `ureq` honours `HTTPS_PROXY`.
- [ ] **Step 4:** `cargo test --test cdp_chrome_cache` passes on macOS and Linux.
- [ ] **Step 5: Commit** as `feat: find, download and update Chrome for the Linux viewer, with progress`.

### Task 8: system values on Linux, and a `dpr` from the cell height alone

**Files:**

- Create:
  - `src/linux/mod.rs`, `src/linux/system.rs`: `DesktopSystem`;
  - `src/portable/system.rs`: `PlainSystem` (SSH and Console).
- Modify:
  - `src/base/platform.rs`: `SystemValues.default_font_pt: Option<f64>`;
  - `src/base/geom.rs` and the core spot that sets `Density.font_pt` (`core/ext/theme_ask.rs::fonts_read`);
  - `src/mac/system.rs`: `default_font_pt: None`.
- Test: `tests/linux_system.rs`, `tests/geom.rs` (or the existing density tests).

**Interfaces:**

- **Produces:** `DesktopSystem::new(run: Box<dyn Fn(&[&str]) -> Option<String>>)`. The command runner is injected,
  so the parsing is tested without GNOME.
  - `dark` comes from `gsettings get org.gnome.desktop.interface color-scheme`, `'prefer-dark'`;
  - `double_click_ms` from `gsettings get org.gnome.desktop.peripherals.mouse double-click`, else 400;
  - `scales` is `[1.0, 2.0]`, `dpr` 1.0, and `default_font_pt` `Some(14.0)`.
- **Produces:** `PlainSystem`: `dark` false, 400 ms, `[1.0, 2.0]`, `dpr` 1.0, `Some(14.0)`.
- **The rule:** when the terminal reported no font size, `Density` uses `default_font_pt`. macOS passes `None`, so it
  keeps today's rule.

Steps:

- [ ] **Step 1: Write the failing tests.**
  - `gsettings_prefer_dark_is_dark`;
  - `missing_gsettings_gives_defaults`;
  - **`cell_height_alone_picks_2_at_37_px_and_1_at_18_px`**;
  - `the_boundary_between_1_and_2` at the geometric middle, about 25.7 px with a 14 pt font;
  - `mac_without_font_size_keeps_todays_rule`.
- [ ] **Step 2:** The tests fail.
- [ ] **Step 3: Implement.**
- [ ] **Step 4:** `cargo test` passes.
- [ ] **Step 5: Commit** as `feat: system values on Linux, and a density from the cell height when the font size is unknown`.

### Task 9: the desktop clipboard (X11 and Wayland)

**Files:**

- Create: `src/linux/clipboard.rs`.
- Test:
  - `tests/linux_clipboard.rs`: the logic, with an injected backend;
  - `tests/linux_clipboard_x11.rs`: a real X11 clipboard under `xvfb-run` in the Linux image; skipped without a
    display.

**Interfaces:**

- **Produces:** `DesktopClipboard::new(backend: Box<dyn ClipBackend + Send>, mark_file: PathBuf)`.
  - The trait `ClipBackend { fn get_text(&self) -> Option<String>; fn set_text(&self, t: &str) -> Result<(), String>;
    fn set_png(&self, png: &[u8]) -> Result<(), String>; }` is private to `linux/`.
  - `DesktopClipboard` implements `ClipboardWatcher`, `CopyHandler<str>` and `CopyHandler<Png>`.
- **`change_id`:** a counter that grows when the text read differs from the last one read.
- **The peek-copy mark:** `CopyHandler<str>` writes the SHA-256 hex of the text to `mark_file`.
  `is_peek_copy` compares the current text's hash with it.
- **The crate:** the implementer chooses it. If it needs an external tool, the error names the package to install.

Steps:

- [ ] **Step 1: Write the failing tests.**
  - `change_id_grows_only_on_a_different_text`;
  - `own_copy_is_recognised_across_instances`: two `DesktopClipboard`s sharing one `mark_file`, as the viewer and the
    watcher do;
  - `mark_file_holds_no_text`;
  - `x11_round_trip_text_and_png`: the real backend under Xvfb.
- [ ] **Step 2:** The tests fail.
- [ ] **Step 3: Implement.**
- [ ] **Step 4:** Run `cargo test` on macOS, and
  `scripts/test-linux.sh --test linux_clipboard --test linux_clipboard_x11`. Both pass.
- [ ] **Step 5: Commit** as `feat: the X11 and Wayland clipboard for select to open and copies on Linux`.

### Task 10: WSL: one PowerShell host, the Windows clipboard, settings and browser

**Files:**

- Create: `src/wsl/mod.rs`, `src/wsl/host.rs`, `src/wsl/clipboard.rs`, `src/wsl/system.rs`, `src/wsl/opener.rs`.
- Test: `tests/wsl_host.rs`. A fake host is a small script that speaks the same line protocol, run in place of
  `powershell.exe` through `$PEEK_WSL_POWERSHELL`.

**Interfaces:**

- **Produces:** `wsl::host::Host::start(cmd: Command) -> io::Result<Host>`, with
  `fn request(&mut self, line: &str) -> io::Result<String>`.
  - One request line goes out and one reply line comes back.
  - Text is base64 both ways.
  - The verbs are `SEQ`, `GET`, `SET <b64>`, `SETPNG <windows path>`, `DARK`, `DBLCLICK`.
  - The PowerShell script ships inside the binary as a string.
  - The host starts again once after it exits.
- **Produces:**
  - `WinClipboard::new(host: Arc<Mutex<Host>>, mark_file: PathBuf)`, which implements the three clipboard traits.
    `change_id` is `SEQ`; `is_peek_copy` is as on desktop Linux;
  - `WinSystem::new(host)`;
  - `WslOpener`: `wslview` when on `PATH`, else `explorer.exe`, with file targets through `wslpath -w`.

Steps:

- [ ] **Step 1: Write the failing tests.**
  - `request_round_trips_with_the_fake_host`;
  - `text_with_newlines_and_korean_survives_base64`;
  - **`host_restarts_once_after_exit`** (Review Focus 5): the fake exits after its first reply; the second request
    succeeds after one restart, and a third exit gives `Err`;
  - `seq_is_the_change_id`;
  - `wsl_opener_translates_file_targets`, with a fake `wslpath`.
- [ ] **Step 2:** The tests fail.
- [ ] **Step 3: Implement** the PowerShell side:
  - `GetClipboardSequenceNumber` through `Add-Type` (user32);
  - `Get-Clipboard -Raw` and `Set-Clipboard`;
  - `System.Windows.Forms.Clipboard::SetImage` for PNGs;
  - the registry value `AppsUseLightTheme`;
  - `SystemInformation.DoubleClickTime`.
- [ ] **Step 4:** `cargo test --test wsl_host` passes on macOS and Linux. The real PowerShell is checked at the user's
  home (Task 14's checklist).
- [ ] **Step 5: Commit** as `feat: the Windows clipboard, settings and browser for peek in WSL`.

### Task 11: SSH and Console, and the Linux viewer put together

**Files:**

- Create: `src/unix/osc52.rs`: `Osc52Clipboard`.
- Modify:
  - `src/compose.rs`: `viewer` and `watch` on Linux, from `choose` and the adapters of Tasks 4 to 10;
  - `src/cli/watch.rs` / `ensure_running`: start nothing when `watcher_available()` is false;
  - the select-to-open action's "not available" toast;
  - `src/main.rs`.
- Test: `tests/osc52.rs`; the pty runs below.

**Interfaces:**

- **Produces:** `unix::osc52::Osc52Clipboard::new(tty: Arc<dyn Tty + Send + Sync>)`, which implements
  `CopyHandler<str>` by writing `ESC ] 52 ; c ; <base64> BEL`.
- **The Linux viewer:**
  1. `compose::ensure_chrome()` (Task 7);
  2. `launch`;
  3. `CdpWebView`, `ChannelLoop`, the chosen `System`, the clipboards and the opener;
  4. `driver::run`.
  - The background Chrome update starts after the driver takes the terminal.
  - The profile folder is under `$XDG_RUNTIME_DIR`, else `/tmp`, named `peek-chrome-<pid>`. The viewer quits by
    `process::exit`, so it cannot remove its own. At start, the viewer removes `peek-chrome-<pid>` folders whose pid
    is no longer running (test: `stale_profiles_are_removed`).

Steps:

- [ ] **Step 1: Write the failing tests.**
  - `osc52_writes_the_sequence`, with a fake `Tty` recording writes.
  - `ensure_running_starts_no_watcher_without_one`: `PEEK_ACCESS=ssh` and a fake socket.
  - **The OSC 52 check:** in a herdr 0.9.5 session, run a pane program that writes OSC 52, and see whether the
    attached client's clipboard gets it.
    - On this Mac: `herdr --session` in a new terminal, as the PR-links hand check did.
    - Record the answer in the report.
    - If herdr does not pass it on, `choose` gives `copy_text: None` for `Ssh` and `Console`, and the table test
      changes with it.
- [ ] **Step 2:** The tests fail.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Pty runs in the Linux image, on the release build** (spec "Done when" 4 and 5). Use the pty driver
  from `~/.local/share/herdr-skills/herdr-parallel-worktree/briefs/layered-core/pty-tools/`, or a trimmed copy in
  `evals/`.
  - **A small Markdown file, `v`, a page down, `G`, with no Chrome cached:**
    - the progress lines appear;
    - the viewer log shows tiles drawn and no capture errors;
    - a second run shows no download.
  - **`PEEK_ACCESS=ssh`:**
    - no watcher process;
    - a selection copy writes OSC 52 to the pty;
    - `s` saves a screenshot and the toast says "saved";
    - a link click goes to a fake `$PEEK_HERDR` notify.
- [ ] **Step 5:** `cargo test` passes on macOS; the run's numbers go in the report.
- [ ] **Step 6: Commit** as `feat: the peek viewer on Linux, with SSH and console sessions`.

### Task 12: `bin/peek` fetches the release binary

**Files:**

- Modify: `bin/peek`, `.gitignore` (the binary folder: `.release/`).
- Test: `tests/bin_peek.rs`. It runs `bin/peek` with `PATH` holding a fake `curl` and fake checksum tools, in a copy
  of the plugin root.

**Interfaces:**

- **The order:**
  1. `target/release/peek`;
  2. `.release/<version>/peek`;
  3. a download of `v<version>/peek-<os>-<arch>` and its `.sha256`.
- **`<os>-<arch>`:** `uname -s`/`-m` map to `macos-aarch64`, `linux-x86_64` or `linux-aarch64`. Anything else is
  unsupported.
- **The version** comes from `herdr-plugin.toml`'s first `version = "…"` line.
- **The check:** `shasum -a 256` on macOS, `sha256sum` on Linux.
- **The download line:** `peek: downloading peek <version> for <os>-<arch>…` on stderr.
- **Errors:** they name the problem and `cargo build --release`, and exit 1.

Steps:

- [ ] **Step 1: Write the failing tests.**
  - `prefers_the_checkout_build`;
  - `uses_the_kept_release`;
  - `downloads_checks_and_runs`;
  - `refuses_a_checksum_mismatch` (nothing kept);
  - `unsupported_platform_explains`.
- [ ] **Step 2:** The tests fail.
- [ ] **Step 3: Implement.**
- [ ] **Step 4:** `cargo test --test bin_peek` passes on macOS and Linux.
- [ ] **Step 5: Commit** as `feat: bin/peek runs the release binary when the checkout has no build`.

### Task 13: releases carry the Linux binaries

**Files:**

- Modify:
  - `.github/workflows/release.yml`;
  - `.releaserc.json` (a `successCmd` writing the tag to `$GITHUB_OUTPUT`);
  - `herdr-plugin.toml` (`platforms = ["macos", "linux"]`);
  - `.github/workflows/check.yml`: the `cdp_*` tests run on `ubuntu-latest`, which has Chrome.
- Create: `scripts/build-linux.sh <arch>`. It builds the release binary and writes `dist/peek-linux-<arch>` and its
  `.sha256`.

**Interfaces:**

- **`release.yml` jobs:**
  1. `test-linux` on `ubuntu-latest`;
  2. `release` on `macos-latest`, which needs `test-linux` and has outputs `released` and `tag`;
  3. `linux-assets`, a matrix of `ubuntu-22.04` with `x86_64` and `ubuntu-22.04-arm` with `aarch64`. It needs
     `release`, runs only if `released == 'true'`, checks out the tag, runs `scripts/build-linux.sh`, and
     `gh release upload "$tag" dist/peek-linux-<arch> dist/peek-linux-<arch>.sha256`.

Steps:

- [ ] **Step 1:** Run `scripts/build-linux.sh aarch64` in the Linux image. It produces `dist/peek-linux-aarch64` and a
  `.sha256` that `sha256sum -c` accepts.
- [ ] **Step 2:** Validate the workflow syntax with `actionlint`, if installed; otherwise do a careful read against
  the spec's "Releases". Say which in the report.
- [ ] **Step 3: Commit** as `ci: releases build and upload the Linux binaries`.

### Task 14: docs, and the user's WSL checklist

**Files:**

- Modify:
  - `README.md` and `README.ko.md`: the spec's "Requirements to state", install without Rust, `peek chrome`, SSH
    limits;
  - `docs/superpowers/specs/2026-11-15-peek-webkit-viewer-design.md`: a dated section pointing to the Linux design;
  - `CLAUDE.md`: the layout gains `compose`, `cdp/`, `linux/` and `wsl/`;
  - `src/base/platform.rs`'s module comment: no token store, the new traits.
- Create:
  `~/.local/share/herdr-skills/herdr-parallel-worktree/briefs/linux-support/wsl-checklist.md`, outside the
  repository. It holds the spec's "Done when" 8, as steps the user runs.

Steps:

- [ ] **Step 1:** Write the docs. `cargo test` (`tests/language.rs`) passes.
- [ ] **Step 2: Commit** as `docs: peek on Linux`.

## After the tasks (the controller)

1. **The final review** of the whole branch, with the spec's "Types" rule list as its lens.
2. **`scripts/test-linux.sh`,** the full suite, once.
3. **The merge,** on the user's word.
4. **The user's WSL checklist,** at home. It needs the branch's build: send it from the merged main, or as a release
   after the push.
5. **After the push that releases it:** check the six release assets, and run `bin/peek` from a fresh clone on macOS
   and in the Linux image ("Done when" 9 and 10).
