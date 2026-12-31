use std::fs;
use std::io;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use axum::Router;
use axum::extract::{Path as AxumPath, Query};
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::IntoResponse;
use axum::routing::get;
use drover_sha256::{Sha256Hasher, sha256_file, sha256_hex};
use serde::Deserialize;

use std::time::Duration;

use super::updater::{
    APP_BUNDLE_NAME, APP_EXECUTABLE_NAME, AvailableUpdate, BuildInfo, CheckOutcome, CodeSignInfo, CommitRelation,
    EXPECTED_BUNDLE_IDENTIFIER, GitHubRelease, InstallStage, ReleaseAsset, SHA256SUMS_ASSET, UpdateComparison,
    UpdateState, UpdaterConfig, check_for_update, check_launcher_output, collect_desktop_releases, compare_release,
    current_app_bundle_path, developer_id_requirement, extract_build_sha, install_and_relaunch_update_with, is_hex_sha,
    is_valid_team_id_bytes, macos_app_asset_name, map_check_outcome, parse_codesign_info, parse_commit_relation,
    parse_semver, parse_sha256sums, shas_match, should_run_startup_update_check, validate_tar_entries,
    verify_sha256sums_file, verify_staged_code_signature_with,
};
use super::updater_swap::{
    AckWait, InstallPaths, PendingAppSwap, acknowledge_pending_update, generate_ack_token, probe_effective_uid,
    recover_interrupted_swaps,
};

static TMP_SEQ: AtomicU64 = AtomicU64::new(0);

pub(super) fn fresh_temp_dir(prefix: &str) -> PathBuf {
    let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("drover-updater-test-{prefix}-{}-{seq}", std::process::id()));
    drop(fs::remove_dir_all(&dir));
    fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

pub(super) fn repo_root() -> PathBuf {
    PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").expect("crate directory"))
        .parent()
        .and_then(Path::parent)
        .expect("workspace root")
        .to_path_buf()
}

fn write_fake_app(app_dir: &Path, marker: &str) {
    let macos = app_dir.join("Contents").join("MacOS");
    fs::create_dir_all(&macos).expect("create Contents/MacOS");
    fs::write(
        app_dir.join("Contents").join("Info.plist"),
        format!("<plist><string>{marker}</string></plist>"),
    )
    .expect("write Info.plist");
    fs::write(macos.join(APP_EXECUTABLE_NAME), marker).expect("write binary");
}

fn build_app_tarball(stage_parent: &Path, marker: &str, out_tarball: &Path) -> Vec<u8> {
    let app_dir = stage_parent.join(APP_BUNDLE_NAME);
    write_fake_app(&app_dir, marker);
    let status = Command::new("tar")
        .arg("-C")
        .arg(stage_parent)
        .arg("-czf")
        .arg(out_tarball)
        .arg(APP_BUNDLE_NAME)
        .status()
        .expect("run tar -czf");
    assert!(status.success(), "tar -czf failed");
    fs::read(out_tarball).expect("read tarball bytes")
}

fn make_release(tag: &str, commitish: &str, draft: bool, prerelease: bool, assets: &[&str]) -> GitHubRelease {
    GitHubRelease {
        tag_name: tag.to_owned(),
        target_commitish: commitish.to_owned(),
        draft,
        prerelease,
        html_url: format!("https://example.invalid/{tag}"),
        published_at: None,
        created_at: None,
        assets: assets
            .iter()
            .map(|name| ReleaseAsset {
                name: (*name).to_owned(),
                browser_download_url: format!("https://example.invalid/{tag}/{name}"),
            })
            .collect(),
    }
}

fn signed_info(identifier: &str, team_id: &str, authority: &str) -> CodeSignInfo {
    CodeSignInfo {
        identifier: Some(identifier.to_owned()),
        team_id: Some(team_id.to_owned()),
        authorities: vec![
            authority.to_owned(),
            "Developer ID Certification Authority".to_owned(),
            "Apple Root CA".to_owned(),
        ],
        adhoc: false,
    }
}

#[test]
fn sha256_matches_nist_test_vectors_and_streaming() {
    assert_eq!(
        sha256_hex(b""),
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
    );
    assert_eq!(
        sha256_hex(b"abc"),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
    assert_eq!(
        sha256_hex(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"),
        "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
    );

    let payload = b"The quick brown fox jumps over the lazy dog";
    let expected = "d7a8fbb307d7809469ca9abcb0082e4f8d5651e46d3cdb762d02d0bf37c9e592";
    let mut streaming = Sha256Hasher::new();
    for chunk in payload.chunks(5) {
        streaming.update(chunk);
    }
    assert_eq!(streaming.finalize_hex(), expected);

    let dir = fresh_temp_dir("shafile");
    let file = dir.join("sample.bin");
    fs::write(&file, payload).expect("write sample");
    assert_eq!(sha256_file(&file).expect("sha256_file"), expected);
    drop(fs::remove_dir_all(&dir));
}

#[test]
fn semver_parsing_and_ordering() {
    let v010 = parse_semver("v0.1.0").expect("v0.1.0");
    let v011 = parse_semver("0.1.1").expect("0.1.1");
    let v020_rc1 = parse_semver("v0.2.0-rc.1+meta").expect("v0.2.0-rc.1");
    let v020 = parse_semver("v0.2.0").expect("v0.2.0");

    assert!(v010 < v011);
    assert!(v011 < v020_rc1);
    assert!(v020_rc1 < v020);
    assert!(parse_semver("build-abc1234").is_none());
    assert!(parse_semver("v1.2").is_none());
    assert!(parse_semver("v1.2.3-").is_none());
}

#[test]
fn sha_helpers_and_commit_relation_parsing() {
    assert!(is_hex_sha("abc1234"));
    assert!(!is_hex_sha("abc123"));
    assert!(!is_hex_sha("not-hex!"));
    assert_eq!(extract_build_sha("build-abc1234"), Some("abc1234"));
    assert_eq!(extract_build_sha("build-staging-abc1234"), None);
    assert!(shas_match("abc1234", "ABC1234deadbeef0000000000000000000000000"));
    assert!(!shas_match("abc1234", "def5678"));

    assert_eq!(parse_commit_relation("ahead", 2, 0), Some(CommitRelation::Ahead));
    assert_eq!(parse_commit_relation("ahead", 0, 0), None);
    assert_eq!(parse_commit_relation("behind", 0, 3), Some(CommitRelation::Behind));
    assert_eq!(
        parse_commit_relation("identical", 0, 0),
        Some(CommitRelation::Identical)
    );
    assert_eq!(parse_commit_relation("diverged", 1, 2), Some(CommitRelation::Diverged));
}

#[test]
fn compare_release_enforces_ancestry_and_timestamp_ordering() {
    let cur = BuildInfo {
        version: "0.1.0".to_owned(),
        commit_sha: Some("abc1234deadbeef".to_owned()),
        build_tag: Some("build-abc1234".to_owned()),
        commit_timestamp: Some(1_700_000_200),
    };
    let cases = [
        ("build-abc1234", None, None, None, UpdateComparison::UpToDate),
        (
            "v0.2.0",
            Some("abc1234deadbeef"),
            Some(CommitRelation::Ahead),
            None,
            UpdateComparison::UpToDate,
        ),
        (
            "build-def5678",
            Some("def5678"),
            Some(CommitRelation::Ahead),
            None,
            UpdateComparison::UpdateAvailable,
        ),
        (
            "build-0001111",
            Some("0001111"),
            Some(CommitRelation::Behind),
            None,
            UpdateComparison::UpToDate,
        ),
        (
            "build-def5678",
            Some("def5678"),
            Some(CommitRelation::Diverged),
            None,
            UpdateComparison::UpToDate,
        ),
        ("build-def5678", Some("def5678"), None, None, UpdateComparison::UpToDate),
        (
            "build-0001111",
            Some("0001111"),
            None,
            Some(1_700_000_100),
            UpdateComparison::UpToDate,
        ),
        (
            "build-def5678",
            Some("def5678"),
            None,
            Some(1_700_000_300),
            UpdateComparison::UpdateAvailable,
        ),
    ];
    for (tag, sha, rel, ts, expected) in cases {
        assert_eq!(compare_release(&cur, tag, sha, rel, ts), expected, "tag={tag}");
    }
}

#[test]
fn compare_release_enforces_semver_ordering() {
    let tagged = BuildInfo {
        version: "0.2.0".to_owned(),
        commit_sha: Some("1111111".to_owned()),
        build_tag: Some("v0.2.0".to_owned()),
        commit_timestamp: None,
    };
    assert_eq!(
        compare_release(&tagged, "v0.1.9", None, Some(CommitRelation::Behind), None),
        UpdateComparison::UpToDate
    );
    assert_eq!(
        compare_release(&tagged, "v0.1.9", None, None, None),
        UpdateComparison::UpToDate
    );
    assert_eq!(
        compare_release(&tagged, "v0.2.0", None, None, None),
        UpdateComparison::UpToDate
    );
    assert_eq!(
        compare_release(&tagged, "v0.2.1", None, Some(CommitRelation::Diverged), None),
        UpdateComparison::UpdateAvailable
    );
}

#[test]
fn select_latest_desktop_release_skips_drafts_prereleases_and_web_only() {
    let staging_asset = macos_app_asset_name("build-staging-aaaaaaa");
    let draft_asset = macos_app_asset_name("build-bbbbbbb");
    let desktop_asset = macos_app_asset_name("build-ddddddd");
    let releases = vec![
        make_release(
            "build-staging-aaaaaaa",
            "aaaaaaa",
            false,
            true,
            &[&staging_asset, SHA256SUMS_ASSET],
        ),
        make_release(
            "build-bbbbbbb",
            "bbbbbbb",
            true,
            false,
            &[&draft_asset, SHA256SUMS_ASSET],
        ),
        make_release(
            "build-ccccccc",
            "ccccccc",
            false,
            false,
            &["drover-ui-dist.tar.gz", SHA256SUMS_ASSET],
        ),
        make_release(
            "build-ddddddd",
            "ddddddd",
            false,
            false,
            &[&desktop_asset, SHA256SUMS_ASSET],
        ),
    ];

    let selected = collect_desktop_releases(&releases)
        .into_iter()
        .next()
        .expect("select desktop release");
    assert_eq!(selected.tag, "build-ddddddd");
    assert_eq!(selected.asset_name, "Drover-build-ddddddd-aarch64.app.tar.gz");
    assert_eq!(selected.target_commitish.as_deref(), Some("ddddddd"));
}

pub(super) fn release_at(tag: &str, published_at: Option<&str>, created_at: Option<&str>) -> GitHubRelease {
    let asset = macos_app_asset_name(tag);
    GitHubRelease {
        published_at: published_at.map(str::to_owned),
        created_at: created_at.map(str::to_owned),
        ..make_release(tag, "main", false, false, &[&asset, SHA256SUMS_ASSET])
    }
}

fn collected_tags(releases: &[GitHubRelease]) -> Vec<String> {
    collect_desktop_releases(releases)
        .into_iter()
        .map(|update| update.tag)
        .collect()
}

#[test]
fn select_latest_desktop_release_prefers_newest_published_at_over_api_order() {
    let releases = [
        release_at("build-fffffff", Some("2026-12-23T00:06:00Z"), None),
        release_at("build-bbbbbbb", Some("2026-12-23T06:30:00Z"), None),
        release_at("build-aaaaaaa", Some("2026-12-23T07:30:00Z"), None),
    ];
    assert_eq!(
        collected_tags(&releases),
        ["build-aaaaaaa", "build-bbbbbbb", "build-fffffff"]
    );
}

#[test]
fn select_latest_desktop_release_skips_newest_web_only_regardless_of_api_order() {
    let web_only = GitHubRelease {
        published_at: Some("2026-12-23T08:00:00Z".to_owned()),
        ..make_release(
            "build-ccccccc",
            "main",
            false,
            false,
            &["drover-ui-dist.tar.gz", SHA256SUMS_ASSET],
        )
    };
    let older = release_at("build-fffffff", Some("2026-12-23T00:06:00Z"), None);
    let newer = release_at("build-aaaaaaa", Some("2026-12-23T07:30:00Z"), None);
    for releases in [
        [web_only.clone(), older.clone(), newer.clone()],
        [older.clone(), newer.clone(), web_only.clone()],
        [newer, web_only, older],
    ] {
        assert_eq!(collected_tags(&releases), ["build-aaaaaaa", "build-fffffff"]);
    }
}

#[test]
fn desktop_release_order_falls_back_to_created_at_and_breaks_ties_by_tag() {
    let mut releases = [
        release_at("build-0000000", None, None),
        release_at(
            "build-1111111",
            Some("2026-12-23T06:00:00Z"),
            Some("2026-12-23T09:00:00Z"),
        ),
        release_at("build-2222222", None, Some("2026-12-23T07:00:00Z")),
        release_at("build-3333333", Some("2026-12-23T06:00:00Z"), None),
    ];
    let expected = ["build-2222222", "build-3333333", "build-1111111", "build-0000000"];
    assert_eq!(collected_tags(&releases), expected);
    releases.reverse();
    assert_eq!(collected_tags(&releases), expected);
}

#[tokio::test]
async fn check_for_update_ignores_milestone_releases() {
    let release = |tag: &str, sha: &str| {
        let asset =
            |name: String| serde_json::json!({ "name": name, "browser_download_url": "https://example.invalid/a" });
        serde_json::json!({
            "tag_name": tag,
            "target_commitish": sha,
            "assets": [asset(macos_app_asset_name(tag)), asset(SHA256SUMS_ASSET.to_owned())]
        })
    };
    let milestone = release("v0.9.0", "9999999");
    let build = release("build-9999999", "9999999");
    let cases = [
        (vec![milestone.clone()], None),
        (vec![milestone, build], Some("build-9999999")),
    ];
    for (releases, expected) in cases {
        let app = Router::new()
            .route(
                "/repos/jirathip-dev/drover-ui/releases",
                get(move || async move { axum::Json(releases) }),
            )
            .route(
                "/repos/jirathip-dev/drover-ui/compare/{spec}",
                get(mock_compare_handler),
            );
        let api_base = spawn_router(app).await;
        for running in ["build-1234567", "v0.1.0"] {
            let cfg = UpdaterConfig {
                api_base: api_base.clone(),
                repo: "jirathip-dev/drover-ui".to_owned(),
                current: BuildInfo {
                    version: "0.1.0".to_owned(),
                    commit_sha: Some("1234567".to_owned()),
                    build_tag: Some(running.to_owned()),
                    commit_timestamp: None,
                },
            };
            let found = match check_for_update(&cfg).await.expect("check succeeds") {
                CheckOutcome::Available(update) => Some(update.tag),
                CheckOutcome::UpToDate { latest_tag } => {
                    assert_eq!(latest_tag, None, "running={running}");
                    None
                }
            };
            assert_eq!(found.as_deref(), expected, "running={running}");
        }
    }
}

#[test]
fn sha256sums_parsing_and_verification() {
    let payload = b"drover-bundle-payload";
    let digest = sha256_hex(payload);
    let asset = "Drover-v0.1.0-aarch64.app.tar.gz";
    let sums = format!(
        "0000000000000000000000000000000000000000000000000000000000000000  drover-ui-dist.tar.gz\n{}  *{asset}\n",
        digest.to_ascii_uppercase()
    );
    let parsed = parse_sha256sums(&sums);
    assert_eq!(parsed.len(), 2);

    let dir = fresh_temp_dir("sumsfile");
    let p = dir.join(asset);
    fs::write(&p, payload).expect("write asset");
    verify_sha256sums_file(&sums, asset, &p).expect("valid sha256");

    let missing = verify_sha256sums_file(&sums, "missing.tar.gz", &p).expect_err("missing entry must fail");
    assert!(missing.contains("has no entry"));

    fs::write(&p, b"tampered").expect("tamper asset");
    let err = verify_sha256sums_file(&sums, asset, &p).expect_err("mismatch must fail");
    assert!(err.contains("SHA-256 mismatch"));
    drop(fs::remove_dir_all(&dir));
}

#[test]
fn tar_entry_validation_rejects_traversal_and_stray_files() {
    validate_tar_entries("Drover.app/\nDrover.app/Contents/Info.plist\n./Drover.app/Contents/MacOS/drover-desktop\n")
        .expect("valid archive listing");

    assert!(validate_tar_entries("").is_err());
    assert!(validate_tar_entries("/Applications/Drover.app/Contents/Info.plist").is_err());
    assert!(validate_tar_entries("Drover.app/../../etc/passwd").is_err());
    assert!(validate_tar_entries("Other.app/Contents/Info.plist").is_err());
}

#[test]
fn app_bundle_detection_and_startup_check_gate() {
    assert_eq!(
        current_app_bundle_path(Path::new("/Applications/Drover.app/Contents/MacOS/drover-desktop")),
        Some(PathBuf::from("/Applications/Drover.app"))
    );
    assert_eq!(
        current_app_bundle_path(Path::new("/Users/dev/target/release/drover-desktop")),
        None
    );

    let release_build = BuildInfo {
        version: "0.1.0".to_owned(),
        commit_sha: Some("abc1234".to_owned()),
        build_tag: Some("build-abc1234".to_owned()),
        commit_timestamp: Some(1_700_000_000),
    };
    let dev_build = BuildInfo {
        version: "0.1.0".to_owned(),
        commit_sha: None,
        build_tag: None,
        commit_timestamp: None,
    };
    let bundle = Path::new("/Applications/Drover.app");
    assert!(should_run_startup_update_check(&release_build, Some(bundle), false));
    assert!(!should_run_startup_update_check(&release_build, Some(bundle), true));
    assert!(!should_run_startup_update_check(&release_build, None, false));
    assert!(!should_run_startup_update_check(&dev_build, Some(bundle), false));
}

#[test]
fn recoverable_swap_retains_backup_until_commit() {
    let dir = fresh_temp_dir("swap-ok");
    let live = dir.join(APP_BUNDLE_NAME);
    write_fake_app(&live, "old-v1");
    let paths = InstallPaths::from_live_app(&live).expect("install paths");
    let uid = probe_effective_uid(&paths.canonical_parent).expect("uid");
    let tx_id = "1-1";
    let token = generate_ack_token(tx_id);
    let staged = paths.expected_staged_app(tx_id);
    let backup = paths.expected_backup_path(tx_id);
    let tx = paths.expected_tx_file(tx_id);
    write_fake_app(&staged, "new-v2");
    fs::create_dir_all(&backup).expect("stale backup");

    let pending = PendingAppSwap::begin(&paths, uid, tx_id, &token, "v0.2.0", &|from, to| fs::rename(from, to))
        .expect("swap succeeds");
    assert!(
        fs::read_to_string(paths.canonical_live_app.join("Contents/Info.plist"))
            .expect("live plist")
            .contains("new-v2")
    );
    assert!(backup.exists(), "backup must stay intact until relaunch commits");
    assert!(tx.exists(), "transaction journal must stay intact until commit");
    pending.commit();
    assert!(!backup.exists(), "backup removed after commit");
    assert!(!tx.exists(), "transaction journal removed after commit");
    drop(fs::remove_dir_all(&dir));
}

#[test]
fn recoverable_swap_reports_rollback_failures_and_recovers_interrupted_journal() {
    let dir = fresh_temp_dir("swap-rollback");
    let live = dir.join(APP_BUNDLE_NAME);
    write_fake_app(&live, "old-v1");
    let paths = InstallPaths::from_live_app(&live).expect("install paths");
    let uid = probe_effective_uid(&paths.canonical_parent).expect("uid");
    let tx_id = "2-1";
    let token = generate_ack_token(tx_id);
    let staged = paths.expected_staged_app(tx_id);
    let backup = paths.expected_backup_path(tx_id);
    let tx = paths.expected_tx_file(tx_id);
    write_fake_app(&staged, "new-v2");

    let err = PendingAppSwap::begin(&paths, uid, tx_id, &token, "v0.2.0", &|from, to| {
        if from == staged {
            return Err(io::Error::new(io::ErrorKind::PermissionDenied, "injected swap error"));
        }
        fs::rename(from, to)
    })
    .expect_err("second rename failure must error");
    assert!(err.contains("swapping new app"));
    assert!(err.contains("restored previous installation"));
    assert!(
        fs::read_to_string(paths.canonical_live_app.join("Contents/Info.plist"))
            .expect("restored live plist")
            .contains("old-v1")
    );
    assert!(!backup.exists());
    assert!(!tx.exists());

    write_fake_app(&staged, "new-v2");
    let err2 = PendingAppSwap::begin(&paths, uid, tx_id, &token, "v0.2.0", &|from, to| {
        if from == staged {
            return Err(io::Error::new(io::ErrorKind::PermissionDenied, "injected swap error"));
        }
        if from == backup {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "injected rollback error",
            ));
        }
        fs::rename(from, to)
    })
    .expect_err("rollback failure must be reported");
    assert!(err2.contains("injected swap error"));
    assert!(err2.contains("injected rollback error"));
    assert!(backup.exists(), "backup preserved when rollback fails");
    assert!(tx.exists(), "journal preserved for recovery");

    assert_eq!(recover_interrupted_swaps(&live).expect("recover"), 1);
    assert!(
        fs::read_to_string(paths.canonical_live_app.join("Contents/Info.plist"))
            .expect("recovered live plist")
            .contains("old-v1")
    );
    assert!(!backup.exists());
    assert!(!tx.exists());
    drop(fs::remove_dir_all(&dir));
}

#[test]
fn launcher_exit_status_is_checked() {
    let dummy_app = Path::new("/Applications/Drover.app");
    let ok_out = Command::new("/bin/sh")
        .args(["-c", "exit 0"])
        .output()
        .expect("run sh ok");
    check_launcher_output(dummy_app, &ok_out).expect("zero exit succeeds");

    let fail_out = Command::new("/bin/sh")
        .args(["-c", "echo 'LSOpenURLsWithRole() failed' >&2; exit 1"])
        .output()
        .expect("run sh fail");
    let err = check_launcher_output(dummy_app, &fail_out).expect_err("non-zero exit must fail");
    assert!(err.contains("LSOpenURLsWithRole() failed"));
}

#[test]
fn codesign_parsing_and_requirement_builder() {
    let sample = "\
Executable=/Applications/Drover.app/Contents/MacOS/drover-desktop
Identifier=com.jirathip.drover.desktop
Authority=Developer ID Application: Drover Dev (ABCDE12345)
Authority=Developer ID Certification Authority
Authority=Apple Root CA
TeamIdentifier=ABCDE12345
";
    let parsed = parse_codesign_info(sample);
    assert_eq!(parsed.identifier.as_deref(), Some(EXPECTED_BUNDLE_IDENTIFIER));
    assert_eq!(parsed.team_id.as_deref(), Some("ABCDE12345"));
    assert_eq!(parsed.authorities.len(), 3);
    assert!(!parsed.adhoc);
    assert_eq!(parse_codesign_info(sample).team_id.as_deref(), Some("ABCDE12345"));
    assert_eq!(parse_codesign_info("TeamIdentifier=not set\n").team_id, None);
    assert_eq!(parse_codesign_info("unsigned").team_id, None);
    assert!(is_valid_team_id_bytes(b"ABCDE12345"));
    assert!(!is_valid_team_id_bytes(b"SHORT"));

    let req = developer_id_requirement(EXPECTED_BUNDLE_IDENTIFIER, "ABCDE12345").expect("valid requirement");
    assert!(req.contains(r#"identifier "com.jirathip.drover.desktop""#));
    assert!(req.contains(r#"subject.OU] = "ABCDE12345""#));
    assert!(developer_id_requirement("bad id!", "ABCDE12345").is_err());
    assert!(developer_id_requirement(EXPECTED_BUNDLE_IDENTIFIER, "bad").is_err());
}

#[test]
fn codesign_verification_fails_closed_on_live_errors_and_unsigned_bundles() {
    let live = Path::new("/Applications/Drover.app");
    let staged = Path::new("/Applications/.stage/Drover.app");
    let valid = signed_info(
        EXPECTED_BUNDLE_IDENTIFIER,
        "ABCDE12345",
        "Developer ID Application: Drover Dev (ABCDE12345)",
    );

    verify_staged_code_signature_with(
        live,
        staged,
        EXPECTED_BUNDLE_IDENTIFIER,
        None,
        |_| Ok(valid.clone()),
        |_, r| {
            assert!(r.contains("ABCDE12345"));
            Ok(())
        },
    )
    .expect("matching Developer ID signature succeeds");

    let err = verify_staged_code_signature_with(
        live,
        staged,
        EXPECTED_BUNDLE_IDENTIFIER,
        None,
        |_| Err("codesign exited with 1".to_owned()),
        |_, _| Ok(()),
    )
    .expect_err("codesign failure must fail closed");
    assert!(err.contains("inspecting running Drover.app signature failed"));

    let adhoc = CodeSignInfo {
        identifier: Some(EXPECTED_BUNDLE_IDENTIFIER.to_owned()),
        team_id: None,
        authorities: vec![],
        adhoc: true,
    };
    assert!(
        verify_staged_code_signature_with(
            live,
            staged,
            EXPECTED_BUNDLE_IDENTIFIER,
            None,
            |p| Ok(if p == live { adhoc.clone() } else { valid.clone() }),
            |_, _| Ok(()),
        )
        .is_err()
    );
}

#[test]
fn codesign_verification_rejects_bad_staged_bundle_authority_and_team() {
    let live = Path::new("/Applications/Drover.app");
    let staged = Path::new("/Applications/.stage/Drover.app");
    let dev_auth = "Developer ID Application: Drover Dev (ABCDE12345)";
    let valid_live = signed_info(EXPECTED_BUNDLE_IDENTIFIER, "ABCDE12345", dev_auth);

    assert!(
        verify_staged_code_signature_with(
            live,
            staged,
            EXPECTED_BUNDLE_IDENTIFIER,
            None,
            |_| Ok(valid_live.clone()),
            |_, _| Err("invalid signature".to_owned()),
        )
        .is_err()
    );

    let cases = [
        (
            signed_info("com.attacker.otherapp", "ABCDE12345", dev_auth),
            "bundle Identifier mismatch",
        ),
        (
            signed_info(
                EXPECTED_BUNDLE_IDENTIFIER,
                "ABCDE12345",
                "Apple Development: Someone (ABCDE12345)",
            ),
            "Developer ID Application",
        ),
        (
            signed_info(
                EXPECTED_BUNDLE_IDENTIFIER,
                "ZZZZZ99999",
                "Developer ID Application: Other (ZZZZZ99999)",
            ),
            "TeamIdentifier mismatch",
        ),
    ];
    for (bad_staged, expected_substr) in cases {
        let err = verify_staged_code_signature_with(
            live,
            staged,
            EXPECTED_BUNDLE_IDENTIFIER,
            None,
            |p| {
                Ok(if p == live {
                    valid_live.clone()
                } else {
                    bad_staged.clone()
                })
            },
            |_, _| Ok(()),
        )
        .expect_err("invalid staged bundle must be rejected");
        assert!(err.contains(expected_substr), "unexpected error: {err}");
    }
}

#[test]
fn update_state_transitions_and_race_guards() {
    let upd = AvailableUpdate {
        tag: "build-def5678".to_owned(),
        target_commitish: Some("def5678".to_owned()),
        asset_name: macos_app_asset_name("build-def5678"),
        asset_url: "https://example.invalid/app.tar.gz".to_owned(),
        sums_url: "https://example.invalid/SHA256SUMS".to_owned(),
        html_url: "https://example.invalid/release".to_owned(),
    };

    assert_eq!(
        map_check_outcome(Ok(CheckOutcome::UpToDate { latest_tag: None }), true),
        None
    );
    assert_eq!(map_check_outcome(Err("offline".to_owned()), true), None);
    assert_eq!(
        map_check_outcome(Ok(CheckOutcome::Available(upd.clone())), true),
        Some(UpdateState::Available(upd.clone()))
    );
    assert_eq!(
        map_check_outcome(Err("offline".to_owned()), false),
        Some(UpdateState::Error("offline".to_owned()))
    );

    let mut st = UpdateState::Idle;
    assert!(st.begin_check());
    assert!(!st.begin_check(), "duplicate check blocked");
    assert!(st.apply_backend_state(UpdateState::Available(upd.clone())));
    assert!(st.begin_install(&upd.tag));
    assert!(!st.begin_install(&upd.tag), "duplicate install blocked");
    assert!(
        !st.apply_backend_state(UpdateState::UpToDate { latest_tag: None }),
        "stale check must not clobber active install"
    );
    assert!(st.apply_backend_state(UpdateState::Installing {
        tag: upd.tag.clone(),
        stage: InstallStage::Verifying,
    }));
    assert!(st.apply_backend_state(UpdateState::Restarting { tag: upd.tag }));
    assert!(!st.begin_check(), "check blocked while restarting");
}

#[derive(Deserialize)]
struct PageQuery {
    page: Option<usize>,
}

async fn spawn_router(app: Router) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind mock server");
    let addr = listener.local_addr().expect("local addr");
    tokio::spawn(async move {
        drop(axum::serve(listener, app).await);
    });
    format!("http://{addr}")
}

async fn paginated_releases_handler(Query(q): Query<PageQuery>) -> impl IntoResponse {
    let mut headers = HeaderMap::new();
    if q.page.unwrap_or(1) == 1 {
        headers.insert(
            "link",
            HeaderValue::from_static(r#"<http://127.0.0.1/page=2>; rel="next""#),
        );
        let body = serde_json::json!([{
            "tag_name": "build-staging-1111111",
            "target_commitish": "1111111",
            "draft": false,
            "prerelease": true,
            "html_url": "https://example.invalid/p1",
            "assets": []
        }]);
        return (StatusCode::OK, headers, axum::Json(body));
    }
    let body = serde_json::json!([
        {
            "tag_name": "build-0001111",
            "target_commitish": "0001111",
            "draft": false,
            "prerelease": false,
            "html_url": "https://example.invalid/old-late",
            "published_at": "2026-12-23T09:00:00Z",
            "assets": [
                {
                    "name": "Drover-build-0001111-aarch64.app.tar.gz",
                    "browser_download_url": "https://example.invalid/old.tar.gz"
                },
                {
                    "name": "SHA256SUMS",
                    "browser_download_url": "https://example.invalid/SHA256SUMS"
                }
            ]
        },
        {
            "tag_name": "build-9999999",
            "target_commitish": "9999999",
            "draft": false,
            "prerelease": false,
            "html_url": "https://example.invalid/p2",
            "published_at": "2026-12-23T08:00:00Z",
            "assets": [
                {
                    "name": "Drover-build-9999999-aarch64.app.tar.gz",
                    "browser_download_url": "https://example.invalid/app.tar.gz"
                },
                {
                    "name": "SHA256SUMS",
                    "browser_download_url": "https://example.invalid/SHA256SUMS"
                }
            ]
        }
    ]);
    (StatusCode::OK, headers, axum::Json(body))
}

async fn mock_compare_handler(AxumPath(spec): AxumPath<String>) -> impl IntoResponse {
    let body = match spec.as_str() {
        "1234567...0001111" | "aaaaaaa...0001111" | "aaaaaaa...9999999" => {
            serde_json::json!({ "status": "behind", "ahead_by": 0, "behind_by": 3 })
        }
        "1234567...9999999" => serde_json::json!({ "status": "ahead", "ahead_by": 2, "behind_by": 0 }),
        "9999999abcdef...0001111" => serde_json::json!({ "status": "behind", "ahead_by": 0, "behind_by": 4 }),
        _ => serde_json::json!({ "status": "diverged", "ahead_by": 1, "behind_by": 1 }),
    };
    (StatusCode::OK, axum::Json(body))
}

#[tokio::test]
async fn check_for_update_pages_releases_and_rejects_older_candidates() {
    let app = Router::new()
        .route(
            "/repos/jirathip-dev/drover-ui/releases",
            get(paginated_releases_handler),
        )
        .route(
            "/repos/jirathip-dev/drover-ui/compare/{spec}",
            get(mock_compare_handler),
        );
    let base = spawn_router(app).await;

    let cfg = UpdaterConfig {
        api_base: base.clone(),
        repo: "jirathip-dev/drover-ui".to_owned(),
        current: BuildInfo {
            version: "0.1.0".to_owned(),
            commit_sha: Some("1234567".to_owned()),
            build_tag: Some("build-1234567".to_owned()),
            commit_timestamp: None,
        },
    };
    match check_for_update(&cfg).await.expect("check succeeds") {
        CheckOutcome::Available(u) => assert_eq!(u.tag, "build-9999999"),
        other @ CheckOutcome::UpToDate { .. } => panic!("expected Available, got {other:?}"),
    }

    let up_to_date_cfg = UpdaterConfig {
        api_base: base.clone(),
        repo: "jirathip-dev/drover-ui".to_owned(),
        current: BuildInfo {
            version: "0.1.0".to_owned(),
            commit_sha: Some("9999999abcdef".to_owned()),
            build_tag: Some("build-9999999".to_owned()),
            commit_timestamp: None,
        },
    };
    assert_eq!(
        check_for_update(&up_to_date_cfg).await.expect("up to date check"),
        CheckOutcome::UpToDate {
            latest_tag: Some("build-0001111".to_owned())
        }
    );

    let ahead_cfg = UpdaterConfig {
        api_base: base,
        repo: "jirathip-dev/drover-ui".to_owned(),
        current: BuildInfo {
            version: "0.1.0".to_owned(),
            commit_sha: Some("aaaaaaa".to_owned()),
            build_tag: Some("build-aaaaaaa".to_owned()),
            commit_timestamp: None,
        },
    };
    assert_eq!(
        check_for_update(&ahead_cfg).await.expect("ahead check"),
        CheckOutcome::UpToDate {
            latest_tag: Some("build-0001111".to_owned())
        }
    );
}

async fn misordered_pages_handler(Query(q): Query<PageQuery>) -> impl IntoResponse {
    let release = |tag: &str, published_at: &str| {
        let asset =
            |name: String| serde_json::json!({ "name": name, "browser_download_url": "https://example.invalid/a" });
        serde_json::json!({
            "tag_name": tag,
            "target_commitish": "main",
            "published_at": published_at,
            "assets": [asset(macos_app_asset_name(tag)), asset(SHA256SUMS_ASSET.to_owned())]
        })
    };
    let mut headers = HeaderMap::new();
    if q.page.unwrap_or(1) > 1 {
        return (
            headers,
            axum::Json(vec![release("build-aaaaaaa", "2026-12-23T07:30:00Z")]),
        );
    }
    headers.insert(
        "link",
        HeaderValue::from_static(r#"<http://127.0.0.1/page=2>; rel="next""#),
    );
    (
        headers,
        axum::Json(vec![release("build-fffffff", "2026-12-23T00:06:00Z")]),
    )
}

#[tokio::test]
async fn check_for_update_orders_candidates_across_pages() {
    let app = Router::new()
        .route("/repos/jirathip-dev/drover-ui/releases", get(misordered_pages_handler))
        .route(
            "/repos/jirathip-dev/drover-ui/compare/{spec}",
            get(|| async { axum::Json(serde_json::json!({ "status": "ahead", "ahead_by": 1, "behind_by": 0 })) }),
        );
    let api_base = spawn_router(app).await;
    for running in ["1234567", "fffffff"] {
        let cfg = UpdaterConfig {
            api_base: api_base.clone(),
            repo: "jirathip-dev/drover-ui".to_owned(),
            current: BuildInfo {
                version: "0.1.0".to_owned(),
                commit_sha: Some(running.to_owned()),
                build_tag: Some(format!("build-{running}")),
                commit_timestamp: None,
            },
        };
        match check_for_update(&cfg).await.expect("check succeeds") {
            CheckOutcome::Available(update) => assert_eq!(update.tag, "build-aaaaaaa", "running={running}"),
            other @ CheckOutcome::UpToDate { .. } => panic!("running={running}: expected Available, got {other:?}"),
        }
    }
}

fn asset_download_router(tarball_bytes: Vec<u8>, good_sums: String, bad_sums: String) -> Router {
    let tb = Arc::new(tarball_bytes);
    let good = Arc::new(good_sums);
    let bad = Arc::new(bad_sums);
    Router::new()
        .route(
            "/assets/app.tar.gz",
            get(move || {
                let bytes = Arc::clone(&tb);
                async move { (StatusCode::OK, (*bytes).clone()) }
            }),
        )
        .route(
            "/assets/SHA256SUMS",
            get(move || {
                let text = Arc::clone(&good);
                async move { (StatusCode::OK, (*text).clone()) }
            }),
        )
        .route(
            "/assets/SHA256SUMS.bad",
            get(move || {
                let text = Arc::clone(&bad);
                async move { (StatusCode::OK, (*text).clone()) }
            }),
        )
}

fn has_backup_bundle(parent: &Path) -> bool {
    fs::read_dir(parent)
        .expect("read parent")
        .flatten()
        .any(|e| e.file_name().to_string_lossy().starts_with(".Drover.app.backup-"))
}

struct MockInstallFixture {
    dir: PathBuf,
    apps_dir: PathBuf,
    live_app: PathBuf,
    good_update: AvailableUpdate,
    bad_update: AvailableUpdate,
}

fn shared_release_tarball() -> &'static [u8] {
    static TARBALL: std::sync::OnceLock<Vec<u8>> = std::sync::OnceLock::new();
    TARBALL.get_or_init(|| {
        let dir = fresh_temp_dir("shared-tarball");
        let tarball_file = dir.join("Drover-build-2222222-aarch64.app.tar.gz");
        let bytes = build_app_tarball(&dir.join("build-stage"), "release-2222222", &tarball_file);
        drop(fs::remove_dir_all(&dir));
        bytes
    })
}

async fn setup_install_fixture(prefix: &str) -> MockInstallFixture {
    let dir = fresh_temp_dir(prefix);
    let tarball_bytes = shared_release_tarball().to_vec();
    let asset_name = "Drover-build-2222222-aarch64.app.tar.gz".to_owned();
    let good_sums = format!("{}  {asset_name}\n", sha256_hex(&tarball_bytes));
    let bad_sums = format!("ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff  {asset_name}\n");

    let base = spawn_router(asset_download_router(tarball_bytes, good_sums, bad_sums)).await;
    let apps_dir = dir.join("Applications");
    let live_app = apps_dir.join(APP_BUNDLE_NAME);
    write_fake_app(&live_app, "release-1111111");

    let bad_update = AvailableUpdate {
        tag: "build-2222222".to_owned(),
        target_commitish: Some("2222222".to_owned()),
        asset_name,
        asset_url: format!("{base}/assets/app.tar.gz"),
        sums_url: format!("{base}/assets/SHA256SUMS.bad"),
        html_url: format!("{base}/release"),
    };
    let good_update = AvailableUpdate {
        sums_url: format!("{base}/assets/SHA256SUMS"),
        ..bad_update.clone()
    };
    MockInstallFixture {
        dir,
        apps_dir,
        live_app,
        good_update,
        bad_update,
    }
}

#[tokio::test]
async fn install_rejects_bad_checksum_and_failed_signature() {
    let fx = setup_install_fixture("e2e-reject").await;
    let ack_wait = AckWait {
        timeout: Duration::from_millis(250),
        poll: Duration::from_millis(10),
    };

    let err = install_and_relaunch_update_with(
        &fx.bad_update,
        &fx.live_app,
        ack_wait,
        |_| {},
        |_, _| Ok(()),
        |from, to| fs::rename(from, to),
        |_, _, _| async { Ok(()) },
    )
    .await
    .expect_err("bad digest must fail");
    assert!(err.contains("SHA-256 mismatch"));

    let sig_err = install_and_relaunch_update_with(
        &fx.good_update,
        &fx.live_app,
        ack_wait,
        |_| {},
        |_, _| Err("signature rejected".to_owned()),
        |from, to| fs::rename(from, to),
        |_, _, _| async { Ok(()) },
    )
    .await
    .expect_err("failed signature must abort install");
    assert!(sig_err.contains("signature rejected"));
    assert!(
        fs::read_to_string(fx.live_app.join("Contents/Info.plist"))
            .expect("live unchanged")
            .contains("release-1111111")
    );
    drop(fs::remove_dir_all(&fx.dir));
}

#[tokio::test]
async fn install_restores_previous_app_when_relaunch_fails() {
    let fx = setup_install_fixture("e2e-relaunch-fail").await;

    let saw_backup_on_fail = Arc::new(AtomicBool::new(false));
    let fail_flag = Arc::clone(&saw_backup_on_fail);
    let apps_fail = fx.apps_dir.clone();
    let relaunch_err = install_and_relaunch_update_with(
        &fx.good_update,
        &fx.live_app,
        AckWait {
            timeout: Duration::from_millis(250),
            poll: Duration::from_millis(10),
        },
        |_| {},
        |_, _| Ok(()),
        |from, to| fs::rename(from, to),
        move |_, _, _| {
            let apps = apps_fail.clone();
            let flag = Arc::clone(&fail_flag);
            async move {
                flag.store(has_backup_bundle(&apps), Ordering::SeqCst);
                Err("open exited with status 1".to_owned())
            }
        },
    )
    .await
    .expect_err("relaunch failure must roll back");
    assert!(saw_backup_on_fail.load(Ordering::SeqCst));
    assert!(relaunch_err.contains("open exited with status 1"));
    assert!(relaunch_err.contains("restored previous installation"));
    assert!(
        fs::read_to_string(fx.live_app.join("Contents/Info.plist"))
            .expect("live restored")
            .contains("release-1111111")
    );
    assert!(!has_backup_bundle(&fx.apps_dir));
    drop(fs::remove_dir_all(&fx.dir));
}

#[tokio::test]
async fn install_restores_previous_app_when_replacement_crashes_before_startup_ack() {
    let fx = setup_install_fixture("e2e-startup-crash").await;

    let saw_backup_during_launch = Arc::new(AtomicBool::new(false));
    let flag_cb = Arc::clone(&saw_backup_during_launch);
    let apps_dir = fx.apps_dir.clone();
    let live_for_cb = fx.live_app.clone();
    let ack_err = install_and_relaunch_update_with(
        &fx.good_update,
        &fx.live_app,
        AckWait {
            timeout: Duration::from_millis(15),
            poll: Duration::from_millis(1),
        },
        |_| {},
        |_, _| Ok(()),
        |from, to| fs::rename(from, to),
        move |_, tx_id, _| {
            let apps = apps_dir.clone();
            let live = live_for_cb.clone();
            let flag = Arc::clone(&flag_cb);
            let tx_id = tx_id.to_owned();
            async move {
                assert!(!acknowledge_pending_update(&live, &tx_id, "wrong-token").expect("wrong token"));
                flag.store(has_backup_bundle(&apps), Ordering::SeqCst);
                Ok(())
            }
        },
    )
    .await
    .expect_err("missing startup acknowledgement must roll back");

    assert!(saw_backup_during_launch.load(Ordering::SeqCst));
    assert!(ack_err.contains("did not acknowledge startup"), "err: {ack_err}");
    assert!(ack_err.contains("restored previous installation"), "err: {ack_err}");
    assert!(
        fs::read_to_string(fx.live_app.join("Contents/Info.plist"))
            .expect("live rolled back")
            .contains("release-1111111")
    );
    assert!(!has_backup_bundle(&fx.apps_dir));
    drop(fs::remove_dir_all(&fx.dir));
}

#[tokio::test]
async fn install_reports_restoration_failure_when_relaunch_and_rollback_both_fail() {
    let fx = setup_install_fixture("e2e-relaunch-rb-fail").await;

    let err = install_and_relaunch_update_with(
        &fx.good_update,
        &fx.live_app,
        AckWait {
            timeout: Duration::from_millis(250),
            poll: Duration::from_millis(10),
        },
        |_| {},
        |_, _| Ok(()),
        |from, to| {
            if from
                .file_name()
                .is_some_and(|n| n.to_string_lossy().starts_with(".Drover.app.backup-"))
            {
                return Err(io::Error::new(io::ErrorKind::PermissionDenied, "restore denied"));
            }
            fs::rename(from, to)
        },
        |_, _, _| async { Err("open exited with status 1".to_owned()) },
    )
    .await
    .expect_err("relaunch + rollback failure must error");
    assert!(err.contains("open exited with status 1"));
    assert!(err.contains("restore denied"));
    assert!(has_backup_bundle(&fx.apps_dir), "backup preserved when rollback fails");
    drop(fs::remove_dir_all(&fx.dir));
}

#[tokio::test]
async fn install_commits_and_cleans_backup_after_replacement_acknowledges_startup() {
    let fx = setup_install_fixture("e2e-relaunch-ok").await;

    let stages = Arc::new(Mutex::new(Vec::new()));
    let stages_cb = Arc::clone(&stages);
    let saw_backup_on_ok = Arc::new(AtomicBool::new(false));
    let ok_flag = Arc::clone(&saw_backup_on_ok);
    let apps_ok = fx.apps_dir.clone();
    install_and_relaunch_update_with(
        &fx.good_update,
        &fx.live_app,
        AckWait {
            timeout: Duration::from_secs(5),
            poll: Duration::from_millis(10),
        },
        move |s| stages_cb.lock().expect("lock stages").push(s),
        |_, _| Ok(()),
        |from, to| fs::rename(from, to),
        move |live, tx_id, ack_token| {
            let apps = apps_ok.clone();
            let flag = Arc::clone(&ok_flag);
            let live = live.to_path_buf();
            let tx_id = tx_id.to_owned();
            let ack_token = ack_token.to_owned();
            async move {
                assert_eq!(recover_interrupted_swaps(&live).expect("locked recovery skips"), 0);
                flag.store(has_backup_bundle(&apps), Ordering::SeqCst);
                assert!(
                    acknowledge_pending_update(&live, &tx_id, &ack_token).expect("ack succeeds"),
                    "replacement must acknowledge startup"
                );
                assert_eq!(
                    recover_interrupted_swaps(&live).expect("locked recovery still skips"),
                    0
                );
                assert!(has_backup_bundle(&apps), "backup stays intact until installer commits");
                Ok(())
            }
        },
    )
    .await
    .expect("valid update succeeds");

    assert!(saw_backup_on_ok.load(Ordering::SeqCst));
    assert!(!has_backup_bundle(&fx.apps_dir));
    assert!(
        fs::read_to_string(fx.live_app.join("Contents/Info.plist"))
            .expect("live updated")
            .contains("release-2222222")
    );
    assert_eq!(
        *stages.lock().expect("lock stages"),
        vec![
            InstallStage::Downloading,
            InstallStage::Verifying,
            InstallStage::Extracting,
            InstallStage::Swapping,
            InstallStage::Relaunching,
        ]
    );
    drop(fs::remove_dir_all(&fx.dir));
}

fn write_mock_gh(bin_dir: &Path) {
    let gh_path = bin_dir.join("gh");
    let script = r#"#!/usr/bin/env bash
set -euo pipefail
state="${MOCK_GH_STATE:?}"
if [[ "${1:-}" != "release" ]]; then
  echo "unexpected gh command: $*" >&2
  exit 2
fi
sub="${2:-}"
shift 2

case "$sub" in
  view)
    if [[ "${MOCK_GH_FAIL_VIEW:-0}" == "1" ]]; then
      echo "HTTP 500: internal server error" >&2
      exit 1
    fi
    if [[ ! -f "$state/exists" ]]; then
      echo "release not found" >&2
      exit 1
    fi
    if [[ -f "$state/SHA256SUMS" ]]; then
      echo "true"
    else
      echo "false"
    fi
    ;;
  download)
    if [[ "${MOCK_GH_FAIL_DOWNLOAD:-0}" == "1" ]]; then
      echo "HTTP 502: bad gateway" >&2
      exit 1
    fi
    out=""
    clobber="0"
    while (($#)); do
      case "$1" in
        -O|--output) out="$2"; shift ;;
        --clobber) clobber="1" ;;
      esac
      shift
    done
    if [[ -z "$out" ]]; then
      echo "missing -O output path" >&2
      exit 2
    fi
    if [[ -e "$out" && "$clobber" != "1" ]]; then
      echo "file already exists: $out" >&2
      exit 1
    fi
    cp "$state/SHA256SUMS" "$out"
    ;;
  *)
    echo "unexpected gh release subcommand: $sub" >&2
    exit 2
    ;;
esac
"#;
    fs::write(&gh_path, script).expect("write mock gh");
    fs::set_permissions(&gh_path, fs::Permissions::from_mode(0o755)).expect("chmod mock gh");
}

fn run_merge_script(
    path_env: &str,
    state_dir: &Path,
    new_sums: &Path,
    out_file: &Path,
    allow_missing: bool,
    extra_env: &[(&str, &str)],
) -> std::process::Output {
    let script = repo_root().join("scripts/merge-release-checksums.sh");
    let mut cmd = Command::new("bash");
    cmd.arg(&script)
        .args(["--repo", "jirathip-dev/drover-ui", "--tag", "build-abc1234"])
        .arg("--new-sums")
        .arg(new_sums)
        .arg("--out")
        .arg(out_file)
        .env("PATH", path_env)
        .env("MOCK_GH_STATE", state_dir);
    if allow_missing {
        cmd.arg("--allow-missing-release");
    }
    for (k, v) in extra_env {
        cmd.env(k, v);
    }
    cmd.output().expect("run merge-release-checksums.sh")
}

#[test]
fn release_checksum_merge_preserves_entries_web_then_macos_and_rerun() {
    let dir = fresh_temp_dir("merge-web-first");
    let bin_dir = dir.join("bin");
    fs::create_dir_all(&bin_dir).expect("bin dir");
    write_mock_gh(&bin_dir);
    let path_env = format!("{}:{}", bin_dir.display(), std::env::var("PATH").unwrap_or_default());

    let web_v1 = format!("{}  drover-ui-dist.tar.gz\n", "a".repeat(64));
    let web_v2 = format!("{}  drover-ui-dist.tar.gz\n", "b".repeat(64));
    let macos_v1 = format!(
        "{}  Drover-build-abc1234-aarch64.dmg\n{}  Drover-build-abc1234-aarch64.app.tar.gz\n",
        "c".repeat(64),
        "d".repeat(64)
    );

    let state = dir.join("state");
    fs::create_dir_all(&state).expect("state");
    fs::write(state.join("exists"), "1").expect("exists");
    fs::write(state.join("SHA256SUMS"), &web_v1).expect("seed web");

    let macos_file = dir.join("SHA256SUMS.macos");
    fs::write(&macos_file, &macos_v1).expect("macos file");
    let after_macos = dir.join("after_macos");
    let out = run_merge_script(&path_env, &state, &macos_file, &after_macos, true, &[]);
    assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    let merged_macos = fs::read_to_string(&after_macos).expect("read after_macos");
    assert!(merged_macos.contains(&web_v1));
    assert!(merged_macos.contains("Drover-build-abc1234-aarch64.dmg"));
    assert!(merged_macos.contains("Drover-build-abc1234-aarch64.app.tar.gz"));

    fs::write(state.join("SHA256SUMS"), &merged_macos).expect("upload");
    let web_v2_file = dir.join("SHA256SUMS.web2");
    fs::write(&web_v2_file, &web_v2).expect("web v2");
    let after_web_rerun = dir.join("after_web_rerun");
    let out = run_merge_script(&path_env, &state, &web_v2_file, &after_web_rerun, false, &[]);
    assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    let merged_rerun = fs::read_to_string(&after_web_rerun).expect("read rerun");
    assert!(merged_rerun.contains(&web_v2));
    assert!(!merged_rerun.contains(&web_v1));
    assert!(merged_rerun.contains("Drover-build-abc1234-aarch64.dmg"));
    assert!(merged_rerun.contains("Drover-build-abc1234-aarch64.app.tar.gz"));
    drop(fs::remove_dir_all(&dir));
}

#[test]
fn release_checksum_merge_preserves_entries_macos_then_web_and_rerun() {
    let dir = fresh_temp_dir("merge-macos-first");
    let bin_dir = dir.join("bin");
    fs::create_dir_all(&bin_dir).expect("bin dir");
    write_mock_gh(&bin_dir);
    let path_env = format!("{}:{}", bin_dir.display(), std::env::var("PATH").unwrap_or_default());

    let web_v1 = format!("{}  drover-ui-dist.tar.gz\n", "a".repeat(64));
    let macos_v1 = format!(
        "{}  Drover-build-abc1234-aarch64.dmg\n{}  Drover-build-abc1234-aarch64.app.tar.gz\n",
        "c".repeat(64),
        "d".repeat(64)
    );
    let macos_v2 = format!(
        "{}  Drover-build-abc1234-aarch64.dmg\n{}  Drover-build-abc1234-aarch64.app.tar.gz\n",
        "e".repeat(64),
        "f".repeat(64)
    );

    let state = dir.join("state");
    fs::create_dir_all(&state).expect("state");
    let macos_file = dir.join("SHA256SUMS.macos");
    fs::write(&macos_file, &macos_v1).expect("macos file");
    let initial_out = dir.join("initial");
    assert!(
        run_merge_script(&path_env, &state, &macos_file, &initial_out, true, &[])
            .status
            .success()
    );
    fs::write(state.join("exists"), "1").expect("release created");
    fs::write(
        state.join("SHA256SUMS"),
        fs::read_to_string(&initial_out).expect("initial"),
    )
    .expect("upload");

    let web_file = dir.join("SHA256SUMS.web");
    fs::write(&web_file, &web_v1).expect("web file");
    let after_web = dir.join("after_web");
    assert!(
        run_merge_script(&path_env, &state, &web_file, &after_web, false, &[])
            .status
            .success()
    );
    let merged_web = fs::read_to_string(&after_web).expect("read after_web");
    assert!(merged_web.contains(&web_v1));
    assert!(merged_web.contains("Drover-build-abc1234-aarch64.dmg"));

    fs::write(state.join("SHA256SUMS"), &merged_web).expect("upload");
    let macos_v2_file = dir.join("SHA256SUMS.macos2");
    fs::write(&macos_v2_file, &macos_v2).expect("macos v2");
    let after_macos_rerun = dir.join("after_macos_rerun");
    assert!(
        run_merge_script(&path_env, &state, &macos_v2_file, &after_macos_rerun, true, &[])
            .status
            .success()
    );
    let final_sums = fs::read_to_string(&after_macos_rerun).expect("read final");
    assert!(final_sums.contains(&web_v1));
    assert!(final_sums.contains(&"e".repeat(64)));
    assert!(!final_sums.contains(&"c".repeat(64)));
    drop(fs::remove_dir_all(&dir));
}

#[test]
fn release_checksum_merge_fails_loudly_on_unexpected_gh_errors() {
    let dir = fresh_temp_dir("merge-gh-errors");
    let bin_dir = dir.join("bin");
    fs::create_dir_all(&bin_dir).expect("bin dir");
    write_mock_gh(&bin_dir);
    let path_env = format!("{}:{}", bin_dir.display(), std::env::var("PATH").unwrap_or_default());

    let state = dir.join("state");
    fs::create_dir_all(&state).expect("state");
    fs::write(state.join("exists"), "1").expect("exists");
    fs::write(
        state.join("SHA256SUMS"),
        format!("{}  drover-ui-dist.tar.gz\n", "a".repeat(64)),
    )
    .expect("seed");

    let new_sums = dir.join("SHA256SUMS.new");
    fs::write(
        &new_sums,
        format!("{}  Drover-build-abc1234-aarch64.dmg\n", "e".repeat(64)),
    )
    .expect("new sums");

    std::thread::scope(|s| {
        let dl_handle = s.spawn(|| {
            run_merge_script(
                &path_env,
                &state,
                &new_sums,
                &dir.join("dl_fail"),
                false,
                &[("MOCK_GH_FAIL_DOWNLOAD", "1")],
            )
        });
        let view_err = run_merge_script(
            &path_env,
            &state,
            &new_sums,
            &dir.join("view_fail"),
            true,
            &[("MOCK_GH_FAIL_VIEW", "1")],
        );
        let dl_err = dl_handle.join().expect("dl_handle");
        assert!(
            !dl_err.status.success(),
            "unexpected download failure must exit non-zero"
        );
        assert!(!view_err.status.success(), "unexpected view failure must exit non-zero");
    });
    drop(fs::remove_dir_all(&dir));
}

#[test]
fn documented_web_install_checksum_command_handles_merged_manifest() {
    let docs = fs::read_to_string(repo_root().join("docs/releases.md")).expect("read docs/releases.md");
    let expected_filter = r"grep -E '^[0-9a-fA-F]{64} [ *]drover-ui-dist\.tar\.gz$' SHA256SUMS > SHA256SUMS.web";
    assert!(
        docs.contains(expected_filter),
        "docs/releases.md must filter SHA256SUMS to the exact web archive entry"
    );

    let dir = fresh_temp_dir("web-install-sums");
    let web_bytes = b"fake-drover-ui-dist-tarball";
    let web_hash = sha256_hex(web_bytes);

    let check_cmd = if cfg!(target_os = "macos") {
        "shasum -a 256 -c SHA256SUMS.web"
    } else {
        "sha256sum -c SHA256SUMS.web"
    };
    let pipeline = format!("{expected_filter} && {check_cmd}");

    let merged_sums = format!(
        "{}  Drover-build-abc1234-aarch64.app.tar.gz\n{}  Drover-build-abc1234-aarch64.dmg\n{web_hash}  drover-ui-dist.tar.gz\n",
        "1".repeat(64),
        "2".repeat(64)
    );
    let missing_web = format!("{}  Drover-build-abc1234-aarch64.dmg\n", "2".repeat(64));
    let tampered = format!("{}  drover-ui-dist.tar.gz\n", "f".repeat(64));

    std::thread::scope(|s| {
        let cases = [
            (
                "ok",
                merged_sums.as_str(),
                true,
                "merged manifest web verification failed",
            ),
            ("missing", missing_web.as_str(), false, "missing web entry must fail"),
            ("tampered", tampered.as_str(), false, "hash mismatch must fail"),
        ];
        for (name, content, expect_ok, msg) in cases {
            let case_dir = dir.join(name);
            let pipeline = &pipeline;
            s.spawn(move || {
                fs::create_dir_all(&case_dir).expect("case dir");
                fs::write(case_dir.join("drover-ui-dist.tar.gz"), web_bytes).expect("write web tarball");
                fs::write(case_dir.join("SHA256SUMS"), content).expect("write SHA256SUMS");
                let out = Command::new("/bin/sh")
                    .args(["-c", pipeline])
                    .current_dir(&case_dir)
                    .output()
                    .expect("run documented check");
                assert_eq!(
                    out.status.success(),
                    expect_ok,
                    "{msg}: {}",
                    String::from_utf8_lossy(&out.stderr)
                );
            });
        }
    });

    drop(fs::remove_dir_all(&dir));
}
