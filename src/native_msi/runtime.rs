use super::{CAB, PROJECT_STREAM, family, guid, product, tables::feature};
use crate::{
    driver,
    engine::{Operation, Options},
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
    // Keep the verified source locked against writes and replacement during msiexec.
    path: PathBuf,
    _dirs: Vec<File>,
    _lock: File,
}
impl Verified {
    pub fn describe(&self) -> Result<Value> {
        Ok(
            json!({"signature":self.signature,"project":self.project,"sha256":package::digest(&self.path)?,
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
    ensure!(
        db.has_stream(CAB) && db.has_stream(PROJECT_STREAM),
        "expected a native RS Installer MSI"
    );
    let mut data = Vec::new();
    db.read_stream(PROJECT_STREAM)?
        .take(8 * 1024 * 1024 + 1)
        .read_to_end(&mut data)?;
    ensure!(data.len() <= 8 * 1024 * 1024, "oversized MSI manifest");
    let project: Project = serde_json::from_slice(&data)?;
    ensure!(
        project.package_format == PackageFormat::Msi,
        "unexpected package format"
    );
    project.validate()?;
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
    Ok(Verified {
        project,
        signature,
        path,
        _dirs: dirs,
        _lock: lock,
    })
}

#[cfg(windows)]
fn installed_component(p: &Project, file: &Path) -> Result<PathBuf> {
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
        "driver component not installed for this MSI version: {}",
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
    } else {
        let bundle = read(source)?;
        verify(&bundle.signature)?;
        let directory = bundle.project.directory()?;
        (bundle.project, directory)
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
fn msiexec() -> Result<PathBuf> {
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
fn msiexec() -> Result<PathBuf> {
    anyhow::bail!("Windows Installer is required")
}

pub fn check_options(opts: &Options) -> Result<()> {
    ensure!(
        opts.dir.is_none()
            && opts.variables.is_empty()
            && opts.language.is_none()
            && opts.cache.is_none()
            && !opts.allow_build,
        "MSI uses its authored directory, language and local files. Remove EXE-only flags."
    );
    Ok(())
}
pub fn run(bundle: &Verified, op: Operation, opts: &Options) -> Result<Value> {
    let p = &bundle.project;
    check_options(opts)?;
    ensure!(
        op == Operation::Install || opts.modules.is_none(),
        "--modules is for installation only"
    );
    let mut command = std::process::Command::new(msiexec()?);
    let (verb, flag) = match op {
        Operation::Install => ("Install", "/i"),
        Operation::Repair => ("Repair", "/faums"),
        Operation::Uninstall => ("Uninstall", "/x"),
    };
    if !opts.silent {
        ensure!(
            crate::ui::confirm(&format!(
                "{verb} {} {} ({:?})?\n{}",
                p.app.name,
                p.app.version,
                p.scope,
                p.directory()?.display()
            )),
            "cancelled"
        );
    }
    command.arg(flag).arg(&bundle.path).arg("/norestart");
    command
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    if opts.silent {
        command.arg("/qn");
    } else {
        command.arg("/passive");
    }
    if let Some(ids) = &opts.modules {
        let mut selected = vec!["RsiBase".to_owned()];
        let resolved = p.resolve(Some(ids))?;
        selected.extend(resolved.iter().map(|m| feature(&m.id)));
        command.arg(format!("ADDLOCAL={}", selected.join(",")));
        let remove = p
            .modules
            .iter()
            .filter(|m| !resolved.iter().any(|s| s.id == m.id))
            .map(|m| feature(&m.id))
            .collect::<Vec<_>>();
        if !remove.is_empty() {
            command.arg(format!("REMOVE={}", remove.join(",")));
        }
    }
    let status = command
        .status()?
        .code()
        .context("Windows Installer stopped")?;
    ensure!(
        matches!(status, 0 | 3010 | 1641),
        "Windows Installer {verb} failed (msiexec {status})"
    );
    Ok(
        json!({"action":verb.to_lowercase(),"exit_code":status,"reboot_required":status!=0,
        "directory":p.directory()?,"product_code":guid(product(p)),"scope":p.scope,
        "drivers_applied":false}),
    )
}
