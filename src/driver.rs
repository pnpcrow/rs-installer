//! PnP driver packages are managed by Windows, independently of MSI components.
//! Validation and planning have no device-management side effects.
use crate::model::{id_ok, relative};
use anyhow::{Context, Result, ensure};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
};

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Driver {
    pub id: String,
    /// Vendor INF within a dedicated project subfolder containing the full driver package.
    pub inf: String,
    /// Signed catalog next to the INF. Windows must select this exact catalog for the INF.
    pub catalog: String,
    /// SHA-256 of the full catalog file, supplied by a trusted source.
    #[schemars(regex(pattern = r"^[0-9a-fA-F]{64}$"))]
    pub sha256: String,
    /// On explicit apply, also request installation on matching devices. Defaults to staging only.
    #[serde(default)]
    pub install: bool,
}

fn paths(d: &Driver) -> Result<(PathBuf, PathBuf)> {
    ensure!(id_ok(&d.id), "invalid driver id: {}", d.id);
    let inf = relative(&d.inf, false)?;
    let cat = relative(&d.catalog, false)?;
    ensure!(
        inf.extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("inf"))
            && cat
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("cat"))
            && inf.parent() == cat.parent(),
        "expected a .inf and .cat in the same directory"
    );
    ensure!(
        d.sha256.len() == 64 && d.sha256.bytes().all(|c| c.is_ascii_hexdigit()),
        "invalid driver catalog SHA-256"
    );
    Ok((inf, cat))
}

pub fn validate(drivers: &[Driver]) -> Result<()> {
    let mut ids = HashSet::new();
    let mut inputs = HashSet::new();
    for d in drivers {
        let (inf, _) = paths(d).with_context(|| format!("driver {}", d.id))?;
        ensure!(
            ids.insert(d.id.to_ascii_lowercase()),
            "duplicate driver id: {}",
            d.id
        );
        ensure!(
            inputs.insert(inf.to_string_lossy().to_lowercase()),
            "duplicate driver INF: {}",
            d.inf
        );
        // The MSI includes the entire vendor folder, never the project root or build output.
        ensure!(
            inf.components().count() > 1
                && !inf.iter().next().unwrap().eq_ignore_ascii_case("dist"),
            "driver {} requires a dedicated project subfolder outside dist",
            d.id
        );
    }
    Ok(())
}

pub fn check(root: &Path, drivers: &[Driver]) -> Result<()> {
    validate(drivers)?;
    for d in drivers {
        run(root, d, false).with_context(|| format!("driver {}", d.id))?;
    }
    Ok(())
}

/// Both project and installed MSI paths must point inside a dedicated subfolder.
pub fn run(root: &Path, d: &Driver, apply: bool) -> Result<Value> {
    validate(std::slice::from_ref(d))?;
    #[cfg(windows)]
    {
        native::run(root, d, apply)
    }
    #[cfg(not(windows))]
    {
        let _ = (root, apply);
        anyhow::bail!("Windows is required for driver package verification")
    }
}

#[cfg(windows)]
mod native {
    use super::*;
    use crate::locked::{lock, parents};
    use crate::{model::under, project::walk};
    use anyhow::bail;
    use serde_json::json;
    use sha2::{Digest, Sha256};
    use std::{
        ffi::OsString,
        fs::File,
        io::{self, Seek},
        os::windows::{
            ffi::{OsStrExt, OsStringExt},
            io::AsRawHandle,
            process::CommandExt,
        },
        process::{Command, Stdio},
        ptr,
    };
    use windows::Win32::UI::Shell::IsUserAnAdmin;
    use windows_sys::Win32::{
        Devices::DeviceAndDriverInstallation::{SP_INF_SIGNER_INFO_V2_W, SetupVerifyInfFileW},
        Foundation::INVALID_HANDLE_VALUE,
        Security::WinTrust::*,
        System::SystemInformation::GetSystemDirectoryW,
    };

    fn wide(path: &Path) -> Vec<u16> {
        path.as_os_str().encode_wide().chain(Some(0)).collect()
    }
    fn text(data: &[u16]) -> Result<String> {
        let end = data
            .iter()
            .position(|c| *c == 0)
            .context("truncated driver signer information")?;
        ensure!(end > 0, "missing driver signer information");
        Ok(String::from_utf16(&data[..end])?)
    }

    fn check_catalog(cat: &Path, locked: &mut File, pin: &str) -> Result<()> {
        let mut hash = Sha256::new();
        io::copy(locked, &mut hash)?;
        ensure!(
            hex::encode(hash.finalize()).eq_ignore_ascii_case(pin),
            "driver catalog SHA-256 mismatch"
        );
        locked.rewind()?;
        let path = wide(cat);
        let mut subject = WINTRUST_FILE_INFO {
            cbStruct: size_of::<WINTRUST_FILE_INFO>() as u32,
            pcwszFilePath: path.as_ptr(),
            hFile: locked.as_raw_handle(),
            ..Default::default()
        };
        let mut data = WINTRUST_DATA {
            cbStruct: size_of::<WINTRUST_DATA>() as u32,
            dwUIChoice: WTD_UI_NONE,
            dwUnionChoice: WTD_CHOICE_FILE,
            Anonymous: WINTRUST_DATA_0 {
                pFile: &mut subject,
            },
            dwStateAction: WTD_STATEACTION_IGNORE,
            dwProvFlags: WTD_CACHE_ONLY_URL_RETRIEVAL | WTD_DISABLE_MD2_MD4,
            ..Default::default()
        };
        let mut action = WINTRUST_ACTION_GENERIC_VERIFY_V2;
        // SAFETY: the file, path and subject outlive this synchronous call. No provider state requested.
        let status =
            unsafe { WinVerifyTrust(INVALID_HANDLE_VALUE, &mut action, (&raw mut data).cast()) };
        ensure!(
            status == 0,
            "untrusted driver catalog (WinVerifyTrust 0x{status:08X})"
        );
        Ok(())
    }

    fn check_inf(inf: &Path, cat: &Path) -> Result<String> {
        let name = wide(inf);
        let mut info = SP_INF_SIGNER_INFO_V2_W {
            cbSize: size_of::<SP_INF_SIGNER_INFO_V2_W>() as u32,
            ..Default::default()
        };
        // SAFETY: the INF string is NUL-terminated, the native platform is requested,
        // and info is a writable, correctly sized SetupAPI structure.
        if unsafe { SetupVerifyInfFileW(name.as_ptr(), ptr::null(), &mut info) } == 0 {
            return Err(io::Error::last_os_error())
                .context("SetupVerifyInfFileW rejected driver INF");
        }
        let actual = PathBuf::from(text(&{ info.CatalogFile })?);
        ensure!(
            actual.is_absolute() && actual.canonicalize()? == cat.canonicalize()?,
            "Windows selected a different catalog for {}",
            inf.display()
        );
        text(&{ info.DigitalSigner })
    }

    fn pnputil() -> Result<PathBuf> {
        let mut system = [0u16; 32768];
        // SAFETY: system contains exactly the number of writable WCHARs passed here.
        let len = unsafe { GetSystemDirectoryW(system.as_mut_ptr(), system.len() as u32) } as usize;
        ensure!(
            len > 0 && len < system.len(),
            "cannot locate Windows system directory"
        );
        let exe = PathBuf::from(OsString::from_wide(&system[..len])).join("pnputil.exe");
        ensure!(
            exe.is_absolute() && exe.is_file(),
            "system PnPUtil not found"
        );
        Ok(exe)
    }

    fn arguments(inf: &Path, install: bool) -> Vec<OsString> {
        let mut args = vec!["/add-driver".into(), inf.as_os_str().to_owned()];
        if install {
            args.push("/install".into());
        }
        args
    }

    /// The only gate to the operation that changes machine state.
    fn apply_if_requested(
        apply: bool,
        elevated: bool,
        start: impl FnOnce() -> Result<i32>,
    ) -> Result<Option<(i32, bool)>> {
        if !apply {
            return Ok(None);
        }
        ensure!(
            elevated,
            "driver --apply requires an elevated administrator session"
        );
        let code = start()?;
        match code {
            0 | 3010 => Ok(Some((code, code == 3010))),
            259 => bail!(
                "PnPUtil (259): no matching device or a better driver is already installed. Check the Driver Store separately."
            ),
            _ => bail!("PnPUtil failed ({code}). Check %windir%\\inf\\setupapi.dev.log."),
        }
    }

    pub(super) fn run(root: &Path, d: &Driver, apply: bool) -> Result<Value> {
        let root = std::path::absolute(root)?;
        ensure!(
            matches!(root.components().next(),Some(std::path::Component::Prefix(p)) if matches!(p.kind(),std::path::Prefix::Disk(_)|std::path::Prefix::VerbatimDisk(_))),
            "a local drive is required for driver packages"
        );
        let inf = under(&root, &d.inf)?;
        let cat = under(&root, &d.catalog)?;
        let dir = inf.parent().context("missing driver folder")?;
        let _dirs = parents(dir)?;
        let _inf = lock(&inf, false)?;
        let mut catalog = lock(&cat, false)?;
        check_catalog(&cat, &mut catalog, &d.sha256)?;
        let signer = check_inf(&inf, &cat)?;
        walk(dir, &mut |_, _| Ok(()))?;

        let exe = pnputil()?;
        let args = arguments(&inf, d.install);
        // SAFETY: this only inspects the current token. It never requests elevation.
        let elevated = unsafe { IsUserAnAdmin().as_bool() };
        let mut plan = json!({"id":d.id,"inf":inf,"catalog":cat,"sha256":d.sha256,
            "signer":signer,"trusted":true,"install":d.install,"program":exe,
            "arguments":args.iter().map(|a|a.to_string_lossy()).collect::<Vec<_>>(),
            "requires_admin":true,"elevated":elevated,"applied":false});
        let outcome = apply_if_requested(apply, elevated, || {
            let status = Command::new(&exe)
                .args(args)
                .current_dir(exe.parent().unwrap())
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .creation_flags(0x08000000)
                .status()
                .context("could not start Windows PnPUtil")?;
            status.code().context("PnPUtil ended without an exit code")
        })?;
        if let Some((code, reboot_required)) = outcome {
            plan["reboot_required"] = json!(reboot_required);
            plan["exit_code"] = json!(code);
            plan["applied"] = json!(true);
        }
        Ok(plan)
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        #[test]
        fn simulated_command_and_exit_codes() {
            let inf = Path::new(r"C:\Test Folder\device.inf");
            assert_eq!(
                arguments(inf, false),
                ["/add-driver", inf.to_str().unwrap()]
            );
            assert_eq!(
                arguments(inf, true),
                ["/add-driver", inf.to_str().unwrap(), "/install"]
            );
            let never = || panic!("must not invoke PnPUtil");
            assert!(apply_if_requested(false, true, never).unwrap().is_none());
            assert!(apply_if_requested(true, false, never).is_err());
            let simulated = |code| apply_if_requested(true, true, || Ok(code));
            assert_eq!(simulated(0).unwrap(), Some((0, false)));
            assert_eq!(simulated(3010).unwrap(), Some((3010, true)));
            for code in [1, 5, 259, 1641, -1] {
                assert!(simulated(code).is_err());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn sample() -> Driver {
        serde_json::from_value(serde_json::json!({
            "id":"device", "inf":"drivers/device.inf", "catalog":"drivers/device.cat", "sha256":"ab".repeat(32)
        })).unwrap()
    }

    #[test]
    fn dedicated_folders_and_unique_inputs() {
        let d = sample();
        assert!(!d.install);
        validate(std::slice::from_ref(&d)).unwrap();
        for (inf, cat) in [
            ("device.inf", "device.cat"),
            ("../device.inf", "../device.cat"),
            ("drivers/device.inf", "other/device.cat"),
            ("drivers/device.inf", "drivers/device.dll"),
            ("drivers/*.inf", "drivers/device.cat"),
            ("Dist/file.inf", "Dist/file.cat"),
        ] {
            assert!(
                validate(&[Driver {
                    inf: inf.into(),
                    catalog: cat.into(),
                    ..sample()
                }])
                .is_err()
            );
        }
        assert!(
            validate(&[
                d.clone(),
                Driver {
                    id: "DEVICE".into(),
                    inf: "drivers/new.inf".into(),
                    ..sample()
                }
            ])
            .is_err()
        );
        assert!(
            validate(&[
                d,
                Driver {
                    id: "alias".into(),
                    inf: r"drivers\DEVICE.inf".into(),
                    ..sample()
                }
            ])
            .is_err()
        );
        assert!(
            validate(&[Driver {
                sha256: "bad".into(),
                ..sample()
            }])
            .is_err()
        );
    }
    #[cfg(windows)]
    #[test]
    fn invalid_catalog_fails_before_any_driver_operation() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let mut d = sample();
        std::fs::create_dir(temp.path().join("drivers"))?;
        std::fs::write(
            temp.path().join(&d.inf),
            "[Version]\r\nCatalogFile=device.cat\r\n",
        )?;
        let cat = temp.path().join(&d.catalog);
        std::fs::write(&cat, "not a signed catalog")?;
        assert!(
            run(temp.path(), &d, false)
                .unwrap_err()
                .to_string()
                .contains("SHA-256 mismatch")
        );
        d.sha256 = crate::package::digest(&cat)?;
        assert!(
            run(temp.path(), &d, false)
                .unwrap_err()
                .to_string()
                .contains("untrusted driver catalog")
        );
        Ok(())
    }
}
