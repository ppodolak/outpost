<h1 align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset=".github/assets/wordmark-dark.svg">
    <img alt="outpost" src=".github/assets/wordmark-light.svg" height="96">
  </picture>
</h1>

<p align="center">
  <b>Inbox in your terminal.</b> Team chat and the shared help desk in one fast,
  keyboard-driven client for macOS, Linux and Windows, with a scriptable command line next to it.
</p>

<p align="center">
  <a href="https://github.com/ppodolak/outpost/actions/workflows/ci.yml"><img alt="CI" src="https://github.com/ppodolak/outpost/actions/workflows/ci.yml/badge.svg"></a>
  <a href="https://github.com/ppodolak/outpost/releases/latest"><img alt="Release" src="https://img.shields.io/github/v/release/ppodolak/outpost"></a>
  <a href="LICENSE"><img alt="License: MIT" src="https://img.shields.io/badge/license-MIT-yellow.svg"></a>
</p>

![outpost in the demo: browsing channels, a thread, writing with @mention and emoji completion, a reaction, the command palette](docs/assets/chat.gif)

<sub>Recorded with `outpost --demo`, which needs no account.</sub>

## Why outpost

- **One place for both halves of Inbox.** Chat with your team and work the
  help desk queue without switching windows. Activity collects mentions, DMs,
  replies to your threads, assignments and reminders.
- **Built for the keyboard.** Vim-style keys you can remap, a fuzzy command
  palette (`ctrl-k`), and hints that show what a prefix key can do next.
- **Looks right in a terminal.** Markdown with highlighted code, inline images
  and GIFs that play (kitty, iTerm2, sixel, or half-blocks; click to open full
  size), link previews, threads, reactions, typing and presence, HTML email as
  clean text, your AI teammate's tables, figures and charts, and Jira tickets
  drafted from messages.
- **Help desk at full speed.** Email, live chat (💬) and SMS (📱) in one
  queue, longest-waiting first. Reply in the customer's channel, reply-all
  with an editable To/Cc/Bcc header, forward, new email, internal notes, tags,
  snooze until a time, and bulk actions on many conversations at once. Every
  outgoing reply asks before it sends.
- **Scriptable.** Every action has a subcommand with `--json`. `outpost watch`
  streams live events as JSON lines, and hooks run your programs when
  something happens.
- **Stays out of the way.** Desktop notifications with the sender and their
  picture that follow your Inbox settings per conversation (all, mentions,
  muted), quiet hours and do not disturb, drafts kept per conversation, and an
  offline outbox that sends when you're back.
- **One small binary.** Static on Linux; credentials live in the system
  keychain (Keychain, Secret Service, Windows Credential Manager).

## Install

macOS and Linux (Apple Silicon / arm64 and x86_64), and Windows (x86_64):

```sh
brew install ppodolak/tap/outpost
```

Or the installer script, which puts `outpost` in `~/.local/bin`:

```sh
curl -LsSf https://github.com/ppodolak/outpost/releases/latest/download/outpost-installer.sh | sh
```

On Windows, in PowerShell:

```powershell
powershell -ExecutionPolicy Bypass -c "irm https://github.com/ppodolak/outpost/releases/latest/download/outpost-installer.ps1 | iex"
```

outpost tells you when a newer release is out: a `⬆` in the client's header,
and one line after a command run in a terminal, with the upgrade command for
how you installed it. It asks GitHub's public release page at most once a day,
sending nothing but the request. Turn it off with `[ui] update_check = false`
or `OUTPOST_NO_UPDATE_CHECK=1`.

Or from source, with Rust installed:

```sh
cargo install --git https://github.com/ppodolak/outpost outpost
```

## Quick start

Look around first, with no account and made-up data:

```sh
outpost --demo
```

Then sign in to your Inbox and start the client:

```sh
outpost login
outpost
```

## How sign-in works

outpost signs in the way Inbox's desktop app does: through your normal Inbox
login in the browser, ending in a web session that keeps you signed in.

```text
Signing in to Inbox (https://api.inbox.elasticemail.com), the way the Inbox desktop app does.

1. Sign in in the browser that just opened. If it did not open, visit:
     https://api.inbox.elasticemail.com/native/login?challenge=…&client=desktop

2. The page then says "Returning to the Inbox app…". If the browser offers to open the
   Inbox app, decline: the app would use up the one-time link.
3. Right-click "open it manually" → Copy Link. outpost picks it up from the clipboard
   (or paste it here and press Enter). The link works once, for one minute.

Got the sign-in link; finishing…
Signed in to `prod` as you@yourcompany.com.
```

**Step by step**

1. `outpost login` makes a random secret, keeps it in memory, and opens
   Inbox's sign-in with only a fingerprint (hash) of it in the address.
2. You sign in as usual: password, SSO or two-factor, exactly as on the web.
3. Inbox shows *"Returning to the Inbox app… open it manually"*. That link
   (`inbox://auth?code=…`) carries a one-time code that is valid for one minute.
4. A terminal can't receive `inbox://` links, so you right-click **open it
   manually** and choose **Copy Link**. outpost notices the link on the
   clipboard; you can also paste it and press Enter.
5. outpost sends the code with its secret to Inbox, which checks that it
   matches the fingerprint. A copied code is useless to anyone else. Inbox
   answers with your web session.
6. outpost asks Inbox who you are and saves the session in the system keychain
   (macOS Keychain, Secret Service on Linux, Windows Credential Manager).

**Staying signed in**

- The session lasts **30 days from last use**. Each time outpost talks to
  Inbox, the session is extended and the login inside it is renewed. Used
  regularly, you stay signed in.
- When the session does end (unused for 30 days, signed out in Inbox, or ended
  by Inbox), `outpost` and any command run in a terminal ask **"Sign in
  now?"**, sign you in, and carry on with what you started. Scripts without a
  terminal stop with exit code 3 instead of waiting for an answer.
- If your browser is still signed in to Inbox, signing in again is one click
  and one Copy Link.

**Good to know**

- **No Inbox desktop app on this computer?** Then outpost receives the link
  itself, in any browser: while `outpost login` waits, it registers as the
  handler for Inbox sign-in links. When the browser asks to open "Outpost
  Sign-in", allow it, and there's nothing to copy. The registration is removed
  when sign-in ends.
- Copying works everywhere too: the "open it manually" link, the `inbox://…`
  address, or a browser's whole error message such as *"can't open the page
  inbox://auth?code=…"*. outpost takes the code from any of them.
- If the Inbox desktop app is installed, your browser may hand the link to it,
  which uses up the code. Sign in through Safari, which asks first, and click
  **Don't Allow**: `BROWSER="open -a Safari" outpost login`.
- macOS asks once per new version of outpost before it reads the keychain;
  **Always Allow** keeps it quiet.
- `outpost whoami` shows who you're signed in as, `outpost debug token` shows
  the kind of session (never its value), and `outpost logout` deletes it.
- Over SSH, open the address on any machine with a browser and paste the link
  into the terminal.

## Using the client

![The help desk: triage longest-waiting first, assign, reply in $EDITOR with the To/Cc header, confirm, close](docs/assets/desk.gif)

![Analytics: help desk volumes and response times, charts of new vs closed and closed vs reopened, open and snoozed over time, the teammates table](docs/assets/analytics.gif)

Press `?` for every key and `ctrl-k` for the palette. The essentials:

**Getting around**

| Key | |
|---|---|
| `1` `2` `3` `4` | Activity, Chat, Desk, Analytics (`r` there: 7 / 30 / 90 days) |
| click | an image, a file or a link in a message opens it |
| `g x` | open a link in the selected message or ticket |
| `g v` | start or join the conversation's call, in Inbox's web app |
| `v` (Desk) | all / mine / unassigned / snoozed tickets; per tag or inbox from `ctrl-k` |
| `I` (Desk) | the customer: details, fields, notes; `:cnote <text>` adds a note |
| `:reply <name>` | a Desk reply starting from a saved reply |
| `:read all` | mark every conversation and Activity item read |
| `:status 🏖 On holiday for week` | your custom status (`:status clear` removes it) |
| `:spam` / `:spam block` | Desk: the ticket to Spam (and its sender blocked); `:block`, `:unblock` |
| `g r` | threads you follow, new replies first; `:follow` / `:unfollow` |
| `:jira` | draft a Jira ticket from a message; `:jira accept [title]`, `reject`, `refresh`, `title …` |
| `j` `k` · `h` `l` · `tab` | move, switch panes |
| `enter` | open a channel or thread, jump from Activity |
| `]u` | next unread conversation |
| `/` | search: local results at once, server results merged in |
| `ctrl-k` | palette: channels, people, tickets, saved searches, actions |
| `g` `]` | prefixes; a popup shows what can follow |
| `ctrl-z` · `q` | suspend to the shell · quit |

**Chat**

| Key | |
|---|---|
| `i`, then `enter` | write and send · `alt-enter` new line · `ctrl-e` opens `$EDITOR` |
| `tab` while writing | complete `@person`, `#channel`, `:emoji:` (your org's own emoji too) |
| `r` | reply in thread |
| `+` · `:react :name:` | react |
| `e` · `dd` · `p` | edit · delete (asks) · pin your message |
| `m` · `:remind 2h` | remind me: `30m`, `2h`, `1d`, `tomorrow`, `14:30`, `done` |
| `o` · `D` · click | open an attachment (image viewer, text preview) · save to Downloads · click an image to open it |
| drop files | onto the terminal to attach them; `:paste-image` attaches the clipboard image |

**Desk**

| Key | |
|---|---|
| `r` · `R` · `n` | reply · reply-all · internal note (in `$EDITOR`, then confirm); live chat 💬 and SMS 📱 replies are plain text in the same channel |
| `F` · `N` | forward the last email · new email |
| `c` · `s` · `O` · `A` | close · snooze until… (`2h`, `tomorrow`, `14:30`) · reopen · assign to me |
| `x`, then `c` `s` `O` `A` | mark several conversations (`✓`), then change them all at once · `esc` clears the marks |
| `t` | tags |

**Commands**

| | |
|---|---|
| `:dnd 1h` · `:dnd off` | do not disturb |
| `:notify all` · `mentions` · `mute` | when this conversation notifies you (saved in Inbox) |
| `:read` | mark the channel read (with `mark_read = "manual"`) |
| `:ai <question>` | ask the AI teammate; it answers in its ✦ channel |
| `:profile <name>` | switch account or environment |

## Scripting

![The command line: unread channels, a status-line format, sending a message, the help desk queue as JSON through jq](docs/assets/cli.gif)

Every command takes `--json`, `--profile <name>` and `--demo`.

```sh
outpost chat channels [--unread]
outpost chat read '#backend' [--limit 20] [--thread <id>]
outpost chat send '@anna' "text"                 # or pipe the body on stdin
outpost chat send '#backend' --attach report.pdf "here it is"
outpost chat react '#backend' <message-id> tada [--remove]
outpost chat edit | delete | pin '#backend' <message-id> …
outpost chat remind '#backend' <message-id> 2h   # or tomorrow, 14:30, done
outpost chat notify '#backend' all               # or mentions, mute

outpost desk list [--status open|snoozed|closed|all]
outpost desk read <id>
outpost desk reply <id> "text" [--all] [--to …] [--cc …] [--bcc …] [--attach file]
outpost desk note <id> "internal text"
outpost desk tag <id> +billing -vip
outpost desk set <id> --status closed --assign me   # or --snooze tomorrow
outpost desk set <id> <id> <id> --status closed      # several at once
outpost desk forward <message-id> --to boss@acme.io --comment "FYI"   # API key
outpost desk send --from support@acme.io --to jan@x.io --subject "Hi" "text"   # API key

outpost search "rollback" [--desk]
outpost analytics [--days 30] [--json]                          # help desk numbers, teammates, AI
outpost status [set online|away|dnd|invisible]
outpost unread --cache --format '✉ {mentions} · desk {desk}'   # no network: tmux, prompts
outpost watch [--types mention,dm,desk.assigned,reminder]      # live events, one JSON per line
outpost watch --api-key [--consumer my-bot]                    # help desk event log for bots
```

Exit codes: `0` ok · `1` error · `2` usage · `3` not signed in · `4` not found
or ambiguous · `6` network. Timestamps in JSON are ISO-8601 UTC; the fields are
documented in [`docs/json-output.md`](docs/json-output.md).

**Hooks** run your programs on events, from the client and from `watch`. The
event JSON (the same line `watch` prints) arrives on stdin; each hook gets
10 seconds, and up to 4 run at a time. outpost refuses to run hooks from a
config file that others can write to.

```toml
[[hooks]]
on = ["mention", "dm", "desk.assigned"]   # also: message.created, thread.reply, ticket.updated,
run = ["/usr/local/bin/page-me"]          #       reminder, typing, presence, _resync
```

## Configuration

Everything is optional. The file is `~/.config/outpost/config.toml`, or
`$OUTPOST_CONFIG`.

```toml
[keys]
"ctrl-p" = "palette"        # rebind any key to an action
"q" = "none"                # or unbind it

[ui]
theme = "light"             # default, light, high-contrast, or your own
mark_read = "manual"        # default "open": opening a channel marks it read
mouse = false               # default true: click images, scroll with the wheel
update_check = false        # default true: say when a newer outpost is out

[notifications]
quiet_hours = "22:00-08:00"
# command = ["my-notifier"] # your own notifier gets title and body as arguments

[[sidebar]]                 # your own sections, above Channels and DMs
name = "Work"
channels = ["#backend", "#incidents", "@Anna"]

[searches]                  # saved searches, in the palette
"failed deploys" = "deploy failed"

[replies]                   # saved Desk replies: :reply <name>, or the palette
refund = "Hi {customer}, the refund is on its way; it takes 3–5 working days."
```

**Themes** remap the terminal's eight colours. Put your own in
`~/.config/outpost/themes/<name>.toml`:

```toml
[colors]          # black red green yellow blue magenta cyan white
cyan = "#7aa2f7"  # accent; yellow = mentions, red = errors, magenta = code and tags
yellow = "214"    # a 256-colour index, a name, or #rrggbb
```

`NO_COLOR` turns colours off. `OUTPOST_IMAGES` picks how images are drawn:
`auto`, `kitty`, `sixel`, `iterm2`, `blocks` or `off`.

**Notifications** follow your Inbox settings for each conversation: muted ones
never notify, "all" ones for every message, and the default, "mentions", for
@mentions, DMs and replies to your threads (change it with `:notify`). Help
desk assignments and due reminders notify too, and "pause notifications" in
Inbox silences everything. The title shows who and where, and the body shows
the start of the message. They're skipped while the conversation is on
screen. On macOS
the sender's picture appears through `terminal-notifier`, which the Homebrew
formula installs; Linux uses `notify-send`. `outpost debug notify` sends a test.

**API key features.** Forwarding, new email and `watch --api-key` go through
Inbox's public API, which needs an organization API key (Settings → API keys).
Mail sent this way is attributed to the key's creator. Set `OUTPOST_API_KEY`,
or keep the key in the keychain and point the profile at it:

```toml
[profiles.prod]
api_key_command = ["security", "find-generic-password", "-s", "inbox-api-key", "-w"]
```

**Profiles.** Production is built in as `prod`. Other environments are
profiles with `api_url`, `auth_issuer` and `client_id`. A client secret, when
one is needed, comes from `OUTPOST_CLIENT_SECRET`, `client_secret_command` or
`outpost login --secret`, never from the config file.

## Troubleshooting

| | |
|---|---|
| macOS asks for your keychain password | Click **Always Allow**; it asks again only after an update. Or set `OUTPOST_CREDENTIAL_STORE=file` to keep tokens in a file only you can read. |
| The Inbox app opens during sign-in and nothing happens | It took the one-time link. Sign in through Safari: `BROWSER="open -a Safari" outpost login`. |
| "your Inbox session has ended" | Answer **Y** to "Sign in now?" (or run `outpost login`); see [How sign-in works](#how-sign-in-works). |
| The client stays empty after signing in | An older outpost may be first on your PATH: check `outpost --version` and `brew upgrade ppodolak/tap/outpost`. |
| Can't select text with the mouse | outpost takes clicks for images and the wheel for scrolling. Hold Shift (Option/Alt in some Mac terminals) while dragging, or set `[ui] mouse = false`. |
| No notifications | Run `outpost debug notify`, then allow **terminal-notifier** (or Script Editor) in System Settings → Notifications. |
| Something looks off | `outpost debug token` shows the session's claims; `outpost debug socket` prints raw live events. |

## Docs

- [`docs/adr/`](docs/adr/): architecture decisions
- [`docs/plan.md`](docs/plan.md): milestones and status
- [`CHANGELOG.md`](CHANGELOG.md)

## Contributing

Issues and pull requests are welcome. See [CONTRIBUTING.md](CONTRIBUTING.md)
for building, testing and how decisions are recorded. Please report security
issues privately, as described in [SECURITY.md](SECURITY.md). Everyone taking
part follows the [code of conduct](CODE_OF_CONDUCT.md).

## License

[MIT](LICENSE)
