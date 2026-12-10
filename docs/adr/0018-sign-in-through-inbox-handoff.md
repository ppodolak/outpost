# ADR-0018: Sign in through Inbox's browser hand-off when authentik tokens are unusable

- **Status:** accepted (production uses it; ADR-0017's direct flow stays available)
- **Date:** 2026-12-10
- **Author:** Paweł Podolak

## Context

Signing in directly with the `inbox-mobile` authentik client works, but in
production that provider encrypts its tokens (JWE: its JWKS publishes an
`enc` key). Inbox verifies signed tokens only, so it rejects them. Changing
authentik is not an option for now.

Inbox already runs a browser hand-off for its mobile app (`/native/login` →
web login → `/native/handoff` → `inbox://callback?code=…` →
`/native/consume`, the code bound to a PKCE verifier, valid 60 s). It returns
the Inbox web session's tokens, which are signed and which Inbox accepts.

## Decision

- Profiles get `login = "oidc" | "handoff"` (default `oidc`). The built-in
  `prod` profile uses `handoff`.
- `outpost login` with `handoff` opens `<api_url>/native/login?challenge=…&client=mobile`.
  The terminal cannot receive the `inbox://` link, so the user copies the
  page's "open it manually" link (or the bare code) into the terminal; outpost
  exchanges it at `/native/consume` with its verifier.
- No server or authentik change.

## Consequences

- The tokens belong to Inbox's confidential web client; outpost cannot
  refresh them. When the access token expires, outpost says so and asks for
  `outpost login`, which is quick while the browser is still signed in to
  Inbox (no password, one paste).
- One manual paste per sign-in, within a minute.
- When the provider stops encrypting tokens, switching `prod` back to `oidc`
  gives automatic refresh again (one line).
