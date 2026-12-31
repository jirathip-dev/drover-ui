use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use drover_client::DEFAULT_MAX_PAGINATED_EVENTS;
use serde::{Deserialize, Serialize};

use crate::model::theme::SchemeId;

static PREFS_TMP_SEQ: AtomicU64 = AtomicU64::new(0);

pub(crate) const DEFAULT_SERVER_URL: &str = "http://127.0.0.1:7780";

pub(crate) const DEFAULT_ACTOR: &str = "desktop";

pub(crate) const DEFAULT_DONE_HOURS: u64 = 24;

pub(crate) use drover_desktop_assets::Tab;

pub(crate) const fn normalize_done_hours(hours: u64) -> u64 {
    match hours {
        72 => 72,
        168 => 168,
        _ => DEFAULT_DONE_HOURS,
    }
}

#[cfg(kani)]
#[path = "config_kani.rs"]
mod kani_proofs;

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
    pub tab: Tab,
    pub done_hours: u64,
    pub done_expanded: bool,
    pub repos_expanded: bool,
    pub epic_group: bool,
    pub jobs_paused_expanded: bool,
    pub hide_dock_when_closed: bool,
    /// Maximum number of events retained when paginating older history (`0` disables the ceiling).
    pub max_paginated_events: usize,
}

impl Default for Prefs {
    fn default() -> Self {
        Self {
            server_url: DEFAULT_SERVER_URL.to_owned(),
            actor: DEFAULT_ACTOR.to_owned(),
            scheme: SchemeId::System,
            tab: Tab::Fleet,
            done_hours: DEFAULT_DONE_HOURS,
            done_expanded: false,
            repos_expanded: false,
            epic_group: true,
            jobs_paused_expanded: false,
            hide_dock_when_closed: false,
            max_paginated_events: DEFAULT_MAX_PAGINATED_EVENTS,
        }
    }
}

impl Prefs {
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

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct LaunchOverrides {
    pub server_url: Option<String>,
    pub actor: Option<String>,
}

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct OriginToken {
    pub origin: String,
    pub token: String,
}

impl OriginToken {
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

#[derive(Debug, Clone, PartialEq, Eq)]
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
    pub(crate) fn effective_server_url(&self) -> &str {
        self.overrides
            .server_url
            .as_deref()
            .unwrap_or(&self.saved_prefs.server_url)
    }

    pub(crate) fn token_for_effective_url(&self) -> Option<&str> {
        let url = self.effective_server_url();
        self.credential.as_ref().and_then(|cred| cred.for_url(url))
    }

    pub(crate) fn client_config(&self) -> drover_client::ClientConfig {
        let url = self.effective_server_url();
        let mut cfg = drover_client::ClientConfig::new(url);
        cfg.bearer_token = self.token_for_effective_url().map(str::to_owned);
        cfg
    }

    pub(crate) fn startup_warning(&self) -> Option<String> {
        let warnings: Vec<_> = [&self.prefs_warning, &self.token_warning]
            .into_iter()
            .flatten()
            .map(String::as_str)
            .collect();
        (!warnings.is_empty()).then(|| warnings.join(" · "))
    }

    #[cfg(test)]
    pub(crate) fn effective_actor(&self) -> &str {
        self.overrides.actor.as_deref().unwrap_or(&self.saved_prefs.actor)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum CliOutcome {
    Run(Box<LaunchConfig>),
    Help(String),
    Version(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PrefsLoad {
    pub prefs: Prefs,
    pub warning: Option<String>,
    /// `false` when an existing prefs file could not be read or backed up before reset, pausing automatic saves so the original file is not overwritten with defaults.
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

pub(crate) const CLI_HELP: &str = "Usage: drover-desktop [--url <URL>] [--actor <NAME>] [-V|--version]\n\nEnvironment:\n  DROVER_URL              Base URL of the Drover server (default: http://127.0.0.1:7780)\n  DROVER_TOKEN            Optional Bearer token for authenticated proxies (pass via env, not argv)\n  DROVER_TOKEN_ORIGIN     Server origin (scheme://host[:port]) that DROVER_TOKEN is bound to\n  DROVER_ACTOR            Actor name recorded on write mutations (default: desktop)\n  DROVER_NO_UPDATE_CHECK  Set to any value to disable the silent startup GitHub Releases check\n";

pub(crate) fn default_prefs_path() -> Option<PathBuf> {
    config_dir().map(|dir| dir.join("prefs.json"))
}

pub(crate) fn default_cache_path() -> Option<PathBuf> {
    config_dir().map(|dir| dir.join("snapshot.json"))
}

fn config_dir() -> Option<PathBuf> {
    let home = std::env::var_os("HOME").filter(|home| !home.is_empty())?;
    Some(PathBuf::from(home).join(".config").join("drover-desktop"))
}

pub(crate) fn corrupt_backup_path(path: &Path) -> PathBuf {
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("prefs.json");
    path.with_file_name(format!("{name}.corrupt"))
}

fn parse_prefs_object(map: &mut serde_json::Map<String, serde_json::Value>) -> (Prefs, Vec<&'static str>) {
    let mut prefs = Prefs::default();
    let mut invalid = Vec::new();
    macro_rules! read {
        ($($field:ident),+) => {$(
            match map.remove(stringify!($field)).map(serde_json::from_value) {
                Some(Ok(value)) => prefs.$field = value,
                Some(Err(_)) => invalid.push(stringify!($field)),
                None => {}
            }
        )+};
    }
    read!(server_url, actor, scheme, tab, done_hours, done_expanded);
    read!(repos_expanded, epic_group, jobs_paused_expanded);
    read!(hide_dock_when_closed, max_paginated_events);
    prefs.sanitize();
    (prefs, invalid)
}

pub(crate) fn load_prefs_checked(path: &Path) -> PrefsLoad {
    let shown = path.display();
    let reset = |warning, can_persist| PrefsLoad {
        prefs: Prefs::default(),
        warning: Some(warning),
        can_persist,
    };
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return PrefsLoad::default(),
        Err(err) => return reset(format!("failed to read {shown}: {err} (auto-save paused)"), false),
    };
    if let Ok(mut map) = serde_json::from_slice(&bytes) {
        let (prefs, invalid) = parse_prefs_object(&mut map);
        let warning =
            (!invalid.is_empty()).then(|| format!("ignored unknown prefs value(s) in {shown}: {}", invalid.join(", ")));
        return PrefsLoad {
            prefs,
            warning,
            can_persist: true,
        };
    }
    let backup = corrupt_backup_path(path);
    if std::fs::rename(path, &backup).is_ok() || std::fs::copy(path, &backup).is_ok() {
        reset(format!("damaged prefs backed up to {}", backup.display()), true)
    } else {
        reset(
            format!("damaged prefs at {shown} could not be backed up (auto-save paused)"),
            false,
        )
    }
}

#[cfg(test)]
pub(crate) fn load_prefs(path: &Path) -> Prefs {
    load_prefs_checked(path).prefs
}

pub(crate) fn save_prefs(path: &Path, prefs: &Prefs) -> Result<(), String> {
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent).map_err(|err| err.to_string())?;
    }
    let json = serde_json::to_vec_pretty(prefs).map_err(|err| err.to_string())?;
    let tmp_path = prefs_temp_sibling(path);
    let write = || -> std::io::Result<()> {
        let mut file = std::fs::File::create(&tmp_path)?;
        file.write_all(&json)?;
        file.sync_all()?;
        std::fs::rename(&tmp_path, path)
    };
    write().map_err(|err| {
        std::fs::remove_file(&tmp_path).ok();
        err.to_string()
    })
}

pub(crate) fn save_prefs_if_allowed(path: &Path, prefs: &Prefs, can_persist: bool) -> Result<bool, String> {
    if can_persist {
        save_prefs(path, prefs)?;
    }
    Ok(can_persist)
}

fn prefs_temp_sibling(path: &Path) -> PathBuf {
    let seq = PREFS_TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let pid = std::process::id();
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("prefs.json");
    path.with_file_name(format!(".{name}.{pid}.{seq}.tmp"))
}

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
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        let mut value = || rest.next().ok_or_else(|| format!("missing value for {arg}"));
        match arg.as_str() {
            "-h" | "--help" => return Ok(CliOutcome::Help(CLI_HELP.to_owned())),
            "-V" | "--version" => {
                let ver = crate::model::updater::BuildInfo::current().display_version();
                return Ok(CliOutcome::Version(format!("drover-desktop {ver}")));
            }
            "--url" | "--server" => cli_url = non_blank(value()?),
            "--actor" => actor = non_blank(value()?),
            other if other == "--token" || other.starts_with("--token=") => {
                return Err(
                    "passing bearer tokens via --token exposes them in process listings; set DROVER_TOKEN instead"
                        .to_owned(),
                );
            }
            other => return Err(format!("unknown argument: {other}")),
        }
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
    let Some(token) = env_token.and_then(non_blank) else {
        return (None, None);
    };
    let (origin, mismatch) = match (env_token_origin, env_url, cli_url) {
        (Some(origin), ..) => (origin, ": DROVER_TOKEN_ORIGIN does not match target server origin"),
        (_, Some(url), Some(_)) => (url, ": --url origin differs from DROVER_URL"),
        (_, Some(url), None) => (url, ": DROVER_URL is not a valid server origin"),
        (_, None, Some(url)) => (url, ": --url is not a valid server origin"),
        _ => ("", " without DROVER_URL, --url, or DROVER_TOKEN_ORIGIN"),
    };
    let bound = OriginToken::bind(origin, token).filter(|bound| bound.for_url(effective_url).is_some());
    let warning = bound.is_none().then(|| format!("ignoring DROVER_TOKEN{mismatch}"));
    (bound, warning)
}

fn non_blank(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cli_version_flag_outputs_drover_desktop_version() {
        for flag in ["-V", "--version"] {
            let out = parse_launch(&[flag.to_owned()], None, None, None, None, Prefs::default(), None, None)
                .expect("parse --version");
            match out {
                CliOutcome::Version(s) => assert!(s.starts_with("drover-desktop "), "unexpected version: {s}"),
                other => panic!("expected CliOutcome::Version, got {other:?}"),
            }
        }
    }

    #[test]
    fn prefs_sanitize_restores_blank_fields_and_is_idempotent() {
        for (url, actor, hours) in [
            ("", " ", 0_u64),
            (" ", "", 72),
            ("http://h:1", "me", 168),
            ("http://h:1", "me", 99),
        ] {
            let mut prefs = Prefs {
                server_url: url.to_owned(),
                actor: actor.to_owned(),
                done_hours: hours,
                ..Prefs::default()
            };
            prefs.sanitize();
            let want_url = if url.trim().is_empty() { DEFAULT_SERVER_URL } else { url };
            let want_actor = if actor.trim().is_empty() { DEFAULT_ACTOR } else { actor };
            assert_eq!(prefs.server_url, want_url);
            assert_eq!(prefs.actor, want_actor);
            assert_eq!(prefs.done_hours, normalize_done_hours(hours));
            let once = prefs.clone();
            prefs.sanitize();
            assert_eq!(prefs, once);
        }
    }

    #[test]
    fn prefs_that_cannot_be_flushed_never_replace_the_saved_ones() {
        let dir = std::env::temp_dir().join(format!("drover-desktop-prefs-flush-{}", std::process::id()));
        let path = dir.join("prefs.json");
        let named = |actor: &str| Prefs {
            actor: actor.to_owned(),
            ..Prefs::default()
        };
        save_prefs(&path, &named("saved")).expect("save prefs");
        assert_eq!(load_prefs(&path), named("saved"));

        let next = PREFS_TMP_SEQ.load(Ordering::Relaxed);
        for seq in next..next + 256 {
            let temp = path.with_file_name(format!(".prefs.json.{}.{seq}.tmp", std::process::id()));
            std::os::unix::fs::symlink("/dev/null", temp).expect("plant temp");
        }
        let unflushable = std::fs::File::create("/dev/null").expect("open").sync_all();
        let refused = save_prefs(&path, &named("lost"));
        assert_eq!(refused, unflushable.map_err(|err| err.to_string()));
        assert!(refused.is_err());
        assert!(std::fs::symlink_metadata(&path).expect("prefs").is_file());
        assert_eq!(load_prefs(&path), named("saved"));
        std::fs::remove_dir_all(&dir).expect("clean up");
    }
}
