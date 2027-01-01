//! Per-user Windows integration. Keep changes reversible until the rest of the
//! installation (including the receipt) has succeeded.

#[cfg(windows)]
pub use platform::{Undo, apply, installed_location, known_folder, startup};
#[cfg(all(windows, test))]
pub use platform::{desktop_at as test_desktop, startup_at as test_startup};

/// Only report the location. Existing values and command lines can be private.
#[derive(Debug)]
#[cfg_attr(not(windows), allow(dead_code))]
pub enum Collision {
    Registry(String),
    Shortcut(std::path::PathBuf),
}

impl std::fmt::Display for Collision {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Registry(key) => write!(f, "Registry collision at {key}"),
            Self::Shortcut(path) => write!(f, "Shortcut collision: {}", path.display()),
        }
    }
}

/// Apply the finish-page choice without rewriting Start menu shortcuts,
/// registry settings or the uninstall entry. Commit after saving the choice.
#[cfg(windows)]
pub fn desktop(
    directory: &std::path::Path,
    old: &crate::model::Project,
    desired: &[crate::model::Shortcut],
) -> anyhow::Result<Undo> {
    if desired.is_empty() && !old.shortcuts.iter().any(crate::desktop::is_launcher) {
        return Ok(Undo::default());
    }
    platform::desktop_at(
        directory,
        old,
        desired,
        &known_folder(windows::Win32::UI::Shell::FOLDERID_Desktop)?,
        platform::HASHES,
    )
}

#[cfg(not(windows))]
pub fn installed_location(_: &str) -> anyhow::Result<Option<std::path::PathBuf>> {
    Ok(None)
}

#[cfg(not(windows))]
pub struct Undo;

#[cfg(not(windows))]
impl Undo {
    pub fn commit(self) {}

    pub fn is_external(&self, _: &crate::model::Registry) -> bool {
        false
    }
}

#[cfg(not(windows))]
pub fn startup(
    _: &std::path::Path,
    _: &str,
    before: Option<&crate::model::Startup>,
    after: Option<&crate::model::Startup>,
    _: crate::engine::Operation,
) -> anyhow::Result<Undo> {
    anyhow::ensure!(
        before.is_none() && after.is_none(),
        "Startup shortcuts require Windows"
    );
    Ok(Undo)
}

#[cfg(not(windows))]
pub fn apply(
    _: &std::path::Path,
    old: Option<&crate::model::Project>,
    new: Option<&crate::model::Project>,
    _: &std::path::Path,
    _: crate::engine::Operation,
) -> anyhow::Result<Undo> {
    for p in old.into_iter().chain(new) {
        anyhow::ensure!(
            !p.register_uninstaller && p.registry.is_empty() && p.shortcuts.is_empty(),
            "Registry and shortcut integration requires Windows"
        );
    }
    Ok(Undo)
}

#[cfg(windows)]
mod platform {
    use crate::{
        engine::Operation,
        model::{Project, Shortcut, Startup, id_ok, reject_link, relative, under},
        transaction::Changes,
    };
    use anyhow::{Context, Result, bail, ensure};
    use sha2::{Digest, Sha256};
    use std::{
        collections::{BTreeMap, BTreeSet},
        fs, io,
        path::{Path, PathBuf},
    };
    use windows::{
        Win32::{
            System::Com::{
                CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
                CoTaskMemFree, CoUninitialize, IPersistFile,
            },
            UI::Shell::{
                FOLDERID_Desktop, FOLDERID_Programs, FOLDERID_Startup, IShellLinkW, KF_FLAG_CREATE,
                KF_FLAG_DEFAULT, KF_FLAG_DONT_VERIFY, KNOWN_FOLDER_FLAG, SHGetKnownFolderPath,
                ShellLink,
            },
        },
        core::{HSTRING, Interface},
    };
    use winreg::{
        RegKey, RegValue,
        enums::*,
        types::{FromRegValue, ToRegValue},
    };

    pub fn known_folder(id: windows::core::GUID) -> Result<PathBuf> {
        folder_with_flags(id, KF_FLAG_DEFAULT)
    }

    fn folder_with_flags(id: windows::core::GUID, flags: KNOWN_FOLDER_FLAG) -> Result<PathBuf> {
        // SAFETY: copy the NUL-terminated path before freeing its COM allocation.
        unsafe {
            let raw = SHGetKnownFolderPath(&id, flags, None)?;
            let path = raw.to_string();
            CoTaskMemFree(Some(raw.0.cast()));
            Ok(PathBuf::from(path?))
        }
    }

    const UNINSTALL: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall";
    pub(super) const HASHES: &str = r"Software\RSInstaller\ShortcutHashes";

    fn hkcu() -> RegKey {
        RegKey::predef(HKEY_CURRENT_USER)
    }

    fn optional<T>(result: io::Result<T>) -> io::Result<Option<T>> {
        match result {
            Ok(value) => Ok(Some(value)),
            Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(err) => Err(err),
        }
    }
    fn read(key: &str, name: &str) -> io::Result<Option<RegValue<'static>>> {
        let Some(key) = optional(hkcu().open_subkey(key))? else {
            return Ok(None);
        };
        optional(key.get_raw_value(name))
    }

    /// Read only a path hint. Callers must still validate the receipt, app ID and signer.
    pub fn installed_location(id: &str) -> Result<Option<PathBuf>> {
        ensure!(id_ok(id), "Invalid application ID");
        read_location(&format!(r"{UNINSTALL}\RSI-{id}"))
    }

    fn read_location(key: &str) -> Result<Option<PathBuf>> {
        use std::path::{Component, Prefix};
        let Some(raw) = read(key, "InstallLocation")? else {
            return Ok(None);
        };
        ensure!(raw.vtype == REG_SZ, "InstallLocation must be a REG_SZ");
        let value = String::from_reg_value(&raw)?;
        let dir = PathBuf::from(&value);
        // Never auto-probe network shares, device namespaces or volume roots based
        // on an editable registry entry. This lookup does not access the filesystem.
        ensure!(
            dir.is_absolute()
                && matches!(dir.components().next(), Some(Component::Prefix(p)) if matches!(p.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_)))
                && dir.file_name().is_some()
                && !dir.components().any(|p| p == Component::ParentDir)
                && !value.contains(['\0', '"']),
            "Invalid InstallLocation in HKCU\\{key}"
        );
        Ok(Some(dir))
    }
    fn equals(current: &Option<RegValue<'static>>, expected: Option<&String>) -> bool {
        current.as_ref() == expected.map(ToRegValue::to_reg_value).as_ref()
    }
    fn remove_if_empty(key: &str) -> io::Result<()> {
        if let Some(handle) = optional(hkcu().open_subkey(key))? {
            let info = handle.query_info()?;
            if info.sub_keys == 0 && info.values == 0 {
                hkcu().delete_subkey(key)?;
            }
        }
        Ok(())
    }

    struct Write {
        key: String,
        name: String,
        before: Option<String>,
        after: Option<String>,
        created: bool,
    }

    #[derive(Clone, Copy, PartialEq, Eq)]
    enum WriteMode {
        ManageOwned,
        // Only project values can be supplied by another application.
        // Never adopt or share internal shortcut hashes or uninstall entries.
        Project,
        FillMissing,
    }

    impl Write {
        fn restore(&self) -> Result<()> {
            ensure!(
                equals(&read(&self.key, &self.name)?, self.after.as_ref()),
                "Registry value changed during rollback"
            );
            let key = hkcu().open_subkey_with_flags(&self.key, KEY_SET_VALUE)?;
            match &self.before {
                Some(value) => key.set_value(&self.name, value)?,
                None => key.delete_value(&self.name)?,
            }
            if self.created {
                remove_if_empty(&self.key)?;
            }
            Ok(())
        }
    }

    #[derive(Default)]
    #[must_use = "commit integration changes after the install transaction succeeds"]
    pub struct Undo {
        writes: Vec<Write>,
        external: BTreeSet<(String, String)>,
        links: Vec<Changes>,
        // Drop after Changes so any new links moved back during rollback
        // are cleaned up at their original temporary paths.
        scratch: Vec<tempfile::TempPath>,
        cleanup: BTreeSet<String>,
    }

    impl Undo {
        pub fn is_external(&self, entry: &crate::model::Registry) -> bool {
            !entry.preserve
                && self
                    .external
                    .contains(&(entry.key.to_lowercase(), entry.name.to_lowercase()))
        }

        /// Remove only exact matches. An upgrade must not overwrite changes
        /// made by the user or by a separate installation.
        fn write(
            &mut self,
            key: &str,
            name: &str,
            expected: Option<&String>,
            new: Option<&String>,
            mode: WriteMode,
        ) -> Result<()> {
            let current = read(key, name)?;
            if mode == WriteMode::FillMissing && (current.is_some() || new.is_none()) {
                // A repair also visits unowned defaults. Only claim a value
                // if this transaction actually had to recreate it.
                if expected.is_none() && new.is_some() {
                    self.external
                        .insert((key.to_lowercase(), name.to_lowercase()));
                }
                return Ok(());
            }
            if current.is_some() && !equals(&current, expected) {
                if mode == WriteMode::Project && equals(&current, new) {
                    self.external
                        .insert((key.to_lowercase(), name.to_lowercase()));
                    return Ok(());
                }
                if new.is_some() {
                    bail!(super::Collision::Registry(format!(r"HKCU\{key} [{name}]")));
                }
                return Ok(());
            }
            if equals(&current, new) {
                return Ok(());
            }
            let created = if let Some(value) = new {
                let (handle, state) = hkcu().create_subkey_with_flags(key, KEY_SET_VALUE)?;
                if let Err(err) = handle.set_value(name, value) {
                    if state == REG_CREATED_NEW_KEY {
                        let _ = remove_if_empty(key);
                    }
                    return Err(err.into());
                }
                state == REG_CREATED_NEW_KEY
            } else {
                hkcu()
                    .open_subkey_with_flags(key, KEY_SET_VALUE)?
                    .delete_value(name)?;
                if key == HASHES
                    || key
                        .strip_prefix(UNINSTALL)
                        .is_some_and(|s| s.starts_with(r"\RSI-"))
                {
                    self.cleanup.insert(key.to_owned());
                }
                false
            };
            self.writes.push(Write {
                key: key.into(),
                name: name.into(),
                before: current.and(expected.cloned()),
                after: new.cloned(),
                created,
            });
            Ok(())
        }

        pub fn commit(mut self) {
            self.writes.clear();
            for links in self.links.drain(..) {
                links.commit();
            }
            for key in &self.cleanup {
                if let Err(err) = remove_if_empty(key) {
                    crate::diagnostic(format_args!("Cannot remove empty HKCU\\{key}: {err}"));
                }
            }
        }
    }

    impl Drop for Undo {
        fn drop(&mut self) {
            for entry in self.writes.iter().rev() {
                if let Err(err) = entry.restore() {
                    crate::diagnostic(format_args!(
                        "Registry rollback HKCU\\{} [{}]: {err}",
                        entry.key, entry.name
                    ));
                }
            }
        }
    }

    struct Entry {
        key: String,
        name: String,
        value: String,
        mode: WriteMode,
    }

    type Registry = BTreeMap<(String, String), Entry>;

    fn registry(
        project: Option<&Project>,
        directory: &Path,
        maintenance: &Path,
    ) -> Result<Registry> {
        let mut map = Registry::new();
        let Some(project) = project else {
            return Ok(map);
        };
        let app = &project.app;
        let dir = directory.to_str().context("Invalid installation path")?;
        let mut insert = |key: &str, name: &str, value: String, mode: WriteMode| -> Result<()> {
            ensure!(
                !value.contains('\0') && !key.contains('\0') && !name.contains('\0'),
                "Invalid registry string"
            );
            let id = (key.to_lowercase(), name.to_lowercase());
            ensure!(
                map.insert(
                    id,
                    Entry {
                        key: key.into(),
                        name: name.into(),
                        value,
                        mode
                    }
                )
                .is_none(),
                "Duplicate registry entry HKCU\\{key} [{name}]"
            );
            Ok(())
        };
        for entry in &project.registry {
            let key = &entry.key;
            ensure!(
                !key.eq_ignore_ascii_case(HASHES) && key.split('\\').all(|part| !part.is_empty()),
                "Reserved or invalid registry key: {key}"
            );
            let value = entry
                .value
                .replace("{name}", &app.name)
                .replace("{version}", &app.version)
                .replace("{directory}", dir);
            let mode = if entry.preserve {
                WriteMode::FillMissing
            } else {
                WriteMode::Project
            };
            insert(key, &entry.name, value, mode)?;
        }
        if project.register_uninstaller {
            let key = format!(r"{UNINSTALL}\RSI-{}", app.id);
            let launcher = maintenance.to_str().context("Invalid maintenance path")?;
            ensure!(
                maintenance.is_absolute()
                    && directory.is_absolute()
                    && !launcher.contains('"')
                    && !dir.contains('"'),
                "Invalid uninstall command"
            );
            let command = format!(r#""{launcher}" uninstall --dir "{dir}""#);
            for (name, value) in [
                ("DisplayName", app.name.clone()),
                ("DisplayIcon", format!(r#""{launcher}",0"#)),
                ("DisplayVersion", app.version.clone()),
                ("Publisher", app.publisher.clone()),
                ("InstallLocation", dir.into()),
                ("QuietUninstallString", format!("{command} --silent")),
                ("UninstallString", command),
            ] {
                insert(&key, name, value, WriteMode::ManageOwned)?;
            }
        }
        Ok(map)
    }

    struct Apartment;
    impl Apartment {
        fn open() -> Result<Self> {
            // SAFETY: paired on this same thread by Drop, including S_FALSE.
            unsafe {
                CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
            }
            Ok(Self)
        }

        fn folder(&self, location: &str) -> Result<PathBuf> {
            let id = match location {
                "desktop" => FOLDERID_Desktop,
                "start_menu" => FOLDERID_Programs,
                _ => bail!("Unsupported shortcut location: {location}"),
            };
            known_folder(id)
        }

        fn create(&self, target: &Path, arguments: &str, path: &Path) -> Result<()> {
            let parent = target.parent().context("No shortcut target directory")?;
            // SAFETY: the COM apartment outlives both interfaces, and all
            // HSTRING arguments are live throughout each call.
            unsafe {
                let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
                link.SetPath(&HSTRING::from(target))?;
                link.SetWorkingDirectory(&HSTRING::from(parent))?;
                if !arguments.is_empty() {
                    link.SetArguments(&HSTRING::from(arguments))?;
                }
                let persist: IPersistFile = link.cast()?;
                persist.Save(&HSTRING::from(path), true)?;
            }
            Ok(())
        }

        /// An application can rewrite its own .lnk to add a toast AppUserModelID,
        /// description or icon. Compare only a plain, direct EXE launch. Never
        /// Resolve, execute, save or claim ownership of the existing shortcut.
        fn matches_launcher(&self, expected: &Link) -> Result<bool> {
            use windows::Win32::{
                Foundation::MAX_PATH,
                System::Com::STGM_READ,
                UI::Shell::{
                    IShellLinkDataList, SLDF_HAS_ARGS, SLDF_HAS_DARWINID, SLDF_HAS_EXP_SZ,
                    SLDF_PREFER_ENVIRONMENT_PATH, SLDF_RUN_WITH_SHIMLAYER, SLDF_RUNAS_USER,
                    SLGP_RAWPATH,
                },
            };
            if !expected.arguments.is_empty()
                || !expected
                    .target
                    .extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("exe"))
            {
                return Ok(false);
            }
            let Some(parent) = expected.target.parent() else {
                return Ok(false);
            };
            let _locked = crate::locked::lock(&expected.dest, false)?;
            let mut path = [0u16; MAX_PATH as usize];
            let mut cwd = [0u16; MAX_PATH as usize];
            let mut args = [0u16; MAX_PATH as usize];
            // SAFETY: All interfaces remain in this apartment. Load uses a
            // read-only handle and all output buffers are sized in WCHARs.
            unsafe {
                let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
                let persist: IPersistFile = link.cast()?;
                persist.Load(&HSTRING::from(expected.dest.as_path()), STGM_READ)?;
                let data: IShellLinkDataList = link.cast()?;
                let special = SLDF_HAS_ARGS
                    | SLDF_RUNAS_USER
                    | SLDF_HAS_DARWINID
                    | SLDF_RUN_WITH_SHIMLAYER
                    | SLDF_HAS_EXP_SZ
                    | SLDF_PREFER_ENVIRONMENT_PATH;
                if data.GetFlags()? & special.0 as u32 != 0 {
                    return Ok(false);
                }
                link.GetPath(&mut path, std::ptr::null_mut(), SLGP_RAWPATH.0 as u32)?;
                link.GetWorkingDirectory(&mut cwd)?;
                link.GetArguments(&mut args)?;
            }
            // Compare spelled paths without following an untrusted target,
            // expanding variables or accepting a possibly truncated prefix.
            let matches = |buf: &[u16], wanted: &Path| {
                buf.iter()
                    .position(|ch| *ch == 0)
                    .filter(|n| *n > 0 && *n < buf.len() - 1)
                    .and_then(|n| String::from_utf16(&buf[..n]).ok())
                    .is_some_and(|s| {
                        Path::new(&s)
                            .as_os_str()
                            .eq_ignore_ascii_case(wanted.as_os_str())
                    })
            };
            Ok(args[0] == 0
                && matches(&path, &expected.target)
                && (cwd[0] == 0 || matches(&cwd, parent)))
        }
    }
    impl Drop for Apartment {
        fn drop(&mut self) {
            unsafe { CoUninitialize() }
        }
    }

    #[derive(PartialEq, Eq)]
    struct Link {
        dest: PathBuf,
        target: PathBuf,
        arguments: String,
    }

    type Links = BTreeMap<String, Link>;

    fn links<'a>(
        shortcuts: impl IntoIterator<Item = &'a Shortcut>,
        directory: &Path,
        resolve: impl Fn(&str) -> Result<PathBuf>,
        check: bool,
    ) -> Result<Links> {
        let mut map = Links::new();
        for link in shortcuts {
            let folder = resolve(&link.location)?;
            let dest = folder.join(relative(&format!("{}.lnk", link.name), false)?);
            ensure!(dest.parent() == Some(&folder), "Invalid shortcut name");
            let target = under(directory, &link.path)?;
            if check {
                ensure!(
                    target.is_file(),
                    "Missing shortcut target: {}",
                    target.display()
                );
            }
            let id = dest.to_string_lossy().to_lowercase();
            ensure!(
                map.insert(
                    id,
                    Link {
                        dest,
                        target,
                        arguments: String::new()
                    }
                )
                .is_none(),
                "Duplicate shortcut: {}",
                link.name
            );
        }
        Ok(map)
    }

    fn digest(path: &Path) -> Result<String> {
        let mut hash = Sha256::new();
        io::copy(&mut fs::File::open(path)?, &mut hash)?;
        Ok(format!("{:x}", hash.finalize()))
    }

    fn link_owner(app: &str, directory: &Path) -> String {
        format!("{app}\0{}", directory.to_string_lossy().to_lowercase())
    }

    // IShellLink stores one argument string. Encode each value separately for
    // the Windows argv parser, without invoking a command interpreter.
    fn startup_arguments(args: &[String]) -> String {
        let mut line = String::new();
        for arg in args {
            if !line.is_empty() {
                line.push(' ');
            }
            if !arg.is_empty() && !arg.contains([' ', '\t', '"']) {
                line.push_str(arg);
                continue;
            }
            line.push('"');
            let mut slashes = 0;
            for c in arg.chars() {
                if c == '\\' {
                    slashes += 1;
                    continue;
                }
                // Escape an embedded quote, and double every backslash
                // immediately before an embedded or closing quote.
                if c == '"' {
                    slashes = slashes * 2 + 1;
                }
                line.extend(std::iter::repeat_n('\\', slashes));
                slashes = 0;
                line.push(c);
            }
            line.extend(std::iter::repeat_n('\\', slashes * 2));
            line.push('"');
        }
        line
    }

    /// The caller passes only entries explicitly enabled by the user. A
    /// disabled app must not cause a Startup folder to be created or accessed.
    pub fn startup(
        directory: &Path,
        app_id: &str,
        before: Option<&Startup>,
        after: Option<&Startup>,
        op: Operation,
    ) -> Result<Undo> {
        if before.is_none() && after.is_none() {
            return Ok(Undo::default());
        }
        let flags = if after.is_some() {
            KF_FLAG_CREATE
        } else {
            KF_FLAG_DONT_VERIFY
        };
        let folder = folder_with_flags(FOLDERID_Startup, flags)?;
        startup_at(directory, app_id, before, after, op, &folder, HASHES)
    }

    pub fn startup_at(
        directory: &Path,
        app_id: &str,
        before: Option<&Startup>,
        after: Option<&Startup>,
        op: Operation,
        folder: &Path,
        hashes: &str,
    ) -> Result<Undo> {
        use std::os::windows::ffi::OsStrExt;
        ensure!(
            id_ok(app_id) && directory.is_absolute(),
            "Invalid startup owner"
        );
        if folder.try_exists()? {
            reject_link(folder)?;
        }
        // The validated, stable app ID is independent of the selected locale
        // and version. Old targets may have been removed by this transaction.
        let dest = folder.join(relative(&format!("{app_id}.lnk"), false)?);
        let launcher = |choice: Option<&Startup>, installing: bool| -> Result<Links> {
            let Some(choice) = choice else {
                return Ok(Links::new());
            };
            choice.validate()?;
            let target = if installing {
                let file = under(directory, &choice.executable)?;
                ensure!(file.is_file(), "Missing startup target: {}", file.display());
                file
            } else {
                directory.join(relative(&choice.executable, false)?)
            };
            let arguments = startup_arguments(&choice.args);
            ensure!(
                target.as_os_str().encode_wide().count() + arguments.encode_utf16().count() + 4
                    <= 32767,
                "Startup command line too long"
            );
            Ok(Links::from([(
                dest.to_string_lossy().to_lowercase(),
                Link {
                    dest: dest.clone(),
                    target,
                    arguments,
                },
            )]))
        };
        let mut undo = Undo::default();
        update_links(
            &mut undo,
            &Apartment::open()?,
            hashes,
            &link_owner(app_id, directory),
            &launcher(before, false)?,
            &launcher(after, true)?,
            if op == Operation::Repair {
                LinkMode::Repair
            } else {
                LinkMode::Startup
            },
        )?;
        Ok(undo)
    }

    pub fn desktop_at(
        directory: &Path,
        old: &Project,
        desired: &[Shortcut],
        folder: &Path,
        hashes: &str,
    ) -> Result<Undo> {
        use crate::desktop::is_launcher;
        ensure!(
            desired.iter().all(is_launcher),
            "Expected desktop launchers"
        );
        let current = old.shortcuts.iter().filter(|s| is_launcher(s));
        let resolve = |_: &str| Ok(folder.to_owned());
        let before = links(current, directory, resolve, false)?;
        let after = links(desired, directory, resolve, true)?;
        let mut undo = Undo::default();
        update_links(
            &mut undo,
            &Apartment::open()?,
            hashes,
            &link_owner(&old.app.id, directory),
            &before,
            &after,
            LinkMode::Desktop,
        )?;
        Ok(undo)
    }

    fn shortcuts(
        undo: &mut Undo,
        directory: &Path,
        old: Option<&Project>,
        new: Option<&Project>,
        op: Operation,
    ) -> Result<()> {
        if old.into_iter().chain(new).all(|p| p.shortcuts.is_empty()) {
            return Ok(());
        }
        let app = &new.or(old).context("Missing shortcut owner")?.app.id;
        let com = Apartment::open()?;
        let resolve = |location: &str| com.folder(location);
        let before = links(
            old.into_iter().flat_map(|p| &p.shortcuts),
            directory,
            resolve,
            false,
        )?;
        let after = links(
            new.into_iter().flat_map(|p| &p.shortcuts),
            directory,
            resolve,
            true,
        )?;
        update_links(
            undo,
            &com,
            HASHES,
            &link_owner(app, directory),
            &before,
            &after,
            op.into(),
        )
    }

    #[derive(PartialEq, Eq)]
    enum LinkMode {
        Sync,
        Repair,
        Desktop,
        Startup,
    }

    impl From<Operation> for LinkMode {
        fn from(op: Operation) -> Self {
            if op == Operation::Repair {
                Self::Repair
            } else {
                Self::Sync
            }
        }
    }

    fn update_links(
        undo: &mut Undo,
        com: &Apartment,
        hashes: &str,
        owner: &str,
        before: &Links,
        after: &Links,
        mode: LinkMode,
    ) -> Result<()> {
        for id in before.keys().chain(after.keys()).collect::<BTreeSet<_>>() {
            let previous = before.get(id);
            let next = after.get(id);
            let Link {
                dest,
                target,
                arguments,
            } = next.or(previous).unwrap();
            let exists = optional(dest.symlink_metadata())?.is_some();
            if exists {
                reject_link(dest)?;
                ensure!(
                    next.is_none() || dest.is_file(),
                    super::Collision::Shortcut(dest.clone())
                );
                if mode == LinkMode::Repair
                    || (matches!(mode, LinkMode::Desktop | LinkMode::Startup) && previous == next)
                {
                    // Keeping an existing launcher must not replace a user's
                    // edits or silently adopt a modified shortcut as ours.
                    continue;
                }
            }
            if mode == LinkMode::Repair && next.is_none() {
                continue;
            }
            let folder = dest.parent().context("No shortcut folder")?;
            let identity = format!("{owner}\0{id}");
            let key = format!("{:x}", Sha256::digest(identity));
            let saved = if previous.is_some() {
                optional(hkcu().open_subkey(hashes))?
                    .map(|k| optional(k.get_value::<String, _>(&key)))
                    .transpose()?
                    .flatten()
            } else {
                None
            };
            if exists {
                let owned =
                    dest.is_file() && saved.is_some() && saved.as_ref() == Some(&digest(dest)?);
                if !owned {
                    if let Some(wanted) = next {
                        ensure!(
                            mode != LinkMode::Startup
                                && (previous.is_some() || read(hashes, &key)?.is_none())
                                && com.matches_launcher(wanted).unwrap_or(false),
                            super::Collision::Shortcut(dest.clone())
                        );
                    }
                    // Keep the existing bytes. Retire any stale ownership hash
                    // transactionally so even a later uninstall leaves it alone.
                    undo.write(hashes, &key, saved.as_ref(), None, WriteMode::ManageOwned)?;
                    continue;
                }
            }
            if !exists && next.is_none() {
                // The user may have removed the entire shortcut folder.
                undo.write(hashes, &key, saved.as_ref(), None, WriteMode::ManageOwned)?;
                continue;
            }
            let mut changes = Changes::new(folder)?;
            if exists {
                changes.remove(dest)?;
            }
            let hash = if next.is_some() {
                let temp = tempfile::Builder::new()
                    .suffix(".lnk")
                    .tempfile_in(folder)?
                    .into_temp_path();
                com.create(target, arguments, &temp)?;
                let hash = digest(&temp)?;
                changes.add(&temp, dest)?;
                undo.scratch.push(temp);
                Some(hash)
            } else {
                None
            };
            undo.links.push(changes);
            undo.write(
                hashes,
                &key,
                saved.as_ref(),
                hash.as_ref(),
                WriteMode::ManageOwned,
            )?;
        }
        Ok(())
    }

    pub fn apply(
        directory: &Path,
        old: Option<&Project>,
        new: Option<&Project>,
        maintenance: &Path,
        op: Operation,
    ) -> Result<Undo> {
        let mut undo = Undo::default();
        let before = registry(old, directory, maintenance)?;
        let after = registry(new, directory, maintenance)?;
        if let Some(p) = new.filter(|p| p.register_uninstaller)
            && !old.is_some_and(|p| p.register_uninstaller)
        {
            let key = format!(r"{UNINSTALL}\RSI-{}", p.app.id);
            ensure!(
                optional(hkcu().open_subkey(&key))?.is_none(),
                "Already registered in Windows: {}",
                p.app.id
            );
        }
        for id in before.keys().chain(after.keys()).collect::<BTreeSet<_>>() {
            let previous = before.get(id);
            let next = after.get(id);
            let entry = next.or(previous).unwrap();
            // A preserved setting may predate this install, outlive an uninstall
            // or have been introduced in a newer version than a rollback target.
            let mode = if op == Operation::Repair
                || previous
                    .into_iter()
                    .chain(next)
                    .any(|v| v.mode == WriteMode::FillMissing)
            {
                WriteMode::FillMissing
            } else {
                entry.mode
            };
            undo.write(
                &entry.key,
                &entry.name,
                previous.map(|v| &v.value),
                next.map(|v| &v.value),
                mode,
            )?;
        }
        shortcuts(&mut undo, directory, old, new, op)?;
        Ok(undo)
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        // Keep all writes under a disposable, unique HKCU subkey. No user's
        // Desktop, Start menu or installed-app list is touched by these tests.
        struct TestKey(String);
        impl TestKey {
            fn create(root: &Path) -> Result<Self> {
                let key = format!(
                    r"Software\RSI-Test-{}",
                    root.file_name().unwrap().to_string_lossy()
                );
                ensure!(
                    hkcu().create_subkey(&key)?.1 == REG_CREATED_NEW_KEY,
                    "Test key exists"
                );
                Ok(Self(key))
            }
        }
        impl Drop for TestKey {
            fn drop(&mut self) {
                let _ = hkcu().delete_subkey(&self.0);
            }
        }

        #[test]
        fn location_is_a_read_only_hint() -> Result<()> {
            let root = tempfile::tempdir()?;
            let key = TestKey::create(root.path())?;
            let handle = hkcu().open_subkey_with_flags(&key.0, KEY_READ | KEY_SET_VALUE)?;
            assert_eq!(read_location(&key.0)?, None);
            assert_eq!(handle.query_info()?.values, 0);
            let directory = root.path().join("다른 설치 폴더");
            handle.set_value("InstallLocation", &directory.to_str().unwrap())?;
            assert_eq!(read_location(&key.0)?.as_ref(), Some(&directory));
            assert!(!directory.exists());
            for invalid in [
                "not-absolute",
                r"C:\",
                r"C:\wrong\..\app",
                r"\\server\share\app",
            ] {
                handle.set_value("InstallLocation", &invalid)?;
                assert!(read_location(&key.0).is_err());
            }
            assert!(installed_location("invalid/id").is_err());
            Ok(())
        }

        #[test]
        fn settings_follow_maintenance_without_replacing_user_values() -> Result<()> {
            let root = tempfile::tempdir()?;
            let dir = root.path();
            let maintenance = dir.join("setup.exe");
            let key = TestKey::create(dir)?;
            let handle = hkcu().open_subkey_with_flags(&key.0, KEY_READ | KEY_SET_VALUE)?;
            let mut initial: Project =
                serde_json::from_str(include_str!("../templates/installer.json"))?;
            initial.register_uninstaller = false;
            initial.shortcuts.clear();
            initial.registry = vec![
                crate::model::Registry {
                    key: key.0.clone(),
                    name: "Theme".into(),
                    value: "light".into(),
                    preserve: true,
                },
                crate::model::Registry {
                    key: key.0.clone(),
                    name: "Build".into(),
                    value: "{version}".into(),
                    preserve: false,
                },
            ];
            let mut update = initial.clone();
            update.app.version = "2.0.0".into();
            update.registry[0].value = "dark".into();
            let apply_op = |old: Option<&Project>, new: Option<&Project>, op| {
                apply(dir, old, new, &maintenance, op)
            };
            let get = |name: &str| handle.get_value::<String, _>(name);

            // An existing setting matching its original default is still preserved.
            apply_op(None, Some(&initial), Operation::Install)?.commit();
            apply_op(Some(&initial), Some(&update), Operation::Update)?.commit();
            assert_eq!(get("Theme")?, "light");
            assert_eq!(get("Build")?, "2.0.0");

            // A changed setting must survive reinstallation and version rollback,
            // even if only the newer package knows it is a setting.
            handle.set_value("Theme", &"custom")?;
            apply_op(Some(&update), Some(&update), Operation::Reinstall)?.commit();
            assert_eq!(get("Theme")?, "custom");
            let mut legacy = initial.clone();
            legacy.registry[0].preserve = false;
            apply_op(Some(&update), Some(&legacy), Operation::Rollback)?.commit();
            assert_eq!(get("Theme")?, "custom");
            assert_eq!(get("Build")?, initial.app.version);
            apply_op(Some(&legacy), Some(&update), Operation::Update)?.commit();
            assert_eq!(get("Theme")?, "custom");

            for op in [
                Operation::Repair,
                Operation::Reinstall,
                Operation::Update,
                Operation::Rollback,
            ] {
                handle.delete_value("Theme")?;
                drop(apply_op(Some(&update), Some(&update), op)?);
                assert!(read(&key.0, "Theme")?.is_none());
                apply_op(Some(&update), Some(&update), op)?.commit();
                assert_eq!(get("Theme")?, "dark");
            }
            apply_op(Some(&update), None, Operation::Uninstall)?.commit();
            assert_eq!(get("Theme")?, "dark");
            assert!(read(&key.0, "Build")?.is_none());
            apply_op(None, Some(&initial), Operation::Install)?.commit();
            assert_eq!(get("Theme")?, "dark");
            Ok(())
        }

        #[test]
        fn registry_matches_only_exact_project_strings_and_rolls_back_on_conflict() -> Result<()> {
            let root = tempfile::tempdir()?;
            let key = TestKey::create(root.path())?;
            let reg = hkcu().open_subkey_with_flags(&key.0, KEY_READ | KEY_SET_VALUE)?;
            let mut p: Project = serde_json::from_str(crate::project::TEMPLATE)?;
            p.register_uninstaller = false;
            p.shortcuts.clear();
            p.registry = serde_json::from_value(serde_json::json!([
                {"key":key.0,"name":"A","value":"created"},
                {"key":key.0,"name":"DisplayName","value":"{name}"},
                {"key":key.0,"name":"Z","value":"1"}
            ]))?;
            let dir = root.path();
            let install = || apply(dir, None, Some(&p), dir, Operation::Install);
            reg.set_value("DISPLAYNAME", &p.app.name)?;
            reg.set_value("Z", &1u32)?;
            assert!(install().is_err(), "REG_DWORD must not match REG_SZ");
            assert!(read(&key.0, "A")?.is_none());
            assert_eq!(reg.get_value::<u32, _>("Z")?, 1);
            reg.set_value("Z", &"1")?;
            let applied = install()?;
            assert!(!applied.is_external(&p.registry[0]));
            assert!(applied.is_external(&p.registry[1]));
            assert!(applied.is_external(&p.registry[2]));
            assert_eq!(applied.writes.len(), 1);
            drop(applied);
            assert!(read(&key.0, "A")?.is_none());
            assert_eq!(reg.get_value::<String, _>("DisplayName")?, p.app.name);
            assert_eq!(reg.get_value::<String, _>("Z")?, "1");

            // Internal ownership checks must never accept a matching foreign hash.
            let mut undo = Undo::default();
            assert!(
                undo.write(&key.0, "Z", None, Some(&"1".into()), WriteMode::ManageOwned)
                    .is_err()
            );
            Ok(())
        }

        #[test]
        fn registry_rollback_upgrade_and_modified_value() -> Result<()> {
            let root = tempfile::tempdir()?;
            let dir = root.path().join("테스트 앱");
            let maintenance = root.path().join("RS Installer.exe");
            let key = TestKey::create(root.path())?;
            let mut p: Project = serde_json::from_str(include_str!("../templates/installer.json"))?;
            p.shortcuts.clear();
            p.registry = vec![crate::model::Registry {
                key: key.0.clone(),
                name: "App".into(),
                value: "{name} {version} {directory}".into(),
                preserve: false,
            }];
            p.register_uninstaller = true;
            let entries = registry(Some(&p), &dir, &maintenance)?;
            let expected = format!(
                r#""{}" uninstall --dir "{}" --silent"#,
                maintenance.display(),
                dir.display()
            );
            assert!(
                entries
                    .values()
                    .any(|entry| entry.name == "QuietUninstallString"
                        && entry.value == expected
                        && entry.mode == WriteMode::ManageOwned)
            );

            p.register_uninstaller = false;
            drop(apply(
                &dir,
                None,
                Some(&p),
                &maintenance,
                Operation::Install,
            )?);
            assert!(read(&key.0, "App")?.is_none());
            apply(&dir, None, Some(&p), &maintenance, Operation::Install)?.commit();
            let first = format!("{} {} {}", p.app.name, p.app.version, dir.display());
            let current = || hkcu().open_subkey(&key.0)?.get_value::<String, _>("App");
            assert_eq!(current()?, first);
            let shared = apply(&dir, None, Some(&p), &maintenance, Operation::Install)?;
            assert!(shared.is_external(&p.registry[0]));
            assert!(shared.writes.is_empty());
            shared.commit();
            let mut update = p.clone();
            update.app.version = "9.0.0".into();
            {
                let _rollback = apply(
                    &dir,
                    Some(&p),
                    Some(&update),
                    &maintenance,
                    Operation::Update,
                )?;
                assert!(current()?.contains("9.0.0"));
            }
            assert_eq!(current()?, first);
            hkcu()
                .open_subkey_with_flags(&key.0, KEY_SET_VALUE)?
                .set_value("App", &"user edit")?;
            apply(&dir, Some(&p), Some(&p), &maintenance, Operation::Repair)?.commit();
            assert_eq!(current()?, "user edit");
            assert!(
                apply(
                    &dir,
                    Some(&p),
                    Some(&update),
                    &maintenance,
                    Operation::Update
                )
                .is_err()
            );
            apply(&dir, Some(&p), None, &maintenance, Operation::Uninstall)?.commit();
            assert_eq!(current()?, "user edit");
            Ok(())
        }

        #[test]
        fn finish_choice_owns_only_its_desktop_launchers() -> Result<()> {
            use windows::Win32::System::Com::STGM_READ;

            let root = tempfile::tempdir()?;
            let key = TestKey::create(root.path())?;
            let desktop = root.path().join("desktop");
            let app = root.path().join("app");
            let target = app.join("bin/program.exe");
            let dest = desktop.join("앱.lnk");
            fs::create_dir(&desktop)?;
            fs::create_dir_all(target.parent().unwrap())?;
            fs::write(&target, b"test executable")?;
            let mut old: Project = serde_json::from_str(crate::project::TEMPLATE)?;
            let launcher = Shortcut {
                name: "앱".into(),
                path: "bin/program.exe".into(),
                location: "desktop".into(),
            };
            // Neither Start menu shortcuts nor desktop documents participate.
            old.shortcuts = vec![
                Shortcut {
                    location: "start_menu".into(),
                    ..launcher.clone()
                },
                Shortcut {
                    name: "Manual".into(),
                    path: "missing.pdf".into(),
                    ..launcher.clone()
                },
            ];
            let desired = std::slice::from_ref(&launcher);
            let change = |old: &Project, desired: &[Shortcut]| {
                crate::integration::test_desktop(&app, old, desired, &desktop, &key.0)
            };
            let hashes = || -> Result<u32> { Ok(hkcu().open_subkey(&key.0)?.query_info()?.values) };
            assert!(change(&old, &old.shortcuts).is_err());
            change(&old, &[])?.commit();
            assert!(!dest.exists());
            drop(change(&old, desired)?);
            assert!(!dest.exists());
            assert_eq!(hashes()?, 0);
            change(&old, desired)?.commit();
            assert_eq!(hashes()?, 1);
            assert_eq!(fs::read_dir(&desktop)?.count(), 1);
            let original = fs::read(&dest)?;
            {
                let _apartment = Apartment::open()?;
                let mut path = [0u16; 1024];
                // SAFETY: load the private test link without resolving or
                // launching it. COM interfaces remain inside the apartment.
                unsafe {
                    let link: IShellLinkW =
                        CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
                    let persist: IPersistFile = link.cast()?;
                    persist.Load(&HSTRING::from(dest.as_path()), STGM_READ)?;
                    link.GetPath(&mut path, std::ptr::null_mut(), 0)?;
                }
                let end = path.iter().position(|u| *u == 0).unwrap();
                let actual = PathBuf::from(String::from_utf16(&path[..end])?);
                assert_eq!(actual.canonicalize()?, target.canonicalize()?);
            }
            let mut installed = old.clone();
            installed.shortcuts.push(launcher.clone());
            drop(change(&installed, &[])?);
            assert_eq!(fs::read(&dest)?, original);
            assert_eq!(hashes()?, 1);
            change(&installed, &[])?.commit();
            assert!(!dest.exists());
            assert_eq!(hashes()?, 0);

            change(&old, desired)?.commit();
            fs::write(&dest, b"user edit")?;
            change(&installed, desired)?.commit();
            assert_eq!(fs::read(&dest)?, b"user edit");
            change(&installed, &[])?.commit();
            assert_eq!(fs::read(&dest)?, b"user edit");
            assert_eq!(hashes()?, 0);
            // A fresh installation cannot claim the remaining user file.
            assert!(change(&old, desired).is_err());
            assert_eq!(fs::read(&dest)?, b"user edit");
            assert_eq!(hashes()?, 0);
            Ok(())
        }

        #[test]
        fn startup_link_is_opt_in_and_preserves_literal_arguments_and_user_edits() -> Result<()> {
            use Operation::*;
            use windows::Win32::{
                Foundation::{HLOCAL, LocalFree},
                System::Com::STGM_READ,
                UI::Shell::CommandLineToArgvW,
            };
            let root = tempfile::tempdir()?;
            let key = TestKey::create(root.path())?;
            let startup = root.path().join("mock startup");
            let app = root.path().join("설치 폴더");
            let target = app.join("bin/sample.exe");
            let dest = startup.join("com.example.notes.lnk");
            fs::create_dir(&startup)?;
            fs::create_dir_all(target.parent().unwrap())?;
            fs::write(&target, b"not an executable")?;
            let plain = Startup {
                executable: "bin/sample.exe".into(),
                args: vec![],
            };
            let background = Startup {
                args: [
                    "--background",
                    "한 글",
                    "",
                    "quoted \"text\"",
                    "a\tb",
                    r#"a\"b"#,
                    r"C:\My Files\",
                    "a&b",
                ]
                .map(str::to_owned)
                .into(),
                ..plain.clone()
            };
            let change = |before: Option<&Startup>, after: Option<&Startup>, op| {
                crate::integration::test_startup(
                    &app,
                    "com.example.notes",
                    before,
                    after,
                    op,
                    &startup,
                    &key.0,
                )
            };
            let hash_count =
                || -> Result<u32> { Ok(hkcu().open_subkey(&key.0)?.query_info()?.values) };
            change(None, None, Install)?.commit();
            for invalid in [
                "../sample.exe",
                "bin/file.txt",
                "unknown.exe",
                r"C:\Windows\app.exe",
            ] {
                let choice = Startup {
                    executable: invalid.into(),
                    args: vec![],
                };
                assert!(change(None, Some(&choice), Install).is_err());
            }
            drop(change(None, Some(&plain), Install)?);
            assert!(!dest.exists());
            assert_eq!(hash_count()?, 0);
            change(None, Some(&plain), Install)?.commit();
            let original = fs::read(&dest)?;
            drop(change(Some(&plain), Some(&background), Update)?);
            assert_eq!(fs::read(&dest)?, original);
            change(Some(&plain), Some(&background), Update)?.commit();
            assert_eq!(hash_count()?, 1);
            assert_eq!(fs::read_dir(&startup)?.count(), 1);
            {
                let _apartment = Apartment::open()?;
                let mut path = [0u16; 1024];
                let mut cwd = [0u16; 1024];
                let mut args = [0u16; 1024];
                // SAFETY: read only this temporary link in the current apartment.
                // No shell execution or resolution of the target is involved.
                unsafe {
                    let link: IShellLinkW =
                        CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
                    let persist: IPersistFile = link.cast()?;
                    persist.Load(&HSTRING::from(dest.as_path()), STGM_READ)?;
                    link.GetPath(&mut path, std::ptr::null_mut(), 0)?;
                    link.GetWorkingDirectory(&mut cwd)?;
                    link.GetArguments(&mut args)?;
                }
                let decode =
                    |s: &[u16]| String::from_utf16(&s[..s.iter().position(|c| *c == 0).unwrap()]);
                assert_eq!(fs::canonicalize(decode(&path)?)?, target.canonicalize()?);
                assert_eq!(
                    fs::canonicalize(decode(&cwd)?)?,
                    target.parent().unwrap().canonicalize()?
                );
                let line = HSTRING::from(format!("sample.exe {}", decode(&args)?));
                let mut count = 0;
                // SAFETY: Windows owns the returned pointer array and strings as
                // a single allocation until we free it after copying each value.
                let parsed = unsafe {
                    let argv = CommandLineToArgvW(&line, &mut count);
                    ensure!(!argv.is_null());
                    let parsed = std::slice::from_raw_parts(argv, count as usize)
                        .iter()
                        .skip(1)
                        .map(|s| s.to_string())
                        .collect::<Result<Vec<_>, _>>();
                    let _ = LocalFree(Some(HLOCAL(argv.cast())));
                    parsed?
                };
                assert_eq!(parsed, background.args);
            }
            fs::remove_file(&dest)?;
            change(Some(&background), Some(&background), Repair)?.commit();
            assert!(dest.is_file());
            drop(change(Some(&background), None, Install)?);
            assert!(dest.is_file());
            change(Some(&background), None, Install)?.commit();
            assert!(!dest.exists());
            assert_eq!(hash_count()?, 0);

            change(None, Some(&plain), Install)?.commit();
            fs::write(&dest, b"user edit")?;
            change(Some(&plain), Some(&plain), Repair)?.commit();
            assert!(change(Some(&plain), Some(&background), Update).is_err());
            change(Some(&plain), None, Uninstall)?.commit();
            assert_eq!(hash_count()?, 0);
            assert!(change(None, Some(&plain), Install).is_err());
            assert_eq!(fs::read(&dest)?, b"user edit");
            Ok(())
        }

        // Some apps republish their Start menu shortcut at launch to attach
        // toast metadata. The description, icon and missing Start-in directory
        // all change the bytes without changing the program that will run.
        fn publish_app_link(dest: &Path, target: &Path) -> Result<()> {
            // SAFETY: the caller owns the COM apartment and both paths belong
            // to a temporary test directory. The link is never executed.
            unsafe {
                let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
                link.SetPath(&HSTRING::from(target))?;
                link.SetDescription(&HSTRING::from("Notification sender"))?;
                link.SetIconLocation(&HSTRING::from(target), 0)?;
                let persist: IPersistFile = link.cast()?;
                persist.Save(&HSTRING::from(dest), true)?;
            }
            Ok(())
        }

        #[test]
        fn app_republished_shortcut_survives_maintenance_without_adoption() -> Result<()> {
            use Operation::*;
            let root = tempfile::tempdir()?;
            let key = TestKey::create(root.path())?;
            let target = root.path().join("알림 앱.exe");
            let dest = root.path().join("Example.lnk");
            fs::write(&target, b"fixture")?;
            let com = Apartment::open()?;
            let desired = Links::from([(
                "example".into(),
                Link {
                    dest: dest.clone(),
                    target: target.clone(),
                    arguments: String::new(),
                },
            )]);
            let empty = Links::new();
            let change = |before: &Links, after: &Links, op: Operation| -> Result<Undo> {
                let mut undo = Undo::default();
                update_links(&mut undo, &com, &key.0, "test", before, after, op.into())?;
                Ok(undo)
            };
            let count = || -> Result<u32> { Ok(hkcu().open_subkey(&key.0)?.query_info()?.values) };
            change(&empty, &desired, Install)?.commit();
            let original = fs::read(&dest)?;
            publish_app_link(&dest, &target)?;
            let published = fs::read(&dest)?;
            assert_ne!(published, original);
            // A later failure must undo changes to our ownership record only.
            drop(change(&desired, &desired, Update)?);
            assert_eq!(count()?, 1);
            assert_eq!(fs::read(&dest)?, published);
            for op in [Update, Repair, Reinstall, Rollback, Update] {
                change(&desired, &desired, op)?.commit();
                assert_eq!(fs::read(&dest)?, published);
                assert_eq!(count()?, 0);
            }
            change(&desired, &empty, Uninstall)?.commit();
            assert_eq!(fs::read(&dest)?, published);
            change(&empty, &desired, Install)?.commit();
            assert_eq!(count()?, 0);
            // A missing link recreated on repair is ours again.
            fs::remove_file(&dest)?;
            change(&desired, &desired, Repair)?.commit();
            assert_eq!(count()?, 1);
            change(&desired, &empty, Uninstall)?.commit();
            assert!(!dest.exists());
            Ok(())
        }

        #[test]
        fn different_launch_commands_and_startup_links_still_conflict() -> Result<()> {
            let root = tempfile::tempdir()?;
            let key = TestKey::create(root.path())?;
            let dest = root.path().join("test.lnk");
            let target = root.path().join("program.exe");
            let other = root.path().join("another/program.exe");
            fs::create_dir(other.parent().unwrap())?;
            for path in [&target, &other] {
                fs::write(path, b"same contents")?;
            }
            let com = Apartment::open()?;
            let desired = Links::from([(
                "test".into(),
                Link {
                    dest: dest.clone(),
                    target: target.clone(),
                    arguments: String::new(),
                },
            )]);
            let rejected = |mode| -> Result<()> {
                let original = fs::read(&dest)?;
                let mut undo = Undo::default();
                let error = update_links(
                    &mut undo,
                    &com,
                    &key.0,
                    "test",
                    &Links::new(),
                    &desired,
                    mode,
                )
                .unwrap_err();
                assert!(
                    matches!(error.downcast_ref::<crate::integration::Collision>(),
                    Some(crate::integration::Collision::Shortcut(path)) if path == &dest)
                );
                assert_eq!(fs::read(&dest)?, original);
                assert_eq!(hkcu().open_subkey(&key.0)?.query_info()?.values, 0);
                Ok(())
            };
            com.create(&other, "", &dest)?;
            rejected(LinkMode::Sync)?;
            com.create(&target, "--different", &dest)?;
            rejected(LinkMode::Sync)?;
            rejected(LinkMode::Desktop)?;
            publish_app_link(&dest, &target)?;
            rejected(LinkMode::Startup)?;
            // SAFETY: The COM apartment is open and all paths are private.
            // A different working directory changes how the same EXE starts.
            unsafe {
                let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
                link.SetPath(&HSTRING::from(target.as_path()))?;
                link.SetWorkingDirectory(&HSTRING::from(other.parent().unwrap()))?;
                let persist: IPersistFile = link.cast()?;
                persist.Save(&HSTRING::from(dest.as_path()), true)?;
            }
            rejected(LinkMode::Sync)?;
            Ok(())
        }

        #[test]
        fn shell_link_rollback_and_modified_file() -> Result<()> {
            let root = tempfile::tempdir()?;
            let key = TestKey::create(root.path())?;
            let target = root.path().join("대상 파일.txt");
            let dest = root.path().join("example.lnk");
            fs::write(&target, b"hello")?;
            let com = Apartment::open()?;
            let desired = Links::from([(
                "example".into(),
                Link {
                    dest: dest.clone(),
                    target,
                    arguments: String::new(),
                },
            )]);
            let empty = Links::new();
            let change = |before: &Links, after: &Links, op: Operation| -> Result<Undo> {
                let mut undo = Undo::default();
                update_links(&mut undo, &com, &key.0, "test", before, after, op.into())?;
                Ok(undo)
            };
            drop(change(&empty, &desired, Operation::Install)?);
            assert!(!dest.exists());
            assert_eq!(fs::read_dir(root.path())?.count(), 1);
            change(&empty, &desired, Operation::Install)?.commit();
            let bytes = fs::read(&dest)?;
            assert!(bytes.len() > 76);
            drop(change(&desired, &empty, Operation::Uninstall)?);
            assert_eq!(fs::read(&dest)?, bytes);
            change(&desired, &empty, Operation::Uninstall)?.commit();
            assert!(!dest.exists());
            change(&empty, &desired, Operation::Install)?.commit();
            fs::remove_file(&dest)?;
            drop(change(&desired, &desired, Operation::Repair)?);
            assert!(!dest.exists());
            change(&desired, &desired, Operation::Repair)?.commit();
            assert!(fs::read(&dest)?.len() > 76);
            fs::write(&dest, b"user edit")?;
            change(&desired, &desired, Operation::Repair)?.commit();
            assert_eq!(fs::read(&dest)?, b"user edit");
            assert!(change(&desired, &desired, Operation::Reinstall).is_err());
            change(&desired, &empty, Operation::Uninstall)?.commit();
            assert_eq!(fs::read(dest)?, b"user edit");
            assert_eq!(hkcu().open_subkey(&key.0)?.query_info()?.values, 0);
            Ok(())
        }
    }
}
