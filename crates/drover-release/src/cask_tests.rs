use crate::cask::{Bump, Candidate, History, bump};

pub(super) struct Commits {
    pub(super) line: Vec<String>,
    pub(super) tags: Vec<(String, usize)>,
}

impl Commits {
    fn place(&self, sha: &str) -> Option<usize> {
        self.line.iter().position(|commit| commit == sha)
    }
}

impl History for Commits {
    fn commit(&self, rev: &str) -> Option<String> {
        let rev = rev.strip_suffix("^{commit}").expect("a commit is asked for");
        let tag = rev.strip_prefix("refs/tags/").unwrap_or(rev);
        if let Some((_, place)) = self.tags.iter().find(|(name, _)| name == tag) {
            return self.line.get(*place).cloned();
        }
        let is_sha = (7..=40).contains(&rev.len()) && rev.bytes().all(|byte| byte.is_ascii_hexdigit());
        assert!(is_sha, "{rev} is no commit");
        self.line.iter().find(|commit| commit.starts_with(rev)).cloned()
    }

    fn is_ancestor(&self, older: &str, newer: &str) -> bool {
        matches!((self.place(older), self.place(newer)), (Some(older), Some(newer)) if older <= newer)
    }
}

pub(super) fn commits() -> Commits {
    let line = ["a1", "b2", "c3"].map(|pair| pair.repeat(20)).to_vec();
    let tags = vec![("v0.1.0".to_owned(), 0), ("v0.2.0".to_owned(), 1)];
    Commits { line, tags }
}

fn cask_fixture_body(version: &str, sha: &str, is_semver: bool) -> String {
    let tag_expr = if is_semver { "v#{version}" } else { "#{version}" };
    format!(
        "cask \"drover\" do\n  # commit: {sha}\n  version \"{version}\"\n  url \"https://github.com/jirathip-dev/drover-ui/releases/download/{tag_expr}/Drover-{tag_expr}-#{{arch}}.dmg\"\nend\n"
    )
}

fn offer(published: Option<&str>, tag: &str, sha: &str) -> Bump {
    let dmg_sha = "2".repeat(64);
    let candidate = Candidate::new(tag, sha, &dmg_sha).expect("valid candidate");
    bump(published, &candidate, &commits())
}

#[track_caller]
fn written(bump: Bump, reason: &str) -> String {
    match bump {
        Bump::Write { cask, why } if why.contains(reason) => cask,
        other => panic!("expected a new cask with {reason:?}: {other:?}"),
    }
}

#[track_caller]
fn kept(bump: &Bump, reason: &str) {
    assert!(
        matches!(bump, Bump::Keep { why } if why.contains(reason)),
        "expected {reason:?}: {bump:?}"
    );
}

#[test]
fn homebrew_cask_bump_enforces_forward_commit_and_semver_ordering() {
    let [c1, c2, c3] = commits().line.try_into().expect("three commits");
    let [tag_c1, tag_c2, tag_c3] = [&c1, &c2, &c3].map(|sha| format!("build-{}", &sha[..7]));
    let published_build = cask_fixture_body(&tag_c2, &c2, false);
    let published_semver = cask_fixture_body("0.2.0", &c2, true);

    let first = written(offer(None, &tag_c2, &c2), "first cask");
    assert!(first.contains(&format!("\n  version \"{tag_c2}\"\n")));
    assert!(first.contains("/releases/download/#{version}/Drover-#{version}-#{arch}.dmg\"\n"));

    kept(&offer(Some(&published_build), &tag_c1, &c1), "not a descendant");
    let promoted = written(offer(Some(&published_build), "v0.2.0", &c2), "promotion on same commit");
    assert!(promoted.contains("\n  version \"0.2.0\"\n"));
    assert!(promoted.contains("/releases/download/v#{version}/Drover-v#{version}-#{arch}.dmg\"\n"));

    kept(&offer(Some(&published_semver), &tag_c2, &c2), "already targets commit");
    kept(
        &offer(Some(&published_semver), "v0.1.0", &c1),
        "not newer than published v0.2.0",
    );

    let forward = written(offer(Some(&published_semver), &tag_c3, &c3), "forward commit bump");
    assert!(forward.contains(&format!("\n  version \"{tag_c3}\"\n")));
    assert!(forward.contains(&format!("\n  # commit: {c3}\n")));
    assert!(forward.contains(&format!("\n  sha256 \"{}\"\n", "2".repeat(64))));
}

#[test]
fn versions_are_compared_as_numbers() {
    let [_, c2, c3] = commits().line.try_into().expect("three commits");
    for (published, tag, newer) in [
        ("0.9.0", "v0.10.0", true),
        ("0.10.0", "v0.9.9", false),
        ("1.2.3", "v1.2.4", true),
        ("1.2.3", "v1.2.03", false),
        ("99999999999999999999.0.0", "v100000000000000000000.0.0", true),
        ("2.0.0", "v1.99.99", false),
    ] {
        let offered = offer(Some(&cask_fixture_body(published, &c2, true)), tag, &c3);
        if newer {
            written(offered, "forward semver bump");
        } else {
            kept(&offered, "is not newer");
        }
    }
    for tag in ["v1.2", "v1.2.3.4", "v1.2.x", "v1.3.", "v1.2.3-rc.1", "1.2.3"] {
        let offered = offer(Some(&cask_fixture_body("9.0.0", &c2, true)), tag, &c3);
        written(offered, "forward commit bump");
    }
}

#[test]
fn a_cask_that_cannot_be_placed_in_history_is_never_replaced() {
    let [c1, c2, c3] = commits().line.try_into().expect("three commits");
    let unreadable = "cask \"drover\" do\n  version \"\"\nend\n";
    kept(&offer(Some(unreadable), "v9.0.0", &c3), "no readable version");
    let unknown = "0".repeat(40);
    for version in [
        "build-staging-b2b2b2b",
        "build-b2b2b2",
        "build-0000000",
        "build-zzzzzzz",
    ] {
        let published = cask_fixture_body(version, &unknown, false);
        kept(&offer(Some(&published), "v9.0.0", &c3), "cannot prove");
    }
    for (version, recorded, is_semver) in [
        ("build-b2b2b2b", unknown.as_str(), false),
        (&format!("build-{c2}"), "", false),
        ("build-staging-b2b2b2b", &c2.to_ascii_uppercase(), false),
        ("0.1.0", &c2, true),
    ] {
        let published = cask_fixture_body(version, recorded, is_semver);
        written(offer(Some(&published), "build-c3c3c3c", &c3), "forward commit bump");
        kept(&offer(Some(&published), "build-a1a1a1a", &c1), "not a descendant");
    }
}

#[test]
fn the_same_release_repairs_its_cask_once() {
    let [_, c2, _] = commits().line.try_into().expect("three commits");
    let stale = cask_fixture_body("0.2.0", &c2, true);
    let repaired = written(offer(Some(&stale), "v0.2.0", &c2), "already tracks v0.2.0");
    for published in [repaired.as_str(), repaired.trim_end()] {
        kept(&offer(Some(published), "v0.2.0", &c2), "already up to date");
    }
}

#[test]
fn bug_207_the_same_tag_at_another_commit_never_replaces_the_cask() {
    let [c1, c2, c3] = commits().line.try_into().expect("three commits");
    let unknown = "0".repeat(40);
    for (version, tag, recorded, is_semver) in [
        ("0.2.0", "v0.2.0", c2.as_str(), true),
        ("build-b2b2b2b", "build-b2b2b2b", &c2, false),
        ("build-b2b2b2b", "build-b2b2b2b", "", false),
        ("build-B2B2B2B", "build-B2B2B2B", "", false),
    ] {
        let published = cask_fixture_body(version, recorded, is_semver);
        written(offer(Some(&published), tag, &c2), "already tracks");
        written(offer(Some(&published), tag, &c2.to_ascii_uppercase()), "already tracks");
        for other in [&c1, &c3] {
            kept(
                &offer(Some(&published), tag, other),
                &format!("is commit {c2}, not {other}"),
            );
        }
        let published = cask_fixture_body(version, &unknown, is_semver);
        kept(
            &offer(Some(&published), tag, &c2),
            &format!("is commit {unknown}, not {c2}"),
        );
    }
}

#[test]
fn bug_207_a_tag_that_can_move_never_proves_what_was_published() {
    let mut history = commits();
    let [c1, c2, c3] = history.line.clone().try_into().expect("three commits");
    history.tags = vec![("v1.0.0".to_owned(), 0), ("b2b2b2b".to_owned(), 0)];
    let dmg_sha = "2".repeat(64);
    let offer = |published: &str, tag: &str, sha: &str| {
        let new = Candidate::new(tag, sha, &dmg_sha).expect("valid candidate");
        bump(Some(published), &new, &history)
    };
    for recorded in ["", "b2b2"] {
        let milestone = cask_fixture_body("1.0.0", recorded, true);
        for sha in [&c1, &c2, &c3] {
            kept(
                &offer(&milestone, "v1.0.0", sha),
                &format!("cannot prove that published v1.0.0 is commit {sha}"),
            );
            let build = format!("build-{}", &sha[..7]);
            kept(&offer(&milestone, &build, sha), "is newer than existing v1.0.0");
        }
        written(offer(&milestone, "v1.0.1", &c3), "forward semver bump");
    }
    let unplaced = cask_fixture_body("1.0.0", &"0".repeat(40), true);
    kept(&offer(&unplaced, "build-b2b2b2b", &c2), "is newer than existing v1.0.0");
    let shadowed = cask_fixture_body("build-b2b2b2b", "", false);
    for sha in [&c1, &c2] {
        kept(&offer(&shadowed, "build-b2b2b2b", sha), "cannot prove that published");
    }
}

#[test]
fn a_candidate_has_a_plain_tag_and_two_full_digests() {
    let (sha, dmg_sha) = ("Ab".repeat(20), "Cd".repeat(32));
    for tag in ["v1.0.0", "build-staging-abc1234", "a_b", "1"] {
        let cask = written(
            bump(None, &Candidate::new(tag, &sha, &dmg_sha).expect(tag), &commits()),
            "first cask",
        );
        assert!(cask.contains(&format!("\n  # commit: {}\n", "ab".repeat(20))), "{cask}");
        assert!(
            cask.contains(&format!("\n  sha256 \"{}\"\n", "cd".repeat(32))),
            "{cask}"
        );
    }
    for tag in ["", "v", "v1..2", "v1 0", "v1\"", "v1/2", "v1\n", "v#{1}", "v\u{e9}"] {
        let refused = Candidate::new(tag, &sha, &dmg_sha).expect_err(tag);
        assert!(refused.starts_with("invalid tag"), "{refused}");
    }
    let wrong = |digits: usize| {
        [
            String::new(),
            "a".repeat(digits - 1),
            "a".repeat(digits + 1),
            "g".repeat(digits),
        ]
    };
    for bad in wrong(40) {
        let refused = Candidate::new("v1.0.0", &bad, &dmg_sha).expect_err(&bad);
        assert!(refused.contains("commit must have 40 hex digits"), "{refused}");
    }
    for bad in wrong(64) {
        let refused = Candidate::new("v1.0.0", &sha, &bad).expect_err(&bad);
        assert!(refused.contains("DMG checksum must have 64 hex digits"), "{refused}");
    }
}
