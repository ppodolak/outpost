# ADR-0020: Support Windows

- **Status:** accepted (amends ADR-0001 point 4, "POSIX only")
- **Date:** 2026-12-11
- **Author:** Paweł Podolak

## Context

ADR-0001 kept outpost to macOS and Linux. The libraries it is built on
(crossterm, reqwest with rustls, bundled SQLite, keyring) all run on Windows;
what tied it to Unix was a small amount of its own code: file modes, signals,
job control, `exec`, and the system tools it starts (browser opener,
clipboard, notifications).

## Decision

- Build and test on Windows (x86_64, MSVC) in CI, and ship a Windows build and
  a PowerShell installer with each release.
- Platform differences live in `outpost_core::platform` plus a few `cfg`
  blocks:
  - files: Unix modes (0600/0700, group-writable checks) do nothing on
    Windows, where the user's profile folders are already private;
  - paths: `%APPDATA%\outpost` for config, `%LOCALAPPDATA%\outpost` for state
    and cache (XDG variables still win);
  - credentials: Windows Credential Manager through keyring;
  - opening addresses and files: `rundll32 url.dll,FileProtocolHandler`, not
    `cmd /c start`, so `&` in an address is not a shell operator;
  - clipboard: PowerShell `Get-Clipboard` and `System.Windows.Forms`;
  - notifications: a PowerShell toast; every value is passed as base64 so no
    message text can change the script;
  - signals: closing the console quits cleanly; `ctrl-z` explains that Windows
    has no job control; switching profile runs the new client and exits with
    its code instead of `exec`.
- On every OS, outpost refuses to open attachments the system would run
  (`.exe`, scripts, `.app`, …); it saves them and says where.

## Consequences

- Windows users get the same client and commands.
- Some tests are Unix-only (they run shell commands); the rest run on Windows.
- Images: Windows Terminal supports sixel; other consoles get half-blocks.
