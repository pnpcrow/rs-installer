//! Settings are seed files. Only an explicit settings migration may replace one.
use super::*;
use std::{collections::BTreeSet, io::Read};

pub(super) fn key(name: &str) -> String {
    name.replace('\\', "/").to_lowercase()
}

pub(super) fn paths(p: &Project) -> BTreeSet<String> {
    p.settings.files.iter().map(|s| key(s)).collect()
}

pub(super) fn retained(
    old: Option<&Receipt>,
    p: &Project,
    files: &BTreeMap<String, String>,
) -> Vec<String> {
    let Some(old) = old else { return vec![] };
    let settings = paths(p);
    let supplied: BTreeSet<_> = files.keys().map(|n| key(n)).collect();
    old.files
        .keys()
        .chain(&old.retained_settings)
        .filter(|name| {
            let k = key(name);
            settings.contains(&k) && !supplied.contains(&k)
        })
        .cloned()
        .collect()
}

/// Carry forward an older protection even if the rollback package predates it.
pub(super) fn inherit(p: &mut Project, old: &Project) {
    let mut known = paths(p);
    for name in &old.settings.files {
        if known.insert(key(name)) {
            p.settings.files.push(name.clone());
        }
    }
    for entry in &mut p.registry {
        entry.preserve |= old.registry.iter().any(|v| {
            v.preserve
                && v.key.to_lowercase() == entry.key.to_lowercase()
                && v.name.to_lowercase() == entry.name.to_lowercase()
        });
    }
}

pub(super) struct Migration<'a> {
    pub old: Option<&'a Receipt>,
    pub directory: &'a Path,
    pub stage: &'a Path,
    pub files: &'a BTreeMap<String, String>,
}

impl Migration<'_> {
    pub fn run(
        &self,
        hooks: &mut Hooks,
        ctx: &Value,
        p: &Project,
        report: &mut Report,
    ) -> Result<BTreeMap<String, String>> {
        if !hooks.has_migration()? {
            return Ok(BTreeMap::new());
        }
        let declared = paths(p);
        let mut current = serde_json::Map::new();
        let mut originals = BTreeMap::new();
        let mut remaining = 4 * 1024 * 1024u64;
        let owned: BTreeMap<_, _> = match self.old {
            Some(old) => old
                .files
                .keys()
                .chain(&old.retained_settings)
                .map(|s| (key(s), s))
                .collect(),
            // A verified predecessor has no RS Installer receipt. Limit access to
            // the settings listed by the signed project and approved in the wizard.
            None => p.settings.files.iter().map(|s| (key(s), s)).collect(),
        };
        // Only expose managed, explicitly named text files to the signed update.
        // Never send their contents to plan, the receipt, or the progress stream.
        for name in &p.settings.files {
            let Some(previous) = owned.get(&key(name)) else {
                continue;
            };
            let path = under(self.directory, previous)?;
            if !path.try_exists()? {
                continue;
            }
            let mut data = Vec::new();
            File::open(&path)?
                .take(remaining + 1)
                .read_to_end(&mut data)?;
            remaining = remaining
                .checked_sub(data.len() as u64)
                .context("migration settings exceed 4 MiB")?;
            originals.insert(key(name), hex::encode(Sha256::digest(&data)));
            let text = String::from_utf8(data)
                .with_context(|| format!("expected UTF-8 setting: {name}"))?;
            current.insert(name.replace('\\', "/"), Value::String(text));
        }
        let mut args = ctx.clone();
        args["settings"] = Value::Object(current);
        let mut migrated = BTreeMap::new();
        for Event(kind, name, content) in hooks.call(Hook::MigrateSettings, &args)? {
            if kind == "log" {
                report(86, &name)?;
                continue;
            }
            relative(&name, false)?;
            let id = key(&name);
            ensure!(
                kind == "write" && declared.contains(&id),
                "migration target is not a declared setting: {name}"
            );
            let dest = self
                .files
                .keys()
                .find(|k| key(k) == id)
                .with_context(|| format!("migration requires a packaged default: {name}"))?;
            ensure!(
                !migrated.contains_key(&id),
                "duplicate migration output: {name}"
            );
            let path = under(self.directory, dest)?;
            let before = originals.get(&id).cloned().unwrap_or_default();
            ensure!(
                !before.is_empty() || !path.try_exists()?,
                "settings collision: {name}"
            );
            fs::write(under(self.stage, dest)?, content.as_bytes())?;
            migrated.insert(id, before);
        }
        Ok(migrated)
    }
}
