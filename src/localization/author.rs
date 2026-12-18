use super::*;
use crate::model::{self, under};

/// "source" is reference text for a translator, never imported as settings.
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct File {
    language: String,
    name: String,
    base: String,
    strings: Strings,
    #[serde(default, skip_serializing_if = "Strings::is_empty")]
    source: Strings,
}
impl File {
    fn into_entry(self) -> Result<(String, Translation)> {
        let entry = Translation {
            name: self.name,
            base: self.base,
            strings: self.strings,
        };
        validate_entry(&self.language, &entry)?;
        Ok((self.language, entry))
    }
}

fn read(path: &Path) -> Result<File> {
    model::reject_link(path)?;
    ensure!(path.is_file(), "expected a translation JSON file");
    Ok(serde_json::from_str(&project::read_text(path)?)?)
}

#[cfg(windows)]
pub fn read_file(path: &Path) -> Result<Value> {
    let (language, entry) = read(path)?.into_entry()?;
    Ok(json!({"language":language,"name":entry.name,"base":entry.base,"strings":entry.strings}))
}

pub fn write_file(path: &Path, data: Value) -> Result<()> {
    ensure!(
        path.extension()
            .is_some_and(|s| s.eq_ignore_ascii_case("json"))
            && !path
                .file_name()
                .is_some_and(|s| s.eq_ignore_ascii_case(project::MANIFEST)),
        "choose a translation .json file other than installer.json"
    );
    let _: (String, Translation) = serde_json::from_value::<File>(data.clone())?.into_entry()?;
    ensure!(
        serde_json::to_vec_pretty(&data)?.len() < 4 * 1024 * 1024,
        "translation export exceeds 4 MiB"
    );
    project::save_json(path, &data)
}

fn export_file(p: &Project, tag: &str) -> Result<File> {
    ensure!(
        valid_tag(tag) && tag != p.wizard_language,
        "choose a valid target language other than {}",
        p.wizard_language
    );
    let mut source = Strings::new();
    fields(&mut p.clone(), |key, text| {
        source.insert(key.to_owned(), text.clone());
    });
    for (key, text) in UI
        .get(&p.wizard_language)
        .context("wizard_language must be ko or en")?
    {
        source.insert(format!("ui.{key}"), text.clone());
    }
    let existing = p
        .localization
        .translations
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(tag));
    let tag = existing.map_or(tag, |(k, _)| k.as_str());
    let mut entry = existing
        .map(|(_, entry)| entry.clone())
        .unwrap_or_else(|| Translation {
            name: match tag {
                "ko" => "한국어",
                "en" => "English",
                _ => tag,
            }
            .into(),
            base: if tag.split('-').next() == Some("ko") {
                "ko"
            } else {
                "en"
            }
            .into(),
            strings: Strings::new(),
        });
    // Keep empty fields editable in the exported file. Only nonempty strings
    // override authored copy, or the built-in UI for the selected base.
    for key in source.keys() {
        entry.strings.entry(key.clone()).or_default();
    }
    Ok(File {
        language: tag.into(),
        name: entry.name,
        base: entry.base,
        strings: entry.strings,
        source,
    })
}

pub fn command(
    root: &Path,
    export: Option<&str>,
    output: Option<&Path>,
    import: Option<&Path>,
    remove: Option<&str>,
) -> Result<Value> {
    let mut src = SourceProject::load(root)?;
    let p = &mut src.project;
    if let Some(tag) = export {
        let data = json!(export_file(p, tag)?);
        if let Some(path) = output {
            write_file(path, data)?;
            return Ok(json!({"language":tag,"output":path}));
        }
        return Ok(data);
    }
    if let Some(path) = import {
        let (tag, mut entry) = read(path)?.into_entry()?;
        entry.strings.retain(|_, value| !value.trim().is_empty());
        p.localization
            .translations
            .retain(|k, _| !k.eq_ignore_ascii_case(&tag));
        p.localization.translations.insert(tag, entry);
    }
    if let Some(tag) = remove {
        let locales = &mut p.localization.translations;
        let before = locales.len();
        locales.retain(|k, _| !k.eq_ignore_ascii_case(tag));
        ensure!(locales.len() != before, "unknown translation");
    }
    if import.is_some() || remove.is_some() {
        src.validate(Some(root))?;
        project::save_json(&under(root, project::MANIFEST)?, &src.project)?;
    }
    let p = &src.project;
    Ok(
        json!({"default":p.wizard_language,"auto_detect":p.localization.auto_detect,
      "show_selector":p.localization.show_selector,
      "languages":std::iter::once(&p.wizard_language).chain(p.localization.translations.keys()).collect::<Vec<_>>()}),
    )
}
