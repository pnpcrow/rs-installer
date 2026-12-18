//! Native MSI owns desktop links through hidden features. The signed project
//! describes authored shortcuts; this extra stream also identifies inferred
//! launchers, whose target paths are known only after enumerating the payload.
use super::{Entry, Verified, guid, identifier, key, product, runtime, state};
use crate::model::{Project, Scope, Shortcut, relative, under};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{collections::BTreeMap, path::Path, process::Command};

pub(super) const STREAM: &str = "RSI.Desktop";

#[derive(Serialize, Deserialize)]
pub(super) struct Choice {
    pub link: Shortcut,
    pub module: String,
    pub explicit: bool,
    sha256: String,
}

impl Choice {
    pub(super) fn id(&self) -> String {
        identifier("D", &self.link.name)
    }

    fn previous(&self, installed: Option<&state::Installed>) -> Result<Option<bool>> {
        match installed.filter(|i| i.modules.contains(&self.module)) {
            Some(old) => state::selected(&old.code, &self.id()),
            None => Ok(None),
        }
    }
}

pub(super) fn prepare(p: &mut Project, files: &BTreeMap<String, Entry>) -> Result<Vec<Choice>> {
    let paths = files
        .values()
        .filter(|f| f.module.is_some())
        .map(|f| f.dest.to_string_lossy());
    let explicit = p.shortcuts.iter().any(crate::desktop::is_launcher);
    let mut choices = Vec::new();
    for link in crate::desktop::candidates(p, paths) {
        let file = files
            .get(&key(&relative(&link.path, false)?))
            .context("missing MSI shortcut file")?;
        // The MSI Shortcut.Name field includes a generated 8.3 alias and '|'.
        if !explicit {
            if link.name.encode_utf16().count() > 119 {
                continue;
            }
            p.shortcuts.push(link.clone());
        }
        choices.push(Choice {
            link,
            module: file.module.clone().context("missing MSI shortcut module")?,
            explicit,
            sha256: crate::package::digest(&file.src)?,
        });
    }
    Ok(choices)
}

// Before desktop features existed, explicit links belonged to the target's
// file component. Only inherit them from an installed component in the
// verified previous package, never from a similarly named file on disk.
#[cfg(windows)]
pub(super) fn legacy_links(old: &Verified, installed: &state::Installed) -> Vec<String> {
    old.project
        .shortcuts
        .iter()
        .filter(|link| crate::desktop::is_launcher(link))
        .filter_map(|link| {
            let path = relative(&link.path, false).ok()?;
            let file = runtime::installed_component(&old.project, &path).ok()?;
            let expected = installed.directory.as_ref()?.join(path);
            (file == expected || file.as_os_str().eq_ignore_ascii_case(expected.as_os_str()))
                .then(|| identifier("D", &link.name))
        })
        .collect()
}

#[cfg(not(windows))]
pub(super) fn legacy_links(_: &Verified, _: &state::Installed) -> Vec<String> {
    Vec::new()
}

#[cfg(windows)]
fn check_available(scope: Scope, link: &Shortcut) -> Result<()> {
    use windows::Win32::UI::Shell::{FOLDERID_Desktop, FOLDERID_PublicDesktop};
    let folder = crate::integration::known_folder(match scope {
        Scope::User => FOLDERID_Desktop,
        Scope::Machine => FOLDERID_PublicDesktop,
    })?;
    let name = relative(&format!("{}.lnk", link.name), false)?;
    ensure!(
        name.components().count() == 1,
        "invalid desktop shortcut name"
    );
    match folder.join(name).symlink_metadata() {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e.into()),
        Ok(_) => anyhow::bail!("Desktop shortcut already exists: {}", link.name),
    }
}

#[cfg(not(windows))]
fn check_available(_: Scope, _: &Shortcut) -> Result<()> {
    anyhow::bail!("Windows Installer is required")
}

#[derive(Default)]
pub(super) struct Plan {
    pub install: Vec<String>,
    pub remove: Vec<String>,
    checked: Option<bool>,
}

impl Plan {
    pub(super) fn new(
        bundle: &Verified,
        modules: &[String],
        old: Option<&state::Installed>,
        legacy: &[String],
        defer: bool,
    ) -> Result<Self> {
        let mut plan = Self::default();
        for item in &bundle.desktop {
            let previous = item
                .previous(old)?
                .or_else(|| legacy.contains(&item.id()).then_some(true));
            if modules.contains(&item.module) {
                if defer {
                    plan.checked = Some(plan.checked.unwrap_or(false) || previous.unwrap_or(true));
                }
                // Defer new links until Finish. Keep existing links and respect
                // prior opt-outs when repairing, upgrading or reinstalling.
                if previous.unwrap_or(item.explicit && !defer) {
                    if previous.is_none() {
                        check_available(bundle.project.scope, &item.link)?;
                    }
                    plan.install.push(item.id());
                    continue;
                }
            }
            plan.remove.push(item.id());
        }
        Ok(plan)
    }

    pub(super) fn prompt(
        &self,
        bundle: &Verified,
        modules: &[String],
        dir: &Path,
    ) -> Option<Value> {
        let checked = self.checked?;
        let item = bundle.desktop.iter().find(|item| {
            modules.contains(&item.module) && under(dir, &item.link.path).is_ok_and(|p| p.is_file())
        })?;
        Some(json!({"name":item.link.name, "path":item.link.path, "checked":checked}))
    }
}

/// Run only the changed desktop features. The helper holds the signed database
/// across both actions; caller-supplied web data never names a file or feature.
pub fn finish_desktop(bundle: &Verified, result: &Value, checked: bool) -> Result<()> {
    ensure!(
        !bundle.managed && result["desktop_shortcut"].is_object(),
        "no pending desktop choice"
    );
    let p = &bundle.project;
    let dir = Path::new(
        result["directory"]
            .as_str()
            .context("missing installed location")?,
    );
    let current = state::lookup(p)?.context("product is no longer installed")?;
    ensure!(
        current.code == guid(product(p))
            && current.directory.as_deref().is_some_and(|path| {
                path == dir || path.as_os_str().eq_ignore_ascii_case(dir.as_os_str())
            })
            && result["modules"]
                .as_array()
                .is_some_and(|ids| ids.len() == current.modules.len()
                    && current.modules.iter().all(|m| ids.iter().any(|v| v == m))),
        "installed product changed before Finish"
    );
    let cached = runtime::read(&current.cached)?;
    ensure!(
        cached.signature["certificate_sha256"] == bundle.signature["certificate_sha256"]
            && json!(cached.desktop) == json!(bundle.desktop),
        "desktop shortcut package changed"
    );
    drop(cached);
    let mut changes = Vec::new();
    for item in &bundle.desktop {
        if !current.modules.contains(&item.module) {
            continue;
        }
        let active = item
            .previous(Some(&current))?
            .context("missing MSI desktop feature")?;
        if active == checked {
            continue;
        }
        if checked {
            let target = under(dir, &item.link.path)?;
            ensure!(
                target.is_file() && crate::package::digest(&target)? == item.sha256,
                "shortcut target changed or missing: {}",
                item.link.path
            );
            check_available(p.scope, &item.link)?;
        }
        changes.push(item.id());
    }
    if changes.is_empty() {
        return Ok(());
    }
    let action = if checked { "ADDLOCAL" } else { "REMOVE" };
    let source = runtime::maintenance_source(bundle, Some(&current))?;
    let path = source.as_ref().map_or(&bundle.path, |(db, _)| &db.path);
    let status = Command::new(runtime::msiexec()?)
        .arg("/i")
        .arg(path)
        .args(["/qn", "/norestart", "RSI_ACCEPT_LICENSE=1"])
        .arg(format!("{action}={}", changes.join(",")))
        .status()?
        .code()
        .context("Windows Installer stopped")?;
    ensure!(
        matches!(status, 0 | 3010 | 1641),
        "Windows Installer desktop update failed ({status})"
    );
    if status == 0 {
        for id in changes {
            ensure!(
                state::selected(&current.code, &id)? == Some(checked),
                "MSI desktop choice did not apply"
            );
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{model::PackageFormat, native_msi};
    use msi::Select;
    use std::fs;

    fn package(root: &Path, scope: Scope, explicit: bool) -> Result<Project> {
        let mut p: Project = serde_json::from_str(crate::project::TEMPLATE)?;
        p.scope = scope;
        p.package_format = PackageFormat::Msi;
        p.app.id = format!("RsiDesktop{}", uuid::Uuid::new_v4().simple());
        p.app.name = p.app.id.clone();
        p.app.install_dir = p.app.id.clone();
        p.register_uninstaller = false;
        p.requirements.min_free_mb = 0;
        if explicit {
            p.shortcuts.push(Shortcut {
                name: p.app.name.clone(),
                path: "app.exe".into(),
                location: "desktop".into(),
            });
        }
        fs::create_dir(root.join("payload"))?;
        let source = root.join("payload/app.exe");
        fs::write(&source, b"test placeholder")?;
        let path = root.join("app.msi");
        fs::File::create(&path)?;
        native_msi::create(
            &path,
            &p,
            &native_msi::inputs(root, &p)?,
            crate::icons::DEFAULT,
            &source,
            false,
        )?;
        Ok(p)
    }

    #[test]
    fn hidden_feature_owns_the_link_and_a_separate_registry_key_path() -> Result<()> {
        for (scope, explicit) in [(Scope::User, true), (Scope::Machine, false)] {
            let root = tempfile::tempdir()?;
            let p = package(root.path(), scope, explicit)?;
            let mut db = msi::open(root.path().join("app.msi"))?;
            let items: Vec<Choice> = serde_json::from_reader(db.read_stream(STREAM)?)?;
            assert_eq!(items.len(), 1);
            let item = &items[0];
            assert_eq!(item.explicit, explicit);
            assert_eq!(item.link.path, "app.exe");
            assert_eq!(item.module, p.modules[0].id);
            let feature = db
                .select_rows(Select::table("Feature"))?
                .find(|row| row["Feature"].as_str() == Some(&item.id()))
                .unwrap();
            assert_eq!(
                feature["Level"].as_int(),
                Some(if explicit { 1 } else { 2 })
            );
            assert_eq!(feature["Display"].as_int(), Some(0));
            let link = db.select_rows(Select::table("Shortcut"))?.next().unwrap();
            let target = db.select_rows(Select::table("File"))?.next().unwrap();
            assert_eq!(link["Directory_"].as_str(), Some("DesktopFolder"));
            assert_ne!(link["Component_"], target["Component_"]);
            let component = db
                .select_rows(Select::table("Component"))?
                .find(|r| r["Component"] == link["Component_"])
                .unwrap();
            let marker = db
                .select_rows(Select::table("Registry"))?
                .find(|r| r["Registry"] == component["KeyPath"])
                .unwrap();
            assert_eq!(
                marker["Root"].as_int(),
                Some(if scope == Scope::Machine { 2 } else { 1 })
            );
        }
        Ok(())
    }

    #[cfg(windows)]
    #[test]
    #[ignore = "installs and removes a private per-user MSI with shortcuts redirected into a temporary folder"]
    fn native_desktop_lifecycle_in_temp_folder() -> Result<()> {
        for explicit in [true, false] {
            exercise(explicit).with_context(|| format!("explicit launcher = {explicit}"))?;
        }
        Ok(())
    }

    #[cfg(windows)]
    fn exercise(explicit: bool) -> Result<()> {
        use crate::engine::{Operation::*, Options};
        use msi::{Expr, Update};
        ensure!(
            std::env::var_os("RSI_SIGN_THUMBPRINT").is_none()
                && std::env::var_os("RSI_TIMESTAMP_URL").is_none(),
            "test requires local development signing"
        );
        let root = tempfile::tempdir()?;
        let p = package(root.path(), Scope::User, explicit)?;
        let dir = root.path().join("installed");
        let path = root.path().join("app.msi");
        // Never install a link onto the user's actual desktop. Redirect the
        // complete fixture, verify the mutation, then sign the final database.
        let mut db = msi::open_rw(&path)?;
        for table in ["Shortcut", "Component"] {
            db.update_rows(
                Update::table(table)
                    .set("Directory_", "RSIDIR".into())
                    .with(Expr::col("Directory_").eq(Expr::string("DesktopFolder"))),
            )?;
        }
        db.into_inner()?.sync_all()?;
        let mut db = msi::open(&path)?;
        let mut links = db.select_rows(Select::table("Shortcut"))?;
        assert_eq!(links.next().unwrap()["Directory_"].as_str(), Some("RSIDIR"));
        assert!(links.next().is_none());
        drop(db);
        crate::sign::sign(root.path(), &path)?;
        let bundle = runtime::read(&path)?;
        let options = Options {
            silent: true,
            defer_desktop: true,
            dir: Some(dir.clone()),
            ..Options::default()
        };
        struct Cleanup<'a>(&'a Verified, &'a Options);
        impl Drop for Cleanup<'_> {
            fn drop(&mut self) {
                if state::lookup(&self.0.project).ok().flatten().is_some() {
                    let _ = runtime::run(self.0, Uninstall, self.1);
                }
            }
        }
        assert!(state::lookup(&p)?.is_none());
        let _cleanup = Cleanup(&bundle, &options);
        let link = dir.join(format!("{}.lnk", p.app.name));
        let result = runtime::run(&bundle, Install, &options)?;
        assert_eq!(result["desktop_shortcut"]["checked"], true);
        assert!(!link.exists());
        finish_desktop(&bundle, &result, false)?;
        assert!(!link.exists());
        let result = runtime::run(&bundle, Repair, &options)?;
        assert_eq!(result["desktop_shortcut"]["checked"], false);
        fs::write(dir.join("app.exe"), b"changed")?;
        assert!(finish_desktop(&bundle, &result, true).is_err());
        assert!(!link.exists());
        fs::write(dir.join("app.exe"), b"test placeholder")?;
        finish_desktop(&bundle, &result, true)?;
        assert!(link.is_file());
        fs::remove_file(&link)?;
        let result = runtime::run(&bundle, Repair, &options)?;
        assert_eq!(result["desktop_shortcut"]["checked"], true);
        assert!(link.is_file());
        finish_desktop(&bundle, &result, false)?;
        assert!(!link.exists());
        assert!(dir.join("app.exe").is_file());
        let result = runtime::run(&bundle, Reinstall, &options)?;
        assert_eq!(result["desktop_shortcut"]["checked"], false);
        finish_desktop(&bundle, &result, true)?;
        assert!(link.is_file());
        runtime::run(&bundle, Uninstall, &options)?;
        assert!(!link.exists());
        assert!(state::lookup(&p)?.is_none());
        fs::create_dir_all(&dir)?;
        fs::write(&link, b"unrelated")?;
        let result = runtime::run(&bundle, Install, &options)?;
        finish_desktop(&bundle, &result, false)?;
        runtime::run(&bundle, Uninstall, &options)?;
        assert_eq!(fs::read(&link)?, b"unrelated");
        assert!(state::lookup(&p)?.is_none());
        Ok(())
    }
}
