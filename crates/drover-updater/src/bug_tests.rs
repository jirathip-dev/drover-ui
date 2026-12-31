use std::collections::BTreeMap;
use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use super::sim::{SplitMix64, cases};
use super::updater::{GitHubRelease, SHA256SUMS_ASSET, collect_desktop_releases};
use super::updater_tests::{fresh_temp_dir, release_at, repo_root};

#[test]
fn bug_123_the_newest_desktop_release_wins_in_every_api_order() {
    cases(0x0123_0DE4, 200, |case, rng| {
        let mut releases = Vec::new();
        let mut expected = Vec::new();
        for n in 0..rng.below(9) {
            let tag = format!("build-{n:07x}");
            let stamp = |minute: usize| format!("2026-12-23T{:02}:{:02}:00Z", minute / 60, minute % 60);
            let published = rng.chance(3, 4).then(|| stamp(rng.below(6) * 45));
            let created = rng.chance(3, 4).then(|| stamp(rng.below(6) * 45));
            let desktop = release_at(&tag, published.as_deref(), created.as_deref());
            let kind = rng.below(8);
            releases.push(match kind {
                0 => GitHubRelease { draft: true, ..desktop },
                1 => GitHubRelease {
                    prerelease: true,
                    ..desktop
                },
                2 => {
                    let mut web = desktop;
                    web.assets.retain(|asset| asset.name == SHA256SUMS_ASSET);
                    web
                }
                3 => GitHubRelease {
                    tag_name: format!("v0.{n}.0"),
                    ..desktop
                },
                _ => {
                    expected.push((published.or(created), tag));
                    desktop
                }
            });
        }
        expected.sort_unstable_by(|a, b| b.cmp(a));
        let expected: Vec<String> = expected.into_iter().map(|(_, tag)| tag).collect();
        for _ in 0..6 {
            for last in (1..releases.len()).rev() {
                releases.swap(last, rng.below(last + 1));
            }
            let offered: Vec<String> = collect_desktop_releases(&releases)
                .into_iter()
                .map(|update| update.tag)
                .collect();
            assert_eq!(offered, expected, "case {case}");
        }
    });
}

const XCRUN: &str = r#"#!/usr/bin/env bash
set -euo pipefail
tool="$1"; shift
case "$tool" in
  actool)
    icon="$1"
    while (($#)); do [[ "$1" != --compile ]] || out="$2"; shift; done
    tar -C "$icon" -cf "$STUB_OFFERED" icon.json Assets
    python3 -I - "$icon" <<'PY'
import json, os, sys
layer = json.load(open(sys.argv[1] + "/icon.json"))["groups"][0]["layers"][0]
wanted = {s["value"] for s in layer["image-name-specializations"]}
absent = wanted - set(os.listdir(sys.argv[1] + "/Assets"))
if absent:
    sys.exit(f"actool: no such artwork: {sorted(absent)}")
PY
    cp "$STUB_OFFERED" "$out/Assets.car"
    ;;
  assetutil)
    cp "$2" "$STUB_VALIDATED"
    tar -xOf "$2" icon.json > "$STUB_VALIDATED.json"
    python3 -I - "$STUB_VALIDATED.json" <<'PY'
import json, os, sys
layer = json.load(open(sys.argv[1]))["groups"][0]["layers"][0]
art = {s.get("appearance", "light"): os.path.splitext(s["value"])[0] for s in layer["image-name-specializations"]}
rows = [{"SchemaVersion": 2}]
for appearance, key in (("NSAppearanceNameAqua", "light"), ("NSAppearanceNameDarkAqua", "dark")):
    name = os.environ.get("STUB_" + key.upper()) or art.get(key)
    if name and name != "missing":
        layers = [{"Name": "AppIcon_Assets/" + name}]
        rows.append({"AssetType": "IconGroup", "Appearance": appearance, "Layers": layers})
print(json.dumps(rows))
PY
    ;;
  *) echo "unexpected xcrun $tool" >&2; exit 2 ;;
esac
"#;
const WRITE_LAST_ARG: &str = "#!/usr/bin/env bash\necho stub > \"${@: -1}\"\n";
const SIPS: &str = "#!/usr/bin/env bash\ncp \"$4\" \"${@: -1}\"\n";
const ICONUTIL: &str = "#!/usr/bin/env bash\ncat \"$3\"/*.png > \"${@: -1}\"\n";
const DITTO: &str = "#!/usr/bin/env bash\ncp -R \"$1\" \"$2\"\n";

struct IconTools {
    dir: PathBuf,
    path: String,
}

impl IconTools {
    fn new() -> Self {
        let dir = fresh_temp_dir("macos-icon");
        let bin = dir.join("bin");
        fs::create_dir_all(&bin).expect("create stub bin");
        for (name, script) in [
            ("xcrun", XCRUN),
            ("sips", SIPS),
            ("iconutil", ICONUTIL),
            ("hdiutil", WRITE_LAST_ARG),
            ("ditto", DITTO),
        ] {
            let stub = bin.join(name);
            fs::write(&stub, script).expect("write stub");
            fs::set_permissions(&stub, fs::Permissions::from_mode(0o755)).expect("chmod stub");
        }
        let path = format!("{}:{}", bin.display(), std::env::var("PATH").unwrap_or_default());
        Self { dir, path }
    }

    fn run(&self, script: impl AsRef<Path>, light: &str, dark: &str, args: &[&Path]) -> Output {
        let mut cmd = Command::new("bash");
        for secret in [
            "MACOS_CERT_P12",
            "MACOS_CERT_PASSWORD",
            "ASC_KEY_ID",
            "ASC_ISSUER_ID",
            "ASC_KEY_P8",
        ] {
            cmd.env_remove(secret);
        }
        cmd.arg(repo_root().join("scripts").join(script))
            .args(args)
            .env("PATH", &self.path)
            .env("STUB_OFFERED", self.dir.join("offered.car"))
            .env("STUB_VALIDATED", self.dir.join("validated.car"))
            .env("STUB_LIGHT", light)
            .env("STUB_DARK", dark)
            .output()
            .expect("run packaging script")
    }
}

fn check_only_its_own_artwork_ships(light: &str) {
    let tools = IconTools::new();
    for dark in ["light", "dark", "missing"] {
        let resources = tools.dir.join(format!("{light}-{dark}"));
        let built = tools.run("macos-app-icon.sh", light, dark, &[&resources]);
        let good = (light, dark) == ("light", "dark");
        let said = String::from_utf8_lossy(&built.stderr);
        assert_eq!(built.status.success(), good, "{light}/{dark}: {said}");
        assert_eq!(resources.join("Assets.car").exists(), good, "{light}/{dark}");
        assert_eq!(said.contains("missing an appearance"), !good, "{light}/{dark}: {said}");
    }
    drop(fs::remove_dir_all(&tools.dir));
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

fn approved_artwork() -> [Vec<u8>; 2] {
    let sources = repo_root().join("apple/App/Drover/Assets.xcassets/AppIcon.appiconset");
    let art = ["icon-light.png", "icon-dark.png"].map(|name| fs::read(sources.join(name)).expect("read artwork"));
    assert!(art[0] != art[1], "the approved artwork is the same in light and dark");
    art
}

fn check_catalog_artwork(catalog: &Path) -> Result<(), String> {
    let dir = fresh_temp_dir("icon-catalog");
    let unpacked = Command::new("tar").arg("-xf").arg(catalog).arg("-C").arg(&dir).status();
    assert!(unpacked.expect("run tar").success(), "{}", catalog.display());
    let icon = fs::read(dir.join("icon.json")).expect("read icon.json");
    let icon: serde_json::Value = serde_json::from_slice(&icon).expect("parse icon.json");
    let files: BTreeMap<String, Vec<u8>> = fs::read_dir(dir.join("Assets"))
        .expect("list artwork")
        .map(|entry| entry.expect("artwork entry"))
        .map(|entry| {
            let name = entry.file_name().into_string().expect("artwork name");
            (name, fs::read(entry.path()).expect("read packaged artwork"))
        })
        .collect();
    drop(fs::remove_dir_all(&dir));
    let only = |value: &serde_json::Value| {
        value
            .as_array()
            .filter(|items| items.len() == 1)
            .map(|items| items[0].clone())
    };
    let layer = only(&icon["groups"])
        .and_then(|group| only(&group["layers"]))
        .ok_or("the icon is not a single layer")?;
    let mut references = BTreeMap::new();
    for entry in layer["image-name-specializations"].as_array().ok_or("no artwork")? {
        let appearance = entry["appearance"].as_str().unwrap_or("light");
        let name = entry["value"].as_str().ok_or("an appearance without artwork")?;
        if references.insert(appearance, name).is_some() {
            return Err(format!("{appearance} is specialized twice"));
        }
    }
    for (appearance, approved) in ["light", "dark"].into_iter().zip(approved_artwork()) {
        let name = references
            .remove(appearance)
            .ok_or_else(|| format!("{appearance} has no artwork"))?;
        let packaged = files
            .get(name)
            .ok_or_else(|| format!("{appearance} references missing {name}"))?;
        if *packaged != approved {
            return Err(format!("{appearance} references unapproved {name}"));
        }
    }
    Ok(())
}

fn assert_approved_artwork(resources: &Path, validated: &Path) {
    let read = |path: &Path| fs::read(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let [light, _] = approved_artwork();
    assert!(read(&resources.join("Drover.icns")) == light.repeat(10), "Drover.icns");
    let catalog = resources.join("Assets.car");
    assert!(
        read(&catalog) == read(validated),
        "the packaged catalog is not the validated one"
    );
    assert_eq!(check_catalog_artwork(&catalog), Ok(()));
}

const REFERENCE: &str = r#""appearance" : "dark", "value" : "dark.png""#;
const COPY: &str = r#"cp "$dark_png" "$icon/Assets/dark.png""#;

fn check_dark_references<const N: usize>(edits: [(&str, String, bool, Result<(), String>); N]) {
    let tools = IconTools::new();
    let checkout = tools.dir.join("checkout");
    fs::create_dir_all(checkout.join("scripts")).expect("create checkout");
    symlink(repo_root().join("apple"), checkout.join("apple")).expect("link artwork");
    let script = checkout.join("scripts/macos-app-icon.sh");
    let source = fs::read_to_string(repo_root().join("scripts/macos-app-icon.sh")).expect("read script");
    assert_eq!(
        (source.matches(REFERENCE).count(), source.matches(COPY).count()),
        (1, 1)
    );
    for (name, copy, builds, verdict) in edits {
        let reference = REFERENCE.replace("dark.png", name);
        fs::write(&script, source.replace(REFERENCE, &reference).replace(COPY, &copy)).expect("write script");
        let resources = tools.dir.join("resources");
        let built = tools.run(&script, "", "", &[&resources]);
        let said = String::from_utf8_lossy(&built.stderr);
        assert_eq!(built.status.success(), builds, "{name}: {said}");
        assert_eq!(resources.join("Assets.car").exists(), builds, "{name}");
        assert_eq!(check_catalog_artwork(&tools.dir.join("offered.car")), verdict, "{name}");
        fs::remove_dir_all(&resources).expect("clear resources");
    }
    drop(fs::remove_dir_all(&tools.dir));
}

#[test]
fn bug_122_dark_references_to_missing_artwork_are_refused() {
    let missing = |name: &str| Err(format!("dark references missing {name}"));
    check_dark_references([
        ("dark.png", COPY.to_owned(), true, Ok(())),
        ("dark.jpg", COPY.to_owned(), false, missing("dark.jpg")),
        ("Dark.png", COPY.to_owned(), false, missing("Dark.png")),
    ]);
}

#[test]
fn bug_122_dark_references_to_wrong_artwork_are_refused() {
    let light_as = |name: &str| format!("{COPY}\ncp \"$light_png\" \"$icon/Assets/{name}\"");
    let unapproved = |name: &str| Err(format!("dark references unapproved {name}"));
    check_dark_references([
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

#[test]
fn bug_122_the_packaged_app_names_the_catalog_with_the_dark_icon() {
    let tools = IconTools::new();
    let binary = tools.dir.join("drover-desktop");
    fs::write(&binary, "#!/bin/sh\n").expect("write binary");
    let package = |dark: &str, out: &Path| {
        let flag = Path::new;
        let args = [
            flag("--binary"),
            &binary,
            flag("--tag"),
            flag("build-test"),
            flag("--out-dir"),
            out,
        ];
        tools.run("package-macos-app.sh", "", dark, &args)
    };
    let archive = "Drover-build-test-aarch64.app.tar.gz";
    let refused = tools.dir.join("refused");
    assert!(!package("missing", &refused).status.success());
    assert!(!refused.join(archive).exists());

    let out = tools.dir.join("out");
    let packed = package("", &out);
    assert!(packed.status.success(), "{}", String::from_utf8_lossy(&packed.stderr));
    let unpacked = Command::new("tar")
        .arg("-xzf")
        .arg(out.join(archive))
        .arg("-C")
        .arg(&tools.dir)
        .status()
        .expect("run tar");
    assert!(unpacked.success());
    let contents = tools.dir.join("Drover.app/Contents");
    let plist = fs::read_to_string(contents.join("Info.plist")).expect("read Info.plist");
    let plist: String = plist.split_whitespace().collect();
    for (key, value) in [("CFBundleIconFile", "Drover"), ("CFBundleIconName", "AppIcon")] {
        assert!(
            plist.contains(&format!("<key>{key}</key><string>{value}</string>")),
            "{key}"
        );
    }
    assert_approved_artwork(&contents.join("Resources"), &tools.dir.join("validated.car"));
    drop(fs::remove_dir_all(&tools.dir));
}

const XCODES: [(&str, bool); 7] = [
    ("Xcode.app", true),
    ("Xcode_26.4.app", true),
    ("Xcode_27.app", true),
    ("Xcode_27.2.app", true),
    ("Xcode_27.10.app", true),
    ("Xcode_27.11_Release_Candidate.app", false),
    ("Xcode_28_beta.app", false),
];

fn install_xcodes(rng: &mut SplitMix64, apps: &Path) -> Vec<(&'static str, bool)> {
    fs::create_dir(apps).expect("create apps dir");
    let density = rng.below(5);
    let mut installed = XCODES.to_vec();
    installed.retain(|_| rng.chance(density, 5));
    for (name, _) in &installed {
        fs::create_dir(apps.join(name)).expect("install Xcode");
    }
    if let Some((target, _)) = rng.pick(&installed) {
        for link in ["Xcode.app", "Xcode_29.app"] {
            if !apps.join(link).exists() {
                symlink(target, apps.join(link)).expect("link Xcode");
            }
        }
    }
    installed
}

const XCODE_STUBS: &str = r#"
xcodebuild() { :; }
realpath() {
  local real
  real=$(command realpath "$1")
  printf '%s\n' "/Applications${real#"$APPS"}"
}
"#;

#[test]
fn bug_193_the_newest_released_xcode_is_picked_whatever_is_installed() {
    let workflow = fs::read_to_string(repo_root().join(".github/workflows/testflight.yml")).expect("read workflow");
    let step = workflow
        .split("- name: Select Xcode\n        run: |\n")
        .nth(1)
        .expect("step");
    let step = step.split("\n      - ").next().expect("step body");
    let root = fresh_temp_dir("xcodes").canonicalize().expect("real temp dir");
    let (mut none, mut prerelease, mut picked) = (0, 0, 0);
    cases(0x0193_0A99, 48, |case, rng| {
        let apps = root.join(format!("case {case} beta Release_Candidate $HOME [a-z]"));
        let installed = install_xcodes(rng, &apps);
        let env = apps.join("env");
        let run = Command::new("bash")
            .args(["-e", "-c"])
            .arg(format!("{XCODE_STUBS}{}", step.replace("/Applications", "\"$APPS\"")))
            .env("APPS", &apps)
            .env("GITHUB_ENV", &env)
            .output()
            .expect("run the step");
        let said = String::from_utf8_lossy(&run.stdout);
        let newest = installed.iter().rfind(|(_, released)| *released);
        assert_eq!(
            run.status.success(),
            newest.is_some(),
            "case {case} {installed:?}: {said}"
        );
        if let Some((name, _)) = newest {
            picked += 1;
            let chosen = fs::read_to_string(&env).expect("read chosen Xcode");
            let expected = format!("DEVELOPER_DIR=/Applications/{name}/Contents/Developer\n");
            assert_eq!(chosen, expected, "case {case} {installed:?}");
        } else if installed.is_empty() {
            none += 1;
            assert!(said.contains("::error::no Xcode installed"), "case {case}: {said}");
        } else {
            prerelease += 1;
            assert!(said.contains("::error::only prerelease Xcodes"), "case {case}: {said}");
        }
    });
    assert!(
        none > 0 && prerelease > 0 && picked > 0,
        "{none} none, {prerelease} prerelease, {picked} picked"
    );
    drop(fs::remove_dir_all(&root));
}
