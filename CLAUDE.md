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
- Before the maintainer tags a release, a pull request renames `## [Unreleased]` in CHANGELOG.md to
  `## [x.y.z] - YYYY-MM-DD`: the release workflow takes the release notes from that section.

## Never

- Never write a host name, address, device id, account name or token of a real installation into a tracked file, a
  commit message, an issue or a log excerpt. Examples use `example.com` and `CHANGE_ME`.
- Never push a tag: releases are the maintainer's.
- Never touch the tablet's bootloader, partitions, A/B slots or firmware.

## Design (for the session that builds it)

Built: `src/config.rs` (the original's flags and YAML file, the upstream and path joining), `src/serve.rs` (the
proxy), `src/certs.rs` (the authority and server certificate), `src/system.rs` (the hosts block, the trust bundle,
the unit), `src/setup.rs` (the commands), `src/persist.rs` (lasting writes, the same module as xovi-tripletap-rs's).
Proven in CI: the unit tests (among them a full round trip through the proxy over HTTP/1.1, HTTP/2 and an upgrade),
and the lasting writes on real mounts shaped like the tablet's (`tests/overlay.sh`, as root). Run on a Paper Pro
Move (OS 3.29.1) on 2026-12-18: install over the Go proxy, sync both ways, a reboot.

Kept on purpose: rustls with *ring*, whose provider rustls marks deprecated for lacking post-quantum key exchange,
because aws-lc needs cmake for the cross build (see `serve::provider`).

Security rules, from the audit (SEC-15, SEC-31, SAF-06, SAF-10): the authority is limited by name constraints to the
names in `system.rs` `HOSTS` and no addresses, and the server certificate names exactly those; the authority's key
lives only in memory while the server certificate is signed, is never written, and a `ca.key` an earlier install left
is removed by `install`, `repair` and `gencert`. Certificates last 825 days and are made anew (ECDSA P-256) when the
kept ones lack the constraints (the original's RSA ones do), end within 60 days, or the key does not match the
bundle; `status` says `certs=renew` then. The proxy's upstream trust store leaves out the certificates it shows
itself. `install`, `setcloud` and `repair` (also for the address it takes from a unit the original wrote) refuse
`http://` unless `--allow-http`, which `proxy.yml` records as `allow_http: true` (the original ignores the key); the
proxy itself refuses an `http://` upstream that neither the file nor `-allow-http` allows
(`config::running_upstream`), and warns when one is allowed.
The restart decision reads the hosts file and trust bundle through the overlay before the lasting write
(`persist::change_at`), and counts a lasting change too. An interface restart ends with the interface running
whatever failed (`restart_interface_with`); `fixsync` goes past a file it cannot change and writes each through a
temporary file.

### What the original does (ddvk/rmfakecloud-proxy v0.0.11, MIT)

- The proxy: a Go `httputil.ReverseProxy` serving TLS on `-addr` (default `:443`) with `-cert`/`-key`, passing every
  request to the upstream URL (its path joined to the request's, its query prepended, `Host` set to the upstream's),
  optional mTLS to the upstream (`-client-cert`, `-client-key`), or a YAML file with `-c` (keys `cert`, `key`,
  `upstream`, `addr`, `client_cert`, `client_key`; a bare number as `addr` means `:<n>`). `-version` prints the
  version. Go's server offers HTTP/2 and passes protocol upgrades (websockets) through: keep both, the tablet's sync
  notifications use a websocket.
- The installer (`installer-rmpro.sh` for the Paper Pro family, `installer-rm12.sh` for 1 and 2: one shell script
  with the gzipped binary appended). Commands: `install [url] [client-cert] [client-key]`, `uninstall`, `gencert`,
  `setcloud [url] ...`. Install, in order: on a Paper Pro `mount -o remount,rw /` and `umount -R /etc`; the binary to
  `/home/root/rmfakecloud/rmfakecloud-proxy`; an RSA 2048 CA (`CN=rmfakecloud`, 3650 days) and a server certificate
  (`CN=*.appspot.com`, the names in `system.rs` `CERT_NAMES`) in that directory (`ca.crt`, `ca.key`, `proxy.key`,
  `proxy.crt`, `proxy.bundle.crt` = proxy + CA), reused when present; the CA copied to
  `/usr/local/share/ca-certificates/ca.crt` and `update-ca-certificates --fresh` (which links `/etc/ssl/certs/ca.pem`
  and rebuilds `/etc/ssl/certs/ca-certificates.crt`); the unit `/etc/systemd/system/rmfakecloud-proxy.service`
  (`ExecStart=... -addr 127.0.0.1:443 -cert .../proxy.bundle.crt -key .../proxy.key <url>`, `After=home.mount`),
  enabled and restarted; the block `# rmfake_start` ... `# rmfake_end` appended to `/etc/hosts` (13 names, see
  `system.rs` `HOSTS`); then `systemctl stop xochitl`, every `*.metadata` in `~/.local/share/remarkable/xochitl`
  rewritten from `"synced": true` to `"synced": false` (so the switch of clouds deletes nothing), `systemctl start
  xochitl`. Uninstall undoes each and deletes `/home/root/rmfakecloud`.
- Rough edges to fix: `umount -R /etc` also drops xovi's drop-in (a tmpfs on
  `/etc/systemd/system/xochitl.service.d`), so the interface it starts runs without the mods; it always restarts the
  interface; nothing repairs the system files after an OS update (they live on the root partition, which an update
  replaces), while `/home` keeps the binary and certificates.

### What rmfakecloud-rs relies on today (read-only for this repository; track A owns it)

- `src/link/proxy.rs` pins the two installers of `v0.0.11` by sha256; `tablet/link.sh` (the dispatcher) receives one
  into `/home/root/rmfakecloud/install.sh` (`installer` step), and its `proxy` step runs
  `"$proxy" install "$url" </dev/null`, then Vellum's mount-restore, then xovi's start. It refuses addresses that are
  not `http(s)://` with `[A-Za-z0-9.:/_-]`, and hosts the proxy answers itself (localhost, 127.*, appspot.com,
  remarkable.com, remarkable.engineering). `scripts/check_client_pins.sh` checks those pins against GitHub.
- Switching the server to this tool is track A's change: a new pin (this repository's release asset and sha256) and
  a dispatcher step. Keep `install <url>` working with stdin closed, and print one result line a script can read.

### The plan

One static binary, `rmfakecloud-proxy`, that is both the proxy and its installer:

- With no command, or Go-style flags, it is the proxy and accepts the original's flags and `-c` file, so the
  original's unit file keeps working with this binary in its place.
- `install <url> [client-cert client-key] [--dry-run] [--no-restart] [--allow-http]`: copies itself to
  `/home/root/rmfakecloud/rmfakecloud-proxy`; writes `/home/root/rmfakecloud/proxy.yml`; keeps certificates that are
  there and still good (see the security rules above), else makes new ones with rcgen; writes the unit (`ExecStart`
  with `-c proxy.yml`, which the original also reads), its enable link, the hosts block, the CA file, the `ca.pem`
  link and the CA in the trust bundle (appended, not a full `update-ca-certificates` run); `daemon-reload` and restarts
  the proxy. The interface restarts only when the hosts block or the trust bundle changed (lastingly or in the running
  system), and
  then: stop, the synced-flag rewrite, `reset-failed`, start through `/home/root/xovi/start` when it is there, else
  `systemctl start xochitl`. `--no-restart` leaves that to the caller (the dispatcher holds its own guard around
  restarts) and prints `restart=needed` plus a `fixsync` command for the stopped interface.
- `setcloud <url>`: the config and unit only, restarts the proxy, never the interface.
- `repair`: the system files again from what `/home/root/rmfakecloud` holds (`proxy.yml`, else the URL in a unit the
  original wrote); for after an OS update.
- `uninstall [--dry-run]`: the reverse, the synced-flag rewrite, and deletes `/home/root/rmfakecloud`.
- `status`: one line, `key=value`, including `repair=needed` when the home files are there and the system files are
  not.
- Crates: tokio (current-thread), hyper 1 + hyper-util (server auto h1/h2 with upgrades, legacy client), rustls with
  `ring` (not aws-lc, which needs cmake), tokio-rustls, hyper-rustls, rustls-native-certs plus webpki-roots for the
  upstream, rcgen with `ring`. ring's C code is the only C: CI compiles it with Ubuntu's cross gcc
  (`scripts/build.sh`). Verified on Windows: these crates resolve and build for the host with `ring`.

### Lasting writes without `umount -R /etc` (proven in CI on real mounts and on a Paper Pro Move)

Facts read on a Paper Pro Move, OS 3.29.1: `/` is ext4, read-only; `/etc` is an overlay whose lower directory is the
root partition's own `/etc` and whose upper is a tmpfs (`/var/volatile/etc`), so anything written through it is gone
at the next boot; `/etc/dropbear` (home partition) and xovi's tmpfs drop-in are mounted on top. BusyBox userland;
`update-ca-certificates`, `openssl` and `bash` exist.

The idea: a thread calls `unshare(CLONE_NEWNS)`, makes its mounts private, detaches every mount at or under `/etc` in
that namespace only, and remounts `/` writable there (`MS_REMOUNT` changes the superblock, which is global, and that
namespace's mount; the global `/` mount keeps its own read-only flag). Files written there go to the root partition's
`/etc`, the overlay's lower layer: that copy is what the next boot reads. The thread then remounts `/` read-only and
ends, and the same change is written through the global `/etc` so the running system sees it now. Files outside `/etc`
(`/usr/local/share/ca-certificates`) are on the root partition itself and need the lasting write only. On reMarkable
1 and 2 (`/` writable, no overlay) one plain write is enough. After an OS update the other A/B slot boots with none of
these files; `/home` still has everything, and `repair` puts them back.

### How the writes persist, and what is proven

- **Across a reboot.** The overlay's upper layer (`/var/volatile/etc`) is a tmpfs, empty at every boot; the lower layer
  is the root partition's own `/etc`. The lasting copy is written into that lower layer, so after a reboot the overlay
  shows it. The running copy, written through the overlay, only makes the change visible before that reboot.
- **After an OS update.** An update writes the new system to the other A/B root partition and boots it; that partition
  has none of these files. The home partition (`/home`, encrypted, kept by updates) still holds the binary, its config
  and certificates, so `repair` writes the system files again. Until then the tool does not run (as with the
  original). Nothing here touches the bootloader, the partitions or the A/B slots.
- **Proven in CI** (`tests/overlay.sh`, on Ubuntu's kernel, as root, on mounts shaped like the tablet's: a read-only
  ext4 root on a writable device, an overlay on its `etc` with a tmpfs upper layer, a tmpfs drop-in on top): the change
  lands in the root's own `etc` and in the running overlay; the drop-in stays mounted with its file; the root stays
  read-only for everyone else; the change is still there when the overlay is made anew with an empty upper layer.
- **Read on the tablet, read-only** (Paper Pro Move, OS 3.29.1, kernel 6.12): `/` is `/dev/root` (a plain ext4
  partition, no dm-verity), read-only both as a mount and as a superblock; `/etc` is the overlay above, with shared
  propagation; the drop-in tmpfs is on `/etc/systemd/system/xochitl.service.d`; mount namespaces and
  `/proc/thread-self` exist. The power button is `event0` (`44440000.bbnsm:pwrkey`). `update.conf` has no
  `RELEASE_VERSION`, so the OS version comes from `IMG_VERSION` in `/etc/os-release`.
- **Proven on the tablet** (Paper Pro Move, OS 3.29.1, 2026-12-18): the root partition becomes writable in the
  private namespace, the files land in both layers, and they are there after a real reboot. That build could not make
  the partition itself read-only again ("Resource busy": the running `/etc` overlay still held the files it had
  replaced); `/` stayed read-only for every program and was read-only after the reboot. Since then the tool drops
  those cached entries and tries again (`persist::read_only_again`); CI reproduces the refusal and checks the
  partition's own flag (`tests/overlay.sh`). On 2026-12-18 1.0.0 was also installed over 0.1.0 on the tablet; an
  upgrade writes no system file, so it did not exercise that retry. Unproven: that retry on the tablet, and `repair`
  after a real OS update.

### CI and testing

Nothing is installed on the maintainer's PC (his answer: "No, build on GitHub"); the PC runs clippy and the unit
tests for its own target. Linux-only code sits behind `cfg(target_os = "linux")` and is compiled and tested by CI on
Ubuntu; `scripts/build.sh` makes the static aarch64 and armv7 binaries. A test plan for the tablet goes to the lead,
who arranges it with track A: exactly which files are written where, the commands, and how to undo it (the original
installer's `uninstall`, or putting the original unit back).
