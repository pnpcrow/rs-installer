//! x64 Windows Installer packages with a shared, signed interactive wizard.
mod bridge;
mod desktop;
#[cfg(windows)]
mod restart;
mod runtime;
mod state;
mod tables;

pub use bridge::{apply, open, run, unwrap_exe};
pub use desktop::finish_desktop;
#[cfg(windows)]
pub use restart::finish_wizard;
#[cfg(windows)]
pub(crate) use runtime::msiexec;
pub use runtime::run as run_legacy;
pub use runtime::{Verified, is_msi, read, run_driver};
pub use state::detect;

use crate::{
    model::{Project, Scope, ServiceStart, Source, id_ok, reject_link, relative, under},
    package::digest,
    project::walk,
    sign,
};
use anyhow::{Context, Result, ensure};
use msi::{CodePage, LanguageId, Package, PackageType};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, HashSet},
    fs::{self, File},
    io::{self, Seek, Write},
    path::{Path, PathBuf},
};
use uuid::Uuid;

const PROJECT_STREAM: &str = "RSI.Project";
const LOCALIZATION_STREAM: &str = "RSI.Localization";
const MIGRATIONS_STREAM: &str = "RSI.Migrations";
const MAX_MANIFEST_BYTES: usize = 8 * 1024 * 1024;
const LANGUAGE_VALUE: &str = "WizardLanguage";
const CAB: &str = "payload.cab";
const PRODUCT_ICON: &str = "RsiApp.ico";
const WIZARD: &str = "Binary.RsiWizard";

pub fn installed_directory(p: &Project) -> Result<Option<PathBuf>> {
    let Some(product) = state::lookup(p)? else {
        return Ok(None);
    };
    // Packages predating ARPINSTALLLOCATION used the fixed product folder.
    product
        .directory
        .map_or_else(|| p.directory().map(Some), |path| Ok(Some(path)))
}

fn product_key(p: &Project) -> String {
    format!(r"Software\RSInstaller\Products\{}", guid(family(p)))
}

/// Native components have no engine receipt. This preference is an MSI-owned
/// value in the same product family and scope as the installation directory.
pub fn installed_language(p: &Project) -> Result<Option<String>> {
    #[cfg(windows)]
    if !p.localization.translations.is_empty() {
        use winreg::{
            RegKey,
            enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_QUERY_VALUE, KEY_WOW64_64KEY},
        };
        let hive = match p.scope {
            Scope::Machine => HKEY_LOCAL_MACHINE,
            Scope::User => HKEY_CURRENT_USER,
        };
        // A damaged preference must not prevent maintenance. The resolver
        // matches this tag (or its parent) against the incoming package.
        return Ok(RegKey::predef(hive)
            .open_subkey_with_flags(product_key(p), KEY_QUERY_VALUE | KEY_WOW64_64KEY)
            .and_then(|key| key.get_value::<String, _>(LANGUAGE_VALUE))
            .ok()
            .filter(|s| crate::localization::valid_tag(&s.to_ascii_lowercase())));
    }
    #[cfg(not(windows))]
    let _ = p;
    Ok(None)
}

struct Entry {
    src: PathBuf,
    dest: PathBuf,
    size: i32,
    module: Option<String>,
    file_id: String,
}

fn guid(id: Uuid) -> String {
    format!("{{{}}}", id.hyphenated()).to_uppercase()
}
fn family(p: &Project) -> Uuid {
    Uuid::new_v5(
        &Uuid::NAMESPACE_URL,
        format!(
            "rs-installer/v1/{:?}/{}",
            p.scope,
            p.app.id.to_ascii_lowercase()
        )
        .as_bytes(),
    )
}
fn product(p: &Project) -> Uuid {
    version_product(p, &p.app.version)
}
fn version_product(p: &Project, version: &str) -> Uuid {
    Uuid::new_v5(&family(p), version.as_bytes())
}
fn identifier(prefix: &str, key: &str) -> String {
    format!(
        "{prefix}{}",
        Uuid::new_v5(&Uuid::NAMESPACE_OID, key.to_lowercase().as_bytes()).simple()
    )
}

pub fn validate(p: &Project) -> Result<()> {
    let v = semver::Version::parse(&p.app.version)?;
    ensure!(
        v.major <= 255
            && v.minor <= 255
            && v.patch <= 65535
            && v.pre.is_empty()
            && v.build.is_empty(),
        "MSI version must be numeric major.minor.build (maximum 255.255.65535)"
    );
    ensure!(
        !p.app.publisher.trim().is_empty(),
        "MSI requires a publisher"
    );
    if p.scope == Scope::Machine {
        ensure!(
            p.modules
                .iter()
                .all(|m| matches!(m.source, Source::Local { .. })),
            "Machine packages support local modules only. Use user scope for OTA and source builds."
        );
        ensure!(
            p.autoupdate == Default::default(),
            "Automatic app restart requires user scope"
        );
    }
    let mut names = HashSet::new();
    let mut paths = HashSet::new();
    let mut display = HashSet::new();
    for s in &p.services {
        ensure!(
            id_ok(&s.name) && names.insert(s.name.to_ascii_lowercase()),
            "invalid or duplicate service name: {}",
            s.name
        );
        ensure!(
            !s.display_name.trim().is_empty() && display.insert(s.display_name.to_lowercase()),
            "missing or duplicate service display name"
        );
        ensure!(
            !(s.start == ServiceStart::Disabled && s.start_on_install),
            "cannot start a disabled service: {}",
            s.name
        );
        let path = relative(&s.path, false)?;
        ensure!(
            path.extension()
                .is_some_and(|v| v.eq_ignore_ascii_case("exe"))
                && paths.insert(key(&path)),
            "each service needs a distinct installed .exe: {}",
            s.path
        );
    }
    for reg in &p.registry {
        let k = reg.key.to_ascii_lowercase();
        ensure!(
            k != r"software\rsinstaller" && !k.starts_with(r"software\rsinstaller\"),
            "reserved RS Installer registry namespace"
        );
        ensure!(
            !reg.key.contains(['[', ']'])
                && !reg.name.contains(['[', ']'])
                && !matches!(reg.name.as_str(), "+" | "-" | "*")
                && reg.key.split('\\').all(|v| !v.is_empty()),
            "MSI registry names must be literals"
        );
    }
    p.resolve(None)?;
    Ok(())
}
fn key(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/").to_lowercase()
}

fn inputs(root: &Path, p: &Project) -> Result<BTreeMap<String, Entry>> {
    let mut files = BTreeMap::new();
    let mut total = 0u64;
    let mut add = |src: &Path, dest: PathBuf, module: Option<&str>| -> Result<()> {
        let path = key(&dest);
        let len = src.metadata()?.len();
        total = total.checked_add(len).context("payload overflow")?;
        ensure!(
            total < 2_000_000_000 && files.len() < 32767,
            "MSI single cabinet limit exceeded (2 GB, 32767 files)"
        );
        let entry = Entry {
            src: src.into(),
            dest,
            size: len as i32,
            module: module.map(str::to_owned),
            file_id: identifier("F", &path),
        };
        ensure!(
            files.insert(path.clone(), entry).is_none(),
            "duplicate MSI target: {path}"
        );
        Ok(())
    };
    for m in &p.modules {
        let Source::Local { path } = &m.source else {
            anyhow::bail!("local MSI input required")
        };
        let base = under(root, path)?;
        let target = relative(&m.target, true)?;
        walk(&base, &mut |src, rel| {
            let dest = if base.is_file() && !m.target.is_empty() {
                target.clone()
            } else {
                target.join(rel)
            };
            if !p.drivers.is_empty() {
                ensure!(
                    !key(&dest).starts_with("drivers/"),
                    "Drivers is reserved for driver packages"
                );
            }
            add(src, dest, Some(&m.id))
        })?;
    }
    for d in &p.drivers {
        let inf = under(root, &d.inf)?;
        let folder = inf.parent().context("driver package folder required")?;
        let target = Path::new("Drivers").join(&d.id);
        walk(folder, &mut |src, rel| add(src, target.join(rel), None))?;
    }
    // MSI settings are user data, never service images or driver payloads.
    for setting in &p.settings.files {
        let path = key(&relative(setting, false)?);
        let file = files
            .get(&path)
            .with_context(|| format!("missing MSI setting seed: {setting}"))?;
        ensure!(
            file.module.is_some()
                && !file.dest.extension().is_some_and(|ext| [
                    "exe", "dll", "sys", "ocx", "msi", "com", "bat", "cmd", "ps1"
                ]
                .iter()
                .any(|x| ext.eq_ignore_ascii_case(x))),
            "MSI settings must be application data: {setting}"
        );
    }
    let always = if p.services.is_empty() {
        Vec::new()
    } else {
        p.resolve(Some(&[]))
            .context("services require a mandatory local module")?
    };
    for s in &p.services {
        let file = files
            .get(&key(&relative(&s.path, false)?))
            .with_context(|| format!("missing service executable: {}", s.path))?;
        ensure!(
            always.iter().any(|m| file.module.as_ref() == Some(&m.id)),
            "service {} must be in a required module",
            s.name
        );
        use std::io::Read;
        let mut header = [0u8; 64];
        let mut executable = File::open(&file.src)?;
        executable
            .read_exact(&mut header)
            .context("invalid service executable")?;
        let offset = u32::from_le_bytes(header[60..].try_into()?) as u64;
        executable.seek(io::SeekFrom::Start(offset))?;
        let mut pe = [0; 24];
        executable.read_exact(&mut pe)?;
        ensure!(
            &header[..2] == b"MZ" && &pe[..6] == b"PE\0\0\x64\x86" && pe[23] & 0x20 == 0,
            "expected an x64 Windows service EXE: {}",
            s.path
        );
    }
    for shortcut in &p.shortcuts {
        ensure!(
            files.contains_key(&key(&relative(&shortcut.path, false)?)),
            "missing shortcut target: {}",
            shortcut.path
        );
    }
    for file in files.values() {
        for dir in file.dest.ancestors().skip(1) {
            ensure!(
                !files.contains_key(&key(dir)),
                "MSI file/directory collision: {}",
                dir.display()
            );
        }
    }
    Ok(files)
}

pub fn check_inputs(root: &Path, p: &Project) -> Result<()> {
    inputs(root, p)?;
    Ok(())
}

fn create(
    path: &Path,
    p: &Project,
    files: &BTreeMap<String, Entry>,
    icon: &[u8],
    wizard: &Path,
    managed: bool,
) -> Result<()> {
    let file = File::options()
        .read(true)
        .write(true)
        .truncate(true)
        .open(path)?;
    let mut pkg = Package::create(PackageType::Installer, file)?;
    let ko = p.wizard_language == "ko";
    let codepage = if ko {
        CodePage::Windows949
    } else {
        CodePage::Windows1252
    };
    pkg.set_database_codepage(codepage);
    let summary = pkg.summary_info_mut();
    // Windows Installer rejects UTF-8 SummaryInformation. Keep this OLE
    // header ASCII (rust-msi counts UTF-8 bytes for its offsets), and keep
    // localized product and publisher names in the Property table.
    summary.set_codepage(codepage);
    summary.set_arch("x64");
    summary.set_languages(&[LanguageId::from_tag(if ko { "ko-KR" } else { "en-US" })]);
    summary.set_uuid(Uuid::new_v4());
    summary.set_page_count(500);
    summary.set_word_count(if p.scope == Scope::Machine { 2 } else { 10 });
    summary.set_doc_security(2);
    summary.set_author(if p.app.publisher.is_ascii() {
        &p.app.publisher
    } else {
        &p.app.id
    });
    summary.set_subject(if p.app.name.is_ascii() {
        &p.app.name
    } else {
        &p.app.id
    });
    summary.set_creating_application(concat!("RS Installer ", env!("CARGO_PKG_VERSION")));
    summary.set_creation_time_to_now();
    let mut components = p.clone();
    if managed {
        components.registry.clear();
        components.shortcuts.clear();
        components.settings.files.clear();
    }
    let desktop = desktop::prepare(&mut components, files)?;
    tables::populate(&mut pkg, &components, files, codepage, managed, &desktop)?;
    if !desktop.is_empty() {
        pkg.write_stream(desktop::STREAM)?
            .write_all(&serde_json::to_vec(&desktop)?)?;
    }
    io::copy(&mut File::open(wizard)?, &mut pkg.write_stream(WIZARD)?)?;
    if managed {
        pkg.write_stream("RSI.Managed")?.write_all(b"1")?;
    }
    // MSI binary fields refer to a separate stream named Table.PrimaryKey.
    // Include it in the database before the final Authenticode signature.
    pkg.write_stream(&format!("Icon.{PRODUCT_ICON}"))?
        .write_all(icon)?;
    if !managed {
        let mut builder = cab::CabinetBuilder::new();
        let folder = builder.add_folder(cab::CompressionType::MsZip);
        for file in files.values() {
            folder.add_file(&file.file_id);
        }
        let mut writer = builder.build(tempfile::tempfile()?)?;
        for file in files.values() {
            let mut sink = writer.next_file()?.context("CAB entry missing")?;
            ensure!(sink.file_name() == file.file_id, "unexpected CAB order");
            let count = io::copy(&mut File::open(&file.src)?, &mut sink)?;
            ensure!(
                count == file.size as u64,
                "file changed during build: {}",
                file.src.display()
            );
        }
        let mut cab = writer.finish()?;
        cab.rewind()?;
        io::copy(&mut cab, &mut pkg.write_stream(CAB)?)?;
    }
    // Older installers inspect the cached MSI before a downgrade. Their
    // project parser rejects unknown fields, so keep translations and migration
    // rules in separate signed UTF-8 streams independent of the database code page.
    let mut project = serde_json::to_value(p)?;
    let migrations = project
        .as_object_mut()
        .context("invalid MSI project")?
        .remove("migrations")
        .map(|rules| serde_json::to_vec(&rules))
        .transpose()?
        .unwrap_or_default();
    let localization = project
        .as_object_mut()
        .context("invalid MSI project")?
        .remove("localization");
    let mut manifest = serde_json::to_vec(&project)?;
    // Avoid miniature signed CFB files on which the Windows MSI SIP fails.
    manifest.resize(manifest.len().max(4096), b' ');
    let translations = if p.localization.is_default() {
        Vec::new()
    } else {
        serde_json::to_vec(&localization.context("missing MSI localization")?)?
    };
    ensure!(
        manifest.len() + translations.len() + migrations.len() <= MAX_MANIFEST_BYTES,
        "oversized MSI manifest"
    );
    pkg.write_stream(PROJECT_STREAM)?.write_all(&manifest)?;
    if !migrations.is_empty() {
        pkg.write_stream(MIGRATIONS_STREAM)?
            .write_all(&migrations)?;
    }
    if !translations.is_empty() {
        pkg.write_stream(LOCALIZATION_STREAM)?
            .write_all(&translations)?;
    }
    pkg.into_inner()?.sync_all()?;
    Ok(())
}

pub fn stage(
    root: &Path,
    p: &Project,
    icon: &crate::icons::ResolvedIcon,
    wizard: &Path,
    managed: bool,
) -> Result<(tempfile::TempPath, Value)> {
    let files = if managed {
        BTreeMap::new()
    } else {
        inputs(root, p)?
    };
    let dist = root.join("dist");
    fs::create_dir_all(&dist)?;
    reject_link(&dist)?;
    let scope = if p.scope == Scope::Machine {
        "machine"
    } else {
        "user"
    };
    let out = dist.join(format!("{}-{}-{scope}.msi", p.app.id, p.app.version));
    let tmp = tempfile::Builder::new()
        .suffix(".msi")
        .tempfile_in(&dist)?
        .into_temp_path();
    create(&tmp, p, &files, &icon.bytes, wizard, managed)?;
    sign::sign(root, &tmp)?;
    let bundle = read(&tmp)?;
    let signature = bundle.signature.clone();
    drop(bundle);
    let sha256 = digest(&tmp)?;
    let bytes = tmp.metadata()?.len();
    Ok((
        tmp,
        json!({"output":std::path::absolute(&out)?,"sha256":sha256,"signature":signature,
        "bytes":bytes,"managed":managed,"package_format":"msi","scope":p.scope,"icon":icon.source,
        "product_code":guid(product(p)),"upgrade_code":guid(family(p)),"files":files.len()}),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::PackageFormat;
    use msi::Select;

    #[test]
    fn localized_msi_uses_a_utf8_stream_and_scope_owned_language_marker() -> Result<()> {
        for (scope, managed) in [
            (Scope::User, false),
            (Scope::Machine, false),
            (Scope::User, true),
        ] {
            let root = tempfile::tempdir()?;
            let mut p: Project = serde_json::from_str(crate::project::TEMPLATE)?;
            p.package_format = PackageFormat::Msi;
            p.scope = scope;
            p.localization = serde_json::from_value(json!({
                "translations":{"ar":{"name":"العربية","base":"en",
                      "strings":{"step.welcome.title":"مرحبًا","module.core.name":"الملفات"}}}
            }))?;
            let payload = root.path().join("payload");
            fs::create_dir(&payload)?;
            let wizard = payload.join("README.txt");
            fs::write(&wizard, "test fixture")?;
            let path = root.path().join("test.msi");
            File::create(&path)?;
            let files = if managed {
                BTreeMap::new()
            } else {
                inputs(root.path(), &p)?
            };
            create(&path, &p, &files, crate::icons::DEFAULT, &wizard, managed)?;
            let mut db = msi::open(path)?;
            let manifest: Value = serde_json::from_reader(db.read_stream(PROJECT_STREAM)?)?;
            assert!(manifest.get("localization").is_none());
            let translations: Value =
                serde_json::from_reader(db.read_stream(LOCALIZATION_STREAM)?)?;
            assert_eq!(translations, json!(p.localization));
            let marker = db
                .select_rows(Select::table("Registry"))?
                .find(|row| row["Name"].as_str() == Some(LANGUAGE_VALUE));
            if managed {
                assert!(
                    marker.is_none(),
                    "managed packages store the language in their receipt"
                );
                continue;
            }
            let marker = marker.context("missing language marker")?;
            assert_eq!(
                marker["Root"].as_int(),
                Some(if scope == Scope::User { 1 } else { 2 })
            );
            assert_eq!(marker["Key"].as_str(), Some(product_key(&p).as_str()));
            assert!(
                db.select_rows(Select::table("FeatureComponents"))?
                    .any(|row| row["Component_"] == marker["Component_"]
                        && row["Feature_"].as_str() == Some("RsiBase"))
            );
        }
        Ok(())
    }
}
