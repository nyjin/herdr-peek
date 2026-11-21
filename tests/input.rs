//! Terminal input: keys, SGR cell mouse reports, Kitty and OSC replies, and the gestures mouse reports make
//! (clicks, drags, double-clicks and hover).
use peek::base::input::*;

#[test]
fn parses_keys_and_arrows() {
    let (inputs, used) = parse(b"jk \x1b[A\x1b[B\x1b[5~\x1b[6~\x7f\r\x1bc");
    assert_eq!(used, 21);
    assert_eq!(
        inputs,
        vec![
            Input::Key(Key::Char('j')),
            Input::Key(Key::Char('k')),
            Input::Key(Key::Char(' ')),
            Input::Key(Key::Up),
            Input::Key(Key::Down),
            Input::Key(Key::PageUp),
            Input::Key(Key::PageDown),
            Input::Key(Key::Backspace),
            Input::Key(Key::Enter),
            Input::Key(Key::Alt('c')),
        ]
    );
}

#[test]
fn parses_utf8_text() {
    // a Korean syllable typed into the find field arrives as three UTF-8 bytes
    let (inputs, used) = parse("\u{d55c}".as_bytes());
    assert_eq!((inputs, used), (vec![Input::Key(Key::Char('\u{d55c}'))], 3));
}

#[test]
fn parses_sgr_cell_mouse() {
    // peek asks for SGR reports in cells (no ?1016h): the numbers are a 1-based column and row
    let (inputs, _) = parse(b"\x1b[<0;12;34M\x1b[<0;12;34m\x1b[<35;194;69M\x1b[<64;1;1M\x1b[<65;3;2M");
    let kinds: Vec<_> = inputs
        .iter()
        .map(|i| match i {
            Input::Mouse(m) => (m.kind, m.col, m.row),
            other => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(
        kinds,
        vec![
            (MouseKind::Press, 12, 34),
            (MouseKind::Release, 12, 34),
            (MouseKind::Move, 194, 69),
            (MouseKind::WheelUp, 1, 1),
            (MouseKind::WheelDown, 3, 2),
        ]
    );
}

#[test]
fn keeps_partial_sequence() {
    let (inputs, used) = parse(b"j\x1b[<0;53");
    assert_eq!((inputs, used), (vec![Input::Key(Key::Char('j'))], 1));
    // a lone escape at the end may be the start of a sequence: left for the next read
    let (inputs, used) = parse(b"k\x1b");
    assert_eq!((inputs, used), (vec![Input::Key(Key::Char('k'))], 1));
}

#[test]
fn parses_kitty_reply() {
    let (inputs, used) = parse(b"\x1b_Gi=1;ENOMEM: out of memory\x1b\\j");
    assert_eq!(used, 31);
    assert_eq!(inputs, vec![Input::Reply("i=1;ENOMEM: out of memory".into()), Input::Key(Key::Char('j'))]);
}

#[test]
fn parses_shift_enter() {
    let (inputs, _) = parse(b"\x1b[13;2u\x1b[27;2;13~");
    assert_eq!(inputs, vec![Input::Key(Key::ShiftEnter), Input::Key(Key::ShiftEnter)]);
}

#[test]
fn parses_colour_answers() {
    let input = b"\x1b]10;rgb:cdcd/d6d6/f4f4\x1b\\\x1b]4;1;rgb:f3/8b/a8\x07j";
    let (inputs, used) = parse(input);
    assert_eq!(used, input.len());
    assert_eq!(
        inputs,
        vec![
            Input::Osc("10;rgb:cdcd/d6d6/f4f4".into()),
            Input::Osc("4;1;rgb:f3/8b/a8".into()),
            Input::Key(Key::Char('j')),
        ]
    );
}

#[test]
fn colour_answer_split_across_reads() {
    assert_eq!(parse(b"\x1b]11;rgb:1e1e/1e"), (vec![], 0));
    let whole = b"\x1b]11;rgb:1e1e/1e1e/2e2e\x1b\\";
    assert_eq!(parse(whole), (vec![Input::Osc("11;rgb:1e1e/1e1e/2e2e".into())], whole.len()));
}

#[test]
fn device_attributes_and_scheme_reports_are_not_keys() {
    // A colour-scheme report (appearance switched while the viewer is open) is dropped: no live switching.
    let input = b"\x1b[?62;22c\x1b[?997;2nr";
    let (inputs, used) = parse(input);
    assert_eq!(used, input.len());
    assert_eq!(inputs, vec![Input::Attributes, Input::Key(Key::Char('r'))]);
}

#[test]
fn unterminated_osc_gives_way_to_later_input() {
    // Alt+] (sent as ESC ]) and then typing: the OSC never ends, so after a while the viewer gives up on it.
    let input = b"\x1b]jkr\x1b[<35;10;20M";
    assert_eq!(parse(input), (vec![], 0));
    let (inputs, used) = give_up(input);
    assert_eq!(used, input.len());
    let mut expected = vec![
        Input::Key(Key::Alt(']')),
        Input::Key(Key::Char('j')),
        Input::Key(Key::Char('k')),
        Input::Key(Key::Char('r')),
    ];
    expected.extend(parse(b"\x1b[<35;10;20M").0);
    assert_eq!(inputs, expected);
}

fn press(g: &mut Gestures, cell: (u16, u16), t: f64) -> Gesture {
    g.on(MouseKind::Press, 0, cell, t)
}

fn release(g: &mut Gestures, cell: (u16, u16), t: f64) -> Gesture {
    g.on(MouseKind::Release, 0, cell, t)
}

/// A move with the left button held.
fn drag(g: &mut Gestures, cell: (u16, u16), t: f64) -> Gesture {
    g.on(MouseKind::Move, 0, cell, t)
}

/// A move with no button.
fn moved(g: &mut Gestures, cell: (u16, u16), t: f64) -> Gesture {
    g.on(MouseKind::Move, 3, cell, t)
}

#[test]
fn click_is_press_then_release_in_the_same_cell() {
    let mut g = Gestures::new(500.0);
    assert_eq!(press(&mut g, (3, 5), 0.0), Gesture::Press);
    assert!(g.held());
    assert_eq!(drag(&mut g, (3, 5), 40.0), Gesture::None);
    assert!(g.held());
    assert_eq!(release(&mut g, (3, 5), 80.0), Gesture::Click);
    assert!(!g.held());
}

#[test]
fn drag_extends_on_each_new_cell_and_copies_on_release() {
    let mut g = Gestures::new(500.0);
    assert_eq!(press(&mut g, (3, 5), 0.0), Gesture::Press);
    assert_eq!(drag(&mut g, (4, 5), 10.0), Gesture::Extend);
    assert_eq!(drag(&mut g, (4, 5), 20.0), Gesture::None);
    assert_eq!(drag(&mut g, (9, 7), 30.0), Gesture::Extend);
    assert_eq!(release(&mut g, (9, 7), 40.0), Gesture::Copy);
    assert!(!g.held());
}

#[test]
fn second_press_in_time_and_place_is_a_word() {
    let mut g = Gestures::new(500.0);
    assert_eq!(press(&mut g, (3, 5), 0.0), Gesture::Press);
    assert_eq!(release(&mut g, (3, 5), 50.0), Gesture::Click);
    assert_eq!(press(&mut g, (3, 5), 300.0), Gesture::Word);
    assert_eq!(release(&mut g, (3, 5), 350.0), Gesture::Copy);
    // after a double-click the next press counts from scratch
    assert_eq!(press(&mut g, (3, 5), 400.0), Gesture::Press);
}

#[test]
fn second_press_too_late_or_elsewhere_is_a_press() {
    let mut g = Gestures::new(500.0);
    press(&mut g, (3, 5), 0.0);
    release(&mut g, (3, 5), 50.0);
    assert_eq!(press(&mut g, (3, 5), 600.0), Gesture::Press);
    release(&mut g, (3, 5), 650.0);

    let mut g = Gestures::new(500.0);
    press(&mut g, (3, 5), 0.0);
    release(&mut g, (3, 5), 50.0);
    assert_eq!(press(&mut g, (4, 5), 100.0), Gesture::Press);

    // a drag is not a click: a press in its end cell is not a double-click
    let mut g = Gestures::new(500.0);
    press(&mut g, (3, 5), 0.0);
    drag(&mut g, (4, 5), 10.0);
    release(&mut g, (4, 5), 20.0);
    assert_eq!(press(&mut g, (4, 5), 100.0), Gesture::Press);
}

#[test]
fn lost_release_copies() {
    let mut g = Gestures::new(500.0);
    press(&mut g, (3, 5), 0.0);
    assert_eq!(drag(&mut g, (6, 5), 10.0), Gesture::Extend);
    assert_eq!(moved(&mut g, (7, 5), 20.0), Gesture::Copy);
    assert!(!g.held());
    assert_eq!(moved(&mut g, (8, 5), 30.0), Gesture::Hover);
}

#[test]
fn lost_release_without_a_drag_is_dropped() {
    let mut g = Gestures::new(500.0);
    press(&mut g, (3, 5), 0.0);
    // no Click, no Copy: the press ends quietly and the move is an ordinary one
    assert_eq!(moved(&mut g, (3, 5), 10.0), Gesture::None);
    assert!(!g.held());

    let mut g = Gestures::new(500.0);
    press(&mut g, (3, 5), 0.0);
    assert_eq!(moved(&mut g, (4, 5), 10.0), Gesture::Hover);
    assert!(!g.held());
    // the dropped press is not a click: no double-click follows it
    assert_eq!(press(&mut g, (4, 5), 20.0), Gesture::Press);
}

#[test]
fn hover_only_on_a_new_cell() {
    let mut g = Gestures::new(500.0);
    assert_eq!(moved(&mut g, (3, 5), 0.0), Gesture::Hover);
    assert_eq!(moved(&mut g, (3, 5), 10.0), Gesture::None);
    assert_eq!(moved(&mut g, (4, 5), 20.0), Gesture::Hover);
}

#[test]
fn other_buttons_and_wheel_change_nothing() {
    let mut g = Gestures::new(500.0);
    assert_eq!(g.on(MouseKind::Press, 2, (3, 5), 0.0), Gesture::None);
    assert_eq!(g.on(MouseKind::WheelDown, 0, (3, 5), 10.0), Gesture::None);
    assert!(!g.held());
}
