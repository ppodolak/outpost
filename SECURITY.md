# Security

## Reporting a vulnerability

Please **do not open a public issue**. Report it privately through GitHub:
[Security → Report a vulnerability](https://github.com/ppodolak/outpost/security/advisories/new).

Include what you found, how to reproduce it, and the version
(`outpost --version`). You'll get an answer within a few days, and credit in
the release notes if you'd like.

## Scope

In scope: outpost itself, meaning how it signs in, stores credentials (system
keychain or the `0600` file fallback), handles links, attachments and
notifications, and runs hooks.

Out of scope: Inbox's servers and authentication service. Report those to the
Inbox team.

## Supported versions

Fixes go into the latest release.
