# ADR-0011: Non-interactive commands, `--json` contract and exit codes

- **Status:** accepted
- **Date:** 2026-12-09
- **Author:** Paweł Podolak

## Context

gh and himalaya show that a CLI is most useful when every capability is a
command with stable machine output. outpost should work in pipes, cron,
CI and agent tools, not just as a TUI.

## Decision

### Command tree (v1)

```
outpost                          # TUI
outpost login [--device] [--profile p]
outpost logout [--keep-cache]
outpost whoami
outpost status [set <online|away|dnd> [--text "…"]]

outpost chat channels [--unread]
outpost chat read <#channel|@user|id> [--limit n] [--thread id]
outpost chat send <#channel|@user|id> [text|-] [--thread id] [--attach path]…
outpost chat react <target> <message-id> <emoji> [--remove]   # the target locates the message
outpost chat edit <target> <message-id> [text|-]
outpost chat delete <target> <message-id> [--yes]   # --yes required without a terminal
outpost chat pin <target> <message-id> [--remove]

outpost desk inboxes
outpost desk list [--inbox i] [--status open|closed|snoozed] [--assignee me|<user>] [--tag t]
outpost desk read <conversation-id>
outpost desk reply <conversation-id> [-f file|-] [--all] [--attach path]…
outpost desk note <conversation-id> [text|-]
outpost desk forward <message-id> --to addr [-f file|-]
outpost desk send --inbox i --to addr --subject s [-f file|-]
outpost desk set <conversation-id> [--status …] [--snooze-until …] [--assign …] [--tag +a,-b]

outpost unread                   # counts across chat + desk
outpost search <query> [--chat|--desk]
outpost download <attachment-id> [-o path]
outpost watch [--types …]        # post-MVP, NDJSON (ADR-0013)
outpost config path|show|edit
outpost cache clear
outpost completions <bash|zsh|fish>
```

Targets accept names (`#backend`, `@anna`, inbox address) or ids; ambiguous
names fail with the candidates listed.

### Output contract

- Default human output: aligned columns, colors only on a TTY, `NO_COLOR`
  respected.
- `--json`: one JSON document on stdout (arrays for lists), snake_case keys,
  ISO-8601 UTC timestamps, ids as strings. Fields only added, never renamed or
  removed within a major version; documented in `docs/json-output.md` and guarded by a test.
- `watch` and `--follow` variants: NDJSON, one event per line, flushed.
- Diagnostics and progress go to stderr; stdout carries only results.
- Body input: argument, `-f file`, or `-`/stdin when not a TTY.
- `--profile`, `--json`, `--quiet`, `--no-cache` (force network) are global.
- Read commands use the cache when fresh (< 30 s since sync) unless
  `--no-cache`; write commands always hit the network.

### Exit codes

| Code | Meaning |
|---|---|
| 0 | success |
| 1 | generic error |
| 2 | usage error (clap) |
| 3 | not signed in / session expired |
| 4 | not found / ambiguous target |
| 5 | permission denied |
| 6 | network / server unavailable (retryable) |
| 7 | rate limited (retryable) |

## Alternatives considered

| Option | Pros | Cons |
|--------|------|------|
| Full command tree + JSON contract (chosen) | Scriptable, testable end-to-end without a terminal | Second UI to keep in parity |
| TUI only | Less surface | No automation |
| JSON only, no human output | Simple | Poor interactive use |

## Consequences

- Each command is a thin layer over a core function the TUI also uses; parity
  is checked by a table test that maps every `Action` with a remote effect to
  a command.
- JSON shape is a public contract from v1.0.
