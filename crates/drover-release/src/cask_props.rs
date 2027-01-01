use proptest::prelude::*;

use crate::cask::{Bump, Candidate, bump};
use crate::cask_tests::Commits;

const RELEASES: usize = 6;

fn commits() -> Commits {
    let line: Vec<String> = (1..=RELEASES).map(|n| format!("{n:x}").repeat(40)).collect();
    let tags = (0..RELEASES).map(|n| (format!("v0.{n}.0"), n)).collect();
    Commits { line, tags }
}

proptest! {
    #[test]
    fn prop_releases_in_any_order_never_move_the_cask_back(
        runs in proptest::collection::vec((0..RELEASES, any::<bool>()), 1..12)
    ) {
        let commits = commits();
        let dmg_sha = "d".repeat(64);
        let mut cask: Option<String> = None;
        let mut published = None;
        for (place, milestone) in runs {
            let sha = &commits.line[place];
            let tag = if milestone { format!("v0.{place}.0") } else { format!("build-{}", &sha[..7]) };
            let new = Candidate::new(&tag, sha, &dmg_sha).expect("valid candidate");
            let newer = published.is_none_or(|current| (place, milestone) > current);
            match bump(cask.as_deref(), &new, &commits) {
                Bump::Write { cask: text, why } => {
                    prop_assert!(newer, "{tag} replaced {published:?}: {why}");
                    let recorded = format!("# commit: {sha}\n");
                    prop_assert!(text.contains(&recorded), "{text}");
                    cask = Some(text);
                    published = Some((place, milestone));
                }
                Bump::Keep { why } => prop_assert!(!newer, "{tag} did not replace {published:?}: {why}"),
            }
        }
    }
}
