//! The two outer formats share one signed MSI database. The inner wizard
//! carries artwork, hooks and (for user-managed installs) the actual payload.
use super::{Verified, WIZARD, read, runtime, state, tables::feature};
use crate::{
    engine::{self, Operation, Options, Report},
    model::{PackageFormat, Scope},
    package::{Bundle, digest},
};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{io, path::Path, sync::Arc};

pub fn open(db: Verified, running: Option<&Path>) -> Result<Bundle> {
    let mut package = msi::open(&db.path)?;
    let mut exe = tempfile::Builder::new().suffix(".exe").tempfile()?;
    io::copy(&mut package.read_stream(WIZARD)?, &mut exe)?;
    let path = exe.into_temp_path();
    let mut bundle = Bundle::open(&path)?;
    if let Some(binary) = running {
        // Type 2 actions are extracted by Windows under a random .tmp name.
        ensure!(
            digest(binary)? == digest(&path)?,
            "MSI action does not match the signed wizard"
        );
    }
    let mut expected = db.project.clone();
    expected.package_format = PackageFormat::Exe;
    ensure!(
        bundle.helper
            && json!(expected) == json!(bundle.source.project)
            && db.signature["certificate_sha256"] == bundle.signature["certificate_sha256"],
        "MSI wizard identity mismatch"
    );
    bundle.temporary = Some(path);
    bundle.msi = Some(Arc::new(db));
    Ok(bundle)
}

pub fn unwrap_exe(mut bundle: Bundle) -> Result<Bundle> {
    ensure!(!bundle.helper, "Open the original signed MSI");
    let Some(path) = bundle.embedded_msi()? else {
        ensure!(
            bundle.source.project.scope == Scope::User,
            "missing machine installer"
        );
        return Ok(bundle);
    };
    let mut db = read(&path)?;
    db.temporary = Some(path);
    let inner = open(db, None)?;
    ensure!(
        json!(bundle.source.project) == json!(inner.source.project)
            && bundle.signature["certificate_sha256"] == inner.signature["certificate_sha256"],
        "embedded installer identity mismatch"
    );
    Ok(inner)
}

pub fn run(
    bundle: Bundle,
    requested: Operation,
    mut opts: Options,
    report: &mut Report,
) -> Result<Value> {
    use Operation::*;
    let Some(db) = bundle.msi.clone() else {
        ensure!(
            !bundle.helper && bundle.source.project.scope == Scope::User,
            "missing MSI"
        );
        return engine::run(bundle, requested, opts, report);
    };
    // No second dialog or second progress window behind the WebView.
    if !db.managed {
        opts.silent = true;
        report(5, "Windows Installer")?;
        let result = runtime::run(&db, requested, &opts)?;
        let _ = report(100, "Windows Installer");
        return Ok(result);
    }
    crate::app_process::check_session()
        .context("Install the per-user package as a regular user")?;
    let installed = state::lookup(&db.project)?;
    let dir = engine::directory(&bundle.source.project, opts.dir.as_deref())?;
    if let Some(old) = &installed {
        ensure!(
            old.directory
                .as_ref()
                .is_some_and(|d| d == &dir || d.as_os_str().eq_ignore_ascii_case(dir.as_os_str())),
            "Use the registered installation directory"
        );
        ensure!(
            engine::is_managed(&dir)?,
            "Missing or incompatible installation receipt"
        );
    }
    engine::run_managed(bundle, requested, opts, report, &mut |op, inherited| {
        // Migrating a standalone EXE has no previous MSI product. Repair
        // deliberately retains the previous uninstaller and receipt.
        if installed.is_none() && op == Repair {
            return Ok(Value::Null);
        }
        let mut registration = inherited.clone();
        registration.silent = true;
        registration.autoupdate = false;
        registration.accept_migration = false;
        registration.migration_preview = None;
        // The engine has already enforced consent, including unchanged
        // agreements carried forward during an unattended update.
        registration.accept_license = true;
        if installed.is_none() && op != Uninstall {
            registration.mode = Some(Install);
            registration.accept_rollback = false;
        }
        runtime::run(
            &db,
            if op == Uninstall { Uninstall } else { Install },
            &registration,
        )
    })
}

/// Raw msiexec (/qn, /x or ARP) has already entered the execute sequence.
/// Never call msiexec recursively here. Only a per-user database may use it.
pub fn apply(bundle: Bundle, args: &[String], report: &mut Report) -> Result<Value> {
    crate::app_process::check_session()
        .context("MSI user actions require a regular user session")?;
    let [remove, license, build, reinstall, dir, add, reinstall_mode] = args else {
        anyhow::bail!("invalid MSI action parameters")
    };
    let db = bundle.msi.as_ref().context("missing database")?;
    ensure!(
        db.managed && db.project.scope == Scope::User,
        "expected a per-user package"
    );
    let uninstall = remove.eq_ignore_ascii_case("ALL");
    ensure!(
        uninstall || remove.is_empty(),
        "Use the wizard for module changes"
    );
    let mut opts = Options {
        silent: true,
        accept_license: license == "1",
        allow_build: build == "1",
        dir: Some(std::path::absolute(dir)?),
        ..Default::default()
    };
    if !uninstall && !add.is_empty() {
        let ids = db
            .project
            .modules
            .iter()
            .filter(|m| {
                add.eq_ignore_ascii_case("ALL") || add.split(',').any(|f| f == feature(&m.id))
            })
            .map(|m| m.id.clone())
            .collect();
        opts.modules = Some(ids);
    }
    let op = if uninstall {
        Operation::Uninstall
    } else if !reinstall.is_empty() && reinstall_mode.contains(['a', 'A']) {
        Operation::Reinstall
    } else if !reinstall.is_empty() {
        Operation::Repair
    } else {
        Operation::Install
    };
    engine::run_managed(bundle, op, opts, report, &mut |_, _| {
        Ok(json!({"direct":true}))
    })
}
