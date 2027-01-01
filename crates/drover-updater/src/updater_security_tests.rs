use std::fs;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

use drover_sha256::sha256_hex;

use super::updater::{APP_BUNDLE_NAME, APP_EXECUTABLE_NAME};
use super::updater_swap::{
    InstallPaths, PendingAppSwap, SwapState, SwapTransactionRecord, UpdateLock, acknowledge_pending_update,
    generate_ack_token, probe_effective_uid, recover_interrupted_swaps,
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
    PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").expect("crate directory"))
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

fn git_cmd(dir: &Path) -> Command {
    let mut cmd = Command::new("git");
    cmd.current_dir(dir)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_AUTHOR_NAME", "Test")
        .env("GIT_AUTHOR_EMAIL", "test@example.invalid")
        .env("GIT_COMMITTER_NAME", "Test")
        .env("GIT_COMMITTER_EMAIL", "test@example.invalid");
    cmd
}

fn run_git(dir: &Path, args: &[&str]) -> String {
    let out = git_cmd(dir).args(args).output().expect("run git");
    assert!(
        out.status.success(),
        "git {args:?} failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}

fn init_bare_repo(dir: &Path) {
    for sub in ["objects", "refs/heads", "refs/tags"] {
        fs::create_dir_all(dir.join(sub)).expect("bare repo dirs");
    }
    fs::write(dir.join("HEAD"), "ref: refs/heads/main\n").expect("HEAD");
    fs::write(
        dir.join("config"),
        "[core]\n\trepositoryformatversion = 0\n\tbare = true\n",
    )
    .expect("config");
}

struct FastImport {
    child: std::process::Child,
    input: std::process::ChildStdin,
    marks: std::io::BufReader<std::process::ChildStdout>,
}

impl FastImport {
    fn start(dir: &Path) -> Self {
        use std::process::Stdio;
        let mut child = git_cmd(dir)
            .args(["fast-import", "--quiet"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("spawn git fast-import");
        let input = child.stdin.take().expect("stdin");
        let marks = std::io::BufReader::new(child.stdout.take().expect("stdout"));
        Self { child, input, marks }
    }

    fn send(&mut self, stream: &str) {
        use std::io::Write as _;
        self.input
            .write_all(stream.as_bytes())
            .expect("write fast-import stream");
    }

    fn sha(&mut self, mark: &str) -> String {
        use std::io::BufRead as _;
        self.send(&format!("get-mark {mark}\n"));
        let mut line = String::new();
        self.marks.read_line(&mut line).expect("read mark");
        let sha = line.trim().to_owned();
        assert_eq!(sha.len(), 40, "fast-import returned no commit for {mark}: {line:?}");
        sha
    }

    fn finish(self) {
        drop(self.input);
        let out = self.child.wait_with_output().expect("wait git fast-import");
        assert!(
            out.status.success(),
            "git fast-import failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
}

fn copy_dir_all(src: &Path, dst: &Path) {
    fs::create_dir_all(dst).expect("create dst dir");
    for entry in fs::read_dir(src).expect("read src dir") {
        let entry = entry.expect("dir entry");
        let ty = entry.file_type().expect("file type");
        let target = dst.join(entry.file_name());
        if ty.is_dir() {
            copy_dir_all(&entry.path(), &target);
        } else {
            fs::copy(entry.path(), &target).expect("copy file");
        }
    }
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
    let _ = lines.next();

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

    let real_tx_outside = dir.join("outside.json");
    fs::write(&real_tx_outside, serde_json::to_vec(&symlink_tx).expect("json")).expect("outside");
    symlink(&real_tx_outside, paths.expected_tx_file("9004-0")).expect("symlink tx");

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
    let tx_file = paths.expected_tx_file(tx_id);
    write_fake_bundle(&staged, "new-v2");

    let _swap =
        PendingAppSwap::begin(&paths, uid, tx_id, &ack_token, "v0.2.0", &|a, b| fs::rename(a, b)).expect("begin swap");

    assert_eq!(recover_interrupted_swaps(&live).expect("locked recovery"), 0);
    assert!(backup.is_dir(), "active backup must remain intact while locked");
    assert!(tx_file.is_file(), "active tx must remain intact while locked");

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
    let tx_file = paths.expected_tx_file(tx_id);
    write_fake_bundle(&staged, "new-v3");
    let _swap =
        PendingAppSwap::begin(&paths, uid, tx_id, &ack_token, "v0.3.0", &|a, b| fs::rename(a, b)).expect("begin swap");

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

struct SharedOriginTemplate {
    work: PathBuf,
    main_sha: String,
    evil_sha: String,
}

fn shared_origin_and_clone() -> &'static SharedOriginTemplate {
    static TEMPLATE: std::sync::OnceLock<SharedOriginTemplate> = std::sync::OnceLock::new();
    TEMPLATE.get_or_init(|| {
        let dir = fresh_sec_dir("shared-origin");
        let origin = dir.join("origin.git");
        let work = dir.join("work");
        init_bare_repo(&origin);
        let cargo_toml = "[workspace.package]\nversion = \"0.1.0\"\n";
        let pwn = "untrusted";
        let stream = format!(
            "commit refs/heads/main\nmark :1\ncommitter Test <test@example.invalid> 1700000000 +0000\ndata 9\nmain base\nM 100644 inline Cargo.toml\ndata {}\n{cargo_toml}\n\n\
             commit refs/heads/evil\nmark :2\ncommitter Test <test@example.invalid> 1700000001 +0000\ndata 16\nuntrusted commit\nfrom :1\nM 100644 inline pwn.txt\ndata {}\n{pwn}\n\n",
            cargo_toml.len(),
            pwn.len()
        );
        let mut import = FastImport::start(&origin);
        import.send(&stream);
        let (main_sha, evil_sha) = (import.sha(":1"), import.sha(":2"));
        import.finish();
        run_git(
            &dir,
            &[
                "clone",
                "--quiet",
                "--branch",
                "main",
                origin.to_str().expect("origin path"),
                work.to_str().expect("work path"),
            ],
        );
        drop(fs::remove_dir_all(work.join(".git/hooks")));
        drop(fs::remove_dir_all(work.join(".git/logs")));
        SharedOriginTemplate {
            work,
            main_sha,
            evil_sha,
        }
    })
}

fn run_testflight_verify(script: &str, work: &Path, input_ref: &str, gh_out: &Path) -> std::process::Output {
    fs::write(gh_out, "").expect("clear gh_out");
    Command::new("bash")
        .args(["-c", script])
        .current_dir(work)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("INPUT_REF", input_ref)
        .env("GITHUB_OUTPUT", gh_out)
        .output()
        .expect("run testflight verify script")
}

#[test]
fn testflight_workflow_rejects_refspec_injection_and_untrusted_refs() {
    let wf = fs::read_to_string(repo_root().join(".github/workflows/testflight.yml")).expect("read testflight.yml");
    let script = extract_yaml_run_block(&wf, "Verify target commit is trusted");
    let dir = fresh_sec_dir("tf-trust");
    let tpl = shared_origin_and_clone();

    let attacks = [
        "refs/heads/evil:refs/remotes/origin/main",
        "+refs/heads/evil:refs/remotes/origin/main",
        "+refs/heads/evil:refs/trusted/main",
        "evil",
        tpl.evil_sha.as_str(),
        "--upload-pack=evil",
        "refs/remotes/origin/main",
    ];
    std::thread::scope(|s| {
        for (idx, &attack) in attacks.iter().enumerate() {
            let (script, work, dir) = (&script, &tpl.work, &dir);
            s.spawn(move || {
                let case_work = dir.join(format!("work-{idx}"));
                let gh_out = dir.join(format!("gh_out-{idx}"));
                copy_dir_all(work, &case_work);
                let out = run_testflight_verify(script, &case_work, attack, &gh_out);
                assert!(
                    !out.status.success(),
                    "attack ref '{attack}' MUST fail testflight trust check (stdout={}, stderr={})",
                    String::from_utf8_lossy(&out.stdout),
                    String::from_utf8_lossy(&out.stderr)
                );
            });
        }
        s.spawn(|| {
            let case_work = dir.join("work-ok");
            let gh_out = dir.join("gh_out-ok");
            copy_dir_all(&tpl.work, &case_work);
            let ok = run_testflight_verify(&script, &case_work, &tpl.main_sha, &gh_out);
            assert!(
                ok.status.success(),
                "trusted main_sha must pass: {}",
                String::from_utf8_lossy(&ok.stderr)
            );
            let out_text = fs::read_to_string(&gh_out).expect("read gh_out");
            assert!(out_text.contains(&format!("sha={}", tpl.main_sha)));
        });
    });

    drop(fs::remove_dir_all(&dir));
}

fn run_release_meta_script(script: &str, work: &Path, input_ref: &str, gh_out: &Path) -> std::process::Output {
    fs::write(gh_out, "").expect("clear gh_out");
    Command::new("bash")
        .args(["-c", script])
        .current_dir(work)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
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
    let tpl = shared_origin_and_clone();

    let attacks = [
        "+refs/heads/evil:refs/remotes/origin/main",
        "+refs/heads/evil:refs/trusted/main",
        "evil:main",
        "-c",
    ];
    std::thread::scope(|s| {
        for (idx, &attack) in attacks.iter().enumerate() {
            let (script, work, dir) = (&script, &tpl.work, &dir);
            s.spawn(move || {
                let case_work = dir.join(format!("work-atk-{idx}"));
                let gh_out = dir.join(format!("gh_out-atk-{idx}"));
                copy_dir_all(work, &case_work);
                let out = run_release_meta_script(script, &case_work, attack, &gh_out);
                assert!(
                    !out.status.success(),
                    "refspec attack '{attack}' must be rejected by release.yml macos-meta"
                );
            });
        }
        s.spawn(|| {
            let case_work = dir.join("work-untrusted");
            let gh_out = dir.join("gh_out-untrusted");
            copy_dir_all(&tpl.work, &case_work);
            let untrusted = run_release_meta_script(&script, &case_work, &tpl.evil_sha, &gh_out);
            assert!(
                untrusted.status.success(),
                "stderr: {}",
                String::from_utf8_lossy(&untrusted.stderr)
            );
            let meta_out = fs::read_to_string(&gh_out).expect("read gh_out");
            assert!(meta_out.contains("trusted_release=false"));
            assert!(meta_out.contains("prerelease=true"));
        });
        s.spawn(|| {
            let case_work = dir.join("work-trusted");
            let gh_out = dir.join("gh_out-trusted");
            copy_dir_all(&tpl.work, &case_work);
            let trusted = run_release_meta_script(&script, &case_work, "main", &gh_out);
            assert!(
                trusted.status.success(),
                "stderr: {}",
                String::from_utf8_lossy(&trusted.stderr)
            );
            let trusted_out = fs::read_to_string(&gh_out).expect("read gh_out");
            assert!(trusted_out.contains(&format!("sha={}", tpl.main_sha)));
            assert!(trusted_out.contains("trusted_release=true"));
        });
    });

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
