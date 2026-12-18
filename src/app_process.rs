//! Interactive application maintenance. The caller verifies ownership and hashes of these paths.
//! Never pass PIDs from a plan back in as authority to close applications.

pub use platform::{check_session, running, shutdown};

#[cfg(not(windows))]
mod platform {
    use anyhow::{Result, bail};
    use std::path::PathBuf;

    pub fn check_session() -> Result<()> {
        bail!("Application updates require a Windows desktop session")
    }

    pub fn running(_: &[PathBuf]) -> Result<Vec<u32>> {
        bail!("Application updates require Windows")
    }

    pub fn shutdown(_: &[PathBuf], _: u32, _: bool) -> Result<Vec<u32>> {
        bail!("Application updates require Windows")
    }
}

#[cfg(windows)]
mod platform {
    use anyhow::{Context, Result, bail, ensure};
    use std::{
        collections::{BTreeMap, BTreeSet},
        ffi::OsString,
        io,
        os::windows::{
            ffi::OsStringExt,
            io::{AsRawHandle, FromRawHandle, OwnedHandle},
        },
        path::{Path, PathBuf},
        ptr, thread,
        time::{Duration, Instant},
    };
    use windows_sys::Win32::{
        Foundation::{
            CompareObjectHandles, ERROR_INVALID_PARAMETER, ERROR_NO_MORE_FILES, HANDLE, HWND,
            INVALID_HANDLE_VALUE, LPARAM, STILL_ACTIVE, WAIT_OBJECT_0, WAIT_TIMEOUT,
        },
        Security::{
            GetLengthSid, GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TOKEN_USER,
            TokenElevation, TokenSessionId, TokenUser,
        },
        System::{
            Diagnostics::ToolHelp::{
                CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
                TH32CS_SNAPPROCESS,
            },
            Threading::{
                GetCurrentProcess, GetCurrentProcessId, GetExitCodeProcess, OpenProcess,
                OpenProcessToken, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE,
                PROCESS_TERMINATE, QueryFullProcessImageNameW, TerminateProcess,
                WaitForSingleObject,
            },
        },
        UI::WindowsAndMessaging::{
            EnumWindows, GW_OWNER, GWL_EXSTYLE, GetWindow, GetWindowLongW,
            GetWindowThreadProcessId, IsWindowVisible, PostMessageW, WM_CLOSE, WS_EX_NOACTIVATE,
            WS_EX_TOOLWINDOW,
        },
    };

    /// Only used for newly acquired owned handles, never pseudo-handles.
    fn owned(raw: HANDLE) -> io::Result<OwnedHandle> {
        if raw.is_null() || raw == INVALID_HANDLE_VALUE {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: each successful Open*/Create* result is transferred here once.
        Ok(unsafe { OwnedHandle::from_raw_handle(raw) })
    }

    struct Identity {
        sid: Vec<u8>,
        session: u32,
        elevated: bool,
    }

    impl Identity {
        fn read(process: HANDLE) -> Result<Self> {
            let mut raw = ptr::null_mut();
            // SAFETY: process is borrowed from a live handle or GetCurrentProcess.
            if unsafe { OpenProcessToken(process, TOKEN_QUERY, &mut raw) } == 0 {
                return Err(io::Error::last_os_error().into());
            }
            let token = owned(raw)?;
            // Pointer alignment for TOKEN_USER, with space for the embedded SID.
            let query = |class, buffer: &mut [usize; 32]| -> io::Result<()> {
                let mut written = 0;
                // Fixed-size token classes can require the exact structure size.
                let length = if class == TokenSessionId {
                    size_of::<u32>()
                } else if class == TokenElevation {
                    size_of::<TOKEN_ELEVATION>()
                } else {
                    size_of_val(buffer)
                };
                // SAFETY: every length is within the writable buffer.
                if unsafe {
                    GetTokenInformation(
                        token.as_raw_handle(),
                        class,
                        buffer.as_mut_ptr().cast(),
                        length as u32,
                        &mut written,
                    )
                } == 0
                {
                    return Err(io::Error::last_os_error());
                }
                Ok(())
            };
            let mut buffer = [0; 32];
            query(TokenUser, &mut buffer).context("TokenUser")?;
            // SAFETY: on success TokenUser returns a TOKEN_USER pointing into the
            // buffer. Copy the valid SID before making the next token query.
            let sid = unsafe {
                let sid = (*buffer.as_ptr().cast::<TOKEN_USER>()).User.Sid;
                std::slice::from_raw_parts(sid.cast::<u8>(), GetLengthSid(sid) as usize).to_vec()
            };
            query(TokenSessionId, &mut buffer).context("TokenSessionId")?;
            // SAFETY: TokenSessionId is a DWORD and TokenElevation a TOKEN_ELEVATION.
            let session = unsafe { *buffer.as_ptr().cast::<u32>() };
            query(TokenElevation, &mut buffer).context("TokenElevation")?;
            let elevated =
                unsafe { (*buffer.as_ptr().cast::<TOKEN_ELEVATION>()).TokenIsElevated != 0 };
            Ok(Self {
                sid,
                session,
                elevated,
            })
        }

        fn current() -> Result<Self> {
            let user = Self::read(unsafe { GetCurrentProcess() })?;
            ensure!(
                user.session != 0 && !user.elevated,
                "Run automatic updates as a non-elevated interactive user"
            );
            Ok(user)
        }
    }

    pub fn check_session() -> Result<()> {
        Identity::current().map(|_| ())
    }

    fn alive(handle: &OwnedHandle) -> io::Result<bool> {
        // SAFETY: all retained process handles have SYNCHRONIZE.
        match unsafe { WaitForSingleObject(handle.as_raw_handle(), 0) } {
            WAIT_TIMEOUT => Ok(true),
            WAIT_OBJECT_0 => Ok(false),
            _ => Err(io::Error::last_os_error()),
        }
    }

    fn reopen(pid: u32, original: &OwnedHandle, access: u32) -> Result<OwnedHandle> {
        let handle = owned(unsafe { OpenProcess(access, 0, pid) })?;
        // SAFETY: both handles are live. Never trust a PID alone when
        // requesting additional rights, even between consecutive opens.
        ensure!(
            unsafe { CompareObjectHandles(original.as_raw_handle(), handle.as_raw_handle()) } != 0,
            "Application process changed during update"
        );
        Ok(handle)
    }

    type Processes = BTreeMap<u32, OwnedHandle>;

    struct Targets {
        user: Identity,
        names: BTreeSet<String>,
        paths: BTreeSet<PathBuf>,
    }

    impl Targets {
        fn new(executables: &[PathBuf]) -> Result<Self> {
            let user = Identity::current()?;
            let mut paths = BTreeSet::new();
            let mut names = BTreeSet::new();
            for exe in executables {
                ensure!(
                    exe.is_absolute() && exe.is_file(),
                    "Invalid update executable"
                );
                let path = exe.canonicalize()?;
                let name = path.file_name().context("Invalid update executable")?;
                names.insert(name.to_string_lossy().to_lowercase());
                paths.insert(path);
            }
            Ok(Self { user, names, paths })
        }

        fn matches(&self, handle: &OwnedHandle) -> Result<bool> {
            let mut buffer = vec![0u16; 32768];
            let mut len = buffer.len() as u32;
            let raw = handle.as_raw_handle();
            // SAFETY: len specifies the capacity in wide characters.
            if unsafe { QueryFullProcessImageNameW(raw, 0, buffer.as_mut_ptr(), &mut len) } == 0 {
                return Err(io::Error::last_os_error().into());
            }
            let image = PathBuf::from(OsString::from_wide(&buffer[..len as usize]));
            // Only resolve local images with a candidate path, never probe a
            // network path or follow a similarly named program elsewhere.
            if !self.paths.iter().any(|p| same_path(p, &image))
                || !self.paths.contains(&image.canonicalize()?)
            {
                return Ok(false);
            }
            let owner = Identity::read(raw)?;
            if owner.session != self.user.session || owner.sid != self.user.sid {
                return Ok(false);
            }
            ensure!(
                !owner.elevated,
                "Close the elevated application before updating"
            );
            Ok(true)
        }

        fn inspect(&self, pid: u32) -> Result<Option<OwnedHandle>> {
            // A same-named service may allow image queries but deny SYNCHRONIZE.
            // Only request a wait handle after checking path, session and user.
            let query =
                match owned(unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) }) {
                    Ok(handle) => handle,
                    Err(e) if e.raw_os_error() == Some(ERROR_INVALID_PARAMETER as i32) => {
                        return Ok(None);
                    }
                    Err(e) => return Err(e.into()),
                };
            let result = self.matches(&query).and_then(|matched| {
                if !matched {
                    return Ok(None);
                }
                let wait = reopen(pid, &query, PROCESS_SYNCHRONIZE)?;
                Ok(alive(&wait)?.then_some(wait))
            });
            // The snapshot may outlive a process. Ignore a failed lookup only
            // when the original process handle confirms it has already exited.
            let mut status = 0;
            if result.is_err()
                && unsafe { GetExitCodeProcess(query.as_raw_handle(), &mut status) } != 0
                && status != STILL_ACTIVE as u32
            {
                return Ok(None);
            }
            result
        }

        fn scan(&self) -> Result<Processes> {
            let mut found = Processes::new();
            // SAFETY: the snapshot stays open throughout enumeration. Windows
            // requires the structure size initialized before Process32FirstW.
            let snapshot = owned(unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) })?;
            let mut entry = PROCESSENTRY32W {
                dwSize: size_of::<PROCESSENTRY32W>() as u32,
                ..Default::default()
            };
            let me = unsafe { GetCurrentProcessId() };
            let mut more = unsafe { Process32FirstW(snapshot.as_raw_handle(), &mut entry) };
            while more != 0 {
                let pid = entry.th32ProcessID;
                let name = entry
                    .szExeFile
                    .split(|v| *v == 0)
                    .next()
                    .unwrap_or_default();
                // Name is only a prefilter. All decisions use the live image and token.
                if pid != 0
                    && pid != me
                    && self
                        .names
                        .contains(&String::from_utf16_lossy(name).to_lowercase())
                    && let Some(handle) = self
                        .inspect(pid)
                        .with_context(|| format!("Cannot inspect PID {pid}"))?
                {
                    found.insert(pid, handle);
                }
                more = unsafe { Process32NextW(snapshot.as_raw_handle(), &mut entry) };
            }
            let error = io::Error::last_os_error();
            if error.raw_os_error() != Some(ERROR_NO_MORE_FILES as i32) {
                return Err(error.into());
            }
            Ok(found)
        }
    }

    fn same_path(canonical: &Path, image: &Path) -> bool {
        let a = canonical.to_string_lossy();
        let b = image.to_string_lossy();
        a.trim_start_matches(r"\\?\").to_lowercase() == b.trim_start_matches(r"\\?\").to_lowercase()
    }

    #[test]
    fn other_sessions_and_users_are_not_targets() -> Result<()> {
        // Inspect this test binary read-only, simulating another session or
        // user with a matching executable path. No change to the real token.
        let mut targets = Targets {
            user: Identity::read(unsafe { GetCurrentProcess() })?,
            names: BTreeSet::new(),
            paths: BTreeSet::from([std::env::current_exe()?.canonicalize()?]),
        };
        let pid = unsafe { GetCurrentProcessId() };
        targets.user.session ^= 1;
        assert!(targets.inspect(pid)?.is_none());
        targets.user.session ^= 1;
        targets.user.sid.clear();
        assert!(targets.inspect(pid)?.is_none());
        Ok(())
    }

    pub fn running(executables: &[PathBuf]) -> Result<Vec<u32>> {
        Ok(Targets::new(executables)?.scan()?.into_keys().collect())
    }

    struct Pending {
        handle: OwnedHandle,
        found: Instant,
        notified: bool,
        forced: bool,
    }

    struct Requests<'a> {
        pending: &'a BTreeMap<u32, Pending>,
        sent: BTreeSet<u32>,
        visible: bool,
    }

    unsafe extern "system" fn close_window(window: HWND, data: LPARAM) -> i32 {
        // SAFETY: EnumWindows is synchronous. The borrowed table and handles
        // remain valid until enumeration completes, including for hidden windows.
        let requests = unsafe { &mut *(data as *mut Requests<'_>) };
        let mut pid = 0;
        if unsafe { GetWindowThreadProcessId(window, &mut pid) } != 0
            && let Some(p) = requests.pending.get(&pid)
            && !p.notified
            && !p.forced
            // Toolkits such as Tao use a technically visible tool window for
            // their event queue. Closing it would strand the app's quit event.
            && unsafe { GetWindow(window, GW_OWNER) }.is_null()
            && unsafe { GetWindowLongW(window, GWL_EXSTYLE) } as u32
                & (WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW) == 0
            && (unsafe { IsWindowVisible(window) } != 0) == requests.visible
            && (requests.visible || p.found.elapsed() >= Duration::from_millis(500))
            && alive(&p.handle).unwrap_or(false)
            && unsafe { PostMessageW(window, WM_CLOSE, 0, 0) } != 0
        {
            requests.sent.insert(pid);
        }
        1
    }

    fn force(pid: u32, original: &OwnedHandle) -> Result<()> {
        // Ask for termination rights only after the grace period. The original
        // validated handle stays open and must identify the exact same object.
        let handle = reopen(pid, original, PROCESS_TERMINATE)?;
        if unsafe { TerminateProcess(handle.as_raw_handle(), 1) } == 0 {
            let error = io::Error::last_os_error();
            if alive(original)? {
                return Err(error.into());
            }
        }
        Ok(())
    }

    pub fn shutdown(
        executables: &[PathBuf],
        timeout_secs: u32,
        force_close: bool,
    ) -> Result<Vec<u32>> {
        ensure!(
            (1..=120).contains(&timeout_secs),
            "Invalid application close timeout"
        );
        let targets = Targets::new(executables)?;
        let grace = Duration::from_secs(timeout_secs.into());
        let start = Instant::now();
        let mut pending = BTreeMap::new();
        let mut targeted = BTreeSet::new();
        let mut quiet = false;
        loop {
            let mut fresh = targets.scan()?;
            fresh.retain(|pid, _| !pending.contains_key(pid));
            for (pid, handle) in fresh {
                pending.insert(
                    pid,
                    Pending {
                        handle,
                        found: Instant::now(),
                        notified: false,
                        forced: false,
                    },
                );
            }
            // The process can appear in the snapshot before its first window.
            // Retry delivery until successful, but never dismiss save prompts
            // created in response to an earlier WM_CLOSE.
            // Closing a toolkit's hidden message window alongside its main
            // window can break the event loop that handles the close request.
            // Give newly started apps a chance to show their main window.
            for visible in [true, false] {
                if !pending.values().any(|p| !p.notified && !p.forced) {
                    break;
                }
                let mut requests = Requests {
                    pending: &pending,
                    sent: BTreeSet::new(),
                    visible,
                };
                // SAFETY: the callback only borrows this table during EnumWindows.
                if unsafe {
                    EnumWindows(Some(close_window), ptr::from_mut(&mut requests) as LPARAM)
                } == 0
                {
                    return Err(io::Error::last_os_error().into());
                }
                for pid in requests.sent {
                    targeted.insert(pid);
                    pending.get_mut(&pid).unwrap().notified = true;
                }
            }
            let mut exited = Vec::new();
            for (&pid, p) in &mut pending {
                if !alive(&p.handle)? {
                    exited.push(pid);
                } else if force_close && !p.forced && p.found.elapsed() >= grace {
                    force(pid, &p.handle).with_context(|| format!("Cannot close PID {pid}"))?;
                    targeted.insert(pid);
                    p.forced = true;
                }
            }
            for pid in exited {
                pending.remove(&pid);
            }
            if pending.is_empty() && quiet {
                return Ok(targeted.into_iter().collect());
            }
            quiet = pending.is_empty();
            // Bound restarts and asynchronous TerminateProcess completion. A
            // late respawn never loses its grace period to the global deadline.
            let extra = if force_close {
                Duration::from_secs(3)
            } else {
                Duration::from_millis(250)
            };
            if start.elapsed() >= grace + extra {
                bail!(
                    "앱을 종료하고 다시 시도하세요. The application is still running or restarting. Close it and try again."
                );
            }
            thread::sleep(Duration::from_millis(100));
        }
    }
}

#[cfg(all(windows, test))]
mod tests {
    use super::*;
    use anyhow::{Result, ensure};
    use std::{
        env, fs,
        process::Command,
        ptr, thread,
        time::{Duration, Instant},
    };
    use windows_sys::{Win32::UI::WindowsAndMessaging::*, core::w};

    #[test]
    #[ignore = "private child of close_only_our_test_processes"]
    fn fixture() -> Result<()> {
        let Some(ready) = env::var_os("RSI_TEST_APP_READY") else {
            return Ok(());
        };
        if env::var_os("RSI_TEST_DELAY_WINDOW").is_some() {
            fs::write(&ready, [])?;
            thread::sleep(Duration::from_millis(600));
        }
        // SAFETY: private, hidden, top-level static control on this thread.
        let hwnd = unsafe {
            CreateWindowExW(
                0,
                w!("STATIC"),
                ptr::null(),
                0,
                0,
                0,
                8,
                8,
                ptr::null_mut(),
                ptr::null_mut(),
                ptr::null_mut(),
                ptr::null(),
            )
        };
        ensure!(!hwnd.is_null());
        fs::write(ready, [])?;
        let start = Instant::now();
        let mut msg = MSG::default();
        let ignore = env::var_os("RSI_TEST_IGNORE_CLOSE").is_some();
        while start.elapsed() < Duration::from_secs(15) {
            if unsafe { PeekMessageW(&mut msg, hwnd, WM_CLOSE, WM_CLOSE, PM_REMOVE) } != 0
                && !ignore
            {
                unsafe { DestroyWindow(hwnd) };
                return Ok(());
            }
            thread::sleep(Duration::from_millis(20));
        }
        anyhow::bail!("Fixture timeout")
    }

    #[test]
    fn invalid_limits() {
        assert!(shutdown(&[], 0, false).is_err());
        assert!(shutdown(&[], 121, true).is_err());
    }

    #[test]
    #[ignore = "spawns and closes only private copies of the test binary in a temporary folder"]
    fn close_only_our_test_processes() -> Result<()> {
        check_session()?;
        let dir = tempfile::tempdir()?;
        let spawn = |name: &str, stubborn: bool, delayed: bool| -> Result<_> {
            let folder = dir.path().join(name);
            let exe = folder.join("rsi-process-fixture.exe");
            let ready = folder.join("ready");
            fs::create_dir(&folder)?;
            fs::copy(env::current_exe()?, &exe)?;
            let mut cmd = Command::new(&exe);
            cmd.args(["--exact", "app_process::tests::fixture", "--ignored"])
                .env("RSI_TEST_APP_READY", &ready);
            if stubborn {
                cmd.env("RSI_TEST_IGNORE_CLOSE", "1");
            }
            if delayed {
                cmd.env("RSI_TEST_DELAY_WINDOW", "1");
            }
            let mut child = cmd.spawn()?;
            let start = Instant::now();
            while !ready.is_file() {
                ensure!(child.try_wait()?.is_none() && start.elapsed() < Duration::from_secs(5));
                thread::sleep(Duration::from_millis(25));
            }
            Ok(([exe], child))
        };
        let (a, mut first) = spawn("테스트 앱", false, false)?;
        let (b, mut second) = spawn("other", true, false)?;
        assert_eq!(running(&a)?, [first.id()]);
        assert_eq!(shutdown(&a, 3, false)?, [first.id()]);
        assert!(first.wait()?.success());
        assert!(shutdown(&b, 1, false).is_err());
        assert_eq!(running(&b)?, [second.id()]);
        let start = Instant::now();
        assert_eq!(shutdown(&b, 1, true)?, [second.id()]);
        assert!(start.elapsed() >= Duration::from_secs(1));
        assert!(!second.wait()?.success());
        assert!(running(&b)?.is_empty());
        let (c, mut starting) = spawn("delayed", false, true)?;
        assert_eq!(shutdown(&c, 3, false)?, [starting.id()]);
        assert!(starting.wait()?.success());
        Ok(())
    }
}
