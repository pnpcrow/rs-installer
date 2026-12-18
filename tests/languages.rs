//! Public CLI round trips for editors and automation. No real installations.
use anyhow::{Result, ensure};
use serde_json::{Value, json};
use std::{fs, path::Path, process::Command};

fn cli(root: &Path, verb: &str, args: &[&str]) -> Result<Value> {
    let result = Command::new(env!("CARGO_BIN_EXE_rsi"))
        .current_dir(root)
        .args(["--json", verb, "."])
        .args(args)
        .output()?;
    ensure!(
        result.status.success(),
        "{verb} {args:?}: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    Ok(serde_json::from_slice(&result.stdout)?)
}

#[test]
fn language_template_and_import_are_lossless_and_confined_to_strings() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let dir = tmp.path();
    let id = format!("RsiLanguage{}", uuid::Uuid::new_v4().simple());
    cli(dir, "init", &["--id", &id, "--name", &id])?;
    cli(dir, "eula", &["--standard"])?;
    let original = cli(dir, "get", &[])?;
    let json_path = dir.join("fr.json");
    cli(dir, "language", &["--export", "fr", "--output", "fr.json"])?;
    let mut file: Value = serde_json::from_slice(&fs::read(&json_path)?)?;
    assert_eq!(
        file["source"]["step.license.body"],
        original["steps"][1]["body"]
    );
    assert_eq!(file["source"]["ui.next"], "다음");
    assert_eq!(file["strings"]["step.welcome.title"], "");
    file["name"] = json!("Français");
    file["strings"]["ui.next"] = json!("Suivant");
    file["strings"]["module.core.name"] = json!("Application principale");
    file["strings"]["step.license.body"] = json!("Conditions d’utilisation pour {name}");
    file["source"]["app.description"] = json!("untrusted reference");
    fs::write(&json_path, format!("\u{feff}{file}"))?;
    let added = cli(dir, "language", &["--import", "fr.json"])?;
    assert_eq!(added["languages"], json!(["ko", "fr"]));
    let current = cli(dir, "get", &[])?;
    assert_eq!(current["app"], original["app"]);
    assert_eq!(current["steps"], original["steps"]);
    let exported = cli(dir, "language", &["--export", "fr"])?;
    assert_eq!(exported["strings"], file["strings"]);
    let plan = cli(dir, "plan", &["--language", "fr-CA"])?;
    assert_eq!(plan["language"], "fr");
    assert_eq!(plan["modules"][0]["name"], "Application principale");
    assert_eq!(plan["requires_license"], true);
    assert!(cli(dir, "plan", &["--language", "de"]).is_err());
    for key in [
        "module.core.target",
        "script",
        "app.install_dir",
        "step.custom.1.body",
    ] {
        let mut invalid = file.clone();
        invalid["strings"][key] = json!("unexpected");
        fs::write(&json_path, serde_json::to_vec(&invalid)?)?;
        assert!(cli(dir, "language", &["--import", "fr.json"]).is_err());
    }
    assert!(
        cli(
            dir,
            "language",
            &["--export", "fr", "--output", "installer.json"]
        )
        .is_err()
    );
    assert_eq!(cli(dir, "get", &[])?, current);
    cli(dir, "eula", &["--remove"])?;
    let strings = cli(dir, "get", &["/localization/translations/fr/strings"])?;
    assert!(strings.get("step.license.body").is_none());
    assert_eq!(strings["ui.next"], "Suivant");
    let listed = cli(dir, "language", &["--remove", "fr"])?;
    assert_eq!(listed["languages"], json!(["ko"]));
    assert!(cli(dir, "get", &[])?.get("localization").is_none());
    Ok(())
}
