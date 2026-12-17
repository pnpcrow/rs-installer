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
            GetWindowThreadProcessId, PostMessageW, SW_HIDE, WM_CLOSE, WS_CAPTION,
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
    fn launch(exe: &Path, root: &Path, desktop: &mut Desktop) -> Result<Self> {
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
            wShowWindow: SW_HIDE as u16,
            ..Default::default()
        };
        let mut process = PROCESS_INFORMATION::default();
        let mut command = wide(format!("\"{}\"", exe.display()));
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

    fn close(&self, hwnd: HWND) -> Result<()> {
        ensure!(self.owns(hwnd), "Wizard window changed");
        // SAFETY: single close request to this live process's verified window.
        unsafe {
            ensure!(PostMessageW(hwnd, WM_CLOSE, 0, 0) != 0);
            ensure!(
                WaitForSingleObject(self.0.hProcess, 10_000) == WAIT_OBJECT_0,
                "WM_CLOSE timeout"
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
#[ignore = "requires a Windows session and WebView2, creates two signed wizards on a private desktop"]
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
    let mut measure = |chromeless| -> Result<Frame> {
        let mut patch = json!({"register_uninstaller":false});
        if chromeless {
            patch["theme"] = json!({"chromeless": true});
        }
        let p = author(root, "apply", &[], &patch.to_string())?;
        assert_eq!(p["theme"]["chromeless"], chromeless);
        let report = author(root, "build", &[], "")?;
        ensure!(
            report["signature"]["certificate_sha256"]
                .as_str()
                .is_some_and(|s| s.len() == 64)
        );
        let exe = Path::new(report["output"].as_str().context("No setup.exe")?);
        let home = root.join(if chromeless { "custom" } else { "native" });
        std::fs::create_dir(&home)?;
        let wizard = Wizard::launch(exe, &home, &mut desktop)?;
        let (hwnd, frame) = wizard.observe(&title)?;
        wizard.close(hwnd)?;
        ensure!(
            !home.join("Programs").join(&name).try_exists()?,
            "Unexpected installation"
        );
        Ok(frame)
    };
    let native = measure(false)?;
    let custom = measure(true)?;
    eprintln!("native={native:?} chromeless={custom:?}");
    assert_eq!(native.style & WS_CAPTION, WS_CAPTION);
    // Tao keeps resize styles on top-level borderless windows and handles
    // WM_NCCALCSIZE itself. Measure the actual non-client title bar as well.
    assert!(native.vertical - native.horizontal > 8);
    assert!(custom.vertical - custom.horizontal <= 8);
    assert!(native.vertical > custom.vertical);
    Ok(())
}
