//! The proxy's certificate authority and its server certificate. The tablet trusts the authority; the proxy shows the
//! server certificate, valid for every name of [`crate::system::CERT_NAMES`]. Certificates the original installer
//! made (RSA) are kept and work as they are; new ones are ECDSA P-256, made here without openssl.

use crate::system::CERT_NAMES;
use rcgen::{BasicConstraints, CertificateParams, DnType, ExtendedKeyUsagePurpose, IsCa, Issuer, KeyPair, KeyUsagePurpose};
use time::{Duration, OffsetDateTime};

/// A new authority and server certificate, as PEM texts.
#[derive(Debug, Clone)]
pub struct Material {
    pub ca_cert: String,
    pub ca_key: String,
    pub key: String,
    pub cert: String,
}

impl Material {
    /// What the proxy shows: its certificate followed by the authority's.
    pub fn bundle(&self) -> String {
        format!("{}{}", self.cert, self.ca_cert)
    }
}

/// Ten years, as the original's.
const VALID_DAYS: i64 = 3650;

pub fn generate(now: OffsetDateTime) -> Result<Material, String> {
    fn e(what: &'static str) -> impl Fn(rcgen::Error) -> String {
        move |err| format!("{what}: {err}")
    }
    let ca_key = KeyPair::generate().map_err(e("the authority's key"))?;
    let mut ca = CertificateParams::new(Vec::<String>::new()).map_err(e("the authority"))?;
    ca.distinguished_name.push(DnType::CommonName, "rmfakecloud");
    ca.is_ca = IsCa::Ca(BasicConstraints::Constrained(0));
    ca.key_usages = vec![KeyUsagePurpose::KeyCertSign, KeyUsagePurpose::CrlSign, KeyUsagePurpose::DigitalSignature];
    ca.not_before = now - Duration::days(1);
    ca.not_after = now + Duration::days(VALID_DAYS);
    let ca_cert = ca.self_signed(&ca_key).map_err(e("the authority"))?;

    let key = KeyPair::generate().map_err(e("the proxy's key"))?;
    let names: Vec<String> = CERT_NAMES.iter().map(|n| n.to_string()).collect();
    let mut leaf = CertificateParams::new(names).map_err(e("the proxy's certificate"))?;
    leaf.distinguished_name.push(DnType::CommonName, "*.appspot.com");
    leaf.is_ca = IsCa::ExplicitNoCa;
    leaf.key_usages = vec![KeyUsagePurpose::DigitalSignature, KeyUsagePurpose::KeyEncipherment];
    leaf.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth];
    leaf.not_before = now - Duration::days(1);
    leaf.not_after = now + Duration::days(VALID_DAYS);
    let issuer = Issuer::new(ca, &ca_key);
    let cert = leaf.signed_by(&key, &issuer).map_err(e("the proxy's certificate"))?;
    Ok(Material { ca_cert: ca_cert.pem(), ca_key: ca_key.serialize_pem(), key: key.serialize_pem(), cert: cert.pem() })
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustls::client::danger::ServerCertVerifier;
    use rustls::pki_types::{CertificateDer, PrivateKeyDer, ServerName, UnixTime};
    use rustls::pki_types::pem::PemObject;

    #[test]
    fn the_server_certificate_chains_to_the_authority_for_every_cloud_name() {
        let now = OffsetDateTime::now_utc();
        let m = generate(now).unwrap();
        let ca = CertificateDer::from_pem_slice(m.ca_cert.as_bytes()).unwrap();
        let leaf = CertificateDer::from_pem_slice(m.cert.as_bytes()).unwrap();
        let mut roots = rustls::RootCertStore::empty();
        roots.add(ca).unwrap();
        let provider = crate::serve::provider();
        let verifier =
            rustls::client::WebPkiServerVerifier::builder_with_provider(roots.into(), provider.clone()).build().unwrap();
        let at = UnixTime::since_unix_epoch(std::time::Duration::from_secs(now.unix_timestamp() as u64));
        for host in crate::system::HOSTS {
            let name = ServerName::try_from(host.to_string()).unwrap();
            verifier.verify_server_cert(&leaf, &[], &name, &[], at).unwrap_or_else(|e| panic!("{host}: {e}"));
        }
        let other = ServerName::try_from("cloud.example.com").unwrap();
        assert!(verifier.verify_server_cert(&leaf, &[], &other, &[], at).is_err());
        // the key and the bundle load as the proxy loads them
        PrivateKeyDer::from_pem_slice(m.key.as_bytes()).unwrap();
        assert_eq!(CertificateDer::pem_slice_iter(m.bundle().as_bytes()).count(), 2);
        // and a server config takes them
        let chain: Vec<_> = CertificateDer::pem_slice_iter(m.bundle().as_bytes()).map(|c| c.unwrap()).collect();
        rustls::ServerConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_no_client_auth()
            .with_single_cert(chain, PrivateKeyDer::from_pem_slice(m.key.as_bytes()).unwrap())
            .unwrap();
    }
}
