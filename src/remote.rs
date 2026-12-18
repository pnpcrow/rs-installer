//! Fetch pin-verified inputs. A prefetch never extracts content or runs a build.
use crate::model::{Module, Source, reject_link, relative, under};
use anyhow::{Context, Result, bail, ensure};
use command_group::CommandGroup;
use reqwest::{StatusCode, Url, blocking::Client, redirect::Policy};
use sha2::{Digest, Sha256};
use std::{
    env,
    fs::{self, File},
    io::{self, Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};
use tempfile::NamedTempFile;
use zip::ZipArchive;

type Progress<'a> = dyn FnMut(u8, &str) -> Result<()> + 'a;
const MIB: u64 = 1024 * 1024;
const MAX_INPUT: u64 = 2 * 1024 * MIB;
const MAX_EXTRACTED: u64 = 8 * 1024 * MIB;
const MAX_ENTRIES: usize = 50_000;
const MAX_BUILD: Duration = Duration::from_secs(3600);
const TICK: Duration = Duration::from_millis(200);

fn permitted_url(url: &Url, receipt: bool) -> bool {
    // Pre-0.9 receipts may record a local HTTP test server. They must remain
    // readable for detection and uninstall, but never authorize a download.
    let legacy =
        receipt && url.scheme() == "http" && matches!(url.host_str(), Some("127.0.0.1" | "[::1]"));
    (url.scheme() == "https" || legacy)
        && url.has_host()
        && url.username().is_empty()
        && url.password().is_none()
        && url.fragment().is_none()
}

fn artifact(module: &Module, receipt: bool) -> Result<(Url, String)> {
    let (url, sha256) = match &module.source {
        Source::Download { url, sha256, .. } | Source::Build { url, sha256, .. } => (url, sha256),
        Source::Local { .. } => bail!("{} is a local module", module.id),
    };
    let url = Url::parse(url).context("invalid module URL")?;
    ensure!(
        permitted_url(&url, receipt),
        "module URL must be HTTPS without credentials or fragments"
    );
    if let Some(tls) = module.source.tls() {
        ensure!(
            url.scheme() == "https",
            "embedded certificates require HTTPS"
        );
        tls.validate()?;
    }
    ensure!(
        sha256.len() == 64 && sha256.bytes().all(|b| b.is_ascii_hexdigit()),
        "expected a 64-digit SHA-256 pin"
    );
    Ok((url, sha256.to_ascii_lowercase()))
}

fn validate_paths_and_commands(module: &Module) -> Result<()> {
    match &module.source {
        Source::Local { .. } => return Ok(()),
        Source::Download { archive, .. } => {
            relative(&module.target, *archive)?;
        }
        Source::Build {
            commands,
            work_dir,
            output,
            ..
        } => {
            relative(work_dir, true)?;
            relative(output, false)?;
            relative(&module.target, true)?;
            ensure!(
                (1..=32).contains(&commands.len()),
                "expected 1–32 build commands"
            );
            for argv in commands {
                ensure!(
                    !argv.is_empty() && argv.iter().all(|a| !a.contains('\0')),
                    "invalid build command arguments"
                );
                let program = &argv[0];
                ensure!(
                    !program.is_empty()
                        && program
                            .bytes()
                            .all(|c| c.is_ascii_alphanumeric() || b"._+-".contains(&c))
                        && !program.ends_with('.'),
                    "use a tool name from PATH as the first build argument"
                );
                #[cfg(windows)]
                ensure!(
                    !program.to_ascii_lowercase().ends_with(".cmd")
                        && !program.to_ascii_lowercase().ends_with(".bat"),
                    "use an executable instead of a batch file"
                );
            }
        }
    }
    Ok(())
}

pub fn validate(module: &Module, receipt: bool) -> Result<()> {
    if !matches!(module.source, Source::Local { .. }) {
        artifact(module, receipt)?;
    }
    validate_paths_and_commands(module)
}

pub fn prefetch(module: &Module, cache: &Path, progress: &mut Progress<'_>) -> Result<()> {
    acquire(module, cache, None, false, progress)?;
    progress(100, "다운로드 검증 완료")
}

/// temp is a fresh, empty directory owned by this installation attempt.
pub fn prepare(
    module: &Module,
    temp: &Path,
    cache: &Path,
    offline: bool,
    progress: &mut Progress<'_>,
) -> Result<PathBuf> {
    let input = temp.join("input");
    acquire(module, cache, Some(&input), offline, progress)?;
    let unpacked = temp.join("unpacked");
    let output = match &module.source {
        Source::Local { .. } => bail!("{} is a local module", module.id),
        Source::Download { archive: false, .. } => input,
        Source::Download { archive: true, .. } => {
            extract(&input, &unpacked, progress)?;
            unpacked
        }
        Source::Build {
            commands,
            work_dir,
            output,
            ..
        } => {
            extract(&input, &unpacked, progress)?;
            let work = unpacked.join(relative(work_dir, true)?);
            ensure!(work.is_dir(), "build work_dir does not exist");
            build(commands, &work, offline, progress)?;
            reject_link(&unpacked)?;
            if !work_dir.is_empty() {
                under(&unpacked, work_dir)?;
            }
            let path = under(&work, output)?;
            ensure!(
                path.is_file() || path.is_dir(),
                "build output not found: {output}"
            );
            ensure!(
                path.canonicalize()?.starts_with(work.canonicalize()?),
                "build output escaped work_dir"
            );
            if path.is_file() {
                relative(&module.target, false)
                    .context("a file build output needs a target file name")?;
            }
            path
        }
    };
    progress(100, "모듈 준비 완료")?;
    Ok(output)
}

fn acquire(
    module: &Module,
    cache: &Path,
    output: Option<&Path>,
    offline: bool,
    progress: &mut Progress<'_>,
) -> Result<()> {
    validate_paths_and_commands(module)?;
    let (url, pin) = artifact(module, false)?;
    let entry = cache.join(&pin);
    progress(0, "모듈 캐시 확인 중")?;
    if cache.try_exists()? {
        reject_link(cache)?;
    }
    if entry.try_exists()? {
        reject_link(&entry)?;
        ensure!(
            entry.symlink_metadata()?.is_file(),
            "invalid module cache entry"
        );
        if verified_copy(&entry, output, &pin, progress)? {
            return Ok(());
        }
    }
    ensure!(
        !offline,
        "offline: missing or corrupt cache entry for {}",
        module.id
    );
    fs::create_dir_all(cache)?;
    download(url, &entry, &pin, module.source.tls(), progress)?;
    if output.is_some() {
        ensure!(
            verified_copy(&entry, output, &pin, progress)?,
            "cache entry changed during installation"
        );
    }
    Ok(())
}

// Hash exactly the bytes copied into private staging. Never unpack or execute
// directly from the shared cache, even immediately after publishing a download.
fn verified_copy(
    entry: &Path,
    output: Option<&Path>,
    pin: &str,
    progress: &mut Progress<'_>,
) -> Result<bool> {
    let mut src = File::open(entry)?;
    let len = src.metadata()?.len();
    if len > MAX_INPUT {
        return Ok(false);
    }
    let mut dest = output
        .map(|path| NamedTempFile::new_in(path.parent().unwrap()))
        .transpose()?;
    let mut hash = Sha256::new();
    let mut buf = vec![0; 128 * 1024];
    let mut total = 0;
    let mut tick = Instant::now();
    progress(50, "SHA-256 확인 중")?;
    loop {
        let n = src.read(&mut buf)?;
        if n == 0 {
            break;
        }
        total += n as u64;
        if total > len {
            return Ok(false);
        }
        hash.update(&buf[..n]);
        if let Some(dest) = &mut dest {
            dest.write_all(&buf[..n])?;
        }
        if tick.elapsed() >= TICK {
            progress(50 + (total * 10 / len.max(1)) as u8, "SHA-256 확인 중")?;
            tick = Instant::now();
        }
    }
    if total != len || hex::encode(hash.finalize()) != pin {
        return Ok(false);
    }
    if let (Some(file), Some(path)) = (dest, output) {
        file.persist_noclobber(path)?;
    }
    Ok(true)
}

fn download(
    url: Url,
    entry: &Path,
    pin: &str,
    tls: Option<&crate::tls::Tls>,
    progress: &mut Progress<'_>,
) -> Result<()> {
    let origin = tls.map(|_| url.origin());
    let mut builder = Client::builder()
        .https_only(true)
        .user_agent(concat!("rs-installer/", env!("CARGO_PKG_VERSION")))
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(20))
        .referer(false)
        .redirect(Policy::custom(move |r| {
            if r.previous().len() > 5
                || !permitted_url(r.url(), false)
                || origin
                    .as_ref()
                    .is_some_and(|trusted| &r.url().origin() != trusted)
            {
                r.error("rejected module redirect")
            } else {
                r.follow()
            }
        }));
    if matches!(url.host_str(), Some("127.0.0.1" | "[::1]")) {
        builder = builder.no_proxy();
    }
    // Without an override reqwest uses the OS roots (rustls-tls-native-roots).
    if let Some(tls) = tls {
        builder = builder.use_preconfigured_tls(tls.config()?);
    }
    let client = builder.build()?;
    'attempt: for attempt in 1..=3 {
        if attempt > 1 {
            progress(0, "다운로드 다시 시도 중")?;
            thread::sleep(TICK * attempt);
        }
        progress(1, "다운로드 연결 중")?;
        let mut response = match client.get(url.clone()).send() {
            Ok(r) => r,
            Err(e) if crate::tls::is_certificate_error(&e) => {
                return Err(e.without_url()).context("HTTPS 서버 인증서 검증 실패");
            }
            Err(e) if attempt < 3 && (e.is_timeout() || e.is_connect()) => continue,
            Err(e) => return Err(e.without_url().into()),
        };
        let status = response.status();
        if attempt < 3 && (status.is_server_error() || status == StatusCode::TOO_MANY_REQUESTS) {
            continue;
        }
        ensure!(
            status == StatusCode::OK,
            "module download failed with HTTP {status}"
        );
        let length = response.content_length();
        ensure!(
            length.unwrap_or(0) <= MAX_INPUT,
            "module download exceeds 2 GiB"
        );
        let mut part = NamedTempFile::new_in(entry.parent().unwrap())?;
        let mut hash = Sha256::new();
        let mut buf = vec![0; 128 * 1024];
        let mut total = 0;
        let start = Instant::now();
        let mut tick = start;
        loop {
            let n = match response.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => n,
                Err(_) if attempt < 3 => continue 'attempt,
                Err(_) => bail!("module download interrupted"),
            };
            total += n as u64;
            ensure!(total <= MAX_INPUT, "module download exceeds 2 GiB");
            ensure!(
                start.elapsed() < Duration::from_secs(1800),
                "module download timed out"
            );
            part.write_all(&buf[..n])?;
            hash.update(&buf[..n]);
            if tick.elapsed() >= TICK {
                let percent = length.map_or(1, |len| 1 + (total * 48 / len.max(1)).min(48) as u8);
                progress(percent, &format!("다운로드 중 · {} MiB", total / MIB))?;
                tick = Instant::now();
            }
        }
        ensure!(
            length.is_none_or(|len| len == total),
            "incomplete module download"
        );
        ensure!(
            hex::encode(hash.finalize()) == pin,
            "module SHA-256 mismatch"
        );
        progress(50, "다운로드 검증 완료")?;
        part.persist(entry)?;
        return Ok(());
    }
    bail!("module download retries exhausted")
}

fn extract(input: &Path, directory: &Path, progress: &mut Progress<'_>) -> Result<()> {
    let mut archive = ZipArchive::new(File::open(input)?).context("expected a ZIP archive")?;
    let count = archive.len();
    ensure!(
        (1..=MAX_ENTRIES).contains(&count),
        "empty ZIP or too many entries"
    );
    fs::create_dir(directory)?;
    let mut remaining = MAX_EXTRACTED;
    let mut tick = Instant::now();
    progress(60, "압축 푸는 중")?;
    for index in 0..count {
        if tick.elapsed() >= TICK {
            progress(60 + (15 * index / count) as u8, "압축 푸는 중")?;
            tick = Instant::now();
        }
        let mut item = archive.by_index(index)?;
        ensure!(
            !item.is_symlink() && item.enclosed_name().is_some(),
            "unsafe ZIP entry"
        );
        let name = item.name().trim_end_matches(['/', '\\']);
        let path = directory.join(relative(name, false)?);
        if item.is_dir() {
            fs::create_dir_all(path)?;
            continue;
        }
        let size = item.size();
        ensure!(size <= remaining, "ZIP expands beyond 8 GiB");
        remaining -= size;
        fs::create_dir_all(path.parent().unwrap())?;
        let mut dest = File::create_new(&path)?;
        let mut written = 0;
        loop {
            // Check actual decompressed bytes too, independently of ZIP metadata.
            let n = io::copy(
                &mut (&mut item).take((size + 1 - written).min(MIB)),
                &mut dest,
            )?;
            if n == 0 {
                break;
            }
            written += n;
            ensure!(written <= size, "ZIP entry exceeds declared size");
            if written < size && tick.elapsed() >= TICK {
                progress(60 + (15 * index / count) as u8, "압축 푸는 중")?;
                tick = Instant::now();
            }
        }
        ensure!(written == size, "incomplete ZIP entry");
    }
    Ok(())
}

fn resolve_tool(program: &str) -> Result<PathBuf> {
    let mut name = program.to_owned();
    if cfg!(windows) && !name.to_ascii_lowercase().ends_with(".exe") {
        name.push_str(".exe");
    }
    env::split_paths(&env::var_os("PATH").unwrap_or_default())
        .filter(|dir| dir.is_absolute())
        .map(|dir| dir.join(&name))
        .find(|path| path.is_file())
        .with_context(|| format!("build tool not found on PATH: {program}"))
}

fn build(
    commands: &[Vec<String>],
    work: &Path,
    offline: bool,
    progress: &mut Progress<'_>,
) -> Result<()> {
    let start = Instant::now();
    for (index, argv) in commands.iter().enumerate() {
        let percent = 75 + (24 * index / commands.len()) as u8;
        let message = format!("{} 빌드 중 · {}/{}", argv[0], index + 1, commands.len());
        progress(percent, &message)?;
        let mut cmd = Command::new(resolve_tool(&argv[0])?);
        cmd.current_dir(work).args(&argv[1..]).env_clear();
        // Don't propagate the calling shell's tokens, signing secrets or build flags.
        for key in [
            "PATH",
            "PATHEXT",
            "SystemRoot",
            "WINDIR",
            "COMSPEC",
            "TEMP",
            "TMP",
            "TMPDIR",
            "USERPROFILE",
            "HOME",
            "APPDATA",
            "LOCALAPPDATA",
            "ProgramFiles",
            "ProgramFiles(x86)",
            "ProgramData",
            "ProgramW6432",
            "PROCESSOR_ARCHITECTURE",
            "NUMBER_OF_PROCESSORS",
            "INCLUDE",
            "LIB",
            "LIBPATH",
            "VSINSTALLDIR",
            "VCINSTALLDIR",
            "WindowsSdkDir",
            "CARGO_HOME",
            "RUSTUP_HOME",
            "JAVA_HOME",
            "LANG",
        ] {
            if let Some(value) = env::var_os(key) {
                cmd.env(key, value);
            }
        }
        if offline {
            cmd.env("CARGO_NET_OFFLINE", "true")
                .env("NPM_CONFIG_OFFLINE", "true")
                .env("PIP_NO_INDEX", "1");
        }
        let mut errors = tempfile::tempfile()?;
        cmd.stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(errors.try_clone()?);
        let mut group = cmd.group();
        #[cfg(windows)]
        group.kill_on_drop(true).creation_flags(0x08000000); // CREATE_NO_WINDOW
        let mut child = group
            .spawn()
            .with_context(|| format!("cannot start {}", argv[0]))?;
        let status = loop {
            if let Some(status) = child.try_wait()? {
                break status;
            }
            thread::sleep(TICK);
            let check = if start.elapsed() > MAX_BUILD {
                Err(anyhow::anyhow!("build timed out after one hour"))
            } else {
                progress(percent, &message)
            };
            if let Err(error) = check {
                let _ = child.kill();
                let _ = child.wait();
                return Err(error);
            }
        };
        if !status.success() {
            errors.seek(SeekFrom::Start(
                errors.metadata()?.len().saturating_sub(2048),
            ))?;
            let mut tail = Vec::new();
            errors.take(2048).read_to_end(&mut tail)?;
            bail!(
                "{} failed ({status}): {}",
                argv[0],
                String::from_utf8_lossy(&tail).trim()
            );
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "../tests/support/https.rs"]
pub mod https;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tls::{self, Mode};
    use std::io::Cursor;
    use std::sync::atomic::Ordering;
    use tempfile::tempdir;
    use zip::{ZipWriter, write::SimpleFileOptions};

    fn pin(data: &[u8]) -> String {
        hex::encode(Sha256::digest(data))
    }

    fn serve(data: &[u8], sha256: &str, retry: bool) -> Result<(https::Server, Module)> {
        let key = rcgen::KeyPair::generate()?;
        let cert = https::leaf()?.self_signed(&key)?;
        let server = if retry {
            https::Server::start_with_retry(&cert, &key, data)?
        } else {
            https::Server::start(&cert, &key, data)?
        };
        let mut m = module(&format!("https://{}/blob", server.addr), sha256);
        if let Source::Download { tls, .. } = &mut m.source {
            *tls = Some(tls::parse(cert.der(), Mode::Server)?);
        }
        Ok((server, m))
    }

    fn module(url: &str, sha256: &str) -> Module {
        serde_json::from_value(serde_json::json!({
            "id":"example", "name":"Example", "target":"app.dat",
            "kind":"download", "url":url, "sha256":sha256
        }))
        .unwrap()
    }

    fn zip_bytes(path: &str, data: &[u8]) -> Vec<u8> {
        let mut z = ZipWriter::new(Cursor::new(Vec::new()));
        z.start_file(path, SimpleFileOptions::default()).unwrap();
        z.write_all(data).unwrap();
        z.finish().unwrap().into_inner()
    }

    #[test]
    fn requires_https_and_full_pin() {
        for url in [
            "http://example.com",
            "http://localhost/",
            "http://127.0.0.1/",
            "http://[::1]/",
            "file:///C:/x",
            "https://user:pass@example.com",
        ] {
            assert!(validate(&module(url, &pin(b"x")), false).is_err());
        }
        assert!(validate(&module("https://example.com", "xyz"), false).is_err());
        assert!(validate(&module("https://example.com", &pin(b"x")), false).is_ok());
        assert!(validate(&module("http://127.0.0.1/file", &pin(b"x")), true).is_ok());
        assert!(validate(&module("http://example.com/file", &pin(b"x")), true).is_err());
    }

    #[test]
    fn retries_then_checks_integrity_even_offline() -> Result<()> {
        let cache = tempdir()?;
        let temp = tempdir()?;
        let data = b"OTA";
        let hash = pin(data);
        let (server, m) = serve(data, &hash.to_uppercase(), true)?;
        prefetch(&m, cache.path(), &mut |_, _| Ok(()))?;
        assert_eq!(server.requests.load(Ordering::SeqCst), 2);
        assert_eq!(server.connections.load(Ordering::SeqCst), 2);
        drop(server);
        let installed = prepare(&m, temp.path(), cache.path(), true, &mut |_, _| Ok(()))?;
        assert_eq!(fs::read(&installed)?, data);
        fs::write(cache.path().join(&hash), b"bad")?;
        let other = tempdir()?;
        assert!(prepare(&m, other.path(), cache.path(), true, &mut |_, _| Ok(())).is_err());
        assert_eq!(fs::read(installed)?, data);
        assert_eq!(fs::read_dir(other.path())?.count(), 0);
        // A normal online installation replaces a stale cache atomically.
        let (_server, online) = serve(data, &hash, false)?;
        let fresh = prepare(&online, other.path(), cache.path(), false, &mut |_, _| {
            Ok(())
        })?;
        assert_eq!(fs::read(fresh)?, data);
        assert_eq!(fs::read(cache.path().join(hash))?, data);
        Ok(())
    }

    #[test]
    fn mismatched_pin_is_not_cached() -> Result<()> {
        let cache = tempdir()?;
        let (_server, m) = serve(b"bad", &pin(b"good"), false)?;
        let error = prefetch(&m, cache.path(), &mut |_, _| Ok(())).unwrap_err();
        assert!(error.to_string().contains("SHA-256"));
        assert_eq!(fs::read_dir(cache.path())?.count(), 0);
        Ok(())
    }

    #[test]
    fn cancellation_does_not_publish_or_replace_cache() -> Result<()> {
        let cache = tempdir()?;
        let hash = pin(b"new");
        let entry = cache.path().join(&hash);
        fs::write(&entry, b"old")?;
        let (_server, m) = serve(b"new", &hash, false)?;
        let mut downloading = false;
        let error = prefetch(&m, cache.path(), &mut |percent, _| {
            downloading |= percent == 1;
            ensure!(!(downloading && percent == 50), "cancelled");
            Ok(())
        })
        .unwrap_err();
        assert_eq!(error.to_string(), "cancelled");
        assert_eq!(fs::read(entry)?, b"old");
        assert_eq!(fs::read_dir(cache.path())?.count(), 1);
        Ok(())
    }

    #[test]
    fn rejects_zip_traversal_and_links() -> Result<()> {
        let temp = tempdir()?;
        let input = temp.path().join("input.zip");
        for (i, path) in [
            "../outside",
            r"..\outside",
            "AUX.txt",
            "/absolute",
            "dir/../foo",
        ]
        .iter()
        .enumerate()
        {
            fs::write(&input, zip_bytes(path, b"bad"))?;
            assert!(extract(&input, &temp.path().join(i.to_string()), &mut |_, _| Ok(())).is_err());
        }
        let mut z = ZipWriter::new(File::create(&input)?);
        z.add_symlink("link", "../outside", SimpleFileOptions::default())?;
        z.finish()?;
        assert!(extract(&input, &temp.path().join("links"), &mut |_, _| Ok(())).is_err());
        assert!(!temp.path().join("outside").exists());
        Ok(())
    }

    #[test]
    fn downloads_source_and_builds_declared_output() -> Result<()> {
        let cache = tempdir()?;
        let temp = tempdir()?;
        let bytes = zip_bytes("source/main.rs", br#"fn main() { println!("built"); }"#);
        let (_server, mut m) = serve(&bytes, &pin(&bytes), false)?;
        m.source = Source::Build {
            url: artifact(&m, false)?.0.into(),
            tls: m.source.tls().cloned(),
            sha256: pin(&bytes),
            commands: vec![vec![
                "rustc".into(),
                "main.rs".into(),
                "-o".into(),
                "out.exe".into(),
            ]],
            work_dir: "source".into(),
            output: "out.exe".into(),
        };
        let out = prepare(&m, temp.path(), cache.path(), false, &mut |_, _| Ok(()))?;
        assert_eq!(out.file_name().unwrap(), "out.exe");
        assert!(out.metadata()?.len() > 1024);
        Ok(())
    }
}
