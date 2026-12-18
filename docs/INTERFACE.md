# The stable interface

From version 1.0.0 on, what scripts may rely on: the commands and flags, the last line of each command that changes
the tablet, the status line and the exit codes. A change to any of them is a new major version; a new field is not.

## Commands and flags

```text
rmfakecloud-proxy install <url> [client-cert client-key] [--dry-run] [--no-restart] [--allow-http]
rmfakecloud-proxy setcloud <url> [client-cert client-key] [--dry-run] [--allow-http]
rmfakecloud-proxy repair [--dry-run] [--no-restart] [--allow-http]
rmfakecloud-proxy uninstall [--dry-run] [--no-restart]
rmfakecloud-proxy status | fixsync | gencert | version | help
rmfakecloud-proxy -c proxy.yml | [-addr host:port] -cert file -key file [-client-cert f -client-key f] [-allow-http] <url>
```

`-n` is the same as `--dry-run`. The last form runs the proxy (what the service does); `-version` prints the version.

## Lines for scripts

Each is one line on standard output: the tool's name, one word, then `key=value` fields separated by single spaces.
Values hold no spaces. A later version may add fields at the end: read the keys you know and ignore the others.

The last line of `install`, `repair`, `setcloud` and `uninstall`:

```text
rmfakecloud-proxy <installed|repaired|cloud-changed|uninstalled> restart=<no|needed|done> [dry-run=yes]
```

| Field | Values |
|---|---|
| `restart` | `no`: the interface did not need a restart. `needed`: it does, and `--no-restart` left it to you (stop the interface, run `fixsync` if the command printed it, start the interface). `done`: the command restarted it. A dry run says `no` or `needed`. `cloud-changed` is always `no`. |
| `dry-run` | `yes` when `--dry-run` was given and nothing was changed; absent otherwise. |

The line of `status`:

```text
rmfakecloud-proxy status version=<v> installed=<yes|no> config=<yes|no> system=<yes|no|until-restart|after-restart> certs=<ok|renew|missing> active=<yes|no> repair=<needed|no>
```

| Field | Values |
|---|---|
| `version` | This binary's version, without a `v`. |
| `installed` | `yes` when the binary and the certificate authority are in `/home/root/rmfakecloud`. |
| `config` | `yes` when `proxy.yml` is there. |
| `system` | The system files: `yes` in place, `no` missing, `until-restart` only in the running system, `after-restart` only in the lasting copy. |
| `certs` | `ok`, `renew` (to be made anew: ending within 60 days, without the name limits, or the key not matching), `missing`. |
| `active` | `yes` when the proxy's service runs. |
| `repair` | `needed` when it is installed and configured but the system files or the certificates are not right; `repair` fixes it. |

## Exit codes

| Code | Means |
|---|---|
| 0 | Done (for `status`: no repair needed). |
| 1 | Failed; the reason is on standard error. The last line above is then not printed. |
| 2 | The command line was not understood; the usage is on standard error. |
| 3 | `status` only: `repair=needed`. |
