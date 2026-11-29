//! The layer direction: a file imports only its own layer or lower ones, and an adapter imports only `base` and its
//! own folder. The layers, lowest first: `base/`, `services/`, `core/`, and the entry points (`main.rs`, `lib.rs`,
//! `compose/`, `cli/`, `driver/`). The adapters (`mac/`, `unix/`, `portable/`, `cdp/`, `linux/`, `wsl/`) stand
//! beside them; only the entry points import them. Imports are read from every `crate::…` and `super::…` path,
//! outside comments. The features (`core/`, `services/`, `driver/`, `cli/`) never ask which OS or access they run
//! in: the composition module (`compose/`) chooses for them.
use std::path::{Path, PathBuf};

/// Files that count as the entry layer for now, and the task that ends the exception: none left.
const EXCEPTIONS: &[(&str, &str)] = &[];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Layer {
    /// 1 base, 2 services, 3 core, 4 entry.
    Ranked(u8),
    /// An adapter, by its folder.
    Adapter(&'static str),
}

/// The layer of a top-level module of the crate.
fn module_layer(name: &str) -> Option<Layer> {
    match name {
        "base" => Some(Layer::Ranked(1)),
        "services" => Some(Layer::Ranked(2)),
        "core" => Some(Layer::Ranked(3)),
        "cli" | "driver" | "compose" => Some(Layer::Ranked(4)),
        "mac" => Some(Layer::Adapter("mac")),
        "unix" => Some(Layer::Adapter("unix")),
        "portable" => Some(Layer::Adapter("portable")),
        "cdp" => Some(Layer::Adapter("cdp")),
        "linux" => Some(Layer::Adapter("linux")),
        "wsl" => Some(Layer::Adapter("wsl")),
        _ => None,
    }
}

/// The layer of a file, by its path under `src/` (`services/herdr.rs`).
fn file_layer(rel: &str) -> Option<Layer> {
    if EXCEPTIONS.iter().any(|(file, _)| *file == rel) {
        return Some(Layer::Ranked(4));
    }
    match rel.split_once('/') {
        Some((dir, _)) => module_layer(dir),
        None if rel == "main.rs" || rel == "lib.rs" => Some(Layer::Ranked(4)),
        None => module_layer(rel.strip_suffix(".rs")?),
    }
}

/// The module path of a file: `services/select/pick.rs` is `services::select::pick`, a `mod.rs` is its folder's
/// module, and `lib.rs` and `main.rs` are the crate root.
fn module_path(rel: &str) -> Vec<&str> {
    let rel = rel.strip_suffix(".rs").unwrap_or(rel);
    let mut parts: Vec<&str> = rel.split('/').collect();
    if matches!(parts.last(), Some(&"mod") | Some(&"lib") | Some(&"main")) {
        parts.pop();
    }
    parts
}

fn ident_at(s: &str) -> &str {
    let end = s.find(|c: char| !(c.is_alphanumeric() || c == '_')).unwrap_or(s.len());
    &s[..end]
}

/// The second names of the paths in `item` (a path from the crate root) under the module `first`: `access` for
/// `base::access::Access` and for `base::{access::Os, text}`'s first item.
fn names_under<'a>(item: &'a str, first: &str) -> Vec<&'a str> {
    match item.strip_prefix(first).and_then(|r| r.strip_prefix("::")) {
        Some(rest) => first_names(rest),
        None => Vec::new(),
    }
}

/// The folders that never import `base::access`: what an environment can do reaches them as implementations.
const NO_ACCESS: &[&str] = &["core/", "services/", "driver/", "cli/"];

/// The first names of the paths that follow a `crate::` or `super::` prefix: one name, or each item of a `{...}`
/// group.
fn first_names(rest: &str) -> Vec<&str> {
    items(rest).into_iter().map(ident_at).collect()
}

/// The paths that follow a prefix, each from its start: the one path, or each item of a `{...}` group.
fn items(rest: &str) -> Vec<&str> {
    let Some(group) = rest.strip_prefix('{') else { return vec![rest] };
    let mut names = Vec::new();
    let (mut depth, mut item_start) = (0usize, true);
    for (i, c) in group.char_indices() {
        match c {
            '{' => depth += 1,
            '}' if depth == 0 => break,
            '}' => depth -= 1,
            ',' if depth == 0 => item_start = true,
            c if item_start && !c.is_whitespace() => {
                names.push(&group[i..]);
                item_start = false;
            }
            _ => {}
        }
    }
    names
}

/// The source without comments: each line cut at its first `//` that does not follow a `:` (a URL scheme, as in
/// `"https://..."`). Lines stay where they are, so offsets give line numbers.
fn strip_comments(source: &str) -> String {
    source
        .lines()
        .map(|line| {
            let cut = line.match_indices("//").map(|(i, _)| i).find(|&i| !line[..i].ends_with(':'));
            cut.map_or(line, |i| &line[..i])
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Every import in `source` (a file at `rel` under `src/`) that breaks the layer direction, as
/// `src/<rel>:<line>: <what>`.
fn violations(rel: &str, source: &str) -> Vec<String> {
    let Some(from) = file_layer(rel) else { return Vec::new() };
    let here = module_path(rel);
    let code = strip_comments(source);
    let mut out = Vec::new();
    let mut at = 0;
    while let Some(found) = code[at..].find(|c| c == 'c' || c == 's').map(|i| at + i) {
        at = found + 1;
        let before = code[..found].chars().next_back();
        if before.is_some_and(|c| c.is_alphanumeric() || c == '_' || c == ':') {
            continue;
        }
        let line = code[..found].matches('\n').count() + 1;
        let rest = &code[found..];
        // The paths from the crate root, each from its start; or, through `super::` inside a module, the top-level
        // module it lands in.
        let roots: Vec<&str> = if let Some(rest) = rest.strip_prefix("crate::") {
            items(rest)
        } else if rest.starts_with("super::") {
            let mut rest = rest;
            let mut base = here.clone();
            while let Some(r) = rest.strip_prefix("super::") {
                if base.pop().is_none() {
                    out.push(format!("src/{rel}:{line}: `super::` above the crate root"));
                }
                rest = r;
            }
            match base.first() {
                Some(top) => vec![top],
                None => items(rest),
            }
        } else {
            continue;
        };
        for root in roots {
            let target = ident_at(root);
            if NO_ACCESS.iter().any(|dir| rel.starts_with(dir)) && names_under(root, "base").contains(&"access") {
                out.push(format!("src/{rel}:{line}: a feature imports `base::access`"));
            }
            let allowed = match (from, module_layer(target)) {
                (_, None) => false,
                // the driver is neutral: it reaches the platform through `base::platform`'s traits only, and not
                // through the composition module, which holds the adapters and calls `driver::run`
                (_, Some(Layer::Adapter(_))) if rel.starts_with("driver/") => false,
                _ if rel.starts_with("driver/") && target == "compose" => false,
                (Layer::Adapter(own), Some(to)) => to == Layer::Ranked(1) || to == Layer::Adapter(own),
                (Layer::Ranked(n), Some(Layer::Ranked(m))) => m <= n,
                (Layer::Ranked(n), Some(Layer::Adapter(_))) => n == 4,
            };
            if !allowed {
                let what = match module_layer(target) {
                    None => format!("`{target}` has no layer"),
                    Some(to) => format!("{from:?} imports `{target}` ({to:?})"),
                };
                out.push(format!("src/{rel}:{line}: {what}"));
            }
        }
    }
    out
}

/// The folders whose files are features: they hold what the composition module gave them.
const FEATURES: &[&str] = &["core/", "services/", "driver/", "cli/"];

/// Every place in `source` (a file at `rel` under `src/`) where a feature names the OS (`target_os`) or the access
/// (`Access::`), outside comments, as `src/<rel>:<line>: <what>`.
fn platform_names(rel: &str, source: &str) -> Vec<String> {
    if !FEATURES.iter().any(|dir| rel.starts_with(dir)) {
        return Vec::new();
    }
    let code = strip_comments(source);
    let mut out = Vec::new();
    for (n, line) in code.lines().enumerate() {
        for name in ["target_os", "Access::"] {
            if line.contains(name) {
                out.push(format!("src/{rel}:{}: names `{name}`", n + 1));
            }
        }
    }
    out
}

/// Every `.rs` file under `dir`, as paths relative to `root` with `/` between folders.
fn sources(root: &Path, dir: &Path, out: &mut Vec<String>) {
    let mut entries: Vec<PathBuf> = std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().path()).collect();
    entries.sort();
    for path in entries {
        if path.is_dir() {
            sources(root, &path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            let rel = path.strip_prefix(root).unwrap();
            out.push(rel.components().map(|c| c.as_os_str().to_string_lossy()).collect::<Vec<_>>().join("/"));
        }
    }
}

fn src() -> (PathBuf, Vec<String>) {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    sources(&root, &root, &mut files);
    (root, files)
}

#[test]
fn layers_only_import_downwards() {
    let (root, files) = src();
    let found: Vec<String> =
        files.iter().flat_map(|rel| violations(rel, &std::fs::read_to_string(root.join(rel)).unwrap())).collect();
    assert!(found.is_empty(), "imports against the layer direction:\n{}", found.join("\n"));
}

#[test]
fn features_name_no_access_or_target_os() {
    let (root, files) = src();
    let found: Vec<String> =
        files.iter().flat_map(|rel| platform_names(rel, &std::fs::read_to_string(root.join(rel)).unwrap())).collect();
    assert!(found.is_empty(), "features that ask which platform they run on:\n{}", found.join("\n"));
    // planted: in each feature folder, and on the line it is on
    for dir in FEATURES {
        let found = platform_names(&format!("{dir}sample.rs"), "fn f() {}\n#[cfg(target_os = \"macos\")]\nfn g() {}\n");
        assert_eq!(found, vec![format!("src/{dir}sample.rs:2: names `target_os`")]);
        assert_eq!(platform_names(&format!("{dir}sample.rs"), "if a == Access::Ssh {}").len(), 1);
    }
    // an import of `base::access` from `core/`, `services/`, `driver/` or `cli/` is refused too, aliased or in a group
    // (`cli/` gets what it needs from `compose`)
    assert_eq!(violations("cli/sample.rs", "use crate::base::access::Os;").len(), 1);
    assert_eq!(violations("cli/sample.rs", "use crate::{base::{access::{Access, Os}, text}, compose};").len(), 1);
    assert_eq!(violations("core/sample.rs", "use crate::base::access::Access as A;").len(), 1);
    assert_eq!(violations("services/sample.rs", "use crate::{base::{access::Os, text}, services::theme};").len(), 1);
    assert_eq!(violations("driver/sample.rs", "fn f() { crate::base::access::detect(o, &f); }").len(), 1);
    assert_eq!(violations("core/sample.rs", "use crate::base::{text, model::Item};"), Vec::<String>::new());
    // `cli/` asks the composition module, and `base` holds the type
    assert_eq!(violations("cli/sample.rs", "use crate::compose::{opener, watcher_available};"), Vec::<String>::new());
    assert_eq!(violations("base/sample.rs", "use crate::base::access::Access;"), Vec::<String>::new());
    // what stays allowed: the composition module and the adapters, and a comment
    assert_eq!(platform_names("compose/mod.rs", "match (Os::Mac, Access::Ssh) {}"), Vec::<String>::new());
    assert_eq!(platform_names("mac/sample.rs", "#[cfg(target_os = \"macos\")]"), Vec::<String>::new());
    assert_eq!(platform_names("cli/sample.rs", "// the old `target_os` branch went to compose"), Vec::<String>::new());
}

#[test]
fn layer_map_covers_every_source_file() {
    let (root, files) = src();
    let unmapped: Vec<&String> = files.iter().filter(|rel| file_layer(rel).is_none()).collect();
    assert!(unmapped.is_empty(), "source files without a layer: {unmapped:?}");
    for (file, until) in EXCEPTIONS {
        assert!(root.join(file).is_file(), "the exception for {file} ({until}) names no file");
    }
}

#[test]
fn the_adapter_folders_are_scanned() {
    let (_, files) = src();
    for dir in ["mac/", "unix/", "portable/", "cdp/", "linux/", "wsl/", "driver/"] {
        assert!(files.iter().any(|f| f.starts_with(dir)), "no source file under src/{dir}");
    }
    // a portable adapter imports only `base` and its own folder
    assert_eq!(violations("portable/sample.rs", "use crate::services::state;").len(), 1);
    assert_eq!(violations("portable/sample.rs", "use crate::unix::tty;").len(), 1);
    assert_eq!(violations("portable/sample.rs", "use crate::base::platform::Opener;"), Vec::<String>::new());
    // the driver ranks with the entry points but imports no adapter
    assert_eq!(violations("driver/sample.rs", "use crate::mac::webview::MacWebView;").len(), 1);
    assert_eq!(violations("driver/sample.rs", "use crate::unix::shm;").len(), 1);
    let fine = violations("driver/sample.rs", "use crate::{base::platform::WebView, services::script};");
    assert_eq!(fine, Vec::<String>::new());
}

#[test]
fn compose_is_an_entry_module_and_the_new_folders_are_adapters() {
    // the composition module ranks with the entry points: it may import adapters and the features below it
    assert_eq!(file_layer("compose/mod.rs"), Some(Layer::Ranked(4)));
    assert_eq!(file_layer("compose/chrome.rs"), Some(Layer::Ranked(4)));
    assert_eq!(violations("compose/chrome.rs", "use super::locate_env; use crate::cdp::chrome;"), Vec::<String>::new());
    let fine = "use crate::{base::access::Access, services::state, mac::clipboard::Pasteboard, cdp::CdpWebView};";
    assert_eq!(violations("compose/mod.rs", fine), Vec::<String>::new());
    assert_eq!(violations("cli/sample.rs", "use crate::compose::viewer;"), Vec::<String>::new());
    // and the layers below it do not import it, nor does the driver: `compose` calls `driver::run` and holds the
    // adapters, so an import from the driver would be a cycle and a way into them
    assert_eq!(violations("services/sample.rs", "use crate::compose::choose;").len(), 1);
    assert_eq!(violations("driver/sample.rs", "use crate::compose::opener;").len(), 1);
    assert_eq!(violations("driver/sample.rs", "fn f() { crate::compose::current(); }").len(), 1);
    // `cdp/`, `linux/` and `wsl/` import only `base` and their own folder, and the driver imports none of them
    for adapter in ["cdp", "linux", "wsl"] {
        assert_eq!(violations(&format!("{adapter}/sample.rs"), "use crate::services::state;").len(), 1, "{adapter}");
        assert_eq!(violations(&format!("{adapter}/sample.rs"), "use crate::unix::tty;").len(), 1, "{adapter}");
        let fine = format!("use crate::{{base::platform::WebView, {adapter}::sample}};");
        assert_eq!(violations(&format!("{adapter}/sample.rs"), &fine), Vec::<String>::new(), "{adapter}");
        assert_eq!(violations("driver/sample.rs", &format!("use crate::{adapter}::sample;")).len(), 1, "{adapter}");
    }
}

#[test]
fn a_planted_upward_import_is_caught() {
    let found = violations("base/sample.rs", "use std::fmt;\n\nuse crate::services::page;\n");
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].starts_with("src/base/sample.rs:3: "), "{found:?}");
    // in a group, through `super::`, and from an adapter
    assert_eq!(violations("services/sample.rs", "use crate::{base::text, cli::link};").len(), 1);
    assert_eq!(violations("services/select/sample.rs", "use super::super::super::cli::link;").len(), 1);
    assert_eq!(violations("unix/sample.rs", "fn f() { crate::services::state::zoom(); }").len(), 1);
    // after a URL in a string on the same line: the `//` of `https://` starts no comment
    assert_eq!(violations("services/sample.rs", "let u = (\"https://x\", crate::cli::link::run_link);").len(), 1);
    // what the direction allows: lower layers, the same layer, `super::` inside it, and a comment
    let fine = concat!(
        "use crate::base::text;\n",
        "use crate::services::theme;\n",
        "use super::{Context, Screen};\n",
        "// crate::cli::link\n",
    );
    assert_eq!(violations("services/select/sample.rs", fine), Vec::<String>::new());
    assert_eq!(violations("cli/sample.rs", "use crate::unix::tty::UnixTty;"), Vec::<String>::new());
}
