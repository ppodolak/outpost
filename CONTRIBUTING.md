# Contributing to outpost

Thanks for helping. Bug reports, ideas and pull requests are all welcome.

## Getting started

```sh
git clone https://github.com/ppodolak/outpost
cd outpost
cargo run -- --demo        # the full client on made-up data, no account needed
```

The Rust version is pinned in `rust-toolchain.toml`; `rustup` installs it on
first build. The workspace has two crates:

- `crates/outpost-core`: API client, live socket, sign-in, cache, models
- `crates/outpost`: the command line and the full-screen client (`tui/`)

## Before you open a pull request

```sh
cargo fmt --all
cargo clippy --all-targets -- -D warnings
OUTPOST_CREDENTIAL_STORE=file cargo test
```

CI runs the same on Linux, macOS and Windows, plus a static Linux build and
`cargo deny` (licences, advisories, no OpenSSL).

- Keep changes focused; one topic per pull request.
- Add a test for behaviour you change. UI logic is tested through `App`
  (see `crates/outpost/src/tui/app.rs`), rendering through `TestBackend`.
- Every TUI action needs a matching subcommand: a test fails when a new
  `Command` has no command-line path.
- User-facing changes go in `CHANGELOG.md`.

## GraphQL operations

Queries live in `graphql/operations/*.graphql`; types are generated at build
time against the pruned `graphql/schema.graphql`. After adding or changing an
operation, refresh the schema from a signed-in account:

```sh
outpost debug schema           # rewrites graphql/schema.graphql from the live API
outpost debug schema --check   # what CI-style drift checking runs
```

## Screenshots and recordings

The GIFs in the README are recorded from the demo with
[vhs](https://github.com/charmbracelet/vhs); the scripts are in
`docs/tapes/`. After a visible change, re-record from the repo root:

```sh
vhs docs/tapes/chat.tape   # also desk.tape, cli.tape
```

The social preview is `.github/assets/social-preview.png`, rendered from the
HTML next to it.

## Decisions

Larger design choices are recorded in [`docs/adr/`](docs/adr/). If your change
alters one of them, add a new ADR (copy `docs/adr/template.md`) in the same
pull request.

## Reporting bugs

Use the issue form and include `outpost --version`, your OS and terminal.
For anything security-related, see [SECURITY.md](SECURITY.md) instead.
