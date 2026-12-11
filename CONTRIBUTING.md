# Contributing to Shelfmark

Thanks for taking the time to contribute. Shelfmark is a native macOS app written in Rust and GPUI, so the development workflow is macOS-only.

## Setup

Requirements:

- macOS 14 or newer
- Rust 1.100 or newer (install via [rustup](https://rustup.rs))
- Xcode command line tools (`xcode-select --install`)

```bash
git clone https://github.com/beingbalveer/shelfmark.git
cd shelfmark
cargo build
```

`cargo run` starts the app without a bundle. Use `./scripts/run-debug.sh` to build and launch a proper debug `.app` so the Dock, app switcher, and Finder integration show the real icon and name.

## Before you open a pull request

Run the same checks as CI:

```bash
cargo fmt --check
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked
cargo build --release --locked
cargo +1.100.0 check --locked --all-targets   # the MSRV job runs this on 1.100.0
cargo deny check                              # license, advisory, bans, and sources gates
```

CI also regenerates `THIRD_PARTY_LICENSES.md` and fails if the result differs. After changing dependencies, regenerate and commit it:

```bash
cargo about generate --locked --fail -o THIRD_PARTY_LICENSES.md about.hbs
```

If you changed the UI, include a screenshot in the pull request. If you changed the icon vector (`resources/AppIcon.svg`), regenerate every raster asset:

```bash
./tools/render-icon.sh
```

Do not hand-edit the generated PNGs or `AppIcon.icns`.

## Pull requests

- Keep a pull request focused on one change.
- Describe the problem and the approach, not just the files touched.
- Add or update tests when behavior changes, especially in `store.rs`, `fuzzy.rs`, and the persistence paths.
- Update `README.md` or `CHANGELOG.md` when the change affects users.
- Make sure the working tree is clean apart from your intended changes and that no generated build output is committed.

## Process

Shelfmark is issue-driven. An issue moves `backlog` → `todo` → plan → `building` → `reviewing` → `ready_to_merge` → `done`; the full flow, label taxonomy, and branch-protection rules are in [docs/PROCESS.md](docs/PROCESS.md).

Definition of Ready — before work starts, the issue has a problem statement with evidence, verifiable acceptance criteria, explicit non-goals, screenshots for UI changes, and a linked issue or milestone.

Definition of Done — before merge, the PR verifies every acceptance criterion, adds tests for new behavior, has a `CHANGELOG.md` entry for user-visible changes, updates docs, passes the required CI checks, has one approval, and resolves every conversation. Merge with squash so `main` keeps a linear history.

`main` is protected: a pull request, one approval, the `check`, `msrv`, and `licenses` checks, conversation resolution, and linear history are required. Force pushes and deletion of `main` are blocked.

Maintainers apply that configuration with `./scripts/setup-github.sh` (or the manual steps in [docs/PROCESS.md](docs/PROCESS.md)).

## Commit messages

Use the imperative mood in the subject line, for example:

```
Add folder drag-to-reparent
Fix session restore after a missing file
```

By contributing, you agree that your contribution is licensed under the repository's [MIT License](LICENSE).
