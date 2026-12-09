# ADR-0017: The native client is public; the client secret is optional

- **Status:** accepted (supersedes the secret handling in ADR-0004)
- **Date:** 2026-12-09
- **Author:** Paweł Podolak

## Context

ADR-0004 assumed Inbox's native authentik client was confidential, because the
backend holds a secret for it. Inbox's own mobile setup guide configures that
provider (`inbox-mobile`) as a **public** client: PKCE only, no secret stored
on devices. Requiring a secret would block sign-in for no reason and spread a
secret that does not exist.

## Decision

- outpost signs in as a public client by default: `client_id` plus PKCE, no
  `client_secret` in any request.
- A secret is still supported for a confidential client: from
  `OUTPOST_CLIENT_SECRET`, `client_secret_command`, or the keyring
  (`outpost login --secret` prompts and stores it). When present it is sent;
  when absent nothing is sent.
- `invalid_client` explains both causes: a wrong `client_id`, or a
  confidential client without its secret.
- The browser is started without waiting for it to exit, so a terminal
  `$BROWSER` (lynx, w3m) cannot deadlock the loopback callback.
- **Sign-in works like Claude's CLI.** `outpost login` opens authentik's own
  sign-in page and listens on a one-time `http://127.0.0.1:<port>/callback`.
  The browser lands on a "Signed in" page and the terminal continues. When no
  local browser can be used (SSH, a browser on another computer), outpost
  prints the address instead and, while waiting, accepts the address the
  browser ended on (or just the code) pasted into the terminal; the `state`
  in a pasted address must match. This replaces ADR-0004's automatic switch
  to the device-code flow, which stays available as `outpost login --device`.

## Consequences

- Signing in needs only the provider settings (loopback redirect, refresh
  tokens, optional device-code flow), the client id and the issuer URL.
- The risk table entry "shared client secret leaks" in the plan applies only
  to deployments that make the client confidential.
