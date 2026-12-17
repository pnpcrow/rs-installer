//! Real MSI authoring and read-only Windows Installer checks. Never installs a service.
#![cfg(windows)]
use msi::Select;
use serde_json::{Value, json};
use std::{env, fs, os::windows::ffi::OsStrExt, path::Path, process::Command};
use windows_sys::Win32::System::ApplicationInstallationAndServicing::*;

fn cli(action: &str, path: &Path, args: &[&str], success: bool) -> Value {
    let output = Command::new(env!("CARGO_BIN_EXE_rsi"))
        .env_remove("RSI_SIGN_THUMBPRINT")
        .env_remove("RSI_TIMESTAMP_URL")
        .args(["--json", action])
        .arg(path)
        .args(args)
        .output()
        .unwrap();
    assert_eq!(
        output.status.success(),
        success,
        "{action}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(if success {
        &output.stdout
    } else {
        &output.stderr
    })
    .unwrap()
}
fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

fn probe(package: &Path, condition: &str, owner: &str) {
    let path: Vec<u16> = package.as_os_str().encode_wide().chain([0]).collect();
    let mut handle = 0;
    // SAFETY: all strings are NUL-terminated and outlive each call. The session
    // runs AppSearch and evaluates properties only. No install sequence is run.
    unsafe {
        let ui = MsiSetInternalUI(INSTALLUILEVEL_NONE, std::ptr::null_mut());
        assert_eq!(
            MsiOpenPackageExW(
                path.as_ptr(),
                MSIOPENPACKAGEFLAGS_IGNOREMACHINESTATE as u32,
                &mut handle
            ),
            0
        );
        assert_eq!(MsiDoActionW(handle, wide("AppSearch").as_ptr()), 0);
        let set = |name: &str, value: &str| {
            assert_eq!(
                MsiSetPropertyW(handle, wide(name).as_ptr(), wide(value).as_ptr()),
                0
            )
        };
        let check = || MsiEvaluateConditionW(handle, wide(condition).as_ptr());
        assert_eq!(check(), MSICONDITION_TRUE);
        set("RSIT0", "#16");
        set("RSII0", r#"#%"C:\Other\worker.exe""#);
        assert_eq!(check(), MSICONDITION_FALSE);
        set("RSI_OLDER", "{D82AF9A0-B125-49BD-BD29-FA36FEF04F19}");
        set("RSIO0", owner);
        let expected = r#"#%"C:\Program Files\Example\worker.exe""#;
        set("RSIE0", expected);
        assert_eq!(check(), MSICONDITION_FALSE);
        set("RSII0", expected);
        assert_eq!(check(), MSICONDITION_TRUE);
        set("RSIO0", "some other package");
        assert_eq!(check(), MSICONDITION_FALSE);
        MsiCloseHandle(handle);
        MsiSetInternalUI(ui, std::ptr::null_mut());
    }
}

#[test]
fn machine_msi_service_tables_and_conflict_detection() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let mut p = cli(
        "init",
        root,
        &[
            "--name",
            "서비스 검사",
            "--package-format",
            "msi",
            "--scope",
            "machine",
        ],
        true,
    )["project"]
        .take();
    let svc = format!("Test{}", uuid::Uuid::new_v4().simple());
    p["services"] = json!([{"name":svc,"display_name":"테스트","path":"worker.exe","start":"auto","start_on_install":true,"account":"network_service"}]);
    let save =
        |p: &Value| fs::write(root.join("installer.json"), serde_json::to_vec(p).unwrap()).unwrap();
    save(&p);
    let fails = |msg: &str| {
        let err = cli("validate", root, &[], false);
        assert!(err["error"].as_str().unwrap().contains(msg), "{err}");
    };
    fails("missing service executable");
    let worker = root.join("payload/worker.exe");
    fs::write(&worker, [0; 128]).unwrap();
    fails("x64 Windows service");
    // Use a small, versioned x64 PE solely as a table fixture. Never run it.
    fs::copy(
        Path::new(&env::var_os("SystemRoot").unwrap()).join("System32/where.exe"),
        &worker,
    )
    .unwrap();
    for (pointer, value, msg) in [
        ("/scope", json!("user"), "machine MSI"),
        ("/package_format", json!("exe"), "machine scope"),
        ("/services/0/start", json!("disabled"), "disabled service"),
        ("/app/version", json!("1.0.0-beta.1"), "numeric"),
        ("/modules/0/required", json!(false), "mandatory"),
    ] {
        let mut bad = p.clone();
        *bad.pointer_mut(pointer).unwrap() = value;
        save(&bad);
        fails(msg);
    }
    save(&p);
    fs::write(
        root.join("hooks.js"),
        "function beforeInstall() { return false; }",
    )
    .unwrap();
    fails("msi_ignore_script");
    p["msi_ignore_script"] = json!(true);
    save(&p);
    let built = cli("build", root, &[], true);
    let msi = Path::new(built["output"].as_str().unwrap());
    let info = cli("verify", msi, &[], true);
    assert_eq!(info["upgrade_code"], built["upgrade_code"]);
    assert_eq!(info["project"]["app"]["name"], "서비스 검사");
    cli("verify", msi, &["--require-trusted"], false);
    cli(
        "verify",
        msi,
        &["--certificate-sha256", &"0".repeat(64)],
        false,
    );
    let mut db = msi::open(msi).unwrap();
    assert!(!db.has_table("CustomAction"));
    let service = db
        .select_rows(Select::table("ServiceInstall"))
        .unwrap()
        .next()
        .unwrap();
    assert_eq!(service["Name"].as_str(), Some(svc.as_str()));
    assert_eq!(
        service["StartName"].as_str(),
        Some(r"NT AUTHORITY\NetworkService")
    );
    assert_eq!(service["StartType"].as_int(), Some(2));
    let control = db
        .select_rows(Select::table("ServiceControl"))
        .unwrap()
        .next()
        .unwrap();
    assert_eq!(control["Event"].as_int(), Some(0xa3));
    assert_eq!(control["Component_"], service["Component_"]);
    let regs = db
        .select_rows(Select::table("Registry"))
        .unwrap()
        .collect::<Vec<_>>();
    assert_eq!(regs.len(), 3);
    for row in regs {
        assert_eq!(row["Root"].as_int(), Some(2));
        assert_eq!(row["Component_"], service["Component_"]);
    }
    let file = db
        .select_rows(Select::table("File"))
        .unwrap()
        .find(|r| r["Component_"] == service["Component_"])
        .unwrap();
    assert!(file["Version"].as_str().is_some());
    let guard = db
        .select_rows(Select::table("LaunchCondition"))
        .unwrap()
        .find(|r| r["Condition"].as_str().unwrap().contains("RSIT0"))
        .unwrap();
    probe(
        msi,
        guard["Condition"].as_str().unwrap(),
        built["upgrade_code"].as_str().unwrap(),
    );
}
