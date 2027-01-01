use std::cell::RefCell;
use std::os::unix::fs::symlink;

use super::*;
use crate::sim::check_all;
use crate::updater_tests::{fresh_temp_dir, write_fake_app};

const TX: &str = "7-1";
const TOKEN: &str = "token";
const STATES: [SwapState; 4] = [
    SwapState::Swapping,
    SwapState::AwaitingStartupAck,
    SwapState::Committed,
    SwapState::RollingBack,
];

struct Apps {
    dir: PathBuf,
    paths: InstallPaths,
    uid: u32,
}

impl Apps {
    fn new(prefix: &str) -> Self {
        let dir = fresh_temp_dir(prefix);
        let paths = InstallPaths::from_live_app(&dir.join("Drover.app")).expect("paths");
        let uid = fs::metadata(&dir).expect("temp dir").uid();
        Self { dir, paths, uid }
    }

    fn swap(&self, tx_id: &str, state: SwapState) -> PendingAppSwap {
        let paths = self.paths.clone();
        let record = SwapTransactionRecord {
            tx_id: tx_id.to_owned(),
            owner_pid: 7,
            live_app: paths.canonical_live_app.clone(),
            backup_app: paths.expected_backup_path(tx_id),
            staged_app: paths.expected_staged_app(tx_id),
            tag: "build-bbbbbbb".to_owned(),
            state,
            ack_token_sha256: sha256_hex(TOKEN.as_bytes()),
        };
        PendingAppSwap {
            paths,
            record,
            uid: self.uid,
            had_live: true,
        }
    }

    fn store(&self, path: &Path, value: &impl Serialize) {
        write_json_atomic_private_with(path, value, self.uid, |_| Ok(())).expect("store");
    }

    fn interrupted(&self, tx_id: &str, state: SwapState, live: Option<&str>, backup: Option<&str>) -> PendingAppSwap {
        let swap = self.swap(tx_id, state);
        self.store(&self.paths.expected_tx_file(tx_id), &swap.record);
        for (app, version) in [(&swap.record.live_app, live), (&swap.record.backup_app, backup)] {
            if let Some(version) = version {
                write_fake_app(app, version);
            }
        }
        swap
    }

    fn acknowledge(&self, tx_id: &str, token: &str) {
        let ack = SwapAckRecord {
            tx_id: tx_id.to_owned(),
            ack_token: token.to_owned(),
            ack_pid: 1,
        };
        self.store(&self.paths.expected_ack_file(TX), &ack);
    }

    fn version(&self, app: &Path) -> Option<String> {
        assert!(app.starts_with(&self.paths.canonical_parent), "{}", app.display());
        fs::read_to_string(app.join("Contents/MacOS/drover-desktop")).ok()
    }

    fn live_version(&self) -> Option<String> {
        self.version(&self.paths.canonical_live_app)
    }

    fn recover_all(&self) -> Result<usize, String> {
        recover_interrupted_swaps(&self.paths.canonical_live_app)
    }

    fn leftovers(&self) -> Vec<String> {
        let entries = fs::read_dir(&self.dir).expect("list apps").flatten();
        let names = entries.map(|entry| entry.file_name().into_string().expect("name"));
        let mut names: Vec<_> = names
            .filter(|name| !matches!(name.as_str(), "Drover.app" | ".drover-update-Drover.app.lock"))
            .collect();
        names.sort();
        names
    }
}

impl Drop for Apps {
    fn drop(&mut self) {
        drop(fs::remove_dir_all(&self.dir));
    }
}

fn check_interrupted(state: SwapState, live: Option<&str>, backup: Option<&str>, ack: Option<&str>) {
    let apps = Apps::new("interrupted");
    apps.interrupted(TX, state, live, backup);
    if let Some(token) = ack {
        apps.acknowledge(TX, token);
    }
    let settled = match state {
        SwapState::Committed => true,
        SwapState::AwaitingStartupAck => ack == Some(TOKEN),
        SwapState::Swapping | SwapState::RollingBack => false,
    };
    let (version, restored) = match (live, backup) {
        (Some(new), Some(_)) if settled => (Some(new), 0),
        (_, Some(old)) => (Some(old), 1),
        (live, None) => (live, 0),
    };
    let case = format!("{state:?} {live:?} {backup:?} {ack:?}");
    assert_eq!(apps.recover_all(), Ok(restored), "{case}");
    assert_eq!(apps.live_version().as_deref(), version, "{case}");
    assert_eq!(apps.leftovers(), [""; 0], "{case}");
}

#[test]
fn an_interrupted_swap_ends_with_one_app_and_no_leftovers() {
    check_all(&STATES, |_, &state| {
        for live in [None, Some("new")] {
            for backup in [None, Some("old")] {
                for ack in [None, Some(TOKEN), Some("other")] {
                    check_interrupted(state, live, backup, ack);
                }
            }
        }
    });
}

#[test]
fn every_interrupted_swap_that_is_restored_counts() {
    let apps = Apps::new("count");
    for tx_id in ["7-1", "7-2", "7-3"] {
        apps.interrupted(tx_id, SwapState::Swapping, Some("new"), Some("old"));
    }
    assert_eq!(apps.recover_all(), Ok(3));
    assert_eq!(apps.live_version().as_deref(), Some("old"));
    assert_eq!(apps.leftovers(), [""; 0]);
    assert_eq!(apps.recover_all(), Ok(0));
}

#[test]
fn a_failed_restore_puts_the_moved_app_back_and_can_be_retried() {
    for (live, refused, moves, version) in [
        (Some("new"), 0, "live>failed backup>live", Some("old")),
        (Some("new"), 1, "live>failed", Some("new")),
        (Some("new"), 2, "live>failed backup>live failed>live", Some("new")),
        (None, 0, "backup>live", Some("old")),
        (None, 1, "backup>live", None),
    ] {
        let apps = Apps::new("restore");
        let swap = apps.interrupted(TX, SwapState::Swapping, live, Some("old"));
        let failed = apps.paths.canonical_parent.join(format!(".drover-failed-{TX}"));
        write_fake_app(&failed, "older");
        let (live_app, backup) = (swap.record.live_app.clone(), swap.record.backup_app.clone());
        let name = |path: &Path| match path {
            _ if path == live_app => "live",
            _ if path == backup => "backup",
            _ if path == failed => "failed",
            _ => "other",
        };
        let log = RefCell::new(Vec::new());
        let result = swap.recover(&|from, to| {
            log.borrow_mut().push(format!("{}>{}", name(from), name(to)));
            if log.borrow().len() == refused {
                return Err(io::Error::other("disk full"));
            }
            fs::rename(from, to)
        });
        let case = format!("{live:?} {refused}");
        assert_eq!(log.into_inner().join(" "), moves, "{case}");
        assert_eq!(apps.live_version().as_deref(), version, "{case}");
        if refused == 0 {
            assert_eq!(result, Ok(true), "{case}");
        } else {
            assert!(result.expect_err("refused").contains("disk full"), "{case}");
            assert_eq!(apps.version(&backup).as_deref(), Some("old"), "{case}");
            assert_eq!(apps.recover_all(), Ok(1), "{case}");
            assert_eq!(apps.live_version().as_deref(), Some("old"), "{case}");
        }
        fs::remove_dir_all(&failed).unwrap_or_default();
        assert_eq!(apps.leftovers(), [""; 0], "{case}");
    }
}

#[test]
fn only_the_backup_of_the_swap_itself_is_removed() {
    let apps = Apps::new("backup");
    let parent = &apps.paths.canonical_parent;
    for (tx_id, backup, refusal) in [
        (TX, apps.paths.expected_backup_path(TX), None),
        (TX, parent.join("Other.app"), Some("unexpected backup path")),
        (
            TX,
            apps.paths.expected_backup_path("7-2"),
            Some("unexpected backup path"),
        ),
        (
            TX,
            parent.join("nested/.Drover.app.backup-7-1"),
            Some("unexpected backup path"),
        ),
        ("7-01", apps.paths.expected_backup_path("7-01"), Some("invalid tx_id")),
    ] {
        let mut swap = apps.swap(tx_id, SwapState::Committed);
        write_fake_app(&backup, "old");
        swap.record.backup_app.clone_from(&backup);
        match (swap.remove_backup(), refusal) {
            (Ok(()), None) => assert!(!backup.exists(), "{}", backup.display()),
            (Err(error), Some(refusal)) => {
                assert!(error.contains(refusal), "{error}");
                assert_eq!(apps.version(&backup).as_deref(), Some("old"));
            }
            (result, _) => panic!("{}: {result:?}", backup.display()),
        }
    }
}

#[test]
fn only_the_token_of_the_swap_acknowledges_it() {
    let apps = Apps::new("ack");
    let mut swap = apps.swap(TX, SwapState::AwaitingStartupAck);
    assert!(!swap.is_acknowledged());
    for (expected_token, tx_id, token, acknowledged) in [
        (TOKEN, TX, TOKEN, true),
        (TOKEN, "7-2", TOKEN, false),
        (TOKEN, TX, "other", false),
        (TOKEN, TX, "", false),
        ("", TX, "", false),
    ] {
        swap.record.ack_token_sha256 = sha256_hex(expected_token.as_bytes());
        apps.acknowledge(tx_id, token);
        assert_eq!(swap.is_acknowledged(), acknowledged, "{tx_id} {token}");
    }
}

#[test]
fn only_a_waiting_swap_accepts_an_acknowledgement() {
    for state in STATES {
        for (expected_token, tx_id, token) in [
            (TOKEN, TX, TOKEN),
            (TOKEN, TX, "other"),
            (TOKEN, "7-2", TOKEN),
            (TOKEN, "7-01", TOKEN),
            (" ", TX, " "),
        ] {
            let apps = Apps::new("pending");
            let mut swap = apps.swap(TX, state);
            swap.record.ack_token_sha256 = sha256_hex(expected_token.as_bytes());
            apps.store(&apps.paths.expected_tx_file(TX), &swap.record);
            let accepted = state == SwapState::AwaitingStartupAck && (tx_id, token) == (TX, TOKEN);
            let live = &apps.paths.canonical_live_app;
            let case = format!("{state:?} {tx_id} {token:?}");
            assert_eq!(acknowledge_pending_update(live, tx_id, token), Ok(accepted), "{case}");
            assert_eq!(swap.is_acknowledged(), accepted, "{case}");
        }
    }
    let nowhere = Path::new("/nowhere/Drover.app");
    assert_eq!(acknowledge_pending_update(nowhere, "7-01", TOKEN), Ok(false));
    assert_eq!(acknowledge_pending_update(nowhere, TX, " "), Ok(false));
    assert!(acknowledge_pending_update(nowhere, TX, TOKEN).is_err());
}

#[tokio::test]
async fn an_acknowledgement_after_the_last_poll_still_counts() {
    let apps = Apps::new("late-ack");
    let swap = apps.swap(TX, SwapState::AwaitingStartupAck);
    let wait = AckWait {
        timeout: Duration::from_millis(5),
        poll: Duration::from_secs(3600),
    };
    let silence = "updated Drover.app did not acknowledge startup within 5ms".to_owned();
    assert_eq!(swap.wait_for_startup_ack(wait).await, Err(silence));
    let (late, ()) = tokio::join!(swap.wait_for_startup_ack(wait), async { apps.acknowledge(TX, TOKEN) });
    assert_eq!(late, Ok(()));
    assert_eq!(swap.wait_for_startup_ack(wait).await, Ok(()));
}

#[test]
fn a_journal_that_disagrees_with_its_install_is_ignored() {
    type Change = fn(&mut SwapTransactionRecord);
    let apps = Apps::new("journal");
    let changes: [(bool, Change); 10] = [
        (true, |_| ()),
        (true, |record| record.ack_token_sha256.make_ascii_uppercase()),
        (false, |record| record.tx_id = "7-2".to_owned()),
        (false, |record| record.owner_pid = 8),
        (false, |record| record.live_app.push("x")),
        (false, |record| record.backup_app.push("x")),
        (false, |record| record.staged_app.push("x")),
        (false, |record| record.ack_token_sha256.truncate(63)),
        (false, |record| record.ack_token_sha256.push('0')),
        (false, |record| record.ack_token_sha256.replace_range(..1, "g")),
    ];
    for (case, (accepted, change)) in changes.into_iter().enumerate() {
        let mut record = apps.swap(TX, SwapState::Swapping).record;
        change(&mut record);
        apps.store(&apps.paths.expected_tx_file(TX), &record);
        let read = read_tx_record(&apps.paths, TX, apps.uid);
        assert_eq!(
            read.map(|record| record.tx_id).as_deref(),
            accepted.then_some(TX),
            "case {case}"
        );
    }
}

#[test]
fn a_released_lock_is_free_while_a_copy_of_its_handle_is_open() {
    let apps = Apps::new("lock");
    let lock = UpdateLock::try_acquire(&apps.paths).expect("lock").expect("free lock");
    assert_eq!(lock.uid, apps.uid);
    let inherited = lock.file.try_clone().expect("copy the handle");
    assert!(UpdateLock::try_acquire(&apps.paths).expect("held lock").is_none());
    drop(lock);
    assert!(UpdateLock::try_acquire(&apps.paths).expect("released lock").is_some());
    drop(inherited);
}

#[test]
fn an_install_path_is_a_real_app_directory_in_a_real_parent() {
    let dir = fresh_temp_dir("paths").canonicalize().expect("real temp dir");
    fs::create_dir(dir.join("Real.app")).expect("app");
    fs::write(dir.join("File.app"), "").expect("file");
    symlink(dir.join("Real.app"), dir.join("Link.app")).expect("link");
    symlink(&dir, dir.join("parent")).expect("parent link");
    for name in ["Real.app", "New.app", "New.APP", "My New.app", "parent/Real.app"] {
        let paths = InstallPaths::from_live_app(&dir.join(name)).expect(name);
        let name = name.rsplit('/').next().expect("name");
        assert_eq!((&paths.canonical_parent, paths.live_name.as_str()), (&dir, name));
        let expected = [
            dir.join(name),
            dir.join(format!(".{name}.backup-7-1")),
            dir.join(".drover-update-7-1"),
            dir.join(".drover-update-7-1").join(name),
            dir.join(".drover-update-tx-7-1.json"),
            dir.join(".drover-update-ack-7-1.json"),
        ];
        let named = [
            paths.canonical_live_app.clone(),
            paths.expected_backup_path(TX),
            paths.expected_stage_dir(TX),
            paths.expected_staged_app(TX),
            paths.expected_tx_file(TX),
            paths.expected_ack_file(TX),
        ];
        assert_eq!(named, expected);
    }
    for (path, refusal) in [
        (dir.join("New"), "invalid .app bundle name: New"),
        (dir.join("a\\b.app"), "invalid .app bundle name: a\\b.app"),
        (PathBuf::from("New.app"), "cannot determine parent directory of New.app"),
        (PathBuf::from("/"), "invalid app bundle path: /"),
        (dir.join("missing/New.app"), "resolving parent directory "),
        (dir.join("File.app/New.app"), "is not a directory"),
        (dir.join("File.app"), "is not a directory"),
        (dir.join("Link.app"), "refusing symlink app bundle at "),
    ] {
        let error = InstallPaths::from_live_app(&path).expect_err(refusal);
        assert!(error.contains(refusal), "{error}");
    }
    drop(fs::remove_dir_all(&dir));
}

#[test]
fn a_transaction_id_has_exactly_one_spelling() {
    fn exact<T: std::str::FromStr + ToString>(text: &str) -> Option<T> {
        text.parse().ok().filter(|number: &T| number.to_string() == text)
    }
    let mut ids = vec![String::new()];
    for length in 0..5 {
        for id in ids.clone().into_iter().filter(|id| id.len() == length) {
            ids.extend("019-+x".chars().map(|next| format!("{id}{next}")));
        }
    }
    ids.extend(
        [
            "4294967295-18446744073709551615",
            "4294967296-0",
            "0-18446744073709551616",
        ]
        .map(str::to_owned),
    );
    for id in ids {
        assert_eq!(
            is_canonical_decimal_bytes(id.as_bytes()),
            exact::<u128>(&id).is_some(),
            "{id}"
        );
        let expected = id.split_once('-').and_then(|(pid, seq)| exact(pid).zip(exact(seq)));
        assert_eq!(parse_tx_id(&id), expected, "{id}");
    }
}

#[test]
fn new_ids_and_tokens_never_repeat() {
    let ids: Vec<_> = (0..20).map(|_| parse_tx_id(&next_tx_id()).expect("valid id")).collect();
    assert!(
        ids.windows(2)
            .all(|pair| pair[0].0 == std::process::id() && pair[0].1 < pair[1].1)
    );
    let mut tokens: Vec<_> = (0..20).map(|_| generate_ack_token(TX)).collect();
    for token in &tokens {
        assert!(
            token.len() == 64 && token.bytes().all(|byte| byte.is_ascii_hexdigit()),
            "{token}"
        );
    }
    tokens.sort();
    tokens.dedup();
    assert_eq!(tokens.len(), 20);
}

#[test]
fn only_real_files_and_directories_of_the_owner_are_trusted() {
    let apps = Apps::new("trust");
    let [file, other, link, dangling] = ["file", "other", "link", "dangling"].map(|name| apps.dir.join(name));
    fs::write(&file, "").expect("file");
    fs::write(&other, "").expect("other");
    symlink(&apps.dir, &link).expect("link");
    symlink(apps.dir.join("nothing"), &dangling).expect("dangling link");
    for (path, is_file, is_dir, present) in [
        (&file, true, false, true),
        (&apps.dir, false, true, true),
        (&link, false, false, true),
        (&dangling, false, false, true),
        (&apps.dir.join("nothing"), false, false, false),
    ] {
        let shown = path.display();
        assert_eq!(exists(path), present, "{shown}");
        assert_eq!(verify_file(path, apps.uid).is_ok(), is_file, "{shown}");
        assert_eq!(verify_dir(path, apps.uid).is_ok(), is_dir, "{shown}");
        assert!(verify_file(path, apps.uid + 1).is_err(), "{shown}");
        assert!(verify_dir(path, apps.uid + 1).is_err(), "{shown}");
    }
    let [file, same, other] = [&file, &file, &other].map(|path| fs::metadata(path).expect("metadata"));
    assert!(is_same_file(&file, &same));
    assert!(!is_same_file(&file, &other));
    assert_eq!(probe_effective_uid(&apps.dir), Ok(apps.uid));
    assert!(probe_effective_uid(&apps.dir.join("nothing")).is_err());
    assert_eq!(apps.leftovers(), ["dangling", "file", "link", "other"]);
}

#[test]
fn a_bundle_is_a_real_directory_with_real_contents() {
    let apps = Apps::new("bundle");
    let [good, link, empty, plain, linked] =
        ["Good.app", "Link.app", "Empty.app", "Plain.app", "Linked.app"].map(|name| apps.dir.join(name));
    write_fake_app(&good, "new");
    symlink(&good, &link).expect("link");
    fs::create_dir_all(plain.join("Contents")).expect("contents without a plist");
    fs::create_dir(&empty).expect("empty app");
    fs::create_dir(&linked).expect("app with linked contents");
    symlink(good.join("Contents"), linked.join("Contents")).expect("linked contents");
    for (app, whole) in [
        (&good, true),
        (&link, false),
        (&empty, false),
        (&plain, false),
        (&linked, false),
    ] {
        assert_eq!(is_owned_bundle(app, apps.uid), whole, "{}", app.display());
    }
}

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
