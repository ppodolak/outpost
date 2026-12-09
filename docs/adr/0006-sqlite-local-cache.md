# ADR-0006: SQLite cache as the client's read model

- **Status:** accepted
- **Date:** 2026-12-09
- **Author:** Paweł Podolak

## Context

Terminal users expect instant start, scrollback without spinners, and commands
like `outpost unread --json` that return in milliseconds. nchat and aerc show
that a local cache makes this possible. Network is the source of truth; the
client must never invent state.

## Decision

**One SQLite database per profile (and per workspace post-MVP) at
`$XDG_CACHE_HOME/outpost/<profile>.db`, used as a cache and read model.**

- `rusqlite` with `bundled`, WAL mode, `foreign_keys=ON`, one writer task
  owning the connection, reads via a small pool through `spawn_blocking`.
- Tables (initial): `users`, `teams`, `channels` (Team Chat channels and DMs),
  `inboxes` (Help Desk), `conversations` (chat + desk, with `kind`),
  `messages`, `reactions`, `attachments` (metadata only, no bytes), `tags`,
  `read_state`, `drafts`, `sync_state` (per conversation: newest/oldest
  fetched message id and fetched-at), `outbox` (pending sends),
  `meta` (schema version, inbox schema hash).
- **Migrations:** numbered SQL files embedded with `include_str!`, applied in
  a transaction at start; `PRAGMA user_version` records the version.
- **Cache is disposable.** Any migration failure or schema mismatch moves the
  file aside and rebuilds from the network. Drafts and outbox live in the same
  DB but are copied over before the rebuild. `outpost cache clear` deletes it.
- **Sync rules:** on open, show cached messages, then fetch newer since the
  newest cached id; scroll up fetches older pages; socket events upsert.
  Every displayed conversation records `fetched_at`; data shown older than
  the last successful sync is marked stale in the status bar while offline.
- **Retention:** keep the last 2,000 messages per conversation and 90 days by
  default (`cache.max_messages_per_conversation`, `cache.max_age_days`),
  pruned at start.
- **Search:** FTS5 virtual table on message text for instant local search;
  `/` in the TUI searches locally first, then server search on Enter.
- **Outbox:** sends are written to `outbox` with a client-generated id, sent,
  and reconciled with the server message when the echo or response arrives.
  Failed sends stay visible with a retry action; nothing is silently dropped.

## Alternatives considered

| Option | Pros | Cons |
|--------|------|------|
| SQLite cache (chosen) | Instant start, offline read, local FTS, scripts fast | Invalidation and migrations to maintain |
| Memory only | No persistence bugs | Slow start, no offline, every command hits the network |
| sled / redb KV | Pure Rust | No FTS, ad-hoc querying, hand-rolled indexes |

## Consequences

- Cached messages are personal data on disk: file mode 0600, documented in
  README; `outpost logout` deletes the profile's cache by default
  (`--keep-cache` to keep).
- Every feature must define how socket events update its tables; tests cover
  upsert idempotency (same event twice = same state).
