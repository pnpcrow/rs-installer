//! Only display strings are translatable. Paths, IDs, commands, signing policy,
//! and the presence of license and confirmation steps come from the source.
use crate::{
    model::Project,
    project::{self, SourceProject},
};
use anyhow::{Context, Result, ensure};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
    sync::LazyLock,
};

pub const WIZARD_TEXT: &str = include_str!("../ui/wizard-text.json");
mod author;
pub use author::command;
#[cfg(windows)]
pub use author::{read_file, write_file};
type Strings = BTreeMap<String, String>;
static UI: LazyLock<BTreeMap<String, Strings>> =
    LazyLock::new(|| serde_json::from_str(WIZARD_TEXT).expect("invalid built-in wizard labels"));

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub struct Localization {
    pub auto_detect: bool,
    pub show_selector: bool,
    pub translations: BTreeMap<String, Translation>,
}

impl Default for Localization {
    fn default() -> Self {
        Self {
            auto_detect: true,
            show_selector: true,
            translations: BTreeMap::new(),
        }
    }
}
impl Localization {
    pub fn is_default(&self) -> bool {
        self.translations.is_empty() && self.auto_detect && self.show_selector
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Translation {
    /// Display name in the target language, for example Français.
    pub name: String,
    /// Built-in labels to use when a ui.* translation is missing.
    #[schemars(regex(pattern = "^(ko|en)$"))]
    pub base: String,
    #[serde(default)]
    pub strings: Strings,
}

pub fn valid_tag(tag: &str) -> bool {
    let mut parts = tag.split('-');
    let first = parts.next().unwrap_or_default();
    tag.len() <= 35
        && (2..=3).contains(&first.len())
        && first.bytes().all(|b| b.is_ascii_lowercase())
        && parts.all(|s| (2..=8).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_alphanumeric()))
}

fn step_prefix(kind: &str, custom: &mut usize) -> String {
    if kind == "custom" {
        *custom += 1;
        format!("step.custom.{custom}")
    } else {
        format!("step.{kind}")
    }
}

/// Single allowlist shared by validation, CLI export and the native engine.
fn fields(p: &mut Project, mut visit: impl FnMut(&str, &mut String)) {
    visit("app.description", &mut p.app.description);
    visit("autoupdate.notice", &mut p.autoupdate.notice);
    let mut custom = 0;
    for step in &mut p.steps {
        let label = step_prefix(&step.kind, &mut custom);
        visit(&format!("{label}.title"), &mut step.title);
        visit(&format!("{label}.body"), &mut step.body);
        visit(&format!("{label}.next"), &mut step.next);
    }
    for module in &mut p.modules {
        visit(&format!("module.{}.name", module.id), &mut module.name);
        visit(
            &format!("module.{}.description", module.id),
            &mut module.description,
        );
    }
}

fn validate_entry(tag: &str, entry: &Translation) -> Result<()> {
    ensure!(valid_tag(tag), "invalid language tag: {tag}");
    ensure!(
        !entry.name.trim().is_empty()
            && entry.name.chars().count() <= 64
            && !entry.name.chars().any(char::is_control),
        "invalid language name for {tag}"
    );
    ensure!(
        matches!(entry.base.as_str(), "ko" | "en"),
        "language {tag} requires a ko or en fallback"
    );
    for (key, value) in &entry.strings {
        let limit = if key == "step.license.body" {
            256 * 1024
        } else {
            64 * 1024
        };
        ensure!(
            !value.contains('\0') && value.len() <= limit,
            "invalid or oversized translation: {tag}/{key}"
        );
        if key == "autoupdate.notice" {
            ensure!(
                value.encode_utf16().count() <= 4096,
                "translation {tag}/{key} exceeds 4096 UTF-16 units"
            );
        }
    }
    Ok(())
}

pub fn validate(p: &Project) -> Result<()> {
    let translations = &p.localization.translations;
    if translations.is_empty() {
        return Ok(());
    }
    ensure!(
        translations.len() <= 32,
        "too many translations (maximum 32)"
    );
    let mut tags = BTreeSet::from([p.wizard_language.clone()]);
    let mut keys = BTreeSet::new();
    fields(&mut p.clone(), |key, _| {
        keys.insert(key.to_owned());
    });
    for (tag, entry) in translations {
        validate_entry(tag, entry)?;
        ensure!(
            tags.insert(tag.to_ascii_lowercase()),
            "duplicate language: {tag}"
        );
        for key in entry.strings.keys() {
            ensure!(
                keys.contains(key)
                    || key
                        .strip_prefix("ui.")
                        .is_some_and(|k| UI["en"].contains_key(k)),
                "unknown translation key: {tag}/{key}"
            );
        }
    }
    Ok(())
}

#[cfg(windows)]
pub fn display_language() -> Option<String> {
    use windows_sys::Win32::Globalization::{GetUserDefaultUILanguage, LCIDToLocaleName};
    let mut name = [0u16; 85];
    // SAFETY: the current user's display language ID is an LCID with the default
    // sort order. The output buffer holds LOCALE_NAME_MAX_LENGTH UTF-16 units.
    let len = unsafe {
        LCIDToLocaleName(
            GetUserDefaultUILanguage() as u32,
            name.as_mut_ptr(),
            name.len() as i32,
            0,
        )
    };
    (len > 1).then(|| String::from_utf16_lossy(&name[..len as usize - 1]))
}
#[cfg(not(windows))]
pub fn display_language() -> Option<String> {
    None
}

fn matching<'a>(p: &'a Project, mut tag: &str) -> Option<&'a str> {
    loop {
        if let Some(s) = std::iter::once(&p.wizard_language)
            .chain(p.localization.translations.keys())
            .find(|s| s.eq_ignore_ascii_case(tag))
        {
            return Some(s);
        }
        tag = tag.rsplit_once('-')?.0;
    }
}

fn select(
    p: &Project,
    requested: Option<&str>,
    previous: Option<&str>,
    os: Option<&str>,
) -> Result<String> {
    let legacy = p.localization.translations.is_empty();
    if let Some(tag) = requested {
        ensure!(
            valid_tag(&tag.to_ascii_lowercase()),
            "invalid language tag: {tag}"
        );
        if legacy && (tag.eq_ignore_ascii_case("ko") || tag.eq_ignore_ascii_case("en")) {
            return Ok(tag.to_ascii_lowercase());
        }
        return matching(p, tag)
            .map(str::to_owned)
            .with_context(|| format!("unsupported installer language: {tag}"));
    }
    if let Some(found) = previous.and_then(|tag| matching(p, tag)) {
        return Ok(found.to_owned());
    }
    // The first entry in the dropdown is always the authored source.
    // A fallback UI dictionary alone does not count as an English resource.
    if !legacy
        && p.localization.auto_detect
        && let Some(tag) = os
            .and_then(|s| matching(p, s))
            .or_else(|| matching(p, "en"))
            .or_else(|| {
                p.localization
                    .translations
                    .keys()
                    .find(|s| s.starts_with("en-"))
                    .map(String::as_str)
            })
    {
        return Ok(tag.to_owned());
    }
    Ok(p.wizard_language.clone())
}
pub fn resolve(p: &Project, requested: Option<&str>, previous: Option<&str>) -> Result<String> {
    select(p, requested, previous, display_language().as_deref())
}

pub fn base<'a>(p: &'a Project, tag: &str) -> &'a str {
    p.localization
        .translations
        .get(tag)
        .map_or(if tag == "ko" { "ko" } else { "en" }, |e| e.base.as_str())
}

pub fn text<'a>(p: &'a Project, tag: &str, key: &str) -> &'a str {
    p.localization
        .translations
        .get(tag)
        .and_then(|e| e.strings.get(&format!("ui.{key}")))
        .filter(|s| !s.trim().is_empty())
        .map(String::as_str)
        .unwrap_or_else(|| &UI[base(p, tag)][key])
}

/// Resolve display text without mutating the signed source. The actual language
/// tag travels separately to hooks and the receipt, even for a custom locale.
pub fn localized(p: &Project, tag: &str) -> Project {
    let mut out = p.clone();
    out.wizard_language = base(p, tag).to_owned();
    if let Some(entry) = p.localization.translations.get(tag) {
        fields(&mut out, |key, field| {
            if key == "autoupdate.notice" && field.trim().is_empty() {
                return;
            }
            if let Some(value) = entry.strings.get(key).filter(|v| !v.trim().is_empty()) {
                field.clone_from(value);
            }
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Project {
        let mut p = project::language_template("ko").unwrap();
        p.localization = serde_json::from_value(json!({"translations":{
          "en":{"name":"English","base":"en","strings":{"step.welcome.title":"Welcome"}},
          "fr":{"name":"Français","base":"en","strings":{"ui.next":"Suivant","step.welcome.body":"Bienvenue {name}","module.core.name":"Application","autoupdate.notice":"Fermer l’application ?"}},
          "fr-CA":{"name":"Français (Canada)","base":"en","strings":{}}
        }})).unwrap();
        p
    }

    #[test]
    fn explicit_saved_windows_and_default_priority() -> Result<()> {
        let mut p = sample();
        p.validate()?;
        assert!(p.localization.auto_detect && p.localization.show_selector);
        let os = Some("fr-CA");
        assert_eq!(select(&p, Some("EN"), Some("ko"), os)?, "en");
        assert_eq!(select(&p, None, Some("ko"), os)?, "ko");
        assert_eq!(select(&p, None, Some("de"), os)?, "fr-CA");
        assert_eq!(select(&p, None, None, Some("fr-FR"))?, "fr");
        assert_eq!(select(&p, None, None, Some("ja-JP"))?, "en");
        assert_eq!(select(&p, None, None, Some("ko-KR"))?, "ko");
        assert_eq!(select(&p, None, None, None)?, "en");
        let english = p.localization.translations.remove("en").unwrap();
        assert_eq!(select(&p, None, None, Some("ja-JP"))?, "ko");
        p.localization.translations.insert("en-GB".into(), english);
        assert_eq!(select(&p, None, None, Some("ja-JP"))?, "en-GB");
        assert_eq!(select(&p, Some("fr-ca"), None, None)?, "fr-CA");
        assert!(select(&p, Some("it"), None, os).is_err());
        p.localization.auto_detect = false;
        assert_eq!(select(&p, None, None, os)?, "ko");
        p.localization = Default::default();
        assert_eq!(select(&p, None, None, Some("en-US"))?, "ko");
        assert_eq!(select(&p, Some("en"), None, None)?, "en");
        Ok(())
    }

    #[test]
    fn only_presentation_fields_change_and_ui_keys_match() {
        let mut p = sample();
        let view = localized(&p, "fr");
        assert_eq!(view.steps[0].title, p.steps[0].title);
        assert_eq!(view.steps[0].body, "Bienvenue {name}");
        assert_eq!(view.modules[0].name, "Application");
        assert_eq!(view.modules[0].target, p.modules[0].target);
        assert!(view.autoupdate.notice.is_empty());
        p.autoupdate.notice = "업데이트".into();
        assert_eq!(
            localized(&p, "fr").autoupdate.notice,
            "Fermer l’application ?"
        );
        assert_eq!(text(&p, "fr", "next"), "Suivant");
        assert_eq!(text(&p, "fr", "previous"), "Back");
        assert!(UI["en"].keys().eq(UI["ko"].keys()));
        for key in [
            "module.core.target",
            "step.license.body",
            "ui.misspelled",
            "app.id",
            "autoupdate.executable",
        ] {
            let mut invalid = p.clone();
            invalid
                .localization
                .translations
                .get_mut("fr")
                .unwrap()
                .strings
                .insert(key.into(), "bad".into());
            assert!(invalid.validate().is_err(), "{key}");
        }
        for tag in ["ko", "fr-ca", "../fr", "fr_CA", "abc-!", "en-", ""] {
            let mut invalid = p.clone();
            invalid
                .localization
                .translations
                .insert(tag.to_owned(), p.localization.translations["fr"].clone());
            assert!(invalid.validate().is_err(), "{tag}");
        }
    }
}
