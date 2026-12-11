# ADR-0021: Stay signed in with Inbox's web session, as the desktop app does

- **Status:** accepted (replaces the token part of ADR-0018)
- **Date:** 2026-12-11
- **Author:** Paweł Podolak

## Context

ADR-0018 signed in through Inbox's browser hand-off as the mobile client,
which returns the web session's access token. Nothing in Inbox can renew that
token for a native client (the mobile app stores the refresh token but never
uses it), so outpost was signed out after a few hours.

Inbox's desktop app uses the same hand-off with `client=desktop`. It gets the
**web session cookie** instead: a 30-day rolling session in which the server
refreshes the authentik tokens itself. The API and the Socket.IO server accept
that cookie.

## Decision

- `login = "handoff"` (the built-in `prod` profile) uses `client=desktop`.
  `/native/consume` answers with `Set-Cookie` and a redirect; outpost keeps the
  cookies (chunked ones too) in the keychain and does not follow the redirect.
- Requests carry the cookie; every `Set-Cookie` in an answer is merged and
  saved, so the rolling session and refreshed tokens are kept.
- The socket handshake sends the cookie header instead of a token.
- When the server refuses the session (or there is none), a command run in a
  terminal asks "Sign in now?" and continues after signing in.

## Consequences

- A session lasts as long as it does for the desktop app: 30 days from last
  use.
- The cookie is the user's Inbox web session; it is stored like the tokens
  were (keychain, or a 0600 file).
- If Inbox enforces one active session per user, signing in on the web again
  can end outpost's session; outpost then asks to sign in.
- Bearer tokens remain for `OUTPOST_TOKEN` and `login = "oidc"` profiles.
