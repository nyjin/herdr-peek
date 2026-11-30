//! The macOS marker list: a pasteboard change carrying one of these type names is skipped without its text being
//! read. The tests give type lists by hand and never touch the general pasteboard: it is the user's.
#![cfg(target_os = "macos")]

use peek::mac::clipboard::{marker_in, MARKERS};

fn types(names: &[&str]) -> Vec<String> {
    names.iter().map(|n| n.to_string()).collect()
}

#[test]
fn a_concealed_copy_is_marked() {
    let found = marker_in(&types(&["public.utf8-plain-text", "org.nspasteboard.ConcealedType"]));
    assert_eq!(found, Some("org.nspasteboard.ConcealedType".to_string()));
}

#[test]
fn plain_text_is_not_marked() {
    assert_eq!(marker_in(&types(&["public.utf8-plain-text", "NSStringPboardType"])), None);
}

#[test]
fn a_copy_from_another_device_is_marked() {
    assert!(marker_in(&types(&["com.apple.is-remote-clipboard"])).is_some());
}

#[test]
fn every_listed_type_is_a_marker() {
    assert_eq!(MARKERS.len(), 9);
    for name in MARKERS {
        assert_eq!(marker_in(&types(&["public.utf8-plain-text", name])).as_deref(), Some(*name));
    }
}
