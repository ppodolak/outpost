# outpost — implementation plan

- **Status:** M0–M6 and the post-MVP milestones done; 0.5.0 released; M7 (v1.0) in progress
- **Date:** 2026-12-09 (updated 2026-12-11)
- **Decisions:** `docs/adr/` (0001–0022)

Each milestone ends in something a person can use. A milestone is done when
its acceptance checks pass on macOS and Linux in CI and by hand against a
non-production Inbox environment.

## Prerequisites (authentik admin; no Inbox change)

| # | Prerequisite | Needed by | ADR |
|---|---|---|---|
| P1 | Native client allows loopback redirect regex, device-code flow and refresh tokens | **done for production (2026-12-10)** | 0004 |
| P2 | Client id of the `inbox-mobile` provider (public; no secret, ADR-0017) | M1 | 0004, 0017 |
| P3 | Same settings on staging, then prod | M5 (beta), M7 (release) | 0004 |
| P4 | GraphQL introspection available to signed-in users | M0 | 0003 |

## M0 — Foundations and risk spikes (≈1 week)

| # | Task | State |
|---|---|---|
| 1 | Cargo workspace (`outpost-core`, `outpost`), toolchain pin, `rustfmt`, `clippy`, `cargo deny`, GitHub Actions (macOS, Linux, static musl check) | done; CI not yet run on GitHub |
| 2 | Config + profiles, keyring/file credentials, loopback PKCE + device-code login, refresh, logout, `whoami`, `config path/show` | done; unit-tested, not yet run against authentik (needs P1, P2) |
| 3 | Spike S1 — Socket.IO: own websocket-only Engine.IO 4 client (`rust_socketio` needs OpenSSL) | done against a socket.io 4.8 server: auth, events, ping/pong, reconnect, refused token → exit 3. Not yet against Inbox |
| 4 | Spike S2 — sign-in against a real authentik native client | blocked on P1, P2 |
| 5 | `outpost debug socket`, `outpost debug schema` (introspection, pruning, no descriptions) | done; schema not yet fetched (needs P2, P4) |
| 6 | Operations + `graphql_client` codegen | done (22 operations, pruned schema from Inbox's SDL file) |
| 7 | Private notes mapping MVP features to operations and socket events, kept outside the repo | done (`docs/research/`, ignored) |

Accept: CI green; both spikes demoed against a non-production Inbox; every MVP
feature mapped to operations.

## M1 — Sign in, config, cache skeleton (≈1 week)

- Config loading, built-in profiles, precedence, `outpost config` (ADR-0007).
- `outpost login [--device]`, `logout`, `whoami`; keyring + 0600 fallback;
  refresh logic; client secret from env / command / keyring prompt;
  `client_secret` in config refused; `OUTPOST_TOKEN` (ADR-0004, 0005).
- GraphQL client with auth retry and error → exit-code mapping (ADR-0011).
- SQLite open/migrate/rebuild, `outpost cache clear` (ADR-0006).
- Logging to state dir with token redaction.

Accept: login works in browser and over SSH (device); expired access token
refreshes transparently; `invalid_grant` signs out with exit 3; network down
never signs out; wrong secret gives a clear `invalid_client` message; keyring absent on headless Linux falls back with notice.

## M2 — Team Chat read path, TUI shell (≈2 weeks)

Started early on demo data (ADR-0014), so the UI can be built and tested before the API is available.

| Task | State |
|---|---|
| Demo backend (`outpost --demo`): fake workspace, a teammate who types and posts, same `Command` / `Event` types as the real backend | done |
| TUI loop, `App` / `Action` / `Command`, terminal restore on panic, SIGTERM and SIGHUP, `ctrl-z` suspend | done |
| Tabs Activity / Chat / Desk with unread counts; grouped messages, day separators, reactions, reply counts, attachment chips, typing line | done |
| Thread pane, reply in thread, reaction picker, Desk triage table + detail, ticket close/snooze/reopen/assign | done on demo data |
| Command palette (fuzzy), which-key hints, help overlay, `:q`, `:status` | done |
| Keymap remapping from config (`[keys]`), conflicts reported at start | done |
| Markdown renderer (ADR-0009): inline styles, lists, quotes, tables, task lists, links with visible targets, highlighted code blocks, safe emoji widths, email quote collapsing | done; HTML email to text waits for live data |
| Live backend: 22 typed operations (schema from Inbox's SDL, ADR-0016), socket events decoded onto `Event`, commands as mutations, reconnect resync, start from cache, async attachment downloads | done; tested against a fake Inbox, not yet against a real one (P1, P2) |
| SQLite cache (ADR-0006): snapshot, write-through events, drafts per conversation, FTS search (`/`), retention, rebuild keeping drafts | done; outbox waits for live sends |
| Commands: `chat channels/read/send`, `unread`, `desk list/read/set`, `search`, with `--json`, `--demo` and ADR-0011 exit codes | done; `chat react/edit/delete/pin`, `desk reply/note/forward/send` follow with M3/M4 |

Accept: start shows cached data in < 200 ms then syncs; a message sent from
the web app appears live; kill network → status shows offline/stale → restore
→ missed messages appear; hostile escape-sequence message renders inert.

## M3 — Team Chat write path (≈2 weeks)

- Composer inline + `$EDITOR`, drafts, completions (ADR-0010).
- Send with outbox + reconciliation; edit, delete, pin/unpin, pins view.
- Threads pane: open, read, reply.
- Reactions: picker, add/remove, live updates.
- Typing (send throttled, show with expiry), presence display, `:status`.
- Attachments: upload (`:attach`), download, open with OS opener.
- Images (ADR-0015): protocol detection (kitty, iTerm2, sixel, half-blocks,
  tmux passthrough), inline thumbnails, full-screen viewer, GIF playback in
  the viewer — **done on demo data**. Disk cache with size cap waits for live
  downloads.
- Attachments: `o` open (image viewer, text preview, OS opener), `D` save to
  Downloads, `:attach`, drag-and-drop paste — **done on demo data**.
- Commands: `chat send|react|edit|delete|pin`, `status`, `download`.

**Status (2026-12-09):** done on demo data and a fake Inbox — inline composer
with drafts, send with attachments, threads, reactions, edit (`e`, `Up`),
delete with confirmation (`dd`), pin/unpin and pins view (`p`, `g p`),
typing notices (throttled, stopped on send) and typing shown per channel and per thread, presence; commands
`chat send/react/edit/delete/pin` and `status [set …]` done; `$EDITOR`
composer (`ctrl-e`, `:e`); `tab` completion of `@person`, `#channel`,
`:emoji:`; outbox: sends that fail offline are retried after reconnect with
the same `clientMessageId` (verified once-only against a fake server), and
kept in the SQLite `outbox` table, so it survives quitting (verified across
a restart).

Accept: every Team Chat MVP feature in ADR-0001 works from TUI and command;
send while offline queues and delivers on reconnect exactly once; drafts
survive quit.

## M4 — Help Desk (≈2–3 weeks)

**Status (2026-12-10):** list, read, status, assign, reply, reply-all with a
`To/Cc/Bcc` header block in `$EDITOR` (bad headers reopen the editor with the
error on top), internal notes, tags (picker `t`, `desk tag +a -b`; Inbox tags
messages, so the newest message is tagged and a ticket shows the union), and
HTML email shown as text with link targets as footnotes. Commands
`desk reply [--all --to --cc --bcc]`, `desk note`, `desk tag`.
**Blocked on Inbox:** forward and new outbound email have no GraphQL
mutation (only the public `/v1` API with an API key), and replies have no
per-message subject field.

- Core: inboxes, conversation list with status/assignee/tag filters, thread,
  status changes, assign, tags (cache + socket updates).
- Desk tab layout and keys (`s`/`c`/`O`/`A`/`t`/`n`/`r`/`R`).
- HTML email rendering with quote collapsing.
- `$EDITOR` header-block composer: reply, reply-all, note, forward, new email,
  attachments; confirm step.
- Commands: `desk inboxes|list|read|reply|note|forward|send|set`, `search`.

Accept: a support person can triage a day's queue without the web app;
replies arrive in the customer's mailbox with correct threading; notes never
leave as email (checked with a test mailbox on staging).

## M5 — Hardening and beta (≈1–2 weeks)

**Status (2026-12-10):** `/` shows local results at once and merges server
hits (Team Chat and help desk) when they arrive; 80×24 layouts checked for
every tab and the thread pane; `outpost debug schema --check` fails on drift
in fields outpost uses (verified with a removed and a retyped field); the
JSON contract is documented (`docs/json-output.md`) and a test fails when a
key disappears; a compile-time check maps every UI command to a subcommand.
Left: the staging beta (needs sign-in, P3).

- Local FTS search + server search in TUI.
- Narrow-terminal layouts (80×24), 16-color and `NO_COLOR` passes.
- Error states everywhere (permission denied, deleted conversation, rate
  limit) with readable messages.
- JSON output docs in `docs/json-schema/`; parity table test (ADR-0011).
- Schema drift check before each release (ADR-0003).
- Staging settings (P3); internal beta on staging.

Accept: beta users run it a week as their main chat; crash rate zero in logs;
all `--json` outputs validated against the documented schemas in tests.

## M6 — Distribution (≈1 week, can overlap M5)

**Status (2026-12-10):** `cargo-dist` 0.34 set up (`dist-workspace.toml`,
`.github/workflows/release.yml`): on a `v*` tag it builds the four static
targets, a shell installer (to `~/.local/bin`), a Homebrew formula and
checksums, and publishes them to a GitHub release. `outpost --version` shows
the schema fingerprint. README install section and CHANGELOG added.
The tap repository exists and the release job pushes to it with a deploy
key (`HOMEBREW_TAP_DEPLOY_KEY`, write access to the tap only), not a token.
**Needs you:** push the first tag (the aarch64 musl build is
only proven by that run); macOS signing/notarization credentials (optional).
crates.io: the name `outpost` is taken.

- `cargo-dist` release workflow: 4 targets, musl static, checksums.
- `install.sh`, Homebrew tap, crates.io name, `--version` with schema commit.
- macOS signing/notarization when credentials exist.
- README: install, login, keymap, config reference.

Accept: fresh macOS and fresh Ubuntu/Alpine VMs install via each channel and
run `outpost login`.

## M7 — v1.0 release

Prod settings (P3), CHANGELOG, tag `v1.0.0`.

**Status (2026-12-11):** production sign-in works (ADR-0021, ADR-0022);
releases 0.1–0.5 published for macOS, Linux and Windows with Homebrew and
installer scripts; an end-to-end suite against a mock Inbox runs in CI on all
three OSes. Left before tagging 1.0:

- A stretch of daily use on production by the maintainer, fixing what comes up.
- Sign-in and the full-screen client tried by hand on Linux and Windows (the
  link handler, ADR-0022, is build-checked only there).
- Optional: signed macOS builds (Apple Developer ID), so the keychain stops
  asking again after each upgrade.

## Post-MVP milestones (ADR-0013), suggested order

| Order | Milestone | Why this order |
|---|---|---|
| P1 | Fuzzy switcher + hotlist | Biggest daily-speed win, no new dependencies on backend |
| P2 | Desktop notifications + DND/quiet hours | **Done (2026-12-10):** mentions, DMs, replies to your threads, assignments; not while the conversation is on screen in a focused window; 5 s per-conversation coalescing; `:dnd`, quiet hours, custom notifier command |
| P3 | `outpost watch` NDJSON + scripting hooks | **Done (2026-12-10):** one classifier for both; hooks get the watch line on stdin, 10 s timeout, 4 concurrent, refused from a group/other-writable config; run from the TUI and `watch` |
| P4 | Themes | **Done (2026-12-10):** themes remap the 8 ANSI colour slots the UI uses; `default`, `light`, `high-contrast` shipped; user themes in `<config>/themes/`; `NO_COLOR` wins |
| P5 | Custom emoji images, clipboard image paste | Clipboard paste **done (2026-12-10)** (`:paste-image`: osascript on macOS, wl-paste/xclip on Linux); custom emoji **done as names (2026-12-10)**: `:name:` completes with Tab and `:react :name:` reacts; pictures are not drawn inline (text cells), names load at start |
| P6 | Multi-workspace | **Done (2026-12-10), smaller than planned:** Inbox allows one organisation per account, so a workspace is a profile (own credentials and cache already). `:profile <name>` and the palette restart outpost in place on another profile; no background sockets for the others |
| P7 | AI teammate (`:ai`, Desk reply suggestions) | **Done in part (2026-12-10):** Inbox's AI teammates answer in their home channel (`agentHome`), so `:ai <question>` and the palette post there and open it; agent channels show `✦`; the demo has a teammate that answers. Desk reply suggestions: no API found in Inbox, not built |

Additional suggestions not yet decided (candidates for later ADRs):

- **emacs keymap preset** — not done: outpost is modal (`i` to write); an emacs
  feel needs a non-modal composer, not just a key table. `[keys]` covers rebinding.
- **`outpost watch --api-key`** on public `/v1/events` for bots/CI without a
  person signing in. **Done (2026-12-10):** long polling through the official SDK,
  the API's own event JSON per line, `--consumer NAME` resumes from a server-side checkpoint.
- **Message reminders / "remind me"** — **done (2026-12-10):** `m` or `:remind 30m|2h|1d|tomorrow|14:30|done`
  on a message, `chat remind`, ⏰ marks, a notification and an Activity entry when due, `reminder` event for `watch`/hooks.
- **Saved searches / custom sidebar sections** — **done (2026-12-10):** `[[sidebar]]` sections
  (named lists of channels and DMs, shown first, j/k follow them) and `[searches]` in the palette.
- **tmux/status-line integration:** done: `outpost unread --cache --format '…'` (the TUI
  writes unread state to the cache every 5 s).
- **Mark-as-read policy options** — **done (2026-12-10):** `[ui] mark_read = "open" | "manual"`
  and `:read`. "On scroll to bottom" left out: channels open at the bottom, so it would equal "open".

## Risks

| Risk | Impact | Mitigation |
|---|---|---|
| Own Socket.IO client misses protocol cases (binary events, namespaces) | Some realtime events lost | Tested against socket.io 4.8; unsupported packets logged; resync after reconnect |
| Internal GraphQL/socket changes break outpost | Users broken after Inbox deploy | Vendored schema, drift job, tolerant event decode + resync, fast patch releases |
| authentik device flow not enabled per environment | SSH users cannot log in | P1/P3 include device flow; loopback works over SSH port-forward as workaround |
| Shared client secret leaks or is rotated | Every outpost install (and mobile) affected | Secret only via env/command/keyring; README warning; supersede ADR-0004 with a public client when Inbox allows it |
| Scope (both areas + full MVP) slips | Late v1 | Milestones are each shippable; beta after M4 even if M5 polish continues |
| Terminal differences (macOS Terminal vs kitty vs tmux) | Rendering bugs | Test matrix: Terminal.app, iTerm2, kitty, alacritty, gnome-terminal, tmux, screen |
| Personal data in local cache | Privacy | 0600 files, delete on logout, retention limits |

## Rough total

MVP (M0–M7): ≈11–15 weeks for one developer (inline images moved into M3). Post-MVP: ≈1 week per item,
inline images and multi-workspace ≈2 each.
