use std::path::{Path, PathBuf};

use super::config::{
    CliOutcome, LaunchConfig, OriginToken, Prefs, default_cache_path, default_prefs_path, load_prefs_checked,
    normalize_done_hours, parse_launch, save_prefs_if_allowed,
};
use super::login_item::LoginItem;

struct Dir(PathBuf);

impl Dir {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("drover-config-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("temp dir");
        Self(dir)
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        drop(std::fs::remove_dir_all(&self.0));
    }
}

#[derive(Clone, Copy, Default)]
struct Env {
    url: Option<&'static str>,
    token: Option<&'static str>,
    origin: Option<&'static str>,
}

fn launch(args: &[&str], env: Env) -> Result<CliOutcome, String> {
    let args: Vec<String> = args.iter().map(|&arg| arg.to_owned()).collect();
    let saved = Prefs::default();
    parse_launch(&args, env.url, env.token, env.origin, None, saved, None, None)
}

fn started(args: &[&str], env: Env) -> LaunchConfig {
    match launch(args, env) {
        Ok(CliOutcome::Run(config)) => *config,
        other => panic!("expected a launch, got {other:?}"),
    }
}

#[test]
fn a_token_that_cannot_be_used_says_which_setting_disagrees() {
    let (a, b) = ("http://host-a:7780", "http://host-b:7780");
    let url = |url| Env {
        url,
        token: Some("t0"),
        origin: None,
    };
    let origin = |origin| Env {
        origin: Some(origin),
        ..url(Some(a))
    };
    for (args, env, bound, warning) in [
        (vec![], url(Some(a)), true, None),
        (vec!["--url", a], url(Some(a)), true, None),
        (vec!["--url", b], url(None), true, None),
        (vec![], origin(a), true, None),
        (
            vec![],
            origin(b),
            false,
            Some("ignoring DROVER_TOKEN: DROVER_TOKEN_ORIGIN does not match target server origin"),
        ),
        (
            vec!["--url", b],
            url(Some(a)),
            false,
            Some("ignoring DROVER_TOKEN: --url origin differs from DROVER_URL"),
        ),
        (
            vec![],
            url(Some("not a url")),
            false,
            Some("ignoring DROVER_TOKEN: DROVER_URL is not a valid server origin"),
        ),
        (
            vec!["--url", "not a url"],
            url(None),
            false,
            Some("ignoring DROVER_TOKEN: --url is not a valid server origin"),
        ),
        (
            vec![],
            url(None),
            false,
            Some("ignoring DROVER_TOKEN without DROVER_URL, --url, or DROVER_TOKEN_ORIGIN"),
        ),
        (vec![], Env::default(), false, None),
    ] {
        let config = started(&args, env);
        assert_eq!(config.credential.is_some(), bound, "{args:?}");
        assert_eq!(config.token_warning.as_deref(), warning, "{args:?}");
        assert_eq!(config.client_config().bearer_token.as_deref(), bound.then_some("t0"));
    }
}

#[test]
fn an_argument_is_refused_with_its_own_reason() {
    let refused = |arg: &str| launch(&[arg], Env::default()).expect_err("refused");
    let secret = "passing bearer tokens via --token exposes them in process listings; set DROVER_TOKEN instead";
    assert_eq!(refused("--token"), secret);
    assert_eq!(refused("--token=t0"), secret);
    assert_eq!(refused("--tokens"), "unknown argument: --tokens");
    assert_eq!(refused("--fast"), "unknown argument: --fast");
    assert_eq!(refused("--url"), "missing value for --url");
}

#[test]
fn startup_warnings_join_and_stay_away_when_there_are_none() {
    let mut config = started(&[], Env::default());
    let mut shown = |prefs: Option<&str>, token: Option<&str>| {
        config.prefs_warning = prefs.map(str::to_owned);
        config.token_warning = token.map(str::to_owned);
        config.startup_warning()
    };
    assert_eq!(shown(None, None), None);
    assert_eq!(shown(Some("a"), None).as_deref(), Some("a"));
    assert_eq!(shown(None, Some("b")).as_deref(), Some("b"));
    assert_eq!(shown(Some("a"), Some("b")).as_deref(), Some("a · b"));
}

#[test]
fn a_debug_print_never_shows_the_token() {
    let token = OriginToken::bind("http://host-a:7780/board", " t0 ").expect("bound");
    assert_eq!(
        format!("{token:?}"),
        r#"OriginToken { origin: "http://host-a:7780", token: "[REDACTED]" }"#
    );
}

#[test]
fn the_files_live_in_the_home_config_folder() {
    let home = PathBuf::from(std::env::var_os("HOME").expect("a home folder"));
    let folder = home.join(".config/drover-desktop");
    assert_eq!(default_prefs_path(), Some(folder.join("prefs.json")));
    assert_eq!(default_cache_path(), Some(folder.join("snapshot.json")));
}

#[test]
fn a_missing_file_is_a_first_start_and_an_unreadable_one_pauses_saving() {
    let dir = Dir::new("load");
    let first = load_prefs_checked(&dir.0.join("prefs.json"));
    assert_eq!(
        (first.prefs, first.warning, first.can_persist),
        (Prefs::default(), None, true)
    );
    let unreadable = load_prefs_checked(&dir.0);
    let warning = unreadable.warning.expect("a warning");
    assert!(warning.starts_with("failed to read") && warning.ends_with("(auto-save paused)"));
    assert!(!unreadable.can_persist);
}

#[test]
fn prefs_are_written_only_when_that_is_allowed() {
    let dir = Dir::new("save");
    let path = dir.0.join("deeper/prefs.json");
    let prefs = Prefs {
        done_hours: 168,
        ..Prefs::default()
    };
    assert_eq!(save_prefs_if_allowed(&path, &prefs, false), Ok(false));
    assert!(!path.exists());
    assert_eq!(save_prefs_if_allowed(&path, &prefs, true), Ok(true));
    assert_eq!(load_prefs_checked(&path).prefs, prefs);
    assert!(save_prefs_if_allowed(Path::new("/dev/null/prefs.json"), &prefs, true).is_err());
}

#[test]
fn only_a_day_three_days_or_a_week_is_a_done_window() {
    for hours in 0..=200 {
        let want = if [24, 72, 168].contains(&hours) { hours } else { 24 };
        assert_eq!(normalize_done_hours(hours), want);
    }
}

#[test]
fn a_login_item_that_cannot_be_removed_says_so() {
    let home = Dir::new("login");
    let item = LoginItem::new(&home.0, Path::new("/Applications/Drover.app")).expect("installed");
    assert!(item.set_enabled(false).is_ok(), "nothing to remove");
    let plist = home
        .0
        .join("Library/LaunchAgents/com.jirathip.drover.desktop.login.plist/nested");
    std::fs::create_dir_all(plist).expect("a folder in the way");
    assert!(item.set_enabled(false).is_err());
    assert!(item.set_enabled(true).is_err() && !item.is_enabled());
}
