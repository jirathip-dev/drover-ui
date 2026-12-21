//! Zed-style pure-Rust in-app updater (zero Sparkle / Objective-C dependencies).
//!
//! Checks GitHub Releases (`jirathip-dev/drover-ui`), orders candidates using verified commit
//! ancestry / semver / build metadata so downgrades are rejected, verifies `SHA256SUMS`,
//! tar archive paths, and Developer ID code signatures + bundle identifier (failing closed),
//! swaps `Drover.app` via a recoverable transaction that retains the backup until relaunch
//! succeeds, and restores on failure.

use std::cmp::Ordering;
use std::fs;
use std::io::{self, BufWriter, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use drover_client::sha256_file;
#[cfg(test)]
use drover_client::sha256_hex;
use reqwest::header::{ACCEPT, USER_AGENT};
use serde::Deserialize;

#[cfg(all(target_os = "macos", feature = "gui"))]
pub(crate) use crate::model::updater_swap::acknowledge_startup_if_pending;
#[cfg(any(test, all(target_os = "macos", feature = "gui")))]
pub(crate) use crate::model::updater_swap::recover_interrupted_swaps;
pub(crate) use crate::model::updater_swap::{
    DEFAULT_STARTUP_ACK_POLL, DEFAULT_STARTUP_ACK_TIMEOUT, InstallPaths, PendingAppSwap, UpdateLock,
    generate_ack_token, next_tx_id, recover_interrupted_swaps_locked,
};
#[cfg(test)]
pub(crate) use crate::model::updater_swap::{
    SwapState, SwapTransactionRecord, acknowledge_pending_update, probe_effective_uid,
};
#[cfg(target_os = "macos")]
use crate::model::updater_swap::{UPDATE_ACK_TOKEN_ENV, UPDATE_TX_ID_ENV};

/// Default GitHub REST API base URL.
pub(crate) const DEFAULT_GITHUB_API_BASE: &str = "https://api.github.com";

/// Default upstream GitHub repository hosting Drover desktop releases.
pub(crate) const DEFAULT_GITHUB_REPO: &str = "jirathip-dev/drover-ui";

/// Expected macOS `.app` bundle directory name inside the release tarball.
pub(crate) const APP_BUNDLE_NAME: &str = "Drover.app";

/// Expected executable name inside `Drover.app/Contents/MacOS/`.
pub(crate) const APP_EXECUTABLE_NAME: &str = "drover-desktop";

/// Expected macOS bundle identifier for signed `Drover.app` releases.
pub(crate) const EXPECTED_BUNDLE_IDENTIFIER: &str = "com.jirathip.drover.desktop";

/// Release asset holding SHA-256 checksums for all artifacts.
pub(crate) const SHA256SUMS_ASSET: &str = "SHA256SUMS";

/// Environment variable that disables the silent startup update check.
pub(crate) const NO_UPDATE_CHECK_ENV: &str = "DROVER_NO_UPDATE_CHECK";

const MIN_SHA_PREFIX: usize = 7;
const TEAM_ID_LEN: usize = 10;
const RELEASES_PAGE_SIZE: usize = 30;
const MAX_RELEASE_PAGES: usize = 5;
const MAX_COMPARE_CHECKS: usize = 5;
const CHECK_TIMEOUT: Duration = Duration::from_secs(15);
const DOWNLOAD_CONNECT_TIMEOUT: Duration = Duration::from_secs(20);
const DOWNLOAD_READ_TIMEOUT: Duration = Duration::from_secs(60);

/// Compile-time identity of the running `drover-desktop` binary.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct BuildInfo {
    /// Crate semver from `Cargo.toml` (e.g. `"0.1.0"`).
    pub version: String,
    /// Full or short git commit SHA injected via `DROVER_BUILD_SHA` in release builds.
    pub commit_sha: Option<String>,
    /// Release tag injected via `DROVER_BUILD_TAG` in release builds (e.g. `"build-abc1234"` or `"v0.1.0"`).
    pub build_tag: Option<String>,
    /// Commit Unix timestamp injected via `DROVER_BUILD_COMMIT_TIMESTAMP` in release builds.
    pub commit_timestamp: Option<i64>,
}

impl BuildInfo {
    /// Reads build identity from compile-time Cargo and release environment variables.
    #[must_use]
    pub(crate) fn current() -> Self {
        let commit_sha = option_env!("DROVER_BUILD_SHA")
            .map(str::trim)
            .filter(|s| is_hex_sha(s))
            .map(str::to_ascii_lowercase);
        let build_tag = option_env!("DROVER_BUILD_TAG")
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned);
        let commit_timestamp = option_env!("DROVER_BUILD_COMMIT_TIMESTAMP")
            .map(str::trim)
            .and_then(|s| s.parse::<i64>().ok());
        Self {
            version: env!("CARGO_PKG_VERSION").to_owned(),
            commit_sha,
            build_tag,
            commit_timestamp,
        }
    }

    /// Short human-readable build stamp (e.g. `"0.1.0 (abc1234)"` or `"0.1.0 (dev)"`).
    #[must_use]
    pub(crate) fn display_version(&self) -> String {
        let stamp = self
            .commit_sha
            .as_deref()
            .map_or("dev", |sha| sha.get(..MIN_SHA_PREFIX).unwrap_or(sha));
        format!("{} ({stamp})", self.version)
    }
}

/// Parsed semantic version (`major.minor.patch` with optional pre-release suffix).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SemVer {
    pub major: u64,
    pub minor: u64,
    pub patch: u64,
    pub pre: Option<String>,
}

impl Ord for SemVer {
    fn cmp(&self, other: &Self) -> Ordering {
        self.major
            .cmp(&other.major)
            .then_with(|| self.minor.cmp(&other.minor))
            .then_with(|| self.patch.cmp(&other.patch))
            .then_with(|| match (&self.pre, &other.pre) {
                (None, None) => Ordering::Equal,
                (None, Some(_)) => Ordering::Greater,
                (Some(_), None) => Ordering::Less,
                (Some(a), Some(b)) => a.cmp(b),
            })
    }
}

impl PartialOrd for SemVer {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// Parses a `vX.Y.Z` or `X.Y.Z` tag (optionally with `-prerelease` and `+build` metadata).
#[must_use]
pub(crate) fn parse_semver(raw: &str) -> Option<SemVer> {
    let trimmed = raw.trim();
    let without_v = trimmed.strip_prefix('v').unwrap_or(trimmed);
    let without_build = without_v.split_once('+').map_or(without_v, |(a, _)| a);
    let (core, pre) = match without_build.split_once('-') {
        Some((c, p)) if !p.is_empty() => (c, Some(p.to_owned())),
        Some(_) => return None,
        None => (without_build, None),
    };
    let mut parts = core.split('.');
    let major = parts.next()?.parse::<u64>().ok()?;
    let minor = parts.next()?.parse::<u64>().ok()?;
    let patch = parts.next()?.parse::<u64>().ok()?;
    if parts.next().is_some() {
        return None;
    }
    Some(SemVer {
        major,
        minor,
        patch,
        pre,
    })
}

/// Returns `true` if `s` is a valid git hex SHA prefix of at least 7 characters (up to 40).
#[must_use]
pub(crate) fn is_hex_sha(s: &str) -> bool {
    (MIN_SHA_PREFIX..=40).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Extracts `<sha>` from a `build-<sha>` release tag (ignoring staging prerelease tags).
#[must_use]
pub(crate) fn extract_build_sha(tag: &str) -> Option<&str> {
    tag.strip_prefix("build-").filter(|s| is_hex_sha(s))
}

/// Returns `true` when two git commit SHAs share the same lowercase prefix (at least 7 hex chars).
#[must_use]
pub(crate) fn shas_match(a: &str, b: &str) -> bool {
    let a = a.trim();
    let b = b.trim();
    if !is_hex_sha(a) || !is_hex_sha(b) {
        return false;
    }
    let prefix_len = a.len().min(b.len());
    match (a.get(..prefix_len), b.get(..prefix_len)) {
        (Some(pa), Some(pb)) => pa.eq_ignore_ascii_case(pb),
        _ => false,
    }
}

/// Git commit ancestry relation from comparing `current` (base) to `candidate` (head).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CommitRelation {
    /// Candidate is strictly ahead of current (`ahead_by > 0`, `behind_by == 0`).
    Ahead,
    /// Candidate is the exact same commit (`identical`).
    Identical,
    /// Candidate is strictly behind current (`behind` — would be a downgrade).
    Behind,
    /// Candidate and current diverged (neither is an ancestor of the other).
    Diverged,
}

/// Parses GitHub Compare API fields into a verified [`CommitRelation`].
#[must_use]
pub(crate) fn parse_commit_relation(status: &str, ahead_by: u64, behind_by: u64) -> Option<CommitRelation> {
    match status {
        "ahead" if ahead_by > 0 && behind_by == 0 => Some(CommitRelation::Ahead),
        "identical" if ahead_by == 0 && behind_by == 0 => Some(CommitRelation::Identical),
        "behind" if behind_by > 0 && ahead_by == 0 => Some(CommitRelation::Behind),
        "diverged" => Some(CommitRelation::Diverged),
        _ => None,
    }
}

/// Result of comparing the running build against a GitHub Release.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum UpdateComparison {
    UpToDate,
    UpdateAvailable,
}

fn is_exact_build_match(current: &BuildInfo, tag: &str, release_commitish: Option<&str>) -> bool {
    if current.build_tag.as_deref() == Some(tag) {
        return true;
    }
    let release_sha = extract_build_sha(tag).or_else(|| release_commitish.map(str::trim).filter(|s| is_hex_sha(s)));
    matches!(
        (current.commit_sha.as_deref(), release_sha),
        (Some(cur_sha), Some(rel_sha)) if shas_match(cur_sha, rel_sha)
    )
}

const fn decide_release_comparison(
    commit_relation: Option<CommitRelation>,
    semver_cmp: Option<Ordering>,
    cur_ts: Option<i64>,
    cand_ts: Option<i64>,
) -> UpdateComparison {
    if let Some(relation) = commit_relation {
        return match relation {
            CommitRelation::Identical | CommitRelation::Behind => UpdateComparison::UpToDate,
            CommitRelation::Ahead => {
                if matches!(semver_cmp, Some(Ordering::Less)) {
                    UpdateComparison::UpToDate
                } else {
                    UpdateComparison::UpdateAvailable
                }
            }
            CommitRelation::Diverged => {
                if matches!(semver_cmp, Some(Ordering::Greater)) {
                    UpdateComparison::UpdateAvailable
                } else {
                    UpdateComparison::UpToDate
                }
            }
        };
    }

    if let Some(ord) = semver_cmp {
        return match ord {
            Ordering::Greater => UpdateComparison::UpdateAvailable,
            Ordering::Less | Ordering::Equal => UpdateComparison::UpToDate,
        };
    }

    if let (Some(cur_ts), Some(cand_ts)) = (cur_ts, cand_ts) {
        return if cand_ts > cur_ts {
            UpdateComparison::UpdateAvailable
        } else {
            UpdateComparison::UpToDate
        };
    }

    UpdateComparison::UpToDate
}

/// Compares the running [`BuildInfo`] against a candidate GitHub Release using verified
/// commit ancestry, semver ordering, or commit timestamp metadata.
///
/// Fails safe to [`UpdateComparison::UpToDate`] whenever strict forward ordering cannot be
/// proven so older or diverged builds are never offered as downgrades.
#[must_use]
pub(crate) fn compare_release(
    current: &BuildInfo,
    release_tag: &str,
    release_commitish: Option<&str>,
    commit_relation: Option<CommitRelation>,
    candidate_commit_timestamp: Option<i64>,
) -> UpdateComparison {
    let tag = release_tag.trim();
    if is_exact_build_match(current, tag, release_commitish) {
        return UpdateComparison::UpToDate;
    }

    let cur_ver = current
        .build_tag
        .as_deref()
        .and_then(parse_semver)
        .or_else(|| parse_semver(&current.version));
    let rel_ver = parse_semver(tag);
    let semver_cmp = rel_ver.as_ref().and_then(|rv| cur_ver.as_ref().map(|cv| rv.cmp(cv)));

    decide_release_comparison(
        commit_relation,
        semver_cmp,
        current.commit_timestamp,
        candidate_commit_timestamp,
    )
}

/// Expected macOS `.app.tar.gz` asset filename for `tag`.
#[must_use]
pub(crate) fn macos_app_asset_name(tag: &str) -> String {
    format!("Drover-{tag}-aarch64.app.tar.gz")
}

/// One asset entry from the GitHub Releases API.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub(crate) struct ReleaseAsset {
    pub name: String,
    pub browser_download_url: String,
}

/// Minimal GitHub Release payload returned by `/repos/{owner}/{repo}/releases`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub(crate) struct GitHubRelease {
    pub tag_name: String,
    #[serde(default)]
    pub target_commitish: String,
    #[serde(default)]
    pub draft: bool,
    #[serde(default)]
    pub prerelease: bool,
    #[serde(default)]
    pub html_url: String,
    #[serde(default)]
    pub assets: Vec<ReleaseAsset>,
}

/// Metadata for a downloadable macOS desktop update.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct AvailableUpdate {
    pub tag: String,
    pub target_commitish: Option<String>,
    pub asset_name: String,
    pub asset_url: String,
    pub sums_url: String,
    pub html_url: String,
}

/// Extracts all non-draft, non-prerelease GitHub Releases that include both
/// `Drover-<tag>-aarch64.app.tar.gz` and `SHA256SUMS`.
#[must_use]
pub(crate) fn collect_desktop_releases(releases: &[GitHubRelease]) -> Vec<AvailableUpdate> {
    releases
        .iter()
        .filter(|rel| !rel.draft && !rel.prerelease)
        .filter_map(|rel| {
            let asset_name = macos_app_asset_name(&rel.tag_name);
            let asset = rel.assets.iter().find(|a| a.name == asset_name)?;
            let sums = rel.assets.iter().find(|a| a.name == SHA256SUMS_ASSET)?;
            let commitish = (!rel.target_commitish.trim().is_empty()).then(|| rel.target_commitish.trim().to_owned());
            Some(AvailableUpdate {
                tag: rel.tag_name.clone(),
                target_commitish: commitish,
                asset_name,
                asset_url: asset.browser_download_url.clone(),
                sums_url: sums.browser_download_url.clone(),
                html_url: rel.html_url.clone(),
            })
        })
        .collect()
}

/// Selects the first non-draft, non-prerelease GitHub Release that includes both
/// `Drover-<tag>-aarch64.app.tar.gz` and `SHA256SUMS`.
#[cfg(test)]
#[must_use]
pub(crate) fn select_latest_desktop_release(releases: &[GitHubRelease]) -> Option<AvailableUpdate> {
    collect_desktop_releases(releases).into_iter().next()
}

/// Parses `SHA256SUMS` lines (`<64-hex>  <name>` or `<64-hex> *<name>`) into `(hex_lower, name)`.
#[must_use]
pub(crate) fn parse_sha256sums(text: &str) -> Vec<(String, String)> {
    text.lines()
        .filter_map(|line| {
            let (hex, rest) = line.trim().split_once(char::is_whitespace)?;
            let name = rest.trim_start().trim_start_matches('*');
            let name = name.strip_prefix("./").unwrap_or(name);
            let valid_hex = hex.len() == 64 && hex.bytes().all(|b| b.is_ascii_hexdigit());
            (valid_hex && !name.is_empty()).then(|| (hex.to_ascii_lowercase(), name.to_owned()))
        })
        .collect()
}

fn expected_sha256(sums_text: &str, asset_name: &str) -> Result<String, String> {
    let normalized = asset_name.strip_prefix("./").unwrap_or(asset_name);
    parse_sha256sums(sums_text)
        .into_iter()
        .find_map(|(hex, name)| (name == normalized).then_some(hex))
        .ok_or_else(|| format!("{SHA256SUMS_ASSET} has no entry for {normalized}"))
}

/// Verifies in-memory `data` against `asset_name`'s digest in `SHA256SUMS`.
#[cfg(test)]
pub(crate) fn verify_sha256sums_bytes(sums_text: &str, asset_name: &str, data: &[u8]) -> Result<(), String> {
    let expected = expected_sha256(sums_text, asset_name)?;
    let actual = sha256_hex(data);
    if actual != expected {
        return Err(format!(
            "{asset_name}: SHA-256 mismatch (expected {expected}, got {actual})"
        ));
    }
    Ok(())
}

/// Verifies a downloaded file at `path` against `asset_name`'s digest in `SHA256SUMS`.
pub(crate) fn verify_sha256sums_file(sums_text: &str, asset_name: &str, path: &Path) -> Result<(), String> {
    let expected = expected_sha256(sums_text, asset_name)?;
    let actual = sha256_file(path)?;
    if actual != expected {
        return Err(format!(
            "{asset_name}: SHA-256 mismatch (expected {expected}, got {actual})"
        ));
    }
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TarEntryRejection {
    Absolute,
    OutsideBundle,
    UnsafeComponent,
}

fn has_parent_dir_segment(rest: &[u8]) -> bool {
    let mut seg_len = 0usize;
    let mut all_dots = true;
    for &b in rest {
        if b == b'/' {
            if seg_len == 2 && all_dots {
                return true;
            }
            seg_len = 0;
            all_dots = true;
        } else {
            seg_len = seg_len.saturating_add(1);
            all_dots &= b == b'.';
        }
    }
    seg_len == 2 && all_dots
}

fn validate_tar_entry_bytes(entry: &[u8]) -> Result<bool, TarEntryRejection> {
    if entry.is_empty() {
        return Ok(false);
    }
    let cleaned = entry.strip_prefix(b"./").unwrap_or(entry);
    if cleaned.is_empty() || cleaned == b"." {
        return Ok(false);
    }
    if cleaned.starts_with(b"/") {
        return Err(TarEntryRejection::Absolute);
    }
    let Some(rest) = cleaned.strip_prefix(APP_BUNDLE_NAME.as_bytes()) else {
        return Err(TarEntryRejection::OutsideBundle);
    };
    if rest.first().is_some_and(|&b| b != b'/') {
        return Err(TarEntryRejection::OutsideBundle);
    }
    if has_parent_dir_segment(rest) {
        return Err(TarEntryRejection::UnsafeComponent);
    }
    Ok(true)
}

/// Validates every entry listed by `tar -tzf` to prevent path traversal or stray files outside `Drover.app`.
pub(crate) fn validate_tar_entries(listing: &str) -> Result<(), String> {
    let mut count = 0usize;
    for raw in listing.lines() {
        let entry = raw.trim();
        match validate_tar_entry_bytes(entry.as_bytes()) {
            Ok(false) => {}
            Ok(true) => count += 1,
            Err(TarEntryRejection::Absolute) => {
                return Err(format!("refusing absolute tar entry: {entry}"));
            }
            Err(TarEntryRejection::OutsideBundle) => {
                return Err(format!("refusing tar entry outside {APP_BUNDLE_NAME}: {entry}"));
            }
            Err(TarEntryRejection::UnsafeComponent) => {
                return Err(format!("refusing unsafe tar path component in: {entry}"));
            }
        }
    }
    if count == 0 {
        return Err("update archive is empty".to_owned());
    }
    Ok(())
}

/// Resolves the enclosing `*.app` bundle path when `exe_path` is `.../Drover.app/Contents/MacOS/<bin>`.
#[must_use]
pub(crate) fn current_app_bundle_path(exe_path: &Path) -> Option<PathBuf> {
    let macos_dir = exe_path.parent()?;
    if macos_dir.file_name()? != "MacOS" {
        return None;
    }
    let contents_dir = macos_dir.parent()?;
    if contents_dir.file_name()? != "Contents" {
        return None;
    }
    let app_dir = contents_dir.parent()?;
    let is_app = app_dir.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("app"));
    is_app.then(|| app_dir.to_path_buf())
}

/// Resolves the enclosing `.app` bundle path for the currently running executable, if any.
#[must_use]
pub(crate) fn running_app_bundle_path() -> Option<PathBuf> {
    std::env::current_exe()
        .ok()
        .and_then(|exe| exe.canonicalize().ok().or(Some(exe)))
        .and_then(|exe| current_app_bundle_path(&exe))
}

/// Returns `true` when the silent startup update check should run:
/// not disabled via `DROVER_NO_UPDATE_CHECK`, built with a release commit SHA,
/// and running from inside a macOS `.app` bundle.
#[must_use]
pub(crate) fn should_run_startup_update_check(
    current: &BuildInfo,
    app_bundle: Option<&Path>,
    disabled_by_env: bool,
) -> bool {
    !disabled_by_env && current.commit_sha.is_some() && app_bundle.is_some()
}

/// Progress sub-step while downloading and installing an update.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum InstallStage {
    Downloading,
    Verifying,
    Extracting,
    Swapping,
    Relaunching,
}

impl InstallStage {
    /// Concise status label for Settings / header UI.
    #[must_use]
    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::Downloading => "downloading…",
            Self::Verifying => "verifying sha256…",
            Self::Extracting => "extracting…",
            Self::Swapping => "installing…",
            Self::Relaunching => "relaunching…",
        }
    }
}

/// Reactive UI state for the in-app updater.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) enum UpdateState {
    #[default]
    Idle,
    Checking,
    UpToDate {
        latest_tag: Option<String>,
    },
    Available(AvailableUpdate),
    Installing {
        tag: String,
        stage: InstallStage,
    },
    Restarting {
        tag: String,
    },
    Error(String),
}

impl UpdateState {
    /// Synchronously enters [`Self::Checking`] unless a check or install is already running.
    pub(crate) fn begin_check(&mut self) -> bool {
        if matches!(self, Self::Checking | Self::Installing { .. } | Self::Restarting { .. }) {
            return false;
        }
        *self = Self::Checking;
        true
    }

    /// Synchronously enters [`Self::Installing`] to prevent double-click races before
    /// the background task emits its first progress event.
    pub(crate) fn begin_install(&mut self, tag: &str) -> bool {
        if matches!(self, Self::Installing { .. } | Self::Restarting { .. }) {
            return false;
        }
        *self = Self::Installing {
            tag: tag.to_owned(),
            stage: InstallStage::Downloading,
        };
        true
    }

    /// Applies an async backend state transition without letting an older background check
    /// clobber an active install, relaunch, or non-idle manual check result.
    pub(crate) fn apply_backend_state(&mut self, next: Self) -> bool {
        let active_install = matches!(self, Self::Installing { .. } | Self::Restarting { .. });
        let from_check = matches!(
            next,
            Self::Idle | Self::Checking | Self::UpToDate { .. } | Self::Available(_)
        );
        if active_install && from_check {
            return false;
        }
        if matches!(next, Self::Idle) && !matches!(self, Self::Idle) {
            return false;
        }
        *self = next;
        true
    }
}

/// Configuration for checking updates against GitHub Releases (overridable in tests).
#[derive(Debug, Clone)]
pub(crate) struct UpdaterConfig {
    pub api_base: String,
    pub repo: String,
    pub current: BuildInfo,
}

impl UpdaterConfig {
    /// Production config targeting `jirathip-dev/drover-ui` on `api.github.com`.
    #[must_use]
    pub(crate) fn production() -> Self {
        Self {
            api_base: DEFAULT_GITHUB_API_BASE.to_owned(),
            repo: DEFAULT_GITHUB_REPO.to_owned(),
            current: BuildInfo::current(),
        }
    }
}

/// Result of a single update check against GitHub Releases.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum CheckOutcome {
    UpToDate { latest_tag: Option<String> },
    Available(AvailableUpdate),
}

/// Maps a completed update check result into a UI state update.
///
/// Silent startup checks only emit [`UpdateState::Available`]; up-to-date and network-error
/// outcomes return `None` so they stay quiet and cannot clobber a concurrent or completed
/// manual check.
#[must_use]
pub(crate) fn map_check_outcome(outcome: Result<CheckOutcome, String>, silent: bool) -> Option<UpdateState> {
    match outcome {
        Ok(CheckOutcome::UpToDate { latest_tag }) => (!silent).then_some(UpdateState::UpToDate { latest_tag }),
        Ok(CheckOutcome::Available(update)) => Some(UpdateState::Available(update)),
        Err(msg) => (!silent).then_some(UpdateState::Error(msg)),
    }
}

fn http_client_builder() -> reqwest::ClientBuilder {
    let ua = format!("drover-desktop/{}", env!("CARGO_PKG_VERSION"));
    reqwest::Client::builder().user_agent(ua)
}

fn build_check_client() -> Result<reqwest::Client, String> {
    http_client_builder()
        .timeout(CHECK_TIMEOUT)
        .build()
        .map_err(|e| format!("http client init failed: {e}"))
}

fn build_download_client() -> Result<reqwest::Client, String> {
    http_client_builder()
        .connect_timeout(DOWNLOAD_CONNECT_TIMEOUT)
        .read_timeout(DOWNLOAD_READ_TIMEOUT)
        .build()
        .map_err(|e| format!("http client init failed: {e}"))
}

fn has_next_page_link(headers: &reqwest::header::HeaderMap) -> bool {
    headers
        .get_all(reqwest::header::LINK)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|link| link.split(','))
        .any(|part| part.split(';').skip(1).any(|param| param.trim() == r#"rel="next""#))
}

#[derive(Debug, Deserialize)]
struct GitHubCompareResponse {
    status: String,
    #[serde(default)]
    ahead_by: u64,
    #[serde(default)]
    behind_by: u64,
}

fn is_safe_git_ref_bytes(bytes: &[u8]) -> bool {
    bytes.len() <= 128
        && bytes.first().is_some_and(|&b| b != b'-')
        && !bytes.windows(2).any(|w| w == b"..")
        && !bytes
            .iter()
            .any(|&b| b.is_ascii_whitespace() || b.is_ascii_control() || matches!(b, b'/' | b'\\' | b'?' | b'#' | b'%'))
}

fn is_safe_git_ref(raw: &str) -> bool {
    is_safe_git_ref_bytes(raw.as_bytes())
}

fn candidate_compare_ref(candidate: &AvailableUpdate) -> &str {
    candidate
        .target_commitish
        .as_deref()
        .filter(|s| is_hex_sha(s))
        .or_else(|| extract_build_sha(&candidate.tag))
        .unwrap_or(candidate.tag.as_str())
}

async fn fetch_commit_relation(
    client: &reqwest::Client,
    base: &str,
    repo: &str,
    ua: &str,
    current_sha: &str,
    candidate: &AvailableUpdate,
) -> Result<Option<CommitRelation>, String> {
    let head_ref = candidate_compare_ref(candidate);
    if !is_safe_git_ref(current_sha) || !is_safe_git_ref(head_ref) {
        return Ok(None);
    }
    let url = format!("{base}/repos/{repo}/compare/{current_sha}...{head_ref}");
    let resp = client
        .get(&url)
        .header(ACCEPT, "application/vnd.github+json")
        .header(USER_AGENT, ua)
        .send()
        .await
        .map_err(|e| format!("comparing release commit ancestry failed: {e}"))?;
    let status = resp.status();
    if status == reqwest::StatusCode::NOT_FOUND {
        return Ok(None);
    }
    if !status.is_success() {
        return Err(format!("GitHub Compare API returned HTTP {status}"));
    }
    let bytes = resp
        .bytes()
        .await
        .map_err(|e| format!("reading compare response: {e}"))?;
    let parsed: GitHubCompareResponse =
        serde_json::from_slice(&bytes).map_err(|e| format!("parsing compare JSON: {e}"))?;
    Ok(parse_commit_relation(&parsed.status, parsed.ahead_by, parsed.behind_by))
}

async fn fetch_release_page(
    client: &reqwest::Client,
    base: &str,
    repo: &str,
    ua: &str,
    page: usize,
) -> Result<(Vec<GitHubRelease>, bool), String> {
    let url = format!("{base}/repos/{repo}/releases?per_page={RELEASES_PAGE_SIZE}&page={page}");
    let resp = client
        .get(&url)
        .header(ACCEPT, "application/vnd.github+json")
        .header(USER_AGENT, ua)
        .send()
        .await
        .map_err(|e| format!("release check failed: {e}"))?;
    let status = resp.status();
    if !status.is_success() {
        return Err(format!("GitHub Releases returned HTTP {status}"));
    }
    let has_next = has_next_page_link(resp.headers());
    let bytes = resp
        .bytes()
        .await
        .map_err(|e| format!("reading releases response: {e}"))?;
    let releases: Vec<GitHubRelease> =
        serde_json::from_slice(&bytes).map_err(|e| format!("parsing releases JSON: {e}"))?;
    Ok((releases, has_next))
}

/// Queries GitHub Releases (paging until a verified newer macOS desktop release is found)
/// and compares candidates against `cfg.current` using commit ancestry and semver ordering.
pub(crate) async fn check_for_update(cfg: &UpdaterConfig) -> Result<CheckOutcome, String> {
    let client = build_check_client()?;
    let base = cfg.api_base.trim_end_matches('/');
    let ua = format!("drover-desktop/{}", cfg.current.version);
    let mut first_tag: Option<String> = None;
    let mut compared_count = 0usize;

    'pages: for page in 1..=MAX_RELEASE_PAGES {
        let (releases, has_next) = fetch_release_page(&client, base, &cfg.repo, &ua, page).await?;
        for candidate in collect_desktop_releases(&releases) {
            if first_tag.is_none() {
                first_tag = Some(candidate.tag.clone());
            }
            if is_exact_build_match(&cfg.current, &candidate.tag, candidate.target_commitish.as_deref()) {
                break 'pages;
            }
            if compared_count >= MAX_COMPARE_CHECKS {
                break 'pages;
            }
            compared_count += 1;
            let relation = match cfg.current.commit_sha.as_deref() {
                Some(cur_sha) => fetch_commit_relation(&client, base, &cfg.repo, &ua, cur_sha, &candidate).await?,
                None => None,
            };
            if compare_release(
                &cfg.current,
                &candidate.tag,
                candidate.target_commitish.as_deref(),
                relation,
                None,
            ) == UpdateComparison::UpdateAvailable
            {
                return Ok(CheckOutcome::Available(candidate));
            }
        }
        if releases.is_empty() || (!has_next && releases.len() < RELEASES_PAGE_SIZE) {
            break;
        }
    }

    Ok(CheckOutcome::UpToDate { latest_tag: first_tag })
}

async fn send_download(client: &reqwest::Client, url: &str, label: &str) -> Result<reqwest::Response, String> {
    let resp = client
        .get(url)
        .send()
        .await
        .map_err(|e| format!("downloading {label}: {e}"))?;
    let status = resp.status();
    if !status.is_success() {
        return Err(format!("downloading {label} failed: HTTP {status}"));
    }
    Ok(resp)
}

async fn download_bytes(client: &reqwest::Client, url: &str, label: &str) -> Result<Vec<u8>, String> {
    let resp = send_download(client, url, label).await?;
    resp.bytes()
        .await
        .map(|b| b.to_vec())
        .map_err(|e| format!("reading {label}: {e}"))
}

async fn download_to_file(client: &reqwest::Client, url: &str, label: &str, dest: &Path) -> Result<(), String> {
    let mut resp = send_download(client, url, label).await?;
    let file = fs::File::create(dest).map_err(|e| format!("creating {}: {e}", dest.display()))?;
    let mut writer = BufWriter::new(file);
    while let Some(chunk) = resp.chunk().await.map_err(|e| format!("reading {label}: {e}"))? {
        writer
            .write_all(&chunk)
            .map_err(|e| format!("writing {}: {e}", dest.display()))?;
    }
    writer
        .flush()
        .map_err(|e| format!("flushing {}: {e}", dest.display()))?;
    Ok(())
}

/// Parsed macOS `codesign -dvv` signature metadata.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct CodeSignInfo {
    pub identifier: Option<String>,
    pub team_id: Option<String>,
    pub authorities: Vec<String>,
    pub adhoc: bool,
}

/// Parses `codesign -dvv` stderr output into [`CodeSignInfo`].
#[must_use]
pub(crate) fn parse_codesign_info(codesign_output: &str) -> CodeSignInfo {
    let mut info = CodeSignInfo::default();
    for raw in codesign_output.lines() {
        let line = raw.trim();
        if let Some(val) = line.strip_prefix("Identifier=") {
            let v = val.trim();
            if !v.is_empty() {
                info.identifier = Some(v.to_owned());
            }
        } else if let Some(val) = line.strip_prefix("TeamIdentifier=") {
            let v = val.trim();
            if !v.is_empty() && !v.eq_ignore_ascii_case("not set") {
                info.team_id = Some(v.to_owned());
            }
        } else if let Some(val) = line.strip_prefix("Authority=") {
            let v = val.trim();
            if !v.is_empty() {
                info.authorities.push(v.to_owned());
            }
        } else if let Some(val) = line.strip_prefix("Signature=")
            && val.trim().eq_ignore_ascii_case("adhoc")
        {
            info.adhoc = true;
        }
    }
    info
}

/// Extracts a non-empty Apple `TeamIdentifier` from `codesign -dvv` output,
/// returning `None` for unsigned, ad-hoc, or `not set` bundles.
#[cfg(test)]
#[must_use]
pub(crate) fn parse_team_identifier(codesign_output: &str) -> Option<String> {
    parse_codesign_info(codesign_output).team_id
}

fn is_valid_team_id_bytes(bytes: &[u8]) -> bool {
    bytes.len() == TEAM_ID_LEN && bytes.iter().all(u8::is_ascii_alphanumeric)
}

/// Returns `true` when `team_id` is a valid 10-character Apple Team Identifier.
#[must_use]
pub(crate) fn is_valid_team_id(team_id: &str) -> bool {
    is_valid_team_id_bytes(team_id.as_bytes())
}

fn is_valid_bundle_id_bytes(bytes: &[u8]) -> bool {
    !bytes.is_empty()
        && bytes
            .iter()
            .all(|&b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'))
}

fn is_valid_bundle_id(bundle_id: &str) -> bool {
    is_valid_bundle_id_bytes(bundle_id.as_bytes())
}

fn is_developer_id_authority(leaf_authority: Option<&str>) -> bool {
    leaf_authority.is_some_and(|leaf| leaf.starts_with("Developer ID Application:"))
}

/// Builds a macOS `codesign --verify -R` designated requirement validating Apple anchor,
/// Developer ID Application certificate OIDs, exact bundle identifier, and exact Team ID.
pub(crate) fn developer_id_requirement(bundle_id: &str, team_id: &str) -> Result<String, String> {
    if !is_valid_bundle_id(bundle_id) {
        return Err(format!("invalid expected bundle identifier: {bundle_id}"));
    }
    if !is_valid_team_id(team_id) {
        return Err(format!("invalid Apple TeamIdentifier: {team_id}"));
    }
    Ok(format!(
        r#"=identifier "{bundle_id}" and anchor apple generic and certificate 1[field.1.2.840.113635.100.6.2.6] /* exists */ and certificate leaf[field.1.2.840.113635.100.6.1.13] /* exists */ and certificate leaf[subject.OU] = "{team_id}""#
    ))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CodeSignRejection<'a> {
    Adhoc,
    MissingIdentifier,
    IdentifierMismatch(&'a str),
    NotDeveloperId,
    MissingTeamId,
    InvalidTeamId(&'a str),
}

fn classify_developer_id_fields<'a>(
    adhoc: bool,
    identifier: Option<&'a str>,
    leaf_authority: Option<&'a str>,
    team_id: Option<&'a str>,
    expected_bundle_id: &str,
) -> Result<&'a str, CodeSignRejection<'a>> {
    if adhoc {
        return Err(CodeSignRejection::Adhoc);
    }
    let identifier = identifier.ok_or(CodeSignRejection::MissingIdentifier)?;
    if identifier != expected_bundle_id {
        return Err(CodeSignRejection::IdentifierMismatch(identifier));
    }
    if !is_developer_id_authority(leaf_authority) {
        return Err(CodeSignRejection::NotDeveloperId);
    }
    let team_id = team_id.ok_or(CodeSignRejection::MissingTeamId)?;
    if !is_valid_team_id(team_id) {
        return Err(CodeSignRejection::InvalidTeamId(team_id));
    }
    Ok(team_id)
}

fn validate_developer_id_info(info: &CodeSignInfo, label: &str, expected_bundle_id: &str) -> Result<String, String> {
    classify_developer_id_fields(
        info.adhoc,
        info.identifier.as_deref(),
        info.authorities.first().map(String::as_str),
        info.team_id.as_deref(),
        expected_bundle_id,
    )
    .map(str::to_owned)
    .map_err(|reason| match reason {
        CodeSignRejection::Adhoc => {
            format!("{label} uses an ad-hoc signature instead of Developer ID Application")
        }
        CodeSignRejection::MissingIdentifier => format!("{label} is missing a signed bundle Identifier"),
        CodeSignRejection::IdentifierMismatch(identifier) => {
            format!("{label} bundle Identifier mismatch (expected {expected_bundle_id}, got {identifier})")
        }
        CodeSignRejection::NotDeveloperId => {
            format!("{label} is not signed with a Developer ID Application identity")
        }
        CodeSignRejection::MissingTeamId => format!("{label} is missing a Developer ID TeamIdentifier"),
        CodeSignRejection::InvalidTeamId(team_id) => format!("{label} has invalid TeamIdentifier: {team_id}"),
    })
}

/// Verifies `live_app` and `staged_app` signatures using injected `codesign` inspection and
/// verification hooks. Always fails closed on any error or missing Developer ID / bundle ID.
pub(crate) fn verify_staged_code_signature_with<Inspect, Verify>(
    live_app: &Path,
    staged_app: &Path,
    expected_bundle_id: &str,
    pinned_team_id: Option<&str>,
    inspect_fn: Inspect,
    verify_fn: Verify,
) -> Result<(), String>
where
    Inspect: Fn(&Path) -> Result<CodeSignInfo, String>,
    Verify: Fn(&Path, &str) -> Result<(), String>,
{
    let live_info =
        inspect_fn(live_app).map_err(|e| format!("inspecting running {APP_BUNDLE_NAME} signature failed: {e}"))?;
    let expected_team =
        validate_developer_id_info(&live_info, &format!("running {APP_BUNDLE_NAME}"), expected_bundle_id)?;
    if let Some(pin) = pinned_team_id
        && expected_team != pin
    {
        return Err(format!(
            "running {APP_BUNDLE_NAME} TeamIdentifier mismatch (expected {pin}, got {expected_team})"
        ));
    }

    let requirement = developer_id_requirement(expected_bundle_id, &expected_team)?;
    verify_fn(staged_app, &requirement)?;

    let staged_info =
        inspect_fn(staged_app).map_err(|e| format!("inspecting downloaded {APP_BUNDLE_NAME} signature failed: {e}"))?;
    let staged_team = validate_developer_id_info(
        &staged_info,
        &format!("downloaded {APP_BUNDLE_NAME}"),
        expected_bundle_id,
    )?;
    if staged_team != expected_team {
        return Err(format!(
            "downloaded {APP_BUNDLE_NAME} TeamIdentifier mismatch (expected {expected_team}, got {staged_team})"
        ));
    }
    Ok(())
}

#[cfg(target_os = "macos")]
fn expected_bundle_identifier() -> &'static str {
    option_env!("DROVER_EXPECTED_BUNDLE_ID")
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(EXPECTED_BUNDLE_IDENTIFIER)
}

#[cfg(target_os = "macos")]
fn compiled_expected_team_id() -> Option<&'static str> {
    option_env!("DROVER_EXPECTED_TEAM_ID")
        .map(str::trim)
        .filter(|s| is_valid_team_id(s))
}

#[cfg(target_os = "macos")]
fn inspect_codesign(app_path: &Path) -> Result<CodeSignInfo, String> {
    let out = Command::new("/usr/bin/codesign")
        .arg("-dvv")
        .arg(app_path)
        .output()
        .map_err(|e| format!("running codesign -dvv: {e}"))?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        return Err(format!("codesign -dvv exited with {}: {}", out.status, stderr.trim()));
    }
    // `codesign -dvv` writes signature metadata to stderr.
    Ok(parse_codesign_info(&String::from_utf8_lossy(&out.stderr)))
}

#[cfg(target_os = "macos")]
fn run_codesign_verify(staged_app: &Path, requirement: &str) -> Result<(), String> {
    let verify = Command::new("/usr/bin/codesign")
        .args(["--verify", "--deep", "--strict", "-R", requirement])
        .arg(staged_app)
        .output()
        .map_err(|e| format!("running codesign --verify: {e}"))?;
    if !verify.status.success() {
        let stderr = String::from_utf8_lossy(&verify.stderr);
        return Err(format!(
            "downloaded {APP_BUNDLE_NAME} failed code signature verification: {}",
            stderr.trim()
        ));
    }
    Ok(())
}

#[cfg(target_os = "macos")]
fn verify_staged_code_signature(live_app: &Path, staged_app: &Path) -> Result<(), String> {
    verify_staged_code_signature_with(
        live_app,
        staged_app,
        expected_bundle_identifier(),
        compiled_expected_team_id(),
        inspect_codesign,
        run_codesign_verify,
    )
}

#[cfg(not(target_os = "macos"))]
fn verify_staged_code_signature(_live_app: &Path, _staged_app: &Path) -> Result<(), String> {
    Err("macOS Developer ID code signature verification is only supported on macOS".to_owned())
}

fn extract_verified_app(archive_path: &Path, stage_dir: &Path) -> Result<PathBuf, String> {
    let list_out = Command::new("tar")
        .arg("-tzf")
        .arg(archive_path)
        .output()
        .map_err(|e| format!("listing update archive: {e}"))?;
    if !list_out.status.success() {
        let stderr = String::from_utf8_lossy(&list_out.stderr);
        return Err(format!("invalid tar archive: {}", stderr.trim()));
    }
    let listing = String::from_utf8_lossy(&list_out.stdout);
    validate_tar_entries(&listing)?;

    let extract_out = Command::new("tar")
        .arg("-xzf")
        .arg(archive_path)
        .arg("-C")
        .arg(stage_dir)
        .output()
        .map_err(|e| format!("extracting update archive: {e}"))?;
    if !extract_out.status.success() {
        let stderr = String::from_utf8_lossy(&extract_out.stderr);
        return Err(format!("extracting archive failed: {}", stderr.trim()));
    }

    let staged_app = stage_dir.join(APP_BUNDLE_NAME);
    let info_plist = staged_app.join("Contents").join("Info.plist");
    let binary = staged_app.join("Contents").join("MacOS").join(APP_EXECUTABLE_NAME);
    if !info_plist.is_file() || !binary.is_file() {
        return Err(format!(
            "extracted {APP_BUNDLE_NAME} is missing Contents/Info.plist or Contents/MacOS/{APP_EXECUTABLE_NAME}"
        ));
    }
    Ok(staged_app)
}

/// Launches a fresh instance of `live_app` passing the single-use startup acknowledgement
/// transaction ID and token, and checks the launcher's exit status.
#[cfg(target_os = "macos")]
pub(crate) fn relaunch_app_bundle(live_app: &Path, tx_id: &str, ack_token: &str) -> Result<(), String> {
    let out = Command::new("/usr/bin/open")
        .arg("-n")
        .arg("--env")
        .arg(format!("{UPDATE_TX_ID_ENV}={tx_id}"))
        .arg("--env")
        .arg(format!("{UPDATE_ACK_TOKEN_ENV}={ack_token}"))
        .arg(live_app)
        .output()
        .map_err(|e| format!("relaunching {}: {e}", live_app.display()))?;
    check_launcher_output(live_app, &out)
}

/// Non-macOS stub so cross-platform Linux CI compiles cleanly.
#[cfg(not(target_os = "macos"))]
pub(crate) fn relaunch_app_bundle(_live_app: &Path, _tx_id: &str, _ack_token: &str) -> Result<(), String> {
    Err("relaunching .app bundles is only supported on macOS".to_owned())
}

/// Validates a launcher [`std::process::Output`], failing on non-zero exit status.
pub(crate) fn check_launcher_output(live_app: &Path, out: &std::process::Output) -> Result<(), String> {
    if out.status.success() {
        return Ok(());
    }
    let stderr = String::from_utf8_lossy(&out.stderr);
    let detail = stderr.trim();
    if detail.is_empty() {
        Err(format!(
            "relaunching {} failed with status {}",
            live_app.display(),
            out.status
        ))
    } else {
        Err(format!(
            "relaunching {} failed ({}): {detail}",
            live_app.display(),
            out.status
        ))
    }
}

/// Downloads `SHA256SUMS` + `.app.tar.gz`, verifies SHA-256 and Developer ID code signatures,
/// swaps `live_app` under a cross-process lock, relaunches and waits for replacement startup
/// acknowledgement before committing, and rolls back on launch or startup failure.
pub(crate) async fn install_and_relaunch_update(
    update: &AvailableUpdate,
    live_app: &Path,
    on_stage: impl Fn(InstallStage),
) -> Result<(), String> {
    install_and_relaunch_update_with(
        update,
        live_app,
        DEFAULT_STARTUP_ACK_TIMEOUT,
        DEFAULT_STARTUP_ACK_POLL,
        &on_stage,
        verify_staged_code_signature,
        |from, to| fs::rename(from, to),
        |app, tx_id, ack_token| {
            let app = app.to_path_buf();
            let tx_id = tx_id.to_owned();
            let ack_token = ack_token.to_owned();
            async move {
                tokio::task::spawn_blocking(move || relaunch_app_bundle(&app, &tx_id, &ack_token))
                    .await
                    .map_err(|e| format!("relaunch task failed: {e}"))?
            }
        },
    )
    .await
}

/// Injectable variant of [`install_and_relaunch_update`] for thorough unit & integration tests.
#[allow(
    clippy::too_many_arguments,
    reason = "testable entrypoint with injectable timeout, signature, rename, and relaunch hooks"
)]
pub(crate) async fn install_and_relaunch_update_with<VerifySig, Rename, Relaunch, RelaunchFut>(
    update: &AvailableUpdate,
    live_app: &Path,
    ack_timeout: Duration,
    ack_poll: Duration,
    on_stage: &impl Fn(InstallStage),
    verify_sig: VerifySig,
    rename_fn: Rename,
    relaunch_fn: Relaunch,
) -> Result<(), String>
where
    VerifySig: Fn(&Path, &Path) -> Result<(), String>,
    Rename: Fn(&Path, &Path) -> io::Result<()>,
    Relaunch: Fn(&Path, &str, &str) -> RelaunchFut,
    RelaunchFut: std::future::Future<Output = Result<(), String>>,
{
    let paths = InstallPaths::from_live_app(live_app)?;
    let Some(lock) = UpdateLock::try_acquire(&paths)? else {
        return Err(format!("another update for {} is already in progress", paths.live_name));
    };
    let expected_uid = lock.uid();
    drop(recover_interrupted_swaps_locked(&paths, expected_uid));

    let tx_id = next_tx_id();
    let owner_pid = std::process::id();
    let ack_token = generate_ack_token(&tx_id);
    let stage_dir = paths.expected_stage_dir(&tx_id);
    let failed_app = stage_dir.join("Drover.app.failed");

    fs::create_dir_all(&stage_dir).map_err(|e| {
        format!(
            "cannot write to {} ({e}); update via Homebrew or download the DMG",
            paths.canonical_parent.display()
        )
    })?;

    let result = run_install_transaction(
        update,
        &paths,
        &tx_id,
        owner_pid,
        &ack_token,
        expected_uid,
        &stage_dir,
        &failed_app,
        ack_timeout,
        ack_poll,
        on_stage,
        &verify_sig,
        &rename_fn,
        &relaunch_fn,
    )
    .await;
    drop(fs::remove_dir_all(&stage_dir));
    drop(lock);
    result
}

#[allow(
    clippy::too_many_arguments,
    reason = "internal transaction helper with injectable test hooks"
)]
async fn run_install_transaction<VerifySig, Rename, Relaunch, RelaunchFut>(
    update: &AvailableUpdate,
    paths: &InstallPaths,
    tx_id: &str,
    owner_pid: u32,
    ack_token: &str,
    expected_uid: u32,
    stage_dir: &Path,
    failed_app: &Path,
    ack_timeout: Duration,
    ack_poll: Duration,
    on_stage: &impl Fn(InstallStage),
    verify_sig: &VerifySig,
    rename_fn: &Rename,
    relaunch_fn: &Relaunch,
) -> Result<(), String>
where
    VerifySig: Fn(&Path, &Path) -> Result<(), String>,
    Rename: Fn(&Path, &Path) -> io::Result<()>,
    Relaunch: Fn(&Path, &str, &str) -> RelaunchFut,
    RelaunchFut: std::future::Future<Output = Result<(), String>>,
{
    on_stage(InstallStage::Downloading);
    let client = build_download_client()?;
    let sums_bytes = download_bytes(&client, &update.sums_url, SHA256SUMS_ASSET).await?;
    let sums_text = String::from_utf8(sums_bytes).map_err(|e| format!("{SHA256SUMS_ASSET} is not valid UTF-8: {e}"))?;
    let archive_path = stage_dir.join(&update.asset_name);
    download_to_file(&client, &update.asset_url, &update.asset_name, &archive_path).await?;

    on_stage(InstallStage::Verifying);
    verify_sha256sums_file(&sums_text, &update.asset_name, &archive_path)?;

    on_stage(InstallStage::Extracting);
    let extracted_app = extract_verified_app(&archive_path, stage_dir)?;
    let expected_staged_app = paths.expected_staged_app(tx_id);
    if extracted_app != expected_staged_app {
        fs::rename(&extracted_app, &expected_staged_app)
            .map_err(|e| format!("staging extracted app to {}: {e}", expected_staged_app.display()))?;
    }
    verify_sig(&paths.canonical_live_app, &expected_staged_app)?;

    on_stage(InstallStage::Swapping);
    let swap = PendingAppSwap::begin_with(
        paths,
        tx_id,
        owner_pid,
        ack_token,
        expected_uid,
        failed_app,
        &update.tag,
        rename_fn,
    )?;

    on_stage(InstallStage::Relaunching);
    if let Err(relaunch_err) = relaunch_fn(&paths.canonical_live_app, tx_id, ack_token).await {
        let msg = swap.rollback_with(&relaunch_err, rename_fn);
        return Err(msg);
    }
    if let Err(ack_err) = swap.wait_for_startup_ack(ack_timeout, ack_poll).await {
        let msg = swap.rollback_with(&ack_err, rename_fn);
        return Err(msg);
    }

    swap.commit();
    Ok(())
}

#[cfg(kani)]
mod kani_proofs {
    use super::*;

    fn any_semver_pre() -> Option<String> {
        let idx: u8 = kani::any();
        kani::assume(idx < 3);
        match idx {
            0 => None,
            1 => Some("alpha".to_owned()),
            _ => Some("beta".to_owned()),
        }
    }

    fn any_update_state() -> UpdateState {
        let kind: u8 = kani::any();
        kani::assume(kind < 7);
        match kind {
            0 => UpdateState::Idle,
            1 => UpdateState::Checking,
            2 => UpdateState::UpToDate { latest_tag: None },
            3 => UpdateState::Available(AvailableUpdate {
                tag: String::new(),
                target_commitish: None,
                asset_name: String::new(),
                asset_url: String::new(),
                sums_url: String::new(),
                html_url: String::new(),
            }),
            4 => UpdateState::Installing {
                tag: String::new(),
                stage: InstallStage::Downloading,
            },
            5 => UpdateState::Restarting { tag: String::new() },
            _ => UpdateState::Error(String::new()),
        }
    }

    #[kani::proof]
    #[kani::unwind(8)]
    fn verify_semver_total_order_and_prerelease_precedence() {
        let a = SemVer {
            major: kani::any(),
            minor: kani::any(),
            patch: kani::any(),
            pre: any_semver_pre(),
        };
        let b = SemVer {
            major: kani::any(),
            minor: kani::any(),
            patch: kani::any(),
            pre: any_semver_pre(),
        };

        // Reflexivity and antisymmetry.
        assert_eq!(a.cmp(&a), Ordering::Equal);
        assert_eq!(a.cmp(&b), b.cmp(&a).reverse());
        assert_eq!(a.cmp(&b) == Ordering::Equal, a == b);

        // Stable release strictly outranks any prerelease of the same major.minor.patch.
        let stable = SemVer {
            major: a.major,
            minor: a.minor,
            patch: a.patch,
            pre: None,
        };
        let pre = SemVer {
            major: a.major,
            minor: a.minor,
            patch: a.patch,
            pre: Some("rc1".to_owned()),
        };
        assert_eq!(stable.cmp(&pre), Ordering::Greater);
        assert_eq!(pre.cmp(&stable), Ordering::Less);
    }

    #[kani::proof]
    #[kani::unwind(12)]
    fn verify_parse_commit_relation_strict_partition() {
        let status_idx: u8 = kani::any();
        kani::assume(status_idx < 5);
        let status = match status_idx {
            0 => "ahead",
            1 => "identical",
            2 => "behind",
            3 => "diverged",
            _ => "other",
        };
        let ahead_by: u64 = kani::any();
        let behind_by: u64 = kani::any();

        let rel = parse_commit_relation(status, ahead_by, behind_by);
        match rel {
            Some(CommitRelation::Ahead) => {
                assert!(status_idx == 0 && ahead_by > 0 && behind_by == 0);
            }
            Some(CommitRelation::Identical) => {
                assert!(status_idx == 1 && ahead_by == 0 && behind_by == 0);
            }
            Some(CommitRelation::Behind) => {
                assert!(status_idx == 2 && behind_by > 0 && ahead_by == 0);
            }
            Some(CommitRelation::Diverged) => {
                assert_eq!(status_idx, 3);
            }
            None => {
                let valid = (status_idx == 0 && ahead_by > 0 && behind_by == 0)
                    || (status_idx == 1 && ahead_by == 0 && behind_by == 0)
                    || (status_idx == 2 && behind_by > 0 && ahead_by == 0)
                    || status_idx == 3;
                assert!(!valid);
            }
        }
    }

    #[kani::proof]
    fn verify_compare_release_never_downgrades() {
        let rel_choice: u8 = kani::any();
        kani::assume(rel_choice < 5);
        let relation = match rel_choice {
            0 => None,
            1 => Some(CommitRelation::Ahead),
            2 => Some(CommitRelation::Identical),
            3 => Some(CommitRelation::Behind),
            _ => Some(CommitRelation::Diverged),
        };
        let semver_choice: u8 = kani::any();
        kani::assume(semver_choice < 4);
        let semver_cmp = match semver_choice {
            0 => None,
            1 => Some(Ordering::Less),
            2 => Some(Ordering::Equal),
            _ => Some(Ordering::Greater),
        };
        let cur_ts: Option<i64> = if kani::any() { Some(kani::any()) } else { None };
        let cand_ts: Option<i64> = if kani::any() { Some(kani::any()) } else { None };

        let cmp = decide_release_comparison(relation, semver_cmp, cur_ts, cand_ts);

        // Identical or behind commits must never offer an update.
        if matches!(relation, Some(CommitRelation::Identical | CommitRelation::Behind)) {
            assert_eq!(cmp, UpdateComparison::UpToDate);
        }
        // Lower semver must never offer an update under any commit relation or timestamp.
        if matches!(semver_cmp, Some(Ordering::Less)) {
            assert_eq!(cmp, UpdateComparison::UpToDate);
        }
        // Diverged commits only allow strictly higher semver.
        if matches!(relation, Some(CommitRelation::Diverged)) && !matches!(semver_cmp, Some(Ordering::Greater)) {
            assert_eq!(cmp, UpdateComparison::UpToDate);
        }
        // Without ancestry or semver, timestamp fallback only updates on strictly newer timestamp.
        if relation.is_none() && semver_cmp.is_none() {
            let strictly_newer = matches!((cur_ts, cand_ts), (Some(cur), Some(cand)) if cand > cur);
            assert_eq!(cmp == UpdateComparison::UpdateAvailable, strictly_newer);
        }
    }

    #[kani::proof]
    #[kani::unwind(4)]
    fn verify_update_state_machine_never_clobbers_active_install() {
        let mut state = any_update_state();
        let orig_discriminant = std::mem::discriminant(&state);
        let was_active = matches!(state, UpdateState::Installing { .. } | UpdateState::Restarting { .. });
        let was_checking = matches!(state, UpdateState::Checking);
        let was_idle = matches!(state, UpdateState::Idle);

        let action: u8 = kani::any();
        kani::assume(action < 3);
        match action {
            0 => {
                let started_check = state.begin_check();
                assert_eq!(started_check, !was_active && !was_checking);
                if was_active || was_checking {
                    assert_eq!(std::mem::discriminant(&state), orig_discriminant);
                } else {
                    assert!(matches!(state, UpdateState::Checking));
                }
            }
            1 => {
                let started_install = state.begin_install("");
                assert_eq!(started_install, !was_active);
                if was_active {
                    assert_eq!(std::mem::discriminant(&state), orig_discriminant);
                } else {
                    assert!(matches!(
                        state,
                        UpdateState::Installing {
                            stage: InstallStage::Downloading,
                            ..
                        }
                    ));
                }
            }
            _ => {
                let next = any_update_state();
                let next_discriminant = std::mem::discriminant(&next);
                let from_check = matches!(
                    next,
                    UpdateState::Idle
                        | UpdateState::Checking
                        | UpdateState::UpToDate { .. }
                        | UpdateState::Available(_)
                );
                let next_is_idle = matches!(next, UpdateState::Idle);
                let applied = state.apply_backend_state(next);
                let blocked = (was_active && from_check) || (next_is_idle && !was_idle);
                assert_eq!(applied, !blocked);
                if blocked {
                    assert_eq!(std::mem::discriminant(&state), orig_discriminant);
                } else {
                    assert_eq!(std::mem::discriminant(&state), next_discriminant);
                }
            }
        }
    }

    #[kani::proof]
    #[kani::unwind(32)]
    fn verify_validate_developer_id_info_fails_closed() {
        let adhoc: bool = kani::any();
        let id_mode: u8 = kani::any();
        let auth_mode: u8 = kani::any();
        let team_mode: u8 = kani::any();
        kani::assume(id_mode < 3 && auth_mode < 3 && team_mode < 3);

        let identifier = match id_mode {
            0 => None,
            1 => Some("com.evil.app"),
            _ => Some(EXPECTED_BUNDLE_IDENTIFIER),
        };
        let leaf_authority = match auth_mode {
            0 => None,
            1 => Some("Apple Development: dev"),
            _ => Some("Developer ID Application: Acme (ABCDE12345)"),
        };
        let team_id = match team_mode {
            0 => None,
            1 => Some("BAD\"TEAM"),
            _ => Some("ABCDE12345"),
        };

        let res = classify_developer_id_fields(adhoc, identifier, leaf_authority, team_id, EXPECTED_BUNDLE_IDENTIFIER);
        let all_valid = !adhoc && id_mode == 2 && auth_mode == 2 && team_mode == 2;
        assert_eq!(res.is_ok(), all_valid);
        if all_valid {
            assert_eq!(res, Ok("ABCDE12345"));
        }
    }

    #[kani::proof]
    #[kani::unwind(14)]
    fn verify_team_and_bundle_id_block_requirement_injection() {
        let team: [u8; 12] = kani::any();
        let team_len: usize = kani::any();
        kani::assume(team_len <= team.len());
        let tslice = &team[..team_len];
        if is_valid_team_id_bytes(tslice) {
            assert_eq!(tslice.len(), TEAM_ID_LEN);
            for &b in tslice {
                assert!(b.is_ascii_alphanumeric());
                assert!(!matches!(b, b'"' | b' ' | b'\\' | b'/' | b';'));
            }
        }

        let bundle: [u8; 6] = kani::any();
        let bundle_len: usize = kani::any();
        kani::assume(bundle_len <= bundle.len());
        let bslice = &bundle[..bundle_len];
        if is_valid_bundle_id_bytes(bslice) {
            assert!(!bslice.is_empty());
            for &b in bslice {
                assert!(b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'));
                assert!(!matches!(b, b'"' | b' ' | b'\\' | b'/' | b';'));
            }
        }
    }

    #[kani::proof]
    #[kani::unwind(8)]
    fn verify_is_safe_git_ref_blocks_traversal_and_flags() {
        let bytes: [u8; 6] = kani::any();
        let len: usize = kani::any();
        kani::assume(len <= bytes.len());
        let slice = &bytes[..len];

        if is_safe_git_ref_bytes(slice) {
            assert!(!slice.is_empty());
            assert_ne!(slice[0], b'-');
            for &b in slice {
                assert!(!b.is_ascii_whitespace() && !b.is_ascii_control());
                assert!(!matches!(b, b'/' | b'\\' | b'?' | b'#' | b'%'));
            }
            for w in slice.windows(2) {
                assert_ne!(w, b"..");
            }
        }
    }

    #[kani::proof]
    #[kani::unwind(12)]
    fn verify_validate_tar_entries_blocks_escape() {
        let bytes: [u8; 16] = kani::any();
        let len: usize = kani::any();
        kani::assume(len <= bytes.len());
        let slice = &bytes[..len];

        let res = validate_tar_entry_bytes(slice);
        let cleaned = slice.strip_prefix(b"./").unwrap_or(slice);

        // Leading `/` (directly or after `./`) is always rejected as absolute.
        if cleaned.starts_with(b"/") {
            assert_eq!(res, Err(TarEntryRejection::Absolute));
        }
        // Any accepted entry starts with `Drover.app` (exact segment) and contains zero `..` segments.
        if res == Ok(true) {
            assert!(cleaned.starts_with(APP_BUNDLE_NAME.as_bytes()));
            let rest = &cleaned[APP_BUNDLE_NAME.len()..];
            assert!(rest.is_empty() || rest[0] == b'/');
            let pos: usize = kani::any();
            if rest.len() >= 2 && pos <= rest.len() - 2 {
                let left_bound = pos == 0 || rest[pos - 1] == b'/';
                let right_bound = pos + 2 == rest.len() || rest[pos + 2] == b'/';
                if left_bound && right_bound {
                    assert!(!(rest[pos] == b'.' && rest[pos + 1] == b'.'));
                }
            }
        }
    }
}
