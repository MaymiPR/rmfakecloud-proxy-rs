//! The proxy's certificate authority and its server certificate. The tablet trusts the authority; the proxy shows the
//! server certificate, valid for every name of [`crate::system::HOSTS`].
//!
//! The authority can sign for those names only (name constraints), and its key exists only while the server
//! certificate is signed: it is never written, so nothing on the tablet can make another certificate with it.
//! Certificates last [`VALID_DAYS`]; `install`, `repair` and `gencert` make new ones when the kept ones lack the
//! constraints or end within [`RENEW_DAYS`]. New certificates are ECDSA P-256, made here without openssl.

use crate::system::HOSTS;
use rcgen::{
    BasicConstraints, CertificateParams, CidrSubnet, DnType, ExtendedKeyUsagePurpose,
    GeneralSubtree, IsCa, Issuer, KeyPair, KeyUsagePurpose, NameConstraints,
};
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::CertificateDer;
use time::{Duration, OffsetDateTime};

/// A new authority and server certificate, as PEM texts. The authority's key is not among them.
#[derive(Debug, Clone)]
pub struct Material {
    pub ca_cert: String,
    pub key: String,
    pub cert: String,
}

impl Material {
    /// What the proxy shows: its certificate followed by the authority's.
    pub fn bundle(&self) -> String {
        format!("{}{}", self.cert, self.ca_cert)
    }
}

/// How long new certificates last: a little over two years.
pub const VALID_DAYS: i64 = 825;
/// Kept certificates are made anew when they end within this many days.
pub const RENEW_DAYS: i64 = 60;

/// A new authority and server certificate. The authority's key is dropped when this returns.
pub fn generate(now: OffsetDateTime) -> Result<Material, String> {
    make(now).map(|(m, _)| m)
}

fn make(now: OffsetDateTime) -> Result<(Material, Issuer<'static, KeyPair>), String> {
    fn e(what: &'static str) -> impl Fn(rcgen::Error) -> String {
        move |err| format!("{what}: {err}")
    }
    let ca_key = KeyPair::generate().map_err(e("the authority's key"))?;
    let mut ca = CertificateParams::new(Vec::<String>::new()).map_err(e("the authority"))?;
    ca.distinguished_name
        .push(DnType::CommonName, "rmfakecloud");
    ca.is_ca = IsCa::Ca(BasicConstraints::Constrained(0));
    ca.key_usages = vec![
        KeyUsagePurpose::KeyCertSign,
        KeyUsagePurpose::CrlSign,
        KeyUsagePurpose::DigitalSignature,
    ];
    // the cloud's names only, and no address at all
    ca.name_constraints = Some(NameConstraints {
        permitted_subtrees: HOSTS
            .iter()
            .map(|h| GeneralSubtree::DnsName(h.to_string()))
            .collect(),
        excluded_subtrees: vec![
            GeneralSubtree::IpAddress(CidrSubnet::V4([0; 4], [0; 4])),
            GeneralSubtree::IpAddress(CidrSubnet::V6([0; 16], [0; 16])),
        ],
    });
    ca.not_before = now - Duration::days(1);
    ca.not_after = now + Duration::days(VALID_DAYS);
    let ca_cert = ca.self_signed(&ca_key).map_err(e("the authority"))?;

    let key = KeyPair::generate().map_err(e("the proxy's key"))?;
    let names: Vec<String> = HOSTS.iter().map(|n| n.to_string()).collect();
    let mut leaf = CertificateParams::new(names).map_err(e("the proxy's certificate"))?;
    leaf.distinguished_name
        .push(DnType::CommonName, "my.remarkable.com");
    leaf.is_ca = IsCa::ExplicitNoCa;
    leaf.key_usages = vec![
        KeyUsagePurpose::DigitalSignature,
        KeyUsagePurpose::KeyEncipherment,
    ];
    leaf.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth];
    leaf.not_before = now - Duration::days(1);
    leaf.not_after = now + Duration::days(VALID_DAYS);
    let issuer = Issuer::new(ca, ca_key);
    let cert = leaf
        .signed_by(&key, &issuer)
        .map_err(e("the proxy's certificate"))?;
    Ok((
        Material {
            ca_cert: ca_cert.pem(),
            key: key.serialize_pem(),
            cert: cert.pem(),
        },
        issuer,
    ))
}

/// What the checks need to know of a certificate.
#[derive(Debug, PartialEq)]
pub struct Facts {
    pub not_after: OffsetDateTime,
    pub name_constraints: bool,
}

/// One DER element at the start of `b`: its tag, its contents, and what follows it.
fn der(b: &[u8]) -> Option<(u8, &[u8], &[u8])> {
    let (&tag, rest) = b.split_first()?;
    let (&first, rest) = rest.split_first()?;
    let (len, rest) = if first < 0x80 {
        (first as usize, rest)
    } else {
        let n = (first & 0x7f) as usize;
        if n == 0 || n > 4 || rest.len() < n {
            return None;
        }
        (
            rest[..n].iter().fold(0usize, |a, &x| (a << 8) | x as usize),
            &rest[n..],
        )
    };
    (rest.len() >= len).then(|| (tag, &rest[..len], &rest[len..]))
}

/// A UTCTime (tag 0x17) or GeneralizedTime (0x18) in the `...Z` form certificates use.
fn time_of(tag: u8, b: &[u8]) -> Option<OffsetDateTime> {
    let s = std::str::from_utf8(b).ok()?.strip_suffix('Z')?;
    let (year, rest) = match tag {
        0x17 => {
            let y: i32 = s.get(..2)?.parse().ok()?;
            (if y >= 50 { 1900 + y } else { 2000 + y }, s.get(2..)?)
        }
        0x18 => (s.get(..4)?.parse().ok()?, s.get(4..)?),
        _ => return None,
    };
    if rest.len() != 10 || !rest.bytes().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let n = |i: usize| rest[i..i + 2].parse::<u8>().ok();
    let date =
        time::Date::from_calendar_date(year, time::Month::try_from(n(0)?).ok()?, n(2)?).ok()?;
    let at = time::Time::from_hms(n(4)?, n(6)?, n(8)?).ok()?;
    Some(time::PrimitiveDateTime::new(date, at).assume_utc())
}

/// The end of a certificate's validity, and whether it carries name constraints (extension 2.5.29.30).
pub fn facts(cert: &[u8]) -> Option<Facts> {
    let (_, cert, _) = der(cert)?;
    let (_, mut tbs, _) = der(cert)?;
    if tbs.first() == Some(&0xa0) {
        tbs = der(tbs)?.2; // the version
    }
    let skip = |b| der(b).map(|(_, _, rest)| rest);
    let rest = skip(skip(skip(tbs)?)?)?; // serial, signature algorithm, issuer
    let (_, validity, rest) = der(rest)?;
    let (tag, after, _) = der(skip(validity)?)?;
    let not_after = time_of(tag, after)?;
    let mut rest = skip(skip(rest)?)?; // subject, public key
    let mut name_constraints = false;
    while let Some((tag, body, next)) = der(rest) {
        rest = next;
        if tag != 0xa3 {
            continue;
        }
        let (_, mut exts, _) = der(body)?;
        while let Some((_, ext, next)) = der(exts) {
            exts = next;
            if matches!(der(ext), Some((0x06, [0x55, 0x1d, 0x1e], _))) {
                name_constraints = true;
            }
        }
    }
    Some(Facts {
        not_after,
        name_constraints,
    })
}

/// Whether certificates kept from before can stay at `now`: the authority carries name constraints, the bundle holds
/// a server certificate and that authority, and neither ends within [`RENEW_DAYS`]. Certificates the original
/// installer made (no constraints) are made anew.
pub fn still_good(ca_pem: &str, bundle_pem: &str, now: OffsetDateTime) -> bool {
    let Ok(ca) = CertificateDer::from_pem_slice(ca_pem.as_bytes()) else {
        return false;
    };
    let bundle: Vec<CertificateDer> = CertificateDer::pem_slice_iter(bundle_pem.as_bytes())
        .flatten()
        .collect();
    let (Some(leaf), Some(ca_facts)) = (bundle.first(), facts(&ca)) else {
        return false;
    };
    let Some(leaf_facts) = facts(leaf) else {
        return false;
    };
    let limit = now + Duration::days(RENEW_DAYS);
    ca_facts.name_constraints
        && bundle.contains(&ca)
        && ca_facts.not_after > limit
        && leaf_facts.not_after > limit
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustls::client::danger::ServerCertVerifier;
    use rustls::pki_types::{PrivateKeyDer, ServerName, UnixTime};

    fn verifier(ca: &str) -> std::sync::Arc<rustls::client::WebPkiServerVerifier> {
        let mut roots = rustls::RootCertStore::empty();
        roots
            .add(CertificateDer::from_pem_slice(ca.as_bytes()).unwrap())
            .unwrap();
        rustls::client::WebPkiServerVerifier::builder_with_provider(
            roots.into(),
            crate::serve::provider(),
        )
        .build()
        .unwrap()
    }

    fn at(now: OffsetDateTime) -> UnixTime {
        UnixTime::since_unix_epoch(std::time::Duration::from_secs(now.unix_timestamp() as u64))
    }

    #[test]
    fn the_server_certificate_chains_to_the_authority_for_every_cloud_name() {
        let now = OffsetDateTime::now_utc();
        let m = generate(now).unwrap();
        let leaf = CertificateDer::from_pem_slice(m.cert.as_bytes()).unwrap();
        let v = verifier(&m.ca_cert);
        for host in HOSTS {
            let name = ServerName::try_from(host.to_string()).unwrap();
            v.verify_server_cert(&leaf, &[], &name, &[], at(now))
                .unwrap_or_else(|e| panic!("{host}: {e}"));
        }
        let other = ServerName::try_from("cloud.example.com").unwrap();
        assert!(v
            .verify_server_cert(&leaf, &[], &other, &[], at(now))
            .is_err());
        // the key and the bundle load as the proxy loads them
        PrivateKeyDer::from_pem_slice(m.key.as_bytes()).unwrap();
        assert_eq!(
            CertificateDer::pem_slice_iter(m.bundle().as_bytes()).count(),
            2
        );
        let chain: Vec<_> = CertificateDer::pem_slice_iter(m.bundle().as_bytes())
            .map(|c| c.unwrap())
            .collect();
        rustls::ServerConfig::builder_with_provider(crate::serve::provider())
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_no_client_auth()
            .with_single_cert(
                chain,
                PrivateKeyDer::from_pem_slice(m.key.as_bytes()).unwrap(),
            )
            .unwrap();
    }

    #[test]
    fn the_authority_cannot_vouch_for_another_name_and_its_key_is_not_given_out() {
        let now = OffsetDateTime::now_utc();
        let (m, issuer) = make(now).unwrap();
        // one private key leaves: the proxy's own
        let all = format!("{}{}{}", m.ca_cert, m.cert, m.key);
        assert_eq!(all.matches("BEGIN PRIVATE KEY").count(), 1);
        // a certificate the same authority signs for another name, or with a wildcard over it, does not verify
        let v = verifier(&m.ca_cert);
        for (names, ask) in [
            (vec!["cloud.example.com".to_string()], "cloud.example.com"),
            (vec!["*.example.com".to_string()], "www.example.com"),
            (
                vec![
                    "cloud.example.com".to_string(),
                    "my.remarkable.com".to_string(),
                ],
                "my.remarkable.com",
            ),
        ] {
            let key = KeyPair::generate().unwrap();
            let mut p = CertificateParams::new(names.clone()).unwrap();
            p.is_ca = IsCa::ExplicitNoCa;
            p.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth];
            let other = p.signed_by(&key, &issuer).unwrap();
            let name = ServerName::try_from(ask.to_string()).unwrap();
            assert!(
                v.verify_server_cert(other.der(), &[], &name, &[], at(now))
                    .is_err(),
                "{names:?} verified"
            );
        }
    }

    #[test]
    fn kept_certificates_are_renewed_when_they_lack_constraints_or_end_soon() {
        let now = OffsetDateTime::now_utc();
        let m = generate(now).unwrap();
        let ca = CertificateDer::from_pem_slice(m.ca_cert.as_bytes()).unwrap();
        let f = facts(&ca).unwrap();
        assert!(f.name_constraints);
        assert!(
            (f.not_after - (now + Duration::days(VALID_DAYS))).abs() < Duration::seconds(2),
            "{f:?}"
        );
        assert!(still_good(&m.ca_cert, &m.bundle(), now));
        // close to the end
        assert!(!still_good(
            &m.ca_cert,
            &m.bundle(),
            now + Duration::days(VALID_DAYS - RENEW_DAYS + 1)
        ));
        // a bundle of another authority, an empty or broken one
        let other = generate(now).unwrap();
        assert!(!still_good(&m.ca_cert, &other.bundle(), now));
        assert!(!still_good(&m.ca_cert, "", now));
        assert!(!still_good("not a certificate", &m.bundle(), now));
        // an authority without constraints, as the original installer made them
        let key = KeyPair::generate().unwrap();
        let mut p = CertificateParams::new(Vec::<String>::new()).unwrap();
        p.is_ca = IsCa::Ca(BasicConstraints::Constrained(0));
        p.not_after = now + Duration::days(3650);
        let plain = p.self_signed(&key).unwrap();
        assert!(!facts(plain.der()).unwrap().name_constraints);
        let bundle = format!("{}{}", m.cert, plain.pem());
        assert!(!still_good(&plain.pem(), &bundle, now));
    }

    #[test]
    fn times_in_both_forms() {
        assert_eq!(time_of(0x17, b"491231235959Z").unwrap().year(), 2049);
        assert_eq!(time_of(0x17, b"500101000000Z").unwrap().year(), 1950);
        assert_eq!(
            time_of(0x18, b"21000301120000Z").unwrap().month(),
            time::Month::March
        );
        assert!(time_of(0x17, b"4912312359Z").is_none());
        assert!(time_of(0x18, b"2100030112000aZ").is_none());
        assert!(facts(b"\x30\x03\x02\x01").is_none());
    }
}
