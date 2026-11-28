//! The escape sequences the viewer writes: Kitty graphics commands, the mouse modes, the caret, the colour query
//! and the last row's pill.
use peek::base::ansi::*;
use peek::base::geom::{Placement, Raster};

#[test]
fn transmit_shm_command() {
    // the shared memory name travels base64-encoded; S is the byte size
    let c = transmit_shm(7, "/pk1_2", 10, 3);
    assert_eq!(c, "\x1b_Ga=t,i=7,f=24,s=10,v=3,t=s,S=90,q=1;L3BrMV8y\x1b\\");
}

#[test]
fn tiles_go_to_the_terminal_as_rgb() {
    // f=24 is 3 bytes a pixel, a quarter fewer than RGBA: S is w x h x 3
    let c = transmit_shm(7, "/pk1_2", 10, 2);
    assert!(c.contains("f=24") && c.contains("S=60"), "{c}");
    assert!(!c.contains("f=32"), "{c}");
    // the same through the sequence itself, for a transport without shared memory
    let d = transmit_direct_rgb(9, 2, 1, &[1, 2, 3, 4, 5, 6]);
    assert_eq!(d, "\x1b_Ga=t,t=d,f=24,s=2,v=1,i=9,q=2,m=0;AQIDBAUG\x1b\\");
}

#[test]
fn place_command() {
    let p = Placement { image: 9, src_row: 2, rows: 4, row: 5 };
    // errors come back (q=1): a tile the terminal no longer holds answers ENOENT
    let native = Raster { row_px: 37, width_px: 300, tile_rows: 20 };
    assert_eq!(place(&p, &native, 37, 10), "\x1b[5;1H\x1b_Ga=p,i=9,p=1,x=0,y=74,w=300,h=148,C=1,q=1\x1b\\");
}

#[test]
fn place_below_native_gives_the_source_in_raster_pixels_and_the_cells_it_fills() {
    let p = Placement { image: 9, src_row: 2, rows: 4, row: 5 };
    // 30 px a row where the cell is 37: the source rect is in raster pixels (2 rows down = 60, 4 rows = 120 tall, the
    // raster's 270 wide), and the terminal stretches it over the 10 columns and 4 rows
    let lower = Raster { row_px: 30, width_px: 270, tile_rows: 20 };
    assert_eq!(
        place(&p, &lower, 37, 10),
        "\x1b[5;1H\x1b_Ga=p,i=9,p=1,x=0,y=60,w=270,h=120,c=10,r=4,C=1,q=1\x1b\\"
    );
}

#[test]
fn a_missing_image_reply_names_the_image() {
    assert_eq!(missing_image("i=98316,p=1;ENOENT: image not found"), Some(98316));
    assert_eq!(missing_image("i=7;ENOENT"), Some(7));
    assert_eq!(missing_image("i=7;OK"), None);
    assert_eq!(missing_image("i=7,p=1;ENOMEM: too big"), None);
    assert_eq!(missing_image("garbage"), None);
}

#[test]
fn delete_commands() {
    assert_eq!(unplace(4), "\x1b_Ga=d,d=i,i=4,q=2\x1b\\");
    assert_eq!(delete_image(4), "\x1b_Ga=d,d=I,i=4,q=2\x1b\\");
    assert_eq!(delete_all(), "\x1b_Ga=d,d=A,q=2\x1b\\");
}

#[test]
fn direct_transmission_is_chunked() {
    let data: Vec<u8> = (0..48 * 32 * 4).map(|i| (i * 7 % 251) as u8).collect();
    let out = transmit_direct(9, 48, 32, &data);
    let commands: Vec<&str> = out.split("\x1b_G").skip(1).collect();
    assert_eq!(commands.len(), 2);
    let (head0, body0) = commands[0].split_once(';').unwrap();
    assert!(head0.starts_with("a=t,t=d,f=32,s=48,v=32,i=9,q=2"), "{head0}");
    assert!(head0.ends_with(",m=1"), "{head0}");
    let (head1, body1) = commands[1].split_once(';').unwrap();
    assert_eq!(head1, "m=0");
    let body1 = body1.strip_suffix("\x1b\\").unwrap();
    let first = body0.strip_suffix("\x1b\\").unwrap();
    // the base64 of both chunks joins back to the data
    assert_eq!(first.len(), 4096);
    let joined = format!("{first}{body1}");
    assert_eq!(joined.len(), 8192);
    assert_eq!(unbase64(&joined), data);
}

#[test]
fn small_direct_transmission_is_one_command() {
    let out = transmit_direct(9, 2, 1, &[1, 2, 3, 4, 5, 6, 7, 8]);
    assert_eq!(out.matches("\x1b_G").count(), 1);
    assert!(out.contains(",m=0;"), "{out}");
}

fn unbase64(s: &str) -> Vec<u8> {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = Vec::new();
    for c in s.as_bytes().chunks(4) {
        let v: Vec<u32> = c.iter().filter(|&&b| b != b'=').map(|b| T.iter().position(|t| t == b).unwrap() as u32).collect();
        let n = v.iter().enumerate().fold(0u32, |n, (i, x)| n | x << (18 - 6 * i));
        out.extend_from_slice(&n.to_be_bytes()[1..v.len()]);
    }
    out
}

#[test]
fn mouse_reports_are_asked_for_in_cells() {
    // herdr before 0.9.4 answers ?1016h (pixels) with cell numbers, which cannot be told apart from pixels
    for mode in ["?1000h", "?1003h", "?1006h"] {
        assert!(MOUSE_ON.contains(mode), "{mode}");
    }
    assert!(!MOUSE_ON.contains("1016") && !MOUSE_OFF.contains("1016"));
    for mode in ["?1000l", "?1003l", "?1006l"] {
        assert!(MOUSE_OFF.contains(mode), "{mode}");
    }
}

#[test]
fn caret_shows_or_hides_the_cursor() {
    assert_eq!(caret(Some(9)), "\x1b[1;9H\x1b[5 q\x1b[?25h");
    assert_eq!(caret(None), "\x1b[?25l");
}

#[test]
fn query_asks_eighteen_colours_then_attributes() {
    let q = color_query();
    assert!(q.starts_with("\x1b]10;?\x1b\\\x1b]11;?\x1b\\"), "{q:?}");
    assert_eq!(q.matches("\x1b]4;").count(), 16);
    assert!(q.contains("\x1b]4;15;?\x1b\\"));
    assert!(q.ends_with("\x1b[c"), "{q:?}");
}

#[test]
fn a_pill_stands_centred_or_at_the_left_of_a_cleared_row() {
    assert_eq!(clear_row(24), "\x1b[24;1H\x1b[2K");
    assert_eq!(pill("x", 24, None), "\x1b[24;1H\x1b[2K\x1b[7m x \x1b[27m");
    // " ok " is four columns: (10 - 4) / 2 = 3 spaces before it
    assert_eq!(pill("ok", 3, Some(10)), "\x1b[3;1H\x1b[2K   \x1b[7m ok \x1b[27m");
}

#[test]
fn a_run_is_placed_over_cells_with_its_own_placement_id() {
    // a 1 px wide image stretched over 20 columns of one row, from column 3 (the cursor goes to column 4, 1-based),
    // above the tiles; no pixel offsets
    assert_eq!(place_cells(7, 2, 5, 3, 20, 1), "\x1b[5;4H\x1b_Ga=p,i=7,p=2,c=20,r=1,z=1,C=1,q=2\x1b\\");
    // one placement of an image goes, its data and other placements stay
    assert_eq!(delete_placement(7, 2), "\x1b_Ga=d,d=i,i=7,p=2,q=2\x1b\\");
}
