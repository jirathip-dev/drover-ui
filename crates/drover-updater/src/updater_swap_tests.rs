use super::*;
use crate::updater_tests::fresh_temp_dir;

#[test]
fn the_journal_is_replaced_only_after_the_new_one_is_flushed() {
    let dir = fresh_temp_dir("journal-flush");
    let uid = probe_effective_uid(&dir).expect("uid");
    let journal = dir.join("journal.json");
    let stored = || serde_json::from_slice::<String>(&fs::read(&journal).expect("read journal")).expect("json");
    let files = || fs::read_dir(&dir).expect("list").count();
    write_json_atomic_private(&journal, &"prepared", uid).expect("first journal");
    assert_eq!((stored().as_str(), files()), ("prepared", 1));

    let refused = write_json_atomic_private_with(&journal, &"lost", uid, |_| Err(io::Error::other("disk full")));
    assert!(refused.expect_err("flush failed").contains("disk full"));
    assert_eq!((stored().as_str(), files()), ("prepared", 1));

    write_json_atomic_private_with(&journal, &"committed", uid, |file| {
        assert_eq!((stored().as_str(), files()), ("prepared", 2));
        assert_eq!(file.metadata()?.len(), 11);
        file.sync_all()
    })
    .expect("flushed journal");
    assert_eq!((stored().as_str(), files()), ("committed", 1));
    drop(fs::remove_dir_all(&dir));
}
