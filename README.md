# rmfakecloud-proxy-rs

Points a reMarkable tablet at your own rmfakecloud server: a local TLS proxy and its installer in one static Rust
binary for the Paper Pro family and reMarkable 1 and 2. Installs without dropping the xovi mods, restarts the
interface only when needed, and repairs after an OS update. A Rust rewrite of ddvk/rmfakecloud-proxy.

> **Status: tested on a Paper Pro Move (OS 3.29.1), 2026-12-18.** Installed over the Go proxy: sync works both ways
> before and after a reboot, and the tablet accepts the new name-limited certificates. Not yet tested: other models,
> and `repair` after an OS update. The design is in [CLAUDE.md](CLAUDE.md).

## What it does

The tablet's software talks to the reMarkable cloud by name. This tool makes those names point to the tablet itself
(`/etc/hosts`), answers them with a TLS proxy on `127.0.0.1:443` whose certificate authority the tablet trusts, and
passes every request on to your own server, for example a self-hosted
[rmfakecloud](https://github.com/ddvk/rmfakecloud) or [rmfakecloud-rs](https://github.com/MaymiPR/rmfakecloud-rs).

## Install

Releases carry `rmfakecloud-proxy-<version>-aarch64` (Paper Pro family) and `rmfakecloud-proxy-<version>-armv7`
(reMarkable 1 and 2), with `SHA256SUMS`. Check the download, copy it to the tablet, and install it there as root:

```sh
sha256sum -c --ignore-missing SHA256SUMS
# optional, with the GitHub CLI: shows that this repository's release workflow built the file
gh attestation verify rmfakecloud-proxy-<version>-aarch64 --repo MaymiPR/rmfakecloud-proxy-rs
scp rmfakecloud-proxy-<version>-aarch64 root@<tablet>:/tmp/rmfakecloud-proxy
/tmp/rmfakecloud-proxy install https://cloud.example.com --dry-run   # on the tablet: what would change
/tmp/rmfakecloud-proxy install https://cloud.example.com
```

`setcloud <url>` changes the address, `repair` puts the system files back after an OS update, `uninstall` points the
tablet back at reMarkable's cloud, and `status` prints one line of what is in place. The last line of `install`,
`repair` and `uninstall` is `rmfakecloud-proxy <what> restart=no|needed|done`, for scripts; `--no-restart` leaves
any restart of the interface to the caller. The address must be `https://`: `--allow-http` takes `http://`, which
sends the device token and every document across the network unencrypted. `proxy.yml` then records that choice
(`allow_http: true`); the proxy refuses to run with an `http://` address that was not allowed this way, and `repair`
refuses to carry one over, each with the command to run.

## What it changes on the tablet

- `/home/root/rmfakecloud/`: the binary, `proxy.yml`, `version.txt`, the certificate authority's certificate, and
  the server certificate with its key. The authority can vouch only for the reMarkable cloud's names, and its own key
  is never stored: it exists in memory while the server certificate is signed. A `ca.key` an earlier install left
  (the original keeps one) is removed. Certificates last a little over two years; `install`, `repair` and `gencert`
  make new ones when the kept ones end within 60 days or lack those limits (the original's do), and `status` says
  `certs=renew` when that is due.
- `/etc/systemd/system/rmfakecloud-proxy.service` and its enable link, a `# rmfake_start` ... `# rmfake_end` block in
  `/etc/hosts`, the authority in `/usr/local/share/ca-certificates/ca.crt`, its `/etc/ssl/certs/ca.pem` link, and the
  authority added to `/etc/ssl/certs/ca-certificates.crt`. These are written so they survive a reboot. On the Paper
  Pro family, where `/` is read-only and `/etc` is an overlay, they are written into the root partition from a
  private mount namespace, without unmounting `/etc` (xovi's mounts stay) and without making `/` writable for
  anything else.
- The interface restarts only when the hosts block or the trusted authorities changed (a first install). Then every
  document is first marked as not synced, as the original does, so the change of clouds deletes nothing.

## The proxy's log

`journalctl -u rmfakecloud-proxy` shows lines such as `127.0.0.1:41234: TLS: received fatal alert: BadCertificate`.
They are ordinary background: some program on the tablet checks certificates with a trust store of its own and
refuses the proxy's (the Go proxy logged the same errors). They are logged at debug priority, so
`journalctl -u rmfakecloud-proxy -p info` leaves them out. Other TLS errors keep the normal priority.

## After an OS update

An OS update installs a new root partition, which has none of the system files above: no hosts block, no authority
in the trust store, no service. Until they are back the proxy does not run and the tablet's software tries
reMarkable's own cloud with the tokens your server gave it, so syncing stops; nothing tells you on the tablet. Run
`status` after every update: it says `repair=needed`, and `repair` writes the files again from what `/home` still
holds. A tool that manages the tablet (for example rmfakecloud-rs's tablet link) can run `status` and say so.

## Going back to the original

The original's proxy reads the same `-c proxy.yml` file, so putting its binary back at
`/home/root/rmfakecloud/rmfakecloud-proxy` and restarting `rmfakecloud-proxy` is enough. Do not use `uninstall` for
that: it removes the whole setup and deletes `/home/root/rmfakecloud`.

## Security

**What it does.** It runs as root, writes the system files listed above, and adds a certificate authority of its own
to the tablet's trust store so the tablet accepts the proxy for reMarkable's cloud names. The proxy listens on the
tablet's loopback address only and passes everything on to the one server you named.

**What it does not.** After a reMarkable OS update the system files are gone until `repair` writes them again, and
until then the tablet does not reach your server.

**What you do.** Check each download against `SHA256SUMS`, and run `status` after every OS update.

A way to make it write outside the files it names, or read or change what it passes on, is a security bug: please
report it privately, as [SECURITY.md](SECURITY.md) describes, not in a public issue.

## Credits

The behaviour follows [ddvk/rmfakecloud-proxy](https://github.com/ddvk/rmfakecloud-proxy) (MIT): the host names, the
certificate's names and the installer's paths are kept so the two tools can replace each other. The code here is
written anew in Rust.

## Licence

[AGPL-3.0](LICENSE).
