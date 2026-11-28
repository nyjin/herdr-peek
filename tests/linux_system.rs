//! System values on Linux (`linux::system::DesktopSystem`, `portable::system::PlainSystem`): GNOME's settings read
//! through an injected command runner, so the parsing is tested without GNOME; and the defaults where there is
//! nothing to ask.
use peek::base::platform::{System, SystemValues};
use peek::linux::system::DesktopSystem;
use peek::portable::system::PlainSystem;
use std::cell::RefCell;
use std::rc::Rc;

/// A runner answering `gsettings get <schema> <key>` from `answers`, recording what it was asked.
type Run = Box<dyn Fn(&[&str]) -> Option<String>>;

fn runner(answers: &'static [(&'static str, &'static str)]) -> (Run, Rc<RefCell<Vec<String>>>) {
    let asked = Rc::new(RefCell::new(Vec::new()));
    let seen = asked.clone();
    let run = Box::new(move |args: &[&str]| {
        seen.borrow_mut().push(args.join(" "));
        let key = args.get(3).copied().unwrap_or("");
        answers.iter().find(|(k, _)| *k == key).map(|(_, v)| v.to_string())
    });
    (run, asked)
}

fn defaults(dark: bool, double_click_ms: f64) -> SystemValues {
    SystemValues { scales: vec![1.0, 2.0], dpr: 1.0, dark, double_click_ms, default_font_pt: Some(14.0) }
}

#[test]
fn gsettings_prefer_dark_is_dark() {
    let (run, asked) = runner(&[("color-scheme", "'prefer-dark'\n"), ("double-click", "250\n")]);
    assert_eq!(DesktopSystem::new(run).values(), defaults(true, 250.0));
    assert_eq!(*asked.borrow(), [
        "gsettings get org.gnome.desktop.interface color-scheme",
        "gsettings get org.gnome.desktop.peripherals.mouse double-click",
    ]);
    // the other answers are not dark; gsettings may type its number
    let (run, _) = runner(&[("color-scheme", "'default'\n"), ("double-click", "int32 300\n")]);
    assert_eq!(DesktopSystem::new(run).values(), defaults(false, 300.0));
    let (run, _) = runner(&[("color-scheme", "'prefer-light'\n")]);
    assert!(!DesktopSystem::new(run).values().dark);
}

#[test]
fn missing_gsettings_gives_defaults() {
    // no gsettings (not GNOME, a container): not dark, 400 ms
    let (run, _) = runner(&[]);
    assert_eq!(DesktopSystem::new(run).values(), defaults(false, 400.0));
    // an answer that is no number keeps the default
    let (run, _) = runner(&[("double-click", "No such key\n")]);
    assert_eq!(DesktopSystem::new(run).values().double_click_ms, 400.0);
}

#[test]
fn plain_system_for_ssh_and_console() {
    assert_eq!(PlainSystem.values(), defaults(false, 400.0));
}
