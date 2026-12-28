use anyhow::{Context, Result, ensure};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
};

#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema, clap::ValueEnum,
)]
#[serde(rename_all = "snake_case")]
pub enum PackageFormat {
    #[default]
    Exe,
    Msi,
}

#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema, clap::ValueEnum,
)]
#[serde(rename_all = "snake_case")]
pub enum Scope {
    #[default]
    User,
    Machine,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ServiceStart {
    #[default]
    Manual,
    Auto,
    Disabled,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ServiceAccount {
    #[default]
    LocalService,
    NetworkService,
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Service {
    pub name: String,
    pub display_name: String,
    #[serde(default)]
    pub description: String,
    /// Installed path to a Win32 own-process service in a required local module.
    pub path: String,
    #[serde(default)]
    pub start: ServiceStart,
    #[serde(default)]
    pub start_on_install: bool,
    #[serde(default)]
    pub account: ServiceAccount,
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Project {
    #[schemars(range(min = 1, max = 1))]
    pub format: u32,
    #[serde(default)]
    pub package_format: PackageFormat,
    #[serde(default)]
    pub scope: Scope,
    /// Explicitly allow a custom EXE script to be omitted from MSI.
    #[serde(default)]
    pub msi_ignore_script: bool,
    #[serde(default)]
    pub services: Vec<Service>,
    #[serde(default)]
    pub drivers: Vec<crate::driver::Driver>,
    #[serde(default)]
    pub settings: Settings,
    #[serde(default)]
    pub autoupdate: AutoUpdate,
    #[serde(default = "korean")]
    #[schemars(schema_with = "language_schema")]
    pub wizard_language: String,
    /// Optional additional languages for the signed installer wizard.
    #[serde(
        default,
        skip_serializing_if = "crate::localization::Localization::is_default"
    )]
    pub localization: crate::localization::Localization,
    pub app: App,
    /// Optional project-relative ICO or PNG. An empty value uses the app EXE.
    #[serde(default)]
    pub icon: String,
    pub theme: Theme,
    /// Finish with install, finish. Only custom steps may repeat. The optional
    /// license step follows welcome, or comes first when welcome is absent.
    #[schemars(length(min = 3))]
    pub steps: Vec<Step>,
    /// Required modules and transitive dependencies are always included.
    #[schemars(length(min = 1, max = 512))]
    pub modules: Vec<Module>,
    #[serde(default = "script_path")]
    pub script: String,
    #[serde(default)]
    pub shortcuts: Vec<Shortcut>,
    #[serde(default)]
    pub registry: Vec<Registry>,
    /// Explicit, verified predecessors eligible for a one-time migration.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub migrations: Vec<crate::migration::Rule>,
    #[serde(default = "yes")]
    pub register_uninstaller: bool,
    #[serde(default)]
    pub requirements: Requirements,
}
/// A sign-in shortcut proposal returned by startup(ctx) in the signed script.
/// It cannot carry a command line, working directory or a consent flag.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Startup {
    pub executable: String,
    #[serde(default)]
    pub args: Vec<String>,
}

impl Startup {
    pub fn validate(&self) -> Result<()> {
        let path = relative(&self.executable, false)?;
        ensure!(
            path.extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("exe")),
            "startup.executable must be an installed .exe"
        );
        ensure!(
            valid_arguments(&self.args) && self.args.iter().all(|a| !a.contains(['\r', '\n'])),
            "invalid or too long startup.args"
        );
        Ok(())
    }
}

pub(crate) fn valid_arguments(args: &[String]) -> bool {
    args.iter().all(|a| !a.contains('\0'))
        && args
            .iter()
            .map(|a| a.encode_utf16().count() + 3)
            .sum::<usize>()
            <= 15000
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct AutoUpdate {
    /// Installed EXE path relative to the application directory. Empty uses an EXE shortcut or a unique EXE.
    pub executable: String,
    /// Literal arguments, without shell parsing.
    pub args: Vec<String>,
    /// Non-empty text requires explicit confirmation before updating.
    pub notice: String,
    #[schemars(range(min = 1, max = 120))]
    pub timeout_secs: u32,
    /// Allow forced termination after the graceful shutdown deadline.
    pub force_close: bool,
}
impl Default for AutoUpdate {
    fn default() -> Self {
        Self {
            executable: String::new(),
            args: vec![],
            notice: String::new(),
            timeout_secs: 15,
            force_close: false,
        }
    }
}

fn korean() -> String {
    "ko".into()
}
fn language_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
    schemars::json_schema!({"type":"string","enum":["ko","en"]})
}
fn yes() -> bool {
    true
}
fn script_path() -> String {
    "hooks.js".into()
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct App {
    /// Stable identifier across upgrades. Use ASCII letters, digits, hyphen, dot and underscore.
    pub id: String,
    pub name: String,
    /// Semantic version, for example 1.0.0.
    pub version: String,
    #[serde(default)]
    pub publisher: String,
    #[serde(default)]
    pub description: String,
    /// Relative to the current user's LocalAppData/Programs.
    pub install_dir: String,
}
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema, Default)]
#[serde(default, deny_unknown_fields)]
pub struct Requirements {
    pub min_free_mb: u64,
    pub tools: Vec<String>,
}
/// Older projects used the geometric package on their welcome page.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum WelcomeArt {
    Ferris,
    #[default]
    Package,
    None,
}

fn no_backdrop() -> String {
    "none".into()
}
fn contain() -> String {
    "contain".into()
}
fn auto_position() -> String {
    "auto".into()
}
fn right_position() -> String {
    "right".into()
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Theme {
    pub accent: String,
    pub background: String,
    pub foreground: String,
    pub sidebar: String,
    /// Built-in welcome illustration. No external assets or URLs are loaded.
    #[serde(default)]
    pub welcome_art: WelcomeArt,
    #[serde(default)]
    pub chromeless: bool,
    /// Allow resizing and maximizing the EXE wizard, including in chromeless mode.
    #[serde(default = "yes")]
    pub resizable: bool,
    #[serde(default = "no_backdrop")]
    #[schemars(regex(pattern = r"^(none|ferris|image)$"))]
    pub backdrop: String,
    #[serde(default)]
    pub background_image: String,
    #[serde(default = "contain")]
    #[schemars(regex(pattern = r"^(contain|cover)$"))]
    pub image_fit: String,
    #[serde(default = "auto_position")]
    #[schemars(regex(pattern = r"^(auto|left|center|right)$"))]
    pub image_position: String,
    #[serde(default = "right_position")]
    #[schemars(regex(pattern = r"^(left|right)$"))]
    pub content_position: String,
    #[schemars(regex(pattern = r"^(sidebar|top|minimal|poster)$"))]
    pub layout: String,
    #[schemars(range(max = 40))]
    pub radius: u8,
    pub font: String,
}
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Step {
    #[schemars(regex(
        pattern = r"^(welcome|license|components|directory|review|custom|install|finish)$"
    ))]
    pub kind: String,
    pub title: String,
    /// For a license step, the complete, nonempty plain-text agreement.
    #[serde(default)]
    pub body: String,
    #[serde(default)]
    pub next: String,
}
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
pub struct Module {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub required: bool,
    #[serde(default = "yes")]
    pub selected: bool,
    #[serde(default)]
    pub depends: Vec<String>,
    /// Relative install path. File modules require a filename. Folder modules accept an empty string.
    #[serde(default)]
    pub target: String,
    #[serde(flatten)]
    pub source: Source,
}
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Source {
    Local {
        path: String,
    },
    Download {
        url: String,
        /// Omit to verify HTTPS with the system's trusted roots.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tls: Option<crate::tls::Tls>,
        #[schemars(regex(pattern = r"^[0-9a-fA-F]{64}$"))]
        sha256: String,
        #[serde(default)]
        archive: bool,
    },
    Build {
        url: String,
        /// Applies only to the source archive, not to processes launched during the build.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tls: Option<crate::tls::Tls>,
        #[schemars(regex(pattern = r"^[0-9a-fA-F]{64}$"))]
        sha256: String,
        /// Each command is an argv array. The first item names an executable on PATH.
        #[schemars(length(min = 1, max = 32))]
        commands: Vec<Vec<String>>,
        #[serde(default)]
        work_dir: String,
        output: String,
    },
}

impl Source {
    pub fn tls(&self) -> Option<&crate::tls::Tls> {
        match self {
            Self::Download { tls, .. } | Self::Build { tls, .. } => tls.as_ref(),
            Self::Local { .. } => None,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Shortcut {
    pub name: String,
    pub path: String,
    #[schemars(regex(pattern = r"^(desktop|start_menu)$"))]
    pub location: String,
}
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Registry {
    pub key: String,
    pub name: String,
    pub value: String,
    /// Keep existing user settings, seeding only missing values. Otherwise the
    /// shared engine reuses exact external matches and rejects conflicting data.
    #[serde(default)]
    pub preserve: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    /// Installed relative file paths to preserve during maintenance.
    #[serde(default)]
    pub files: Vec<String>,
}

pub const RECEIPT: &str = ".rsi-receipt.json";

/// Apply Windows path rules even on a non-Windows authoring host.
pub fn relative(raw: &str, allow_empty: bool) -> Result<PathBuf> {
    if raw.is_empty() && allow_empty {
        return Ok(PathBuf::new());
    }
    let mut result = PathBuf::new();
    for part in raw.split(['/', '\\']) {
        let lower = part.to_lowercase();
        let stem = lower.split('.').next().unwrap().trim_end();
        let device = matches!(
            stem,
            "nul" | "con" | "aux" | "prn" | "conin$" | "conout$" | "clock$"
        ) || stem
            .strip_prefix("com")
            .or_else(|| stem.strip_prefix("lpt"))
            .is_some_and(|d| d.chars().count() == 1 && "0123456789¹²³".contains(d));
        ensure!(
            !part.is_empty()
                && !part.ends_with(['.', ' '])
                && !device
                && !part
                    .chars()
                    .any(|c| c.is_control() || "<>:\"|?*".contains(c))
                && !matches!(lower.as_str(), ".rs-installer" | ".git" | RECEIPT)
                && part.encode_utf16().count() <= 255,
            "안전하지 않은 경로 / invalid path: {raw:?}"
        );
        result.push(part);
    }
    Ok(result)
}

pub fn reject_link(path: &Path) -> Result<()> {
    let meta = path
        .symlink_metadata()
        .with_context(|| format!("경로 확인 실패: {}", path.display()))?;
    ensure!(
        !meta.is_symlink(),
        "symlink not allowed: {}",
        path.display()
    );
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        ensure!(
            meta.file_attributes() & 0x400 == 0,
            "reparse point not allowed: {}",
            path.display()
        );
    }
    Ok(())
}
pub fn under(root: &Path, raw: &str) -> Result<PathBuf> {
    let mut path = root.to_owned();
    for part in relative(raw, false)?.iter() {
        path.push(part);
        if path.symlink_metadata().is_ok() {
            reject_link(&path)?;
        }
    }
    Ok(path)
}

pub fn id_ok(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 96
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
        && s.as_bytes()[0].is_ascii_alphanumeric()
        && relative(s, false).is_ok()
}

impl Project {
    pub fn validate(&self) -> Result<()> {
        self.validate_inner(false)
    }

    pub fn validate_receipt(&self) -> Result<()> {
        self.validate_inner(true)
    }

    fn validate_inner(&self, receipt: bool) -> Result<()> {
        ensure!(
            matches!(self.wizard_language.as_str(), "ko" | "en"),
            "wizard_language must be ko or en"
        );
        crate::localization::validate(self)?;
        ensure!(self.format == 1, "지원하지 않는 프로젝트 버전");
        ensure!(
            id_ok(&self.app.id),
            "app.id must be a safe ASCII identifier"
        );
        ensure!(!self.app.name.trim().is_empty(), "app.name required");
        semver::Version::parse(&self.app.version)
            .context("app.version must use SemVer, e.g. 1.0.0")?;
        relative(&self.app.install_dir, false)?;
        let mut settings = HashSet::new();
        for name in &self.settings.files {
            let path = relative(name, false)?;
            ensure!(
                settings.insert(path.to_string_lossy().to_lowercase()),
                "duplicate settings path: {name}"
            );
        }
        crate::migration::validate(self)?;
        let auto = &self.autoupdate;
        if !auto.executable.is_empty() {
            let exe = relative(&auto.executable, false)?
                .to_string_lossy()
                .to_lowercase();
            ensure!(
                exe.ends_with(".exe") && !settings.contains(&exe),
                "autoupdate.executable must be an installed .exe outside settings"
            );
        }
        ensure!(
            (1..=120).contains(&auto.timeout_secs),
            "autoupdate.timeout_secs must be 1..120"
        );
        ensure!(
            !auto.notice.contains('\0') && auto.notice.encode_utf16().count() <= 4096,
            "invalid autoupdate.notice (maximum 4096 UTF-16 units)"
        );
        ensure!(
            valid_arguments(&auto.args),
            "invalid or too long autoupdate.args"
        );
        relative(&self.script, false)?;
        ensure!(self.script.ends_with(".js"), "script must be a .js file");
        let t = &self.theme;
        for c in [&t.accent, &t.background, &t.foreground, &t.sidebar] {
            ensure!(
                c.len() == 7 && c.starts_with('#') && c[1..].bytes().all(|b| b.is_ascii_hexdigit()),
                "invalid color: {c}"
            );
        }
        ensure!(
            matches!(t.layout.as_str(), "sidebar" | "top" | "minimal" | "poster") && t.radius <= 40,
            "invalid theme layout or radius"
        );
        ensure!(
            matches!(t.backdrop.as_str(), "none" | "ferris" | "image")
                && matches!(t.image_fit.as_str(), "contain" | "cover")
                && matches!(
                    t.image_position.as_str(),
                    "auto" | "left" | "center" | "right"
                )
                && matches!(t.content_position.as_str(), "left" | "right"),
            "invalid background or panel positioning"
        );
        ensure!(
            t.backdrop != "image" || !t.background_image.is_empty(),
            "Select a background image"
        );
        if !t.background_image.is_empty() {
            let path = relative(&t.background_image, false)?;
            ensure!(
                matches!(
                    path.extension()
                        .and_then(|s| s.to_str())
                        .unwrap_or_default()
                        .to_ascii_lowercase()
                        .as_str(),
                    "png" | "jpg" | "jpeg" | "webp"
                ),
                "Expected PNG, JPEG or WebP background"
            );
        }
        if !self.icon.is_empty() {
            let path = relative(&self.icon, false)?;
            ensure!(
                matches!(
                    path.extension()
                        .and_then(|s| s.to_str())
                        .unwrap_or_default()
                        .to_ascii_lowercase()
                        .as_str(),
                    "ico" | "png"
                ),
                "Expected ICO or PNG installer icon"
            );
        }
        let mut seen = HashSet::new();
        ensure!(
            self.steps.len() >= 3
                && self.steps[self.steps.len() - 2].kind == "install"
                && self.steps.last().unwrap().kind == "finish",
            "설치 진행, 완료 페이지를 마지막 두 단계로 배치하세요."
        );
        for step in &self.steps {
            ensure!(
                matches!(
                    step.kind.as_str(),
                    "welcome"
                        | "license"
                        | "components"
                        | "directory"
                        | "review"
                        | "custom"
                        | "install"
                        | "finish"
                ),
                "unknown step: {}",
                step.kind
            );
            ensure!(
                step.kind == "custom" || seen.insert(&step.kind),
                "duplicate step: {}",
                step.kind
            );
            ensure!(
                step.kind != "license" || !step.body.trim().is_empty(),
                "사용권 계약 본문이 비어 있습니다."
            );
        }
        ensure!(
            !self.modules.is_empty() && self.modules.len() <= 512,
            "1..512 modules required"
        );
        let mut ids = HashSet::new();
        for m in &self.modules {
            ensure!(
                id_ok(&m.id) && ids.insert(m.id.to_ascii_lowercase()),
                "invalid or duplicate module id: {}",
                m.id
            );
            relative(&m.target, true)?;
            match &m.source {
                Source::Local { path } => {
                    relative(path, false)?;
                }
                _ => crate::remote::validate(m, receipt)
                    .with_context(|| format!("module {}", m.id))?,
            }
        }
        self.resolve(Some(
            &self
                .modules
                .iter()
                .map(|m| m.id.clone())
                .collect::<Vec<_>>(),
        ))?;
        for s in &self.shortcuts {
            ensure!(
                matches!(s.location.as_str(), "desktop" | "start_menu")
                    && relative(&s.name, false)?.components().count() == 1,
                "invalid shortcut"
            );
            relative(&s.path, false)?;
        }
        for r in &self.registry {
            let key = r.key.to_ascii_lowercase();
            ensure!(
                key.starts_with("software\\")
                    && !key.contains('/')
                    && !key.contains("..")
                    && !key.contains('\0')
                    && !key.contains("\\uninstall\\")
                    && !r.name.contains('\0')
                    && !r.value.contains('\0'),
                "use Software\\Vendor\\Product keys relative to the selected registry root"
            );
        }
        for tool in &self.requirements.tools {
            ensure!(id_ok(tool), "expected a tool name on PATH: {tool}");
        }
        ensure!(
            self.scope == Scope::Machine || (self.services.is_empty() && self.drivers.is_empty()),
            "services and drivers require a machine MSI"
        );
        if self.package_format == PackageFormat::Msi || self.scope == Scope::Machine {
            crate::native_msi::validate(self)?;
            crate::driver::validate(&self.drivers)?;
        }
        Ok(())
    }

    /// Topological order includes required modules and the transitive dependency set.
    pub fn resolve(&self, ids: Option<&[String]>) -> Result<Vec<&Module>> {
        fn visit<'a>(
            p: &'a Project,
            id: &str,
            stack: &mut HashSet<String>,
            out: &mut Vec<&'a Module>,
        ) -> Result<()> {
            if out.iter().any(|m| m.id == id) {
                return Ok(());
            }
            ensure!(stack.insert(id.to_owned()), "circular dependency at {id}");
            let m = p
                .modules
                .iter()
                .find(|m| m.id == id)
                .with_context(|| format!("unknown module: {id}"))?;
            for dep in &m.depends {
                visit(p, dep, stack, out)?;
            }
            stack.remove(id);
            out.push(m);
            Ok(())
        }
        let mut out = Vec::new();
        let mut stack = HashSet::new();
        for m in &self.modules {
            if m.required || (ids.is_none() && m.selected) {
                visit(self, &m.id, &mut stack, &mut out)?;
            }
        }
        for id in ids.unwrap_or_default() {
            visit(self, id, &mut stack, &mut out)?;
        }
        ensure!(!out.is_empty(), "하나 이상의 모듈을 선택하세요.");
        Ok(out)
    }

    pub fn directory(&self) -> Result<PathBuf> {
        #[cfg(windows)]
        if self.package_format == PackageFormat::Msi || self.scope == Scope::Machine {
            use windows::Win32::UI::Shell::{FOLDERID_LocalAppData, FOLDERID_ProgramFilesX64};
            let base = if self.scope == Scope::Machine {
                crate::integration::known_folder(FOLDERID_ProgramFilesX64)?
            } else {
                crate::integration::known_folder(FOLDERID_LocalAppData)?.join("Programs")
            };
            return Ok(base.join(relative(&self.app.install_dir, false)?));
        }
        #[cfg(not(windows))]
        if self.scope == Scope::Machine {
            let base = std::env::var_os("ProgramW6432")
                .or_else(|| std::env::var_os("ProgramFiles"))
                .context("missing Program Files path")?;
            return Ok(PathBuf::from(base).join(relative(&self.app.install_dir, false)?));
        }
        Ok(data_home()?
            .join("Programs")
            .join(relative(&self.app.install_dir, false)?))
    }
}
pub fn data_home() -> Result<PathBuf> {
    Ok(std::env::var_os("LOCALAPPDATA")
        .or_else(|| std::env::var_os("HOME"))
        .context("missing LOCALAPPDATA")?
        .into())
}
pub fn cache() -> Result<PathBuf> {
    Ok(data_home()?.join("RSInstaller").join("cache"))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn windows_names() {
        for s in [
            "",
            "../x",
            "a\\..\\x",
            "C:\\x",
            "/x",
            "a:b",
            "aux.txt",
            "con",
            "lpt1.exe",
            "CONIN$",
            "a//b",
            "a. ",
            "a/.RS-installer/k",
            "a/.git/config",
            ".rsi-receipt.json",
            "\\\\server\\foo",
        ] {
            assert!(relative(s, false).is_err(), "{s}");
        }
        assert!(relative("bin/내 파일.txt", false).is_ok());
    }
}
