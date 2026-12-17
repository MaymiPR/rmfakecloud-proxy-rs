//! Installing, changing, repairing and removing the proxy on the tablet.

use crate::config::Config;
use crate::persist::Op;
use crate::system::*;

/// The settings an install writes: listen on the tablet's own address, the certificates in the home partition.
pub fn install_config(upstream: &str, client_cert: &str, client_key: &str) -> Config {
    Config {
        addr: "127.0.0.1:443".into(),
        cert: BUNDLE.into(),
        key: KEY.into(),
        upstream: upstream.into(),
        client_cert: client_cert.into(),
        client_key: client_key.into(),
    }
}

/// A client certificate or key named as the original names them: a bare name is a file in the proxy's directory.
pub fn in_dir(name: &str) -> String {
    if name.is_empty() || name.starts_with('/') {
        name.to_string()
    } else {
        format!("{DIR}/{name}")
    }
}

/// The system files of an install, for the authority `ca` (PEM); `old_ca` is the authority installed before, which
/// leaves the trust bundle.
pub fn system_ops<'a>(ca: &'a str, old_ca: Option<&'a str>) -> Vec<Op<'a>> {
    vec![
        Op::Put { path: UNIT, data: UNIT_TEXT.as_bytes().to_vec(), mode: 0o644 },
        Op::Link { path: WANTS, target: UNIT },
        Op::Edit { path: HOSTS_FILE, edit: Box::new(|h: &str| with_hosts_block(h)) },
        Op::Put { path: LOCAL_CA, data: ca.as_bytes().to_vec(), mode: 0o644 },
        Op::Link { path: LOCAL_CA_LINK, target: LOCAL_CA_LINK_TARGET },
        Op::Edit {
            path: TRUST_BUNDLE,
            edit: Box::new(move |b: &str| {
                let b = match old_ca {
                    Some(old) if pem_bodies(old) != pem_bodies(ca) => without_ca(b, old),
                    _ => b.to_string(),
                };
                with_ca(&b, ca)
            }),
        },
    ]
}

/// The system files of an install gone again; `ca` is the authority to take out of the trust bundle.
pub fn removal_ops(ca: Option<&str>) -> Vec<Op<'_>> {
    let mut ops = vec![
        Op::Remove { path: WANTS },
        Op::Remove { path: UNIT },
        Op::Edit { path: HOSTS_FILE, edit: Box::new(|h: &str| without_hosts_block(h)) },
        Op::Remove { path: LOCAL_CA_LINK },
        Op::Remove { path: LOCAL_CA },
    ];
    if let Some(ca) = ca {
        ops.push(Op::Edit { path: TRUST_BUNDLE, edit: Box::new(move |b: &str| without_ca(b, ca)) });
    }
    ops
}

/// Whether the interface must restart to see a change: the names it resolves or the authorities it trusts changed in
/// the running system.
pub fn interface_must_restart(running: &[String]) -> bool {
    running.iter().any(|p| p == HOSTS_FILE || p == TRUST_BUNDLE)
}

/// A document's metadata with its synced flag cleared, so a change of clouds deletes nothing: the next sync uploads
/// it instead of taking the new cloud's missing copy as a deletion.
pub fn unsynced(metadata: &str) -> String {
    metadata.replace("\"synced\": true", "\"synced\": false").replace("\"synced\":true", "\"synced\":false")
}

/// The status line from what was found.
pub fn status_line(installed: bool, upstream: bool, lasting: bool, running: bool, active: bool) -> String {
    let yn = |b: bool| if b { "yes" } else { "no" };
    let system = match (lasting, running) {
        (true, true) => "yes",
        (false, true) => "until-restart",
        (true, false) => "after-restart",
        (false, false) => "no",
    };
    let repair = installed && upstream && !(lasting && running);
    format!(
        "rmfakecloud-proxy-rs version={} installed={} config={} system={system} active={} repair={}",
        env!("CARGO_PKG_VERSION"),
        yn(installed),
        yn(upstream),
        yn(active),
        if repair { "needed" } else { "no" }
    )
}

/// What a command asks for.
#[derive(Debug, Default, PartialEq)]
pub struct Options {
    pub dry: bool,
    pub no_restart: bool,
}

#[cfg(target_os = "linux")]
pub use linux::{fixsync, gencert, install, repair, setcloud, status, uninstall};

#[cfg(not(target_os = "linux"))]
mod elsewhere {
    use super::Options;
    fn tablet_only() -> Result<(), String> {
        Err("this command runs on the tablet (Linux) only".into())
    }
    pub fn install(_: &str, _: &str, _: &str, _: &Options) -> Result<(), String> {
        tablet_only()
    }
    pub fn setcloud(_: &str, _: &str, _: &str, _: &Options) -> Result<(), String> {
        tablet_only()
    }
    pub fn repair(_: &Options) -> Result<(), String> {
        tablet_only()
    }
    pub fn uninstall(_: &Options) -> Result<(), String> {
        tablet_only()
    }
    pub fn status() -> Result<(), String> {
        tablet_only()
    }
    pub fn fixsync() -> Result<(), String> {
        tablet_only()
    }
    pub fn gencert(_: &Options) -> Result<(), String> {
        tablet_only()
    }
}
#[cfg(not(target_os = "linux"))]
pub use elsewhere::{fixsync, gencert, install, repair, setcloud, status, uninstall};

#[cfg(target_os = "linux")]
mod linux {
    use super::*;
    use crate::certs;
    use crate::config::{self, parse_upstream};
    use crate::persist;
    use std::fs;
    use std::path::Path;
    use std::process::Command;

    const XOVI_START: &str = "/home/root/xovi/start";
    const DOCUMENTS: &str = "/home/root/.local/share/remarkable/xochitl";

    fn systemctl(args: &[&str]) -> Result<(), String> {
        let st = Command::new("systemctl").args(args).status().map_err(|e| format!("systemctl: {e}"))?;
        if st.success() {
            Ok(())
        } else {
            Err(format!("systemctl {} failed ({st})", args.join(" ")))
        }
    }

    fn quiet(args: &[&str]) -> bool {
        Command::new("systemctl").args(args).output().map(|o| o.status.success()).unwrap_or(false)
    }

    fn write_home(path: &str, data: &[u8], mode: u32, o: &Options) -> Result<(), String> {
        let op = [persist::Op::Put { path, data: data.to_vec(), mode }];
        let changed = persist::apply(Path::new("/"), &op, !o.dry).map_err(|e| format!("{path}: {e}"))?;
        if !changed.is_empty() {
            println!("{}: {path}", if o.dry { "would write" } else { "wrote" });
        }
        Ok(())
    }

    fn report(o: &Options, out: &persist::Outcome) {
        let verb = if o.dry { "would change" } else { "changed" };
        for p in &out.lasting {
            println!("{verb} {p} (lasting)");
        }
        for p in out.running.iter().filter(|p| !out.lasting.contains(p)) {
            println!("{verb} {p} (until the next restart)");
        }
        if !out.changed() {
            println!("the system files are already in place");
        }
    }

    /// The certificates in the home partition: kept when they are there, else made.
    fn ensure_certs(o: &Options) -> Result<String, String> {
        if Path::new(CA_CERT).exists() && Path::new(KEY).exists() && Path::new(BUNDLE).exists() {
            return fs::read_to_string(CA_CERT).map_err(|e| format!("{CA_CERT}: {e}"));
        }
        let m = certs::generate(time::OffsetDateTime::now_utc())?;
        write_home(CA_KEY, m.ca_key.as_bytes(), 0o600, o)?;
        write_home(CA_CERT, m.ca_cert.as_bytes(), 0o644, o)?;
        write_home(KEY, m.key.as_bytes(), 0o600, o)?;
        write_home(CERT, m.cert.as_bytes(), 0o644, o)?;
        write_home(BUNDLE, m.bundle().as_bytes(), 0o644, o)?;
        Ok(m.ca_cert)
    }

    /// Stops the interface, clears the synced flags when asked, and starts it again with the mods when xovi is there.
    fn restart_interface(clear_synced: bool) -> Result<(), String> {
        println!("restarting the interface");
        let _ = Command::new("systemctl").args(["stop", "xochitl.service"]).status();
        if clear_synced {
            fixsync()?;
        }
        let _ = Command::new("systemctl").args(["reset-failed", "xochitl.service"]).status();
        if Path::new(XOVI_START).exists() {
            let st = Command::new(XOVI_START).status().map_err(|e| format!("{XOVI_START}: {e}"))?;
            if !st.success() {
                return Err(format!("{XOVI_START} failed ({st})"));
            }
            Ok(())
        } else {
            systemctl(&["start", "xochitl.service"])
        }
    }

    /// The system files for `ca`, then the proxy restarted and the interface as needed.
    fn apply_system(ca: &str, o: &Options, what: &str) -> Result<(), String> {
        let old = fs::read_to_string(LOCAL_CA).ok();
        let ops = system_ops(ca, old.as_deref());
        let out = persist::change(&ops, !o.dry).map_err(|e| format!("the system files: {e}"))?;
        report(o, &out);
        let restart = interface_must_restart(&out.running);
        let clear = out.running.iter().any(|p| p == HOSTS_FILE);
        if o.dry {
            println!("would run: systemctl daemon-reload; systemctl restart {UNIT_NAME}");
            println!("{what}: dry run, restart={}", if restart { "needed" } else { "no" });
            return Ok(());
        }
        systemctl(&["daemon-reload"])?;
        systemctl(&["restart", UNIT_NAME])?;
        let result = if !restart {
            "no"
        } else if o.no_restart {
            if clear {
                println!("with the interface stopped, run: {BIN} fixsync");
            }
            "needed"
        } else {
            restart_interface(clear)?;
            "done"
        };
        println!("rmfakecloud-proxy {what} restart={result}");
        Ok(())
    }

    fn copy_self(o: &Options) -> Result<(), String> {
        let me = std::env::current_exe().map_err(|e| format!("this binary: {e}"))?;
        if fs::canonicalize(&me).ok() == fs::canonicalize(BIN).ok() {
            return Ok(());
        }
        let data = fs::read(&me).map_err(|e| format!("{}: {e}", me.display()))?;
        write_home(BIN, &data, 0o755, o)
    }

    pub fn install(url: &str, client_cert: &str, client_key: &str, o: &Options) -> Result<(), String> {
        parse_upstream(url)?;
        copy_self(o)?;
        let ca = ensure_certs(o)?;
        let cfg = install_config(url, &in_dir(client_cert), &in_dir(client_key));
        write_home(CONFIG, config::to_yaml(&cfg).as_bytes(), 0o644, o)?;
        write_home(VERSION_FILE, format!("{}\n", env!("CARGO_PKG_VERSION")).as_bytes(), 0o644, o)?;
        apply_system(&ca, o, "installed")
    }

    pub fn setcloud(url: &str, client_cert: &str, client_key: &str, o: &Options) -> Result<(), String> {
        parse_upstream(url)?;
        let cfg = install_config(url, &in_dir(client_cert), &in_dir(client_key));
        write_home(CONFIG, config::to_yaml(&cfg).as_bytes(), 0o644, o)?;
        if o.dry {
            println!("would run: systemctl restart {UNIT_NAME}");
            return Ok(());
        }
        systemctl(&["restart", UNIT_NAME])?;
        println!("rmfakecloud-proxy setcloud restart=no");
        Ok(())
    }

    pub fn repair(o: &Options) -> Result<(), String> {
        if !Path::new(BIN).exists() {
            return Err(format!("{BIN} is not there: install first"));
        }
        if !Path::new(CONFIG).exists() {
            // a tablet the original installer set up: its unit names the address
            let url = fs::read_to_string(UNIT).ok().and_then(|u| upstream_of_unit(&u)).ok_or_else(|| {
                format!("{CONFIG} is not there and no unit names the cloud's address: run install <url> instead")
            })?;
            write_home(CONFIG, config::to_yaml(&install_config(&url, "", "")).as_bytes(), 0o644, o)?;
        }
        let ca = ensure_certs(o)?;
        apply_system(&ca, o, "repaired")
    }

    pub fn uninstall(o: &Options) -> Result<(), String> {
        let ca = fs::read_to_string(LOCAL_CA).ok().or_else(|| fs::read_to_string(CA_CERT).ok());
        if o.dry {
            println!("would run: systemctl stop {UNIT_NAME}");
        } else {
            let _ = Command::new("systemctl").args(["stop", UNIT_NAME]).status();
        }
        let out = persist::change(&removal_ops(ca.as_deref()), !o.dry).map_err(|e| format!("the system files: {e}"))?;
        report(o, &out);
        let restart = interface_must_restart(&out.running);
        if o.dry {
            println!("would run: systemctl daemon-reload");
            if Path::new(DIR).exists() {
                println!("would remove: {DIR}");
            }
            println!("uninstall: dry run, restart={}", if restart { "needed" } else { "no" });
            return Ok(());
        }
        systemctl(&["daemon-reload"])?;
        let result = if !restart {
            "no"
        } else if o.no_restart {
            println!("with the interface stopped, run fixsync from a copy of this binary outside {DIR}");
            "needed"
        } else {
            restart_interface(true)?;
            "done"
        };
        if Path::new(DIR).exists() {
            fs::remove_dir_all(DIR).map_err(|e| format!("{DIR}: {e}"))?;
            println!("removed: {DIR}");
        }
        println!("rmfakecloud-proxy uninstalled restart={result}");
        Ok(())
    }

    pub fn status() -> Result<(), String> {
        let ca = fs::read_to_string(CA_CERT).unwrap_or_default();
        let installed = Path::new(BIN).exists() && !ca.is_empty();
        let out = persist::change(&system_ops(&ca, None), false).map_err(|e| format!("the system files: {e}"))?;
        let active = quiet(&["is-active", "--quiet", UNIT_NAME]);
        println!(
            "{}",
            status_line(installed, Path::new(CONFIG).exists(), out.lasting.is_empty(), out.running.is_empty(), active)
        );
        Ok(())
    }

    pub fn fixsync() -> Result<(), String> {
        let mut n = 0;
        let dir = match fs::read_dir(DOCUMENTS) {
            Ok(d) => d,
            Err(_) => return Ok(()),
        };
        for e in dir.flatten() {
            let p = e.path();
            if p.extension().and_then(|x| x.to_str()) != Some("metadata") {
                continue;
            }
            let Ok(text) = fs::read_to_string(&p) else { continue };
            let new = unsynced(&text);
            if new != text {
                fs::write(&p, new).map_err(|e| format!("{}: {e}", p.display()))?;
                n += 1;
            }
        }
        println!("marked {n} documents as not synced, so the change of clouds deletes none");
        Ok(())
    }

    pub fn gencert(o: &Options) -> Result<(), String> {
        ensure_certs(o).map(|_| ())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(unix)]
    use crate::persist::apply;
    #[cfg(unix)]
    use std::fs;

    #[cfg(unix)]
    const CA: &str = "-----BEGIN CERTIFICATE-----\nQ0FDQQ==\n-----END CERTIFICATE-----\n";
    #[cfg(unix)]
    const OLD: &str = "-----BEGIN CERTIFICATE-----\nT0xET0xE\n-----END CERTIFICATE-----\n";

    #[cfg(unix)]
    fn tree() -> std::path::PathBuf {
        let n = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let dir = std::env::temp_dir().join(format!("setup-test-{}-{n}", std::process::id()));
        fs::create_dir_all(dir.join("etc/ssl/certs")).unwrap();
        fs::write(dir.join("etc/hosts"), "127.0.0.1 localhost\n").unwrap();
        fs::write(dir.join("etc/ssl/certs/ca-certificates.crt"), OLD).unwrap();
        dir
    }

    #[cfg(unix)]
    #[test]
    fn an_install_writes_every_system_file_once_and_a_removal_takes_them_away() {
        let root = tree();
        let ops = system_ops(CA, Some(OLD));
        let changed = apply(&root, &ops, true).unwrap();
        assert_eq!(changed, [UNIT, WANTS, HOSTS_FILE, LOCAL_CA, LOCAL_CA_LINK, TRUST_BUNDLE]);
        assert!(interface_must_restart(&changed));
        let bundle = fs::read_to_string(root.join("etc/ssl/certs/ca-certificates.crt")).unwrap();
        assert_eq!(pem_bodies(&bundle), ["Q0FDQQ=="], "the old authority leaves, the new one comes");
        assert!(has_hosts_block(&fs::read_to_string(root.join("etc/hosts")).unwrap()));
        // again: nothing changes, so the interface is not restarted
        let again = apply(&root, &system_ops(CA, Some(CA)), true).unwrap();
        assert!(again.is_empty() && !interface_must_restart(&again));
        let removed = apply(&root, &removal_ops(Some(CA)), true).unwrap();
        assert_eq!(removed, [WANTS, UNIT, HOSTS_FILE, LOCAL_CA_LINK, LOCAL_CA, TRUST_BUNDLE]);
        assert_eq!(fs::read_to_string(root.join("etc/hosts")).unwrap(), "127.0.0.1 localhost\n");
        assert_eq!(fs::read_to_string(root.join("etc/ssl/certs/ca-certificates.crt")).unwrap(), "");
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn a_new_unit_or_address_alone_does_not_restart_the_interface() {
        assert!(!interface_must_restart(&[UNIT.to_string(), WANTS.to_string(), LOCAL_CA.to_string()]));
        assert!(interface_must_restart(&[HOSTS_FILE.to_string()]));
    }

    #[test]
    fn the_install_config_and_names_in_the_directory() {
        let c = install_config("https://cloud.example.com", "", "");
        assert_eq!((c.addr.as_str(), c.cert.as_str(), c.key.as_str()), ("127.0.0.1:443", BUNDLE, KEY));
        assert_eq!(in_dir("client.crt"), "/home/root/rmfakecloud/client.crt");
        assert_eq!(in_dir("/x/client.crt"), "/x/client.crt");
        assert_eq!(in_dir(""), "");
    }

    #[test]
    fn clearing_the_synced_flag() {
        assert_eq!(unsynced("{\n    \"synced\": true,\n    \"x\": 1\n}"), "{\n    \"synced\": false,\n    \"x\": 1\n}");
        assert_eq!(unsynced("{\"synced\":true}"), "{\"synced\":false}");
        assert_eq!(unsynced("{\"synced\": false}"), "{\"synced\": false}");
    }

    #[test]
    fn the_status_line_says_when_a_repair_is_needed() {
        assert!(status_line(true, true, true, true, true).ends_with("system=yes active=yes repair=no"));
        let after_update = status_line(true, true, false, false, false);
        assert!(after_update.contains("system=no") && after_update.ends_with("repair=needed"));
        assert!(status_line(false, false, false, false, false).ends_with("repair=no"));
    }
}
