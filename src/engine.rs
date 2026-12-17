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
use std::{
    collections::BTreeMap,
    env,
    fs::{self, File},
    io::{self, Write},
    path::{Path, PathBuf},
};

pub type Report<'a> = dyn FnMut(u8, &str) -> Result<()> + 'a;

#[derive(Default, Clone, clap::Args)]
pub struct Options {
    /// Set the language of built-in controls (authored copy is unchanged)
    #[arg(long,value_parser=["ko","en"])]
    pub language: Option<String>,
    /// Non-secret script input, repeated as --var name=value
    #[arg(long="var",value_parser=parse_variable)]
    pub variables: Vec<(String, String)>,
    /// Absolute or relative installation directory
    #[arg(long)]
    pub dir: Option<PathBuf>,
    /// Select optional module IDs in addition to required modules
    #[arg(long, value_delimiter = ',')]
    pub modules: Option<Vec<String>>,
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
}

fn parse_variable(value: &str) -> std::result::Result<(String, String), String> {
    let (key, text) = value.split_once('=').ok_or("expected name=value")?;
    if !model::id_ok(key) {
        return Err("invalid name".into());
    }
    Ok((key.into(), text.into()))
}
#[derive(PartialEq, Eq, Clone, Copy)]
pub enum Operation {
    Install,
    Repair,
    Uninstall,
}

#[derive(Serialize, Deserialize)]
struct Receipt {
    project: Project,
    modules: Vec<String>,
    certificate: String,
    package: String,
    files: BTreeMap<String, String>,
    #[serde(default)]
    variables: BTreeMap<String, String>,
}

/// Read-only verification against the installation receipt. Never run package code here.
pub fn audit(dir: &Path) -> Result<Value> {
    reject_link(dir)?;
    let receipt = read_receipt(dir)?.context("missing receipt")?;
    let mut missing = Vec::new();
    let mut changed = Vec::new();
    for (name, expected) in &receipt.files {
        let path = under(dir, name)?;
        if !path.is_file() {
            missing.push(name);
        } else if digest(&path)? != *expected {
            changed.push(name);
        }
    }
    Ok(
        json!({"app":receipt.project.app,"modules":receipt.modules,"package_sha256":receipt.package,
        "healthy":changed.is_empty() && missing.is_empty(),"missing":missing,"changed":changed,"checked":receipt.files.len()}),
    )
}
fn read_receipt(dir: &Path) -> Result<Option<Receipt>> {
    let path = dir.join(RECEIPT);
    if path.symlink_metadata().is_err() {
        return Ok(None);
    }
    reject_link(&path)?;
    let receipt: Receipt = serde_json::from_reader(File::open(path)?)?;
    receipt.project.validate()?;
    for file in receipt.files.keys() {
        under(dir, file)?;
    }
    Ok(Some(receipt))
}

fn check_requirements(project: &Project, parent: &Path) -> Result<()> {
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

pub fn plan(p: &Project, opts: &Options) -> Result<Value> {
    if p.package_format == model::PackageFormat::Msi {
        crate::native_msi::check_options(opts)?;
    }
    let modules = p.resolve(opts.modules.as_deref())?;
    let build = modules
        .iter()
        .any(|m| matches!(m.source, Source::Build { .. }));
    Ok(
        json!({"app":p.app,"directory":opts.dir.clone().unwrap_or(p.directory()?),
        "package_format":p.package_format,"scope":p.scope,"services":p.services,"drivers":p.drivers,
        "requires_admin":p.scope==model::Scope::Machine,
        "runs_script":p.package_format==model::PackageFormat::Exe,
        "driver_application":"separate",
        "modules":modules,"requirements":p.requirements,"requires_build_consent":build,
        "requires_license":p.steps.iter().any(|s|s.kind=="license"),"shortcuts":p.shortcuts,"registry":p.registry,
        "register_uninstaller":p.register_uninstaller}),
    )
}
pub fn prefetch(p: &Project, opts: &Options, report: &mut Report) -> Result<Value> {
    ensure!(!opts.offline, "prefetch cannot be combined with --offline");
    let cache = opts.cache.clone().unwrap_or(model::cache()?);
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
) -> Result<()> {
    if matches!(&m.source, Source::Local { .. }) {
        return bundle.extract(m, stage, report);
    }
    let tmp = tempfile::tempdir()?;
    let cache = opts.cache.clone().unwrap_or(model::cache()?);
    let src = remote::prepare(m, tmp.path(), &cache, opts.offline, report)?;
    let base = relative(&m.target, src.is_dir())?;
    let mut count = 0;
    walk(&src, &mut |f, rel| {
        let dest = if src.is_dir() {
            base.join(rel)
        } else {
            base.clone()
        };
        let mut dst = new_file(stage, &dest)?;
        io::copy(&mut File::open(f)?, &mut dst)?;
        count += 1;
        Ok(())
    })?;
    ensure!(count > 0, "empty output from module {}", m.id);
    Ok(())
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

pub fn run(mut bundle: Bundle, op: Operation, opts: Options, report: &mut Report) -> Result<Value> {
    let p = bundle.source.project.clone();
    let dir = std::path::absolute(opts.dir.clone().unwrap_or(p.directory()?))?;
    ensure!(
        dir.file_name().is_some(),
        "설치 위치는 전용 하위 폴더여야 합니다."
    );
    let parent = dir.parent().context("invalid install directory")?;
    ensure!(
        !dir.components()
            .any(|c| matches!(c, std::path::Component::ParentDir)),
        "invalid destination"
    );
    for part in dir.ancestors() {
        if part.symlink_metadata().is_ok() {
            reject_link(part)?;
        }
    }
    let key = hex::encode(Sha256::digest(dir.to_string_lossy().to_lowercase()));
    let lock_path = env::temp_dir().join(format!("rsi-{key}.lock"));
    let lock = File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(lock_path)?;
    lock.try_lock().context("다른 설치 작업이 진행 중입니다.")?;
    let previous = read_receipt(&dir)?;
    let cert = bundle.signature["certificate_sha256"]
        .as_str()
        .context("missing certificate")?
        .to_owned();
    let hash = digest(&bundle.exe)?;
    if let Some(old) = &previous {
        ensure!(
            old.project.app.id == p.app.id && old.certificate == cert,
            "기존 설치의 앱 ID 또는 서명자가 다릅니다."
        );
        if op == Operation::Install {
            ensure!(
                semver::Version::parse(&p.app.version)?
                    >= semver::Version::parse(&old.project.app.version)?,
                "downgrade blocked"
            );
        } else {
            ensure!(hash == old.package, "현재 설치 버전의 패키지를 사용하세요.");
        }
    } else {
        ensure!(op == Operation::Install, "설치 기록을 찾을 수 없습니다.");
    }

    let selected = if op == Operation::Install {
        opts.modules.as_deref()
    } else {
        previous.as_ref().map(|r| r.modules.as_slice())
    };
    let modules = p.resolve(selected)?;
    let ids: Vec<_> = modules.iter().map(|m| m.id.clone()).collect();
    let uninstall = op == Operation::Uninstall;
    let mut variables = previous
        .as_ref()
        .map(|r| r.variables.clone())
        .unwrap_or_default();
    variables.extend(opts.variables.iter().cloned());
    let lang = opts.language.as_ref().unwrap_or(&p.wizard_language);
    let tr = |ko: &'static str, en: &'static str| if lang == "en" { en } else { ko };
    if !uninstall {
        ensure!(
            opts.allow_build
                || !modules
                    .iter()
                    .any(|m| matches!(m.source, Source::Build { .. })),
            "소스 빌드에는 명시적 동의가 필요합니다 (--allow-build)."
        );
        ensure!(
            op == Operation::Repair
                || opts.accept_license
                || !p.steps.iter().any(|s| s.kind == "license"),
            "사용권 계약에 동의해야 합니다 (--accept-license)."
        );
        fs::create_dir_all(parent)?;
        check_requirements(&p, parent)?;
    }
    report(2, tr("설치 환경 확인 완료", "System checks passed"))?;
    let stage = tempfile::Builder::new()
        .prefix(".rsi-stage-")
        .tempdir_in(parent)?;
    let maintenance = maintenance_path(&dir, &p)?;
    let mut ctx = json!({"app":p.app,"directory":dir,"modules":ids,"module":null,"os":env::consts::OS,
        "arch":env::consts::ARCH,"upgrading":previous.is_some() && op==Operation::Install,
        "repairing":op==Operation::Repair,"variables":variables,"language":lang});
    let mut hooks = Hooks::new(&bundle.source.script)?;
    let mut files = BTreeMap::new();
    if uninstall {
        apply_events(hooks.call(Hook::BeforeUninstall, &ctx)?, None, 5, report)?;
    } else {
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
            prepare(&mut bundle, m, stage.path(), &opts, &mut |n, msg| {
                report(percent(n), msg)
            })
            .with_context(|| format!("모듈 {} 준비 실패", m.id))?;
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
        save_json(
            &stage.path().join(RECEIPT),
            &Receipt {
                project: p.clone(),
                modules: ids.clone(),
                certificate: cert,
                package: hash.clone(),
                files: files.clone(),
                variables,
            },
        )?;
    }

    report(88, tr("설치 파일 확인 중", "Checking files"))?;
    let mut changed = Changes::new(parent)?;
    let mut preserved = Vec::new();
    if let Some(old) = &previous {
        for (name, old_hash) in &old.files {
            let path = under(&dir, name)?;
            if !path.try_exists()? {
                continue;
            }
            if digest(&path)? != *old_hash {
                if !files.contains_key(name) {
                    preserved.push(name.clone());
                    continue;
                }
                ensure!(
                    op == Operation::Repair,
                    "사용자가 수정한 파일입니다: {name} (복구하려면 repair 사용)"
                );
            }
            changed.remove(&path)?;
        }
        changed.remove(&dir.join(RECEIPT))?;
    }
    if !uninstall {
        for name in files.keys() {
            changed.add(&stage.path().join(name), &under(&dir, name)?)?;
        }
        changed.add(&stage.path().join(RECEIPT), &dir.join(RECEIPT))?;
    }
    report(94, tr("시스템 설정 적용 중", "Applying system settings"))?;
    let keep = !uninstall && p.register_uninstaller;
    let mut maintenance_changes = None;
    if keep {
        maintenance_changes =
            install_maintenance(&bundle.exe, &maintenance, previous.as_ref(), &hash)?;
    }
    let system = integration::apply(
        &dir,
        previous.as_ref().map(|o| &o.project),
        (!uninstall).then_some(&p),
        &maintenance,
    )?;
    report(99, tr("변경 사항 저장 중", "Saving changes"))?;
    system.commit();
    changed.commit();
    if let Some((c, _temp)) = maintenance_changes {
        c.commit()
    }
    drop(bundle);
    if let Some(old) = &previous {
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
    let _ = report(100, tr("완료", "Done"));
    Ok(
        json!({"directory":dir,"modules":ids,"installed_files":files.len(),"preserved":preserved,"uninstalled":uninstall}),
    )
}
