# ADR-0001: Product scope and shape — Team Chat and Help Desk in one terminal client

- **Status:** accepted
- **Date:** 2026-12-09
- **Author:** Paweł Podolak

## Context

Inbox has web, desktop (Electron) and mobile clients. Engineers
and support staff who live in a terminal (SSH sessions, tmux, tiling WMs) have
no client. Inbox has two user-facing areas a terminal user would use daily:

- **Team Chat** — channels, DMs, threads, reactions, typing, presence, pins.
- **Help Desk** — shared email inboxes: conversations with open / closed /
  snoozed status, assignment, tags, internal notes, replies, forwards.

A scan of existing terminal clients shows they are either chat-only or
mail-only, and either full-screen or command-only.

## Decision

1. **Both areas in v1.** Team Chat is the primary view; Help Desk is a second
   top-level tab with the same keymap, list/pane layout and composer.
2. **Two faces, one core.** `outpost` with no arguments opens a full-screen TUI.
   `outpost <command>` runs non-interactively (send, list, read, reply, watch…)
   with human output by default and `--json` for scripts (ADR-0011). Both use
   the same core library; the TUI is a consumer of the core, not its owner.
3. **Standalone public repository**, own release cycle, talks to Inbox only
   over the network. It uses no Inbox source code or packages.
4. **POSIX only** (superseded by ADR-0020, which adds Windows): macOS and Linux (x86_64, aarch64). Windows is out of scope;
   code may use Unix-only APIs (signals, `$EDITOR`, `open`/`xdg-open`, 0600
   file modes) without abstraction layers.
5. **Name:** `outpost` (binary, crate, config directory).

### v1 (MVP) feature set

Team Chat: channel/DM list with unread counts; read and send; threads; reactions;
typing and presence (show and set own status); edit, delete, pin/unpin, pins
view; attachments upload/download/open.

Help Desk: conversation list with status filters; read thread; reply; close,
snooze, reopen; assign; tags; internal notes; forward; new outbound email.

Cross-cutting: browser login with device-code fallback (ADR-0004), keyring
credentials (ADR-0005), SQLite cache (ADR-0006), profiles prod/staging/local
(ADR-0007), vim modal remappable keys (ADR-0008), markdown/HTML rendering
(ADR-0009), inline + `$EDITOR` composer (ADR-0010).

### Post-MVP (planned, ordered in `docs/plan.md`)

Fuzzy switcher and hotlist; `outpost watch` NDJSON stream; desktop
notifications; scripting hooks; inline images; themes and do-not-disturb;
multi-workspace; AI teammate in the command bar and reply suggestions.

## Alternatives considered

| Option | Pros | Cons |
|--------|------|------|
| Both areas, TUI + commands (chosen) | Matches how Inbox users work; unique among terminal clients; commands make it scriptable | Largest v1; two GraphQL domains to cover |
| Team Chat only | Smaller v1 | Support staff get nothing; Help Desk later means a second layout pass |
| Help Desk only on public `/v1` | No login setup | API key acts as its creator; no Team Chat; not a daily-driver client |
| TUI only | Less surface | No scripting, no `watch`, no use from cron/CI |
| Inside the Inbox codebase | Shared types and CI | Couples releases to Inbox; Rust does not share TS types anyway |

## Consequences

- v1 is large; `docs/plan.md` splits it into milestones that are each usable.
- outpost depends on Inbox internal GraphQL and Socket.IO, which are not a
  versioned public contract. ADR-0003 handles drift.
- No Inbox change is required. Signing in needs authentik settings on the
  existing native client and a client secret from an admin (ADR-0004).
