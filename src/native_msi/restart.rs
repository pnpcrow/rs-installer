//! Native components have no shared-engine receipt. The cached signed MSI
//! records launcher hashes even when its desktop shortcut feature is off.
use super::{Verified, desktop, desktop::Choice, key, runtime};
use crate::{
    app_process, locked,
    model::{AutoUpdate, Project, relative, under},
    package::digest,
};
use anyhow::{Context, Result, ensure};
use serde_json::Value;
use std::path::{Path, PathBuf};

fn eligible(p: &Project, item: &Choice) -> bool {
    let name = key(Path::new(&item.link.path));
    crate::desktop::is_launcher(&item.link)
        && !p
            .settings
            .files
            .iter()
            .chain(p.services.iter().map(|s| &s.path))
            .any(|s| key(Path::new(s)) == name)
}

fn component(p: &Project, item: &Choice, dir: &Path) -> Option<PathBuf> {
    let path = under(dir, &item.link.path).ok()?;
    let file = relative(&item.link.path, false).ok()?;
    let installed = runtime::installed_component(p, &file).ok()?;
    (path == installed || path.as_os_str().eq_ignore_ascii_case(installed.as_os_str()))
        .then_some(path)
}

/// Resolve against the old product before dropping its database lock. The
/// incoming package may have different modules and executable names.
pub(super) fn targets(old: &Verified, dir: &Path) -> Vec<(PathBuf, String)> {
    if old.managed || app_process::check_session().is_err() {
        return Vec::new();
    }
    old.desktop
        .iter()
        .filter(|item| eligible(&old.project, item))
        .filter_map(|item| Some((component(&old.project, item, dir)?, item.sha256.clone())))
        .collect()
}

/// Leave missing or locally modified components to Windows Installer. Keep
/// verified paths locked until the application has exited, never into msiexec.
pub(super) fn shutdown(targets: &[(PathBuf, String)]) -> Result<bool> {
    let mut locks = Vec::new();
    let mut paths = Vec::new();
    for (path, hash) in targets {
        if !path.is_file() || paths.contains(path) {
            continue;
        }
        let parents = locked::parents(path.parent().context("missing application directory")?)?;
        let file = locked::lock(path, false)?;
        if digest(path)? != *hash {
            continue;
        }
        locks.extend(parents);
        locks.push(file);
        paths.push(path.clone());
    }
    Ok(!paths.is_empty()
        && !app_process::shutdown(&paths, AutoUpdate::default().timeout_secs, false)?.is_empty())
}

fn unique<'a>(p: &Project, items: &'a [Choice], modules: &[String]) -> Option<&'a Choice> {
    let mut selected = items
        .iter()
        .filter(|item| modules.contains(&item.module) && eligible(p, item));
    let first = selected.next()?;
    selected
        .all(|item| item.link.path == first.link.path && item.sha256 == first.sha256)
        .then_some(first)
}

pub(super) fn target<'a>(
    bundle: &'a Verified,
    modules: &[String],
    dir: &Path,
) -> Option<&'a Choice> {
    let item = unique(&bundle.project, &bundle.desktop, modules)?;
    let path = component(&bundle.project, item, dir)?;
    crate::engine::check_image(&path).ok()?;
    (digest(&path).ok()? == item.sha256).then_some(item)
}

pub fn finish_wizard(
    bundle: &Verified,
    result: &Value,
    desktop: Option<bool>,
    restart: bool,
) -> Result<()> {
    ensure!(
        !bundle.managed && desktop.is_some() == result["desktop_shortcut"].is_object(),
        "invalid native installer finish options"
    );
    if !restart {
        return desktop.map_or(Ok(()), |checked| {
            super::finish_desktop(bundle, result, checked)
        });
    }
    ensure!(
        result["restart_app"] == true && result["exit_code"] == 0,
        "no pending application restart"
    );
    if let Some(checked) = desktop
        && !desktop::apply(bundle, result, checked)?
    {
        return Ok(());
    }
    let (dir, current) = desktop::verified_install(bundle, result)?;
    let item = target(bundle, &current.modules, dir)
        .context("installed application changed or is missing")?;
    crate::engine::launch_installed(dir, &item.link.path, &item.sha256, &[])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Shortcut;

    #[test]
    fn only_one_selected_non_service_launcher_is_restartable() -> Result<()> {
        let mut p: Project = serde_json::from_str(crate::project::TEMPLATE)?;
        let item = |module: &str, path: &str| Choice {
            link: Shortcut {
                name: "App".into(),
                location: "desktop".into(),
                path: path.into(),
            },
            module: module.into(),
            explicit: false,
            sha256: "a".into(),
        };
        let items = [item("core", "bin/App.exe"), item("extra", "extra.exe")];
        let core = ["core".to_owned()];
        assert!(unique(&p, &items, &[]).is_none());
        assert!(unique(&p, &items, &core).is_some());
        assert!(unique(&p, &items, &["core".into(), "extra".into()]).is_none());
        p.settings.files.push(r"bin\app.exe".into());
        assert!(unique(&p, &items, &core).is_none());
        p.settings.files.clear();
        p.services.push(serde_json::from_value(serde_json::json!({
            "name":"svc", "display_name":"Service", "path":"bin/App.exe"
        }))?);
        assert!(unique(&p, &items, &core).is_none());
        Ok(())
    }
}
