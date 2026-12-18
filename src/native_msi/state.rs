//! Query Windows Installer without triggering repair, advertising or elevation.
use crate::{
    engine::{self, Detection},
    model::Project,
};
use anyhow::Result;
use std::path::PathBuf;

pub(super) struct Installed {
    pub code: String,
    pub version: String,
    pub modules: Vec<String>,
    pub cached: PathBuf,
    pub package_name: String,
    pub directory: Option<PathBuf>,
}

pub(super) fn describe(project: &Project, installed: Option<&Installed>) -> Result<Detection> {
    let version = installed.map(|v| v.version.clone());
    let modules = installed.map(|v| v.modules.clone()).unwrap_or_default();
    engine::detection(project, version, modules)
}

pub fn detect(project: &Project) -> Result<Detection> {
    describe(project, lookup(project)?.as_ref())
}

#[cfg(not(windows))]
pub(super) fn selected(_: &str, _: &str) -> Result<Option<bool>> {
    anyhow::bail!("Windows Installer is required")
}

#[cfg(windows)]
pub(super) fn selected(product: &str, feature: &str) -> Result<Option<bool>> {
    use windows_sys::Win32::System::ApplicationInstallationAndServicing::{
        INSTALLSTATE_ABSENT, INSTALLSTATE_LOCAL, INSTALLSTATE_UNKNOWN, MsiQueryFeatureStateW,
    };
    let product = product.encode_utf16().chain([0]).collect::<Vec<_>>();
    let id = feature.encode_utf16().chain([0]).collect::<Vec<_>>();
    // SAFETY: both identifiers are terminated and remain live through the query.
    match unsafe { MsiQueryFeatureStateW(product.as_ptr(), id.as_ptr()) } {
        INSTALLSTATE_LOCAL => Ok(Some(true)),
        INSTALLSTATE_ABSENT => Ok(Some(false)),
        INSTALLSTATE_UNKNOWN => Ok(None),
        state => anyhow::bail!("cannot determine MSI feature state for {feature} ({state})"),
    }
}

#[cfg(not(windows))]
pub(super) fn lookup(_: &Project) -> Result<Option<Installed>> {
    anyhow::bail!("Windows Installer is required")
}

#[cfg(windows)]
pub(super) fn lookup(p: &Project) -> Result<Option<Installed>> {
    use super::{family, guid, tables::feature, version_product};
    use crate::model::Scope;
    use anyhow::{Context, ensure};
    use windows_sys::Win32::{
        Foundation::ERROR_NO_MORE_ITEMS,
        System::ApplicationInstallationAndServicing::{
            INSTALLPROPERTY_ASSIGNMENTTYPE, INSTALLPROPERTY_INSTALLLOCATION,
            INSTALLPROPERTY_LOCALPACKAGE, INSTALLPROPERTY_PACKAGENAME,
            INSTALLPROPERTY_VERSIONSTRING, INSTALLSTATE_DEFAULT, MsiEnumRelatedProductsW,
            MsiGetProductInfoW, MsiQueryProductStateW,
        },
    };

    let wide = |s: String| s.encode_utf16().chain([0]).collect::<Vec<_>>();
    let upgrade = wide(guid(family(p)));
    // Product codes are exactly 38 UTF-16 characters plus a terminator.
    let related = |index: u32| -> Result<Option<[u16; 39]>> {
        let mut code = [0; 39];
        // SAFETY: upgrade is terminated and code is a full GUID buffer.
        let result =
            unsafe { MsiEnumRelatedProductsW(upgrade.as_ptr(), 0, index, code.as_mut_ptr()) };
        if result == ERROR_NO_MORE_ITEMS {
            return Ok(None);
        }
        ensure!(
            result == 0 && code[38] == 0,
            "cannot enumerate related MSI products ({result})"
        );
        Ok(Some(code))
    };
    let Some(code) = related(0)? else {
        return Ok(None);
    };
    ensure!(
        related(1)?.is_none(),
        "multiple related MSI products are registered"
    );
    // SAFETY: code is a NUL-terminated GUID from MsiEnumRelatedProductsW.
    let state = unsafe { MsiQueryProductStateW(code.as_ptr()) };
    ensure!(
        state == INSTALLSTATE_DEFAULT,
        "related MSI is not fully installed ({state})"
    );
    let property = |name: *const u16| -> Result<String> {
        let mut value = [0u16; 32768];
        let mut len = value.len() as u32;
        // SAFETY: all names below are static MSI constants. len is the buffer size in WCHARs.
        let result =
            unsafe { MsiGetProductInfoW(code.as_ptr(), name, value.as_mut_ptr(), &mut len) };
        ensure!(
            result == 0 && len > 0 && (len as usize) < value.len(),
            "cannot read installed MSI information ({result})"
        );
        String::from_utf16(&value[..len as usize]).context("invalid installed MSI information")
    };
    let version = property(INSTALLPROPERTY_VERSIONSTRING)?;
    let expected = guid(version_product(p, &version));
    ensure!(
        String::from_utf16(&code[..38])?.eq_ignore_ascii_case(&expected),
        "unexpected related MSI ProductCode"
    );
    let scope = if p.scope == Scope::Machine { "1" } else { "0" };
    ensure!(
        property(INSTALLPROPERTY_ASSIGNMENTTYPE)? == scope,
        "installed MSI scope mismatch"
    );
    let cached = PathBuf::from(property(INSTALLPROPERTY_LOCALPACKAGE)?);
    let package_name = property(INSTALLPROPERTY_PACKAGENAME)?;
    // Older packages did not publish ARPINSTALLLOCATION.
    let directory = property(INSTALLPROPERTY_INSTALLLOCATION)
        .ok()
        .map(PathBuf::from);
    if let Some(dir) = &directory {
        use std::path::{Component, Prefix};
        ensure!(
            dir.is_absolute()
                && dir.file_name().is_some()
                && matches!(dir.components().next(), Some(Component::Prefix(p)) if matches!(p.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_)))
                && !dir.components().any(|p| p == Component::ParentDir)
                && !dir.to_string_lossy().contains(['\0', '"']),
            "Invalid MSI installation location"
        );
    }
    let mut modules = Vec::new();
    for module in &p.modules {
        match selected(&expected, &feature(&module.id))? {
            Some(true) => modules.push(module.id.clone()),
            Some(false) => {}
            // New features have no previous selection to carry over.
            None if version != p.app.version => {}
            None => anyhow::bail!("unknown installed feature for {}", module.id),
        }
    }
    Ok(Some(Installed {
        code: expected,
        version,
        modules,
        cached,
        package_name,
        directory,
    }))
}
