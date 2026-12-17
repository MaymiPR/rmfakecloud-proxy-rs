//! What the proxy puts in the tablet's system: the hosts block that sends the reMarkable cloud's names to this proxy,
//! its certificate authority in the trust store, and its service. Paths and markers are the original installer's, so
//! either tool can uninstall what the other installed.

/// The markers around the hosts block.
pub const HOSTS_START: &str = "# rmfake_start";
pub const HOSTS_END: &str = "# rmfake_end";

/// The names the tablet's software uses for the reMarkable cloud, answered by this proxy on 127.0.0.1.
pub const HOSTS: &[&str] = &[
    "hwr-production-dot-remarkable-production.appspot.com",
    "service-manager-production-dot-remarkable-production.appspot.com",
    "local.appspot.com",
    "my.remarkable.com",
    "ping.remarkable.com",
    "internal.cloud.remarkable.com",
    "eu.tectonic.remarkable.com",
    "backtrace-proxy.cloud.remarkable.engineering",
    "dev.ping.remarkable.com",
    "dev.tectonic.remarkable.com",
    "dev.internal.cloud.remarkable.com",
    "eu.internal.tctn.cloud.remarkable.com",
    "webapp-prod.cloud.remarkable.engineering",
];

/// The names the proxy's certificate is valid for: wildcards over every name in [`HOSTS`].
pub const CERT_NAMES: &[&str] = &[
    "*.appspot.com",
    "*.remarkable.com",
    "*.cloud.remarkable.com",
    "*.cloud.remarkable.engineering",
    "*.rmfakecloud.localhost",
    "*.internal.cloud.remarkable.com",
    "*.tectonic.remarkable.com",
    "*.ping.remarkable.com",
    "*.internal.tctn.cloud.remarkable.com",
];

pub const DIR: &str = "/home/root/rmfakecloud";
pub const BIN: &str = "/home/root/rmfakecloud/rmfakecloud-proxy";
pub const CONFIG: &str = "/home/root/rmfakecloud/proxy.yml";
pub const CA_CERT: &str = "/home/root/rmfakecloud/ca.crt";
pub const CA_KEY: &str = "/home/root/rmfakecloud/ca.key";
pub const KEY: &str = "/home/root/rmfakecloud/proxy.key";
pub const CERT: &str = "/home/root/rmfakecloud/proxy.crt";
pub const BUNDLE: &str = "/home/root/rmfakecloud/proxy.bundle.crt";
pub const VERSION_FILE: &str = "/home/root/rmfakecloud/version.txt";

pub const UNIT_NAME: &str = "rmfakecloud-proxy.service";
pub const UNIT: &str = "/etc/systemd/system/rmfakecloud-proxy.service";
pub const WANTS: &str = "/etc/systemd/system/multi-user.target.wants/rmfakecloud-proxy.service";
pub const HOSTS_FILE: &str = "/etc/hosts";
/// Where update-ca-certificates finds local authorities, the link it makes for one, and the bundle it writes.
pub const LOCAL_CA: &str = "/usr/local/share/ca-certificates/ca.crt";
pub const LOCAL_CA_LINK: &str = "/etc/ssl/certs/ca.pem";
pub const LOCAL_CA_LINK_TARGET: &str = "../../../usr/local/share/ca-certificates/ca.crt";
pub const TRUST_BUNDLE: &str = "/etc/ssl/certs/ca-certificates.crt";

/// The service: this binary with its config file. The original proxy reads the same file (`-c`).
pub const UNIT_TEXT: &str = "\
[Unit]
Description=rmfakecloud reverse proxy (rmfakecloud-proxy-rs)
RequiresMountsFor=/home/root
After=network.target

[Service]
Environment=HOME=/home/root
WorkingDirectory=/home/root/rmfakecloud
ExecStart=/home/root/rmfakecloud/rmfakecloud-proxy -c /home/root/rmfakecloud/proxy.yml
Restart=on-failure
RestartSec=5

[Install]
WantedBy=multi-user.target
";

/// The hosts block.
pub fn hosts_block() -> String {
    let mut s = format!("{HOSTS_START}\n");
    for h in HOSTS {
        s.push_str(&format!("127.0.0.1 {h}\n"));
    }
    s.push_str(HOSTS_END);
    s.push('\n');
    s
}

/// `hosts` without the block (and without the line break the block's removal would leave twice).
pub fn without_hosts_block(hosts: &str) -> String {
    let mut out = String::with_capacity(hosts.len());
    let mut inside = false;
    for line in hosts.split_inclusive('\n') {
        let t = line.trim();
        if !inside && t == HOSTS_START {
            inside = true;
            continue;
        }
        if inside {
            if t == HOSTS_END {
                inside = false;
            }
            continue;
        }
        out.push_str(line);
    }
    out
}

/// `hosts` with the block, at its end; a block already there is replaced.
pub fn with_hosts_block(hosts: &str) -> String {
    let mut out = without_hosts_block(hosts);
    if !out.is_empty() && !out.ends_with('\n') {
        out.push('\n');
    }
    out.push_str(&hosts_block());
    out
}

/// Whether `hosts` has the block.
#[cfg(test)]
pub fn has_hosts_block(hosts: &str) -> bool {
    hosts.lines().any(|l| l.trim() == HOSTS_START)
}

/// The base64 body of each certificate in a PEM text, without line breaks: what tells one certificate from another.
pub fn pem_bodies(pem: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut body: Option<String> = None;
    for line in pem.lines() {
        let t = line.trim();
        if t == "-----BEGIN CERTIFICATE-----" {
            body = Some(String::new());
        } else if t == "-----END CERTIFICATE-----" {
            if let Some(b) = body.take() {
                out.push(b);
            }
        } else if let Some(b) = body.as_mut() {
            b.push_str(t);
        }
    }
    out
}

/// `bundle` with the certificate `ca` (PEM, as given) at its end, unless it holds it already.
pub fn with_ca(bundle: &str, ca: &str) -> String {
    let have = pem_bodies(bundle);
    let mut out = bundle.to_string();
    if pem_bodies(ca).iter().all(|b| have.contains(b)) {
        return out;
    }
    if !out.is_empty() && !out.ends_with('\n') {
        out.push('\n');
    }
    out.push_str(ca);
    if !out.ends_with('\n') {
        out.push('\n');
    }
    out
}

/// `bundle` without the certificate `ca` (PEM); everything else stays as it is.
pub fn without_ca(bundle: &str, ca: &str) -> String {
    let drop = pem_bodies(ca);
    let mut out = String::with_capacity(bundle.len());
    let mut block = String::new();
    let mut body = String::new();
    let mut inside = false;
    for line in bundle.split_inclusive('\n') {
        let t = line.trim();
        if !inside && t == "-----BEGIN CERTIFICATE-----" {
            inside = true;
            block.clear();
            body.clear();
        }
        if inside {
            block.push_str(line);
            if t == "-----END CERTIFICATE-----" {
                inside = false;
                if !drop.contains(&body) {
                    out.push_str(&block);
                }
            } else if t != "-----BEGIN CERTIFICATE-----" {
                body.push_str(t);
            }
        } else {
            out.push_str(line);
        }
    }
    if inside {
        out.push_str(&block);
    }
    out
}

/// The upstream address a unit file's `ExecStart` passes to the original proxy (its last argument), when it has one:
/// how a repair finds the address of a tablet the original installer set up.
pub fn upstream_of_unit(unit: &str) -> Option<String> {
    let exec = unit.lines().find_map(|l| l.trim().strip_prefix("ExecStart="))?;
    let last = exec.split_whitespace().last()?;
    (last.starts_with("http://") || last.starts_with("https://")).then(|| last.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_hosts_block_goes_in_once_and_comes_out_whole() {
        let base = "127.0.0.1 localhost\n::1 localhost";
        let with = with_hosts_block(base);
        assert!(with.starts_with("127.0.0.1 localhost\n::1 localhost\n# rmfake_start\n"));
        assert!(with.ends_with("127.0.0.1 webapp-prod.cloud.remarkable.engineering\n# rmfake_end\n"));
        assert_eq!(with_hosts_block(&with), with, "adding it again changes nothing");
        assert!(has_hosts_block(&with) && !has_hosts_block(base));
        assert_eq!(without_hosts_block(&with), "127.0.0.1 localhost\n::1 localhost\n");
        // a block the original installer wrote, in the middle, is replaced by one at the end
        let original = format!("127.0.0.1 localhost\n{}10.0.0.1 nas\n", hosts_block());
        assert_eq!(with_hosts_block(&original), format!("127.0.0.1 localhost\n10.0.0.1 nas\n{}", hosts_block()));
        assert_eq!(hosts_block().lines().count(), HOSTS.len() + 2);
    }

    #[test]
    fn every_host_is_covered_by_a_name_of_the_certificate() {
        let covered = |h: &str| {
            CERT_NAMES.iter().any(|n| {
                let suffix = n.trim_start_matches('*');
                h.ends_with(suffix) && !h[..h.len() - suffix.len()].contains('.')
            })
        };
        for h in HOSTS {
            assert!(covered(h), "{h} is not covered by the certificate");
        }
    }

    const A: &str = "-----BEGIN CERTIFICATE-----\nQUFB\nQUFB\n-----END CERTIFICATE-----\n";
    const B: &str = "-----BEGIN CERTIFICATE-----\nQkJC\n-----END CERTIFICATE-----\n";

    #[test]
    fn the_authority_goes_into_the_trust_bundle_once_and_comes_out() {
        let bundle = format!("{A}{B}");
        let ca = "-----BEGIN CERTIFICATE-----\nQ0ND\nQ0ND\n-----END CERTIFICATE-----\n";
        let with = with_ca(&bundle, ca);
        assert_eq!(with, format!("{bundle}{ca}"));
        assert_eq!(with_ca(&with, ca), with);
        assert_eq!(without_ca(&with, ca), bundle);
        // the same certificate with other line breaks is the same certificate
        assert_eq!(without_ca(&with, "-----BEGIN CERTIFICATE-----\r\nQ0NDQ0ND\r\n-----END CERTIFICATE-----\r\n"), bundle);
        assert_eq!(without_ca(&bundle, ca), bundle);
        assert_eq!(pem_bodies(&with), ["QUFBQUFB", "QkJC", "Q0NDQ0ND"]);
        assert_eq!(with_ca("", B), B);
    }

    #[test]
    fn reads_the_address_from_the_original_unit() {
        let unit = "[Service]\nExecStart=/home/root/rmfakecloud/rmfakecloud-proxy -addr 127.0.0.1:443 -cert a -key b https://cloud.example:3000\n";
        assert_eq!(upstream_of_unit(unit).as_deref(), Some("https://cloud.example:3000"));
        assert_eq!(upstream_of_unit(UNIT_TEXT), None);
        assert!(UNIT_TEXT.contains(&format!("ExecStart={BIN} -c {CONFIG}")));
    }
}
