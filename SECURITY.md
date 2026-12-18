# Security

rmfakecloud-proxy-rs runs as root on a reMarkable tablet and changes system files. A way to make it write outside
the files it names, to run something an attacker chose, or (for the proxy) to read or change traffic it passes on,
is a security bug.

Please report one privately with GitHub's **Report a vulnerability** button (Security tab > Advisories), not in a
public issue. Include the version, the tablet model and OS version, and the steps that trigger it. Leave out your own
host names, addresses, device ids and tokens.

Fixes go into `main` and the next release; only the newest release is supported. Releases are published on this
repository's Releases page with a `SHA256SUMS` file and build provenance; check a download with
`gh attestation verify <file> -R MaymiPR/rmfakecloud-proxy-rs`. No other download location is the project's.
