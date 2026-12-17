//! Exercise the EULA CLI and optional standalone package checks.
use anyhow::{Result, ensure};
use serde_json::{Value, json};
use std::{
    fs,
    io::Write,
    path::Path,
    process::{Command, Stdio},
};

fn cli(root: &Path, args: &[&str], input: &str) -> Result<Value> {
    let mut child = Command::new(env!("CARGO_BIN_EXE_rsi"))
        .current_dir(root)
        .env_remove("RSI_SIGN_THUMBPRINT")
        .env_remove("RSI_TIMESTAMP_URL")
        .env("TMP", root)
        .env("TEMP", root)
        .args(["--json", args[0], "."])
        .args(&args[1..])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    child.stdin.take().unwrap().write_all(input.as_bytes())?;
    let out = child.wait_with_output()?;
    ensure!(
        out.status.success(),
        "{args:?} failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    Ok(serde_json::from_slice(&out.stdout)?)
}

#[test]
fn optional_standard_import_edit_and_remove() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    let original = cli(root, &["init"], "")?;
    assert_eq!(cli(root, &["eula"], "")?, Value::Null);
    let step = cli(root, &["eula", "--standard"], "")?;
    assert_eq!(step["kind"], "license");
    assert_eq!(
        step["body"],
        include_str!("../templates/eula.ko.txt")
            .trim_end()
            .replace("\r\n", "\n")
    );
    assert_eq!(cli(root, &["get", "/steps/1"], "")?, step);
    cli(root, &["set", "/steps/1/title", "-"], r#""내 약관""#)?;
    cli(root, &["set", "/steps/1/next", "-"], r#""동의하고 계속""#)?;
    fs::write(
        root.join("이용 약관.txt"),
        "\u{feff}  문단 1\r\n<문단 2> & {name}\r",
    )?;
    let imported = cli(root, &["eula", "--file", "이용 약관.txt"], "")?;
    assert_eq!(imported["body"], "  문단 1\n<문단 2> & {name}\n");
    assert_eq!(imported["title"], "내 약관");
    assert_eq!(imported["next"], "동의하고 계속");
    fs::remove_file(root.join("이용 약관.txt"))?;
    assert_eq!(cli(root, &["eula"], "")?, imported);
    let edited = cli(root, &["set", "/steps/1/body", "-"], r#""새 본문""#)?;
    assert_eq!(edited["steps"][1]["body"], "새 본문");
    assert_eq!(cli(root, &["eula", "--remove"], "")?, Value::Null);
    assert_eq!(
        cli(root, &["get", "/steps"], "")?,
        original["project"]["steps"]
    );
    Ok(())
}

#[test]
fn normalize_legacy_order_only_during_authoring() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    let mut p = cli(root, &["init", "--language", "en"], "")?["project"].take();
    let step = cli(root, &["eula", "--standard"], "")?;
    assert_eq!(
        step["body"],
        include_str!("../templates/eula.en.txt")
            .trim_end()
            .replace("\r\n", "\n")
    );
    let path = root.join("installer.json");
    p["steps"].as_array_mut().unwrap().insert(3, step.clone());
    let raw = serde_json::to_vec(&p)?;
    fs::write(&path, &raw)?;
    assert_eq!(cli(root, &["get", "/steps/1"], "")?, step);
    assert_eq!(fs::read(&path)?, raw);
    let saved = cli(root, &["set", "/steps", "-"], &p["steps"].to_string())?;
    assert_eq!(saved["steps"][1], step);
    assert_eq!(serde_json::from_slice::<Value>(&fs::read(&path)?)?, saved);
    let steps = p["steps"].as_array_mut().unwrap();
    steps.remove(0);
    let next = cli(root, &["apply"], &json!({"steps":steps}).to_string())?;
    assert_eq!(next["steps"][0], step);
    steps.remove(2);
    assert_eq!(cli(root, &["eula", "--remove"], "")?, Value::Null);
    assert_eq!(cli(root, &["get", "/steps"], "")?, json!(steps));
    Ok(())
}

#[test]
fn invalid_input_never_overwrites_terms() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    cli(root, &["init"], "")?;
    let step = cli(root, &["eula", "--standard"], "")?;
    let path = root.join("installer.json");
    let raw = fs::read(&path)?;
    let file = root.join("terms.txt");
    for bytes in [
        b" \r\n".to_vec(),
        vec![0xff],
        b"bad\0text".to_vec(),
        vec![b'a'; 256 * 1024 + 1],
    ] {
        fs::write(&file, bytes)?;
        assert!(cli(root, &["eula", "--file", "terms.txt"], "").is_err());
    }
    assert!(cli(root, &["eula", "--standard", "--remove"], "").is_err());
    let mut p: Value = serde_json::from_slice(&raw)?;
    p["steps"].as_array_mut().unwrap().insert(3, step);
    let result = cli(root, &["apply"], &p.to_string());
    assert!(result.unwrap_err().to_string().contains("duplicate step"));
    assert!(cli(root, &["set", "/steps/1/body", "-"], r#""\u0000""#).is_err());
    assert_eq!(fs::read(&path)?, raw);
    Ok(())
}

#[test]
fn msi_does_not_silently_drop_a_required_agreement() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    cli(root, &["init", "--package-format", "msi"], "")?;
    let result = cli(root, &["eula", "--standard"], "");
    assert!(result.unwrap_err().to_string().contains("MSI"));
    assert_eq!(cli(root, &["eula"], "")?, Value::Null);
    Ok(())
}

#[cfg(windows)]
#[test]
#[ignore = "builds and runs a locally signed EXE to verify the consent gate"]
fn signed_exe_keeps_the_terms_and_denies_unattended_install_without_consent() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    let id = format!("eula-{}", uuid::Uuid::new_v4().simple());
    cli(root, &["init", "--id", &id], "")?;
    cli(root, &["set", "/register_uninstaller", "false"], "")?;
    let step = cli(root, &["eula", "--standard"], "")?;
    let pkg = cli(root, &["build"], "")?;
    assert_eq!(pkg["signature"]["self_signed"], true);
    let installer = pkg["output"].as_str().unwrap();
    let dir = root.join("installed");
    let run = |action: &str| {
        let mut cmd = Command::new(installer);
        cmd.current_dir(root)
            .env("TMP", root)
            .env("TEMP", root)
            .args([
                action,
                "--certificate-sha256",
                pkg["signature"]["certificate_sha256"].as_str().unwrap(),
            ]);
        if action != "verify" {
            cmd.args(["--silent", "--dir"]).arg(&dir);
        }
        cmd.output()
    };
    let verify = run("verify")?;
    assert!(verify.status.success());
    let verified: Value = serde_json::from_slice(&verify.stdout)?;
    assert_eq!(verified["project"]["steps"][0]["kind"], "welcome");
    assert_eq!(verified["project"]["steps"][1], step);
    let plan = run("plan")?;
    assert!(plan.status.success());
    assert_eq!(
        serde_json::from_slice::<Value>(&plan.stdout)?["requires_license"],
        true
    );
    let denied = run("install")?;
    assert!(!denied.status.success());
    assert!(String::from_utf8_lossy(&denied.stderr).contains("--accept-license"));
    assert!(!dir.try_exists()?);
    Ok(())
}
