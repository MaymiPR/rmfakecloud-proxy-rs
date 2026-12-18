//! rmfakecloud-proxy-rs: points a reMarkable tablet at your own rmfakecloud server. One binary is both the proxy
//! (the original proxy's flags, or `-c proxy.yml`) and its installer (the commands below).
#![cfg_attr(not(target_os = "linux"), allow(dead_code))]

mod certs;
mod config;
mod persist;
mod serve;
mod setup;
mod system;

use std::process::ExitCode;

const USAGE: &str = "\
rmfakecloud-proxy: points a reMarkable tablet at your own rmfakecloud server

Usage:
  rmfakecloud-proxy install <url> [client-cert client-key] [--dry-run] [--no-restart] [--allow-http]
      install the proxy, its certificates and its service, and send the cloud's names to it
  rmfakecloud-proxy setcloud <url> [client-cert client-key] [--dry-run] [--allow-http]
      change the address of your server; restarts the proxy, not the interface
  rmfakecloud-proxy repair [--dry-run] [--no-restart] [--allow-http]
      put the system files back after an OS update, from what /home/root/rmfakecloud holds
  rmfakecloud-proxy uninstall [--dry-run] [--no-restart]
      remove everything and point the tablet back at reMarkable's cloud
  rmfakecloud-proxy status      one line: what is in place, and whether a repair is needed
  rmfakecloud-proxy fixsync     mark every document as not synced (run while the interface is stopped)
  rmfakecloud-proxy gencert     make the certificates in /home/root/rmfakecloud when they are missing
  rmfakecloud-proxy version
  rmfakecloud-proxy -c proxy.yml | [-addr host:port] -cert file -key file [-client-cert f -client-key f] [-allow-http] <url>
      run the proxy (what the service runs)

--dry-run says what would change and changes nothing. The interface restarts only when the names it resolves or
the authorities it trusts change; --no-restart leaves that to the caller and says so (restart=needed).
The address must be https://; --allow-http takes http://, which sends the device token and documents unencrypted.";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let command = args.first().map(String::as_str).unwrap_or("");
    let commands = [
        "install",
        "setcloud",
        "repair",
        "uninstall",
        "status",
        "fixsync",
        "gencert",
        "version",
        "help",
        "--help",
        "-h",
    ];
    let result = if commands.contains(&command) {
        let opts = setup::Options {
            dry: args.iter().any(|a| a == "--dry-run" || a == "-n"),
            no_restart: args.iter().any(|a| a == "--no-restart"),
            allow_http: args.iter().any(|a| a == "--allow-http"),
        };
        let rest: Vec<&str> = args[1..]
            .iter()
            .map(String::as_str)
            .filter(|a| !matches!(*a, "--dry-run" | "-n" | "--no-restart" | "--allow-http"))
            .collect();
        match (command, rest.as_slice()) {
            ("install", [url]) => setup::install(url, "", "", &opts),
            ("install", [url, cert, key]) => setup::install(url, cert, key, &opts),
            ("setcloud", [url]) => setup::setcloud(url, "", "", &opts),
            ("setcloud", [url, cert, key]) => setup::setcloud(url, cert, key, &opts),
            ("repair", []) => setup::repair(&opts),
            ("uninstall", []) => setup::uninstall(&opts),
            // exit 3 when the system files or certificates need a repair, so a script need not read the line
            ("status", []) => match setup::status() {
                Ok(true) => return ExitCode::from(3),
                Ok(false) => Ok(()),
                Err(e) => Err(e),
            },
            ("fixsync", []) => setup::fixsync(),
            ("gencert", []) => setup::gencert(&opts),
            ("version", []) => {
                println!("{}", env!("CARGO_PKG_VERSION"));
                Ok(())
            }
            ("help" | "--help" | "-h", _) => {
                println!("{USAGE}");
                Ok(())
            }
            _ => {
                eprintln!("{USAGE}");
                return ExitCode::from(2);
            }
        }
    } else {
        match config::parse_flags(&args, |f| {
            std::fs::read_to_string(f).map_err(|e| format!("{f}: {e}"))
        }) {
            Ok(config::Parsed::Version) => {
                println!("{}", env!("CARGO_PKG_VERSION"));
                Ok(())
            }
            Ok(config::Parsed::Run(cfg)) => serve::run(cfg),
            Err(e) => {
                eprintln!("{e}");
                return ExitCode::from(2);
            }
        }
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("rmfakecloud-proxy: {e}");
            ExitCode::FAILURE
        }
    }
}
