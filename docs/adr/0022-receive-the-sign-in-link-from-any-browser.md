# ADR-0022: Receive the sign-in link from any browser

- **Status:** accepted (extends ADR-0021)
- **Date:** 2026-12-11
- **Author:** Paweł Podolak

## Context

Inbox ends the desktop sign-in on a page that redirects to
`inbox://auth?code=…`, a link meant for the Inbox desktop app. outpost asked
the user to copy the page's "open it manually" link. Without the desktop app,
browsers behave differently: Chrome keeps the page and the link; Safari
replaces the page with an error ("can't open the page inbox://…"), so there is
no link to copy. Sign-in has to work the same in every browser.

Inbox cannot be changed (no loopback return target), and the hand-off code is
bound to outpost's PKCE verifier, so whatever delivers the code only has to
get it to the waiting `outpost login`.

## Decision

- While `outpost login` waits, and **only if nothing on the computer handles
  `inbox:` links**, outpost registers itself for them. The browser then hands
  the link to `outpost handoff-link <url>` (a hidden command), which writes it
  to a private file the waiting login reads. Nothing to copy.
  - macOS: a small AppleScript app (`osacompile`, `on open location`) in
    outpost's state folder, re-signed ad hoc after its Info.plist gains the
    `inbox` URL type, registered with LaunchServices.
  - Linux: a hidden `.desktop` entry, made the `x-scheme-handler/inbox`
    default with `xdg-mime`.
  - Windows: `HKCU\Software\Classes\inbox`, per user.
- The registration is removed when the login ends, so it never competes with
  an Inbox app installed later.
- When the Inbox app is installed, outpost leaves it alone; copying the link
  stays the way in. Any copied text that contains the link works, including a
  browser's error message.

## Consequences

- Sign-in needs one "Allow" in the browser's "open this app?" prompt instead
  of a copy.
- A page that opens an `inbox:` link while a login waits reaches outpost, but
  its code fails the verifier check; nothing else is done with it.
- The Linux and Windows registrations are covered by build checks only until
  they are tried on those systems.
