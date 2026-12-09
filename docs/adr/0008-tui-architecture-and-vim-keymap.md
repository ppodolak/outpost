# ADR-0008: TUI architecture — single state, action dispatch, vim modal keymap

- **Status:** accepted
- **Date:** 2026-12-09
- **Author:** Paweł Podolak

## Context

The TUI shows several live panes (sidebar, message list, thread, composer,
status bar) fed by keyboard input and realtime events. ratatui is immediate
mode: the app redraws from state every frame. Users asked for vim-style modal
keys with remapping.

## Decision

### State and loop

- One `App` struct owns all UI state. The loop `select!`s over: terminal
  events (crossterm `EventStream`), core bus events (ADR-0002), and a 250 ms
  tick (typing expiry, relative timestamps).
- Input is translated by the keymap into an `Action` enum
  (`MoveDown`, `OpenThread`, `React(emoji)`, `Command(String)`, …). Bus events
  become `Action`s too. `App::update(action) -> Vec<Effect>` mutates state and
  returns effects (`SendMessage`, `FetchOlder`, `OpenEditor`…) executed by the
  core. Rendering reads state only.
- `update` is pure enough to unit test without a terminal; render is tested
  with ratatui's `TestBackend` snapshots for key screens.
- Redraw only when state changed (dirty flag), cap at 60 fps.

### Layout

```
┌ Chat │ Desk ──────────────────────────── profile · user · ● online ┐
│ Channels    │ #backend                         │ Thread            │
│ ● #backend 3│ 10:02 anna  deploy done ✅ 2      │ 10:02 anna  …     │
│   #general  │ 10:04 piotr  ↳ 4 replies          │ 10:05 you   ok    │
│ DMs         │ …                                 │                   │
│ ● anna      │ anna is typing…                   │                   │
│             ├───────────────────────────────────┤                   │
│             │ > message #backend                │                   │
└ NORMAL  #backend  hotlist: dev(2) @anna(1)        ─────────── synced ┘
```

Help Desk tab: inbox/filter list | conversation list | conversation pane.
Panes collapse below 100 columns (thread replaces list; sidebar toggles).

### Keymap

Modes: **Normal**, **Insert** (composer), **Command** (`:`), **Search** (`/`),
**Visual** reserved for later. Defaults (all remappable in `[keys.<mode>]`):

| Key | Action |
|---|---|
| `j`/`k`, `gg`/`G`, `Ctrl-d`/`Ctrl-u` | move / jump / page |
| `h`/`l`, `Tab` | focus pane left/right, cycle |
| `i`, `a` | insert (compose) |
| `Esc` | back to normal |
| `Enter` | open conversation / thread |
| `r` | reply in thread; Desk: reply to email |
| `R` | Desk: reply all |
| `+` | react (emoji picker); `-` remove own reaction |
| `e`, `dd` | edit / delete own message (delete asks y/n) |
| `p` | pin/unpin |
| `o` | open attachment / link under cursor |
| `s`/`c`/`O` | Desk: snooze / close / reopen |
| `A`, `t` | Desk: assign / tags |
| `n` | Desk: internal note |
| `]u`/`[u` | next/prev unread conversation |
| `]m` | next mention |
| `gt`/`gT`, `1`/`2` | switch Chat/Desk tab |
| `Ctrl-k` | fuzzy switcher (post-MVP) |
| `/`, `n`/`N` | search, next/prev hit |
| `:` | command line (`:join`, `:status away`, `:quit`, `:set`) |
| `?` | key help overlay generated from the live keymap |
| `q` | close pane / quit with confirm |

Multi-key sequences use a 1 s timeout; counts (`5j`) supported. Conflicts in
the user's config are reported at start with both bindings named.

### Terminal hygiene

Alternate screen + raw mode; a panic hook and `SIGTERM`/`SIGHUP` handler
restore the terminal before exit. `SIGTSTP` (`Ctrl-z`) suspends cleanly and
redraws on `SIGCONT`. Opening `$EDITOR` leaves the alternate screen and
returns. Mouse: scroll and click-to-focus, off with `ui.mouse = false`.
Respects `NO_COLOR`; works in 16-color terminals.

## Alternatives considered

| Option | Pros | Cons |
|--------|------|------|
| Single state + actions (chosen) | Testable without a terminal; one place for state; matches ratatui immediate mode | `update` grows big; split by tab/pane modules |
| Component objects with own state (tui-realm style) | Encapsulation | State spread across components; cross-pane updates (unread, typing) get messy |
| Emacs/readline keys | No modes | Users chose vim |
| Both presets in v1 | Wider audience | Double test surface; remapping already allows it |

## Consequences

- Every user-visible capability is an `Action`, so the same action table feeds
  key help, `:` commands and remapping.
- An emacs preset later is just another default table.
