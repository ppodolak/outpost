# outpost

A terminal client for Inbox: team chat and the shared help desk in one
keyboard-driven UI. macOS and Linux.

> Early development. The full-screen UI runs on built-in demo data; the live
> connection is in progress (see `docs/plan.md`).

## Try it

```sh
cargo run -- --demo
```

No account needed. In the demo, a teammate types and posts every 25 seconds,
and your messages, reactions and ticket actions apply locally.

| Key | Does |
|---|---|
| `1` `2` `3` | Activity, Chat, Desk |
| `j` `k`, `h` `l`, `tab` | move, switch panes |
| `enter` | open a channel, a thread, or jump from Activity |
| `i`, then `enter` | write and send; `alt-enter` for a new line |
| `r` | reply in thread |
| `+` | react |
| `]u` | next unread conversation |
| `c` `s` `O` `A` | Desk: close, snooze, reopen, assign to me |
| `ctrl-k` | command palette: go to or do anything |
| `g`, `]` | prefixes; a popup shows what can follow |
| `?` | all keys |
| `:q` or `q` | quit |

## Docs

- `docs/adr/`: architecture decisions
- `docs/plan.md`: milestones and status

## License

MIT
