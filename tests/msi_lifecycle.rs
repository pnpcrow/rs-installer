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

#[path = "support/registry.rs"]
mod registry;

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
        Self::from_result(root, &result)
    }
    fn from_result(root: &Path, result: &Value) -> Result<Self> {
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

    fn install(&self, flags: &[&str], expected: &str) -> Result<Value> {
        let mut cmd = self.command("install");
        let result = invoke(cmd.args(flags))?;
        assert_eq!(result["action"], expected);
        assert_eq!(product_state(&self.code), INSTALLSTATE_DEFAULT);
        Ok(result)
    }

    fn plan(&self) -> Result<Value> {
        invoke(&mut rsi("plan", &self.path))
    }

    fn reject_move(&self, destination: &Path, mode: &str) -> Result<()> {
        for verb in ["plan", "install"] {
            let mut command = self.command(verb);
            command
                .args(["--mode", mode, "--accept-license", "--dir"])
                .arg(destination);
            if mode == "rollback" {
                command.arg("--accept-rollback");
            }
            let result = command.output()?;
            assert!(!result.status.success(), "accepted a new folder for {mode}");
            assert!(
                String::from_utf8_lossy(&result.stderr).contains("installed directory"),
                "expected a directory rejection for {verb} {mode}"
            );
        }
        assert!(!destination.try_exists()?);
        Ok(())
    }
}

fn msiexec() -> Command {
    let mut cmd = Command::new(
        PathBuf::from(env::var_os("SystemRoot").unwrap()).join(r"System32\msiexec.exe"),
    );
    cmd.args(["/qn", "/norestart"]);
    cmd
}

impl Drop for Package {
    fn drop(&mut self) {
        // Both signed MSIs still exist if any assertion above the final uninstall fails.
        if product_state(&self.code) != INSTALLSTATE_UNKNOWN {
            let _ = self.command("uninstall").output();
            if product_state(&self.code) == INSTALLSTATE_DEFAULT {
                let _ = msiexec().args(["/x", &self.code]).output();
            }
            if product_state(&self.code) != INSTALLSTATE_UNKNOWN {
                eprintln!("MSI fixture cleanup failed for {}", self.code);
            }
        }
    }
}

#[test]
#[ignore = "installs and removes a real per-user Windows Installer product"]
fn signed_user_msi_lifecycle() -> Result<()> {
    let _guard = MSI_TEST.lock().unwrap_or_else(|e| e.into_inner());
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
    fs::write(root.join("payload/settings.ini"), "default v1")?;
    invoke(rsi("set", root).args(["/settings/files", r#"["settings.ini"]"#]))?;
    fs::write(root.join("extra.txt"), "optional file")?;
    let modules = json!([
        {"id":"core","name":"기본","required":true,"kind":"local","path":"payload"},
        {"id":"extra","name":"추가","selected":true,"kind":"local","path":"extra.txt","target":"extra.txt"}
    ]);
    invoke(rsi("set", root).arg("/modules").arg(modules.to_string()))?;
    let registry = json!([
        {"key":key,"name":"Version","value":"{version}"},
        {"key":key,"name":"Path","value":"{directory}"},
        {"key":key,"name":"Label","value":"#한글"},
        {"key":key,"name":"Preference","value":"default","preserve":true}
    ]);
    invoke(rsi("set", root).arg("/registry").arg(registry.to_string()))?;
    let shortcuts = json!([{"location":"start_menu","name":id,"path":"README.txt"}]);
    invoke(
        rsi("set", root)
            .arg("/shortcuts")
            .arg(shortcuts.to_string()),
    )?;
    let manifest = root.join("installer.json");
    let mut project: Value = serde_json::from_slice(&fs::read(&manifest)?)?;
    project["localization"] = json!({
        "auto_detect":false,
        "translations":{
            "fr-CA":{"name":"Français (Canada)","base":"en","strings":{"module.core.name":"Fichiers requis"}},
            "en":{"name":"English","base":"en","strings":{"step.welcome.title":"Welcome"}}
        }
    });
    fs::write(&manifest, serde_json::to_vec(&project)?)?;
    let first = Package::build(root)?;
    let marker = format!(r"Software\RSInstaller\Products\{}", first.family);
    let saved_language = || {
        hkcu.open_subkey(&marker)?
            .get_value::<String, _>("WizardLanguage")
    };
    fs::write(root.join("payload/README.txt"), "second release")?;
    fs::write(root.join("payload/settings.ini"), "default v2")?;
    fs::remove_file(root.join("payload/obsolete.txt"))?;
    invoke(rsi("set", root).args(["/app/version", r#""2.0.0""#]))?;
    let second = Package::build(root)?;
    // Also exercise a predecessor that owns the same files and registry values
    // without declaring them as settings, as earlier MSI builders did.
    invoke(rsi("set", root).args(["/app/version", r#""0.9.0""#]))?;
    invoke(rsi("set", root).args(["/settings/files", "[]"]))?;
    invoke(rsi("set", root).args(["/registry/3/preserve", "false"]))?;
    let mut project: Value = serde_json::from_slice(&fs::read(&manifest)?)?;
    project.as_object_mut().unwrap().remove("localization");
    fs::write(&manifest, serde_json::to_vec(&project)?)?;
    let legacy = Package::build(root)?;
    let other = root.join("other-key");
    invoke(rsi("init", &other).args(["--package-format", "msi", "--id", &id, "--name", &id]))?;
    invoke(rsi("set", &other).args(["/app/version", r#""3.0.0""#]))?;
    let unrelated = Package::build(&other)?;
    assert!(first.pin != unrelated.pin);
    assert!(first.pin == second.pin, "signing key changed");
    assert_eq!(first.family, second.family);
    assert_ne!(first.code, second.code);

    let readme = dir.join("README.txt");
    let obsolete = dir.join("obsolete.txt");
    let extra = dir.join("extra.txt");
    let setting = dir.join("settings.ini");
    // Explicit selection must override a default-on feature, including in maintenance mode.
    let plan = first.plan()?;
    assert_eq!(plan["action"], "install");
    assert_eq!(plan["language"], "ko");
    let result = first
        .install(&["--modules", "core", "--language", "fr-CA"], "install")
        .context("first installation")?;
    assert_eq!(result["language"], "fr-CA");
    assert_eq!(saved_language()?, "fr-CA");
    assert_eq!(first.plan()?["language"], "fr-CA");
    // A Windows Installer repair may run without the wizard or rsi.exe.
    assert!(
        msiexec()
            .arg("/i")
            .arg(&first.path)
            .args(["REINSTALL=RsiBase", "REINSTALLMODE=pums"])
            .status()?
            .success()
    );
    assert_eq!(saved_language()?, "fr-CA");
    let alternate = root.join("other-location");
    first.reject_move(&alternate, "repair")?;
    first.reject_move(&alternate, "reinstall")?;
    second.reject_move(&alternate, "update")?;
    let read = |name: &str| hkcu.open_subkey(&key)?.get_value::<String, _>(name);
    assert_eq!(read("Version")?, "1.0.0");
    assert_eq!(PathBuf::from(read("Path")?), dir);
    assert_eq!(read("Label")?, "#한글");
    assert_eq!(
        read("Preference").context("install registry setting")?,
        "default"
    );
    assert_eq!(
        fs::read_to_string(&setting).context("install file setting")?,
        "default v1"
    );
    assert!(shortcut.is_file());
    assert_eq!(fs::read_to_string(&readme)?, "first release");
    assert!(obsolete.is_file() && !extra.try_exists()?);
    assert_eq!(
        first.plan()?["detection"]["choices"],
        json!(["repair", "reinstall"])
    );
    let rejected = unrelated.command("install").output()?;
    assert!(!rejected.status.success());
    assert!(String::from_utf8_lossy(&rejected.stderr).contains("signing certificate mismatch"));
    let prefs = || hkcu.open_subkey_with_flags(&key, winreg::enums::KEY_SET_VALUE);
    fs::remove_file(&setting)?;
    prefs()?.delete_value("Preference")?;
    first
        .install(&[], "repair")
        .context("restore missing settings")?;
    assert_eq!(
        fs::read_to_string(&setting).context("repair file setting")?,
        "default v1"
    );
    assert_eq!(
        read("Preference").context("repair registry setting")?,
        "default"
    );
    fs::write(&setting, "current user settings")?;
    prefs()?.set_value("Preference", &"custom")?;
    let check = || -> Result<()> {
        assert_eq!(
            fs::read_to_string(&setting).context("lost settings.ini")?,
            "current user settings"
        );
        assert_eq!(
            read("Preference").context("lost preserved registry value")?,
            "custom"
        );
        Ok(())
    };
    assert!(
        !first
            .command("install")
            .args(["--modules", "extra"])
            .output()?
            .status
            .success()
    );
    first
        .install(&["--mode", "reinstall", "--modules", "extra"], "reinstall")
        .context("add optional feature")?;
    check().context("settings after adding extra")?;
    assert_eq!(fs::read_to_string(&extra)?, "optional file");
    fs::remove_file(&readme)?;
    fs::write(&extra, "damaged")?;
    prefs()?.set_value("Label", &"local change")?;
    prefs()?.delete_value("Path")?;
    assert_eq!(saved_language()?, "fr-CA");
    invoke(first.command("repair").args(["--language", "en"]))?;
    assert_eq!(saved_language()?, "en");
    assert_eq!(fs::read_to_string(&readme)?, "first release");
    assert_eq!(fs::read_to_string(&extra)?, "damaged");
    assert_eq!(read("Label")?, "local change");
    assert_eq!(PathBuf::from(read("Path")?), dir);
    check().context("settings after repair")?;
    first.install(&["--mode", "reinstall"], "reinstall")?;
    assert_eq!(fs::read_to_string(&extra)?, "optional file");
    assert_eq!(read("Label")?, "#한글");
    check().context("settings after reinstall")?;
    first
        .install(&["--mode", "reinstall", "--modules", "core"], "reinstall")
        .context("remove optional feature")?;
    assert!(readme.is_file() && !extra.try_exists()?);

    // No explicit selection on upgrade: migrate the user's previous deselection.
    let plan = second.plan()?;
    assert_eq!(plan["action"], "update");
    assert_eq!(plan["language"], "en");
    second.install(&[], "update").context("major upgrade")?;
    assert_eq!(saved_language()?, "en");
    check().context("settings after upgrade")?;
    assert_eq!(read("Version")?, "2.0.0");
    assert!(shortcut.is_file());
    assert_eq!(product_state(&first.code), INSTALLSTATE_UNKNOWN);
    assert_eq!(fs::read_to_string(&readme)?, "second release");
    assert!(!obsolete.try_exists()? && !extra.try_exists()?);
    assert_eq!(first.plan()?["action"], "rollback");
    first.reject_move(&alternate, "rollback")?;
    assert_eq!(first.plan()?["requires_rollback_consent"], true);
    assert!(first.plan()?["detection"]["warning"].is_string());
    assert_eq!(
        msiexec().arg("/i").arg(&first.path).output()?.status.code(),
        Some(1603)
    );
    assert!(
        !first
            .command("install")
            .args(["--mode", "rollback"])
            .output()?
            .status
            .success()
    );
    assert!(
        !first
            .command("install")
            .arg("--accept-rollback")
            .output()?
            .status
            .success()
    );
    let downgrade = first.command("install").output()?;
    assert!(!downgrade.status.success(), "downgrade was accepted");
    // Both installer formats now stream JSON progress before the final
    // diagnostic. Validate each record, then check the actual refusal.
    let diagnostics = serde_json::Deserializer::from_slice(&downgrade.stderr)
        .into_iter::<Value>()
        .collect::<serde_json::Result<Vec<_>>>()?;
    let error = diagnostics.last().context("missing downgrade error")?;
    assert!(
        error["error"]
            .as_str()
            .is_some_and(|msg| msg.contains("msiexec 1603") || msg.contains("downgrade"))
    );
    assert_eq!(product_state(&first.code), INSTALLSTATE_UNKNOWN);
    assert_eq!(product_state(&second.code), INSTALLSTATE_DEFAULT);
    assert_eq!(fs::read_to_string(&readme)?, "second release");
    first
        .install(&["--mode", "rollback", "--accept-rollback"], "rollback")
        .context("explicit rollback")?;
    assert_eq!(saved_language()?, "en");
    check().context("settings after rollback")?;
    let incompatible = legacy
        .command("install")
        .args(["--mode", "rollback", "--accept-rollback"])
        .output()?;
    assert!(!incompatible.status.success());
    assert!(String::from_utf8_lossy(&incompatible.stderr).contains("does not preserve"));
    check().context("settings after blocked incompatible rollback")?;
    assert!(obsolete.is_file() && !extra.try_exists()?);
    assert_eq!(read("Version")?, "1.0.0");
    assert_eq!(fs::read_to_string(&readme)?, "first release");
    assert_eq!(product_state(&second.code), INSTALLSTATE_UNKNOWN);
    invoke(&mut first.command("uninstall"))?;
    assert!(saved_language().is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound));
    assert_eq!(product_state(&first.code), INSTALLSTATE_UNKNOWN);
    assert!(!readme.try_exists()? && !obsolete.try_exists()?);
    // Explicit native uninstall still removes MSI-managed defaults. It is a
    // different operation from updating, reverting or reinstalling a product.
    assert!(!shortcut.try_exists()?);
    assert!(read("Version").is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound));
    assert!(!dir.try_exists()?);
    assert!(read("Preference").is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound));

    legacy.install(&[], "install")?;
    fs::write(&setting, "current user settings")?;
    prefs()?.set_value("Preference", &"custom")?;
    first.install(&[], "update")?;
    assert_eq!(saved_language()?, "ko");
    check().context("settings newly protected during upgrade")?;
    invoke(&mut first.command("uninstall"))?;
    assert!(!dir.try_exists()? && !shortcut.try_exists()?);
    assert!(read("Preference").is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound));
    Ok(())
}

static MSI_TEST: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[test]
#[ignore = "updates a disposable signed app that republishes its Start menu shortcut"]
fn update_preserves_app_published_shortcut() -> Result<()> {
    use windows::{
        Win32::{
            System::Com::{
                CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
                CoUninitialize, IPersistFile,
            },
            UI::Shell::{IShellLinkW, ShellLink},
        },
        core::{HSTRING, Interface},
    };
    let _guard = MSI_TEST.lock().unwrap_or_else(|e| e.into_inner());
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    let dir = root.join("installed");
    let id = format!("RsiShortcut{}", Uuid::new_v4().simple());
    let programs: String = RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey(r"Software\Microsoft\Windows\CurrentVersion\Explorer\Shell Folders")?
        .get_value("Programs")?;
    let shortcut = Path::new(&programs).join(format!("{id}.lnk"));
    ensure!(!shortcut.try_exists()?);
    let mut p = invoke(rsi("init", root).args(["--id", &id, "--name", &id]))?["project"].take();
    p["shortcuts"] = json!([{"name":id,"path":"app.exe","location":"start_menu"}]);
    fs::copy(env::current_exe()?, root.join("payload/app.exe"))?;
    // Optionally exercise older packages through today's CLI.
    let packager =
        env::var_os("RSI_TEST_PACKAGER").unwrap_or_else(|| env!("CARGO_BIN_EXE_rsi").into());
    let mut build = |version: &str| -> Result<(Package, PathBuf)> {
        p["app"]["version"] = json!(version);
        fs::write(root.join("installer.json"), serde_json::to_vec(&p)?)?;
        let result = invoke(
            Command::new(&packager)
                .env_remove("RSI_SIGN_THUMBPRINT")
                .env_remove("RSI_TIMESTAMP_URL")
                .args(["--json", "build"])
                .arg(root)
                .arg("--both"),
        )?;
        Ok((
            Package::from_result(root, &result["msi"])?,
            PathBuf::from(result["exe"]["output"].as_str().context("no EXE")?),
        ))
    };
    let (old, _) = build("0.1.3")?;
    let (new, exe) = build("0.2.1")?;
    invoke(old.command("install").arg("--dir").arg(&dir))?;
    let initial = fs::read(&shortcut)?;
    // The test owns only the randomly named link created above. Remove it
    // after uninstall only if the contents still match our test's publication.
    struct Published<'a>(&'a Path, Vec<u8>);
    impl Drop for Published<'_> {
        fn drop(&mut self) {
            if fs::read(self.0).is_ok_and(|data| data == self.1) {
                let _ = fs::remove_file(self.0);
            }
        }
    }
    // SAFETY: COM calls and all interfaces stay in this thread's apartment.
    // Save metadata only. Never resolve or run the target.
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
        let publish = || -> Result<()> {
            let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
            let path = HSTRING::from(dir.join("app.exe").as_path());
            link.SetPath(&path)?;
            link.SetIconLocation(&path, 0)?;
            link.SetDescription(&HSTRING::from("App notification sender"))?;
            let file: IPersistFile = link.cast()?;
            file.Save(&HSTRING::from(shortcut.as_path()), true)?;
            Ok(())
        };
        let result = publish();
        CoUninitialize();
        result?;
    }
    let app_link = Published(&shortcut, fs::read(&shortcut)?);
    assert_ne!(initial, app_link.1);
    let upgrade = invoke(rsi("install", &exe).arg("--silent"))?;
    assert_eq!(upgrade["action"], "update");
    assert_eq!(fs::read(&shortcut)?, app_link.1);
    old.install(&["--mode", "rollback", "--accept-rollback"], "rollback")?;
    assert_eq!(fs::read(&shortcut)?, app_link.1);
    new.install(&[], "update")?;
    assert_eq!(fs::read(&shortcut)?, app_link.1);
    invoke(&mut new.command("uninstall"))?;
    assert_eq!(fs::read(&shortcut)?, app_link.1);
    drop(app_link);
    assert!(!shortcut.try_exists()?);
    Ok(())
}

#[test]
#[ignore = "migrates a disposable native current-user MSI to a separate product family"]
fn external_msi_migration() -> Result<()> {
    let _guard = MSI_TEST.lock().unwrap_or_else(|e| e.into_inner());
    let scratch = tempfile::tempdir()?;
    let dir = scratch.path().join("previous app");
    let init = |prefix: &str| -> Result<PathBuf> {
        let root = scratch.path().join(prefix);
        let id = format!("{prefix}{}", Uuid::new_v4().simple());
        invoke(rsi("init", &root).args(["--package-format", "msi", "--id", &id, "--name", &id]))?;
        fs::write(root.join("payload/prefs.ini"), "default")?;
        Ok(root)
    };
    let legacy = init("MigrationBefore")?;
    let new = init("MigrationAfter")?;
    fs::write(legacy.join("payload/obsolete.txt"), "retire")?;
    let old = Package::build(&legacy)?;
    invoke(old.command("install").arg("--dir").arg(&dir))?;
    assert_eq!(product_state(&old.code), INSTALLSTATE_DEFAULT);
    assert!(!dir.join(".rsi-receipt.json").exists());
    assert!(dir.join("obsolete.txt").is_file());
    fs::write(dir.join("prefs.ini"), "user value")?;
    let info = invoke(rsi("legacy", Path::new(&old.code)).args(["--strategy", "msi"]))?;
    assert_eq!(info["directory"], json!(dir));
    let path = new.join("installer.json");
    let mut manifest: Value = serde_json::from_slice(&fs::read(&path)?)?;
    manifest["settings"] = json!({"files":["prefs.ini"]});
    manifest["migrations"] = json!([info["rule"]]);
    fs::write(path, serde_json::to_vec(&manifest)?)?;
    let pair = invoke(rsi("build", &new).arg("--both"))?;
    let replacement = Package::from_result(&new, &pair["msi"])?;
    let exe = Path::new(pair["exe"]["output"].as_str().context("missing EXE")?);
    for package in [exe, &replacement.path] {
        let plan = invoke(&mut rsi("plan", package))?;
        assert_eq!(plan["action"], "migrate");
        assert_eq!(plan["requires_migration_consent"], true);
        assert!(plan["detection"]["warning"].is_string());
        assert_eq!(plan["directory"], json!(dir));
        let declined = rsi("install", package).arg("--silent").output()?;
        assert!(!declined.status.success());
        assert!(String::from_utf8_lossy(&declined.stderr).contains("--accept-migration"));
        assert_eq!(product_state(&old.code), INSTALLSTATE_DEFAULT);
    }
    let output = replacement
        .command("install")
        .arg("--accept-migration")
        .output()?;
    ensure!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let migrated: Value = serde_json::from_slice(&output.stdout)?;
    assert_eq!(migrated["action"], "migrate");
    assert_eq!(product_state(&old.code), INSTALLSTATE_UNKNOWN);
    assert_eq!(product_state(&replacement.code), INSTALLSTATE_DEFAULT);
    assert!(!dir.join("obsolete.txt").exists());
    assert!(dir.join(".rsi-receipt.json").exists());
    assert_eq!(fs::read_to_string(dir.join("prefs.ini"))?, "user value");
    assert_eq!(replacement.plan()?["action"], "repair");
    invoke(rsi("uninstall", exe).arg("--silent"))?;
    assert_eq!(product_state(&replacement.code), INSTALLSTATE_UNKNOWN);
    assert_eq!(fs::read_to_string(dir.join("prefs.ini"))?, "user value");
    Ok(())
}

#[test]
#[ignore = "installs disposable signed EXE/MSI pairs and checks Windows Installer registration"]
fn paired_install_repair_reinstall_update_downgrade_and_arp() -> Result<()> {
    let _guard = MSI_TEST.lock().unwrap_or_else(|e| e.into_inner());
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    let id = format!("RsiPair{}", Uuid::new_v4().simple());
    let registry = registry::Registry::new()?;
    let directory = root.join("한글 app folder");
    let mut p = invoke(rsi("init", root).args(["--id", &id, "--name", &id]))?["project"].take();
    p["registry"] = registry.entries();
    p["settings"]["files"] = json!(["settings.ini"]);
    p["localization"] = json!({
        "auto_detect":false,
        "translations":{"fr-CA":{"name":"Français (Canada)","base":"en","strings":{
            "module.core.name":"Fichiers requis","ui.next":"Suivant"
        }}}
    });
    fs::write(root.join("installer.json"), serde_json::to_vec(&p)?)?;
    fs::write(root.join("payload/settings.ini"), "factory")?;
    fs::write(
        root.join("hooks.js"),
        "function afterInstall(c){ writeFile('stamp',c.app.version); writeFile('locale',c.language); }",
    )?;
    invoke(rsi("eula", root).arg("--standard"))?;
    let pair = |version: &str| -> Result<(Package, PathBuf)> {
        invoke(rsi("set", root).args(["/app/version", &json!(version).to_string()]))?;
        fs::write(root.join("payload/README.txt"), version)?;
        let result = invoke(rsi("build", root).arg("--both"))?;
        let pkg = Package::from_result(root, &result["msi"])?;
        ensure!(result["msi"]["managed"] == true);
        ensure!(result["exe"]["signature"]["certificate_sha256"] == pkg.pin);
        Ok((
            pkg,
            PathBuf::from(result["exe"]["output"].as_str().unwrap()),
        ))
    };
    let (one, first) = pair("1.0.0")?;
    let (two, second) = pair("2.0.0")?;
    assert_eq!(one.family, two.family);
    let exe = |path: &Path| {
        let mut cmd = Command::new(path);
        cmd.args(["install", "--silent", "--accept-license"]);
        cmd
    };
    let run = |cmd: &mut Command| -> Result<Value> {
        let out = cmd.output()?;
        ensure!(
            out.status.success(),
            "{cmd:?} {}",
            String::from_utf8_lossy(&out.stderr)
        );
        Ok(serde_json::from_slice(&out.stdout)?)
    };
    assert_eq!(one.plan()?["requires_license"], true);
    assert!(
        !one.command("install")
            .arg("--dir")
            .arg(&directory)
            .output()?
            .status
            .success()
    );
    assert!(!msiexec().arg("/i").arg(&one.path).status()?.success());
    assert!(!directory.exists());
    assert_eq!(
        run(exe(&first)
            .args(["--language", "fr-CA", "--dir"])
            .arg(&directory))?["action"],
        "install"
    );
    let locale = directory.join("locale");
    registry.assert_values(Some("1.0.0"))?;
    assert_eq!(fs::read_to_string(&locale)?, "fr-CA");
    assert_eq!(one.plan()?["language"], "fr-CA");
    assert_eq!(product_state(&one.code), INSTALLSTATE_DEFAULT);
    let alternate = root.join("other-location");
    one.reject_move(&alternate, "repair")?;
    one.reject_move(&alternate, "reinstall")?;
    two.reject_move(&alternate, "update")?;
    assert_eq!(two.plan()?["directory"], json!(directory));
    let moved = exe(&second).arg("--dir").arg(&alternate).output()?;
    assert!(!moved.status.success() && !alternate.try_exists()?);
    let readme = directory.join("README.txt");
    let settings = directory.join("settings.ini");
    let stamp = directory.join("stamp");
    assert_eq!(fs::read_to_string(&stamp)?, "1.0.0");
    fs::write(&settings, "user")?;
    fs::remove_file(&readme)?;
    assert_eq!(one.plan()?["detection"]["missing_files"], 1);
    one.install(&[], "repair")?;
    assert_eq!(fs::read_to_string(&readme)?, "1.0.0");
    assert_eq!(
        run(exe(&first).args(["--mode", "reinstall"]))?["action"],
        "reinstall"
    );
    assert_eq!(fs::read_to_string(&settings)?, "user");
    assert_eq!(two.plan()?["language"], "fr-CA");
    two.install(&["--accept-license"], "update")?;
    registry.assert_values(Some("2.0.0"))?;
    assert_eq!(product_state(&one.code), INSTALLSTATE_UNKNOWN);
    assert_eq!(fs::read_to_string(&stamp)?, "2.0.0");
    assert_eq!(fs::read_to_string(&locale)?, "fr-CA");
    assert_eq!(run(&mut exe(&second))?["action"], "repair");
    assert_eq!(one.plan()?["action"], "rollback");
    one.reject_move(&alternate, "rollback")?;
    assert!(!exe(&first).output()?.status.success());
    assert_eq!(
        run(exe(&first).args(["--mode", "rollback", "--accept-rollback"]))?["action"],
        "rollback"
    );
    assert_eq!(product_state(&two.code), INSTALLSTATE_UNKNOWN);
    registry.assert_values(Some("1.0.0"))?;
    assert_eq!(fs::read_to_string(&settings)?, "user");
    assert_eq!(fs::read_to_string(&readme)?, "1.0.0");
    assert_eq!(fs::read_to_string(&locale)?, "fr-CA");
    // Installed Apps invokes the cached database with REMOVE=ALL.
    ensure!(
        msiexec().args(["/x", &one.code]).status()?.success(),
        "ARP uninstall failed"
    );
    assert!(!stamp.exists() && !readme.exists() && !locale.exists());
    registry.assert_values(None)?;
    assert_eq!(product_state(&one.code), INSTALLSTATE_UNKNOWN);
    // A raw silent MSI still installs the payload and runs JavaScript.
    use std::os::windows::process::CommandExt;
    ensure!(
        msiexec()
            .arg("/i")
            .arg(&two.path)
            .arg("RSI_ACCEPT_LICENSE=1")
            .raw_arg(format!(r#"RSIDIR="{}""#, directory.display()))
            .status()?
            .success(),
        "raw silent install failed"
    );
    assert_eq!(fs::read_to_string(stamp)?, "2.0.0");
    registry.assert_values(Some("2.0.0"))?;
    assert_eq!(fs::read_to_string(locale)?, "ko");
    run(two.command("uninstall").arg("--dir").arg(&directory))?;
    registry.assert_values(None)?;
    assert_eq!(product_state(&two.code), INSTALLSTATE_UNKNOWN);
    Ok(())
}
