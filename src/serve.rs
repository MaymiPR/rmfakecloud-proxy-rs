//! The proxy: TLS on the tablet's side (HTTP/1.1 and HTTP/2), every request passed on to the upstream with its path
//! joined to the upstream's and `Host` set to the upstream's, and protocol upgrades (the sync notifications'
//! websocket) passed through both ways.

use crate::config::{Config, Upstream};
use bytes::Bytes;
use http_body_util::{combinators::BoxBody, BodyExt, Full};
use hyper::body::Incoming;
use hyper::header::{HeaderMap, HeaderName, HeaderValue, CONNECTION, HOST, UPGRADE};
use hyper::{Request, Response, StatusCode, Version};
use hyper_rustls::HttpsConnector;
use hyper_util::client::legacy::connect::HttpConnector;
use hyper_util::client::legacy::Client;
use hyper_util::rt::{TokioExecutor, TokioIo};
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, PrivateKeyDer};
use std::convert::Infallible;
use std::future::Future;
use std::net::SocketAddr;
use std::sync::Arc;
use tokio::net::TcpListener;
use tokio_rustls::TlsAcceptor;

type Body = BoxBody<Bytes, hyper::Error>;

/// Where requests go, and the client that takes them there.
pub struct Proxy {
    pub upstream: Upstream,
    client: Client<HttpsConnector<HttpConnector>, Incoming>,
}

/// rustls with *ring*. rustls marks *ring*'s provider deprecated because it has no post-quantum key exchange; its
/// other provider, aws-lc, needs cmake and a C toolchain the cross build does not have. Both ends of this proxy are
/// the tablet itself or the owner's own server, so the classical key exchanges (X25519, P-256, P-384) are kept.
#[allow(deprecated)]
pub fn provider() -> Arc<rustls::crypto::CryptoProvider> {
    Arc::new(rustls::crypto::ring::default_provider())
}

/// The TLS settings of the tablet's side, from a certificate chain and a key in PEM files.
pub fn server_tls(cert: &str, key: &str) -> Result<Arc<rustls::ServerConfig>, String> {
    let chain = CertificateDer::pem_file_iter(cert)
        .and_then(|it| it.collect::<Result<Vec<_>, _>>())
        .map_err(|e| format!("{cert}: {e}"))?;
    if chain.is_empty() {
        return Err(format!("{cert} holds no certificate"));
    }
    let key = PrivateKeyDer::from_pem_file(key).map_err(|e| format!("{key}: {e}"))?;
    let mut cfg = rustls::ServerConfig::builder_with_provider(provider())
        .with_safe_default_protocol_versions()
        .map_err(|e| e.to_string())?
        .with_no_client_auth()
        .with_single_cert(chain, key)
        .map_err(|e| format!("{cert}: {e}"))?;
    cfg.alpn_protocols = vec![b"h2".to_vec(), b"http/1.1".to_vec()];
    Ok(Arc::new(cfg))
}

impl Proxy {
    /// A proxy to `upstream`, trusting the system's authorities and the bundled web ones, with an optional client
    /// certificate for the upstream (mTLS); `extra_root` adds one more authority (the tests' own). The certificates
    /// the proxy itself shows (`cfg.cert`, its own authority among them) are left out of what it trusts upstream:
    /// the system's store holds that authority for the tablet's software, not for the proxy's way out.
    pub fn new(
        upstream: Upstream,
        cfg: &Config,
        extra_root: Option<CertificateDer<'static>>,
    ) -> Result<Self, String> {
        let mut roots = rustls::RootCertStore::empty();
        roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
        let own: Vec<CertificateDer> = CertificateDer::pem_file_iter(&cfg.cert)
            .map(|it| it.flatten().collect())
            .unwrap_or_default();
        for c in without(rustls_native_certs::load_native_certs().certs, &own) {
            let _ = roots.add(c);
        }
        if let Some(r) = extra_root {
            roots.add(r).map_err(|e| e.to_string())?;
        }
        let builder = rustls::ClientConfig::builder_with_provider(provider())
            .with_safe_default_protocol_versions()
            .map_err(|e| e.to_string())?
            .with_root_certificates(roots);
        let tls = if !cfg.client_cert.is_empty() && !cfg.client_key.is_empty() {
            let chain = CertificateDer::pem_file_iter(&cfg.client_cert)
                .and_then(|it| it.collect::<Result<Vec<_>, _>>())
                .map_err(|e| format!("{}: {e}", cfg.client_cert))?;
            let key = PrivateKeyDer::from_pem_file(&cfg.client_key)
                .map_err(|e| format!("{}: {e}", cfg.client_key))?;
            builder
                .with_client_auth_cert(chain, key)
                .map_err(|e| format!("the client certificate: {e}"))?
        } else {
            builder.with_no_client_auth()
        };
        let connector = hyper_rustls::HttpsConnectorBuilder::new()
            .with_tls_config(tls)
            .https_or_http()
            .enable_http1()
            .build();
        let client = Client::builder(TokioExecutor::new()).build(connector);
        Ok(Proxy { upstream, client })
    }
}

/// Whether the private key in the file `key` belongs to the first certificate in the file `cert`.
pub fn key_matches(cert: &str, key: &str) -> bool {
    let Ok(chain) =
        CertificateDer::pem_file_iter(cert).and_then(|it| it.collect::<Result<Vec<_>, _>>())
    else {
        return false;
    };
    let Ok(der) = PrivateKeyDer::from_pem_file(key) else {
        return false;
    };
    let Ok(signing) = provider().key_provider.load_private_key(der) else {
        return false;
    };
    !chain.is_empty()
        && rustls::sign::CertifiedKey::new(chain, signing)
            .keys_match()
            .is_ok()
}

/// `certs` without any of `own`.
fn without(
    certs: Vec<CertificateDer<'static>>,
    own: &[CertificateDer],
) -> Vec<CertificateDer<'static>> {
    certs
        .into_iter()
        .filter(|c| !own.iter().any(|o| o.as_ref() == c.as_ref()))
        .collect()
}

/// Serves `listener` until `shutdown` resolves.
pub async fn serve(
    listener: TcpListener,
    tls: Arc<rustls::ServerConfig>,
    proxy: Arc<Proxy>,
    shutdown: impl Future<Output = ()>,
) -> Result<(), String> {
    let acceptor = TlsAcceptor::from(tls);
    tokio::pin!(shutdown);
    loop {
        let (tcp, peer) = tokio::select! {
            _ = &mut shutdown => return Ok(()),
            got = listener.accept() => match got {
                Ok(c) => c,
                Err(e) => {
                    eprintln!("accept: {e}");
                    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
                    continue;
                }
            },
        };
        let acceptor = acceptor.clone();
        let proxy = proxy.clone();
        tokio::spawn(async move {
            let tls = match acceptor.accept(tcp).await {
                Ok(t) => t,
                Err(e) => {
                    eprintln!(
                        "{}",
                        tls_failure_line(&peer.to_string(), &e.to_string(), under_journal())
                    );
                    return;
                }
            };
            let service = hyper::service::service_fn(move |req| {
                let proxy = proxy.clone();
                async move { Ok::<_, Infallible>(forward(&proxy, req, peer).await) }
            });
            let builder = hyper_util::server::conn::auto::Builder::new(TokioExecutor::new());
            if let Err(e) = builder
                .serve_connection_with_upgrades(TokioIo::new(tls), service)
                .await
            {
                // a client that goes away mid-request is ordinary
                let text = e.to_string();
                if !text.contains("connection closed") && !text.contains("reset") {
                    eprintln!(
                        "{}",
                        connection_error_line(&peer.to_string(), &text, under_journal())
                    );
                }
            }
        });
    }
}

/// Headers that belong to one connection, not to the request: never passed on.
const HOP: &[&str] = &[
    "connection",
    "keep-alive",
    "proxy-connection",
    "proxy-authenticate",
    "proxy-authorization",
    "te",
    "trailer",
    "transfer-encoding",
    "upgrade",
];

fn is_upgrade(h: &HeaderMap) -> bool {
    h.get(CONNECTION)
        .and_then(|v| v.to_str().ok())
        .map(|v| {
            v.split(',')
                .any(|t| t.trim().eq_ignore_ascii_case("upgrade"))
        })
        .unwrap_or(false)
        && h.contains_key(UPGRADE)
}

/// Removes the hop-by-hop headers, and those `Connection` names; an upgrade keeps `Connection: upgrade` and
/// `Upgrade`.
fn strip_hop(h: &mut HeaderMap, upgrade: bool) {
    let upgrade_to = h.get(UPGRADE).cloned();
    let named: Vec<String> = h
        .get_all(CONNECTION)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(',').map(|t| t.trim().to_ascii_lowercase()))
        .filter(|t| !t.is_empty())
        .collect();
    for n in named {
        if let Ok(name) = HeaderName::from_bytes(n.as_bytes()) {
            h.remove(name);
        }
    }
    for n in HOP {
        h.remove(*n);
    }
    if upgrade {
        if let Some(u) = upgrade_to {
            h.insert(CONNECTION, HeaderValue::from_static("upgrade"));
            h.insert(UPGRADE, u);
        }
    }
}

fn text(status: StatusCode, body: &str) -> Response<Body> {
    let mut r = Response::new(
        Full::new(Bytes::from(body.to_string()))
            .map_err(|never| match never {})
            .boxed(),
    );
    *r.status_mut() = status;
    r
}

/// Passes one request on and its answer back.
pub async fn forward(
    proxy: &Proxy,
    mut req: Request<Incoming>,
    peer: SocketAddr,
) -> Response<Body> {
    let upgrade = is_upgrade(req.headers());
    let from_client = upgrade.then(|| hyper::upgrade::on(&mut req));
    let (mut parts, body) = req.into_parts();
    let up = &proxy.upstream;
    let pq = up.path_and_query(parts.uri.path(), parts.uri.query());
    let uri = format!("{}://{}{}", up.scheme(), up.authority, pq);
    parts.uri = match uri.parse() {
        Ok(u) => u,
        Err(e) => return text(StatusCode::BAD_REQUEST, &format!("bad path: {e}")),
    };
    parts.version = Version::HTTP_11;
    strip_hop(&mut parts.headers, upgrade);
    match HeaderValue::from_str(&up.authority) {
        Ok(h) => {
            parts.headers.insert(HOST, h);
        }
        Err(_) => {
            return text(
                StatusCode::BAD_GATEWAY,
                "the upstream's address is not a valid Host",
            )
        }
    }
    let ff = HeaderName::from_static("x-forwarded-for");
    let ip = peer.ip().to_string();
    let value = match parts.headers.get(&ff).and_then(|v| v.to_str().ok()) {
        Some(prior) => format!("{prior}, {ip}"),
        None => ip,
    };
    if let Ok(v) = HeaderValue::from_str(&value) {
        parts.headers.insert(ff, v);
    }
    let out = Request::from_parts(parts, body);
    let mut resp = match proxy.client.request(out).await {
        Ok(r) => r,
        Err(e) => {
            eprintln!("{} {}: {e}", up.authority, pq);
            return text(StatusCode::BAD_GATEWAY, "the cloud server did not answer");
        }
    };
    if resp.status() == StatusCode::SWITCHING_PROTOCOLS {
        if let Some(from_client) = from_client {
            let from_server = hyper::upgrade::on(&mut resp);
            tokio::spawn(async move {
                match (from_client.await, from_server.await) {
                    (Ok(c), Ok(s)) => {
                        let _ = tokio::io::copy_bidirectional(
                            &mut TokioIo::new(c),
                            &mut TokioIo::new(s),
                        )
                        .await;
                    }
                    (c, s) => eprintln!("upgrade: client {:?}, server {:?}", c.err(), s.err()),
                }
            });
        }
        let (mut parts, _) = resp.into_parts();
        strip_hop(&mut parts.headers, true);
        return Response::from_parts(
            parts,
            http_body_util::Empty::new()
                .map_err(|never| match never {})
                .boxed(),
        );
    }
    let (mut parts, body) = resp.into_parts();
    strip_hop(&mut parts.headers, false);
    Response::from_parts(parts, body.boxed())
}

/// Whether stderr goes to systemd's journal, which reads a `<n>` prefix as the line's priority.
fn under_journal() -> bool {
    std::env::var_os("JOURNAL_STREAM").is_some()
}

/// The log line for a failed handshake. A client on the tablet that refuses the certificate (it sends an alert,
/// often `BadCertificate`: a program with its own trust store) is ordinary background, so under the journal that
/// line is marked debug (`<7>`), out of `journalctl -p info`; any other failure keeps the default priority.
/// The log line for a connection that ended with an error. A client on the tablet that closes its side before the
/// proxy's TLS goodbye (`error shutting down connection`) is ordinary background, marked debug under the journal.
fn connection_error_line(peer: &str, error: &str, journal: bool) -> String {
    let background = error.contains("error shutting down connection");
    let prefix = if journal && background { "<7>" } else { "" };
    format!("{prefix}{peer}: {error}")
}

fn tls_failure_line(peer: &str, error: &str, journal: bool) -> String {
    let refused_by_client = error.contains("received fatal alert");
    let prefix = if journal && refused_by_client {
        "<7>"
    } else {
        ""
    };
    format!("{prefix}{peer}: TLS: {error}")
}

/// Runs the proxy as configured until SIGTERM or SIGINT.
pub fn run(cfg: Config) -> Result<(), String> {
    let upstream = crate::config::running_upstream(&cfg)?;
    if !upstream.https {
        eprintln!(
            "warning: the upstream is {}: {}",
            cfg.upstream,
            crate::config::PLAIN_HTTP
        );
    }
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| e.to_string())?;
    rt.block_on(async move {
        let tls = server_tls(&cfg.cert, &cfg.key)?;
        let proxy = Arc::new(Proxy::new(upstream, &cfg, None)?);
        let addr = crate::config::listen_addr(&cfg.addr);
        let listener = TcpListener::bind(&addr)
            .await
            .map_err(|e| format!("listen on {addr}: {e}"))?;
        println!(
            "rmfakecloud-proxy {} listening on {addr}, passing on to {}://{}{}",
            env!("CARGO_PKG_VERSION"),
            proxy.upstream.scheme(),
            proxy.upstream.authority,
            proxy.upstream.path
        );
        serve(listener, tls, proxy, stop_signal()).await
    })
}

#[cfg(unix)]
async fn stop_signal() {
    use tokio::signal::unix::{signal, SignalKind};
    let (Ok(mut term), Ok(mut int)) = (
        signal(SignalKind::terminate()),
        signal(SignalKind::interrupt()),
    ) else {
        return std::future::pending().await;
    };
    tokio::select! {
        _ = term.recv() => {}
        _ = int.recv() => {}
    }
}

#[cfg(not(unix))]
async fn stop_signal() {
    let _ = tokio::signal::ctrl_c().await;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_client_closing_early_is_logged_as_debug() {
        let e = "error shutting down connection";
        assert_eq!(
            connection_error_line("127.0.0.1:5", e, true),
            format!("<7>127.0.0.1:5: {e}")
        );
        assert_eq!(
            connection_error_line("127.0.0.1:5", e, false),
            format!("127.0.0.1:5: {e}")
        );
        assert_eq!(
            connection_error_line("127.0.0.1:5", "invalid header", true),
            "127.0.0.1:5: invalid header"
        );
    }

    #[test]
    fn a_client_refusing_the_certificate_is_logged_as_debug() {
        let alert = "received fatal alert: BadCertificate";
        assert_eq!(
            tls_failure_line("127.0.0.1:5", alert, true),
            format!("<7>127.0.0.1:5: TLS: {alert}")
        );
        assert_eq!(
            tls_failure_line("127.0.0.1:5", alert, false),
            format!("127.0.0.1:5: TLS: {alert}")
        );
        assert_eq!(
            tls_failure_line("127.0.0.1:5", "peer is incompatible", true),
            "127.0.0.1:5: TLS: peer is incompatible"
        );
    }
    use crate::certs;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    /// An upstream that answers with what it got, and echoes the bytes of an upgraded connection.
    async fn upstream() -> SocketAddr {
        let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = l.local_addr().unwrap();
        tokio::spawn(async move {
            loop {
                let (tcp, _) = l.accept().await.unwrap();
                tokio::spawn(async move {
                    let svc = hyper::service::service_fn(|mut req: Request<Incoming>| async move {
                        if is_upgrade(req.headers()) {
                            let on = hyper::upgrade::on(&mut req);
                            tokio::spawn(async move {
                                let mut io = TokioIo::new(on.await.unwrap());
                                let mut b = [0u8; 5];
                                io.read_exact(&mut b).await.unwrap();
                                io.write_all(&b).await.unwrap();
                            });
                            let r = Response::builder()
                                .status(101)
                                .header("connection", "upgrade")
                                .header("upgrade", "websocket")
                                .body(Full::new(Bytes::new()))
                                .unwrap();
                            return Ok::<_, Infallible>(r);
                        }
                        let line = format!(
                            "{} {} host={} xff={} hop={}",
                            req.method(),
                            req.uri(),
                            req.headers()
                                .get(HOST)
                                .map(|h| h.to_str().unwrap())
                                .unwrap_or("-"),
                            req.headers()
                                .get("x-forwarded-for")
                                .map(|h| h.to_str().unwrap())
                                .unwrap_or("-"),
                            req.headers().contains_key("keep-alive"),
                        );
                        let body = req.into_body().collect().await.unwrap().to_bytes();
                        Ok(Response::new(Full::new(Bytes::from(format!(
                            "{line} body={}",
                            String::from_utf8_lossy(&body)
                        )))))
                    });
                    let _ = hyper::server::conn::http1::Builder::new()
                        .serve_connection(TokioIo::new(tcp), svc)
                        .with_upgrades()
                        .await;
                });
            }
        });
        addr
    }

    #[test]
    fn the_proxys_own_authority_is_not_trusted_upstream() {
        let mine = certs::generate(time::OffsetDateTime::now_utc()).unwrap();
        let other = certs::generate(time::OffsetDateTime::now_utc()).unwrap();
        let der = |pem: &str| CertificateDer::from_pem_slice(pem.as_bytes()).unwrap();
        let own: Vec<CertificateDer> = CertificateDer::pem_slice_iter(mine.bundle().as_bytes())
            .map(|c| c.unwrap())
            .collect();
        let kept = without(vec![der(&other.ca_cert), der(&mine.ca_cert)], &own);
        assert_eq!(kept, vec![der(&other.ca_cert)]);
    }

    #[tokio::test]
    async fn passes_requests_and_upgrades_through_with_the_upstreams_host() {
        let up = upstream().await;
        let m = certs::generate(time::OffsetDateTime::now_utc()).unwrap();
        let dir = std::env::temp_dir().join(format!("proxy-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (cert, key) = (dir.join("bundle.crt"), dir.join("proxy.key"));
        std::fs::write(&cert, m.bundle()).unwrap();
        std::fs::write(&key, &m.key).unwrap();
        let tls = server_tls(cert.to_str().unwrap(), key.to_str().unwrap()).unwrap();
        let upstream = crate::config::read_upstream(&format!("http://{up}/base")).unwrap();
        let proxy = Arc::new(Proxy::new(upstream, &Config::default(), None).unwrap());
        let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let at = l.local_addr().unwrap();
        tokio::spawn(serve(l, tls, proxy, std::future::pending()));

        // a client that trusts the authority, asking for a cloud name, over HTTP/1.1 and HTTP/2
        let mut roots = rustls::RootCertStore::empty();
        roots
            .add(CertificateDer::from_pem_slice(m.ca_cert.as_bytes()).unwrap())
            .unwrap();
        for alpn in [b"http/1.1".to_vec(), b"h2".to_vec()] {
            let mut cc = rustls::ClientConfig::builder_with_provider(provider())
                .with_safe_default_protocol_versions()
                .unwrap()
                .with_root_certificates(roots.clone())
                .with_no_client_auth();
            cc.alpn_protocols = vec![alpn.clone()];
            let tcp = tokio::net::TcpStream::connect(at).await.unwrap();
            let name =
                rustls::pki_types::ServerName::try_from("internal.cloud.remarkable.com").unwrap();
            let tls = tokio_rustls::TlsConnector::from(Arc::new(cc))
                .connect(name, tcp)
                .await
                .unwrap();
            let req = Request::post("https://internal.cloud.remarkable.com/sync/v3/root?x=1")
                .header("keep-alive", "timeout=5")
                .body(Full::new(Bytes::from("hello")))
                .unwrap();
            let resp = if alpn == b"h2" {
                let (mut s, conn) =
                    hyper::client::conn::http2::handshake(TokioExecutor::new(), TokioIo::new(tls))
                        .await
                        .unwrap();
                tokio::spawn(conn);
                s.send_request(req).await.unwrap()
            } else {
                let (mut s, conn) = hyper::client::conn::http1::handshake(TokioIo::new(tls))
                    .await
                    .unwrap();
                tokio::spawn(conn);
                s.send_request(req).await.unwrap()
            };
            assert_eq!(resp.status(), 200);
            let body = String::from_utf8(
                resp.into_body()
                    .collect()
                    .await
                    .unwrap()
                    .to_bytes()
                    .to_vec(),
            )
            .unwrap();
            assert_eq!(
                body,
                format!("POST /base/sync/v3/root?x=1 host={up} xff=127.0.0.1 hop=false body=hello"),
                "{alpn:?}"
            );
        }

        // an upgrade: bytes go both ways once the upstream switches protocols
        let mut cc = rustls::ClientConfig::builder_with_provider(provider())
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_root_certificates(roots)
            .with_no_client_auth();
        cc.alpn_protocols = vec![b"http/1.1".to_vec()];
        let tcp = tokio::net::TcpStream::connect(at).await.unwrap();
        let name =
            rustls::pki_types::ServerName::try_from("internal.cloud.remarkable.com").unwrap();
        let mut tls = tokio_rustls::TlsConnector::from(Arc::new(cc))
            .connect(name, tcp)
            .await
            .unwrap();
        tls.write_all(b"GET /notifications/ws/json/1 HTTP/1.1\r\nHost: internal.cloud.remarkable.com\r\nConnection: Upgrade\r\nUpgrade: websocket\r\n\r\n")
            .await
            .unwrap();
        let mut head = Vec::new();
        while !head.ends_with(b"\r\n\r\n") {
            let mut b = [0u8; 1];
            tls.read_exact(&mut b).await.unwrap();
            head.push(b[0]);
        }
        let head = String::from_utf8(head).unwrap();
        assert!(head.starts_with("HTTP/1.1 101"), "{head}");
        tls.write_all(b"ping!").await.unwrap();
        let mut back = [0u8; 5];
        tls.read_exact(&mut back).await.unwrap();
        assert_eq!(&back, b"ping!");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn an_upstream_that_does_not_answer_is_a_bad_gateway() {
        let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let dead = l.local_addr().unwrap();
        drop(l);
        let upstream = crate::config::read_upstream(&format!("http://{dead}")).unwrap();
        let proxy = Proxy::new(upstream, &Config::default(), None).unwrap();
        // a request needs an Incoming body, which only a connection makes: go through a real one
        let proxy = Arc::new(proxy);
        let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let at = l.local_addr().unwrap();
        tokio::spawn(async move {
            let (tcp, peer) = l.accept().await.unwrap();
            let svc = hyper::service::service_fn(move |req| {
                let proxy = proxy.clone();
                async move { Ok::<_, Infallible>(forward(&proxy, req, peer).await) }
            });
            let _ = hyper::server::conn::http1::Builder::new()
                .serve_connection(TokioIo::new(tcp), svc)
                .await;
        });
        let tcp = tokio::net::TcpStream::connect(at).await.unwrap();
        let (mut s, conn) = hyper::client::conn::http1::handshake(TokioIo::new(tcp))
            .await
            .unwrap();
        tokio::spawn(conn);
        let resp = s
            .send_request(
                Request::get("/x")
                    .header("host", "a")
                    .body(Full::new(Bytes::new()))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), 502);
    }
}
