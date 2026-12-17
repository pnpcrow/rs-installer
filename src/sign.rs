//! Authenticode signatures for Windows PE and Windows Installer packages.

use anyhow::{Result, ensure};
use std::{
    fs::File,
    io::{Read, Seek, SeekFrom},
    path::Path,
};

#[cfg(windows)]
pub use windows::{sign, verify};

#[cfg(not(windows))]
pub fn sign(_: &Path, _: &Path) -> Result<serde_json::Value> {
    anyhow::bail!("Authenticode signing requires Windows")
}

#[cfg(not(windows))]
pub fn verify(_: &Path) -> Result<serde_json::Value> {
    anyhow::bail!("Authenticode verification requires Windows")
}

/// The security data directory uses a file offset, unlike all the other PE
/// directories. Only the bytes before that table can contain the bundle footer.
pub fn payload_end(exe: &Path) -> Result<u64> {
    let mut file = File::open(exe)?;
    let length = file.metadata()?.len();
    #[cfg(not(windows))]
    if read_at::<2>(&mut file, 0)? != *b"MZ" {
        return Ok(length);
    }
    ensure!(read_at::<2>(&mut file, 0)? == *b"MZ", "Invalid DOS header");
    let pe = u32::from_le_bytes(read_at(&mut file, 0x3c)?) as u64;
    ensure!(
        read_at::<4>(&mut file, pe)? == *b"PE\0\0",
        "Invalid PE header"
    );
    let optional = pe + 24;
    let size = u16::from_le_bytes(read_at(&mut file, pe + 20)?) as u64;
    let dirs = match u16::from_le_bytes(read_at(&mut file, optional)?) {
        0x10b => 96,  // PE32
        0x20b => 112, // PE32+
        _ => anyhow::bail!("Unsupported PE format"),
    };
    ensure!(
        size >= dirs && optional + size <= length,
        "Invalid PE optional header"
    );
    if u32::from_le_bytes(read_at(&mut file, optional + dirs - 4)?) < 5 {
        return Ok(length);
    }
    ensure!(size >= dirs + 40, "Missing PE security directory");
    let security = optional + dirs + 8 * 4;
    let offset = u32::from_le_bytes(read_at(&mut file, security)?) as u64;
    let bytes = u32::from_le_bytes(read_at(&mut file, security + 4)?) as u64;
    if (offset, bytes) == (0, 0) {
        return Ok(length);
    }
    ensure!(
        offset >= optional + size
            && offset.is_multiple_of(8)
            && bytes >= 8
            && offset + bytes == length,
        "Invalid PE certificate table or unsigned trailing data"
    );
    Ok(offset)
}

fn read_at<const N: usize>(file: &mut File, offset: u64) -> Result<[u8; N]> {
    file.seek(SeekFrom::Start(offset))?;
    let mut bytes = [0; N];
    file.read_exact(&mut bytes)?;
    Ok(bytes)
}

#[cfg(windows)]
mod windows {
    use super::{payload_end, read_at};
    use anyhow::{Context, Result, bail, ensure};
    use serde_json::{Value, json};
    use sha2::{Digest, Sha256};
    use std::{
        env,
        ffi::CStr,
        fs,
        os::windows::{
            ffi::OsStrExt,
            fs::{MetadataExt, OpenOptionsExt},
            io::AsRawHandle,
            process::CommandExt,
        },
        path::{Path, PathBuf},
        process::Command,
    };
    use windows_sys::Win32::{
        Foundation::{CERT_E_UNTRUSTEDROOT, INVALID_HANDLE_VALUE},
        Security::WinTrust::*,
    };

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
    const FILE_SHARE_READ: u32 = 1;

    // Only an MSI database may use the structured-storage SIP instead of the
    // PE certificate table. Renaming an executable must not skip PE checks.
    fn is_msi(path: &Path) -> bool {
        path.extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("msi"))
    }

    fn msi_signed(path: &Path) -> Result<bool> {
        let package = msi::open(path).context("Invalid Windows Installer database")?;
        ensure!(
            package.package_type() == msi::PackageType::Installer,
            "Expected Windows Installer package"
        );
        Ok(package.has_digital_signature())
    }

    pub fn sign(root: &Path, installer: &Path) -> Result<Value> {
        let installer = std::path::absolute(installer)?;
        let signed = if is_msi(&installer) {
            msi_signed(&installer)?
        } else {
            payload_end(&installer)? != installer.metadata()?.len()
        };
        ensure!(!signed, "Installer already signed");
        match (
            env::var_os("RSI_SIGN_THUMBPRINT"),
            env::var_os("RSI_TIMESTAMP_URL"),
        ) {
            (None, None) => sign_local(root, &installer),
            (Some(thumb), Some(url)) => {
                let thumb = thumb.to_str().context("Invalid certificate thumbprint")?;
                let url = url.to_str().context("Invalid timestamp URL")?;
                ensure!(
                    thumb.len() == 40 && thumb.bytes().all(|b| b.is_ascii_hexdigit()),
                    "RSI_SIGN_THUMBPRINT must be 40 hexadecimal digits"
                );
                ensure!(
                    (url.starts_with("https://") || url.starts_with("http://"))
                        && !url.contains(['@', '?', '#'])
                        && !url.contains(char::is_whitespace),
                    "RSI_TIMESTAMP_URL must be a public RFC 3161 HTTP(S) URL without credentials or query string"
                );
                let tool = signtool()?;
                let output = Command::new(&tool)
                    .current_dir(tool.parent().context("Invalid SignTool path")?)
                    .creation_flags(CREATE_NO_WINDOW)
                    .args([
                        "sign", "/sha1", thumb, "/fd", "SHA256", "/tr", url, "/td", "SHA256",
                    ])
                    .arg(&installer)
                    .output()
                    .context("Failed to start SignTool")?;
                // Exit code 2 is a warning, including a failed timestamp.
                ensure!(
                    output.status.success(),
                    "SignTool failed ({}): {}{}",
                    output.status,
                    String::from_utf8_lossy(&output.stderr),
                    String::from_utf8_lossy(&output.stdout)
                );
                let info = verify(&installer)?;
                ensure!(
                    info["trusted"] == true && info["timestamped"] == true,
                    "Release signing requires a trusted chain and a timestamp"
                );
                Ok(info)
            }
            _ => bail!("Release signing requires both RSI_SIGN_THUMBPRINT and RSI_TIMESTAMP_URL"),
        }
    }

    fn signtool() -> Result<PathBuf> {
        if let Some(path) = env::var_os("RSI_SIGNTOOL") {
            let path = PathBuf::from(path);
            ensure!(
                path.is_absolute() && path.is_file(),
                "RSI_SIGNTOOL must be an absolute path to SignTool.exe"
            );
            return Ok(path);
        }
        let bin = PathBuf::from(env::var_os("ProgramFiles(x86)").context("Set RSI_SIGNTOOL")?)
            .join(r"Windows Kits\10\bin");
        fs::read_dir(bin)
            .context("Install Windows SDK signing tools or set RSI_SIGNTOOL")?
            .flatten()
            .map(|entry| entry.path().join(r"x64\signtool.exe"))
            .filter(|path| path.is_file())
            .max()
            .context("SignTool missing. Set RSI_SIGNTOOL")
    }

    fn sign_local(root: &Path, installer: &Path) -> Result<Value> {
        let dir = std::path::absolute(root)?.join(".rs-installer");
        let key = dir.join("signing.pfx.dpapi");
        fs::create_dir_all(&dir)?;
        for path in [&dir, &key] {
            match path.symlink_metadata() {
                Ok(meta) => ensure!(
                    meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0,
                    "Refusing linked signing path {}",
                    path.display()
                ),
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => (),
                Err(err) => return Err(err.into()),
            }
        }
        let ignore = dir.join(".gitignore");
        if !ignore.try_exists()? {
            use std::io::Write;
            fs::File::create_new(ignore)?.write_all(b"*\n")?;
        }
        let shell = PathBuf::from(env::var_os("SystemRoot").context("Missing SystemRoot")?)
            .join(r"System32\WindowsPowerShell\v1.0");
        let output = Command::new(shell.join("powershell.exe"))
            .current_dir(&shell)
            .creation_flags(CREATE_NO_WINDOW)
            .env("PSModulePath", shell.join("Modules"))
            .env("RSI_LOCAL_KEY_PATH", &key)
            .env("RSI_SIGN_FILE", installer)
            .args([
                "-NoLogo",
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                include_str!("sign.ps1"),
            ])
            .output()
            .context("Windows PowerShell 5.1 is required for local signing")?;
        ensure!(
            output.status.success(),
            "Local signing failed for {}: {}",
            key.display(),
            String::from_utf8_lossy(&output.stderr)
        );
        let info = verify(installer)?;
        ensure!(
            info["certificate_sha256"] == std::str::from_utf8(&output.stdout)?.trim(),
            "Unexpected signing certificate"
        );
        Ok(info)
    }

    /// A local, offline Authenticode policy check. A cryptographically valid
    /// signature by an untrusted self-signed leaf is explicitly distinguished
    /// from a trusted publisher. No other policy failures are tolerated.
    pub fn verify(installer: &Path) -> Result<Value> {
        let installer = std::path::absolute(installer)?;
        let mut file = fs::OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_READ)
            .open(&installer)?;
        if is_msi(&installer) {
            ensure!(msi_signed(&installer)?, "Installer is unsigned");
        } else {
            let end = payload_end(&installer)?;
            let bytes = file.metadata()?.len() - end;
            ensure!(bytes > 0, "Installer is unsigned");
            check_certificate_table(&mut file, end, bytes)?;
        }
        let path: Vec<_> = installer.as_os_str().encode_wide().chain(Some(0)).collect();
        let mut subject = WINTRUST_FILE_INFO {
            cbStruct: size_of::<WINTRUST_FILE_INFO>() as u32,
            pcwszFilePath: path.as_ptr(),
            hFile: file.as_raw_handle(),
            ..Default::default()
        };
        let mut policy = WINTRUST_DATA {
            cbStruct: size_of::<WINTRUST_DATA>() as u32,
            dwUIChoice: WTD_UI_NONE,
            dwUnionChoice: WTD_CHOICE_FILE,
            Anonymous: WINTRUST_DATA_0 {
                pFile: &mut subject,
            },
            dwStateAction: WTD_STATEACTION_VERIFY,
            dwProvFlags: WTD_CACHE_ONLY_URL_RETRIEVAL
                | WTD_REVOCATION_CHECK_NONE
                | WTD_DISABLE_MD2_MD4,
            ..Default::default()
        };
        let mut action = WINTRUST_ACTION_GENERIC_VERIFY_V2;
        // SAFETY: file, path, subject and policy outlive both calls. All data
        // owned by the trust provider is inspected before closing its state.
        unsafe {
            let status =
                WinVerifyTrust(INVALID_HANDLE_VALUE, &mut action, (&raw mut policy).cast());
            let result = inspect(&policy, status);
            policy.dwStateAction = WTD_STATEACTION_CLOSE;
            WinVerifyTrust(INVALID_HANDLE_VALUE, &mut action, (&raw mut policy).cast());
            result
        }
    }

    /// Our signer emits one WIN_CERTIFICATE with a definite-length PKCS#7
    /// sequence and up to seven alignment bytes. WinVerifyTrust may otherwise
    /// ignore arbitrary data appended in the unsigned certificate padding.
    fn check_certificate_table(file: &mut fs::File, offset: u64, size: u64) -> Result<()> {
        ensure!(
            size >= 16
                && size.is_multiple_of(8)
                && u32::from_le_bytes(read_at(file, offset)?) as u64 == size
                && read_at::<4>(file, offset + 4)? == [0, 2, 2, 0],
            "Invalid WIN_CERTIFICATE"
        );
        let [tag, length] = read_at(file, offset + 8)?;
        ensure!(
            tag == 0x30 && (0x81..=0x84).contains(&length),
            "Invalid PKCS#7 envelope"
        );
        let count = (length & 0x7f) as usize;
        let length = read_at::<4>(file, offset + 10)?[..count]
            .iter()
            .fold(0u64, |n, &byte| n * 256 + u64::from(byte));
        let content = 10 + count as u64 + length;
        ensure!(
            content <= size
                && size - content <= 7
                && read_at::<8>(file, offset + size - 8)?[8 - (size - content) as usize..]
                    .iter()
                    .all(|&b| b == 0),
            "Invalid certificate table padding"
        );
        Ok(())
    }

    unsafe fn inspect(policy: &WINTRUST_DATA, status: i32) -> Result<Value> {
        ensure!(
            matches!(status, 0 | CERT_E_UNTRUSTEDROOT),
            "Authenticode verification failed (0x{status:08X})"
        );
        ensure!(!policy.hWVTStateData.is_null(), "No Authenticode state");
        // SAFETY: all pointers below are provider-owned, live until CLOSE and
        // checked before use. The signer hash is a NUL-terminated ASN.1 OID.
        unsafe {
            let data = WTHelperProvDataFromStateData(policy.hWVTStateData);
            ensure!(!data.is_null(), "No Authenticode provider");
            let signer = WTHelperGetProvSignerFromChain(data, 0, 0, 0);
            let info = signer.as_ref().context("Missing Authenticode signer")?;
            let digest = info
                .psSigner
                .as_ref()
                .context("Missing signature")?
                .HashAlgorithm
                .pszObjId;
            ensure!(
                !digest.is_null() && CStr::from_ptr(digest.cast()) == c"2.16.840.1.101.3.4.2.1",
                "Expected Authenticode SHA-256 signature"
            );
            let leaf = WTHelperGetProvCertFromChain(signer, 0)
                .as_ref()
                .context("Missing signer certificate")?;
            let cert = leaf.pCert.as_ref().context("Missing certificate data")?;
            let self_signed = leaf.fSelfSigned != 0;
            ensure!(status == 0 || self_signed, "Untrusted certificate chain");
            ensure!(
                !cert.pbCertEncoded.is_null() && cert.cbCertEncoded != 0,
                "Empty certificate"
            );
            let der = std::slice::from_raw_parts(cert.pbCertEncoded, cert.cbCertEncoded as usize);
            Ok(json!({
                "algorithm": "Authenticode/SHA-256",
                "certificate_sha256": format!("{:x}", Sha256::digest(der)),
                "self_signed": self_signed,
                "timestamped": info.csCounterSigners != 0,
                "trusted": status == 0,
                "revocation_checked": false,
            }))
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use std::io::{Seek, SeekFrom, Write};

        #[test]
        fn signed_msi_protects_database_and_embedded_streams() -> Result<()> {
            use msi::{Column, Insert, Package, PackageType, Update, Value};
            let root = tempfile::tempdir()?;
            let path = root.path().join("앱 [test].MSI");
            let file = fs::File::create_new(&path)?;
            let mut package = Package::create(PackageType::Installer, file)?;
            package.create_table(
                "Property",
                vec![
                    Column::build("Property").primary_key().string(72),
                    Column::build("Value").string(255),
                ],
            )?;
            package.insert_rows(Insert::into("Property").row(vec![
                Value::from("ProductName"),
                Value::from("RSI MSI Test Product"),
            ]))?;
            package
                .write_stream("TestPayload")?
                .write_all(&[0x42; 8192])?;
            package.flush()?;
            drop(package);
            assert!(verify(&path).is_err());
            let info = sign_local(root.path(), &path)?;
            assert_eq!(info["trusted"], false);
            assert_eq!(info["self_signed"], true);
            assert!(
                sign(root.path(), &path).is_err(),
                "must not re-sign a package"
            );

            // Modify a real database entry and an embedded stream independently.
            let original = fs::read(&path)?;
            for change_property in [true, false] {
                let mut package = msi::open_rw(&path)?;
                if change_property {
                    package.update_rows(
                        Update::table("Property").set("Value", Value::from("Modified title")),
                    )?;
                } else {
                    package
                        .write_stream("TestPayload")?
                        .write_all(&[0x43; 8192])?;
                }
                package.flush()?;
                drop(package);
                assert!(msi_signed(&path)?, "fixture signature stream disappeared");
                assert!(verify(&path).is_err(), "MSI change accepted");
                fs::write(&path, &original)?;
            }
            assert_eq!(verify(&path)?, info);

            let exe = root.path().join("setup.exe");
            fs::copy(env::current_exe()?, &exe)?;
            assert_eq!(sign_local(root.path(), &exe)?, info);
            fs::copy(&exe, &path)?;
            assert!(verify(&path).is_err(), "renamed PE must not use MSI checks");
            Ok(())
        }

        #[test]
        fn signed_overlay_is_verified_and_project_key_reused() -> Result<()> {
            let temp = tempfile::tempdir()?;
            let root = temp.path().join("프로젝트 [test]");
            fs::create_dir(&root)?;
            let exe = root.join("Installer [app].exe");
            let make_unsigned = || -> Result<u64> {
                fs::copy(env::current_exe()?, &exe)?;
                let mut file = fs::OpenOptions::new().append(true).open(&exe)?;
                file.write_all(b"TESTDATA")?;
                Ok(file.metadata()?.len())
            };
            let expected = make_unsigned()?;
            assert!(verify(&exe).is_err());
            let first = sign_local(&root, &exe)?;
            assert_eq!(first["trusted"], false);
            assert_eq!(first["self_signed"], true);
            assert_eq!(first["timestamped"], false);
            assert_eq!(payload_end(&exe)?, expected);
            let key = root.join(".rs-installer/signing.pfx.dpapi");
            let original = fs::read(&key)?;
            // The final byte is either the signature or its zero padding.
            // A byte 32 bytes from the end lies inside the RSA signature.
            let length = exe.metadata()?.len();
            let flip = |offset| -> Result<()> {
                let mut file = fs::OpenOptions::new().read(true).write(true).open(&exe)?;
                let [byte] = read_at(&mut file, offset)?;
                file.seek(SeekFrom::Start(offset))?;
                file.write_all(&[byte ^ 1])?;
                Ok(())
            };
            for offset in [length - 1, length - 32, expected - 8] {
                flip(offset)?;
                assert!(verify(&exe).is_err(), "tamper at byte {offset} accepted");
                flip(offset)?;
            }
            make_unsigned()?;
            assert_eq!(sign_local(&root, &exe)?, first);
            assert_eq!(fs::read(&key)?, original);
            fs::write(&key, b"broken key")?;
            make_unsigned()?;
            assert!(sign_local(&root, &exe).is_err());
            assert_eq!(fs::read(&key)?, b"broken key");
            Ok(())
        }
    }
}
