//! Exercise the public authoring CLI and the actual signed, standalone installers.
#![cfg(windows)]

use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

fn command(exe: &Path, scratch: &Path) -> Command {
    let mut command = Command::new(exe);
    // Never sign a fixture with a configured release identity.
    command
        .env_remove("RSI_SIGN_THUMBPRINT")
        .env_remove("RSI_TIMESTAMP_URL")
        .env("TMP", scratch)
        .env("TEMP", scratch)
        .current_dir(scratch);
    command
}

fn author(root: &Path, action: &str) -> Command {
    let mut cmd = command(Path::new(env!("CARGO_BIN_EXE_rsi")), root);
    cmd.arg(action).arg(root);
    cmd
}

fn invoke(cmd: &mut Command, input: &str) -> Result<Value> {
    let mut child = cmd
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    child.stdin.take().unwrap().write_all(input.as_bytes())?;
    let out = child.wait_with_output()?;
    ensure!(
        out.status.success(),
        "{cmd:?} failed ({}): {}",
        out.status,
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice(&out.stdout).with_context(|| format!("expected JSON from {cmd:?}"))
}

#[test]
fn invalid_edits_leave_project_unchanged() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    invoke(&mut author(root, "init"), "")?;
    let manifest = root.join("installer.json");
    let original = fs::read(&manifest)?;
    let script = fs::read(root.join("hooks.js"))?;

    let invalid = invoke(author(root, "set").args(["/app/version", "-"]), r#""bad""#);
    assert!(invalid.unwrap_err().to_string().contains("SemVer"));
    let cycle = json!({"modules": [
        {"id":"one","name":"First","kind":"local","path":"payload","depends":["two"]},
        {"id":"two","name":"Second","kind":"local","path":"payload","depends":["one"]}
    ]});
    let failure = invoke(&mut author(root, "apply"), &cycle.to_string()).unwrap_err();
    assert!(failure.to_string().contains("circular dependency"));
    assert!(invoke(author(root, "script").arg("--write"), "function (").is_err());
    assert_eq!(fs::read(&manifest)?, original);
    assert_eq!(fs::read(root.join("hooks.js"))?, script);

    fs::write(&manifest, r#"{"format":1,"app":"#)?;
    assert!(invoke(&mut author(root, "validate"), "").is_err());
    fs::write(&manifest, original)?;
    assert_eq!(invoke(&mut author(root, "validate"), "")?["valid"], true);
    Ok(())
}

fn build(root: &Path) -> Result<(PathBuf, String)> {
    let report = invoke(&mut author(root, "build"), "")?;
    let exe = report["output"]
        .as_str()
        .context("missing installer path")?;
    assert_eq!(report["signature"]["trusted"], false);
    let pin = report["signature"]["certificate_sha256"]
        .as_str()
        .context("missing signing identity")?;
    assert_eq!(pin.len(), 64);
    Ok((PathBuf::from(exe), pin.to_owned()))
}

#[test]
fn signed_upgrade_rolls_back_on_collision_and_protects_user_files() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    let dir = root.join("설치 위치");
    let setup = |exe: &Path, action: &str| {
        let mut cmd = command(exe, root);
        cmd.args([action, "--silent", "--dir"]).arg(&dir);
        cmd
    };
    invoke(&mut author(root, "init"), "")?;
    let patch = json!({
        "register_uninstaller": false,
        "theme": {"accent": "#128C75"},
        "steps": [
            {"kind":"license","title":"사용권","body":"테스트용 약관"},
            {"kind":"install","title":"설치"},
            {"kind":"finish","title":"완료"}
        ]
    });
    let updated = invoke(&mut author(root, "apply"), &patch.to_string())?;
    assert_eq!(updated["theme"]["accent"], "#128C75");
    let hooks = r#"
        const prepared = [];
        function afterModule(ctx) { prepared.push(ctx.module); }
        function afterInstall(ctx) {
            writeFile("meta/status.txt", [ctx.app.version, ctx.upgrading, ...prepared].join("/"));
        }
    "#;
    invoke(author(root, "script").arg("--write"), hooks)?;
    fs::write(root.join("payload/README.txt"), "first release")?;
    let (v1, pin) = build(root)?;
    let trust = invoke(command(&v1, root).args(["verify", "--require-trusted"]), "").unwrap_err();
    assert!(trust.to_string().contains("untrusted signing certificate"));
    let missing = invoke(&mut setup(&v1, "install"), "").unwrap_err();
    assert!(missing.to_string().contains("--accept-license"));
    assert!(!dir.exists());
    invoke(
        setup(&v1, "install").args(["--accept-license", "--certificate-sha256", &pin]),
        "",
    )?;
    let readme = dir.join("README.txt");
    let status = dir.join("meta/status.txt");
    let receipt = dir.join(".rsi-receipt.json");
    let original_receipt = fs::read(&receipt)?;
    assert_eq!(fs::read_to_string(&status)?, "1.0.0/false/core");

    invoke(
        author(root, "set").args(["/app/version", "-"]),
        r#""1.1.0""#,
    )?;
    fs::write(root.join("payload/README.txt"), "second release")?;
    fs::write(root.join("payload/z-extra.txt"), "new payload")?;
    let (v2, next_pin) = build(root)?;
    assert_eq!(next_pin, pin, "the project signing key should be reused");

    // The last name in commit order collides after the previous files have moved.
    let extra = dir.join("z-extra.txt");
    fs::write(&extra, "untracked")?;
    let mut upgrade = setup(&v2, "install");
    upgrade.arg("--accept-license");
    let conflict = invoke(&mut upgrade, "").unwrap_err();
    assert!(conflict.to_string().contains("z-extra.txt"));
    assert_eq!(fs::read(&receipt)?, original_receipt);
    assert_eq!(fs::read_to_string(&readme)?, "first release");
    assert_eq!(fs::read_to_string(&status)?, "1.0.0/false/core");
    assert_eq!(fs::read_to_string(&extra)?, "untracked");

    let user_file = dir.join("notes.txt");
    fs::rename(&extra, &user_file)?;
    invoke(&mut upgrade, "")?;
    assert_eq!(fs::read_to_string(&extra)?, "new payload");
    assert_eq!(fs::read_to_string(&status)?, "1.1.0/true/core");
    let downgrade = invoke(setup(&v1, "install").arg("--accept-license"), "").unwrap_err();
    assert!(downgrade.to_string().contains("downgrade blocked"));
    assert_eq!(fs::read_to_string(&readme)?, "second release");

    fs::write(&readme, "local edits")?;
    let removed = invoke(&mut setup(&v2, "uninstall"), "")?;
    assert_eq!(removed["preserved"], json!(["README.txt"]));
    assert_eq!(fs::read_to_string(&readme)?, "local edits");
    assert_eq!(fs::read_to_string(&user_file)?, "untracked");
    assert!(!status.exists() && !extra.exists() && !receipt.exists());
    Ok(())
}
