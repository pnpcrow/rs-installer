//! Real signed wizards on a private desktop which is never made interactive.
#![cfg(windows)]

use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{
    env,
    ffi::OsStr,
    io::{self, Read, Seek, Write},
    os::windows::{ffi::OsStrExt, io::AsRawHandle, process::CommandExt},
    path::Path,
    process::{Command, Stdio},
    ptr, thread,
    time::{Duration, Instant},
};
use windows_sys::{
    Win32::{
        Foundation::{CloseHandle, HWND, RECT, WAIT_OBJECT_0, WAIT_TIMEOUT},
        System::{
            ApplicationInstallationAndServicing::{INSTALLSTATE_UNKNOWN, MsiQueryProductStateW},
            StationsAndDesktops::{
                CloseDesktop, CreateDesktopW, DESKTOP_CREATEWINDOW, DESKTOP_READOBJECTS,
                DESKTOP_WRITEOBJECTS, GetThreadDesktop, HDESK, SetThreadDesktop,
            },
            Threading::{
                CREATE_NO_WINDOW, CREATE_UNICODE_ENVIRONMENT, CreateProcessW, GetCurrentThreadId,
                GetExitCodeProcess, PROCESS_INFORMATION, STARTF_USESHOWWINDOW, STARTUPINFOW,
                TerminateProcess, WaitForSingleObject,
            },
        },
        UI::WindowsAndMessaging::{
            FindWindowExW, FindWindowW, GWL_STYLE, GetClientRect, GetWindowLongW, GetWindowRect,
            GetWindowThreadProcessId, HTCAPTION, IsIconic, IsZoomed, PostMessageW, SC_MAXIMIZE,
            SC_MINIMIZE, SC_RESTORE, SC_SIZE, SMTO_ABORTIFHUNG, SW_HIDE, SW_SHOWMAXIMIZED,
            SWP_ASYNCWINDOWPOS, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOZORDER, SendMessageTimeoutW,
            SetWindowPos, WM_CLOSE, WM_NCLBUTTONDBLCLK, WM_SYSCOMMAND, WS_CAPTION, WS_MAXIMIZEBOX,
            WS_MINIMIZEBOX, WS_THICKFRAME,
        },
    },
    core::w,
};

fn author(root: &Path, action: &str, args: &[&str], input: &str) -> Result<Value> {
    // Do not block a CLI returning a large project on a full pipe during the wait.
    let mut stdout = tempfile::tempfile_in(root)?;
    let mut stderr = tempfile::tempfile_in(root)?;
    let mut child = Command::new(env!("CARGO_BIN_EXE_rsi"))
        .arg(action)
        .arg(root)
        .args(args)
        .current_dir(root)
        .env_remove("RSI_SIGN_THUMBPRINT")
        .env_remove("RSI_TIMESTAMP_URL")
        .env("TEMP", root)
        .env("TMP", root)
        .env("LOCALAPPDATA", root)
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::piped())
        .stdout(stdout.try_clone()?)
        .stderr(stderr.try_clone()?)
        .spawn()?;
    child
        .stdin
        .take()
        .context("missing stdin")?
        .write_all(input.as_bytes())?;
    if unsafe { WaitForSingleObject(child.as_raw_handle(), 90_000) } != WAIT_OBJECT_0 {
        let _ = child.kill();
        anyhow::bail!("rsi {action} timed out");
    }
    if !child.wait()?.success() {
        stderr.rewind()?;
        let mut log = String::new();
        stderr.read_to_string(&mut log)?;
        anyhow::bail!("rsi {action}: {log}");
    }
    stdout.rewind()?;
    Ok(serde_json::from_reader(stdout)?)
}

fn wide(value: impl AsRef<OsStr>) -> Vec<u16> {
    value.as_ref().encode_wide().chain([0]).collect()
}

struct Desktop {
    name: Vec<u16>,
    original: HDESK,
    private: HDESK,
}
impl Desktop {
    fn new() -> Result<Self> {
        let name = wide(format!("RSI-{}", uuid::Uuid::new_v4()));
        // SAFETY: only this test thread uses the new desktop. No call to
        // SwitchDesktop, no global changes, and no fallback to the input desktop.
        unsafe {
            let original = GetThreadDesktop(GetCurrentThreadId());
            ensure!(!original.is_null(), "{}", io::Error::last_os_error());
            let private = CreateDesktopW(
                name.as_ptr(),
                ptr::null(),
                ptr::null(),
                0,
                DESKTOP_CREATEWINDOW | DESKTOP_READOBJECTS | DESKTOP_WRITEOBJECTS,
                ptr::null(),
            );
            ensure!(!private.is_null(), "{}", io::Error::last_os_error());
            let guard = Self {
                name,
                original,
                private,
            };
            ensure!(
                SetThreadDesktop(private) != 0,
                "{}",
                io::Error::last_os_error()
            );
            Ok(guard)
        }
    }
}
impl Drop for Desktop {
    fn drop(&mut self) {
        unsafe {
            SetThreadDesktop(self.original);
            CloseDesktop(self.private);
        }
    }
}

struct Wizard(PROCESS_INFORMATION);

impl Wizard {
    fn launch(
        installer: &Path,
        root: &Path,
        desktop: &mut Desktop,
        start_maximized: bool,
    ) -> Result<Self> {
        Self::launch_with_args(installer, root, desktop, start_maximized, "")
    }

    fn launch_with_args(
        installer: &Path,
        root: &Path,
        desktop: &mut Desktop,
        start_maximized: bool,
        args: &str,
    ) -> Result<Self> {
        let mut vars: Vec<_> = env::vars_os()
            .filter(|(key, _)| {
                !["TEMP", "TMP", "LOCALAPPDATA"]
                    .iter()
                    .any(|s| key.eq_ignore_ascii_case(s))
                    && !key
                        .to_string_lossy()
                        .to_ascii_uppercase()
                        .starts_with("WEBVIEW2_")
            })
            .collect();
        for key in ["TEMP", "TMP", "LOCALAPPDATA"] {
            vars.push((key.into(), root.into()));
        }
        vars.sort_by_cached_key(|(key, _)| key.to_string_lossy().to_uppercase());
        let mut environment = Vec::new();
        for (mut key, value) in vars {
            key.push("=");
            key.push(value);
            environment.extend(wide(key));
        }
        environment.push(0);
        let startup = STARTUPINFOW {
            cb: size_of::<STARTUPINFOW>() as u32,
            lpDesktop: desktop.name.as_mut_ptr(),
            dwFlags: STARTF_USESHOWWINDOW,
            wShowWindow: if start_maximized {
                SW_SHOWMAXIMIZED
            } else {
                SW_HIDE
            } as u16,
            ..Default::default()
        };
        let mut process = PROCESS_INFORMATION::default();
        let (exe, mut command) = if installer.extension() == Some(OsStr::new("msi")) {
            // Windows Installer can start a type 2 action on the interactive
            // desktop even if msiexec itself runs on a private desktop. Replay
            // the authored action here with the exact bytes and arguments.
            let mut db = msi::open(installer)?;
            let action = db
                .select_rows(msi::Select::table("CustomAction"))?
                .find(|row| row["Action"].as_str() == Some("RsiWizard"))
                .context("missing MSI wizard")?;
            assert_eq!(action["Type"].as_int(), Some(2));
            assert_eq!(action["Source"].as_str(), Some("RsiWizard"));
            assert_eq!(
                action["Target"].as_str(),
                Some(r#"msi-ui "[OriginalDatabase]""#)
            );
            let exe = root.join("RsiWizard.tmp");
            io::copy(
                &mut db.read_stream("Binary.RsiWizard")?,
                &mut std::fs::File::create_new(&exe)?,
            )?;
            let cmd = wide(format!(
                r#""{}" msi-ui "{}""#,
                exe.display(),
                installer.display()
            ));
            (exe, cmd)
        } else {
            (
                installer.to_owned(),
                wide(format!("\"{}\" {args}", installer.display())),
            )
        };
        // SAFETY: explicitly named private desktop, mutable command line, and
        // double-NUL environment remain valid until CreateProcessW returns.
        let ok = unsafe {
            CreateProcessW(
                wide(exe).as_ptr(),
                command.as_mut_ptr(),
                ptr::null(),
                ptr::null(),
                0,
                CREATE_NO_WINDOW | CREATE_UNICODE_ENVIRONMENT,
                environment.as_ptr().cast(),
                wide(root).as_ptr(),
                &startup,
                &mut process,
            )
        };
        ensure!(ok != 0, "{}", io::Error::last_os_error());
        Ok(Self(process))
    }

    fn owns(&self, hwnd: HWND) -> bool {
        let mut pid = 0;
        !hwnd.is_null()
            && unsafe { GetWindowThreadProcessId(hwnd, &mut pid) } != 0
            && pid == self.0.dwProcessId
            && unsafe { WaitForSingleObject(self.0.hProcess, 0) } == WAIT_TIMEOUT
    }

    fn observe(&self, title: &str) -> Result<(HWND, Frame)> {
        let title = wide(title);
        let deadline = Instant::now() + Duration::from_secs(30);
        let mut previous = None;
        let mut stable = Instant::now();
        loop {
            ensure!(
                unsafe { WaitForSingleObject(self.0.hProcess, 0) } == WAIT_TIMEOUT,
                "Wizard exited early"
            );
            ensure!(
                Instant::now() < deadline,
                "No stable wizard and webview: {previous:?}"
            );
            // The title includes a per-test UUID and only this process's own
            // window and Wry container are inspected.
            let hwnd = unsafe { FindWindowW(ptr::null(), title.as_ptr()) };
            let mut valid = false;
            if self.owns(hwnd) {
                let view =
                    unsafe { FindWindowExW(hwnd, ptr::null_mut(), w!("WRY_WEBVIEW"), ptr::null()) };
                if self.owns(view) {
                    let mut outer = RECT::default();
                    let mut client = RECT::default();
                    let mut control = RECT::default();
                    unsafe {
                        ensure!(GetWindowRect(hwnd, &mut outer) != 0);
                        ensure!(GetClientRect(hwnd, &mut client) != 0);
                        ensure!(GetClientRect(view, &mut control) != 0);
                    }
                    let frame = Frame {
                        style: unsafe { GetWindowLongW(hwnd, GWL_STYLE) } as u32,
                        width: client.right,
                        height: client.bottom,
                        horizontal: outer.right - outer.left - client.right,
                        vertical: outer.bottom - outer.top - client.bottom,
                    };
                    if client.right > 300
                        && client.bottom > 200
                        && client.right == control.right
                        && client.bottom == control.bottom
                    {
                        valid = true;
                        if previous != Some((hwnd, view, frame)) {
                            previous = Some((hwnd, view, frame));
                            stable = Instant::now();
                        } else if stable.elapsed() >= Duration::from_secs(1) {
                            return Ok((hwnd, frame));
                        }
                    }
                }
            }
            if !valid {
                previous = None;
            }
            thread::sleep(Duration::from_millis(75));
        }
    }

    fn check_resize(&self, hwnd: HWND, title: &str, original: Frame) -> Result<()> {
        // SetWindowPos takes outer dimensions. Use the measured frame in
        // this thread's DPI context, not a hard-coded scale or border size.
        for (dw, dh) in [(80, 48), (0, 0)] {
            let width = original.width + dw;
            let height = original.height + dh;
            ensure!(self.owns(hwnd), "Wizard window changed");
            // SAFETY: resize only this test's window on the private desktop.
            // No activation, cursor movement, or simulated pointer input.
            let ok = unsafe {
                SetWindowPos(
                    hwnd,
                    ptr::null_mut(),
                    0,
                    0,
                    width + original.horizontal,
                    height + original.vertical,
                    SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS,
                )
            };
            ensure!(ok != 0, "{}", io::Error::last_os_error());
            // observe waits for the WebView and client rects to agree.
            // Fractional DPI conversion can round the outer edges by a pixel.
            let (current, resized) = self.observe(title)?;
            ensure!(current == hwnd, "Wizard window replaced during resize");
            ensure!(
                resized.width.abs_diff(width) <= 1 && resized.height.abs_diff(height) <= 1,
                "Expected client and WebView {width}x{height}, got {resized:?}"
            );
            ensure!(unsafe { IsZoomed(hwnd) } == 0, "Unexpected maximization");
        }
        Ok(())
    }

    fn command(&self, hwnd: HWND, message: u32, command: u32) -> Result<()> {
        ensure!(self.owns(hwnd), "Wizard window changed");
        // SAFETY: only value parameters, synchronously addressed to this test
        // wizard on the private desktop. Never inject physical input.
        unsafe {
            ensure!(
                SendMessageTimeoutW(
                    hwnd,
                    message,
                    command as usize,
                    0,
                    SMTO_ABORTIFHUNG,
                    5000,
                    ptr::null_mut()
                ) != 0,
                "Window message {message:x} timed out"
            );
        }
        Ok(())
    }

    fn close(&self, hwnd: HWND) -> Result<()> {
        ensure!(self.owns(hwnd), "Wizard window changed");
        // SAFETY: single close request to this live process's verified window.
        unsafe {
            ensure!(PostMessageW(hwnd, WM_CLOSE, 0, 0) != 0);
        }
        self.wait_for_exit(10_000)
    }

    fn wait_for_exit(&self, timeout: u32) -> Result<()> {
        // SAFETY: the handle belongs to this live guard for the entire wait.
        unsafe {
            ensure!(
                WaitForSingleObject(self.0.hProcess, timeout) == WAIT_OBJECT_0,
                "Timed out waiting for process to exit"
            );
            let mut status = 1;
            ensure!(
                GetExitCodeProcess(self.0.hProcess, &mut status) != 0 && status == 0,
                "Wizard exit {status}"
            );
        }
        Ok(())
    }
}

impl Drop for Wizard {
    fn drop(&mut self) {
        // SAFETY: error cleanup is bounded and uses only the original child
        // handle, never a PID lookup or a wildcard process termination.
        unsafe {
            if WaitForSingleObject(self.0.hProcess, 0) == WAIT_TIMEOUT {
                TerminateProcess(self.0.hProcess, 1);
                WaitForSingleObject(self.0.hProcess, 3000);
            }
            CloseHandle(self.0.hThread);
            CloseHandle(self.0.hProcess);
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Frame {
    style: u32,
    width: i32,
    height: i32,
    horizontal: i32,
    vertical: i32,
}

#[test]
#[ignore = "opens the embedded MSI wizard on a private desktop and cancels before installation"]
fn signed_msi_embedded_wizard_cancel() -> Result<()> {
    let temp = tempfile::Builder::new().prefix("RSI MSI ").tempdir()?;
    let root = temp.path();
    let name = format!("RSIMsi{}", uuid::Uuid::new_v4().simple());
    author(
        root,
        "init",
        &[
            "--id",
            &name,
            "--name",
            &name,
            "--language",
            "en",
            "--package-format",
            "msi",
            "--scope",
            "user",
        ],
        "",
    )?;
    author(root, "eula", &["--standard"], "")?;
    author(
        root,
        "apply",
        &[],
        r#"{"theme":{"chromeless":true,"resizable":false}}"#,
    )?;
    let pair = author(root, "build", &["--both"], "")?;
    let report = &pair["msi"];
    let package = Path::new(report["output"].as_str().context("missing MSI path")?);
    ensure!(package.extension() == Some(OsStr::new("msi")));
    let code = wide(report["product_code"].as_str().context("no product code")?);
    // SAFETY: code is a NUL-terminated GUID for the unique per-test product.
    let state = || unsafe { MsiQueryProductStateW(code.as_ptr()) };
    ensure!(state() == INSTALLSTATE_UNKNOWN);
    let mut desktop = Desktop::new()?;
    let exe = Path::new(pair["exe"]["output"].as_str().context("missing EXE path")?);
    let frame = compare_pair(exe, package, root, &mut desktop, &format!("{name} Setup"))?;
    assert_eq!(frame.style & (WS_THICKFRAME | WS_MAXIMIZEBOX), 0);
    assert_eq!(state(), INSTALLSTATE_UNKNOWN);
    drop(desktop);
    // WebView2 may hold its private profile briefly after the host exits.
    // Let it finish so deleting this test's temp directory also removes
    // the extracted wizard and signed MSI.
    let profile = root.join("RSInstaller");
    for _ in 0..50 {
        if !profile.try_exists()? || std::fs::remove_dir_all(&profile).is_ok() {
            break;
        }
        thread::sleep(Duration::from_millis(100));
    }
    temp.close()?;
    Ok(())
}

fn compare_pair(
    exe: &Path,
    msi: &Path,
    root: &Path,
    desktop: &mut Desktop,
    title: &str,
) -> Result<Frame> {
    let mut observe = |package: &Path| -> Result<Frame> {
        let wizard = Wizard::launch(package, root, desktop, false)?;
        let (hwnd, frame) = wizard.observe(title)?;
        wizard.close(hwnd)?;
        Ok(frame)
    };
    let exe_frame = observe(exe)?;
    let msi_frame = observe(msi)?;
    assert_eq!(exe_frame, msi_frame);
    Ok(exe_frame)
}

#[test]
#[ignore = "runs a private Studio installation on an isolated Windows desktop"]
fn reinstall_closes_a_running_studio_window() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    let name = format!("RsiStudioTest{}", uuid::Uuid::new_v4().simple());
    author(root, "init", &["--id", &name, "--name", &name], "")?;
    author(
        root,
        "apply",
        &[],
        &json!({
            "register_uninstaller":false,
            "autoupdate":{"executable":"rsi.exe", "force_close":false}
        })
        .to_string(),
    )?;
    std::fs::copy(env!("CARGO_BIN_EXE_rsi"), root.join("payload/rsi.exe"))?;
    let build = author(root, "build", &[], "")?;
    let setup = Path::new(build["output"].as_str().context("missing setup")?);
    let mut desktop = Desktop::new()?;
    let install = |desktop: &mut Desktop, args: &str| {
        let command = format!("install --silent --log setup.jsonl {args}");
        Wizard::launch_with_args(setup, root, desktop, false, &command)?
            .wait_for_exit(60_000)
            .with_context(|| std::fs::read_to_string(root.join("setup.jsonl")).unwrap_or_default())
    };
    install(&mut desktop, "--mode install")?;
    let app = root.join("Programs").join(&name).join("rsi.exe");
    assert!(app.is_file());
    let studio = Wizard::launch(&app, root, &mut desktop, false)?;
    studio.observe("RS Installer Studio")?;
    install(&mut desktop, "--mode reinstall")?;
    studio.wait_for_exit(1_000).context("Studio close")?;
    assert!(app.is_file());
    Ok(())
}

// Release smoke check, opt in by pointing RSI_STUDIO_DIST at the directory
// just built by examples/studio/build.ps1. Never click through installation.
#[test]
#[ignore = "optional smoke test for a locally built Studio release pair"]
fn studio_release_frames() -> Result<()> {
    let Some(folder) = env::var_os("RSI_STUDIO_DIST") else {
        return Ok(());
    };
    let folder = std::path::absolute(folder)?;
    let stem = format!("dev.pnpcrow.rs-installer-{}", env!("CARGO_PKG_VERSION"));
    let exe = folder.join(format!("{stem}-setup.exe"));
    let msi = folder.join(format!("{stem}-user.msi"));
    let root = tempfile::tempdir()?;
    // The signed Studio installer now chooses its initial language from
    // the existing installation or the user's Windows display language.
    let plan = Command::new(env!("CARGO_BIN_EXE_rsi"))
        .arg("plan")
        .arg(&exe)
        .output()?;
    ensure!(
        plan.status.success(),
        "{}",
        String::from_utf8_lossy(&plan.stderr)
    );
    let plan: Value = serde_json::from_slice(&plan.stdout)?;
    let title = match plan["language"].as_str() {
        Some("ko") => "RS Installer Studio 설치",
        Some("en") => "RS Installer Studio Setup",
        other => anyhow::bail!("Unexpected Studio wizard language {other:?}"),
    };
    let frame = compare_pair(&exe, &msi, root.path(), &mut Desktop::new()?, title)?;
    eprintln!("EXE and MSI release wizard: {frame:?}");
    Ok(())
}

#[test]
#[ignore = "requires a Windows session and WebView2, creates signed wizards on a private desktop"]
fn signed_wizard_native_and_chromeless_frames() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    let name = format!("RSIFrame{}", uuid::Uuid::new_v4().simple());
    let title = format!("{name} Setup");
    author(
        root,
        "init",
        &["--id", &name, "--name", &name, "--language", "en"],
        "",
    )?;
    let mut desktop = Desktop::new()?;
    let mut measure = |chromeless: bool, resizable: bool| -> Result<Frame> {
        let patch = json!({"register_uninstaller":false,
            "theme":{"chromeless":chromeless,"resizable":resizable}});
        let p = author(root, "apply", &[], &patch.to_string())?;
        assert_eq!(p["theme"]["chromeless"], chromeless);
        assert_eq!(p["theme"]["resizable"], resizable);
        let report = author(root, "build", &[], "")?;
        ensure!(
            report["signature"]["certificate_sha256"]
                .as_str()
                .is_some_and(|s| s.len() == 64)
        );
        let exe = Path::new(report["output"].as_str().context("No setup.exe")?);
        let home = root.join(format!("custom-{chromeless}-resize-{resizable}"));
        std::fs::create_dir(&home)?;
        // Also exercise a shortcut requesting a maximized fixed-size wizard.
        let wizard = Wizard::launch(exe, &home, &mut desktop, !resizable)?;
        let (hwnd, frame) = wizard.observe(&title)?;
        eprintln!("chromeless={chromeless} resizable={resizable} {frame:?}");
        assert_eq!(frame.style & WS_THICKFRAME != 0, resizable);
        assert_eq!(frame.style & WS_MAXIMIZEBOX != 0, resizable);
        assert_ne!(frame.style & WS_MINIMIZEBOX, 0);
        assert_eq!(unsafe { IsZoomed(hwnd) }, 0, "initial window state");
        if resizable {
            wizard.check_resize(hwnd, &title, frame)?;
            wizard.command(hwnd, WM_SYSCOMMAND, SC_MAXIMIZE)?;
            assert_ne!(unsafe { IsZoomed(hwnd) }, 0, "normal maximize command");
            wizard.command(hwnd, WM_SYSCOMMAND, SC_RESTORE)?;
        } else {
            wizard.command(hwnd, WM_NCLBUTTONDBLCLK, HTCAPTION)?;
            assert_eq!(unsafe { IsZoomed(hwnd) }, 0, "title bar double-click");
            wizard.command(hwnd, WM_SYSCOMMAND, SC_MAXIMIZE)?;
            assert_eq!(unsafe { IsZoomed(hwnd) }, 0, "maximize system command");
            wizard.command(hwnd, WM_SYSCOMMAND, SC_SIZE)?;
            wizard.command(hwnd, WM_SYSCOMMAND, SC_MINIMIZE)?;
            assert_ne!(unsafe { IsIconic(hwnd) }, 0, "minimization");
            wizard.command(hwnd, WM_SYSCOMMAND, SC_RESTORE)?;
            assert_eq!(unsafe { IsIconic(hwnd) }, 0, "restore");
            let (_, restored) = wizard.observe(&title)?;
            assert_eq!(
                (restored.width, restored.height),
                (frame.width, frame.height)
            );
        }
        wizard.close(hwnd)?;
        ensure!(
            !home.join("Programs").join(&name).try_exists()?,
            "Unexpected installation"
        );
        Ok(frame)
    };
    for resizable in [false, true] {
        let native = measure(false, resizable)?;
        let custom = measure(true, resizable)?;
        assert_eq!(native.style & WS_CAPTION, WS_CAPTION);
        // Tao handles WM_NCCALCSIZE itself. Measure the actual non-client
        // title bar as well as the client area shared by both window styles.
        assert!(native.vertical - native.horizontal > 8);
        assert!(custom.vertical - custom.horizontal <= 8);
        assert!(native.vertical > custom.vertical);
        assert_eq!((native.width, native.height), (custom.width, custom.height));
    }
    Ok(())
}
