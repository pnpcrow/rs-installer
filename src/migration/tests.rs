use super::*;
use crate::{
    engine::{Operation, Options},
    native_msi,
    package::{self, Bundle},
    project::{self, SourceProject},
};
use std::{env, process::Command};
use winreg::{RegKey, enums::*};

#[test]
#[ignore = "signs a private EXE and runs a disposable test uninstaller"]
fn pinned_exe_restores_settings_even_after_removal_failure() -> Result<()> {
    let mut f = Fixture::new()?;
    let output = Command::new(env::var_os("RUSTC").unwrap_or_else(|| "rustc".into()))
        .env("RSI_TEST_LEGACY_DIR", &f.dir)
        .env("RSI_TEST_LEGACY_KEY", &f.key)
        .arg("--edition=2024")
        .arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/legacy_uninstaller.rs"))
        .arg("-o")
        .arg(f.dir.join("unins000.exe"))
        .output()?;
    ensure!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let mut rule: Rule =
        serde_json::from_value(inspect(&f.key, Strategy::Uninstall, "")?["rule"].take())?;
    assert_eq!(rule.executable, "unins000.exe");
    assert!(rule.args.is_empty());
    rule.args = vec!["--fixture".into(), "one argument".into()];
    f.src.project.migrations = vec![rule];
    let setup = f.build(false)?;
    let run = |consent| {
        let bundle = Bundle::open(Path::new(setup["output"].as_str().unwrap()))?;
        let opts = Options {
            silent: true,
            accept_migration: consent,
            ..Default::default()
        };
        engine::run(bundle, Operation::Install, opts, &mut |_, _| Ok(()))
    };
    assert!(
        run(false)
            .unwrap_err()
            .to_string()
            .contains("--accept-migration")
    );
    f.pristine()?;
    fs::write(f.dir.join("simulate-failure"), "")?;
    let error = run(true).unwrap_err();
    ensure!(error.to_string().contains('7'), "{error:#}");
    f.pristine()?;
    fs::remove_file(f.dir.join("simulate-failure"))?;
    run(true)?;
    assert!(f.registry().is_err());
    assert_eq!(fs::read_to_string(f.dir.join("prefs.ini"))?, "personal");
    assert_eq!(fs::read_to_string(f.dir.join("user.txt"))?, "do not touch");
    assert!(f.dir.join(model::RECEIPT).exists());
    Ok(())
}

// Only a new, random, flat registration under HKCU and a temporary directory.
struct Fixture {
    temp: tempfile::TempDir,
    key: String,
    dir: PathBuf,
    src: SourceProject,
}

fn arp(key: &str) -> String {
    format!(r"Software\Microsoft\Windows\CurrentVersion\Uninstall\{key}")
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = RegKey::predef(HKEY_CURRENT_USER).delete_subkey(arp(&self.key));
    }
}

impl Fixture {
    fn new() -> Result<Self> {
        let temp = tempfile::tempdir()?;
        let dir = temp.path().join("이전 설치");
        let key = format!("RsiMigrationTest{}", uuid::Uuid::new_v4().simple());
        let root = temp.path().join("project");
        let mut src = project::init(&root, &key, "Example", "ko")?;
        src.project.register_uninstaller = false;
        src.project.settings.files = vec!["prefs.ini".into()];
        src.project.app.version = "2.0.0".into();
        fs::write(root.join("payload/prefs.ini"), "default")?;
        fs::create_dir(&dir)?;
        fs::copy(env::current_exe()?, dir.join("old.exe"))?;
        fs::write(dir.join("prefs.ini"), "personal")?;
        fs::write(dir.join("README.txt"), "previous")?;
        fs::write(dir.join("obsolete.txt"), "retire")?;
        fs::write(dir.join("user.txt"), "do not touch")?;
        let (reg, disposition) = RegKey::predef(HKEY_CURRENT_USER).create_subkey(arp(&key))?;
        ensure!(disposition == REG_CREATED_NEW_KEY, "unexpected test key");
        let mut result = Self {
            temp,
            key,
            dir,
            src,
        };
        reg.set_value("DisplayName", &"Previous Example")?;
        reg.set_value("DisplayVersion", &"2025 R2")?;
        reg.set_value("Publisher", &"Example Vendor")?;
        reg.set_value("InstallLocation", &result.dir.to_str().unwrap())?;
        reg.set_value(
            "UninstallString",
            &format!(
                r#""{}\unins000.exe" --never-run-this"#,
                result.dir.display()
            ),
        )?;
        reg.set_value("ExtraDword", &123u32)?;
        let mut rule: Rule = serde_json::from_value(
            inspect(&result.key, Strategy::Cleanup, "old.exe")?["rule"].take(),
        )?;
        rule.files
            .extend(["README.txt", "obsolete.txt", "optional.txt"].map(str::to_owned));
        result.src.project.migrations.push(rule);
        Ok(result)
    }

    fn registry(&self) -> std::io::Result<RegKey> {
        RegKey::predef(HKEY_CURRENT_USER)
            .open_subkey_with_flags(arp(&self.key), KEY_READ | KEY_WRITE)
    }

    fn build(&self, both: bool) -> Result<Value> {
        ensure!(
            env::var_os("RSI_SIGN_THUMBPRINT").is_none()
                && env::var_os("RSI_TIMESTAMP_URL").is_none(),
            "test requires local signing"
        );
        package::build(&self.temp.path().join("project"), &self.src, both, |_| {
            Ok(())
        })
    }

    fn pristine(&self) -> Result<()> {
        assert_eq!(self.registry()?.get_value::<u32, _>("ExtraDword")?, 123);
        for (name, expected) in [
            ("prefs.ini", "personal"),
            ("README.txt", "previous"),
            ("obsolete.txt", "retire"),
            ("user.txt", "do not touch"),
        ] {
            assert_eq!(fs::read_to_string(self.dir.join(name))?, expected);
        }
        assert!(self.dir.join("old.exe").is_file());
        assert!(!self.dir.join(model::RECEIPT).exists());
        Ok(())
    }
}

#[test]
fn validate_only_explicit_paths_and_exact_app_identity() -> Result<()> {
    let f = Fixture::new()?;
    let p = &f.src.project;
    p.validate()?;
    for value in [
        "..",
        "../user.txt",
        "bin/*",
        "PREFS.ini",
        "C:\\Other",
        "a:stream",
        ".rsi-receipt.json",
        "OLD.EXE",
    ] {
        let mut bad = p.clone();
        bad.migrations[0].files.push(value.into());
        assert!(bad.validate().is_err(), "{value}");
    }
    for value in ["", "RSI-test", r"other\name", "*", ".."] {
        assert!(valid_key(value, Strategy::Cleanup).is_err());
    }
    assert!(valid_key("ABC", Strategy::Msi).is_err());
    let mut bad = p.clone();
    bad.scope = model::Scope::Machine;
    assert!(bad.validate().is_err());
    let mut bad = p.clone();
    bad.migrations[0].publisher = "different".into();
    assert!(find(&bad).is_err());
    let mut bad = p.clone();
    bad.migrations[0].version = "older".into();
    assert!(find(&bad).is_err());
    bad.migrations.push(p.migrations[0].clone());
    assert!(find(&bad)?.is_some());
    bad.migrations[0].version.clear();
    assert!(find(&bad).is_err());
    let mut bad = p.clone();
    bad.migrations[0].sha256 = "00".repeat(32);
    assert!(find(&bad).is_err());
    let opts = Options::default();
    let plan = engine::plan(p, &opts, None)?;
    assert_eq!(plan["action"], "migrate");
    assert_eq!(plan["directory"], json!(f.dir));
    assert_eq!(plan["requires_migration_consent"], true);
    assert!(!plan.to_string().contains("personal"));
    assert!(engine::directory(p, Some(&f.temp.path().join("elsewhere"))).is_err());
    let mut state = engine::detect_exe(p, &f.dir, None)?;
    assert!(engine::select_operation(Operation::Install, &opts, &state).is_err());
    let mut opts = Options {
        autoupdate: true,
        accept_migration: true,
        ..Default::default()
    };
    assert!(engine::select_operation(Operation::Install, &opts, &state).is_err());
    opts.autoupdate = false;
    opts.defer_desktop = true;
    opts.migration_preview = state.migration.take();
    f.registry()?.set_value("AfterPreview", &1u32)?;
    let changed = engine::detect_exe(p, &f.dir, None)?;
    assert!(engine::select_operation(Operation::Install, &opts, &changed).is_err());
    let mut transaction = Changes::new(f.temp.path())?;
    assert!(
        opts.migration_preview
            .unwrap()
            .apply(p, &mut transaction)
            .is_err()
    );
    f.pristine()?;
    f.registry()?.set_value("WindowsInstaller", &1u32)?;
    assert!(find(p).is_err());
    RegKey::predef(HKEY_CURRENT_USER).delete_subkey(arp(&f.key))?;
    assert_eq!(
        engine::plan(p, &Options::default(), None)?["action"],
        "install"
    );
    Ok(())
}

#[test]
#[ignore = "signs disposable EXE/MSI packages and uses an isolated per-user app registration"]
fn cleanup_and_rollback_in_both_formats() -> Result<()> {
    let mut f = Fixture::new()?;
    fs::write(f.temp.path().join("project/payload/new.txt"), "new")?;
    f.src.script = r#"function migrateSettings(ctx) {
        if (ctx.operation !== "migrate") fail("unexpected operation");
        if (ctx.migration.strategy !== "cleanup") fail("unexpected strategy");
        writeFile("prefs.ini",ctx.settings["prefs.ini"]+"|"+ctx.previousVersion);
    }"#
    .into();
    let pair = f.build(true)?;
    let run = |format: &str, op: Operation, fail: bool| {
        let path = Path::new(pair[format]["output"].as_str().unwrap());
        let bundle = if format == "exe" {
            native_msi::unwrap_exe(Bundle::open(path)?)?
        } else {
            native_msi::open(native_msi::read(path)?, None)?
        };
        assert_eq!(bundle.source.project.migrations, f.src.project.migrations);
        let opts = Options {
            silent: true,
            accept_migration: op == Operation::Migrate,
            dir: Some(f.dir.clone()),
            ..Default::default()
        };
        engine::run_managed(
            bundle,
            if op == Operation::Migrate {
                Operation::Install
            } else {
                op
            },
            opts,
            &mut |_, _| Ok(()),
            &mut |actual, _| {
                assert_eq!(actual, op);
                assert!(f.registry().is_err());
                ensure!(!fail, "simulated registration failure");
                Ok(Value::Null)
            },
        )
    };
    // A file outside the approved list must not be replaced, even when the
    // signed package has a file of the same name.
    let collision = f.dir.join("new.txt");
    fs::write(&collision, "user file")?;
    let error = run("msi", Operation::Migrate, false).unwrap_err();
    ensure!(error.to_string().contains("new.txt"), "{error:#}");
    assert_eq!(fs::read_to_string(&collision)?, "user file");
    f.pristine()?;
    fs::remove_file(&collision)?;
    let error = run("exe", Operation::Migrate, true).unwrap_err();
    ensure!(
        error.to_string().contains("simulated registration failure"),
        "{error:#}"
    );
    f.pristine()?;
    let result = run("msi", Operation::Migrate, false)?;
    assert_eq!(result["migration"]["rule"]["key"], f.key);
    assert_eq!(
        fs::read_to_string(f.dir.join("prefs.ini"))?,
        "personal|2025 R2"
    );
    assert!(!f.dir.join("obsolete.txt").exists() && !f.dir.join("old.exe").exists());
    assert!(!fs::read_to_string(f.dir.join(model::RECEIPT))?.contains("migrations"));
    fs::remove_file(f.dir.join("README.txt"))?;
    run("exe", Operation::Repair, false)?;
    assert!(f.dir.join("README.txt").exists());
    run("msi", Operation::Uninstall, false)?;
    assert_eq!(fs::read_to_string(f.dir.join("user.txt"))?, "do not touch");
    assert_eq!(
        fs::read_to_string(f.dir.join("prefs.ini"))?,
        "personal|2025 R2"
    );
    assert!(!f.dir.join(model::RECEIPT).exists());
    Ok(())
}
