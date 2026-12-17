# rmfakecloud-proxy-rs

Points a reMarkable tablet at your own rmfakecloud server: a local TLS proxy and its installer in one static Rust
binary for the Paper Pro family and reMarkable 1 and 2. Installs without dropping the xovi mods, restarts the
interface only when needed, and repairs after an OS update. A Rust rewrite of ddvk/rmfakecloud-proxy.

> **Status: in development.** No release yet. The design is in [CLAUDE.md](CLAUDE.md).

## What it does

The tablet's software talks to the reMarkable cloud by name. This tool makes those names point to the tablet itself
(`/etc/hosts`), answers them with a TLS proxy on `127.0.0.1:443` whose certificate authority the tablet trusts, and
passes every request on to your own server, for example a self-hosted
[rmfakecloud](https://github.com/ddvk/rmfakecloud) or [rmfakecloud-rs](https://github.com/MaymiPR/rmfakecloud-rs).

## Install

Releases carry `rmfakecloud-proxy-<version>-aarch64` (Paper Pro family) and `rmfakecloud-proxy-<version>-armv7`
(reMarkable 1 and 2), with `SHA256SUMS`. On the tablet, as root:

```sh
./rmfakecloud-proxy install https://cloud.example.com
```

`--dry-run` shows what would change first. `setcloud <url>` changes the address, `repair` puts the system files back
after an OS update, `uninstall` points the tablet back at reMarkable's cloud, and `status` prints one line of what is
in place. The interface restarts only when the names it resolves or the authorities it trusts change.

## Credits

The behaviour follows [ddvk/rmfakecloud-proxy](https://github.com/ddvk/rmfakecloud-proxy) (MIT): the host names, the
certificate's names and the installer's paths are kept so the two tools can replace each other. The code here is
written anew in Rust.

## Licence

[AGPL-3.0](LICENSE).
