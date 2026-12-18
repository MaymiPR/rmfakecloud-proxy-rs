# Changelog

All notable changes to this project are documented here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and the project uses
[Semantic Versioning](https://semver.org/spec/v2.0.0.html). Tags are v and the version, for example `v1.2.3`.

## [Unreleased]

## [1.0.0] - 2026-12-18

### Added

- The proxy: TLS on `127.0.0.1:443` for the reMarkable cloud's names (HTTP/1.1 and HTTP/2), every request passed on
  to your server with `Host` set to it, websocket upgrades passed through. It takes the original proxy's flags and
  `-c` YAML file, so either binary runs the other's unit.
- `install`, `setcloud`, `repair`, `uninstall` (each with `--dry-run`), `status`, `fixsync` and `gencert`. The system
  files are written lastingly without unmounting `/etc`, the interface restarts only when the hosts block or the
  trusted authorities change (`--no-restart` leaves it to the caller), and certificates the original made are kept.
- The certificate authority vouches only for the reMarkable cloud's names, and its key is never stored; a `ca.key`
  from an earlier install is removed. Certificates last a little over two years and are made anew by `install`,
  `repair` and `gencert` when due (`status` says `certs=renew`).
- `install`, `setcloud` and `repair` take an `http://` address only with `--allow-http`, which `proxy.yml` then
  records (`allow_http: true`); the proxy refuses to run with an `http://` address the file or its command line does
  not allow, and says what to run.
- An interface restart always ends with the interface running; `fixsync` goes on past a document it cannot change.
- The lasting writes make the root partition read-only again afterwards even when the kernel first refuses it as
  busy.
- A client on the tablet that refuses the proxy's certificate, or closes before the TLS goodbye, is logged at debug
  priority under systemd.
- The last line of each command and the status line are stable `key=value` lines for scripts, and `status` exits 3
  when a repair is needed ([docs/INTERFACE.md](docs/INTERFACE.md)).
- Static binaries for the Paper Pro family (`aarch64`) and reMarkable 1 and 2 (`armv7`), with `SHA256SUMS`.
- Release files carry a build provenance attestation, so `gh attestation verify` shows that this repository's
  release workflow built them.

### Known limits

- Tested on a Paper Pro Move (OS 3.29.1): installed over the original Go proxy, sync both ways before and after a
  reboot, and 1.0.0 installed over 0.1.0. Not yet tested: other models, `repair` after a real OS update, and the retry
  that makes the root partition read-only again on a tablet (CI covers it on mounts shaped like the tablet's).
- Certificates the original made (RSA, without name limits) are replaced on the first install, which changes the
  trusted authority and so restarts the interface once.
