mod app_process;
mod assets;
mod desktop;
mod driver;
mod engine;
mod eula;
mod hooks;
mod icons;
mod integration;
mod localization;
#[cfg(windows)]
mod locked;
mod migration;
mod model;
mod native_msi;
mod package;
mod project;
mod remote;
mod sign;
mod tls;
mod transaction;
mod ui;

use anyhow::{Context, Result, bail, ensure};
use clap::{Parser, Subcommand};
use engine::{Operation, Options};
use model::Project;
use package::Bundle;
use project::SourceProject;
use serde_json::{Value, json};
use std::{
    env, fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
};

#[derive(Parser)]
#[command(
    version,
    about = "RS Installer • Windows package editor and installer. JSON results on stdout."
)]
struct Cli {
    #[command(subcommand)]
    command: Option<Action>,
    /// Require a locally trusted chain in addition to a valid signature
    #[arg(long, global = true)]
    require_trusted: bool,
    /// Pin the Authenticode leaf certificate (hex SHA-256)
    #[arg(long, global = true)]
    certificate_sha256: Option<String>,
    /// Append progress and the operation result to this JSONL file
    #[arg(long, global = true)]
    log: Option<PathBuf>,
    /// Compact JSON output
    #[arg(long, global = true)]
    json: bool,
}
#[derive(Subcommand)]
enum Action {
    /// Create installer.json, hooks.js and a starter payload
    Init {
        root: PathBuf,
        #[arg(long)]
        id: Option<String>,
        #[arg(long, default_value = "My App")]
        name: String,
        #[arg(long,default_value="ko",value_parser=["en","ko"])]
        language: String,
        /// Installer theme preset ID from rsi themes
        #[arg(long, value_name = "ID")]
        theme: Option<String>,
        #[arg(long, value_enum, default_value = "exe")]
        package_format: model::PackageFormat,
        #[arg(long, value_enum, default_value = "user")]
        scope: model::Scope,
    },
    /// Open the visual editor
    Studio { root: Option<PathBuf> },
    /// Print the machine-readable project JSON Schema
    Schema,
    /// List built-in installer theme presets as a JSON array
    Themes,
    /// Inspect an exact current-user uninstall key or MSI ProductCode without changing it
    Legacy {
        key: String,
        /// Relative main EXE for cleanup. For uninstall, the registered EXE is detected.
        #[arg(long)]
        executable: Option<String>,
        #[arg(long, value_enum, default_value = "uninstall")]
        strategy: migration::Strategy,
    },
    /// List, export, import or remove wizard translations (UTF-8 JSON)
    Language {
        root: PathBuf,
        /// Export a translation or start a translation template for a new language
        #[arg(long, group = "translation", value_name = "TAG")]
        export: Option<String>,
        /// Write the translation to a JSON file instead of standard output
        #[arg(long, requires = "export", value_name = "FILE")]
        output: Option<PathBuf>,
        /// Add or replace one language using a translation JSON file
        #[arg(long, group = "translation", value_name = "FILE")]
        import: Option<PathBuf>,
        /// Remove one translation
        #[arg(long, group = "translation", value_name = "TAG")]
        remove: Option<String>,
    },
    /// Read or edit the optional installer license agreement. Returns the step or null.
    Eula {
        root: PathBuf,
        /// Use the editable template in the project's wizard language
        #[arg(long, group = "source")]
        standard: bool,
        /// Import UTF-8 plain text (up to 256 KiB)
        #[arg(long, group = "source", value_name = "PATH")]
        file: Option<PathBuf>,
        /// Remove the license step
        #[arg(long, group = "source")]
        remove: bool,
    },
    /// Show or set a remote module's HTTPS trust policy (system roots by default)
    Tls {
        root: PathBuf,
        module: String,
        /// Only trust these issuing CA certificates (PEM bundle or single DER)
        #[arg(long, group = "trust", value_name = "PATH")]
        ca: Option<PathBuf>,
        /// Only trust these exact server certificates (PEM bundle or single DER)
        #[arg(long, group = "trust", value_name = "PATH")]
        server: Option<PathBuf>,
        /// Remove embedded certificates and use system roots
        #[arg(long, group = "trust")]
        remove: bool,
    },
    /// Read the project, optionally selecting a JSON Pointer
    Get {
        root: PathBuf,
        pointer: Option<String>,
    },
    /// Replace a JSON Pointer with JSON or - for stdin
    Set {
        root: PathBuf,
        pointer: String,
        #[arg(allow_hyphen_values = true)]
        value: String,
    },
    /// Apply JSON Merge Patch from stdin
    Apply { root: PathBuf },
    /// Print script as JSON, or replace from stdin using --write
    Script {
        root: PathBuf,
        #[arg(long)]
        write: bool,
    },
    /// Check script syntax, files, dependencies and configuration
    Validate { root: PathBuf },
    /// Create and sign the project's EXE or MSI under dist/
    Build {
        root: PathBuf,
        /// Sign both formats from the same project and payload
        #[arg(long)]
        both: bool,
    },
    #[command(hide = true)]
    MsiUi { package: PathBuf },
    #[command(hide = true)]
    MsiApply {
        package: PathBuf,
        #[arg(num_args = 7)]
        args: Vec<String>,
    },
    /// Inspect one vendor driver. --apply explicitly invokes PnPUtil as administrator
    Driver {
        source: PathBuf,
        id: String,
        #[arg(long)]
        apply: bool,
    },
    /// Compute a file SHA-256 for a module pin
    Hash { path: PathBuf },
    /// Check installed EXE project file hashes and report missing or modified files
    Audit { dir: PathBuf },
    /// Verify Authenticode integrity and read the embedded manifest
    Verify { package: Option<PathBuf> },
    /// Inspect module order, dependencies, commands and requirements without installing
    Plan {
        source: Option<PathBuf>,
        #[command(flatten)]
        options: Options,
    },
    /// Download and verify selected inputs without running build commands
    Prefetch {
        source: Option<PathBuf>,
        #[command(flatten)]
        options: Options,
    },
    /// Detect installation and version. Use --mode to require a particular action
    Install {
        package: Option<PathBuf>,
        #[command(flatten)]
        options: Options,
    },
    /// Fill missing files and settings without replacing existing files
    Repair {
        package: Option<PathBuf>,
        #[command(flatten)]
        options: Options,
    },
    /// Remove managed files and settings. MSI can delete modified managed files
    Uninstall {
        package: Option<PathBuf>,
        #[command(flatten)]
        options: Options,
    },
}
fn merge(base: &mut Value, patch: Value) {
    if let Value::Object(map) = patch {
        if !base.is_object() {
            *base = json!({});
        }
        for (key, v) in map {
            if v.is_null() {
                base.as_object_mut().unwrap().remove(&key);
            } else {
                merge(&mut base[&key], v);
            }
        }
    } else {
        *base = patch;
    }
}
fn stdin() -> Result<String> {
    let mut data = String::new();
    io::stdin()
        .take(4 * 1024 * 1024 + 1)
        .read_to_string(&mut data)?;
    ensure!(data.len() <= 4 * 1024 * 1024, "input too large");
    Ok(data.trim_start_matches('\u{feff}').into())
}
fn edit(root: &Path, patch: impl FnOnce(&mut Value) -> Result<()>) -> Result<Value> {
    let src = SourceProject::load(root)?;
    let mut value = serde_json::to_value(src.project)?;
    patch(&mut value)?;
    let mut p: Project = serde_json::from_value(value)?;
    eula::normalize(&mut p);
    let script = project::read_text(&model::under(root, &p.script)?)?;
    let updated = SourceProject { project: p, script };
    updated.validate(Some(root))?;
    project::save_json(&root.join(project::MANIFEST), &updated.project)?;
    Ok(json!(updated.project))
}

// The app that launched an update may close its end of the pipe at any time.
// A lost console must not unwind the transaction or interrupt cleanup.
fn diagnostic(message: std::fmt::Arguments<'_>) {
    let _ = writeln!(io::stderr().lock(), "{message}");
}

fn dispatch(cli: Cli, exe: &Path, setup: bool, log: &mut Option<fs::File>) -> Result<Value> {
    let mut report = |percent: u8, msg: &str| -> Result<()> {
        let item = json!({"percent":percent,"message":msg});
        diagnostic(format_args!("{item}"));
        if let Some(f) = log {
            writeln!(f, "{item}")?;
        }
        Ok(())
    };
    let verify = |info: &Value| -> Result<()> {
        ensure!(
            !cli.require_trusted || info["trusted"] == true,
            "untrusted signing certificate"
        );
        if let Some(pin) = &cli.certificate_sha256 {
            ensure!(
                info["certificate_sha256"] == pin.to_ascii_lowercase(),
                "certificate fingerprint mismatch"
            );
        }
        Ok(())
    };
    let open = |input: Option<PathBuf>| -> Result<Bundle> {
        let path = if setup {
            ensure!(input.is_none(), "setup always uses its embedded package");
            exe.to_owned()
        } else {
            input.context("provide an installer .exe path")?
        };
        let bundle = Bundle::open(&path)?;
        verify(&bundle.signature)?;
        Ok(bundle)
    };
    let action = cli.command.unwrap_or_else(|| {
        if setup {
            Action::Install {
                package: None,
                options: Options::default(),
            }
        } else {
            Action::Studio { root: None }
        }
    });
    use Action::*;
    if setup {
        ensure!(
            matches!(
                action,
                MsiUi { .. }
                    | MsiApply { .. }
                    | Verify { .. }
                    | Plan { .. }
                    | Prefetch { .. }
                    | Install { .. }
                    | Uninstall { .. }
                    | Repair { .. }
            ),
            "authoring requires rsi.exe"
        );
    }
    match action {
        Init {
            root,
            id,
            name,
            language,
            theme,
            package_format,
            scope,
        } => {
            let id = id.unwrap_or_else(|| match package_format {
                model::PackageFormat::Msi => format!("app.{}", uuid::Uuid::new_v4().simple()),
                model::PackageFormat::Exe => "my-app".into(),
            });
            let src = project::init_for(
                &root,
                &id,
                &name,
                &language,
                package_format,
                scope,
                theme.as_deref(),
            )?;
            Ok(json!({"root":std::path::absolute(root)?,"project":src.project}))
        }
        Studio { root } => ui::studio(root),
        Driver { source, id, apply } => {
            ensure!(
                !source.is_dir() || (!cli.require_trusted && cli.certificate_sha256.is_none()),
                "signature policy requires an MSI"
            );
            native_msi::run_driver(&source, &id, apply, verify)
        }
        Schema => Ok(serde_json::to_value(schemars::schema_for!(Project))?),
        Themes => Ok(serde_json::to_value(project::themes()?)?),
        Legacy {
            key,
            executable,
            strategy,
        } => migration::inspect(&key, strategy, executable.as_deref().unwrap_or_default()),
        Language {
            root,
            export,
            output,
            import,
            remove,
        } => localization::command(
            &root,
            export.as_deref(),
            output.as_deref(),
            import.as_deref(),
            remove.as_deref(),
        ),
        Eula {
            root,
            standard,
            file,
            remove,
        } => eula::command(&root, standard, file.as_deref(), remove),
        Tls {
            root,
            module,
            ca,
            server,
            remove,
        } => tls::command(&root, &module, ca.as_deref(), server.as_deref(), remove),
        Audit { dir } => engine::audit(&dir),
        Get { root, pointer } => {
            let p = SourceProject::load(&root)?.project;
            let data = json!(p);
            Ok(data
                .pointer(pointer.as_deref().unwrap_or(""))
                .context("JSON pointer not found")?
                .clone())
        }
        Set {
            root,
            pointer,
            value,
        } => edit(&root, |p| {
            let data = if value == "-" { stdin()? } else { value };
            *p.pointer_mut(&pointer).context("JSON pointer not found")? =
                serde_json::from_str(&data)?;
            Ok(())
        }),
        Apply { root } => edit(&root, |p| {
            merge(p, serde_json::from_str(&stdin()?)?);
            Ok(())
        }),
        Script { root, write } => {
            let mut src = SourceProject::load(&root)?;
            if write {
                src.script = stdin()?;
                hooks::validate(&src.script)?;
                project::atomic(
                    &model::under(&root, &src.project.script)?,
                    src.script.as_bytes(),
                )?;
            }
            Ok(json!(src.script))
        }
        Validate { root } => {
            let src = SourceProject::load(&root)?;
            src.validate(Some(&root))?;
            Ok(
                json!({"valid":true,"app":src.project.app,"modules":src.project.modules.len(),
                "scope":src.project.scope,"package_format":src.project.package_format,
                "services":src.project.services.len(),"drivers":src.project.drivers.len()}),
            )
        }
        MsiUi { ref package } | MsiApply { ref package, .. } => {
            ensure!(setup, "requires an MSI action");
            let db = native_msi::read(package)?;
            verify(&db.signature)?;
            let bundle = native_msi::open(db, Some(exe))?;
            if let MsiApply { args, .. } = action {
                native_msi::apply(bundle, &args, &mut report)
            } else {
                ui::wizard(bundle, Options::default(), cli.log)
            }
        }
        Build { root, both } => {
            let src = SourceProject::load(&root)?;
            package::build(&root, &src, both, verify)
        }
        Hash { path } => Ok(json!({"sha256":package::digest(&path)?})),
        Verify { package } => {
            if let Some(path) = package
                .as_ref()
                .filter(|path| !setup && native_msi::is_msi(path))
            {
                let bundle = native_msi::read(path)?;
                verify(&bundle.signature)?;
                let info = bundle.describe()?;
                if bundle.wizard {
                    let helper = native_msi::open(bundle, None)?;
                    verify(&helper.signature)?;
                }
                return Ok(info);
            }
            let b = open(package)?;
            let mut info = json!({"signature":b.signature,"project":b.source.project,"sha256":package::digest(&b.exe)?});
            let inner = native_msi::unwrap_exe(b)?;
            if let Some(db) = inner.msi {
                verify(&inner.signature)?;
                verify(&db.signature)?;
                info["msi"] = db.describe()?;
            }
            Ok(info)
        }
        Plan { .. } | Prefetch { .. } => {
            let fetch = matches!(action, Prefetch { .. });
            let (path, opts) = match action {
                Plan { source, options } | Prefetch { source, options } => (source, options),
                _ => unreachable!(),
            };
            let mut certificate = None;
            let (mut p, managed) = if let Some(root) =
                path.as_ref().filter(|p| !setup && p.is_dir())
            {
                ensure!(
                    !cli.require_trusted && cli.certificate_sha256.is_none(),
                    "signature policy requires a built installer"
                );
                let src = SourceProject::load(root)?;
                src.validate(Some(root))?;
                let managed = src.managed();
                (src.project, managed)
            } else if let Some(path) = path.as_ref().filter(|p| !setup && native_msi::is_msi(p)) {
                let db = native_msi::read(path)?;
                verify(&db.signature)?;
                certificate = db.signature["certificate_sha256"]
                    .as_str()
                    .map(str::to_owned);
                (db.project, db.managed)
            } else {
                let bundle = native_msi::unwrap_exe(open(path)?)?;
                certificate = bundle.signature["certificate_sha256"]
                    .as_str()
                    .map(str::to_owned);
                (
                    bundle.source.project,
                    bundle.msi.is_none_or(|db| db.managed),
                )
            };
            if fetch {
                engine::prefetch(&p, &opts, &mut report)
            } else {
                let format = p.package_format;
                p.package_format = if managed {
                    model::PackageFormat::Exe
                } else {
                    model::PackageFormat::Msi
                };
                let mut plan = engine::plan(&p, &opts, certificate.as_deref())?;
                plan["package_format"] = json!(format);
                Ok(plan)
            }
        }
        Install { .. } | Repair { .. } | Uninstall { .. } => {
            let (op, package, opts) = match action {
                Install { package, options } => (Operation::Install, package, options),
                Repair { package, options } => (Operation::Repair, package, options),
                Uninstall { package, options } => (Operation::Uninstall, package, options),
                _ => unreachable!(),
            };
            let bundle = if let Some(path) = package
                .as_ref()
                .filter(|path| !setup && native_msi::is_msi(path))
            {
                let db = native_msi::read(path)?;
                verify(&db.signature)?;
                if !db.wizard {
                    return native_msi::run_legacy(&db, op, &opts);
                }
                native_msi::open(db, None)?
            } else {
                native_msi::unwrap_exe(open(package)?)?
            };
            let mut completion = None;
            if !opts.silent && !opts.autoupdate {
                if op == Operation::Install {
                    return ui::wizard(bundle, opts, cli.log);
                }
                let native = bundle.msi.as_ref().filter(|db| !db.managed);
                let p = native.map_or(&bundle.source.project, |db| &db.project);
                let dir = engine::directory(p, opts.dir.as_deref())?;
                let detected = if native.is_some() {
                    native_msi::detect(p)?
                } else {
                    engine::detect_exe(p, &dir, bundle.signature["certificate_sha256"].as_str())?
                };
                let lang = engine::language(p, &opts, &detected)?;
                let key = if op == Operation::Repair {
                    "confirmRepair"
                } else {
                    "confirmUninstall"
                };
                let question = format!(
                    "{}\n{}\n{}",
                    localization::text(p, &lang, key),
                    p.app.name,
                    dir.display()
                );
                if !ui::confirm(&question) {
                    bail!("{}", localization::text(p, &lang, "cancelled"));
                }
                completion = Some(localization::text(p, &lang, "operationComplete").to_owned());
            }
            let result = native_msi::run(bundle, op, opts, &mut report)?;
            if let Some(message) = completion {
                ui::notice(&message);
            }
            Ok(result)
        }
    }
}

fn main() {
    let exe = env::current_exe().expect("current executable");
    let setup = package::is_setup(&exe).unwrap_or(false);
    // Generated installers allow --language and --autoupdate without an
    // install verb. Preserve explicit subcommands such as plan --language en.
    let cli = Cli::try_parse().unwrap_or_else(|err| {
        if setup
            && err.kind() == clap::error::ErrorKind::UnknownArgument
            && env::args_os().skip(1).take_while(|a| a != "--").any(|a| {
                a == "--autoupdate"
                    || a == "--language"
                    || a.to_string_lossy().starts_with("--language=")
            })
        {
            let mut args: Vec<_> = env::args_os().collect();
            args.insert(1, "install".into());
            Cli::parse_from(args)
        } else {
            err.exit()
        }
    });
    let compact = cli.json;
    let notify = (!setup && cli.command.is_none())
        || setup
            && !env::args_os().any(|a| a == "--silent" || a == "--autoupdate")
            && matches!(
                cli.command,
                None | Some(
                    Action::Install { .. }
                        | Action::Repair { .. }
                        | Action::Uninstall { .. }
                        | Action::MsiUi { .. }
                )
            );
    let mut log = None;
    let result = (|| -> Result<Value> {
        if let Some(path) = &cli.log {
            log = Some(fs::File::options().create(true).append(true).open(path)?);
        }
        dispatch(cli, &exe, setup, &mut log)
    })();
    let failed = result.is_err();
    let value = match result {
        Ok(data) => data,
        Err(e) => {
            let msg = format!("{e:#}");
            if notify {
                ui::notice(&msg);
            }
            json!({"error":msg})
        }
    };
    if let Some(mut f) = log {
        let _ = writeln!(f, "{value}");
    }
    if failed {
        diagnostic(format_args!("{value}"));
        std::process::exit(1);
    }
    if compact {
        let _ = writeln!(io::stdout().lock(), "{value}");
    } else {
        let _ = writeln!(io::stdout().lock(), "{value:#}");
    }
}
