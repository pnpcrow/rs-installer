use super::*;
#[derive(PartialEq, Eq, Clone, Copy, Debug, Serialize, Deserialize, clap::ValueEnum)]
#[serde(rename_all = "lowercase")]
pub enum Operation {
    Install,
    Migrate,
    Update,
    Repair,
    Reinstall,
    Rollback,
    #[value(skip)]
    Uninstall,
}

#[derive(Debug, Serialize)]
pub struct Detection {
    pub installed_version: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub migration: Option<crate::migration::Found>,
    #[serde(skip)]
    pub previous_language: Option<String>,
    pub action: Operation,
    pub choices: Vec<Operation>,
    pub warning: Option<String>,
    pub modules: Vec<String>,
    /// Native MSI performs costing instead of using the shared receipt.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub missing_files: Option<usize>,
    pub repair_modules: Vec<String>,
    pub repair_build_required: bool,
}

pub fn detection(
    p: &Project,
    installed_version: Option<String>,
    modules: Vec<String>,
) -> Result<Detection> {
    use Operation::*;
    use std::cmp::Ordering;
    let choices = match &installed_version {
        None => vec![Install],
        Some(old) => match semver::Version::parse(old)?
            .cmp_precedence(&semver::Version::parse(&p.app.version)?)
        {
            Ordering::Equal => vec![Repair, Reinstall],
            Ordering::Less => vec![Update],
            Ordering::Greater => vec![Rollback],
        },
    };
    let retained: Vec<_> = modules
        .into_iter()
        .filter(|id| p.modules.iter().any(|m| m.id == *id))
        .collect();
    let resolved = if installed_version.is_none()
        || (retained.is_empty() && !p.modules.iter().any(|m| m.required))
    {
        p.resolve(None)?
    } else {
        p.resolve(Some(&retained))?
    };
    let action = choices[0];
    let warning = (action == Rollback).then(|| if p.wizard_language == "en" {
        "Rollback keeps current settings. Pre-migration settings cannot be restored and the older version may be incompatible. Back up your settings first.".into()
    } else {
        "롤백해도 현재 설정이 유지됩니다. 마이그레이션 이전 설정은 복원할 수 없으며 이전 버전과 호환되지 않을 수 있습니다. 먼저 설정을 백업하세요.".into()
    });
    Ok(Detection {
        installed_version,
        migration: None,
        previous_language: None,
        action,
        choices,
        warning,
        modules: resolved.iter().map(|m| m.id.clone()).collect(),
        missing_files: None,
        repair_modules: Vec::new(),
        repair_build_required: false,
    })
}

pub fn select_operation(
    requested: Operation,
    opts: &Options,
    detected: &Detection,
) -> Result<Operation> {
    use Operation::*;
    if opts.autoupdate {
        ensure!(
            requested == Install
                && detected.action == Update
                && opts.mode.is_none_or(|op| op == Update)
                && !opts.accept_rollback,
            "--autoupdate requires an installed app and a newer version"
        );
    }
    let action = if requested == Install {
        opts.mode.unwrap_or(detected.action)
    } else {
        ensure!(
            opts.mode.is_none() || opts.mode == Some(requested),
            "--mode conflicts with the command"
        );
        requested
    };
    if requested == Uninstall {
        ensure!(
            detected.action == Repair,
            "제거할 때는 현재 설치 버전의 패키지를 사용하세요."
        );
    } else {
        ensure!(
            detected.choices.contains(&action),
            "{action:?} is not available. Choose from {:?}",
            detected.choices
        );
    }
    ensure!(
        opts.accept_migration == (action == Migrate),
        "Migration requires a detected predecessor and explicit consent (--accept-migration)"
    );
    if action == Migrate && opts.defer_desktop {
        ensure!(
            opts.migration_preview.is_some() && opts.migration_preview == detected.migration,
            "The previous installation changed. Please reopen the installer."
        );
    }
    if action == Rollback {
        ensure!(
            opts.mode == Some(Rollback) && opts.accept_rollback,
            "downgrade blocked: {} (--mode rollback --accept-rollback)",
            detected.warning.as_deref().unwrap_or_default()
        );
    } else {
        ensure!(
            !opts.accept_rollback,
            "--accept-rollback is only valid for rollback"
        );
    }
    Ok(action)
}

/// Once a location is known, a supplied directory can only confirm it.
/// Keep the recorded spelling for file ownership and the destination lock.
pub(crate) fn fixed_directory(fixed: &Path, requested: Option<&Path>) -> Result<PathBuf> {
    let fixed: PathBuf = fixed.components().collect();
    if let Some(path) = requested {
        let supplied: PathBuf = std::path::absolute(path)?.components().collect();
        ensure!(
            supplied == fixed || supplied.as_os_str().eq_ignore_ascii_case(fixed.as_os_str()),
            "기존 설치 경로를 변경할 수 없습니다. Maintenance must use the installed directory: {}",
            fixed.display()
        );
    }
    Ok(fixed)
}

pub fn directory(p: &Project, requested: Option<&Path>) -> Result<PathBuf> {
    // Look up the app before applying --dir. Otherwise a different folder
    // could turn maintenance into a new install, even in a read-only plan.
    let registered = if p.scope == model::Scope::User
        && p.package_format == model::PackageFormat::Exe
        && let Some(dir) = integration::installed_location(&p.app.id)?
    {
        Some(dir)
    } else if cfg!(windows) {
        crate::native_msi::installed_directory(p)?
    } else {
        None
    };
    let path = if let Some(dir) = registered {
        fixed_directory(&dir, requested)?
    } else if p.package_format == model::PackageFormat::Exe
        && !p.migrations.is_empty()
        && let Some(dir) = crate::migration::discover(p, requested)?
    {
        fixed_directory(&dir, requested)?
    } else if p.scope == model::Scope::Machine {
        let dir = p.directory()?;
        fixed_directory(&dir, requested)
            .context("Machine packages use a fixed installation directory")?
    } else if let Some(dir) = requested {
        std::path::absolute(dir)?
    } else {
        p.directory()?
    };
    check_path(&path)?;
    // MSI Directory properties end with a separator. Use the same lock key
    // and maintenance path when a caller supplies the path without it.
    Ok(path.components().collect())
}

pub(crate) fn check_path(dir: &Path) -> Result<()> {
    ensure!(
        dir.is_absolute() && dir.file_name().is_some(),
        "설치 위치는 전용 하위 폴더여야 합니다."
    );
    ensure!(
        !dir.components()
            .any(|c| matches!(c, std::path::Component::ParentDir)),
        "invalid destination"
    );
    for part in dir.ancestors() {
        match part.symlink_metadata() {
            Ok(_) => {
                reject_link(part)?;
                ensure!(part.is_dir(), "expected a directory: {}", part.display());
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.into()),
        }
    }
    Ok(())
}

pub(super) fn inspect(
    p: &Project,
    dir: &Path,
    cert: Option<&str>,
) -> Result<(Detection, Option<Receipt>)> {
    check_path(dir)?;
    let old = read_receipt(dir)?;
    let detected = if let Some(r) = &old {
        ensure!(
            r.project.app.id == p.app.id && cert.is_none_or(|pin| pin == r.certificate),
            "기존 설치의 앱 ID 또는 서명자가 다릅니다."
        );
        let mut state = detection(p, Some(r.project.app.version.clone()), r.modules.clone())?;
        state.previous_language.clone_from(&r.language);
        if state.action == Operation::Repair {
            let mut missing = std::collections::BTreeSet::new();
            for file in r.files.keys() {
                let path = under(dir, file)?;
                if !path.try_exists()? {
                    missing.insert(file);
                } else {
                    ensure!(path.is_file(), "file collision: {file}");
                }
            }
            state.missing_files = Some(missing.len());
            if !missing.is_empty() {
                for m in p.resolve(Some(&state.modules))? {
                    if r.outputs
                        .get(&m.id)
                        .is_none_or(|paths| paths.iter().any(|f| missing.contains(f)))
                    {
                        state.repair_modules.push(m.id.clone());
                        state.repair_build_required |= matches!(m.source, Source::Build { .. });
                    }
                }
            }
        }
        state
    } else {
        if let Some(registered) = integration::installed_location(&p.app.id)? {
            ensure!(
                !registered.as_os_str().eq_ignore_ascii_case(dir.as_os_str()),
                "등록된 앱의 설치 기록이 손상되었거나 없습니다. 기존 파일을 확인하세요."
            );
            ensure!(
                !p.register_uninstaller,
                "이 앱은 이미 다른 위치에 등록되어 있습니다: {}",
                registered.display()
            );
        }
        let mut state = detection(p, None, vec![])?;
        if !p.migrations.is_empty()
            && let Some(found) = crate::migration::find(p)?
        {
            fixed_directory(&found.directory, Some(dir))?;
            state.action = Operation::Migrate;
            state.choices = vec![Operation::Migrate];
            state.installed_version = Some(found.version.clone());
            state.migration = Some(found);
        }
        state
    };
    Ok((detected, old))
}

pub fn detect_exe(p: &Project, dir: &Path, cert: Option<&str>) -> Result<Detection> {
    Ok(inspect(p, dir, cert)?.0)
}

pub(super) fn modules<'a>(
    p: &'a Project,
    opts: &Options,
    detected: &Detection,
    action: Operation,
) -> Result<Vec<&'a Module>> {
    let resolved = p.resolve(Some(opts.modules.as_deref().unwrap_or(&detected.modules)))?;
    if action == Operation::Repair {
        ensure!(
            resolved.len() == detected.modules.len()
                && resolved.iter().all(|m| detected.modules.contains(&m.id)),
            "복구 중 모듈 선택을 변경할 수 없습니다. --mode reinstall을 사용하세요."
        );
        return p.resolve(Some(&detected.modules));
    }
    Ok(resolved)
}
