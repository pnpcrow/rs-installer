//! One-time, opt-in takeover of a specifically identified per-user installation.
//! Only the signed project can name files or supply arguments to an uninstaller.
use crate::{
    engine,
    model::{self, Project, relative, under},
    package::digest,
    transaction::Changes,
};
use anyhow::{Context, Result, bail, ensure};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
};

#[cfg(all(test, windows))]
mod tests;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub(crate) use windows::{find, inspect};

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema, clap::ValueEnum,
)]
#[serde(rename_all = "lowercase")]
pub enum Strategy {
    /// Move only the listed files into the reversible installation transaction.
    Cleanup,
    /// Run a pinned, registered EXE before adopting the folder.
    Uninstall,
    /// Uninstall a specific current-user MSI ProductCode.
    Msi,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Rule {
    /// Exact HKCU Uninstall subkey name, or a braced ProductCode for MSI.
    pub key: String,
    pub display_name: String,
    pub publisher: String,
    /// Optional exact DisplayVersion. Versions from other vendors need not be SemVer.
    #[serde(default)]
    pub version: String,
    pub strategy: Strategy,
    /// Relative application EXE for cleanup or the registered uninstaller for uninstall.
    #[serde(default)]
    pub executable: String,
    #[serde(default)]
    pub sha256: String,
    #[serde(default)]
    pub args: Vec<String>,
    /// Exact relative paths to replace or retire. Never folders or wildcards.
    #[serde(default)]
    pub files: Vec<String>,
}

fn valid_key(key: &str, strategy: Strategy) -> Result<()> {
    ensure!(
        !key.trim().is_empty()
            && key == key.trim()
            && key.encode_utf16().count() <= 255
            && !key.to_ascii_lowercase().starts_with("rsi-")
            && !matches!(key, "." | "..")
            && !key.contains(['\\', '/', '*', '?'])
            && !key.chars().any(char::is_control),
        "Expected one exact external Uninstall subkey"
    );
    if strategy == Strategy::Msi {
        let id = uuid::Uuid::parse_str(key).context("Invalid MSI ProductCode")?;
        ensure!(
            !id.is_nil() && id.braced().to_string().eq_ignore_ascii_case(key),
            "MSI ProductCode must be a braced GUID"
        );
    }
    Ok(())
}

pub fn validate(p: &Project) -> Result<()> {
    if p.migrations.is_empty() {
        return Ok(());
    }
    ensure!(
        p.scope == model::Scope::User && p.migrations.len() <= 32,
        "Migration requires current-user scope and at most 32 rules"
    );
    let normalize = |s: &str| s.replace('\\', "/").to_lowercase();
    let settings: BTreeSet<_> = p.settings.files.iter().map(|s| normalize(s)).collect();
    let mut seen = BTreeSet::new();
    for rule in &p.migrations {
        valid_key(&rule.key, rule.strategy)?;
        ensure!(
            seen.insert((rule.key.to_lowercase(), &rule.version)),
            "Duplicate migration key and version"
        );
        ensure!(
            !rule.display_name.trim().is_empty()
                && !rule.publisher.trim().is_empty()
                && [&rule.display_name, &rule.publisher, &rule.version]
                    .iter()
                    .all(|v| v.len() <= 1024 && !v.chars().any(char::is_control)),
            "Migration requires the exact product name and publisher"
        );
        if rule.strategy == Strategy::Msi {
            ensure!(
                rule.executable.is_empty()
                    && rule.sha256.is_empty()
                    && rule.args.is_empty()
                    && rule.files.is_empty(),
                "MSI removal uses only the ProductCode"
            );
            continue;
        }
        relative(&rule.executable, false)?;
        ensure!(
            rule.executable.to_ascii_lowercase().ends_with(".exe")
                && !settings.contains(&normalize(&rule.executable))
                && rule.sha256.len() == 64
                && rule.sha256.bytes().all(|b| b.is_ascii_hexdigit()),
            "Migration requires a relative EXE and its SHA-256"
        );
        if rule.strategy == Strategy::Uninstall {
            ensure!(
                rule.files.is_empty()
                    && model::valid_arguments(&rule.args)
                    && rule.args.iter().all(|a| !a.contains(['\n', '\r'])),
                "Invalid uninstaller arguments or cleanup list"
            );
        } else {
            ensure!(
                rule.args.is_empty() && (1..=2048).contains(&rule.files.len()),
                "List the old files to replace or retire"
            );
            let mut files = BTreeSet::new();
            for file in &rule.files {
                relative(file, false)?;
                ensure!(
                    files.insert(normalize(file)) && !settings.contains(&normalize(file)),
                    "Duplicate or protected migration path: {file}"
                );
            }
        }
    }
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Found {
    pub rule: Rule,
    pub directory: PathBuf,
    pub version: String,
    /// Snapshots stay in the host. No paths or commands accepted from the WebView.
    #[serde(skip)]
    files: BTreeMap<String, String>,
    #[serde(skip)]
    registration: String,
}

#[cfg(not(windows))]
pub fn find(_: &Project) -> Result<Option<Found>> {
    Ok(None)
}
#[cfg(not(windows))]
pub fn inspect(_: &str, _: Strategy, _: &str) -> Result<Value> {
    bail!("Inspecting installed applications requires Windows")
}

pub fn discover(p: &Project, requested: Option<&Path>) -> Result<Option<PathBuf>> {
    // A local receipt (including a damaged one) must go through normal identity checks.
    let default = p.directory()?;
    let path = requested.unwrap_or(&default);
    engine::check_path(path)?;
    if path.join(model::RECEIPT).try_exists()? {
        return Ok(None);
    }
    #[cfg(windows)]
    return windows::directory(p);
    #[cfg(not(windows))]
    Ok(None)
}

impl Found {
    pub fn apply(&self, p: &Project, changes: &mut Changes) -> Result<()> {
        crate::app_process::check_session()?;
        ensure!(
            find(p)?.as_ref() == Some(self),
            "Migration target changed. Reopen the installer."
        );
        match self.rule.strategy {
            Strategy::Cleanup => {
                let marker = under(&self.directory, &self.rule.executable)?;
                ensure!(
                    crate::app_process::running(&[marker])?.is_empty(),
                    "Close the previous application before migration"
                );
                for (name, expected) in &self.files {
                    let target = under(&self.directory, name)?;
                    changes.remove_verified(&target, expected)?;
                }
                Ok(())
            }
            _ => self.uninstall(p),
        }
    }

    fn uninstall(&self, p: &Project) -> Result<()> {
        // An external uninstaller can delete the entire folder. Save only
        // explicitly declared settings outside it, even when the child fails.
        let backup = tempfile::Builder::new()
            .prefix(".rsi-settings-")
            .tempdir_in(
                self.directory
                    .parent()
                    .context("invalid migration directory")?,
            )?;
        let mut saved = Vec::new();
        for name in &p.settings.files {
            let source = under(&self.directory, name)?;
            if !source.try_exists()? {
                continue;
            }
            let copy = under(backup.path(), name)?;
            fs::create_dir_all(copy.parent().unwrap())?;
            #[cfg(windows)]
            let _parents =
                crate::locked::parents(source.parent().context("missing settings folder")?)?;
            #[cfg(windows)]
            let _lock = crate::locked::lock(&source, false)?;
            fs::copy(&source, &copy)?;
            saved.push(name);
        }
        ensure!(
            find(p)?.as_ref() == Some(self),
            "Previous installation changed before removal"
        );
        let removal = self.run_uninstaller();
        let restore = || -> Result<()> {
            engine::check_path(&self.directory)?;
            for name in saved {
                let original = under(&self.directory, name)?;
                let copy = under(backup.path(), name)?;
                if original.try_exists()? {
                    ensure!(
                        digest(&original)? == digest(&copy)?,
                        "Setting changed during removal: {name}"
                    );
                } else {
                    fs::create_dir_all(original.parent().unwrap())?;
                    #[cfg(windows)]
                    let _parents = crate::locked::parents(original.parent().unwrap())?;
                    let mut target =
                        crate::package::new_file(&self.directory, &relative(name, false)?)?;
                    std::io::copy(&mut fs::File::open(copy)?, &mut target)?;
                    target.sync_all()?;
                }
            }
            Ok(())
        };
        if let Err(e) = restore() {
            bail!(
                "Could not restore settings. Recovery folder: {}. {e:#}",
                backup.keep().display()
            );
        }
        removal?;
        ensure!(
            !self.directory.join(model::RECEIPT).try_exists()?,
            "Installation appeared during removal"
        );
        Ok(())
    }

    #[cfg(not(windows))]
    fn run_uninstaller(&self) -> Result<()> {
        bail!("Windows is required")
    }
}

#[cfg(windows)]
pub use windows::Retired;
#[cfg(not(windows))]
pub struct Retired;
#[cfg(not(windows))]
impl Retired {
    pub fn retire(_: &Found) -> Result<Self> {
        bail!("Windows is required")
    }
    pub fn commit(self) {}
}
