# Changelog

## Unreleased (0.1.0)

First release candidate.

- Full-screen client: Activity, Chat and Desk tabs; grouped messages, threads,
  reactions, edit/delete/pin, typing, presence, markdown with highlighted code,
  inline images and a GIF viewer, attachments, drafts, search, command palette,
  which-key hints, remappable vim keys, `$EDITOR` composer, demo mode.
- Help desk: triage list, read, reply and reply-all with a To/Cc/Bcc header,
  internal notes, status, assignment, tags, HTML email as text.
- Commands with `--json`: `chat`, `desk`, `unread`, `status`, `search`.
- Sign-in in the browser like Claude's CLI (paste-back over SSH), device code,
  keyring credentials, SQLite cache, offline outbox.
- Inbox schema fingerprint in `outpost --version`.
