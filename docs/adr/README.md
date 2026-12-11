# Architecture Decision Records

New ADR: copy `template.md` to `NNNN-<slug>.md` with the next number, add a row
below, commit it with the change it documents. A changed decision gets a new
ADR that supersedes the old one; accepted ADRs are not rewritten.

| ADR | Title | Status |
|---|---|---|
| [0001](0001-product-scope-and-shape.md) | Product scope and shape — Team Chat and Help Desk in one terminal client | accepted |
| [0002](0002-rust-ratatui-stack.md) | Rust with ratatui, tokio and a small dependency set | accepted |
| [0003](0003-api-transport-graphql-and-socketio.md) | Talk to Inbox as a signed-in user over GraphQL and Socket.IO | accepted |
| [0004](0004-authentication-loopback-and-device-code.md) | Authentication — existing native client, user-supplied secret, loopback PKCE, device-code fallback | accepted |
| [0005](0005-credential-storage.md) | Credentials in the OS keyring, 0600 file fallback | accepted |
| [0006](0006-sqlite-local-cache.md) | SQLite cache as the client's read model | accepted |
| [0007](0007-config-profiles-and-paths.md) | TOML config, environment profiles and XDG paths | accepted |
| [0008](0008-tui-architecture-and-vim-keymap.md) | TUI architecture — single state, action dispatch, vim modal keymap | accepted |
| [0009](0009-message-rendering.md) | Render markdown and HTML email as styled terminal text | accepted |
| [0010](0010-composer-inline-and-external-editor.md) | Composer — inline editor plus `$EDITOR`, persistent drafts | accepted |
| [0011](0011-scriptable-commands-and-output-contract.md) | Non-interactive commands, `--json` contract and exit codes | accepted |
| [0012](0012-distribution-and-release.md) | Distribution — GitHub Actions, static binaries, Homebrew, cargo, install script | accepted |
| [0013](0013-post-mvp-extensions.md) | Post-MVP extensions — direction for eight selected features | accepted |
| [0014](0014-ui-direction.md) | UI direction — grouped messages, Activity view, palette, which-key, demo mode | accepted |
| [0015](0015-media-emoji-images-gifs-attachments.md) | Media in the terminal — emoji, images, GIFs and attachments | accepted |
| [0016](0016-schema-source-repo-file-or-introspection.md) | Schema source — Inbox's committed SDL file or live introspection | accepted |
| [0017](0017-native-client-is-public.md) | The native client is public; the client secret is optional | accepted |
| [0018](0018-sign-in-through-inbox-handoff.md) | Sign in through Inbox's browser hand-off when authentik tokens are unusable | accepted |
| [0019](0019-forward-and-new-email-through-public-api.md) | Forward and new email through Inbox's public API and its official SDK | accepted |
| [0021](0021-stay-signed-in-with-the-desktop-session.md) | Stay signed in with Inbox's web session, as the desktop app does | accepted |
| [0020](0020-windows-support.md) | Support Windows | accepted |
| [0022](0022-receive-the-sign-in-link-from-any-browser.md) | Receive the sign-in link from any browser | accepted |
