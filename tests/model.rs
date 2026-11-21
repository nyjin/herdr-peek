//! What peek shows and is told to show: link targets, fetched pages.
use peek::base::model::*;

#[test]
fn classify_targets() {
    // Jira and Confluence were removed (2026-11-18): their addresses are plain web addresses, which go to the browser.
    for web in ["https://example.atlassian.net/browse/ABC-12", "https://example.atlassian.net/wiki/spaces/X/pages/12345/Title"] {
        assert_eq!(classify(web), Target::Path { text: web.into(), line: None });
        assert_eq!(classify(web).url(), None);
    }

    let pr = classify("https://github.com/o/r/pull/12/files");
    assert_eq!(pr, Target::GithubPr { repo: "o/r".into(), number: 12 });
    assert_eq!(pr.url().as_deref(), Some("https://github.com/o/r/pull/12"));

    assert_eq!(classify("docs/b.py:7"), Target::Path { text: "docs/b.py".into(), line: Some(7) });
    assert_eq!(classify("(docs/a.md:3:1)"), Target::Path { text: "docs/a.md".into(), line: Some(3) });
    assert_eq!(classify("a.rs:99999999999"), Target::Path { text: "a.rs".into(), line: None });
    let blob = "https://github.com/o/r/blob/main/README.md";
    assert_eq!(classify(blob), Target::Path { text: blob.into(), line: None });
    assert_eq!(classify(blob).url(), None);
}

#[test]
fn target_names_and_auth_hints() {
    let pr = Target::GithubPr { repo: "o/r".into(), number: 12 };
    let path = Target::Path { text: "docs/a.md".into(), line: Some(3) };
    assert_eq!(pr.name(), "o/r#12");
    assert_eq!(path.name(), "docs/a.md");
    assert_eq!(pr.auth_hint().as_deref(), Some("peek auth github"));
    assert_eq!(path.auth_hint(), None);
}

#[test]
fn fetched_round_trips_through_serde() {
    let page = Fetched {
        title: "o/r#1 Fix \"quotes\"".into(),
        html: "<p>a &amp; b</p>\n".into(),
        url: "https://github.com/o/r/pull/1".into(),
        fetched_at: "2026-11-21T00:00:00Z".into(),
    };
    let json = serde_json::to_string(&page).unwrap();
    assert_eq!(serde_json::from_str::<Fetched>(&json).unwrap(), page);
    // a page an older peek cached, its keys in alphabetical order, still reads; one with a field missing does not
    let old = r#"{"fetched_at":"2026-11-01T10:00:00Z","html":"<p>h</p>","title":"t","url":"https://github.com/o/r/pull/2"}"#;
    assert_eq!(serde_json::from_str::<Fetched>(old).unwrap().url, "https://github.com/o/r/pull/2");
    assert!(serde_json::from_str::<Fetched>(r#"{"title":"t","html":"h","url":"u"}"#).is_err());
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
