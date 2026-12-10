# Changelog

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
