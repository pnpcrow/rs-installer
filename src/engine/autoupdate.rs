//! Close verified executables belonging to the old installation only after
//! staging succeeds. The new signed payload determines the sole restart target.
use super::*;
use crate::app_process;
use std::{
    io::{Read, Seek, SeekFrom},
    process::{Command, Stdio},
};

pub(super) fn source_license(p: &Project) -> Option<String> {
    p.steps.iter().find(|s| s.kind == "license").map(|s| {
        let uses = |token: &str| s.title.contains(token) || s.body.contains(token);
        let data = json!([
            s.title,
            s.body,
            uses("{name}").then_some(&p.app.name),
            uses("{publisher}").then_some(&p.app.publisher),
            uses("{version}").then_some(&p.app.version),
            uses("{description}").then_some(&p.app.description)
        ]);
        hex::encode(Sha256::digest(data.to_string()))
    })
}

/// Compare what was actually shown as well as the author's original terms:
/// a stale translation must not silently authorize a changed agreement.
pub(super) fn consent_required(
    source: &Project,
    localized: &Project,
    previous: Option<&Receipt>,
    op: Operation,
    auto: bool,
) -> bool {
    if requires_license(localized, previous, op, auto) {
        return true;
    }
    if !auto || op != Operation::Update || !source.steps.iter().any(|s| s.kind == "license") {
        return false;
    }
    previous.is_some_and(|r| {
        if source.steps.iter().any(|s| {
            s.kind == "license"
                && (s.title.contains("{directory}") || s.body.contains("{directory}"))
        }) {
            return true;
        }
        let old = r
            .source_license_sha256
            .clone()
            .or_else(|| source_license(&r.project));
        old != source_license(source)
    })
}

fn requires_license(p: &Project, previous: Option<&Receipt>, op: Operation, auto: bool) -> bool {
    // Repair uses the existing receipt, never adopting terms from a rebuilt
    // installer. Uninstall removes that receipt without installing anything.
    if matches!(op, Operation::Repair | Operation::Uninstall) {
        return false;
    }
    let Some(license) = p.steps.iter().find(|s| s.kind == "license") else {
        return false;
    };
    let Some(old) = previous.map(|r| &r.project) else {
        return true;
    };
    if !auto || op != Operation::Update {
        return true;
    }
    if !old
        .steps
        .iter()
        .any(|s| s.kind == "license" && s.title == license.title && s.body == license.body)
    {
        return true;
    }

    // Match the single-pass substitutions in the wizard's insertVariables.
    // A token-free version bump must not prompt, but changed displayed terms
    // do. Receipts don't record the path shown when the license was accepted.
    let uses = |token: &str| license.title.contains(token) || license.body.contains(token);
    uses("{directory}")
        || (p.app.name != old.app.name && uses("{name}"))
        || (p.app.publisher != old.app.publisher && uses("{publisher}"))
        || (p.app.version != old.app.version && uses("{version}"))
        || (p.app.description != old.app.description && uses("{description}"))
}

pub(super) fn confirm(p: &Project, silent: bool, lang: &str) -> Result<()> {
    app_process::check_session()?;
    let notice = p.autoupdate.notice.trim();
    if !notice.is_empty() {
        ensure!(
            !silent,
            "This update requires confirmation. Run --autoupdate without --silent."
        );
        let prompt = localization::text(p, lang, "updatePrompt");
        ensure!(
            crate::ui::confirm(&format!(
                "{} {}\n\n{notice}\n\n{prompt}",
                p.app.name, p.app.version
            )),
            "Update cancelled"
        );
    }
    Ok(())
}

fn is_exe(name: &str) -> bool {
    name.to_ascii_lowercase().ends_with(".exe")
}

fn configured(p: &Project) -> Option<&str> {
    if !p.autoupdate.executable.is_empty() {
        return Some(&p.autoupdate.executable);
    }
    ["start_menu", "desktop"].into_iter().find_map(|location| {
        p.shortcuts
            .iter()
            .find(|s| s.location == location && is_exe(&s.path))
            .map(|s| s.path.as_str())
    })
}

fn entry<'a>(p: &Project, outputs: &'a BTreeMap<String, Vec<String>>) -> Result<&'a str> {
    let settings = settings::paths(p);
    let mut candidates = outputs
        .values()
        .flatten()
        .map(String::as_str)
        .filter(|s| is_exe(s) && !settings.contains(&settings::key(s)));
    if let Some(name) = configured(p) {
        return candidates
            .find(|s| settings::key(s) == settings::key(name))
            .with_context(|| format!("Restart EXE is not a selected module file: {name}"));
    }
    let name = candidates
        .next()
        .context("No EXE to restart. Set autoupdate.executable")?;
    ensure!(
        candidates.next().is_none(),
        "Multiple executables. Set autoupdate.executable"
    );
    Ok(name)
}

// Keep verified paths stable until we finish enumerating/stopping the app.
// The updater does not accept process names, arbitrary executable paths or PIDs.
#[derive(Default)]
struct Installed {
    paths: Vec<PathBuf>,
    #[cfg(windows)]
    locks: Vec<File>,
}

impl Installed {
    fn load(dir: &Path, old: &Receipt, strict: bool) -> Result<Self> {
        let mut result = Self::default();
        let settings = settings::paths(&old.project);
        #[cfg(windows)]
        let mut directories = std::collections::BTreeSet::new();
        for (name, expected) in &old.files {
            if !is_exe(name) || settings.contains(&settings::key(name)) {
                continue;
            }
            let path = under(dir, name)?;
            if !path.try_exists()? {
                continue;
            }
            #[cfg(windows)]
            {
                let parents: Vec<_> = path
                    .ancestors()
                    .skip(1)
                    .take_while(|d| d.file_name().is_some())
                    .collect();
                for parent in parents.into_iter().rev() {
                    if directories.insert(parent.to_owned()) {
                        result.locks.push(crate::locked::lock(parent, true)?);
                    }
                }
                result.locks.push(crate::locked::lock(&path, false)?);
            }
            if digest(&path)? != *expected {
                // Ordinary repair preserves modified files and reinstall can
                // replace them. Never target a modified executable for shutdown.
                ensure!(
                    !strict && app_process::running(std::slice::from_ref(&path))?.is_empty(),
                    "Installed executable changed: {name}. Close it manually."
                );
                continue;
            }
            result.paths.push(path);
        }
        Ok(result)
    }
}

pub(super) fn plan(p: &Project, dir: &Path, old: &Receipt) -> Result<Value> {
    app_process::check_session()?;
    let installed = Installed::load(dir, old, true)?;
    let running = app_process::running(&installed.paths)?;
    // A single executable may be determined only after extraction (e.g. OTA).
    Ok(
        json!({"executable":configured(p), "running_pids":running, "notice":p.autoupdate.notice,
        "requires_confirmation":!p.autoupdate.notice.trim().is_empty(),
        "timeout_secs":p.autoupdate.timeout_secs, "force_close":p.autoupdate.force_close}),
    )
}

pub(crate) fn check_image(path: &Path) -> Result<()> {
    let mut f = File::open(path)?;
    let mut header = [0; 64];
    f.read_exact(&mut header)?;
    let offset = u32::from_le_bytes(header[60..64].try_into()?) as u64;
    f.seek(SeekFrom::Start(offset))?;
    let mut pe = [0; 24];
    f.read_exact(&mut pe)?;
    // IMAGE_FILE_EXECUTABLE_IMAGE and not IMAGE_FILE_DLL.
    ensure!(
        &header[..2] == b"MZ" && &pe[..4] == b"PE\0\0" && pe[22] & 2 != 0 && pe[23] & 0x20 == 0,
        "Invalid restart executable"
    );
    Ok(())
}

pub(super) struct Restart {
    name: String,
    hash: String,
}

pub(super) struct Closed {
    installed: Installed,
    pids: Vec<u32>,
}

impl Closed {
    // A watchdog could have started the old program while preferences were
    // being migrated. Release file locks only when ready for replacement.
    pub(super) fn verify(self) -> Result<Vec<u32>> {
        ensure!(
            self.installed.paths.is_empty()
                || app_process::running(&self.installed.paths)?.is_empty(),
            "The app restarted during installation. Close it and try again."
        );
        Ok(self.pids)
    }
}

pub(super) fn prepare_auto(
    p: &Project,
    dir: &Path,
    old: &Receipt,
    stage: &Path,
    files: &BTreeMap<String, String>,
    outputs: &BTreeMap<String, Vec<String>>,
) -> Result<Restart> {
    let name = entry(p, outputs)?;
    let hash = files
        .get(name)
        .context("missing staged restart executable")?
        .clone();
    check_image(&under(stage, name)?).context("Cannot restart this payload")?;

    // Detect conflicts before asking the app to close. The transaction repeats
    // the checks when replacing files, including changes made during shutdown.
    let managed: BTreeMap<_, _> = old
        .files
        .iter()
        .map(|(k, v)| (settings::key(k), v))
        .collect();
    let protected = settings::paths(p);
    for file in files.keys() {
        let path = under(dir, file)?;
        let key = settings::key(file);
        if !path.try_exists()? {
            continue;
        }
        ensure!(path.is_file(), "File collision: {file}");
        if !protected.contains(&key) {
            let expected = managed
                .get(&key)
                .with_context(|| format!("Unmanaged file: {file}"))?;
            ensure!(digest(&path)? == **expected, "Modified file: {file}");
        }
    }
    Ok(Restart {
        name: name.to_owned(),
        hash,
    })
}

pub(super) fn shutdown(p: &Project, dir: &Path, old: &Receipt, strict: bool) -> Result<Closed> {
    let installed = Installed::load(dir, old, strict)?;
    let auto = &p.autoupdate;
    let pids = if installed.paths.is_empty() {
        Vec::new()
    } else {
        app_process::shutdown(&installed.paths, auto.timeout_secs, auto.force_close)?
    };
    Ok(Closed { installed, pids })
}

impl Restart {
    // An interactive installation can still succeed when the selected modules
    // have no unambiguous launcher. Never infer one from a process name or PID.
    pub(super) fn candidate(
        p: &Project,
        outputs: &BTreeMap<String, Vec<String>>,
    ) -> Option<String> {
        entry(p, outputs).ok().map(str::to_owned)
    }

    pub(super) fn offer(dir: &Path, name: &str, files: &BTreeMap<String, String>) -> Option<Value> {
        let expected = files.get(name)?;
        let path = under(dir, name).ok()?;
        check_image(&path).ok()?;
        if digest(&path).ok()? != *expected {
            return None;
        }
        Some(
            json!({"path":name, "sha256":expected, "receipt_sha256":digest(&dir.join(RECEIPT)).ok()?}),
        )
    }

    pub(super) fn launch(self, dir: &Path, args: &[String], closed: Vec<u32>) -> Result<Value> {
        let pid = self.spawn(dir, args, false)?;
        Ok(json!({"executable":self.name,"closed_pids":closed,"restarted":true,"pid":pid}))
    }

    fn spawn(&self, dir: &Path, args: &[String], skip_running: bool) -> Result<Option<u32>> {
        let exe = under(dir, &self.name)?;
        let cwd = exe.parent().context("missing app folder")?;
        #[cfg(windows)]
        let _parents = crate::locked::parents(cwd)?;
        #[cfg(windows)]
        let _locked = crate::locked::lock(&exe, false)?;
        ensure!(digest(&exe)? == self.hash, "Restart executable changed");
        if skip_running && !app_process::running(std::slice::from_ref(&exe))?.is_empty() {
            return Ok(None);
        }
        let child = Command::new(&exe)
            .current_dir(cwd)
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .with_context(|| format!("Cannot start {}", exe.display()))?;
        // Do not wait for a desktop application to exit.
        let pid = child.id();
        drop(child);
        Ok(Some(pid))
    }
}

#[cfg(windows)]
pub(crate) fn launch_installed(dir: &Path, name: &str, hash: &str, args: &[String]) -> Result<()> {
    app_process::check_session()?;
    let target = Restart {
        name: name.to_owned(),
        hash: hash.to_owned(),
    };
    target.spawn(dir, args, true).map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn template() -> Project {
        serde_json::from_str(crate::project::TEMPLATE).unwrap()
    }

    #[test]
    fn restart_is_an_unambiguous_module_file() {
        let mut p = template();
        let mut outputs = BTreeMap::from([(
            "app".into(),
            vec!["bin/Main.EXE".into(), "README.txt".into()],
        )]);
        assert_eq!(entry(&p, &outputs).unwrap(), "bin/Main.EXE");
        outputs.insert("helper".into(), vec!["helper.exe".into()]);
        assert!(entry(&p, &outputs).is_err());
        for (location, path) in [("desktop", "helper.exe"), ("start_menu", r"bin\main.exe")] {
            p.shortcuts.push(model::Shortcut {
                name: "Notes".into(),
                location: location.into(),
                path: path.into(),
            });
        }
        assert_eq!(entry(&p, &outputs).unwrap(), "bin/Main.EXE");
        p.autoupdate.executable = "helper.exe".into();
        assert_eq!(entry(&p, &outputs).unwrap(), "helper.exe");
        p.settings.files = vec!["HELPER.exe".into()];
        assert!(entry(&p, &outputs).is_err());
        assert!(p.validate().is_err());
        p.autoupdate.executable = "unmanaged.exe".into();
        assert!(entry(&p, &outputs).is_err());
    }

    #[test]
    fn legacy_defaults_and_invalid_policy() {
        let mut legacy = json!(template());
        legacy.as_object_mut().unwrap().remove("autoupdate");
        let mut p: Project = serde_json::from_value(legacy).unwrap();
        assert!(!p.autoupdate.force_close && p.autoupdate.notice.is_empty());
        assert_eq!(p.autoupdate.timeout_secs, 15);
        assert!(p.validate().is_ok());
        for invalid in [
            "../app.exe",
            "C:/app.exe",
            "app.exe:extra.exe",
            "run.cmd",
            "x\0.exe",
        ] {
            p.autoupdate.executable = invalid.into();
            assert!(p.validate().is_err(), "{invalid:?}");
        }
        p.autoupdate.executable.clear();
        for invalid in [0, 121] {
            p.autoupdate.timeout_secs = invalid;
            assert!(p.validate().is_err());
        }
        p.autoupdate.timeout_secs = 120;
        p.autoupdate.args = vec!["--title".into(), "공백 포함".into()];
        assert!(p.validate().is_ok());
        p.autoupdate.args.push("\0".into());
        assert!(p.validate().is_err());
    }

    fn licensed_project(title: &str, body: &str) -> Project {
        let mut p = template();
        p.steps.insert(
            1,
            model::Step {
                kind: "license".into(),
                title: title.into(),
                body: body.into(),
                next: String::new(),
            },
        );
        p
    }

    fn receipt(p: &Project) -> Receipt {
        serde_json::from_value(json!({
            "project":p,"modules":[],"files":{},"certificate":"test","package":"test"
        }))
        .unwrap()
    }

    #[test]
    fn auto_update_checks_original_and_displayed_translations() {
        let mut p = licensed_project("약관", "기본 약관");
        p.localization=serde_json::from_value(json!({"translations":{
            "en":{"name":"English","base":"en","strings":{"step.license.title":"Terms","step.license.body":"Agreement"}}
        }})).unwrap();
        let mut old = receipt(&localization::localized(&p, "en"));
        old.source_license_sha256 = source_license(&p);
        let needs = |p: &Project, tag: &str| {
            consent_required(
                p,
                &localization::localized(p, tag),
                Some(&old),
                Operation::Update,
                true,
            )
        };
        p.app.version = "2.0.0".into();
        assert!(!needs(&p, "en"));
        assert!(needs(&p, "ko"));
        let mut translated = p.clone();
        translated
            .localization
            .translations
            .get_mut("en")
            .unwrap()
            .strings
            .insert("step.license.body".into(), "Updated terms".into());
        assert!(needs(&translated, "en"));
        p.steps
            .iter_mut()
            .find(|s| s.kind == "license")
            .unwrap()
            .body = "개정된 약관".into();
        assert!(needs(&p, "en"));
    }

    #[test]
    fn consent_is_carried_only_for_unchanged_license_and_automatic_update() {
        use Operation::*;
        let mut p = licensed_project("Terms", "First agreement");
        let previous = receipt(&p);
        p.app.version = "2.0.0".into();
        assert!(!requires_license(&template(), None, Install, false));
        assert!(requires_license(&p, None, Install, false));
        assert!(requires_license(&p, None, Update, true));
        assert!(requires_license(
            &p,
            Some(&receipt(&template())),
            Update,
            true
        ));
        for mode in [Update, Reinstall, Rollback] {
            assert!(requires_license(&p, Some(&previous), mode, false));
        }
        assert!(!requires_license(&p, Some(&previous), Update, true));
        p.steps[1].body.push_str(" and new terms");
        assert!(requires_license(&p, Some(&previous), Update, true));
        assert!(!requires_license(&p, Some(&previous), Repair, false));
        assert!(!requires_license(&p, Some(&previous), Uninstall, false));
    }

    #[test]
    fn auto_updates_compare_the_values_displayed_in_terms() {
        for token in [
            "{name}",
            "{publisher}",
            "{version}",
            "{description}",
            "{directory}",
        ] {
            let mut p = licensed_project("Terms", "First agreement");
            if token == "{name}" {
                p.steps[1].title.push_str(token);
            } else {
                p.steps[1].body.push_str(token);
            }
            let previous = receipt(&p);
            let consent =
                |p: &Project| requires_license(p, Some(&previous), Operation::Update, true);
            assert_eq!(consent(&p), token == "{directory}", "{token}");
            match token {
                "{name}" => p.app.name.push('2'),
                "{publisher}" => p.app.publisher.push('2'),
                "{version}" => p.app.version = "2.0.0".into(),
                "{description}" => p.app.description.push('2'),
                _ => {}
            }
            assert!(consent(&p), "{token}");
        }
    }
}
