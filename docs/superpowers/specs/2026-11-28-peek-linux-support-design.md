# peek on Linux: design

Date: 2026-11-28 (draft), 2026-11-29 (design). Status: approved by the user on 2026-11-29, after a check against
the code and the completion criteria ("Done when"). The engine trial behind it is on branch `engine-trial` (`spikes/linux-engines/`), with
its results kept outside the repository.

## Intent

peek runs wherever herdr runs on Linux, as it does on macOS: a file or link selected or Ctrl+clicked in a herdr pane,
rendered by a web engine and shown in the pane beside it with Kitty graphics. The user wants it general-purpose:

- **desktop Linux** (X11 or Wayland);
- **WSL2:** herdr and peek in WSL, shown in a terminal on Windows (WezTerm; Windows Terminal has no Kitty graphics);
- **SSH:** herdr's server on a remote Linux machine, attached over SSH.

The user has no plan to use SSH, but asked that general use be considered.

The user's rule for the structure: the differing engines (drivers), the OS's own facilities and the ways the user
reaches peek must each be abstracted and mapped onto the features. Otherwise the complexity grows too high.

## Goals

- One Linux build per architecture (x86_64, aarch64) runs on desktop Linux, in WSL2 and over SSH.
- macOS keeps WKWebView and behaves as today.
- Every push to main that makes a release also builds and publishes the Linux binaries, with their SHA-256, in the
  same GitHub release (the user, 2026-11-28).
- Installing the plugin needs no Rust: `bin/peek` fetches the release binary for its version (the user, 2026-11-29).
- Environment differences live in adapters and in one composition root. Features never branch on the OS or on how
  the user is attached.

## Non-goals

- Native Windows (outside WSL), and a remote Mac over SSH (WKWebView may need a logged-in GUI session).
- WebKitGTK, WPE WebKit, or Windows' Edge driven from WSL as engines (see "Approaches").
- One Chrome shared between viewers.
- Over SSH: select to open, and copying a picture to the clipboard.
- Distribution packages (deb, rpm, snap).

## Anti-goals (a failure even if it works)

- `if wsl` / `if ssh` / `cfg(target_os)` branches inside features (`core/`, `driver/`, `services/`, `cli/`).
- peek installing system packages (`apt`) itself, or touching the user's own browser: its profile, its windows or its
  updates.
- A Chrome version pinned in peek's code.

## Approaches

The engine decides most of the rest. Four were tried on peek's real page and scripts (`page::build`,
`services::script`), against the macOS reference:

- in Docker: `ubuntu:24.04` on the `colima` context, aarch64, 4 CPUs;
- by the user at home: WSL 3.0.5 with WSLg, Ubuntu 26.04, x86_64, 16 CPUs.

| | Engine | Result | Verdict |
|---|---|---|---|
| A | WebKitGTK 2.52 (WebKit2 4.1), off screen | All of peek's scripts unchanged; snapshots in 4–11 ms; about 390–420 MB PSS. **Needs a display:** GTK fails without X11 or Wayland, so SSH needs Xvfb (another 240 MB and a process to run). `GDK_SCALE=2` did not give dpr 2 under WSLg's Wayland. Links against the distribution's `libwebkit2gtk-4.1` | Rejected: no display over SSH, and a binary tied to the distribution |
| B | WPE WebKit (headless) | Not tried: few packages and no usable Rust bindings | Rejected |
| C1 | **headless Chrome** (`chrome-headless-shell`) over CDP | Runs without a display everywhere, Chrome's sandbox on in WSL. Starts in 0.17–0.44 s against A's 0.9 s; snapshots in 49–81 ms (macOS: 36–62 ms); 214–232 MB PSS. Takes a real rectangle (`Page.captureScreenshot` with `clip`). One script fails: `find` (below). No link-time tie to the distribution | **Chosen** for Linux |
| C2 | Windows' own Edge, driven from WSL | Works, but only through a `powershell.exe` stdin/stdout relay: CDP over TCP is refused under WSL's NAT networking. Snapshots took 95–1,144 ms; 779 MB | Rejected: too slow for tiles |

**Why C1 over A** (the user's choice, 2026-11-29): general use includes SSH, where there is no display. Under C1 one
adapter serves desktop, WSL and SSH alike. The binary links nothing but glibc. Memory and start-up are lower. Its
snapshots are as fast as macOS's are today.

**macOS stays on WKWebView:** it ships with the system, needs no install, is fast and works today. Chrome on macOS
would only add a download.

So peek has **two engines**:

- WKWebView on macOS;
- headless Chrome on Linux.

They share one set of page scripts.

## The structure: three axes, one composition root

| Axis | What differs | Abstraction | Implementations |
|---|---|---|---|
| ① Engine (driver) | How pages are rendered, evaluated and snapshotted | `WebView`, `MainLoop` (`base::platform`) | `mac/` (WKWebView, the main dispatch queue); new `cdp/` (headless Chrome); new `portable/main_loop.rs` (a loop of its own for engines with no GUI loop) |
| ② OS facilities | System values, clipboard, opening a browser | `System`, `ClipboardWatcher`, `CopyHandler<T>`, `Opener` | `mac/`; new `linux/` (X11 and Wayland clipboard, desktop settings, `xdg-open`); new `wsl/` (the Windows clipboard, Windows settings, the Windows browser); `portable/opener.rs` stays the `$PEEK_OPEN` override |
| ③ Access (client) | Where the user sits: at this machine's desktop or console, in WSL on Windows, or over SSH | `Access` (new, `base`): detected once at start from the environment | It picks which implementation of ② serves, or none |

`Tty`, `ImageTransport` (`unix/`: POSIX shared memory) and `FileWatch` (`portable/`: `notify`) are the same
everywhere. The terminal reads shared memory through herdr's server, which runs on the same machine as peek in every
environment above, SSH included.

### `Access`

```rust
// base: pure. Detection takes the values it needs; the composition root passes the real environment.
pub enum Access { Local, Console, Wsl, Ssh } // Console: Linux at this machine without a display
pub struct EnvFacts { /* the variables and marker files below, read by the composition root */ }
pub fn detect(os: Os, f: &EnvFacts) -> Access;
```

What an environment can do is which implementations it gets (see "Types" below), never flags kept elsewhere.
`select_to_open`, `copy_image` and `open_browser` in this document name those implementations.

**Detection:**

- WSL is the markers herdr itself uses (`src/selection.rs` in herdr): `WSL_DISTRO_NAME`, `WSL_INTEROP`, `/run/WSL`,
  `/proc/sys/fs/binfmt_misc/WSLInterop`, "microsoft" in the kernel release.
- SSH is `SSH_CONNECTION` or `SSH_TTY`.
- When both hold, SSH wins: the user is not at that Windows machine.
- On Linux, `Local` needs a display (`DISPLAY` or `WAYLAND_DISPLAY`). Without one (a console, a container) it is
  `Console`, which gets the SSH column for the clipboard and the opener: there is no desktop clipboard or browser to
  reach.
- Each process reads its own environment when it starts. Panes and the watcher inherit the herdr server's
  environment, so `Access` follows how that server was started: a server started at the desktop and attached later
  over SSH still counts as `Local`. That is accepted, and the README says so.
- `PEEK_ACCESS=local|wsl|ssh|console` overrides detection, for tests and for corner cases.
- **On a Mac,** `PEEK_ACCESS=ssh` or `console` keeps WebKit and AppKit and takes that column's clipboard and opener
  (OSC 52, no image copy, no watcher, the notification). WSL means nothing on a Mac: there it is the Mac's own
  column.

### The mapping (the composition root's table)

| Trait | macOS (Local) | Linux, Local | Linux, WSL | Linux, SSH or Console |
|---|---|---|---|---|
| `WebView` | WKWebView | CDP | CDP | CDP |
| `MainLoop` | dispatch main queue | portable loop | portable loop | portable loop |
| `System` | AppKit | desktop settings | Windows settings | defaults |
| `ClipboardWatcher` (select to open) | pasteboard | X11/Wayland | Windows clipboard | none |
| `CopyHandler<str>` | pasteboard | X11/Wayland | Windows clipboard | OSC 52 through the pane |
| `CopyHandler<Png>` | pasteboard | X11/Wayland | Windows clipboard | none |
| `Opener` | `open` | `xdg-open` | `wslview`, else `explorer.exe` | a herdr notification showing the address |

`$PEEK_OPEN` overrides the opener in every column, as today: when it is set, the composition root picks
`CommandOpener` with that command instead of the column's opener, the notification included.

**Code:**

- The table is code in one place: a composition module in the entry layer, beside `main.rs`. `main.rs` keeps only
  argument handling.
- It is tested as a table: for each `(os, access)` pair, which implementation each trait gets and which are absent.
- Features hold what the composition root gave them; they never ask which column they are in.

**How a missing implementation reaches the features:**

- **No `ClipboardWatcher` (no `select_to_open`):** the watcher is neither started (`ensure_running`, `--spawn`) nor
  offered. The select-to-open action answers with a toast saying it is not available here.
- **No `CopyHandler<Png>` (no `copy_image`):** the screenshot is saved to its file. The toast says it was saved, not
  copied.
- **An opener that does not reach a browser (no `open_browser`):** `peek link`, the browser action and PR links call
  it as anywhere else. Over SSH its implementation shows the address in a herdr notification (`herdr notification`),
  so the user can open it on their machine. The features do not know the difference.

### Types: traits, structs and impls

**Watching and copying are separate traits, and copying is generic over what is copied** (the user's design,
2026-11-29). A struct implements the traits its OS facility can serve, and the composition root combines them:

- What an environment cannot do is a trait its implementation does not implement. The compiler holds that: there is
  no runtime "unsupported" answer, and no declaration that could drift from the code.
- An implementation never pretends: nothing reports success without doing the work.

**Judged against today's `base::platform`:**

| Today | Judgement | Change |
|---|---|---|
| `WebView` (load, eval, frame, zoom, snapshot into a `Sink`) | Fits both engines. The trait already allows an adapter that crops when it cannot snapshot a rectangle; CDP can, so it does not need that | None |
| `MainLoop` (post, after, run, poster) | Engine-neutral as it stands | A second implementation, `portable::main_loop::ChannelLoop` |
| `System` (`values`, `local_time`) | `values` differs by OS; `local_time` is the same on every Unix | `local_time` moves to a portable helper; `System` keeps `values` |
| `Clipboard` (`change_count`, `text`, `from_peek`, `copy_text`, `copy_png`) | Watching and copying in one trait, used by two processes: the watcher watches, the viewer copies. Over SSH only text copying exists | `ClipboardWatcher` (today's three reading calls) and `CopyHandler<T>` (below) |
| `Opener` | One job; over SSH no browser can be reached | Unchanged trait; over SSH a `NotifyOpener` that shows the address |
| `Platform` (a struct of trait objects) | Right shape | `clipboard` becomes `copy_text` and `copy_image`, each an `Option` (the driver's two calls, `driver/mod.rs`, follow) |
| `cli/link.rs` building `CommandOpener::from_env()` itself | A feature choosing its adapter | It receives the opener from the composition root |

**The clipboard traits:**

```rust
pub trait ClipboardWatcher {
    /// A number that changes with every write to the clipboard. Cheap, and reads no contents where the system has a
    /// counter (macOS, Windows); on X11 and Wayland it is derived by comparing the text.
    fn change_id(&self) -> u64;
    /// The clipboard's text, read only when the feature wants it.
    fn text(&self) -> Option<String>;
    /// Whether the clipboard holds peek's own copy.
    fn is_peek_copy(&self) -> bool;
}

pub trait CopyHandler<T: ?Sized> {
    /// Put `item` on the clipboard as peek's own copy; or why not.
    fn copy(&self, item: &T) -> Result<(), String>;
}

/// A PNG file to copy as an image, so that a path is never mistaken for text to copy.
pub struct Png(pub PathBuf);
```

| Struct | Implements |
|---|---|
| `mac::Pasteboard` | `ClipboardWatcher`, `CopyHandler<str>`, `CopyHandler<Png>` (today's code moves in: change count, the `local.peek.copy` type) |
| `linux::DesktopClipboard` | the same three (X11 or Wayland; `change_id` compares the text) |
| `wsl::WinClipboard` | the same three (Windows' sequence number, through `wsl::Host`) |
| `unix::Osc52Clipboard` | `CopyHandler<str>` only (SSH and Console). It writes through the pane's `Tty`, so only the viewer builds it |

**Why the watcher pulls** (from the builder check): the loop stays once, in `cli/watch.rs`, as today's `Poll`. That
is the 150 ms tick, the rule that the first state does not count, and the 5 s checks of the herdr socket and the
binary, all on one thread. The text is read only while select to open is on. A pushing `watch(on_text)` would have
copied that loop into every implementation, and read the text on every change.

**The platform after the change** (the viewer's):

```rust
pub struct Platform {
    pub web: Rc<dyn WebView>,
    pub main: Rc<dyn MainLoop>,
    pub system: Rc<dyn System>,
    pub watch: Rc<dyn FileWatch>,
    pub tty: Arc<dyn Tty + Send + Sync>,
    pub images: Rc<dyn ImageTransport>,
    pub opener: Arc<dyn Opener + Send + Sync>,
    pub copy_text: Option<Rc<dyn CopyHandler<str>>>,
    pub copy_image: Option<Rc<dyn CopyHandler<Png>>>,
}
```

- The watcher process gets `Option<Box<dyn ClipboardWatcher>>` from the same composition root. `None` means it
  does not run, and the select-to-open action says it is not available.
- `peek link`, `peek action` and `ensure_running` only need to know whether a watcher exists. They ask the
  composition module (`watcher_available()`) and build no clipboard: they have no pane `Tty`.
- **When a copy cannot happen:** the driver reports `CopyError::NotAvailable` for an absent `copy_text` or
  `copy_image`, and `CopyError::Failed(why)` for a failed one. `CopyError` is a `base` type carried by
  `Event::Copied` and `Event::PngCopied` instead of today's `String`. The core toasts "not available here" or "Copy
  failed"; a screenshot it could not copy is "saved", as today.
- One struct serving several traits is handed over as several trait objects of the same `Rc`. For example:
  `copy_text: Some(clip.clone()), copy_image: Some(clip.clone())`, and the watcher `Some(Box::new(clip))`.
- `copy_text` is an `Option` because over SSH it depends on herdr passing OSC 52 on (see "SSH").

**Other implementations of note:**

- **`wsl::Host`:** the long-lived `powershell.exe`, one struct per process (the watcher and each viewer start
  their own). `WinClipboard` and `WinSystem` share it as `Arc<Mutex<Host>>`, since the opener and the watcher's tick
  may call it from another thread.
- **`NotifyOpener`:** implements `Opener` over SSH and Console by showing the address in a herdr notification. It
  calls `services::herdr`, so it lives in the entry layer beside the composition module, not in an adapter folder.
- **Openers:** `CommandOpener` is one struct with a command line: `open` on macOS, `xdg-open` on a Linux desktop, or
  `$PEEK_OPEN`'s words in every column. `wsl::WslOpener` is `wslview` when on `PATH`, else `explorer.exe`, which
  exits 1 on success. Over SSH and Console the opener is `NotifyOpener`. The `cfg!(target_os)` branch in
  `CommandOpener::argv` is gone: the table picks the command.
- **`System::local_time`** becomes a default method calling a `base` helper (the libc call `mac/system.rs` makes
  today; `base::proc` already uses libc). The driver keeps calling it through `System`.
- **Claude's temp folder** is `claude-<uid>` under `$CLAUDE_CODE_TMPDIR` when that is set and not empty (by its real
  path), else under `/tmp`, on macOS by its real path `/private/tmp`. That is Claude Code's own rule, read from its
  build. The composition module gives it to `cli/link.rs` (`compose::claude_tmp_root`, `compose::claude_tmpdir`).

**peek's own copies across two processes:**

- On macOS the mark travels with the copy, as a pasteboard type.
- On Linux and WSL there is no such type, and the viewer (which copies) and the watcher (which watches) are separate
  processes.
- So the struct's `CopyHandler<str>` writes a hash of the text (never the text) to a file in peek's state folder,
  whose path the composition root injects. Its `is_peek_copy` compares the clipboard text's hash with it.
- Both sides live in the same struct, so no feature knows about it.

**The engine's own types** stay inside `cdp/`:

- the Chrome locator (the order in "Which Chrome");
- the cache with its updater;
- the pipe connection: framing, request ids, replies;
- `CdpWebView`, which implements `WebView`.

Nothing outside `cdp/` sees a CDP type.

**The rule the review applies to every trait, struct and impl in the plan:**

- A trait covers one job: watching, copying one kind of content, opening, and so on.
- What an environment cannot do is a trait it does not implement. Never an implementation that fakes success.
- A struct holds what it needs and no environment logic.
- Which implementations serve, and which are absent, is decided in the composition root alone.
- An adapter gets what it needs from outside `base` by injection from the composition root (a path, a function),
  never by importing a service or another adapter.

### Layers

The rules of `tests/layers.rs` extend to the new folders:

- **Entry layer:** `main.rs`, the composition module and `cli/` (as `tests/layers.rs` already ranks `cli/`). It may
  import adapters, as `cli/` does today (`unix::lock`, `unix::socket`). Adapters are chosen only in the composition
  module, so `cli/link.rs` stops building `CommandOpener::from_env()` itself.
- **Features:** `core/` and `services/` import no adapter. `driver/` ranks with the entry points in
  `tests/layers.rs` but imports no adapter either, as today.
- **`tests/layers.rs`** learns the new modules: the composition module as a top-level entry module (rank 4), and
  `cdp`, `linux` and `wsl` as `Layer::Adapter`. Today an unknown top-level module has no layer (`module_layer`
  returns `None`).
- **Adapters:** `cdp/`, `linux/` and `wsl/`, like `mac/`, `unix/` and `portable/`, import only `base`. What they need
  from elsewhere is injected:
  - the state folder as a path, for the copy-hash file;
  - file locks through `std::fs::File::lock` (Rust 1.89 and later), not `unix::lock`.
- `wsl/` and `linux/` compile on every OS. What they run (`powershell.exe`, the X11 or Wayland clipboard) exists only
  where they are chosen. That keeps `cargo test` portable. `cdp/` compiles everywhere too, so its unit tests run on
  macOS.

## Engine ①: the CDP adapter (`cdp/`)

### Which Chrome

The candidates are tried in this order, and the first that starts and answers is used. One that fails or does not
answer is skipped, with why in the viewer's log.

1. `$PEEK_CHROME`, when set.
2. An installed Chromium-family browser on `PATH`: `google-chrome`, `google-chrome-stable`, `chromium`,
   `chromium-browser`, `microsoft-edge`, `brave-browser`.
   - **One that fails** is remembered in the cache's `skip.json` (its path, its modification time, when, and why), so
     later viewers skip it at once.
   - **A record ends** when the browser changes (an update), and after seven days.
   - **`peek chrome`** probes every candidate with a shorter wait, records nothing, and clears the record of one that
     answers now. Deleting `skip.json` clears them all.
   - peek starts it headless with a temporary profile of its own, so the user's profile and windows are untouched.
   - It never updates it: the browser updates itself.
3. Otherwise peek's own `chrome-headless-shell` in `~/.cache/peek/chrome/<version>/`
   (`$XDG_CACHE_HOME/peek/chrome/<version>/` when that is set). Every cached version is a candidate, newest first,
   so one that does not run falls back to an older one:
   - **When there is none,** peek downloads the latest Stable. It reads Chrome for Testing's
     `last-known-good-versions-with-downloads.json` (`channels.Stable.version`, and the `chrome-headless-shell` URL
     for `linux64` or `linux-arm64`), then downloads and unpacks the zip. Nothing in peek names a version.
   - **On every viewer start,** a background thread reads the same JSON.
     - When the Stable version is newer than the newest cached one, it downloads the new one into a temporary
       folder, checks that it runs (`--version`), and moves it into place.
     - The next viewer start uses it.
     - Versions older than the two newest are removed, unless a running viewer uses them.
     - A lock file in the cache keeps two viewers from downloading at once.
     - Being offline only skips the check.
   - **The first viewer** waits for the download. Later viewers never wait for a check.
   - **A viewer that finds another one downloading** (the cache's lock held) says
     `peek: another viewer is downloading Chrome; waiting…`, then uses that copy.
- **Before the driver starts:** the composition root makes sure a Chrome exists before it builds the platform and
  hands the terminal to the driver. On a failure (the download, missing libraries) it prints the message and waits
  for a key before exiting. So `WebView` needs no "not ready" state, and row 1, which the core draws only once the
  driver runs, is not involved.

### The download's progress (the user, 2026-11-29: follow an existing example)

- **The example:** Playwright's `playwright install`, the closest one: a CLI that fetches a headless browser on
  first use.
- **The layout it follows:**
  - one line saying what is fetched and from where;
  - one line naming the build;
  - a bar with the percentage, the amount, the speed and the time left;
  - the unpacking, and where it went.
- **The bar** is drawn with the `indicatif` crate, the progress bar most Rust command-line tools use (uv,
  cargo-binstall).

In the viewer's pane:

```
peek: no Chrome found; downloading the latest chrome-headless-shell (Chrome for Testing)
  chrome-headless-shell 158.0.8127.88 · linux64 · 131.4 MiB
  [████████████████░░░░░░░░░░░░]  58%  76.2/131.4 MiB  12.8 MiB/s  ETA 4s
  Unpacking… done (283 MiB in ~/.cache/peek/chrome)
```

On a failure:

```
peek: the download failed: <why>
  To use a browser you have instead, install Chrome or Chromium, or set PEEK_CHROME.
  Press any key to close.
```

- **Who sees it:** only the first viewer that needs Chrome. The background update shows nothing in a pane; it
  writes to the log.
- **`peek chrome`** (new): says which Chrome peek would use, and downloads one with the same progress when there is
  none. For the README's setup steps and for diagnosing.
- **Proxies:** the download honours `HTTPS_PROXY`.

### Running it

- **One Chrome per viewer process,** as on macOS each viewer has its own WKWebView.
  - It starts with `--headless`, `--remote-debugging-pipe` (CDP on file descriptors 3 and 4: no TCP port, nothing
    reachable from outside), `--hide-scrollbars`, `--no-first-run` and a temporary `--user-data-dir`.
  - **`--use-mock-keychain` and `--password-store=basic`:** Chrome never asks the user's keychain (macOS) or keyring
    (a Linux desktop).
  - **Main thread only:** on Linux `launch` refuses any thread but the main one, because the child dies with the
    thread that started it (`PR_SET_PDEATHSIG`).
  - It ends with the viewer, whatever the exit. The viewer quits by `process::exit`, and a panic in a loop block
    aborts, so no `Drop` runs. The child is therefore started with `PR_SET_PDEATHSIG` (SIGKILL), and it also exits
    when its CDP pipe closes.
- **The sandbox:** Chrome starts with its sandbox first. Only if that start fails (some containers, AppArmor rules)
  does it start again with `--no-sandbox`. The viewer's log records which one ran.
- **Page scripts off,** which matches WKWebView's `allowsContentJavaScript = false`:
  - `--blink-settings=scriptEnabled=false` covers every frame, cross-origin ones included;
  - `Emulation.setScriptExecutionDisabled` on the page's session is a second layer.
  - peek's own evaluations still run (`Runtime.evaluate`).
- **`WebView` on CDP:**
  - `load` is `Page.navigate` to the `file://` URL. `eval` is `Runtime.evaluate` with `returnByValue`; the reply
    goes back on the main loop.
  - `set_frame` and `set_zoom` keep the trait's meaning (points, slack, page zoom). They go through
    `Emulation.setDeviceMetricsOverride`, and through a zoom that re-lays the page out as WKWebView's page zoom does.
  - `snapshot` is `Page.captureScreenshot` with `clip`, rendered at `out_px`. That is the device scale factor, not
    a picture scaled afterwards. The PNG is decoded into the `ImageTransport`'s buffer for a tile, or written as it
    is for a PNG sink.
- **The main loop:** `portable/main_loop.rs` runs on the main thread with a channel of boxed jobs and a timer heap,
  and implements `MainLoop`. A reader thread turns CDP replies and events into posts.
- **Missing libraries:** a `chrome-headless-shell` that cannot start for want of shared libraries (`libnss3` and
  others, on minimal systems) is reported before the driver starts, as above. The message names what `ldd` found
  missing and the `apt` command to install it. peek never installs it.

### The one script to change

`find` (`src/services/script.rs`) passes a filter function to `createTreeWalker`. Chrome refuses DOM callbacks into
script while page scripts are disabled ("The provided callback is no longer runnable"). The walk does the same
skipping inside its own loop instead: no filter function, and a skipped element's subtree passed over by moving to
its next sibling. That one script serves both engines, and no other script uses a DOM callback: `selection`'s
walker has none. The trial measured `find` both ways in Chrome.

## OS facilities ②

### Desktop Linux (`linux/`)

- **Clipboard:** text and PNG, over X11 and Wayland. The choice of crate or tool is the builder's. It must work with
  no `xclip` or `wl-clipboard` installed, or name what to install when it cannot.
  - Linux has no change counter. `change_id` is derived from the text: it counts a change when the text read differs
    from the last text counted, every 150 ms. A read with no text counts nothing, and `text` and `is_peek_copy`
    answer from that same read. It is never `Err`.
  - `is_peek_copy` is true while the clipboard holds exactly the text peek last copied (the mark file).
- **System values:**
  - `dark`: GNOME's `color-scheme` (`gsettings`), else false. The terminal's background answer still comes first,
    as on macOS.
  - `double_click_ms`: GNOME's `org.gnome.desktop.peripherals.mouse double-click` (`gsettings`), else 400.
  - `scales`: `[1.0, 2.0]`.
  - `dpr`: the existing `Density` rule, from Ghostty's font size when Ghostty runs (it exists on Linux too).
  - **New, for terminals that do not tell their font size** (WezTerm, among others): today `Density::scale_for`
    returns `None` without a font size, and the starting `dpr` stays whatever `System::values` said.
    - The new fallback takes the cell height alone against an assumed 14 pt font: `cell_h / (CELL_H_PER_FONT × 14)`,
      about 18 px a row at dpr 1. It is snapped to the nearest scale, as the font-size rule snaps.
    - The 37 px cells seen on a 2x screen give 2.0.
    - The boundary between 1.0 and 2.0 is tested.

### WSL (`wsl/`)

- **Clipboard:** the Windows clipboard, through one long-lived `powershell.exe` started on first use. It answers
  requests on its stdin and stdout:
  - the clipboard's sequence number (`GetClipboardSequenceNumber`), which is a real change counter (`SEQ`);
  - the sequence number and the text in one answer (`LOOK`), so another program's copy between the two cannot open
    a selection twice;
  - the text (`GET`, for use by hand);
  - set text (`SET`);
  - set an image, from a PNG path translated with `wslpath -w` (`SETPNG`).

  Text and paths are UTF-8 in base64, so every line is ASCII.

- **The host's bounds:**
  - A request the viewer makes waits 3 s at most; the watcher's waits 10 s.
  - A fresh host's first answer has 10 s in both, because it carries PowerShell's start.
  - An exited host is started again once, and that restart is earned back by an answer from a host not just started.
  - A host that does not answer is ended, and the next request starts a fresh one.
  - A host that has stopped stops the watcher, with why in its log.

  `change_id` is the sequence number, and `Err` once the host has stopped. `is_peek_copy` is as on desktop Linux.
  One short-lived `powershell.exe` per request costs 0.3–1 s, so a single process is required.
- **herdr's copies reach the Windows clipboard** without peek doing anything. herdr in WSL writes them as OSC 52 to
  the terminal (herdr's `should_prefer_osc52`), and WezTerm puts them on the Windows clipboard.
- **System values:**
  - `dark`: Windows' `AppsUseLightTheme`, read by the same PowerShell host (`DARK`), else false.
  - `double_click_ms`: Windows' setting, else 500.
  - `scales` and `dpr`: as on desktop Linux.
- **Opener:** `wslview` when installed, else `explorer.exe`. `wslview` takes a file target as the Linux path, and
  translates it itself. For `explorer.exe` the target is translated with `wslpath -w` first.

### SSH

- **No clipboard watch.** herdr writes its copies as OSC 52 to the user's own terminal, so they land on the user's
  machine, out of peek's reach.
- **Copying text** from the viewer writes OSC 52 to the viewer's pane.
  - Up to 100,000 bytes of base64 (`unix::osc52::MAX_BASE64`). Outer terminals drop a larger OSC 52 silently, so a
    larger copy fails with `too large for OSC 52`, and the toast says so.
  - The builder must check that herdr passes a pane's OSC 52 on to the attached client.
  - If it does not, `copy_text` is `None` over SSH too, and the toast says copying is not available.
  - **Checked (2026-11-29, herdr 0.9.5):** it does.
    - A pane's OSC 52 becomes herdr's own clipboard write (`AppEvent::ClipboardWrite`). The client writes it to its
      terminal as `ESC ] 52 ; c ; <base64> BEL` when it prefers OSC 52 (`SSH_CONNECTION`, `SSH_TTY`, WSL). That was
      seen in a pty, on a named session.
    - At a console the client tries `wl-copy`, `xclip` and `xsel` only with a display (herdr's
      `platform/linux.rs`), so it falls back to OSC 52 too.
    - So SSH and Console keep `copy_text: Osc52`.
- **Opening addresses:** `NotifyOpener` shows them in a herdr notification, as above.

## Releases

Today `.github/workflows/release.yml` runs on `macos-latest`. `scripts/set-version.sh` refuses anything but
Darwin-arm64.

- **`test-linux`** (`ubuntu-latest`): `cargo test`. The release job needs it.
- **`release`** (`macos-latest`): as today. It also hands later jobs whether a release was made, and its tag, for
  example through a semantic-release `successCmd` that writes to `$GITHUB_OUTPUT`.
- **`linux-assets`:** a matrix of `ubuntu-22.04` (x86_64) and `ubuntu-22.04-arm` (aarch64). It runs only after a
  release and:
  - checks out the tag;
  - builds the release binary;
  - uploads `peek-linux-x86_64` and `peek-linux-aarch64`, each with a `.sha256`, through `gh release upload`.

  Building on 22.04 keeps the glibc requirement at 2.35: Ubuntu 22.04, Debian 12 and later.
- **Scripts:** `scripts/set-version.sh` keeps building the macOS asset. The Linux build gets its own script, or a
  platform argument.
- **If a Linux upload fails,** the release stands with what it has, and the job is re-run.
- **`herdr-plugin.toml`:** `platforms = ["macos", "linux"]`.

## Release binaries in `bin/peek` (the user, 2026-11-29)

Rather than make every user install Rust and build, `bin/peek` runs the published binary.

1. **The checkout's own build** (`target/release/peek`) wins when it exists, for development.
2. **Otherwise the release binary** for the plugin's version and platform:
   - the version is `herdr-plugin.toml`'s `version`, which semantic-release writes;
   - the binary is `https://github.com/nyjin/herdr-peek/releases/download/v<version>/peek-<os>-<arch>`, where
     `<os>-<arch>` is `macos-aarch64`, `linux-x86_64` or `linux-aarch64`;
   - its `.sha256` is downloaded too and checked (`shasum -a 256` on macOS, `sha256sum` on Linux);
   - it is kept in a git-ignored folder in the plugin root, one per version, so an update of the plugin fetches the
     matching binary once.
3. **The download** uses `curl`: `bin/peek` is a shell script, and `curl` is on macOS and on nearly every Linux. It
   says what it fetches on one line; the binary is about 4 MB.
4. **When there is no release binary for the platform** (an Intel Mac, for one), or the download or the check fails,
   it says so and how to build in the checkout, and exits non-zero.

## Requirements to state

These go in the README, in English and Korean:

- Linux: a Chromium-family browser, or none (peek downloads `chrome-headless-shell`, about 130 MB, 280 MB
  unpacked).
- On minimal systems, Chrome's libraries (`libnss3` and the like).
- A CJK font (`fonts-noto-cjk`) for Korean and other CJK text.
- WSL: WezTerm or another terminal with Kitty graphics. Windows Terminal will not show the pictures.
- Over SSH: no select to open, no picture copies, and addresses are shown rather than opened.
- `curl`, for `bin/peek` to fetch the release binary.
- How `Access` is read: from the herdr server's environment (see "Detection").

## Testing

Tests at the boundaries, with sources sized to each case (the user's standing rule).

- **Unit tests, run everywhere:**
  - `Access` detection from given facts, `Console` and the SSH-over-WSL case included;
  - the `dpr` fallback by cell height alone, at the boundary between 1.0 and 2.0;
  - `CopyError::NotAvailable` reaching the core's toast;
  - `bin/peek`'s order (the checkout's build, then the kept release binary, then a download), with a fake `curl` on
    `PATH`: a good download, a SHA-256 mismatch, and no binary for the platform;
  - the composition table (`(os, access)` → the implementation each trait gets and what it declares);
  - which Chrome is chosen (the order above);
  - parsing the Chrome for Testing JSON and comparing versions;
  - CDP message framing on the pipe, against a fake;
  - the WSL clipboard helper's protocol, against a fake process;
  - the new `find` on a small page in WKWebView (the existing `mac_*` harness).
- **Integration (`linux_cdp_*`, like `mac_*`):** a real headless Chrome when one is found.
  - Load, eval, a rectangle snapshot at dpr 1 and 2, `find` and `selection`, each on a page of a few dozen lines.
  - Skipped when no Chrome is found.
  - GitHub's `ubuntu-latest` has Chrome installed, so CI runs them. Locally they run in the Docker setup of
    `scripts/test-linux.sh`, with a Chrome added.
- **By hand:**
  - in WSL at the user's home, with a checklist they run, as with the engine trial;
  - on desktop Linux there is no machine yet. A Linux desktop VM on this Mac (UTM or Lima) is the fallback if one is
    needed.

## Done when

The work is done in two steps: what holds before the merge, and what can only be checked after the push that
releases it.

**Before the merge:**

1. **The structure holds.**
   - `tests/layers.rs` covers the new modules and passes.
   - A test fails if `core/`, `services/`, `driver/` or `cli/` names `Access` or `target_os`. Only the composition
     module and the adapters may.
2. **The composition table is tested:** every `(os, access)` pair, with the implementation each trait gets and the
   absent ones.
3. **The boundary tests in "Testing" pass:**
   - `cargo test` on macOS;
   - once on Linux, by the controller (`scripts/test-linux.sh`);
   - the `linux_cdp_*` tests against a real headless Chrome in that container.
4. **A Linux viewer draws in a pty.** The existing pty driver opens a small Markdown file and pages down in the
   Docker container (aarch64), on the release build.
   - Expect: no capture errors;
   - tiles drawn;
   - Chrome downloaded with the progress lines on the first run, and none on the second.
5. **Over SSH and Console in a pty** (`PEEK_ACCESS=ssh`):
   - no watcher starts;
   - a copy writes OSC 52 to the pane;
   - a screenshot is saved, not copied;
   - a link goes to the notification.
6. **macOS is unchanged:** the existing `mac_*` tests pass, and one pty scenario run shows the same events as before.
7. **The docs are current:**
   - this document;
   - the current design doc (`2026-11-15-peek-webkit-viewer-design.md`);
   - `README.md` and `README.ko.md` ("Requirements to state");
   - `CLAUDE.md`'s layout (`cdp/`, `linux/`, `wsl/`, the composition module).
8. **The user's WSL check passes,** on a checklist sent like the engine trial:
   - the Chrome download with its progress (none is installed there);
   - opening a Markdown file by Ctrl+click and by selecting it;
   - scrolling;
   - copying a selection to the Windows clipboard;
   - a screenshot copied as an image;
   - a web address opening in the Windows browser.

**After the push that releases it:**

9. **The GitHub release** carries six assets: `peek-macos-aarch64`, `peek-linux-x86_64` and `peek-linux-aarch64`,
   each with its `.sha256`.
10. **A fresh clone with no `target/`** runs through `bin/peek`, which fetches the release binary and checks it:
    - on macOS;
    - in the Linux container.

## Open decisions

None. Release binaries in `bin/peek` were decided on 2026-11-29 (the section above).

## Left to the builder

- The clipboard crate or tool for X11 and Wayland.
- The HTTP and zip crates for the Chrome download (peek itself, not `bin/peek`, downloads Chrome, so the progress bar
  is its own).
- How the zoom is expressed over CDP, as long as it matches the trait's meaning.
- The exact row-1 and notification wording.
- Whether the composition module is one file or a small folder.
- Small corrections to stale text met on the way, such as `base::platform`'s module comment that still names the
  token store.
