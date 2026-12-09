# ADR-0015: Media in the terminal — emoji, images, GIFs and attachments

- **Status:** accepted (moves inline images from ADR-0013 P5 into the MVP)
- **Date:** 2026-12-09
- **Author:** Paweł Podolak

## Context

Chat is full of emoji, screenshots, GIFs and files. Terminals differ widely:

- **Emoji** are double-width, but terminals disagree on ZWJ sequences
  (👩‍💻), skin tones and variation selectors (❤️ vs ❤), which shifts every
  following column and corrupts the layout.
- **Images** can be drawn pixel-exact only by graphics protocols: kitty
  (kitty, Ghostty, WezTerm, Konsole), iTerm2 inline images (iTerm2, WezTerm,
  VS Code terminal), sixel (foot, mlterm, xterm with `-ti vt340`, Windows
  Terminal). Terminal.app and most Linux defaults have none: there the best
  is Unicode half-blocks (`▀` with fg/bg colours, 2 pixels per cell).
- **tmux/screen** swallow graphics escapes unless passthrough is enabled.
- **GIFs** animate; redrawing frames costs CPU and flickers on half-blocks.
- Files are untrusted input: decompression bombs, hostile file names,
  escape sequences in names.

## Decision

### Emoji
- Render emoji as Unicode, measured with `unicode-width`; every layout width
  uses that one function.
- Sequences whose width terminals disagree on (ZWJ, skin-tone modifiers,
  flags) are normalised for layout: ZWJ sequences render as their first
  emoji plus the rest dropped when `ui.emoji = "safe"` (default), or in full
  with `ui.emoji = "full"` for terminals known to handle them (kitty,
  WezTerm, Ghostty, iTerm2).
- `ui.emoji = "text"` renders `:shortcode:`, for fonts without emoji.
- Custom workspace emoji show as `:name:` in accent colour; on graphics
  terminals as a 2-cell inline image (post-MVP, same pipeline as images).
- Reaction picker: 8 recent/frequent emoji in a row, `/` to search all by
  shortcode.

### Images
- Library: `ratatui-image` (kitty, iTerm2, sixel, half-block fallback),
  decoding with `image` limited to PNG, JPEG, GIF, WebP; reject images over
  25 MB or 8,000 × 8,000 px before decoding.
- **Protocol detection** at start: query the terminal (kitty graphics query,
  device attributes for sixel), plus `$TERM_PROGRAM` / `$TERM` hints; inside
  tmux use passthrough when `allow-passthrough` is on, else half-blocks.
  Override: `ui.images = "auto" | "kitty" | "iterm2" | "sixel" | "blocks" |
  "off"`.
- **In the message list:** a thumbnail at most 8 rows high and 40 columns
  wide, under the message text, with a caption line
  `🖼 screenshot.png · 1280×720 · 240 KB`. With `images = "off"` only the
  caption shows.
- **Viewer:** `Enter` or `o` on an image opens a full-screen overlay at the
  largest size that fits; `n`/`p` step through images in the conversation;
  `O` opens it in the OS viewer; `D` saves it; `Esc` closes.
- Thumbnails are fetched lazily when they scroll into view, decoded off the
  UI thread, and cached on disk under the cache directory (LRU, default
  200 MB, `cache.media_mb`). Only visible ones stay decoded in memory.

### GIFs and animation
- In the list: first frame plus a `GIF ▶` badge. No animation in the list.
  Many animated images would burn CPU and flicker.
- In the viewer: plays at the file's frame timing, capped at 15 fps; kitty
  gets frames through its animation protocol, others redraw. `space`
  pauses.
- `ui.animate = "viewer" | "off" | "always"`; `"always"` animates only the
  selected message.
- Video attachments: poster frame if the server has one, else the file chip;
  played in the OS player.

### Attachments (all files)
- **Chip line** under the message: type icon, name, size, for example
  `📄 Q4-report.pdf · 2.3 MB`. Several files stack. Names are stripped of
  control characters and truncated in the middle (`very-long-…-name.pdf`).
- Keys on a selected message: `o` open (download to the cache, then
  `open`/`xdg-open`), `D` save to `~/Downloads` with a timestamped name (as
  the web app does), `y` copy the download link (OSC 52, only when
  `ui.clipboard = true`). When there are several files, a small picker
  asks which one.
- **Preview overlay** for text-like files (`.txt`, `.log`, `.md`, `.json`,
  code) up to 1 MB: a pager with syntax highlight, without leaving outpost.
- **Upload:** `:attach <path>` with path completion; a file dragged onto the
  terminal arrives as a pasted path, and the composer offers to attach it
  when the pasted text is one existing file; `:paste-image` attaches the
  clipboard image (`pngpaste`/`osascript` on macOS, `wl-paste`/`xclip` on
  Linux). Size and count are checked before upload.
- Saved files never use the sender's name unchanged: path separators,
  leading dots and control characters are removed, and existing files are
  never overwritten.

### Phasing
- **MVP (M3):** Unicode emoji with safe width, reaction picker, attachment
  chips, open, save, upload, text preview, inline thumbnails, image viewer,
  GIF playback in the viewer.
- **Post-MVP:** custom emoji as images, clipboard image paste.
- Demo mode shows chips and, where supported, inline images from built-in
  sample pictures, so the media path is testable without an account.

## Alternatives considered

| Option | Pros | Cons |
|--------|------|------|
| Graphics protocols + half-block fallback (chosen) | Real pictures where supported; something everywhere | Detection and tmux quirks; extra dependencies (`ratatui-image`, `image`) |
| Links only, open externally | No dependencies | Loses the point of a modern client; every screenshot needs a context switch |
| Always half-blocks | Works everywhere | Blurry (2 px per cell); wastes good terminals |
| Animate GIFs inline | Like the web | CPU, flicker, distracting in a dense list |
| Full emoji everywhere | Faithful | Broken alignment in common terminals |

## Consequences

- `ratatui-image` and `image` (PNG, JPEG, GIF, WebP decoders only) are added
  in M3. Both are pure Rust, so the static build keeps working.
- The renderer (ADR-0009) gains image and file blocks with a fixed height,
  so scrolling stays predictable before thumbnails load.
- The terminal test matrix (plan, risks) gains image checks per protocol and
  inside tmux.
