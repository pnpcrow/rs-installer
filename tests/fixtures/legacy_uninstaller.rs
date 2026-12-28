//! Stand-in for an uninstaller. Both the directory and key are fixed at compile time.
use std::{env, fs, path::Path, process};

#[link(name = "advapi32")]
unsafe extern "system" {
    fn RegDeleteKeyW(root: isize, key: *const u16) -> i32;
}

fn main() {
    let root = Path::new(env!("RSI_TEST_LEGACY_DIR"));
    let name = env!("RSI_TEST_LEGACY_KEY");
    assert_eq!(env::current_dir().unwrap(), root);
    assert!(
        name.strip_prefix("RsiMigrationTest").is_some_and(
            |suffix| suffix.len() == 32 && suffix.bytes().all(|b| b.is_ascii_hexdigit())
        )
    );
    assert_eq!(
        env::args().skip(1).collect::<Vec<_>>(),
        ["--fixture", "one argument"]
    );
    fs::remove_file(root.join("prefs.ini")).unwrap();
    if root.join("simulate-failure").exists() {
        process::exit(7);
    }
    fs::remove_file(root.join("README.txt")).unwrap();
    fs::remove_file(root.join("obsolete.txt")).unwrap();
    let key: Vec<_> = format!(r"Software\Microsoft\Windows\CurrentVersion\Uninstall\{name}")
        .encode_utf16()
        .chain([0])
        .collect();
    // SAFETY: HKEY_CURRENT_USER and one NUL-terminated fixture-only subkey.
    let result = unsafe { RegDeleteKeyW(0x80000001u32 as i32 as isize, key.as_ptr()) };
    assert_eq!(result, 0);
}
