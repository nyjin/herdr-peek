# PR links in the browser: implementation plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or
> superpowers:executing-plans to implement this plan task by task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** GitHub PR addresses open in the browser like other web addresses. The fetch-and-render stack (GitHub API
client, cache, token store, `peek auth`) is removed.

**Architecture:** First the behaviour: `peek link` and the viewer stop sending PR addresses to the fetch path. Then
the now-unused stack goes, layer by layer: core and driver effects, services, base types, the adapter and the CLI,
the dependencies. Last, the docs.

**Tech Stack:** Rust 2021, one crate (layered: base, services, core, entry, adapters).

**Spec:** `docs/superpowers/specs/2026-11-28-peek-pr-links-in-browser-design.md`.

**Branch:** `pr-links-in-browser` in `.worktrees/pr-links-in-browser`, from `main` after `layered-core` has merged.

## Global Constraints

- Everything in the repository is English; `tests/language.rs` enforces it.
- Each task ends with these green and quiet: `cargo build` without warnings, `cargo test` on macOS,
  `scripts/test-linux.sh`, `cargo build --release`, and `tests/layers.rs`.
- Commits follow Conventional Commits. Each message ends with `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>`.
  The behaviour change is `feat:`; removals are `refactor:`; docs are `docs:`.
- No new crates. `ureq`, `security-framework` and `tiny_http` are removed; `sha2` stays.
- Nothing else in the viewer changes behaviour.

## Review Focus

1. **A PR address clicked in a Claude pane opens the browser** and no viewer pane, and no state file is written for
   it.
2. **A state file written by an older peek**, holding an item with a web address and no path, does not crash the
   viewer, which shows "Nothing to show".
3. **`peek auth github` now gets the usage error** (exit 2), not a panic or a silent success.
4. **Nothing still names the removed pieces:** code, docs, tests, comments, the layer map, `herdr-plugin.toml`
   comments.
5. **The other web-address and file paths are unchanged:** Jira and Confluence addresses, `…/blob/…` addresses, local
   files with `:line`.

---

### Task 1: PR addresses take the web-address path

**Files:**
- Modify: `src/base/model.rs` (`Target`, `classify`, `GITHUB_PR`), `src/cli/link.rs` (`run_link`).
- Modify the viewer: `src/core/ext/document.rs` (opening an item without a path), `src/core/ext/links.rs`
  (`browser`), `src/core/ext/theme_ask.rs` (the link reload).
- Test: `tests/link.rs`, `tests/model.rs`, the core test files.

**Interfaces:**
- **`classify(text) -> Target`** has no PR variant left. A web address, PR or not, is the web-address case that
  `run_link` hands to `CommandOpener::from_env().open`.
- **`Item.url` is removed.** An item without a path shows "Nothing to show".

- [ ] **Step 1: Write the failing tests.**
  - `a_pr_address_opens_in_the_browser`: `peek link` with `https://github.com/acme/app/pull/42`, under a fake
    `$PEEK_OPEN` that records its argument. The fake gets the address; no state file appears; the fake herdr sees no
    `open_viewer`.
  - `a_state_item_without_a_path_shows_nothing_to_show` (core).
  - Update `classify_targets` for the PR address (now the web-address case).
- [ ] **Step 2:** The tests fail.
- [ ] **Step 3:** Implement. Remove the core's PR branches that become unreachable:
  - `fetch_link` and its callers;
  - `Effect::Fetch`, `Event::Fetched`, `Document::fetched`;
  - the link reload in `theme_ask`;
  - `browser()`'s address branch.

  Remove with them the tests that only exercised these, including decision 9's link-reload test. Keep the driver's
  `fetch_link` and the services for Task 2 only where removing them belongs there.
- [ ] **Step 4:** All checks green. In a pty, a link click on a PR address with the fake opener shows the address
  passed and no viewer.
- [ ] **Step 5: Commit** as `feat: GitHub PR links open in the browser`.

### Task 2: Remove the fetch stack and the token store

**Files:**
- Delete: `src/services/fetch/` (`mod.rs`, `github.rs`, `cache.rs`), `tests/fetch.rs`, `src/mac/keychain.rs`,
  `src/cli/auth.rs`.
- Modify:
  - `src/base/model.rs` (`Fetched`, `Target::name`/`auth_hint`);
  - `src/base/platform.rs` (`TokenStore`, `Platform.tokens`);
  - `src/driver/mod.rs` (`fetch_link`);
  - `src/services/page.rs` (`Doc::Fetched`, `fetched_page`);
  - `src/services/mod.rs`, `src/cli/mod.rs`, `src/mac/mod.rs`;
  - `src/main.rs` (`auth` and its usage text);
  - `Cargo.toml` (`ureq`, `security-framework`, `tiny_http`);
  - `tests/layers.rs` if its map names these files.
- Test: `tests/skeleton.rs` or `tests/link.rs` (the CLI usage).

- [ ] **Step 1: Write the failing test.** `auth_is_not_a_command`: `peek auth github` exits 2 and prints the usage,
  which no longer lists `auth`.
- [ ] **Step 2:** It fails.
- [ ] **Step 3:** Remove the stack. `cargo build` must name nothing removed. Then grep `src/`, `tests/` and
  `Cargo.toml` for `fetch`, `Fetched`, `TokenStore`, `keychain`, `Keychain`, `auth`, `GithubPr`, `ureq` and
  `tiny_http`. Only unrelated hits may remain, and say which in the report.
- [ ] **Step 4:** All checks green. `cargo tree` no longer lists `ureq` or `security-framework`.
- [ ] **Step 5: Commit** as `refactor: drop the GitHub fetch, its cache and the token store`.

### Task 3: Docs

**Files:**
- Modify:
  - `README.md` and `README.ko.md`: the PR row, the "GitHub token" section, the cache folder line. Add one short
    note on removing an earlier token and cache by hand.
  - The current design doc (`docs/superpowers/specs/2026-11-15-peek-webkit-viewer-design.md`): the PR flow, the
    fetch module, the token.
  - `docs/superpowers/specs/2026-11-21-peek-layered-core-design.md`: the adapter table's `TokenStore` row and the
    WSL2 keyring note, as a dated "since 2026-11-28" line, not a rewrite.
  - `CLAUDE.md` and the comments in `herdr-plugin.toml`, wherever they name any of this.

- [ ] **Step 1:** Rewrite what the change made false. The manual removal note: `security delete-generic-password -s peek`
  and `rm -rf ~/.cache/peek/links`.
- [ ] **Step 2:** `cargo test` (`tests/language.rs`) passes.
- [ ] **Step 3: Commit** as `docs: PR links open in the browser`.

### Hand check (the user)

Click a GitHub PR address in a Claude pane: the browser opens it and no viewer pane appears. Then click a local file
and a Jira or other web address, to see that nothing else changed.
