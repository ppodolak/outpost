# JSON output (`--json`)

The contract from ADR-0011: keys are added, never renamed or removed, within a
major version. Timestamps (`at`, `waiting_since`) are ISO-8601 UTC strings.
Enum values are snake_case. `crates/outpost/src/cli.rs` (`json_contract_keys`)
fails when a listed key disappears.

| Command | Output |
|---|---|
| `chat channels` | array of **Channel** |
| `chat read` | array of **Message**, oldest first |
| `chat send`, `chat react`, `chat edit`, `chat pin` | the **Message** after the change |
| `chat delete` | `{ "id", "deleted": true }` |
| `unread` | `{ "chat": [Channel], "desk": [{ "id", "subject", "customer" }], "total" }` |
| `desk list` | array of **Ticket** (messages may be empty) |
| `desk read`, `desk set`, `desk reply`, `desk note`, `desk tag` | the **Ticket** |
| `search` | array of **Message** |
| `status` | `{ "user_id", "status" }` with status `online`, `away`, `dnd` or `invisible` |

**Channel** `{ id, name, kind: "channel" | "direct", unread, mentions, agent }` (`agent`: an AI teammate's channel)

**Message** `{ id, channel_id, author_id, at, text, reactions: [{ emoji, count, mine }],
attachments: [{ id, name, size, mime, url }], reply_count, thread_root, edited, pinned }`

**Ticket** `{ id, inbox, customer, subject, status: "open" | "snoozed" | "closed",
waiting_since, assignee, tags: [name], unread, messages: [TicketMessage] }`

**TicketMessage** `{ id, from, at, body, note, outgoing, to: [address], cc: [address],
tags: [tag id] }`

## `watch` and hooks

One JSON object per line: `{ type, kinds, at, … }`. `type` is the first of
`kinds`; `kinds` adds what the event means for you (`mention`, `dm`,
`thread.reply`, `desk.assigned`). Payload by type: `message.*` → `message`
(Message), `message.deleted` → `channel_id`, `message_id`; `ticket.updated` →
`ticket`; `typing` → `channel_id`, `thread_root`, `user_id`; `presence` →
`user_id`, `presence`; `channels.updated` → `channels`; `_resync` → after a
reconnect, events while away may be missing.
