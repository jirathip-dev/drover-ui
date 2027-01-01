use super::icons::{Icon, repo_host};
use super::{epic_of, event_group_kinds};

#[test]
fn an_epic_is_the_first_label_that_names_one() {
    for (labels, epic) in [
        (&["bug", "EPIC: board ", "epic:later"][..], Some("board")),
        (&["epic:", "epic: ", " epic:next"], Some("next")),
        (&["epics-are-fun", "epic"], None),
        (&[], None),
    ] {
        let owned: Vec<String> = labels.iter().map(ToString::to_string).collect();
        assert_eq!(epic_of(&owned), epic, "{labels:?}");
    }
}

#[test]
fn a_closed_group_lists_its_kinds() {
    assert_eq!(event_group_kinds("all"), Some(Vec::new()));
    assert_eq!(event_group_kinds("merges"), Some(vec!["merged".to_owned()]));
    assert_eq!(event_group_kinds("housekeep"), Some(vec!["housekeep".to_owned()]));
}

#[test]
fn a_known_repo_host_has_its_own_icon() {
    for (host, icon) in [
        ("anvil", Some(Icon::Anvil)),
        ("github", Some(Icon::Github)),
        ("gitlab", Some(Icon::Gitlab)),
        ("new-forge", None),
    ] {
        assert_eq!(repo_host(host), icon, "{host}");
    }
}
