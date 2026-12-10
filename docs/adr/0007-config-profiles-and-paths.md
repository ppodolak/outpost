# ADR-0007: TOML config, environment profiles and XDG paths

- **Status:** accepted
- **Date:** 2026-12-09
- **Author:** Paweł Podolak

## Context

outpost targets production, staging and a developer's local Inbox. It also
needs user preferences (keys, theme, notifications) in a file users can
version in their dotfiles.

## Decision

**One TOML file**, `$XDG_CONFIG_HOME/outpost/config.toml`
(`~/.config/outpost/config.toml` when unset, also on macOS — terminal users
expect it there; `directories` is used only for cache/state on macOS).
`OUTPOST_CONFIG` overrides the path.

```toml
default_profile = "prod"

[profiles.prod]
api_url = "https://api.inbox.example"       # GraphQL + socket origin
auth_issuer = "https://auth.inbox.example/application/o/<native-client-slug>/"
client_id = "…"                              # native client id from your admin
client_secret_command = ["pass", "show", "inbox/prod"]   # optional, see ADR-0004

[profiles.staging]
api_url = "…"
auth_issuer = "…"
client_id = "…"

[profiles.local]
api_url = "http://localhost:4000"
auth_issuer = "http://localhost:9000/application/o/<native-client-slug>/"
client_id = "…"

[ui]
keymap = "vim"            # only preset in v1
theme = "default"
time_format = "%H:%M"
mark_read_on_view = true

[keys]                    # Normal-mode overrides, see ADR-0008
"ctrl-p" = "palette"      # action names: `outpost` prints them on a typo
"q" = "none"              # unbind

[compose]
editor = ""               # empty = $VISUAL, then $EDITOR, then vi

[cache]
max_messages_per_conversation = 2000
max_age_days = 90
```

- Built-in `prod`, `staging`, `local` profiles ship as defaults (URLs compiled
  in); the file only overrides. `--profile <name>` / `OUTPOST_PROFILE` select.
- Precedence: CLI flag > env var > config file > built-in default.
- Unknown keys are an error with the key path (`deny_unknown_fields`), so
  typos are visible.
- `outpost config path|show|edit` — show resolved config (secrets never in
  config).
- Paths: config `$XDG_CONFIG_HOME/outpost/`; cache `$XDG_CACHE_HOME/outpost/`
  (macOS `~/Library/Caches/outpost`); state/logs `$XDG_STATE_HOME/outpost/`
  (macOS `~/Library/Application Support/outpost`). Logs rotate daily, keep 7.

## Alternatives considered

| Option | Pros | Cons |
|--------|------|------|
| TOML + profiles (chosen) | Rust-native, readable, dotfile-friendly | — |
| YAML | Familiar | Indentation errors, no good maintained serde crate |
| Env vars only | Simple | No place for keymaps and themes |
| Prod only, env override | Smallest | Every dev needs custom env juggling |

## Consequences

- Profile is part of every storage key (keyring account, cache file), so
  staging and prod data never mix.
- Final production/staging URLs are filled in when the authentik providers
  are confirmed. A `client_secret` key is refused (ADR-0004).

## Update 2026-12-10

`prod` is built in: `https://api.inbox.elasticemail.com`, issuer
`https://auth.inbox.elasticemail.com/application/o/inbox-mobile/`, the public
`inbox-mobile` client (ADR-0017). `outpost login` needs no config file; a
`[profiles.prod]` section overrides it. `staging` and `local` are not built in
until their client ids are known.
