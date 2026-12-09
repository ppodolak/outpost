# ADR-0002: Rust with ratatui, tokio and a small dependency set

- **Status:** accepted
- **Date:** 2026-12-09
- **Author:** Paweł Podolak

## Context

outpost must ship as one binary per platform (macOS, Linux; x86_64, aarch64),
start fast, and hold a long-lived WebSocket alongside HTTP requests and a
terminal UI without blocking. Options were Go + Bubble Tea, Rust + ratatui,
TypeScript + Ink.

## Decision

**Rust (stable, edition 2024), async on tokio, UI on ratatui + crossterm.**

One Cargo workspace, two crates to start:

```
outpost/
├── Cargo.toml            # workspace
├── crates/
│   ├── outpost-core/     # API clients, auth, cache, config, domain types, event bus
│   └── outpost/          # binary: clap commands + TUI
├── graphql/              # pruned schema.json + .graphql operations
└── docs/
```

A third crate is added only when a boundary proves itself (for example if the
TUI grows big enough that compile times hurt).

Dependencies (each needs a reason; adding one outside this list needs an ADR
or a line in an existing one):

| Need | Crate | Why this one |
|---|---|---|
| async runtime | `tokio` | de-facto standard; needed by reqwest and socket client |
| TUI | `ratatui`, `crossterm` | maintained, used by iamb, gitui, yazi; crossterm works on macOS + Linux |
| CLI parsing | `clap` (derive) | subcommands, completions via `clap_complete` |
| HTTP | `reqwest` (rustls, no OpenSSL) | static musl builds without system OpenSSL |
| GraphQL types | `graphql_client` (codegen, from M1) | typed queries from the committed pruned schema |
| GraphQL parsing | `graphql-parser` | find the root fields operations use, to prune the schema |
| Socket.IO v4 | own client on `tokio-tungstenite` (rustls) | `rust_socketio` 0.6 requires `native-tls` (OpenSSL on Linux), which breaks static musl builds; websocket-only Engine.IO 4 is ~150 lines |
| SQLite | `rusqlite` (`bundled`) | no system libsqlite; sync API behind `spawn_blocking` |
| Secrets | `keyring` | macOS Keychain, Linux Secret Service |
| OIDC/PKCE | `reqwest` + `sha2`, `base64`, `getrandom` | four form posts; direct control over `invalid_client` / `invalid_grant` handling |
| Serialization | `serde`, `serde_json`, `toml` | config and wire formats |
| Markdown | `pulldown-cmark` | CommonMark, event stream maps to ratatui spans |
| HTML mail | `html2text` | mature HTML-to-text for email bodies |
| Code highlight | `syntect` (default-fancy off, `regex-onig` off) | code blocks in messages |
| Errors | `anyhow` (binary), `thiserror` (core) | standard split |
| Logs | `tracing`, `tracing-subscriber` | file logging; stdout is the UI |
| Paths | std (`paths.rs`) | three directories do not need a crate |
| Fuzzy match | `nucleo-matcher` | fast fuzzy for the switcher (post-MVP) |
| Browser open | std `Command` | `open` / `xdg-open` / `$BROWSER` |

**Concurrency model:** one tokio runtime. The core owns tasks (socket, sync,
send queue) and publishes domain events on a `tokio::sync::broadcast` bus. The
TUI runs its own loop: terminal input + bus events + tick, folds them into one
`App` state, renders. No shared mutable state between tasks except through
messages and the SQLite cache.

**Toolchain:** `rustfmt`, `clippy -D warnings`, `cargo test`, `cargo deny`
(licenses, advisories) in CI. MSRV = current stable at release, pinned in
`rust-toolchain.toml`.

## Alternatives considered

| Option | Pros | Cons |
|--------|------|------|
| Rust + ratatui (chosen) | Single static binary; fast start; strong TUI ecosystem (iamb proves the chat case); memory-safe | Slower to write; async + borrow checker learning curve; GraphQL/Socket.IO crates less mature than JS |
| Go + Bubble Tea | Fast to write; easy cross-compile | Team chose Rust; Elm-style Bubble Tea gets awkward with many panes |
| TypeScript + Ink | Reuse `@repo/shared-types`, official socket.io client | Node runtime or bun-compiled 50+ MB binary; slow start; Ink weak at large lists |

## Consequences

- GraphQL types come from a vendored schema, not from monorepo TS types
  (ADR-0003 covers sync).
- The Socket.IO client is ours. The M0 spike verified it against a socket.io
  4.8 server: auth payload, events with arguments, ping/pong, reconnect,
  refused token. Binary events are not decoded yet.
- `cargo deny` bans `openssl-sys` and `native-tls` so the static build cannot
  regress.
- rustls everywhere means no OpenSSL on Linux; musl static builds work.
