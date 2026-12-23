use std::cmp::Ordering;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Output};
use std::time::Duration;

use drover_sha256::sha256_file;
use reqwest::header::{ACCEPT, HeaderMap, LINK};
use serde::Deserialize;
use serde::de::DeserializeOwned;

use crate::updater_swap::{
    AckWait, InstallPaths, PendingAppSwap, UPDATE_ACK_TOKEN_ENV, UPDATE_TX_ID_ENV, UpdateLock, generate_ack_token,
    next_tx_id, recover_interrupted_swaps_locked,
};

pub(crate) const APP_BUNDLE_NAME: &str = "Drover.app";

pub(crate) const APP_EXECUTABLE_NAME: &str = "drover-desktop";

pub(crate) const EXPECTED_BUNDLE_IDENTIFIER: &str = "com.jirathip.drover.desktop";

pub(crate) const SHA256SUMS_ASSET: &str = "SHA256SUMS";

/// Environment variable that disables the silent startup update check.
pub const NO_UPDATE_CHECK_ENV: &str = "DROVER_NO_UPDATE_CHECK";

const MIN_SHA_PREFIX: usize = 7;
const TEAM_ID_LEN: usize = 10;
const RELEASES_PAGE_SIZE: usize = 100;
const MAX_RELEASE_PAGES: usize = 2;
const MAX_COMPARE_CHECKS: usize = 5;
const CHECK_TIMEOUT: Duration = Duration::from_secs(15);
const DOWNLOAD_CONNECT_TIMEOUT: Duration = Duration::from_secs(20);
const DOWNLOAD_READ_TIMEOUT: Duration = Duration::from_secs(60);
const STARTUP_ACK_WAIT: AckWait = AckWait {
    timeout: Duration::from_secs(15),
    poll: Duration::from_millis(100),
};

fn build_env(raw: Option<&'static str>) -> Option<&'static str> {
    raw.map(str::trim).filter(|value| !value.is_empty())
}

/// Compile-time identity of the running `drover-desktop` binary.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BuildInfo {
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
    pub fn current() -> Self {
        Self {
            version: env!("CARGO_PKG_VERSION").to_owned(),
            commit_sha: build_env(option_env!("DROVER_BUILD_SHA"))
                .filter(|sha| is_hex_sha(sha))
                .map(str::to_ascii_lowercase),
            build_tag: build_env(option_env!("DROVER_BUILD_TAG")).map(str::to_owned),
            commit_timestamp: build_env(option_env!("DROVER_BUILD_COMMIT_TIMESTAMP")).and_then(|ts| ts.parse().ok()),
        }
    }

    /// Short human-readable build stamp (e.g. `"0.1.0 (abc1234)"` or `"0.1.0 (dev)"`).
    #[must_use]
    pub fn display_version(&self) -> String {
        let stamp = self
            .commit_sha
            .as_deref()
            .map_or("dev", |sha| sha.get(..MIN_SHA_PREFIX).unwrap_or(sha));
        format!("{} ({stamp})", self.version)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SemVer {
    pub major: u64,
    pub minor: u64,
    pub patch: u64,
    pub pre: Option<String>,
}

impl Ord for SemVer {
    fn cmp(&self, other: &Self) -> Ordering {
        let core = |v: &Self| (v.major, v.minor, v.patch, v.pre.is_none());
        core(self).cmp(&core(other)).then_with(|| self.pre.cmp(&other.pre))
    }
}

impl PartialOrd for SemVer {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

pub(crate) fn parse_semver(raw: &str) -> Option<SemVer> {
    let trimmed = raw.trim();
    let without_v = trimmed.strip_prefix('v').unwrap_or(trimmed);
    let without_build = without_v.split_once('+').map_or(without_v, |(version, _)| version);
    let (core, pre) = match without_build.split_once('-') {
        Some((_, "")) => return None,
        Some((core, pre)) => (core, Some(pre.to_owned())),
        None => (without_build, None),
    };
    let numbers = core
        .split('.')
        .map(|part| part.parse().ok())
        .collect::<Option<Vec<u64>>>()?;
    let [major, minor, patch] = numbers.try_into().ok()?;
    Some(SemVer {
        major,
        minor,
        patch,
        pre,
    })
}

pub(crate) fn is_hex_sha(s: &str) -> bool {
    (MIN_SHA_PREFIX..=40).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_hexdigit())
}

pub(crate) fn extract_build_sha(tag: &str) -> Option<&str> {
    tag.strip_prefix("build-").filter(|s| is_hex_sha(s))
}

pub(crate) fn shas_match(a: &str, b: &str) -> bool {
    let (a, b) = (a.trim(), b.trim());
    is_hex_sha(a) && is_hex_sha(b) && a.bytes().zip(b.bytes()).all(|(x, y)| x.eq_ignore_ascii_case(&y))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CommitRelation {
    Ahead,
    Identical,
    Behind,
    Diverged,
}

pub(crate) fn parse_commit_relation(status: &str, ahead_by: u64, behind_by: u64) -> Option<CommitRelation> {
    match status {
        "ahead" if ahead_by > 0 && behind_by == 0 => Some(CommitRelation::Ahead),
        "identical" if ahead_by == 0 && behind_by == 0 => Some(CommitRelation::Identical),
        "behind" if behind_by > 0 && ahead_by == 0 => Some(CommitRelation::Behind),
        "diverged" => Some(CommitRelation::Diverged),
        _ => None,
    }
}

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

fn decide_release_comparison(
    commit_relation: Option<CommitRelation>,
    semver_cmp: Option<Ordering>,
    cur_ts: Option<i64>,
    cand_ts: Option<i64>,
) -> UpdateComparison {
    let newer = match (commit_relation, semver_cmp) {
        (Some(CommitRelation::Identical | CommitRelation::Behind), _) | (Some(CommitRelation::Diverged), None) => false,
        (Some(CommitRelation::Ahead), semver) => semver != Some(Ordering::Less),
        (Some(CommitRelation::Diverged) | None, Some(semver)) => semver == Ordering::Greater,
        (None, None) => cur_ts.zip(cand_ts).is_some_and(|(cur, cand)| cand > cur),
    };
    if newer {
        UpdateComparison::UpdateAvailable
    } else {
        UpdateComparison::UpToDate
    }
}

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
    let build_tag = current.build_tag.as_deref();
    let current_version = build_tag
        .and_then(parse_semver)
        .or_else(|| parse_semver(&current.version));
    decide_release_comparison(
        commit_relation,
        parse_semver(tag)
            .zip(current_version)
            .map(|(release, running)| release.cmp(&running)),
        current.commit_timestamp,
        candidate_commit_timestamp,
    )
}

pub(crate) fn macos_app_asset_name(tag: &str) -> String {
    format!("Drover-{tag}-aarch64.app.tar.gz")
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub(crate) struct ReleaseAsset {
    pub name: String,
    pub browser_download_url: String,
}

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
    pub published_at: Option<String>,
    #[serde(default)]
    pub created_at: Option<String>,
    #[serde(default)]
    pub assets: Vec<ReleaseAsset>,
}

impl GitHubRelease {
    fn recency_key(&self) -> (Option<&str>, &str) {
        let released_at = self.published_at.as_deref().or(self.created_at.as_deref());
        (released_at, &self.tag_name)
    }
}

/// Metadata for a downloadable macOS desktop update.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AvailableUpdate {
    pub tag: String,
    pub target_commitish: Option<String>,
    pub asset_name: String,
    pub asset_url: String,
    pub sums_url: String,
    pub html_url: String,
}

pub(crate) fn collect_desktop_releases(releases: &[GitHubRelease]) -> Vec<AvailableUpdate> {
    let mut eligible: Vec<&GitHubRelease> = releases
        .iter()
        .filter(|rel| !rel.draft && !rel.prerelease && extract_build_sha(&rel.tag_name).is_some())
        .collect();
    eligible.sort_by(|a, b| b.recency_key().cmp(&a.recency_key()));
    eligible
        .into_iter()
        .filter_map(|rel| {
            let asset_url = |name: &str| {
                let asset = rel.assets.iter().find(|asset| asset.name == name)?;
                Some(asset.browser_download_url.clone())
            };
            let asset_name = macos_app_asset_name(&rel.tag_name);
            let commitish = rel.target_commitish.trim();
            Some(AvailableUpdate {
                tag: rel.tag_name.clone(),
                target_commitish: (!commitish.is_empty()).then(|| commitish.to_owned()),
                asset_url: asset_url(&asset_name)?,
                sums_url: asset_url(SHA256SUMS_ASSET)?,
                asset_name,
                html_url: rel.html_url.clone(),
            })
        })
        .collect()
}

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

pub(crate) fn verify_sha256sums_file(sums_text: &str, asset_name: &str, path: &Path) -> Result<(), String> {
    let listed = asset_name.strip_prefix("./").unwrap_or(asset_name);
    let (expected, _) = parse_sha256sums(sums_text)
        .into_iter()
        .find(|(_, name)| name == listed)
        .ok_or_else(|| format!("{SHA256SUMS_ASSET} has no entry for {listed}"))?;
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

fn validate_tar_entry_bytes(entry: &[u8]) -> Result<bool, TarEntryRejection> {
    let cleaned = entry.strip_prefix(b"./").unwrap_or(entry);
    if cleaned.is_empty() || cleaned == b"." {
        return Ok(false);
    }
    if cleaned.starts_with(b"/") {
        return Err(TarEntryRejection::Absolute);
    }
    let rest = cleaned
        .strip_prefix(APP_BUNDLE_NAME.as_bytes())
        .filter(|rest| rest.is_empty() || rest.starts_with(b"/"))
        .ok_or(TarEntryRejection::OutsideBundle)?;
    if rest.split(|&b| b == b'/').any(|segment| segment == b"..") {
        return Err(TarEntryRejection::UnsafeComponent);
    }
    Ok(true)
}

pub(crate) fn validate_tar_entries(listing: &str) -> Result<(), String> {
    let mut has_entries = false;
    for entry in listing.lines().map(str::trim) {
        has_entries |= validate_tar_entry_bytes(entry.as_bytes()).map_err(|rejection| match rejection {
            TarEntryRejection::Absolute => format!("refusing absolute tar entry: {entry}"),
            TarEntryRejection::OutsideBundle => format!("refusing tar entry outside {APP_BUNDLE_NAME}: {entry}"),
            TarEntryRejection::UnsafeComponent => format!("refusing unsafe tar path component in: {entry}"),
        })?;
    }
    if !has_entries {
        return Err("update archive is empty".to_owned());
    }
    Ok(())
}

pub(crate) fn current_app_bundle_path(exe_path: &Path) -> Option<PathBuf> {
    let macos_dir = exe_path.parent().filter(|dir| dir.ends_with("Contents/MacOS"))?;
    let app_dir = macos_dir.parent()?.parent()?;
    let is_app = app_dir.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("app"));
    is_app.then(|| app_dir.to_path_buf())
}

/// Resolves the enclosing `.app` bundle path for the currently running executable, if any.
#[must_use]
pub fn running_app_bundle_path() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    current_app_bundle_path(&exe.canonicalize().unwrap_or(exe))
}

/// Returns `true` when the silent startup update check should run: not disabled via `DROVER_NO_UPDATE_CHECK`, built with a release commit SHA, and running from inside a macOS `.app` bundle.
#[must_use]
pub fn should_run_startup_update_check(current: &BuildInfo, app_bundle: Option<&Path>, disabled_by_env: bool) -> bool {
    !disabled_by_env && current.commit_sha.is_some() && app_bundle.is_some()
}

/// Progress sub-step while downloading and installing an update.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InstallStage {
    Downloading,
    Verifying,
    Extracting,
    Swapping,
    Relaunching,
}

impl InstallStage {
    /// Concise status label for Settings / header UI.
    #[must_use]
    pub const fn label(self) -> &'static str {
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
pub enum UpdateState {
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
    pub fn begin_check(&mut self) -> bool {
        if matches!(self, Self::Checking | Self::Installing { .. } | Self::Restarting { .. }) {
            return false;
        }
        *self = Self::Checking;
        true
    }

    /// Synchronously enters [`Self::Installing`] to prevent double-click races before the background task emits its first progress event.
    pub fn begin_install(&mut self, tag: &str) -> bool {
        if matches!(self, Self::Installing { .. } | Self::Restarting { .. }) {
            return false;
        }
        *self = Self::Installing {
            tag: tag.to_owned(),
            stage: InstallStage::Downloading,
        };
        true
    }

    /// Applies an async backend state transition without letting an older background check clobber an active install, relaunch, or non-idle manual check result.
    pub fn apply_backend_state(&mut self, next: Self) -> bool {
        let active_install = matches!(self, Self::Installing { .. } | Self::Restarting { .. });
        let from_check = matches!(
            next,
            Self::Idle | Self::Checking | Self::UpToDate { .. } | Self::Available(_)
        );
        let blocked = (active_install && from_check) || (matches!(next, Self::Idle) && !matches!(self, Self::Idle));
        if !blocked {
            *self = next;
        }
        !blocked
    }
}

/// Configuration for checking updates against GitHub Releases (overridable in tests).
#[derive(Debug, Clone)]
pub struct UpdaterConfig {
    pub api_base: String,
    pub repo: String,
    pub current: BuildInfo,
}

impl UpdaterConfig {
    /// Production config targeting `jirathip-dev/drover-ui` on `api.github.com`.
    #[must_use]
    pub fn production() -> Self {
        Self {
            api_base: "https://api.github.com".to_owned(),
            repo: "jirathip-dev/drover-ui".to_owned(),
            current: BuildInfo::current(),
        }
    }
}

/// Result of a single update check against GitHub Releases.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CheckOutcome {
    UpToDate { latest_tag: Option<String> },
    Available(AvailableUpdate),
}

/// Maps a completed update check result into a UI state update.
#[must_use]
pub fn map_check_outcome(outcome: Result<CheckOutcome, String>, silent: bool) -> Option<UpdateState> {
    match outcome {
        Ok(CheckOutcome::UpToDate { latest_tag }) => (!silent).then_some(UpdateState::UpToDate { latest_tag }),
        Ok(CheckOutcome::Available(update)) => Some(UpdateState::Available(update)),
        Err(msg) => (!silent).then_some(UpdateState::Error(msg)),
    }
}

fn http_client(configure: fn(reqwest::ClientBuilder) -> reqwest::ClientBuilder) -> Result<reqwest::Client, String> {
    let ua = format!("drover-desktop/{}", env!("CARGO_PKG_VERSION"));
    configure(reqwest::Client::builder().user_agent(ua))
        .build()
        .map_err(|e| format!("http client init failed: {e}"))
}

async fn send(request: reqwest::RequestBuilder, doing: &str) -> Result<reqwest::Response, String> {
    request.send().await.map_err(|e| format!("{doing}: {e}"))
}

async fn send_github(client: &reqwest::Client, url: &str, doing: &str) -> Result<reqwest::Response, String> {
    send(client.get(url).header(ACCEPT, "application/vnd.github+json"), doing).await
}

async fn read_github_json<T: DeserializeOwned>(resp: reqwest::Response, api: &str, noun: &str) -> Result<T, String> {
    let status = resp.status();
    if !status.is_success() {
        return Err(format!("GitHub {api} returned HTTP {status}"));
    }
    let bytes = resp
        .bytes()
        .await
        .map_err(|e| format!("reading {noun} response: {e}"))?;
    serde_json::from_slice(&bytes).map_err(|e| format!("parsing {noun} JSON: {e}"))
}

fn has_next_page_link(headers: &HeaderMap) -> bool {
    headers
        .get_all(LINK)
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
    repo_url: &str,
    current_sha: &str,
    candidate: &AvailableUpdate,
) -> Result<Option<CommitRelation>, String> {
    let head_ref = candidate_compare_ref(candidate);
    if !is_safe_git_ref_bytes(current_sha.as_bytes()) || !is_safe_git_ref_bytes(head_ref.as_bytes()) {
        return Ok(None);
    }
    let url = format!("{repo_url}/compare/{current_sha}...{head_ref}");
    let resp = send_github(client, &url, "comparing release commit ancestry failed").await?;
    if resp.status() == reqwest::StatusCode::NOT_FOUND {
        return Ok(None);
    }
    let compared: GitHubCompareResponse = read_github_json(resp, "Compare API", "compare").await?;
    Ok(parse_commit_relation(
        &compared.status,
        compared.ahead_by,
        compared.behind_by,
    ))
}

async fn fetch_releases(client: &reqwest::Client, repo_url: &str) -> Result<Vec<GitHubRelease>, String> {
    let mut releases = Vec::new();
    for page in 1..=MAX_RELEASE_PAGES {
        let url = format!("{repo_url}/releases?per_page={RELEASES_PAGE_SIZE}&page={page}");
        let resp = send_github(client, &url, "release check failed").await?;
        let has_next = has_next_page_link(resp.headers());
        let batch: Vec<GitHubRelease> = read_github_json(resp, "Releases", "releases").await?;
        let last_page = batch.is_empty() || (!has_next && batch.len() < RELEASES_PAGE_SIZE);
        releases.extend(batch);
        if last_page {
            break;
        }
    }
    Ok(releases)
}

/// Queries recent `build-<sha7>` GitHub Releases (ignoring `v*` milestones) and compares macOS desktop candidates, newest `published_at` first, against `cfg.current` using commit ancestry and semver ordering.
pub async fn check_for_update(cfg: &UpdaterConfig) -> Result<CheckOutcome, String> {
    let client = http_client(|builder| builder.timeout(CHECK_TIMEOUT))?;
    let repo_url = format!("{}/repos/{}", cfg.api_base.trim_end_matches('/'), cfg.repo);
    let candidates = collect_desktop_releases(&fetch_releases(&client, &repo_url).await?);
    let latest_tag = candidates.first().map(|candidate| candidate.tag.clone());

    for candidate in candidates.into_iter().take(MAX_COMPARE_CHECKS) {
        let (tag, commitish) = (&candidate.tag, candidate.target_commitish.as_deref());
        if is_exact_build_match(&cfg.current, tag, commitish) {
            break;
        }
        let relation = match &cfg.current.commit_sha {
            Some(sha) => fetch_commit_relation(&client, &repo_url, sha, &candidate).await?,
            None => None,
        };
        if compare_release(&cfg.current, tag, commitish, relation, None) == UpdateComparison::UpdateAvailable {
            return Ok(CheckOutcome::Available(candidate));
        }
    }
    Ok(CheckOutcome::UpToDate { latest_tag })
}

async fn send_download(client: &reqwest::Client, url: &str, label: &str) -> Result<reqwest::Response, String> {
    let resp = send(client.get(url), &format!("downloading {label}")).await?;
    let status = resp.status();
    if !status.is_success() {
        return Err(format!("downloading {label} failed: HTTP {status}"));
    }
    Ok(resp)
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct CodeSignInfo {
    pub identifier: Option<String>,
    pub team_id: Option<String>,
    pub authorities: Vec<String>,
    pub adhoc: bool,
}

pub(crate) fn parse_codesign_info(codesign_output: &str) -> CodeSignInfo {
    let mut info = CodeSignInfo::default();
    for line in codesign_output.lines().map(str::trim) {
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let value = value.trim();
        match key {
            "Signature" => info.adhoc |= value.eq_ignore_ascii_case("adhoc"),
            _ if value.is_empty() => {}
            "Identifier" => info.identifier = Some(value.to_owned()),
            "TeamIdentifier" if !value.eq_ignore_ascii_case("not set") => info.team_id = Some(value.to_owned()),
            "Authority" => info.authorities.push(value.to_owned()),
            _ => {}
        }
    }
    info
}

pub(crate) fn is_valid_team_id_bytes(bytes: &[u8]) -> bool {
    bytes.len() == TEAM_ID_LEN && bytes.iter().all(u8::is_ascii_alphanumeric)
}

fn is_valid_bundle_id_bytes(bytes: &[u8]) -> bool {
    !bytes.is_empty()
        && bytes
            .iter()
            .all(|&b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'))
}

pub(crate) fn developer_id_requirement(bundle_id: &str, team_id: &str) -> Result<String, String> {
    if !is_valid_bundle_id_bytes(bundle_id.as_bytes()) {
        return Err(format!("invalid expected bundle identifier: {bundle_id}"));
    }
    if !is_valid_team_id_bytes(team_id.as_bytes()) {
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
    if !leaf_authority.is_some_and(|leaf| leaf.starts_with("Developer ID Application:")) {
        return Err(CodeSignRejection::NotDeveloperId);
    }
    let team_id = team_id.ok_or(CodeSignRejection::MissingTeamId)?;
    if !is_valid_team_id_bytes(team_id.as_bytes()) {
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

pub(crate) fn verify_staged_code_signature_with(
    live_app: &Path,
    staged_app: &Path,
    expected_bundle_id: &str,
    pinned_team_id: Option<&str>,
    inspect_fn: impl Fn(&Path) -> Result<CodeSignInfo, String>,
    verify_fn: impl Fn(&Path, &str) -> Result<(), String>,
) -> Result<(), String> {
    let signed_team = |app: &Path, role: &str, pin: Option<&str>| {
        let label = format!("{role} {APP_BUNDLE_NAME}");
        let info = inspect_fn(app).map_err(|e| format!("inspecting {label} signature failed: {e}"))?;
        let team = validate_developer_id_info(&info, &label, expected_bundle_id)?;
        match pin.filter(|pin| *pin != team) {
            Some(pin) => Err(format!("{label} TeamIdentifier mismatch (expected {pin}, got {team})")),
            None => Ok(team),
        }
    };
    let team = signed_team(live_app, "running", pinned_team_id)?;
    verify_fn(staged_app, &developer_id_requirement(expected_bundle_id, &team)?)?;
    signed_team(staged_app, "downloaded", Some(&team)).map(drop)
}

fn verify_staged_code_signature(live_app: &Path, staged_app: &Path) -> Result<(), String> {
    if !cfg!(target_os = "macos") {
        return Err("macOS Developer ID code signature verification is only supported on macOS".to_owned());
    }
    verify_staged_code_signature_with(
        live_app,
        staged_app,
        build_env(option_env!("DROVER_EXPECTED_BUNDLE_ID")).unwrap_or(EXPECTED_BUNDLE_IDENTIFIER),
        build_env(option_env!("DROVER_EXPECTED_TEAM_ID")).filter(|team| is_valid_team_id_bytes(team.as_bytes())),
        |app| {
            let mut codesign = Command::new("/usr/bin/codesign");
            let out = run_checked(codesign.arg("-dvv").arg(app), "running codesign -dvv", |status| {
                format!("codesign -dvv exited with {status}")
            })?;
            Ok(parse_codesign_info(&String::from_utf8_lossy(&out.stderr)))
        },
        |app, requirement| {
            let mut codesign = Command::new("/usr/bin/codesign");
            codesign
                .args(["--verify", "--deep", "--strict", "-R", requirement])
                .arg(app);
            run_checked(&mut codesign, "running codesign --verify", |_| {
                format!("downloaded {APP_BUNDLE_NAME} failed code signature verification")
            })
            .map(drop)
        },
    )
}

fn run_checked(command: &mut Command, doing: &str, failure: impl Fn(ExitStatus) -> String) -> Result<Output, String> {
    let out = command.output().map_err(|e| format!("{doing}: {e}"))?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        return Err(format!("{}: {}", failure(out.status), stderr.trim()));
    }
    Ok(out)
}

fn extract_verified_app(archive_path: &Path, stage_dir: &Path) -> Result<PathBuf, String> {
    let mut list = Command::new("tar");
    let listing = run_checked(list.arg("-tzf").arg(archive_path), "listing update archive", |_| {
        "invalid tar archive".to_owned()
    })?;
    validate_tar_entries(&String::from_utf8_lossy(&listing.stdout))?;

    let mut extract = Command::new("tar");
    extract.arg("-xzf").arg(archive_path).arg("-C").arg(stage_dir);
    run_checked(&mut extract, "extracting update archive", |_| {
        "extracting archive failed".to_owned()
    })?;

    let staged_app = stage_dir.join(APP_BUNDLE_NAME);
    let contents = staged_app.join("Contents");
    if !contents.join("Info.plist").is_file() || !contents.join("MacOS").join(APP_EXECUTABLE_NAME).is_file() {
        return Err(format!(
            "extracted {APP_BUNDLE_NAME} is missing Contents/Info.plist or Contents/MacOS/{APP_EXECUTABLE_NAME}"
        ));
    }
    Ok(staged_app)
}

fn relaunch_app_bundle(live_app: &Path, tx_id: &str, ack_token: &str) -> Result<(), String> {
    if !cfg!(target_os = "macos") {
        return Err("relaunching .app bundles is only supported on macOS".to_owned());
    }
    let out = Command::new("/usr/bin/open")
        .args(["-n", "--env", &format!("{UPDATE_TX_ID_ENV}={tx_id}")])
        .args(["--env", &format!("{UPDATE_ACK_TOKEN_ENV}={ack_token}")])
        .arg(live_app)
        .output()
        .map_err(|e| format!("relaunching {}: {e}", live_app.display()))?;
    check_launcher_output(live_app, &out)
}

pub(crate) fn check_launcher_output(live_app: &Path, out: &Output) -> Result<(), String> {
    if out.status.success() {
        return Ok(());
    }
    let (app, status) = (live_app.display(), out.status);
    match String::from_utf8_lossy(&out.stderr).trim() {
        "" => Err(format!("relaunching {app} failed with status {status}")),
        detail => Err(format!("relaunching {app} failed ({status}): {detail}")),
    }
}

/// Downloads `SHA256SUMS` + `.app.tar.gz`, verifies SHA-256 and Developer ID code signatures, swaps `live_app` under a cross-process lock, relaunches and waits for replacement startup acknowledgement before committing, and rolls back on launch or startup failure.
pub async fn install_and_relaunch_update(
    update: &AvailableUpdate,
    live_app: &Path,
    on_stage: impl Fn(InstallStage),
) -> Result<(), String> {
    install_and_relaunch_update_with(
        update,
        live_app,
        STARTUP_ACK_WAIT,
        on_stage,
        verify_staged_code_signature,
        |from, to| fs::rename(from, to),
        |app, tx_id, ack_token| {
            let (app, tx_id, ack_token) = (app.to_path_buf(), tx_id.to_owned(), ack_token.to_owned());
            async move {
                tokio::task::spawn_blocking(move || relaunch_app_bundle(&app, &tx_id, &ack_token))
                    .await
                    .map_err(|e| format!("relaunch task failed: {e}"))?
            }
        },
    )
    .await
}

pub(crate) async fn install_and_relaunch_update_with<Relaunched: Future<Output = Result<(), String>>>(
    update: &AvailableUpdate,
    live_app: &Path,
    ack_wait: AckWait,
    on_stage: impl Fn(InstallStage),
    verify_sig: impl Fn(&Path, &Path) -> Result<(), String>,
    rename_fn: impl Fn(&Path, &Path) -> io::Result<()>,
    relaunch_fn: impl Fn(&Path, &str, &str) -> Relaunched,
) -> Result<(), String> {
    let paths = InstallPaths::from_live_app(live_app)?;
    let Some(lock) = UpdateLock::try_acquire(&paths)? else {
        return Err(format!("another update for {} is already in progress", paths.live_name));
    };
    drop(recover_interrupted_swaps_locked(&paths, &lock));

    let tx_id = next_tx_id();
    let ack_token = generate_ack_token(&tx_id);
    let stage_dir = paths.expected_stage_dir(&tx_id);
    fs::create_dir_all(&stage_dir).map_err(|e| {
        let parent = paths.canonical_parent.display();
        format!("cannot write to {parent} ({e}); update via Homebrew or download the DMG")
    })?;

    let transaction = async {
        let staged_app = paths.expected_staged_app(&tx_id);
        stage_update(update, &stage_dir, &staged_app, &on_stage).await?;
        verify_sig(&paths.canonical_live_app, &staged_app)?;

        on_stage(InstallStage::Swapping);
        let swap = PendingAppSwap::begin(&paths, lock.uid, &tx_id, &ack_token, &update.tag, &rename_fn)?;

        on_stage(InstallStage::Relaunching);
        let mut started = relaunch_fn(&paths.canonical_live_app, &tx_id, &ack_token).await;
        if started.is_ok() {
            started = swap.wait_for_startup_ack(ack_wait).await;
        }
        match started {
            Ok(()) => swap.commit(),
            Err(cause) => return Err(swap.rollback(&cause, Some(&stage_dir.join("Drover.app.failed")), &rename_fn)),
        }
        Ok(())
    };
    let result = transaction.await;
    drop(fs::remove_dir_all(&stage_dir));
    drop(lock);
    result
}

async fn stage_update(
    update: &AvailableUpdate,
    stage_dir: &Path,
    staged_app: &Path,
    on_stage: &impl Fn(InstallStage),
) -> Result<(), String> {
    on_stage(InstallStage::Downloading);
    let client = http_client(|builder| {
        builder
            .connect_timeout(DOWNLOAD_CONNECT_TIMEOUT)
            .read_timeout(DOWNLOAD_READ_TIMEOUT)
    })?;
    let sums = send_download(&client, &update.sums_url, SHA256SUMS_ASSET).await?;
    let sums = sums
        .bytes()
        .await
        .map_err(|e| format!("reading {SHA256SUMS_ASSET}: {e}"))?;
    let sums_text =
        String::from_utf8(sums.to_vec()).map_err(|e| format!("{SHA256SUMS_ASSET} is not valid UTF-8: {e}"))?;

    let label = &update.asset_name;
    let archive_path = stage_dir.join(label);
    let archive = archive_path.display();
    let mut resp = send_download(&client, &update.asset_url, label).await?;
    let mut file = fs::File::create(&archive_path).map_err(|e| format!("creating {archive}: {e}"))?;
    while let Some(chunk) = resp.chunk().await.map_err(|e| format!("reading {label}: {e}"))? {
        file.write_all(&chunk).map_err(|e| format!("writing {archive}: {e}"))?;
    }

    on_stage(InstallStage::Verifying);
    verify_sha256sums_file(&sums_text, label, &archive_path)?;

    on_stage(InstallStage::Extracting);
    let extracted_app = extract_verified_app(&archive_path, stage_dir)?;
    if extracted_app != staged_app {
        fs::rename(&extracted_app, staged_app)
            .map_err(|e| format!("staging extracted app to {}: {e}", staged_app.display()))?;
    }
    Ok(())
}

#[cfg(kani)]
#[path = "updater_kani.rs"]
mod kani_proofs;
