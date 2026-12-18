//! Authoring helpers. The signed manifest carries the full text in the existing
//! license step, so installation never reads an external terms file.
use crate::{
    model::{Project, Step, reject_link, under},
    project::{MANIFEST, SourceProject, save_json},
};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{fs::File, io::Read, path::Path};

const KO: &str = include_str!("../templates/eula.ko.txt");
const EN: &str = include_str!("../templates/eula.en.txt");
const MAX_BYTES: u64 = 256 * 1024;

fn lf(text: &str) -> String {
    text.replace("\r\n", "\n").replace('\r', "\n")
}

pub fn template(language: &str) -> String {
    lf((if language == "en" { EN } else { KO }).trim_end())
}

fn validate_text(text: &str) -> Result<()> {
    ensure!(!text.trim().is_empty(), "사용권 계약 본문이 비어 있습니다.");
    ensure!(!text.contains('\0'), "EULA text contains a NUL character");
    Ok(())
}

pub fn read_text(path: &Path) -> Result<String> {
    reject_link(path)?;
    let file = File::open(path).with_context(|| path.display().to_string())?;
    let meta = file.metadata()?;
    ensure!(meta.is_file(), "Expected a regular EULA text file");
    ensure!(meta.len() <= MAX_BYTES, "EULA file exceeds 256 KiB");
    let mut bytes = Vec::new();
    file.take(MAX_BYTES + 1).read_to_end(&mut bytes)?;
    ensure!(bytes.len() as u64 <= MAX_BYTES, "EULA file exceeds 256 KiB");
    let text = std::str::from_utf8(&bytes).context("Use UTF-8 plain text for the EULA")?;
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    validate_text(text)?;
    Ok(lf(text))
}

/// Only normalize editable projects. Keep old packages and receipts intact.
pub fn normalize(project: &mut Project) {
    let steps = &mut project.steps;
    if let Some(index) = steps.iter().position(|s| s.kind == "license") {
        let step = steps.remove(index);
        let to = steps
            .iter()
            .position(|s| s.kind == "welcome")
            .map_or(0, |i| i + 1);
        steps.insert(to, step);
    }
}

pub fn validate_source(project: &Project) -> Result<()> {
    if let Some(step) = project.steps.iter().find(|s| s.kind == "license") {
        validate_text(&step.body)?;
    }
    Ok(())
}

pub fn command(root: &Path, standard: bool, file: Option<&Path>, remove: bool) -> Result<Value> {
    let mut src = SourceProject::load(root)?;
    let project = &mut src.project;
    let mut indices = project
        .steps
        .iter()
        .enumerate()
        .filter_map(|(i, step)| (step.kind == "license").then_some(i));
    let existing = indices.next();
    ensure!(indices.next().is_none(), "duplicate step: license");
    if remove {
        let Some(index) = existing else {
            return Ok(Value::Null);
        };
        project.steps.remove(index);
        for translation in project.localization.translations.values_mut() {
            translation
                .strings
                .retain(|key, _| !key.starts_with("step.license."));
        }
    } else if standard || file.is_some() {
        let title = if project.wizard_language == "en" {
            "License agreement"
        } else {
            "사용권 계약"
        };
        let body = match file {
            Some(path) => read_text(path)?,
            None => template(&project.wizard_language),
        };
        if let Some(index) = existing {
            project.steps[index].body = body;
        } else {
            project.steps.push(Step {
                kind: "license".into(),
                title: title.into(),
                body,
                next: String::new(),
            });
            normalize(project);
        }
    }
    if remove || standard || file.is_some() {
        src.validate(Some(root))?;
        save_json(&under(root, MANIFEST)?, &src.project)?;
    }
    Ok(json!(
        src.project.steps.iter().find(|s| s.kind == "license")
    ))
}
