//! What peek shows and is told to show: link targets.
use peek::base::model::*;

#[test]
fn classify_targets() {
    // Jira and Confluence were removed (2026-11-18): their addresses are plain web addresses, which go to the browser.
    for web in ["https://example.atlassian.net/browse/ABC-12", "https://example.atlassian.net/wiki/spaces/X/pages/12345/Title"] {
        assert_eq!(classify(web), Target { text: web.into(), line: None });
    }

    // a GitHub PR address is a web address like the others
    let pr = "https://github.com/o/r/pull/12/files";
    assert_eq!(classify(pr), Target { text: pr.into(), line: None });

    assert_eq!(classify("docs/b.py:7"), Target { text: "docs/b.py".into(), line: Some(7) });
    assert_eq!(classify("(docs/a.md:3:1)"), Target { text: "docs/a.md".into(), line: Some(3) });
    assert_eq!(classify("a.rs:99999999999"), Target { text: "a.rs".into(), line: None });
    let blob = "https://github.com/o/r/blob/main/README.md";
    assert_eq!(classify(blob), Target { text: blob.into(), line: None });
}

#[test]
fn actions_round_trip_and_match_the_manifest() {
    for action in Action::COMMANDS {
        assert_eq!(action.as_str().parse::<Action>(), Ok(action));
    }
    // the rows' own actions parse too; nothing else does
    for name in ["more", "close", "case", "word", "regex", "prev", "next"] {
        assert_eq!(name.parse::<Action>().map(Action::as_str), Ok(name));
    }
    assert!("select-to-open".parse::<Action>().is_err() && "".parse::<Action>().is_err());
    // herdr-plugin.toml's viewer actions run `bin/peek action <name>`, one per command, in the same order
    // (select-to-open is the CLI's own)
    let manifest = include_str!("../herdr-plugin.toml");
    let named: Vec<&str> = manifest
        .lines()
        .filter_map(|l| l.trim().strip_prefix(r#"command = ["bin/peek", "action", ""#)?.strip_suffix(r#""]"#))
        .filter(|name| *name != "select-to-open")
        .collect();
    assert_eq!(named, Action::COMMANDS.map(Action::as_str));
}
