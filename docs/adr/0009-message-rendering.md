# ADR-0009: Render markdown and HTML email as styled terminal text

- **Status:** accepted
- **Date:** 2026-12-09
- **Author:** Paweł Podolak

## Context

Team Chat messages are markdown-ish with mentions, emoji shortcodes and links;
the AI agent emits markdown and some messages are HTML.
Help Desk messages are email: HTML with quoted history and signatures.

## Decision

- **One renderer module** converts message content into `ratatui::text::Text`
  given a width and theme. Output is cached per (message id, edit version,
  width, theme) so scrolling does not re-parse.
- **Markdown:** `pulldown-cmark` (CommonMark + strikethrough + tables + task
  lists). Bold/italic/strike as modifiers; inline code and blocks with a
  background; fenced code highlighted with `syntect` (language from the
  fence, plain when unknown); block quotes with a bar; lists with hanging
  indent; tables rendered as aligned columns, falling back to rows when too
  wide.
- **Mentions** (`@user`, `@here`, `@channel`) and channel refs styled and
  resolvable (`Enter` on a mention opens a DM / channel); mentions of the
  current user highlighted.
- **Emoji:** shortcodes mapped to Unicode; custom emoji shown as `:name:`.
- **Links:** shown as text, with OSC 8 hyperlinks when the terminal supports
  them (`ui.hyperlinks = "auto"`); `o` opens with the OS opener.
- **HTML email:** sanitized → `html2text` → then the same styling pass.
  Quoted history (`>` blocks / `gmail_quote` / `blockquote type=cite`) is
  collapsed to one line `[… quoted 23 lines]`, expandable. Signatures after
  `-- ` are dimmed.
- **Untrusted input:** all text is stripped of terminal control sequences
  (C0/C1 except `\n`/`\t`, ESC sequences) before rendering. A message must
  never be able to move the cursor, change the title or emit OSC 52 clipboard
  writes.
- Edited messages show `(edited)`; deleted show a placeholder.
- `--json` output carries raw content; human CLI output uses the same renderer
  without color when stdout is not a TTY.

## Alternatives considered

| Option | Pros | Cons |
|--------|------|------|
| Markdown → styled text (chosen) | Readable code, mentions, quotes; parity with web | Renderer to maintain and test |
| Plain text | Trivial | Code blocks and tables unreadable; mentions invisible |
| Shell out to `glow`/`w3m` | No code | External dependency, slow per message, no styling control |

## Consequences

- Renderer gets snapshot tests over a corpus of real-shaped messages
  (markdown, AI HTML, Gmail/Outlook HTML email, hostile escape sequences).
- Inline images (ADR-0013) hook into the renderer as an optional block type.
