//! The proxy's settings: the original proxy's command line flags and its YAML file, so a unit written for either
//! binary runs the other; the upstream address and how a request's path and query join it.

/// What the proxy runs with.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Config {
    /// Where it listens, `host:port` or `:port` (all addresses).
    pub addr: String,
    pub cert: String,
    pub key: String,
    pub upstream: String,
    pub client_cert: String,
    pub client_key: String,
    /// An `http://` upstream is accepted (`allow_http: true` in the file, `-allow-http` on the command line); the
    /// original ignores the key.
    pub allow_http: bool,
}

/// What the command line asks for.
#[derive(Debug, PartialEq)]
pub enum Parsed {
    Version,
    Run(Config),
}

pub const FLAGS_USAGE: &str = "\
usage: rmfakecloud-proxy -c [config.yml] [-addr host:port] -cert certfile -key keyfile [-client-cert file]
       [-client-key file] [-allow-http] [-version] upstream";

/// Reads the original proxy's flags: `-name value`, `-name=value` (one or two dashes), then the upstream address;
/// with `-c` a YAML file whose keys override the flags (and the upstream comes from the file).
pub fn parse_flags(
    args: &[String],
    read: impl Fn(&str) -> Result<String, String>,
) -> Result<Parsed, String> {
    let mut cfg = Config {
        addr: ":443".into(),
        ..Config::default()
    };
    let mut file = None;
    let mut rest = Vec::new();
    let mut i = 0;
    while i < args.len() {
        let a = &args[i];
        i += 1;
        if a == "--" {
            rest.extend(args[i..].iter().cloned());
            break;
        }
        let Some(flag) = a
            .strip_prefix("--")
            .or_else(|| a.strip_prefix('-'))
            .filter(|f| !f.is_empty())
        else {
            rest.push(a.clone());
            // like Go's flag package, flags end at the first argument that is not one
            rest.extend(args[i..].iter().cloned());
            break;
        };
        let (name, inline) = match flag.split_once('=') {
            Some((n, v)) => (n, Some(v.to_string())),
            None => (flag, None),
        };
        if name == "version" {
            return Ok(Parsed::Version);
        }
        if name == "allow-http" {
            cfg.allow_http = inline
                .as_deref()
                .map(|v| v == "true" || v == "1")
                .unwrap_or(true);
            continue;
        }
        let mut value = || -> Result<String, String> {
            if let Some(v) = inline.clone() {
                return Ok(v);
            }
            let v = args
                .get(i)
                .cloned()
                .ok_or_else(|| format!("flag needs an argument: -{name}"))?;
            i += 1;
            Ok(v)
        };
        match name {
            "c" => file = Some(value()?),
            "addr" => cfg.addr = value()?,
            "cert" => cfg.cert = value()?,
            "key" => cfg.key = value()?,
            "client-cert" => cfg.client_cert = value()?,
            "client-key" => cfg.client_key = value()?,
            _ => {
                return Err(format!(
                    "flag provided but not defined: -{name}\n{FLAGS_USAGE}"
                ))
            }
        }
    }
    if let Some(f) = file {
        apply_yaml(&mut cfg, &read(&f)?)?;
    } else if rest.len() == 1 {
        cfg.upstream = rest.remove(0);
    } else {
        return Err(FLAGS_USAGE.into());
    }
    if cfg.addr.parse::<u16>().is_ok() {
        cfg.addr = format!(":{}", cfg.addr);
    }
    Ok(Parsed::Run(cfg))
}

/// The keys of the YAML file, over `cfg`: one `key: value` per line, values plain or quoted.
pub fn apply_yaml(cfg: &mut Config, text: &str) -> Result<(), String> {
    for (n, line) in text.lines().enumerate() {
        let t = line.trim();
        if t.is_empty() || t.starts_with('#') || t == "---" {
            continue;
        }
        let Some((k, v)) = t.split_once(':') else {
            return Err(format!("the config's line {} is not `key: value`", n + 1));
        };
        let v = unquote(v.trim());
        match k.trim() {
            "cert" => cfg.cert = v,
            "key" => cfg.key = v,
            "upstream" => cfg.upstream = v,
            "addr" => cfg.addr = v,
            "client_cert" => cfg.client_cert = v,
            "client_key" => cfg.client_key = v,
            "allow_http" => cfg.allow_http = v == "true",
            _ => {}
        }
    }
    Ok(())
}

fn unquote(v: &str) -> String {
    // a comment after a plain value
    let plain = |v: &str| v.split(" #").next().unwrap_or("").trim().to_string();
    if v.len() >= 2 && v.starts_with('"') && v.ends_with('"') {
        v[1..v.len() - 1]
            .replace("\\\"", "\"")
            .replace("\\\\", "\\")
    } else if v.len() >= 2 && v.starts_with('\'') && v.ends_with('\'') {
        v[1..v.len() - 1].replace("''", "'")
    } else {
        plain(v)
    }
}

/// The YAML file for `cfg`, which this proxy and the original both read.
pub fn to_yaml(cfg: &Config) -> String {
    let q = |v: &str| format!("\"{}\"", v.replace('\\', "\\\\").replace('"', "\\\""));
    let mut s = String::from(
        "# rmfakecloud-proxy settings; `rmfakecloud-proxy setcloud <url>` changes the upstream\n",
    );
    s.push_str(&format!(
        "addr: {}\ncert: {}\nkey: {}\nupstream: {}\n",
        q(&cfg.addr),
        q(&cfg.cert),
        q(&cfg.key),
        q(&cfg.upstream)
    ));
    if !cfg.client_cert.is_empty() || !cfg.client_key.is_empty() {
        s.push_str(&format!(
            "client_cert: {}\nclient_key: {}\n",
            q(&cfg.client_cert),
            q(&cfg.client_key)
        ));
    }
    if cfg.allow_http {
        s.push_str("allow_http: true\n");
    }
    s
}

/// The listening address as a socket address: `:443` is every address.
pub fn listen_addr(addr: &str) -> String {
    if addr.starts_with(':') {
        format!("0.0.0.0{addr}")
    } else {
        addr.to_string()
    }
}

/// The upstream: its scheme, `host[:port]`, base path and query.
#[derive(Debug, Clone, PartialEq)]
pub struct Upstream {
    pub https: bool,
    pub authority: String,
    pub host: String,
    pub path: String,
    pub query: String,
}

/// The names the proxy answers itself: an upstream with one of them would send the proxy to itself.
pub fn answered_here(host: &str) -> bool {
    let h = host.trim_end_matches('.').to_ascii_lowercase();
    let under = |d: &str| h == d || h.ends_with(&format!(".{d}"));
    under("localhost")
        || h.starts_with("127.")
        || h == "[::1]"
        || h == "::1"
        || h == "0.0.0.0"
        || under("appspot.com")
        || under("remarkable.com")
        || under("remarkable.engineering")
}

/// What an `http://` upstream means, said when it is refused and when it is allowed.
pub const PLAIN_HTTP: &str =
    "with http:// the device token and every document cross the network unencrypted";

/// Reads and checks an upstream address for an install: `https://` (or `http://` when `allow_http` says so), and a
/// host that is not one the proxy answers itself.
pub fn parse_upstream(url: &str, allow_http: bool) -> Result<Upstream, String> {
    let u = read_upstream(url)?;
    if answered_here(&u.host) {
        return Err(format!(
            "{} is a name this proxy answers itself: give the address of your own server",
            u.host
        ));
    }
    if !u.https && !allow_http {
        return Err(format!(
            "{PLAIN_HTTP}: give an https:// address, or add --allow-http to accept that"
        ));
    }
    Ok(u)
}

/// The upstream the proxy runs with: an `http://` one only when the config allows it, else an error that says what
/// to run.
pub fn running_upstream(cfg: &Config) -> Result<Upstream, String> {
    let u = read_upstream(&cfg.upstream)?;
    if !u.https && !cfg.allow_http {
        return Err(format!(
            "the upstream is {}: {PLAIN_HTTP}; refused. Run `rmfakecloud-proxy setcloud https://<your server>`, or \
             `rmfakecloud-proxy setcloud {} --allow-http` to accept it",
            cfg.upstream, cfg.upstream
        ));
    }
    Ok(u)
}

/// Reads an upstream address, `http://` or `https://`, as the proxy takes it.
pub fn read_upstream(url: &str) -> Result<Upstream, String> {
    let bad = || {
        format!("{url} is not an address like https://cloud.example.com or http://192.0.2.10:3000")
    };
    let (https, rest) = if let Some(r) = url.strip_prefix("https://") {
        (true, r)
    } else if let Some(r) = url.strip_prefix("http://") {
        (false, r)
    } else {
        return Err(bad());
    };
    let (before_query, query) = rest.split_once('?').unwrap_or((rest, ""));
    let (authority, path) = match before_query.find('/') {
        Some(i) => (&before_query[..i], &before_query[i..]),
        None => (before_query, ""),
    };
    if authority.is_empty()
        || authority.contains('@')
        || authority.chars().any(|c| c.is_whitespace())
    {
        return Err(bad());
    }
    let host = if authority.starts_with('[') {
        authority
            .split(']')
            .next()
            .map(|h| format!("{h}]"))
            .unwrap_or_default()
    } else {
        authority.split(':').next().unwrap_or("").to_string()
    };
    if host.is_empty() {
        return Err(bad());
    }
    if let Some(port) = authority
        .strip_prefix(&host)
        .and_then(|p| p.strip_prefix(':'))
    {
        if port.parse::<u16>().is_err() {
            return Err(bad());
        }
    }
    Ok(Upstream {
        https,
        authority: authority.to_string(),
        host,
        path: path.to_string(),
        query: query.to_string(),
    })
}

impl Upstream {
    /// The path and query a request goes to: the request's path after the upstream's (one slash between them), the
    /// upstream's query before the request's.
    pub fn path_and_query(&self, req_path: &str, req_query: Option<&str>) -> String {
        let base = self.path.as_str();
        let path = match (base.ends_with('/'), req_path.starts_with('/')) {
            (true, true) => format!("{base}{}", &req_path[1..]),
            (false, false) => format!("{base}/{req_path}"),
            _ => format!("{base}{req_path}"),
        };
        let path = if path.is_empty() {
            "/".to_string()
        } else {
            path
        };
        let q = match (self.query.as_str(), req_query.unwrap_or("")) {
            ("", "") => String::new(),
            ("", r) => r.to_string(),
            (u, "") => u.to_string(),
            (u, r) => format!("{u}&{r}"),
        };
        if q.is_empty() {
            path
        } else {
            format!("{path}?{q}")
        }
    }

    pub fn scheme(&self) -> &'static str {
        if self.https {
            "https"
        } else {
            "http"
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(s: &str) -> Vec<String> {
        s.split_whitespace().map(String::from).collect()
    }

    fn no_file(_: &str) -> Result<String, String> {
        Err("no file".into())
    }

    #[test]
    fn reads_the_original_units_command_line() {
        let p = parse_flags(&args("-addr 127.0.0.1:443 -cert /c/proxy.bundle.crt -key /c/proxy.key https://cloud.example.com"), no_file);
        let Ok(Parsed::Run(c)) = p else {
            panic!("{p:?}")
        };
        assert_eq!(c.addr, "127.0.0.1:443");
        assert_eq!(c.cert, "/c/proxy.bundle.crt");
        assert_eq!(c.key, "/c/proxy.key");
        assert_eq!(c.upstream, "https://cloud.example.com");
        let p = parse_flags(
            &args("--addr=8443 -cert=a -key b -client-cert cc -client-key ck http://x"),
            no_file,
        );
        let Ok(Parsed::Run(c)) = p else {
            panic!("{p:?}")
        };
        assert_eq!(
            (
                c.addr.as_str(),
                c.client_cert.as_str(),
                c.client_key.as_str()
            ),
            (":8443", "cc", "ck")
        );
        assert_eq!(parse_flags(&args("-version"), no_file), Ok(Parsed::Version));
        assert!(
            parse_flags(&args("-cert a -key b"), no_file).is_err(),
            "no upstream"
        );
        assert!(parse_flags(&args("-what x http://x"), no_file).is_err());
        assert!(parse_flags(&args("-cert"), no_file).is_err());
    }

    #[test]
    fn the_yaml_file_round_trips_and_overrides_the_flags() {
        let cfg = Config {
            addr: "127.0.0.1:443".into(),
            cert: "/home/root/rmfakecloud/proxy.bundle.crt".into(),
            key: "/home/root/rmfakecloud/proxy.key".into(),
            upstream: "https://cloud.example.com:3000/base?x=1".into(),
            client_cert: String::new(),
            client_key: String::new(),
            allow_http: false,
        };
        let text = to_yaml(&cfg);
        assert!(!text.contains("allow_http"));
        let p = parse_flags(&args("-addr :1 -c proxy.yml"), |f| {
            if f == "proxy.yml" {
                Ok(text.clone())
            } else {
                Err(f.into())
            }
        });
        assert_eq!(p, Ok(Parsed::Run(cfg.clone())));
        // the original's own form: plain values, a bare port, a comment
        let mut c = Config::default();
        apply_yaml(&mut c, "# x\ncert: proxy.crt\nkey: 'proxy.key'\nupstream: http://192.0.2.1:3000 # mine\naddr: 443\n").unwrap();
        assert_eq!(
            (c.cert.as_str(), c.key.as_str(), c.upstream.as_str()),
            ("proxy.crt", "proxy.key", "http://192.0.2.1:3000")
        );
        assert!(apply_yaml(&mut c, "nonsense\n").is_err());
        assert_eq!(listen_addr(":443"), "0.0.0.0:443");
        assert_eq!(listen_addr("127.0.0.1:443"), "127.0.0.1:443");
    }

    #[test]
    fn an_http_upstream_runs_only_when_allowed() {
        let http = Config {
            upstream: "http://192.0.2.1:3000".into(),
            ..Config::default()
        };
        let e = running_upstream(&http).unwrap_err();
        assert!(
            e.contains(PLAIN_HTTP) && e.contains("setcloud https://") && e.contains("--allow-http"),
            "{e}"
        );
        let https = Config {
            upstream: "https://cloud.example.com".into(),
            ..Config::default()
        };
        assert!(running_upstream(&https).unwrap().https);
        // allowed in the file: the key round trips, and the original's form without it stays refused
        let allowed = Config {
            allow_http: true,
            ..http.clone()
        };
        let text = to_yaml(&allowed);
        assert!(text.ends_with("allow_http: true\n"), "{text}");
        let read = |t: String| move |_: &str| Ok(t.clone());
        let Ok(Parsed::Run(back)) = parse_flags(&args("-c proxy.yml"), read(text)) else {
            panic!()
        };
        assert!(back.allow_http && running_upstream(&back).is_ok());
        let Ok(Parsed::Run(old)) = parse_flags(&args("-c proxy.yml"), read(to_yaml(&http))) else {
            panic!()
        };
        assert!(running_upstream(&old).is_err());
        // allowed on the command line, as in a unit the original wrote
        let Ok(Parsed::Run(flag)) = parse_flags(
            &args("-allow-http -cert a -key b http://192.0.2.1:3000"),
            no_file,
        ) else {
            panic!()
        };
        assert!(flag.allow_http && running_upstream(&flag).is_ok());
        let Ok(Parsed::Run(plain)) =
            parse_flags(&args("-cert a -key b http://192.0.2.1:3000"), no_file)
        else {
            panic!()
        };
        assert!(running_upstream(&plain).is_err());
    }

    #[test]
    fn checks_the_upstream_and_joins_paths_like_the_original() {
        let u = parse_upstream("https://cloud.example.com:3000", false).unwrap();
        assert!(
            u.https && u.authority == "cloud.example.com:3000" && u.host == "cloud.example.com"
        );
        assert_eq!(u.path_and_query("/sync/v3/root", None), "/sync/v3/root");
        assert_eq!(u.path_and_query("/a", Some("b=1")), "/a?b=1");
        let b = parse_upstream("http://192.0.2.10/base/?k=v", true).unwrap();
        assert!(!b.https);
        assert_eq!(b.path_and_query("/x", Some("y=2")), "/base/x?k=v&y=2");
        let c = parse_upstream("http://[2001:db8::1]:8080/base", true).unwrap();
        assert_eq!(c.host, "[2001:db8::1]");
        assert_eq!(c.path_and_query("/x", None), "/base/x");
        assert_eq!(c.path_and_query("x", None), "/base/x");
        for bad in [
            "cloud.example.com",
            "ftp://x",
            "https://",
            "https://user@x",
            "https://x:port",
            "https://localhost:3000",
            "https://127.0.0.1",
            "https://my.remarkable.com",
            "https://x.appspot.com",
            "https://webapp-prod.cloud.remarkable.engineering",
        ] {
            assert!(parse_upstream(bad, true).is_err(), "{bad}");
        }
        assert!(
            read_upstream("http://127.0.0.1:9").is_ok(),
            "the proxy itself takes any address"
        );
    }

    #[test]
    fn plain_http_is_refused_unless_allowed() {
        let e = parse_upstream("http://192.0.2.10:3000", false).unwrap_err();
        assert!(
            e.contains("unencrypted") && e.contains("--allow-http"),
            "{e}"
        );
        assert!(parse_upstream("http://192.0.2.10:3000", true).is_ok());
        assert!(parse_upstream("https://192.0.2.10:3000", false).is_ok());
    }
}
