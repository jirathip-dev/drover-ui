//! Security, trust-boundary, concurrency, and release-workflow regression tests
//! covering PR #86 round 2 findings (#1-#6).

use std::fs;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

use drover_client::sha256_hex;

use super::updater::{
    APP_BUNDLE_NAME, APP_EXECUTABLE_NAME, InstallPaths, PendingAppSwap, SwapState, SwapTransactionRecord, UpdateLock,
    acknowledge_pending_update, generate_ack_token, probe_effective_uid, recover_interrupted_swaps,
};

static SEC_TMP_SEQ: AtomicU64 = AtomicU64::new(0);

fn fresh_sec_dir(prefix: &str) -> PathBuf {
    let seq = SEC_TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("drover-sec-test-{prefix}-{}-{seq}", std::process::id()));
    drop(fs::remove_dir_all(&dir));
    fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("workspace root")
        .to_path_buf()
}

fn write_fake_bundle(app_dir: &Path, marker: &str) {
    let macos = app_dir.join("Contents").join("MacOS");
    fs::create_dir_all(&macos).expect("create Contents/MacOS");
    fs::write(
        app_dir.join("Contents").join("Info.plist"),
        format!("<plist><string>{marker}</string></plist>"),
    )
    .expect("write Info.plist");
    fs::write(macos.join(APP_EXECUTABLE_NAME), marker).expect("write binary");
}

fn run_git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .args(args)
        .current_dir(dir)
        .env("GIT_AUTHOR_NAME", "Test")
        .env("GIT_AUTHOR_EMAIL", "test@example.invalid")
        .env("GIT_COMMITTER_NAME", "Test")
        .env("GIT_COMMITTER_EMAIL", "test@example.invalid")
        .output()
        .expect("run git");
    assert!(
        out.status.success(),
        "git {args:?} failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}

fn extract_yaml_run_block(yaml: &str, step_name: &str) -> String {
    let marker = format!("- name: {step_name}");
    let start = yaml
        .find(&marker)
        .unwrap_or_else(|| panic!("step '{step_name}' not found"));
    let rest = &yaml[start..];
    let run_idx = rest.find("run: |").expect("run: | block");
    let after_run = &rest[run_idx + "run: |".len()..];
    let mut lines = after_run.lines();
    let _ = lines.next(); // consume remainder of `run: |` line

    let mut script_lines = Vec::new();
    let mut base_indent: Option<usize> = None;
    for line in lines {
        if line.trim().is_empty() {
            script_lines.push(String::new());
            continue;
        }
        let indent = line.len() - line.trim_start_matches(' ').len();
        let expected = *base_indent.get_or_insert(indent);
        if indent < expected {
            break;
        }
        script_lines.push(line[expected..].to_owned());
    }
    script_lines.join("\n")
}

// ---- Finding #3: Recovery path, symlink, and ownership isolation ----

fn write_tx_record(paths: &InstallPaths, tx_id: &str, record: &SwapTransactionRecord) {
    fs::write(paths.expected_tx_file(tx_id), serde_json::to_vec(record).expect("json")).expect("write tx record");
}

#[test]
fn recovery_refuses_external_and_foreign_tx_paths() {
    let dir = fresh_sec_dir("recovery-paths");
    let live = dir.join("Applications").join(APP_BUNDLE_NAME);
    let victim = dir.join("victim-user-data");
    fs::create_dir_all(&victim).expect("victim dir");
    fs::write(victim.join("important.txt"), "keep-me").expect("victim file");
    write_fake_bundle(&live, "live-v1");

    let paths = InstallPaths::from_live_app(&live).expect("install paths");
    let token_hash = sha256_hex(b"tok");

    // 1. Malicious tx JSON pointing backup_app at an unrelated external directory.
    write_tx_record(
        &paths,
        "9001-0",
        &SwapTransactionRecord {
            tx_id: "9001-0".to_owned(),
            owner_pid: 9001,
            live_app: paths.canonical_live_app.clone(),
            backup_app: victim.clone(),
            staged_app: paths.expected_staged_app("9001-0"),
            tag: "v9.9.9".to_owned(),
            state: SwapState::Committed,
            ack_token_sha256: token_hash.clone(),
        },
    );

    // 2. Foreign installation tx JSON targeting Other.app.
    let other_app = paths.canonical_parent.join("Other.app");
    let other_backup = paths.canonical_parent.join(".Other.app.backup-9002-0");
    write_fake_bundle(&other_app, "other-live");
    write_fake_bundle(&other_backup, "other-backup");
    write_tx_record(
        &paths,
        "9002-0",
        &SwapTransactionRecord {
            tx_id: "9002-0".to_owned(),
            owner_pid: 9002,
            live_app: other_app,
            backup_app: other_backup.clone(),
            staged_app: paths.canonical_parent.join(".drover-update-9002-0/Other.app"),
            tag: "v9.9.9".to_owned(),
            state: SwapState::Committed,
            ack_token_sha256: token_hash,
        },
    );

    assert_eq!(recover_interrupted_swaps(&live).expect("recovery completes safely"), 0);
    assert!(victim.join("important.txt").is_file(), "victim dir must not be deleted");
    assert!(other_backup.is_dir(), "foreign app backup must not be deleted");
    drop(fs::remove_dir_all(&dir));
}

#[test]
fn recovery_refuses_symlinks_and_non_bundle_backups() {
    let dir = fresh_sec_dir("recovery-symlinks");
    let live = dir.join("Applications").join(APP_BUNDLE_NAME);
    let victim = dir.join("victim-user-data");
    fs::create_dir_all(&victim).expect("victim dir");
    fs::write(victim.join("important.txt"), "keep-me").expect("victim file");
    write_fake_bundle(&live, "live-v1");

    let paths = InstallPaths::from_live_app(&live).expect("install paths");
    let token_hash = sha256_hex(b"tok");

    // 1. Symlink backup directory pointing at victim directory.
    let symlink_backup = paths.expected_backup_path("9003-0");
    symlink(&victim, &symlink_backup).expect("symlink backup");
    let symlink_tx = SwapTransactionRecord {
        tx_id: "9003-0".to_owned(),
        owner_pid: 9003,
        live_app: paths.canonical_live_app.clone(),
        backup_app: symlink_backup.clone(),
        staged_app: paths.expected_staged_app("9003-0"),
        tag: "v9.9.9".to_owned(),
        state: SwapState::Committed,
        ack_token_sha256: token_hash.clone(),
    };
    write_tx_record(&paths, "9003-0", &symlink_tx);

    // 2. Symlink transaction JSON file.
    let real_tx_outside = dir.join("outside.json");
    fs::write(&real_tx_outside, serde_json::to_vec(&symlink_tx).expect("json")).expect("outside");
    symlink(&real_tx_outside, paths.expected_tx_file("9004-0")).expect("symlink tx");

    // 3. Non-bundle directory placed at expected backup path (missing Contents/Info.plist).
    let non_bundle_backup = paths.expected_backup_path("9005-0");
    fs::create_dir_all(&non_bundle_backup).expect("non-bundle dir");
    fs::write(non_bundle_backup.join("notes.txt"), "not-an-app").expect("non-bundle file");
    write_tx_record(
        &paths,
        "9005-0",
        &SwapTransactionRecord {
            tx_id: "9005-0".to_owned(),
            owner_pid: 9005,
            live_app: paths.canonical_live_app.clone(),
            backup_app: non_bundle_backup.clone(),
            staged_app: paths.expected_staged_app("9005-0"),
            tag: "v9.9.9".to_owned(),
            state: SwapState::Committed,
            ack_token_sha256: token_hash,
        },
    );

    assert_eq!(recover_interrupted_swaps(&live).expect("recovery completes safely"), 0);
    assert!(victim.join("important.txt").is_file(), "victim dir must not be deleted");
    assert!(
        fs::symlink_metadata(&symlink_backup).is_ok(),
        "symlink backup must not be followed"
    );
    assert!(
        non_bundle_backup.join("notes.txt").is_file(),
        "non-bundle dir must not be deleted"
    );
    drop(fs::remove_dir_all(&dir));
}

// ---- Finding #5: Cross-process lock & explicit transaction states ----

#[test]
fn recovery_skips_while_locked_and_rolls_back_unacked_crash() {
    let dir = fresh_sec_dir("lock-unacked");
    let live = dir.join(APP_BUNDLE_NAME);
    write_fake_bundle(&live, "old-v1");
    let paths = InstallPaths::from_live_app(&live).expect("install paths");
    let uid = probe_effective_uid(&paths.canonical_parent).expect("uid");

    let lock = UpdateLock::try_acquire(&paths)
        .expect("acquire lock")
        .expect("lock available");
    assert!(
        UpdateLock::try_acquire(&paths).expect("second try_acquire").is_none(),
        "concurrent lock acquisition must report WouldBlock"
    );

    let tx_id = "4242-1";
    let ack_token = generate_ack_token(tx_id);
    let staged = paths.expected_staged_app(tx_id);
    let backup = paths.expected_backup_path(tx_id);
    let failed = paths.expected_stage_dir(tx_id).join("Drover.app.failed");
    let tx_file = paths.expected_tx_file(tx_id);
    write_fake_bundle(&staged, "new-v2");

    let _swap = PendingAppSwap::begin_with(&paths, tx_id, 4242, &ack_token, uid, &failed, "v0.2.0", |a, b| {
        fs::rename(a, b)
    })
    .expect("begin swap");

    // While lock is held by installer, recovery from newly launched process must do nothing.
    assert_eq!(recover_interrupted_swaps(&live).expect("locked recovery"), 0);
    assert!(backup.is_dir(), "active backup must remain intact while locked");
    assert!(tx_file.is_file(), "active tx must remain intact while locked");

    // Simulate installer crashing before ack: releasing lock leaves AwaitingStartupAck with no ack.
    drop(lock);
    assert_eq!(recover_interrupted_swaps(&live).expect("unacked crash rolls back"), 1);
    assert!(
        fs::read_to_string(paths.canonical_live_app.join("Contents/Info.plist"))
            .expect("restored plist")
            .contains("old-v1"),
        "unacknowledged replacement must roll back to previous bundle"
    );
    assert!(!backup.exists());
    assert!(!tx_file.exists());
    drop(fs::remove_dir_all(&dir));
}

#[test]
fn recovery_commits_and_cleans_backup_when_ack_exists_after_crash() {
    let dir = fresh_sec_dir("lock-acked");
    let live = dir.join(APP_BUNDLE_NAME);
    write_fake_bundle(&live, "old-v1");
    let paths = InstallPaths::from_live_app(&live).expect("install paths");
    let uid = probe_effective_uid(&paths.canonical_parent).expect("uid");

    let tx_id = "4242-2";
    let ack_token = generate_ack_token(tx_id);
    let staged = paths.expected_staged_app(tx_id);
    let backup = paths.expected_backup_path(tx_id);
    let failed = paths.expected_stage_dir(tx_id).join("Drover.app.failed");
    let tx_file = paths.expected_tx_file(tx_id);
    write_fake_bundle(&staged, "new-v3");
    let _swap = PendingAppSwap::begin_with(&paths, tx_id, 4242, &ack_token, uid, &failed, "v0.3.0", |a, b| {
        fs::rename(a, b)
    })
    .expect("begin swap");

    assert!(acknowledge_pending_update(&live, tx_id, &ack_token).expect("write ack"));
    assert_eq!(
        recover_interrupted_swaps(&live).expect("acked crash commits and cleans up"),
        0
    );
    assert!(
        fs::read_to_string(paths.canonical_live_app.join("Contents/Info.plist"))
            .expect("new plist kept")
            .contains("new-v3")
    );
    assert!(!backup.exists(), "backup cleaned after verified startup ack");
    assert!(!tx_file.exists(), "tx cleaned after verified startup ack");
    drop(fs::remove_dir_all(&dir));
}

// ---- Finding #1: TestFlight and release.yml refspec bypass prevention ----

fn setup_origin_and_clone(dir: &Path) -> (PathBuf, String, String) {
    let origin = dir.join("origin.git");
    let seed = dir.join("seed");
    let work = dir.join("work");
    fs::create_dir_all(&origin).expect("origin");
    fs::create_dir_all(&seed).expect("seed");
    run_git(&origin, &["init", "--bare"]);
    run_git(&seed, &["init", "-b", "main"]);
    fs::write(seed.join("Cargo.toml"), "[workspace.package]\nversion = \"0.1.0\"\n").expect("cargo.toml");
    run_git(&seed, &["add", "."]);
    run_git(&seed, &["commit", "-m", "main base"]);
    let main_sha = run_git(&seed, &["rev-parse", "HEAD"]);
    run_git(
        &seed,
        &["remote", "add", "origin", origin.to_str().expect("origin path")],
    );
    run_git(&seed, &["push", "origin", "main"]);

    // Create an untrusted branch not merged into main or staging.
    run_git(&seed, &["checkout", "-b", "evil"]);
    fs::write(seed.join("pwn.txt"), "untrusted").expect("pwn");
    run_git(&seed, &["add", "."]);
    run_git(&seed, &["commit", "-m", "untrusted commit"]);
    let evil_sha = run_git(&seed, &["rev-parse", "HEAD"]);
    run_git(&seed, &["push", "origin", "evil"]);

    run_git(
        dir,
        &[
            "clone",
            "--branch",
            "main",
            origin.to_str().expect("origin path"),
            work.to_str().expect("work path"),
        ],
    );
    (work, main_sha, evil_sha)
}

#[test]
fn testflight_workflow_rejects_refspec_injection_and_untrusted_refs() {
    let wf = fs::read_to_string(repo_root().join(".github/workflows/testflight.yml")).expect("read testflight.yml");
    let script = extract_yaml_run_block(&wf, "Verify target commit is trusted");
    let dir = fresh_sec_dir("tf-trust");
    let (work, main_sha, evil_sha) = setup_origin_and_clone(&dir);
    let gh_out = dir.join("gh_out");

    for attack in [
        "refs/heads/evil:refs/remotes/origin/main",
        "+refs/heads/evil:refs/remotes/origin/main",
        "+refs/heads/evil:refs/trusted/main",
        "evil",
        &evil_sha,
        "--upload-pack=evil",
        "refs/remotes/origin/main",
    ] {
        fs::write(&gh_out, "").expect("clear gh_out");
        let out = Command::new("bash")
            .args(["-c", &script])
            .current_dir(&work)
            .env("INPUT_REF", attack)
            .env("GITHUB_OUTPUT", &gh_out)
            .output()
            .expect("run testflight verify script");
        assert!(
            !out.status.success(),
            "attack ref '{attack}' MUST fail testflight trust check (stdout={}, stderr={})",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
    }

    // Trusted main commit must succeed and output exact 40-char SHA.
    fs::write(&gh_out, "").expect("clear gh_out");
    let ok = Command::new("bash")
        .args(["-c", &script])
        .current_dir(&work)
        .env("INPUT_REF", &main_sha)
        .env("GITHUB_OUTPUT", &gh_out)
        .output()
        .expect("run trusted testflight verify");
    assert!(
        ok.status.success(),
        "trusted main_sha must pass: {}",
        String::from_utf8_lossy(&ok.stderr)
    );
    let out_text = fs::read_to_string(&gh_out).expect("read gh_out");
    assert!(out_text.contains(&format!("sha={main_sha}")));

    drop(fs::remove_dir_all(&dir));
}

fn run_release_meta_script(script: &str, work: &Path, input_ref: &str, gh_out: &Path) -> std::process::Output {
    fs::write(gh_out, "").expect("clear gh_out");
    Command::new("bash")
        .args(["-c", script])
        .current_dir(work)
        .env("EVENT_NAME", "workflow_dispatch")
        .env("REF_TYPE", "branch")
        .env("REF_NAME", "main")
        .env("INPUT_REF", input_ref)
        .env("GITHUB_OUTPUT", gh_out)
        .output()
        .expect("run release meta script")
}

#[test]
fn release_workflow_meta_rejects_refspec_injection_and_classifies_refs() {
    let wf = fs::read_to_string(repo_root().join(".github/workflows/release.yml")).expect("read release.yml");
    let script = extract_yaml_run_block(&wf, "Resolve and verify release metadata");
    let dir = fresh_sec_dir("rel-trust");
    let (work, main_sha, evil_sha) = setup_origin_and_clone(&dir);
    let gh_out = dir.join("gh_out");

    for attack in [
        "+refs/heads/evil:refs/remotes/origin/main",
        "+refs/heads/evil:refs/trusted/main",
        "evil:main",
        "-c",
    ] {
        let out = run_release_meta_script(&script, &work, attack, &gh_out);
        assert!(
            !out.status.success(),
            "refspec attack '{attack}' must be rejected by release.yml macos-meta"
        );
    }

    // Untrusted commit dispatched on main resolves as prerelease with trusted_release=false.
    let untrusted = run_release_meta_script(&script, &work, &evil_sha, &gh_out);
    assert!(
        untrusted.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&untrusted.stderr)
    );
    let meta_out = fs::read_to_string(&gh_out).expect("read gh_out");
    assert!(meta_out.contains("trusted_release=false"));
    assert!(meta_out.contains("prerelease=true"));

    // Trusted main dispatch resolves as trusted_release=true.
    let trusted = run_release_meta_script(&script, &work, "main", &gh_out);
    assert!(
        trusted.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&trusted.stderr)
    );
    let trusted_out = fs::read_to_string(&gh_out).expect("read gh_out");
    assert!(trusted_out.contains(&format!("sha={main_sha}")));
    assert!(trusted_out.contains("trusted_release=true"));

    drop(fs::remove_dir_all(&dir));
}

#[test]
fn release_workflow_isolates_unsigned_builds_and_serializes_homebrew_tap() {
    let wf = fs::read_to_string(repo_root().join(".github/workflows/release.yml")).expect("read release.yml");
    let build_idx = wf.find("  macos-unsigned-build:").expect("macos-unsigned-build job");
    let pub_idx = wf
        .find("  macos-unsigned-publish:")
        .expect("macos-unsigned-publish job");
    let tap_idx = wf.find("  homebrew-tap:").expect("homebrew-tap job");
    let unsigned_build_section = &wf[build_idx..pub_idx];
    let unsigned_publish_section = &wf[pub_idx..];
    let tap_section = &wf[tap_idx..build_idx];

    assert!(unsigned_build_section.contains("contents: read"));
    assert!(!unsigned_build_section.contains("contents: write"));
    assert!(!unsigned_build_section.contains("GH_TOKEN"));
    assert!(unsigned_publish_section.contains("contents: write"));
    assert!(
        !unsigned_publish_section.contains("actions/checkout"),
        "unsigned publish job must not check out untrusted commit"
    );
    assert!(
        !unsigned_publish_section.contains("merge-release-checksums.sh"),
        "unsigned publish job must not execute untrusted commit scripts"
    );
    assert!(tap_section.contains("group: homebrew-tap-drover"));
    assert!(tap_section.contains("cancel-in-progress: false"));
}

// ---- Finding #6: Homebrew Cask forward ordering & push retry ----

fn run_cask_bump(tap_url: &str, source_repo: &Path, tag: &str, sha: &str, dmg_sha: &str) -> std::process::Output {
    let script = repo_root().join("scripts/bump-homebrew-cask.sh");
    Command::new("bash")
        .arg(&script)
        .args([
            "--tap-repo",
            "jirathip-dev/homebrew-tap",
            "--tag",
            tag,
            "--sha",
            sha,
            "--dmg-sha",
            dmg_sha,
            "--source-repo-dir",
            source_repo.to_str().expect("source repo"),
            "--tap-url",
            tap_url,
        ])
        .output()
        .expect("run bump-homebrew-cask.sh")
}

fn read_tap_cask(tap_bare: &Path) -> String {
    run_git(tap_bare, &["show", "HEAD:Casks/drover.rb"])
}

struct HomebrewOrderingFixture {
    source: PathBuf,
    tap_bare: PathBuf,
    c1: String,
    c2: String,
    c3: String,
}

fn init_homebrew_ordering_fixture(dir: &Path) -> HomebrewOrderingFixture {
    let source = dir.join("drover-ui");
    let tap_bare = dir.join("homebrew-tap.git");
    let tap_init = dir.join("tap-init");
    fs::create_dir_all(&source).expect("source");
    fs::create_dir_all(&tap_bare).expect("tap bare");
    fs::create_dir_all(&tap_init).expect("tap init");

    run_git(&tap_bare, &["init", "--bare"]);
    run_git(&tap_init, &["init", "-b", "main"]);
    fs::write(tap_init.join("README.md"), "tap\n").expect("readme");
    run_git(&tap_init, &["add", "."]);
    run_git(&tap_init, &["commit", "-m", "init tap"]);
    let tap_url = tap_bare.to_str().expect("tap path");
    run_git(&tap_init, &["remote", "add", "origin", tap_url]);
    run_git(&tap_init, &["push", "origin", "main"]);
    run_git(&tap_bare, &["symbolic-ref", "HEAD", "refs/heads/main"]);

    run_git(&source, &["init", "-b", "main"]);
    fs::write(source.join("a.txt"), "1").expect("c1");
    run_git(&source, &["add", "."]);
    run_git(&source, &["commit", "-m", "c1"]);
    let c1 = run_git(&source, &["rev-parse", "HEAD"]);
    run_git(&source, &["tag", "v0.1.0"]);

    fs::write(source.join("a.txt"), "2").expect("c2");
    run_git(&source, &["add", "."]);
    run_git(&source, &["commit", "-m", "c2"]);
    let c2 = run_git(&source, &["rev-parse", "HEAD"]);
    run_git(&source, &["tag", "v0.2.0"]);

    fs::write(source.join("a.txt"), "3").expect("c3");
    run_git(&source, &["add", "."]);
    run_git(&source, &["commit", "-m", "c3"]);
    let c3 = run_git(&source, &["rev-parse", "HEAD"]);

    HomebrewOrderingFixture {
        source,
        tap_bare,
        c1,
        c2,
        c3,
    }
}

#[test]
fn homebrew_cask_bump_enforces_forward_commit_and_semver_ordering() {
    let dir = fresh_sec_dir("homebrew-order");
    let fx = init_homebrew_ordering_fixture(&dir);
    let tap_url = fx.tap_bare.to_str().expect("tap path");
    let tag_c1 = format!("build-{}", &fx.c1[..7]);
    let tag_c2 = format!("build-{}", &fx.c2[..7]);
    let tag_c3 = format!("build-{}", &fx.c3[..7]);
    let s1 = "1".repeat(64);
    let s2 = "2".repeat(64);
    let s3 = "3".repeat(64);

    // 1. Initial publish at c2 (simulating newer build finishing first).
    let out = run_cask_bump(tap_url, &fx.source, &tag_c2, &fx.c2, &s2);
    assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    assert!(read_tap_cask(&fx.tap_bare).contains(&format!("version \"{tag_c2}\"")));

    // 2. Out-of-order older build c1 completes late -> MUST NOT regress Cask!
    let out_old = run_cask_bump(tap_url, &fx.source, &tag_c1, &fx.c1, &s1);
    assert!(
        out_old.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out_old.stderr)
    );
    assert!(
        read_tap_cask(&fx.tap_bare).contains(&format!("version \"{tag_c2}\"")),
        "older commit must not overwrite newer Cask"
    );

    // 3. Promoting build-<c2> to semver v0.2.0 on the same commit IS allowed.
    let out_v2 = run_cask_bump(tap_url, &fx.source, "v0.2.0", &fx.c2, &s2);
    assert!(
        out_v2.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out_v2.stderr)
    );
    assert!(read_tap_cask(&fx.tap_bare).contains("version \"0.2.0\""));

    // 4. Attempting to downgrade v0.2.0 back to build-<c2> or v0.1.0 is refused.
    assert!(
        run_cask_bump(tap_url, &fx.source, &tag_c2, &fx.c2, &s2)
            .status
            .success()
    );
    assert!(read_tap_cask(&fx.tap_bare).contains("version \"0.2.0\""));
    assert!(
        run_cask_bump(tap_url, &fx.source, "v0.1.0", &fx.c1, &s1)
            .status
            .success()
    );
    assert!(read_tap_cask(&fx.tap_bare).contains("version \"0.2.0\""));

    // 5. Advancing to strictly newer descendant c3 (build-<c3>) IS allowed.
    let advance_out = run_cask_bump(tap_url, &fx.source, &tag_c3, &fx.c3, &s3);
    assert!(
        advance_out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&advance_out.stderr)
    );
    let final_cask = read_tap_cask(&fx.tap_bare);
    assert!(final_cask.contains(&format!("version \"{tag_c3}\"")));
    assert!(final_cask.contains(&format!("# commit: {}", fx.c3)));

    drop(fs::remove_dir_all(&dir));
}
