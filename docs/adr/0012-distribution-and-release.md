# ADR-0012: Distribution — GitHub Actions builds, static binaries, Homebrew, cargo, install script

- **Status:** accepted
- **Date:** 2026-12-09
- **Author:** Paweł Podolak

## Context

Targets: macOS (arm64, x86_64) and Linux (x86_64, aarch64). Users chose four
channels: release binaries, Homebrew tap, `cargo install`, install script.

## Decision

- **CI on GitHub Actions.** On every PR: `fmt`, `clippy -D warnings`,
  `cargo test`, `cargo deny`, build on `ubuntu-latest` and `macos-latest`.
- **Releases with `cargo-dist`** on tag `vX.Y.Z`: builds
  `aarch64-apple-darwin`, `x86_64-apple-darwin`,
  `x86_64-unknown-linux-musl`, `aarch64-unknown-linux-musl`; uploads tarballs
  + SHA-256 checksums to the GitHub release; generates the shell installer and
  Homebrew formula.
- **Linux binaries are static musl** (rustls, bundled SQLite, pure-Rust
  keyring backend) so they run on any distro, including Alpine.
- **macOS binaries** are codesigned and notarized when Apple Developer
  credentials are configured as repository secrets; until then the README
  documents `xattr -d com.apple.quarantine` and Homebrew (which avoids it).
- **Homebrew tap** repository `outpost-cli/homebrew-tap` (name to confirm),
  formula updated by the release job.
- **Install script** `install.sh`: POSIX `sh`, detects OS/arch with `uname`,
  downloads the matching tarball, verifies the SHA-256, installs to
  `~/.local/bin` (or `$OUTPOST_INSTALL_DIR`), never uses `sudo` itself.
- **crates.io:** the name `outpost` is taken; until a crate name is chosen,
  `cargo install --git https://github.com/ppodolak/outpost outpost`.
- **Versioning:** SemVer. The JSON output (ADR-0011) and config format
  (ADR-0007) are the public contract. `CHANGELOG.md` per release.
- `outpost --version` prints version, commit and the schema hash
  from `graphql/SOURCE`.

## Alternatives considered

| Option | Pros | Cons |
|--------|------|------|
| GitHub Actions + cargo-dist (chosen) | Generates installer, formula, checksums; native macOS runners | Repo must be on GitHub |
| GitLab CI | Familiar to the team | No hosted macOS runners on standard plans; more hand-written release scripts |
| glibc Linux builds | Standard | Breaks on older/newer glibc and Alpine |

## Consequences

- The outpost repo lives on GitHub.
- Unsigned macOS builds show a Gatekeeper warning until signing is set up.
