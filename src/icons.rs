//! Resolve installer icons from local inputs only. Both the EXE and MSI
//! builders consume the same complete, multi-resolution ICO file.
use crate::{
    model::{Project, Source, reject_link, relative, under},
    project::walk,
};
use anyhow::{Context, Result, bail, ensure};
use image::{
    DynamicImage, ExtendedColorType, ImageFormat, ImageReader, Limits, RgbaImage,
    codecs::ico::{IcoEncoder, IcoFrame},
    imageops::{FilterType, overlay},
};
use std::{
    fs::File,
    io::{Cursor, Read},
    path::{Path, PathBuf},
};

pub const DEFAULT: &[u8] = include_bytes!("../ui/assets/studio.ico");
const MAX_BYTES: usize = 8 * 1024 * 1024;
const MAX_FRAMES: usize = 64;

pub struct ResolvedIcon {
    pub bytes: Vec<u8>,
    pub source: String,
}

fn decode(bytes: &[u8], format: ImageFormat, limit: u32) -> Result<DynamicImage> {
    let mut reader = ImageReader::with_format(Cursor::new(bytes), format);
    let mut limits = Limits::default();
    limits.max_image_width = Some(limit);
    limits.max_image_height = Some(limit);
    limits.max_alloc = Some(128 * 1024 * 1024);
    reader.limits(limits);
    Ok(reader.decode()?)
}

fn png_to_ico(png: &[u8]) -> Result<Vec<u8>> {
    let mut image = decode(png, ImageFormat::Png, 4096)?;
    // Avoid repeatedly resampling a full-size source for each shell size.
    if image.width().max(image.height()) > 256 {
        image = image.resize(256, 256, FilterType::Lanczos3);
    }
    let mut entries = Vec::new();
    for side in [16, 24, 32, 48, 64, 128, 256] {
        let scaled = image.resize(side, side, FilterType::Lanczos3).to_rgba8();
        let mut canvas = RgbaImage::new(side, side);
        overlay(
            &mut canvas,
            &scaled,
            i64::from((side - scaled.width()) / 2),
            i64::from((side - scaled.height()) / 2),
        );
        entries.push(IcoFrame::as_png(
            &canvas,
            side,
            side,
            ExtendedColorType::Rgba8,
        )?);
    }
    let mut out = Vec::new();
    IcoEncoder::new(&mut out).encode_images(&entries)?;
    Ok(out)
}

// ICO directory entries end in a 4-byte offset. In RT_GROUP_ICON the same
// 12-byte metadata is followed by a 2-byte RT_ICON resource ID instead.
fn directory(bytes: &[u8], stride: usize) -> Result<&[u8]> {
    ensure!(
        (6..=MAX_BYTES).contains(&bytes.len()) && bytes[..4] == [0, 0, 1, 0],
        "Invalid icon directory"
    );
    let count = u16::from_le_bytes([bytes[4], bytes[5]]) as usize;
    ensure!(
        (1..=MAX_FRAMES).contains(&count),
        "Invalid icon frame count"
    );
    bytes
        .get(6..6 + count * stride)
        .context("Truncated icon directory")
}

#[derive(PartialEq)]
struct Frame<'a> {
    header: &'a [u8],
    data: &'a [u8],
}

fn frames(bytes: &[u8]) -> Result<Vec<Frame<'_>>> {
    let table = directory(bytes, 16)?;
    let mut budget = MAX_BYTES;
    let mut frames = Vec::new();
    for entry in table.as_chunks::<16>().0 {
        let length = u32::from_le_bytes(entry[8..12].try_into()?) as usize;
        let offset = u32::from_le_bytes(entry[12..16].try_into()?) as usize;
        ensure!(offset >= 6 + table.len() && length > 0, "Invalid ICO frame");
        budget = budget.checked_sub(length).context("Icon data too large")?;
        let data = bytes
            .get(offset..)
            .and_then(|b| b.get(..length))
            .context("Truncated ICO frame")?;
        frames.push(Frame {
            header: &entry[..12],
            data,
        });
    }
    Ok(frames)
}

/// Validate every image, including small frames which the shell can select
/// independently. The image crate's ICO decoder normally reads just one.
fn validate(bytes: &[u8]) -> Result<()> {
    for frame in frames(bytes)? {
        let mut single = vec![0, 0, 1, 0, 1, 0];
        single.extend_from_slice(frame.header);
        single.extend_from_slice(&22u32.to_le_bytes());
        single.extend_from_slice(frame.data);
        decode(&single, ImageFormat::Ico, 256)?;
    }
    Ok(())
}

pub fn preview(bytes: &[u8]) -> Result<Vec<u8>> {
    directory(bytes, 16)?;
    let icon = decode(bytes, ImageFormat::Ico, 256)?;
    let mut out = Cursor::new(Vec::new());
    icon.write_to(&mut out, ImageFormat::Png)?;
    Ok(out.into_inner())
}

pub fn from_file(path: &Path) -> Result<ResolvedIcon> {
    reject_link(path)?;
    ensure!(path.is_file(), "Expected an icon file");
    let mut bytes = Vec::new();
    File::open(path)?
        .take((MAX_BYTES + 1) as u64)
        .read_to_end(&mut bytes)?;
    ensure!(bytes.len() <= MAX_BYTES, "Icon exceeds 8 MiB");
    match path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase()
        .as_str()
    {
        "ico" => validate(&bytes).context("Invalid ICO")?,
        "png" => bytes = png_to_ico(&bytes).context("Invalid PNG")?,
        _ => bail!("Expected a .png or .ico file"),
    }
    let source = path
        .file_name()
        .and_then(|s| s.to_str())
        .context("Invalid icon filename")?
        .to_owned();
    Ok(ResolvedIcon { bytes, source })
}

fn key(s: &str) -> String {
    s.replace('\\', "/").to_lowercase()
}

struct Candidate {
    path: PathBuf,
    installed: String,
    priority: u8,
}

fn candidates(root: &Path, p: &Project) -> Result<Vec<Candidate>> {
    let mut paths = Vec::new();
    for module in &p.modules {
        let Source::Local { path } = &module.source else {
            continue;
        };
        let base = under(root, path)?;
        let is_file = base.is_file();
        let target = relative(&module.target, true)?;
        walk(&base, &mut |file, rel| {
            // Mirror package::write_payload, including a renamed single file.
            let dest = if is_file && !module.target.is_empty() {
                target.clone()
            } else {
                target.join(rel)
            };
            if dest
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("exe"))
            {
                paths.push(Candidate {
                    path: file.to_owned(),
                    installed: key(dest.to_str().context("Invalid executable path")?),
                    priority: if module.required {
                        0
                    } else if module.selected {
                        1
                    } else {
                        2
                    },
                });
            }
            Ok(())
        })?;
    }
    Ok(paths)
}

pub fn resolve(root: &Path, p: &Project) -> Result<ResolvedIcon> {
    if !p.icon.is_empty() {
        let mut icon = from_file(&under(root, &p.icon)?)
            .with_context(|| format!("Invalid project icon: {}", p.icon))?;
        icon.source = p.icon.replace('\\', "/");
        return Ok(icon);
    }
    let exes = candidates(root, p)?;
    let hints = std::iter::once(&p.autoupdate.executable).chain(
        ["start_menu", "desktop"].into_iter().flat_map(|location| {
            p.shortcuts
                .iter()
                .filter(move |s| s.location == location)
                .map(|s| &s.path)
        }),
    );
    let preferred = hints.filter(|name| !name.is_empty()).filter_map(|name| {
        let target = key(name);
        exes.iter().find(|e| e.installed == target)
    });
    let primary = exes.iter().map(|e| e.priority).min().and_then(|best| {
        let mut matches = exes.iter().filter(|e| e.priority == best);
        let first = matches.next()?;
        matches.next().is_none().then_some(first)
    });
    // Executables without a usable icon (including console programs) are valid
    // payloads. Only an invalid explicitly configured icon is a build error.
    let mut checked = std::collections::BTreeSet::new();
    for exe in preferred.chain(primary) {
        if !checked.insert(&exe.path) {
            continue;
        }
        let Ok(bytes) = native::extract(&exe.path) else {
            continue;
        };
        if validate(&bytes).is_err() {
            continue;
        }
        let source = exe
            .path
            .strip_prefix(root)?
            .to_str()
            .context("Invalid path")?
            .replace('\\', "/");
        return Ok(ResolvedIcon { bytes, source });
    }
    Ok(ResolvedIcon {
        bytes: DEFAULT.to_vec(),
        source: "default".into(),
    })
}

pub fn apply(exe: &Path, icon: &ResolvedIcon) -> Result<()> {
    validate(&icon.bytes)?;
    reject_link(exe)?;
    ensure!(
        crate::sign::payload_end(exe)? == exe.metadata()?.len(),
        "Cannot edit a signed executable"
    );
    native::apply(exe, &icon.bytes)
}

#[cfg(not(windows))]
mod native {
    use super::*;
    pub(super) fn extract(_: &Path) -> Result<Vec<u8>> {
        bail!("PE icon extraction requires Windows")
    }
    pub(super) fn apply(_: &Path, _: &[u8]) -> Result<()> {
        bail!("PE icon updates require Windows")
    }
}

#[cfg(windows)]
mod native {
    use super::*;
    use std::{io, os::windows::ffi::OsStrExt, ptr};
    use windows_sys::{
        Win32::{
            Foundation::{FreeLibrary, HANDLE, HMODULE, HRSRC},
            System::LibraryLoader::{
                BeginUpdateResourceW, EndUpdateResourceW, EnumResourceNamesExW, FindResourceW,
                LOAD_LIBRARY_AS_DATAFILE_EXCLUSIVE, LOAD_LIBRARY_AS_IMAGE_RESOURCE, LoadLibraryExW,
                LoadResource, LockResource, RESOURCE_ENUM_LN, RESOURCE_ENUM_VALIDATE,
                SizeofResource, UpdateResourceW,
            },
            UI::WindowsAndMessaging::{RT_GROUP_ICON, RT_ICON},
        },
        core::PCWSTR,
    };

    fn wide(path: &Path) -> Result<Vec<u16>> {
        let path = std::path::absolute(path)?;
        let mut wide: Vec<_> = path.as_os_str().encode_wide().collect();
        ensure!(!wide.contains(&0), "Invalid PE path");
        wide.push(0);
        Ok(wide)
    }

    // Equivalent to MAKEINTRESOURCEW. Windows treats low words as integer IDs.
    fn id(number: u16) -> PCWSTR {
        usize::from(number) as PCWSTR
    }

    struct Module(HMODULE);
    impl Drop for Module {
        fn drop(&mut self) {
            // SAFETY: one successful LoadLibraryExW, released once.
            unsafe { FreeLibrary(self.0) };
        }
    }

    impl Module {
        fn open(path: &Path) -> Result<Self> {
            let file = wide(path)?;
            // SAFETY: absolute, NUL-terminated path. Data/resource mapping only:
            // no entry point, DLL initialization or execution of the input file.
            let handle = unsafe {
                LoadLibraryExW(
                    file.as_ptr(),
                    ptr::null_mut(),
                    LOAD_LIBRARY_AS_DATAFILE_EXCLUSIVE | LOAD_LIBRARY_AS_IMAGE_RESOURCE,
                )
            };
            if handle.is_null() {
                return Err(io::Error::last_os_error().into());
            }
            Ok(Self(handle))
        }

        fn first_group(&self) -> Result<HRSRC> {
            unsafe extern "system" fn first(
                module: HMODULE,
                kind: PCWSTR,
                name: PCWSTR,
                out: isize,
            ) -> i32 {
                // SAFETY: the name (possibly a string) is valid only in this
                // callback. Retain the resource handle, never the name pointer.
                unsafe { *(out as *mut HRSRC) = FindResourceW(module, name, kind) };
                0
            }
            let mut group: HRSRC = ptr::null_mut();
            // SAFETY: synchronous callback with exclusive output pointer.
            // Stop at the first group, including named groups, as Explorer does.
            unsafe {
                EnumResourceNamesExW(
                    self.0,
                    RT_GROUP_ICON,
                    Some(first),
                    ptr::from_mut(&mut group) as isize,
                    RESOURCE_ENUM_LN | RESOURCE_ENUM_VALIDATE,
                    0,
                )
            };
            ensure!(!group.is_null(), "No icon group");
            Ok(group)
        }

        fn bytes(&self, resource: HRSRC) -> Result<&[u8]> {
            ensure!(!resource.is_null(), "Missing icon resource");
            // SAFETY: the resource belongs to this data-only mapping. Windows
            // owns its storage until FreeLibrary, and the slice borrows self.
            unsafe {
                let n = SizeofResource(self.0, resource) as usize;
                ensure!((1..=MAX_BYTES).contains(&n), "Invalid icon resource length");
                let loaded = LoadResource(self.0, resource);
                ensure!(!loaded.is_null(), "Cannot load icon resource");
                let data = LockResource(loaded);
                ensure!(!data.is_null(), "Cannot lock icon resource");
                Ok(std::slice::from_raw_parts(data.cast(), n))
            }
        }

        fn icon(&self, number: u16) -> HRSRC {
            // SAFETY: valid module and integer resource identifiers.
            unsafe { FindResourceW(self.0, id(number), RT_ICON) }
        }
    }

    pub(super) fn extract(path: &Path) -> Result<Vec<u8>> {
        let module = Module::open(path)?;
        let group = module.bytes(module.first_group()?)?;
        let table = directory(group, 14)?;
        let mut ico = group[..6].to_vec();
        ico.resize(6 + table.len() / 14 * 16, 0);
        for (i, item) in table.as_chunks::<14>().0.iter().enumerate() {
            let number = u16::from_le_bytes([item[12], item[13]]);
            let image = module.bytes(module.icon(number))?;
            let length = u32::from_le_bytes(item[8..12].try_into()?) as usize;
            ensure!(
                image.len() == length && ico.len() + length <= MAX_BYTES,
                "Invalid PE icon length"
            );
            let offset = ico.len() as u32;
            let index = 6 + i * 16;
            ico[index..index + 12].copy_from_slice(&item[..12]);
            ico[index + 12..index + 16].copy_from_slice(&offset.to_le_bytes());
            ico.extend_from_slice(image);
        }
        Ok(ico)
    }

    #[cfg(test)]
    pub(super) fn version_info(path: &Path) -> Result<Vec<u8>> {
        use windows_sys::Win32::UI::WindowsAndMessaging::RT_VERSION;
        let module = Module::open(path)?;
        let resource = unsafe { FindResourceW(module.0, id(1), RT_VERSION) };
        Ok(module.bytes(resource)?.to_vec())
    }

    pub(super) fn apply(exe: &Path, bytes: &[u8]) -> Result<()> {
        let entries = frames(bytes)?;
        if let Ok(old) = extract(exe)
            && frames(&old)? == entries
        {
            return Ok(());
        }
        // Reserve free IDs so any images referenced by other groups survive.
        // Drop the read mapping before opening the PE for a resource update.
        let ids: Vec<_> = {
            let module = Module::open(exe)?;
            (1..=u16::MAX)
                .filter(|n| module.icon(*n).is_null())
                .take(entries.len())
                .collect()
        };
        ensure!(ids.len() == entries.len(), "No free icon resource IDs");
        let mut group = bytes[..6].to_vec();
        for (entry, number) in entries.iter().zip(&ids) {
            group.extend_from_slice(entry.header);
            group.extend_from_slice(&number.to_le_bytes());
        }
        let name = wide(exe)?;
        // SAFETY: the caller closed the unsigned temporary stub. FALSE preserves
        // unrelated resources such as the process manifest and version info.
        let update = unsafe { BeginUpdateResourceW(name.as_ptr(), 0) };
        if update.is_null() {
            return Err(io::Error::last_os_error().into());
        }
        let result = entries
            .iter()
            .zip(ids)
            .try_for_each(|(frame, number)| write(update, RT_ICON, number, frame.data))
            .and_then(|_| write(update, RT_GROUP_ICON, 1, &group));
        // SAFETY: close the update handle exactly once, discarding on error.
        let ended = unsafe { EndUpdateResourceW(update, i32::from(result.is_err())) };
        result?;
        if ended == 0 {
            return Err(io::Error::last_os_error().into());
        }
        ensure!(
            frames(&extract(exe)?)? == entries,
            "Installer icon verification failed"
        );
        Ok(())
    }

    fn write(update: HANDLE, kind: PCWSTR, number: u16, bytes: &[u8]) -> Result<()> {
        // SAFETY: one live update transaction, integer names, language 0 as
        // configured in build.rs, data retained through EndUpdateResourceW.
        if unsafe {
            UpdateResourceW(
                update,
                kind,
                id(number),
                0,
                bytes.as_ptr().cast(),
                bytes.len() as u32,
            )
        } == 0
        {
            return Err(io::Error::last_os_error().into());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn project() -> Result<Project> {
        Ok(serde_json::from_str(crate::project::TEMPLATE)?)
    }

    #[test]
    fn local_png_and_ico_are_validated_and_previewed() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        let mut p = project()?;
        p.icon = "app.PNG".into();
        let png = root.join(&p.icon);
        RgbaImage::from_pixel(40, 20, image::Rgba([80, 51, 17, 255])).save(&png)?;
        let resolved = resolve(root, &p)?;
        assert_eq!(resolved.source, "app.PNG");
        assert_eq!(frames(&resolved.bytes)?.len(), 7);
        let preview = decode(&preview(&resolved.bytes)?, ImageFormat::Png, 256)?.to_rgba8();
        assert_eq!(preview.dimensions(), (256, 256));
        assert_eq!(preview.get_pixel(0, 0)[3], 0);
        assert_eq!(preview.get_pixel(128, 128)[3], 255);
        p.icon = "app.ico".into();
        let icon = root.join(&p.icon);
        fs::write(&icon, DEFAULT)?;
        assert_eq!(resolve(root, &p)?.bytes, DEFAULT);
        let mut corrupt = DEFAULT.to_vec();
        corrupt[18..22].copy_from_slice(&u32::MAX.to_le_bytes());
        fs::write(&icon, corrupt)?;
        assert!(resolve(root, &p).is_err());
        fs::write(&icon, b"not an icon")?;
        assert!(resolve(root, &p).is_err());
        p.icon = "../app.ico".into();
        assert!(resolve(root, &p).is_err());
        Ok(())
    }

    #[test]
    fn missing_and_ambiguous_executable_icons_use_the_default() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        let p = project()?;
        let payload = root.join("payload");
        fs::create_dir(&payload)?;
        fs::write(payload.join("app.exe"), "not a PE")?;
        assert_eq!(resolve(root, &p)?.source, "default");
        fs::write(payload.join("helper.exe"), "stub")?;
        assert_eq!(resolve(root, &p)?.bytes, DEFAULT);
        Ok(())
    }

    #[cfg(windows)]
    #[test]
    fn windows_resources_roundtrip_and_follow_installed_paths() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        let payload = root.join("payload");
        fs::create_dir(&payload)?;
        let stub = payload.join("설치 앱.exe");
        fs::copy(std::env::current_exe()?, &stub)?;
        assert_eq!(preview(&native::extract(&stub)?)?, preview(DEFAULT)?);
        let version = native::version_info(&stub)?;
        let icon = root.join("new.ico");
        RgbaImage::from_pixel(32, 32, image::Rgba([3, 90, 7, 255])).save(&icon)?;
        let custom = from_file(&icon)?;
        apply(&stub, &custom)?;
        assert_eq!(native::extract(&stub)?, custom.bytes);
        assert_eq!(native::version_info(&stub)?, version);
        let mut p = project()?;
        p.modules[0].target = "bin".into();
        assert_eq!(resolve(root, &p)?.source, "payload/설치 앱.exe");
        fs::write(payload.join("helper.exe"), "stub")?;
        assert_eq!(resolve(root, &p)?.source, "default");
        p.shortcuts.push(crate::model::Shortcut {
            name: "App".into(),
            path: "BIN\\설치 앱.EXE".into(),
            location: "start_menu".into(),
        });
        assert_eq!(resolve(root, &p)?.bytes, custom.bytes);
        p.autoupdate.executable = "bin/helper.exe".into();
        // The named entry lacks an icon, so the EXE shortcut still wins.
        assert_eq!(resolve(root, &p)?.bytes, custom.bytes);
        p.modules[0].source = Source::Local {
            path: "payload/설치 앱.exe".into(),
        };
        p.modules[0].target = "renamed.exe".into();
        let mut helper = p.modules[0].clone();
        helper.id = "helper".into();
        helper.source = Source::Local {
            path: "payload/helper.exe".into(),
        };
        helper.target = "alt.exe".into();
        p.modules.push(helper);
        p.shortcuts[0].path = "alt.exe".into();
        p.autoupdate.executable = "renamed.exe".into();
        assert_eq!(resolve(root, &p)?.bytes, custom.bytes);
        p.icon = "manual.ico".into();
        fs::write(root.join(&p.icon), DEFAULT)?;
        assert_eq!(resolve(root, &p)?.source, "manual.ico");
        Ok(())
    }
}
