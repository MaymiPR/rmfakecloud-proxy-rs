# Changelog

All notable changes to this project are documented here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and the project uses
[Semantic Versioning](https://semver.org/spec/v2.0.0.html). Tags are bare versions, for example `1.2.3`.

## [Unreleased]

### Added

- The proxy: TLS on `127.0.0.1:443` for the reMarkable cloud's names (HTTP/1.1 and HTTP/2), every request passed on
  to your server with `Host` set to it, websocket upgrades passed through. It takes the original proxy's flags and
  `-c` YAML file, so either binary runs the other's unit.
- `install`, `setcloud`, `repair`, `uninstall` (each with `--dry-run`), `status`, `fixsync` and `gencert`. The system
  files are written lastingly without unmounting `/etc`, the interface restarts only when the hosts block or the
  trusted authorities change (`--no-restart` leaves it to the caller), and certificates the original made are kept.
- Static binaries for the Paper Pro family (`aarch64`) and reMarkable 1 and 2 (`armv7`), with `SHA256SUMS`.
- Release files carry a build provenance attestation, so `gh attestation verify` shows that this repository's
  release workflow built them.

### Known limits

- Tested in CI on mounts shaped like the tablet's, with a full round trip through the proxy; the first test on a
  tablet (Paper Pro Move, OS 3.29) is next.
- New certificates are ECDSA P-256; RSA ones the original made are kept and used.
