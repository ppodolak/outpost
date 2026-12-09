# ADR-0013: Post-MVP extensions — hotlist, switcher, watch stream, notifications, hooks, images, themes/DND, multi-workspace, AI

- **Status:** accepted (design direction; each item re-checked when its milestone starts)
- **Date:** 2026-12-09
- **Author:** Paweł Podolak

## Context

The competitor scan and the decision session selected eight post-MVP features.
Their designs constrain MVP choices (event bus, cache keys, renderer), so the
direction is fixed now; details may be revised in a superseding ADR.

## Decision

### Fuzzy switcher and hotlist
- `Ctrl-k` overlay: fuzzy (`nucleo-matcher`) over channels, DMs, users, Help
  Desk inboxes and recent conversations, ranked by match then recency.
- Status-bar hotlist: conversations with activity ordered by level
  (mention > DM > assigned ticket > message), `Alt-a` jumps to the highest.

### `outpost watch`
- NDJSON stream of normalised domain events from the core bus
  (`message.created`, `message.updated`, `reaction.changed`, `typing`,
  `presence`, `conversation.status_changed`, `conversation.assigned`, …),
  same envelope as `--json` plus `type` and `at`.
- Filters: `--types`, `--channel`, `--inbox`, `--mentions-only`.
- Reconnects forever with backoff; emits `{"type":"_resync"}` after a gap so
  consumers know events may be missing.

### Desktop notifications
- Triggers: mention, DM, thread reply to me, Help Desk assignment to me, new
  conversation in a watched inbox. Respect Inbox's per-user notification
  preferences where exposed by GraphQL, plus local `[notifications]` rules.
- Delivery: macOS `osascript -e 'display notification …'` (no extra
  dependency), Linux `notify-send` when present, else terminal bell /
  OSC 9 / OSC 777 for terminals that support them. Never while the
  conversation is focused and the terminal window is focused (focus events
  via crossterm `FocusGained/Lost`).

### Scripting hooks
- `[[hooks]]` in config: `on = ["mention", "desk.assigned"]`,
  `run = ["notify-me.sh"]` (argv array, no shell). Event JSON on stdin,
  timeout 10 s, max 4 concurrent, output to the log. Hooks run only from the
  TUI or `outpost watch`, never from one-shot commands.
- Hooks execute user code by design; they are off unless configured, and
  the config file is refused if group/other-writable.

### Inline images
- `ratatui-image` (kitty graphics, iTerm2 inline, sixel, halfblocks
  fallback), protocol auto-detected, `ui.images = "auto"|"off"`.
- Thumbnails fetched lazily, cached on disk under the cache dir with a size
  cap (default 200 MB, LRU).

### Themes and do-not-disturb
- Themes as TOML palettes (`default`, `light`, `high-contrast` shipped;
  user themes in `~/.config/outpost/themes/`). `NO_COLOR` wins.
- DND: `:dnd 1h`, quiet hours in config; suppresses notifications and hooks
  of type notification; mirrors Inbox status to `dnd` if the server supports
  it.

### Multi-workspace
- A profile can hold several organizations. Storage keys become
  `<profile>/<org-id>` (keyring account, cache file). `:ws` / `Ctrl-w`
  switches; one socket per active workspace, background workspaces keep only
  counters fresh.

### AI teammate
- `:ai <prompt>` in a channel invokes the AI teammate through the existing
  GraphQL/agent path the web app uses; reply appears as a normal message.
- Help Desk: `S` requests reply suggestions for the open conversation and
  opens the chosen one in the composer for editing; never sends on its own.

## Alternatives considered

| Option | Pros | Cons |
|--------|------|------|
| Fix direction now (chosen) | MVP leaves the right seams (bus, storage keys, renderer blocks) | Some details will change |
| Decide each later | Less upfront writing | Risk of MVP decisions that block them (e.g. storage keyed only by profile) |
| `notify-rust` crate | One API | Pulls D-Bus stack; `osascript`/`notify-send` cover both OSes |

## Consequences

- MVP storage keys and the bus must already include an organization id even
  when there is one workspace.
- Hooks and notifications are the only places outpost runs external programs
  besides `$EDITOR` and the opener; all use argv arrays, never `sh -c`.
