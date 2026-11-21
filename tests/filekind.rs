//! File kinds by name and extension.
use peek::services::filekind::{kind_of, FileKind};
use std::path::Path;

#[test]
fn kind_by_name_and_extension() {
    let cases = [
        ("README.md", FileKind::Markdown),
        ("notes.MARKDOWN", FileKind::Markdown),
        ("main.rs", FileKind::Source),
        ("Makefile", FileKind::Source),
        ("x.PNG", FileKind::Image),
        ("x.jpeg", FileKind::Image),
        ("x.svg", FileKind::Svg),
        ("x.htm", FileKind::Html),
        ("notes.txt", FileKind::Text),
        ("server.log", FileKind::Text),
        ("blob.unknownext", FileKind::Text),
        ("LICENSE", FileKind::Text),
    ];
    for (name, kind) in cases {
        assert_eq!(kind_of(Path::new(name)), kind, "{name}");
    }
}
