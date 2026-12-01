# peek

**English** | [한국어](README.ko.md)

[![Release](https://img.shields.io/github/v/release/nyjin/herdr-peek)](https://github.com/nyjin/herdr-peek/releases/latest)
[![CI](https://github.com/nyjin/herdr-peek/actions/workflows/release.yml/badge.svg)](https://github.com/nyjin/herdr-peek/actions/workflows/release.yml)
[![License](https://img.shields.io/github/license/nyjin/herdr-peek)](LICENSE)

Select a path in any herdr pane, and peek shows the file beside it, rendered like a web page. Markdown with its
tables and images, source code highlighted at the line you pointed to, images and HTML pages: drawn in the pane with
Kitty graphics, at the pane's full resolution.

When your coding agent prints a path, you read the file there, beside the conversation, and the page follows the
agent's edits. macOS's own WebKit renders it (a headless Chrome on Linux), so peek needs no glow, bat or Python.

![Selecting a path an agent printed opens the rendered file in a pane beside it](assets/readme/select-to-open.gif)

peek never edits your files, never runs a page's scripts, and never stores what it reads from the clipboard. A copy a
password manager marks as secret is skipped without being read: on macOS, peek follows the
[nspasteboard.org](https://nspasteboard.org/) conventions for programs that read the clipboard (see
[What peek does with the clipboard](#what-peek-does-with-the-clipboard)).

## Features

- **Select to open.** Drag over a path or double-click it in any pane: Claude Code, a shell, a log. No key to press.
- **Open a path on screen.** `prefix+f` lists the paths in the focused pane; pick one to open it. It reads the pane,
  never the clipboard.
- **Settings in one place.** `peek: settings` turns select to open off and on and lists the diagram renderers.
- **Ctrl+click a link.** A hyperlink a program printed opens in peek; a web address opens in your browser.
- **Rendered pages.** Markdown with tables, task lists, footnotes and images; source code with highlighting and
  line numbers; images and HTML files.
- **Jumps to the line.** `app/server.py:35` opens at line 35 and marks it.
- **Follows the file.** When the file is saved, the page is redrawn where you were reading.
- **Find, source and zoom.** `/` finds, with match case, whole word and regular expressions; `v` shows the source;
  zoom goes from 50 to 200 %.
- **Links inside the page.** A link to a local file opens in the same viewer, and `← Back` returns.
- **Copy and screenshots.** Select text on the page to copy it; `s` saves a screenshot and copies it.
- **Diagrams and math.** Mermaid, Graphviz, D2 and math blocks draw in the page once you turn their renderer on
  (see [Diagrams and math](#diagrams-and-math)).
- **Your terminal's colours.** Pages take the terminal's background, text and link colours.
- **macOS, Linux and WSL2**, and over SSH with fewer features (see [Supported platforms](#supported-platforms)).

## Supported platforms

### Operating systems and how you connect

What peek can do depends on the machine the herdr server runs on, and on whether you sit at that machine.

| | macOS | Linux desktop | WSL2 on Windows | Over SSH, or Linux without a display |
|---|---|---|---|---|
| Machines | Apple silicon | x86_64, aarch64; glibc 2.35 or later (Ubuntu 22.04, Debian 12 and later) | x86_64, aarch64 | any of the left |
| Pages drawn by | the system's WebKit | headless Chrome | headless Chrome | WebKit on a Mac, headless Chrome on Linux |
| Select to open | yes | yes (X11; Wayland with data-control, else XWayland if the compositor announces copies) | yes (the Windows clipboard) | no |
| Open a path on screen | yes | yes | yes | yes |
| Copying text | yes | yes | yes, to the Windows clipboard | yes, through OSC 52 to your own terminal (up to about 75 KB) |
| Copying a screenshot | yes | yes | yes, to the Windows clipboard | no: it is saved to a file |
| Web addresses open in | your browser | your browser (`xdg-open`) | the Windows browser (`wslview`, else `explorer.exe`) | a herdr notification, to open on your machine |
| Checked on | macOS 15, in daily use | Debian 12 in a container (X11 on Xvfb, Wayland on a headless sway) | Ubuntu 26.04 on Windows, WezTerm nightly | macOS and Debian 12 |

Which column applies is read from the herdr server's environment when it starts. A server started at the desktop and
attached to later over SSH still counts as local: copies go to the desktop's clipboard. `PEEK_ACCESS=local|wsl|ssh|console`
overrides the detection.

### herdr and terminals

peek is a plugin for herdr's terminal client, `herdr` 0.9.3 or later. It is not a mod for the herdr desktop app.

Pictures reach your screen through the terminal that shows herdr, so that terminal needs Kitty graphics, and herdr its
standard Kitty graphics (on by default since herdr 0.9.5):

| Terminal | Shows peek's pages |
|---|---|
| Ghostty | yes, in daily use |
| WezTerm | yes, with a nightly build and `enable_kitty_graphics = true` (see [Limitations](#limitations)) |
| kitty | expected (it has Kitty graphics); not checked yet |
| Windows Terminal, Terminal.app | no: they have no Kitty graphics |

## Install, update, remove

```sh
herdr plugin install nyjin/herdr-peek
```

- **No Rust needed.** The first run downloads the binary for your platform (about 7 MB) with `curl` from the GitHub
  release of the plugin's version, and checks it against its `.sha256`.
- **First run.** The first time you switch panes after installing, peek opens [`peek: settings`](#settings) once. It
  says what select to open reads, and peek adds `prefix+f` for [Open a path on screen](#open-a-path-on-screen). Select
  to open starts then; it reads nothing before.
- **No restart needed,** to install or to update: the new version takes over at the next pane switch. A select-to-open
  process of 0.8.2 or earlier keeps running until herdr restarts.
- **Every herdr session** gets the plugin: herdr registers plugins once per user.
- **Update** with `herdr plugin update nyjin.peek`.
- **Remove** with `herdr plugin uninstall nyjin.peek`. What peek leaves elsewhere is in
  [Files peek writes](#files-peek-writes).

## Quick start

1. After installing, switch to another pane once. `peek: settings` opens: read it, then press `q`.
2. Get a path on screen: ask your agent to write a document, or run `ls docs/*.md` in a shell pane.
3. Drag over the path, or double-click it. peek opens the file in a pane to the right, without taking focus. Or press
   `prefix+f` and pick it from the list.
4. Scroll with the wheel or `j` and `k`, find with `/`, switch to the source with `v`.
5. Press `q` to close the viewer.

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
- Turn it off or on in [`peek: settings`](#settings), or with the herdr action `peek: select to open on/off`. While it
  is off, peek does not look at the clipboard at all.

### Why selecting works through the clipboard

herdr does not make paths printed as plain text clickable, and it tells plugins nothing when you select text: it has
no selection event, and no event for its own copies. What it does do is copy every mouse selection to the system
clipboard (`copy_on_select`, on by default). peek watches the clipboard for that copy: when the copied text is on the
screen of a pane in the current tab and names a file, peek opens it beside that pane.

So nothing changes in what agents print, nothing sits between herdr and your shell, and selecting is all it takes.
The price is that the clipboard does not say which program copied: peek sees every copy, not only herdr's. How it
handles them is in the next section. If herdr comes to announce its own copies to plugins, peek will use that instead
and stop watching the clipboard.

It also has these consequences:

- Selecting a path only to copy it opens it too, without taking focus. Turn select to open off when that gets in the
  way.
- The same text selected twice in a row opens once: herdr does not copy what the clipboard already holds.
- A path a program broke over two lines opens only from its part on one line, such as the file name.
- It needs `copy_on_select` on. A herdr client attached over SSH copies to its own machine's clipboard, which peek
  cannot see.

### What peek does with the clipboard

peek never stores what it reads from the clipboard, skips the copies programs mark as secret without reading them,
and does not look at the clipboard at all while select to open is off.

**How a copy is handled.** The watcher, one per herdr server, goes through these steps, and the first that stops ends
the look:

1. **It may look.** While select to open is off, or before [`peek: settings`](#settings) has been shown once after
   installing, it stops here and asks the clipboard nothing at all. Turning select to open on does not open what was
   copied meanwhile.
2. **Something changed.** Every 150 ms it looks at the clipboard's change counter: the pasteboard's change count on
   macOS, the clipboard sequence number in WSL. On Linux, X11 (XFixes) or Wayland (data-control) announce each new
   copy instead. None of these reads what was copied.
3. **The copy is not marked.** It reads the copy's type names, not its content. A copy carrying one of the marks
   below is skipped: its text is never read.
4. **The copy is not peek's own.** A copy made in peek's viewer is skipped.
5. **It reads the text,** then looks at the change counter and the type names again. If another copy landed, or a
   mark appeared, while it read, the text is dropped unused.
6. **It compares, in memory.** The text is checked against the screens of the panes in the current tab. A file opens
   only when the text is a path shown in one of them. Then the text is dropped: nothing is written to disk, and
   `~/.local/state/peek/watch.log` records only what was opened and errors.

**Protected copies.** A program that copies a secret can mark the copy so that programs watching the clipboard leave
it alone. On macOS the marks follow the [nspasteboard.org](https://nspasteboard.org/) conventions, which clipboard
history apps such as Maccy and Alfred honor; Windows and Linux have their own. peek checks for these at step 3, by
type name, before it reads anything:

| System | Mark | What it says | peek |
|---|---|---|---|
| macOS | `org.nspasteboard.ConcealedType` | the copy holds confidential data, such as a password | skips it unread |
| macOS | `org.nspasteboard.TransientType` | the copy is there for a moment only (a program pasting through the clipboard, which it then puts back) | skips it unread |
| macOS | `org.nspasteboard.AutoGeneratedType` | a program put the copy there by itself; you did not copy it | skips it unread |
| macOS | `com.agilebits.onepassword`, `com.typeit4me.clipping`, `de.petermaurer.TransientPasteboardType`, `Pasteboard generator type`, `net.antelle.keeweb` | older apps' own marks for the same, which Maccy also skips | skips it unread |
| macOS | `com.apple.is-remote-clipboard` | the copy came from another of your devices (Universal Clipboard) | skips it unread: it is never a herdr selection |
| Windows (WSL) | `ExcludeClipboardContentFromMonitorProcessing` | Windows' format telling clipboard monitors not to process the copy | skips it unread |
| Linux | `x-kde-passwordManagerHint` | KDE's convention for password managers; KeePassXC sets it | skips it unread; its value is not read either |

This works only when the program that copies marks its copies, as password managers do. A copy without a mark, from
any program, is read at step 5 and compared in memory at step 6; text that is not a path on a pane's screen opens
nothing and is dropped.

### Open a path on screen

Press `prefix+f`, or run the herdr action `peek: open a path on screen`. peek reads the focused pane and lists the
paths on it that name a file, by the rules selecting follows: the newest output first, up to 20.

- One path opens beside the pane at once. Several show a numbered list: a digit or Enter opens one, `q` closes. None
  gives a herdr notification.
- It reads the pane, never the clipboard, so it also works over SSH and at a console.
- peek adds `prefix+f` to herdr's `config.toml` once, the first time it runs after installing. When the key is
  already bound, by you or by herdr, it adds nothing.

<details>
<summary>The entry peek adds, and how to change it</summary>

peek appends this to herdr's `config.toml` (`$HERDR_CONFIG_PATH`, else `$XDG_CONFIG_HOME/herdr/config.toml`, else
`~/.config/herdr/config.toml`) and has herdr reload it; the rest of the file stays as it was:

```toml
# added by peek
[[keys.command]]
key = "prefix+f"
type = "plugin_action"
command = "nyjin.peek.open-path"
description = "peek: open a path on screen"
```

- To change the key, edit that entry; to drop it, delete it. peek never adds it again.
- When `prefix+f` was taken, or the action already had a key, [`peek: settings`](#settings) shows the key it has, or
  "no key"; bind one the same way.
- A client attached with `herdr --remote` uses its own machine's key bindings, so add the same entry to the
  `config.toml` on that machine.

</details>

### Ctrl+click a link

![Ctrl+clicking a file:line hyperlink opens the source at that line](assets/readme/ctrl-click.gif)

herdr passes a click to a plugin only while you hold **Control** (on macOS too), and only on two kinds of text:

- a hyperlink (OSC 8, a terminal hyperlink) that a program printed, whatever its target: `file:///Users/me/a.md`, `docs/a.md`,
  `src/app.rs:42`. It opens in peek.
- a web address (`http://`, `https://`) printed as plain text. It opens in your browser.

A path printed as plain text is not clickable: select it instead.

### What gets shown

| Opens | Shown as |
|---|---|
| a `.md` or `.markdown` file | rendered Markdown: tables, task lists, footnotes, images; `v` shows the source |
| a source file (`.py` `.ts` `.rs` `.java` `.kt` `.go` …); a trailing `:line` marks that line | highlighted source with line numbers |
| an image (`.png` `.jpg` `.gif` `.webp` `.svg`) or an `.html` file | the image, or the page with its own styles |
| a diagram file (`.mmd` `.dot` `.d2`) | the drawing, once its renderer is on; `v` shows the text |

- There is one viewer per pane you select or click in.
- Page scripts never run. HTML inside Markdown is shown but inert; HTML files keep their stylesheets with scripts
  off. Remote images load. Diagrams and math draw once their renderer is on (see
  [Diagrams and math](#diagrams-and-math)).

## Settings

![peek: settings: the open-a-path key, select to open, and the diagram renderers](assets/readme/settings.png)

Run the herdr action `peek: settings`. Space ticks the row under the cursor, Enter applies every change, `q` closes.

- **Open a path on screen** shows the key herdr's config binds to it (see
  [Open a path on screen](#open-a-path-on-screen)).
- **Select to open** turns it on or off. Over SSH and at a console it says it is not available.
- **Diagrams** lists the renderers (see [Diagrams and math](#diagrams-and-math)).

peek opens this screen by itself once, the first time you switch panes after installing, before select to open reads
anything. For its first half second it ignores keys, so what you were typing changes nothing. Seeing it, by hand or by
itself, also counts as the diagrams offer below.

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

Every command is also a herdr action (`peek: reload`, `peek: zoom in` …).

<details>
<summary>Bind a command to a key, and peek's other actions</summary>

Add an entry to herdr's `config.toml`; herdr names a plugin's action by the plugin's id, a dot and the action's id:

```toml
[[keys.command]]
key = "prefix+v"
type = "plugin_action"
command = "nyjin.peek.toggle-view"
```

peek's other actions: `peek: open a path on screen`, `peek: settings`, `peek: select to open on/off`,
`peek: diagrams` and `peek: open the clicked path or link`.

</details>

## Diagrams and math

Each diagram format has a renderer of its own, which peek downloads only when you turn it on. The renderers are in
[`peek: settings`](#settings), under Diagrams; the action `peek: diagrams` opens the screen there. The first time a
page shows a format you have not turned on, peek opens it for you once the page is on screen, unless you have seen the
settings screen already, and never again:

| Format | Written as | Download |
|---|---|---|
| Mermaid | a `mermaid` fence | 5.5 MB |
| Graphviz | a `dot` or `graphviz` fence | 1.3 MB |
| D2 | a `d2` fence | 4.9 MB |
| Math | `$…$`, `$$…$$` or a `math` fence | 0.5 MB |

Space ticks a format and Enter downloads its renderer. Unticking a format and pressing Enter removes it. Viewers
that are open redraw their page where you were reading.

- A format you have not ticked stays code. One line above its first block says how to turn it on.
- A block with an error shows its code and the renderer's message. The rest of the page draws.
- Diagram files (`.mmd`, `.dot`, `.d2`) open as the drawing. `toggle rendered/source` shows the text.

<details>
<summary>Where the renderers come from, and how they run</summary>

- peek keeps each diagram it draws in a cache, so a page you open again shows its diagrams without running their
  renderer. Math is drawn each time; it takes a few milliseconds.
- The renderers come from jsDelivr, and only after you tick them. peek checks each file against the sha256 it pins.
  When a peek update pins a new version, the next viewer downloads it in the background.
- Pages with Graphviz or D2 blocks allow WebAssembly (`'wasm-unsafe-eval'`) so that their renderers can run. Page
  scripts stay off. The renderers run as peek's own scripts, as find and selection do.

</details>

## Colours and fonts

Pages take the terminal's colours: background, text, links, find marks, and source highlighting in its 16 colours.
Under Ghostty, code uses Ghostty's `font-family`. After changing the terminal's theme or the system appearance, press
`r`.

## Linux and WSL

On Linux and in WSL a headless Chrome draws the pages: peek uses one you have, or downloads its own.

<details>
<summary>Chrome, libraries, WSL, X11 and Wayland</summary>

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
  Select to open learns of copies from Wayland's data-control protocol, or from X11 (XWayland too) where the
  compositor has none; see [Limitations](#limitations).

</details>

## Limitations

- **Folders** open nothing yet.
- **Diagrams and math:**
  - Mermaid, Graphviz, D2 and math draw; other formats, such as PlantUML or Vega-Lite, show as code.
  - Mermaid architecture diagrams draw only Mermaid's built-in icons. Icon packs such as `logos:aws-s3` load from the
    network, and peek's pages load nothing from it.
  - A page's diagrams have 5 seconds to draw. A block still drawing after that shows its code and "renderer timed
    out".
  - With math turned on, a line such as `**$HOME** and **$PATH**` reads the text between the two dollar signs as math
    and loses its bold.
- **Select to open:**
  - It has the limits in [Why selecting works through the clipboard](#why-selecting-works-through-the-clipboard).
  - On a Wayland desktop without data-control, it works only if the compositor announces copies to XWayland. peek
    does not read the clipboard every 150 ms to find them, by design.
  - On Linux, a clipboard manager that takes over a password manager's copy without its marker hands that text to
    peek unmarked.
- **Screenshots** are saved under `/tmp`, which may be emptied on restart: copy the ones you want to keep.
- **WezTerm** shows the pages only in a nightly build (20261129 checked) with `enable_kitty_graphics = true` in
  `~/.wezterm.lua`, which is off by default. The 20240203 release shows an empty pane.

## Troubleshooting

Start with the logs: `viewer.log` in `/tmp/peek-<uid>/<project>/<session>/` for the viewer, and
`~/.local/state/peek/watch.log` for select to open.

<details>
<summary><b>Selecting a path opens nothing</b></summary>

- The path must be on the screen of a pane in the current tab, and hold a `/`, an extension or a `:line`.
- `copy_on_select` must be on in herdr's config, and select to open on (the action `peek: select to open on/off`
  says which).
- After installing, select to open waits until `peek: settings` has been shown once; it opens the first time you
  switch panes. A copy a password manager marked is skipped on purpose.
- `watch.log` shows whether the watcher runs and what it opened. Over SSH select to open is not available.
</details>

<details>
<summary><b><code>prefix+f</code> does nothing</b></summary>

`peek: settings` shows the key herdr's config binds to Open a path on screen, or "no key" when `prefix+f` was taken
before peek could add it. Bind one with a `[[keys.command]]` entry (see
[Open a path on screen](#open-a-path-on-screen)). The action `peek: open a path on screen` works without a key.
</details>

<details>
<summary><b>The viewer opens but shows no picture</b></summary>

Check that your terminal shows them in [herdr and terminals](#herdr-and-terminals).
</details>

<details>
<summary><b>On Linux, the viewer says Chrome could not start</b></summary>

Run `peek chrome`: it names the browser peek tries, the libraries it misses with the `apt-get` line that installs
them, and downloads one when there is none. A browser that did not answer is skipped for seven days, and
`peek chrome` tries it again.
</details>

<details>
<summary><b>On WSL, a web address opens nothing</b></summary>

peek opens web addresses with `wslview`, else `explorer.exe`, so WSL's Windows interop must work: `explorer.exe .`
in a WSL shell opens a Windows folder window.
</details>

## Files peek writes

peek keeps its pages and screenshots under `/tmp`, its state under `~/.local/state/peek`, and downloads under
`~/.cache/peek`; it adds one entry to herdr's `config.toml`.

<details>
<summary>Every file and folder</summary>

```text
/tmp/peek-<uid>/<project>/<session>/      private (0700); <session> is the pane's Claude session, or pane-<id>
  screenshots/<time>-<document>.png       screenshots
  browser/, pages/                        the pages handed to the browser and loaded by the viewer
  viewer.log                              timings and errors of the last viewer run
~/.local/state/peek/                      what each viewer shows, the zoom, the select-to-open switch, watch.log,
                                          diagrams.json (whether the diagrams list was opened once), notice.json
                                          (whether peek: settings was shown), keys.json (whether peek added its key
                                          to each herdr config), pick.json (a list of paths on screen handed to its
                                          popup, removed once read)
~/.config/herdr/config.toml               one [[keys.command]] entry for prefix+f, added once
~/.cache/peek/chrome/                     Linux: peek's own chrome-headless-shell
~/.cache/peek/renderers/                  the diagram renderers you ticked, and svg/, the drawings cache (64 MB at most)
<plugin folder>/.release/<version>/peek   the downloaded binary
```

</details>

## Roadmap

- **Web pages inside peek.** Today a web address opens in your browser. Showing it in the viewer, as a local file is
  shown, is being considered.

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md).

## License

[Apache License 2.0](LICENSE)
