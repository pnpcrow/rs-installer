use crate::model::{PackageFormat, Project, Scope, Source, Theme, reject_link, relative, under};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
};
use tempfile::NamedTempFile;

pub const MANIFEST: &str = "installer.json";
pub const TEMPLATE: &str = include_str!("../templates/installer.json");
pub const THEMES: &str = include_str!("../templates/themes.json");
pub const SCRIPT: &str = include_str!("../templates/hooks.js");

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ThemePreset {
    id: String,
    name: String,
    theme: Theme,
}

pub fn themes() -> Result<Vec<ThemePreset>> {
    serde_json::from_str(THEMES).context("invalid built-in theme presets")
}

#[derive(Clone, Serialize, Deserialize)]
pub struct SourceProject {
    pub project: Project,
    pub script: String,
}

pub fn atomic(path: &Path, data: &[u8]) -> Result<()> {
    let dir = path.parent().context("missing parent")?;
    fs::create_dir_all(dir)?;
    let mut f = NamedTempFile::new_in(dir)?;
    f.write_all(data)?;
    f.as_file().sync_all()?;
    f.persist(path)?;
    Ok(())
}
pub fn save_json(path: &Path, v: &impl Serialize) -> Result<()> {
    let mut bytes = serde_json::to_vec_pretty(v)?;
    bytes.push(b'\n');
    if path.file_name().is_some_and(|name| name == MANIFEST) {
        ensure!(
            bytes.len() <= 4 * 1024 * 1024,
            "installer.json exceeds 4 MiB"
        );
    }
    atomic(path, &bytes)
}

pub fn init(root: &Path, id: &str, name: &str, language: &str) -> Result<SourceProject> {
    init_for(
        root,
        id,
        name,
        language,
        PackageFormat::Exe,
        Scope::User,
        None,
    )
}
pub fn language_template(language: &str) -> Result<Project> {
    let mut p: Project = serde_json::from_str(TEMPLATE)?;
    p.wizard_language = language.into();
    if language == "en" {
        p.app.description = "Choose the components and installation folder.".into();
        p.modules[0].name = "Application".into();
        p.modules[0].description = "Required application files".into();
        p.steps = serde_json::from_str(include_str!("../templates/steps.en.json"))?;
    }
    Ok(p)
}
pub fn init_for(
    root: &Path,
    id: &str,
    name: &str,
    language: &str,
    package_format: PackageFormat,
    scope: Scope,
    theme_id: Option<&str>,
) -> Result<SourceProject> {
    let mut p = language_template(language)?;
    if let Some(id) = theme_id {
        p.theme = themes()?
            .into_iter()
            .find(|preset| preset.id == id)
            .with_context(|| format!("unknown theme '{id}'. List available IDs with rsi themes"))?
            .theme;
    }
    p.package_format = package_format;
    p.scope = scope;
    p.app.id = id.into();
    p.app.name = name.into();
    p.app.install_dir = name.into();
    p.validate()?;
    fs::create_dir_all(root)?;
    for path in [MANIFEST, "payload", "hooks.js", ".rs-installer"] {
        ensure!(
            root.join(path).symlink_metadata().is_err(),
            "already exists: {}",
            root.join(path).display()
        );
    }
    reject_link(root)?;
    let source = SourceProject {
        project: p,
        script: if package_format == PackageFormat::Msi {
            ""
        } else if language == "en" {
            include_str!("../templates/hooks.en.js")
        } else {
            SCRIPT
        }
        .into(),
    };
    fs::create_dir(root.join("payload"))?;
    atomic(
        &root.join("payload/README.txt"),
        format!("{name}\r\n").as_bytes(),
    )?;
    if !root.join(".gitignore").try_exists()? {
        atomic(
            &root.join(".gitignore"),
            b".rs-installer/\ndist/\n*.pfx\n*.key\n*.pem\n",
        )?;
    }
    source.save(root)?;
    Ok(source)
}

pub fn read_text(path: &Path) -> Result<String> {
    ensure!(
        path.metadata()?.len() <= 4 * 1024 * 1024,
        "text file too large: {}",
        path.display()
    );
    let s = fs::read_to_string(path).with_context(|| path.display().to_string())?;
    Ok(s.trim_start_matches('\u{feff}').into())
}
impl SourceProject {
    /// Plain MSI projects keep native component servicing, including upgrades
    /// from older Studio versions. User scripts and generated files instead
    /// require the common receipt and transaction engine in both formats.
    pub fn managed(&self) -> bool {
        let p = &self.project;
        p.scope == Scope::User
            && (p.package_format == PackageFormat::Exe
                || !p.migrations.is_empty()
                || (!p.msi_ignore_script && !self.script.trim().is_empty())
                || p.modules
                    .iter()
                    .any(|m| !matches!(m.source, Source::Local { .. }))
                || p.autoupdate != Default::default()
                || !p.requirements.tools.is_empty()
                || p.requirements.min_free_mb > 0)
    }
    pub fn load(root: &Path) -> Result<Self> {
        let path = under(root, MANIFEST)?;
        let mut project: Project =
            serde_json::from_str(&read_text(&path).with_context(|| path.display().to_string())?)?;
        crate::eula::normalize(&mut project);
        let script = read_text(&script_path(root, &project)?)?;
        Ok(Self { project, script })
    }
    pub fn save(&self, root: &Path) -> Result<()> {
        let path = script_path(root, &self.project)?;
        ensure!(self.script.len() <= 4 * 1024 * 1024, "script too large");
        let manifest = under(root, MANIFEST)?;
        atomic(&path, self.script.as_bytes())?;
        save_json(&manifest, &self.project)
    }
    pub fn validate(&self, root: Option<&Path>) -> Result<()> {
        self.project.validate()?;
        if self.project.scope == Scope::Machine {
            let script = self.script.replace("\r\n", "\n");
            ensure!(
                self.project.msi_ignore_script
                    || script.trim().is_empty()
                    || [SCRIPT, include_str!("../templates/hooks.en.js")]
                        .iter()
                        .any(|s| s.replace("\r\n", "\n").trim() == script.trim()),
                "Machine installations use native service components. Set msi_ignore_script=true to explicitly omit custom hooks."
            );
        } else if self.project.package_format != PackageFormat::Msi
            || !self.project.msi_ignore_script
        {
            crate::hooks::validate(&self.script)?;
        }
        if let Some(root) = root {
            crate::eula::validate_source(&self.project)?;
            crate::assets::validate(root, &self.project)?;
            for m in &self.project.modules {
                if let Source::Local { path } = &m.source {
                    let src = under(root, path)?;
                    ensure!(src.exists(), "missing local payload: {path}");
                    ensure!(
                        !path
                            .split(['\\', '/'])
                            .next()
                            .unwrap()
                            .eq_ignore_ascii_case("dist"),
                        "dist is reserved for output"
                    );
                    let mut found = false;
                    walk(&src, &mut |_, _| {
                        found = true;
                        Ok(())
                    })?;
                    ensure!(found, "empty local module: {}", m.id);
                }
            }
            if !self.managed() {
                crate::driver::check(root, &self.project.drivers)?;
                crate::native_msi::check_inputs(root, &self.project)?;
            }
        }
        Ok(())
    }
}
fn script_path(root: &Path, p: &Project) -> Result<PathBuf> {
    ensure!(p.script.ends_with(".js"), "expected a .js script");
    under(root, &p.script)
}

pub fn walk(path: &Path, visit: &mut dyn FnMut(&Path, &Path) -> Result<()>) -> Result<()> {
    fn descend(
        root: &Path,
        path: &Path,
        visit: &mut dyn FnMut(&Path, &Path) -> Result<()>,
    ) -> Result<()> {
        reject_link(path)?;
        if path.is_dir() {
            let mut entries = fs::read_dir(path)?.collect::<std::io::Result<Vec<_>>>()?;
            entries.sort_by_key(|a| a.file_name());
            for e in entries {
                descend(root, &e.path(), visit)?;
            }
        } else {
            ensure!(path.is_file(), "expected regular file");
            let rel = path.strip_prefix(root)?;
            let name = rel.to_str().context("invalid Unicode path")?;
            relative(name, false)?;
            ensure!(
                !matches!(
                    path.extension()
                        .and_then(|e| e.to_str())
                        .unwrap_or_default()
                        .to_ascii_lowercase()
                        .as_str(),
                    "pfx" | "p12" | "key" | "pem" | "dpapi"
                ) && !path.file_name().unwrap().eq_ignore_ascii_case(".env"),
                "refusing to package possible secret: {name}"
            );
            visit(path, rel)?;
        }
        Ok(())
    }
    descend(
        if path.is_dir() {
            path
        } else {
            path.parent().context("missing parent")?
        },
        path,
        visit,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{WelcomeArt, id_ok};
    use serde_json::{Value, json};
    use std::collections::HashSet;

    #[test]
    fn shared_presets_are_complete_and_ferris_matches_the_template() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let original: Project = serde_json::from_str(TEMPLATE)?;
        let default = init(&temp.path().join("default"), "example", "Example", "ko")?;
        let expected = json!(original.theme);
        assert_eq!(json!(default.project.theme), expected);

        let presets = themes()?;
        // Studio reads the raw array. CLI serialization must provide the same fields.
        assert_eq!(json!(presets), serde_json::from_str::<Value>(THEMES)?);
        let mut ids = HashSet::new();
        for preset in presets {
            assert!(id_ok(&preset.id) && ids.insert(preset.id.clone()));
            assert!(!preset.name.trim().is_empty());
            if preset.id == "ferris" {
                assert_eq!(json!(preset.theme), expected);
            }
            let root = temp.path().join(&preset.id);
            init_for(
                &root,
                "example",
                "Example",
                "en",
                PackageFormat::Exe,
                Scope::User,
                Some(&preset.id),
            )?;
            let generated = SourceProject::load(&root)?;
            generated.project.validate()?;
            assert_eq!(json!(generated.project.theme), json!(preset.theme));
        }
        assert!(ids.contains("ferris"));
        Ok(())
    }

    #[test]
    fn unknown_theme_does_not_create_a_project() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path().join("untouched");
        let result = init_for(
            &root,
            "example",
            "Example",
            "ko",
            PackageFormat::Exe,
            Scope::User,
            Some("unknown-preset"),
        );
        assert!(result.is_err_and(|e| e.to_string().contains("unknown theme")));
        assert!(!root.try_exists()?);
        Ok(())
    }

    #[test]
    fn legacy_wizards_resize_unless_explicitly_fixed() -> Result<()> {
        let mut data: Value = serde_json::from_str(TEMPLATE)?;
        data["theme"].as_object_mut().unwrap().remove("resizable");
        let legacy: Project = serde_json::from_value(data.clone())?;
        assert!(legacy.theme.resizable);
        data["theme"]["resizable"] = json!(false);
        let fixed: Project = serde_json::from_value(data.clone())?;
        fixed.validate()?;
        assert!(!fixed.theme.resizable);
        assert_eq!(json!(fixed)["theme"]["resizable"], false);
        data["theme"]["resizable"] = json!("false");
        assert!(serde_json::from_value::<Project>(data).is_err());
        Ok(())
    }

    #[test]
    fn legacy_themes_keep_the_package_illustration() -> Result<()> {
        let mut old: Value = serde_json::from_str(TEMPLATE)?;
        old["theme"].as_object_mut().unwrap().remove("welcome_art");
        let project: Project = serde_json::from_value(old)?;
        project.validate()?;
        assert_eq!(project.theme.welcome_art, WelcomeArt::Package);
        Ok(())
    }
}
