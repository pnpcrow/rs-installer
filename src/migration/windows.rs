use super::*;
use sha2::{Digest, Sha256};
use std::{
    io,
    path::{Component, Prefix},
    process::{Command, Stdio},
};
use winreg::{RegKey, RegValue, enums::*};

const ROOT: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall";

fn registration(key: &str) -> Result<Option<RegKey>> {
    match RegKey::predef(HKEY_CURRENT_USER).open_subkey(format!(r"{ROOT}\{key}")) {
        Ok(key) => Ok(Some(key)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}

struct Product {
    name: String,
    publisher: String,
    version: String,
    location: String,
    command: String,
    fingerprint: String,
}

fn msi_product(key: &str) -> Result<Option<Product>> {
    use windows_sys::Win32::System::ApplicationInstallationAndServicing::*;
    let code: Vec<_> = key.to_uppercase().encode_utf16().chain([0]).collect();
    // SAFETY: valid_key checked the braced product GUID, terminated above.
    let state = unsafe { MsiQueryProductStateW(code.as_ptr()) };
    if state == INSTALLSTATE_UNKNOWN || state == INSTALLSTATE_ABSENT {
        return Ok(None);
    }
    ensure!(
        state == INSTALLSTATE_DEFAULT,
        "Previous MSI product is not fully installed"
    );
    let property = |name| -> Result<String> {
        let mut data = vec![0u16; 32768];
        let mut len = data.len() as u32;
        // SAFETY: name is a static MSI property. len is the buffer size in WCHARs.
        let rc = unsafe { MsiGetProductInfoW(code.as_ptr(), name, data.as_mut_ptr(), &mut len) };
        ensure!(
            rc == 0 && len > 0 && (len as usize) < data.len(),
            "Missing previous MSI property ({rc})"
        );
        Ok(String::from_utf16(&data[..len as usize])?)
    };
    ensure!(
        property(INSTALLPROPERTY_ASSIGNMENTTYPE)? == "0",
        "Migration requires a current-user MSI"
    );
    Ok(Some(Product {
        name: property(INSTALLPROPERTY_INSTALLEDPRODUCTNAME)?,
        publisher: property(INSTALLPROPERTY_PUBLISHER)?,
        version: property(INSTALLPROPERTY_VERSIONSTRING)?,
        location: property(INSTALLPROPERTY_INSTALLLOCATION)?,
        command: String::new(),
        fingerprint: property(INSTALLPROPERTY_LOCALPACKAGE)?,
    }))
}

type Values = BTreeMap<String, RegValue<'static>>;

fn snapshot(key: &RegKey) -> Result<(Values, String)> {
    let info = key.query_info()?;
    ensure!(
        info.sub_keys == 0 && info.values <= 256 && info.max_value_len <= 1024 * 1024,
        "Selective cleanup requires a flat Uninstall entry"
    );
    let values: Values = key.enum_values().collect::<io::Result<_>>()?;
    let mut hash = Sha256::new();
    for (name, value) in &values {
        hash.update((name.len() as u64).to_le_bytes());
        hash.update(name.as_bytes());
        hash.update((value.vtype.clone() as u32).to_le_bytes());
        hash.update((value.bytes.len() as u64).to_le_bytes());
        hash.update(value.bytes.as_ref());
    }
    Ok((values, hex::encode(hash.finalize())))
}

fn product(key: &str, strategy: Strategy) -> Result<Option<Product>> {
    valid_key(key, strategy)?;
    if strategy == Strategy::Msi {
        return msi_product(key);
    }
    let Some(reg) = registration(key)? else {
        return Ok(None);
    };
    ensure!(
        matches!(reg.get_value::<u32, _>("WindowsInstaller"), Ok(0))
            || reg
                .get_raw_value("WindowsInstaller")
                .is_err_and(|err| err.kind() == io::ErrorKind::NotFound),
        "Use the MSI ProductCode for Windows Installer products"
    );
    if valid_key(key, Strategy::Msi).is_ok() {
        ensure!(
            msi_product(key)?.is_none(),
            "Use the MSI ProductCode for Windows Installer products"
        );
    }
    let command: String = reg
        .get_value("UninstallString")
        .context("Missing UninstallString")?;
    ensure!(!command.trim().is_empty(), "Missing UninstallString");
    Ok(Some(Product {
        name: reg.get_value("DisplayName")?,
        publisher: reg.get_value("Publisher")?,
        version: reg.get_value("DisplayVersion").unwrap_or_default(),
        location: reg
            .get_value("InstallLocation")
            .context("Missing InstallLocation")?,
        fingerprint: if strategy == Strategy::Cleanup {
            snapshot(&reg)?.1
        } else {
            hex::encode(Sha256::digest(command.as_bytes()))
        },
        command,
    }))
}

fn location(raw: &str) -> Result<PathBuf> {
    let path = Path::new(raw);
    ensure!(
        path.is_absolute()
            && path.file_name().is_some()
            && matches!(path.components().next(),Some(Component::Prefix(pre)) if matches!(pre.kind(),Prefix::Disk(_)))
            && path
                .components()
                .skip(2)
                .all(|c| matches!(c, Component::Normal(_)))
            && !raw.contains(['\0', '"'])
            && !raw[2..].contains(':'),
        "Expected a dedicated local installation directory"
    );
    let dir: PathBuf = path.components().collect();
    engine::check_path(&dir)?;
    // Bad legacy registrations occasionally point at the installation base.
    // A matching EXE in a child directory does not make that base app-owned.
    for name in [
        "USERPROFILE",
        "LOCALAPPDATA",
        "APPDATA",
        "ProgramFiles",
        "ProgramFiles(x86)",
        "ProgramData",
        "PUBLIC",
        "SystemRoot",
        "TEMP",
        "TMP",
    ] {
        if let Some(raw) = std::env::var_os(name) {
            let base: PathBuf = Path::new(&raw).components().collect();
            let is_target = |path: &Path| path.as_os_str().eq_ignore_ascii_case(dir.as_os_str());
            ensure!(
                !is_target(&base) && !(name == "LOCALAPPDATA" && is_target(&base.join("Programs"))),
                "InstallLocation is a shared directory"
            );
        }
    }
    ensure!(
        dir.is_dir() && !dir.join(model::RECEIPT).try_exists()?,
        "Missing previous folder or conflicting RS Installer receipt"
    );
    Ok(dir)
}

// Extract only the path for comparison. Arguments in an editable registry
// value never reach CreateProcess, including QuietUninstallString.
fn uninstaller(command: &str, dir: &Path) -> Result<String> {
    let text = command.trim();
    let exe = if let Some(rest) = text.strip_prefix('"') {
        let (path, tail) = rest.split_once('"').context("Invalid quoted uninstaller")?;
        ensure!(
            tail.is_empty() || tail.starts_with(char::is_whitespace),
            "Invalid uninstaller path"
        );
        path
    } else if text.to_ascii_lowercase().ends_with(".exe") {
        text
    } else {
        text.split_whitespace()
            .next()
            .context("Missing uninstaller")?
    };
    let name = Path::new(exe)
        .strip_prefix(dir)
        .context("Uninstaller must be inside InstallLocation")?;
    let name = name.to_str().context("Invalid uninstaller")?;
    relative(name, false)?;
    ensure!(
        name.to_ascii_lowercase().ends_with(".exe"),
        "Expected a registered EXE uninstaller"
    );
    Ok(name.replace('\\', "/"))
}

fn executable(dir: &Path, name: &str) -> Result<String> {
    let path = under(dir, name)?;
    let _dirs = crate::locked::parents(path.parent().context("Missing EXE folder")?)?;
    let _file = crate::locked::lock(&path, false)?;
    engine::check_image(&path)?;
    digest(&path)
}

/// Read-only authoring helper. Nothing is looked up by display name alone.
pub fn inspect(key: &str, strategy: Strategy, requested: &str) -> Result<Value> {
    let product = product(key, strategy)?.context("No matching current-user registration")?;
    let dir = location(&product.location)?;
    let name = match strategy {
        Strategy::Uninstall => uninstaller(&product.command, &dir)?,
        Strategy::Cleanup => {
            ensure!(
                requested.to_ascii_lowercase().ends_with(".exe"),
                "Provide a relative application EXE for cleanup (--executable)"
            );
            requested.to_owned()
        }
        Strategy::Msi => String::new(),
    };
    let hash = if name.is_empty() {
        String::new()
    } else {
        executable(&dir, &name)?
    };
    let files = if strategy == Strategy::Cleanup && !name.is_empty() {
        vec![name.clone()]
    } else {
        vec![]
    };
    let rule = Rule {
        key: key.into(),
        display_name: product.name,
        publisher: product.publisher,
        version: product.version,
        strategy,
        executable: name,
        sha256: hash,
        args: vec![],
        files,
    };
    Ok(json!({"rule":rule,"directory":dir}))
}

fn candidate(p: &Project) -> Result<Option<(&Rule, Product, PathBuf)>> {
    let mut found = None;
    let mut detected_key = None;
    for rule in &p.migrations {
        let Some(app) = product(&rule.key, rule.strategy)? else {
            continue;
        };
        let key = rule.key.to_lowercase();
        ensure!(
            detected_key.get_or_insert_with(|| key.clone()) == &key,
            "Multiple previous installations detected. Resolve the ambiguity before migration."
        );
        if !rule.version.is_empty() && rule.version != app.version {
            continue;
        }
        ensure!(
            app.name == rule.display_name && app.publisher == rule.publisher,
            "Previous application identity mismatch: {}",
            rule.key
        );
        ensure!(
            found.is_none(),
            "Multiple previous installations matched. Resolve the ambiguity before migration."
        );
        let directory = location(&app.location)?;
        found = Some((rule, app, directory));
    }
    ensure!(
        found.is_some() || detected_key.is_none(),
        "No migration rule for the installed version"
    );
    Ok(found)
}

/// Routing needs only the location. Hash the files when inspecting the locked
/// destination or drawing a preview, not on every lookup of the destination.
pub(super) fn directory(p: &Project) -> Result<Option<PathBuf>> {
    Ok(candidate(p)?.map(|(_, _, dir)| dir))
}

pub fn find(p: &Project) -> Result<Option<Found>> {
    let Some((rule, app, directory)) = candidate(p)? else {
        return Ok(None);
    };
    if rule.strategy == Strategy::Uninstall {
        ensure!(
            uninstaller(&app.command, &directory)?
                .eq_ignore_ascii_case(&rule.executable.replace('\\', "/")),
            "Registered uninstaller differs from the signed migration rule"
        );
    }
    let mut files = BTreeMap::new();
    if rule.strategy != Strategy::Msi {
        let digest = executable(&directory, &rule.executable)?;
        ensure!(
            digest.eq_ignore_ascii_case(&rule.sha256),
            "Previous EXE SHA-256 mismatch: {}",
            rule.executable
        );
        if rule.files.contains(&rule.executable) {
            files.insert(rule.executable.clone(), digest);
        }
    }
    for name in &rule.files {
        if files.contains_key(name) {
            continue;
        }
        let path = under(&directory, name)?;
        if path.try_exists()? {
            ensure!(
                path.is_file(),
                "Only individual files may be retired: {name}"
            );
            files.insert(name.clone(), digest(&path)?);
        }
    }
    Ok(Some(Found {
        rule: rule.clone(),
        directory,
        version: app.version,
        registration: app.fingerprint,
        files,
    }))
}

impl Found {
    pub(super) fn run_uninstaller(&self) -> Result<()> {
        let rule = &self.rule;
        let child = match rule.strategy {
            Strategy::Uninstall => {
                let path = under(&self.directory, &rule.executable)?;
                let parent = path.parent().context("Invalid EXE path")?;
                let _dirs = crate::locked::parents(parent)?;
                let _lock = crate::locked::lock(&path, false)?;
                ensure!(
                    digest(&path)?.eq_ignore_ascii_case(&rule.sha256),
                    "Previous uninstaller changed"
                );
                Command::new(&path)
                    .current_dir(parent)
                    .args(&rule.args)
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .spawn()
            }
            Strategy::Msi => Command::new(crate::native_msi::msiexec()?)
                .args(["/x", &rule.key, "/qn", "/norestart"])
                .spawn(),
            Strategy::Cleanup => unreachable!(),
        };
        // Release the file lock after process creation so the uninstaller can remove itself.
        let status = child
            .context("Could not start previous uninstaller")?
            .wait()?;
        ensure!(
            status.success(),
            "Previous uninstaller failed or needs a restart ({status})"
        );
        ensure!(
            product(&rule.key, rule.strategy)?.is_none(),
            "Previous application is still registered"
        );
        Ok(())
    }
}

/// Only a verified non-MSI predecessor can retire its single, flat ARP key.
/// Keep a reversible snapshot until both installation and MSI registration succeed.
pub struct Retired(Option<(String, Values)>);
impl Retired {
    pub fn retire(found: &Found) -> Result<Self> {
        ensure!(
            found.rule.strategy == Strategy::Cleanup,
            "Expected selective cleanup"
        );
        let name = &found.rule.key;
        let reg = registration(name)?.context("Previous installation is no longer registered")?;
        let (values, hash) = snapshot(&reg)?;
        ensure!(hash == found.registration, "Previous registration changed");
        let path = format!(r"{ROOT}\{name}");
        RegKey::predef(HKEY_CURRENT_USER).delete_subkey(&path)?;
        Ok(Self(Some((path, values))))
    }
    pub fn commit(mut self) {
        self.0 = None;
    }
}
impl Drop for Retired {
    fn drop(&mut self) {
        let Some((path, values)) = self.0.take() else {
            return;
        };
        let restore = || -> Result<()> {
            let (reg, status) = RegKey::predef(HKEY_CURRENT_USER).create_subkey(&path)?;
            ensure!(
                status == REG_CREATED_NEW_KEY,
                "Registration already replaced"
            );
            for (name, value) in values {
                reg.set_raw_value(name, &value)?;
            }
            Ok(())
        };
        if let Err(e) = restore() {
            crate::diagnostic(format_args!("Registration restore {path}: {e:#}"));
        }
    }
}
