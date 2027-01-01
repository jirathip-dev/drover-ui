use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use proptest::prelude::*;
use proptest::sample::select;
use serde_json::{Value, json};

use super::config::{
    CliOutcome, LaunchConfig, OriginToken, Prefs, Tab, corrupt_backup_path, load_prefs_checked, parse_launch,
    save_prefs, save_prefs_if_allowed,
};
use super::theme::SchemeId;

static NEXT: AtomicU64 = AtomicU64::new(0);

struct Folder(PathBuf);

impl Folder {
    fn new() -> Self {
        let name = format!(
            "drover-prefs-props-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        );
        let dir = std::env::temp_dir().join(name);
        std::fs::create_dir_all(&dir).expect("folder");
        Self(dir)
    }

    fn prefs(&self) -> PathBuf {
        self.0.join("prefs.json")
    }

    fn names(&self) -> Vec<String> {
        let entries = std::fs::read_dir(&self.0).expect("list");
        let mut names: Vec<_> = entries
            .map(|entry| entry.expect("entry").file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
}

fn prefs() -> impl Strategy<Value = Prefs> {
    let scheme = select(vec![SchemeId::System, SchemeId::CleanLight, SchemeId::CleanDark]);
    let tab = select(vec![Tab::Fleet, Tab::Queue, Tab::Events, Tab::Lanes]);
    (
        ("\\PC{0,12}", "\\PC{0,8}"),
        scheme,
        tab,
        0..200_u64,
        any::<[bool; 5]>(),
        any::<usize>(),
    )
        .prop_map(
            |((server_url, actor), scheme, tab, done_hours, [done, repos, epic, jobs, dock], max)| Prefs {
                server_url,
                actor,
                scheme,
                tab,
                done_hours,
                done_expanded: done,
                repos_expanded: repos,
                epic_group: epic,
                jobs_paused_expanded: jobs,
                hide_dock_when_closed: dock,
                max_paginated_events: max,
            },
        )
}

fn sane(mut prefs: Prefs) -> Prefs {
    prefs.sanitize();
    prefs
}

fn junk() -> impl Strategy<Value = Value> {
    prop_oneof![
        Just(Value::Null),
        any::<i64>().prop_map(|n| json!(n)),
        "\\PC{0,6}".prop_map(|text| json!(text)),
        Just(json!([1, 2])),
        Just(json!({ "a": 1 })),
    ]
}

fn url() -> impl Strategy<Value = String> {
    let host = select(vec!["host-a.example", "host-b.example"]);
    let port = select(vec!["", ":80", ":443", ":7780"]);
    (
        select(vec!["http", "https"]),
        host,
        port,
        select(vec!["", "/", "/board"]),
    )
        .prop_map(|(scheme, host, port, path)| format!("{scheme}://{host}{port}{path}"))
}

fn spaced(inner: impl Strategy<Value = String>) -> impl Strategy<Value = String> {
    (select(vec!["", " ", "\t"]), inner, select(vec!["", "  "])).prop_map(|(a, text, b)| format!("{a}{text}{b}"))
}

fn setting() -> impl Strategy<Value = Option<String>> {
    let value = prop_oneof![4 => url(), 1 => Just(String::new()), 1 => Just("not a url".to_owned())];
    prop::option::of(spaced(value))
}

fn launch(args: &[String], env: [Option<&str>; 4], saved: Prefs) -> Result<LaunchConfig, String> {
    let [url, token, origin, actor] = env;
    match parse_launch(args, url, token, origin, actor, saved, None, None)? {
        CliOutcome::Run(config) => Ok(*config),
        other => Err(format!("{other:?}")),
    }
}

fn said(value: Option<&str>) -> Option<&str> {
    value.map(str::trim).filter(|text| !text.is_empty())
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(128))]

    #[test]
    fn prop_saved_prefs_come_back_and_leave_no_other_file(first in prefs(), second in prefs(), allowed in any::<bool>()) {
        let folder = Folder::new();
        let path = folder.prefs();
        prop_assert_eq!(save_prefs(&path, &first), Ok(()));
        prop_assert_eq!(load_prefs_checked(&path).prefs, sane(first.clone()));
        prop_assert_eq!(save_prefs_if_allowed(&path, &second, allowed), Ok(allowed));
        let loaded = load_prefs_checked(&path);
        prop_assert_eq!(loaded.prefs, sane(if allowed { second } else { first }));
        prop_assert!(loaded.warning.is_none() && loaded.can_persist);
        prop_assert_eq!(folder.names(), ["prefs.json"]);
    }

    #[test]
    fn prop_one_bad_field_never_costs_the_others(saved in prefs(), field in any::<prop::sample::Index>(), bad in junk()) {
        let whole = serde_json::to_value(&saved).unwrap();
        let names: Vec<String> = whole.as_object().unwrap().keys().cloned().collect();
        let name = field.get(&names);
        let mut broken = whole.clone();
        broken[name] = bad.clone();
        let fits = serde_json::from_value::<Prefs>(json!({ name: bad })).is_ok();

        let folder = Folder::new();
        std::fs::write(folder.prefs(), serde_json::to_vec(&broken).unwrap()).unwrap();
        let loaded = load_prefs_checked(&folder.prefs());
        prop_assert!(loaded.can_persist);
        prop_assert_eq!(loaded.warning.is_none(), fits);
        prop_assert!(loaded.warning.is_none_or(|text| text.ends_with(name.as_str())));
        let kept = serde_json::to_value(&loaded.prefs).unwrap();
        let wanted = serde_json::to_value(sane(saved)).unwrap();
        for other in names.iter().filter(|other| *other != name) {
            prop_assert_eq!(&kept[other], &wanted[other]);
        }
    }

    #[test]
    fn prop_a_damaged_file_is_kept_beside_the_new_one(bytes in prop::collection::vec(any::<u8>(), 0..60)) {
        prop_assume!(serde_json::from_slice::<serde_json::Map<String, Value>>(&bytes).is_err());
        let folder = Folder::new();
        let path = folder.prefs();
        std::fs::write(&path, &bytes).unwrap();
        let loaded = load_prefs_checked(&path);
        prop_assert_eq!(loaded.prefs, Prefs::default());
        prop_assert!(loaded.can_persist && loaded.warning.is_some());
        prop_assert_eq!(std::fs::read(corrupt_backup_path(&path)).unwrap(), bytes);
    }

    #[test]
    fn prop_a_token_goes_only_to_the_server_it_was_given_for(
        cli in setting(), env_url in setting(), origin in setting(), saved in url(),
        token in spaced("[a-z]{0,6}".prop_map(String::from)), other in url(),
    ) {
        let args: Vec<String> = cli.iter().flat_map(|url| ["--url".to_owned(), url.clone()]).collect();
        let saved = Prefs { server_url: saved, ..Prefs::default() };
        let env = [env_url.as_deref(), Some(token.as_str()), origin.as_deref(), None];
        let config = launch(&args, env, saved.clone()).unwrap();
        let (cli, env_url, origin) = (said(cli.as_deref()), said(env_url.as_deref()), said(origin.as_deref()));
        prop_assert_eq!(config.effective_server_url(), cli.or(env_url).unwrap_or(&saved.server_url));
        prop_assert_eq!(config.saved_prefs.clone(), saved);

        let given_for = origin.or(env_url).or(cli).and_then(drover_client::server_origin);
        let target = drover_client::server_origin(config.effective_server_url());
        let sent = given_for.filter(|given| target.as_ref() == Some(given) && !token.trim().is_empty());
        prop_assert_eq!(config.token_for_effective_url(), sent.as_ref().map(|_| token.trim()));
        prop_assert_eq!(config.token_warning.is_some(), sent.is_none() && !token.trim().is_empty());
        let elsewhere = config.credential.as_ref().and_then(|bound| bound.for_url(&other));
        prop_assert!(elsewhere.is_none() || drover_client::server_origin(&other) == sent);
        let printed = format!("{:?}", OriginToken::bind(&other, "hunter2"));
        prop_assert!(!printed.contains("hunter2"));
    }

    #[test]
    fn prop_a_token_on_the_command_line_is_always_refused(
        before in prop::collection::vec(select(vec!["--actor", "--url"]), 0..3), glued in any::<bool>(),
    ) {
        let mut args: Vec<String> = before.iter().flat_map(|flag| [(*flag).to_owned(), "x".to_owned()]).collect();
        args.extend(if glued { vec!["--token=abc".to_owned()] } else { vec!["--token".to_owned(), "abc".to_owned()] });
        let refused = launch(&args, [None; 4], Prefs::default());
        prop_assert!(refused.is_err_and(|text| text.contains("DROVER_TOKEN") && !text.contains("abc")));
    }

    #[test]
    fn prop_a_backup_stays_in_the_same_folder(name in "[a-z.]{1,12}") {
        let path = Path::new("/home/user/.config").join(format!("p{name}"));
        let backup = corrupt_backup_path(&path);
        prop_assert_eq!(backup.parent(), path.parent());
        prop_assert!(backup != path);
    }
}
