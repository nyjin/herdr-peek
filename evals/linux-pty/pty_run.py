"""The Linux viewer in a pty, for the spec's "Done when" 4 and 5: a trimmed copy of the layered-core pty driver
(scenario.py), run in the Linux image through `evals/linux-pty/docker.sh`, on the release build.

  page: a small Markdown file, `v`, a page down, `G`. Prints whether Chrome's download was drawn (the progress lines
        before the viewer takes the screen), the captures, the capture errors, the draws and the tiles sent.
  ssh:  the same file with PEEK_ACCESS=ssh and a listening herdr socket: whether a watcher started, a drag selection
        and the OSC 52 it wrote (decoded), `s` and its toast, and a click on a web link and the notification the fake
        herdr got.
  local: PEEK_ACCESS=local on an Xvfb the run starts (Linux): the drag selection read back from the X11 clipboard
        with xclip while the viewer runs, `s` and whether the image reached the clipboard, and the viewer's exit.

Usage: pty_run.py page|ssh|local <peek binary> <work dir> <cache dir>. The cache dir (XDG_CACHE_HOME) is kept between
runs, so a second run shows whether the download repeats. PTY_PX=<w>x<h> sets the pane's pixel size (default
1200x800: 10 x 20 px cells, dpr 1; 2400x1600 is a 2x pane)."""
import base64, fcntl, json, os, pty, re, select, shutil, signal, socket, struct, subprocess, sys, termios, time

mode, peek, work, cache = sys.argv[1:5]
here = os.path.dirname(os.path.abspath(__file__))
repo = os.path.dirname(os.path.dirname(here))
shutil.rmtree(work, ignore_errors=True)
tmp, state_dir, home = (os.path.join(work, d) for d in ("tmp", "state", "home"))
for d in (work, tmp, state_dir, home, cache):
    os.makedirs(d, exist_ok=True)
log = os.path.join(work, "viewer.log")
LINK = "https://example.com/peek-ssh"

doc = os.path.join(work, "small.md")
with open(doc, "w") as f:
    f.write(f"[a web page]({LINK})\n\n# A small page\n\n")
    for i in range(1, 41):
        f.write(f"Paragraph {i}: the quick brown fox jumps over the lazy dog, again and again, line {i}.\n\n")
with open(os.path.join(state_dir, "smoke.json"), "w") as f:
    item = {"label": doc, "path": doc, "url": None, "line": None}
    json.dump({"seq": time.time_ns(), "items": [item], "mode": "Rendered", "command": None}, f)

env = {k: v for k, v in os.environ.items() if not k.startswith(("HERDR_", "PEEK_", "SSH_"))}
env.update(PEEK_STATE_DIR=state_dir, PEEK_SOURCE="smoke", PEEK_LOG=log, TMPDIR=tmp + "/", XDG_CACHE_HOME=cache,
           HOME=home, TERM="xterm-256color")
listener = None
xvfb = None
if mode == "local":
    xvfb = subprocess.Popen(["Xvfb", "-displayfd", "1", "-nolisten", "tcp"], stdout=subprocess.PIPE,
                            stderr=subprocess.DEVNULL)
    env.update(DISPLAY=":" + xvfb.stdout.readline().decode().strip(), PEEK_ACCESS="local")
fake_log = os.path.join(work, "herdr-calls.log")
if mode == "ssh":
    env["PEEK_ACCESS"] = "ssh"
    sock = os.path.join(work, "herdr.sock")
    listener = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
    listener.bind(sock)
    listener.listen(8)
    env["HERDR_SOCKET_PATH"] = sock
    fake = os.path.join(work, "fake_herdr.sh")
    shutil.copy(os.path.join(repo, "tests/fixtures/fake_herdr.sh"), fake)
    env.update(PEEK_HERDR=f"sh {fake}", FAKE_LOG=fake_log, FAKE_PANE_IDS="",
               FAKE_PANE=json.dumps({"pane_id": "smoke", "cwd": work}))

t0 = time.time()
pid, fd = pty.fork()
if pid == 0:
    os.execve(peek, [peek, "viewer"], env)
px_w, px_h = (int(v) for v in os.environ.get("PTY_PX", "1200x800").split("x"))
fcntl.ioctl(fd, termios.TIOCSWINSZ, struct.pack("HHHH", 40, 120, px_w, px_h))
screen = bytearray()


def pump(seconds, until=None):
    end = time.time() + seconds
    while time.time() < end:
        r, _, _ = select.select([fd], [], [], 0.02)
        if r:
            try:
                screen.extend(os.read(fd, 65536))
            except OSError:
                return
        if until and until():
            return


def send(data, wait):
    os.write(fd, data.encode() if isinstance(data, str) else data)
    pump(wait)


def events():
    if not os.path.exists(log):
        return []
    rows = []
    for line in open(log):
        try:
            rows.append(json.loads(line))
        except ValueError:
            pass  # a line the viewer is still writing
    return rows


def drawn():
    return any(e.get("ev") == "draw" and e.get("tiles", 0) > 0 for e in events())


# the first run downloads Chrome (about 100 MiB) before the viewer starts
pump(600, until=drawn)
first_draw = round(time.time() - t0, 1)
pump(1.5)
report = [f"first draw after {first_draw} s"]
before_alt = bytes(screen[: screen.find(b"\x1b[?1049h")]) if b"\x1b[?1049h" in screen else bytes(screen)
text = before_alt.decode("utf-8", "replace")
report.append(f"download drawn: {'downloading the latest chrome-headless-shell' in text}")
for line in re.split(r"[\r\n]+", text):
    if line.strip().startswith(("peek:", "chrome-headless-shell", "Unpacking")):
        report.append("  pane: " + re.sub(r"\x1b\[[0-9;?]*[A-Za-z]", "", line).strip())

if mode == "page":
    send("v", 3.0)
    send("v", 3.0)
    send("\x1b[6~", 2.5)
    send("G", 3.0)
elif mode == "local":
    send("\x1b[<0;10;8M", 0.3)
    for col in range(12, 70, 4):
        send(f"\x1b[<32;{col};10M", 0.12)
    send("\x1b[<0;70;10m", 2.5)
    xenv = dict(os.environ, DISPLAY=env["DISPLAY"])
    clip = subprocess.run(["xclip", "-selection", "clipboard", "-o"], env=xenv, capture_output=True, text=True,
                          timeout=10).stdout
    report.append(f"X11 clipboard text ({len(clip)} chars): {clip[:70]!r}")
    send("\x1b", 1.0)
    at = len(screen)
    send("s", 4.0)
    part = bytes(screen[at:]).decode("utf-8", "replace")
    toast = re.search(r"Screenshot (saved|failed)[^\x1b]*", part)
    report.append(f"screenshot toast: {toast.group(0).strip() if toast else None!r}")
    targets = subprocess.run(["xclip", "-selection", "clipboard", "-t", "TARGETS", "-o"], env=xenv,
                             capture_output=True, text=True, timeout=10).stdout.split()
    report.append(f"X11 clipboard targets after s: {targets}")
else:
    # no watcher: ensure_running found none in the table (the socket listens, so it would have started one)
    watchers = subprocess.run(["pgrep", "-f", "peek watch"], capture_output=True, text=True).stdout.split()
    report.append(f"watcher processes: {len(watchers)}; watch.log: {os.path.exists(os.path.join(state_dir, 'watch.log'))}")
    # a drag over the text and its release copies the selection
    at = len(screen)
    send("\x1b[<0;10;8M", 0.3)
    for col in range(12, 70, 4):
        send(f"\x1b[<32;{col};10M", 0.12)
    send("\x1b[<0;70;10m", 2.5)
    copies = re.findall(rb"\x1b\]52;c;([A-Za-z0-9+/=]*)\x07", bytes(screen[at:]))
    copied = [base64.b64decode(c).decode("utf-8", "replace") for c in copies]
    report.append(f"OSC 52 writes: {len(copies)}")
    for c in copied:
        report.append(f"  OSC 52 text ({len(c)} chars): {c[:70]!r}")
    send("\x1b", 1.0)
    at = len(screen)
    send("s", 4.0)
    part = bytes(screen[at:]).decode("utf-8", "replace")
    toast = re.search(r"Screenshot (saved|failed)[^\x1b]*", part)
    report.append(f"screenshot toast: {toast.group(0).strip() if toast else None!r}")
    saved = re.search(r"saved to (\S+\.png)", part)
    report.append(f"screenshot file at the toast's path: {bool(saved) and os.path.isfile(saved.group(1))}")
    send("g", 1.5)
    send("\x1b[<0;5;3M", 0.05)
    send("\x1b[<0;5;3m", 3.0)
    calls = open(fake_log).read().replace("\x1f", " ").splitlines() if os.path.exists(fake_log) else []
    notes = [c for c in calls if c.startswith("notification show")]
    report.append(f"notifications: {notes}")

send("q", 2.0)
done, status = os.waitpid(pid, os.WNOHANG)
report.append(f"viewer exited after q: {done == pid}" + (f", status {os.waitstatus_to_exitcode(status)}" if done else ""))
if not done:
    os.kill(pid, signal.SIGTERM)

rows = events()
caps = [e for e in rows if e.get("ev") == "capture"]
errors = [e for e in rows if e.get("ev") == "error"]
draws = [e for e in rows if e.get("ev") == "draw"]
copies = [e for e in rows if e.get("ev") == "copy"]
notes_logged = [e["what"] for e in rows if e.get("ev") == "note"]
cells = sorted({tuple(e["cell"]) for e in rows if e.get("ev") == "measure"})
sent = len(re.findall(rb"\x1b_Ga=t,[^;]*t=s", bytes(screen)))
placed = len(re.findall(rb"\x1b_Ga=p", bytes(screen)))
report.append(f"captures: {len(caps)}; capture errors: {sum(1 for e in errors if e.get('what') == 'capture')}; "
              f"errors: {len(errors)}")
report.append(f"draws: {len(draws)}, tiles placed by draws: {sum(e.get('tiles', 0) for e in draws)}; "
              f"tiles sent (t=s): {sent}; placements written: {placed}")
report.append(f"copies logged: {copies}")
# a tile's bytes grow with the square of the dpr the page is rendered at
report.append(f"pane {px_w}x{px_h} px, cells {cells}; capture bytes: {[e.get('bytes') for e in caps]}")
for e in errors:
    report.append(f"  error: {e}")
for n in notes_logged:
    report.append(f"  note: {n}")
print(f"== {mode}")
print("\n".join(report))
if listener:
    listener.close()
if xvfb:
    xvfb.kill()
