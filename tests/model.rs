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

#[test]
fn the_watcher_is_ensured_on_pane_focus() {
    // herdr runs `[[startup]]` only when its server starts, not after `plugin install` or `plugin update`: a hook on
    // every pane focus starts select to open's watcher when none runs
    let manifest = include_str!("../herdr-plugin.toml");
    let events: Vec<Vec<&str>> = manifest
        .split("[[")
        .filter_map(|block| block.strip_prefix("events]]"))
        .map(|block| block.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')).collect())
        .collect();
    let ensure = vec![r#"on = "pane.focused""#, r#"command = ["bin/peek", "watch", "--ensure"]"#];
    assert!(events.contains(&ensure), "{events:?}");
}

/// herdr-plugin.toml's link handlers, `(id, pattern, action)` in manifest order, read line by line as above.
fn link_handlers() -> Vec<(String, regex::Regex, String)> {
    let manifest = include_str!("../herdr-plugin.toml");
    let field = |block: &str, key: &str| -> String {
        let line = block.lines().find_map(|l| l.trim().strip_prefix(key)?.trim_start().strip_prefix('=')).unwrap();
        line.trim().trim_matches(['\'', '"']).to_string()
    };
    manifest
        .split("[[")
        .filter_map(|block| block.strip_prefix("link_handlers]]"))
        .map(|block| (field(block, "id"), regex::Regex::new(&field(block, "pattern")).unwrap(), field(block, "action")))
        .collect()
}

#[test]
fn every_web_address_has_a_link_handler() {
    // herdr takes the first handler, in manifest order, whose pattern matches the clicked URL anywhere (an unanchored
    // `is_match`); a click no handler takes, herdr opens itself with the platform's opener, which WSL lacks.
    let handlers = link_handlers();
    let winner = |url: &str| {
        let (id, _, action) = handlers.iter().find(|(_, re, _)| re.is_match(url)).unwrap_or_else(|| panic!("{url}"));
        assert_eq!(action, "open-link", "{url}");
        id.clone()
    };
    for url in ["https://example.com/a?b=1", "http://localhost:3000", "https://github.com/acme/app/pull/42"] {
        assert_eq!(winner(url), "web", "{url}");
    }
    // the file handlers still win what they match, web addresses among them: `peek link` sends those to the opener
    assert_eq!(winner("https://x.io/README.md"), "markdown");
    assert_eq!(winner("https://x.io/a.html"), "page");
    assert_eq!(winner("src/main.rs:3"), "source");
}
