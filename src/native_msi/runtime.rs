use super::{
    CAB, LOCALIZATION_STREAM, MAX_MANIFEST_BYTES, PROJECT_STREAM, desktop, family, guid, product,
    state, tables::feature,
};
use crate::{
    driver,
    engine::{Operation, Options, select_operation},
    localization,
    model::{PackageFormat, Project, Scope, relative},
    package,
    project::SourceProject,
    sign,
};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{
    fs::File,
    io::Read,
    path::{Path, PathBuf},
};

pub fn is_msi(path: &Path) -> bool {
    path.extension()
        .is_some_and(|s| s.eq_ignore_ascii_case("msi"))
}

pub struct Verified {
    pub signature: Value,
    pub project: Project,
    maintenance: bool,
    pub managed: bool,
    pub(super) desktop: Vec<desktop::Choice>,
    pub wizard: bool,
    // Keep the verified source locked against writes and replacement during msiexec.
    pub(super) path: PathBuf,
    _dirs: Vec<File>,
    _lock: File,
    pub(super) temporary: Option<tempfile::TempPath>,
}
impl Verified {
    pub fn describe(&self) -> Result<Value> {
        Ok(
            json!({"signature":self.signature,"managed":self.managed,"wizard":self.wizard,"project":self.project,"sha256":package::digest(&self.path)?,
            "product_code":guid(product(&self.project)),"upgrade_code":guid(family(&self.project))}),
        )
    }
}

pub fn read(path: &Path) -> Result<Verified> {
    let path = std::path::absolute(path)?;
    #[cfg(windows)]
    let (dirs, lock) = (
        crate::locked::parents(path.parent().context("missing MSI parent")?)?,
        crate::locked::lock(&path, false)?,
    );
    #[cfg(not(windows))]
    let (dirs, lock) = (Vec::new(), File::open(&path)?);
    let signature = sign::verify(&path)?;
    let mut db = msi::open(&path)?;
    let wizard = db.has_stream(super::WIZARD);
    let managed = db.has_stream("RSI.Managed");
    ensure!(
        (if managed { wizard } else { db.has_stream(CAB) }) && db.has_stream(PROJECT_STREAM),
        "expected a native RS Installer MSI"
    );
    let mut data = Vec::new();
    db.read_stream(PROJECT_STREAM)?
        .take(MAX_MANIFEST_BYTES as u64 + 1)
        .read_to_end(&mut data)?;
    ensure!(data.len() <= MAX_MANIFEST_BYTES, "oversized MSI manifest");
    let mut project: Project = serde_json::from_slice(&data)?;
    let mut remaining = MAX_MANIFEST_BYTES - data.len();
    if db.has_stream(super::MIGRATIONS_STREAM) {
        ensure!(
            managed && project.migrations.is_empty(),
            "invalid MSI migrations"
        );
        data.clear();
        db.read_stream(super::MIGRATIONS_STREAM)?
            .take(remaining as u64 + 1)
            .read_to_end(&mut data)?;
        ensure!(data.len() <= remaining, "oversized MSI manifest");
        remaining -= data.len();
        project.migrations = serde_json::from_slice(&data)?;
    }
    if db.has_stream(LOCALIZATION_STREAM) {
        ensure!(
            project.localization.is_default(),
            "duplicate MSI localization"
        );
        data.clear();
        db.read_stream(LOCALIZATION_STREAM)?
            .take(remaining as u64 + 1)
            .read_to_end(&mut data)?;
        ensure!(data.len() <= remaining, "oversized MSI manifest");
        project.localization = serde_json::from_slice(&data)?;
    }
    ensure!(
        project.package_format == PackageFormat::Msi,
        "unexpected package format"
    );
    project.validate()?;
    ensure!(
        !managed || project.scope == Scope::User,
        "managed MSI requires user scope"
    );
    let mut props = std::collections::BTreeMap::new();
    for row in db.select_rows(msi::Select::table("Property").columns(&["Property", "Value"]))? {
        let name = row[0].as_str().context("invalid MSI property")?.to_owned();
        let value = row[1].as_str().context("invalid MSI value")?.to_owned();
        ensure!(
            props.insert(name, value).is_none(),
            "duplicate MSI property"
        );
    }
    for (key, expected) in [
        ("ProductCode", guid(product(&project))),
        ("UpgradeCode", guid(family(&project))),
        ("ProductVersion", project.app.version.clone()),
        ("ProductName", project.app.name.clone()),
        ("Manufacturer", project.app.publisher.clone()),
    ] {
        ensure!(props.get(key) == Some(&expected), "MSI {key} mismatch");
    }
    ensure!(
        props.get("ALLUSERS").map(String::as_str)
            == (project.scope == Scope::Machine).then_some("1"),
        "MSI scope mismatch"
    );
    let desktop = if !managed && db.has_stream(desktop::STREAM) {
        let mut data = Vec::new();
        db.read_stream(desktop::STREAM)?
            .take(8 * 1024 * 1024 + 1)
            .read_to_end(&mut data)?;
        ensure!(data.len() <= 8 * 1024 * 1024, "oversized desktop manifest");
        serde_json::from_slice(&data)?
    } else {
        Vec::new()
    };
    Ok(Verified {
        project,
        managed,
        desktop,
        wizard,
        temporary: None,
        signature,
        maintenance: props.get("RsiMaintenance").is_some_and(|v| v == "1"),
        path,
        _dirs: dirs,
        _lock: lock,
    })
}

#[cfg(windows)]
pub(super) fn installed_component(p: &Project, file: &Path) -> Result<PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::System::ApplicationInstallationAndServicing::{
        INSTALLSTATE_LOCAL, MsiGetComponentPathW,
    };
    let wide = |v: String| v.encode_utf16().chain([0]).collect::<Vec<_>>();
    let product = wide(guid(product(p)));
    let component = wide(guid(super::tables::component(p, &super::key(file))));
    let mut path = [0; 32768];
    let mut len = path.len() as u32;
    // SAFETY: the product and component identifiers are NUL-terminated.
    // The size passed to Windows is the buffer length in UTF-16 units.
    let state = unsafe {
        MsiGetComponentPathW(
            product.as_ptr(),
            component.as_ptr(),
            path.as_mut_ptr(),
            &mut len,
        )
    };
    ensure!(
        state == INSTALLSTATE_LOCAL && len > 0 && (len as usize) < path.len(),
        "component not installed for this MSI version: {}",
        file.display()
    );
    Ok(PathBuf::from(std::ffi::OsString::from_wide(
        &path[..len as usize],
    )))
}

pub fn run_driver(
    source: &Path,
    id: &str,
    apply: bool,
    verify: impl FnOnce(&Value) -> Result<()>,
) -> Result<Value> {
    let from_project = source.is_dir();
    let (project, root) = if from_project {
        let src = SourceProject::load(source)?;
        src.project.validate()?;
        (src.project, source.to_owned())
    } else if is_msi(source) {
        let bundle = read(source)?;
        verify(&bundle.signature)?;
        let directory = bundle.project.directory()?;
        (bundle.project, directory)
    } else {
        let bundle = package::Bundle::open(source)?;
        verify(&bundle.signature)?;
        let bundle = super::bridge::unwrap_exe(bundle)?;
        ensure!(bundle.msi.is_some(), "expected a machine installer");
        let directory = bundle.source.project.directory()?;
        (bundle.source.project, directory)
    };
    ensure!(
        project.scope == Scope::Machine,
        "drivers require a machine project"
    );
    let mut d = project
        .drivers
        .iter()
        .find(|d| d.id == id)
        .cloned()
        .context("unknown driver id")?;
    if !from_project {
        for name in [&mut d.inf, &mut d.catalog] {
            let rel = relative(name, false)?;
            *name = format!(
                "Drivers/{}/{}",
                d.id,
                rel.file_name().unwrap().to_string_lossy()
            );
            #[cfg(windows)]
            {
                let rel = relative(name, false)?;
                ensure!(
                    installed_component(&project, &rel)? == root.join(&rel),
                    "unexpected installed driver component location"
                );
            }
        }
    }
    driver::run(&root, &d, apply)
}

#[cfg(windows)]
pub(crate) fn msiexec() -> Result<PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::System::SystemInformation::GetSystemDirectoryW;
    let mut buf = [0; 32768];
    // SAFETY: buf is writable for exactly the number of WCHARs provided.
    let n = unsafe { GetSystemDirectoryW(buf.as_mut_ptr(), buf.len() as u32) } as usize;
    ensure!(
        n > 0 && n < buf.len(),
        "Windows system directory unavailable"
    );
    Ok(PathBuf::from(std::ffi::OsString::from_wide(&buf[..n])).join("msiexec.exe"))
}
#[cfg(not(windows))]
pub(super) fn msiexec() -> Result<PathBuf> {
    anyhow::bail!("Windows Installer is required")
}

fn check_options(opts: &Options) -> Result<()> {
    ensure!(
        !opts.autoupdate,
        "--autoupdate requires a user package with the shared engine"
    );
    ensure!(
        opts.variables.is_empty() && opts.cache.is_none() && !opts.allow_build,
        "Native components use local files and do not accept script variables or build flags."
    );
    Ok(())
}

// A late major upgrade protects settings by sharing their stable MSI
// components across releases. Refuse any transition that would orphan them,
// including a rollback to a package predating a new settings declaration.
fn check_settings(old: &Project, next: &Project) -> Result<()> {
    if old.settings.files.is_empty() && !old.registry.iter().any(|r| r.preserve) {
        return Ok(());
    }
    ensure!(
        old.app.install_dir.to_lowercase() == next.app.install_dir.to_lowercase(),
        "MSI maintenance cannot relocate preserved settings"
    );
    let files = next
        .settings
        .files
        .iter()
        .map(|name| relative(name, false).map(|path| super::key(&path)))
        .collect::<Result<std::collections::BTreeSet<_>>>()?;
    for name in &old.settings.files {
        ensure!(
            files.contains(&super::key(&relative(name, false)?)),
            "target MSI does not preserve existing setting: {name}"
        );
    }
    for previous in old.registry.iter().filter(|r| r.preserve) {
        ensure!(
            next.registry.iter().any(|r| r.preserve
                && r.key.to_lowercase() == previous.key.to_lowercase()
                && r.name.to_lowercase() == previous.name.to_lowercase()),
            "target MSI does not preserve an existing registry setting"
        );
    }
    Ok(())
}

#[cfg(windows)]
fn missing_value(scope: Scope, value: &crate::model::Registry) -> Result<bool> {
    use winreg::{
        RegKey,
        enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_QUERY_VALUE, KEY_WOW64_64KEY},
    };
    let root = if scope == Scope::User {
        HKEY_CURRENT_USER
    } else {
        HKEY_LOCAL_MACHINE
    };
    let query = RegKey::predef(root)
        .open_subkey_with_flags(&value.key, KEY_QUERY_VALUE | KEY_WOW64_64KEY)
        .and_then(|key| key.get_raw_value(&value.name));
    match query {
        Ok(_) => Ok(false),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(true),
        Err(e) => Err(e).context("cannot inspect MSI registry setting"),
    }
}
#[cfg(not(windows))]
fn missing_value(_: Scope, _: &crate::model::Registry) -> Result<bool> {
    anyhow::bail!("Windows Installer is required")
}

// Windows Installer SecureRepair resolves the original package name within
// the current source directory. The EXE extracts its MSI to a new random
// name on every run. Never probe a sibling supplied by an untrusted directory.
pub(super) fn maintenance_source(
    bundle: &Verified,
    installed: Option<&state::Installed>,
) -> Result<Option<(Verified, tempfile::TempDir)>> {
    let Some(old) = installed.filter(|old| {
        bundle
            .path
            .file_name()
            .is_none_or(|n| !n.eq_ignore_ascii_case(&old.package_name))
    }) else {
        return Ok(None);
    };
    let filename = relative(&old.package_name, false)?;
    ensure!(
        filename.components().count() == 1 && is_msi(&filename),
        "invalid installed package name"
    );
    let source = tempfile::tempdir()?;
    let path = source.path().join(filename);
    let mut dest = File::create_new(&path)?;
    std::io::copy(&mut File::open(&bundle.path)?, &mut dest)?;
    drop(dest);
    let locked = read(&path)?;
    ensure!(
        package::digest(&path)? == package::digest(&bundle.path)?,
        "repair source changed"
    );
    Ok(Some((locked, source)))
}

pub fn run(bundle: &Verified, requested: Operation, opts: &Options) -> Result<Value> {
    use Operation::*;
    let p = &bundle.project;
    if !bundle.managed {
        check_options(opts)?;
    }
    let installed = state::lookup(p)?;
    let mut detected = state::describe(p, installed.as_ref())?;
    let language = crate::engine::language(p, opts, &detected)?;
    crate::engine::translate_warning(p, &language, &mut detected);
    let mut maintenance = bundle.maintenance;
    let mut legacy_links = Vec::new();
    #[cfg(windows)]
    let mut launchers = Vec::new();
    if let Some(previous) = &installed {
        // Windows Installer 5 retains the original signed database in its cache.
        // Do not hold a file lock there while msiexec removes the old product.
        let cached = read(&previous.cached).context("cannot verify the installed MSI")?;
        ensure!(
            cached.signature["certificate_sha256"] == bundle.signature["certificate_sha256"],
            "installed MSI signing certificate mismatch"
        );
        ensure!(
            guid(product(&cached.project)) == previous.code,
            "cached MSI identity mismatch"
        );
        ensure!(
            cached.managed == bundle.managed,
            "Existing installer uses a different component model. Uninstall it first."
        );
        if requested != Uninstall {
            if !bundle.managed {
                check_settings(&cached.project, p)?;
                if !bundle.desktop.is_empty()
                    && cached.desktop.is_empty()
                    && previous.version != p.app.version
                {
                    legacy_links = desktop::legacy_links(&cached, previous);
                }
                #[cfg(windows)]
                if let Some(dir) = &previous.directory {
                    launchers = super::restart::targets(&cached, dir);
                }
            }
            if detected.action == Repair {
                maintenance = cached.maintenance;
            }
            ensure!(
                detected.action != Rollback || bundle.maintenance,
                "target MSI predates rollback support. Rebuild it with rollback support first."
            );
        }
    }
    let interactive = requested == Install && !opts.silent;
    let prompted = interactive
        && (detected.action == Rollback || (detected.action == Repair && opts.mode.is_none()));
    let selected_options;
    let opts = if interactive {
        let localized = localization::localized(p, &language);
        selected_options = crate::ui::choose_msi(&localized, &detected, opts)?;
        &selected_options
    } else {
        opts
    };
    let op = select_operation(requested, opts, &detected)?;
    ensure!(
        op != Uninstall || opts.modules.is_none(),
        "cannot select uninstall modules"
    );
    let modules = if let Some(ids) = &opts.modules {
        let resolved = p
            .resolve(Some(ids))?
            .into_iter()
            .map(|m| m.id.clone())
            .collect::<Vec<_>>();
        ensure!(
            op != Repair
                || (resolved.len() == detected.modules.len()
                    && resolved.iter().all(|id| detected.modules.contains(id))),
            "repair keeps installed modules. Use --mode reinstall to change them."
        );
        resolved
    } else {
        detected.modules.clone()
    };
    let mut command = std::process::Command::new(msiexec()?);
    let mut registry = Vec::new();
    if maintenance && !bundle.managed && op != Uninstall {
        for value in p.registry.iter().filter(|r| !r.preserve) {
            if op != Repair || missing_value(p.scope, value)? {
                registry.push(super::tables::registry_feature(&value.key, &value.name));
            }
        }
    }
    let flag = match op {
        Repair if !maintenance => "/fpums",
        Uninstall => "/x",
        Migrate => anyhow::bail!("Migration requires the shared engine"),
        Install | Update | Rollback | Reinstall | Repair => "/i",
    };
    let directory = crate::engine::directory(p, opts.dir.as_deref())?;
    ensure!(
        p.scope != Scope::Machine || directory == p.directory()?,
        "Machine packages use a fixed installation directory"
    );
    if let Some(path) = installed.as_ref().and_then(|i| i.directory.as_ref()) {
        ensure!(
            directory.as_os_str().eq_ignore_ascii_case(path.as_os_str()) || directory == *path,
            "Maintenance must use the installed directory: {}",
            path.display()
        );
    }
    if op != Uninstall && !bundle.managed {
        let parent = directory
            .ancestors()
            .find(|d| d.is_dir())
            .context("no such volume")?;
        crate::engine::check_localized_requirements(p, parent, &language)?;
    }
    if p.steps.iter().any(|s| s.kind == "license") && !matches!(op, Repair | Uninstall) {
        ensure!(
            opts.accept_license,
            "{} (--accept-license)",
            localization::text(p, &language, "needsLicense")
        );
    }
    if !opts.silent && !prompted {
        ensure!(
            crate::ui::confirm(&format!(
                "{op:?} {} {} ({:?})?\n{}\n{}",
                p.app.name,
                p.app.version,
                p.scope,
                directory.display(),
                detected.warning.as_deref().unwrap_or_default()
            )),
            "cancelled"
        );
    }
    let desktop = if op == Uninstall {
        desktop::Plan::default()
    } else {
        desktop::Plan::new(
            bundle,
            &modules,
            installed.as_ref(),
            &legacy_links,
            opts.defer_desktop,
        )?
    };
    let source = maintenance_source(
        bundle,
        installed
            .as_ref()
            .filter(|_| matches!(op, Repair | Reinstall)),
    )?;
    let path = source.as_ref().map_or(&bundle.path, |(db, _)| &db.path);
    command.arg(flag).arg(path).arg("/norestart");
    if bundle.managed {
        command.arg("RSI_ENGINE=1");
    } else if !p.localization.translations.is_empty() && op != Uninstall {
        command.arg(format!("RSI_LANGUAGE={language}"));
    }
    if opts.accept_license {
        command.arg("RSI_ACCEPT_LICENSE=1");
    }
    if p.scope == Scope::User && bundle.wizard && op != Uninstall {
        let dir = directory.to_str().context("invalid MSI directory")?;
        ensure!(!dir.contains('"'), "invalid MSI directory");
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.raw_arg(format!(r#"RSIDIR="{}""#, dir.trim_end_matches(['\\', '/'])));
        }
    }
    command
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    if opts.silent {
        command.arg("/qn");
    } else {
        command.arg("/passive");
    }
    match op {
        Install => {
            command.arg("RSI_FRESH=1");
        }
        Update | Rollback => {
            let code = &installed.as_ref().context("missing installed MSI")?.code;
            command.arg("REINSTALLMODE=amus");
            if op == Rollback {
                command
                    .arg(format!("RSI_ROLLBACK_FROM={code}"))
                    .arg("RSI_ACCEPT_ROLLBACK=1");
            } else {
                command.arg(format!("RSI_UPDATE_FROM={code}"));
            }
        }
        Reinstall => {
            // Newly selected features are installed via ADDLOCAL. REINSTALL must
            // contain only features that were already on disk and stay selected.
            let mut retained = vec!["RsiBase".to_owned()];
            retained.extend(registry.iter().cloned());
            retained.extend(desktop.install.iter().cloned());
            retained.extend(
                modules
                    .iter()
                    .filter(|id| detected.modules.contains(id))
                    .map(|id| feature(id)),
            );
            command
                .arg(format!("REINSTALL={}", retained.join(",")))
                .arg("REINSTALLMODE=amus");
        }
        Repair if maintenance => {
            let mut repair = vec!["RsiBase".to_owned()];
            repair.extend(modules.iter().map(|id| feature(id)));
            repair.extend(registry.iter().cloned());
            repair.extend(desktop.install.iter().cloned());
            command
                .arg(format!("REINSTALL={}", repair.join(",")))
                .arg("REINSTALLMODE=pums");
        }
        Repair | Uninstall | Migrate => {}
    }
    if !matches!(op, Repair | Uninstall) {
        let mut selected = vec!["RsiBase".to_owned()];
        selected.extend(registry);
        selected.extend(desktop.install.iter().cloned());
        selected.extend(modules.iter().map(|id| feature(id)));
        command.arg(format!("ADDLOCAL={}", selected.join(",")));
        let remove = p
            .modules
            .iter()
            .filter(|m| !modules.contains(&m.id))
            .map(|m| feature(&m.id))
            .chain(desktop.remove.iter().cloned())
            .collect::<Vec<_>>();
        if !remove.is_empty() {
            command.arg(format!("REMOVE={}", remove.join(",")));
        }
    }
    // A managed MSI comes here only for registration. The shared engine
    // already owns its shutdown and its post-install restart decision.
    #[cfg(windows)]
    let closed = !bundle.managed
        && matches!(op, Update | Rollback | Repair | Reinstall)
        && super::restart::shutdown(&launchers)?;
    let status = command
        .status()?
        .code()
        .context("Windows Installer stopped")?;
    ensure!(
        matches!(status, 0 | 3010 | 1641),
        "Windows Installer {op:?} failed (msiexec {status})"
    );
    if status == 0 {
        let current = state::lookup(p)?;
        let expected = (op != Uninstall).then_some(p.app.version.as_str());
        ensure!(
            current.as_ref().map(|v| v.version.as_str()) == expected,
            "unexpected registered MSI version after {op:?}"
        );
    }
    let mut result = json!({"action":op,"language":language,"exit_code":status,"reboot_required":status!=0,
        "directory":directory,"product_code":guid(product(p)),"scope":p.scope,
        "installed_version":detected.installed_version,"previous_version":detected.installed_version,
        "version":p.app.version,"warning":detected.warning,"modules":modules,
        "drivers_applied":false});
    if status == 0
        && let Some(prompt) = desktop.prompt(bundle, &modules, &directory)
    {
        result["desktop_shortcut"] = prompt;
    }
    #[cfg(windows)]
    if status == 0
        && opts.defer_desktop
        && closed
        && super::restart::target(bundle, &modules, &directory).is_some()
    {
        result["restart_app"] = json!(true);
    }
    Ok(result)
}
