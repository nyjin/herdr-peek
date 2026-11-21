//! Terminal input: keys, SGR cell mouse reports, Kitty graphics replies and OSC answers parsed from what the terminal
//! sends, and mouse reports told apart as clicks, drags, double-clicks and hover (`Gestures`). Platform-neutral; the
//! viewer decides what each input and gesture does.

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Key {
    Char(char),
    Up,
    Down,
    PageUp,
    PageDown,
    Home,
    End,
    Backspace,
    Esc,
    Enter,
    /// Shift+Enter, from terminals that tell it apart (`CSI 13;2u` or `CSI 27;2;13~`).
    ShiftEnter,
    Tab,
    Alt(char),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MouseKind {
    Press,
    Release,
    Move,
    WheelUp,
    WheelDown,
}

/// A mouse report: what happened, the button (`b & 3`) and the 1-based cell (`geom::cell_center` gives its pixel).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mouse {
    pub kind: MouseKind,
    pub button: u8,
    pub col: u32,
    pub row: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Input {
    Key(Key),
    Mouse(Mouse),
    /// A Kitty graphics reply (`ESC _G ... ESC \`), without the framing.
    Reply(String),
    /// An OSC answer (`ESC ] ... ESC \` or BEL), without the framing: the terminal's colours (`10;rgb:...`).
    Osc(String),
    /// The terminal's primary device attributes (`CSI ? ... c`): the end of the answers to peek's colour query.
    Attributes,
}

/// Inputs in `buf` and the number of bytes consumed; an incomplete sequence at the end (a lone escape included) is
/// left for the next read. The caller turns a lone escape that stays alone into `Key::Esc`.
pub fn parse(buf: &[u8]) -> (Vec<Input>, usize) {
    let mut out = Vec::new();
    let mut i = 0;
    while i < buf.len() {
        let rest = &buf[i..];
        let used = match rest[0] {
            0x1b => match escape(rest) {
                Some((input, n)) => {
                    out.extend(input);
                    n
                }
                None => break,
            },
            0x7f | 0x08 => {
                out.push(Input::Key(Key::Backspace));
                1
            }
            b'\r' | b'\n' => {
                out.push(Input::Key(Key::Enter));
                1
            }
            b'\t' => {
                out.push(Input::Key(Key::Tab));
                1
            }
            b => {
                let n = utf8_len(b);
                if rest.len() < n {
                    break;
                }
                if let Some(c) = std::str::from_utf8(&rest[..n]).ok().and_then(|s| s.chars().next()) {
                    if !c.is_control() {
                        out.push(Input::Key(Key::Char(c)));
                    }
                }
                n
            }
        };
        i += used;
    }
    (out, i)
}

/// `parse` for input whose head has waited too long as an incomplete escape sequence (an `ESC ]` that never ends,
/// such as Alt+] sent as `ESC ]`): its first two bytes become `Alt(<second byte>)` and the rest is parsed as usual.
pub fn give_up(buf: &[u8]) -> (Vec<Input>, usize) {
    if buf.len() < 2 || buf[0] != 0x1b {
        return parse(buf);
    }
    let mut out = vec![Input::Key(Key::Alt(buf[1] as char))];
    let (rest, used) = parse(&buf[2..]);
    out.extend(rest);
    (out, 2 + used)
}

fn utf8_len(b: u8) -> usize {
    match b {
        0xf0..=0xf7 => 4,
        0xe0..=0xef => 3,
        0xc0..=0xdf => 2,
        _ => 1,
    }
}

/// One escape sequence at the start of `s`: `None` when it is incomplete.
fn escape(s: &[u8]) -> Option<(Option<Input>, usize)> {
    match *s.get(1)? {
        b'[' => {
            if s.get(2) == Some(&b'<') {
                let end = s.iter().position(|&b| b == b'M' || b == b'm')?;
                return Some((mouse(&s[3..end], s[end] == b'M'), end + 1));
            }
            let end = 2 + s[2..].iter().position(|b| (0x40..=0x7e).contains(b))?;
            if s[2] == b'?' && s[end] == b'c' {
                return Some((Some(Input::Attributes), end + 1));
            }
            let key = match (&s[2..end], s[end]) {
                (b"", b'A') => Some(Key::Up),
                (b"", b'B') => Some(Key::Down),
                (b"", b'H') | (b"1", b'~') => Some(Key::Home),
                (b"", b'F') | (b"4", b'~') => Some(Key::End),
                (b"5", b'~') => Some(Key::PageUp),
                (b"6", b'~') => Some(Key::PageDown),
                (b"13;2", b'u') | (b"27;2;13", b'~') => Some(Key::ShiftEnter),
                _ => None,
            };
            Some((key.map(Input::Key), end + 1))
        }
        b'_' => {
            let end = s.windows(2).position(|w| w == b"\x1b\\")?;
            let body = String::from_utf8_lossy(&s[2..end]);
            Some((body.strip_prefix('G').map(|b| Input::Reply(b.to_string())), end + 2))
        }
        b']' => {
            // Ended by ST (`ESC \`) or BEL, whichever comes first.
            let st = s.windows(2).position(|w| w == b"\x1b\\");
            let bel = s.iter().position(|&b| b == 0x07);
            let (end, len) = match (st, bel) {
                (Some(e), Some(b)) if b < e => (b, 1),
                (Some(e), _) => (e, 2),
                (None, Some(b)) => (b, 1),
                (None, None) => return None,
            };
            Some((Some(Input::Osc(String::from_utf8_lossy(&s[2..end]).into_owned())), end + len))
        }
        b'\x1b' => Some((Some(Input::Key(Key::Esc)), 1)),
        b => Some((Some(Input::Key(Key::Alt(b as char))), 2)),
    }
}

fn mouse(params: &[u8], press: bool) -> Option<Input> {
    let text = std::str::from_utf8(params).ok()?;
    let mut n = text.split(';').map(|v| v.parse::<u32>().ok());
    let (b, x, y) = (n.next()??, n.next()??, n.next()??);
    let kind = if b & 64 != 0 {
        if b & 1 == 0 { MouseKind::WheelUp } else { MouseKind::WheelDown }
    } else if b & 32 != 0 {
        MouseKind::Move
    } else if press {
        MouseKind::Press
    } else {
        MouseKind::Release
    };
    Some(Input::Mouse(Mouse { kind, button: (b & 3) as u8, col: x, row: y }))
}

/// What a mouse report amounts to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gesture {
    /// Nothing to do.
    None,
    /// The left button went down: a selection may start here.
    Press,
    /// The left button went down a second time in the same cell, in time: select the word.
    Word,
    /// The pointer entered a new cell with the button held: extend the selection to it.
    Extend,
    /// The selection is final (button released after a drag or a double-click, or its release was lost): copy it.
    Copy,
    /// Press and release in one cell: a click.
    Click,
    /// The pointer entered a new cell with no button held.
    Hover,
}

/// The press in progress.
#[derive(Clone, Copy)]
struct Held {
    word: bool,
    dragging: bool,
}

/// The state that tells gestures apart.
pub struct Gestures {
    double_click_ms: f64,
    /// The last press that ended as a click: its cell and time.
    last_click: Option<((u16, u16), f64)>,
    /// The cell and time of the press in progress.
    press: Option<((u16, u16), f64)>,
    held: Option<Held>,
    /// The last cell the pointer was reported in.
    pointer: Option<(u16, u16)>,
}

impl Gestures {
    pub fn new(double_click_ms: f64) -> Gestures {
        Gestures { double_click_ms, last_click: None, press: None, held: None, pointer: None }
    }

    /// Whether the left button is down (a press has no release yet).
    pub fn held(&self) -> bool {
        self.held.is_some()
    }

    /// The gesture a report makes. `button` is the report's `b & 3`: for `Move`, `0` while the left button is
    /// held and `3` with none. `cell` is the 1-based terminal cell, `t_ms` the time of the report.
    pub fn on(&mut self, kind: MouseKind, button: u8, cell: (u16, u16), t_ms: f64) -> Gesture {
        match (kind, button) {
            (MouseKind::Press, 0) => {
                let double = self
                    .last_click
                    .is_some_and(|(at, t)| at == cell && t_ms - t < self.double_click_ms);
                self.last_click = None;
                self.press = Some((cell, t_ms));
                self.held = Some(Held { word: double, dragging: false });
                self.pointer = Some(cell);
                if double { Gesture::Word } else { Gesture::Press }
            }
            (MouseKind::Release, 0) => {
                self.pointer = Some(cell);
                let Some(held) = self.held.take() else { return Gesture::None };
                let press = self.press.take();
                if held.word || held.dragging {
                    return Gesture::Copy;
                }
                match press {
                    Some((at, t)) if at == cell => {
                        self.last_click = Some((at, t));
                        Gesture::Click
                    }
                    _ => Gesture::None,
                }
            }
            (MouseKind::Move, 0) => {
                let moved = self.pointer != Some(cell);
                self.pointer = Some(cell);
                match &mut self.held {
                    Some(held) if moved => {
                        held.dragging = true;
                        Gesture::Extend
                    }
                    _ => Gesture::None,
                }
            }
            (MouseKind::Move, 3) => {
                // No button although a press is held: its release was lost.
                let lost = self.held.take();
                self.press = None;
                let moved = self.pointer != Some(cell);
                self.pointer = Some(cell);
                match lost {
                    Some(held) if held.word || held.dragging => Gesture::Copy,
                    _ if moved => Gesture::Hover,
                    _ => Gesture::None,
                }
            }
            _ => Gesture::None,
        }
    }
}
