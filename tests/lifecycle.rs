//! Exercise the public authoring CLI and the actual signed, standalone installers.
#![cfg(windows)]

use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
#[path = "support/registry.rs"]
mod registry;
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
fn standalone_registry_ownership_survives_maintenance_and_failed_update() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    let dir = root.join("app");
    let registry = registry::Registry::new()?;
    let key = &registry.key;
    let id = format!("RsiReg{}", uuid::Uuid::new_v4().simple());
    invoke(author(root, "init").args(["--id", &id]), "")?;
    let patch = json!({"register_uninstaller":false, "registry":registry.entries()});
    invoke(&mut author(root, "apply"), &patch.to_string())?;
    let (one, _) = build(root)?;
    invoke(
        author(root, "set").args(["/app/version", "-"]),
        r#""2.0.0""#,
    )?;
    let (two, _) = build(root)?;
    let run = |exe: &Path, action: &str, args: &[&str]| {
        invoke(
            command(exe, root)
                .args([action, "--silent", "--dir"])
                .arg(&dir)
                .args(args),
            "",
        )
    };
    let receipt = dir.join(".rsi-receipt.json");
    run(&one, "install", &[])?;
    registry.assert_values(Some("1.0.0"))?;
    let installed = fs::read(&receipt)?;
    let record: Value = serde_json::from_slice(&installed)?;
    assert_eq!(record["project"]["registry"].as_array().unwrap().len(), 1);
    assert_eq!(record["project"]["registry"][0]["name"], "Build");
    assert_eq!(record["external_registry"][0]["name"], "DisplayName");
    key.set_value("DisplayName", &"private edit")?;
    run(&one, "install", &["--mode", "repair"])?;
    let error = run(&two, "install", &[]).unwrap_err().to_string();
    assert!(error.contains("기존 레지스트리 값"));
    assert!(error.contains("DisplayName") && !error.contains("private edit"));
    assert_eq!(fs::read(&receipt)?, installed);
    assert_eq!(key.get_value::<String, _>("DisplayName")?, "private edit");
    assert_eq!(key.get_value::<String, _>("Build")?, "1.0.0");
    key.set_value("DisplayName", &"Overlay")?;
    run(&two, "install", &[])?;
    registry.assert_values(Some("2.0.0"))?;
    run(
        &one,
        "install",
        &["--mode", "rollback", "--accept-rollback"],
    )?;
    run(&one, "install", &["--mode", "reinstall"])?;
    registry.assert_values(Some("1.0.0"))?;
    run(&one, "uninstall", &[])?;
    registry.assert_values(None)?;

    // A missing external default becomes ours only if we actually recreate it.
    run(&one, "install", &[])?;
    key.delete_value("DisplayName")?;
    run(&one, "install", &["--mode", "repair"])?;
    registry.assert_values(Some("1.0.0"))?;
    run(&one, "uninstall", &[])?;
    assert_eq!(key.query_info()?.values, 0);
    Ok(())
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

#[test]
fn missing_only_repair_reinstall_migration_and_acknowledged_rollback() -> Result<()> {
    let scratch = tempfile::tempdir()?;
    let root = scratch.path();
    let dir = root.join("custom");
    let id = format!("rsi.test.{}", uuid::Uuid::new_v4().simple());
    invoke(author(root, "init").args(["--id", &id]), "")?;
    let patch = json!({
        "register_uninstaller":false,
        "settings":{"files":["settings.json","prefs.ini"]},
        "modules":[{"id":"core","name":"App","required":true,"kind":"local","path":"payload"},
            {"id":"addon","name":"Addon","kind":"local","path":"add.txt","selected":false}]
    });
    fs::write(root.join("add.txt"), "extra")?;
    invoke(&mut author(root, "apply"), &patch.to_string())?;
    fs::write(root.join("payload/README.txt"), "version1")?;
    fs::write(root.join("payload/prefs.ini"), "default1")?;
    fs::write(root.join("payload/settings.json"), r#"{"theme":"light"}"#)?;
    fs::write(root.join("payload/obsolete.txt"), "v1 only")?;
    let (v1, _) = build(root)?;
    let call = |exe: &Path, action: &str, args: &[&str]| {
        invoke(
            command(exe, root)
                .args([action, "--silent", "--dir"])
                .arg(&dir)
                .args(args),
            "",
        )
    };
    let plan = |exe: &Path| call(exe, "plan", &[]);
    assert_eq!(plan(&v1)?["detection"]["choices"], json!(["install"]));
    assert!(call(&v1, "install", &["--mode", "reinstall"]).is_err());
    assert!(!dir.exists());
    assert_eq!(
        call(&v1, "install", &["--modules", "addon"])?["action"],
        "install"
    );
    assert_eq!(
        plan(&v1)?["detection"]["choices"],
        json!(["repair", "reinstall"])
    );
    let settings = dir.join("settings.json");
    let prefs = dir.join("prefs.ini");
    let app = dir.join("README.txt");
    let extra = dir.join("add.txt");
    let unrelated = dir.join("user-notes.txt");
    let receipt = dir.join(".rsi-receipt.json");
    fs::write(&unrelated, "private")?;
    fs::write(&app, "edited")?;
    fs::write(&settings, r#"{"theme":"dark"}"#)?;
    fs::remove_file(&prefs)?;
    fs::remove_file(&extra)?;
    assert!(call(&v1, "install", &["--modules", "core"]).is_err());
    let repair = call(&v1, "install", &[])?;
    assert_eq!(repair["action"], "repair");
    assert_eq!(repair["installed_files"], 2);
    assert_eq!(fs::read_to_string(&extra)?, "extra");
    assert_eq!(fs::read_to_string(&prefs)?, "default1");
    assert_eq!(fs::read_to_string(&app)?, "edited");
    fs::write(&prefs, "custom")?;
    assert_eq!(
        call(&v1, "install", &["--mode", "reinstall"])?["action"],
        "reinstall"
    );
    assert_eq!(fs::read_to_string(&app)?, "version1");
    assert_eq!(fs::read_to_string(&settings)?, r#"{"theme":"dark"}"#);
    assert_eq!(fs::read_to_string(&prefs)?, "custom");
    let audit = invoke(&mut author(&dir, "audit"), "")?;
    assert_eq!(audit["healthy"], true);
    assert_eq!(
        audit["customized_settings"],
        json!(["prefs.ini", "settings.json"])
    );
    invoke(
        author(root, "set").args(["/app/version", "-"]),
        r#""2.0.0""#,
    )?;
    fs::write(root.join("payload/README.txt"), "version2")?;
    fs::remove_file(root.join("payload/obsolete.txt"))?;
    fs::write(root.join("payload/zz-new.txt"), "new")?;
    fs::write(root.join("payload/v2.ini"), "new setting")?;
    invoke(
        author(root, "set").args(["/settings/files", "-"]),
        r#"["settings.json","prefs.ini","v2.ini"]"#,
    )?;
    invoke(
        author(root, "script").arg("--write"),
        r#"
        function migrateSettings(ctx) {
            if(ctx.previousVersion !== "1.0.0" || !ctx.upgrading || ctx.operation !== "update") fail("wrong state");
            const previous=JSON.parse(ctx.settings["settings.json"]);
            if(ctx.variables.fail) writeFile("README.txt","unapproved");
            if(previous.palette != null) {
                if(ctx.settingsVersion !== "2.0.0") fail("wrong settings version after rollback");
                writeFile("v2.ini",ctx.settings["v2.ini"] + " migrated");
                return;
            }
            writeFile("settings.json",JSON.stringify({palette:previous.theme}));
        }"#,
    )?;
    let (v2, _) = build(root)?;
    assert_eq!(plan(&v2)?["action"], "update");
    assert_eq!(plan(&v2)?["detection"]["modules"], json!(["core", "addon"]));
    let original = fs::read(&receipt)?;
    let denied = call(&v2, "install", &["--var", "fail=1"]).unwrap_err();
    assert!(denied.to_string().contains("not a declared setting"));
    // A late failure must also restore the pre-migration settings.
    let collision = dir.join("zz-new.txt");
    fs::write(&collision, "not owned")?;
    assert!(call(&v2, "install", &[]).is_err());
    assert_eq!(fs::read(&receipt)?, original);
    assert_eq!(fs::read_to_string(&settings)?, r#"{"theme":"dark"}"#);
    fs::remove_file(&collision)?;
    let updated = call(&v2, "install", &[])?;
    assert_eq!(updated["action"], "update");
    assert_eq!(updated["migrated"], json!(["settings.json"]));
    assert_eq!(fs::read_to_string(&settings)?, r#"{"palette":"dark"}"#);
    assert_eq!(fs::read_to_string(&prefs)?, "custom");
    assert!(!dir.join("obsolete.txt").exists());
    assert!(extra.is_file());
    let down = plan(&v1)?;
    assert_eq!(down["action"], "rollback");
    assert_eq!(down["requires_rollback_consent"], true);
    assert!(
        down["detection"]["warning"]
            .as_str()
            .unwrap()
            .contains("마이그레이션")
    );
    for flags in [
        &[][..],
        &["--mode", "rollback"][..],
        &["--accept-rollback"][..],
    ] {
        assert!(call(&v1, "install", flags).is_err());
        assert_eq!(fs::read_to_string(&app)?, "version2");
    }
    fs::write(&app, "edited again")?;
    fs::write(dir.join("v2.ini"), "v2 user setting")?;
    let result = call(&v1, "install", &["--mode", "rollback", "--accept-rollback"])?;
    assert_eq!(result["action"], "rollback");
    assert_eq!(fs::read_to_string(&settings)?, r#"{"palette":"dark"}"#);
    assert_eq!(fs::read_to_string(&prefs)?, "custom");
    assert_eq!(fs::read_to_string(&app)?, "version1");
    assert!(dir.join("obsolete.txt").is_file());
    assert!(!collision.exists());
    assert_eq!(fs::read_to_string(&unrelated)?, "private");
    assert_eq!(fs::read_to_string(dir.join("v2.ini"))?, "v2 user setting");
    call(&v2, "install", &[])?;
    assert_eq!(fs::read_to_string(&settings)?, r#"{"palette":"dark"}"#);
    assert_eq!(
        fs::read_to_string(dir.join("v2.ini"))?,
        "v2 user setting migrated"
    );
    call(&v2, "uninstall", &[])?;
    assert!(settings.exists() && prefs.exists() && unrelated.exists());
    assert!(!app.exists() && !extra.exists() && !receipt.exists());
    Ok(())
}

#[test]
#[ignore = "registers and removes a temporary app under the current Windows user"]
fn registered_custom_folder_is_discovered_and_signer_checked() -> Result<()> {
    use winreg::{RegKey, enums::HKEY_CURRENT_USER};
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    let other = tempfile::tempdir()?;
    let id = format!("RSITest{}", uuid::Uuid::new_v4().simple());
    let key = format!(r"Software\Microsoft\Windows\CurrentVersion\Uninstall\RSI-{id}");
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    ensure!(
        hkcu.open_subkey(&key)
            .is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound)
    );
    let dir = root.join("사용자 폴더");
    for path in [root, other.path()] {
        invoke(author(path, "init").args(["--id", &id, "--name", &id]), "")?;
    }
    let (setup, _) = build(root)?;
    let (foreign, _) = build(other.path())?;
    struct Cleanup<'a>(&'a Path, &'a Path, &'a Path);
    impl Drop for Cleanup<'_> {
        fn drop(&mut self) {
            if self.2.join(".rsi-receipt.json").is_file() {
                let _ = command(self.0, self.1)
                    .args(["uninstall", "--silent", "--dir"])
                    .arg(self.2)
                    .output();
            }
        }
    }
    let _cleanup = Cleanup(&setup, root, &dir);
    invoke(
        command(&setup, root)
            .args(["install", "--silent", "--dir"])
            .arg(&dir),
        "",
    )?;
    let action = |exe: &Path, verb: &str| invoke(command(exe, root).args([verb, "--silent"]), "");
    let plan = action(&setup, "plan")?;
    assert_eq!(plan["directory"], json!(dir));
    assert_eq!(plan["action"], "repair");
    let alias = PathBuf::from(dir.to_string_lossy().to_ascii_uppercase()).join(".");
    let same = invoke(command(&setup, root).args(["plan", "--dir"]).arg(alias), "")?;
    assert_eq!(same["directory"], json!(dir));
    // A copied receipt must not allow --dir to override the registered path.
    let alternate = root.join("other-location");
    fs::create_dir(&alternate)?;
    fs::copy(
        dir.join(".rsi-receipt.json"),
        alternate.join(".rsi-receipt.json"),
    )?;
    for verb in ["plan", "install", "repair"] {
        let result = command(&setup, root)
            .args([verb, "--silent", "--dir"])
            .arg(&alternate)
            .output()?;
        assert!(!result.status.success());
        assert!(String::from_utf8_lossy(&result.stderr).contains("installed directory"));
    }
    assert!(!alternate.join("README.txt").try_exists()?);
    fs::remove_file(dir.join("README.txt"))?;
    for verb in ["plan", "install"] {
        assert!(action(&foreign, verb).is_err());
    }
    assert!(!dir.join("README.txt").try_exists()?);
    assert_eq!(action(&setup, "install")?["action"], "repair");
    assert!(dir.join("README.txt").is_file());
    action(&setup, "uninstall")?;
    assert!(!dir.try_exists()?);
    assert!(
        hkcu.open_subkey(&key)
            .is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound)
    );
    Ok(())
}
