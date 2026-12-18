//! Choose launch targets from installed module files, never by scanning the
//! destination directory or by accepting a path from the web view.
use crate::model::{Project, Shortcut, relative};
use std::{collections::BTreeMap, path::Path};

fn key(path: &str) -> String {
    path.replace('\\', "/").to_lowercase()
}

fn exe(path: &str) -> bool {
    Path::new(path)
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("exe"))
}

pub fn is_launcher(s: &Shortcut) -> bool {
    s.location == "desktop" && exe(&s.path)
}

fn valid_name(name: &str) -> bool {
    !name.trim().is_empty()
        && relative(name, false).is_ok_and(|path| path.components().count() == 1)
        && relative(&format!("{name}.lnk"), false).is_ok()
}

pub fn candidates(p: &Project, paths: impl IntoIterator<Item = impl AsRef<str>>) -> Vec<Shortcut> {
    let mut installed = BTreeMap::new();
    for path in paths {
        let path = path.as_ref();
        if exe(path) && relative(path, false).is_ok() {
            installed.insert(key(path), path.replace('\\', "/"));
        }
    }
    for path in p
        .settings
        .files
        .iter()
        .chain(p.services.iter().map(|s| &s.path))
    {
        installed.remove(&key(path));
    }
    // Explicit desktop launchers are a group. Never substitute a different
    // executable if a project deliberately targets an optional module.
    if p.shortcuts.iter().any(is_launcher) {
        return p
            .shortcuts
            .iter()
            .filter(|link| is_launcher(link))
            .filter_map(|link| {
                Some(Shortcut {
                    path: installed.get(&key(&link.path))?.clone(),
                    ..link.clone()
                })
            })
            .collect();
    }
    let menu = p
        .shortcuts
        .iter()
        .filter(|s| s.location == "start_menu" && exe(&s.path));
    let fallback = &p.autoupdate.executable;
    let (name, path) =
        if let Some(link) = menu.clone().find(|s| installed.contains_key(&key(&s.path))) {
            (&link.name, &installed[&key(&link.path)])
        } else if let Some(path) = installed.get(&key(fallback)) {
            (&p.app.name, path)
        } else if installed.len() == 1 && fallback.is_empty() && menu.count() == 0 {
            (&p.app.name, installed.values().next().unwrap())
        } else {
            return Vec::new();
        };
    let name = [
        Some(name.as_str()),
        Path::new(path).file_stem().and_then(|s| s.to_str()),
        Some(p.app.id.as_str()),
    ]
    .into_iter()
    .flatten()
    .find(|n| valid_name(n));
    let Some(name) = name else { return Vec::new() };
    if p.shortcuts
        .iter()
        .any(|s| s.location == "desktop" && s.name.to_lowercase() == name.to_lowercase())
    {
        return Vec::new();
    }
    vec![Shortcut {
        name: name.to_owned(),
        path: path.clone(),
        location: "desktop".into(),
    }]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prefer_explicit_launchers_and_do_not_guess_a_helper() {
        let mut p: Project = serde_json::from_str(crate::project::TEMPLATE).unwrap();
        let files = ["bin/main.exe", "helper.exe"];
        assert!(candidates(&p, files).is_empty());
        p.autoupdate.executable = "helper.exe".into();
        assert_eq!(candidates(&p, files)[0].path, "helper.exe");
        p.shortcuts.push(Shortcut {
            name: "메뉴".into(),
            path: r"bin\Main.EXE".into(),
            location: "start_menu".into(),
        });
        assert_eq!(candidates(&p, files)[0].path, "bin/main.exe");
        p.shortcuts.push(Shortcut {
            name: "앱".into(),
            path: "helper.exe".into(),
            location: "desktop".into(),
        });
        assert_eq!(candidates(&p, files)[0].name, "앱");
        assert!(candidates(&p, ["bin/main.exe"]).is_empty());
    }

    #[test]
    fn infer_only_safe_executable_paths_and_shortcut_names() {
        let mut p: Project = serde_json::from_str(crate::project::TEMPLATE).unwrap();
        p.app.name = "Example: Test".into();
        p.settings.files = vec!["settings.exe".into()];
        assert!(candidates(&p, ["data.txt", "settings.exe", "../unsafe.exe"]).is_empty());
        let links = candidates(&p, ["bin/hello.exe", "data.txt"]);
        assert_eq!(links[0].name, "hello");
        assert!(is_launcher(&links[0]));
    }
}
