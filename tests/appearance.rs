//! Verify the packaged wizard and PE resources without running either installer.
#![cfg(windows)]

use anyhow::{Context, Result, ensure};
use image::{ImageFormat, Rgba, RgbaImage};
use serde_json::{Value, json};
use std::{
    fs::{self, File},
    io::{Read, Seek, SeekFrom, Write},
    os::windows::ffi::OsStrExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};
use windows_sys::Win32::{
    Foundation::{FreeLibrary, HMODULE},
    System::LibraryLoader::{
        FindResourceW, LOAD_LIBRARY_AS_DATAFILE_EXCLUSIVE, LOAD_LIBRARY_AS_IMAGE_RESOURCE,
        LoadLibraryExW, LoadResource, LockResource, SizeofResource,
    },
    UI::WindowsAndMessaging::{RT_GROUP_ICON, RT_ICON},
};
use zip::ZipArchive;

const COLOR: Rgba<u8> = Rgba([29, 164, 202, 255]);

fn cli(action: &str, path: &Path, patch: Option<Value>, success: bool) -> Result<Value> {
    let mut child = Command::new(env!("CARGO_BIN_EXE_rsi"))
        .env_remove("RSI_SIGN_THUMBPRINT")
        .env_remove("RSI_TIMESTAMP_URL")
        .args(["--json", action])
        .arg(path)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    if let Some(data) = patch {
        serde_json::to_writer(child.stdin.take().unwrap(), &data)?;
    }
    let output = child.wait_with_output()?;
    ensure!(
        output.status.success() == success,
        "unexpected {action} result: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    Ok(serde_json::from_slice(if success {
        &output.stdout
    } else {
        &output.stderr
    })?)
}

// Use the OS resource loader directly, independent of the project's ICO reader.
struct Resources(HMODULE);
impl Drop for Resources {
    fn drop(&mut self) {
        // SAFETY: the sole owner of the data-only module releases it once.
        unsafe {
            FreeLibrary(self.0);
        }
    }
}

impl Resources {
    fn open(path: &Path) -> Result<Self> {
        let name: Vec<_> = path.as_os_str().encode_wide().chain([0]).collect();
        // SAFETY: the path is terminated and these flags only map resource data.
        let module = unsafe {
            LoadLibraryExW(
                name.as_ptr(),
                std::ptr::null_mut(),
                LOAD_LIBRARY_AS_DATAFILE_EXCLUSIVE | LOAD_LIBRARY_AS_IMAGE_RESOURCE,
            )
        };
        ensure!(!module.is_null(), "cannot read setup resources");
        Ok(Self(module))
    }

    fn read(&self, id: u16, kind: *const u16) -> Result<&[u8]> {
        // SAFETY: kind is RT_ICON or RT_GROUP_ICON, id uses MAKEINTRESOURCEW
        // encoding, and the borrowed slice cannot outlive the loaded module.
        unsafe {
            let resource = FindResourceW(self.0, usize::from(id) as *const u16, kind);
            ensure!(!resource.is_null(), "missing setup icon resource");
            let size = SizeofResource(self.0, resource) as usize;
            let handle = LoadResource(self.0, resource);
            ensure!(size > 0 && !handle.is_null(), "empty setup icon resource");
            let data = LockResource(handle);
            ensure!(!data.is_null(), "cannot map setup icon");
            Ok(std::slice::from_raw_parts(data.cast::<u8>(), size))
        }
    }
}

fn check_icon(png: &[u8]) -> Result<()> {
    let image = image::load_from_memory_with_format(png, ImageFormat::Png)?.into_rgba8();
    assert_eq!(
        *image.get_pixel(image.width() / 2, image.height() / 2),
        COLOR
    );
    Ok(())
}

fn check_exe_icon(path: &Path) -> Result<()> {
    let module = Resources::open(path)?;
    let group = module.read(1, RT_GROUP_ICON)?;
    ensure!(group.len() >= 6 && group[..4] == [0, 0, 1, 0]);
    let count = u16::from_le_bytes([group[4], group[5]]) as usize;
    ensure!(count > 1 && group.len() == 6 + 14 * count);
    for frame in group[6..].as_chunks::<14>().0 {
        let id = u16::from_le_bytes([frame[12], frame[13]]);
        check_icon(module.read(id, RT_ICON)?)?;
    }
    Ok(())
}

fn build_and_inspect(root: &Path, source: &str, background: &str) -> Result<PathBuf> {
    let built = cli("build", root, None, true)?;
    assert_eq!(built["icon"], source);
    let path = PathBuf::from(built["output"].as_str().context("missing installer path")?);
    let verified = cli("verify", &path, None, true)?;
    assert_eq!(verified["sha256"], built["sha256"]);
    let signer = verified["signature"]["certificate_sha256"]
        .as_str()
        .context("missing certificate")?;
    assert_eq!(signer.len(), 64);
    assert_eq!(built["signature"]["certificate_sha256"], signer);
    check_exe_icon(&path)?;

    let mut zip = ZipArchive::new(File::open(&path)?)?;
    let config: Value = serde_json::from_reader(zip.by_name("project.json")?)?;
    assert_eq!(config["project"], verified["project"]);
    let theme = &config["project"]["theme"];
    assert_eq!(theme["layout"], "poster");
    assert_eq!(theme["chromeless"], true);
    assert_eq!(theme["backdrop"], "image");
    assert_eq!(theme["background_image"], background);
    let private_folder = root.file_name().unwrap().to_string_lossy();
    ensure!(
        !config.to_string().contains(private_folder.as_ref()),
        "absolute authoring path leaked"
    );
    let mut names: Vec<_> = zip.file_names().collect();
    names.sort_unstable();
    let mut expected = vec![
        "files/core/README.txt",
        "project.json",
        "visuals/background.png",
        "visuals/icon.png",
    ];
    if source.ends_with(".exe") {
        expected.insert(1, "files/core/program.exe");
        assert_eq!(config["project"]["icon"], "");
    } else {
        assert_eq!(config["project"]["icon"], source);
    }
    assert_eq!(names, expected);
    let mut icon = Vec::new();
    zip.by_name("visuals/icon.png")?.read_to_end(&mut icon)?;
    check_icon(&icon)?;
    let mut png = Vec::new();
    zip.by_name("visuals/background.png")?
        .read_to_end(&mut png)?;
    let embedded = image::load_from_memory_with_format(&png, ImageFormat::Png)?.into_rgba8();
    ensure!(
        embedded == image::open(root.join(background))?.into_rgba8(),
        "wrong background pixels"
    );
    Ok(path)
}

#[test]
fn signed_setup_embeds_appearance_and_inherits_local_program_icon() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    cli("init", root, None, true)?;
    let assets = root.join("assets");
    fs::create_dir(&assets)?;
    fs::write(
        assets.join("welcome.png"),
        include_bytes!("../artwork/studio.png"),
    )?;
    RgbaImage::from_pixel(64, 64, COLOR).save(assets.join("brand.png"))?;
    fs::write(assets.join("invalid.png"), b"not a PNG")?;
    let patch = json!({
        "icon":"assets/brand.png",
        "theme":{"layout":"poster","chromeless":true,"backdrop":"image",
            "background_image":"assets/welcome.png","image_fit":"cover","content_position":"left"}
    });
    cli("apply", root, Some(patch), true)?;
    let manifest = fs::read(root.join("installer.json"))?;
    for bad in [
        json!({"icon":"../outside.png"}),
        json!({"icon":"assets/invalid.png"}),
        json!({"theme":{"background_image":assets.join("welcome.png")}}),
        json!({"theme":{"background_image":"../outside.jpg"}}),
        json!({"theme":{"background_image":"assets/invalid.png"}}),
    ] {
        cli("apply", root, Some(bad), false)?;
        ensure!(
            fs::read(root.join("installer.json"))? == manifest,
            "invalid edit changed project"
        );
    }
    let first = build_and_inspect(root, "assets/brand.png", "assets/welcome.png")?;
    let damaged = root.join("changed.exe");
    fs::copy(&first, &damaged)?;
    let mut zip = ZipArchive::new(File::open(&first)?)?;
    for asset in ["visuals/icon.png", "visuals/background.png"] {
        let offset = zip.by_name(asset)?.data_start();
        let flip = || -> Result<()> {
            let mut file = File::options().read(true).write(true).open(&damaged)?;
            let mut byte = [0];
            file.seek(SeekFrom::Start(offset))?;
            file.read_exact(&mut byte)?;
            file.seek(SeekFrom::Start(offset))?;
            file.write_all(&[byte[0] ^ 1])?;
            Ok(())
        };
        flip()?;
        let error = cli("verify", &damaged, None, false)?;
        ensure!(
            error["error"]
                .as_str()
                .unwrap()
                .contains("Authenticode verification failed")
        );
        flip()?;
    }
    drop(zip);

    // Reuse the first signed installer as a local PE resource donor, never run it.
    fs::rename(first, root.join("payload/program.exe"))?;
    image::open(assets.join("welcome.png"))?
        .into_rgb8()
        .save(assets.join("welcome.jpg"))?;
    cli(
        "apply",
        root,
        Some(json!({"icon":"","theme":{"background_image":"assets/welcome.jpg"}})),
        true,
    )?;
    fs::remove_file(assets.join("brand.png"))?;
    build_and_inspect(root, "payload/program.exe", "assets/welcome.jpg")?;
    Ok(())
}
