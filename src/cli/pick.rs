//! `peek open-path` ("Open a path on screen", bound to `prefix+f` by default) and `peek pick`, its list: the paths
//! the focused pane shows, read from the pane (`herdr pane read`), never from the clipboard, so it works over SSH and
//! at a console too. One path opens beside the pane at once; several are listed in a popup (`services::pick_screen`),
//! handed over in `pick.json` in the state folder, which the popup removes once it has read it; none says so in a
//! herdr notification.
use crate::base::input::{self, Input, Key};
use crate::base::model::Item;
use crate::base::platform::Tty;
use crate::cli::link;
use crate::services::pick_screen::{Pick, PickKey};
use crate::services::{herdr, select, state};
use crate::unix::tty::UnixTty;
use serde::{Deserialize, Serialize};
use std::io;
use std::path::{Path, PathBuf};

/// What the list shows: the pane the paths were found in, and the paths with their `:line`, lowest on screen first.
#[derive(Serialize, Deserialize)]
struct Found {
    source: String,
    items: Vec<Item>,
}

fn pick_file() -> PathBuf {
    state::state_dir().join("pick.json")
}

/// `peek open-path`, from pane `pane` (a viewer stands for its source pane). Claude's temp folders are under
/// `tmp_root`.
pub fn run(pane: &str, tmp_root: &Path) -> io::Result<()> {
    if pane.is_empty() {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "HERDR_PANE_ID is not set: peek open-path runs in herdr"));
    }
    let source = state::source_of_viewer(pane).unwrap_or_else(|| pane.to_string());
    let screen = herdr::pane_screen_text(&source)?;
    let ctx = link::context(&herdr::pane_get(&source)?, tmp_root);
    let items: Vec<Item> = select::paths_on_screen(&screen, &ctx)
        .into_iter()
        .map(|(path, line)| Item { label: link::label(&path, &ctx.home), path: Some(path), line })
        .collect();
    match items.len() {
        0 => {
            herdr::notify("No file path on screen");
            Ok(())
        }
        1 => link::show(&source, items),
        rows => {
            let found = Found { source, items };
            crate::base::fsutil::write_atomic(&pick_file(), &serde_json::to_vec(&found)?)?;
            herdr::open_pick(rows)
        }
    }
}

/// What the list writes when it ends: the cursor shown, the main screen back.
const LEAVE: &str = "\x1b[?25h\x1b[?1049l";

/// `peek pick`: the list `run` handed over, on this terminal, until a path is chosen (then shown beside its pane),
/// `q`, Escape or the pane's end.
pub fn screen() -> io::Result<()> {
    // a hand-over for this one showing: gone once read, even when it does not parse
    let bytes = std::fs::read(pick_file())?;
    let _ = std::fs::remove_file(pick_file());
    let found: Found = serde_json::from_slice(&bytes)?;
    let labels = found.items.iter().map(|i| label_with_line(i)).collect();
    let mut pick = Pick::new(labels);
    let tty = UnixTty::new(LEAVE);
    let _raw = tty.raw();
    tty.write("\x1b[?1049h\x1b[?25l");
    let mut buf: Vec<u8> = Vec::new();
    let mut chosen = None;
    while chosen.is_none() && !pick.closed() && !tty.closed() && !tty.interrupted() {
        draw(&tty, &pick);
        let got = tty.read(250);
        let fresh = !got.is_empty();
        buf.extend(got);
        let (inputs, used) = if fresh { input::parse(&buf) } else { input::give_up(&buf) };
        buf.drain(..used);
        for i in inputs {
            let Input::Key(k) = i else { continue };
            let key = match k {
                Key::Up | Key::Char('k') => PickKey::Up,
                Key::Down | Key::Char('j') => PickKey::Down,
                Key::Char(c @ '1'..='9') => PickKey::Digit(c as u8 - b'0'),
                Key::Enter => PickKey::Enter,
                Key::Char('q') | Key::Esc => PickKey::Close,
                _ => continue,
            };
            if let Some(row) = pick.key(key) {
                chosen = Some(row);
                break;
            }
        }
    }
    tty.write(LEAVE);
    match chosen.and_then(|row| found.items.into_iter().nth(row)) {
        Some(item) => link::show(&found.source, vec![item]),
        None => Ok(()),
    }
}

/// The item's label with its `:line`.
fn label_with_line(item: &Item) -> String {
    match item.line {
        Some(line) => format!("{}:{line}", item.label),
        None => item.label.clone(),
    }
}

/// The list, from the top of the terminal: the title, the rows (the cursor's in reverse) and the keys line.
fn draw(tty: &UnixTty, pick: &Pick) {
    // the margins `draw_padded` keeps on both sides
    let width = (tty.size().cols as usize).saturating_sub(6);
    crate::cli::settings::draw_padded(tty, "peek: open a path on screen", &pick.lines_within(width), pick.cursor());
}
