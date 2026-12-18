# Contributing

Thank you for helping. This repository follows MaymiPR's standard for repositories; this page says how to work here
and where it differs.

## Working on a change

1. Branch from an up-to-date `main`: `feat/`, `fix/`, `docs/`, `chore/` or `ci/` and a short name.
2. Run the local check: `scripts/check.sh`. It prints one `CHECK` line and exits 0 only when nothing failed.
3. Open a pull request. It merges as one squashed commit once Lint and CI pass; branches must be up to date with
   `main`.

Tests run on a computer without a tablet. A change to what the binary does on the tablet is tried on a tablet before
a release.

## Security fixes

A fix for a reported weakness follows the project's
[security fix flow](https://github.com/MaymiPR/rmfakecloud-rs/blob/main/CONTRIBUTING.md#security-fixes):
a draft advisory, neutral branch and pull request titles, the release, then the advisory. Never describe an unfixed
weakness in a public issue, pull request, commit message or CHANGELOG entry.

## Building for the tablet

`scripts/build.sh` builds the static binaries (`aarch64-unknown-linux-musl`, `armv7-unknown-linux-musleabihf`)
into `dist/` with `SHA256SUMS`. It needs the two rustup targets and Ubuntu's `gcc-aarch64-linux-gnu` and
`gcc-arm-linux-gnueabihf`; CI has them.

## Releases

A release is a pushed tag that is v and the version in `Cargo.toml`, for example `v1.2.3`. The release workflow builds
the binaries and publishes them with `SHA256SUMS`. Only the maintainer pushes tags.

## Deviations from the standard

- The local check reports the tablet build as `build=ci` instead of incomplete when the musl targets or cross
  compilers are missing, because the maintainer's computer builds the tablet binaries through CI only.
- The local check reports the dependency check as `deny=ci` when `cargo-deny` is not installed, because the
  maintainer's computer gets no tools installed for the checks; CI builds it at a fixed version and runs it.
- CI also runs once a week, because an advisory can be published against a dependency without any change here.
