# peek

**English** | [한국어](README.ko.md)

Select a path in any herdr pane, and peek shows the file beside it, rendered like a web page. Markdown with its
tables and images, source code highlighted at the line you pointed to, images and HTML pages: drawn in the pane with
Kitty graphics, at the pane's full resolution.

![Selecting a path an agent printed opens the rendered file in a pane beside it](assets/readme/select-to-open.gif)

peek never edits your files, never runs a page's scripts, and never stores what it reads from the clipboard.

## Read a file without leaving the conversation

Coding agents print paths all day: "I wrote the guide in `docs/getting-started.md`", "the fix is at
`app/server.py:35`". Reading one means leaving the conversation: opening an editor, `cat`-ing raw Markdown, or
finding the file in a tree.

With peek you select the path where the agent printed it. The file opens beside the conversation, rendered, and stays
current while the agent keeps editing it. macOS's own WebKit renders the page (a headless Chrome on Linux), so peek
needs no glow, bat or Python.

## Features

- **Select to open.** Drag over a path or double-click it in any pane: Claude Code, a shell, a log. No key to press.
- **Ctrl+click a link.** A hyperlink a program printed opens in peek; a web address opens in your browser.
- **Rendered pages.** Markdown with tables, task lists, footnotes and images; source code with highlighting and
  line numbers; images and HTML files.
- **Jumps to the line.** `app/server.py:35` opens at line 35 and marks it.
- **Follows the file.** When the file is saved, the page is redrawn where you were reading.
- **Find, source and zoom.** `/` finds, with match case, whole word and regular expressions; `v` shows the source;
  zoom goes from 50 to 200 %.
- **Links inside the page.** A link to a local file opens in the same viewer, and `← Back` returns.
- **Copy and screenshots.** Select text on the page to copy it; `s` saves a screenshot and copies it.
- **Your terminal's colours.** Pages take the terminal's background, text and link colours.
- **macOS, Linux and WSL2**, and over SSH with fewer features (see [Supported platforms](#supported-platforms)).

## Supported platforms

### Operating systems and how you connect

What peek can do depends on the machine the herdr server runs on, and on whether you sit at that machine.

| | macOS | Linux desktop | WSL2 on Windows | Over SSH, or Linux without a display |
|---|---|---|---|---|
| Machines | Apple silicon | x86_64, aarch64; glibc 2.35 or later (Ubuntu 22.04, Debian 12 and later) | x86_64, aarch64 | any of the left |
| Pages drawn by | the system's WebKit | headless Chrome | headless Chrome | WebKit on a Mac, headless Chrome on Linux |
| Select to open | yes | yes (X11; Wayland with data-control, else XWayland) | yes (the Windows clipboard) | no |
| Copying text | yes | yes | yes, to the Windows clipboard | yes, through OSC 52 to your own terminal (up to about 75 KB) |
| Copying a screenshot | yes | yes | yes, to the Windows clipboard | no: it is saved to a file |
| Web addresses open in | your browser | your browser (`xdg-open`) | the Windows browser (`wslview`, else `explorer.exe`) | a herdr notification, to open on your machine |
| Checked on | macOS 15, in daily use | Debian 12 in a container (X11 on Xvfb) | Ubuntu 26.04 on Windows, WezTerm nightly | macOS and Debian 12 |

Which column applies is read from the herdr server's environment when it starts. A server started at the desktop and
attached to later over SSH still counts as local: copies go to the desktop's clipboard. `PEEK_ACCESS=local|wsl|ssh|console`
overrides the detection.

### herdr and terminals

peek is a plugin for herdr's terminal client, `herdr` 0.9.3 or later. It is not a mod for the herdr desktop app.

Pictures reach your screen through the terminal that shows herdr, so that terminal needs Kitty graphics, and herdr its
standard Kitty graphics (on by default since herdr 0.9.5):

| Terminal | Shows peek's pages |
|---|---|
| Ghostty | yes, in daily use; code takes Ghostty's `font-family` |
| WezTerm | yes, with a nightly build and `enable_kitty_graphics = true` (see [Limitations](#limitations)) |
| kitty | expected (it has Kitty graphics); not checked yet |
| Windows Terminal, Terminal.app | no: they have no Kitty graphics |

### Also needed

- `curl`, which downloads peek's binary on the first run.
- On Linux, a Chromium-family browser, or none: peek then downloads its own (see [Linux and WSL](#linux-and-wsl)).

## Install, update, remove

```sh
git clone https://github.com/nyjin/herdr-peek && cd herdr-peek
herdr plugin link "$PWD"
```

- **No Rust needed.** The first run downloads the binary for your platform (about 7 MB) from the GitHub release of
  the plugin's version, checks it against its `.sha256`, and keeps it in `.release/<version>/` in the plugin folder.
- **Update** with `git pull` in the checkout. The next run fetches the new version's binary once and removes the old
  one. A release's Linux binaries arrive a few minutes after the release; until then the kept older binary runs, with
  a one-line notice.
- **Remove** with `herdr plugin uninstall nyjin.peek`, then delete the checkout. What peek leaves elsewhere is in
  [Files peek writes](#files-peek-writes).
- **Build it yourself** with `cargo build --release` in the checkout. A build in the checkout always wins over a
  release binary.

## Quick start

1. Get a path on screen: ask your agent to write a document, or run `ls docs/*.md` in a shell pane.
2. Drag over the path, or double-click it. peek opens the file in a pane to the right, without taking focus.
3. Scroll with the wheel or `j` and `k`, find with `/`, switch to the source with `v`.
4. Press `q` to close the viewer.

## Opening files

### Select a path

Drag over a path or double-click it, in any pane of the current tab. It opens beside the pane you selected it in.

- The text must hold a `/`, a file extension or a `:line`, so selecting a plain word (`peek`, `LICENSE`) opens
  nothing.
- A shortened path (`docs/a.md`, `…/deep/a.md`, `a.md`) is looked up in the pane's working folder, the git checkout,
  and the Claude session's scratchpad and transcript. One match opens; several show a numbered list; none gives a
  herdr notification.
- A Korean particle written right after a path is ignored, so `kitty.rs:58` followed by one opens line 58. Korean
  folder and file names open as selected.
- Turn it off or on with the herdr action `peek: select to open on/off`.

### Why selecting works through the clipboard

herdr does not make paths printed as plain text clickable, and it tells plugins nothing when you select text. What
it does do is copy every mouse selection to the system clipboard (`copy_on_select`, on by default). peek uses that
copy as its signal: when the copied text is on the screen of a pane in the current tab and names a file, peek opens
it beside that pane.

So nothing changes in what agents print, nothing sits between herdr and your shell, and selecting is all it takes.
It also has these consequences:

- Selecting a path only to copy it opens it too, without taking focus. Turn select to open off when that gets in the
  way.
- The same text selected twice in a row opens once: herdr does not copy what the clipboard already holds.
- A path a program broke over two lines opens only from its part on one line, such as the file name.
- It needs `copy_on_select` on. A herdr client attached over SSH copies to its own machine's clipboard, which peek
  cannot see.

The copied text is checked in memory and never stored. `~/.local/state/peek/watch.log` lists only what was opened.
Clickable paths in plain text are requested in [herdr discussion #609](https://github.com/herdrdev/herdr/discussions/609).

### Ctrl+click a link

![Ctrl+clicking a file:line hyperlink opens the source at that line](assets/readme/ctrl-click.gif)

herdr passes a click to a plugin only while you hold **Control** (on macOS too), and only on two kinds of text:

- a hyperlink (OSC 8, a terminal hyperlink) that a program printed, whatever its target: `file:///Users/me/a.md`, `docs/a.md`,
  `src/app.rs:42`. It opens in peek.
- a web address (`http://`, `https://`) printed as plain text. It opens in your browser, GitHub pull requests, Jira
  and Confluence included.

A path printed as plain text is not clickable: select it instead. Clicks also need herdr's mouse capture
(`ui.mouse_capture`, on by default).

### What gets shown

| Opens | Shown as |
|---|---|
| a `.md` or `.markdown` file | rendered Markdown: tables, task lists, footnotes, images; `v` shows the source |
| a source file (`.py` `.ts` `.rs` `.java` `.kt` `.go` …); a trailing `:line` marks that line | highlighted source with line numbers |
| an image (`.png` `.jpg` `.gif` `.webp` `.svg`) or an `.html` file | the image, or the page with its own styles |

- There is one viewer per pane you select or click in.
- Page scripts never run. HTML inside Markdown is shown but inert; HTML files keep their stylesheets with scripts
  off. Remote images load. Mermaid and math show as code.

## Reading in the viewer

### It follows the file

![The agent saves the file and the page shows the new section](assets/readme/follows-saves.gif)

When the shown file is saved, by your agent or by you, the page is drawn again where you were reading.

### Find and the source view

![Finding a word, stepping through matches, then switching to the source](assets/readme/find-and-source.gif)

`/` opens the find row: type, then `Enter` or `↓` for the next match, `Shift-Enter` or `↑` for the previous one, and
`Esc` to close it. `Alt-c` matches case, `Alt-w` whole words and `Alt-r` regular expressions. `v` switches between
the rendered page and the source.

### Links inside the page

![Following a link to another document, then going back](assets/readme/links-and-back.gif)

Hovering a link shows where it goes on the bottom row. A local file opens in the same viewer, a web address in your
browser, and an `#anchor` scrolls. `← Back` (or `h`) returns.

### Copy and screenshots

![Selecting text copies it; s saves a screenshot and copies it](assets/readme/copy-and-screenshot.gif)

Drag over the page, or double-click a word, and letting go copies the text as the page shows it (in the source view,
the file's lines without line numbers). `s` saves a screenshot of the pane and copies it as a picture. The selection
stays until `Esc`, a click or another page.

### The top bar and keys

![Hovering the top bar shows each item's name; More holds zoom and the screenshot](assets/readme/top-bar.gif)

The top row holds the document's name, `⟳ Reload`, `⌕ Find`, `</> Source`, `↗ Browser` and `… More` (zoom, the
screenshot, close). Hovering an item shows its name and key. In a narrow pane the bar shows the symbols only.

| Key | Does |
|---|---|
| `j` `k` `↑` `↓`, the wheel | scroll a few lines |
| `space` `b` `PgDn` `PgUp` | scroll a screen |
| `g` `G` | top, bottom |
| `/` | find |
| `v` | rendered ↔ source |
| `r` | reload |
| `+` `-` `0` | zoom in, out, reset (50–200 %, remembered) |
| `s` | screenshot, saved and copied |
| `o` | open the document in the browser |
| `h` `Backspace` | back |
| `q` | close the viewer |

Every command is also a herdr action (`peek: reload`, `peek: zoom in` …). To bind one to a key, add this to
`~/.config/herdr/config.toml`:

```toml
[[keys.command]]
key = "prefix+v"
type = "plugin_action"
command = "nyjin.peek:toggle-view"
```

## Colours and fonts

Pages take the terminal's colours: background, text, links, find marks, and source highlighting in its 16 colours.
Under Ghostty, code uses Ghostty's `font-family`. After changing the terminal's theme or the system appearance, press
`r`. When the terminal does not answer, pages use Catppuccin Mocha or Latte.

## Linux and WSL

- **Chrome renders the pages.** peek uses `$PEEK_CHROME`, else a Chromium-family browser on `PATH` (Chrome, Chromium,
  Edge, Brave), started headless with a profile of its own: your browser's profile and windows are untouched.
- **With no browser installed,** the first viewer downloads `chrome-headless-shell` from Chrome for Testing (about
  130 MB, 280 MB unpacked) into `~/.cache/peek/chrome`, with a progress bar in the pane, and keeps it up to date.
  `peek chrome` says which Chrome peek uses, and downloads one when there is none.
- **Minimal systems:** when Chrome lacks libraries such as `libnss3`, peek names them with the `apt-get` line that
  installs them. Korean, Chinese and Japanese text need a CJK font: `fonts-noto-cjk`.
- **WSL:** use a terminal with Kitty graphics (see [herdr and terminals](#herdr-and-terminals)). The
  clipboard and the browser are Windows'. Windows' dark mode applies when the terminal does not report its
  background colour.
- **X11 and Wayland:** a copy made in the viewer lives while the viewer runs, unless a clipboard manager keeps it.
  Wayland needs a compositor with the data-control protocol; without it, peek uses XWayland.

## Limitations

- Folders open nothing yet.
- Mermaid diagrams and math show as code.
- Select to open has the limits in [Why selecting works through the clipboard](#why-selecting-works-through-the-clipboard).
- A browser that does not answer is skipped for seven days; `peek chrome` tries it again.
- `/tmp` may be emptied on restart: copy the screenshots you want to keep.
- WezTerm shows the pages only in a nightly build (20261129 checked) with `enable_kitty_graphics = true` in
  `~/.wezterm.lua`, which is off by default. The 20240203 release shows an empty pane.

## Troubleshooting

Start with the logs: `viewer.log` in `/tmp/peek-<uid>/<project>/<session>/` for the viewer, and
`~/.local/state/peek/watch.log` for select to open.

<details>
<summary><b>Selecting a path opens nothing</b></summary>

- The path must be on the screen of a pane in the current tab, and hold a `/`, an extension or a `:line`.
- `copy_on_select` must be on in herdr's config, and select to open on (the action `peek: select to open on/off`
  says which).
- `watch.log` shows whether the watcher runs and what it opened. Over SSH select to open is not available.
</details>

<details>
<summary><b>The viewer opens but shows no picture</b></summary>

Check that your terminal shows them in [herdr and terminals](#herdr-and-terminals).
</details>

<details>
<summary><b>On Linux, the viewer says Chrome could not start</b></summary>

Run `peek chrome`: it names the browser peek tries, the libraries it misses with the `apt-get` line that installs
them, and downloads one when there is none.
</details>

<details>
<summary><b>On WSL, a web address opens nothing</b></summary>

peek opens web addresses with `wslview`, else `explorer.exe`, so WSL's Windows interop must work: `explorer.exe .`
in a WSL shell opens a Windows folder window.

Programs other than peek that open addresses with `xdg-open` (herdr itself, for example) find none in WSL, and
Ubuntu 26.04 has no `wslu` package. A small script hands their addresses to Windows; start herdr again after adding
it:

```sh
mkdir -p ~/.local/bin
printf '#!/bin/sh\nexec explorer.exe "$1"\n' > ~/.local/bin/xdg-open
chmod +x ~/.local/bin/xdg-open
```

`~/.local/bin` must be on herdr's `PATH`.
</details>

## Files peek writes

```text
/tmp/peek-<uid>/<project>/<session>/      private (0700); <session> is the pane's Claude session, or pane-<id>
  screenshots/<time>-<document>.png       screenshots
  browser/, pages/                        the pages handed to the browser and loaded by the viewer
  viewer.log                              timings and errors of the last viewer run
~/.local/state/peek/                      what each viewer shows, the zoom, the select-to-open switch, watch.log
~/.cache/peek/chrome/                     Linux: peek's own chrome-headless-shell
<plugin folder>/.release/<version>/peek   the release binary
```

## Roadmap

- **Web pages inside peek.** Today a web address opens in your browser. Showing it in the viewer, as a local file is
  shown, is being considered.

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md).

## License

[Apache License 2.0](LICENSE)
