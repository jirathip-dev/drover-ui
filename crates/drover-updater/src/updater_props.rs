use std::fs;
use std::io;
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::path::{Component, Path, PathBuf};

use proptest::collection::vec;
use proptest::prelude::*;

use super::updater::{
    APP_BUNDLE_NAME, BuildInfo, UpdateComparison, compare_release, parse_semver, validate_tar_entries,
};
use super::updater_swap::{
    InstallPaths, PendingAppSwap, acknowledge_pending_update, probe_effective_uid, recover_interrupted_swaps,
};
use super::updater_tests::fresh_temp_dir;

const TX_ID: &str = "4242-7";
const ACK_TOKEN: &str = "ack-token";
const APP_FILES: [&str; 2] = ["Contents/Info.plist", "Contents/MacOS/drover-desktop"];

struct TempDir(PathBuf);

impl Drop for TempDir {
    fn drop(&mut self) {
        drop(fs::remove_dir_all(&self.0));
    }
}

struct SimulatedCrash;

fn finishes(swap: impl FnOnce() -> bool) -> bool {
    catch_unwind(AssertUnwindSafe(swap)).unwrap_or_else(|payload| {
        if payload.is::<SimulatedCrash>() {
            false
        } else {
            resume_unwind(payload)
        }
    })
}

#[test]
fn a_simulated_crash_is_an_unfinished_swap() {
    assert!(!finishes(|| resume_unwind(Box::new(SimulatedCrash))));
}

#[test]
#[should_panic(expected = "a bug in the swap")]
fn an_unexpected_panic_is_not_a_simulated_crash() {
    finishes(|| panic!("a bug in the swap"));
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Fault {
    None,
    Refuse,
    CrashBefore,
    CrashAfter,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Ending {
    Crash,
    CrashAcknowledged,
    Commit,
    RollBack,
}

fn fault() -> impl Strategy<Value = Fault> {
    prop_oneof![
        4 => Just(Fault::None),
        1 => Just(Fault::Refuse),
        1 => Just(Fault::CrashBefore),
        1 => Just(Fault::CrashAfter),
    ]
}

fn ending() -> impl Strategy<Value = Ending> {
    prop::sample::select(vec![
        Ending::Crash,
        Ending::CrashAcknowledged,
        Ending::Commit,
        Ending::RollBack,
    ])
}

fn write_app(app: &Path, version: &str) {
    fs::create_dir_all(app.join("Contents/MacOS")).unwrap();
    for file in APP_FILES {
        fs::write(app.join(file), version).unwrap();
    }
}

fn is_present(path: &Path) -> io::Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(_) => Ok(true),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(err) => Err(err),
    }
}

fn installed(app: &Path) -> io::Result<Option<String>> {
    if !is_present(app)? {
        return Ok(None);
    }
    let [plist, binary] = APP_FILES.map(|file| fs::read_to_string(app.join(file)));
    let (plist, binary) = (plist?, binary?);
    if plist == binary {
        Ok(Some(plist))
    } else {
        Err(io::Error::other(format!("{plist} plist with {binary} binary")))
    }
}

#[test]
fn only_an_absent_or_whole_app_counts_as_installed() {
    let temp = TempDir(fresh_temp_dir("installed-app"));
    let app = temp.0.join(APP_BUNDLE_NAME);
    assert_eq!(installed(&app).unwrap(), None);
    write_app(&app, "new");
    assert_eq!(installed(&app).unwrap().as_deref(), Some("new"));
    for file in APP_FILES {
        fs::write(app.join(file), "old").unwrap();
        assert!(installed(&app).is_err(), "{file} of another version");
        fs::remove_file(app.join(file)).unwrap();
        assert!(installed(&app).is_err(), "{file} is missing");
        write_app(&app, "new");
    }
    assert!(installed(&app.join("Contents/Info.plist/nested")).is_err());
}

fn rename_with(fault: Fault, from: &Path, to: &Path) -> io::Result<()> {
    match fault {
        Fault::None => fs::rename(from, to),
        Fault::Refuse => Err(io::Error::other("refused")),
        Fault::CrashBefore => resume_unwind(Box::new(SimulatedCrash)),
        Fault::CrashAfter => {
            fs::rename(from, to).unwrap();
            resume_unwind(Box::new(SimulatedCrash))
        }
    }
}

fn swap(paths: &InstallPaths, uid: u32, faults: &[Fault], ending: Ending) -> bool {
    let calls = std::cell::Cell::new(0);
    let refused = std::cell::Cell::new(false);
    let rename = |from: &Path, to: &Path| {
        let fault = faults.get(calls.replace(calls.get() + 1)).copied();
        let fault = fault.unwrap_or(Fault::None);
        refused.set(refused.get() || fault == Fault::Refuse);
        rename_with(fault, from, to)
    };
    let begun = PendingAppSwap::begin(paths, uid, TX_ID, ACK_TOKEN, "build-abcdef0", &rename);
    assert_eq!(
        begun.is_err(),
        refused.get(),
        "only a refused rename stops a swap: {begun:?}"
    );
    let Ok(pending) = begun else {
        return false;
    };
    match ending {
        Ending::Crash => false,
        Ending::CrashAcknowledged => {
            let acknowledged = acknowledge_pending_update(&paths.canonical_live_app, TX_ID, ACK_TOKEN);
            assert_eq!(acknowledged, Ok(true), "the new app acknowledges its own swap");
            true
        }
        Ending::Commit => {
            pending.commit();
            true
        }
        Ending::RollBack => {
            let aside = paths.canonical_parent.join(".drover-failed-app");
            pending.rollback("replacement failed", Some(&aside), &rename);
            false
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
enum Identifier {
    Number(u64),
    Text(&'static str),
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
enum Stage {
    Prerelease(Vec<Identifier>),
    Stable,
}

type Version = (u64, u64, u64, Stage);

fn stage() -> impl Strategy<Value = Stage> {
    let number = prop_oneof![0..12_u64, 95..105_u64, any::<u64>()].prop_map(Identifier::Number);
    let text = prop::sample::select(vec!["alpha", "beta", "rc", "rc1", "1a", "x", "x-1"]).prop_map(Identifier::Text);
    let named = (Just(Identifier::Text("rc")), number.clone()).prop_map(|(name, number)| vec![name, number]);
    let mixed = vec(prop_oneof![number, text], 1..4);
    prop_oneof![
        2 => Just(Stage::Stable),
        2 => named.prop_map(Stage::Prerelease),
        1 => mixed.prop_map(Stage::Prerelease),
    ]
}

fn versions() -> impl Strategy<Value = [Version; 3]> {
    let core = || (0..3_u64, 0..3_u64, 0..3_u64);
    let cores = prop_oneof![core().prop_map(|core| [core; 3]), [core(), core(), core()]];
    (cores, [stage(), stage(), stage()]).prop_map(|(cores, stages)| {
        let mut stages = stages.into_iter();
        cores.map(|(major, minor, patch)| (major, minor, patch, stages.next().unwrap()))
    })
}

fn prerelease(stage: &Stage) -> Option<String> {
    let Stage::Prerelease(identifiers) = stage else {
        return None;
    };
    let identifiers = identifiers.iter().map(|identifier| match identifier {
        Identifier::Number(number) => number.to_string(),
        Identifier::Text(text) => (*text).to_owned(),
    });
    Some(identifiers.collect::<Vec<_>>().join("."))
}

fn tag((major, minor, patch, stage): &Version) -> String {
    let pre = prerelease(stage).map_or_default(|pre| format!("-{pre}"));
    format!("v{major}.{minor}.{patch}{pre}")
}

fn offered(running: &str, release: &str) -> bool {
    let current = BuildInfo {
        version: "0.0.0".to_owned(),
        commit_sha: None,
        build_tag: Some(running.to_owned()),
        commit_timestamp: None,
    };
    compare_release(&current, release, None, None, None) == UpdateComparison::UpdateAvailable
}

#[test]
fn a_prerelease_with_a_smaller_number_is_not_offered() {
    assert!(offered("v1.0.0-rc.9", "v1.0.0-rc.10"));
    assert!(!offered("v1.0.0-rc.10", "v1.0.0-rc.9"));
}

fn entry() -> impl Strategy<Value = String> {
    let part = prop::sample::select(vec![
        "Drover.app",
        "Drover.app",
        "Contents",
        "..",
        ".",
        "",
        "...",
        "..a",
        "Drover.app2",
        "etc",
    ]);
    let inside = vec(
        prop::sample::select(vec!["Contents", "MacOS", "a..b", "...", ".", ".."]),
        0..4,
    )
    .prop_map(|parts| [&["Drover.app"], parts.as_slice()].concat().join("/"));
    let path = prop_oneof![2 => inside, 3 => vec(part, 0..5).prop_map(|parts| parts.join("/"))];
    let space = || prop_oneof![4 => Just(""), 1 => prop::sample::select(vec![" ", "\t", "\r", "\u{a0}"])];
    (space(), path, space()).prop_map(|(before, path, after)| format!("{before}{path}{after}"))
}

fn stays_in_the_bundle(entry: &str) -> bool {
    let mut parts = Path::new(entry).components().filter(|part| *part != Component::CurDir);
    match parts.next() {
        None => true,
        Some(Component::Normal(first)) => {
            first == APP_BUNDLE_NAME && parts.all(|part| matches!(part, Component::Normal(_)))
        }
        Some(_) => false,
    }
}

#[test]
fn whitespace_around_a_bundle_name_is_part_of_the_name() {
    for space in [" ", "\t", "\r", "\u{a0}"] {
        for entry in [
            format!("{space}Drover.app"),
            format!("Drover.app{space}"),
            space.to_owned(),
        ] {
            assert!(!stays_in_the_bundle(&entry), "{entry:?}");
            let listing = format!("Drover.app/\n{entry}\n");
            assert!(validate_tar_entries(&listing).is_err(), "{entry:?}");
        }
    }
    assert_eq!(
        validate_tar_entries("Drover.app/\nDrover.app/Contents/Read me \n"),
        Ok(())
    );
}

proptest! {
    #[test]
    fn bug_203_prop_an_update_is_offered_only_for_a_strictly_newer_version(
        [a, b, c] in versions(),
        meta in "(\\+[a-z0-9]{1,4})?",
    ) {
        let [ta, tb, tc] = [tag(&a), tag(&b), tag(&c)];
        let parsed = parse_semver(&ta).unwrap();
        prop_assert_eq!((parsed.major, parsed.minor, parsed.patch, parsed.pre), (a.0, a.1, a.2, prerelease(&a.3)));

        prop_assert!(!offered(&ta, &ta));
        let rebuilt = format!(" {ta}{meta} ");
        prop_assert!(!offered(&ta, &rebuilt));
        prop_assert!(!(offered(&ta, &tb) && offered(&tb, &ta)));
        prop_assert_eq!(offered(&ta, &tb) || offered(&tb, &ta), a != b);
        prop_assert!(!(offered(&ta, &tb) && offered(&tb, &tc)) || offered(&ta, &tc));
        let stable = tag(&(a.0, a.1, a.2, Stage::Stable));
        prop_assert_eq!(offered(&ta, &stable), a.3 != Stage::Stable);
        prop_assert_eq!(offered(&ta, &tb), a < b);
    }

    #[test]
    fn prop_an_accepted_archive_never_leaves_the_bundle(entries in vec(entry(), 0..5)) {
        if validate_tar_entries(&entries.join("\n")).is_ok() {
            for entry in &entries {
                prop_assert!(stays_in_the_bundle(entry), "{entry:?}");
            }
        }
    }

    #[test]
    fn prop_a_plain_bundle_archive_is_accepted(paths in vec("(/[a-zA-Z.]{0,3}[a-zA-Z]){0,3}", 1..6), dot in any::<bool>()) {
        let prefix = if dot { "./" } else { "" };
        let listing: Vec<String> = paths.iter().map(|path| format!("{prefix}{APP_BUNDLE_NAME}{path}")).collect();
        prop_assert_eq!(validate_tar_entries(&listing.join("\n")), Ok(()));
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(32))]

    #[test]
    fn prop_a_crash_at_any_step_leaves_one_whole_app(
        had_app in prop::bool::weighted(0.8),
        faults in vec(fault(), 0..5),
        ending in ending(),
    ) {
        let temp = TempDir(fresh_temp_dir("swap-props"));
        let live = temp.0.join(APP_BUNDLE_NAME);
        if had_app {
            write_app(&live, "old");
        }
        let paths = InstallPaths::from_live_app(&live).unwrap();
        let uid = probe_effective_uid(&paths.canonical_parent).unwrap();
        write_app(&paths.expected_staged_app(TX_ID), "new");

        let accepted = finishes(|| swap(&paths, uid, &faults, ending));
        recover_interrupted_swaps(&live).unwrap();

        let now = installed(&live)?;
        if accepted {
            prop_assert_eq!(now.as_deref(), Some("new"));
        } else if had_app {
            prop_assert_eq!(now.as_deref(), Some("old"));
        } else {
            prop_assert!(now.is_none() || now.as_deref() == Some("new"));
        }
        prop_assert!(!is_present(&paths.expected_backup_path(TX_ID))?);
        prop_assert!(!is_present(&paths.expected_tx_file(TX_ID))?);
        prop_assert_eq!(recover_interrupted_swaps(&live), Ok(0));
        prop_assert_eq!(installed(&live)?, now);
    }
}
