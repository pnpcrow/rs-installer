//! Opt-in per-user transition from the standalone engine to paired installers.
#![cfg(windows)]

use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{
    env, fs, io,
    path::{Path, PathBuf},
    process::{Child, Command},
    thread,
    time::{Duration, Instant},
};
use windows_sys::Win32::System::ApplicationInstallationAndServicing::{
    INSTALLSTATE_DEFAULT, INSTALLSTATE_UNKNOWN, MsiQueryProductStateW,
};
use winreg::{RegKey, enums::HKEY_CURRENT_USER};

fn cli(root: &Path, action: &str, path: &Path) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_rsi"));
    cmd.env_remove("RSI_SIGN_THUMBPRINT")
        .env_remove("RSI_TIMESTAMP_URL")
        .env("LOCALAPPDATA", root)
        .env("TEMP", root)
        .env("TMP", root)
        .args(["--json", action])
        .arg(path);
    cmd
}

fn run(command: &mut Command) -> Result<Value> {
    let output = command.output()?;
    ensure!(
        output.status.success(),
        "fixture failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    Ok(serde_json::from_slice(&output.stdout)?)
}

fn product_state(code: &str) -> i32 {
    let wide: Vec<_> = code.encode_utf16().chain([0]).collect();
    // SAFETY: wide holds a NUL-terminated product code throughout this query.
    unsafe { MsiQueryProductStateW(wide.as_ptr()) }
}

fn absent(key: &str) -> bool {
    RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey(key)
        .is_err_and(|e| e.kind() == io::ErrorKind::NotFound)
}

struct Fixture<'a> {
    root: &'a Path,
    legacy: &'a Path,
    msi: &'a Path,
    code: &'a str,
    key: &'a str,
    dir: &'a Path,
}

impl Drop for Fixture<'_> {
    fn drop(&mut self) {
        if product_state(self.code) == INSTALLSTATE_DEFAULT {
            let _ = cli(self.root, "uninstall", self.msi)
                .arg("--silent")
                .output();
            if product_state(self.code) == INSTALLSTATE_DEFAULT {
                let _ = Command::new(
                    PathBuf::from(env::var_os("SystemRoot").unwrap()).join(r"System32\msiexec.exe"),
                )
                .args(["/x", self.code, "/qn", "/norestart"])
                .output();
            }
        }
        if !absent(self.key) {
            let _ = cli(self.root, "uninstall", self.legacy)
                .args(["--silent", "--dir"])
                .arg(self.dir)
                .output();
        }
        if product_state(self.code) != INSTALLSTATE_UNKNOWN || !absent(self.key) {
            eprintln!("fixture cleanup failed for {}", self.code);
        }
    }
}

struct Held(Child);
impl Drop for Held {
    fn drop(&mut self) {
        // Only the fixture child we own may be stopped on a failed assertion.
        if !matches!(self.0.try_wait(), Ok(Some(_))) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
}

fn wait_for(path: &Path) -> Result<()> {
    let start = Instant::now();
    while !path.try_exists()? {
        ensure!(start.elapsed().as_secs() < 10, "fixture did not signal");
        thread::sleep(Duration::from_millis(30));
    }
    Ok(())
}

#[test]
#[ignore = "installs and removes a unique per-user fixture and restarts its headless app"]
fn standalone_to_managed_autoupdate_and_registration_failure() -> Result<()> {
    let scratch = tempfile::tempdir()?;
    let root = scratch.path();
    let dir = root.join("설치 위치");
    let id = format!("RsiTransition{}", uuid::Uuid::new_v4().simple());
    let key = format!(r"Software\Microsoft\Windows\CurrentVersion\Uninstall\RSI-{id}");
    let author = |action| cli(root, action, root);
    let mut project = run(author("init").args(["--id", &id, "--name", &id]))?["project"].take();
    project["register_uninstaller"] = json!(true);
    project["settings"] = json!({"files":["prefs.ini"]});
    project["autoupdate"] = json!({
        "executable":"app.exe","args":["--updated"],"force_close":true,"timeout_secs":1
    });
    let prepare = |version: &str, mut project: Value| -> Result<()> {
        project["app"]["version"] = json!(version);
        fs::write(root.join("installer.json"), serde_json::to_vec(&project)?)?;
        fs::write(root.join("payload/prefs.ini"), version)?;
        let status = Command::new(env::var_os("RUSTC").unwrap_or_else(|| "rustc".into()))
            .env("RSI_FIXTURE_EVENTS", root)
            .env("RSI_FIXTURE_RELEASE", version)
            .arg("--edition=2024")
            .arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/autoupdate_app.rs"))
            .arg("-o")
            .arg(root.join("payload/app.exe"))
            .status()?;
        ensure!(status.success(), "fixture compilation failed");
        Ok(())
    };
    prepare("1.0.0", project.clone())?;
    let single = run(&mut author("build"))?;
    let legacy = Path::new(
        single["output"]
            .as_str()
            .context("missing standalone EXE")?,
    );
    prepare("2.0.0", project)?;
    fs::write(
        root.join("hooks.js"),
        r#"function migrateSettings(ctx) {
            writeFile("prefs.ini", ctx.settings["prefs.ini"] + "|" + ctx.app.version);
        }"#,
    )?;
    let pair = run(author("build").arg("--both"))?;
    let msi = Path::new(pair["msi"]["output"].as_str().context("missing MSI")?);
    let exe = Path::new(
        pair["exe"]["output"]
            .as_str()
            .context("missing paired EXE")?,
    );
    let code = pair["msi"]["product_code"]
        .as_str()
        .context("missing product")?;
    ensure!(product_state(code) == INSTALLSTATE_UNKNOWN && absent(&key));
    let _cleanup = Fixture {
        root,
        legacy,
        msi,
        code,
        key: &key,
        dir: &dir,
    };

    run(cli(root, "install", legacy)
        .args(["--silent", "--dir"])
        .arg(&dir))?;
    let prefs = dir.join("prefs.ini");
    let receipt = dir.join(".rsi-receipt.json");
    fs::write(&prefs, "personal")?;
    let maintenance = root.join("RSInstaller/maintenance");
    assert!(!absent(&key) && fs::read_dir(&maintenance)?.count() == 1);
    let mut held = Held(Command::new(dir.join("app.exe")).arg("--hold").spawn()?);
    wait_for(&root.join(format!("{}.ready", held.0.id())))?;
    let plan = run(cli(root, "plan", msi).arg("--autoupdate"))?;
    assert_eq!(plan["action"], "update");
    assert_eq!(plan["directory"], json!(dir));
    let updated = run(cli(root, "install", msi).args(["--autoupdate", "--silent"]))?;
    assert_eq!(updated["action"], "update");
    assert_eq!(updated["autoupdate"]["closed_pids"], json!([held.0.id()]));
    assert!(held.0.try_wait()?.is_some());
    let pid = updated["autoupdate"]["pid"]
        .as_u64()
        .context("no restart PID")?;
    let launched = root.join(format!("{pid}.launch"));
    wait_for(&launched)?;
    let record = fs::read_to_string(&launched)?;
    assert_eq!(record.lines().next(), Some("2.0.0"));
    assert_eq!(record.lines().last(), Some("--updated"));
    assert_eq!(fs::read_to_string(&prefs)?, "personal|2.0.0");
    assert_eq!(product_state(code), INSTALLSTATE_DEFAULT);
    assert!(absent(&key) && fs::read_dir(&maintenance)?.count() == 0);
    assert_eq!(run(&mut cli(root, "plan", exe))?["action"], "repair");

    // A regular MSI reinstall must also stop an active app. Only the
    // automatic update above should have launched the new executable.
    let mut active = Held(Command::new(dir.join("app.exe")).arg("--hold").spawn()?);
    wait_for(&root.join(format!("{}.ready", active.0.id())))?;
    let result = run(cli(root, "install", msi).args(["--silent", "--mode", "reinstall"]))?;
    assert_eq!(result["action"], "reinstall");
    assert!(result["autoupdate"].is_null());
    assert!(active.0.try_wait()?.is_some());
    assert_eq!(fs::read_to_string(&prefs)?, "personal|2.0.0");

    // Make this fixture's receipt stale. The engine stages an update, but
    // Windows Installer already owns 2.0.0 and must reject that operation.
    // Restore the real receipt before assertions and before product cleanup.
    let original = fs::read(&receipt)?;
    let mut stale: Value = serde_json::from_slice(&original)?;
    stale["project"]["app"]["version"] = json!("1.0.0");
    let stale = serde_json::to_vec(&stale)?;
    fs::write(&receipt, &stale)?;
    let attempt = cli(root, "install", exe).arg("--silent").output();
    let reverted = fs::read(&receipt);
    fs::write(&receipt, original)?;
    let attempt = attempt?;
    let log = String::from_utf8_lossy(&attempt.stderr);
    assert!(
        !attempt.status.success() && log.contains(r#""percent":99"#),
        "{log}"
    );
    assert_eq!(reverted?, stale);
    assert_eq!(fs::read_to_string(&prefs)?, "personal|2.0.0");
    assert_eq!(product_state(code), INSTALLSTATE_DEFAULT);
    assert_eq!(run(&mut cli(root, "audit", &dir))?["healthy"], true);
    fs::remove_file(dir.join("app.exe"))?;
    run(cli(root, "repair", exe).arg("--silent"))?;
    assert!(dir.join("app.exe").is_file());
    run(cli(root, "uninstall", msi).arg("--silent"))?;
    assert!(absent(&key) && !receipt.exists() && !dir.join("app.exe").exists());
    assert_eq!(product_state(code), INSTALLSTATE_UNKNOWN);
    assert_eq!(fs::read_to_string(&prefs)?, "personal|2.0.0");
    let mut launches = Vec::new();
    for entry in fs::read_dir(root)? {
        let path = entry?.path();
        if path.extension().is_some_and(|ext| ext == "launch") {
            launches.push(path);
        }
    }
    assert_eq!(launches, [launched]);
    Ok(())
}
