# CLAUDE.md: instructions for working in rmfakecloud-proxy-rs

Points a reMarkable tablet at your own rmfakecloud server: a local TLS proxy and its installer in one static Rust
binary for the Paper Pro family and reMarkable 1 and 2. Installs without dropping the xovi mods, restarts the
interface only when needed, and repairs after an OS update. A Rust rewrite of ddvk/rmfakecloud-proxy.

Read this page first, then [CONTRIBUTING.md](CONTRIBUTING.md).

## The check

```text
scripts/check.sh   lint, clippy (zero warnings), unit tests; the tablet build where the tools exist, else CI
scripts/build.sh   the static aarch64 and armv7 binaries into dist/, with SHA256SUMS (CI runs it)
```

## Rules

- Work on a branch and merge through a pull request with squash auto-merge once Lint and CI pass.
- Tests run on a computer without a tablet; anything that touches the tablet is behind `cfg(target_os = "linux")`.
- Nothing is installed on the maintainer's computer to build for the tablet: CI builds the binaries.

## Never

- Never write a host name, address, device id, account name or token of a real installation into a tracked file, a
  commit message, an issue or a log excerpt. Examples use `example.com` and `CHANGE_ME`.
- Never push a tag: releases are the maintainer's.
- Never touch the tablet's bootloader, partitions, A/B slots or firmware.
