# Changelog

## 0.7.3 — 2026-12-21

- Switching conversations no longer flickers when pictures go away: outpost
  writes blanks over where a picture was instead of leaving and re-entering
  the full-screen view (0.7.2).

## 0.7.2 — 2026-12-21

- Fixed: in Warp, GIFs and pictures from the previous conversation stayed on
  screen after switching channels. Clearing the screen doesn't remove inline
  pictures there, so outpost now leaves and re-enters the full-screen view
  whenever a picture moves or goes away.

## 0.7.1 — 2026-12-20

- Fixed: outpost could quit with "The cursor position could not be read
  within a normal duration" (since 0.6.8). Repainting the screen after a
  picture moved asked the terminal for the cursor position while the key
  reader was listening; it now clears without asking. The same 2-second stall
  after `$EDITOR` and `ctrl-z` is gone too.

## 0.7.0 — 2026-12-19

- Custom status: people's status ("🌴 On holiday") shows after their name in
  the conversation list and in the DM's title, and updates live. Set yours
  with `:status 🏖 On holiday for week` (for 30m, 1h, 2h, today, week; never
  by default), clear it with `:status clear`; `:status away|dnd|online` still
  sets availability. From scripts: `outpost status custom 🏖 On holiday --for
  week` and `outpost status clear-custom`.
- Spam and blocking in Desk: `:spam` moves the selected ticket to Spam,
  `:spam block` blocks its sender too; `:block` / `:unblock` act on the
  customer (also in `ctrl-k`). From scripts: `outpost desk spam <id>
  [--block]`, `desk block <id>`, `desk unblock <id>`.
- Threads you follow: `g r` (or `:threads`, or `ctrl-k`) lists them, new
  replies and mentions first; Enter opens the thread. `:follow` / `:unfollow`
  on a message. From scripts: `outpost chat threads`, `chat follow <id>`,
  `chat unfollow <id>`.
- Jira ticket drafts: `:jira` on a message asks Inbox's AI to draft a ticket;
  on a draft, `:jira accept [title]` creates it, `:jira reject`, `:jira
  refresh` and `:jira title <text>` (also in `ctrl-k`). From scripts: `outpost
  chat jira <message> draft|accept|reject|refresh|title [--title …]`.

## 0.6.9 — 2026-12-18

- Customer panel in Desk: `I` shows the customer beside the ticket: name,
  email, phone, Inbox's custom fields, whether they're blocked, and the team's
  notes about them. `:cnote <text>` adds a note. From scripts: `outpost desk
  customer <id>` and `outpost desk customer-note <id> <text>`.
- Saved replies in Desk: put them under `[replies]` in the config
  (`refund = "Hi {customer}, …"`); `:reply refund` or "Saved reply: refund" in
  `ctrl-k` opens the reply with that text, `{customer}` filled in.
- Catch up: `:read all` (or "Mark everything read" in `ctrl-k`) marks every
  conversation and the whole Activity list read, in Inbox too, including
  channels not opened yet.

## 0.6.8 — 2026-12-18

- Release builds for Intel Macs are made on Apple Silicon (GitHub's Intel
  macOS machines stopped being available); CI tests on macOS 15.

- Fixed: pictures left stray pixels behind (a line beside an image in Warp)
  after scrolling. When a picture moves or leaves the screen, outpost now
  repaints the whole screen once.
- Thumbnails and avatars are shrunk with a smoothing filter, so text in
  screenshots stays readable instead of breaking into noise.

## 0.6.7 — never published

Tagged, but its release build could not get an Intel Mac; these changes ship
in 0.6.8.

- Desk views: `v` in Desk switches the list between all, mine, unassigned and
  snoozed tickets; the palette (`ctrl-k`) has a view per tag and per inbox
  ("Desk view: #billing"). The list's title shows the view.
- Calls already going on when outpost starts show their 📹 at once (Inbox
  lists them when outpost connects). Only calls that started in the last two
  minutes send a notification, so opening outpost mid-afternoon does not
  announce every running call.

## 0.6.6 — 2026-12-12

- Calls, joined in the browser. When someone starts a call in a conversation,
  outpost shows 📹 next to it and "call in progress" in its title, and sends a
  desktop notification (unless the conversation is muted or notifications are
  paused in Inbox). `g v` opens the conversation in Inbox's web app to join the
  call, or to start one. Video and audio stay in the browser.

## 0.6.5 — 2026-12-12

- Avatars are round, in Chat and in notifications.

## 0.6.4 — 2026-12-12

- `g x` opens a link in the selected message (or ticket): straight away when
  there is one, from a short list when there are several. Works without a
  mouse and over SSH.
- Links in Desk tickets are clickable too, and written-out web addresses in
  any message are underlined and clickable.
- Avatars next to names in Chat: the person's profile picture in terminals
  that show images, coloured initials elsewhere.

## 0.6.3 — 2026-12-12

- Links in messages are clickable: click underlined text (a webhook's "Open
  event", a rule or runbook link, a Markdown link) to open it in the browser.
  Only web and mail links open. A click on a file line opens the file.
- Demo Analytics follow the range (90 days: weekly, dated points) and the
  "loading" message clears when the numbers arrive. GIFs re-recorded, with a
  new one for Analytics.
- Fixed: notifications showed no profile picture. Inbox serves avatars as WebP
  without a file extension, which terminal-notifier rejected ("Unrecognized
  attachment file type"); they're now converted to PNG first.

## 0.6.2 — 2026-12-12

- Desk: each message in a ticket says what it is. The customer's messages
  (cyan bar, "customer"), the team's replies (green bar, "reply") and internal
  notes (yellow heavy bar, "internal note", italic) no longer look alike.

## 0.6.1 — 2026-12-12

- Webhook messages read cleanly: their layout tables no longer draw
  box-drawing borders, and the card's accent colour (its coloured left border
  or title gradient: green for resolved, red for firing) shows as a stripe
  down the message. Status colours on text stay; near-black text and white or
  pale backgrounds, designed for a white email page, give way to the
  terminal's own colours.

## 0.6.0 — 2026-12-11

- Analytics: a fourth tab (`4`) with Inbox's help desk reports: new,
  replied and closed conversations, replies, median first-response,
  next-response and resolution times, charts of new vs closed, closed vs
  reopened and open/snoozed over time, a teammates table and AI teammate
  outcomes. `r` switches between 7, 30 and 90 days. `outpost analytics
  [--days N] [--json]` for scripts. Needs Inbox's "View analytics" permission.
- Fixed: group DMs showed as duplicates of one member ("Ania Kawa" three
  times). They're now named after their members ("Ania Kawa, Kasia +2") with
  a ◇ instead of a status dot; your notes-to-self conversation is "Notes to
  self".

## 0.5.1 — 2026-12-11

- Messages from integrations (incoming webhook templates, e.g. alerts) keep
  their HTML styling: text and background colours from `style`, bold,
  italics, code and links, in true colour. `NO_COLOR` turns colours off.

## 0.5.0 — 2026-12-11

- Notifications follow your Inbox settings per conversation: muted
  conversations never notify, "all" ones notify for every message,
  "mentions" (Inbox's default) for @mentions and direct messages, and
  "pause notifications" in Inbox silences everything. Change it with
  `:notify all|mentions|mute` (or the palette, or `chat notify`); it's saved
  in Inbox, so the web app agrees. Muted conversations show 🔕.
- AI teammate visuals: tables with aligned columns, headline figures with
  ▲/▼ changes, bar charts and sparklines for trends. Interactive cards say to
  open them in Inbox.
- Jira tickets drafted from a message show as a card: title, type,
  priority, labels, where the draft stands, and the Jira key and link once
  it's created.

## 0.4.4 — 2026-12-11

- Fixed: the status dots next to people in Direct messages always showed
  offline with a real Inbox (they were looked up by name instead of by user).
- Fixed: a channel could open empty (or with only its newest message) when
  something for it was already cached, e.g. a message that arrived live
  before you opened it. Opening a channel now always loads its history once
  per session, keeping anything that arrives meanwhile.

## 0.4.3 — 2026-12-11

- GIFs from Inbox's GIF picker now show and play. They live in a message's
  HTML rather than as attachments; outpost reads them from there, and fetches
  them without your Inbox session, since they come from the GIF service.
- Click an image or GIF to open it full size; click again (or esc) to close.
  The mouse wheel moves through messages. `[ui] mouse = false` gives the
  terminal back plain drag-to-select.
- Fixed: notifications showed no sender picture on macOS
  (`terminal-notifier` needs a `file://` address, not a path).
  `outpost debug notify` now includes your own picture as a check.

## 0.4.2 — 2026-12-11

- Sharp images in terminals that don't answer outpost's graphics question
  (Warp, VS Code): the protocol is chosen by the terminal's name instead of
  falling back to blocks. `OUTPOST_IMAGES=iterm2|kitty|sixel` still forces one.
- GIFs play inline in the chat (up to 10 frames a second, only while on
  screen), not only in the viewer.

## 0.4.1 — 2026-12-11

- Fixed: a message you sent could appear twice (the server's copy coming
  back over the live connection was added again instead of replacing it).
- Live chat and SMS conversations in Desk: marked 💬 and 📱; `r` replies in
  the same channel as plain text (no To/Cc header), "send chat reply" /
  "send text message" to confirm. Reply-all and forward stay email-only.

## 0.4.0 — 2026-12-11

- Sign-in works in every browser on a computer without the Inbox desktop
  app: while `outpost login` waits, outpost receives the sign-in link itself
  (allow "Outpost Sign-in" when the browser asks), and removes that
  registration afterwards. Copying the link, or a browser's
  "can't open the page inbox://…" error text, also works.
- Bulk actions in Desk: mark conversations with `x`, then `c`/`s`/`O`/`A`
  closes, snoozes, reopens or assigns them all in one request; the status bar
  says how many succeeded and why any failed. `desk set ID ID … --status …`
  from scripts.
- System messages read like the web app, as one quiet line: "Anna closed
  the conversation", "assigned the conversation to Piotr", "joined the
  channel", tag and Cc changes, spam moves, topic changes. They never notify
  or count as unread.
- Video calls show as "📞 call · 12 min" or "📞 missed call".
- Link previews: site, title and description under a message with a link.
- Updated libraries (toml 1.x, sha2, getrandom, tokio-tungstenite).

## 0.3.0 — 2026-12-11

- Tells you when a newer release is out: `⬆ version` in the header, a line
  after terminal commands, the upgrade command for how you installed it.
  At most one check a day; off with `[ui] update_check = false` or
  `OUTPOST_NO_UPDATE_CHECK=1`.
- Snooze until a time: `s` asks (`2h`, `tomorrow`, `14:30`; Enter alone is
  4 hours), `:snooze 2h`, `desk set --snooze tomorrow`.
- Activity is filled at start with unread direct messages and mentions that
  arrived while outpost was closed.
- Mentions by user id now count as mentions in Activity and unread badges.
- Your organisation's custom emoji update live when an admin changes them.
- The status bar no longer overlaps long messages; "(1 line)".
- Sign-in explains each step in the terminal and in the README.

## 0.2.0 — 2026-12-11

- **Windows** (x86_64): a Windows build and PowerShell installer; credentials
  in Windows Credential Manager, toast notifications, clipboard and paste-image
  through PowerShell.
- **Stays signed in** the way Inbox's desktop app does: a web session that
  lasts 30 days from last use and is renewed by the server. When a session
  does end, outpost asks "Sign in now?" and carries on.
- `N` in Desk writes a new email; `watch --api-key` follows the help desk
  event log for bots.
- Your own sidebar sections (`[[sidebar]]`), saved searches (`[searches]`)
  and `[ui] mark_read = "manual"` with `:read`.
- Readable errors for deleted items, missing permission, rate limits and
  being offline.
- Attachments the system would run (`.exe`, scripts, `.app`, …) are saved,
  not opened.
- Fixed: live updates stopped after the SDK was added (two TLS crypto
  libraries); an empty Desk reply sent its header as the body.

## 0.1.0 — 2026-12-10

First release.

- Full-screen client: Activity, Chat and Desk tabs; grouped messages, threads,
  reactions, edit/delete/pin, typing, presence, markdown with highlighted code,
  inline images and a GIF viewer, attachments, drafts, search, command palette,
  which-key hints, remappable vim keys, `$EDITOR` composer, demo mode.
- Help desk: triage list, read, reply and reply-all with a To/Cc/Bcc header,
  internal notes, status, assignment, tags, HTML email as text.
- Commands with `--json`: `chat`, `desk`, `unread`, `status`, `search`.
- Sign-in in the browser like Claude's CLI (paste-back over SSH), device code,
  keyring credentials, SQLite cache, offline outbox.
- Sign-in to Inbox production through Inbox's browser hand-off (built-in
  `prod` profile); the sign-in link is picked up from the clipboard.
- Help desk forward (`F`, `desk forward`) and new email (`N`, `desk send`)
  through Inbox's official SDK and an API key; `watch --api-key` follows the
  help desk event log for bots.
- Message reminders (`m`, `:remind`, `chat remind`), custom emoji, drag and
  drop of files, sidebar sections, saved searches, `[ui] mark_read`.
- Desktop notifications with the sender, channel and picture
  (`terminal-notifier` on macOS), quiet hours, `:dnd`, hooks and `watch`.
- Readable errors for deleted items, missing permission, rate limits and
  being offline.
- Inbox schema fingerprint in `outpost --version`.
