<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/branding/banner-dark.svg">
    <img src="docs/branding/banner-light.svg" alt="rmfakecloud-proxy-rs: point your reMarkable at your own cloud" width="100%">
  </picture>
</p>

<p align="center">
  <a href="https://github.com/MaymiPR/rmfakecloud-proxy-rs/releases/latest"><img alt="Latest release" src="https://img.shields.io/github/v/release/MaymiPR/rmfakecloud-proxy-rs?color=2447B8&label=release"></a>
  <a href="https://github.com/MaymiPR/rmfakecloud-proxy-rs/actions/workflows/ci.yml"><img alt="CI" src="https://github.com/MaymiPR/rmfakecloud-proxy-rs/actions/workflows/ci.yml/badge.svg"></a>
  <img alt="Tested on: Paper Pro Move, software 3.29.1" src="https://img.shields.io/badge/tested%20on-Paper%20Pro%20Move%2C%203.29.1-1d2333">
  <a href="LICENSE"><img alt="License: AGPL v3" src="https://img.shields.io/badge/license-AGPL--3.0-2447B8"></a>
  <a href="https://claude.com/claude-code"><img alt="Built with Claude Code" src="https://img.shields.io/badge/built%20with-Claude%20Code-D97757?logo=claude&logoColor=white"></a>
</p>

# rmfakecloud-proxy-rs

Points a reMarkable tablet at your own rmfakecloud server: a local TLS proxy and its installer in one static Rust
binary for the Paper Pro family and reMarkable 1 and 2. Installs without dropping the xovi mods, restarts the
interface only when needed, and repairs after an OS update. A Rust rewrite of ddvk/rmfakecloud-proxy.

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/install-dark.svg">
    <img src="docs/screenshots/install.svg" width="100%"
      alt="A first install: the files written, the system files changed, restart=needed, then status, every field yes">
  </picture>
</p>

The tablet's software talks to the reMarkable cloud by name. This tool points those names at the tablet itself,
answers them with a TLS proxy on `127.0.0.1:443` that the tablet trusts, and passes every request on to your own
server, for example [rmfakecloud-rs](https://github.com/MaymiPR/rmfakecloud-rs) or
[rmfakecloud](https://github.com/ddvk/rmfakecloud).

> **Tested on a Paper Pro Move, firmware 3.29.1** (2026-12-18): installed over the original Go proxy, sync works both
> ways before and after a reboot, and the tablet accepts the proxy's certificates. Not yet tested: other models, and
> `repair` after a real OS update.

rmfakecloud-proxy-rs is an independent project. It is not affiliated with, endorsed by or sponsored by reMarkable AS.
reMarkable is their name and only says which tablets the tool works with. Pointing a reMarkable at your own server
changes its system, at your own risk.

## How it was built

The code, the tests and this documentation are made with Claude (Anthropic's AI), as a rewrite of
[ddvk/rmfakecloud-proxy](https://github.com/ddvk/rmfakecloud-proxy): same host names, paths and `proxy.yml`, so the two
can replace each other. CI tests each change on Ubuntu, among others on mounts shaped like the tablet's and with an
install over the earlier release. Version 1.0.0 was tried on the maintainer's own reMarkable before its release.

## Features

- **One binary.** The proxy and its installer, static, for `aarch64` (Paper Pro family) and `armv7` (reMarkable 1
  and 2). HTTP/1.1, HTTP/2 and websockets, so live sync notifications work.
- **Keeps your mods.** On the Paper Pro, where `/` is read-only, it writes the system files from a private view
  without unmounting `/etc`, so xovi stays loaded.
- **Restarts only what it must.** The interface restarts only when the cloud's names or the trusted authorities
  change, on a first install. An upgrade restarts the proxy alone.
- **Narrow certificates.** Its certificate authority can vouch only for the reMarkable cloud's names, and its key is
  never stored. `status` says `certs=renew` two months before they end, and `repair` makes new ones.
- **Survives OS updates.** `status` says `repair=needed` after an update; `repair` writes the system files back from
  `/home`.
- **Made for scripts.** `--dry-run` lists every file it would write; the last line of each command and the status
  line are stable `key=value` lines, and `status` exits 3 when a repair is needed ([the interface](docs/INTERFACE.md)).

## Quick start

Download `rmfakecloud-proxy-<version>-aarch64` (Paper Pro family) or `-armv7` (reMarkable 1 and 2) and `SHA256SUMS`
from the [latest release](https://github.com/MaymiPR/rmfakecloud-proxy-rs/releases/latest). On your computer:

```sh
sha256sum -c --ignore-missing SHA256SUMS
gh attestation verify rmfakecloud-proxy-<version>-aarch64 --repo MaymiPR/rmfakecloud-proxy-rs   # optional
scp rmfakecloud-proxy-<version>-aarch64 root@<tablet>:/tmp/rmfakecloud-proxy
```

On the tablet, as root:

```sh
/tmp/rmfakecloud-proxy install https://<server> --dry-run   # what would change; writes nothing
/tmp/rmfakecloud-proxy install https://<server>
/home/root/rmfakecloud/rmfakecloud-proxy status
```

`<server>` is your own server's address. The first install restarts the interface once, so the tablet trusts the
new certificates.

## Usage

| Command | Does |
|---|---|
| `install <url> [client-cert client-key]` | Installs or upgrades the proxy, its certificates and its service. |
| `setcloud <url> [client-cert client-key]` | Changes your server's address; restarts the proxy, never the interface. |
| `repair` | Writes the system files again after an OS update. |
| `status` | One line: what is in place, and whether a repair is needed. |
| `uninstall` | Removes everything and points the tablet back at reMarkable's cloud. |
| `fixsync` | Marks every document as not synced (run with the interface stopped). |
| `gencert` | Makes the certificates when they are missing or due. |
| `version` | Prints the version. |

`--dry-run` says what would change and changes nothing. `--no-restart` leaves an interface restart to the caller and
says `restart=needed` instead. The address must be `https://`; `--allow-http` accepts `http://`, which sends your
device token and documents unencrypted.

An upgrade over an earlier release keeps the certificates and the config and restarts only the proxy:

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/upgrade-dark.svg">
    <img src="docs/screenshots/upgrade.svg" width="100%"
      alt="An upgrade from 0.1.0: only the binary and version.txt change, restart=no, and status says version=1.0.0">
  </picture>
</p>

After every OS update, run `status` (it exits 3 when it says `repair=needed`). Until `repair` has run the tablet does
not reach your server, and nothing on the tablet says so. On the tablet, `repair --dry-run` and the proxy's log look
like this:

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/tablet-dark.svg">
    <img src="docs/screenshots/tablet.svg" width="100%"
      alt="On a Paper Pro Move: repair --dry-run finds everything in place, and the log shows BadCertificate lines">
  </picture>
</p>

Lines such as `TLS: received fatal alert: BadCertificate` from `127.0.0.1` are normal background: some program on the
tablet checks certificates with a trust store of its own and refuses the proxy's (the original Go proxy logged the
same). Under systemd they are logged at debug priority, so `journalctl -u rmfakecloud-proxy -p info` leaves them out.

## Configuration

`install` writes `/home/root/rmfakecloud/proxy.yml`, which the service runs with (`rmfakecloud-proxy -c proxy.yml`):

```yaml
# rmfakecloud-proxy settings; `rmfakecloud-proxy setcloud <url>` changes the upstream
addr: "127.0.0.1:443"
cert: "/home/root/rmfakecloud/proxy.bundle.crt"
key: "/home/root/rmfakecloud/proxy.key"
upstream: "https://cloud.example.com"
```

`client_cert` and `client_key` add a client certificate for your server, and `allow_http: true` records
`--allow-http`. Change the address with `setcloud` rather than by hand. The proxy also accepts the original's flags
(`-addr`, `-cert`, `-key`, `-client-cert`, `-client-key`, `<url>`), so the original's service file keeps working.

## Documentation

| Document | For |
|---|---|
| [docs/HOW-IT-WORKS.md](docs/HOW-IT-WORKS.md) | Every file it writes, OS updates, going back to the original |
| [docs/INTERFACE.md](docs/INTERFACE.md) | The lines and exit codes scripts can rely on |
| [CHANGELOG.md](CHANGELOG.md) | Changes per version |
| [CLAUDE.md](CLAUDE.md) | The design, and what is proven where |

## Building from source

Rust stable. `scripts/check.sh` runs the lint, clippy and the unit tests; `scripts/build.sh` makes the static
binaries with `SHA256SUMS` (CI runs it, with Ubuntu's cross compilers).

## Contributing

Found a bug? Open an [issue](https://github.com/MaymiPR/rmfakecloud-proxy-rs/issues) with the version, your tablet's
model and software, and the output of `status`. To change the code, read [CONTRIBUTING.md](CONTRIBUTING.md).

## Security

**What it does.** It runs as root, writes the system files in [docs/HOW-IT-WORKS.md](docs/HOW-IT-WORKS.md), and adds
a certificate authority of its own to the tablet's trust store, limited to the reMarkable cloud's names. The proxy
listens on the tablet's loopback address only and passes everything on to the one server you named.

**What it does not.** After an OS update the system files are gone until `repair` writes them again; until then the
tablet does not reach your server.

**What you do.** Check each download against `SHA256SUMS` (and its attestation), use an `https://` address, and run
`status` after every OS update.

A way to make it write outside the files it names, or read or change what it passes on, is a security bug: please
report it privately, as [SECURITY.md](SECURITY.md) describes, not in a public issue.

## License

rmfakecloud-proxy-rs is free software under the [GNU Affero General Public License v3](LICENSE). It follows
[ddvk/rmfakecloud-proxy](https://github.com/ddvk/rmfakecloud-proxy) (MIT); the code here is written anew in Rust.
