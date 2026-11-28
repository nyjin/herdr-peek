# peek: GitHub PR links open in the browser (short design)

Date: 2026-11-28. Status: approved by the user on 2026-11-28. Runs after the `layered-core` branch merges, before the
Linux work.

## Intent

The user wants GitHub pull-request links opened in the web browser, like every other web address, instead of being
fetched through the GitHub API and rendered in peek's viewer. Doing that removes a whole subsystem the in-viewer PR
page needed, which the browser does by itself:

- an HTTP client for the GitHub API;
- a token, the `peek auth github` command, and the macOS Keychain store;
- a private on-disk cache;
- an error page per failure;
- the tests with a fake GitHub server.

That subsystem is about 300 lines of code and 370 lines of tests. Removing it also removes the token store that the
Linux and WSL2 work would have needed: WSL2 usually has no running keyring.

## Approaches

| | Approach | Verdict |
|---|---|---|
| A | PR addresses take the web-address path. The fetch stack, the token store, `peek auth` and their dependencies are removed | **Chosen** |
| B | Route PR addresses to the browser, but keep the fetch code for later | Rejected: dead code that every later change must keep compiling and tested |

## Behaviour after the change

- **A PR address clicked in a Claude pane** goes to the opener (`$PEEK_OPEN`, else `open`) as any web address does.
  No viewer pane opens for it. A PR address inside a page shown by peek already opens in the browser, and that stays
  the same.
- **`peek auth`** is no longer a command. It gets the usage message and exit code 2, like any unknown command.
- **What earlier versions left on disk** is no longer read or written by peek: the token stored in the Keychain
  (service `peek`) and `~/.cache/peek/links/`. The README says how to remove them by hand.
- **An older viewer state** may hold an item with a web address and no path, written by an older `peek link` before
  the update. Reading it must not crash. The viewer shows "Nothing to show" for it, as it does for an item it cannot
  open.

## What goes

- **`services/fetch/`:** `mod.rs`, `github.rs`, `cache.rs`; and `tests/fetch.rs`.
- **The model:** `base::model::Fetched`; the `Target::GithubPr` variant and its regex. `Target` keeps its path and
  web-address meaning: with one variant left, the builder may make it a struct.
- **The PR naming and auth helpers on `Target`:** `name`, `auth_hint`.
- **The token store:** `base::platform::TokenStore`, `Platform.tokens`, `mac/keychain.rs`, `cli/auth.rs`, and
  `main.rs`'s `auth` branch and usage text.
- **The core:**
  - `Item.url`;
  - `Effect::Fetch`, `Event::Fetched`, `fetch_link` (core and driver), `Document::fetched`;
  - `theme_ask`'s link-reload branch, with its decision-9 link test;
  - `browser()`'s web-address branch;
  - `page`'s `Doc::Fetched` and `fetched_page`.
- **Dependencies:** `ureq`, `security-framework`, and the dev-dependency `tiny_http`. `sha2` stays, since `cli/watch`
  uses it.

## Constraints

- **Checks:** English only; `cargo test` on macOS and `scripts/test-linux.sh`; `tests/layers.rs` stays green.
- **Commits:** Conventional Commits with the `Co-Authored-By` line. The behaviour change is a `feat:`, a minor
  release (0.x, so not a major one); the removal commits are `refactor:`.
- **Docs:** `README.md`, `README.ko.md`, the current design doc
  (`docs/superpowers/specs/2026-11-15-peek-webkit-viewer-design.md`), the layered-core spec's adapter table (drop
  `TokenStore` and its WSL2 keyring note), and `CLAUDE.md` if it names any of this.

## Tests

- **`peek link`** with a PR address calls the opener, checked with a fake `$PEEK_OPEN` that records its argument. It
  writes no state file and opens no viewer pane.
- **`peek auth github`** exits 2 with the usage message.
- **The viewer** given a state item without a path shows "Nothing to show", and does not crash.
- **The existing link and core tests** are updated. Those that only exercised the fetch path are removed together
  with it, not rewritten.
