use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use serde_json::json;

use crate::catalog::check_catalog;

fn repo_root() -> PathBuf {
    PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").expect("crate directory"))
        .parent()
        .and_then(Path::parent)
        .expect("workspace root")
        .to_path_buf()
}

fn approved_artwork() -> [Vec<u8>; 2] {
    let sources = repo_root().join("apple/App/Drover/Assets.xcassets/AppIcon.appiconset");
    let art = ["icon-light.png", "icon-dark.png"].map(|name| fs::read(sources.join(name)).expect("read artwork"));
    assert!(art[0] != art[1], "the approved artwork is the same in light and dark");
    art
}

struct Icon {
    json: serde_json::Value,
    files: BTreeMap<String, Vec<u8>>,
}

impl Icon {
    fn offered_by(script: &str) -> Self {
        let (_, json) = script
            .split_once("cat > \"$icon/icon.json\" <<'EOF'\n")
            .expect("icon.json in the script");
        let (json, _) = json.split_once("\nEOF\n").expect("end of icon.json");
        let [light, dark] = approved_artwork();
        let copies = script
            .lines()
            .filter_map(|line| line.strip_prefix("cp \"$")?.split_once("_png\" \"$icon/Assets/"));
        let files = copies.map(|(artwork, name)| {
            let bytes = match artwork {
                "light" => light.clone(),
                "dark" => dark.clone(),
                other => panic!("unknown artwork {other}"),
            };
            (name.trim_end_matches('"').to_owned(), bytes)
        });
        Self {
            json: serde_json::from_str(json).expect("parse icon.json"),
            files: files.collect(),
        }
    }

    fn references(&self) -> Result<BTreeMap<&str, &str>, String> {
        let only = |value: &'_ serde_json::Value| value.as_array().is_some_and(|items| items.len() == 1);
        let (groups, layers) = (&self.json["groups"], &self.json["groups"][0]["layers"]);
        if !only(groups) || !only(layers) {
            return Err("the icon is not a single layer".to_owned());
        }
        let mut references = BTreeMap::new();
        let entries = layers[0]["image-name-specializations"].as_array();
        for entry in entries.ok_or("no artwork")? {
            let appearance = entry["appearance"].as_str().unwrap_or("light");
            let name = entry["value"].as_str().ok_or("an appearance without artwork")?;
            if references.insert(appearance, name).is_some() {
                return Err(format!("{appearance} is specialized twice"));
            }
        }
        Ok(references)
    }

    fn compile(&self) -> Result<String, String> {
        let references = self.references()?;
        if let Some(absent) = references.values().find(|name| !self.files.contains_key(**name)) {
            return Err(format!("actool: no such artwork: {absent}"));
        }
        let shown = |appearance| Some(references.get(appearance)?.rsplit_once('.')?.0);
        Ok(report(shown("light"), shown("dark")))
    }

    fn check_artwork(&self) -> Result<(), String> {
        let mut references = self.references()?;
        for (appearance, approved) in ["light", "dark"].into_iter().zip(approved_artwork()) {
            let name = references
                .remove(appearance)
                .ok_or_else(|| format!("{appearance} has no artwork"))?;
            let packaged = self
                .files
                .get(name)
                .ok_or_else(|| format!("{appearance} references missing {name}"))?;
            if *packaged != approved {
                return Err(format!("{appearance} references unapproved {name}"));
            }
        }
        Ok(())
    }
}

fn report(light: Option<&str>, dark: Option<&str>) -> String {
    let group = |appearance: &str, artwork: Option<&str>| {
        let layers = [json!({ "Name": format!("AppIcon_Assets/{}", artwork?) })];
        Some(json!({ "AssetType": "IconGroup", "Appearance": appearance, "Layers": layers }))
    };
    let groups = [
        group("NSAppearanceNameAqua", light),
        group("NSAppearanceNameDarkAqua", dark),
    ];
    let rows: Vec<_> = [json!({ "SchemaVersion": 2 })]
        .into_iter()
        .chain(groups.into_iter().flatten())
        .collect();
    json!(rows).to_string()
}

fn check_only_its_own_artwork_ships(light: &str) {
    for dark in ["light", "dark", "missing"] {
        let artwork = |name| Some(name).filter(|name| *name != "missing");
        let checked = check_catalog(&report(artwork(light), artwork(dark)));
        if (light, dark) == ("light", "dark") {
            assert_eq!(checked, Ok(()));
        } else {
            let said = checked.expect_err(dark);
            assert!(said.contains("missing an appearance"), "{light}/{dark}: {said}");
        }
    }
}

#[test]
fn bug_122_an_icon_without_its_own_dark_artwork_never_ships() {
    check_only_its_own_artwork_ships("light");
}

#[test]
fn bug_122_an_icon_with_dark_artwork_in_light_never_ships() {
    check_only_its_own_artwork_ships("dark");
}

#[test]
fn bug_122_an_icon_without_light_artwork_never_ships() {
    check_only_its_own_artwork_ships("missing");
}

#[test]
fn a_catalog_is_judged_by_its_last_icon_group_below_the_header() {
    let good = report(Some("light"), Some("dark"));
    let rows: Vec<serde_json::Value> = serde_json::from_str(&good).expect("rows");
    let without = |index: usize| {
        let mut rows = rows.clone();
        rows.remove(index);
        check_catalog(&json!(rows).to_string())
    };
    assert_eq!(without(2), Err(missing_dark("[]")));
    assert!(without(0).is_err(), "the first row is the header");
    let mut later = rows.clone();
    later.push(
        json!({ "AssetType": "IconGroup", "Appearance": "NSAppearanceNameDarkAqua", "Layers": [{ "Name": "x" }] }),
    );
    assert_eq!(check_catalog(&json!(later).to_string()), Err(missing_dark("[\"x\"]")));
    later[3]["AssetType"] = json!("Image");
    assert_eq!(check_catalog(&json!(later).to_string()), Ok(()));
    assert!(check_catalog("not json").is_err_and(|said| said.contains("no readable report")));
}

fn missing_dark(shown: &str) -> String {
    format!("compiled AppIcon is missing an appearance: NSAppearanceNameDarkAqua -> {shown} (want AppIcon_Assets/dark)")
}

const REFERENCE: &str = r#""appearance" : "dark", "value" : "dark.png""#;
const COPY: &str = r#"cp "$dark_png" "$icon/Assets/dark.png""#;

fn check_dark_references(edits: &[(&str, String, bool, Result<(), String>)]) {
    let source = fs::read_to_string(repo_root().join("scripts/macos-app-icon.sh")).expect("read script");
    assert_eq!(
        (source.matches(REFERENCE).count(), source.matches(COPY).count()),
        (1, 1)
    );
    for (name, copy, builds, verdict) in edits {
        let reference = REFERENCE.replace("dark.png", name);
        let icon = Icon::offered_by(&source.replace(REFERENCE, &reference).replace(COPY, copy));
        let built = icon.compile().and_then(|info| check_catalog(&info));
        assert_eq!(built.is_ok(), *builds, "{name}: {built:?}");
        assert_eq!(icon.check_artwork(), *verdict, "{name}");
    }
}

#[test]
fn bug_122_dark_references_to_missing_artwork_are_refused() {
    let missing = |name: &str| Err(format!("dark references missing {name}"));
    check_dark_references(&[
        ("dark.png", COPY.to_owned(), true, Ok(())),
        ("dark.jpg", COPY.to_owned(), false, missing("dark.jpg")),
        ("Dark.png", COPY.to_owned(), false, missing("Dark.png")),
    ]);
}

#[test]
fn bug_122_dark_references_to_wrong_artwork_are_refused() {
    let light_as = |name: &str| format!("{COPY}\ncp \"$light_png\" \"$icon/Assets/{name}\"");
    let unapproved = |name: &str| Err(format!("dark references unapproved {name}"));
    check_dark_references(&[
        (
            "dark.old.png",
            light_as("dark.old.png"),
            false,
            unapproved("dark.old.png"),
        ),
        ("light.png", COPY.to_owned(), false, unapproved("light.png")),
        ("dark.png", light_as("dark.png"), true, unapproved("dark.png")),
    ]);
}
