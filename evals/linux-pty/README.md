# The Linux viewer in a pty

The runs behind the Linux design's "Done when" 4 and 5 (`docs/superpowers/specs/2026-11-28-peek-linux-support-design.md`).
They are in the Linux test image (`scripts/linux-test.Dockerfile`), on the release build. Nothing touches this
machine's clipboard or Chrome cache.

- `docker.sh '<command>'`: one shell line in the image, with the checkout mounted read-only and the build volume of
  `scripts/test-linux.sh`. `/dev/shm` is raised to 1 GiB, because Chrome and the viewer's tiles share it.
- `pty_run.py page|ssh <peek> <work> <cache>`: a trimmed copy of the layered-core pty driver.
  - **`page`:** a small Markdown file, `v` twice, a page down, `G`.
  - **`ssh`:** `PEEK_ACCESS=ssh`, with a listening herdr socket and the fake herdr of `tests/fixtures`. It does a drag
    selection, `s`, and a click on a web link.

## How to run

```
evals/linux-pty/docker.sh 'cargo build --release'
evals/linux-pty/docker.sh 'mv /usr/bin/chromium /usr/bin/chromium.off; P=/target/release/peek;
  for m in "page /tmp/w1" "page /tmp/w2" "ssh /tmp/w3"; do set -- $m;
  python3 -B evals/linux-pty/pty_run.py $1 $P $2 /tmp/cache; done'
```

- **Debian's Chromium is moved aside,** so that the first run finds no Chrome and downloads one.
- **All three runs share one cache folder,** so the second run shows whether the download repeats.

## 2026-11-29: aarch64 (colima), chrome-headless-shell 158.0.8127.88

The runs used the release build of `d671561`: sha256 `afb1d298…f6e6`, built from a clean tree.

| Run | Column | Download | First draw | Captures | Capture errors | Draws (tiles placed) | Tiles sent |
|---|---|---|---|---|---|---|---|
| `page`, no Chrome cached | Console | drawn | 51.4 s | 3 | 0 | 5 (5) | 3 |
| `page` again | Console | none | 3.4 s | 3 | 0 | 5 (5) | 3 |
| `ssh` | SSH | none | 3.3 s | 1 | 0 | 22 (22) | 1 |
| `local`, on Xvfb | Linux Local | none | 3.2 s | 1 | 0 | 20 (20) | 1 |
| `page`, 2400x1600 px pane | Console | none | 2.2 s | 7 | 0 | 5 (6) | 7 |

The container has no display, so `page` is the Console column. Every run quit on `q` with status 0.

**What the pane showed in the first run, before the viewer took it:**

```
peek: no Chrome found; downloading the latest chrome-headless-shell (Chrome for Testing)
  chrome-headless-shell 158.0.8127.88 · linux-arm64 · 123.92 MiB
  Unpacking… done (282.77 MiB in /tmp/cache/peek/chrome)
```

The bar's line is redrawn in place, so the run's line split does not show it.

**The `ssh` run:**

- **The watcher:** no process started, and there is no `watch.log`, though the herdr socket listened.
- **The drag selection:**
  - One OSC 52 write to the pty: `ESC ] 52 ; c ; <base64> BEL`.
  - It decodes to 156 characters of the page's text, the same count as the viewer log's `copy` line (`ok: true`).
- **`s`:** the toast reads "Screenshot saved to …/screenshots/…png", with no "copied to clipboard", and the file
  exists at that path: over SSH there is no image copy.
- **The link:** the click reached the fake herdr as
  `notification show peek --body Open on your machine: https://example.com/peek-ssh`.

**The `local` run** (`PEEK_ACCESS=local`, `DISPLAY` on an Xvfb):

- **The drag selection:** `xclip -o` read the 156 characters back from the X11 clipboard while the viewer ran.
- **`s`:** the toast added "· copied to clipboard", and the clipboard's targets were `image/png`, `TARGETS` and
  `SAVE_TARGETS`.
- **`q`:** the viewer quit with status 0, after its exit hook let go of the clipboard.

**The 2x pane:**

- The viewer measured 20 x 40 px cells. A tile's bytes stay under the image budget, so each tile covers fewer rows,
  and the same page took 7 captures instead of 3.
- This shows that the dpr 2 path draws without errors. That the page then sees `devicePixelRatio` 2 is tested in
  `tests/cdp_webview.rs`.

**In every run, Chrome ran without its sandbox:** the container runs as root, and the sandbox will not start there,
so the launch fell back to `--no-sandbox` (logged). The background update check logged "up to date".

**Tiles sent** counts the shared-memory transmissions (`t=s`). Whether herdr shows them on a Linux host is for the
hand check.

## macOS, the same driver (WebKit, release build sha256 `99ff7c51…035a`)

| Run | First draw | Captures | Capture errors | Draws (tiles placed) |
|---|---|---|---|---|
| `page` (temporary state, home and cache) | 1.5 s | 3 | 0 | 5 (5) |
| `ssh` | 0.8 s | 1 | 0 | 22 (22) |

The `ssh` run on macOS:

- **The watcher:** none started.
- **The drag selection:** one OSC 52 write, 77 characters, matching the log.
- **`s`:** the toast "Screenshot saved…" without "copied", and the file exists.
- **The link:** it went to the notification.
- **The pasteboard** was the same before and after (`osascript -e 'clipboard info'`).
