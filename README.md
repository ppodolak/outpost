# outpost

A terminal client for Inbox: team chat and the shared help desk in one
keyboard-driven UI. macOS and Linux.

> Early development. Everything runs on built-in demo data (`--demo`). The
> live connection is built and tested against a fake server; signing in to a
> real Inbox needs a client id and secret from an admin (see `docs/plan.md`).

## Install

From the first release on (macOS and Linux, arm64 and x86_64; Linux binaries are static):

```sh
brew install ppodolak/tap/outpost
# or
curl -LsSf https://github.com/ppodolak/outpost/releases/latest/download/outpost-installer.sh | sh
# or, with Rust installed
cargo install --git https://github.com/ppodolak/outpost outpost
```

The installer puts `outpost` in `~/.local/bin`.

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
| `i`, then `enter` | write and send; `alt-enter` new line, `tab` completes `@person` `#channel` `:emoji:`, `ctrl-e` opens `$EDITOR` |
| `r` | reply in thread |
| `+` | react |
| `e`, `dd`, `p` | edit / delete (asks) / pin your message; `Up` in an empty composer edits your last one |
| `g p`, `:pins` | pinned messages |
| `]u` | next unread conversation |
| `c` `s` `O` `A` | Desk: close, snooze, reopen, assign to me |
| `r`, `R`, `n` | Desk: reply / reply-all (To/Cc/Bcc header in `$EDITOR`) / internal note, then confirm |
| `t` | Desk: tags |
| `o`, `D` | open an attachment (image viewer, text preview) / save it to Downloads |
| `/` | search messages |
| `:attach <path>` | attach a file; dropping a file on the terminal works too |
| `:paste-image` | attach the image on the clipboard |
| `ctrl-z` | suspend to the shell; `fg` resumes |
| `ctrl-k` | command palette: go to or do anything |
| `g`, `]` | prefixes; a popup shows what can follow |
| `?` | all keys |
| `:profile <name>` | switch to another profile (account or environment) |
| `:ai <question>` | ask the AI teammate (answers in its ✦ channel) |
| `:dnd 1h`, `:dnd off` | do not disturb |
| `:q` or `q` | quit |

## Commands

Every command takes `--demo` (no account), `--profile <name>` and `--json`.

```sh
outpost chat channels [--unread]
outpost chat read '#backend' [--limit 20] [--thread <id>]
outpost chat send '@anna' "text"          # or pipe the body on stdin
outpost chat send '#backend' --attach report.pdf "here it is"
outpost chat react '#backend' <message-id> tada [--remove]
outpost chat edit '#backend' <message-id> "new text"
outpost chat delete '#backend' <message-id> [--yes]
outpost chat pin '#backend' <message-id> [--remove]
outpost unread [--cache] [--format '✉ {mentions} · desk {desk}']   # --cache: no network, for tmux/prompts
outpost status [set online|away|dnd|invisible]
outpost desk list [--status open|snoozed|closed|all]
outpost desk read <id>
outpost desk reply <id> "text"            # or pipe the body; --attach file
outpost desk reply <id> --all --cc boss@acme.io "text"
outpost desk note <id> "internal text"
outpost chat remind "#backend" <message-id> 2h   # or tomorrow, 14:30, done
outpost watch --api-key --consumer my-bot   # help desk event log for bots, no sign-in (API key)
outpost desk forward <message-id> --to boss@acme.io --comment "FYI"   # needs an API key
outpost desk send --from support@acme.io --to jan@x.io --subject "Hi" "text"
outpost desk tag <id> +billing -vip
outpost desk set <id> --status closed --assign me
outpost search "rollback" [--desk]
outpost watch [--types mention,dm,desk.assigned]   # live events, one JSON per line
```

Exit codes: 0 ok, 2 usage, 3 not signed in, 4 not found or ambiguous,
6 network, 1 anything else. JSON timestamps are ISO-8601 UTC.

## Sign in

```sh
outpost login            # authentik sign-in in the browser, back to the terminal
                         # over SSH: open the printed address anywhere, paste
                         # the address the browser ends on back into the terminal
outpost login --device
outpost whoami
outpost                  # full-screen client for the signed-in profile
```

Production is built in, so `outpost login` works without a config file. Other
environments are profiles in config.toml; a profile needs `api_url`,
`auth_issuer` and `client_id`. Inbox's mobile
client is public, so no secret is needed (ADR-0017); for a confidential client
use `outpost login --secret`, `OUTPOST_CLIENT_SECRET` or
`client_secret_command`, never the config file.

Forwarding and new email use Inbox's public API, which takes an organization
API key (Settings → API keys): set `OUTPOST_API_KEY`, or `api_key_command =
["security", "find-generic-password", "-s", "inbox-api-key", "-w"]` in the profile.

## Configuration

`~/.config/outpost/config.toml` (or `$OUTPOST_CONFIG`):

```toml
[keys]
"ctrl-p" = "palette"   # rebind
"q" = "none"           # unbind
```

Notifications for mentions, direct messages, replies to your threads and
tickets assigned to you go to Notification Center (macOS) or `notify-send`
(Linux), or ring the terminal bell. `:dnd 1h` / `:dnd off` silences them and
shows you as do not disturb. The sender's picture shows with `terminal-notifier` on
macOS (installed with the Homebrew formula; otherwise `brew install
terminal-notifier`) and with `notify-send` on Linux. `outpost debug notify`
sends a test.

```toml
[notifications]
enabled = true
quiet_hours = "22:00-08:00"
# command = ["my-notifier", "--urgent"]   # gets title and body as arguments
```

Your own sidebar sections sit above Channels and Direct messages, in the
order you write them; saved searches show in the palette (`ctrl-k`):

```toml
[[sidebar]]
name = "Work"
channels = ["#backend", "#incidents", "@Anna"]

[searches]
"failed deploys" = "deploy failed"
```

Opening a channel marks it read. With `[ui] mark_read = "manual"` it stays
unread until you run `:read` (or pick "Mark this channel read" in the palette).

Colours follow your terminal's palette. `[ui] theme = "light"` or
`"high-contrast"` remaps them; your own theme goes in
`~/.config/outpost/themes/<name>.toml`:

```toml
[colors]               # slots: black red green yellow blue magenta cyan white
cyan = "#7aa2f7"       # accent; yellow = mentions, red = errors, magenta = code and tags
yellow = "214"         # a 256-colour index, a name, or #rrggbb
```

`NO_COLOR` turns colours off.

Hooks run your programs on events, from the full-screen client and from
`outpost watch`, with the event JSON (the same line `watch` prints) on stdin,
10 s each, 4 at a time. They are refused if others can write to the config file.

```toml
[[hooks]]
on = ["mention", "dm", "desk.assigned"]   # also: message.created, thread.reply, ticket.updated, typing, presence, _resync
run = ["/usr/local/bin/page-me"]
```

Images use the terminal's graphics protocol (kitty, iTerm2, sixel) when
available and half-block characters otherwise. `OUTPOST_IMAGES` overrides:
`auto`, `kitty`, `sixel`, `iterm2`, `blocks`, `off`.

## Docs

- `docs/adr/`: architecture decisions
- `docs/plan.md`: milestones and status

## License

MIT
