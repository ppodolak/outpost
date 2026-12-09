# ADR-0003: Talk to Inbox as a signed-in user over GraphQL and Socket.IO

- **Status:** accepted
- **Date:** 2026-12-09
- **Author:** Paweł Podolak

## Context

Inbox offers two ways in:

1. **The app API** used by the web, desktop and mobile apps: GraphQL over HTTP
   (file uploads as GraphQL multipart requests) and Socket.IO v4 for realtime
   events (messages, threads, reactions, typing, presence, read state,
   counters, pins, tags). Native apps authenticate with an authentik-issued
   JWT as `Authorization: Bearer` and as the Socket.IO handshake `auth.token`.
2. **The public REST API `/v1`** with organization API keys: Help Desk
   inboxes, conversations, messages, sending, tags and an event feed. It does
   not cover Team Chat, and a key acts as the user who created it.

outpost is a personal client: it must act as the person using it, see Team
Chat, and get realtime typing and presence. Only the app API provides that.
outpost is built without access to Inbox source code; it knows Inbox only
through what the running API exposes.

## Decision

**Use the app API with the user's own Bearer token, as the mobile app does.**

- **GraphQL** for all reads and writes, Team Chat and Help Desk alike. One
  client, one auth, one error model. Attachments upload through the GraphQL
  multipart request spec.
- **Socket.IO v4** on the default namespace with `transports: ["websocket"]`
  only (no long-polling fallback, so no reliance on sticky sessions), token
  in `auth.token`. Events update the cache and the UI.
- **Schema by introspection.** `outpost debug schema` uses the profile's
  session, runs the standard introspection query, prunes the result to the
  types reachable from the root fields of `graphql/*.graphql` operations,
  drops all descriptions, and writes `graphql/schema.json`.
  `--full` prints the unpruned schema to stdout for local exploration; it is
  never committed. Only the pruned schema is committed, so the public repository does
  not publish more of the API than outpost uses. `graphql_client` compiles
  the operations at build time, so a removed field breaks the build, not the
  user.
- **Socket event payloads** have no schema; each event used is a typed serde
  struct in `outpost-core/src/realtime/events.rs` with `#[serde(default)]` on
  optional fields and unknown fields ignored. Shapes are learned by observing
  the live socket (`outpost debug socket` dumps events as NDJSON). An event
  that fails to decode is logged and triggers a resync of the affected
  conversation instead of being dropped silently.
- **Drift check:** re-run `outpost debug schema` and `cargo check`; a diff
  in `graphql/schema.json` or a build failure is drift. Run before every
  release and weekly by a maintainer.
- **Resync on reconnect:** after any socket reconnect, the client refetches
  counters and the visible conversations since the last seen message id;
  missed events are never assumed delivered.

The public `/v1` API is not used in v1. Post-MVP, `outpost watch` may gain an
API-key mode on `/v1/events` for bots and CI where no person signs in.

## Alternatives considered

| Option | Pros | Cons |
|--------|------|------|
| App API as the user (chosen) | Parity with mobile; realtime typing/presence; acts as the person | Not a versioned contract; drift must be tracked |
| Public `/v1` only | Versioned, documented | No Team Chat; acts as the key creator; no typing/presence |
| Hybrid: `/v1` for Help Desk, GraphQL for chat | Help Desk on a stable contract | Two auth schemes, two error models, two caches of one conversation |
| Copy the schema from Inbox source | Exact | outpost must not depend on Inbox source; publishes the whole internal API |
| Hand-written schema of used types | No introspection needed | Manual upkeep; mistakes found only at runtime |

## Consequences

- Introspection must stay enabled for signed-in users on each environment
  outpost targets. If Inbox disables it, the fallback is the hand-written
  schema option above.
- Inbox changes to GraphQL or socket events can break outpost; the build-time
  check, drift check and tolerant event decoding limit the damage.
