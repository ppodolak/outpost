# ADR-0005: Credentials in the OS keyring, 0600 file as fallback

- **Status:** accepted
- **Date:** 2026-12-09
- **Author:** Paweł Podolak

## Context

outpost holds a refresh token (long-lived), an access token and, unless it
comes from elsewhere, the OIDC client secret (ADR-0004) per profile.
macOS has Keychain; desktop Linux has Secret Service (GNOME Keyring, KWallet);
headless Linux servers usually have neither.

## Decision

- Store credentials with the `keyring` crate: service `outpost`, account
  `<profile>` (later `<profile>/<workspace>`, ADR-0013). Value is a JSON blob
  `{ access_token, refresh_token, expires_at, id_token_claims: {email, sub} }`.
- **Fallback** when the keyring is unavailable or `credential_store = "file"`
  is set: `$XDG_STATE_HOME/outpost/credentials/<profile>.json` (macOS:
  `~/Library/Application Support/outpost/...`), created with mode `0600`
  inside a `0700` directory, written atomically (temp file + `rename`). On
  read, a file with group/other permission bits set is refused with a message
  naming the `chmod` fix.
- The fallback is announced once at login ("No keyring available; storing
  credentials in <path>").
- `OUTPOST_TOKEN` env var overrides storage for CI/scripts (access token only,
  no refresh; documented as short-lived).
- The client secret is a separate entry, `outpost/<profile>/client-secret`,
  so logout can drop tokens and keep it. In the file fallback it is a
  separate 0600 file next to the credentials.
- Tokens and the client secret never appear in logs, `--json` output, panic messages or the SQLite
  cache. `tracing` fields for tokens are redacted by a newtype with a `Debug`
  impl that prints `***`.

## Alternatives considered

| Option | Pros | Cons |
|--------|------|------|
| Keyring + file fallback (chosen) | Best protection where available; still works headless | Two code paths |
| File only | One path, works everywhere | Weaker on shared/backed-up machines |
| Keyring only | Simplest secure path | Breaks on servers and containers |
| Encrypted file with passphrase | No keyring dependency | Prompts at every start, or the key sits next to the file anyway |

## Consequences

- Linux builds link `dbus` through `keyring`'s Secret Service backend; the
  musl static build uses the pure-Rust `zbus`-based backend to stay static.
- Tests use the keyring crate's mock backend.
