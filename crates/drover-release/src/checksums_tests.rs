use crate::checksums::merge;

fn sums(entries: &[(char, &str)]) -> String {
    let line = |(digit, name): &(char, &str)| format!("{}  {name}\n", digit.to_string().repeat(64));
    entries.iter().map(line).collect()
}

const WEB: &str = "drover-ui-dist.tar.gz";
const DMG: &str = "Drover-build-abc1234-aarch64.dmg";
const APP: &str = "Drover-build-abc1234-aarch64.app.tar.gz";

#[test]
fn release_checksum_merge_preserves_entries_web_then_macos_and_rerun() {
    let web = sums(&[('a', WEB)]);
    let after_macos = merge(&sums(&[('c', DMG), ('d', APP)]), Some(&web)).expect("merge macos");
    assert_eq!(after_macos, sums(&[('d', APP), ('c', DMG), ('a', WEB)]));
    let after_web_rerun = merge(&sums(&[('b', WEB)]), Some(&after_macos)).expect("merge web again");
    assert_eq!(after_web_rerun, sums(&[('d', APP), ('c', DMG), ('b', WEB)]));
}

#[test]
fn release_checksum_merge_preserves_entries_macos_then_web_and_rerun() {
    let initial = merge(&sums(&[('c', DMG), ('d', APP)]), None).expect("first publication");
    let after_web = merge(&sums(&[('a', WEB)]), Some(&initial)).expect("merge web");
    assert_eq!(after_web, sums(&[('d', APP), ('c', DMG), ('a', WEB)]));
    let after_macos_rerun = merge(&sums(&[('e', DMG), ('f', APP)]), Some(&after_web)).expect("merge macos again");
    assert_eq!(after_macos_rerun, sums(&[('f', APP), ('e', DMG), ('a', WEB)]));
}

#[test]
fn a_binary_or_dotted_name_replaces_the_same_file_and_published_lines_without_a_name_are_dropped() {
    let published = format!("{}\nlonely\n\n{}", sums(&[('a', WEB)]), sums(&[('b', DMG)]));
    let digest = "c".repeat(64);
    for name in ["*", "./", "*./", "**", "***./"].map(|mark| format!("{mark}{WEB}")) {
        let new = format!("{digest} {name}\n\n");
        let merged = merge(&new, Some(&published)).expect("merge");
        assert_eq!(merged, format!("{}{digest} {name}\n", sums(&[('b', DMG)])));
    }
}

#[test]
fn bug_207_a_new_manifest_is_taken_whole_or_refused() {
    let (good, digest) = (sums(&[('a', WEB)]), "c".repeat(64));
    let published = sums(&[('b', DMG)]);
    let refused = |new: &str| {
        let alone = merge(new, None).expect_err(new);
        assert_eq!(merge(new, Some(&published)), Err(alone.clone()), "{new:?}");
        alone
    };
    for empty in ["", "\n\n", " \n"] {
        assert_eq!(refused(empty), "no checksums");
    }
    for bad in [
        "bad".to_owned(),
        digest.clone(),
        format!("{}  {DMG}", &digest[1..]),
        format!("{digest}c  {DMG}"),
        format!("{}g  {DMG}", &digest[1..]),
        format!("{digest}  {DMG} more"),
        format!("{digest}  *"),
        format!("{digest}  **"),
        format!("{digest}  * {DMG}"),
        format!("{digest}  ./"),
    ] {
        for new in [format!("{bad}\n"), format!("{good}{bad}\n"), format!("{bad}\n{good}")] {
            assert_eq!(refused(&new), format!("malformed checksum line {bad:?}"));
        }
    }
    for mark in ["", "*", "**", "./", "*./", "**./"] {
        let twice = format!("{good}{digest} {mark}{WEB}\n");
        assert_eq!(refused(&twice), format!("two checksums for {WEB}"));
    }
}

#[test]
fn bug_207_a_published_name_is_read_as_the_updater_reads_it() {
    let [old, other] = ["f", "e"].map(|digit| digit.repeat(64));
    for mark in ["*", "**", "./", "**./"] {
        let published = format!("{old} {mark}{APP}\n{other}  {APP}\n{}", sums(&[('b', DMG)]));
        let replaced = merge(&sums(&[('c', APP)]), Some(&published)).expect("replace");
        assert_eq!(replaced, sums(&[('c', APP), ('b', DMG)]), "{mark}");
        let untouched = merge(&sums(&[('a', WEB)]), Some(&published)).expect("keep");
        assert_eq!(untouched, published + &sums(&[('a', WEB)]), "{mark}");
    }
}
