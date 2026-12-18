use crate::{
    hooks::{Event, Hook, Hooks},
    integration,
    model::{self, Module, Project, RECEIPT, Source, reject_link, relative, under},
    package::{Bundle, digest, new_file},
    project::{save_json, walk},
    remote,
    transaction::Changes,
};
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
mod autoupdate;
mod desktop_choice;
mod maintenance;
mod settings;
#[cfg(windows)]
pub use desktop_choice::finish_desktop;
#[cfg(windows)]
pub(crate) use maintenance::fixed_directory;
pub use maintenance::{Detection, Operation, detect_exe, detection, directory, select_operation};
use std::{
    collections::BTreeMap,
    env,
    fs::{self, File},
    io::{self, Write},
    path::{Path, PathBuf},
};

pub type Report<'a> = dyn FnMut(u8, &str) -> Result<()> + 'a;
type Register<'a> = dyn FnMut(Operation, &Options) -> Result<Value> + 'a;

#[derive(Default, Clone, clap::Args)]
pub struct Options {
    /// The interactive wizard collects the desktop choice after installation.
    #[arg(skip)]
    pub defer_desktop: bool,
    /// Set the language of built-in controls (authored copy is unchanged)
    #[arg(long,value_parser=["ko","en"])]
    pub language: Option<String>,
    /// Non-secret script input, repeated as --var name=value
    #[arg(long="var",value_parser=parse_variable)]
    pub variables: Vec<(String, String)>,
    /// Installation directory. Maintenance must use the existing location.
    #[arg(long)]
    pub dir: Option<PathBuf>,
    /// Select optional module IDs in addition to required modules
    #[arg(long, value_delimiter = ',')]
    pub modules: Option<Vec<String>>,
    /// Keep downloaded archives in this directory for reuse. Online installs
    /// without --cache use disposable storage.
    #[arg(long)]
    pub cache: Option<PathBuf>,
    #[arg(long)]
    pub offline: bool,
    #[arg(long)]
    pub accept_license: bool,
    /// Trust selected source modules to run their build tools as this user
    #[arg(long)]
    pub allow_build: bool,
    #[arg(long)]
    pub silent: bool,
    /// Update a previous installation unattended, then restart the app (install/plan only)
    #[arg(long)]
    pub autoupdate: bool,
    /// Choose a compatible operation. Default is detection by installed version.
    #[arg(long, value_enum)]
    pub mode: Option<Operation>,
    /// Acknowledge that rollback keeps migrated settings, which older apps may not read
    #[arg(long)]
    pub accept_rollback: bool,
}

fn parse_variable(value: &str) -> std::result::Result<(String, String), String> {
    let (key, text) = value.split_once('=').ok_or("expected name=value")?;
    if !model::id_ok(key) {
        return Err("invalid name".into());
    }
    Ok((key.into(), text.into()))
}
#[derive(Serialize, Deserialize)]
struct Receipt {
    project: Project,
    /// None for old or unattended installs with no interactive decision.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    desktop_shortcut: Option<bool>,
    /// The MSI product owns registration and removal of this installation.
    #[serde(default)]
    managed: bool,
    modules: Vec<String>,
    certificate: String,
    package: String,
    files: BTreeMap<String, String>,
    /// Each module's payload paths, excluding JS outputs. Older receipts have no map.
    #[serde(default)]
    outputs: BTreeMap<String, Vec<String>>,
    /// Protected paths absent from this version's payload, e.g. after rollback.
    #[serde(default)]
    retained_settings: Vec<String>,
    #[serde(default)]
    settings_version: Option<String>,
    #[serde(default, skip_serializing)]
    legacy_protection: Option<LegacyProtection>,
    #[serde(default)]
    variables: BTreeMap<String, String>,
}

pub fn is_managed(dir: &Path) -> Result<bool> {
    Ok(read_receipt(dir)?.is_some_and(|r| r.managed))
}

/// Read-only verification against the installation receipt. Never run package code here.
pub fn audit(dir: &Path) -> Result<Value> {
    reject_link(dir)?;
    let receipt = read_receipt(dir)?.context("missing receipt")?;
    let mut missing = Vec::new();
    let mut changed = Vec::new();
    let mut customized = Vec::new();
    let settings = settings::paths(&receipt.project);
    for (name, expected) in &receipt.files {
        let path = under(dir, name)?;
        if !path.is_file() {
            missing.push(name);
        } else if digest(&path)? != *expected {
            if settings.contains(&settings::key(name)) {
                customized.push(name);
            } else {
                changed.push(name);
            }
        }
    }
    Ok(
        json!({"app":receipt.project.app,"modules":receipt.modules,"package_sha256":receipt.package,
        "healthy":changed.is_empty() && missing.is_empty(),"missing":missing,"changed":changed,"customized_settings":customized,"checked":receipt.files.len()}),
    )
}
fn read_receipt(dir: &Path) -> Result<Option<Receipt>> {
    let path = dir.join(RECEIPT);
    if let Err(e) = path.symlink_metadata() {
        if e.kind() != io::ErrorKind::NotFound {
            return Err(e.into());
        }
        return Ok(None);
    }
    reject_link(&path)?;
    let mut receipt: Receipt = serde_json::from_reader(File::open(path)?)?;
    if let Some(protection) = receipt.legacy_protection.take() {
        receipt.project.settings.files = protection.files;
        for r in &mut receipt.project.registry {
            r.preserve = protection
                .registry
                .iter()
                .any(|(k, n)| *k == r.key && *n == r.name);
        }
    }
    receipt.project.validate_receipt()?;
    ensure!(
        receipt.project.package_format == model::PackageFormat::Exe,
        "expected EXE receipt"
    );
    receipt.project.resolve(Some(&receipt.modules))?;
    for file in receipt.files.keys().chain(&receipt.retained_settings) {
        relative(file, false)?;
    }
    Ok(Some(receipt))
}

// The Windows uninstaller is the signed EXE itself. Previously shipped 0.2
// uninstallers accept new receipt fields but reject unknown Project fields.
#[derive(Deserialize)]
struct LegacyProtection {
    files: Vec<String>,
    registry: Vec<(String, String)>,
}
fn save_receipt(path: &Path, r: &Receipt, legacy: bool) -> Result<()> {
    // Launch policy always comes from the incoming signed package. Omit it
    // from receipts so cached pre-0.4 uninstallers can still parse them.
    let mut out = serde_json::to_value(r)?;
    let fields = out["project"].as_object_mut().context("invalid receipt")?;
    fields.remove("autoupdate");
    fields.remove("icon");
    // Download trust always comes from the signed package. Keep receipts
    // readable by earlier uninstallers that reject unknown module fields.
    for module in fields["modules"]
        .as_array_mut()
        .context("invalid modules")?
    {
        module
            .as_object_mut()
            .context("invalid module")?
            .remove("tls");
    }
    // The wizard reads its artwork from the package, never the receipt.
    // Pre-0.5 cached uninstallers reject unknown theme fields.
    let theme = fields["theme"].as_object_mut().context("invalid theme")?;
    theme.retain(|k, _| {
        matches!(
            k.as_str(),
            "accent" | "background" | "foreground" | "sidebar" | "radius" | "layout" | "font"
        )
    });
    if theme["layout"] == "poster" {
        theme.insert("layout".into(), json!("sidebar"));
    }
    if !legacy {
        return save_json(path, &out);
    }
    let keys = r
        .project
        .registry
        .iter()
        .filter(|e| e.preserve)
        .map(|e| (&e.key, &e.name))
        .collect::<Vec<_>>();
    out["legacy_protection"] = json!({"files":r.project.settings.files,"registry":keys});
    let project = out["project"].as_object_mut().context("invalid receipt")?;
    project.remove("settings");
    for r in project["registry"]
        .as_array_mut()
        .context("invalid registry")?
    {
        r.as_object_mut()
            .context("invalid registry entry")?
            .remove("preserve");
    }
    save_json(path, &out)
}

pub(crate) fn check_requirements(project: &Project, parent: &Path) -> Result<()> {
    let req = &project.requirements;
    #[cfg(windows)]
    if req.min_free_mb > 0 {
        use windows::{Win32::Storage::FileSystem::GetDiskFreeSpaceExW, core::HSTRING};
        let mut free = 0u64;
        // SAFETY: the directory string lives for the call, and free is a valid writable u64.
        unsafe {
            GetDiskFreeSpaceExW(
                &HSTRING::from(parent.as_os_str()),
                Some(&mut free),
                None,
                None,
            )?;
        }
        ensure!(
            free / 1024 / 1024 >= req.min_free_mb,
            "디스크 여유 공간 부족 ({} MiB 필요)",
            req.min_free_mb
        );
    }
    for name in &req.tools {
        let path = env::var_os("PATH").unwrap_or_default();
        ensure!(
            env::split_paths(&path)
                .filter(|d| d.is_absolute())
                .any(|d| d.join(name).is_file() || d.join(format!("{name}.exe")).is_file()),
            "필수 도구를 찾지 못했습니다: {name}"
        );
    }
    Ok(())
}

pub fn plan(p: &Project, opts: &Options, cert: Option<&str>) -> Result<Value> {
    let dir = directory(p, opts.dir.as_deref())?;
    let native = p.package_format == model::PackageFormat::Msi || p.scope == model::Scope::Machine;
    let (detected, previous) = if native {
        (crate::native_msi::detect(p)?, None)
    } else {
        maintenance::inspect(p, &dir, cert)?
    };
    let auto = if opts.autoupdate {
        select_operation(Operation::Install, opts, &detected)?;
        Some(autoupdate::plan(
            p,
            &dir,
            previous.as_ref().context("missing installation")?,
        )?)
    } else {
        None
    };
    let action = opts.mode.unwrap_or(detected.action);
    ensure!(
        detected.choices.contains(&action),
        "requested operation is not available: {:?}",
        detected.choices
    );
    let modules = maintenance::modules(p, opts, &detected, action)?;
    let build = if action == Operation::Repair {
        detected.repair_build_required
    } else {
        modules
            .iter()
            .any(|m| matches!(m.source, Source::Build { .. }))
    };
    Ok(
        json!({"app":p.app,"directory":dir,"detection":detected,"action":action,
        "requires_rollback_consent":action == Operation::Rollback, "settings":p.settings,
        "package_format":p.package_format,"scope":p.scope,"services":p.services,"drivers":p.drivers,
        "requires_admin":p.scope==model::Scope::Machine,
        "runs_script":!native && (action!=Operation::Repair || detected.missing_files!=Some(0)),
        "driver_application":"separate",
        "modules":modules,"requirements":p.requirements,"requires_build_consent":build,
        "autoupdate":auto,
        "requires_license":autoupdate::requires_license(p, previous.as_ref(), action, opts.autoupdate),"shortcuts":p.shortcuts,"registry":p.registry,
        "register_uninstaller":p.register_uninstaller}),
    )
}
pub fn prefetch(p: &Project, opts: &Options, report: &mut Report) -> Result<Value> {
    ensure!(
        !opts.autoupdate,
        "--autoupdate is for install and plan only"
    );
    ensure!(!opts.offline, "prefetch cannot be combined with --offline");
    let cache = match &opts.cache {
        Some(path) => path.clone(),
        None => model::cache()?,
    };
    let mut fetched = Vec::new();
    for m in p.resolve(opts.modules.as_deref())? {
        if !matches!(m.source, Source::Local { .. }) {
            remote::prefetch(m, &cache, report)?;
            fetched.push(&m.id);
        }
    }
    Ok(json!({"cache":cache,"modules":fetched}))
}
fn apply_events(
    events: Vec<Event>,
    stage: Option<&Path>,
    percent: u8,
    report: &mut Report,
) -> Result<()> {
    for Event(kind, key, text) in events {
        match kind.as_str() {
            "log" => report(percent, &key)?,
            "write" => {
                let stage = stage.context("writeFile unavailable during uninstall")?;
                new_file(stage, &relative(&key, false)?)?.write_all(text.as_bytes())?;
            }
            _ => bail!("invalid hook output"),
        }
    }
    Ok(())
}
fn prepare(
    bundle: &mut Bundle,
    m: &Module,
    stage: &Path,
    opts: &Options,
    report: &mut Report,
) -> Result<Vec<String>> {
    if matches!(&m.source, Source::Local { .. }) {
        return bundle.extract(m, stage, report);
    }
    // Keep the verified download, source tree and build intermediates in
    // one module-owned temp directory. Dropping it also covers cancellation
    // and errors. Explicit caches and offline prefetch data are never ours.
    let tmp = tempfile::Builder::new().prefix("rsi-module-").tempdir()?;
    let cache = match &opts.cache {
        Some(path) => path.clone(),
        None if opts.offline => model::cache()?,
        None => tmp.path().join("cache"),
    };
    let src = remote::prepare(m, tmp.path(), &cache, opts.offline, report)?;
    let base = relative(&m.target, src.is_dir())?;
    let mut outputs = Vec::new();
    walk(&src, &mut |f, rel| {
        let dest = if src.is_dir() {
            base.join(rel)
        } else {
            base.clone()
        };
        let mut dst = new_file(stage, &dest)?;
        io::copy(&mut File::open(f)?, &mut dst)?;
        outputs.push(
            dest.to_str()
                .context("invalid Unicode path")?
                .replace('\\', "/"),
        );
        Ok(())
    })?;
    ensure!(!outputs.is_empty(), "empty output from module {}", m.id);
    Ok(outputs)
}

fn maintenance_path(dir: &Path, p: &Project) -> Result<PathBuf> {
    let key = hex::encode(Sha256::digest(dir.to_string_lossy().to_lowercase()));
    Ok(model::data_home()?
        .join("RSInstaller")
        .join("maintenance")
        .join(format!("{}-{}.exe", p.app.id, &key[..24])))
}
fn install_maintenance(
    exe: &Path,
    path: &Path,
    previous: Option<&Receipt>,
    hash: &str,
) -> Result<Option<(Changes, tempfile::TempPath)>> {
    let parent = path.parent().unwrap();
    fs::create_dir_all(parent)?;
    reject_link(parent)?;
    let mut changes = Changes::new(parent)?;
    if path.try_exists()? {
        reject_link(path)?;
        let existing = digest(path)?;
        if existing == hash {
            return Ok(None);
        }
        ensure!(
            previous.is_some_and(|r| r.package == existing),
            "maintenance file collision"
        );
        changes.remove(path)?;
    }
    let mut tmp = tempfile::NamedTempFile::new_in(parent)?;
    io::copy(&mut File::open(exe)?, &mut tmp)?;
    tmp.as_file().sync_all()?;
    let temp = tmp.into_temp_path();
    changes.add(&temp, path)?;
    Ok(Some((changes, temp)))
}

pub fn run(bundle: Bundle, op: Operation, opts: Options, report: &mut Report) -> Result<Value> {
    run_inner(bundle, op, opts, report, None)
}

/// Stage the same user payload as a standalone setup. Hold the file and
/// registry undo logs until Windows Installer accepts the product change.
pub fn run_managed(
    bundle: Bundle,
    op: Operation,
    opts: Options,
    report: &mut Report,
    commit: &mut Register,
) -> Result<Value> {
    run_inner(bundle, op, opts, report, Some(commit))
}

fn lock_destination(dir: &Path) -> Result<File> {
    let key = hex::encode(Sha256::digest(dir.to_string_lossy().to_lowercase()));
    let lock_path = env::temp_dir().join(format!("rsi-{key}.lock"));
    let lock = File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(lock_path)?;
    lock.try_lock().context("다른 설치 작업이 진행 중입니다.")?;
    Ok(lock)
}

fn run_inner(
    mut bundle: Bundle,
    op: Operation,
    opts: Options,
    report: &mut Report,
    register: Option<&mut Register>,
) -> Result<Value> {
    let mut p = bundle.source.project.clone();
    ensure!(
        p.scope == model::Scope::User,
        "machine installations require Windows Installer"
    );
    let dir = directory(&p, opts.dir.as_deref())?;
    let parent = dir.parent().context("invalid install directory")?;
    let _lock = lock_destination(&dir)?;
    let cert = bundle.signature["certificate_sha256"]
        .as_str()
        .context("missing certificate")?
        .to_owned();
    // Re-read under the destination lock. A wizard or a previous plan can be stale.
    let (detected, mut previous) = maintenance::inspect(&p, &dir, Some(&cert))?;
    let op = select_operation(op, &opts, &detected)?;
    let managed = register.is_some();
    if managed {
        // Only Windows Installer should own an uninstall entry. Repair keeps
        // the previous receipt and registration, including standalone EXEs.
        p.register_uninstaller = false;
    }
    let hash = digest(&bundle.exe)?;
    if let Some(old) = &previous {
        ensure!(
            !old.managed || managed || op == Operation::Repair,
            "This installation is managed by Windows Installer. Use its MSI or paired EXE."
        );
        if op == Operation::Uninstall {
            ensure!(hash == old.package, "현재 설치 버전의 패키지를 사용하세요.");
        }
        settings::inherit(&mut p, &old.project);
    }
    let modules = maintenance::modules(&p, &opts, &detected, op)?;
    let ids: Vec<_> = modules.iter().map(|m| m.id.clone()).collect();
    let uninstall = op == Operation::Uninstall;
    let repair = op == Operation::Repair;
    let preference = previous.as_ref().and_then(|r| r.desktop_shortcut);
    let mut launchers = Vec::new();
    if repair && let Some(old) = &previous {
        ensure!(
            ids.len() == old.modules.len() && ids.iter().all(|id| old.modules.contains(id)),
            "설치된 모듈 구성이 다릅니다. 원본 설치 파일을 사용하거나 재설치하세요."
        );
    }
    let mut variables = previous
        .as_ref()
        .map(|r| r.variables.clone())
        .unwrap_or_default();
    if !repair {
        variables.extend(opts.variables.iter().cloned());
    }
    if let Some(warning) = &detected.warning {
        report(0, warning)?;
    }
    let lang = opts.language.as_ref().unwrap_or(&p.wizard_language);
    let tr = |ko: &'static str, en: &'static str| if lang == "en" { en } else { ko };
    let needs_files = !uninstall && (!repair || detected.missing_files != Some(0));
    if needs_files {
        ensure!(
            opts.allow_build
                || !modules
                    .iter()
                    .any(|m| matches!(m.source, Source::Build { .. })
                        && (!repair || detected.repair_modules.contains(&m.id))),
            "소스 빌드에는 명시적 동의가 필요합니다 (--allow-build)."
        );
        ensure!(
            opts.accept_license
                || !autoupdate::requires_license(&p, previous.as_ref(), op, opts.autoupdate),
            "사용권 계약에 동의해야 합니다 (--accept-license)."
        );
        fs::create_dir_all(parent)?;
        check_requirements(&p, parent)?;
    }
    if opts.autoupdate {
        autoupdate::confirm(&p, opts.silent, lang)?;
    }
    report(2, tr("설치 환경 확인 완료", "System checks passed"))?;
    let stage = tempfile::Builder::new()
        .prefix(".rsi-stage-")
        .tempdir_in(parent)?;
    let maintenance = maintenance_path(&dir, &p)?;
    let settings_version = previous.as_ref().map(|r| {
        r.settings_version
            .as_ref()
            .unwrap_or(&r.project.app.version)
    });
    let mut ctx = json!({"app":p.app,"directory":dir,"modules":ids,"module":null,"os":env::consts::OS,
        "arch":env::consts::ARCH,"upgrading":op==Operation::Update,"operation":op,"autoupdate":opts.autoupdate,
        "previousVersion":detected.installed_version,"settingsVersion":settings_version,
        "repairing":op==Operation::Repair,"variables":variables,"language":lang});
    let mut files = BTreeMap::new();
    let mut outputs = BTreeMap::new();
    let mut migrated = BTreeMap::new();
    let mut closed = None;
    if uninstall {
        let mut hooks = Hooks::new(&bundle.source.script)?;
        apply_events(hooks.call(Hook::BeforeUninstall, &ctx)?, None, 5, report)?;
    } else if needs_files {
        let mut hooks = Hooks::new(&bundle.source.script)?;
        apply_events(
            hooks.call(Hook::BeforeInstall, &ctx)?,
            Some(stage.path()),
            5,
            report,
        )?;
        for (i, m) in modules.iter().enumerate() {
            let percent =
                |n: u8| (6 + (i * 100 + usize::from(n)) * 78 / (100 * modules.len())) as u8;
            report(percent(0), &m.name)?;
            if !repair || detected.repair_modules.contains(&m.id) {
                let paths = prepare(&mut bundle, m, stage.path(), &opts, &mut |n, msg| {
                    report(percent(n), msg)
                })
                .with_context(|| format!("모듈 {} 준비 실패", m.id))?;
                outputs.insert(m.id.clone(), paths);
            }
            ctx["module"] = json!(m.id);
            apply_events(
                hooks.call(Hook::AfterModule, &ctx)?,
                Some(stage.path()),
                percent(100),
                report,
            )?;
        }
        ctx["module"] = Value::Null;
        apply_events(
            hooks.call(Hook::AfterInstall, &ctx)?,
            Some(stage.path()),
            85,
            report,
        )?;
        walk(stage.path(), &mut |path, rel| {
            files.insert(rel.to_str().unwrap().replace('\\', "/"), digest(path)?);
            Ok(())
        })?;
        if op == Operation::Update {
            let old = previous.as_ref().context("missing previous version")?;
            if opts.autoupdate {
                report(86, tr("앱 종료 준비 중", "Preparing to close the app"))?;
                // An app may save settings in response to WM_CLOSE. Migrate
                // those final values only after the old processes have exited.
                closed = Some(autoupdate::shutdown(
                    &p,
                    &dir,
                    old,
                    stage.path(),
                    &files,
                    &outputs,
                )?);
            }
            migrated = settings::Migration {
                old,
                directory: &dir,
                stage: stage.path(),
                files: &files,
            }
            .run(&mut hooks, &ctx, &bundle.source.project, report)?;
        }
        if !repair {
            if opts.defer_desktop || preference.is_some() {
                launchers = crate::desktop::candidates(&p, outputs.values().flatten());
                desktop_choice::prepare(
                    &mut p.shortcuts,
                    previous.as_ref(),
                    &launchers,
                    opts.defer_desktop,
                );
            }
            let retained_settings = settings::retained(previous.as_ref(), &p, &files);
            save_receipt(
                &stage.path().join(RECEIPT),
                &Receipt {
                    project: p.clone(),
                    desktop_shortcut: preference,
                    managed,
                    modules: ids.clone(),
                    certificate: cert,
                    package: hash.clone(),
                    files: files.clone(),
                    outputs,
                    retained_settings,
                    legacy_protection: None,
                    settings_version: if matches!(op, Operation::Reinstall | Operation::Rollback) {
                        settings_version.cloned()
                    } else {
                        Some(p.app.version.clone())
                    },
                    variables,
                },
                bundle.legacy,
            )?;
        }
    }

    report(88, tr("설치 파일 확인 중", "Checking files"))?;
    let mut changed = Changes::new(parent)?;
    let mut preserved = Vec::new();
    let mut installed_files = 0;
    let settings = settings::paths(&p);
    let replacements: std::collections::BTreeSet<_> =
        files.keys().map(|n| settings::key(n)).collect();
    let mut repaired = Vec::new();
    let mut refreshed = BTreeMap::new();
    let restart = closed.map(autoupdate::Closed::verify).transpose()?;
    if let Some(old) = &previous {
        for (name, old_hash) in &old.files {
            let path = under(&dir, name)?;
            if repair {
                if !path.try_exists()? {
                    let staged = under(stage.path(), name)?;
                    ensure!(
                        staged.is_file(),
                        "missing repair source: {name}. Use --mode reinstall"
                    );
                    let restored_hash = digest(&staged)?;
                    if restored_hash != *old_hash {
                        ensure!(
                            old.package == hash,
                            "changed repair source: {name}. Use --mode reinstall"
                        );
                        // Source builds and generated files can legitimately differ on
                        // each run. Never adopt a hash from an existing user's file.
                        refreshed.insert(name.clone(), restored_hash);
                    }
                    changed.add(&staged, &path)?;
                    repaired.push(name.clone());
                    installed_files += 1;
                } else {
                    ensure!(path.is_file(), "file collision: {name}");
                }
                continue;
            }
            if !path.try_exists()? {
                continue;
            }
            let key = settings::key(name);
            if settings.contains(&key) {
                if let Some(before) = migrated.get(&key) {
                    ensure!(
                        *before == digest(&path)?,
                        "setting changed during migration: {name}"
                    );
                } else {
                    preserved.push(name.clone());
                    continue;
                }
            } else if (!replacements.contains(&key) || op == Operation::Update)
                && digest(&path)? != *old_hash
            {
                ensure!(
                    !replacements.contains(&key),
                    "사용자가 수정한 파일입니다: {name}. 설정 파일로 지정하거나 백업하세요."
                );
                preserved.push(name.clone());
                continue;
            }
            changed.remove(&path)?;
        }
        for path in &old.retained_settings {
            if let Some(before) = migrated.get(&settings::key(path)) {
                let dest = under(&dir, path)?;
                if !before.is_empty() {
                    ensure!(
                        digest(&dest)? == *before,
                        "retained setting changed: {path}"
                    );
                    changed.remove(&dest)?;
                }
            }
        }
        if !repair {
            changed.remove(&dir.join(RECEIPT))?;
        }
    }
    if !refreshed.is_empty() {
        let receipt = previous.as_mut().context("missing receipt")?;
        receipt.files.extend(refreshed);
        save_receipt(&stage.path().join(RECEIPT), receipt, bundle.legacy)?;
        changed.remove(&dir.join(RECEIPT))?;
        changed.add(&stage.path().join(RECEIPT), &dir.join(RECEIPT))?;
    }
    if !uninstall && !repair {
        for name in files.keys() {
            let target = under(&dir, name)?;
            let key = settings::key(name);
            if settings.contains(&key) && !migrated.contains_key(&key) && target.try_exists()? {
                ensure!(target.is_file(), "setting path collision: {name}");
                if !preserved.contains(name) {
                    preserved.push(name.clone());
                }
                continue;
            }
            changed.add(&stage.path().join(name), &target)?;
            installed_files += 1;
        }
        changed.add(&stage.path().join(RECEIPT), &dir.join(RECEIPT))?;
    }
    if repair
        && opts.defer_desktop
        && let Some(old) = &previous
    {
        launchers = crate::desktop::candidates(&p, old.outputs.values().flatten());
    }
    let offer = if opts.defer_desktop && !launchers.is_empty() {
        Some(desktop_choice::offer(&dir, &launchers, preference)?)
    } else {
        None
    };
    report(94, tr("시스템 설정 적용 중", "Applying system settings"))?;
    let current = if repair {
        &previous.as_ref().context("missing receipt")?.project
    } else {
        &p
    };
    let keep = !uninstall && current.register_uninstaller;
    let mut maintenance_changes = None;
    if keep && repair && maintenance.try_exists()? {
        reject_link(&maintenance)?;
        ensure!(
            digest(&maintenance)? == previous.as_ref().context("missing receipt")?.package,
            "maintenance file collision"
        );
    }
    if keep && (!repair || !maintenance.try_exists()?) {
        ensure!(
            !repair || previous.as_ref().is_some_and(|r| r.package == hash),
            "복구용 설치 파일이 없습니다. 원본을 사용하거나 재설치하세요."
        );
        maintenance_changes =
            install_maintenance(&bundle.exe, &maintenance, previous.as_ref(), &hash)?;
    }
    let system = integration::apply(
        &dir,
        previous.as_ref().map(|o| &o.project),
        (!uninstall).then_some(current),
        &maintenance,
        op,
    )?;
    report(99, tr("변경 사항 저장 중", "Saving changes"))?;
    let registration = if let Some(commit) = register {
        let resolved = Options {
            dir: Some(dir.clone()),
            modules: (!uninstall).then(|| ids.clone()),
            mode: Some(op),
            ..opts.clone()
        };
        Some(commit(op, &resolved)?)
    } else {
        None
    };
    system.commit();
    changed.commit();
    if let Some((c, _temp)) = maintenance_changes {
        c.commit()
    }
    drop(bundle);
    if let Some(old) = &previous
        && !repair
    {
        if !keep
            && old.project.register_uninstaller
            && digest(&maintenance).is_ok_and(|v| v == old.package)
            && fs::remove_file(&maintenance).is_err()
        {
            preserved.push(maintenance.display().to_string());
        }
        for name in old.files.keys() {
            let path = dir.join(name);
            for part in path.ancestors().skip(1).take_while(|d| *d != dir) {
                let _ = fs::remove_dir(part);
            }
        }
        if uninstall {
            let _ = fs::remove_dir(&dir);
        }
    }
    let auto = restart
        .map(|job| job.launch(&dir, &p.autoupdate.args))
        .transpose()
        .context(
            "업데이트는 완료했지만 앱을 다시 실행하지 못했습니다. Update committed, restart failed",
        )?;
    let _ = report(100, tr("완료", "Done"));
    let mut result = json!({"directory":dir,"modules":ids,"installed_files":installed_files,"preserved":preserved,
        "repaired":repaired,"migrated":migrated.keys().collect::<Vec<_>>(),
        "action":op,"previous_version":detected.installed_version,"version":p.app.version,
        "warning":detected.warning,"uninstalled":uninstall, "autoupdate":auto});
    if let Some(msi) = registration {
        result["msi"] = msi;
    }
    if let Some(offer) = offer {
        result["desktop_shortcut"] = offer;
    }
    Ok(result)
}
