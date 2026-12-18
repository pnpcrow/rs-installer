//! Exercise signed setup.exe maintenance against disposable fixtures only.
#![cfg(windows)]

use anyhow::{Context, Result, ensure};
use command_group::CommandGroup;
use serde_json::{Value, json};
use std::{
    env, fs,
    io::{Read, Seek},
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    thread,
    time::{Duration, Instant},
};

const ARGS: [&str; 3] = ["--after-update", "one argument with spaces", "한글"];
const NOTICE: &str = "업데이트 전에 열려 있는 문서를 저장하세요.";
const NOTICE_FR: &str = "Enregistrez vos documents avant la mise à jour.";

fn command(program: &Path, scratch: &Path) -> Command {
    let mut cmd = Command::new(program);
    cmd.current_dir(scratch)
        .env_remove("RSI_SIGN_THUMBPRINT")
        .env_remove("RSI_TIMESTAMP_URL")
        .env("TEMP", scratch)
        .env("TMP", scratch)
        .env("LOCALAPPDATA", scratch)
        .creation_flags(0x0800_0000) // CREATE_NO_WINDOW
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    cmd
}

// Only ever stop children created by this test, using their open handles.
struct Owned(Child);
impl Owned {
    fn alive(&mut self) -> Result<bool> {
        Ok(self.0.try_wait()?.is_none())
    }
}
impl Drop for Owned {
    fn drop(&mut self) {
        if !matches!(self.0.try_wait(), Ok(Some(_))) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
}

fn wait_for(seconds: u64, mut ready: impl FnMut() -> Result<bool>) -> Result<()> {
    let deadline = Instant::now() + Duration::from_secs(seconds);
    while !ready()? {
        ensure!(Instant::now() < deadline, "timed out waiting for fixture");
        thread::sleep(Duration::from_millis(25));
    }
    Ok(())
}

// File-backed output avoids waiting on a pipe inherited by a restarted app.
fn run(cmd: &mut Command, expect_success: bool) -> Result<Value> {
    let scratch = cmd
        .get_current_dir()
        .context("missing test working directory")?;
    let mut stdout = tempfile::tempfile_in(scratch)?;
    let mut stderr = tempfile::tempfile_in(scratch)?;
    let mut process = Owned(
        cmd.stdout(stdout.try_clone()?)
            .stderr(stderr.try_clone()?)
            .spawn()?,
    );
    wait_for(60, || Ok(!process.alive()?))?;
    let status = process.0.wait()?;
    let mut diagnostics = String::new();
    stderr.rewind()?;
    stderr.read_to_string(&mut diagnostics)?;
    ensure!(
        status.success() == expect_success,
        "unexpected exit ({status}): {diagnostics}"
    );
    if !expect_success {
        // An ordinary CLI failure must be distinguishable from a crash.
        let error: Value = serde_json::from_str(diagnostics.lines().last().context("no error")?)?;
        ensure!(error["error"].is_string(), "expected a structured error");
        return Ok(error);
    }
    stdout.rewind()?;
    if stdout.metadata()?.len() == 0 {
        return Ok(Value::Null); // rustc
    }
    Ok(serde_json::from_reader(stdout)?)
}

fn compile(scratch: &Path, events: &Path, release: &str) -> Result<PathBuf> {
    let binary = scratch.join(format!("fixture-{release}.exe"));
    let rustc = env::var_os("RUSTC").unwrap_or_else(|| "rustc".into());
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/autoupdate_app.rs");
    run(
        command(Path::new(&rustc), scratch)
            .env("RSI_FIXTURE_EVENTS", events)
            .env("RSI_FIXTURE_RELEASE", release)
            .args(["--edition=2024", "-C", "debuginfo=0"])
            .arg(source)
            .arg("-o")
            .arg(&binary),
        true,
    )
    .context("compile headless test application")?;
    Ok(binary)
}

fn author(root: &Path, action: &str) -> Command {
    let mut cmd = command(Path::new(env!("CARGO_BIN_EXE_rsi")), root);
    cmd.arg(action).arg(root);
    cmd
}

fn build(
    root: &Path,
    binary: &Path,
    release: &str,
    force: bool,
    notice: &str,
    download: &Path,
) -> Result<PathBuf> {
    let manifest = root.join("installer.json");
    let mut p: Value = serde_json::from_slice(&fs::read(&manifest)?)?;
    p["app"]["version"] = json!(release);
    p["localization"] = json!({"auto_detect":false, "translations":{
        "fr":{"name":"Français","base":"en","strings":{"autoupdate.notice":NOTICE_FR}}
    }});
    p["register_uninstaller"] = json!(false);
    p["settings"] = json!({"files":["prefs.ini"]});
    p["autoupdate"] = json!({
        "executable":"app.exe", "args":ARGS, "notice":notice, "timeout_secs":1,"force_close":force
    });
    fs::write(manifest, serde_json::to_vec(&p)?)?;
    if release == "2.0.0" {
        fs::write(
            root.join("hooks.js"),
            r#"
            function afterInstall(ctx) {
                if (ctx.operation !== "update" || ctx.autoupdate !== true)
                    fail("expected automatic update context");
                writeFile("auto-context.txt", ctx.app.version);
                writeFile("auto-language.txt", ctx.language);
            }
        "#,
        )?;
    }
    let payload = root.join("payload");
    fs::create_dir_all(payload.join("bin"))?;
    fs::copy(binary, payload.join("app.exe"))?;
    fs::copy(binary, payload.join("bin/helper.exe"))?;
    fs::write(payload.join("prefs.ini"), format!("default {release}"))?;
    fs::write(payload.join("version.txt"), release)?;
    let built = run(&mut author(root, "build"), true)?;
    ensure!(
        built["signature"]["certificate_sha256"]
            .as_str()
            .is_some_and(|v| v.len() == 64)
    );
    fs::create_dir(download)?;
    let setup = download.join("setup.exe");
    fs::rename(built["output"].as_str().context("missing setup")?, &setup)?;
    Ok(setup)
}

fn hold(app: &Path, events: &Path) -> Result<Owned> {
    let mut child = Owned(command(app, events).arg("--hold").spawn()?);
    let marker = events.join(format!("{}.ready", child.0.id()));
    wait_for(10, || {
        ensure!(child.alive()?, "fixture exited before it became ready");
        Ok(marker.try_exists()?)
    })?;
    Ok(child)
}

fn launches(events: &Path) -> Result<Vec<PathBuf>> {
    let mut paths = Vec::new();
    for entry in fs::read_dir(events)? {
        let path = entry?.path();
        if path.extension().is_some_and(|ext| ext == "launch") {
            paths.push(path);
        }
    }
    Ok(paths)
}

fn verify_launch(events: &Path, dir: &Path, result: &Value) -> Result<PathBuf> {
    assert_eq!(result["action"], "update");
    assert_eq!(result["autoupdate"]["restarted"], true);
    wait_for(10, || Ok(!launches(events)?.is_empty()))?;
    let records = launches(events)?;
    assert_eq!(records.len(), 1);
    let pid = result["autoupdate"]["pid"]
        .as_u64()
        .context("missing restarted PID")?;
    assert_eq!(records[0], events.join(format!("{pid}.launch")));
    let record = fs::read_to_string(&records[0])?;
    let lines = record.lines().collect::<Vec<_>>();
    assert_eq!(lines.len(), 3 + ARGS.len());
    assert_eq!(lines[0], "v2");
    assert_eq!(
        fs::canonicalize(lines[1])?,
        fs::canonicalize(dir.join("app.exe"))?
    );
    assert_eq!(fs::canonicalize(lines[2])?, fs::canonicalize(dir)?);
    assert_eq!(&lines[3..], &ARGS);
    assert_eq!(fs::read_to_string(dir.join("auto-context.txt"))?, "2.0.0");
    Ok(records.into_iter().next().unwrap())
}

fn wait_for_updater(pid: u32) -> Result<()> {
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use windows_sys::Win32::{
        Foundation::WAIT_OBJECT_0,
        System::Threading::{
            GetExitCodeProcess, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
            PROCESS_SYNCHRONIZE, WaitForSingleObject,
        },
    };
    // SAFETY: request read-only wait/query access to the fixture's updater.
    let raw = unsafe {
        OpenProcess(
            PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
            0,
            pid,
        )
    };
    ensure!(!raw.is_null(), "cannot observe the fixture updater");
    // SAFETY: OpenProcess returned a new, non-null handle owned by this guard.
    let process = unsafe { OwnedHandle::from_raw_handle(raw) };
    // SAFETY: the process is held open throughout the bounded wait and exit-code query.
    let mut code = 0;
    unsafe {
        ensure!(
            WaitForSingleObject(process.as_raw_handle(), 60_000) == WAIT_OBJECT_0,
            "updater did not exit"
        );
        ensure!(
            GetExitCodeProcess(process.as_raw_handle(), &mut code) != 0,
            "cannot read updater exit code"
        );
    }
    ensure!(code == 0, "updater with closed pipes exited with {code}");
    Ok(())
}

#[test]
#[ignore = "builds and runs signed Windows installers with disposable app processes"]
fn signed_maintenance_closes_running_apps_without_relaunching() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let scratch = temp.path();
    let root = scratch.join("project");
    let dir = scratch.join("설치 위치");
    let events = scratch.join("events");
    let outside = scratch.join("unrelated");
    for path in [&root, &events, &outside] {
        fs::create_dir(path)?;
    }
    let id = format!("rsi.maintenance.{}", uuid::Uuid::new_v4().simple());
    run(
        author(&root, "init").args(["--id", &id, "--name", &id]),
        true,
    )?;
    let old = compile(scratch, &events, "v1")?;
    let new = compile(scratch, &events, "v2")?;
    let first = build(&root, &old, "1.0.0", true, "", &scratch.join("first"))?;
    let gentle = build(&root, &new, "1.1.0", false, "", &scratch.join("gentle"))?;
    let next = build(&root, &new, "1.1.0", true, "", &scratch.join("next"))?;
    let install = |setup: &Path| {
        let mut cmd = command(setup, scratch);
        cmd.args(["install", "--silent", "--dir"]).arg(&dir);
        cmd
    };
    assert_eq!(run(&mut install(&first), true)?["action"], "install");
    let app = dir.join("app.exe");
    let helper = dir.join("bin/helper.exe");
    let prefs = dir.join("prefs.ini");
    let version = dir.join("version.txt");
    fs::write(&prefs, "personal")?;
    fs::copy(&old, outside.join("app.exe"))?;
    let mut unrelated = hold(&outside.join("app.exe"), &events)?;

    for (mode, setup, expected) in [
        ("update", &next, "1.1.0"),
        ("repair", &next, "1.1.0"),
        ("reinstall", &next, "1.1.0"),
        ("rollback", &first, "1.0.0"),
    ] {
        let mut main = hold(&app, &events)?;
        let mut worker = hold(&helper, &events)?;
        let mut cmd = install(setup);
        cmd.args(["--mode", mode]);
        match mode {
            "update" => {
                run(
                    command(setup, scratch).args(["plan", "--dir"]).arg(&dir),
                    true,
                )?;
                ensure!(main.alive()? && worker.alive()?, "plan closed the app");
                // Headless instances do not handle WM_CLOSE. A package that
                // disallows force-close must leave the old installation intact.
                run(&mut install(&gentle), false)?;
                ensure!(main.alive()? && worker.alive()?);
                assert_eq!(fs::read_to_string(&version)?, "1.0.0");
            }
            "repair" => fs::remove_file(&version)?,
            "rollback" => {
                run(&mut cmd, false)?;
                ensure!(main.alive()? && worker.alive()?, "closed before consent");
                cmd.arg("--accept-rollback");
            }
            _ => {}
        }
        let result = run(&mut cmd, true).context(mode)?;
        assert_eq!(result["action"], mode);
        assert!(result["autoupdate"].is_null());
        ensure!(
            !main.alive()? && !worker.alive()?,
            "still running after {mode}"
        );
        ensure!(unrelated.alive()?, "{mode} stopped another installation");
        assert_eq!(fs::read_to_string(&version)?, expected);
        assert_eq!(fs::read_to_string(&prefs)?, "personal");
        ensure!(launches(&events)?.is_empty(), "{mode} relaunched the app");
    }
    ensure!(unrelated.alive()?);
    run(
        command(&first, scratch)
            .args(["uninstall", "--silent", "--dir"])
            .arg(&dir),
        true,
    )?;
    ensure!(launches(&events)?.is_empty());
    Ok(())
}

#[test]
#[ignore = "builds and runs signed Windows installers with disposable app processes"]
fn signed_autoupdate_stops_only_the_installed_app_and_restarts_once() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let scratch = temp.path();
    let root = scratch.join("project");
    let other = scratch.join("different signer");
    let dir = scratch.join("사용자 설치 위치");
    let events = scratch.join("events");
    fs::create_dir(&events)?;
    let id = format!("rsi.update.{}", uuid::Uuid::new_v4().simple());
    for project in [&root, &other] {
        fs::create_dir(project)?;
        run(
            author(project, "init").args(["--id", &id, "--name", &id]),
            true,
        )?;
    }
    let old = compile(scratch, &events, "v1")?;
    let new = compile(scratch, &events, "v2")?;
    let v1 = build(&root, &old, "1.0.0", true, "", &scratch.join("first"))?;
    let gentle = build(&root, &new, "2.0.0", false, "", &scratch.join("gentle"))?;
    let v2 = build(&root, &new, "2.0.0", true, "", &scratch.join("downloaded"))?;
    let foreign = build(&other, &new, "2.0.0", true, "", &scratch.join("foreign"))?;
    let notice = build(&root, &new, "2.0.0", true, NOTICE, &scratch.join("notice"))?;
    let update = |setup: &Path, success| {
        run(
            command(setup, scratch)
                .args(["--autoupdate", "--dir"])
                .arg(&dir),
            success,
        )
    };
    update(&v2, false).context("no installed app")?;
    assert!(!dir.try_exists()? && launches(&events)?.is_empty());
    run(
        command(&v1, scratch)
            .args(["--language", "fr", "--silent", "--dir"])
            .arg(&dir),
        true,
    )?;
    let app = dir.join("app.exe");
    let helper = dir.join("bin/helper.exe");
    let prefs = dir.join("prefs.ini");
    let receipt = dir.join(".rsi-receipt.json");
    let version = dir.join("version.txt");
    fs::write(&prefs, "custom")?;
    let before = fs::read(&receipt)?;
    let outside = scratch.join("unrelated");
    fs::create_dir(&outside)?;
    fs::copy(&old, outside.join("app.exe"))?;
    let mut unrelated = hold(&outside.join("app.exe"), &events)?;
    let mut instances = [
        hold(&app, &events)?,
        hold(&app, &events)?,
        hold(&helper, &events)?,
    ];
    let plan = run(
        command(&notice, scratch)
            .args(["plan", "--autoupdate", "--dir"])
            .arg(&dir),
        true,
    )
    .context("autoupdate dry run")?;
    let auto = &plan["autoupdate"];
    assert_eq!(auto["executable"], "app.exe");
    assert_eq!(plan["language"], "fr");
    assert_eq!(auto["notice"], NOTICE_FR);
    let mut actual: Vec<u32> = serde_json::from_value(auto["running_pids"].clone())?;
    let mut expected = instances.each_ref().map(|process| process.0.id());
    expected.sort_unstable();
    actual.sort_unstable();
    assert_eq!(actual, expected);
    let mut unchanged = |reason: &str| -> Result<()> {
        for child in &mut instances {
            ensure!(child.alive()?, "{reason} stopped an application");
        }
        ensure!(unrelated.alive()?, "{reason} stopped an unrelated process");
        ensure!(
            fs::read(&receipt)? == before,
            "{reason} changed the receipt"
        );
        assert_eq!(fs::read_to_string(&version)?, "1.0.0");
        assert_eq!(fs::read_to_string(&prefs)?, "custom");
        ensure!(
            launches(&events)?.is_empty(),
            "{reason} relaunched a process"
        );
        Ok(())
    };
    unchanged("dry run")?;
    run(
        command(&notice, scratch)
            .args(["--autoupdate", "--silent", "--dir"])
            .arg(&dir),
        false,
    )
    .context("unattended update must not skip a mandatory notice")?;
    unchanged("unacknowledged notice")?;
    for (setup, reason) in [
        (&v1, "same version"),
        (&foreign, "different signer"),
        (&gentle, "no force-close consent"),
    ] {
        update(setup, false).context(reason)?;
        unchanged(reason)?;
    }
    let result = update(&v2, true).context("force-close opt-in update")?;
    let mut closed: Vec<u32> = serde_json::from_value(result["autoupdate"]["closed_pids"].clone())?;
    closed.sort_unstable();
    assert_eq!(closed, expected);
    for child in &mut instances {
        ensure!(!child.alive()?, "old instance still running");
    }
    assert!(unrelated.alive()?);
    let first_launch = verify_launch(&events, &dir, &result)?;
    assert_eq!(result["language"], "fr");
    assert_eq!(fs::read_to_string(dir.join("auto-language.txt"))?, "fr");
    ensure!(
        fs::read(&app)? == fs::read(&new)?,
        "installed executable mismatch"
    );
    assert_eq!(fs::read_to_string(&prefs)?, "custom");
    assert_eq!(fs::read_to_string(&version)?, "2.0.0");
    assert_eq!(run(&mut author(&dir, "audit"), true)?["healthy"], true);

    let mut current = hold(&app, &events)?;
    let after = fs::read(&receipt)?;
    update(&v1, false).context("older installer")?;
    assert!(current.alive()? && unrelated.alive()?);
    ensure!(
        fs::read(&receipt)? == after,
        "older installer changed the receipt"
    );
    assert_eq!(launches(&events)?, std::slice::from_ref(&first_launch));
    drop(current);
    drop(unrelated);
    run(
        command(&v2, scratch)
            .args(["uninstall", "--silent", "--dir"])
            .arg(&dir),
        true,
    )?;
    ensure!(!app.try_exists()? && !helper.try_exists()?);

    // This time v1 itself starts the downloaded setup.exe without --dir,
    // immediately closing the output pipes as it exits. The job guarantees
    // cleanup of its descendants if an assertion or bounded wait fails.
    fs::rename(first_launch, events.join("first.result"))?;
    let dir = scratch.join("Programs").join(&id);
    let plan = run(command(&v1, scratch).arg("plan"), true)?;
    ensure!(
        plan["directory"] == json!(dir) && !dir.try_exists()?,
        "unexpected default installation path"
    );
    run(command(&v1, scratch).args(["install", "--silent"]), true)?;
    let app = dir.join("app.exe");
    let helper = dir.join("bin/helper.exe");
    let prefs = dir.join("prefs.ini");
    fs::write(&prefs, "custom on second install")?;
    let mut caller = command(&app, scratch)
        .arg("--start-update")
        .group()
        .kill_on_drop(true)
        .creation_flags(0x0800_0000)
        .spawn()?;
    wait_for(10, || Ok(caller.inner().try_wait()?.is_some()))?;
    ensure!(
        caller.inner().wait()?.success(),
        "v1 did not exit voluntarily"
    );
    let updater = fs::read_to_string(events.join("updater.pid"))?.parse::<u32>()?;
    wait_for_updater(updater)?;
    let log = fs::read_to_string(events.join("update.jsonl"))?;
    let result: Value = serde_json::from_str(log.lines().last().context("missing update log")?)?;
    assert_eq!(result["autoupdate"]["closed_pids"], json!([]));
    let second_launch = verify_launch(&events, &dir, &result)?;
    assert_eq!(result["language"], "ko");
    assert_eq!(fs::read_to_string(dir.join("auto-language.txt"))?, "ko");
    assert_eq!(fs::read_to_string(&prefs)?, "custom on second install");
    assert_eq!(run(&mut author(&dir, "audit"), true)?["healthy"], true);
    assert_eq!(launches(&events)?, [second_launch]);
    run(
        command(&v2, scratch)
            .args(["uninstall", "--silent", "--dir"])
            .arg(&dir),
        true,
    )?;
    ensure!(!app.try_exists()? && !helper.try_exists()?);
    Ok(())
}
