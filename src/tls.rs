//! Optional trust overrides belong to one signed module. No certificate store
//! is modified and no certificate paths are resolved on the installing PC.
use crate::{
    model::{Source, reject_link, under},
    project::{MANIFEST, SourceProject, save_json},
};
use anyhow::{Context, Result, bail, ensure};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use rustls::{
    CertificateError, ClientConfig, DigitallySignedStruct, Error, RootCertStore, SignatureScheme,
    client::{
        danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier},
        verify_server_name,
    },
    crypto::{self, WebPkiSupportedAlgorithms},
    pki_types::{CertificateDer, ServerName, UnixTime},
    server::ParsedCertificate,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{fs::File, io::Read, path::Path, sync::Arc};
use x509_parser::parse_x509_certificate;

const MAX_FILE: u64 = 256 * 1024;
const MAX_DER: usize = 64 * 1024;
const MAX_CERTS: usize = 8;

#[derive(Clone, Copy, Debug, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    /// Trust only an exact match for the presented end-entity certificate.
    Server,
    /// Build the server's chain using only these trust anchors.
    Ca,
}

#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Tls {
    mode: Mode,
    #[schemars(length(min = 1, max = 8))]
    certificates: Vec<Certificate>,
}

#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Certificate {
    /// Base64-encoded public X.509 DER, without PEM headers.
    der: String,
    #[schemars(regex(pattern = r"^[0-9a-f]{64}$"))]
    sha256: String,
}

pub fn command(
    root: &Path,
    module: &str,
    ca: Option<&Path>,
    server: Option<&Path>,
    remove: bool,
) -> Result<Value> {
    let mut project = SourceProject::load(root)?.project;
    let item = project
        .modules
        .iter_mut()
        .find(|m| m.id == module)
        .context("unknown module")?;
    let tls = match &mut item.source {
        Source::Build { tls, .. } | Source::Download { tls, .. } => tls,
        Source::Local { .. } => bail!("HTTPS trust requires a download or build module"),
    };
    if let Some(path) = ca {
        *tls = Some(import(path, Mode::Ca)?);
    } else if let Some(path) = server {
        *tls = Some(import(path, Mode::Server)?);
    } else if remove {
        *tls = None;
    }
    let result = match tls {
        Some(trust) => {
            trust.validate()?;
            let fingerprints: Vec<_> = trust.certificates.iter().map(|c| &c.sha256).collect();
            json!({"module":module, "mode":trust.mode, "fingerprints":fingerprints})
        }
        None => json!({"module":module, "mode":"system", "fingerprints":[]}),
    };
    if ca.is_some() || server.is_some() || remove {
        project.validate()?;
        save_json(&under(root, MANIFEST)?, &project)?;
    }
    Ok(result)
}

pub fn import(path: &Path, mode: Mode) -> Result<Tls> {
    reject_link(path)?;
    let file = File::open(path)?;
    let meta = file.metadata()?;
    ensure!(
        meta.is_file() && meta.len() <= MAX_FILE,
        "256 KiB 이하의 공개 인증서 파일을 선택하세요."
    );
    let mut bytes = Vec::new();
    file.take(MAX_FILE + 1).read_to_end(&mut bytes)?;
    ensure!(
        bytes.len() as u64 <= MAX_FILE,
        "certificate file exceeds 256 KiB"
    );
    parse(&bytes, mode)
}

pub(crate) fn parse(bytes: &[u8], mode: Mode) -> Result<Tls> {
    let mut certificates = Vec::new();
    let mut add = |der: &[u8]| -> Result<()> {
        ensure!(
            certificates.len() < MAX_CERTS,
            "최대 8개의 인증서를 지정할 수 있습니다."
        );
        ensure!(der.len() <= MAX_DER, "certificate exceeds 64 KiB");
        certificates.push(Certificate {
            der: STANDARD.encode(der),
            sha256: hex::encode(Sha256::digest(der)),
        });
        Ok(())
    };
    if bytes.first() == Some(&0x30) {
        add(bytes)?;
    } else {
        // Accept only certificate blocks. PEM parsers that skip unrecognized
        // blocks could silently accept private keys mixed into the input.
        let mut text = std::str::from_utf8(bytes)
            .context("PEM 또는 DER 공개 인증서를 선택하세요.")?
            .trim_start_matches('\u{feff}')
            .trim();
        while !text.is_empty() {
            let (body, rest) = text
                .strip_prefix("-----BEGIN CERTIFICATE-----")
                .and_then(|s| s.split_once("-----END CERTIFICATE-----"))
                .context("PEM 파일에는 공개 인증서만 포함하세요. 개인 키는 사용할 수 없습니다.")?;
            let body: Vec<_> = body.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
            add(&STANDARD.decode(body).context("invalid certificate PEM")?)?;
            text = rest.trim();
        }
    }
    let tls = Tls { mode, certificates };
    tls.validate()?;
    Ok(tls)
}

struct CheckedCert {
    der: CertificateDer<'static>,
    before: i64,
    after: i64,
}

impl CheckedCert {
    fn check_time(&self, now: UnixTime) -> Result<(), Error> {
        let now = now.as_secs() as i64;
        if now < self.before {
            Err(Error::InvalidCertificate(CertificateError::NotValidYet))
        } else if now > self.after {
            Err(Error::InvalidCertificate(CertificateError::Expired))
        } else {
            Ok(())
        }
    }
}

impl Tls {
    // Revalidate the manifest on input too: projects can be edited directly,
    // without going through the certificate file picker.
    fn checked(&self) -> Result<Vec<CheckedCert>> {
        ensure!(
            (1..=MAX_CERTS).contains(&self.certificates.len()),
            "expected 1–8 HTTPS certificates"
        );
        let mut certs = Vec::new();
        for (i, c) in self.certificates.iter().enumerate() {
            ensure!(
                c.der.len() <= MAX_DER.div_ceil(3) * 4,
                "certificate too large"
            );
            let bytes = STANDARD
                .decode(&c.der)
                .context("invalid certificate base64")?;
            ensure!(
                bytes.len() <= MAX_DER && hex::encode(Sha256::digest(&bytes)) == c.sha256,
                "HTTPS certificate SHA-256 mismatch"
            );
            ensure!(
                !self.certificates[..i]
                    .iter()
                    .any(|other| other.sha256 == c.sha256),
                "duplicate HTTPS certificate"
            );
            let (rest, cert) = parse_x509_certificate(&bytes)
                .map_err(|_| anyhow::anyhow!("유효한 X.509 공개 인증서가 필요합니다."))?;
            ensure!(rest.is_empty(), "unexpected data after DER certificate");
            cert.extensions_map().context("invalid X.509 extensions")?;
            let usage = cert.key_usage()?;
            if let Some(eku) = cert.extended_key_usage()? {
                ensure!(
                    eku.value.server_auth || eku.value.any,
                    "certificate does not permit TLS server authentication"
                );
            }
            match self.mode {
                Mode::Ca => ensure!(
                    cert.is_ca() && usage.is_none_or(|ku| ku.value.key_cert_sign()),
                    "발급 권한이 있는 CA 인증서를 선택하세요."
                ),
                Mode::Server => ensure!(
                    !cert.is_ca() && usage.is_none_or(|ku| ku.value.digital_signature()),
                    "서버용 최종 인증서를 선택하세요."
                ),
            }
            let before = cert.validity().not_before.timestamp();
            let after = cert.validity().not_after.timestamp();
            let der = CertificateDer::from(bytes);
            ParsedCertificate::try_from(&der)?;
            certs.push(CheckedCert { der, before, after });
        }
        Ok(certs)
    }

    pub fn validate(&self) -> Result<()> {
        self.checked().map(drop)
    }

    pub fn config(&self) -> Result<ClientConfig> {
        let certs = self.checked()?;
        // Use the same ring provider as reqwest's rustls-tls-native-roots.
        #[allow(deprecated)]
        let provider = crypto::ring::default_provider();
        let algorithms = provider.signature_verification_algorithms;
        let builder = ClientConfig::builder_with_provider(Arc::new(provider))
            .with_safe_default_protocol_versions()?;
        let builder = match self.mode {
            Mode::Ca => {
                let mut roots = RootCertStore::empty();
                let now = UnixTime::now();
                for cert in certs {
                    if cert.check_time(now).is_ok() {
                        roots.add(cert.der)?;
                    }
                }
                ensure!(
                    !roots.is_empty(),
                    "유효 기간 내에 있는 내장 CA 인증서가 없습니다."
                );
                builder.with_root_certificates(roots)
            }
            Mode::Server => builder
                .dangerous()
                .with_custom_certificate_verifier(Arc::new(ExactServer { certs, algorithms })),
        };
        Ok(builder.with_no_client_auth())
    }
}

// A leaf pin replaces only the CA path. Still require a matching SAN, current
// validity, and proof of possession of the private key in the TLS handshake.
struct ExactServer {
    certs: Vec<CheckedCert>,
    algorithms: WebPkiSupportedAlgorithms,
}

impl std::fmt::Debug for ExactServer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ExactServer")
            .field("count", &self.certs.len())
            .finish()
    }
}

impl ServerCertVerifier for ExactServer {
    fn verify_server_cert(
        &self,
        leaf: &CertificateDer<'_>,
        _: &[CertificateDer<'_>],
        name: &ServerName<'_>,
        _: &[u8],
        now: UnixTime,
    ) -> Result<ServerCertVerified, Error> {
        let pinned =
            self.certs
                .iter()
                .find(|pin| pin.der == *leaf)
                .ok_or(Error::InvalidCertificate(
                    CertificateError::ApplicationVerificationFailure,
                ))?;
        pinned.check_time(now)?;
        verify_server_name(&ParsedCertificate::try_from(leaf)?, name)?;
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        sig: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        crypto::verify_tls12_signature(message, cert, sig, &self.algorithms)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        sig: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        crypto::verify_tls13_signature(message, cert, sig, &self.algorithms)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.algorithms.supported_schemes()
    }
}

pub fn is_certificate_error(mut e: &(dyn std::error::Error + 'static)) -> bool {
    loop {
        if matches!(
            e.downcast_ref::<Error>(),
            Some(Error::InvalidCertificate(_))
        ) {
            return true;
        }
        if let Some(inner) = e.downcast_ref::<std::io::Error>().and_then(|e| e.get_ref()) {
            e = inner;
        } else if let Some(source) = e.source() {
            e = source;
        } else {
            return false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rcgen::{BasicConstraints, CertificateParams, ExtendedKeyUsagePurpose, IsCa, KeyPair};

    #[test]
    fn only_public_certificates_of_the_requested_type_are_accepted() -> Result<()> {
        let key = KeyPair::generate()?;
        let mut params = CertificateParams::new(vec!["example.test".into()])?;
        let server = params.clone().self_signed(&key)?;
        params.extended_key_usages = vec![ExtendedKeyUsagePurpose::ClientAuth];
        let client = params.self_signed(&key)?;
        let mut ca = CertificateParams::default();
        ca.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
        let ca = ca.self_signed(&key)?;
        assert!(parse(server.der(), Mode::Ca).is_err());
        assert!(parse(ca.der(), Mode::Server).is_err());
        assert!(parse(client.der(), Mode::Server).is_err());
        assert!(parse(&key.serialize_der(), Mode::Server).is_err());
        assert!(parse(&[server.der().as_ref(), b"trailing"].concat(), Mode::Server).is_err());
        assert!(parse(server.pem().repeat(2).as_bytes(), Mode::Server).is_err());
        assert!(parse(b"", Mode::Server).is_err());
        assert!(parse(b"-----BEGIN CERTIFICATE-----", Mode::Server).is_err());
        Ok(())
    }

    #[test]
    fn manifest_rechecks_fingerprint_size_and_bundle_limits() -> Result<()> {
        let key = KeyPair::generate()?;
        let mut pem = String::new();
        for i in 0..MAX_CERTS {
            let cert =
                CertificateParams::new(vec![format!("server{i}.test")])?.self_signed(&key)?;
            pem.push_str(&cert.pem());
        }
        let mut policy = parse(pem.as_bytes(), Mode::Server)?;
        let original = policy.certificates[0].clone();
        policy.certificates.push(original.clone());
        assert!(policy.validate().is_err());
        policy.certificates.pop();
        policy.certificates[0].sha256 = "0".repeat(64);
        assert!(policy.validate().is_err());
        policy.certificates[0] = original;
        policy.certificates[0].der = "A".repeat(2 * MAX_DER);
        assert!(policy.validate().is_err());
        policy.certificates.clear();
        assert!(policy.validate().is_err());
        Ok(())
    }
}
