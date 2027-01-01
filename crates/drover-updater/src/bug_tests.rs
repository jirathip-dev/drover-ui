use std::fs;
use std::os::unix::fs::symlink;
use std::path::Path;
use std::process::Command;

use super::sim::{SplitMix64, cases, check_all};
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
  real=$(cd -P "$1" && pwd)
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
    let mut machines = Vec::new();
    cases(0x0193_0A99, 48, |case, rng| {
        let apps = root.join(format!("case {case} beta Release_Candidate $HOME [a-z]"));
        let installed = install_xcodes(rng, &apps);
        match installed.iter().rfind(|(_, released)| *released) {
            Some(_) => picked += 1,
            None if installed.is_empty() => none += 1,
            None => prerelease += 1,
        }
        machines.push((apps, installed));
    });
    check_all(&machines, |case, (apps, installed)| {
        let env = apps.join("env");
        let run = Command::new("bash")
            .args(["-e", "-c"])
            .arg(format!("{XCODE_STUBS}{}", step.replace("/Applications", "\"$APPS\"")))
            .env("APPS", apps)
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
            let chosen = fs::read_to_string(&env).expect("read chosen Xcode");
            let expected = format!("DEVELOPER_DIR=/Applications/{name}/Contents/Developer\n");
            assert_eq!(chosen, expected, "case {case} {installed:?}");
        } else if installed.is_empty() {
            assert!(said.contains("::error::no Xcode installed"), "case {case}: {said}");
        } else {
            assert!(said.contains("::error::only prerelease Xcodes"), "case {case}: {said}");
        }
    });
    assert!(
        none > 0 && prerelease > 0 && picked > 0,
        "{none} none, {prerelease} prerelease, {picked} picked"
    );
    drop(fs::remove_dir_all(&root));
}
