//! A real signed package with an embedded file, an OTA ZIP and a Cargo source ZIP.
#![cfg(windows)]

use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{BufRead, BufReader, Cursor, Write},
    net::TcpListener,
    path::Path,
    process::Command,
    thread,
};
use zip::{ZipWriter, write::SimpleFileOptions};

fn run(cmd: &mut Command) -> Result<()> {
    let output = cmd.output()?;
    ensure!(
        output.status.success(),
        "{cmd:?} failed ({}): {} {}",
        output.status,
        String::from_utf8_lossy(&output.stderr),
        String::from_utf8_lossy(&output.stdout)
    );
    Ok(())
}

fn archive(files: &[(&str, &str)]) -> Result<Vec<u8>> {
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    for (name, body) in files {
        zip.start_file(*name, SimpleFileOptions::default())?;
        zip.write_all(body.as_bytes())?;
    }
    Ok(zip.finish()?.into_inner())
}

#[test]
fn prefetch_offline_install_repair_uninstall() -> Result<()> {
    let workspace = tempfile::tempdir()?;
    let rsi = |action: &str, target: &Path| {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_rsi"));
        // The test has its own project key, cache, lock and build scratch space.
        cmd.env_remove("RSI_SIGN_THUMBPRINT")
            .env_remove("RSI_TIMESTAMP_URL")
            .env("TMP", workspace.path())
            .env("TEMP", workspace.path())
            .arg(action)
            .arg(target);
        cmd
    };
    let root = workspace.path().join("OTA project");
    let cache = workspace.path().join("cache");
    let dir = workspace.path().join("테스트 앱");
    run(&mut rsi("init", &root))?;

    let assets = archive(&[("ko.txt", "안녕하세요")])?;
    let sources = archive(&[
        (
            "demo/Cargo.toml",
            "[package]\nname = \"demo\"\nversion = \"1.0.0\"\nedition = \"2021\"\n",
        ),
        (
            "demo/Cargo.lock",
            "version = 3\n\n[[package]]\nname = \"demo\"\nversion = \"1.0.0\"\n",
        ),
        (
            "demo/src/main.rs",
            r#"fn main() { println!("built offline"); }"#,
        ),
    ])?;
    let assets_hash = hex::encode(Sha256::digest(&assets));
    let source_hash = hex::encode(Sha256::digest(&sources));
    let http = TcpListener::bind("127.0.0.1:0")?;
    let base = format!("http://{}", http.local_addr()?);
    let manifest = root.join("installer.json");
    let mut config: Value = serde_json::from_slice(&fs::read(&manifest)?)?;
    config["register_uninstaller"] = false.into();
    let modules = config["modules"]
        .as_array_mut()
        .context("missing modules")?;
    modules.push(json!({
        "id": "lang", "name": "한국어", "selected": false,
        "kind": "download", "url": format!("{base}/lang.zip"), "sha256": assets_hash,
        "archive": true, "target": "languages"
    }));
    modules.push(json!({
        "id": "tool", "name": "Offline build", "selected": false, "depends": ["lang"],
        "kind": "build", "url": format!("{base}/src.zip"), "sha256": source_hash,
        "work_dir": "demo", "commands": [["cargo","build","--frozen","--release"]],
        "output": "target/release/demo.exe", "target": "bin/tool.exe"
    }));
    fs::write(manifest, serde_json::to_vec_pretty(&config)?)?;
    run(&mut rsi("build", &root))?;
    let setup = fs::read_dir(root.join("dist"))?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .find(|p| p.extension().is_some_and(|e| e == "exe"))
        .context("missing signed installer")?;

    // Exercise a network install directly from the signed EXE, then prefetch
    // into a separate cache and disconnect the server for offline maintenance.
    let server = thread::spawn(move || -> Result<()> {
        for _ in 0..4 {
            let (mut conn, _) = http.accept()?;
            let mut lines = BufReader::new(&conn).lines();
            let request = lines.next().context("missing request")??;
            for line in lines {
                if line?.is_empty() {
                    break;
                }
            }
            let body = match request.split_whitespace().nth(1) {
                Some("/lang.zip") => &assets,
                Some("/src.zip") => &sources,
                _ => anyhow::bail!("unexpected request: {request}"),
            };
            write!(
                conn,
                "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: {}\r\n\r\n",
                body.len()
            )?;
            conn.write_all(body)?;
        }
        Ok(())
    });
    let live_dir = workspace.path().join("online");
    let mut live = Command::new(&setup);
    live.env("TMP", workspace.path())
        .env("TEMP", workspace.path())
        .args([
            "install",
            "--silent",
            "--modules",
            "tool",
            "--allow-build",
            "--cache",
        ])
        .arg(workspace.path().join("fresh-cache"))
        .arg("--dir")
        .arg(&live_dir);
    run(&mut live)?;
    assert_eq!(
        fs::read_to_string(live_dir.join("languages/ko.txt"))?,
        "안녕하세요"
    );
    assert!(fs::read(live_dir.join("bin/tool.exe"))?.starts_with(b"MZ"));
    run(rsi("uninstall", &setup)
        .args(["--silent", "--dir"])
        .arg(&live_dir))?;
    assert!(!live_dir.exists());
    run(rsi("prefetch", &root)
        .args(["--modules", "tool", "--cache"])
        .arg(&cache))?;
    assert!(cache.join(&source_hash).is_file());
    assert!(cache.join(&assets_hash).is_file());
    server.join().expect("loopback server crashed")?;

    let offline = |action| {
        let mut cmd = rsi(action, &setup);
        cmd.args(["--silent", "--accept-license", "--offline", "--cache"])
            .arg(&cache)
            .arg("--dir")
            .arg(&dir);
        cmd
    };
    let mut install = offline("install");
    install.args(["--modules", "tool"]);
    let denied = install.output()?;
    assert!(!denied.status.success());
    assert!(String::from_utf8_lossy(&denied.stderr).contains("--allow-build"));
    assert!(!dir.join("README.txt").exists());
    run(install.arg("--allow-build"))?;
    let language = dir.join("languages/ko.txt");
    let tool = dir.join("bin/tool.exe");
    assert!(dir.join("README.txt").is_file());
    assert_eq!(fs::read_to_string(&language)?, "안녕하세요");
    assert!(fs::read(&tool)?.starts_with(b"MZ"));

    // Missing-only repair must not fetch or execute an intact source module.
    let cached_source = cache.join(&source_hash);
    let original = fs::read(&cached_source)?;
    fs::write(&cached_source, "bad")?;
    run(&mut offline("repair"))?;
    fs::remove_file(&language)?;
    let state: Value = serde_json::from_slice(&offline("plan").output()?.stdout)?;
    assert_eq!(state["detection"]["repair_modules"], json!(["lang"]));
    assert_eq!(state["requires_build_consent"], false);
    run(&mut offline("repair"))?;
    assert_eq!(fs::read_to_string(&language)?, "안녕하세요");
    fs::remove_file(&tool)?;
    assert!(!offline("repair").output()?.status.success());
    // Once the compiled tool is missing, the source pin and consent both apply.
    assert!(
        !offline("repair")
            .arg("--allow-build")
            .output()?
            .status
            .success()
    );
    assert_eq!(fs::read_to_string(&language)?, "안녕하세요");
    assert!(!tool.exists());
    fs::write(cached_source, original)?;
    fs::remove_file(&language)?;
    fs::write(dir.join("custom.txt"), "user data")?;
    run(offline("repair").arg("--allow-build"))?;
    assert!(fs::read(&tool)?.starts_with(b"MZ"));
    let audit: Value = serde_json::from_slice(&rsi("audit", &dir).output()?.stdout)?;
    assert_eq!(audit["healthy"], true, "recompiled tool must be tracked");
    assert_eq!(fs::read_to_string(&language)?, "안녕하세요");
    run(rsi("uninstall", &setup)
        .args(["--silent", "--dir"])
        .arg(&dir))?;
    assert!(!dir.join("README.txt").exists());
    assert!(!tool.exists());
    assert!(!language.exists());
    assert_eq!(fs::read_to_string(dir.join("custom.txt"))?, "user data");
    Ok(())
}
