# ADR-0010: Composer — inline multiline editor plus `$EDITOR`, persistent drafts

- **Status:** accepted
- **Date:** 2026-12-09
- **Author:** Paweł Podolak

## Context

Chat messages are short and fast; email replies are long and benefit from the
user's real editor (aerc/neomutt model). Users chose both.

## Decision

- **Inline composer** (Insert mode) for chat: multiline (`Enter` sends,
  `Alt-Enter`/`Shift-Enter` newline, configurable), grows to 8 lines then
  scrolls, readline basics (`Ctrl-w`, `Ctrl-u`, `Ctrl-a/e`), `@` mention
  completion, `:` emoji completion, `#` channel completion, `Up` in an empty
  composer edits the last own message.
- **External editor:** `Ctrl-e` in Insert or `:e` in Normal suspends the TUI,
  writes the draft to a temp file (`0600`, `.md` suffix so editors pick
  markdown mode) and runs `compose.editor` / `$VISUAL` / `$EDITOR` / `vi`.
  Exit code 0 and non-empty content = draft replaced; otherwise unchanged.
- **Help Desk replies, notes, forwards and new emails open `$EDITOR` by
  default** with an editable header block:

  ```
  To: customer@example.com
  Cc:
  Subject: Re: Invoice question
  Attach: ~/Downloads/invoice.pdf
  ---
  <body>
  ```

  Parsed after save; errors reopen the editor with the problem as a comment
  line. After saving, a confirm line shows recipients and attachments:
  `y` send, `e` edit again, `n` keep as draft.
- **Drafts** persist per conversation/thread in the SQLite `drafts` table on
  every change (debounced 500 ms) and on exit; restored when the conversation
  opens. Sent drafts are deleted after the server confirms.
- Attachments: `:attach <path>` (tab completes paths) or `Attach:` header;
  size and count checked client-side against server limits before upload.

## Alternatives considered

| Option | Pros | Cons |
|--------|------|------|
| Inline + `$EDITOR` (chosen) | Fast chat; real editor for long text | Two code paths |
| Inline only | One path | Poor for long emails |
| `$EDITOR` only | Simplest | Every chat line opens an editor |

## Consequences

- The composer is a self-contained widget with its own tests (cursor, wrap,
  completion), not tied to network code.
- Non-interactive `outpost send`/`reply` read body from argument, `-f file`
  or stdin (ADR-0011), reusing the header parser for `--headers` input.
