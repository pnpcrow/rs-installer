use crate::{
    hooks::{Event, Hook, Hooks},
    integration, localization,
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
mod startup;
#[cfg(windows)]
pub(crate) use autoupdate::{check_image, launch_installed};
#[cfg(windows)]
pub use desktop_choice::finish_wizard;
pub(crate) use maintenance::check_path;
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
    /// The interactive wizard collects shortcut, sign-in and restart choices at Finish.
    #[arg(skip)]
    pub defer_desktop: bool,
    /// Use an embedded wizard language (e.g. en, ko or fr-CA) without a language prompt
    #[arg(long)]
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
    /// Allow only the signed migration rule for the detected predecessor
    #[arg(long)]
    pub accept_migration: bool,
    #[arg(skip)]
    pub migration_preview: Option<crate::migration::Found>,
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
    /// Defaults already present before installation. Keep them out of the
    /// ownership list even for older uninstallers that ignore this field.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    external_registry: Vec<model::Registry>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    language: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    source_license_sha256: Option<String>,
    /// None for old or unattended installs with no interactive decision.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    desktop_shortcut: Option<bool>,
    /// The installed sign-in proposal and its independent user preference.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    startup: Option<startup::Choice>,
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
        json!({"app":receipt.project.app,"language":receipt.language,"modules":receipt.modules,"package_sha256":receipt.package,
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
    if let Some(startup) = &receipt.startup {
        startup.validate_receipt(&receipt)?;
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
    fields.remove("migrations");
    fields.remove("localization");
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

pub(crate) fn check_localized_requirements(
    project: &Project,
    parent: &Path,
    lang: &str,
) -> Result<()> {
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
            "{} ({} MiB)",
            localization::text(project, lang, "insufficientSpace"),
            req.min_free_mb
        );
    }
    for name in &req.tools {
        let path = env::var_os("PATH").unwrap_or_default();
        ensure!(
            env::split_paths(&path)
                .filter(|d| d.is_absolute())
                .any(|d| d.join(name).is_file() || d.join(format!("{name}.exe")).is_file()),
            "{}: {name}",
            localization::text(project, lang, "missingTool")
        );
    }
    Ok(())
}

pub fn language(p: &Project, opts: &Options, detected: &Detection) -> Result<String> {
    let saved =
        if detected.installed_version.is_some() && p.package_format == model::PackageFormat::Msi {
            crate::native_msi::installed_language(p)?
        } else {
            detected.previous_language.clone()
        };
    localization::resolve(p, opts.language.as_deref(), saved.as_deref())
}

pub(crate) fn translate_warning(p: &Project, tag: &str, detected: &mut Detection) {
    if let Some(found) = &detected.migration {
        if found.rule.strategy != crate::migration::Strategy::Cleanup {
            detected.warning = Some(localization::text(p, tag, "migrationWarning").to_owned());
        }
    } else if detected.warning.is_some() {
        detected.warning = Some(format!(
            "{} {}",
            localization::text(p, tag, "rollbackTitle"),
            localization::text(p, tag, "rollbackWarning")
        ));
    }
}

fn integration_error(p: &Project, lang: &str, error: anyhow::Error) -> anyhow::Error {
    match error.downcast::<integration::Collision>() {
        Ok(integration::Collision::Registry(key)) => {
            anyhow::anyhow!("{} {key}", localization::text(p, lang, "registryCollision"))
        }
        Ok(integration::Collision::Shortcut(path)) => {
            anyhow::anyhow!(
                "{} {}",
                localization::text(p, lang, "shortcutCollision"),
                path.display()
            )
        }
        Err(error) => error,
    }
}

pub fn plan(p: &Project, opts: &Options, cert: Option<&str>) -> Result<Value> {
    let dir = directory(p, opts.dir.as_deref())?;
    let native = p.package_format == model::PackageFormat::Msi || p.scope == model::Scope::Machine;
    let (mut detected, previous) = if native {
        (crate::native_msi::detect(p)?, None)
    } else {
        maintenance::inspect(p, &dir, cert)?
    };
    let lang = language(p, opts, &detected)?;
    translate_warning(p, &lang, &mut detected);
    let source = p;
    let p = &localization::localized(source, &lang);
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
        json!({"app":p.app,"directory":dir,"detection":detected,"action":action,"language":lang,
        "requires_rollback_consent":action == Operation::Rollback, "requires_migration_consent":action == Operation::Migrate, "settings":p.settings,
        "package_format":p.package_format,"scope":p.scope,"services":p.services,"drivers":p.drivers,
        "requires_admin":p.scope==model::Scope::Machine,
        "runs_script":!native && (action!=Operation::Repair || detected.missing_files!=Some(0)),
        "driver_application":"separate",
        "modules":modules,"requirements":p.requirements,"requires_build_consent":build,
        "autoupdate":auto,
        "requires_license":autoupdate::consent_required(source,p, previous.as_ref(), action, opts.autoupdate),"shortcuts":p.shortcuts,"registry":p.registry,
        "register_uninstaller":p.register_uninstaller}),
    )
}
pub fn prefetch(p: &Project, opts: &Options, report: &mut Report) -> Result<Value> {
    ensure!(
        !opts.autoupdate,
        "--autoupdate is for install and plan only"
    );
    ensure!(!opts.offline, "prefetch cannot be combined with --offline");
    localization::resolve(p, opts.language.as_deref(), None)?;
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
    run_inner(bundle, op, opts, report, None, &integration::startup)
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
    run_inner(
        bundle,
        op,
        opts,
        report,
        Some(commit),
        &integration::startup,
    )
}

fn lock_destination(dir: &Path, busy: &str) -> Result<File> {
    let key = hex::encode(Sha256::digest(dir.to_string_lossy().to_lowercase()));
    let lock_path = env::temp_dir().join(format!("rsi-{key}.lock"));
    let lock = File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(lock_path)?;
    lock.try_lock().with_context(|| busy.to_owned())?;
    Ok(lock)
}

fn run_inner(
    mut bundle: Bundle,
    op: Operation,
    opts: Options,
    report: &mut Report,
    register: Option<&mut Register>,
    sign_in: &startup::Apply,
) -> Result<Value> {
    let original = &bundle.source.project;
    ensure!(
        original.scope == model::Scope::User,
        "machine installations require Windows Installer"
    );
    let dir = directory(original, opts.dir.as_deref())?;
    let parent = dir.parent().context("invalid install directory")?;
    let initial_language = localization::resolve(original, opts.language.as_deref(), None)?;
    let _lock = lock_destination(
        &dir,
        localization::text(original, &initial_language, "busy"),
    )?;
    let cert = bundle.signature["certificate_sha256"]
        .as_str()
        .context("missing certificate")?
        .to_owned();
    // Re-read under the destination lock. A wizard or a previous plan can be stale.
    let (mut detected, mut previous) = maintenance::inspect(original, &dir, Some(&cert))?;
    let lang = language(original, &opts, &detected)?;
    translate_warning(original, &lang, &mut detected);
    let mut p = localization::localized(original, &lang);

    let op = select_operation(op, &opts, &detected)?;
    let migration = detected.migration.as_ref();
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
    let needs_files = !uninstall && (!repair || detected.missing_files != Some(0));
    if needs_files {
        ensure!(
            opts.allow_build
                || !modules
                    .iter()
                    .any(|m| matches!(m.source, Source::Build { .. })
                        && (!repair || detected.repair_modules.contains(&m.id))),
            "{} (--allow-build).",
            localization::text(&p, &lang, "needsBuild")
        );
        ensure!(
            opts.accept_license
                || !autoupdate::consent_required(
                    original,
                    &p,
                    previous.as_ref(),
                    op,
                    opts.autoupdate
                ),
            "{} (--accept-license).",
            localization::text(&p, &lang, "needsLicense")
        );
        fs::create_dir_all(parent)?;
        check_localized_requirements(&p, parent, &lang)?;
    }
    if opts.autoupdate {
        autoupdate::confirm(&p, opts.silent, &lang)?;
    }
    report(2, localization::text(&p, &lang, "checksPassed"))?;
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
    if let Some(found) = migration {
        ctx["migration"] = json!({"key":found.rule.key,"strategy":found.rule.strategy,
            "displayName":found.rule.display_name,"publisher":found.rule.publisher});
    }
    let mut files = BTreeMap::new();
    let mut outputs = BTreeMap::new();
    let mut migrated = BTreeMap::new();
    let mut hooks = if uninstall {
        let mut hooks = Hooks::new(&bundle.source.script)?;
        apply_events(hooks.call(Hook::BeforeUninstall, &ctx)?, None, 5, report)?;
        None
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
                .with_context(|| {
                    format!(
                        "{}: {}",
                        localization::text(&p, &lang, "moduleFailed"),
                        m.id
                    )
                })?;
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
        Some(hooks)
    } else {
        None
    };
    // Keep repair bound to the existing installation, even if the user
    // supplies another build of the same version or no modules need staging.
    let prior_startup = previous.as_ref().and_then(|r| r.startup.as_ref());
    let startup = if repair {
        prior_startup.cloned()
    } else if let Some(hooks) = &mut hooks {
        startup::propose(hooks, &ctx, &p, &outputs, stage.path(), prior_startup)?
    } else {
        None
    };
    let mut auto_target = None;
    let mut restart_name = None;
    let mut closed = None;
    if !uninstall && let Some(old) = &previous {
        if opts.autoupdate {
            auto_target = Some(autoupdate::prepare_auto(
                &p,
                &dir,
                old,
                stage.path(),
                &files,
                &outputs,
            )?);
        } else if opts.defer_desktop {
            // Repair only stages missing modules, and may skip staging entirely.
            // Resolve the target before desktop choices alter authored shortcuts.
            restart_name =
                autoupdate::Restart::candidate(&p, if repair { &old.outputs } else { &outputs });
        }
        if cfg!(windows) {
            // An app can save settings in response to WM_CLOSE. Close it after
            // staging, but before migration, even for non-automatic maintenance.
            report(86, localization::text(&p, &lang, "closingApp"))?;
            closed = Some(autoupdate::shutdown(&p, &dir, old, opts.autoupdate)?);
        }
    }
    if let Some(hooks) = &mut hooks {
        if matches!(op, Operation::Update | Operation::Migrate) {
            migrated = settings::Migration {
                old: previous.as_ref(),
                directory: &dir,
                stage: stage.path(),
                files: &files,
            }
            .run(hooks, &ctx, &bundle.source.project, report)?;
        }
        if !repair && (opts.defer_desktop || preference.is_some()) {
            launchers = crate::desktop::candidates(&p, outputs.values().flatten());
            desktop_choice::prepare(
                &mut p.shortcuts,
                previous.as_ref(),
                &launchers,
                opts.defer_desktop,
            );
        }
    }

    report(88, localization::text(&p, &lang, "checkingFiles"))?;
    let mut changed = Changes::new(parent)?;
    let mut preserved = Vec::new();
    let mut installed_files = 0;
    let settings = settings::paths(&p);
    let replacements: std::collections::BTreeSet<_> =
        files.keys().map(|n| settings::key(n)).collect();
    let mut repaired = Vec::new();
    let mut refreshed = BTreeMap::new();
    let closed_pids = closed
        .map(autoupdate::Closed::verify)
        .transpose()?
        .unwrap_or_default();
    if let Some(found) = migration {
        // Download, build, consent and settings transformation must all finish
        // before the old installation is touched.
        report(89, localization::text(&p, &lang, "migrating"))?;
        found.apply(&p, &mut changed)?;
        for name in files.keys() {
            if let Some(hash) = migrated.get(&settings::key(name)) {
                let path = under(&dir, name)?;
                if !hash.is_empty() {
                    changed.remove_verified(&path, hash)?;
                } else {
                    ensure!(!path.try_exists()?, "Settings collision: {name}");
                }
            }
        }
    }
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
    }
    if repair
        && opts.defer_desktop
        && let Some(old) = &previous
    {
        launchers = crate::desktop::candidates(&p, old.outputs.values().flatten());
    }
    report(94, localization::text(&p, &lang, "applyingSettings"))?;
    let mut repair_project;
    let current = if repair {
        let old = previous.as_ref().context("missing receipt")?;
        // Supply external defaults only on the desired side of a repair.
        // They are never evidence of ownership, even on uninstall.
        if old.external_registry.is_empty() {
            &old.project
        } else {
            repair_project = old.project.clone();
            repair_project
                .registry
                .extend_from_slice(&old.external_registry);
            repair_project.validate_receipt()?;
            &repair_project
        }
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
    )
    .map_err(|err| integration_error(&p, &lang, err))?;
    // The same read that decided whether to write determines ownership.
    // Finalize the receipt inside the transaction, before hashing it for
    // Finish choices or handing registration to Windows Installer.
    let mut next_receipt;
    let pending = if uninstall {
        changed.remove(&dir.join(RECEIPT))?;
        None
    } else if repair {
        let old = previous.as_mut().context("missing receipt")?;
        if !refreshed.is_empty()
            || old.language.as_ref() != Some(&lang)
            || old.external_registry.iter().any(|r| !system.is_external(r))
        {
            old.language = Some(lang.clone());
            old.files.extend(refreshed);
            old.project.registry.append(&mut old.external_registry);
            Some(old)
        } else {
            None
        }
    } else {
        let retained_settings = settings::retained(previous.as_ref(), &p, &files);
        next_receipt = Receipt {
            project: p.clone(),
            external_registry: Vec::new(),
            language: Some(lang.clone()),
            source_license_sha256: autoupdate::source_license(&bundle.source.project),
            desktop_shortcut: preference,
            startup: startup.clone(),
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
        };
        Some(&mut next_receipt)
    };
    if let Some(receipt) = pending {
        receipt.external_registry = receipt
            .project
            .registry
            .extract_if(.., |entry| system.is_external(entry))
            .collect();
        save_receipt(&stage.path().join(RECEIPT), receipt, bundle.legacy)?;
        if previous.is_some() {
            changed.remove(&dir.join(RECEIPT))?;
        }
        changed.add(&stage.path().join(RECEIPT), &dir.join(RECEIPT))?;
    }
    let offer = if opts.defer_desktop && !launchers.is_empty() {
        Some(desktop_choice::offer(&dir, &launchers, preference)?)
    } else {
        None
    };
    let restart = if !closed_pids.is_empty()
        && let Some(name) = restart_name
    {
        let installed = if repair {
            &previous.as_ref().context("missing receipt")?.files
        } else {
            &files
        };
        autoupdate::Restart::offer(&dir, &name, installed)
    } else {
        None
    };
    let before = previous
        .as_ref()
        .and_then(|r| r.startup.as_ref())
        .and_then(startup::Choice::active);
    let after = startup.as_ref().and_then(startup::Choice::active);
    if let Some(choice) = startup.as_ref().filter(|s| s.enabled) {
        let installed = if repair {
            &previous.as_ref().context("missing receipt")?.files
        } else {
            &files
        };
        choice.verify(&dir, installed)?;
    }
    let startup_changes = sign_in(&dir, &p.app.id, before, after, op)
        .map_err(|err| integration_error(&p, &lang, err))?;
    let startup_offer = if opts.defer_desktop {
        startup.as_ref().map(|s| s.offer(&dir)).transpose()?
    } else {
        None
    };
    report(99, localization::text(&p, &lang, "savingChanges"))?;
    let retired = migration
        .filter(|m| m.rule.strategy == crate::migration::Strategy::Cleanup)
        .map(crate::migration::Retired::retire)
        .transpose()?;
    let registration = if let Some(commit) = register {
        let resolved = Options {
            language: Some(lang.clone()),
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
    if let Some(registration) = retired {
        registration.commit();
    }
    startup_changes.commit();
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
    let auto = auto_target
        .map(|job| job.launch(&dir, &p.autoupdate.args, closed_pids))
        .transpose()
        .context(
            "업데이트는 완료했지만 앱을 다시 실행하지 못했습니다. Update committed, restart failed",
        )?;
    let _ = report(100, localization::text(&p, &lang, "finished"));
    let mut result = json!({"directory":dir,"language":lang,"modules":ids,"installed_files":installed_files,"preserved":preserved,
        "repaired":repaired,"migrated":migrated.keys().collect::<Vec<_>>(),
        "action":op,"previous_version":detected.installed_version,"version":p.app.version,
        "warning":detected.warning,"uninstalled":uninstall, "autoupdate":auto});
    if let Some(msi) = registration {
        result["msi"] = msi;
    }
    if let Some(found) = migration {
        result["migration"] = json!(found);
    }
    if let Some(offer) = offer {
        result["desktop_shortcut"] = offer;
    }
    if let Some(offer) = startup_offer {
        result["startup"] = offer;
    }
    if let Some(target) = restart {
        result["restart_app"] = json!(true);
        result["restart_target"] = target;
    }
    Ok(result)
}
