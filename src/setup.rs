//! Installing, changing, repairing and removing the proxy on the tablet.

use crate::config::Config;
use crate::persist::Op;
use crate::system::*;

/// The settings an install writes: listen on the tablet's own address, the certificates in the home partition;
/// `allow_http` is kept only for an `http://` upstream.
pub fn install_config(
    upstream: &str,
    client_cert: &str,
    client_key: &str,
    allow_http: bool,
) -> Config {
    Config {
        allow_http: allow_http && upstream.starts_with("http://"),
        addr: "127.0.0.1:443".into(),
        cert: BUNDLE.into(),
        key: KEY.into(),
        upstream: upstream.into(),
        client_cert: client_cert.into(),
        client_key: client_key.into(),
    }
}

/// `repair` keeps an `http://` address only when it was allowed, in the config or with `--allow-http` now; else it
/// says what to run.
pub fn repair_refuses_http(cfg: &Config, from: &str) -> Result<(), String> {
    if cfg.upstream.starts_with("http://") && !cfg.allow_http {
        return Err(format!(
            "{from} names {}: {}; refused. Run `rmfakecloud-proxy repair --allow-http` to keep it, or \
             `rmfakecloud-proxy install https://<your server>`",
            cfg.upstream,
            crate::config::PLAIN_HTTP
        ));
    }
    Ok(())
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
        Op::Put {
            path: UNIT,
            data: UNIT_TEXT.as_bytes().to_vec(),
            mode: 0o644,
        },
        Op::Link {
            path: WANTS,
            target: UNIT,
        },
        Op::Edit {
            path: HOSTS_FILE,
            edit: Box::new(|h: &str| with_hosts_block(h)),
        },
        Op::Put {
            path: LOCAL_CA,
            data: ca.as_bytes().to_vec(),
            mode: 0o644,
        },
        Op::Link {
            path: LOCAL_CA_LINK,
            target: LOCAL_CA_LINK_TARGET,
        },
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
        Op::Edit {
            path: HOSTS_FILE,
            edit: Box::new(|h: &str| without_hosts_block(h)),
        },
        Op::Remove {
            path: LOCAL_CA_LINK,
        },
        Op::Remove { path: LOCAL_CA },
    ];
    if let Some(ca) = ca {
        ops.push(Op::Edit {
            path: TRUST_BUNDLE,
            edit: Box::new(move |b: &str| without_ca(b, ca)),
        });
    }
    ops
}

/// Whether the interface must restart to see a change: the names it resolves or the authorities it trusts changed,
/// lastingly or in the running system (on a first install the overlay may show the lasting change at once).
pub fn interface_must_restart(out: &crate::persist::Outcome) -> bool {
    out.lasting
        .iter()
        .chain(&out.running)
        .any(|p| p == HOSTS_FILE || p == TRUST_BUNDLE)
}

/// Whether the documents must be marked unsynced first: the names the interface resolves changed, so it is about to
/// meet another cloud.
pub fn must_clear_synced(out: &crate::persist::Outcome) -> bool {
    out.lasting
        .iter()
        .chain(&out.running)
        .any(|p| p == HOSTS_FILE)
}

/// A document's metadata with its synced flag cleared, so a change of clouds deletes nothing: the next sync uploads
/// it instead of taking the new cloud's missing copy as a deletion.
pub fn unsynced(metadata: &str) -> String {
    metadata
        .replace("\"synced\": true", "\"synced\": false")
        .replace("\"synced\":true", "\"synced\":false")
}

/// Marks every `*.metadata` in `dir` unsynced, each through a temporary file and a rename. A file that cannot be
/// read or written is skipped and named; the others are done. Returns how many changed, and the failures.
pub fn unsync_dir(dir: &std::path::Path) -> (usize, Vec<String>) {
    let mut changed = 0;
    let mut failed = Vec::new();
    let Ok(entries) = std::fs::read_dir(dir) else {
        return (0, failed);
    };
    for e in entries.flatten() {
        let p = e.path();
        if p.extension().and_then(|x| x.to_str()) != Some("metadata") {
            continue;
        }
        let text = match std::fs::read_to_string(&p) {
            Ok(t) => t,
            Err(err) => {
                failed.push(format!("{}: {err}", p.display()));
                continue;
            }
        };
        let new = unsynced(&text);
        if new == text {
            continue;
        }
        let tmp = p.with_extension("metadata.unsync");
        let done = std::fs::write(&tmp, &new).and_then(|_| std::fs::rename(&tmp, &p));
        match done {
            Ok(()) => changed += 1,
            Err(err) => {
                let _ = std::fs::remove_file(&tmp);
                failed.push(format!("{}: {err}", p.display()));
            }
        }
    }
    (changed, failed)
}

/// The steps of an interface restart, apart so that a test can make each fail.
pub trait Interface {
    fn stop(&mut self);
    fn clear_synced(&mut self) -> Result<(), String>;
    fn reset_failed(&mut self);
    /// Starts it with the mods (xovi's start), when they are installed; `None` when they are not.
    fn start_with_mods(&mut self) -> Option<Result<(), String>>;
    fn start_plain(&mut self) -> Result<(), String>;
}

/// Stops the interface, clears the synced flags when `clear`, and starts it again: with the mods when they are there,
/// and plainly when that fails or they are not. It is started whatever failed before; the first error is returned
/// after that.
pub fn restart_interface_with(i: &mut dyn Interface, clear: bool) -> Result<(), String> {
    i.stop();
    let mut first = None;
    if clear {
        if let Err(e) = i.clear_synced() {
            first = Some(format!("marking the documents unsynced: {e}"));
        }
    }
    i.reset_failed();
    let started = match i.start_with_mods() {
        Some(Ok(())) => Ok(()),
        Some(Err(e)) => {
            first.get_or_insert(e);
            i.reset_failed();
            i.start_plain()
        }
        None => i.start_plain(),
    };
    match (started, first) {
        (Err(e), _) => Err(format!("the interface did not start: {e}")),
        (Ok(()), Some(e)) => Err(format!("{e} (the interface runs)")),
        (Ok(()), None) => Ok(()),
    }
}

/// The certificates in the home partition, as `status` reports them.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub enum Certs {
    /// There, with the name limits, not ending within 60 days, the key matching the bundle.
    Ok,
    /// There, but to be made anew (`repair` or `gencert` does).
    Renew,
    /// The authority, the bundle or the key is not there.
    #[default]
    Missing,
}

impl Certs {
    pub fn word(self) -> &'static str {
        match self {
            Certs::Ok => "ok",
            Certs::Renew => "renew",
            Certs::Missing => "missing",
        }
    }
}

/// The name every line for scripts starts with: the binary's.
pub const TOOL: &str = "rmfakecloud-proxy";

/// The last line of `install`, `repair`, `setcloud` and `uninstall`, for scripts: the tool, what it did (past tense),
/// then `key=value` fields; a later version may add fields, so a reader ignores keys it does not know.
pub fn result_line(verb: &str, restart: &str, dry: bool) -> String {
    format!(
        "{TOOL} {verb} restart={restart}{}",
        if dry { " dry-run=yes" } else { "" }
    )
}

/// Whether `status` asks for a repair (and exits 3).
pub fn repair_needed(f: &Found) -> bool {
    f.installed && f.config && !(f.lasting && f.running && f.certs == Certs::Ok)
}

/// What `status` found.
#[derive(Debug, Default, Clone, Copy)]
pub struct Found {
    /// The binary and the authority are in the home partition.
    pub installed: bool,
    /// `proxy.yml` names the upstream.
    pub config: bool,
    /// The system files hold, lastingly and in the running system.
    pub lasting: bool,
    pub running: bool,
    /// Whether the certificates are there and can stay (name limits, not ending soon, the key matching).
    pub certs: Certs,
    pub active: bool,
}

/// The status line from what was found.
pub fn status_line(f: Found) -> String {
    let yn = |b: bool| if b { "yes" } else { "no" };
    let system = match (f.lasting, f.running) {
        (true, true) => "yes",
        (false, true) => "until-restart",
        (true, false) => "after-restart",
        (false, false) => "no",
    };
    let repair = repair_needed(&f);
    format!(
        "{TOOL} status version={} installed={} config={} system={system} certs={} active={} repair={}",
        env!("CARGO_PKG_VERSION"),
        yn(f.installed),
        yn(f.config),
        f.certs.word(),
        yn(f.active),
        if repair { "needed" } else { "no" }
    )
}

/// What a command asks for.
#[derive(Debug, Default, PartialEq)]
pub struct Options {
    pub dry: bool,
    pub no_restart: bool,
    /// An `http://` address is taken (and warned about) instead of refused.
    pub allow_http: bool,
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
    pub fn status() -> Result<bool, String> {
        Err("this command runs on the tablet (Linux) only".into())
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
    use crate::config::{self, parse_upstream, PLAIN_HTTP};
    use crate::persist;
    use std::fs;
    use std::path::Path;
    use std::process::Command;

    const XOVI_START: &str = "/home/root/xovi/start";
    const DOCUMENTS: &str = "/home/root/.local/share/remarkable/xochitl";

    fn systemctl(args: &[&str]) -> Result<(), String> {
        let st = Command::new("systemctl")
            .args(args)
            .status()
            .map_err(|e| format!("systemctl: {e}"))?;
        if st.success() {
            Ok(())
        } else {
            Err(format!("systemctl {} failed ({st})", args.join(" ")))
        }
    }

    fn quiet(args: &[&str]) -> bool {
        Command::new("systemctl")
            .args(args)
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false)
    }

    fn write_home(path: &str, data: &[u8], mode: u32, o: &Options) -> Result<(), String> {
        let op = [persist::Op::Put {
            path,
            data: data.to_vec(),
            mode,
        }];
        let changed =
            persist::apply(Path::new("/"), &op, !o.dry).map_err(|e| format!("{path}: {e}"))?;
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

    /// Whether the kept certificates can stay: good by [`certs::still_good`], and the key belongs to the bundle.
    fn certs_state() -> Certs {
        if !(Path::new(CA_CERT).exists() && Path::new(BUNDLE).exists() && Path::new(KEY).exists()) {
            Certs::Missing
        } else if kept_certs_good() {
            Certs::Ok
        } else {
            Certs::Renew
        }
    }

    fn kept_certs_good() -> bool {
        let (Ok(ca), Ok(bundle)) = (fs::read_to_string(CA_CERT), fs::read_to_string(BUNDLE)) else {
            return false;
        };
        certs::still_good(&ca, &bundle, time::OffsetDateTime::now_utc())
            && crate::serve::key_matches(BUNDLE, KEY)
    }

    /// The certificates in the home partition: kept when they are good, else made anew. The authority's key is
    /// never written, and one an earlier install left is removed.
    fn ensure_certs(o: &Options) -> Result<String, String> {
        if Path::new(CA_KEY).exists() {
            if o.dry {
                println!("would remove: {CA_KEY}");
            } else {
                fs::remove_file(CA_KEY).map_err(|e| format!("{CA_KEY}: {e}"))?;
                println!("removed: {CA_KEY}");
            }
        }
        if kept_certs_good() {
            return fs::read_to_string(CA_CERT).map_err(|e| format!("{CA_CERT}: {e}"));
        }
        if Path::new(CA_CERT).exists() {
            println!(
                "the certificates are made anew: the kept ones lack the name limits or end soon"
            );
        }
        let m = certs::generate(time::OffsetDateTime::now_utc())?;
        // the key last: until it is written, the bundle and key on disk do not match, and a run again redoes them
        write_home(CA_CERT, m.ca_cert.as_bytes(), 0o644, o)?;
        write_home(CERT, m.cert.as_bytes(), 0o644, o)?;
        write_home(BUNDLE, m.bundle().as_bytes(), 0o644, o)?;
        write_home(KEY, m.key.as_bytes(), 0o600, o)?;
        Ok(m.ca_cert)
    }

    /// The tablet's interface, for [`restart_interface_with`].
    struct Xochitl;

    impl Interface for Xochitl {
        fn stop(&mut self) {
            let _ = Command::new("systemctl")
                .args(["stop", "xochitl.service"])
                .status();
        }
        fn clear_synced(&mut self) -> Result<(), String> {
            fixsync()
        }
        fn reset_failed(&mut self) {
            let _ = Command::new("systemctl")
                .args(["reset-failed", "xochitl.service"])
                .status();
        }
        fn start_with_mods(&mut self) -> Option<Result<(), String>> {
            if !Path::new(XOVI_START).exists() {
                return None;
            }
            Some(match Command::new(XOVI_START).status() {
                Ok(st) if st.success() => Ok(()),
                Ok(st) => Err(format!("{XOVI_START} failed ({st})")),
                Err(e) => Err(format!("{XOVI_START}: {e}")),
            })
        }
        fn start_plain(&mut self) -> Result<(), String> {
            systemctl(&["start", "xochitl.service"])
        }
    }

    /// Stops the interface, clears the synced flags when asked, and starts it again; it ends running whatever failed.
    fn restart_interface(clear_synced: bool) -> Result<(), String> {
        println!("restarting the interface");
        restart_interface_with(&mut Xochitl, clear_synced)
    }

    /// The system files for `ca`, then the proxy restarted and the interface as needed.
    fn apply_system(ca: &str, o: &Options, what: &str) -> Result<(), String> {
        let old = fs::read_to_string(LOCAL_CA).ok();
        let ops = system_ops(ca, old.as_deref());
        let out = persist::change(&ops, !o.dry).map_err(|e| format!("the system files: {e}"))?;
        report(o, &out);
        let restart = interface_must_restart(&out);
        let clear = must_clear_synced(&out);
        if o.dry {
            println!("would run: systemctl daemon-reload; systemctl restart {UNIT_NAME}");
            println!(
                "{}",
                result_line(what, if restart { "needed" } else { "no" }, true)
            );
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
        println!("{}", result_line(what, result, false));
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

    fn check_upstream(url: &str, o: &Options) -> Result<(), String> {
        if !parse_upstream(url, o.allow_http)?.https {
            eprintln!("warning: {PLAIN_HTTP}");
        }
        Ok(())
    }

    pub fn install(
        url: &str,
        client_cert: &str,
        client_key: &str,
        o: &Options,
    ) -> Result<(), String> {
        check_upstream(url, o)?;
        copy_self(o)?;
        let ca = ensure_certs(o)?;
        let cfg = install_config(url, &in_dir(client_cert), &in_dir(client_key), o.allow_http);
        write_home(CONFIG, config::to_yaml(&cfg).as_bytes(), 0o644, o)?;
        write_home(
            VERSION_FILE,
            format!("{}\n", env!("CARGO_PKG_VERSION")).as_bytes(),
            0o644,
            o,
        )?;
        apply_system(&ca, o, "installed")
    }

    pub fn setcloud(
        url: &str,
        client_cert: &str,
        client_key: &str,
        o: &Options,
    ) -> Result<(), String> {
        check_upstream(url, o)?;
        let cfg = install_config(url, &in_dir(client_cert), &in_dir(client_key), o.allow_http);
        write_home(CONFIG, config::to_yaml(&cfg).as_bytes(), 0o644, o)?;
        if o.dry {
            println!("would run: systemctl restart {UNIT_NAME}");
            println!("{}", result_line("cloud-changed", "no", true));
            return Ok(());
        }
        systemctl(&["restart", UNIT_NAME])?;
        println!("{}", result_line("cloud-changed", "no", false));
        Ok(())
    }

    pub fn repair(o: &Options) -> Result<(), String> {
        if !Path::new(BIN).exists() {
            return Err(format!("{BIN} is not there: install first"));
        }
        match fs::read_to_string(CONFIG) {
            Err(_) => {
                // a tablet the original installer set up: its unit names the address
                let url = fs::read_to_string(UNIT).ok().and_then(|u| upstream_of_unit(&u)).ok_or_else(|| {
                    format!("{CONFIG} is not there and no unit names the cloud's address: run install <url> instead")
                })?;
                let cfg = install_config(&url, "", "", o.allow_http);
                repair_refuses_http(&cfg, "the service's unit")?;
                write_home(CONFIG, config::to_yaml(&cfg).as_bytes(), 0o644, o)?;
            }
            Ok(text) => {
                let mut cfg = Config::default();
                config::apply_yaml(&mut cfg, &text).map_err(|e| format!("{CONFIG}: {e}"))?;
                if o.allow_http && !cfg.allow_http && cfg.upstream.starts_with("http://") {
                    cfg.allow_http = true;
                    write_home(CONFIG, config::to_yaml(&cfg).as_bytes(), 0o644, o)?;
                }
                repair_refuses_http(&cfg, CONFIG)?;
            }
        }
        let ca = ensure_certs(o)?;
        apply_system(&ca, o, "repaired")
    }

    pub fn uninstall(o: &Options) -> Result<(), String> {
        let ca = fs::read_to_string(LOCAL_CA)
            .ok()
            .or_else(|| fs::read_to_string(CA_CERT).ok());
        if o.dry {
            println!("would run: systemctl stop {UNIT_NAME}");
        } else {
            let _ = Command::new("systemctl").args(["stop", UNIT_NAME]).status();
        }
        let out = persist::change(&removal_ops(ca.as_deref()), !o.dry)
            .map_err(|e| format!("the system files: {e}"))?;
        report(o, &out);
        let restart = interface_must_restart(&out);
        if o.dry {
            println!("would run: systemctl daemon-reload");
            if Path::new(DIR).exists() {
                println!("would remove: {DIR}");
            }
            println!(
                "{}",
                result_line("uninstalled", if restart { "needed" } else { "no" }, true)
            );
            return Ok(());
        }
        systemctl(&["daemon-reload"])?;
        let result = if !restart {
            "no"
        } else if o.no_restart {
            println!(
                "with the interface stopped, run fixsync from a copy of this binary outside {DIR}"
            );
            "needed"
        } else {
            restart_interface(true)?;
            "done"
        };
        if Path::new(DIR).exists() {
            fs::remove_dir_all(DIR).map_err(|e| format!("{DIR}: {e}"))?;
            println!("removed: {DIR}");
        }
        println!("{}", result_line("uninstalled", result, false));
        Ok(())
    }

    /// Prints the status line; true when it says `repair=needed`.
    pub fn status() -> Result<bool, String> {
        let ca = fs::read_to_string(CA_CERT).unwrap_or_default();
        let installed = Path::new(BIN).exists() && !ca.is_empty();
        let out = persist::change(&system_ops(&ca, None), false)
            .map_err(|e| format!("the system files: {e}"))?;
        let active = quiet(&["is-active", "--quiet", UNIT_NAME]);
        let found = Found {
            installed,
            config: Path::new(CONFIG).exists(),
            lasting: out.lasting.is_empty(),
            running: out.running.is_empty(),
            certs: certs_state(),
            active,
        };
        println!("{}", status_line(found));
        Ok(repair_needed(&found))
    }

    pub fn fixsync() -> Result<(), String> {
        let (n, failed) = unsync_dir(Path::new(DOCUMENTS));
        println!("marked {n} documents as not synced, so the change of clouds deletes none");
        for f in &failed {
            eprintln!("not marked: {f}");
        }
        if failed.is_empty() {
            Ok(())
        } else {
            Err(format!(
                "{} documents could not be marked unsynced",
                failed.len()
            ))
        }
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
        let n = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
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
        assert_eq!(
            changed,
            [
                UNIT,
                WANTS,
                HOSTS_FILE,
                LOCAL_CA,
                LOCAL_CA_LINK,
                TRUST_BUNDLE
            ]
        );
        let both = |c: &Vec<String>| crate::persist::Outcome {
            lasting: c.clone(),
            running: c.clone(),
        };
        assert!(interface_must_restart(&both(&changed)));
        let bundle = fs::read_to_string(root.join("etc/ssl/certs/ca-certificates.crt")).unwrap();
        assert_eq!(
            pem_bodies(&bundle),
            ["Q0FDQQ=="],
            "the old authority leaves, the new one comes"
        );
        assert!(has_hosts_block(
            &fs::read_to_string(root.join("etc/hosts")).unwrap()
        ));
        // again: nothing changes, so the interface is not restarted
        let again = apply(&root, &system_ops(CA, Some(CA)), true).unwrap();
        assert!(again.is_empty() && !interface_must_restart(&both(&again)));
        let removed = apply(&root, &removal_ops(Some(CA)), true).unwrap();
        assert_eq!(
            removed,
            [
                WANTS,
                UNIT,
                HOSTS_FILE,
                LOCAL_CA_LINK,
                LOCAL_CA,
                TRUST_BUNDLE
            ]
        );
        assert_eq!(
            fs::read_to_string(root.join("etc/hosts")).unwrap(),
            "127.0.0.1 localhost\n"
        );
        assert_eq!(
            fs::read_to_string(root.join("etc/ssl/certs/ca-certificates.crt")).unwrap(),
            ""
        );
        let _ = fs::remove_dir_all(root);
    }

    fn outcome(lasting: &[&str], running: &[&str]) -> crate::persist::Outcome {
        let v = |l: &[&str]| l.iter().map(|p| p.to_string()).collect();
        crate::persist::Outcome {
            lasting: v(lasting),
            running: v(running),
        }
    }

    #[test]
    fn a_new_unit_or_address_alone_does_not_restart_the_interface() {
        let unit_only = outcome(&[UNIT, WANTS, LOCAL_CA], &[UNIT, WANTS]);
        assert!(!interface_must_restart(&unit_only) && !must_clear_synced(&unit_only));
        let hosts = outcome(&[HOSTS_FILE], &[HOSTS_FILE]);
        assert!(interface_must_restart(&hosts) && must_clear_synced(&hosts));
        // a first install where the overlay already shows the lasting hosts file: still a restart, still unsynced
        let first = outcome(&[UNIT, HOSTS_FILE, TRUST_BUNDLE], &[UNIT]);
        assert!(interface_must_restart(&first) && must_clear_synced(&first));
        let bundle = outcome(&[TRUST_BUNDLE], &[TRUST_BUNDLE]);
        assert!(interface_must_restart(&bundle) && !must_clear_synced(&bundle));
    }

    /// An interface whose steps fail as asked, and which records what ran.
    #[derive(Default)]
    struct Fake {
        fail_clear: bool,
        mods: Option<bool>,
        fail_plain: bool,
        ran: Vec<&'static str>,
        running: bool,
    }

    impl Interface for Fake {
        fn stop(&mut self) {
            self.ran.push("stop");
            self.running = false;
        }
        fn clear_synced(&mut self) -> Result<(), String> {
            self.ran.push("clear");
            if self.fail_clear {
                Err("a document could not be written".into())
            } else {
                Ok(())
            }
        }
        fn reset_failed(&mut self) {
            self.ran.push("reset");
        }
        fn start_with_mods(&mut self) -> Option<Result<(), String>> {
            let ok = self.mods?;
            self.ran.push("mods");
            self.running = ok;
            Some(if ok {
                Ok(())
            } else {
                Err("xovi's start failed".into())
            })
        }
        fn start_plain(&mut self) -> Result<(), String> {
            self.ran.push("plain");
            self.running = !self.fail_plain;
            if self.fail_plain {
                Err("systemctl start failed".into())
            } else {
                Ok(())
            }
        }
    }

    #[test]
    fn a_failing_fixsync_still_ends_with_the_interface_running() {
        let mut f = Fake {
            fail_clear: true,
            mods: Some(true),
            ..Default::default()
        };
        let e = restart_interface_with(&mut f, true).unwrap_err();
        assert!(f.running, "{:?}", f.ran);
        assert!(
            e.contains("unsynced") && e.contains("the interface runs"),
            "{e}"
        );
        assert_eq!(f.ran, ["stop", "clear", "reset", "mods"]);
    }

    #[test]
    fn a_failing_mods_start_falls_back_to_a_plain_start() {
        let mut f = Fake {
            mods: Some(false),
            ..Default::default()
        };
        let e = restart_interface_with(&mut f, false).unwrap_err();
        assert!(
            f.running && e.contains("xovi's start failed"),
            "{e} {:?}",
            f.ran
        );
        assert_eq!(f.ran, ["stop", "reset", "mods", "reset", "plain"]);
        let mut ok = Fake {
            mods: None,
            ..Default::default()
        };
        restart_interface_with(&mut ok, true).unwrap();
        assert!(ok.running);
        assert_eq!(ok.ran, ["stop", "clear", "reset", "plain"]);
        let mut dead = Fake {
            mods: Some(false),
            fail_plain: true,
            ..Default::default()
        };
        assert!(restart_interface_with(&mut dead, false)
            .unwrap_err()
            .contains("did not start"));
    }

    #[test]
    fn unsyncing_goes_past_a_file_it_cannot_read_and_leaves_no_temporary_file() {
        let n = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("unsync-test-{}-{n}", std::process::id()));
        std::fs::create_dir_all(dir.join("broken.metadata")).unwrap(); // a directory: reading it fails
        std::fs::write(dir.join("a.metadata"), "{\"synced\": true}").unwrap();
        std::fs::write(dir.join("b.metadata"), "{\"synced\":true}").unwrap();
        std::fs::write(dir.join("c.metadata"), "{\"synced\": false}").unwrap();
        std::fs::write(dir.join("a.content"), "{\"synced\": true}").unwrap();
        let (changed, failed) = unsync_dir(&dir);
        assert_eq!(changed, 2);
        assert_eq!(failed.len(), 1, "{failed:?}");
        assert!(failed[0].contains("broken.metadata"));
        assert_eq!(
            std::fs::read_to_string(dir.join("a.metadata")).unwrap(),
            "{\"synced\": false}"
        );
        assert_eq!(
            std::fs::read_to_string(dir.join("b.metadata")).unwrap(),
            "{\"synced\":false}"
        );
        assert_eq!(
            std::fs::read_to_string(dir.join("a.content")).unwrap(),
            "{\"synced\": true}"
        );
        let names: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .map(|e| e.file_name())
            .collect();
        assert_eq!(names.len(), 5, "{names:?}");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn repair_refuses_an_http_address_it_was_not_allowed() {
        let old = install_config("http://192.0.2.1:3000", "", "", false);
        let e = repair_refuses_http(&old, "the service's unit").unwrap_err();
        assert!(
            e.contains("the service's unit")
                && e.contains("repair --allow-http")
                && e.contains("install https://"),
            "{e}"
        );
        assert!(repair_refuses_http(
            &install_config("http://192.0.2.1:3000", "", "", true),
            CONFIG
        )
        .is_ok());
        assert!(repair_refuses_http(
            &install_config("https://cloud.example.com", "", "", false),
            CONFIG
        )
        .is_ok());
        assert!(
            !install_config("https://cloud.example.com", "", "", true).allow_http,
            "kept only for http://"
        );
    }

    #[test]
    fn the_install_config_and_names_in_the_directory() {
        let c = install_config("https://cloud.example.com", "", "", false);
        assert_eq!(
            (c.addr.as_str(), c.cert.as_str(), c.key.as_str()),
            ("127.0.0.1:443", BUNDLE, KEY)
        );
        assert_eq!(in_dir("client.crt"), "/home/root/rmfakecloud/client.crt");
        assert_eq!(in_dir("/x/client.crt"), "/x/client.crt");
        assert_eq!(in_dir(""), "");
    }

    #[test]
    fn clearing_the_synced_flag() {
        assert_eq!(
            unsynced("{\n    \"synced\": true,\n    \"x\": 1\n}"),
            "{\n    \"synced\": false,\n    \"x\": 1\n}"
        );
        assert_eq!(unsynced("{\"synced\":true}"), "{\"synced\":false}");
        assert_eq!(unsynced("{\"synced\": false}"), "{\"synced\": false}");
    }

    #[test]
    fn the_status_line_says_when_a_repair_is_needed() {
        let all = Found {
            installed: true,
            config: true,
            lasting: true,
            running: true,
            certs: Certs::Ok,
            active: true,
        };
        let line = status_line(all);
        assert!(
            line.starts_with("rmfakecloud-proxy status version="),
            "{line}"
        );
        assert!(line.ends_with("system=yes certs=ok active=yes repair=no") && !repair_needed(&all));
        let after_update = status_line(Found {
            lasting: false,
            running: false,
            active: false,
            ..all
        });
        assert!(after_update.contains("system=no") && after_update.ends_with("repair=needed"));
        let old_certs = status_line(Found {
            certs: Certs::Renew,
            ..all
        });
        assert!(old_certs.contains("certs=renew") && old_certs.ends_with("repair=needed"));
        let gone = Found {
            certs: Certs::Missing,
            ..all
        };
        assert!(status_line(gone).contains("certs=missing") && repair_needed(&gone));
        assert!(status_line(Found::default()).ends_with("certs=missing active=no repair=no"));
    }

    #[test]
    fn every_line_for_scripts_is_the_tool_a_word_and_key_value_fields() {
        assert_eq!(
            result_line("installed", "needed", false),
            "rmfakecloud-proxy installed restart=needed"
        );
        assert_eq!(
            result_line("installed", "no", true),
            "rmfakecloud-proxy installed restart=no dry-run=yes"
        );
        assert_eq!(
            result_line("cloud-changed", "no", false),
            "rmfakecloud-proxy cloud-changed restart=no"
        );
        let all = Found {
            installed: true,
            config: true,
            lasting: true,
            running: true,
            certs: Certs::Ok,
            active: true,
        };
        for line in [result_line("uninstalled", "done", true), status_line(all)] {
            let mut words = line.split(' ');
            assert_eq!(words.next(), Some(TOOL));
            assert!(words.next().is_some_and(|w| !w.contains('=')));
            assert!(
                words.all(|w| w
                    .split_once('=')
                    .is_some_and(|(k, v)| !k.is_empty() && !v.is_empty())),
                "{line}"
            );
        }
    }
}
