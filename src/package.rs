use crate::{
    assets, icons,
    model::{Module, Source, reject_link, relative, under},
    project::{SourceProject, walk},
    sign,
};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io::{self, Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
};
use zip::{ZipArchive, ZipWriter, write::SimpleFileOptions};

const MAGIC: [u8; 8] = *b"RSIPKG01";
pub fn digest(path: &Path) -> Result<String> {
    let mut h = Sha256::new();
    io::copy(&mut File::open(path)?, &mut h)?;
    Ok(hex::encode(h.finalize()))
}

// Never expose the unsigned certificate table to the ZIP parser.
struct Payload {
    file: File,
    end: u64,
}
impl Seek for Payload {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        match pos {
            SeekFrom::End(n) => self.file.seek(SeekFrom::Start(
                self.end
                    .checked_add_signed(n)
                    .ok_or(io::ErrorKind::InvalidInput)?,
            )),
            other => self.file.seek(other),
        }
    }
}
impl Read for Payload {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let remaining = self.end.saturating_sub(self.file.stream_position()?);
        let n = buf.len().min(remaining as usize);
        self.file.read(&mut buf[..n])
    }
}

pub struct Bundle {
    pub source: SourceProject,
    pub signature: Value,
    pub exe: PathBuf,
    pub legacy: bool,
    zip: ZipArchive<Payload>,
}

fn pe_subsystem(file: &mut File) -> Result<u64> {
    file.seek(SeekFrom::Start(0x3c))?;
    let mut buf = [0; 4];
    file.read_exact(&mut buf)?;
    Ok(u32::from_le_bytes(buf) as u64 + 24 + 68)
}
pub fn is_setup(path: &Path) -> Result<bool> {
    if !cfg!(windows) {
        return Ok(false);
    }
    let mut file = File::open(path)?;
    let offset = pe_subsystem(&mut file)?;
    file.seek(SeekFrom::Start(offset))?;
    let mut subsystem = [0; 2];
    file.read_exact(&mut subsystem)?;
    Ok(u16::from_le_bytes(subsystem) == 2)
}

impl Bundle {
    /// Read artwork only when rendering a verified wizard. These entries
    /// are separate from the files/ tree and never become installed files.
    #[cfg(windows)]
    pub fn artwork(&mut self, name: &str) -> Result<Option<String>> {
        let input = match self.zip.by_name(name) {
            Ok(input) => input,
            Err(zip::result::ZipError::FileNotFound) => return Ok(None),
            Err(e) => return Err(e.into()),
        };
        let mut bytes = Vec::new();
        input.take(assets::MAX_BYTES + 1).read_to_end(&mut bytes)?;
        ensure!(
            bytes.len() as u64 <= assets::MAX_BYTES && bytes.starts_with(b"\x89PNG\r\n\x1a\n"),
            "Invalid installer artwork"
        );
        Ok(Some(assets::data_url(&bytes)))
    }

    pub fn open(exe: &Path) -> Result<Self> {
        let exe = std::path::absolute(exe)?;
        let mut options = File::options();
        options.read(true);
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            options.share_mode(1);
        }
        let mut file = options.open(&exe)?;
        let signature = sign::verify(&exe)?;
        let end = sign::payload_end(&exe)?;
        ensure!(end >= 16, "missing package");
        file.seek(SeekFrom::Start(end - 16))?;
        let mut buf = [0; 8];
        file.read_exact(&mut buf)?;
        let zip_end = u64::from_le_bytes(buf);
        file.read_exact(&mut buf)?;
        ensure!(
            buf == MAGIC && (16..=23).contains(&end.saturating_sub(zip_end)),
            "invalid package footer"
        );
        let mut zip = ZipArchive::new(Payload { file, end: zip_end })?;
        let mut config = Vec::new();
        zip.by_name("project.json")?
            .take(16 * 1024 * 1024 + 1)
            .read_to_end(&mut config)?;
        ensure!(
            config.len() <= 16 * 1024 * 1024,
            "package metadata too large"
        );
        let source: SourceProject = serde_json::from_slice(&config)?;
        let legacy = !serde_json::from_slice::<Value>(&config)?["project"]["settings"].is_object();
        ensure!(
            source.project.package_format == crate::model::PackageFormat::Exe,
            "expected an EXE project"
        );
        source.validate(None)?;
        Ok(Self {
            source,
            signature,
            exe,
            legacy,
            zip,
        })
    }
    pub fn extract(
        &mut self,
        m: &Module,
        stage: &Path,
        report: &mut dyn FnMut(u8, &str) -> Result<()>,
    ) -> Result<Vec<String>> {
        let prefix = format!("files/{}/", m.id);
        let indices: Vec<_> = self
            .zip
            .file_names()
            .filter(|s| s.starts_with(&prefix))
            .map(str::to_owned)
            .collect();
        ensure!(!indices.is_empty(), "empty local module {}", m.id);
        for (i, name) in indices.iter().enumerate() {
            report((i * 100 / indices.len()) as u8, &m.name)?;
            let mut input = self.zip.by_name(name)?;
            let rel = relative(&name[prefix.len()..], false)?;
            let mut out = new_file(stage, &rel)?;
            io::copy(&mut input, &mut out)?;
        }
        Ok(indices
            .into_iter()
            .map(|name| name[prefix.len()..].to_string())
            .collect())
    }
}

pub fn new_file(stage: &Path, rel: &Path) -> Result<File> {
    let path = stage.join(rel);
    fs::create_dir_all(path.parent().context("invalid stage")?)?;
    File::create_new(&path).with_context(|| format!("파일 충돌 또는 쓰기 실패: {}", rel.display()))
}

fn write_payload(
    file: &mut File,
    root: &Path,
    src: &SourceProject,
    icon: &icons::ResolvedIcon,
) -> Result<()> {
    // Make double-clicking a generated installer open the wizard without a console.
    let offset = pe_subsystem(file)?;
    file.seek(SeekFrom::Start(offset))?;
    file.write_all(&2u16.to_le_bytes())?;
    file.seek(SeekFrom::End(0))?;
    let mut zip = ZipWriter::new(file);
    let options = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    zip.start_file("project.json", options)?;
    serde_json::to_writer(&mut zip, src)?;
    let artwork = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    zip.start_file(assets::ICON, artwork)?;
    zip.write_all(&icons::preview(&icon.bytes)?)?;
    if let Some(background) = assets::background(root, &src.project)? {
        zip.start_file(assets::BACKGROUND, artwork)?;
        zip.write_all(&background)?;
    }
    for m in &src.project.modules {
        if let Source::Local { path } = &m.source {
            let base = under(root, path)?;
            let target = relative(&m.target, true)?;
            let mut count = 0;
            walk(&base, &mut |path, rel| {
                let dest = if base.is_file() && !m.target.is_empty() {
                    target.clone()
                } else {
                    target.join(rel)
                };
                let name = dest.to_str().context("invalid Unicode")?.replace('\\', "/");
                zip.start_file(format!("files/{}/{name}", m.id), options)?;
                io::copy(&mut File::open(path)?, &mut zip)?;
                count += 1;
                Ok(())
            })?;
            ensure!(count != 0, "empty local module: {}", m.id);
        }
    }
    let file = zip.finish()?;
    let end = file.stream_position()?;
    ensure!(
        end < 4_000_000_000,
        "PE exceeds signing limit, use OTA modules"
    );
    file.write_all(&[0; 7][..((8 - end % 8) % 8) as usize])?;
    file.write_all(&end.to_le_bytes())?;
    file.write_all(&MAGIC)?;
    file.sync_all()?;
    Ok(())
}

pub fn build(
    root: &Path,
    src: &SourceProject,
    policy: impl FnOnce(&Value) -> Result<()>,
) -> Result<Value> {
    src.validate(Some(root))?;
    if src.project.package_format == crate::model::PackageFormat::Msi {
        return crate::native_msi::build(root, &src.project, policy);
    }
    let dist = root.join("dist");
    fs::create_dir_all(&dist)?;
    reject_link(&dist)?;
    let app = &src.project.app;
    let icon = icons::resolve(root, &src.project)?;
    let out = dist.join(format!("{}-{}-setup.exe", app.id, app.version));
    let mut tmp = tempfile::Builder::new()
        .prefix("rsi-")
        .suffix(".exe")
        .tempfile_in(&dist)?;
    let stub = std::env::current_exe()?;
    ensure!(
        !is_setup(&stub)? && sign::payload_end(&stub)? == stub.metadata()?.len(),
        "use an unsigned rsi launcher to build"
    );
    io::copy(&mut File::open(stub)?, tmp.as_file_mut())?;
    let tmp = tmp.into_temp_path();
    // Resource updates must precede both the ZIP overlay and Authenticode.
    if icon.bytes != icons::DEFAULT {
        icons::apply(&tmp, &icon)?;
    }
    {
        let mut file = File::options().read(true).write(true).open(&tmp)?;
        write_payload(&mut file, root, src, &icon)?;
    }
    sign::sign(root, &tmp)?;
    let signature = Bundle::open(&tmp)?.signature;
    policy(&signature)?;
    let hash = digest(&tmp)?;
    tmp.persist(&out)?;
    Ok(
        json!({"output":std::path::absolute(&out)?,"sha256":hash,"bytes":out.metadata()?.len(),"signature":signature,"icon":icon.source}),
    )
}
