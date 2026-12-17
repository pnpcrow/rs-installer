//! Opt-in: cargo test --locked --test msi_lifecycle -- --ignored --nocapture
//! Installs only a uniquely named per-user fixture. Run without elevation.
#![cfg(windows)]

use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Command,
};
use uuid::Uuid;
use windows_sys::Win32::System::ApplicationInstallationAndServicing::{
    INSTALLSTATE_DEFAULT, INSTALLSTATE_UNKNOWN, MsiQueryProductStateW,
};
use winreg::{RegKey, enums::HKEY_CURRENT_USER};

fn rsi(action: &str, path: &Path) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_rsi"));
    cmd.env_remove("RSI_SIGN_THUMBPRINT")
        .env_remove("RSI_TIMESTAMP_URL")
        .args(["--json", action])
        .arg(path);
    cmd
}

fn invoke(cmd: &mut Command) -> Result<Value> {
    let output = cmd.output()?;
    // Keep local paths, signing identities and the environment out of test logs.
    let action = cmd.get_args().nth(1).unwrap_or_default();
    if !output.status.success() {
        let detail = String::from_utf8_lossy(&output.stderr);
        let code = detail
            .split_once("msiexec ")
            .and_then(|(_, rest)| rest.split_once(')')?.0.parse::<u32>().ok());
        anyhow::bail!(
            "rsi {action:?} failed ({}, msiexec {code:?})",
            output.status
        );
    }
    Ok(serde_json::from_slice(&output.stdout)?)
}

fn product_state(code: &str) -> i32 {
    let wide: Vec<_> = code.encode_utf16().chain(Some(0)).collect();
    // SAFETY: wide is a NUL-terminated ProductCode valid throughout this query.
    unsafe { MsiQueryProductStateW(wide.as_ptr()) }
}

struct Package {
    path: PathBuf,
    code: String,
    family: String,
    pin: String,
}

impl Package {
    fn build(root: &Path) -> Result<Self> {
        let result = invoke(&mut rsi("build", root))?;
        ensure!(result["scope"] == "user" && result["package_format"] == "msi");
        let path = PathBuf::from(result["output"].as_str().context("missing MSI")?);
        ensure!(path.parent() == Some(root.join("dist").as_path()));
        let code = result["product_code"].as_str().context("no ProductCode")?;
        let family = result["upgrade_code"].as_str().context("no UpgradeCode")?;
        let pin = result["signature"]["certificate_sha256"]
            .as_str()
            .context("no certificate")?;
        // Arm cleanup only after establishing that this product is new.
        ensure!(
            product_state(code) == INSTALLSTATE_UNKNOWN,
            "ProductCode already registered"
        );
        Ok(Self {
            path,
            code: code.into(),
            family: family.into(),
            pin: pin.into(),
        })
    }

    fn command(&self, verb: &str) -> Command {
        let mut cmd = rsi(verb, &self.path);
        cmd.args(["--silent", "--certificate-sha256", &self.pin]);
        cmd
    }

    fn install(&self, modules: Option<&str>) -> Result<()> {
        let mut cmd = self.command("install");
        if let Some(ids) = modules {
            cmd.args(["--modules", ids]);
        }
        invoke(&mut cmd)?;
        assert_eq!(product_state(&self.code), INSTALLSTATE_DEFAULT);
        Ok(())
    }
}

impl Drop for Package {
    fn drop(&mut self) {
        // Both signed MSIs still exist if any assertion above the final uninstall fails.
        if product_state(&self.code) != INSTALLSTATE_UNKNOWN {
            let _ = self.command("uninstall").output();
            if product_state(&self.code) != INSTALLSTATE_UNKNOWN {
                eprintln!("MSI fixture cleanup failed for {}", self.code);
            }
        }
    }
}

#[test]
#[ignore = "installs and removes a real per-user Windows Installer product"]
fn signed_user_msi_lifecycle() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    let id = format!("RsiTest{}", Uuid::new_v4().simple());
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let key = format!(r"Software\{id}");
    let program_dir: String = hkcu
        .open_subkey(r"Software\Microsoft\Windows\CurrentVersion\Explorer\Shell Folders")?
        .get_value("Programs")?;
    let shortcut = Path::new(&program_dir).join(format!("{id}.lnk"));
    ensure!(
        hkcu.open_subkey(&key)
            .is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound)
    );
    ensure!(!shortcut.try_exists()?);
    let dir = PathBuf::from(env::var_os("LOCALAPPDATA").context("missing LOCALAPPDATA")?)
        .join("Programs")
        .join(&id);
    ensure!(
        dir.symlink_metadata()
            .is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound)
    );
    invoke(rsi("init", root).args([
        "--package-format",
        "msi",
        "--scope",
        "user",
        "--id",
        &id,
        "--name",
        &id,
    ]))?;
    fs::write(root.join("payload/README.txt"), "first release")?;
    fs::write(root.join("payload/obsolete.txt"), "only in v1")?;
    fs::write(root.join("extra.txt"), "optional file")?;
    let modules = json!([
        {"id":"core","name":"기본","required":true,"kind":"local","path":"payload"},
        {"id":"extra","name":"추가","selected":true,"kind":"local","path":"extra.txt","target":"extra.txt"}
    ]);
    invoke(rsi("set", root).arg("/modules").arg(modules.to_string()))?;
    let registry = json!([
        {"key":key,"name":"Version","value":"{version}"},
        {"key":key,"name":"Path","value":"{directory}"},
        {"key":key,"name":"Label","value":"#한글"}
    ]);
    invoke(rsi("set", root).arg("/registry").arg(registry.to_string()))?;
    let shortcuts = json!([{"location":"start_menu","name":id,"path":"README.txt"}]);
    invoke(
        rsi("set", root)
            .arg("/shortcuts")
            .arg(shortcuts.to_string()),
    )?;
    let first = Package::build(root)?;
    fs::write(root.join("payload/README.txt"), "second release")?;
    fs::remove_file(root.join("payload/obsolete.txt"))?;
    invoke(rsi("set", root).args(["/app/version", r#""2.0.0""#]))?;
    let second = Package::build(root)?;
    assert!(first.pin == second.pin, "signing key changed");
    assert_eq!(first.family, second.family);
    assert_ne!(first.code, second.code);

    let readme = dir.join("README.txt");
    let obsolete = dir.join("obsolete.txt");
    let extra = dir.join("extra.txt");
    // Explicit selection must override a default-on feature, including in maintenance mode.
    first.install(Some("core")).context("first installation")?;
    let read = |name: &str| hkcu.open_subkey(&key)?.get_value::<String, _>(name);
    assert_eq!(read("Version")?, "1.0.0");
    assert_eq!(PathBuf::from(read("Path")?), dir);
    assert_eq!(read("Label")?, "#한글");
    assert!(shortcut.is_file());
    assert_eq!(fs::read_to_string(&readme)?, "first release");
    assert!(obsolete.is_file() && !extra.try_exists()?);
    first
        .install(Some("extra"))
        .context("add optional feature")?;
    assert_eq!(fs::read_to_string(&extra)?, "optional file");
    fs::remove_file(&readme)?;
    fs::write(&extra, "damaged")?;
    invoke(&mut first.command("repair"))?;
    assert_eq!(fs::read_to_string(&readme)?, "first release");
    assert_eq!(fs::read_to_string(&extra)?, "optional file");
    first
        .install(Some("core"))
        .context("remove optional feature")?;
    assert!(readme.is_file() && !extra.try_exists()?);

    // No explicit selection on upgrade: migrate the user's previous deselection.
    second.install(None).context("major upgrade")?;
    assert_eq!(read("Version")?, "2.0.0");
    assert!(shortcut.is_file());
    assert_eq!(product_state(&first.code), INSTALLSTATE_UNKNOWN);
    assert_eq!(fs::read_to_string(&readme)?, "second release");
    assert!(!obsolete.try_exists()? && !extra.try_exists()?);
    let downgrade = first.command("install").output()?;
    assert!(!downgrade.status.success(), "downgrade was accepted");
    let error: Value = serde_json::from_slice(&downgrade.stderr)?;
    assert!(
        error["error"]
            .as_str()
            .is_some_and(|msg| msg.contains("msiexec 1603") || msg.contains("downgrade"))
    );
    assert_eq!(product_state(&first.code), INSTALLSTATE_UNKNOWN);
    assert_eq!(product_state(&second.code), INSTALLSTATE_DEFAULT);
    assert_eq!(fs::read_to_string(&readme)?, "second release");
    invoke(&mut second.command("uninstall"))?;
    assert_eq!(product_state(&second.code), INSTALLSTATE_UNKNOWN);
    assert!(!dir.try_exists()?, "fixture directory survived uninstall");
    assert!(!shortcut.try_exists()?);
    assert!(read("Version").is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound));
    Ok(())
}
