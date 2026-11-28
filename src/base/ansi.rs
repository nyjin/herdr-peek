//! Escape sequences the viewer writes: Kitty graphics commands, the mouse modes, the caret, the colour query, and
//! the pill and cleared row on the pane's last row.
//!
//! Kitty images are sent through POSIX shared memory (`transmit_shm`), or in the sequence itself when small
//! (`transmit_direct`), and placed in whole cells.
use crate::base::geom::{Placement, Raster};
use crate::base::text::display_width;

/// Transmit a tile, an RGB image (`f=24`, 3 bytes a pixel), held in shared memory `shm_name` (the terminal reads and
/// unlinks it). Errors are reported (`q=1`): an image too large comes back as `ENOMEM`.
pub fn transmit_shm(image: u32, shm_name: &str, w: u32, h: u32) -> String {
    format!("\x1b_Ga=t,i={image},f=24,s={w},v={h},t=s,S={},q=1;{}\x1b\\", w as u64 * h as u64 * 3, base64(shm_name.as_bytes()))
}

/// Transmit an RGBA image (non-premultiplied, `f=32`) directly in the escape sequence, its base64 cut into
/// 4096-byte chunks. Small images (selection strips, which are translucent) only: tiles go through shared memory
/// (`transmit_shm`).
pub fn transmit_direct(image: u32, w: u32, h: u32, rgba: &[u8]) -> String {
    transmit_chunked(32, image, w, h, rgba)
}

/// `transmit_direct` for a tile: RGB (`f=24`), where there is no shared memory.
pub fn transmit_direct_rgb(image: u32, w: u32, h: u32, rgb: &[u8]) -> String {
    transmit_chunked(24, image, w, h, rgb)
}

fn transmit_chunked(format: u8, image: u32, w: u32, h: u32, pixels: &[u8]) -> String {
    let data = base64(pixels);
    let mut chunks: Vec<&str> = data.as_bytes().chunks(4096).map(|c| std::str::from_utf8(c).unwrap_or("")).collect();
    if chunks.is_empty() {
        chunks.push("");
    }
    let mut out = String::with_capacity(data.len() + 128);
    for (n, chunk) in chunks.iter().enumerate() {
        let more = u8::from(n + 1 < chunks.len());
        if n == 0 {
            out.push_str(&format!("\x1b_Ga=t,t=d,f={format},s={w},v={h},i={image},q=2,m={more};{chunk}\x1b\\"));
        } else {
            out.push_str(&format!("\x1b_Gm={more};{chunk}\x1b\\"));
        }
    }
    out
}

/// Show placement `p` of `image` over `cells` cells of one row, from cell `col` (0-based) of terminal row `row`, above
/// the tiles (`z`), without moving the cursor: the image is stretched over those whole cells. No pixel offsets, which
/// herdr distorts. The same image can be placed again under another `p`.
pub fn place_cells(image: u32, p: u32, row: u16, col: u32, cells: u32, z: i32) -> String {
    format!("\x1b[{row};{}H\x1b_Ga=p,i={image},p={p},c={cells},r=1,z={z},C=1,q=2\x1b\\", col + 1)
}

/// Remove placement `p` of `image`, keep its data and its other placements.
pub fn delete_placement(image: u32, p: u32) -> String {
    format!("\x1b_Ga=d,d=i,i={image},p={p},q=2\x1b\\")
}

/// Show `p` at its row, full width, without moving the cursor. Placing the same image again moves it. Errors are
/// reported (`q=1`): an image the terminal no longer holds comes back as `ENOENT` (`missing_image`).
///
/// A tile at the pane's own density (`raster.row_px == cell_h`) is placed by its source rect alone. A lower one is
/// cut in raster pixels and asked to fill `cols` columns and the placement's rows (`c=`/`r=`): the terminal stretches
/// it over those whole cells, which meets the next tile without a gap (no pixel offsets, which herdr distorts).
pub fn place(p: &Placement, raster: &Raster, cell_h: u32, cols: u16) -> String {
    let fill = if raster.row_px < cell_h { format!(",c={cols},r={}", p.rows) } else { String::new() };
    format!(
        "\x1b[{};1H\x1b_Ga=p,i={},p=1,x=0,y={},w={},h={}{fill},C=1,q=1\x1b\\",
        p.row,
        p.image,
        p.src_row * raster.row_px,
        raster.width_px,
        p.rows * raster.row_px
    )
}

/// The image a Kitty reply (the body after `G`, as `i=9,p=1;ENOENT: image not found`) says the terminal does not
/// hold, if it says that.
pub fn missing_image(reply: &str) -> Option<u32> {
    let (keys, message) = reply.split_once(';')?;
    if !message.starts_with("ENOENT") {
        return None;
    }
    keys.split(',').find_map(|kv| kv.strip_prefix("i=")?.parse().ok())
}

/// Remove an image's placements, keep its data.
pub fn unplace(image: u32) -> String {
    format!("\x1b_Ga=d,d=i,i={image},q=2\x1b\\")
}

/// Free an image's data.
pub fn delete_image(image: u32) -> String {
    format!("\x1b_Ga=d,d=I,i={image},q=2\x1b\\")
}

pub fn delete_all() -> String {
    "\x1b_Ga=d,d=A,q=2\x1b\\".to_string()
}

fn base64(data: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut s = String::with_capacity(data.len().div_ceil(3) * 4);
    for c in data.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        for i in 0..4 {
            s.push(if i <= c.len() { T[(n >> (18 - 6 * i) & 63) as usize] as char } else { '=' });
        }
    }
    s
}

/// Presses, releases, moves (drags and hover) and wheel, as SGR reports in cells. Not in pixels (`?1016h`): herdr
/// before 0.9.4 answers that with cell numbers, which cannot be told apart from pixels; `geom::cell_center` does what
/// herdr 0.9.4 and later do with a cell.
pub const MOUSE_ON: &str = "\x1b[?1000h\x1b[?1003h\x1b[?1006h";
pub const MOUSE_OFF: &str = "\x1b[?1006l\x1b[?1003l\x1b[?1000l";

/// What the viewer writes on entering the terminal: the alternate screen, the cursor hidden, the screen cleared and
/// mouse reporting on.
pub fn enter() -> String {
    format!("\x1b[?1049h\x1b[?25l\x1b[2J{MOUSE_ON}")
}

/// What the viewer writes on leaving the terminal: the images and mouse reporting off, the cursor and the main screen
/// back. The terminal adapter writes it too when a signal's clean quit does not come.
pub fn leave() -> String {
    format!("{}{}\x1b[0 q\x1b[?25h\x1b[?1049l", delete_all(), MOUSE_OFF)
}

/// The terminal cursor for row 1: a blinking bar at `caret` (the find field), or hidden.
pub fn caret(caret: Option<u16>) -> String {
    match caret {
        Some(col) => format!("\x1b[1;{col}H\x1b[5 q\x1b[?25h"),
        None => "\x1b[?25l".to_string(),
    }
}

/// Foreground, background and the 16 palette colours, then the primary device attributes, which every terminal
/// answers: an answer to it with no colour answer means none will come.
pub fn color_query() -> String {
    let mut q = String::from("\x1b]10;?\x1b\\\x1b]11;?\x1b\\");
    for n in 0..16 {
        q.push_str(&format!("\x1b]4;{n};?\x1b\\"));
    }
    q.push_str("\x1b[c");
    q
}

/// The cursor at the start of row `row`, and the row cleared.
pub fn clear_row(row: u16) -> String {
    format!("\x1b[{row};1H\x1b[2K")
}

/// `text` in an inverted pill on row `row`, the rest of the row cleared: centred in `centre_in` columns, or at the
/// row's left (`None`). The caller fits `text` to the row.
pub fn pill(text: &str, row: u16, centre_in: Option<u16>) -> String {
    let lead = centre_in.map_or(0, |cols| (cols as usize).saturating_sub(display_width(text) + 2) / 2);
    format!("{}{}\x1b[7m {text} \x1b[27m", clear_row(row), " ".repeat(lead))
}
