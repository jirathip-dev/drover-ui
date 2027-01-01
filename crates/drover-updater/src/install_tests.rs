use std::cell::{Cell, RefCell};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use drover_sha256::sha256_hex;

use super::fake_site::{FakeSite, Reply};
use super::updater::{
    APP_EXECUTABLE_NAME, AvailableUpdate, InstallStage, install_and_relaunch_update, install_and_relaunch_update_with,
    relaunch_app_bundle, running_app_bundle_path,
};
use super::updater_swap::{
    AckWait, InstallPaths, PendingAppSwap, UPDATE_ACK_TOKEN_ENV, UPDATE_TX_ID_ENV, UpdateLock,
    acknowledge_pending_update, acknowledge_startup_if_pending,
};
use super::updater_tests::{fresh_temp_dir, write_fake_app};

const ASSET: &str = "Drover-build-bbbbbbb-aarch64.app.tar.gz";
const PLIST: &str = "Drover.app/Contents/Info.plist";
const BINARY: &str = "Drover.app/Contents/MacOS/drover-desktop";
const STAGES: [InstallStage; 5] = [
    InstallStage::Downloading,
    InstallStage::Verifying,
    InstallStage::Extracting,
    InstallStage::Swapping,
    InstallStage::Relaunching,
];

fn archive(files: &[&str]) -> Vec<u8> {
    let dir = fresh_temp_dir("archive");
    for file in files {
        let path = dir.join(file);
        fs::create_dir_all(path.parent().expect("parent")).expect("create parent");
        fs::write(path, "new").expect("write file");
    }
    let mut tar = Command::new("tar");
    let packed = tar.args(["-czf", "-", "-C"]).arg(&dir).args(files).output();
    let packed = packed.expect("run tar");
    assert!(packed.status.success(), "{packed:?}");
    drop(fs::remove_dir_all(&dir));
    packed.stdout
}

fn sums(archive: &[u8]) -> Reply {
    Reply::ok(format!("{}  {ASSET}\n", sha256_hex(archive)))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Fault {
    None,
    Signature,
    Rename(usize),
    Relaunch,
    Silence,
}

struct Mac {
    dir: PathBuf,
    live: PathBuf,
    update: AvailableUpdate,
}

impl Mac {
    fn new(app: &str, sums: Reply, archive: Reply) -> Self {
        let dir = fresh_temp_dir("install");
        let live = dir.join(app);
        write_fake_app(&live, "old");
        let site = FakeSite::new(move |path| if path == "/sums" { &sums } else { &archive }.clone());
        let update = AvailableUpdate {
            tag: "build-bbbbbbb".to_owned(),
            target_commitish: None,
            asset_name: ASSET.to_owned(),
            asset_url: format!("{}/app", site.base),
            sums_url: format!("{}/sums", site.base),
            html_url: String::new(),
        };
        Self { dir, live, update }
    }

    async fn install(&self, fault: Fault) -> (Result<(), String>, usize) {
        let stages = RefCell::new(Vec::new());
        let renames = Cell::new(0);
        let refuse = |refused: bool, cause: &str| if refused { Err(cause.to_owned()) } else { Ok(()) };
        let wait = Duration::from_millis(if fault == Fault::Silence { 1 } else { 200 });
        let result = install_and_relaunch_update_with(
            &self.update,
            &self.live,
            AckWait {
                timeout: wait,
                poll: wait,
            },
            |stage| stages.borrow_mut().push(stage),
            |_, _| refuse(fault == Fault::Signature, "unsigned"),
            |from, to| {
                renames.set(renames.get() + 1);
                if fault == Fault::Rename(renames.get()) {
                    return Err(io::Error::other("disk full"));
                }
                fs::rename(from, to)
            },
            |app, tx_id, token| {
                if fault != Fault::Silence {
                    assert_eq!(acknowledge_pending_update(app, tx_id, token), Ok(true));
                }
                std::future::ready(refuse(fault == Fault::Relaunch, "open failed"))
            },
        )
        .await;
        let stages = stages.into_inner();
        assert_eq!(stages, STAGES[..stages.len()]);
        (result, stages.len())
    }

    fn assert_only_app(&self, version: &str) {
        let binary = self.live.join("Contents/MacOS").join(APP_EXECUTABLE_NAME);
        assert_eq!(fs::read_to_string(binary).expect("installed app"), version);
        let entries = fs::read_dir(&self.dir).expect("list apps").flatten();
        let mut names: Vec<_> = entries.map(|entry| entry.file_name()).collect();
        names.sort();
        let app = self.live.file_name().expect("app name");
        let lock = format!(".drover-update-{}.lock", app.display());
        assert_eq!(names, [lock.as_ref(), app]);
    }
}

impl Drop for Mac {
    fn drop(&mut self) {
        drop(fs::remove_dir_all(&self.dir));
    }
}

async fn check_failure(sums: Reply, archive: Reply, fault: Fault, stages: usize, message: &str) {
    let mac = Mac::new("Drover.app", sums, archive);
    let (result, reached) = mac.install(fault).await;
    let error = result.expect_err(message);
    assert!(error.starts_with(message), "{error}");
    assert_eq!(reached, stages, "{error}");
    mac.assert_only_app("old");
}

#[tokio::test]
async fn a_download_fault_leaves_the_old_app_alone() {
    let app = archive(&[PLIST, BINARY]);
    let good = || (sums(&app), Reply::ok(app.clone()));
    let missing = || Reply::status("404 Not Found");
    for ((sums, archive), stages, message) in [
        (
            (missing(), good().1),
            1,
            "downloading SHA256SUMS failed: HTTP 404 Not Found".to_owned(),
        ),
        ((good().0.cut_off(), good().1), 1, "reading SHA256SUMS: ".to_owned()),
        (
            (Reply::ok([0xff]), good().1),
            1,
            "SHA256SUMS is not valid UTF-8: ".to_owned(),
        ),
        (
            (good().0, missing()),
            1,
            format!("downloading {ASSET} failed: HTTP 404 Not Found"),
        ),
        ((good().0, good().1.cut_off()), 1, format!("reading {ASSET}: ")),
        (
            (Reply::ok(""), good().1),
            2,
            format!("SHA256SUMS has no entry for {ASSET}"),
        ),
        (
            (good().0, Reply::ok("other")),
            2,
            format!("{ASSET}: SHA-256 mismatch (expected "),
        ),
    ] {
        check_failure(sums, archive, Fault::None, stages, &message).await;
    }
}

#[tokio::test]
async fn a_broken_archive_leaves_the_old_app_alone() {
    let incomplete = "extracted Drover.app is missing Contents/Info.plist or Contents/MacOS/drover-desktop";
    for (app, message) in [
        (b"not an archive".to_vec(), "invalid tar archive: "),
        (
            archive(&[PLIST, BINARY, "stray"]),
            "refusing tar entry outside Drover.app: stray",
        ),
        (archive(&[PLIST]), incomplete),
        (archive(&[BINARY]), incomplete),
        (archive(&["Drover.app/Contents/PkgInfo"]), incomplete),
    ] {
        check_failure(sums(&app), Reply::ok(app), Fault::None, 3, message).await;
    }
}

#[tokio::test]
async fn a_fault_after_the_download_restores_the_old_app() {
    let app = archive(&[PLIST, BINARY]);
    let restored = "restored previous installation";
    for (fault, stages, message) in [
        (Fault::Signature, 3, "unsigned".to_owned()),
        (Fault::Rename(1), 4, "moving current app ".to_owned()),
        (Fault::Rename(2), 4, "swapping new app into ".to_owned()),
        (Fault::Relaunch, 5, format!("open failed; {restored}")),
        (
            Fault::Silence,
            5,
            format!("updated Drover.app did not acknowledge startup within 1ms; {restored}"),
        ),
    ] {
        check_failure(sums(&app), Reply::ok(app.clone()), fault, stages, &message).await;
    }
}

#[tokio::test]
async fn an_update_keeps_the_name_of_the_installed_app() {
    let app = archive(&[PLIST, BINARY]);
    for name in ["Drover.app", "My Drover.app"] {
        let mac = Mac::new(name, sums(&app), Reply::ok(app.clone()));
        assert_eq!(mac.install(Fault::None).await, (Ok(()), 5), "{name}");
        mac.assert_only_app("new");
    }
}

#[tokio::test]
async fn a_second_install_of_the_same_app_is_refused() {
    let mac = Mac::new("Drover.app", Reply::ok(""), Reply::ok(""));
    let paths = InstallPaths::from_live_app(&mac.live).expect("paths");
    let lock = UpdateLock::try_acquire(&paths).expect("lock").expect("free lock");
    let refused = Err("another update for Drover.app is already in progress".to_owned());
    assert_eq!(mac.install(Fault::None).await, (refused, 0));
    drop(lock);
    mac.assert_only_app("old");
}

#[tokio::test]
async fn an_unsigned_app_is_never_updated() {
    let app = archive(&[PLIST, BINARY]);
    let mac = Mac::new("Drover.app", sums(&app), Reply::ok(app));
    let stages = Cell::new(0);
    let result = install_and_relaunch_update(&mac.update, &mac.live, |_| stages.set(stages.get() + 1)).await;
    let error = result.expect_err("unsigned app");
    let refusal = if cfg!(target_os = "macos") {
        "inspecting running Drover.app signature failed: codesign -dvv exited with exit status: 1: "
    } else {
        "macOS Developer ID code signature verification is only supported on macOS"
    };
    assert!(error.starts_with(refusal), "{error}");
    assert_eq!(stages.get(), 3);
    mac.assert_only_app("old");
}

#[test]
fn an_app_that_cannot_open_is_reported() {
    let dir = fresh_temp_dir("relaunch");
    let app = dir.join("Missing.app");
    let error = relaunch_app_bundle(&app, "1-1", "token").expect_err("a missing app cannot open");
    let refusal = if cfg!(target_os = "macos") {
        format!("relaunching {} failed (exit status: 1): ", app.display())
    } else {
        "relaunching .app bundles is only supported on macOS".to_owned()
    };
    assert!(error.starts_with(&refusal), "{error}");
    drop(fs::remove_dir_all(&dir));
}

const CHILD_APP: &str = "DROVER_TEST_CHILD_APP";
const CHILD_ACKNOWLEDGES: &str = "DROVER_TEST_CHILD_ACKNOWLEDGES";

fn run_test_in_child(executable: &Path, test: &str, env: &[(&str, &str)]) {
    let module = module_path!().split_once("::").expect("module").1;
    let run = Command::new(executable)
        .args(["--exact", &format!("{module}::{test}")])
        .env_remove(UPDATE_TX_ID_ENV)
        .env_remove(UPDATE_ACK_TOKEN_ENV)
        .envs(env.iter().copied())
        .output()
        .expect("run the test executable");
    let said = String::from_utf8_lossy(&run.stdout);
    assert!(run.status.success() && said.contains("1 passed"), "{env:?}: {said}");
}

#[test]
fn a_running_app_finds_its_own_bundle() {
    if let Some(app) = std::env::var_os(CHILD_APP) {
        assert_eq!(running_app_bundle_path(), Some(PathBuf::from(app)));
        return;
    }
    assert_eq!(running_app_bundle_path(), None);
    let test = std::env::current_exe()
        .and_then(fs::canonicalize)
        .expect("test executable");
    let dir = test.with_file_name(format!("bundle-test-{}", std::process::id()));
    let app = dir.join("Drover.app");
    let executable = app.join("Contents/MacOS").join(APP_EXECUTABLE_NAME);
    fs::create_dir_all(executable.parent().expect("parent")).expect("create bundle");
    fs::hard_link(&test, &executable).expect("link executable");
    let name = "a_running_app_finds_its_own_bundle";
    run_test_in_child(&executable, name, &[(CHILD_APP, app.to_str().expect("utf-8 path"))]);
    drop(fs::remove_dir_all(&dir));
}

#[test]
fn a_relaunched_app_acknowledges_the_update_in_its_environment() {
    if let Some(app) = std::env::var_os(CHILD_APP) {
        let expected = std::env::var_os(CHILD_ACKNOWLEDGES).is_some();
        assert_eq!(acknowledge_startup_if_pending(Path::new(&app)), Ok(expected));
        return;
    }
    let dir = fresh_temp_dir("relaunched");
    let live = dir.join("Drover.app");
    write_fake_app(&live, "old");
    let paths = InstallPaths::from_live_app(&live).expect("paths");
    let lock = UpdateLock::try_acquire(&paths).expect("lock").expect("free lock");
    write_fake_app(&paths.expected_staged_app("7-1"), "new");
    let swap = PendingAppSwap::begin(&paths, lock.uid, "7-1", "token", "v2", &|from, to| fs::rename(from, to));
    let swap = swap.expect("swap");
    let app = (CHILD_APP, live.to_str().expect("utf-8 path"));
    let (tx, token) = ((UPDATE_TX_ID_ENV, " 7-1 "), (UPDATE_ACK_TOKEN_ENV, " token\n"));
    for env in [
        vec![app],
        vec![app, tx],
        vec![app, token],
        vec![app, tx, (UPDATE_ACK_TOKEN_ENV, "other")],
        vec![app, tx, token, (CHILD_ACKNOWLEDGES, "1")],
    ] {
        run_test_in_child(
            &std::env::current_exe().expect("test executable"),
            "a_relaunched_app_acknowledges_the_update_in_its_environment",
            &env,
        );
    }
    swap.commit();
    drop(fs::remove_dir_all(&dir));
}
