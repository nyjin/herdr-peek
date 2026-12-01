//! The macOS marker list: a pasteboard change carrying one of these type names is skipped without its text being
//! read. The tests give type lists by hand and never touch the general pasteboard: it is the user's.
#![cfg(target_os = "macos")]

use peek::mac::clipboard::{marker_in, MARKERS};

fn types(names: &[&str]) -> Vec<String> {
    names.iter().map(|n| n.to_string()).collect()
}

#[test]
fn plain_text_is_not_marked() {
    assert_eq!(marker_in(&types(&["public.utf8-plain-text", "NSStringPboardType"])), None);
}

#[test]
fn every_listed_type_is_a_marker() {
    assert_eq!(MARKERS.len(), 9);
    for name in MARKERS {
        assert_eq!(marker_in(&types(&["public.utf8-plain-text", name])).as_deref(), Some(*name));
    }
}
