//! Disposable downloads and build trees must not outlive an installation attempt.
#![cfg(windows)]

use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    env, fs,
    io::{BufRead, BufReader, Cursor, Write},
    net::{TcpListener, TcpStream},
    path::{Path, PathBuf},
    process::Command,
    thread,
};
use windows_sys::Win32::System::ApplicationInstallationAndServicing::{
    INSTALLSTATE_DEFAULT, INSTALLSTATE_UNKNOWN, MsiQueryProductStateW,
};
use zip::{ZipWriter, write::SimpleFileOptions};

const LANGUAGE: &str = "안녕하세요";

struct Product<'a> {
    code: &'a str,
    uninstall: Command,
}
fn product_state(code: &str) -> i32 {
    let wide: Vec<_> = code.encode_utf16().chain([0]).collect();
    // SAFETY: wide holds a NUL-terminated product code throughout this query.
    unsafe { MsiQueryProductStateW(wide.as_ptr()) }
}
impl Drop for Product<'_> {
    fn drop(&mut self) {
        if product_state(self.code) == INSTALLSTATE_DEFAULT {
            let _ = self.uninstall.output();
            if product_state(self.code) == INSTALLSTATE_DEFAULT {
                let _ = Command::new(
                    PathBuf::from(env::var_os("SystemRoot").unwrap()).join(r"System32\msiexec.exe"),
                )
                .args(["/x", self.code, "/qn", "/norestart"])
                .output();
            }
        }
        if product_state(self.code) != INSTALLSTATE_UNKNOWN {
            eprintln!("fixture cleanup failed for {}", self.code);
        }
    }
}

#[test]
fn clean_up_after_cancel_failure_and_success_and_keep_prefetch() -> Result<()> {
    exercise(false)
}

#[test]
#[ignore = "installs and removes a real per-user MSI, rebuilding offline through its paired EXE"]
fn download_and_build_from_msi_then_reinstall_from_paired_exe() -> Result<()> {
    exercise(true)
}

fn exercise(paired: bool) -> Result<()> {
    let temp = tempfile::tempdir()?;
    let scratch = temp.path().join("temp");
    let home = temp.path().join("user");
    let project = temp.path().join("project");
    let dir = temp.path().join("app");
    fs::create_dir(&scratch)?;
    fs::create_dir(&home)?;
    let cli = |action: &str, path: &Path| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_rsi"));
        command
            .env_remove("RSI_SIGN_THUMBPRINT")
            .env_remove("RSI_TIMESTAMP_URL")
            .env("LOCALAPPDATA", &home)
            .env("TMP", &scratch)
            .env("TEMP", &scratch)
            .arg(action)
            .arg(path);
        command
    };
    let run = |cmd: &mut Command| -> Result<Value> {
        let result = cmd.output()?;
        ensure!(
            result.status.success(),
            "{cmd:?} failed: {}",
            String::from_utf8_lossy(&result.stderr)
        );
        Ok(serde_json::from_slice(&result.stdout)?)
    };
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    zip.start_file("main.rs", SimpleFileOptions::default())?;
    zip.write_all(b"fn main() {}")?;
    let source = zip.finish()?.into_inner();
    let pin = hex::encode(Sha256::digest(&source));
    let lang_pin = hex::encode(Sha256::digest(LANGUAGE));
    let cache = home.join("RSInstaller/cache");
    let cached = [cache.join(&pin), cache.join(&lang_pin)];
    let http = TcpListener::bind("127.0.0.1:0")?;
    let address = http.local_addr()?;
    let url = format!("http://{address}/source.zip");
    let id = format!("RsiCache{}", uuid::Uuid::new_v4().simple());
    let mut config =
        run(cli("init", &project).args(["--id", &id, "--name", &id]))?["project"].take();
    config["register_uninstaller"] = paired.into();
    config["modules"] = json!([
        {"id":"lang","name":"Language","kind":"download","url":format!("http://{address}/lang.txt"),
         "sha256":lang_pin,"target":"lang.txt"},
        {"id":"tool","name":"Tool","kind":"build","url":url,"sha256":pin,
         "commands":[["rustc","main.rs","-o","tool.exe"]],"output":"tool.exe","target":"tool.exe"},
        {"id":"conflict","name":"Conflict","kind":"download","url":url,"sha256":pin,
         "target":"tool.exe","selected":false}
    ]);
    fs::write(project.join("installer.json"), serde_json::to_vec(&config)?)?;
    fs::write(
        project.join("hooks.js"),
        "function afterInstall(ctx) { return !ctx.variables.cancel; }",
    )?;
    let mut cmd = cli("build", &project);
    if paired {
        cmd.arg("--both");
    }
    let build = run(&mut cmd)?;
    let output = |format: &str| -> Result<&Path> {
        let package = if paired { &build[format] } else { &build };
        Ok(Path::new(
            package["output"].as_str().context("missing installer")?,
        ))
    };
    let setup = output("msi")?;
    let offline = output("exe")?;
    let uninstall = || {
        let mut cmd = cli("uninstall", setup);
        cmd.args(["--silent", "--dir"]).arg(&dir);
        cmd
    };
    let product = if paired {
        let code = build["msi"]["product_code"]
            .as_str()
            .context("missing ProductCode")?;
        // Only arm cleanup for a new, unregistered test product.
        ensure!(product_state(code) == INSTALLSTATE_UNKNOWN);
        Some(Product {
            code,
            uninstall: uninstall(),
        })
    } else {
        None
    };
    let server = thread::spawn(move || -> Result<()> {
        loop {
            let (mut connection, _) = http.accept()?;
            let mut lines = BufReader::new(&connection).lines();
            let Some(request) = lines.next().transpose()? else {
                return Ok(());
            };
            for line in lines {
                if line?.is_empty() {
                    break;
                }
            }
            let body = if request.starts_with("GET /lang.txt ") {
                LANGUAGE.as_bytes()
            } else {
                &source
            };
            write!(
                connection,
                "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: {}\r\n\r\n",
                body.len()
            )?;
            connection.write_all(body)?;
        }
    });
    let install = |package: &Path| {
        let mut cmd = cli("install", package);
        cmd.args(["--silent", "--allow-build", "--dir"]).arg(&dir);
        cmd
    };
    let check_cleanup = || -> Result<()> {
        assert!(cached.iter().all(|file| !file.exists()));
        for entry in fs::read_dir(&scratch)? {
            assert!(
                !entry?
                    .file_name()
                    .to_string_lossy()
                    .starts_with("rsi-module-")
            );
        }
        Ok(())
    };
    let cancelled = install(setup).args(["--var", "cancel=yes"]).output()?;
    assert!(!cancelled.status.success());
    assert!(String::from_utf8_lossy(&cancelled.stderr).contains("cancelled by afterInstall"));
    assert!(!dir.exists());
    check_cleanup()?;
    let failed = install(setup)
        .args(["--modules", "tool,conflict"])
        .output()?;
    assert!(!failed.status.success());
    assert!(String::from_utf8_lossy(&failed.stderr).contains("tool.exe"));
    assert!(!dir.exists());
    check_cleanup()?;
    run(&mut install(setup))?;
    if let Some(product) = &product {
        assert_eq!(product_state(product.code), INSTALLSTATE_DEFAULT);
    }
    assert!(fs::read(dir.join("tool.exe"))?.starts_with(b"MZ"));
    assert_eq!(fs::read_to_string(dir.join("lang.txt"))?, LANGUAGE);
    check_cleanup()?;
    run(&mut cli("prefetch", setup))?;
    assert!(cached.iter().all(|file| file.is_file()));
    drop(TcpStream::connect(address)?);
    server.join().expect("loopback server crashed")?;
    fs::remove_file(dir.join("tool.exe"))?;
    fs::remove_file(dir.join("lang.txt"))?;
    run(install(offline).args(["--offline", "--mode", "reinstall"]))?;
    assert!(fs::read(dir.join("tool.exe"))?.starts_with(b"MZ"));
    assert_eq!(fs::read_to_string(dir.join("lang.txt"))?, LANGUAGE);
    run(&mut uninstall())?;
    if let Some(product) = &product {
        assert_eq!(product_state(product.code), INSTALLSTATE_UNKNOWN);
    }
    assert!(!dir.exists());
    assert!(cached.iter().all(|file| file.is_file()));
    Ok(())
}
