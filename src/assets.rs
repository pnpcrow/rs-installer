//! Authoring inputs are confined to the project. Only normalized PNG previews
//! enter the WebView, never a caller-supplied URL or raw image metadata.
use crate::{
    icons,
    model::{self, Project},
};
use anyhow::{Context, Result, ensure};
use image::{
    ImageEncoder, ImageFormat, ImageReader, Limits,
    codecs::png::{CompressionType, FilterType, PngEncoder},
};
use std::{
    fs,
    io::{Cursor, Read},
    path::Path,
};

pub const MAX_BYTES: u64 = 12 * 1024 * 1024;
pub const BACKGROUND: &str = "visuals/background.png";
pub const ICON: &str = "visuals/icon.png";

/// Limit both encoded size and decoded dimensions, including for small,
/// highly compressed inputs. No animation, EXIF, or scripts enter the UI.
fn background_at(path: &Path) -> Result<Vec<u8>> {
    model::reject_link(path)?;
    let input = fs::File::open(path).context("Cannot open background image")?;
    ensure!(
        input.metadata()?.is_file() && input.metadata()?.len() <= MAX_BYTES,
        "Background image must be a file up to 12 MiB"
    );
    let mut data = Vec::new();
    input.take(MAX_BYTES + 1).read_to_end(&mut data)?;
    ensure!(data.len() as u64 <= MAX_BYTES, "Background image too large");
    let format = ImageFormat::from_path(path)?;
    ensure!(
        matches!(
            format,
            ImageFormat::Png | ImageFormat::Jpeg | ImageFormat::WebP
        ) && image::guess_format(&data)? == format,
        "Expected a PNG, JPEG or WebP background matching its extension"
    );
    let (w, h) = ImageReader::with_format(Cursor::new(&data), format).into_dimensions()?;
    ensure!(
        w > 0 && h > 0 && w <= 8192 && h <= 8192 && u64::from(w) * u64::from(h) <= 24_000_000,
        "Background exceeds 8192 pixels per side or 24 megapixels"
    );
    let mut reader = ImageReader::with_format(Cursor::new(&data), format);
    let mut limits = Limits::default();
    limits.max_image_width = Some(8192);
    limits.max_image_height = Some(8192);
    limits.max_alloc = Some(160 * 1024 * 1024);
    reader.limits(limits);
    let mut image = reader.decode().context("Invalid background image")?;
    if w > 1920 || h > 1200 {
        image = image.resize(1920, 1200, image::imageops::FilterType::Triangle);
    }
    let rgba = image.into_rgba8();
    let mut bytes = Vec::new();
    PngEncoder::new_with_quality(&mut bytes, CompressionType::Fast, FilterType::Adaptive)
        .write_image(
            &rgba,
            rgba.width(),
            rgba.height(),
            image::ExtendedColorType::Rgba8,
        )?;
    ensure!(
        bytes.len() as u64 <= MAX_BYTES,
        "Background preview too large"
    );
    Ok(bytes)
}

pub fn background(root: &Path, project: &Project) -> Result<Option<Vec<u8>>> {
    if project.theme.backdrop != "image" {
        return Ok(None);
    }
    let path = model::under(root, &project.theme.background_image)?;
    background_at(&path)
        .map(Some)
        .context("설치 배경 이미지를 확인하세요.")
}

pub fn validate(root: &Path, p: &Project) -> Result<()> {
    if !p.icon.is_empty() {
        icons::from_file(&model::under(root, &p.icon)?)?;
    }
    if p.package_format == model::PackageFormat::Exe {
        background(root, p)?;
    }
    Ok(())
}

#[cfg(windows)]
pub fn data_url(bytes: &[u8]) -> String {
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    format!("data:image/png;base64,{}", STANDARD.encode(bytes))
}

/// Only called after the user picked this exact file in the native dialog.
/// External files are copied into assets/ with a content-based name. Never
/// overwrite existing files or persist absolute paths in the manifest.
#[cfg(windows)]
pub fn import(root: &Path, path: &Path, kind: &str) -> Result<(String, String)> {
    use sha2::{Digest, Sha256};
    use std::io::Write;
    model::reject_link(path)?;
    let ext = path
        .extension()
        .and_then(|s| s.to_str())
        .context("Missing file extension")?
        .to_ascii_lowercase();
    let icon = kind == "icon";
    ensure!(
        if icon {
            matches!(ext.as_str(), "ico" | "png")
        } else {
            kind == "background" && matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "webp")
        },
        "Unsupported file type"
    );
    let preview = |p: &Path| -> Result<Vec<u8>> {
        if icon {
            icons::preview(&icons::from_file(p)?.bytes)
        } else {
            background_at(p)
        }
    };
    if let Ok(rel) = path.strip_prefix(root) {
        let name = rel
            .to_str()
            .context("invalid asset path")?
            .replace('\\', "/");
        let src = model::under(root, &name)?;
        return Ok((name, data_url(&preview(&src)?)));
    }
    let mut data = Vec::new();
    let file = fs::File::open(path)?;
    ensure!(file.metadata()?.is_file(), "Expected an image file");
    file.take(MAX_BYTES + 1).read_to_end(&mut data)?;
    ensure!(
        data.len() as u64 <= MAX_BYTES,
        "Selected image exceeds 12 MiB"
    );
    let hash = hex::encode(Sha256::digest(&data));
    let name = format!("assets/{kind}-{hash}.{ext}");
    let dir = model::under(root, "assets")?;
    fs::create_dir_all(&dir)?;
    let dest = model::under(root, &name)?;
    if dest.try_exists()? {
        ensure!(
            crate::package::digest(&dest)? == hash,
            "Existing asset has changed"
        );
        return Ok((name, data_url(&preview(&dest)?)));
    }
    let mut tmp = tempfile::Builder::new()
        .prefix(".import-")
        .suffix(&format!(".{ext}"))
        .tempfile_in(&dir)?;
    tmp.write_all(&data)?;
    tmp.flush()?;
    let png = preview(tmp.path())?;
    tmp.persist_noclobber(dest)?;
    Ok((name, data_url(&png)))
}

#[cfg(all(windows, test))]
mod tests {
    use super::*;
    use image::{ImageFormat, RgbaImage};

    #[test]
    fn external_art_is_portable_and_existing_files_are_not_overwritten() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path().join("포스터");
        fs::create_dir(&root)?;
        let png = temp.path().join("로고.png");
        fs::write(&png, include_bytes!("../artwork/studio.png"))?;
        let (name, preview) = import(&root, &png, "icon")?;
        assert!(name.starts_with("assets/icon-") && preview.starts_with("data:image/png;base64,"));
        let dest = root.join(&name);
        assert_eq!(fs::read(&dest)?, fs::read(&png)?);
        assert_eq!(import(&root, &png, "icon")?.0, name);
        assert_eq!(import(&root, &dest, "icon")?.0, name);
        fs::write(&dest, b"user change")?;
        assert!(import(&root, &png, "icon").is_err());
        assert_eq!(fs::read(&dest)?, b"user change");
        fs::write(&png, b"invalid")?;
        assert!(import(&root, &png, "background").is_err());
        assert_eq!(fs::read_dir(root.join("assets"))?.count(), 1);
        Ok(())
    }

    #[test]
    fn backgrounds_are_bounded_png_and_independent_of_source() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path().join("project");
        fs::create_dir(&root)?;
        let source = temp.path().join("scene.webp");
        RgbaImage::new(2048, 128).save_with_format(&source, ImageFormat::WebP)?;
        let (name, _) = import(&root, &source, "background")?;
        fs::remove_file(source)?;
        let mut project: Project = serde_json::from_str(crate::project::TEMPLATE)?;
        project.theme.background_image = name;
        assert!(background(&root, &project)?.is_none());
        project.theme.backdrop = "image".into();
        let bytes = background(&root, &project)?.unwrap();
        let decoded = image::load_from_memory_with_format(&bytes, ImageFormat::Png)?;
        assert_eq!((decoded.width(), decoded.height()), (1920, 120));
        let fake = root.join("fake.jpg");
        fs::write(&fake, bytes)?;
        assert!(background_at(&fake).is_err());
        Ok(())
    }
}
