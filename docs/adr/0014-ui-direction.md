# ADR-0014: UI direction — grouped messages, Activity view, palette, which-key, demo mode

- **Status:** accepted (amends ADR-0008 layout and ADR-0013 ordering)
- **Date:** 2026-12-09
- **Author:** Paweł Podolak

## Context

Terminal chat clients mostly look like IRC: one line per message, hidden keys,
nothing to try without an account. outpost's edge is chat and help desk in one
client; the UI should make that visible and make a vim-modal client easy to
learn.

## Decision

1. **Grouped message layout.** Consecutive messages by the same author within
   5 minutes share one `author · HH:MM` header; day separators; reactions and
   `↳ N replies` on their own line under the message; typing line above the
   composer. Author colors are derived from the user id over the terminal's
   ANSI palette, so they are stable across sessions.
2. **Activity view is the first tab** (`1` Activity, `2` Chat, `3` Desk): one
   list of mentions, DMs, thread replies to me and Help Desk conversations
   assigned to me, newest first, unread bold. `Enter` jumps to the source
   (channel and message, or the ticket). Tab titles carry unread counts.
3. **Command palette moves into MVP.** `Ctrl-k` opens one fuzzy list over
   channels, people, tickets and actions (`Close ticket`, `Set status: away`,
   `Quit`). Every entry is an `Action`, so the palette, key help and `:`
   commands come from the same table (ADR-0008).
4. **Which-key hints.** After a prefix key (`g`, `]`, `[`) a popup lists the
   keys that can follow, generated from the live keymap; `?` shows the full
   keymap for the current mode and pane.
5. **Demo mode.** `outpost --demo` runs the full UI on built-in fake data with
   no account and no network: a simulated teammate types and posts, sends
   echo back, ticket actions apply locally. It is used for development before
   the API is reachable, for README screenshots, and for people trying
   outpost.
6. **Help Desk list is a triage table:** unread dot, waiting time, customer,
   subject, assignee, tags; sorted by longest waiting; waiting over 1 h
   highlighted.
7. **Look:** the terminal's 16 ANSI colors only (follows the user's theme),
   rounded borders, dimmed chrome, one accent color for focus, unread and
   mentions. Works in 16-color terminals and with `NO_COLOR`.

## Alternatives considered

| Option | Pros | Cons |
|--------|------|------|
| Grouped layout (chosen) | Reads like the web app; room for reactions and threads | Uses more lines per message |
| Compact IRC lines | Dense | Reactions and threads squeezed; looks like every other client |
| Activity view post-MVP | Smaller MVP | Loses the one thing no competitor has |
| Truecolor brand theme | Same look everywhere | Clashes with user themes; breaks in 16-color terminals |
| No demo mode | Less code | Nothing to try or screenshot without an account; harder development while the API is unreachable |

## Consequences

- Fake data lives in `outpost-core` (`demo` module) and goes through the same
  event and effect types as the real backend, so the UI cannot depend on demo
  shortcuts.
- The fuzzy switcher and hotlist in ADR-0013 are covered by the palette and the
  Activity view; the hotlist remains as tab unread counts.
- A compact density can be added later as a second message renderer.
