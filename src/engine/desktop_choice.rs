//! Bind the wizard's optional shortcuts and restart to this exact installation.
//! Only booleans come back from the web view, never launch targets or arguments.
use super::*;
use crate::{desktop::is_launcher, model::Shortcut};

pub(super) fn prepare(
    shortcuts: &mut Vec<Shortcut>,
    old: Option<&Receipt>,
    launchers: &[Shortcut],
    interactive: bool,
) {
    shortcuts.retain(|link| !is_launcher(link));
    // Preserve existing managed links across maintenance. Defer new links
    // to Finish. Unattended updates honor the last interactive decision.
    let enabled = old.is_some_and(|r| {
        if interactive {
            r.project.shortcuts.iter().any(is_launcher) && r.desktop_shortcut != Some(false)
        } else {
            r.desktop_shortcut == Some(true)
        }
    });
    if enabled {
        shortcuts.extend_from_slice(launchers);
    }
}

pub(super) fn offer(dir: &Path, launchers: &[Shortcut], preference: Option<bool>) -> Result<Value> {
    let first = launchers.first().context("missing launcher")?;
    Ok(json!({
        "name":first.name, "path":first.path, "checked":preference.unwrap_or(true),
        "links":launchers, "receipt_sha256":digest(&dir.join(RECEIPT))?
    }))
}

#[cfg(windows)]
pub fn finish_wizard(
    result: &Value,
    desktop: Option<bool>,
    startup: Option<bool>,
    restart_args: Option<&[String]>,
) -> Result<()> {
    finish(
        result,
        desktop,
        startup,
        restart_args,
        integration::desktop,
        &integration::startup,
    )
}

#[cfg(windows)]
pub(super) fn finish(
    result: &Value,
    desktop: Option<bool>,
    startup: Option<bool>,
    restart_args: Option<&[String]>,
    apply: impl FnOnce(&Path, &Project, &[Shortcut]) -> Result<integration::Undo>,
    sign_in: &startup::Apply,
) -> Result<()> {
    let dir = Path::new(
        result["directory"]
            .as_str()
            .context("missing installation folder")?,
    );
    let offer = &result["desktop_shortcut"];
    let proposal = &result["startup"];
    ensure!(
        startup.is_some() == proposal.is_object(),
        "invalid startup choice"
    );
    ensure!(
        desktop.is_some() == offer.is_object(),
        "invalid desktop choice"
    );
    ensure!(
        restart_args.is_none() || result["restart_app"] == true,
        "no pending restart"
    );
    if desktop.is_none() && startup.is_none() && restart_args.is_none() {
        return Ok(());
    }
    let _lock = lock_destination(dir, "다른 설치 작업이 진행 중입니다.")?;
    maintenance::check_path(dir)?;
    let path = dir.join(RECEIPT);
    reject_link(&path)?;
    let bytes = fs::read(&path)?;
    let hash = hex::encode(Sha256::digest(&bytes));
    let target = &result["restart_target"];
    ensure!(
        (desktop.is_none() || offer["receipt_sha256"] == hash)
            && (startup.is_none() || proposal["receipt_sha256"] == hash)
            && (restart_args.is_none() || target["receipt_sha256"] == hash),
        "설치 이후 앱 상태가 변경되었습니다. The installation has changed."
    );
    let launch = || -> Result<()> {
        if let Some(args) = restart_args {
            launch_installed(
                dir,
                target["path"].as_str().context("missing launch target")?,
                target["sha256"].as_str().context("missing launch hash")?,
                args,
            )?;
        }
        Ok(())
    };
    if desktop.is_none() && startup.is_none() {
        return launch();
    }
    // Patch only the shortcut fields. Older receipts may contain additional
    // protection for settings that their original uninstaller still needs.
    let mut raw: Value = serde_json::from_slice(&bytes)?;
    let receipt: Receipt = serde_json::from_value(raw.clone())?;
    let localized_error =
        |err| integration_error(&receipt.project, &receipt.project.wizard_language, err);
    let mut changes = Vec::new();
    if let Some(checked) = desktop {
        changes.push(
            update_desktop(dir, &receipt, offer, checked, &mut raw, apply)
                .map_err(localized_error)?,
        );
    }
    if let Some(checked) = startup {
        let choice = receipt.startup.as_ref().context("missing startup choice")?;
        choice.validate_receipt(&receipt)?;
        ensure!(
            proposal["executable"] == choice.launch.executable
                && proposal["args"] == json!(choice.launch.args)
                && proposal["checked"] == choice.enabled,
            "startup choice changed"
        );
        if checked {
            choice.verify(dir, &receipt.files)?;
        }
        if checked != choice.enabled {
            changes.push(
                sign_in(
                    dir,
                    &receipt.project.app.id,
                    choice.active(),
                    checked.then_some(&choice.launch),
                    Operation::Install,
                )
                .map_err(localized_error)?,
            );
            raw["startup"]["enabled"] = json!(checked);
        }
    }
    if changes.is_empty() {
        return launch();
    }
    save_json(&path, &raw)?;
    if let Err(err) = launch() {
        // Roll back both link choices and the receipt together on failure
        // so Retry can use the original offer without reinstalling.
        crate::project::atomic(&path, &bytes)?;
        return Err(err);
    }
    for change in changes {
        change.commit();
    }
    Ok(())
}

#[cfg(windows)]
fn update_desktop(
    dir: &Path,
    receipt: &Receipt,
    offer: &Value,
    checked: bool,
    raw: &mut Value,
    apply: impl FnOnce(&Path, &Project, &[Shortcut]) -> Result<integration::Undo>,
) -> Result<integration::Undo> {
    let links: Vec<Shortcut> = if checked {
        serde_json::from_value(offer["links"].clone())?
    } else {
        Vec::new()
    };
    for link in &links {
        ensure!(is_launcher(link), "invalid launcher");
        let expected = receipt
            .files
            .get(&link.path)
            .context("missing installed executable")?;
        let file = under(dir, &link.path)?;
        ensure!(
            file.is_file() && digest(&file)? == *expected,
            "실행 파일이 변경되었거나 없습니다. The installed executable changed or is missing."
        );
    }
    let changes = apply(dir, &receipt.project, &links)?;
    let mut effective = receipt.project.shortcuts.clone();
    effective.retain(|link| !is_launcher(link));
    effective.extend(links);
    raw["project"]["shortcuts"] = json!(effective);
    raw["desktop_shortcut"] = json!(checked);
    Ok(changes)
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use crate::{native_msi, package, project};
    use winreg::{RegKey, enums::HKEY_CURRENT_USER};

    const FIXTURE: &str = "rsi-finish-fixture.exe";

    #[test]
    #[ignore = "private child of the wizard restart test"]
    fn record_restart() -> Result<()> {
        if env::current_exe()?.ends_with(FIXTURE) {
            fs::write("restarted", b"ok")?;
        }
        Ok(())
    }

    #[test]
    #[ignore = "runs a signed test application in a temporary installation"]
    fn wizard_restart_waits_for_finish_and_rechecks_the_installation() -> Result<()> {
        use std::{
            process::Command,
            thread,
            time::{Duration, Instant},
        };
        if env::var_os("RSI_SIGN_THUMBPRINT").is_some()
            || env::var_os("RSI_TIMESTAMP_URL").is_some()
        {
            return Ok(());
        }
        let tmp = tempfile::tempdir()?;
        let root = tmp.path().join("project");
        let dir = tmp.path().join("app");
        let id = format!("RsiRestart{}", uuid::Uuid::new_v4().simple());
        let mut src = project::init(&root, &id, &id, "ko")?;
        src.project.register_uninstaller = false;
        src.project.autoupdate.executable = FIXTURE.into();
        src.project.autoupdate.args = vec![
            "--exact".into(),
            "engine::desktop_choice::tests::record_restart".into(),
            "--ignored".into(),
        ];
        let args = &src.project.autoupdate.args;
        fs::copy(env::current_exe()?, root.join("payload").join(FIXTURE))?;
        let pair = package::build(&root, &src, true, |_| Ok(()))?;
        let install = |format: &str, mode| -> Result<Value> {
            let path = Path::new(pair[format]["output"].as_str().unwrap());
            let bundle = if format == "exe" {
                native_msi::unwrap_exe(Bundle::open(path)?)?
            } else {
                native_msi::open(native_msi::read(path)?, None)?
            };
            assert_eq!(&bundle.source.project.autoupdate.args, args);
            run_managed(
                bundle,
                Operation::Install,
                Options {
                    defer_desktop: true,
                    dir: Some(dir.clone()),
                    mode: Some(mode),
                    ..Default::default()
                },
                &mut |_, _| Ok(()),
                &mut |_, _| Ok(Value::Null),
            )
        };
        let app = dir.join(FIXTURE);
        let marker = dir.join("restarted");
        let ready = tmp.path().join("ready");
        let wait = |path: &Path| -> Result<()> {
            let now = Instant::now();
            while !path.exists() {
                ensure!(
                    now.elapsed() < Duration::from_secs(8),
                    "missing {}",
                    path.display()
                );
                thread::sleep(Duration::from_millis(25));
            }
            Ok(())
        };
        let open = || -> Result<_> {
            let child = Command::new(&app)
                .args(["--exact", "app_process::tests::fixture", "--ignored"])
                .env("RSI_TEST_APP_READY", &ready)
                .spawn()?;
            wait(&ready)?;
            fs::remove_file(&ready)?;
            Ok(child)
        };
        let fresh = install("exe", Operation::Install)?;
        assert!(fresh["restart_app"].is_null());
        assert!(finish_wizard(&fresh, Some(false), None, Some(args)).is_err());
        let idle = install("msi", Operation::Repair)?;
        assert!(idle["restart_app"].is_null());
        let mut child = open()?;
        let reinstall = install("exe", Operation::Reinstall)?;
        assert!(child.wait()?.success());
        assert_eq!(reinstall["restart_app"], true);
        finish_wizard(&reinstall, Some(false), None, None)?;
        let mut child = open()?;
        let repair = install("msi", Operation::Repair)?;
        assert!(child.wait()?.success());
        assert_eq!(repair["installed_files"], 0);
        assert_eq!(repair["restart_app"], true);
        assert!(!marker.exists());

        // A user may already have reopened the app while Finish is on screen.
        // The restart-only path must not launch another copy or require a link.
        let mut reopened = open()?;
        let mut restart_only = repair.clone();
        restart_only
            .as_object_mut()
            .unwrap()
            .remove("desktop_shortcut");
        finish_wizard(&restart_only, None, None, Some(args))?;
        crate::app_process::shutdown(std::slice::from_ref(&app), 5, false)?;
        assert!(reopened.wait()?.success());
        assert!(!marker.exists());

        let receipt = dir.join(RECEIPT);
        let before = fs::read(&receipt)?;
        fs::write(&receipt, b"changed")?;
        assert!(finish_wizard(&repair, Some(false), None, Some(args)).is_err());
        fs::write(&receipt, &before)?;
        fs::write(&app, b"changed")?;
        assert!(finish_wizard(&repair, Some(false), None, Some(args)).is_err());
        assert_eq!(fs::read(&receipt)?, before);
        assert!(!marker.exists());
        fs::copy(env::current_exe()?, &app)?;
        finish_wizard(&repair, Some(false), None, Some(args))?;
        wait(&marker)?;
        Ok(())
    }

    #[test]
    fn signed_wizard_defers_the_launcher_and_remembers_the_finish_choice() -> Result<()> {
        // Neither a release signing key nor the user's actual desktop is a test fixture.
        if env::var_os("RSI_SIGN_THUMBPRINT").is_some()
            || env::var_os("RSI_TIMESTAMP_URL").is_some()
        {
            return Ok(());
        }
        let temp = tempfile::tempdir()?;
        let root = temp.path().join("project");
        let dir = temp.path().join("app");
        let folder = temp.path().join("desktop");
        fs::create_dir(&folder)?;
        let id = format!("RsiDesktop{}", uuid::Uuid::new_v4().simple());
        let mut src = project::init(&root, &id, &id, "ko")?;
        src.project.register_uninstaller = false;
        fs::write(root.join("payload/program.exe"), b"Test EXE")?;
        let pair = package::build(&root, &src, true, |_| Ok(()))?;
        let install = |format: &str| -> Result<Value> {
            let path = Path::new(pair[format]["output"].as_str().unwrap());
            let bundle = if format == "exe" {
                native_msi::unwrap_exe(Bundle::open(path)?)?
            } else {
                native_msi::open(native_msi::read(path)?, None)?
            };
            let opts = Options {
                defer_desktop: true,
                dir: Some(dir.clone()),
                ..Default::default()
            };
            // Test the signed payload and transaction without registering a real product.
            run_managed(
                bundle,
                Operation::Install,
                opts,
                &mut |_, _| Ok(()),
                &mut |_, _| Ok(Value::Null),
            )
        };
        let hashes = format!(r"Software\{id}");
        let choose = |state: &Value, checked| {
            finish(
                state,
                Some(checked),
                None,
                None,
                |dir, old, desired| integration::test_desktop(dir, old, desired, &folder, &hashes),
                &integration::startup,
            )
        };
        let link = folder.join(format!("{id}.lnk"));
        let result = install("exe")?;
        assert_eq!(result["desktop_shortcut"]["checked"], true);
        assert_eq!(result["desktop_shortcut"]["path"], "program.exe");
        assert!(read_receipt(&dir)?.unwrap().project.shortcuts.is_empty());
        choose(&result, false)?;
        assert!(!link.exists());
        assert!(choose(&result, true).is_err(), "stale offer was reused");

        let repair = install("msi")?;
        assert_eq!(repair["desktop_shortcut"]["checked"], false);
        fs::write(dir.join("program.exe"), b"changed")?;
        assert!(choose(&repair, true).is_err());
        assert!(!link.exists());
        fs::write(dir.join("program.exe"), b"Test EXE")?;
        choose(&repair, true)?;
        assert!(link.is_file());
        let current = read_receipt(&dir)?.unwrap();
        assert_eq!(current.desktop_shortcut, Some(true));
        assert_eq!(current.project.shortcuts[0].path, "program.exe");
        let mut next = Vec::new();
        prepare(&mut next, Some(&current), &current.project.shortcuts, false);
        assert_eq!(next.len(), 1);
        let again = json!({"directory":dir, "desktop_shortcut":offer(&dir, &next, Some(true))?});
        choose(&again, false)?;
        assert!(!link.exists());
        let current = read_receipt(&dir)?.unwrap();
        assert_eq!(current.desktop_shortcut, Some(false));
        prepare(&mut next, Some(&current), &[], false);
        assert!(next.is_empty());
        RegKey::predef(HKEY_CURRENT_USER).delete_subkey(&hashes)?;
        Ok(())
    }
}
