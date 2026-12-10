# ADR-0019: Forward and new email through Inbox's public API and its official SDK

- **Status:** accepted
- **Date:** 2026-12-10
- **Author:** Paweł Podolak

## Context

Inbox's app API (GraphQL) has no forward and no "new email" operation.
Inbox's public REST API (`/v1`) has both, and Elastic Email publishes an
official Rust SDK for it (`ElasticEmailInbox` on crates.io). That API takes an
organization API key, not a user session, and acts as the user who created
the key. It covers the help desk only: no team chat, no live updates.

## Decision

- outpost uses the SDK for exactly two things: forwarding an email
  (`desk forward`, `F` in Desk) and sending a new email (`desk send`).
  Everything else stays on the signed-in session (ADR-0003, ADR-0018).
- The key comes from `OUTPOST_API_KEY` or the profile's `api_key_command`
  (argv whose stdout is the key), like the client secret (ADR-0004). It is
  never read from the config file itself.
- The SDK is built with `rustls` only (no OpenSSL, ADR-0002's static builds).

## Consequences

- Without a key these two commands explain how to set one; the rest works.
- Mail sent this way is attributed to the key's creator, who may not be the
  signed-in user.
- A second reqwest version (0.13, the SDK's) is in the build.
