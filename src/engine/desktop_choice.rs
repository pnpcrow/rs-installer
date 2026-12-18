//! A wizard finishes the installation before offering a shortcut. Keep the
//! signed target selection in the host and bind it to this exact receipt.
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
pub fn finish_desktop(result: &Value, checked: bool) -> Result<()> {
    finish(result, checked, integration::desktop)
}

#[cfg(windows)]
fn finish(
    result: &Value,
    checked: bool,
    apply: impl FnOnce(&Path, &Project, &[Shortcut]) -> Result<integration::Undo>,
) -> Result<()> {
    let dir = Path::new(
        result["directory"]
            .as_str()
            .context("missing installation folder")?,
    );
    let offer = &result["desktop_shortcut"];
    let _lock = lock_destination(dir, "다른 설치 작업이 진행 중입니다.")?;
    maintenance::check_path(dir)?;
    let path = dir.join(RECEIPT);
    reject_link(&path)?;
    let bytes = fs::read(&path)?;
    ensure!(
        offer["receipt_sha256"] == hex::encode(Sha256::digest(&bytes)),
        "설치 이후 앱 상태가 변경되었습니다. The installation has changed."
    );
    // Patch only the shortcut fields. Older receipts may contain additional
    // protection for settings that their original uninstaller still needs.
    let mut raw: Value = serde_json::from_slice(&bytes)?;
    let receipt: Receipt = serde_json::from_value(raw.clone())?;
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
    let mut effective = receipt.project.shortcuts;
    effective.retain(|link| !is_launcher(link));
    effective.extend(links);
    raw["project"]["shortcuts"] = json!(effective);
    raw["desktop_shortcut"] = json!(checked);
    save_json(&path, &raw)?;
    changes.commit();
    Ok(())
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use crate::{native_msi, package, project};
    use winreg::{RegKey, enums::HKEY_CURRENT_USER};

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
            finish(state, checked, |dir, old, desired| {
                integration::test_desktop(dir, old, desired, &folder, &hashes)
            })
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
