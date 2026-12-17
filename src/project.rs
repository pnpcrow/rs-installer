use crate::model::{PackageFormat, Project, Scope, Source, reject_link, relative, under};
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
pub const SCRIPT: &str = include_str!("../templates/hooks.js");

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
    atomic(path, &bytes)
}

pub fn init(root: &Path, id: &str, name: &str, language: &str) -> Result<SourceProject> {
    init_for(root, id, name, language, PackageFormat::Exe, Scope::User)
}
pub fn init_for(
    root: &Path,
    id: &str,
    name: &str,
    language: &str,
    package_format: PackageFormat,
    scope: Scope,
) -> Result<SourceProject> {
    let mut p: Project = serde_json::from_str(TEMPLATE)?;
    p.package_format = package_format;
    p.scope = scope;
    p.app.id = id.into();
    p.app.name = name.into();
    p.app.install_dir = name.into();
    p.wizard_language = language.into();
    if language == "en" {
        p.app.description = "Choose the components and installation folder.".into();
        p.modules[0].name = "Application".into();
        p.modules[0].description = "Required application files".into();
        p.steps = serde_json::from_str(include_str!("../templates/steps.en.json"))?;
    }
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
    pub fn load(root: &Path) -> Result<Self> {
        let path = under(root, MANIFEST)?;
        let project: Project =
            serde_json::from_str(&read_text(&path).with_context(|| path.display().to_string())?)?;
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
        if self.project.package_format == PackageFormat::Msi {
            let script = self.script.replace("\r\n", "\n");
            ensure!(
                self.project.msi_ignore_script
                    || script.trim().is_empty()
                    || [SCRIPT, include_str!("../templates/hooks.en.js")]
                        .iter()
                        .any(|s| s.replace("\r\n", "\n").trim() == script.trim()),
                "MSI does not run JS. Set msi_ignore_script=true to explicitly omit custom hooks."
            );
        } else {
            crate::hooks::validate(&self.script)?;
        }
        if let Some(root) = root {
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
            if self.project.package_format == PackageFormat::Msi {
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
