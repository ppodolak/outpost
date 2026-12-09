# ADR-0004: Authentication — existing native OIDC client, secret supplied by the user, loopback PKCE and device-code fallback

- **Status:** accepted
- **Date:** 2026-12-09
- **Author:** Paweł Podolak

## Context

ADR-0003 requires an authentik-issued JWT that Inbox accepts as
`Authorization: Bearer`. Inbox accepts tokens only from the authentik
OIDC clients it already knows, one of which is the native (mobile) client.
outpost must not require any change to Inbox.

That native client is **confidential**: authentik requires its client secret
at the token endpoint. A secret compiled into a public binary is not a secret,
so outpost cannot ship it.

A terminal client also cannot receive a custom-scheme redirect, and is often
used over SSH where no browser exists on the same machine.

## Decision

**outpost authenticates as the existing native client. The user supplies the
client id and secret; outpost never ships them.** Endpoints come from OIDC
discovery on the profile's issuer, never from concatenated paths.

### Client credentials

- `client_id` lives in the profile (ADR-0007); it is not secret.
- The secret is read, first match wins, from:
  1. `OUTPOST_CLIENT_SECRET` (for CI and one-off use);
  2. `client_secret_command` in the profile — an argv array whose stdout is
     the secret, e.g. `["pass", "show", "inbox/outpost"]` or
     `["op", "read", "op://Work/inbox/secret"]`;
  3. the keyring entry `outpost/<profile>/client-secret` (ADR-0005), set by
     `outpost login`, which prompts for it (no echo) when none of the above is
     present.
- A plain `client_secret = "…"` key in `config.toml` is **refused** with a
  message pointing to the three options: config files end up in public
  dotfile repositories.
- The secret is sent only to the token, device-authorization and revocation
  endpoints from discovery, over HTTPS (HTTP allowed only for `localhost`
  issuers in the `local` profile). It is never logged or printed.

### Flows

1. **Default: authorization code + PKCE (S256) with loopback redirect**
   (RFC 8252 §7.3). `outpost login` binds `127.0.0.1:0` (random port), opens
   the system browser (`open` on macOS, `xdg-open` on Linux) at the authorize
   URL with `redirect_uri=http://127.0.0.1:<port>/callback`, `state` and
   `code_challenge`; waits up to 5 min for the callback; checks `state`;
   exchanges the code with client id + secret + verifier; serves a plain
   "You can close this tab" page.
2. **Fallback: device authorization grant** (RFC 8628). Used with `--device`,
   or automatically when no browser can be opened (`$SSH_CONNECTION` set and
   no `$BROWSER`; on Linux no `$DISPLAY`/`$WAYLAND_DISPLAY`; or the opener
   fails). Prints `verification_uri` + `user_code` (and
   `verification_uri_complete` as a terminal QR code), polls at the server's
   `interval`, honours `slow_down`.

Scopes: `openid email profile offline_access`.

### Token lifecycle

Access and refresh tokens in the keyring (ADR-0005). Refresh 60 s before
`exp` and on any `401`; the failed request is retried once. The socket
reconnects with the new token. Rotated refresh tokens replace the old one
atomically. `invalid_grant` signs the profile out and asks for
`outpost login`; `invalid_client` reports a wrong or rotated client secret
and asks for the new one. Network errors and `503` never sign out.

`outpost logout` revokes the refresh token (best effort) and deletes the
tokens; the client secret stays unless `--forget-secret` is given.

### Environment prerequisites (authentik admin, not Inbox code)

The native client in each environment must allow:
- the loopback redirect `^http://127\.0\.0\.1:\d+/callback$` (regex mode);
- the device-code flow on the authentik brand;
- refresh tokens (`offline_access`).

Without the first, only device-code login works; without the second, only
loopback login works.

## Alternatives considered

| Option | Pros | Cons |
|--------|------|------|
| Native client, secret from user (chosen) | No Inbox change; Inbox already trusts the tokens | Only people given the secret can sign in; the secret spreads to every user; rotating it breaks every outpost install |
| New public `outpost` client | No secret; per-app revocation and audit | Inbox must be changed to accept its tokens |
| Switch the native client to public | No secret, no Inbox code | May break the server-side flows that use the secret; untested |
| Ship the secret in the binary | Zero setup | Secret is public the moment the repo or a release is |
| Organization API key | No auth work | Acts as the key creator; no Team Chat realtime |

## Consequences

- outpost is an internal tool in practice: the repo and binaries are public,
  but signing in needs a secret handed out by an admin.
- Leaking the secret affects every client using that OIDC client, mobile
  included. The README must say so, and setup docs must push users to a
  password manager (`client_secret_command`) over pasting it in a terminal.
- If Inbox later accepts a dedicated public client, this ADR is superseded
  and the secret handling is removed; nothing else in outpost changes.
- Sessions show in authentik under the native client, indistinguishable from
  mobile sessions except by user agent.
