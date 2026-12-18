//! Exercise the CLI, the signed manifests and real TLS handshakes on loopback.
#![cfg(windows)]

#[path = "support/https.rs"]
pub mod https;

use anyhow::{Context, Result, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use https::{HOST, Server, leaf};
use rcgen::{BasicConstraints, CertificateParams, CertifiedIssuer, IsCa, KeyPair};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{Cursor, Write},
    path::{Path, PathBuf},
    process::Command,
    sync::atomic::Ordering::SeqCst,
};
use zip::{ZipWriter, write::SimpleFileOptions};

const OTA: &[u8] = b"verified module";

fn issuer() -> Result<CertifiedIssuer<'static, KeyPair>> {
    let mut params = CertificateParams::default();
    params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    params
        .distinguished_name
        .push(rcgen::DnType::CommonName, "Test CA");
    Ok(CertifiedIssuer::self_signed(params, KeyPair::generate()?)?)
}

fn cli(action: &str, target: &Path) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_rsi"));
    cmd.env_remove("RSI_SIGN_THUMBPRINT")
        .env_remove("RSI_TIMESTAMP_URL")
        .env("NO_PROXY", HOST)
        .arg(action)
        .arg(target);
    cmd
}

fn run(cmd: &mut Command) -> Result<Value> {
    let result = cmd.output()?;
    ensure!(
        result.status.success(),
        "{cmd:?}: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    Ok(serde_json::from_slice(&result.stdout)?)
}

fn rejected(cmd: &mut Command) -> Result<String> {
    let result = cmd.output()?;
    ensure!(
        result.status.code() == Some(1),
        "expected rejection: {cmd:?}, {result:?}"
    );
    Ok(String::from_utf8(result.stderr)?)
}

fn digest(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

fn project(base: &Path, url: String) -> Result<PathBuf> {
    let root = base.join("project");
    let id = format!("RsiTls{}", uuid::Uuid::new_v4().simple());
    let mut config = run(cli("init", &root).args(["--id", &id, "--name", &id]))?["project"].take();
    config["register_uninstaller"] = false.into();
    config["modules"] = json!([{
        "id":"ota","kind":"download","name":"OTA","url":url,"sha256":digest(OTA),"target":"ota.txt"
    }]);
    fs::write(root.join("installer.json"), serde_json::to_vec(&config)?)?;
    Ok(root)
}

fn embed(root: &Path, id: &str, mode: &str, bytes: impl AsRef<[u8]>) -> Result<()> {
    let file = root.join("authoring.cer");
    fs::write(&file, bytes)?;
    run(cli("tls", root).args([id, mode]).arg(&file))?;
    fs::remove_file(file)?;
    Ok(())
}

// Always force a new handshake, even when a prior request for the same content succeeded.
fn fetch(root: &Path) -> Command {
    let mut cmd = cli("prefetch", root);
    cmd.arg("--cache")
        .arg(root.join(uuid::Uuid::new_v4().to_string()));
    cmd
}

#[test]
fn module_trust_is_explicit_and_server_pins_match_the_exact_certificate() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let ca = issuer()?;
    let key = KeyPair::generate()?;
    let cert = leaf()?.signed_by(&key, &ca)?;
    let server = Server::start(&cert, &key, OTA)?;
    let root = project(temp.path(), format!("https://{}/ota", server.addr))?;
    let status = || run(cli("tls", &root).arg("ota"));
    let system = json!({"module":"ota","mode":"system","fingerprints":[]});
    assert_eq!(status()?, system);
    rejected(&mut fetch(&root))?;
    assert!(server.connections.load(SeqCst) > 0);
    let wrong = issuer()?;
    embed(&root, "ota", "--ca", wrong.pem())?;
    rejected(&mut fetch(&root))?;
    // Even a reissued leaf with the same issuer, hostname and public key is different.
    let mut replacement = leaf()?;
    replacement.serial_number = Some(42u64.into());
    let replacement = replacement.signed_by(&key, &ca)?;
    embed(&root, "ota", "--server", replacement.der())?;
    rejected(&mut fetch(&root))?;
    assert_eq!(server.requests.load(SeqCst), 0);

    embed(&root, "ota", "--server", cert.der())?;
    assert_eq!(
        status()?,
        json!({"module":"ota","mode":"server","fingerprints":[digest(cert.der())]})
    );
    run(&mut fetch(&root))?;
    embed(&root, "ota", "--ca", format!("{}{}", wrong.pem(), ca.pem()))?;
    assert_eq!(
        status()?,
        json!({"module":"ota","mode":"ca","fingerprints":[digest(wrong.der()),digest(ca.der())]})
    );
    run(&mut fetch(&root))?;
    assert_eq!(run(cli("tls", &root).args(["ota", "--remove"]))?, system);
    assert_eq!(status()?, system);
    assert!(
        run(cli("get", &root).arg("/modules/0"))?
            .get("tls")
            .is_none()
    );
    rejected(&mut fetch(&root))?;
    assert_eq!(server.requests.load(SeqCst), 2);
    Ok(())
}

#[test]
fn system_roots_are_optional_and_never_supplement_embedded_trust() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let ca = issuer()?;
    let key = KeyPair::generate()?;
    let cert = leaf()?.signed_by(&key, &ca)?;
    let server = Server::start(&cert, &key, OTA)?;
    let root = project(temp.path(), format!("https://{}/ota", server.addr))?;
    // Scope the native roots loader to the test process. Never install a
    // certificate on the host machine, even temporarily.
    let store = temp.path().join("roots.pem");
    fs::write(&store, ca.pem())?;
    let from_system = || {
        let mut cmd = fetch(&root);
        cmd.env_remove("SSL_CERT_DIR").env("SSL_CERT_FILE", &store);
        cmd
    };
    run(&mut from_system())?;
    embed(&root, "ota", "--ca", issuer()?.pem())?;
    assert!(rejected(&mut from_system())?.contains("HTTPS 서버 인증서 검증 실패"));
    let other = leaf()?.self_signed(&KeyPair::generate()?)?;
    embed(&root, "ota", "--server", other.pem())?;
    assert!(rejected(&mut from_system())?.contains("HTTPS 서버 인증서 검증 실패"));
    embed(
        &root,
        "ota",
        "--server",
        format!("{}{}", other.pem(), cert.pem()),
    )?;
    run(&mut from_system())?;
    run(cli("tls", &root).args(["ota", "--remove"]))?;
    run(&mut from_system())?;
    assert_eq!(server.requests.load(SeqCst), 3);
    Ok(())
}

#[test]
fn exact_self_signed_leaf_still_requires_correct_name_and_dates() -> Result<()> {
    let mut expired = leaf()?;
    expired.not_after = rcgen::date_time_ymd(2001, 1, 1);
    let wrong_host = CertificateParams::new(vec!["other.invalid".into()])?;
    for params in [wrong_host, expired] {
        let temp = tempfile::tempdir()?;
        let key = KeyPair::generate()?;
        let cert = params.self_signed(&key)?;
        let server = Server::start(&cert, &key, OTA)?;
        let root = project(temp.path(), format!("https://{}/ota", server.addr))?;
        embed(&root, "ota", "--server", cert.der())?;
        rejected(&mut fetch(&root))?;
        assert!(server.connections.load(SeqCst) > 0);
        assert_eq!(server.requests.load(SeqCst), 0);
    }
    Ok(())
}

#[test]
fn reject_plain_http_and_mixed_private_key_files_without_editing_the_project() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let ca = issuer()?;
    let key = KeyPair::generate()?;
    let server = Server::start(&leaf()?.signed_by(&key, &ca)?, &key, OTA)?;
    let plain = format!("http://{}/ota", server.addr);
    let root = project(temp.path(), plain.clone())?;
    let reject_http = || -> Result<()> {
        assert!(rejected(&mut cli("validate", &root))?.contains("HTTPS"));
        assert!(rejected(&mut fetch(&root))?.contains("HTTPS"));
        assert_eq!(server.connections.load(SeqCst), 0);
        Ok(())
    };
    reject_http()?;
    let file = temp.path().join("ca.pem");
    let import = || {
        let mut cmd = cli("tls", &root);
        cmd.args(["ota", "--ca"]).arg(&file);
        cmd
    };
    let manifest = root.join("installer.json");
    let original = fs::read(&manifest)?;
    fs::write(&file, ca.pem())?;
    rejected(&mut import())?;
    assert_eq!(fs::read(&manifest)?, original);
    run(cli("set", &root)
        .arg("/modules/0/url")
        .arg(json!(format!("https://{}/ota", server.addr)).to_string()))?;
    let original = fs::read(&manifest)?;
    let marker = "U0VDUkVUX0ZJWFQ=";
    fs::write(
        &file,
        format!(
            "{}-----BEGIN PRIVATE KEY-----\n{marker}\n-----END PRIVATE KEY-----\n",
            ca.pem()
        ),
    )?;
    assert!(!rejected(&mut import())?.contains(marker));
    assert_eq!(fs::read(&manifest)?, original);

    // Direct manifest edits must obey the same policy as CLI imports.
    embed(&root, "ota", "--ca", ca.pem())?;
    let mut config = run(&mut cli("get", &root))?;
    config["modules"][0]["url"] = plain.into();
    fs::write(&manifest, serde_json::to_vec(&config)?)?;
    reject_http()?;
    Ok(())
}

#[test]
fn trusted_server_cannot_redirect_to_another_origin_or_bypass_content_hash() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let key = KeyPair::generate()?;
    let cert = leaf()?.self_signed(&key)?;
    let origin = Server::start(&cert, &key, b"unexpected content")?;
    let other = Server::start(&cert, &key, OTA)?;
    let root = project(
        temp.path(),
        format!("https://{}/redirect/{}", origin.addr, other.addr),
    )?;
    embed(&root, "ota", "--server", cert.pem())?;
    rejected(&mut fetch(&root))?;
    assert!(origin.requests.load(SeqCst) > 0);
    assert_eq!(other.connections.load(SeqCst), 0);
    run(cli("set", &root)
        .arg("/modules/0/url")
        .arg(json!(format!("https://{}/ota", origin.addr)).to_string()))?;
    assert!(rejected(&mut fetch(&root))?.contains("SHA-256 mismatch"));
    Ok(())
}

#[test]
fn signed_installers_embed_public_certs_for_ota_and_source_build() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let ca = issuer()?;
    let key = KeyPair::generate()?;
    let ota = Server::start(&leaf()?.signed_by(&key, &ca)?, &key, OTA)?;
    let root = project(temp.path(), format!("https://{}/ota", ota.addr))?;
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    zip.start_file("main.rs", SimpleFileOptions::default())?;
    zip.write_all(b"fn main() {}")?;
    let source = zip.finish()?.into_inner();
    let key = KeyPair::generate()?;
    let cert = leaf()?.self_signed(&key)?;
    let build_server = Server::start(&cert, &key, &source)?;
    let mut config = run(&mut cli("get", &root))?;
    config["modules"].as_array_mut().unwrap().push(json!({
        "id":"tool","name":"Tool","kind":"build","url":format!("https://{}/source.zip",build_server.addr),
        "sha256":digest(&source),"commands":[["rustc","main.rs","-o","tool.exe"]],"output":"tool.exe","target":"tool.exe"
    }));
    fs::write(root.join("installer.json"), serde_json::to_vec(&config)?)?;
    embed(&root, "ota", "--ca", ca.pem())?;
    embed(&root, "tool", "--server", cert.der())?;
    let expected = |mode: &str, der: &[u8]| {
        json!({
            "mode":mode,"certificates":[{"der":STANDARD.encode(der),"sha256":digest(der)}]
        })
    };
    let anchor = expected("ca", ca.der());
    let pin = expected("server", cert.der());
    assert_eq!(run(cli("get", &root).arg("/modules/0/tls"))?, anchor);
    assert_eq!(run(cli("get", &root).arg("/modules/1/tls"))?, pin);

    // Exercise an online install without registering a Windows Installer product.
    let exe = run(&mut cli("build", &root))?;
    let package = Path::new(exe["output"].as_str().context("missing EXE")?);
    let dir = temp.path().join("app");
    run(cli("install", package)
        .args(["--silent", "--allow-build", "--dir"])
        .arg(&dir))?;
    assert_eq!(fs::read(dir.join("ota.txt"))?, OTA);
    assert!(fs::read(dir.join("tool.exe"))?.starts_with(b"MZ"));

    // A pre-0.9 receipt recording a retired HTTP loopback URL can still be
    // audited and uninstalled. The receipt itself grants no download trust.
    let path = dir.join(".rsi-receipt.json");
    let mut receipt: Value = serde_json::from_slice(&fs::read(&path)?)?;
    for entry in receipt["project"]["modules"].as_array_mut().unwrap() {
        assert!(entry.get("tls").is_none());
        entry["url"] = "http://127.0.0.1/legacy".into();
    }
    fs::write(path, serde_json::to_vec(&receipt)?)?;
    assert_eq!(run(&mut cli("audit", &dir))?["healthy"], true);
    run(cli("uninstall", package)
        .args(["--silent", "--dir"])
        .arg(&dir))?;
    assert!(!dir.exists());

    let pair = run(cli("build", &root).arg("--both"))?;
    for format in ["exe", "msi"] {
        let package = Path::new(
            pair[format]["output"]
                .as_str()
                .context("missing installer")?,
        );
        let info = run(&mut cli("verify", package))?;
        assert!(info["signature"]["certificate_sha256"].is_string());
        assert_eq!(info["project"]["modules"][0]["tls"], anchor);
        assert_eq!(info["project"]["modules"][1]["tls"], pin);
        let cache = temp.path().join(format);
        run(cli("prefetch", package).arg("--cache").arg(&cache))?;
        assert_eq!(fs::read(cache.join(digest(OTA)))?, OTA);
        assert_eq!(fs::read(cache.join(digest(&source)))?, source);
    }
    assert_eq!(ota.requests.load(SeqCst), 3);
    assert_eq!(build_server.requests.load(SeqCst), 3);
    Ok(())
}
