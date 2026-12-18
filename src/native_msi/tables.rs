//! Windows Installer database tables. Schema descriptors use Windows Installer's
//! IDT type notation (upper-case = nullable) with * marking a primary key.
use super::{
    CAB, Entry, LANGUAGE_VALUE, PRODUCT_ICON, family, guid, identifier, key, product, product_key,
};
use crate::model::{Project, Scope, ServiceAccount, ServiceStart, relative};
use V::Null as N;
use anyhow::{Context, Result, ensure};
use msi::{CodePage, Column, Insert, Package, Value as V};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::File,
    path::Path,
};
use uuid::Uuid;
type Rows = Vec<Vec<V>>;
macro_rules! row { ($($v:expr),+ $(,)?)=>{vec![$(V::from($v)),+]}; }

fn text(value: &str) -> V {
    if value.is_empty() { N } else { V::from(value) }
}
fn formatted(value: &str) -> String {
    value
        .chars()
        .map(|c| match c {
            '[' => r"[\[]".into(),
            ']' => r"[\]]".into(),
            _ => c.to_string(),
        })
        .collect()
}
fn name(path: &str, filename: &str) -> String {
    // Short aliases must be distinct even if two long names share a prefix.
    let hash = identifier("R", path);
    format!("{}|{filename}", hash[..8].to_uppercase())
}
#[cfg(windows)]
fn file_version(path: &Path) -> Result<V> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::{
        Foundation::ERROR_FILE_INVALID,
        System::ApplicationInstallationAndServicing::MsiGetFileVersionW,
    };
    if !path.extension().is_some_and(|ext| {
        ["exe", "dll", "sys", "ocx"]
            .iter()
            .any(|kind| ext.eq_ignore_ascii_case(kind))
    }) {
        return Ok(N);
    }
    let file: Vec<_> = std::path::absolute(path)?
        .as_os_str()
        .encode_wide()
        .chain([0])
        .collect();
    let mut version = [0_u16; 73];
    let mut len = version.len() as u32;
    // SAFETY: the file name is NUL-terminated, len includes the terminator,
    // and the two optional language pointers are both null.
    let result = unsafe {
        MsiGetFileVersionW(
            file.as_ptr(),
            version.as_mut_ptr(),
            &mut len,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    };
    match result {
        0 => Ok(text(&String::from_utf16(&version[..len as usize])?)),
        ERROR_FILE_INVALID => Ok(N),
        code => Err(std::io::Error::from_raw_os_error(code as i32))
            .with_context(|| format!("cannot read file version for {}", path.display())),
    }
}
#[cfg(not(windows))]
fn file_version(_path: &Path) -> Result<V> {
    Ok(N)
}
fn define(
    db: &mut Package<File>,
    cp: CodePage,
    name: &str,
    schema: &str,
    rows: Rows,
) -> Result<()> {
    if rows.is_empty() && name != "Signature" {
        return Ok(());
    }
    let mut columns = Vec::new();
    for field in schema.split_ascii_whitespace() {
        let (id, ty) = field.split_once(':').context("invalid IDT schema")?;
        let mut c = Column::build(id.trim_start_matches('*'));
        if id.starts_with('*') {
            c = c.primary_key();
        }
        if ty.as_bytes()[0].is_ascii_uppercase() {
            c = c.nullable();
        }
        let size = ty[1..].parse()?;
        let c = match ty.as_bytes()[0].to_ascii_lowercase() {
            b'i' if size == 2 => c.int16(),
            b'i' => c.int32(),
            b'l' => c.localizable().string(size),
            b'v' => c.binary(),
            _ => c.string(size),
        };
        columns.push(c);
    }
    for row in &rows {
        for v in row {
            if let Some(s) = v.as_str() {
                ensure!(
                    !s.contains('\0') && cp.decode(&cp.encode(s)) == s,
                    "MSI {name} value not representable in Windows codepage {}: {s}",
                    cp.id()
                );
            }
        }
    }
    db.create_table(name, columns)?;
    if rows.is_empty() {
        return Ok(());
    }
    db.insert_rows(Insert::into(name).rows(rows))
        .with_context(|| format!("invalid MSI {name} data"))?;
    Ok(())
}

pub(super) fn feature(id: &str) -> String {
    identifier("M", id)
}
pub(super) fn registry_feature(key: &str, name: &str) -> String {
    identifier("R", &format!("{key}\0{name}"))
}
pub(super) fn component(p: &Project, path: &str) -> Uuid {
    Uuid::new_v5(
        &family(p),
        format!("{}|{path}", p.app.install_dir.to_lowercase()).as_bytes(),
    )
}

struct Dirs {
    rows: Rows,
    known: BTreeSet<String>,
    root: &'static str,
}
impl Dirs {
    fn new(p: &Project) -> Result<Self> {
        let mut rows = vec![row!["TARGETDIR", N, "SourceDir"]];
        // Do not expose a writable directory property for machine services.
        let root = if p.scope == Scope::Machine {
            "RsiInstallDir"
        } else {
            "RSIDIR"
        };
        let mut parent = if p.scope == Scope::Machine {
            rows.push(row!["ProgramFiles64Folder", "TARGETDIR", "."]);
            "ProgramFiles64Folder".to_owned()
        } else {
            rows.push(row!["LocalAppDataFolder", "TARGETDIR", "."]);
            rows.push(row!["RsiPrograms", "LocalAppDataFolder", "Programs"]);
            "RsiPrograms".to_owned()
        };
        let folder = relative(&p.app.install_dir, false)?;
        for (i, part) in folder.iter().enumerate() {
            let id = if i + 1 == folder.iter().count() {
                root.into()
            } else {
                format!("RsiParent{i}")
            };
            let segment = part.to_string_lossy();
            rows.push(row![id.clone(), parent, name(&segment, &segment)]);
            parent = id;
        }
        for (location, dir) in [
            ("desktop", "DesktopFolder"),
            ("start_menu", "ProgramMenuFolder"),
        ] {
            if p.shortcuts.iter().any(|s| s.location == location) {
                rows.push(row![dir, "TARGETDIR", "."]);
            }
        }
        Ok(Self {
            rows,
            known: BTreeSet::new(),
            root,
        })
    }
    fn dir(&mut self, path: &Path) -> String {
        let mut base = String::from(self.root);
        let mut rel = String::new();
        for part in path.iter() {
            let segment = part.to_string_lossy();
            rel.push('/');
            rel.push_str(&segment);
            let id = identifier("D", &rel);
            if self.known.insert(id.clone()) {
                self.rows.push(row![id.clone(), base, name(&rel, &segment)]);
            }
            base = id;
        }
        base
    }
}

pub(super) fn populate(
    db: &mut Package<File>,
    p: &Project,
    files: &BTreeMap<String, Entry>,
    cp: CodePage,
    managed: bool,
    desktop: &[super::desktop::Choice],
) -> Result<()> {
    let mut table = |t: &str, s: &str, r: Rows| define(db, cp, t, s, r);
    let app = &p.app;
    let machine = p.scope == Scope::Machine;
    let remember_language = !managed && !p.localization.translations.is_empty();
    ensure!(
        !managed || !machine,
        "managed MSI payloads require user scope"
    );
    let upgrade = guid(family(p));
    let mut dirs = Dirs::new(p)?;
    let location = format!("[{}]", dirs.root);
    let mut secure = String::from(
        "RSI_OLDER;RSI_NEWER;RSI_FRESH;RSI_UPDATE_FROM;RSI_ROLLBACK_FROM;RSI_ACCEPT_ROLLBACK;RSI_ACCEPT_LICENSE",
    );
    if !machine {
        secure.push_str(";RSIDIR");
    }
    if managed {
        secure.push_str(";RSI_ENGINE;RSI_ALLOW_BUILD");
    }
    if remember_language {
        secure.push_str(";RSI_LANGUAGE");
    }
    let mut props = vec![
        row!["ProductName", app.name.as_str()],
        row!["Manufacturer", app.publisher.as_str()],
        row!["ProductCode", product(p)],
        row!["UpgradeCode", upgrade.clone()],
        row!["ProductVersion", app.version.as_str()],
        row![
            "ProductLanguage",
            if p.wizard_language == "ko" {
                "1042"
            } else {
                "1033"
            }
        ],
        row!["INSTALLLEVEL", "1"],
        row!["ARPNOMODIFY", "1"],
        row!["ARPPRODUCTICON", PRODUCT_ICON],
        row!["RsiMaintenance", "1"],
        row!["SecureCustomProperties", secure],
    ];
    if machine {
        props.push(row!["ALLUSERS", "1"]);
    }
    if remember_language {
        props.push(row!["RSI_SAVED_LANGUAGE", p.wizard_language.as_str()]);
    }
    if !p.register_uninstaller {
        props.push(row!["ARPSYSTEMCOMPONENT", "1"]);
    }
    table("Property", "*Property:s72 Value:l0", props)?;
    table(
        "Binary",
        "*Name:s72 Data:v0",
        vec![row!["RsiWizard", V::Binary]],
    )?;
    let mut actions = vec![
        row![
            "RsiWizard",
            2,
            "RsiWizard",
            r#"msi-ui "[OriginalDatabase]""#
        ],
        row!["RsiLocation", 51, "ARPINSTALLLOCATION", location.clone()],
    ];
    if remember_language {
        // AppSearch recovers the old value for direct MSI repairs. A wizard
        // selection takes precedence after the search and before costing.
        actions.push(row![
            "RsiSetLanguage",
            51,
            "RSI_SAVED_LANGUAGE",
            "[RSI_LANGUAGE]"
        ]);
    }
    if managed {
        // Immediate, impersonated and before InstallInitialize. The Rust engine
        // must never start another MSI transaction from this execute action.
        // A costed MSI directory ends in '\'. Add '.' so the final slash does
        // not escape the closing quote when Windows parses the argument.
        actions.push(row![
            "RsiApply", 2, "RsiWizard",
            r#"msi-apply "[OriginalDatabase]" "[REMOVE]" "[RSI_ACCEPT_LICENSE]" "[RSI_ALLOW_BUILD]" "[REINSTALL]" "[RSIDIR]." "[ADDLOCAL]" "[REINSTALLMODE]""#
        ]);
    }
    table(
        "CustomAction",
        "*Action:s72 Type:i2 Source:S72 Target:S255",
        actions,
    )?;
    // Installed Apps uses this ICO. Each shortcut keeps its own target icon.
    table(
        "Icon",
        "*Name:s72 Data:v0",
        vec![row![PRODUCT_ICON, V::Binary]],
    )?;
    table(
        "Upgrade",
        "*UpgradeCode:s38 *VersionMin:S20 *VersionMax:S20 *Language:S255 *Attributes:i4 Remove:S255 ActionProperty:s72",
        vec![
            row![
                upgrade.clone(),
                N,
                app.version.as_str(),
                N,
                1,
                N,
                "RSI_OLDER"
            ],
            row![
                upgrade.clone(),
                app.version.as_str(),
                N,
                N,
                1,
                N,
                "RSI_NEWER"
            ],
        ],
    )?;
    let mut conditions = vec![
        row![
            "NOT RSI_NEWER OR (RSI_ROLLBACK_FROM = RSI_NEWER AND RSI_ACCEPT_ROLLBACK = \"1\")",
            "A newer version of this product is already installed."
        ],
        row![
            "(NOT RSI_FRESH OR (NOT Installed AND NOT RSI_OLDER AND NOT RSI_NEWER)) AND (NOT RSI_UPDATE_FROM OR RSI_UPDATE_FROM = RSI_OLDER) AND (NOT RSI_ROLLBACK_FROM OR RSI_ROLLBACK_FROM = RSI_NEWER)",
            "The installed version changed. Run setup again."
        ],
        row!["VersionNT64", "This package requires 64-bit Windows."],
        row![
            if machine {
                "ALLUSERS = \"1\""
            } else {
                "NOT ALLUSERS"
            },
            "Unsupported installation scope."
        ],
    ];
    if machine {
        conditions.push(row![
            "NOT RSIDIR",
            "A machine package has a fixed destination."
        ]);
    }
    if managed {
        // UserSID describes the initiating account. The engine also checks
        // the actual process token before running hooks or build commands.
        conditions.push(row![
            r#"NOT (UserSID = "S-1-5-18")"#,
            "Run this per-user package in the user's session."
        ]);
    }
    if p.steps.iter().any(|s| s.kind == "license") {
        // MSI mode flags are case- and order-independent. Only 'a' forces
        // a full reinstall. Native repairs and removal retain prior consent.
        conditions.push(row![
            r#"RSI_ACCEPT_LICENSE = "1" OR (Installed AND (REMOVE ~= "ALL" OR (REINSTALL AND NOT (REINSTALLMODE ~>< "a"))))"#,
            if p.wizard_language == "ko" {
                "사용권 계약에 동의한 후 RSI_ACCEPT_LICENSE=1을 지정하세요."
            } else {
                "Read and accept the license agreement before setting RSI_ACCEPT_LICENSE=1."
            }
        ]);
    }
    let mut components = Rows::new();
    let mut links = Rows::new();
    let mut registry = Rows::new();
    let mut features = vec![row!["RsiBase", N, "Base", N, 0, 1, N, 24]];
    let mut associations = BTreeSet::<(String, String)>::new();
    let mut file_rows = Rows::new();
    let mut owners = BTreeMap::<String, Vec<String>>::new();
    // MSI installs shared components once even when several features reference them.
    // Link dependencies to the requiring feature as well, including raw ADDLOCAL use.
    for (i, m) in p.modules.iter().enumerate() {
        let id = feature(&m.id);
        features.push(row![
            id.clone(),
            N,
            m.name.as_str(),
            text(&m.description),
            (i + 1) as i32 * 2,
            if m.required || m.selected { 1 } else { 2 },
            N,
            if m.required { 24 } else { 8 }
        ]);
        for dep in p.resolve(Some(std::slice::from_ref(&m.id)))? {
            owners.entry(dep.id.clone()).or_default().push(id.clone());
            if m.required {
                owners
                    .entry(dep.id.clone())
                    .or_default()
                    .push("RsiBase".into());
            }
        }
    }
    let settings = p
        .settings
        .files
        .iter()
        .map(|v| relative(v, false).map(|path| key(&path)))
        .collect::<Result<BTreeSet<_>>>()?;
    for (n, (path, file)) in files.iter().enumerate() {
        let cid = identifier("C", path);
        let dir = dirs.dir(file.dest.parent().unwrap());
        // Use a stable key path so MSI can repair missing settings and keep
        // existing ones via the NeverOverwrite component attribute.
        let preserve = settings.contains(path);
        components.push(row![
            cid.clone(),
            component(p, path),
            dir,
            if preserve { 256 | 128 } else { 256 },
            N,
            file.file_id.clone()
        ]);
        if preserve {
            // Removing an optional feature must never remove a user's settings.
            associations.insert(("RsiBase".into(), cid.clone()));
        } else if let Some(m) = &file.module {
            for owner in &owners[m] {
                associations.insert((owner.clone(), cid.clone()));
            }
        } else {
            associations.insert(("RsiBase".into(), cid.clone()));
        }
        let filename = file.dest.file_name().unwrap().to_string_lossy();
        file_rows.push(row![
            file.file_id.clone(),
            cid,
            name(path, &filename),
            file.size,
            file_version(&file.src)?,
            N,
            16384,
            (n + 1) as i32
        ]);
    }
    for s in &p.shortcuts {
        let path = key(&relative(&s.path, false)?);
        let file = &files[&path];
        let dir = if s.location == "desktop" {
            "DesktopFolder"
        } else {
            "ProgramMenuFolder"
        };
        let id = identifier("S", &format!("{dir}/{}", s.name));
        let working = dirs.dir(file.dest.parent().unwrap());
        let owner = if let Some(item) = desktop
            .iter()
            .find(|item| s.location == "desktop" && item.link.name == s.name)
        {
            // Give the shortcut its own component and key path. Changing its
            // feature at Finish must not reinstall the application executable.
            let fid = item.id();
            let cid = format!("C{fid}");
            features.push(row![
                fid.clone(),
                feature(&item.module),
                N,
                N,
                0,
                if item.explicit { 1 } else { 2 },
                N,
                8
            ]);
            registry.push(row![
                fid.clone(),
                if machine { 2 } else { 1 },
                product_key(p),
                fid.clone(),
                "1",
                cid.clone()
            ]);
            components.push(row![
                cid.clone(),
                Uuid::new_v5(&family(p), fid.as_bytes()),
                dir,
                260,
                N,
                fid.clone()
            ]);
            associations.insert((fid, cid.clone()));
            cid
        } else {
            identifier("C", &path)
        };
        links.push(row![
            id.clone(),
            dir,
            name(&id, &s.name),
            owner,
            format!("[#{}]", file.file_id),
            N,
            N,
            N,
            N,
            N,
            N,
            working,
            N,
            N,
            N,
            N
        ]);
    }
    let mut regs = Vec::new();
    for r in &p.registry {
        let mut value = formatted(&r.value)
            .replace("{directory}", &location)
            .replace("{name}", "[ProductName]")
            .replace("{version}", "[ProductVersion]");
        if value.starts_with('#') {
            value.insert(0, '#');
        }
        regs.push((r.key.clone(), r.name.clone(), value, r.preserve));
    }
    let mut services = Rows::new();
    let mut controls = Rows::new();
    let mut search = Rows::new();
    let mut locator = Rows::new();
    if remember_language {
        let root = if machine { 2 } else { 1 };
        search.push(row!["RSI_SAVED_LANGUAGE", "SigRsiLanguage"]);
        locator.push(row![
            "SigRsiLanguage",
            root,
            product_key(p),
            LANGUAGE_VALUE,
            18
        ]);
        registry.push(row![
            "RsiLanguage",
            root,
            product_key(p),
            LANGUAGE_VALUE,
            "[RSI_SAVED_LANGUAGE]",
            "CRsiLanguage"
        ]);
        components.push(row![
            "CRsiLanguage",
            Uuid::new_v5(&family(p), b"RsiLanguage"),
            dirs.root,
            260,
            N,
            "RsiLanguage"
        ]);
        associations.insert(("RsiBase".into(), "CRsiLanguage".into()));
    }
    if !machine {
        // The base component owns the saved location. AppSearch overrides an
        // initial directory property during maintenance, even if the directory
        // itself disappeared. MSI removes the marker with the final product.
        let reg = product_key(p);
        search.push(row![dirs.root, "SigRsiDir"]);
        locator.push(row!["SigRsiDir", 1, reg.clone(), "InstallLocation", 18]);
        let mut marker = |feature: &str, name: &str, value: &str| {
            let id = format!("Marker{feature}");
            let cid = format!("C{id}");
            registry.push(row![id.clone(), 1, reg.clone(), name, value, cid.clone()]);
            components.push(row![
                cid.clone(),
                Uuid::new_v5(&family(p), id.as_bytes()),
                dirs.root,
                260,
                N,
                id
            ]);
            associations.insert((feature.to_owned(), cid));
        };
        marker("RsiBase", "InstallLocation", &location);
        if managed {
            // Managed module files are owned by the Rust engine. Separate
            // key paths let Windows Installer retain actual feature states.
            for module in &p.modules {
                let id = feature(&module.id);
                marker(&id, &id, "1");
            }
        }
    }
    for (i, s) in p.services.iter().enumerate() {
        let cid = identifier("C", &key(&relative(&s.path, false)?));
        let start = match s.start {
            ServiceStart::Manual => 3,
            ServiceStart::Auto => 2,
            ServiceStart::Disabled => 4,
        };
        let account = match s.account {
            ServiceAccount::LocalService => r"NT AUTHORITY\LocalService",
            ServiceAccount::NetworkService => r"NT AUTHORITY\NetworkService",
        };
        services.push(row![
            format!("Svc{i}"),
            s.name.as_str(),
            formatted(&s.display_name),
            16,
            start,
            0x8001,
            N,
            N,
            account,
            N,
            N,
            cid.clone(),
            text(&formatted(&s.description))
        ]);
        // Stop during replacement/removal, delete on uninstall, optionally start after install.
        let events = 0x02 | 0x20 | 0x80 | i32::from(s.start_on_install);
        controls.push(row![
            format!("Control{i}"),
            s.name.as_str(),
            events,
            N,
            1,
            cid.clone()
        ]);
        let svc_key = format!(r"SYSTEM\CurrentControlSet\Services\{}", s.name);
        let owner_key = format!(r"Software\RSInstaller\Services\{}", s.name);
        // RegLocator returns REG_EXPAND_SZ with a #% prefix. Record the
        // expected image in both encodings and compare on *every* transition.
        let file = &files[&key(&relative(&s.path, false)?)];
        let quoted = format!("\"[#{}]\"", file.file_id);
        // Keep ownership and the service binary on one component, even when
        // Windows Installer is invoked directly to change feature selection.
        for (name, value) in [
            ("Owner", upgrade.clone()),
            ("Image", quoted.clone()),
            ("Expanded", format!("#%{quoted}")),
        ] {
            registry.push(row![
                format!("Svc{i}{name}"),
                2,
                owner_key.clone(),
                name,
                value,
                cid.clone()
            ]);
        }
        for (prefix, reg, value) in [
            ("RSIT", &svc_key, "Type"),
            ("RSII", &svc_key, "ImagePath"),
            ("RSIO", &owner_key, "Owner"),
            ("RSIQ", &owner_key, "Image"),
            ("RSIE", &owner_key, "Expanded"),
        ] {
            let prop = format!("{prefix}{i}");
            let sig = format!("Sig{prop}");
            search.push(row![prop.as_str(), sig.clone()]);
            locator.push(row![sig, 2, reg.as_str(), value, 18]);
        }
        conditions.push(row![format!("(NOT RSIT{i} AND NOT RSII{i}) OR ((Installed OR RSI_OLDER OR RSI_NEWER) AND RSIT{i} = \"#16\" AND RSIO{i} = \"{upgrade}\" AND RSII{i} AND (RSII{i} ~= RSIQ{i} OR RSII{i} ~= RSIE{i}))"),
            format!("Service {} already exists. Choose a different service name.",s.name)]);
    }
    for (key, name, value, preserve) in regs {
        let id = registry_feature(&key, &name);
        let cid = format!("C{id}");
        registry.push(row![
            id.clone(),
            if machine { 2 } else { 1 },
            key,
            text(&name),
            value,
            cid.clone()
        ]);
        components.push(row![
            cid.clone(),
            component(p, &id),
            dirs.root,
            if preserve { 260 | 128 } else { 260 },
            N,
            id.clone()
        ]);
        if preserve {
            associations.insert(("RsiBase".into(), cid));
        } else {
            // Ordinary values are replaceable during reinstall and update.
            // Giving each its own hidden feature lets a repair request only
            // missing values without rewriting an entire registry hive.
            features.push(row![id.clone(), N, N, N, 0, 1, N, 24]);
            associations.insert((id, cid));
        }
    }
    table(
        "LaunchCondition",
        "*Condition:s255 Description:l255",
        conditions,
    )?;
    let use_app_search = !search.is_empty();
    if use_app_search {
        // AppSearch queries this table even for raw registry values, which
        // explicitly must NOT have matching file signature records.
        table(
            "Signature",
            "*Signature:s72 FileName:s255 MinVersion:S20 MaxVersion:S20 MinSize:I4 MaxSize:I4 MinDate:I4 MaxDate:I4 Languages:S255",
            vec![],
        )?;
        table("AppSearch", "*Property:s72 *Signature_:s72", search)?;
    }
    table(
        "RegLocator",
        "*Signature_:s72 Root:i2 Key:s255 Name:S255 Type:I2",
        locator,
    )?;
    table(
        "Directory",
        "*Directory:s72 Directory_Parent:S72 DefaultDir:l255",
        dirs.rows,
    )?;
    table(
        "Feature",
        "*Feature:s38 Feature_Parent:S38 Title:L64 Description:L255 Display:I2 Level:i2 Directory_:S72 Attributes:i2",
        features,
    )?;
    table(
        "Component",
        "*Component:s72 ComponentId:S38 Directory_:s72 Attributes:i2 Condition:S255 KeyPath:S72",
        components,
    )?;
    table(
        "FeatureComponents",
        "*Feature_:s38 *Component_:s72",
        associations.into_iter().map(|(f, c)| row![f, c]).collect(),
    )?;
    table(
        "File",
        "*File:s72 Component_:s72 FileName:l255 FileSize:i4 Version:S72 Language:S20 Attributes:I2 Sequence:i2",
        file_rows,
    )?;
    // RegisterProduct queries Media even for a registry-only package.
    // A zero-length disk without a cabinet represents that case.
    let cabinet = if files.is_empty() {
        N
    } else {
        V::from(format!("#{CAB}"))
    };
    table(
        "Media",
        "*DiskId:i2 LastSequence:i2 DiskPrompt:L64 Cabinet:S255 VolumeLabel:S32 Source:S72",
        vec![row![1, files.len() as i32, N, cabinet, N, N]],
    )?;
    table(
        "Registry",
        "*Registry:s72 Root:i2 Key:l255 Name:L255 Value:L0 Component_:s72",
        registry,
    )?;
    table(
        "Shortcut",
        "*Shortcut:s72 Directory_:s72 Name:l128 Component_:s72 Target:s72 Arguments:S255 Description:L255 Hotkey:I2 Icon_:S72 IconIndex:I2 ShowCmd:I2 WkDir:S72 DisplayResourceDLL:S255 DisplayResourceId:I2 DescriptionResourceDLL:S255 DescriptionResourceId:I2",
        links,
    )?;
    table(
        "ServiceInstall",
        "*ServiceInstall:s72 Name:s255 DisplayName:L255 ServiceType:i4 StartType:i4 ErrorControl:i4 LoadOrderGroup:S255 Dependencies:S255 StartName:S255 Password:S255 Arguments:S255 Component_:s72 Description:L255",
        services,
    )?;
    table(
        "ServiceControl",
        "*ServiceControl:s72 Name:s255 Event:i2 Arguments:S255 Wait:I2 Component_:s72",
        controls,
    )?;
    let mut seq = vec![
        ("FindRelatedProducts", 25),
        ("LaunchConditions", 100),
        ("ValidateProductID", 700),
        ("CostInitialize", 800),
        ("FileCost", 900),
        ("CostFinalize", 1000),
        ("RsiLocation", 1050),
        ("MigrateFeatureStates", 1200),
        ("InstallValidate", 1400),
        ("InstallInitialize", 1500),
        ("ProcessComponents", 1600),
        ("UnpublishFeatures", 1800),
        ("RemoveRegistryValues", 2600),
        ("RemoveShortcuts", 3200),
        ("RemoveFiles", 3500),
        ("RemoveFolders", 3600),
        ("InstallFiles", 4000),
        ("CreateShortcuts", 4500),
        ("WriteRegistryValues", 5000),
        ("RegisterUser", 6000),
        ("RegisterProduct", 6100),
        ("PublishFeatures", 6300),
        ("PublishProduct", 6400),
        ("InstallFinalize", 6600),
    ];
    if !settings.is_empty() || p.registry.iter().any(|r| r.preserve) {
        // Register the new product as a client of protected components before
        // the old one is removed. Both changes remain in the MSI transaction.
        seq.extend([("InstallExecute", 6500), ("RemoveExistingProducts", 6550)]);
    } else {
        seq.push(("RemoveExistingProducts", 1501));
    }
    if managed {
        seq.push(("RsiApply", 1450));
    }
    if use_app_search {
        seq.push(("AppSearch", 50));
    }
    if remember_language {
        seq.push(("RsiSetLanguage", 51));
    }
    if !p.services.is_empty() {
        seq.extend([
            ("StopServices", 1900),
            ("DeleteServices", 2000),
            ("InstallServices", 5800),
            ("StartServices", 5900),
        ]);
    }
    let schema = "*Action:s72 Condition:S255 Sequence:I2";
    table(
        "InstallExecuteSequence",
        schema,
        seq.into_iter()
            .map(|(action, num)| {
                let condition = match action {
                    "MigrateFeatureStates" => V::from("NOT Preselected"),
                    "RsiApply" => V::from("NOT RSI_ENGINE AND NOT UPGRADINGPRODUCTCODE"),
                    "RsiSetLanguage" => V::from("RSI_LANGUAGE"),
                    _ => N,
                };
                row![action, condition, num]
            })
            .collect(),
    )?;
    // A full-UI open delegates to the signed wizard *before* taking the MSI
    // execution mutex. Only its /qn or /passive child may run the transaction.
    // Cancellation therefore cannot accidentally fall through to installation.
    let wizard = "UILevel = 5 AND NOT REMOVE AND NOT REINSTALL AND NOT UPGRADINGPRODUCTCODE";
    table(
        "InstallUISequence",
        schema,
        vec![
            row!["RsiWizard", wizard, 100],
            row!["ExecuteAction", format!("NOT ({wizard})"), 1300],
        ],
    )?;
    table(
        "AdminExecuteSequence",
        schema,
        vec![
            row!["CostInitialize", N, 800],
            row!["FileCost", N, 900],
            row!["CostFinalize", N, 1000],
            row!["InstallValidate", N, 1400],
            row!["InstallInitialize", N, 1500],
            row!["InstallAdminPackage", N, 3900],
            row!["InstallFiles", N, 4000],
            row!["InstallFinalize", N, 6600],
        ],
    )?;
    table(
        "AdminUISequence",
        schema,
        vec![row!["ExecuteAction", N, 1300]],
    )?;
    Ok(())
}
