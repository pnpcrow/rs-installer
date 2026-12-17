//! Real MSI authoring and read-only Windows Installer checks. Never installs a service.
#![cfg(windows)]
use msi::Select;
use serde_json::{Value, json};
use std::{
    env, fs,
    io::{Read, Write},
    os::windows::ffi::OsStrExt,
    path::Path,
    process::Command,
};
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

// Check both the physical structured-storage stream and Windows Installer's
// binary field lookup. A stray stream alone would not populate Installed Apps.
fn check_product_icon(path: &Path, expected: &[u8]) {
    let mut package = msi::open(path).unwrap();
    assert!(package.has_digital_signature());
    let property = package
        .select_rows(Select::table("Property"))
        .unwrap()
        .find(|row| row["Property"].as_str() == Some("ARPPRODUCTICON"))
        .unwrap();
    let name = property["Value"].as_str().unwrap();
    assert_eq!(name, "RsiApp.ico");
    let row = package
        .select_rows(Select::table("Icon"))
        .unwrap()
        .next()
        .unwrap();
    assert_eq!(row["Name"].as_str(), Some(name));
    assert_eq!(row["Data"], msi::Value::Binary);
    let mut bytes = Vec::new();
    package
        .read_stream(&format!("Icon.{name}"))
        .unwrap()
        .read_to_end(&mut bytes)
        .unwrap();
    assert!(bytes == expected, "wrong ICO bytes in signed package");
    let shortcut = package
        .select_rows(Select::table("Shortcut"))
        .unwrap()
        .next()
        .unwrap();
    assert_eq!(shortcut["Icon_"], msi::Value::Null);
    drop(package);

    let file: Vec<_> = path.as_os_str().encode_wide().chain([0]).collect();
    let sql = wide("SELECT `Data` FROM `Icon` WHERE `Name` = 'RsiApp.ico'");
    let (mut db, mut view, mut record) = (0, 0, 0);
    let mut data = vec![0u8; expected.len() + 1];
    let mut len = data.len() as u32;
    // SAFETY: strings are terminated, handles are used only after successful
    // creation, and len is the allocated buffer length. No installation runs.
    unsafe {
        assert_eq!(
            MsiOpenDatabaseW(file.as_ptr(), MSIDBOPEN_READONLY, &mut db),
            0
        );
        assert_eq!(MsiDatabaseOpenViewW(db, sql.as_ptr(), &mut view), 0);
        assert_eq!(MsiViewExecute(view, 0), 0);
        assert_eq!(MsiViewFetch(view, &mut record), 0);
        assert_eq!(
            MsiRecordReadStream(record, 1, data.as_mut_ptr(), &mut len),
            0
        );
        MsiCloseHandle(record);
        MsiCloseHandle(view);
        MsiCloseHandle(db);
    }
    assert!(
        &data[..len as usize] == expected,
        "Windows Installer cannot resolve the ICO"
    );
}

#[test]
fn signed_msi_uses_default_or_project_icon_and_detects_icon_tampering() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let mut p = cli("init", root, &["--package-format", "msi"], true)["project"].take();
    // A placeholder EXE without icon resources must not prevent packaging.
    fs::write(root.join("payload/placeholder.exe"), b"test placeholder").unwrap();
    p["shortcuts"] = json!([{"path":"placeholder.exe","name":"Placeholder","location":"desktop"}]);
    let build = |p: &Value| {
        fs::write(root.join("installer.json"), serde_json::to_vec(p).unwrap()).unwrap();
        let result = cli("build", root, &[], true);
        let path = Path::new(result["output"].as_str().unwrap());
        let info = cli("verify", path, &[], true);
        assert_eq!(
            info["signature"]["certificate_sha256"],
            result["signature"]["certificate_sha256"]
        );
        result
    };
    let default = build(&p);
    assert_eq!(default["icon"], "default");
    check_product_icon(
        Path::new(default["output"].as_str().unwrap()),
        include_bytes!("../ui/assets/studio.ico"),
    );

    let source = root.join("brand.ico");
    image::RgbaImage::from_pixel(32, 32, image::Rgba([20, 100, 240, 255]))
        .save(&source)
        .unwrap();
    let mut icon = fs::read(&source).unwrap();
    p["icon"] = json!("brand.ico");
    let custom = build(&p);
    assert_eq!(custom["icon"], "brand.ico");
    let path = Path::new(custom["output"].as_str().unwrap());
    check_product_icon(path, &icon);

    // Change only the icon stream, retaining the Authenticode signature itself.
    *icon.last_mut().unwrap() ^= 1;
    let mut db = msi::open_rw(path).unwrap();
    db.write_stream("Icon.RsiApp.ico")
        .unwrap()
        .write_all(&icon)
        .unwrap();
    db.flush().unwrap();
    drop(db);
    assert!(msi::open(path).unwrap().has_digital_signature());
    let failure = cli("verify", path, &[], false);
    assert!(
        failure["error"]
            .as_str()
            .unwrap()
            .contains("Authenticode verification failed")
    );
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
    let pair = cli("build", root, &["--both"], true);
    let built = &pair["msi"];
    let setup = Path::new(pair["exe"]["output"].as_str().unwrap());
    let plan = cli("plan", setup, &[], true);
    assert_eq!(plan["scope"], "machine");
    assert_eq!(plan["services"][0]["name"], svc);
    assert_eq!(plan["services"][0]["path"], "worker.exe");
    assert_eq!(
        plan["services"],
        cli(
            "plan",
            Path::new(built["output"].as_str().unwrap()),
            &[],
            true
        )["services"]
    );
    assert_eq!(
        pair["exe"]["signature"]["certificate_sha256"],
        built["signature"]["certificate_sha256"]
    );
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
    assert!(db.has_stream("Binary.RsiWizard"));
    let actions = db.select_rows(Select::table("CustomAction")).unwrap();
    for action in actions {
        assert!(matches!(
            action["Action"].as_str(),
            Some("RsiWizard" | "RsiLocation")
        ));
    }
    assert!(
        db.select_rows(Select::table("InstallExecuteSequence"))
            .unwrap()
            .all(|row| !matches!(row["Action"].as_str(), Some("RsiWizard" | "RsiApply")))
    );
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
