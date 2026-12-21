//! CLI arguments, environment overrides, and persisted desktop preferences (`~/.config/drover-desktop/prefs.json`).

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use drover_client::DEFAULT_MAX_PAGINATED_EVENTS;
use serde::{Deserialize, Serialize};

use crate::model::theme::{PackId, SchemeId};

static PREFS_TMP_SEQ: AtomicU64 = AtomicU64::new(0);

/// Default local Drover server URL matching `drover serve --bind 127.0.0.1:7780`.
pub(crate) const DEFAULT_SERVER_URL: &str = "http://127.0.0.1:7780";

/// Default actor identifier recorded on write operations.
pub(crate) const DEFAULT_ACTOR: &str = "desktop";

/// Default lookback window in hours for the Queue `done` section (`24h`, `72h`, `168h`).
pub(crate) const DEFAULT_DONE_HOURS: u64 = 24;

/// Top-level primary tabs matching the 4-tab Web UI bottom navigation.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Tab {
    #[default]
    Queue,
    Events,
    Lanes,
    Jobs,
}

impl Tab {
    /// Short display label matching Web UI navigation.
    #[must_use]
    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::Queue => "queue",
            Self::Events => "events",
            Self::Lanes => "lanes",
            Self::Jobs => "jobs",
        }
    }
}

/// Scene sky lighting mode for outdoor scenes (`A`, `day`, `night`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum SceneLight {
    #[default]
    Auto,
    Day,
    Night,
}

impl SceneLight {
    /// Cycles `auto -> day -> night -> auto`, matching the Web UI header toggle.
    #[must_use]
    pub(crate) const fn next(self) -> Self {
        match self {
            Self::Auto => Self::Day,
            Self::Day => Self::Night,
            Self::Night => Self::Auto,
        }
    }

    /// Short header badge label.
    #[must_use]
    pub(crate) const fn badge(self) -> &'static str {
        match self {
            Self::Auto => "A",
            Self::Day => "day",
            Self::Night => "night",
        }
    }
}

/// Normalizes a `done` lookback window to one of the supported values (`24`, `72`, `168`).
#[must_use]
pub(crate) const fn normalize_done_hours(hours: u64) -> u64 {
    match hours {
        72 => 72,
        168 => 168,
        _ => DEFAULT_DONE_HOURS,
    }
}

#[cfg(kani)]
mod kani_proofs {
    use super::*;

    #[kani::proof]
    fn verify_normalize_done_hours_idempotent_and_closed() {
        let hours: u64 = kani::any();
        let norm = normalize_done_hours(hours);
        assert!(matches!(norm, 24 | 72 | 168));
        assert_eq!(normalize_done_hours(norm), norm);
        if matches!(hours, 24 | 72 | 168) {
            assert_eq!(norm, hours);
        }
    }

    #[kani::proof]
    fn verify_scene_light_exact_three_cycle() {
        let idx: u8 = kani::any();
        kani::assume(idx < 3);
        let start = match idx {
            0 => SceneLight::Auto,
            1 => SceneLight::Day,
            _ => SceneLight::Night,
        };
        let step1 = start.next();
        let step2 = step1.next();
        let step3 = step2.next();
        assert_ne!(step1, start);
        assert_ne!(step2, start);
        assert_ne!(step1, step2);
        assert_eq!(step3, start);
    }
}

/// Persistent desktop preferences saved to `~/.config/drover-desktop/prefs.json`.
#[allow(
    clippy::struct_excessive_bools,
    reason = "persisted UI disclosure toggles mirror Web localStorage keys"
)]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Prefs {
    pub server_url: String,
    pub actor: String,
    pub scheme: SchemeId,
    pub pack: PackId,
    pub tab: Tab,
    pub scene_open: bool,
    pub scene_light: SceneLight,
    pub done_hours: u64,
    pub done_expanded: bool,
    pub repos_expanded: bool,
    pub epic_group: bool,
    pub jobs_paused_expanded: bool,
    /// Maximum number of events retained when paginating older history (`0` disables the ceiling).
    pub max_paginated_events: usize,
}

impl Default for Prefs {
    fn default() -> Self {
        Self {
            server_url: DEFAULT_SERVER_URL.to_owned(),
            actor: DEFAULT_ACTOR.to_owned(),
            scheme: SchemeId::CleanDark,
            pack: PackId::Farm,
            tab: Tab::Queue,
            scene_open: false,
            scene_light: SceneLight::Auto,
            done_hours: DEFAULT_DONE_HOURS,
            done_expanded: false,
            repos_expanded: false,
            epic_group: true,
            jobs_paused_expanded: false,
            max_paginated_events: DEFAULT_MAX_PAGINATED_EVENTS,
        }
    }
}

impl Prefs {
    /// Normalizes blank or out-of-range fields back to safe defaults.
    pub(crate) fn sanitize(&mut self) {
        if self.server_url.trim().is_empty() {
            DEFAULT_SERVER_URL.clone_into(&mut self.server_url);
        }
        if self.actor.trim().is_empty() {
            DEFAULT_ACTOR.clone_into(&mut self.actor);
        }
        self.done_hours = normalize_done_hours(self.done_hours);
    }
}

/// Session-only CLI/environment overrides kept separate from persisted [`Prefs`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct LaunchOverrides {
    pub server_url: Option<String>,
    pub actor: Option<String>,
}

/// Bearer token explicitly bound to one canonical server origin (`scheme://host[:port]`).
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct OriginToken {
    pub origin: String,
    pub token: String,
}

impl OriginToken {
    /// Binds `token` to the canonical origin of `url`, returning `None` if `token` is blank or `url` is invalid.
    #[must_use]
    pub(crate) fn bind(url: &str, token: impl Into<String>) -> Option<Self> {
        let raw = token.into();
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return None;
        }
        let origin = drover_client::server_origin(url)?;
        Some(Self {
            origin,
            token: trimmed.to_owned(),
        })
    }

    /// Returns the bearer token only if `url` resolves to the exact bound origin.
    #[must_use]
    pub(crate) fn for_url(&self, url: &str) -> Option<&str> {
        (drover_client::server_origin(url).as_deref() == Some(self.origin.as_str())).then_some(self.token.as_str())
    }
}

impl std::fmt::Debug for OriginToken {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OriginToken")
            .field("origin", &self.origin)
            .field("token", &"[REDACTED]")
            .finish()
    }
}

/// Resolved launch configuration combining CLI flags, environment variables, and saved prefs.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct LaunchConfig {
    pub saved_prefs: Prefs,
    pub overrides: LaunchOverrides,
    pub credential: Option<OriginToken>,
    pub prefs_path: Option<PathBuf>,
    pub cache_path: Option<PathBuf>,
    pub prefs_warning: Option<String>,
    pub token_warning: Option<String>,
    /// `false` when an existing prefs file could not be read or backed up, preventing auto-saves from clobbering it.
    pub prefs_can_persist: bool,
}

impl LaunchConfig {
    /// Effective server URL for this session.
    #[must_use]
    pub(crate) fn effective_server_url(&self) -> &str {
        self.overrides
            .server_url
            .as_deref()
            .unwrap_or(&self.saved_prefs.server_url)
    }

    /// Returns the bearer token only if its bound origin matches [`Self::effective_server_url`].
    #[must_use]
    pub(crate) fn token_for_effective_url(&self) -> Option<&str> {
        let url = self.effective_server_url();
        self.credential.as_ref().and_then(|cred| cred.for_url(url))
    }

    /// Builds a [`drover_client::ClientConfig`] attaching the bearer token only when its origin matches.
    #[must_use]
    pub(crate) fn client_config(&self) -> drover_client::ClientConfig {
        let url = self.effective_server_url();
        let mut cfg = drover_client::ClientConfig::new(url);
        cfg.bearer_token = self.token_for_effective_url().map(str::to_owned);
        cfg
    }

    /// Combines any prefs and credential startup warnings into one display message.
    #[must_use]
    pub(crate) fn startup_warning(&self) -> Option<String> {
        match (&self.prefs_warning, &self.token_warning) {
            (Some(a), Some(b)) => Some(format!("{a} · {b}")),
            (Some(a), None) => Some(a.clone()),
            (None, Some(b)) => Some(b.clone()),
            (None, None) => None,
        }
    }

    /// Effective actor name for this session (used in tests).
    #[cfg(test)]
    #[must_use]
    pub(crate) fn effective_actor(&self) -> &str {
        self.overrides.actor.as_deref().unwrap_or(&self.saved_prefs.actor)
    }
}

impl std::fmt::Debug for LaunchConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LaunchConfig")
            .field("saved_prefs", &self.saved_prefs)
            .field("overrides", &self.overrides)
            .field("credential", &self.credential)
            .field("prefs_path", &self.prefs_path)
            .field("cache_path", &self.cache_path)
            .field("prefs_warning", &self.prefs_warning)
            .field("token_warning", &self.token_warning)
            .field("prefs_can_persist", &self.prefs_can_persist)
            .finish()
    }
}

/// Result of parsing CLI arguments.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum CliOutcome {
    Run(Box<LaunchConfig>),
    Help(String),
    Version(String),
}

/// Result of loading persisted desktop preferences from disk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PrefsLoad {
    pub prefs: Prefs,
    pub warning: Option<String>,
    /// `false` when an existing prefs file could not be read or backed up before reset,
    /// pausing automatic saves so the original file is not overwritten with defaults.
    pub can_persist: bool,
}

impl Default for PrefsLoad {
    fn default() -> Self {
        Self {
            prefs: Prefs::default(),
            warning: None,
            can_persist: true,
        }
    }
}

/// CLI usage text.
pub(crate) const CLI_HELP: &str = "Usage: drover-desktop [--url <URL>] [--actor <NAME>] [-V|--version]\n\nEnvironment:\n  DROVER_URL              Base URL of the Drover server (default: http://127.0.0.1:7780)\n  DROVER_TOKEN            Optional Bearer token for authenticated proxies (pass via env, not argv)\n  DROVER_TOKEN_ORIGIN     Server origin (scheme://host[:port]) that DROVER_TOKEN is bound to\n  DROVER_ACTOR            Actor name recorded on write mutations (default: desktop)\n  DROVER_NO_UPDATE_CHECK  Set to any value to disable the silent startup GitHub Releases check\n";

/// Default path for persisted preferences (`$HOME/.config/drover-desktop/prefs.json`).
#[must_use]
pub(crate) fn default_prefs_path() -> Option<PathBuf> {
    config_dir().map(|dir| dir.join("prefs.json"))
}

/// Default path for offline board snapshot cache (`$HOME/.config/drover-desktop/snapshot.json`).
#[must_use]
pub(crate) fn default_cache_path() -> Option<PathBuf> {
    config_dir().map(|dir| dir.join("snapshot.json"))
}

fn config_dir() -> Option<PathBuf> {
    let home = std::env::var_os("HOME")?;
    if home.is_empty() {
        return None;
    }
    Some(PathBuf::from(home).join(".config").join("drover-desktop"))
}

/// Sibling backup path used when `path` contains damaged JSON.
#[must_use]
pub(crate) fn corrupt_backup_path(path: &Path) -> PathBuf {
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("prefs.json");
    path.with_file_name(format!("{name}.corrupt"))
}

fn parse_prefs_field<T: serde::de::DeserializeOwned>(
    map: &serde_json::Map<String, serde_json::Value>,
    key: &'static str,
    target: &mut T,
    invalid: &mut Vec<&'static str>,
) {
    if let Some(val) = map.get(key) {
        match serde_json::from_value::<T>(val.clone()) {
            Ok(parsed) => *target = parsed,
            Err(_) => invalid.push(key),
        }
    }
}

fn parse_prefs_object(map: &serde_json::Map<String, serde_json::Value>) -> (Prefs, Vec<&'static str>) {
    let mut prefs = Prefs::default();
    let mut invalid = Vec::new();
    parse_prefs_field(map, "server_url", &mut prefs.server_url, &mut invalid);
    parse_prefs_field(map, "actor", &mut prefs.actor, &mut invalid);
    parse_prefs_field(map, "scheme", &mut prefs.scheme, &mut invalid);
    parse_prefs_field(map, "pack", &mut prefs.pack, &mut invalid);
    parse_prefs_field(map, "tab", &mut prefs.tab, &mut invalid);
    parse_prefs_field(map, "scene_open", &mut prefs.scene_open, &mut invalid);
    parse_prefs_field(map, "scene_light", &mut prefs.scene_light, &mut invalid);
    parse_prefs_field(map, "done_hours", &mut prefs.done_hours, &mut invalid);
    parse_prefs_field(map, "done_expanded", &mut prefs.done_expanded, &mut invalid);
    parse_prefs_field(map, "repos_expanded", &mut prefs.repos_expanded, &mut invalid);
    parse_prefs_field(map, "epic_group", &mut prefs.epic_group, &mut invalid);
    parse_prefs_field(
        map,
        "jobs_paused_expanded",
        &mut prefs.jobs_paused_expanded,
        &mut invalid,
    );
    parse_prefs_field(
        map,
        "max_paginated_events",
        &mut prefs.max_paginated_events,
        &mut invalid,
    );
    prefs.sanitize();
    (prefs, invalid)
}

/// Loads preferences from `path` resiliently:
/// - Unknown or mismatched individual field values fall back to per-field defaults without
///   resetting valid fields or renaming the file to `.corrupt`.
/// - Damaged (non-JSON or non-object) files are backed up to `.corrupt` before falling back;
///   if reading or backing up fails, `can_persist` is set to `false` so subsequent saves do not
///   silently overwrite the existing file with defaults.
#[must_use]
pub(crate) fn load_prefs_checked(path: &Path) -> PrefsLoad {
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return PrefsLoad::default(),
        Err(err) => {
            return PrefsLoad {
                prefs: Prefs::default(),
                warning: Some(format!("failed to read {}: {err} (auto-save paused)", path.display())),
                can_persist: false,
            };
        }
    };
    if let Ok(serde_json::Value::Object(map)) = serde_json::from_slice::<serde_json::Value>(&bytes) {
        let (prefs, invalid) = parse_prefs_object(&map);
        let warning = (!invalid.is_empty()).then(|| {
            format!(
                "ignored unknown prefs value(s) in {}: {}",
                path.display(),
                invalid.join(", ")
            )
        });
        PrefsLoad {
            prefs,
            warning,
            can_persist: true,
        }
    } else {
        let backup = corrupt_backup_path(path);
        let moved = std::fs::rename(path, &backup).is_ok() || std::fs::copy(path, &backup).is_ok();
        let (warning, can_persist) = if moved {
            (format!("damaged prefs backed up to {}", backup.display()), true)
        } else {
            (
                format!(
                    "damaged prefs at {} could not be backed up (auto-save paused)",
                    path.display()
                ),
                false,
            )
        };
        PrefsLoad {
            prefs: Prefs::default(),
            warning: Some(warning),
            can_persist,
        }
    }
}

/// Loads preferences from `path`, falling back to defaults if missing or malformed.
#[cfg(test)]
#[must_use]
pub(crate) fn load_prefs(path: &Path) -> Prefs {
    load_prefs_checked(path).prefs
}

/// Atomically persists preferences to `path` via a sibling temp file + rename, creating parent directories when needed.
pub(crate) fn save_prefs(path: &Path, prefs: &Prefs) -> Result<(), String> {
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent).map_err(|err| err.to_string())?;
    }
    let json = serde_json::to_vec_pretty(prefs).map_err(|err| err.to_string())?;
    let tmp_path = prefs_temp_sibling(path);
    let write_res = (|| -> std::io::Result<()> {
        let mut file = std::fs::File::create(&tmp_path)?;
        file.write_all(&json)?;
        file.sync_all()?;
        Ok(())
    })();
    if let Err(err) = write_res {
        std::fs::remove_file(&tmp_path).ok();
        return Err(err.to_string());
    }
    std::fs::rename(&tmp_path, path).map_err(|err| {
        std::fs::remove_file(&tmp_path).ok();
        err.to_string()
    })
}

/// Persists `prefs` to `path` only when `can_persist` is `true`, preventing automatic saves from
/// overwriting an existing file that failed to load or back up at startup.
pub(crate) fn save_prefs_if_allowed(path: &Path, prefs: &Prefs, can_persist: bool) -> Result<bool, String> {
    if !can_persist {
        return Ok(false);
    }
    save_prefs(path, prefs).map(|()| true)
}

fn prefs_temp_sibling(path: &Path) -> PathBuf {
    let seq = PREFS_TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let pid = std::process::id();
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("prefs.json");
    path.with_file_name(format!(".{name}.{pid}.{seq}.tmp"))
}

/// Parses CLI flags and environment overrides on top of `saved` without mutating `saved`.
///
/// `DROVER_TOKEN` is bound to an explicit origin and never silently attached to a saved `prefs.json`
/// server URL across restarts:
/// - If `DROVER_TOKEN_ORIGIN` is set, the token is accepted only when the effective server URL has that origin.
/// - Otherwise if `DROVER_URL` is set, the token is bound to `DROVER_URL`'s origin (a different `--url` drops it).
/// - Otherwise if `--url`/`--server` is passed, the token is bound to that explicit CLI URL's origin.
/// - Otherwise (no URL override and no `DROVER_TOKEN_ORIGIN`), `DROVER_TOKEN` is ignored with a warning so changing
///   the saved server URL in Settings and restarting cannot forward the token to the new server.
#[allow(
    clippy::too_many_arguments,
    reason = "explicit CLI, environment, and prefs inputs keep launch resolution pure and testable"
)]
pub(crate) fn parse_launch(
    args: &[String],
    env_url: Option<&str>,
    env_token: Option<&str>,
    env_token_origin: Option<&str>,
    env_actor: Option<&str>,
    mut saved: Prefs,
    prefs_path: Option<PathBuf>,
    cache_path: Option<PathBuf>,
) -> Result<CliOutcome, String> {
    saved.sanitize();
    let env_url_clean = env_url.and_then(non_blank);
    let env_token_origin_clean = env_token_origin.and_then(non_blank);
    let mut cli_url: Option<String> = None;
    let mut actor = env_actor.and_then(non_blank);
    let mut idx = 0;
    while let Some(arg) = args.get(idx) {
        match arg.as_str() {
            "-h" | "--help" => return Ok(CliOutcome::Help(CLI_HELP.to_owned())),
            "-V" | "--version" => {
                let ver = crate::model::updater::BuildInfo::current().display_version();
                return Ok(CliOutcome::Version(format!("drover-desktop {ver}")));
            }
            "--url" | "--server" => {
                idx += 1;
                cli_url = non_blank(&next_flag_value(args, idx, arg)?);
            }
            "--token" => {
                return Err(
                    "passing bearer tokens via --token exposes them in process listings; set DROVER_TOKEN instead"
                        .to_owned(),
                );
            }
            "--actor" => {
                idx += 1;
                actor = non_blank(&next_flag_value(args, idx, "--actor")?);
            }
            other if other.starts_with("--token=") => {
                return Err(
                    "passing bearer tokens via --token exposes them in process listings; set DROVER_TOKEN instead"
                        .to_owned(),
                );
            }
            other => return Err(format!("unknown argument: {other}")),
        }
        idx += 1;
    }
    let overrides = LaunchOverrides {
        server_url: cli_url.clone().or_else(|| env_url_clean.clone()),
        actor,
    };
    let effective_url = overrides.server_url.as_deref().unwrap_or(&saved.server_url);
    let (credential, token_warning) = resolve_launch_credential(
        env_token,
        env_token_origin_clean.as_deref(),
        env_url_clean.as_deref(),
        cli_url.as_deref(),
        effective_url,
    );
    Ok(CliOutcome::Run(Box::new(LaunchConfig {
        saved_prefs: saved,
        overrides,
        credential,
        prefs_path,
        cache_path,
        prefs_warning: None,
        token_warning,
        prefs_can_persist: true,
    })))
}

fn resolve_launch_credential(
    env_token: Option<&str>,
    env_token_origin: Option<&str>,
    env_url: Option<&str>,
    cli_url: Option<&str>,
    effective_url: &str,
) -> (Option<OriginToken>, Option<String>) {
    let Some(raw_token) = env_token.and_then(non_blank) else {
        return (None, None);
    };
    if let Some(explicit_origin) = env_token_origin {
        if let Some(bound) = OriginToken::bind(explicit_origin, raw_token)
            && bound.for_url(effective_url).is_some()
        {
            return (Some(bound), None);
        }
        return (
            None,
            Some("ignoring DROVER_TOKEN: DROVER_TOKEN_ORIGIN does not match target server origin".to_owned()),
        );
    }
    if let Some(url) = env_url {
        if let Some(bound) = OriginToken::bind(url, raw_token)
            && bound.for_url(effective_url).is_some()
        {
            return (Some(bound), None);
        }
        let reason = if cli_url.is_some() {
            "ignoring DROVER_TOKEN: --url origin differs from DROVER_URL"
        } else {
            "ignoring DROVER_TOKEN: DROVER_URL is not a valid server origin"
        };
        return (None, Some(reason.to_owned()));
    }
    if let Some(url) = cli_url {
        if let Some(bound) = OriginToken::bind(url, raw_token)
            && bound.for_url(effective_url).is_some()
        {
            return (Some(bound), None);
        }
        return (
            None,
            Some("ignoring DROVER_TOKEN: --url is not a valid server origin".to_owned()),
        );
    }
    (
        None,
        Some("ignoring DROVER_TOKEN without DROVER_URL, --url, or DROVER_TOKEN_ORIGIN".to_owned()),
    )
}

fn non_blank(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_owned())
}

fn next_flag_value(args: &[String], idx: usize, flag: &str) -> Result<String, String> {
    args.get(idx)
        .cloned()
        .ok_or_else(|| format!("missing value for {flag}"))
}
