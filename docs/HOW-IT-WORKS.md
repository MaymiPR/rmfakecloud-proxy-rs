# How rmfakecloud-proxy-rs works

What the tool writes on the tablet, what happens after an OS update, and how to go back to the original Go proxy.
The design and what is proven where are in [CLAUDE.md](../CLAUDE.md).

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
  anything else. Every file is written whole: a temporary file, then a rename.
- The interface restarts only when the hosts block or the trusted authorities changed (a first install). Then every
  document is first marked as not synced, as the original does, so the change of clouds deletes nothing.

The last line of `install`, `repair` and `uninstall` is for scripts, for example `rmfakecloud-proxy installed
restart=needed`; [INTERFACE.md](INTERFACE.md) describes every such line. With `--no-restart`, `restart=needed` means the
caller restarts the interface; when the hosts block changed it also prints the `fixsync` command to run while the
interface is stopped.

## Plain http

The address must be `https://`. `--allow-http` takes `http://`, which sends the device token and every document
across the network unencrypted; `proxy.yml` then records that choice (`allow_http: true`). The proxy refuses to run
with an `http://` address that was not allowed this way, and `repair` refuses to carry one over, each with the
command to run.

## After an OS update

An OS update installs a new root partition, which has none of the system files above: no hosts block, no authority
in the trust store, no service. Until they are back the proxy does not run and the tablet's software tries
reMarkable's own cloud with the tokens your server gave it, so syncing stops; nothing tells you on the tablet. Run
`status` after every update: it says `repair=needed`, and `repair` writes the files again from what `/home` still
holds. A tool that manages the tablet (for example rmfakecloud-rs's tablet link) can run `status` and say so.

## Going back to the original

The original's proxy reads the same `-c proxy.yml` file and serves the certificates this tool made, so putting its
binary back at `/home/root/rmfakecloud/rmfakecloud-proxy` and restarting `rmfakecloud-proxy` is enough. The original
installer keeps certificates it finds and needs no `ca.key`. Do not use `uninstall` for that: it removes the whole
setup and deletes `/home/root/rmfakecloud`.
