# Contributing to peek

Bug reports, fixes and features are welcome. This page covers what a change needs to be merged.

## Reporting a bug

Open an issue with what you did, what you expected and what happened, and attach the logs:

- `viewer.log` in `/tmp/peek-<uid>/<project>/<session>/` for the viewer;
- `~/.local/state/peek/watch.log` for select to open.

Say which column of [Supported platforms](README.md#supported-platforms) you are in (macOS, a Linux desktop, WSL2 or
SSH) and which terminal shows herdr.

## Building and running your change

You need a Rust toolchain. Build in the checkout and link it as the plugin:

```sh
cargo build --release
herdr plugin link "$PWD"
```

A build in the checkout always wins over a release binary, so herdr runs your change from then on. If peek is
installed from the marketplace, run `herdr plugin uninstall nyjin.peek` first, so the linked checkout is the one herdr
runs.

## Tests

- Run `cargo test` before every commit. On macOS it includes the WebKit tests (`tests/mac_*`); Linux skips them.
- `scripts/test-linux.sh [cargo test args]` runs the tests in a Linux container (Docker on the `colima` context).
- CI runs `cargo test` on Linux and macOS for every branch and pull request.
- A fix comes with a test that fails before it. Test at the boundary, with the smallest input that crosses it.

## Commits and releases

- Commit messages follow [Conventional Commits](https://www.conventionalcommits.org/). The type decides the release
  made when the commit reaches `main`: `feat` a minor version, `fix` and `perf` a patch, other types none.
- Do not edit the versions in `Cargo.toml` or `herdr-plugin.toml`; the release workflow writes them.

## Writing

- Everything in the repository is in English: code, comments, messages, docs and commit messages. Korean appears only
  in `*.ko.md` files, and in tests where it does a job (sample text), with an English comment saying why.
  `cargo test` checks this.
- When a change alters what a user sees, update `README.md` and `README.ko.md` in the same pull request.

## Where to start

[`CLAUDE.md`](CLAUDE.md) describes how the code is laid out in layers, and which layer a change belongs in.
