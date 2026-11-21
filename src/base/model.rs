//! What peek shows and is told to show: the state file's items and mode, a clicked string sorted into a link peek
//! fetches (GitHub PR) or a file path, a fetched page, and what the viewer asks of the page's find and selection
//! scripts.
use crate::base::text::is_web_address;
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::str::FromStr;
use std::sync::LazyLock;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Mode {
    Rendered,
    Source,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Item {
    /// The path with the home folder as `~`, or the web address.
    pub label: String,
    pub path: Option<PathBuf>,
    pub url: Option<String>,
    pub line: Option<u32>,
}

/// Written by `peek link` / `peek action`, read by the viewer. A new `seq` means "look again".
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ViewState {
    /// Nanoseconds since the epoch, always larger than the previous state's.
    pub seq: u128,
    pub items: Vec<Item>,
    /// A click keeps the mode the state already holds; `peek action toggle` does not change it (the viewer runs
    /// the command).
    pub mode: Mode,
    /// One of `Action::COMMANDS` (its `as_str`), set by a herdr action for the viewer to run once: when it sees a new
    /// `seq`, not from the state it starts with. A click clears it.
    pub command: Option<String>,
}

/// What a key, a row-1 item or a herdr action asks the viewer to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Action {
    Toggle,
    Reload,
    Find,
    ZoomIn,
    ZoomOut,
    ZoomReset,
    Screenshot,
    Browser,
    Back,
    /// Open the zoom row (the bar's `…`).
    More,
    /// Leave the zoom row or the find row.
    Close,
    /// The find row's options.
    Case,
    Word,
    Regex,
    /// The find row's previous and next match.
    Prev,
    Next,
}

impl Action {
    /// The actions a herdr action may send to a viewer (`peek action <name>`, `ViewState.command`).
    pub const COMMANDS: [Action; 9] = [
        Action::Toggle,
        Action::Reload,
        Action::Find,
        Action::ZoomIn,
        Action::ZoomOut,
        Action::ZoomReset,
        Action::Screenshot,
        Action::Browser,
        Action::Back,
    ];

    const ALL: [Action; 16] = [
        Action::Toggle,
        Action::Reload,
        Action::Find,
        Action::ZoomIn,
        Action::ZoomOut,
        Action::ZoomReset,
        Action::Screenshot,
        Action::Browser,
        Action::Back,
        Action::More,
        Action::Close,
        Action::Case,
        Action::Word,
        Action::Regex,
        Action::Prev,
        Action::Next,
    ];

    /// The action's name: what `peek action` takes and the state file holds.
    pub fn as_str(self) -> &'static str {
        match self {
            Action::Toggle => "toggle",
            Action::Reload => "reload",
            Action::Find => "find",
            Action::ZoomIn => "zoom-in",
            Action::ZoomOut => "zoom-out",
            Action::ZoomReset => "zoom-reset",
            Action::Screenshot => "screenshot",
            Action::Browser => "browser",
            Action::Back => "back",
            Action::More => "more",
            Action::Close => "close",
            Action::Case => "case",
            Action::Word => "word",
            Action::Regex => "regex",
            Action::Prev => "prev",
            Action::Next => "next",
        }
    }
}

impl FromStr for Action {
    type Err = ();

    fn from_str(name: &str) -> Result<Action, ()> {
        Action::ALL.into_iter().find(|a| a.as_str() == name).ok_or(())
    }
}

static GITHUB_PR: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^https://github\.com/([^/\s]+/[^/\s]+)/pull/([0-9]+)").unwrap());
/// A trailing `:line` or `:line:col` after a file extension.
static LINE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(.+?\.\w+):([0-9]+)(?::[0-9]+)?$").unwrap());

const WRAPPERS: &[char] = &['"', '\'', '`', '(', ')', '[', ']', '<', '>', '{', '}'];
const TRAILING: &[char] = &['.', ',', ';', ':', '!', '?'];

#[derive(Clone, Debug, PartialEq)]
pub enum Target {
    /// `repo` is `owner/name`.
    GithubPr { repo: String, number: u64 },
    /// `text` is normalized (`services::resolve::normalize`); a web address that is not a GitHub PR stays a `Path` and
    /// starts with `http://` or `https://`.
    Path { text: String, line: Option<u32> },
}

impl Target {
    /// The web address of a link target (what `o` opens and what the cache is keyed by); `None` for a path.
    pub fn url(&self) -> Option<String> {
        match self {
            Target::GithubPr { repo, number } => Some(format!("https://github.com/{repo}/pull/{number}")),
            Target::Path { .. } => None,
        }
    }

    /// What messages call the target: `owner/name#number` for a PR, the text for a path.
    pub fn name(&self) -> String {
        match self {
            Target::GithubPr { repo, number } => format!("{repo}#{number}"),
            Target::Path { text, .. } => text.clone(),
        }
    }

    /// The `peek auth ...` command that registers the target's token; `None` for a path.
    pub fn auth_hint(&self) -> Option<String> {
        match self {
            Target::GithubPr { .. } => Some("peek auth github".into()),
            Target::Path { .. } => None,
        }
    }
}

pub fn classify(text: &str) -> Target {
    let (t, line) = split_line(text);
    if let Some(m) = GITHUB_PR.captures(&t) {
        if let Ok(number) = m[2].parse() {
            return Target::GithubPr { repo: m[1].to_string(), number };
        }
    }
    Target::Path { text: t, line }
}

/// `services::resolve::normalize`, also giving the line of a `:line[:col]` suffix. A web address keeps its `:port`.
pub(crate) fn split_line(text: &str) -> (String, Option<u32>) {
    let t = text.trim();
    let mut t = t.strip_prefix("file://").unwrap_or(t);
    let mut line = None;
    loop {
        let before = t;
        t = t.trim_matches(WRAPPERS).trim_end_matches(TRAILING);
        if !is_web_address(t) {
            if let Some(m) = LINE.captures(t) {
                line = line.or_else(|| m[2].parse().ok());
                t = m.get(1).unwrap().as_str();
            }
        }
        if t == before {
            return (t.to_string(), line);
        }
    }
}

/// A fetched page, as the link cache stores it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Fetched {
    pub title: String,
    /// Body HTML (what goes inside peek's page template).
    pub html: String,
    pub url: String,
    /// RFC 3339.
    pub fetched_at: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct FindQuery {
    pub text: String,
    pub case: bool,
    pub word: bool,
    pub regex: bool,
}

impl FindQuery {
    /// Turn option `Case`, `Word` or `Regex` on or off. Whole word and regular expression exclude each other, as in
    /// IntelliJ's and Xcode's find (a pattern sets its own word bounds); match case goes with either. Other actions
    /// change nothing.
    pub fn toggle(&mut self, option: Action) {
        match option {
            Action::Case => self.case = !self.case,
            Action::Word => {
                self.word = !self.word;
                self.regex &= !self.word;
            }
            Action::Regex => {
                self.regex = !self.regex;
                self.word &= !self.regex;
            }
            _ => {}
        }
    }

    /// Whether option `Case`, `Word` or `Regex` is on; false for any other action.
    pub fn is_on(&self, option: Action) -> bool {
        match option {
            Action::Case => self.case,
            Action::Word => self.word,
            Action::Regex => self.regex,
            _ => false,
        }
    }
}

/// What the selection script does; points are document CSS px (from the document's top left).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SelOp {
    /// The button went down: the selection starts at the point. Reply `null`.
    Press { x: f64, y: f64 },
    /// Select the word at the point. Reply: the selection's rectangles.
    Word { x: f64, y: f64 },
    /// Select from where the press was to the point. Reply: the selection's rectangles.
    Extend { x: f64, y: f64 },
    /// The selection's rectangles again (after a re-layout). `[]` without a selection.
    Rects,
    /// The selected text, or `null` without a selection: rendered text as Safari copies it, in the source view the
    /// file's lines without line numbers.
    Text,
    /// Forget the selection. Reply `null`.
    Clear,
}
