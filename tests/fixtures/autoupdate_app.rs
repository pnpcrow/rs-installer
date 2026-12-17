//! Headless Windows fixture. Only its explicit v1 update action starts the
//! test's own downloaded setup. All paths are in a private temporary folder.
#![windows_subsystem = "windows"]

use std::{
    env, fs, io,
    os::windows::process::CommandExt,
    path::Path,
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

fn main() -> io::Result<()> {
    let events = Path::new(env!("RSI_FIXTURE_EVENTS"));
    let pid = std::process::id();
    let args: Vec<_> = env::args().skip(1).collect();
    if args == ["--start-update"] && env!("RSI_FIXTURE_RELEASE") == "v1" {
        let setup = events.parent().unwrap().join("downloaded/setup.exe");
        let updater = Command::new(setup)
            .args(["--autoupdate", "--log"])
            .arg(events.join("update.jsonl"))
            .creation_flags(0x0800_0000)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        let child_id = updater.id();
        // An app exiting after handing off the update closes both pipe readers.
        drop(updater);
        return fs::write(events.join("updater.pid"), child_id.to_string());
    }
    let hold = args == ["--hold"];
    let mut record = vec![
        env!("RSI_FIXTURE_RELEASE").to_owned(),
        env::current_exe()?.display().to_string(),
        env::current_dir()?.display().to_string(),
    ];
    record.extend(args);
    let pending = events.join(format!("{pid}.tmp"));
    fs::write(&pending, record.join("\n"))?;
    let kind = if hold { "ready" } else { "launch" };
    fs::rename(pending, events.join(format!("{pid}.{kind}")))?;
    // Even if the test harness disappears, held instances stop on their own.
    if hold {
        let deadline = Instant::now() + Duration::from_secs(120);
        while Instant::now() < deadline && events.is_dir() {
            thread::sleep(Duration::from_millis(50));
        }
    }
    Ok(())
}
