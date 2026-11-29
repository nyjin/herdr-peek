# peek

**English** | [한국어](README.ko.md)

A herdr plugin that shows a file or link, rendered like a web page, in a pane to the right of the pane where you **select** a path or **Ctrl+click** a link. Nothing opens without a selection or a click.

On macOS the system's own WebKit renders the page out of sight; on Linux and in WSL a headless Chrome does (one you have, or one peek downloads). The picture is shown in the herdr pane with Kitty graphics, at the pane's full resolution. No glow, bat, python3 or other CLI tools are needed.

## Opening things

**Select a path**: drag over it or double-click it, in any pane (Claude Code, a shell, a log). herdr copies a mouse selection to the clipboard (`copy_on_select`, on by default); peek watches the clipboard, and when the copied text is shown in a pane of the current tab and names a file, it opens that file beside that pane.

- The text must hold a `/`, a file extension or a `:line`, so a plain word (`peek`, `LICENSE`) never opens anything.
- When the text as selected is no file, up to four characters are dropped from its end, so a Korean particle written right after a path does not get in the way (`kitty.rs:58` followed by one opens line 58). Korean folder and file names open as selected.
- Folders open nothing (yet).
- It cannot see: the same text selected twice in a row (herdr does not copy what the clipboard already holds), a path a program broke over two lines (select the part on one line, such as the file name), a herdr client attached over SSH, or `copy_on_select = false`.
- On Linux the clipboard counts no changes, so peek compares the text: the same text selected twice opens once, even with something else copied in between that held no text.
- Selecting a path only to copy it opens it too, without taking focus. Turn select to open off or on with the herdr action `peek: select to open on/off`.
- The copied text is checked in memory and never stored; `~/.local/state/peek/watch.log` lists only what was opened. The watcher (`peek watch`, one per herdr server) starts with herdr or with the first peek run and stops with the server.

**Ctrl+click a link.** herdr passes a click to a plugin only while you hold **Control** (on macOS too: the mouse reports herdr gets cannot tell Command from a plain click), and only on two kinds of text:

- a web address (`http://`, `https://`) printed as plain text opens in the browser (GitHub PR addresses, Jira and Confluence among them), not in peek;
- a hyperlink (OSC 8) that a program printed, whatever its target: `file:///Users/me/a.md`, `docs/a.md`, `src/app.rs:42`.

A path printed as plain text is not clickable, because herdr does not look for paths in plain text (requested in [herdr discussion #609](https://github.com/herdrdev/herdr/discussions/609)); select it instead. Clicks also need herdr's mouse capture (`ui.mouse_capture`, on by default).

| Opens | Shown as |
|---|---|
| a `.md` / `.markdown` path | rendered markdown (tables, task lists, footnotes, images); `v` switches to the source |
| a source path (`.py` `.java` `.kt` `.ts` `.rs` …); a trailing `:line` jumps to and marks that line | highlighted source with line numbers |
| an image (`.png` `.jpg` `.gif` `.webp` `.svg`) or an `.html` file | the image, or the page with its own styles |

- A shortened path (`docs/a.md`, `…/deep/a.md`, `a.md`) is looked up in four places at once: the pane's working folder, the session scratchpad, the session transcript and the git checkout. One candidate opens directly; several show a numbered list; none gives a herdr notification.
- There is one viewer per pane you select or click in, opened without taking focus. It follows the shown file: when Claude (or you) saves it, the page is redrawn where you were reading.
- Page scripts never run. HTML inside markdown is shown but inert; HTML files keep their stylesheets, scripts stay off. Remote images load. Mermaid and math show as code.

## Keys and the top bar

The top row of the viewer is a bar: the document's name, then `⟳ Reload`, `⌕ Find`, `</> Source` (`◉ View` while the source shows: it switches back and forth), `↗ Browser` and `… More`, which turns the row into `−` 100% `+` `Reset` `⎙ Screenshot` `✕`. After you follow a link to another file, `← Back` comes first, until there is nothing left to go back to. Hovering an item shows its name and key; clicking runs it. In a narrow pane the bar shows the symbols without the words.

`/` or `⌕` opens the find row in place of the bar: a field with the caret in it, `Aa` (match case), `ab` (whole word), `.*` (regular expression), the position (`3/12`), `↑` `↓` and `✕`. While it is open, typing goes into the field, as in an editor: `Enter` or `↓` goes to the next match, `Shift-Enter` or `↑` to the previous one, `Esc` or `✕` closes it, PgUp/PgDn and the wheel still scroll. `Alt-c`, `Alt-w` and `Alt-r` switch the options; whole word and regular expression exclude each other (turning one on turns the other off), match case goes with either.

| Key | Does |
|---|---|
| `j` `k` ↑ ↓, the wheel | scroll a few lines |
| `space` `b` PgDn PgUp | scroll a screen |
| `g` `G` | top, bottom |
| `/` | find (above) |
| `r` | reload |
| `v` | rendered ↔ source |
| `+` `-` `0` | zoom in, out, reset (50-200 %, remembered) |
| `s` | screenshot of the screen, also copied to the clipboard where pictures can be copied (not over SSH); a toast at the bottom says where it was saved |
| `o` | open in the browser (the document as a page with its images) |
| a click on a link | on release: a local file opens here, a web address in the browser, `#anchor` scrolls |
| `h` Backspace | back |
| `q` | close the viewer |

Every command is also a herdr action (`peek: reload`, `peek: zoom in` …), usable from the Claude pane too. To bind one to a key, add this to `~/.config/herdr/config.toml` (the format passes `herdr config check`):

```toml
[[keys.command]]
key = "prefix+v"
type = "plugin_action"
command = "nyjin.peek:toggle-view"
```

### Select and copy

- **Drag** over the page to select text, or **double-click** a word (Korean words too). **Letting go copies** the text as the page shows it; in the source view, the file's lines without line numbers. A toast at the bottom says "Copied to clipboard", or `✕ Copying is not available here` where no clipboard can be reached.
- The selection is drawn in herdr's own selection colour and stays until **`Esc`**, a click, or another page; zoom and resizing the pane keep it.
- **Hovering a link** shows where it goes on the bottom row; clicking that row follows it. A click follows a link when you let go, so a drag that starts on a link selects instead of opening it.
- Text copied in the viewer never opens anything through select to open.

## Colours and fonts

Pages take the terminal's colours: background, text, links and find marks, and source highlighting in its 16 colours (peek asks the terminal; herdr answers with the outer terminal's). Under Ghostty, code and source text use Ghostty's `font-family`; body text keeps peek's font. Both are read when the viewer starts and when you press `r` (Reload): after changing the terminal's theme or the system appearance, press `r`. When the terminal does not answer, pages use Catppuccin Mocha or Latte.

## From earlier versions

Up to 0.6.x, peek fetched GitHub PRs through the GitHub API and showed them in the viewer; it needed a token (`peek auth github`) and kept fetched pages in a cache. PR addresses now open in the browser like any other web address, and `peek auth` is gone. peek no longer reads or writes the token or the cache; remove what an earlier version left:

```sh
while security delete-generic-password -s peek >/dev/null 2>&1; do :; done   # every token it stored in the Keychain
rm -rf ~/.cache/peek/links                 # the fetched pages
```

## Where things go

```
/tmp/peek-<uid>/<project>/<session>/      private (0700); <session> is the Claude session of the pane, or pane-<id>
  screenshots/<YYYYMMDD-HHMMSS>-<document>[-L<line>].png
  browser/<document>.html                 the page handed to the browser
  pages/                                  pages the viewer loads
  viewer.log                              timings and errors of the last viewer run
~/.local/state/peek/                      what each viewer shows, the zoom, the select-to-open switch, watch.log
~/.cache/peek/chrome/                     Linux: peek's own chrome-headless-shell, and skip.json
<plugin folder>/.release/<version>/peek   the release binary bin/peek fetched
```

`/tmp` may be emptied on restart: copy screenshots you want to keep.

## Install / remove

```sh
git clone https://github.com/nyjin/herdr-peek && cd herdr-peek
herdr plugin link "$PWD"                    # install
herdr plugin uninstall nyjin.peek           # remove
```

- **No Rust needed.** herdr runs `bin/peek`, which runs the release binary for the plugin's version and your platform. The first run downloads `peek-<os>-<arch>` from the GitHub release `v<version>` with `curl` (about 7 MB), checks it against its `.sha256`, and keeps it in `.release/<version>/` in the plugin folder. After an update of the plugin, the new version is fetched once and the old one removed.
- A release's Linux binaries are uploaded a few minutes after the release itself. Until they are, a Linux run of the new version runs the binary kept before, with a one-line notice.
- **To build it yourself:** `cargo build --release` in the checkout (a Rust toolchain). A build in the checkout (`target/release/peek`) always wins over a release binary.

**Platforms:** macOS on Apple silicon; Linux on x86_64 and aarch64 with glibc 2.35 or later (Ubuntu 22.04, Debian 12 and later), WSL2 included. herdr 0.9.3 or later, in a terminal with Kitty graphics (Ghostty, WezTerm, kitty); pictures in panes need herdr's standard Kitty graphics, which herdr 0.9.5 turns on by default. `curl`, for the download.

Releases (`vX.Y.Z`, made on every merge to `main`) carry `peek-macos-aarch64`, `peek-linux-x86_64` and `peek-linux-aarch64`, each with its `.sha256`.

## On Linux and in WSL

- **Chrome renders the pages.** peek uses `$PEEK_CHROME`, else a Chromium-family browser on `PATH` (Chrome, Chromium, Edge, Brave), started headless with a profile of peek's own: your browser's profile and windows are untouched.
- **With none installed,** the first viewer downloads peek's own `chrome-headless-shell` from Chrome for Testing (about 130 MB, 280 MB unpacked) into `~/.cache/peek/chrome` (`$XDG_CACHE_HOME/peek/chrome` when that is set), showing its progress in the pane. A background check keeps it up to date.
- **`peek chrome`** says which Chrome peek would use, and downloads one when there is none.
- **A browser that does not answer** is skipped for seven days. `peek chrome` tries it again and forgets the skip when it answers; deleting `~/.cache/peek/chrome/skip.json` forgets every skip.
- **Minimal systems:** Chrome needs libraries such as `libnss3`. peek names the missing ones and the `apt-get` line that installs them.
- **Korean and other CJK text** need a CJK font: `fonts-noto-cjk`.
- **WSL:** use WezTerm, or another terminal with Kitty graphics. Windows Terminal does not show the pictures. The clipboard, the dark setting and the browser are Windows': peek talks to one `powershell.exe`, and opens addresses with `wslview` (or `explorer.exe`). A WSL viewer's first picture waits a moment while PowerShell starts; a copy waits longer only right after Windows slept, while PowerShell starts again.
- **The X11 and Wayland clipboard:**
  - A copy made in the viewer lives while the viewer runs, unless a clipboard manager keeps it.
  - Wayland needs a compositor with the data-control protocol; without it, peek uses XWayland.
- **Chrome's profile folders** (`peek-chrome-<pid>`) are in `$XDG_RUNTIME_DIR`, else `/tmp`. Each viewer removes those of viewers that have ended, so the last one stays until another viewer starts.

## Over SSH or at a console

When the herdr server runs over SSH, or on a Linux machine without a display, the clipboard and the browser of that machine are not yours:

- **No select to open.** Its action says it is not available here.
- **Copying text** goes to your own terminal as OSC 52, up to about 75 KB of text (100,000 bytes of base64). A larger copy fails: the toast says `✕ Copy failed: too large for OSC 52`.
- **Screenshots** are saved, not copied.
- **Web addresses** are shown in a herdr notification, for you to open on your machine.

Which of these applies is read from the herdr server's environment when it starts: a server started at the desktop and attached later over SSH still counts as local. `PEEK_ACCESS=local|wsl|ssh|console` overrides it.

peek lived in [nyjin/herdr-skills](https://github.com/nyjin/herdr-skills) until 2026-11-17 (its versions there went up to 0.6.0; releases here start again at 0.1.0). Up to 0.3.0 there the plugin was called glow-preview (`nyjin.glow-preview`). If you installed it, remove it with `herdr plugin uninstall nyjin.glow-preview`, then install peek.

## Layout

- `src/`: one crate in layers, each importing only its own layer or lower ones (`tests/layers.rs` checks it): `base/` (data types, pure helpers, the platform traits), `services/` (pages, themes, page scripts, path resolution, select to open, state, herdr calls), `core/` (the viewer's state and rules, tested without a platform), and the entry points: `main.rs` (arguments only), `compose/` (the one place that picks the adapters, by OS and access), `cli/` and `driver/` (the viewer's loop). Adapters implement the platform traits: `unix/` (terminal, shared memory, locks, OSC 52), `portable/` (file watch, opening in the browser, a main loop), `cdp/` (headless Chrome over a pipe), `linux/` (desktop settings, the X11 and Wayland clipboard) and `wsl/` (the Windows clipboard, settings and browser through PowerShell) build and test anywhere; `mac/` (WebKit view, main loop, clipboard) needs macOS.
- `bin/peek`: runs the checkout's build, else the release binary (above).
- Releases: `.releaserc.json`, `.github/workflows/release.yml`, `scripts/set-version.sh` and `scripts/build-linux.sh` (`CLAUDE.md`, "Releases").
- `scripts/test-linux.sh`: `cargo test` in a Linux container.
- `tests/`: `cargo test`, which also checks that the repository is English outside `*.ko.md` files and tests.
- `evals/`: the rendering spike and the measured results (`evals/results.md`); screenshots stay local.
- Design: `docs/superpowers/specs/2026-11-15-peek-webkit-viewer-design.md`, and for Linux, WSL and SSH `docs/superpowers/specs/2026-11-28-peek-linux-support-design.md`.
