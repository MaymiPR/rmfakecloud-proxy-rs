#!/usr/bin/env bash
# Installs an earlier release and then this build over it, on a machine with systemd (CI's runner), as root: an
# upgrade must keep the certificates and the config, write the new version, leave the proxy in place and serving, and
# need no interface restart. The runner's / is writable, as on a reMarkable 1 or 2, so this covers the plain write;
# tests/overlay.sh covers the Paper Pro's overlay. Its output is the README's example of a real install.
#
#   sudo tests/upgrade.sh /path/to/the/earlier/binary /path/to/this/binary
set -euo pipefail
old=${1:?the earlier binary}
new=${2:?this build}
dir=/home/root/rmfakecloud
url=https://cloud.example.com
want=$("$new" version)
fail() { echo "FAIL: $*"; exit 1; }
cleanup() { "$dir/rmfakecloud-proxy" uninstall --no-restart >/dev/null 2>&1 || true; rm -f /tmp/rmfakecloud-proxy; }
trap cleanup EXIT
mkdir -p /home/root

echo "== the earlier release: $("$old" version)"
cp "$old" /tmp/rmfakecloud-proxy
/tmp/rmfakecloud-proxy install "$url" --no-restart
"$dir/rmfakecloud-proxy" status | tee /tmp/status
grep -q "installed=yes config=yes system=yes certs=ok active=yes repair=no" /tmp/status || fail "the earlier release is not in place"
kept=$(cd "$dir" && sha256sum ca.crt proxy.crt proxy.bundle.crt proxy.key proxy.yml)

echo "== this build over it: $want"
cp "$new" /tmp/rmfakecloud-proxy
echo "\$ rmfakecloud-proxy install $url --dry-run --no-restart"
/tmp/rmfakecloud-proxy install "$url" --dry-run --no-restart | tee /tmp/dry
[ "$(tail -n 1 /tmp/dry)" = "rmfakecloud-proxy installed restart=no dry-run=yes" ] || fail "the dry run's last line"
echo "\$ rmfakecloud-proxy install $url --no-restart"
/tmp/rmfakecloud-proxy install "$url" --no-restart | tee /tmp/install
[ "$(tail -n 1 /tmp/install)" = "rmfakecloud-proxy installed restart=no" ] || fail "the upgrade asks for an interface restart"
echo '$ rmfakecloud-proxy status'
"$dir/rmfakecloud-proxy" status | tee /tmp/status   # exits 0: no repair needed (pipefail would stop on 3)
grep -q "^rmfakecloud-proxy status version=$want installed=yes config=yes system=yes certs=ok active=yes repair=no" /tmp/status ||
    fail "the upgrade is not in place"
[ "$(cd "$dir" && sha256sum ca.crt proxy.crt proxy.bundle.crt proxy.key proxy.yml)" = "$kept" ] ||
    fail "the upgrade changed the certificates or the config"
[ "$(cat "$dir/version.txt")" = "$want" ] || fail "version.txt is not $want"
cmp -s "$new" "$dir/rmfakecloud-proxy" || fail "the installed binary is not this build"
[ ! -e "$dir/ca.key" ] || fail "a ca.key was written"

# the proxy serves the kept certificate, which the system's trust store accepts for a cloud name
sleep 1
echo | openssl s_client -connect 127.0.0.1:443 -servername my.remarkable.com -CAfile /etc/ssl/certs/ca-certificates.crt \
    > /tmp/tls 2>/dev/null || true
grep -q "Verify return code: 0 (ok)" /tmp/tls || { cat /tmp/tls; fail "the proxy's certificate is not trusted"; }
journalctl -u rmfakecloud-proxy.service -n 2 --no-pager -o cat

# without the hosts block (as after an OS update) status says repair=needed and exits 3
cp /etc/hosts /tmp/hosts.saved
sed -i '/# rmfake_start/,/# rmfake_end/d' /etc/hosts
rc=0; "$dir/rmfakecloud-proxy" status > /tmp/status || rc=$?
cp /tmp/hosts.saved /etc/hosts
[ "$rc" = 3 ] || fail "status exited $rc with a repair needed, not 3"
grep -q " repair=needed$" /tmp/status || fail "status does not say repair=needed: $(cat /tmp/status)"

echo '$ rmfakecloud-proxy uninstall --dry-run --no-restart'
"$dir/rmfakecloud-proxy" uninstall --dry-run --no-restart
echo "ok   an install of $want over $("$old" version) is an ordinary upgrade"
