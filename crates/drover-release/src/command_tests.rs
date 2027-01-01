use std::fs;
use std::path::PathBuf;

use crate::cask_tests::{Commits, commits};
use crate::run;

struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let folder = std::env::temp_dir().join(format!("drover-release-{name}-{}", std::process::id()));
        drop(fs::remove_dir_all(&folder));
        fs::create_dir_all(&folder).expect("create folder");
        Self(folder)
    }

    fn path(&self, file: &str) -> String {
        self.0.join(file).to_str().expect("UTF-8 path").to_owned()
    }

    fn write(&self, file: &str, text: &str) -> String {
        let path = self.path(file);
        fs::write(&path, text).expect("write file");
        path
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        drop(fs::remove_dir_all(&self.0));
    }
}

fn sum(digit: &str, name: &str) -> String {
    format!("{}  {name}\n", digit.repeat(64))
}

fn outcome(args: &[&str]) -> (Result<u8, String>, String) {
    let mut log = Vec::new();
    let code = run(args, |_| commits(), &mut log);
    (code, String::from_utf8(log).expect("UTF-8 log"))
}

#[test]
fn checksums_are_merged_into_the_named_file() {
    let folder = Folder::new("sums");
    let new = folder.write("new", &sum("2", "b"));
    let published = folder.write("published", &(sum("1", "a") + &sum("1", "b")));
    let out = folder.path("fresh/SHA256SUMS");
    for (args, merged) in [
        (vec!["merge-checksums", &out, &new], sum("2", "b")),
        (
            vec!["merge-checksums", &out, &new, &published],
            sum("1", "a") + &sum("2", "b"),
        ),
    ] {
        assert_eq!(outcome(&args), (Ok(0), String::new()));
        assert_eq!(fs::read_to_string(&out).expect("read merged"), merged);
    }
    let absent = folder.path("absent");
    for args in [
        ["merge-checksums", &out, &absent, &published],
        ["merge-checksums", &out, &new, &absent],
    ] {
        assert!(outcome(&args).0.is_err_and(|said| said.starts_with(&absent)));
    }
    let (refused, _) = outcome(&["merge-checksums", &out, &new, &published, &published]);
    assert!(refused.is_err_and(|said| said.starts_with("usage:")));
}

#[test]
fn bug_207_a_refused_manifest_leaves_the_destination_alone() {
    let folder = Folder::new("refused");
    let published = folder.write("published", &sum("1", "a"));
    let (out, fresh) = (folder.write("SHA256SUMS", "before"), folder.path("fresh/SHA256SUMS"));
    for (text, why) in [
        ("bad\n".to_owned(), "malformed checksum line \"bad\""),
        (sum("2", "b") + "bad\n", "malformed checksum line \"bad\""),
        ("\n".to_owned(), "no checksums"),
    ] {
        let new = folder.write("new", &text);
        for to in [&out, &fresh] {
            let (refused, _) = outcome(&["merge-checksums", to, &new, &published]);
            assert_eq!(refused, Err(format!("{new}: {why}")));
        }
        assert_eq!(fs::read_to_string(&out).expect("read destination"), "before");
        assert!(!fs::exists(folder.path("fresh")).expect("look for the folder"));
    }
}

#[test]
fn bug_207_invalid_cask_metadata_is_refused_before_any_write() {
    let folder = Folder::new("metadata");
    let (kept, fresh) = (folder.write("drover.rb", "before"), folder.path("Casks/drover.rb"));
    let (sha, dmg_sha) = ("a".repeat(40), "b".repeat(64));
    for (tag, sha, dmg_sha, why) in [
        ("v1..0", sha.as_str(), dmg_sha.as_str(), "invalid tag"),
        ("v1.0.0", "invalid", &dmg_sha, "the commit must have 40"),
        ("v1.0.0", &sha, "short", "the DMG checksum must have 64"),
    ] {
        for file in [&kept, &fresh] {
            let args = ["cask", file, "source", tag, sha, dmg_sha];
            let refused = run(
                &args,
                |_| -> Commits { panic!("the source was opened") },
                &mut Vec::new(),
            );
            assert!(refused.is_err_and(|said| said.starts_with(why)), "{why}");
        }
        assert_eq!(fs::read_to_string(&kept).expect("read cask"), "before");
        assert!(!fs::exists(folder.path("Casks")).expect("look for the folder"));
    }
}

#[test]
fn a_published_file_is_replaced_whole_or_not_at_all() {
    let folder = Folder::new("atomic");
    let new = folder.write("new", &sum("2", "b"));
    let out = folder.write("SHA256SUMS", &sum("1", "a"));
    let published = folder.path("published");
    fs::hard_link(&out, &published).expect("keep the published file");
    assert_eq!(outcome(&["merge-checksums", &out, &new]).0, Ok(0));
    assert_eq!(fs::read_to_string(&out).expect("read merged"), sum("2", "b"));
    assert_eq!(fs::read_to_string(&published).expect("read published"), sum("1", "a"));
    let taken = folder.path("taken");
    fs::create_dir(&taken).expect("block the destination");
    let (refused, _) = outcome(&["merge-checksums", &taken, &new]);
    assert!(refused.is_err_and(|said| said.starts_with(&taken)));
    let entries = fs::read_dir(&folder.0).expect("list folder");
    let mut left: Vec<_> = entries.map(|entry| entry.expect("entry").file_name()).collect();
    left.sort();
    assert_eq!(left, ["SHA256SUMS", "new", "published", "taken"]);
}

#[test]
fn a_file_or_link_at_a_temporary_name_is_left_alone() {
    let folder = Folder::new("collision");
    let new = folder.write("new", &sum("2", "b"));
    let unrelated = folder.write("unrelated", "mine");
    let out = folder.path("SHA256SUMS");
    let partial = |attempt: u8| format!("{out}.{}.{attempt}.partial", std::process::id());
    std::os::unix::fs::symlink(&unrelated, partial(0)).expect("plant a link");
    std::os::unix::fs::symlink(folder.path("absent"), partial(1)).expect("plant a dangling link");
    fs::write(partial(2), "mine").expect("plant a file");
    assert_eq!(outcome(&["merge-checksums", &out, &new]).0, Ok(0));
    assert_eq!(fs::read_to_string(&out).expect("read merged"), sum("2", "b"));
    assert!(!fs::symlink_metadata(&out).expect("inspect merged").is_symlink());
    assert!(!fs::exists(partial(3)).expect("look for the temporary file"));
    for attempt in 3..=u8::MAX {
        fs::write(partial(attempt), "mine").expect("plant a file");
    }
    let (refused, _) = outcome(&["merge-checksums", &out, &new]);
    assert!(refused.is_err_and(|said| said.starts_with(&out) && said.contains("is taken")));
    for attempt in [0, 2, 3, u8::MAX] {
        assert_eq!(fs::read_to_string(partial(attempt)).expect("read planted"), "mine");
    }
    assert_eq!(fs::read_link(partial(0)).expect("read link"), PathBuf::from(&unrelated));
    assert!(!fs::exists(folder.path("absent")).expect("look through the dangling link"));
}

#[test]
fn a_temporary_file_that_cannot_be_made_says_why() {
    let folder = Folder::new("unnamed");
    let new = folder.write("new", &sum("2", "b"));
    let long = folder.path(&"n".repeat(250));
    let (refused, _) = outcome(&["merge-checksums", &long, &new]);
    assert!(refused.is_err_and(|said| said.starts_with(&long) && !said.contains("is taken")));
}

#[test]
fn an_icon_report_without_an_appearance_fails_the_command() {
    let folder = Folder::new("icon");
    let report = folder.write("info.json", "[{}]");
    let (refused, _) = outcome(&["icon-catalog", &report]);
    assert!(refused.is_err_and(|said| said.contains("missing an appearance")));
}

#[test]
fn a_kept_cask_is_left_alone_and_has_its_own_exit_code() {
    let folder = Folder::new("cask");
    let file = folder.path("Casks/drover.rb");
    let (sha, dmg_sha) = ("a".repeat(40), "b".repeat(64));
    let bump = |tag: &str| outcome(&["cask", &file, "source", tag, &sha, &dmg_sha]);
    assert_eq!(
        bump("v0.2.0"),
        (Ok(0), "Publishing the first cask: v0.2.0\n".to_owned())
    );
    let first = fs::read_to_string(&file).expect("read cask");
    assert!(first.contains("version \"0.2.0\""), "{first}");
    for tag in ["v0.2.0", "v0.1.0", "build-aaaaaaa"] {
        let (code, log) = bump(tag);
        assert_eq!(code, Ok(3), "{tag}: {log}");
        assert_eq!(fs::read_to_string(&file).expect("read cask"), first, "{tag}");
    }
    assert!(bump("build-aaaaaaa").1.contains("cannot prove"));
    fs::write(&file, b"version \xff").expect("damage the cask");
    assert!(bump("v0.3.0").0.is_err_and(|said| said.starts_with(&file)));
    assert_eq!(fs::read(&file).expect("read damaged cask"), b"version \xff");
}
